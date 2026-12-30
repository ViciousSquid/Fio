//! A ZIP reader and writer with the semantics of Python's `zipfile`, which is
//! what writes and reads every `.fiopak`.
//!
//! Reader (`zipfile.ZipFile(..., "r")`):
//! * the end-of-central-directory record is found as `_EndRecData` does (a
//!   comment-less record at the very end first, else the last signature in
//!   the final 64 KiB), with ZIP64 locator/record support;
//! * data prepended to the archive (`concat`) is allowed for;
//! * names are decoded as UTF-8 when flag bit 11 is set, otherwise CP437,
//!   cut at the first NUL; the Info-ZIP Unicode Path field (0x7075) is honoured;
//! * duplicate names: the *last* entry is the one a lookup returns;
//! * a read checks the local header signature and name, refuses encrypted
//!   and patched members, refuses overlapping entries ("possible zip bomb"),
//!   produces at most the declared `file_size` bytes, and verifies CRC-32.
//!
//! Stored, deflated, bzip2 (12) and LZMA (14) members are read, as Python
//! reads them; Fio's exporter only writes stored and deflated ones. Memory
//! follows what a member really holds, never the size it claims: a buffer
//! grows as bytes come out, and an LZMA dictionary is no larger than the
//! declared size.
//!
//! Writer (`zipfile.ZipFile(..., "w")` + `writestr`): stored or raw-deflate
//! members, `0o600` permissions, UTF-8 flag for non-ASCII names, no ZIP64
//! (an archive that would need it is refused).

use crate::crc32;
use std::collections::HashMap;
use std::sync::Arc;
use std::fmt;
use std::io::{self, Read, Seek, SeekFrom, Write};

/// What can go wrong reading or writing an archive. The variant mirrors the
/// Python exception class (`BadZipFile`, `RuntimeError`, `NotImplementedError`,
/// `zlib.error`, `EOFError`, `OSError`).
#[derive(Debug)]
pub enum ZipError {
    /// `zipfile.BadZipFile`, with Python's message.
    BadZip(String),
    /// `RuntimeError`: an encrypted member.
    Encrypted(String),
    /// `NotImplementedError`: compression method, patch data, strong
    /// encryption, or an extract version newer than 6.3.
    Unsupported(String),
    /// `zlib.error`: corrupt deflate data.
    Inflate(String),
    /// `EOFError`: the archive ends inside a member's data.
    Eof,
    /// `OSError`.
    Io(io::Error),
    /// The writer was asked for something it does not do (ZIP64-sized data).
    Write(String),
}

