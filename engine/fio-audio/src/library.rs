//! The decoded sounds, found by name as Python finds them.
//!
//! Python reference: `engine/view_audio.py` (`_init_sound_system`,
//! `_get_sound_instance`, `_lookup_sound_instance`, `begin_level`,
//! `_report_missing_sound`, `_toast_skipped`, `MISSING_SOUNDS_KEPT`).
//!
//! * A path naming `assets/sounds/...` or `assets/music/...` (any spelling
//!   `fio_format::audio_paths::speaker_sound_path` accepts, with a slash) is
//!   read from `assets/<folder>.fiopak`, else the loose file, else an end
//!   user's pack or the game package being played. (In Python the folder's
//!   own archive, once it exists, is the only place looked in: a package's
//!   or a pack's sounds were then silent.)
//! * Anything else is a bare name in `assets/sounds` (its base name).
//! * A name not found is remembered (at most [`MISSING_SOUNDS_KEPT`]) and not
//!   looked for again until the next level starts; each miss is reported
//!   once (`missing`) with who asked, and toasted once (`toasts`).
//!
//! Better than Python: the start-up preload of `assets/sounds` decodes on
//! background threads, all cores, while the editor starts (Python decoded
//! them one by one on the UI thread); a sound asked for before it is ready
//! is decoded where it is asked for, as in Python. A level's sounds are
//! decoded in parallel at Play start.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

use fio_format::audio_paths::{is_audio_name, is_music, speaker_sound_path, valid_member};

use crate::decode::{decode, decode_with, Ends, Pcm};

/// Most missing names remembered; past it the set starts again.
pub const MISSING_SOUNDS_KEPT: usize = 1024;
/// The largest audio member read (`audio_archives.MAX_AUDIO_BYTES`).
const MAX_AUDIO_BYTES: u64 = 256 * 1024 * 1024;
/// What a level's sounds may take together once they are decoded, in bytes
/// (over an hour); one that does not fit is as one that does not decode.
const MOST_BYTES: u64 = 3 << 29;

/// A sound file not found: one line in the Debug Console's Missing list
/// (`engine.missing_files.report_missing(rel, kind, wanted_by)`).
#[derive(Clone, Debug, PartialEq)]
pub struct Missing {
    pub path: String,
    /// `"music"` or `"sound"`.
    pub kind: &'static str,
    pub wanted_by: String,
}

/// Reads an asset from an end user's own `.fiopak` pack in `assets/`
/// (`engine.asset_archives.asset_bytes`), given its `assets/...` path.
pub type UserPacks = Box<dyn FnMut(&str) -> Option<Vec<u8>> + Send>;

pub struct Library {
    root: PathBuf,
    pool: HashMap<String, Arc<Pcm>>,
    core: HashSet<String>,
    missing: HashSet<String>,
    user_packs: Option<UserPacks>,
    /// What [`Library::fetch`] is decoding.
    fetched: HashMap<String, Receiver<Result<Pcm, String>>>,
    preload: Option<Receiver<(Vec<String>, Arc<Pcm>)>>,
    /// What a level's sounds may take ([`MOST_BYTES`]; less in a test).
    most: u64,
    /// Misses reported since the last drain (`_report_missing_sound`).
    pub reports: Vec<Missing>,
    /// `"Sound skipped: NAME (file not found)"` toasts since the last drain
    /// (or `(it could not be read)`, of one that is there).
    pub toasts: Vec<String>,
    /// Who asks next (`_sound_wanted_by`): `"entity N"`, `"a speaker"`, ``.
    pub wanted_by: String,
    /// Decoding failures (`[Audio] Failed to load ...` lines).
    pub errors: Vec<String>,
}

impl Library {
    /// The sounds of the project at `root` (its `assets/`), none loaded.
    pub fn new(root: &Path) -> Library {
        Library {
            root: root.to_path_buf(),
            pool: HashMap::new(),
            core: HashSet::new(),
            missing: HashSet::new(),
            user_packs: None,
            fetched: HashMap::new(),
            preload: None,
            most: MOST_BYTES,
            reports: Vec::new(),
            toasts: Vec::new(),
            wanted_by: String::new(),
            errors: Vec::new(),
        }
    }

