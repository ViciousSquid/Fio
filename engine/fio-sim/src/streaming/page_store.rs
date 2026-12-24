//! The file a streamed map's parked records are kept in while Play has them
//! out of memory, and the thread that writes and reads it
//! (`crate::paging` decides what goes and when it comes back).
//!
//! * **What it is.** One file a session, made when Play starts and gone
//!   when it stops: nothing else ever reads it, so there is no staleness to
//!   detect, nothing to clean up and no size that builds up between runs. On
//!   Unix its name is removed as soon as it is open (a crash leaves
//!   nothing); on Windows it is opened for this process alone and deleted by
//!   the system on close.
//! * **Layout.** Records appended back to back, each on its own: a tagged
//!   binary form of the record, its place in the write log and (a thing) its
//!   layout. Keys are numbers into a table held in memory. Where each record
//!   is, its length and a 64-bit checksum are held in memory too, sixteen
//!   bytes and a map entry an object. A record that has not changed since it
//!   was last written is not written again; a changed one is appended, and
//!   when more than half the file (and [`COMPACT_MIN`]) is dead it is
//!   copied to a fresh one.
//! * **Failure.** A record is let go of in memory only once it is written.
//!   When a write fails (a full disk), that record and every later one stay
//!   in memory, encoded, and the session is told ([`Reply::Failed`]). A
//!   record that does not read back whole answers `None`.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::Duration;

use fio_json::{Key, Map, Value};
use fio_world::fasthash::FastMap;
use fio_world::ObjectRef;

use crate::writes::{KeyWrite, ObjectWrites};

/// The thread gives freed memory back when it has had nothing to do for
/// this long, and has written this much since it last did.
const QUIET: Duration = Duration::from_millis(500);
const TRIM_AFTER: u64 = 2 << 20;

/// Dead bytes below which the file is never compacted.
pub const COMPACT_MIN: u64 = 32 << 20;
/// Records read together when no more than this lies between them.
const READ_GAP: u64 = 32 << 10;
/// Records from which a batch is decoded on several cores.
const DECODE_PARALLEL_MIN: usize = 256;

/// One object as it is away.
#[derive(Clone, Debug)]
pub(crate) struct Paged {
    /// A brush's record, or a thing's properties: as they stand, parked.
    pub rec: Map,
    /// A thing's `ThingStore::shape`.
    pub shape: Option<Map>,
    /// Its entry in the session's write log.
    pub writes: Option<ObjectWrites>,
}

/// How a store is made ([`crate::paging`]'s options pass it on). The last
/// three are for tests: a slow disk, a full one, a damaged one.
#[derive(Clone, Debug, Default)]
pub struct StoreOptions {
    /// The folder the file is made in.
    pub dir: PathBuf,
    /// Waited before each batch is read.
    pub read_delay: Duration,
    /// Writes past this many bytes fail.
    pub full_at: Option<u64>,
    /// Every so-manieth record written is damaged on the disk.
    pub damage_every: Option<u64>,
}

pub(crate) enum Request {
    Put(Vec<(ObjectRef, Paged)>),
    /// Objects, each with the number its answer is to carry.
    Get(Vec<(ObjectRef, u32)>),
}

pub(crate) enum Reply {
    Got(Vec<(ObjectRef, u32, Option<Paged>)>),
    /// The disk takes no more (once).
    Failed(String),
}

/// What the store has done, for measurements and the profiler.
#[derive(Debug, Default)]
pub struct StoreStats {
    pub written: AtomicU64,
    pub read: AtomicU64,
    pub file: AtomicU64,
    /// Requests sent and not finished.
    pub pending: AtomicU64,
}

/// The session's end of the store. Dropped, the thread ends and the file
/// goes.
#[derive(Debug)]
pub(crate) struct PageStore {
    tx: Option<Sender<Request>>,
    rx: Receiver<Reply>,
    thread: Option<std::thread::JoinHandle<()>>,
    pub stats: Arc<StoreStats>,
}

