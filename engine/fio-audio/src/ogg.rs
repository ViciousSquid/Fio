//! Ogg Vorbis, as SDL_mixer plays it: every stream of a chained file after
//! the last, up to the first page that is damaged or missing. The packets
//! are decoded by `lewton`; the file round them is read here.
//!
//! A sound may come from a stranger, and `lewton` believes what a file says
//! of itself: a few bytes of header can ask it for gigabytes, or for an
//! index past the end of a table. So the headers are read here first
//! ([`Head::read`]), and only those that lewton can hold to are given to it.

use std::panic::{catch_unwind, AssertUnwindSafe};

use lewton::audio::{read_audio_packet_generic, PreviousWindowRight};
use lewton::header::{read_header_ident, read_header_setup};

use crate::decode::{sensible, to_stereo, LONGEST, MIX_RATE};
use crate::resample::resample_stereo;

/// The most numbers one stream's codebooks may hold (libvorbis' own hold up
/// to some 100,000), and all of a file's; and the most streams in a chain.
const MOST_VALUES: u64 = 1 << 20;
const MOST_IN_ALL: u64 = 1 << 23;
const MOST_LINKS: usize = 256;

/// The most frames: [`LONGEST`] at 48 kHz. (Silence takes a byte or two a
/// packet, so the file's own size does not hold it back.)
const MOST_FRAMES: u64 = LONGEST * 48_000;

/// The channels in SDL's order (front left, front right, centre, bass, then
/// back and side), for 1 to 8 of them in Vorbis' order.
const ORDER: [&[usize]; 8] = [
    &[0],
    &[0, 1],
    &[0, 2, 1],
    &[0, 1, 2, 3],
    &[0, 2, 1, 3, 4],
    &[0, 2, 1, 5, 3, 4],
    &[0, 2, 1, 6, 5, 3, 4],
    &[0, 2, 1, 7, 5, 6, 3, 4],
];

fn broken() -> String {
    "the Ogg Vorbis file is damaged".into()
}

/// A page's checksum (polynomial 04C11DB7).
pub fn checksum(page: &[u8]) -> u32 {
    const TABLE: [u32; 256] = {
        let mut t = [0u32; 256];
        let mut i = 0;
        while i < 256 {
            let mut r = (i as u32) << 24;
            let mut k = 0;
            while k < 8 {
                r = if r >> 31 == 1 {
                    (r << 1) ^ 0x04C1_1DB7
                } else {
                    r << 1
                };
                k += 1;
            }
            t[i] = r;
            i += 1;
        }
        t
    };
    // (Its own four bytes count as zeros.)
    let own = 22..26;
    let bytes = page
        .iter()
        .enumerate()
        .map(|(i, &b)| if own.contains(&i) { 0 } else { b });
    bytes.fold(0, |c, b| (c << 8) ^ TABLE[((c >> 24) as u8 ^ b) as usize])
}

struct Page<'a> {
    continued: bool,
    first: bool,
    last: bool,
    /// The frames of the stream up to the end of this page.
    granule: u64,
    serial: u32,
    /// The lengths its body is cut in: under 255 ends a packet.
    lacing: &'a [u8],
    body: &'a [u8],
}

/// The page at the start of `bytes`, whole and undamaged, and its size.
fn page(bytes: &[u8]) -> Option<(Page<'_>, usize)> {
    let head = bytes.get(..27)?;
    if &head[..4] != b"OggS" || head[4] != 0 {
        return None;
    }
    let u32_at = |at: usize| u32::from_le_bytes(head[at..at + 4].try_into().unwrap());
    let lacing = bytes.get(27..27 + head[26] as usize)?;
    let from = 27 + lacing.len();
    let to = from + lacing.iter().map(|&n| n as usize).sum::<usize>();
    let body = bytes.get(from..to)?;
    if checksum(&bytes[..to]) != u32_at(22) {
        return None;
    }
    let page = Page {
        continued: head[5] & 1 != 0,
        first: head[5] & 2 != 0,
        last: head[5] & 4 != 0,
        granule: u64::from(u32_at(6)) | u64::from(u32_at(10)) << 32,
        serial: u32_at(14),
        lacing,
        body,
    };
    Some((page, to))
}