    pub fn set_user_packs(&mut self, packs: UserPacks) {
        self.user_packs = Some(packs);
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// How many decoded sounds are held (keys, aliases included).
    pub fn len(&self) -> usize {
        self.pool.len()
    }

    pub fn is_empty(&self) -> bool {
        self.pool.is_empty()
    }

    /// `_init_sound_system`: the game's own sounds -- every member of
    /// `assets/sounds.fiopak` (top-level ones also under their bare name), or
    /// the loose files at the top of `assets/sounds` -- decoded in the
    /// background. They are kept for good (`_core_sound_keys`).
    pub fn start_preload(&mut self) {
        let root = self.root.clone();
        let (tx, rx) = channel();
        self.preload = Some(rx);
        let spawned = std::thread::Builder::new()
            .name("audio preload".into())
            .spawn(move || {
                let jobs = preload_jobs(&root);
                let next = std::sync::atomic::AtomicUsize::new(0);
                // (Those past what a level may have wait until they are asked for.)
                let held = std::sync::atomic::AtomicU64::new(0);
                let workers = std::thread::available_parallelism()
                    .map_or(2, |n| n.get())
                    .min(jobs.len().max(1));
                std::thread::scope(|s| {
                    for _ in 0..workers {
                        let tx = tx.clone();
                        let (jobs, next, held) = (&jobs, &next, &held);
                        s.spawn(move || loop {
                            let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            let Some((keys, bytes)) = jobs.get(i) else {
                                break;
                            };
                            let Some(bytes) = bytes.read() else { continue };
                            let size = crate::decode::size(&bytes);
                            if held.fetch_add(size, std::sync::atomic::Ordering::Relaxed) + size
                                > MOST_BYTES
                            {
                                continue;
                            }
                            if let Ok(pcm) = decode(&bytes) {
                                if tx.send((keys.clone(), Arc::new(pcm))).is_err() {
                                    break;
                                }
                            }
                        });
                    }
                });
            });
        if spawned.is_err() {
            self.preload = None;
        }
    }

    /// Wait for the start-up preload to finish (tests, offline renders).
    pub fn finish_preload(&mut self) {
        if let Some(rx) = self.preload.take() {
            for (keys, pcm) in rx.iter() {
                self.insert_core(keys, pcm);
            }
        }
    }

    /// Take in what the preload has decoded so far (once a frame).
    pub fn poll(&mut self) {
        let Some(rx) = self.preload.as_ref() else {
            return;
        };
        let mut done = Vec::new();
        loop {
            match rx.try_recv() {
                Ok(item) => done.push(item),
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.preload = None;
                    break;
                }
            }
        }
        for (keys, pcm) in done {
            self.insert_core(keys, pcm);
        }
    }

    fn insert_core(&mut self, keys: Vec<String>, pcm: Arc<Pcm>) {
        for k in keys {
            self.core.insert(k.clone());
            self.pool.entry(k).or_insert_with(|| pcm.clone());
        }
    }

    /// What the level's sounds take, each once, however many its names.
    fn level_bytes(&self) -> u64 {
        let mut seen = HashSet::new();
        let level = self
            .pool
            .iter()
            .filter(|(k, p)| !self.core.contains(*k) && seen.insert(Arc::as_ptr(p)));
        level.map(|(_, p)| p.samples.len() as u64 * 4).sum()
    }

    /// Whether `name`, the sound in `bytes`, still fits beside `held` bytes
    /// of others, and is added to them; else the console is told.
    fn fits(&mut self, name: &str, bytes: &[u8], held: &mut u64) -> bool {
        let size = crate::decode::size(bytes);
        if *held + size > self.most {
            self.errors.push(format!("[Audio] {name} is left out: a level's sounds may take {} MB together, and it would take {} more", self.most >> 20, size.div_ceil(1 << 20)));
            return false;
        }
        *held += size;
        true
    }