impl PageStore {
    pub fn new(options: &StoreOptions) -> io::Result<PageStore> {
        let file = scratch_file(&options.dir)?;
        let (tx, requests) = std::sync::mpsc::channel();
        let (replies, rx) = std::sync::mpsc::channel();
        let stats = Arc::new(StoreStats::default());
        let mut worker = Worker {
            file,
            options: options.clone(),
            places: FastMap::default(),
            keys: Keys::default(),
            end: 0,
            dead: 0,
            count: 0,
            failed: false,
            stats: stats.clone(),
        };
        let thread = std::thread::Builder::new()
            .name("fio-paging".into())
            .spawn(move || {
                // Bytes written since freed memory was last given back.
                let mut out = 0;
                loop {
                    let request = match requests.recv_timeout(QUIET) {
                        Ok(r) => r,
                        Err(RecvTimeoutError::Disconnected) => break,
                        Err(RecvTimeoutError::Timeout) => {
                            if out >= TRIM_AFTER {
                                give_back();
                                out = 0;
                            }
                            continue;
                        }
                    };
                    let before = worker.end;
                    let reply = match request {
                        Request::Put(batch) => worker.put(batch).map(Reply::Failed),
                        Request::Get(batch) => Some(Reply::Got(worker.get(&batch))),
                    };
                    out += worker.end.saturating_sub(before);
                    worker.stats.pending.fetch_sub(1, Ordering::Release);
                    if reply.is_some_and(|r| replies.send(r).is_err()) {
                        break;
                    }
                }
            })?;
        Ok(PageStore {
            tx: Some(tx),
            rx,
            thread: Some(thread),
            stats,
        })
    }

    pub fn send(&self, request: Request) {
        self.stats.pending.fetch_add(1, Ordering::Release);
        if let Some(tx) = &self.tx {
            tx.send(request)
                .expect("the paging thread runs while its session does");
        }
    }

    /// What has come back, without waiting.
    pub fn poll(&self) -> Option<Reply> {
        self.rx.try_recv().ok()
    }

    /// The next answer, waited for.
    pub fn wait(&self) -> Reply {
        self.rx
            .recv()
            .expect("the paging thread runs while its session does")
    }

    /// Whether every request sent has been worked off.
    pub fn idle(&self) -> bool {
        self.stats.pending.load(Ordering::Acquire) == 0
    }
}

impl Drop for PageStore {
    fn drop(&mut self) {
        self.tx = None;
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Hand the pages of what was freed back to the system. glibc keeps them
/// for the process otherwise (tens of thousands of small records lie in its
/// heap); other systems' allocators return them by themselves, in time.
fn give_back() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        fio_prof::scope!("give memory back");
        extern "C" {
            fn malloc_trim(pad: usize) -> std::ffi::c_int;
        }
        // SAFETY: glibc's own function; callable from any thread.
        unsafe { malloc_trim(0) };
    }
}

/// A new file in `dir` that nobody else can open by its name and that goes
/// with its handle.
fn scratch_file(dir: &Path) -> io::Result<File> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    std::fs::create_dir_all(dir)?;
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let path = dir.join(format!("play-{}-{n}.pages", std::process::id()));
    let mut open = File::options();
    open.read(true).write(true).create(true).truncate(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_DELETE_ON_CLOSE: u32 = 0x0400_0000;
        open.share_mode(0).custom_flags(FILE_FLAG_DELETE_ON_CLOSE);
    }
    let file = open.open(&path)?;
    #[cfg(not(windows))]
    std::fs::remove_file(&path)?;
    Ok(file)
}

/// Where a record is.
enum Place {
    Disk {
        at: u64,
        len: u32,
        sum: u64,
    },
    /// It could not be written.
    Memory(Vec<u8>),
}

struct Worker {
    file: File,
    options: StoreOptions,
    places: FastMap<ObjectRef, Place>,
    keys: Keys,
    /// Where the next record goes, and how many bytes before it are of
    /// records written again since.
    end: u64,
    dead: u64,
    count: u64,
    failed: bool,
    stats: Arc<StoreStats>,
}