/// One stream of a file: its packets, one after another.
struct Link {
    serial: u32,
    data: Vec<u8>,
    /// Where in `data` each packet ends.
    ends: Vec<usize>,
    /// (packets ended by then, granule, the stream's last) of each page.
    pages: Vec<(usize, u64, bool)>,
}

impl Link {
    fn packet(&self, k: usize) -> &[u8] {
        let Some(&to) = self.ends.get(k) else {
            return &[];
        };
        &self.data[if k == 0 { 0 } else { self.ends[k - 1] }..to]
    }
}

/// `each` of the Vorbis streams in `bytes`, one at a time, in order.
fn links(bytes: &[u8], mut each: impl FnMut(&Link) -> Result<(), String>) -> Result<(), String> {
    let mut link: Option<Link> = None;
    let (mut at, mut n) = (0, 0);
    while let Some((p, size)) = bytes.get(at..).and_then(page) {
        at += size;
        if p.first && p.body.starts_with(b"\x01vorbis") {
            // (One that begins beside another is not listened to.)
            if link
                .as_ref()
                .is_some_and(|l| l.serial != p.serial && l.ends.len() > 3)
            {
                each(&link.take().unwrap())?;
                n += 1;
                if n == MOST_LINKS {
                    return Err("the Ogg file has too many streams".into());
                }
            }
            if link.is_none() {
                link = Some(Link {
                    serial: p.serial,
                    data: Vec::new(),
                    ends: Vec::new(),
                    pages: Vec::new(),
                });
            } else if link.as_ref().is_some_and(|l| l.serial == p.serial) {
                break;
            }
        }
        let Some(l) = link.as_mut().filter(|l| l.serial == p.serial) else {
            continue;
        };
        // A page is missing: a packet goes on that never began, or stops short.
        if p.continued != (l.data.len() > l.ends.last().copied().unwrap_or(0)) {
            break;
        }
        let mut from = 0;
        for &size in p.lacing {
            l.data
                .extend_from_slice(&p.body[from..from + size as usize]);
            from += size as usize;
            if size < 255 {
                l.ends.push(l.data.len());
            }
        }
        l.pages.push((l.ends.len(), p.granule, p.last));
    }
    match link {
        Some(l) => each(&l),
        None if n > 0 => Ok(()),
        None if bytes[..bytes.len().min(512)]
            .windows(8)
            .any(|w| w == b"OpusHead") =>
        {
            Err("Opus is not supported, only Ogg Vorbis".into())
        }
        None => Err("no Vorbis sound in the Ogg file".into()),
    }
}

/// Bits, the lowest of each byte first.
struct Bits<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    /// The next `n` (at most 32) as a number.
    fn take(&mut self, n: u32) -> Result<u32, String> {
        let mut v = 0u64;
        let mut got = 0;
        while got < n {
            let byte = *self.bytes.get(self.at / 8).ok_or_else(broken)?;
            let skip = (self.at % 8) as u32;
            v |= u64::from(byte >> skip) << got;
            let took = (8 - skip).min(n - got);
            got += took;
            self.at += took as usize;
        }
        Ok((v & ((1u64 << n) - 1)) as u32)
    }

    fn flag(&mut self) -> Result<bool, String> {
        Ok(self.take(1)? == 1)
    }
}

/// How many bits `v` takes (the format's `ilog`).
fn ilog(v: u32) -> u32 {
    32 - v.leading_zeros()
}

struct Book {
    dimensions: u32,
    /// It has a codeword; it has values.
    used: bool,
    valued: bool,
}

/// What a stream says of itself.
struct Head {
    rate: u32,
    /// The sizes of its short and long blocks.
    blocks: [u32; 2],
    /// Whether each mode is of long blocks.
    modes: Vec<bool>,
}