impl fmt::Display for ZipError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ZipError::BadZip(m)
            | ZipError::Encrypted(m)
            | ZipError::Unsupported(m)
            | ZipError::Inflate(m)
            | ZipError::Write(m) => f.write_str(m),
            ZipError::Eof => f.write_str("EOF"),
            ZipError::Io(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for ZipError {}

impl From<io::Error> for ZipError {
    fn from(e: io::Error) -> Self {
        ZipError::Io(e)
    }
}

/// Compression methods.
pub const STORED: u16 = 0;
pub const DEFLATED: u16 = 8;
pub const BZIP2: u16 = 12;
pub const LZMA: u16 = 14;

const SIG_EOCD: &[u8; 4] = b"PK\x05\x06";
const SIG_EOCD64: &[u8; 4] = b"PK\x06\x06";
const SIG_LOC64: &[u8; 4] = b"PK\x06\x07";
const SIG_CENTRAL: &[u8; 4] = b"PK\x01\x02";
const SIG_LOCAL: &[u8; 4] = b"PK\x03\x04";
const SIZE_EOCD: usize = 22;
const SIZE_EOCD64: usize = 56;
const SIZE_LOC64: usize = 20;
const SIZE_CENTRAL: usize = 46;
const SIZE_LOCAL: usize = 30;
const MASK_ENCRYPTED: u16 = 1 << 0;
const MASK_LZMA_EOS: u16 = 1 << 1;
const MASK_COMPRESSED_PATCH: u16 = 1 << 5;
const MASK_STRONG_ENCRYPTION: u16 = 1 << 6;
const MASK_UTF_FILENAME: u16 = 1 << 11;
const MAX_EXTRACT_VERSION: u8 = 63;

/// One central-directory entry (`zipfile.ZipInfo`).
#[derive(Clone, Debug)]
pub struct ZipEntry {
    /// The name `namelist()` reports.
    pub name: String,
    /// The name as decoded before NUL-truncation / Unicode Path replacement
    /// (`ZipInfo.orig_filename`).
    pub orig_name: String,
    pub flags: u16,
    pub method: u16,
    pub crc32: u32,
    pub compressed_size: u64,
    /// Declared uncompressed size (`ZipInfo.file_size`). Limits are checked
    /// against this before anything is inflated.
    pub file_size: u64,
    /// Local header offset, `concat` applied.
    pub header_offset: u64,
    /// Where the next entry (or the central directory) starts.
    end_offset: u64,
    pub dos_time: u16,
    pub dos_date: u16,
    pub external_attr: u32,
}

impl ZipEntry {
    /// `(year, month, day, hour, minute, second)` as `ZipInfo.date_time`.
    pub fn date_time(&self) -> (u16, u8, u8, u8, u8, u8) {
        let d = self.dos_date;
        let t = self.dos_time;
        (
            (d >> 9) + 1980,
            ((d >> 5) & 0xF) as u8,
            (d & 0x1F) as u8,
            (t >> 11) as u8,
            ((t >> 5) & 0x3F) as u8,
            ((t & 0x1F) * 2) as u8,
        )
    }
}

/// Code page 437, bytes 0x80..=0xFF (Python's `cp437` codec; 0x00..=0x7F
/// decode as ASCII).
const CP437_HIGH: [u16; 128] = [
    0x00C7, 0x00FC, 0x00E9, 0x00E2, 0x00E4, 0x00E0, 0x00E5, 0x00E7, 0x00EA, 0x00EB, 0x00E8,
    0x00EF, 0x00EE, 0x00EC, 0x00C4, 0x00C5, 0x00C9, 0x00E6, 0x00C6, 0x00F4, 0x00F6, 0x00F2,
    0x00FB, 0x00F9, 0x00FF, 0x00D6, 0x00DC, 0x00A2, 0x00A3, 0x00A5, 0x20A7, 0x0192, 0x00E1,
    0x00ED, 0x00F3, 0x00FA, 0x00F1, 0x00D1, 0x00AA, 0x00BA, 0x00BF, 0x2310, 0x00AC, 0x00BD,
    0x00BC, 0x00A1, 0x00AB, 0x00BB, 0x2591, 0x2592, 0x2593, 0x2502, 0x2524, 0x2561, 0x2562,
    0x2556, 0x2555, 0x2563, 0x2551, 0x2557, 0x255D, 0x255C, 0x255B, 0x2510, 0x2514, 0x2534,
    0x252C, 0x251C, 0x2500, 0x253C, 0x255E, 0x255F, 0x255A, 0x2554, 0x2569, 0x2566, 0x2560,
    0x2550, 0x256C, 0x2567, 0x2568, 0x2564, 0x2565, 0x2559, 0x2558, 0x2552, 0x2553, 0x256B,
    0x256A, 0x2518, 0x250C, 0x2588, 0x2584, 0x258C, 0x2590, 0x2580, 0x03B1, 0x00DF, 0x0393,
    0x03C0, 0x03A3, 0x03C3, 0x00B5, 0x03C4, 0x03A6, 0x0398, 0x03A9, 0x03B4, 0x221E, 0x03C6,
    0x03B5, 0x2229, 0x2261, 0x00B1, 0x2265, 0x2264, 0x2320, 0x2321, 0x00F7, 0x2248, 0x00B0,
    0x2219, 0x00B7, 0x221A, 0x207F, 0x00B2, 0x25A0, 0x00A0,
];

/// Decode bytes as CP437.
pub fn decode_cp437(raw: &[u8]) -> String {
    raw.iter()
        .map(|&b| {
            if b < 0x80 {
                b as char
            } else {
                char::from_u32(CP437_HIGH[(b - 0x80) as usize] as u32).unwrap()
            }
        })
        .collect()
}

fn decode_name(raw: &[u8], flags: u16) -> Result<String, ZipError> {
    if flags & MASK_UTF_FILENAME != 0 {
        // Python raises UnicodeDecodeError here (not BadZipFile); either way
        // the archive does not open.
        String::from_utf8(raw.to_vec())
            .map_err(|_| ZipError::BadZip("invalid UTF-8 member name".into()))
    } else {
        Ok(decode_cp437(raw))
    }
}

/// `ZipInfo._sanitize_filename` on POSIX: cut at the first NUL.
fn sanitize(name: &str) -> String {
    match name.find('\0') {
        Some(i) => name[..i].to_string(),
        None => name.to_string(),
    }
}

fn u16le(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}
fn u32le(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}
fn u64le(b: &[u8], at: usize) -> u64 {
    let mut a = [0u8; 8];
    a.copy_from_slice(&b[at..at + 8]);
    u64::from_le_bytes(a)
}

/// An archive's central directory, read: what its members are and where.
/// Shareable between readers of the same archive
/// ([`ZipArchive::with_directory`]).
#[derive(Clone, Debug)]
pub struct Directory {
    entries: Vec<ZipEntry>,
    by_name: HashMap<String, usize>,
    len: u64,
}

/// A readable archive over any seekable byte source.
pub struct ZipArchive<R> {
    reader: R,
    dir: Arc<Directory>,
    /// The archive comment.
    pub comment: Vec<u8>,
}

impl<R> fmt::Debug for ZipArchive<R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ZipArchive").field("entries", &self.dir.entries.len()).finish()
    }
}

struct EndRec {
    is64: bool,
    size_cd: u64,
    offset_cd: u64,
    location: u64,
    comment: Vec<u8>,
}

fn read_at<R: Read + Seek>(r: &mut R, at: u64, n: usize) -> io::Result<Vec<u8>> {
    r.seek(SeekFrom::Start(at))?;
    let mut buf = Vec::with_capacity(n);
    r.take(n as u64).read_to_end(&mut buf)?;
    Ok(buf)
}