impl Worker {
    /// Write `batch`; the message when the disk refuses for the first time.
    fn put(&mut self, batch: Vec<(ObjectRef, Paged)>) -> Option<String> {
        let mut out = Vec::new();
        let mut placed: Vec<(ObjectRef, usize, u32, u64)> = Vec::with_capacity(batch.len());
        for (o, paged) in &batch {
            let from = out.len();
            encode(&mut out, paged, &mut self.keys);
            let sum = checksum(&out[from..]);
            let len = (out.len() - from) as u32;
            let same = matches!(self.places.get(o), Some(&Place::Disk { len: l, sum: s, .. }) if l == len && s == sum);
            if same {
                out.truncate(from);
            } else {
                placed.push((*o, from, len, sum));
            }
        }
        drop(batch);
        if out.is_empty() {
            return None;
        }
        let written = if self.failed {
            Err(io::ErrorKind::StorageFull.into())
        } else {
            self.append(&out, &placed)
        };
        let mut message = None;
        for &(o, from, len, sum) in &placed {
            let place = match written {
                Ok(at) => Place::Disk {
                    at: at + from as u64,
                    len,
                    sum,
                },
                Err(_) => Place::Memory(out[from..from + len as usize].to_vec()),
            };
            if let Some(Place::Disk { len, .. }) = self.places.insert(o, place) {
                self.dead += u64::from(len);
            }
        }
        match written {
            Ok(_) => self.compact(),
            Err(e) if !self.failed => {
                self.failed = true;
                message = Some(e.to_string());
            }
            Err(_) => {}
        }
        message
    }

    fn append(&mut self, bytes: &[u8], placed: &[(ObjectRef, usize, u32, u64)]) -> io::Result<u64> {
        let at = self.end;
        if self
            .options
            .full_at
            .is_some_and(|full| at + bytes.len() as u64 > full)
        {
            return Err(io::ErrorKind::StorageFull.into());
        }
        let mut damaged;
        let mut bytes = bytes;
        if let Some(every) = self.options.damage_every {
            damaged = bytes.to_vec();
            for &(_, from, len, _) in placed {
                self.count += 1;
                if self.count % every == 0 {
                    damaged[from + len as usize / 2] ^= 0x10;
                }
            }
            bytes = &damaged;
        }
        self.file.seek(SeekFrom::Start(at))?;
        self.file.write_all(bytes)?;
        self.end = at + bytes.len() as u64;
        self.stats
            .written
            .fetch_add(bytes.len() as u64, Ordering::Relaxed);
        self.stats.file.store(self.end, Ordering::Relaxed);
        Ok(at)
    }

    fn read_at(file: &mut File, at: u64, len: usize) -> io::Result<Vec<u8>> {
        let mut bytes = vec![0; len];
        file.seek(SeekFrom::Start(at))?;
        file.read_exact(&mut bytes)?;
        Ok(bytes)
    }