impl Head {
    /// The headers of `link`, if all that they ask for can be done, with
    /// at most `values` numbers in their codebooks, which are taken from it.
    fn read(link: &Link, values: &mut u64) -> Result<Head, String> {
        let (ident, comment, setup) = (link.packet(0), link.packet(1), link.packet(2));
        if ident.len() < 30
            || !comment.starts_with(b"\x03vorbis")
            || !setup.starts_with(b"\x05vorbis")
        {
            return Err(broken());
        }
        let channels = ident[11] as usize;
        let rate = u32::from_le_bytes(ident[12..16].try_into().unwrap());
        let (short, long) = (ident[28] & 15, ident[28] >> 4);
        if short < 6 || long > 13 || short > long || channels == 0 {
            return Err(broken());
        }
        // (lewton counts a block of all channels in 16 bits.)
        if channels > ORDER.len() || channels << long > usize::from(u16::MAX) {
            return Err(format!(
                "Ogg Vorbis of {channels} channels is not supported"
            ));
        }
        let mut b = Bits {
            bytes: &setup[7..],
            at: 0,
        };
        let mut left = MOST_VALUES.min(*values);
        let had = left;
        let mut books = Vec::new();
        for _ in 0..b.take(8)? + 1 {
            books.push(book(&mut b, &mut left)?);
        }
        *values -= had - left;
        for _ in 0..b.take(6)? + 1 {
            b.take(16)?;
        }
        let floors = b.take(6)? + 1;
        for _ in 0..floors {
            floor(&mut b, &books)?;
        }
        let residues = b.take(6)? + 1;
        for _ in 0..residues {
            residue(&mut b, &books)?;
        }
        for _ in 0..b.take(6)? + 1 {
            mapping(&mut b, channels as u32)?;
        }
        let mut modes = Vec::new();
        for _ in 0..b.take(6)? + 1 {
            modes.push(b.flag()?);
            b.take(32)?;
            b.take(8)?;
        }
        Ok(Head {
            rate,
            blocks: [1 << short, 1 << long],
            modes,
        })
    }

    /// The frames `packet` gives once there is one before it.
    fn frames(&self, packet: &[u8]) -> Option<u32> {
        let mut b = Bits {
            bytes: packet,
            at: 0,
        };
        if b.flag().ok()? {
            return None;
        }
        let long = *self
            .modes
            .get(b.take(ilog(self.modes.len() as u32 - 1)).ok()? as usize)?;
        let [short, n] = self.blocks;
        if !long {
            return Some(short / 2);
        }
        let before = if b.flag().ok()? { 0 } else { (n - short) / 4 };
        let after = if b.flag().ok()? {
            n / 2
        } else {
            (3 * n - short) / 4
        };
        Some(after - before)
    }

    /// The frames of the whole of `link`: its last page may say that it ends
    /// before its last packet does.
    fn length(&self, link: &Link) -> u64 {
        let mut frames = 0u64;
        let mut primed = false;
        let mut begun: Option<u64> = None;
        let mut k = 3;
        for &(to, granule, last) in &link.pages {
            let any = k < to;
            while k < to {
                if let Some(n) = self.frames(link.packet(k)) {
                    frames += if primed { u64::from(n) } else { 0 };
                    primed = true;
                }
                k += 1;
            }
            if last && granule != u64::MAX {
                return frames.min(granule.saturating_sub(begun.unwrap_or(0)));
            }
            if any && granule != u64::MAX && begun.is_none() {
                begun = Some(granule.saturating_sub(frames));
            }
        }
        frames
    }
}