fn end_rec_64<R: Read + Seek>(r: &mut R, eocd_at: u64, mut rec: EndRec) -> Result<EndRec, ZipError> {
    if eocd_at < SIZE_LOC64 as u64 {
        return Ok(rec);
    }
    let loc = read_at(r, eocd_at - SIZE_LOC64 as u64, SIZE_LOC64)?;
    if loc.len() != SIZE_LOC64 || &loc[0..4] != SIG_LOC64 {
        return Ok(rec);
    }
    let diskno = u32le(&loc, 4);
    let disks = u32le(&loc, 16);
    if diskno != 0 || disks > 1 {
        return Err(ZipError::BadZip("zipfiles that span multiple disks are not supported".into()));
    }
    let at = eocd_at - SIZE_LOC64 as u64;
    if at < SIZE_EOCD64 as u64 {
        return Ok(rec);
    }
    let data = read_at(r, at - SIZE_EOCD64 as u64, SIZE_EOCD64)?;
    if data.len() != SIZE_EOCD64 || &data[0..4] != SIG_EOCD64 {
        return Ok(rec);
    }
    rec.is64 = true;
    rec.size_cd = u64le(&data, 40);
    rec.offset_cd = u64le(&data, 48);
    Ok(rec)
}

/// `zipfile._EndRecData`.
fn end_rec<R: Read + Seek>(r: &mut R, filesize: u64) -> Result<Option<EndRec>, ZipError> {
    if filesize < SIZE_EOCD as u64 {
        return Ok(None);
    }
    let data = read_at(r, filesize - SIZE_EOCD as u64, SIZE_EOCD)?;
    if data.len() == SIZE_EOCD && &data[0..4] == SIG_EOCD && data[20..22] == [0, 0] {
        let rec = EndRec {
            is64: false,
            size_cd: u32le(&data, 12) as u64,
            offset_cd: u32le(&data, 16) as u64,
            location: filesize - SIZE_EOCD as u64,
            comment: Vec::new(),
        };
        return end_rec_64(r, filesize - SIZE_EOCD as u64, rec).map(Some);
    }
    let max_comment_start = filesize.saturating_sub((1 << 16) + SIZE_EOCD as u64);
    let data = read_at(r, max_comment_start, (filesize - max_comment_start) as usize)?;
    let Some(start) = data.windows(4).rposition(|w| w == SIG_EOCD) else {
        return Ok(None);
    };
    if data.len() - start < SIZE_EOCD {
        return Ok(None);
    }
    let rec_data = &data[start..start + SIZE_EOCD];
    let comment_size = u16le(rec_data, 20) as usize;
    let cstart = start + SIZE_EOCD;
    let comment = data[cstart..(cstart + comment_size).min(data.len())].to_vec();
    let rec = EndRec {
        is64: false,
        size_cd: u32le(rec_data, 12) as u64,
        offset_cd: u32le(rec_data, 16) as u64,
        location: max_comment_start + start as u64,
        comment,
    };
    end_rec_64(r, max_comment_start + start as u64, rec).map(Some)
}

impl ZipArchive<io::Cursor<Vec<u8>>> {
    /// An archive held in memory (`zipfile.ZipFile(io.BytesIO(data))`).
    pub fn from_bytes(data: Vec<u8>) -> Result<Self, ZipError> {
        ZipArchive::new(io::Cursor::new(data))
    }
}