    fn get(&mut self, asked: &[(ObjectRef, u32)]) -> Vec<(ObjectRef, u32, Option<Paged>)> {
        if !self.options.read_delay.is_zero() {
            std::thread::sleep(self.options.read_delay);
        }
        // In file order, neighbours read together.
        let mut order: Vec<(u64, usize, u32, u64)> = Vec::with_capacity(asked.len());
        for (i, (o, _)) in asked.iter().enumerate() {
            if let Some(&Place::Disk { at, len, sum }) = self.places.get(o) {
                order.push((at, i, len, sum));
            }
        }
        order.sort_unstable();
        let mut spans: Vec<(Option<Vec<u8>>, u64)> = Vec::new();
        // By request: the span, the offset in it, the length, the checksum.
        let mut found: Vec<Option<(usize, usize, usize, u64)>> = vec![None; asked.len()];
        let mut k = 0;
        while k < order.len() {
            let from = order[k].0;
            let mut to = from + u64::from(order[k].2);
            let first = k;
            k += 1;
            while k < order.len() && order[k].0 <= to + READ_GAP {
                to = to.max(order[k].0 + u64::from(order[k].2));
                k += 1;
            }
            let bytes = Self::read_at(&mut self.file, from, (to - from) as usize).ok();
            self.stats.read.fetch_add(to - from, Ordering::Relaxed);
            for &(at, i, len, sum) in &order[first..k] {
                found[i] = Some((spans.len(), (at - from) as usize, len as usize, sum));
            }
            spans.push((bytes, from));
        }
        let (keys, places) = (&self.keys, &self.places);
        fio_par::background(|| {
            fio_par::map_range(asked.len(), DECODE_PARALLEL_MIN, |i| {
                let (o, tag) = asked[i];
                let paged = match (found[i], places.get(&o)) {
                    (Some((span, at, len, sum)), _) => spans[span].0.as_ref().and_then(|bytes| {
                        let bytes = &bytes[at..at + len];
                        (checksum(bytes) == sum)
                            .then(|| decode(bytes, keys))
                            .flatten()
                    }),
                    (None, Some(Place::Memory(bytes))) => decode(bytes, keys),
                    _ => None,
                };
                (o, tag, paged)
            })
        })
    }

    /// Copy what is live to a fresh file once most of this one is not. A
    /// failure leaves this one in use.
    fn compact(&mut self) {
        if self.dead < COMPACT_MIN || self.dead * 2 < self.end {
            return;
        }
        let mut live: Vec<(u64, u32, ObjectRef)> = self
            .places
            .iter()
            .filter_map(|(o, p)| match p {
                Place::Disk { at, len, .. } => Some((*at, *len, *o)),
                Place::Memory(_) => None,
            })
            .collect();
        live.sort_unstable_by_key(|l| l.0);
        let copy = |from: &mut File| -> io::Result<(File, Vec<u64>, u64)> {
            let mut to = scratch_file(&self.options.dir)?;
            let (mut at, mut moved) = (0, Vec::with_capacity(live.len()));
            let mut buffer = Vec::new();
            for &(old, len, _) in &live {
                moved.push(at + buffer.len() as u64);
                buffer.extend(Self::read_at(from, old, len as usize)?);
                if buffer.len() > 1 << 20 {
                    to.write_all(&buffer)?;
                    at += buffer.len() as u64;
                    buffer.clear();
                }
            }
            to.write_all(&buffer)?;
            Ok((to, moved, at + buffer.len() as u64))
        };
        if let Ok((file, moved, end)) = copy(&mut self.file) {
            for ((_, _, o), new) in live.iter().zip(moved) {
                if let Some(Place::Disk { at, .. }) = self.places.get_mut(o) {
                    *at = new;
                }
            }
            self.file = file;
            self.end = end;
            self.dead = 0;
            self.stats.file.store(end, Ordering::Relaxed);
        }
    }
}

/// A checksum any one changed bit changes: each step is one-to-one in the
/// state and in the word.
fn checksum(bytes: &[u8]) -> u64 {
    let mut h = 0x9e37_79b9_7f4a_7c15 ^ bytes.len() as u64;
    let mut step = |w: u64| {
        h = (h ^ w).wrapping_mul(0xff51_afd7_ed55_8ccd);
        h ^= h >> 32;
    };
    let mut words = bytes.chunks_exact(8);
    for w in &mut words {
        step(u64::from_le_bytes(w.try_into().expect("8 bytes")));
    }
    let mut last = [0u8; 8];
    last[..words.remainder().len()].copy_from_slice(words.remainder());
    step(u64::from_le_bytes(last));
    h
}

/// The keys met so far, each a number.
#[derive(Default)]
struct Keys {
    list: Vec<Key>,
    numbers: std::collections::HashMap<Key, u32>,
}

impl Keys {
    fn number(&mut self, k: &Key) -> u64 {
        if let Some(&n) = self.numbers.get(k) {
            return u64::from(n);
        }
        let n = self.list.len() as u32;
        self.list.push(k.clone());
        self.numbers.insert(k.clone(), n);
        u64::from(n)
    }
}