/// (`left`: how many more numbers there may be.)
fn book(b: &mut Bits, left: &mut u64) -> Result<Book, String> {
    if b.take(24)? != 0x56_4342 {
        return Err(broken());
    }
    let (dimensions, entries) = (b.take(16)?, b.take(24)?);
    let mut used = false;
    // (Before it is gone through: an ordered book says all in a few bytes.)
    *left = left.checked_sub(u64::from(entries)).ok_or_else(broken)?;
    if dimensions == 0 || entries == 0 {
        return Err(broken());
    }
    if b.flag()? {
        let (mut done, mut length) = (0, b.take(5)? + 1);
        while done < entries {
            let n = b.take(ilog(entries - done))?;
            done += n;
            if done > entries || length > 32 {
                return Err(broken());
            }
            length += 1;
        }
        used = true;
    } else {
        let sparse = b.flag()?;
        for _ in 0..entries {
            if !sparse || b.flag()? {
                b.take(5)?;
                used = true;
            }
        }
    }
    let lookup = b.take(4)?;
    if lookup > 2 {
        return Err(broken());
    }
    if lookup > 0 {
        let all = u64::from(entries) * u64::from(dimensions);
        *left = left.checked_sub(all).ok_or_else(broken)?;
        b.take(32)?;
        b.take(32)?;
        let bits = b.take(4)? + 1;
        b.take(1)?;
        // Kind 1 has the most values whose power `dimensions` is in `entries`.
        let fits = |v: u32| v.checked_pow(dimensions).is_some_and(|p| p <= entries);
        let n = if lookup == 2 {
            all as u32
        } else {
            (1..)
                .take_while(|&v| dimensions < 32 && fits(v))
                .last()
                .unwrap_or(1)
        };
        for _ in 0..n {
            b.take(bits)?;
        }
    }
    Ok(Book {
        dimensions,
        used,
        valued: lookup > 0,
    })
}

/// Whether there is a book `k`, with a codeword to be read.
fn readable(books: &[Book], k: u32) -> Result<&Book, String> {
    books.get(k as usize).filter(|b| b.used).ok_or_else(broken)
}

fn floor(b: &mut Bits, books: &[Book]) -> Result<(), String> {
    if b.take(16)? != 1 {
        // (Kind 0 was given up before Vorbis 1.0.)
        return Err("this old kind of Ogg Vorbis is not supported".into());
    }
    let partitions: Vec<usize> = (0..b.take(5)?)
        .map(|_| b.take(4).map(|c| c as usize))
        .collect::<Result<_, _>>()?;
    let mut sizes = Vec::new();
    for _ in 0..partitions.iter().max().map_or(0, |m| m + 1) {
        sizes.push(b.take(3)? + 1);
        let split = b.take(2)?;
        if split > 0 {
            let k = b.take(8)?;
            readable(books, k)?;
        }
        for _ in 0..1 << split {
            let k = b.take(8)?;
            if k > 0 {
                readable(books, k - 1)?;
            }
        }
    }
    b.take(2)?;
    let bits = b.take(4)?;
    for p in partitions {
        for _ in 0..sizes[p] {
            b.take(bits)?;
        }
    }
    Ok(())
}

fn residue(b: &mut Bits, books: &[Book]) -> Result<(), String> {
    let kind = b.take(16)?;
    b.take(24)?;
    b.take(24)?;
    let size = b.take(24)? + 1;
    let classes = b.take(6)? + 1;
    let class_book = b.take(8)?;
    readable(books, class_book)?;
    let mut cascade = Vec::new();
    for _ in 0..classes {
        let low = b.take(3)?;
        cascade.push(if b.flag()? {
            b.take(5)? << 3 | low
        } else {
            low
        });
    }
    for used in cascade {
        // (lewton does not read an eighth.)
        if used >> 7 != 0 {
            return Err("this kind of Ogg Vorbis is not supported".into());
        }
        for _ in 0..used.count_ones() {
            let k = b.take(8)?;
            let book = readable(books, k)?;
            if !book.valued || kind == 0 && size % book.dimensions != 0 {
                return Err(broken());
            }
        }
    }
    Ok(())
}