impl<R: Read + Seek> ZipArchive<R> {
    /// Read the central directory (`ZipFile._RealGetContents`).
    pub fn new(mut reader: R) -> Result<Self, ZipError> {
        let len = reader.seek(SeekFrom::End(0))?;
        let rec = end_rec(&mut reader, len)?
            .ok_or_else(|| ZipError::BadZip("File is not a zip file".into()))?;
        let mut concat = rec.location as i128 - rec.size_cd as i128 - rec.offset_cd as i128;
        if rec.is64 {
            concat -= (SIZE_EOCD64 + SIZE_LOC64) as i128;
        }
        let start_dir = rec.offset_cd as i128 + concat;
        if start_dir < 0 {
            return Err(ZipError::BadZip("Bad offset for central directory".into()));
        }
        let start_dir = start_dir as u64;
        let cd = read_at(&mut reader, start_dir, rec.size_cd.min(len) as usize)?;
        let mut entries = Vec::new();
        let mut pos = 0usize;
        let mut total: u64 = 0;
        while total < rec.size_cd {
            if cd.len() < pos + SIZE_CENTRAL {
                return Err(ZipError::BadZip("Truncated central directory".into()));
            }
            let h = &cd[pos..pos + SIZE_CENTRAL];
            if &h[0..4] != SIG_CENTRAL {
                return Err(ZipError::BadZip("Bad magic number for central directory".into()));
            }
            let extract_version = h[6];
            let flags = u16le(h, 8);
            let method = u16le(h, 10);
            let dos_time = u16le(h, 12);
            let dos_date = u16le(h, 14);
            let crc = u32le(h, 16);
            let mut compressed_size = u32le(h, 20) as u64;
            let mut file_size = u32le(h, 24) as u64;
            let name_len = u16le(h, 28) as usize;
            let extra_len = u16le(h, 30) as usize;
            let comment_len = u16le(h, 32) as usize;
            let external_attr = u32le(h, 38);
            let mut header_offset = u32le(h, 42) as u64;
            pos += SIZE_CENTRAL;
            let take = |pos: &mut usize, n: usize| -> &[u8] {
                let s = (*pos).min(cd.len());
                let e = (*pos + n).min(cd.len());
                *pos += n;
                &cd[s..e]
            };
            let raw_name = take(&mut pos, name_len).to_vec();
            let extra = take(&mut pos, extra_len).to_vec();
            let _comment = take(&mut pos, comment_len);
            let orig_name = decode_name(&raw_name, flags)?;
            let mut name = sanitize(&orig_name);
            if extract_version > MAX_EXTRACT_VERSION {
                return Err(ZipError::Unsupported(format!(
                    "zip file version {:.1}",
                    extract_version as f64 / 10.0
                )));
            }
            // ZipInfo._decodeExtra.
            let mut ex: &[u8] = &extra;
            while ex.len() >= 4 {
                let tp = u16le(ex, 0);
                let ln = u16le(ex, 2) as usize;
                if ln + 4 > ex.len() {
                    return Err(ZipError::BadZip(format!("Corrupt extra field {tp:04x} (size={ln})")));
                }
                let data = &ex[4..ln + 4];
                if tp == 0x0001 {
                    let mut d = data;
                    let mut field = |v: &mut u64, max: u64, what: &str| -> Result<(), ZipError> {
                        if *v == max || *v == 0xFFFF_FFFF_FFFF_FFFF {
                            if d.len() < 8 {
                                return Err(ZipError::BadZip(format!(
                                    "Corrupt zip64 extra field. {what} not found."
                                )));
                            }
                            *v = u64le(d, 0);
                            d = &d[8..];
                        }
                        Ok(())
                    };
                    field(&mut file_size, 0xFFFF_FFFF, "File size")?;
                    field(&mut compressed_size, 0xFFFF_FFFF, "Compress size")?;
                    field(&mut header_offset, 0xFFFF_FFFF, "Header offset")?;
                } else if tp == 0x7075 {
                    if data.len() < 5 {
                        return Err(ZipError::BadZip("Corrupt unicode path extra field (0x7075)".into()));
                    }
                    let version = data[0];
                    let name_crc = u32le(data, 1);
                    if version == 1 && name_crc == crc32::crc32(&raw_name) {
                        if let Ok(s) = std::str::from_utf8(&data[5..]) {
                            if !s.is_empty() {
                                name = sanitize(s);
                            }
                        }
                    }
                }
                ex = &ex[ln + 4..];
            }
            let header_offset = (header_offset as i128 + concat).max(0) as u64;
            entries.push(ZipEntry {
                name,
                orig_name,
                flags,
                method,
                crc32: crc,
                compressed_size,
                file_size,
                header_offset,
                end_offset: 0,
                dos_time,
                dos_date,
                external_attr,
            });
            total += (SIZE_CENTRAL + name_len + extra_len + comment_len) as u64;
        }
        // Each entry ends where the next one (by offset) starts. Python walks
        // `sorted(filelist, key=header_offset, reverse=True)`, which keeps
        // equal offsets in their original order.
        let mut order: Vec<usize> = (0..entries.len()).collect();
        order.sort_by(|&a, &b| entries[b].header_offset.cmp(&entries[a].header_offset).then(a.cmp(&b)));
        let mut end = start_dir;
        for &i in &order {
            entries[i].end_offset = end;
            end = entries[i].header_offset;
        }
        let mut by_name = HashMap::new();
        for (i, e) in entries.iter().enumerate() {
            by_name.insert(e.name.clone(), i);
        }
        let dir = Arc::new(Directory { entries, by_name, len });
        Ok(ZipArchive { reader, dir, comment: rec.comment })
    }

    /// A reader of an archive whose directory another reader has read
    /// ([`ZipArchive::directory`]) and which has not changed since: nothing
    /// is read. The comment is not carried over.
    pub fn with_directory(reader: R, dir: Arc<Directory>) -> Self {
        ZipArchive { reader, dir, comment: Vec::new() }
    }

    /// The central directory as read, to share.
    pub fn directory(&self) -> &Arc<Directory> {
        &self.dir
    }

    /// Every entry in central-directory order (`infolist()`).
    pub fn entries(&self) -> &[ZipEntry] {
        &self.dir.entries
    }