const NULL: u8 = 0;
const FALSE: u8 = 1;
const TRUE: u8 = 2;
const INT: u8 = 3;
const BIG: u8 = 4;
const FLOAT: u8 = 5;
const STR: u8 = 6;
const ARRAY: u8 = 7;
const OBJECT: u8 = 8;
/// No value: a key that was not there.
const ABSENT: u8 = 9;

fn put_number(out: &mut Vec<u8>, mut n: u64) {
    while n >= 0x80 {
        out.push(n as u8 | 0x80);
        n >>= 7;
    }
    out.push(n as u8);
}

fn put_text(out: &mut Vec<u8>, s: &str) {
    put_number(out, s.len() as u64);
    out.extend_from_slice(s.as_bytes());
}

fn put_value(out: &mut Vec<u8>, v: &Value, keys: &mut Keys) {
    match v {
        Value::Null => out.push(NULL),
        Value::Bool(b) => out.push(if *b { TRUE } else { FALSE }),
        Value::Int(i) => {
            out.push(INT);
            put_number(out, ((i << 1) ^ (i >> 63)) as u64);
        }
        Value::BigInt(s) => {
            out.push(BIG);
            put_text(out, s);
        }
        Value::Float(f) => {
            out.push(FLOAT);
            out.extend_from_slice(&f.to_bits().to_le_bytes());
        }
        Value::Str(s) => {
            out.push(STR);
            put_text(out, s);
        }
        Value::Array(a) => {
            out.push(ARRAY);
            put_number(out, a.len() as u64);
            for v in a {
                put_value(out, v, keys);
            }
        }
        Value::Object(m) => {
            out.push(OBJECT);
            put_map(out, m, keys);
        }
    }
}

fn put_map(out: &mut Vec<u8>, m: &Map, keys: &mut Keys) {
    put_number(out, m.len() as u64);
    for (k, v) in m.iter() {
        put_number(out, keys.number(k));
        put_value(out, v, keys);
    }
}

fn put_option(out: &mut Vec<u8>, v: &Option<Value>, keys: &mut Keys) {
    match v {
        Some(v) => put_value(out, v, keys),
        None => out.push(ABSENT),
    }
}

fn encode(out: &mut Vec<u8>, p: &Paged, keys: &mut Keys) {
    out.push(u8::from(p.shape.is_some()) | u8::from(p.writes.is_some()) << 1);
    put_map(out, &p.rec, keys);
    if let Some(shape) = &p.shape {
        put_map(out, shape, keys);
    }
    if let Some(w) = &p.writes {
        put_number(out, w.order.len() as u64);
        for k in &w.order {
            put_number(out, keys.number(k));
        }
        put_number(out, w.keys.len() as u64);
        for (k, kw) in &w.keys {
            put_number(out, keys.number(k));
            out.push(u8::from(kw.internal));
            put_option(out, &kw.original, keys);
            put_option(out, &kw.last, keys);
        }
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    keys: &'a Keys,
}

impl<'a> Reader<'a> {
    fn byte(&mut self) -> Option<u8> {
        let (&b, rest) = self.bytes.split_first()?;
        self.bytes = rest;
        Some(b)
    }
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (a, rest) = self.bytes.split_at_checked(n)?;
        self.bytes = rest;
        Some(a)
    }
    fn number(&mut self) -> Option<u64> {
        let (mut n, mut shift) = (0u64, 0);
        loop {
            let b = self.byte()?;
            n |= u64::from(b & 0x7f).checked_shl(shift)?;
            if b & 0x80 == 0 {
                return Some(n);
            }
            shift += 7;
        }
    }
    /// A count of things at least a byte long each.
    fn count(&mut self) -> Option<usize> {
        let n = self.number()? as usize;
        (n <= self.bytes.len()).then_some(n)
    }
    fn text(&mut self) -> Option<&'a str> {
        let n = self.count()?;
        std::str::from_utf8(self.take(n)?).ok()
    }
    fn key(&mut self) -> Option<Key> {
        let n = self.number()? as usize;
        self.keys.list.get(n).cloned()
    }
    fn value(&mut self) -> Option<Option<Value>> {
        Some(Some(match self.byte()? {
            NULL => Value::Null,
            FALSE => Value::Bool(false),
            TRUE => Value::Bool(true),
            INT => {
                let n = self.number()?;
                Value::Int((n >> 1) as i64 ^ -((n & 1) as i64))
            }
            BIG => Value::BigInt(self.text()?.into()),
            FLOAT => Value::Float(f64::from_bits(u64::from_le_bytes(
                self.take(8)?.try_into().ok()?,
            ))),
            STR => Value::Str(self.text()?.into()),
            ARRAY => {
                let n = self.count()?;
                let mut a = Vec::with_capacity(n);
                for _ in 0..n {
                    a.push(self.value()??);
                }
                Value::Array(a)
            }
            OBJECT => Value::Object(self.map()?),
            ABSENT => return Some(None),
            _ => return None,
        }))
    }
    fn map(&mut self) -> Option<Map> {
        let n = self.count()?;
        let mut entries = Vec::with_capacity(n);
        for _ in 0..n {
            entries.push((self.key()?, self.value()??));
        }
        Some(Map::from_unique_entries(entries))
    }
}