    /// `begin_level(things)`: the level's speaker sounds and music (their
    /// `sound_file`s) are decoded now, in parallel, as Play starts; what
    /// the last level loaded and this one does not use is let go (the
    /// game's own sounds stay); misses are forgotten. Returns how many of
    /// the level's sounds are loaded.
    pub fn begin_level<'a>(&mut self, sound_files: impl IntoIterator<Item = &'a str>) -> usize {
        self.poll();
        self.missing.clear();
        let mut names: Vec<String> = Vec::new();
        let mut wanted: HashSet<String> = HashSet::new();
        for value in sound_files {
            let Some(rel) = speaker_sound_path(value) else {
                continue;
            };
            if !names.iter().any(|n| n == value) {
                names.push(value.to_string());
            }
            wanted.insert(rel);
            if !value.replace('\\', "/").contains('/') {
                wanted.insert(basename(value).to_string());
            }
        }
        let core = &self.core;
        self.pool
            .retain(|k, _| core.contains(k) || wanted.contains(k));
        names.sort();
        // Read the files here, decode them on all cores.
        let mut pending: Vec<(String, Vec<u8>, Ends)> = Vec::new();
        let mut held = self.level_bytes();
        for name in &names {
            if self.peek(name).is_none() {
                if let Some((_, bytes)) = self.find_bytes(name) {
                    if self.fits(name, &bytes, &mut held) {
                        let ends = self.ends(name, &mut held);
                        pending.push((name.clone(), bytes, ends));
                    } else {
                        // (Not to be tried again below.)
                        self.missing.insert(name.clone());
                    }
                }
            }
        }
        // (As many at once as there are cores: a map may name thousands.)
        let workers = std::thread::available_parallelism()
            .map_or(2, |n| n.get())
            .min(pending.len());
        let next = std::sync::atomic::AtomicUsize::new(0);
        let work = || {
            let mut done: Vec<(String, Result<Pcm, String>)> = Vec::new();
            while let Some((name, bytes, ends)) =
                pending.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
            {
                done.push((name.clone(), decode_with(ends, bytes)));
            }
            done
        };
        let mut decoded: Vec<_> = std::thread::scope(|s| {
            let handles: Vec<_> = (0..workers).map(|_| s.spawn(work)).collect();
            handles
                .into_iter()
                .filter_map(|h| h.join().ok())
                .flatten()
                .collect()
        });
        decoded.sort_by(|a, b| a.0.cmp(&b.0));
        let mut ready: HashMap<String, Pcm> = HashMap::new();
        for (name, r) in decoded {
            match r {
                Ok(p) => {
                    ready.insert(name, p);
                }
                Err(e) => {
                    self.errors
                        .push(format!("[Audio] Failed to load {name}: {e}"));
                    self.toasts
                        .push(format!("Sound skipped: {name} (it could not be read)"));
                    // (Told of: not to be read again below, to say it twice.)
                    self.missing.insert(name);
                }
            }
        }
        let mut loaded = 0;
        for name in &names {
            self.wanted_by = "a speaker".into();
            if let Some(pcm) = ready.remove(name) {
                let keys = self.keys_for(name);
                let pcm = Arc::new(pcm);
                for k in keys {
                    self.pool.insert(k, pcm.clone());
                }
            }
            if self.get(name).is_some() {
                loaded += 1;
            }
        }
        loaded
    }

    /// The cache keys `_lookup_sound_instance` files `name` under.
    fn keys_for(&self, name: &str) -> Vec<String> {
        match explicit_rel(name) {
            Some(rel) => vec![rel],
            None => {
                let clean = basename(name).to_string();
                let member = format!("assets/sounds/{clean}");
                vec![clean, member]
            }
        }
    }

    /// The cached sound for `name`, without looking further. A top-level
    /// `assets/sounds/X` the preload holds as `X` is the same file, decoded
    /// once (Python decodes it again under the path).
    fn peek(&self, name: &str) -> Option<Arc<Pcm>> {
        match explicit_rel(name) {
            Some(rel) => self.pool.get(&rel).cloned().or_else(|| {
                let bare = rel
                    .strip_prefix("assets/sounds/")
                    .filter(|b| !b.contains('/'))?;
                let archive = self.root.join("assets").join("sounds.fiopak");
                (!archive.is_file())
                    .then(|| self.pool.get(bare).cloned())
                    .flatten()
            }),
            None => self.pool.get(basename(name)).cloned(),
        }
    }

    /// `_get_sound_instance(name)`: the sound, or `None`; a miss is
    /// remembered, reported and toasted (unless `device_down`: nothing is
    /// remembered while the mixer is down).
    pub fn get(&mut self, name: &str) -> Option<Arc<Pcm>> {
        if self.missing.contains(name) {
            return None;
        }
        if let Some(p) = self.peek(name) {
            return Some(p);
        }
        self.poll();
        if let Some(p) = self.peek(name) {
            return Some(p);
        }
        let told = self.errors.len();
        let found = self.lookup(name);
        if found.is_none() {
            if self.missing.len() >= MISSING_SOUNDS_KEPT {
                self.missing.clear();
            }
            self.missing.insert(name.to_string());
            // (One that is there and was refused has said why.)
            let why = if self.errors.len() > told {
                "it could not be read"
            } else {
                "file not found"
            };
            self.toasts.push(format!("Sound skipped: {name} ({why})"));
        }
        found
    }

    /// What is heard once before the music `name` repeats, and as it stops,
    /// where there is a file of it beside it that still fits.
    fn ends(&mut self, name: &str, held: &mut u64) -> Ends {
        let names = explicit_rel(name).and_then(|n| fio_format::audio_paths::music_ends(&n));
        let Some(names) = names else {
            return [None, None];
        };
        names.map(|end| {
            let told = self.reports.len();
            let found = self.find_bytes(&end);
            self.reports.truncate(told);
            let (_, bytes) = found?;
            self.fits(&end, &bytes, held).then_some(bytes)
        })
    }

    /// Let go of `name`, a long one that has played.
    pub fn forget(&mut self, name: &str) {
        for k in self.keys_for(name) {
            if !self.core.contains(&k) {
                self.pool.remove(&k);
            }
        }
    }

    /// Decode `name` in the background, a long one: true once it is there, or
    /// known not to be.
    pub fn fetch(&mut self, name: &str) -> bool {
        if self.missing.contains(name) || self.peek(name).is_some() {
            return true;
        }
        if let Some(rx) = self.fetched.get(name) {
            let done = match rx.try_recv() {
                Err(std::sync::mpsc::TryRecvError::Empty) => return false,
                Ok(done) => done,
                Err(_) => Err("its thread ended".into()),
            };
            self.fetched.remove(name);
            match done {
                Ok(pcm) => {
                    let pcm = Arc::new(pcm);
                    for k in self.keys_for(name) {
                        self.pool.insert(k, pcm.clone());
                    }
                }
                Err(e) => {
                    self.errors
                        .push(format!("[Audio] Failed to load {name}: {e}"));
                    self.missing.insert(name.to_string());
                }
            }
            return true;
        }
        let Some((_, bytes)) = self.find_bytes(name) else {
            self.missing.insert(name.to_string());
            self.toasts
                .push(format!("Sound skipped: {name} (file not found)"));
            return true;
        };
        let mut held = self.level_bytes();
        if !self.fits(name, &bytes, &mut held) {
            self.missing.insert(name.to_string());
            return true;
        }
        let ends = self.ends(name, &mut held);
        let (tx, rx) = channel();
        let work = move || drop(tx.send(decode_with(&ends, &bytes)));
        // (Without a thread its end is gone, and the next look says so.)
        drop(std::thread::Builder::new().name("music".into()).spawn(work));
        self.fetched.insert(name.to_string(), rx);
        false
    }

    /// Whether there is a sound of that name: a miss is told to nobody.
    pub fn has(&mut self, name: &str) -> bool {
        self.poll();
        let told = self.reports.len();
        let there = self.peek(name).is_some() || self.find_bytes(name).is_some();
        self.reports.truncate(told);
        there
    }

    /// `_lookup_sound_instance(name)` past the cache.
    fn lookup(&mut self, name: &str) -> Option<Arc<Pcm>> {
        let (keys, bytes) = self.find_bytes(name)?;
        let mut held = self.level_bytes();
        if !self.fits(name, &bytes, &mut held) {
            return None;
        }
        let ends = self.ends(name, &mut held);
        match decode_with(&ends, &bytes) {
            Ok(pcm) => {
                let pcm = Arc::new(pcm);
                for k in keys {
                    self.pool.insert(k, pcm.clone());
                }
                Some(pcm)
            }
            Err(e) => {
                self.errors
                    .push(format!("[Audio] Failed to load {name}: {e}"));
                None
            }
        }
    }

    /// The played package's own sound of this name (Rust only).
    fn package_own(&mut self, rel: &str) -> Option<Vec<u8>> {
        if !fio_format::asset_archive::is_own(&self.root, rel) {
            return None;
        }
        self.user_packs.as_mut().and_then(|f| f(rel))
    }

    /// The bytes of `name` and the keys to cache it under; a file not
    /// there is reported (`_report_missing_sound`).
    fn find_bytes(&mut self, name: &str) -> Option<(Vec<String>, Vec<u8>)> {
        if let Some(rel) = explicit_rel(name) {
            if let Some(d) = self.package_own(&rel) {
                return Some((vec![rel], d));
            }
            let folder = rel.split('/').nth(1).unwrap_or("sounds").to_string();
            let archive = self.root.join("assets").join(format!("{folder}.fiopak"));
            if archive.is_file() {
                if let Some(d) = read_member(&archive, &rel, &format!("assets/{folder}")) {
                    return Some((vec![rel], d));
                }
            }
            let path = fio_format::user_files::in_project(&self.root, &rel);
            if path.is_file() {
                return std::fs::read(&path).ok().map(|d| (vec![rel], d));
            }
            if let Some(d) = self.user_packs.as_mut().and_then(|f| f(&rel)) {
                return Some((vec![rel], d));
            }
            self.report(&rel);
            return None;
        }
        let clean = basename(name).to_string();
        let member = format!("assets/sounds/{clean}");
        if let Some(d) = self.package_own(&member) {
            return Some((vec![clean, member], d));
        }
        let archive = self.root.join("assets").join("sounds.fiopak");
        if archive.is_file() {
            if let Some(d) = read_member(&archive, &member, "assets/sounds") {
                return Some((vec![clean, member], d));
            }
        }
        let path = fio_format::user_files::in_project(&self.root, format!("assets/sounds/{clean}"));
        if path.is_file() {
            return std::fs::read(&path).ok().map(|d| (vec![clean, member], d));
        }
        if let Some(d) = self.user_packs.as_mut().and_then(|f| f(&member)) {
            return Some((vec![clean, member], d));
        }
        self.report(&member);
        None
    }

    /// Every sound but the game's own is read again when next asked for (a
    /// game package's archive came or went), and of those the package's own
    /// (`own`, by project path).
    pub fn forget_level(&mut self, own: impl Fn(&str) -> bool) {
        let core = &self.core;
        self.pool
            .retain(|k, _| core.contains(k) && !own(k) && !own(&format!("assets/sounds/{k}")));
        self.missing.clear();
    }

    /// `clear_missing()`: a name not found is looked for again when next
    /// asked for, and reported again.
    pub fn forget_missing(&mut self) {
        self.missing.clear();
    }

    fn report(&mut self, rel: &str) {
        self.reports.push(Missing {
            path: rel.to_string(),
            kind: if is_music(rel) { "music" } else { "sound" },
            wanted_by: self.wanted_by.clone(),
        });
    }
}