    /// `namelist()`: names in central-directory order, duplicates included.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.dir.entries.iter().map(|e| e.name.as_str())
    }

    /// `getinfo(name)`: the last entry of that name.
    pub fn entry(&self, name: &str) -> Option<&ZipEntry> {
        self.dir.by_name.get(name).map(|&i| &self.dir.entries[i])
    }

    /// Mutable access to an entry's metadata (tests use it to fake sizes,
    /// as the Python tests assign `getinfo(..).file_size`).
    pub fn entry_mut(&mut self, name: &str) -> Option<&mut ZipEntry> {
        let dir = Arc::make_mut(&mut self.dir);
        let i = *dir.by_name.get(name)?;
        Some(&mut dir.entries[i])
    }

    /// Total archive length in bytes.
    pub fn archive_len(&self) -> u64 {
        self.dir.len
    }

    /// `read(name)`: the member's bytes, CRC-checked.
    pub fn read(&mut self, name: &str) -> Result<Vec<u8>, ZipError> {
        let i = *self
            .dir
            .by_name
            .get(name)
            .ok_or_else(|| ZipError::BadZip(format!("There is no item named {name:?} in the archive")))?;
        let e = self.dir.entries[i].clone();
        self.read_entry(&e)
    }

    /// Read one entry (`ZipFile.open` + `ZipExtFile.read()`).
    pub fn read_entry(&mut self, e: &ZipEntry) -> Result<Vec<u8>, ZipError> {
        self.read_raw(e)?.finish()
    }

    /// `read(name)` in two halves: this one reads the member's stored bytes
    /// (the file access, checked as `read` checks it); [`RawMember::finish`]
    /// inflates and CRC-checks them, needing no archive, so many members
    /// read in turn can be finished on many threads.
    pub fn read_raw_named(&mut self, name: &str) -> Result<RawMember, ZipError> {
        let i = *self
            .dir
            .by_name
            .get(name)
            .ok_or_else(|| ZipError::BadZip(format!("There is no item named {name:?} in the archive")))?;
        let e = self.dir.entries[i].clone();
        self.read_raw(&e)
    }

    /// The stored bytes of `e` (see [`ZipArchive::read_raw_named`]).
    pub fn read_raw(&mut self, e: &ZipEntry) -> Result<RawMember, ZipError> {
        let fh = read_at(&mut self.reader, e.header_offset, SIZE_LOCAL)?;
        if fh.len() != SIZE_LOCAL {
            return Err(ZipError::BadZip("Truncated file header".into()));
        }
        if &fh[0..4] != SIG_LOCAL {
            return Err(ZipError::BadZip("Bad magic number for file header".into()));
        }
        let local_flags = u16le(&fh, 6);
        let name_len = u16le(&fh, 26) as u64;
        let extra_len = u16le(&fh, 28) as u64;
        let fname = read_at(&mut self.reader, e.header_offset + SIZE_LOCAL as u64, name_len as usize)?;
        if e.flags & MASK_COMPRESSED_PATCH != 0 {
            return Err(ZipError::Unsupported("compressed patched data (flag bit 5)".into()));
        }
        if e.flags & MASK_STRONG_ENCRYPTION != 0 {
            return Err(ZipError::Unsupported("strong encryption (flag bit 6)".into()));
        }
        let fname_str = if local_flags & MASK_UTF_FILENAME != 0 {
            String::from_utf8(fname.clone()).ok()
        } else {
            Some(decode_cp437(&fname))
        };
        if fname_str.as_deref() != Some(e.orig_name.as_str()) {
            return Err(ZipError::BadZip(format!(
                "File name in directory {} and header {:?} differ.",
                crate::pycompat::str_repr(&e.orig_name),
                String::from_utf8_lossy(&fname)
            )));
        }
        let data_start = e.header_offset + SIZE_LOCAL as u64 + name_len + extra_len;
        if data_start + e.compressed_size > e.end_offset && e.end_offset != e.header_offset {
            return Err(ZipError::BadZip(format!(
                "Overlapped entries: {} (possible zip bomb)",
                crate::pycompat::str_repr(&e.orig_name)
            )));
        }
        if e.flags & MASK_ENCRYPTED != 0 {
            return Err(ZipError::Encrypted(format!(
                "File {} is encrypted, password required for extraction",
                crate::pycompat::str_repr(&e.name)
            )));
        }
        if !matches!(e.method, STORED | DEFLATED | BZIP2 | LZMA) {
            return Err(ZipError::Unsupported("That compression method is not supported".into()));
        }
        let available = self.dir.len.saturating_sub(data_start).min(e.compressed_size);
        let raw = read_at(&mut self.reader, data_start, available as usize)?;
        Ok(RawMember {
            raw,
            method: e.method,
            // An LZMA stream with an end marker (flag bit 1) need not be
            // told its size; one without it is.
            end_marker: e.flags & MASK_LZMA_EOS != 0,
            compressed_size: e.compressed_size,
            file_size: e.file_size,
            crc32: e.crc32,
            name: e.name.clone(),
        })
    }

    /// Give the reader back.
    pub fn into_inner(self) -> R {
        self.reader
    }
}

/// A member's stored bytes, read but not yet inflated or checked.
pub struct RawMember {
    raw: Vec<u8>,
    method: u16,
    end_marker: bool,
    compressed_size: u64,
    file_size: u64,
    crc32: u32,
    name: String,
}