fn decode(bytes: &[u8], keys: &Keys) -> Option<Paged> {
    let mut r = Reader { bytes, keys };
    let has = r.byte()?;
    let rec = r.map()?;
    let shape = if has & 1 != 0 { Some(r.map()?) } else { None };
    let writes = if has & 2 != 0 {
        let n = r.count()?;
        let mut order = Vec::with_capacity(n);
        for _ in 0..n {
            order.push(r.key()?);
        }
        let n = r.count()?;
        let mut out = Vec::with_capacity(n);
        for _ in 0..n {
            let k = r.key()?;
            let internal = r.byte()? != 0;
            let (original, last) = (r.value()?, r.value()?);
            out.push((
                k,
                KeyWrite {
                    original,
                    last,
                    internal,
                },
            ));
        }
        Some(ObjectWrites { order, keys: out })
    } else {
        None
    };
    r.bytes.is_empty().then_some(Paged { rec, shape, writes })
}

#[cfg(test)]
mod tests {
    use super::*;
    use fio_world::Handle;

    fn sample(i: i64) -> Paged {
        let rec = fio_json::parse(&format!(
            r#"{{"id": "b{i}", "pos": [{i}, -0.0, 1e300], "n": null, "t": [true, false, [], {{}}], "big": 123456789012345678901234567890, "é": "ünï", "neg": -9223372036854775808}}"#
        ))
        .unwrap();
        let rec = rec.as_object().unwrap().clone();
        let writes = ObjectWrites {
            order: rec.keys().cloned().collect(),
            keys: vec![(
                Key::new("hidden"),
                KeyWrite {
                    original: None,
                    last: Some(Value::Bool(true)),
                    internal: i % 2 == 0,
                },
            )],
        };
        Paged {
            rec,
            shape: (i % 3 == 0).then(Map::new),
            writes: (i % 5 != 0).then_some(writes),
        }
    }

    fn o(i: i64) -> ObjectRef {
        ObjectRef::Brush(Handle {
            slot: i as u32,
            gen: 1,
        })
    }

    fn options(f: impl FnOnce(&mut StoreOptions)) -> StoreOptions {
        let mut o = StoreOptions {
            dir: std::env::temp_dir().join("fio-page-store-tests"),
            ..Default::default()
        };
        f(&mut o);
        o
    }

    fn got(s: &PageStore) -> Vec<(ObjectRef, u32, Option<Paged>)> {
        loop {
            if let Reply::Got(v) = s.wait() {
                return v;
            }
        }
    }