/// `speaker_sound_path(name)` when `name` has a slash, else `None` (a
/// bare name).
fn explicit_rel(name: &str) -> Option<String> {
    if name.replace('\\', "/").contains('/') {
        speaker_sound_path(name)
    } else {
        None
    }
}

/// `os.path.basename`, on Windows' terms too: what follows the last `/` or
/// `\\`; nothing where even that leads elsewhere (`C:x.wav`).
fn basename(name: &str) -> &str {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    if fio_format::user_files::inside(base) {
        base
    } else {
        ""
    }
}

/// One preload job: the keys and where the bytes come from.
enum Source {
    File(PathBuf),
    Member(PathBuf, String),
}

impl Source {
    fn read(&self) -> Option<Vec<u8>> {
        match self {
            Source::File(p) => std::fs::read(p).ok(),
            Source::Member(a, m) => read_member(a, m, "assets/sounds"),
        }
    }
}

fn preload_jobs(root: &Path) -> Vec<(Vec<String>, Source)> {
    let archive = root.join("assets").join("sounds.fiopak");
    let mut jobs = Vec::new();
    if archive.is_file() {
        let Ok(file) = std::fs::File::open(&archive) else {
            return jobs;
        };
        let Ok(mut zip) = fio_format::zip::ZipArchive::new(std::io::BufReader::new(file)) else {
            return jobs;
        };
        if fio_format::asset_archive::readable(&mut zip).is_err() {
            return jobs;
        }
        let mut members: Vec<String> = zip
            .names()
            .filter(|n| !n.ends_with('/') && valid_member(n, "assets/sounds"))
            .map(str::to_string)
            .collect();
        members.sort_by_key(|m| m.to_lowercase());
        members.dedup();
        for m in members {
            let relative = m["assets/sounds/".len()..].to_string();
            let mut keys = vec![m.clone()];
            if !relative.contains('/') {
                keys.push(relative);
            }
            jobs.push((keys, Source::Member(archive.clone(), m)));
        }
        return jobs;
    }
    let dir = root.join("assets").join("sounds");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return jobs;
    };
    let mut names: Vec<String> = entries
        .filter_map(|e| e.ok())
        .filter_map(|e| e.file_name().to_str().map(str::to_string))
        .filter(|n| {
            is_audio_name(n)
                && fio_format::user_files::in_project(root, format!("assets/sounds/{n}")).is_file()
        })
        .collect();
    names.sort();
    for n in names {
        jobs.push((vec![n.clone()], Source::File(dir.join(&n))));
    }
    jobs
}