impl RawMember {
    /// Inflate (or copy) and CRC-check: the rest of `read`.
    pub fn finish(self) -> Result<Vec<u8>, ZipError> {
        let RawMember { raw, method, end_marker, compressed_size, file_size, crc32: want, name } = self;
        let limit = usize::try_from(file_size).unwrap_or(usize::MAX);
        let out = if method == STORED {
            let need = compressed_size.min(file_size);
            if (raw.len() as u64) < need {
                return Err(ZipError::Eof);
            }
            let mut raw = raw;
            raw.truncate(need as usize);
            raw
        } else {
            let out = match method {
                BZIP2 => bunzip_limited(&raw, file_size)?,
                LZMA => unlzma_limited(&raw, file_size, end_marker)?,
                _ => inflate_limited(&raw, limit)?,
            };
            if out.len() < limit && (raw.len() as u64) < compressed_size {
                return Err(ZipError::Eof);
            }
            out
        };
        if crc32::crc32(&out) != want {
            return Err(ZipError::BadZip(format!(
                "Bad CRC-32 for file {}",
                crate::pycompat::str_repr(&name)
            )));
        }
        Ok(out)
    }
}

/// Raw-deflate inflate producing at most `limit` bytes. A stream that stops
/// early yields what it produced (the CRC check then decides), as zlib's
/// `flush()` does in `ZipExtFile`.
fn inflate_limited(data: &[u8], limit: usize) -> Result<Vec<u8>, ZipError> {
    use miniz_oxide::inflate::{decompress_to_vec_with_limit, TINFLStatus};
    match decompress_to_vec_with_limit(data, limit) {
        Ok(v) => Ok(v),
        Err(e) => match e.status {
            TINFLStatus::HasMoreOutput | TINFLStatus::FailedCannotMakeProgress | TINFLStatus::NeedsMoreInput => {
                let mut v = e.output;
                v.truncate(limit);
                Ok(v)
            }
            other => Err(ZipError::Inflate(format!(
                "Error -3 while decompressing data: invalid deflate stream ({other:?})"
            ))),
        },
    }
}

/// bzip2 producing at most `limit` bytes (`bz2.BZ2Decompressor`, one stream).
fn bunzip_limited(data: &[u8], limit: u64) -> Result<Vec<u8>, ZipError> {
    let mut out = Vec::new();
    match bzip2::read::BzDecoder::new(data).take(limit).read_to_end(&mut out) {
        // A stream cut short: the length and CRC checks decide.
        Err(e) if e.kind() != io::ErrorKind::UnexpectedEof => Err(ZipError::Inflate(format!("Invalid data stream ({e})"))),
        _ => Ok(out),
    }
}

/// A ZIP LZMA member (APPNOTE 5.8.8): two bytes of LZMA SDK version, the
/// length of the properties (5), the properties (lc/lp/pb, dictionary size),
/// then the raw LZMA1 stream. At most `limit` bytes come out.
fn unlzma_limited(data: &[u8], limit: u64, end_marker: bool) -> Result<Vec<u8>, ZipError> {
    let bad = |e: &dyn fmt::Display| ZipError::Inflate(format!("Corrupt input data ({e})"));
    let props_len = match data.get(2..4) {
        Some(b) => u16le(b, 0) as usize,
        None => return Err(ZipError::Eof),
    };
    let Some(props) = data.get(4..4 + props_len) else { return Err(ZipError::Eof) };
    if props_len != 5 {
        return Err(bad(&"unexpected filter properties"));
    }
    if limit == 0 {
        return Ok(Vec::new());
    }
    // Nothing further back than the whole output is ever referred to.
    let dict = u32le(props, 1).min(limit.min(u32::MAX as u64) as u32).max(4096);
    let size = if end_marker { u64::MAX } else { limit };
    let mut out = Vec::new();
    let reader = lzma_rust2::LzmaReader::new_with_props(&data[4 + props_len..], size, props[0], dict, None).map_err(|e| bad(&e))?;
    match reader.take(limit).read_to_end(&mut out) {
        Err(e) if e.kind() != io::ErrorKind::UnexpectedEof => Err(bad(&e)),
        _ => Ok(out),
    }
}

/// What [`deflate`] made, back again; none: it is no such thing, or more than
/// `most` bytes.
pub fn inflate(data: &[u8], most: usize) -> Option<Vec<u8>> {
    miniz_oxide::inflate::decompress_to_vec_with_limit(data, most).ok()
}

/// Raw deflate at zlib's default level (6).
pub fn deflate(data: &[u8]) -> Vec<u8> {
    miniz_oxide::deflate::compress_to_vec(data, 6)
}

// ---------------------------------------------------------------------------
// Writer
// ---------------------------------------------------------------------------

/// A ZIP timestamp, `(year, month, day, hour, minute, second)`.
pub type DateTime = (u16, u8, u8, u8, u8, u8);

/// Convert a Unix time (seconds, UTC) to a ZIP timestamp.
pub fn date_time_from_unix(secs: i64) -> DateTime {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // Civil-from-days (Howard Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (
        y.clamp(1980, 2107) as u16,
        m as u8,
        d as u8,
        (rem / 3600) as u8,
        ((rem / 60) % 60) as u8,
        (rem % 60) as u8,
    )
}