    #[test]
    fn records_come_back_as_they_went() {
        let s = PageStore::new(&options(|_| {})).unwrap();
        for from in [0, 500] {
            s.send(Request::Put(
                (from..from + 500).map(|i| (o(i), sample(i))).collect(),
            ));
        }
        // Out of order, and one asked for twice.
        let ask: Vec<_> = (0..1000)
            .rev()
            .step_by(3)
            .chain([7, 7])
            .map(|i| (o(i), i as u32))
            .collect();
        s.send(Request::Get(ask.clone()));
        let back = got(&s);
        assert_eq!(back.len(), ask.len());
        for ((oo, tag, p), want) in back.iter().zip(&ask) {
            assert_eq!((*oo, *tag), *want);
            assert_eq!(
                format!("{:?}", p.as_ref().unwrap()),
                format!("{:?}", sample(i64::from(*tag)))
            );
        }
        // The same again is not written again; a change is.
        let was = s.stats.written.load(Ordering::Relaxed);
        s.send(Request::Put((0..500).map(|i| (o(i), sample(i))).collect()));
        s.send(Request::Put(vec![(o(3), sample(4))]));
        s.send(Request::Get(vec![(o(3), 0), (o(5000), 1)]));
        let back = got(&s);
        assert_eq!(format!("{:?}", back[0].2), format!("{:?}", Some(sample(4))));
        assert!(back[1].2.is_none(), "never written");
        let more = s.stats.written.load(Ordering::Relaxed) - was;
        assert!(more > 0 && more < 400, "{more}");
    }

    #[test]
    fn nothing_is_left_on_the_disk() {
        let dir = std::env::temp_dir().join(format!("fio-page-store-left-{}", std::process::id()));
        let s = PageStore::new(&options(|o| o.dir = dir.clone())).unwrap();
        s.send(Request::Put(vec![(o(1), sample(1))]));
        s.send(Request::Get(vec![(o(1), 0)]));
        assert!(got(&s)[0].2.is_some());
        drop(s);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        let _ = std::fs::remove_dir(&dir);
    }

    #[test]
    fn a_full_disk_loses_nothing_and_a_damaged_record_is_noticed() {
        let s = PageStore::new(&options(|o| o.full_at = Some(3000))).unwrap();
        for i in 0..100 {
            s.send(Request::Put(vec![(o(i), sample(i))]));
        }
        s.send(Request::Get((0..100).map(|i| (o(i), i as u32)).collect()));
        assert!(matches!(s.wait(), Reply::Failed(_)), "said once");
        let back = got(&s);
        assert!(back
            .iter()
            .all(|(_, i, p)| format!("{:?}", p.as_ref().unwrap())
                == format!("{:?}", sample(i64::from(*i)))));

        let s = PageStore::new(&options(|o| o.damage_every = Some(10))).unwrap();
        s.send(Request::Put((0..100).map(|i| (o(i), sample(i))).collect()));
        s.send(Request::Get((0..100).map(|i| (o(i), i as u32)).collect()));
        let lost: Vec<u32> = got(&s)
            .iter()
            .filter(|g| g.2.is_none())
            .map(|g| g.1)
            .collect();
        assert_eq!(lost, (0..100).filter(|i| i % 10 == 9).collect::<Vec<u32>>());
    }

    #[test]
    fn a_file_mostly_dead_is_written_afresh() {
        let s = PageStore::new(&options(|_| {})).unwrap();
        let long = |i: i64, round: usize| {
            let mut p = sample(i);
            p.rec
                .insert("text", Value::Str(format!("{round}").repeat(200_000)));
            p
        };
        let mut most = 0;
        for round in 0..8 {
            s.send(Request::Put(
                (0..40).map(|i| (o(i), long(i, round))).collect(),
            ));
            s.send(Request::Get(vec![(o(39), 0)]));
            assert!(got(&s)[0].2.is_some());
            most = most.max(s.stats.file.load(Ordering::Relaxed));
        }
        assert!(most < 8 * 40 * 200_000, "{most}");
        s.send(Request::Get((0..40).map(|i| (o(i), 0)).collect()));
        for (i, g) in got(&s).iter().enumerate() {
            assert!(g.2.as_ref().unwrap().rec == long(i as i64, 7).rec);
        }
    }
}