/// `read_archive_audio(archive, member, asset_root)`: `None` for a member
/// that is not a safe audio path or not there.
fn read_member(archive: &Path, member: &str, asset_root: &str) -> Option<Vec<u8>> {
    if !valid_member(member, asset_root) {
        return None;
    }
    let file = std::fs::File::open(archive).ok()?;
    let mut zip = fio_format::zip::ZipArchive::new(std::io::BufReader::new(file)).ok()?;
    fio_format::asset_archive::readable(&mut zip).ok()?;
    let entry = zip
        .entry(member)
        .filter(|e| e.file_size <= MAX_AUDIO_BYTES)?
        .clone();
    zip.read_entry(&entry).ok()
}

#[cfg(test)]
mod tests {
    use super::{basename, Library};

    /// Many sounds, each within the limits, do not take all the memory.
    #[test]
    fn a_levels_sounds_have_a_total() {
        let root = std::env::temp_dir().join(format!("fio-sounds-{}", std::process::id()));
        std::fs::create_dir_all(root.join("assets/sounds")).unwrap();
        let second = crate::wav::write_stereo16(44_100, &vec![0.25; 88_200]);
        let names: Vec<String> = (0..6).map(|i| format!("{i}.wav")).collect();
        for n in &names {
            std::fs::write(root.join("assets/sounds").join(n), &second).unwrap();
        }
        let mut lib = Library::new(&root);
        // (A second is 352,800 bytes.)
        lib.most = 352_800 * 4;
        assert_eq!(lib.begin_level(names.iter().take(3).map(String::as_str)), 3);
        assert!(
            lib.get("3.wav").is_some() && lib.errors.is_empty(),
            "the last that fits"
        );
        assert!(lib.get("4.wav").is_none() && lib.get("4.wav").is_none());
        assert_eq!(lib.errors.len(), 1, "said once: {:?}", lib.errors);
        assert!(lib.errors[0].contains("4.wav is left out"));
        // The next level lets go of what it does not use.
        assert_eq!(lib.begin_level(["4.wav", "5.wav"]), 2);
        assert_eq!(lib.begin_level(names.iter().map(String::as_str)), 4);
        assert_eq!(lib.errors.len(), 3);
        std::fs::remove_dir_all(root).unwrap();
    }

    /// A map's sound is looked for by its last part, whatever system's path
    /// it is: none leads to another folder, drive or computer.
    #[test]
    fn a_sounds_name_is_no_path() {
        for name in [
            "door.wav",
            "assets/sounds/door.wav",
            "../../door.wav",
            r"..\..\door.wav",
            r"\\server\share\door.wav",
            r"C:\door.wav",
        ] {
            assert_eq!(basename(name), "door.wav", "{name}");
        }
        // (A drive and a device are Windows' only.)
        let windows: &[&str] = if cfg!(windows) {
            &["C:door.wav", "NUL", "con.wav"]
        } else {
            &[]
        };
        for name in ["..", r"x\..", "a/"].iter().chain(windows) {
            assert_eq!(basename(name), "", "{name}");
        }
    }
}