fn dos_date_time(dt: DateTime) -> (u16, u16) {
    let (y, mo, d, h, mi, s) = dt;
    let date = ((y.saturating_sub(1980)) << 9) | ((mo as u16) << 5) | d as u16;
    let time = ((h as u16) << 11) | ((mi as u16) << 5) | (s as u16 / 2);
    (date, time)
}

struct Written {
    raw_name: Vec<u8>,
    flags: u16,
    method: u16,
    crc: u32,
    csize: u32,
    size: u32,
    offset: u32,
    date: u16,
    time: u16,
    external_attr: u32,
}

/// Writes an archive the way `zipfile.ZipFile(f, "w", compression)` and
/// `writestr` do.
pub struct ZipWriter<W: Write> {
    out: W,
    offset: u64,
    written: Vec<Written>,
    /// The timestamp stamped on members added from now on. Defaults to the
    /// current UTC time (Python uses local time).
    pub date_time: DateTime,
    /// The archive's comment: that it is a version-4 `.fiopak`
    /// (`asset_archive::MARK`), unless changed.
    pub comment: Vec<u8>,
}

impl<W: Write> ZipWriter<W> {
    pub fn new(out: W) -> Self {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(315_532_800);
        ZipWriter { out, offset: 0, written: Vec::new(), date_time: date_time_from_unix(now), comment: crate::asset_archive::MARK.into() }
    }

    /// `writestr(name, data)` with `method` (`STORED` or `DEFLATED`).
    pub fn add(&mut self, name: &str, data: &[u8], method: u16) -> Result<(), ZipError> {
        let payload = match method {
            STORED => data.to_vec(),
            DEFLATED => deflate(data),
            _ => return Err(ZipError::Write("unsupported compression method".into())),
        };
        self.add_compressed(name, &payload, crc32::crc32(data), data.len() as u64, method)
    }

    /// Add a member already compressed (or not: [`STORED`]): `crc` and
    /// `size` are of its data.
    pub fn add_compressed(&mut self, name: &str, payload: &[u8], crc: u32, size: u64, method: u16) -> Result<(), ZipError> {
        let raw_name = name.as_bytes().to_vec();
        let flags = if name.is_ascii() { 0u16 } else { MASK_UTF_FILENAME };
        if raw_name.len() > 0xFFFF {
            return Err(ZipError::Write("member name too long".into()));
        }
        let too_big = |v: u64| v >= 0xFFFF_FFFF;
        if too_big(size) || too_big(payload.len() as u64) || too_big(self.offset) {
            return Err(ZipError::Write("archive would need ZIP64, which this writer does not write".into()));
        }
        let (date, time) = dos_date_time(self.date_time);
        let is_dir = name.ends_with('/');
        let external_attr = if is_dir { (0o40775u32 << 16) | 0x10 } else { 0o600u32 << 16 };
        let mut h = Vec::with_capacity(SIZE_LOCAL + raw_name.len());
        h.extend_from_slice(SIG_LOCAL);
        h.extend_from_slice(&20u16.to_le_bytes()); // extract version
        h.extend_from_slice(&flags.to_le_bytes());
        h.extend_from_slice(&method.to_le_bytes());
        h.extend_from_slice(&time.to_le_bytes());
        h.extend_from_slice(&date.to_le_bytes());
        h.extend_from_slice(&crc.to_le_bytes());
        h.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        h.extend_from_slice(&(size as u32).to_le_bytes());
        h.extend_from_slice(&(raw_name.len() as u16).to_le_bytes());
        h.extend_from_slice(&0u16.to_le_bytes());
        h.extend_from_slice(&raw_name);
        self.out.write_all(&h)?;
        self.out.write_all(payload)?;
        self.written.push(Written {
            raw_name,
            flags,
            method,
            crc,
            csize: payload.len() as u32,
            size: size as u32,
            offset: self.offset as u32,
            date,
            time,
            external_attr,
        });
        self.offset += (h.len() + payload.len()) as u64;
        Ok(())
    }