fn mapping(b: &mut Bits, channels: u32) -> Result<(), String> {
    b.take(16)?;
    let parts = if b.flag()? { b.take(4)? + 1 } else { 1 };
    if b.flag()? {
        for _ in 0..b.take(8)? + 1 {
            b.take(2 * ilog(channels - 1))?;
        }
    }
    b.take(2)?;
    if parts > 1 {
        b.take(4 * channels)?;
    }
    for _ in 0..parts {
        b.take(24)?;
    }
    Ok(())
}

/// The (frames, rate) of each stream in `bytes`, from its packets' own
/// sizes; Err if it is damaged from the start, or too long.
pub fn lengths(bytes: &[u8]) -> Result<Vec<(u64, u32)>, String> {
    let (mut all, mut values) = (Vec::new(), MOST_IN_ALL);
    links(bytes, |link| {
        match Head::read(link, &mut values) {
            Ok(head) => all.push((head.length(link), head.rate)),
            // (What came before it is played.)
            Err(e) if all.is_empty() => return Err(e),
            Err(_) => all.push((0, MIX_RATE)),
        }
        Ok(())
    })?;
    sensible(all.iter().copied())?;
    match all.iter().map(|(n, _)| n).sum::<u64>() {
        0 => Err("no audio in the Ogg Vorbis file".into()),
        n if n > MOST_FRAMES => Err("it is too long".into()),
        _ => Ok(all),
    }
}

/// `bytes` decoded as stereo, and its rate: the mixer's, if its streams
/// have several.
pub fn read(bytes: &[u8]) -> Result<(u32, Vec<f32>), String> {
    let all = lengths(bytes)?;
    let mut heard = all.iter().filter(|(n, _)| *n > 0);
    let first = heard.next().map_or(MIX_RATE, |(_, r)| *r);
    let one_rate = heard.all(|(_, r)| *r == first);
    let mut out = Vec::new();
    let mut each = all.iter();
    links(bytes, |link| {
        let Some(&(frames, rate)) = each.next().filter(|(n, _)| *n > 0) else {
            return Ok(());
        };
        if one_rate {
            return stream(link, frames as usize, &mut out);
        }
        let mut own = Vec::new();
        stream(link, frames as usize, &mut own)?;
        out.extend(resample_stereo(&own, rate, MIX_RATE));
        Ok(())
    })?;
    if out.is_empty() {
        return Err(broken());
    }
    Ok((if one_rate { first } else { MIX_RATE }, out))
}

/// `link` decoded to the end of `out`: `frames` of stereo at the most.
fn stream(link: &Link, frames: usize, out: &mut Vec<f32>) -> Result<(), String> {
    let from = out.len();
    // ([`Head::read`] has refused what is known to make lewton panic; should
    // there be more, the sound is lost and not the game.)
    let decoded = catch_unwind(AssertUnwindSafe(|| {
        let ident = read_header_ident(link.packet(0)).map_err(|e| e.to_string())?;
        let setup = read_header_setup(
            link.packet(2),
            ident.audio_channels,
            (ident.blocksize_0, ident.blocksize_1),
        )
        .map_err(|e| e.to_string())?;
        let order = ORDER[ident.audio_channels as usize - 1];
        let mut before = PreviousWindowRight::new();
        let mut wide = Vec::new();
        for k in 3..link.ends.len() {
            // (A packet that cannot be decoded is passed over.)
            let Ok(channels) = read_audio_packet_generic::<Vec<Vec<f32>>>(
                &ident,
                &setup,
                link.packet(k),
                &mut before,
            ) else {
                continue;
            };
            wide.clear();
            for i in 0..channels[0].len() {
                wide.extend(order.iter().map(|&c| channels[c][i]).map(|v| {
                    if v.is_finite() {
                        v
                    } else {
                        0.0
                    }
                }));
            }
            out.extend(to_stereo(&wide, order.len()));
            if out.len() - from >= frames * 2 {
                break;
            }
        }
        Ok(())
    }));
    out.truncate(from + frames * 2);
    decoded.unwrap_or_else(|_| Err(broken()))
}