    /// Write the central directory and end record; returns the sink.
    pub fn finish(mut self) -> Result<W, ZipError> {
        let start = self.offset;
        let mut cd = Vec::new();
        for w in &self.written {
            cd.extend_from_slice(SIG_CENTRAL);
            cd.extend_from_slice(&(20u16 | (3 << 8)).to_le_bytes()); // made by: 2.0, Unix
            cd.extend_from_slice(&20u16.to_le_bytes());
            cd.extend_from_slice(&w.flags.to_le_bytes());
            cd.extend_from_slice(&w.method.to_le_bytes());
            cd.extend_from_slice(&w.time.to_le_bytes());
            cd.extend_from_slice(&w.date.to_le_bytes());
            cd.extend_from_slice(&w.crc.to_le_bytes());
            cd.extend_from_slice(&w.csize.to_le_bytes());
            cd.extend_from_slice(&w.size.to_le_bytes());
            cd.extend_from_slice(&(w.raw_name.len() as u16).to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes()); // extra
            cd.extend_from_slice(&0u16.to_le_bytes()); // comment
            cd.extend_from_slice(&0u16.to_le_bytes()); // disk
            cd.extend_from_slice(&0u16.to_le_bytes()); // internal attr
            cd.extend_from_slice(&w.external_attr.to_le_bytes());
            cd.extend_from_slice(&w.offset.to_le_bytes());
            cd.extend_from_slice(&w.raw_name);
        }
        if self.written.len() > 0xFFFF || start + cd.len() as u64 >= 0xFFFF_FFFF {
            return Err(ZipError::Write("archive would need ZIP64, which this writer does not write".into()));
        }
        let n = self.written.len() as u16;
        let mut end = Vec::with_capacity(SIZE_EOCD);
        end.extend_from_slice(SIG_EOCD);
        end.extend_from_slice(&0u16.to_le_bytes());
        end.extend_from_slice(&0u16.to_le_bytes());
        end.extend_from_slice(&n.to_le_bytes());
        end.extend_from_slice(&n.to_le_bytes());
        end.extend_from_slice(&(cd.len() as u32).to_le_bytes());
        end.extend_from_slice(&(start as u32).to_le_bytes());
        let comment = &self.comment[..self.comment.len().min(0xFFFF)];
        end.extend_from_slice(&(comment.len() as u16).to_le_bytes());
        end.extend_from_slice(comment);
        self.out.write_all(&cd)?;
        self.out.write_all(&end)?;
        self.out.flush()?;
        Ok(self.out)
    }
}

/// Build an archive in memory from `(name, data, method)` triples.
pub fn build(entries: &[(&str, &[u8], u16)]) -> Result<Vec<u8>, ZipError> {
    let mut w = ZipWriter::new(Vec::new());
    for (name, data, method) in entries {
        w.add(name, data, *method)?;
    }
    w.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_stored_and_deflated() {
        let big: Vec<u8> = (0..100_000u32).map(|i| (i % 251) as u8).collect();
        let blob = build(&[
            ("a.txt", b"hello", STORED),
            ("dir/b.bin", &big, DEFLATED),
            ("caf\u{e9}.txt", b"x", DEFLATED),
        ])
        .unwrap();
        let mut z = ZipArchive::from_bytes(blob).unwrap();
        let names: Vec<&str> = z.names().collect();
        assert_eq!(names, ["a.txt", "dir/b.bin", "caf\u{e9}.txt"]);
        assert_eq!(z.read("a.txt").unwrap(), b"hello");
        assert_eq!(z.read("dir/b.bin").unwrap(), big);
        assert_eq!(z.read("caf\u{e9}.txt").unwrap(), b"x");
        assert!(z.entry("dir/b.bin").unwrap().compressed_size < big.len() as u64);
    }

    #[test]
    fn crc_mismatch_is_bad_zip() {
        let mut blob = build(&[("a.txt", b"hello", STORED)]).unwrap();
        // Corrupt the payload (after the 30-byte header + 5-byte name).
        blob[35] ^= 0xFF;
        let mut z = ZipArchive::from_bytes(blob).unwrap();
        match z.read("a.txt") {
            Err(ZipError::BadZip(m)) => assert_eq!(m, "Bad CRC-32 for file 'a.txt'"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn not_a_zip() {
        assert!(matches!(
            ZipArchive::from_bytes(b"this is not a zip".to_vec()),
            Err(ZipError::BadZip(m)) if m == "File is not a zip file"
        ));
    }

    #[test]
    fn prepended_data_and_comment_are_allowed() {
        let mut w = ZipWriter::new(Vec::new());
        w.comment.clear();
        w.add("a.txt", b"hello", DEFLATED).unwrap();
        let blob = w.finish().unwrap();
        let mut with = b"#!/bin/sh prefix\n".to_vec();
        with.extend_from_slice(&blob);
        // Add an archive comment.
        let n = with.len();
        with[n - 2] = 3;
        with.extend_from_slice(b"abc");
        let mut z = ZipArchive::from_bytes(with).unwrap();
        assert_eq!(z.comment, b"abc");
        assert_eq!(z.read("a.txt").unwrap(), b"hello");
    }

    #[test]
    fn duplicate_names_resolve_to_the_last() {
        let blob = build(&[("a", b"1", STORED), ("a", b"2", STORED)]).unwrap();
        let mut z = ZipArchive::from_bytes(blob).unwrap();
        assert_eq!(z.names().count(), 2);
        assert_eq!(z.read("a").unwrap(), b"2");
    }

    #[test]
    fn declared_size_truncates_output() {
        // As zipfile: at most file_size bytes come out; CRC is over them.
        let blob = build(&[("a", b"X", STORED)]).unwrap();
        let mut z = ZipArchive::from_bytes(blob).unwrap();
        z.entry_mut("a").unwrap().file_size = 100 * 1024 * 1024;
        assert_eq!(z.read("a").unwrap(), b"X");
    }

    #[test]
    fn cp437_names() {
        assert_eq!(decode_cp437(&[b'a', 0x82, 0xE1]), "a\u{e9}\u{df}");
    }

    #[test]
    fn dates() {
        assert_eq!(date_time_from_unix(0), (1980, 1, 1, 0, 0, 0));
        assert_eq!(date_time_from_unix(1_700_000_000), (2023, 11, 14, 22, 13, 20));
    }
}
