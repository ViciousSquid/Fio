//! A model file, opened and parsed once for everyone who reads it: the
//! renderer (its triangles, normals and materials), collision (its
//! triangles) and bounds.
//!
//! [`open`] gives the file's [`Reading`]: whoever holds one of the same
//! version of the file ([`Stamp`]) holds the same [`File`]. The first to
//! [`read`](Reading::read) it opens it, the first to ask what is in it
//! ([`parsed`](Reading::parsed)) parses it, and the others wait for that one
//! parsing. Each makes what it needs of it and lets go; with the last the
//! parsed form is dropped, as nothing keeps it for the model's own sake
//! (what is made of it is kept: `crate::model_cache`, the GPU's copy).
//!
//! As a map opens, collision's read-ahead and the renderer's loader read the
//! same models at once, neither knowing how far the other is. So that
//! neither drops what the other is about to ask for, a file let go of by one
//! is kept while the other is still expected to come to it:
//! [`expect`] (the read-ahead begins: both are to come), [`all_taken`] (the
//! read-ahead holds every file it wants), [`drawing_settled`] (the renderer
//! has every model it asked for). Without [`expect`] nothing is ever kept.
//!
//! Rust deviation (no change to any result): Python's renderer and its
//! collision each load the file.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak};

use fio_format::gltf::{self, Gltf};
use fio_physics::model_mesh::{self, ModelMesh};
use fio_physics::obj::{self, Obj};

use crate::assets::{Assets, Deferred, Stamp};
use crate::obj_bounds::Bounds;

/// What is in a model file.
pub enum Model {
    Obj(Obj),
    Gltf {
        model: Gltf,
        /// It names buffers in files beside it. They are empty here, as
        /// collision has them; the renderer reads such a model with them.
        beside: bool,
    },
}

/// A model file parsed: never changed after, so any thread reads it.
pub struct Parsed {
    /// None: unreadable, damaged, or over a limit.
    pub model: Option<Model>,
    /// `_read_model_bounds` (`crate::obj_bounds`, `crate::model_bounds`).
    pub bounds: Option<Bounds>,
}

/// Whether `path` is a glTF model (by its extension).
fn is_gltf(path: &str) -> bool {
    let lower = path.to_lowercase();
    lower.ends_with(".glb") || lower.ends_with(".gltf")
}

/// No file beside the model is read, but whether it names one is noted.
struct Beside(bool);

impl gltf::External for Beside {
    fn resolve(&mut self, _uri: &str) -> Option<String> {
        self.0 = true;
        None
    }
    fn read(&mut self, _path: &str) -> Option<Vec<u8>> {
        None
    }
}

impl Parsed {
    /// The file at `path` (which says what it is), its bytes `data`.
    pub fn of(path: &str, data: &[u8]) -> Parsed {
        if is_gltf(path) {
            return Self::of_gltf(path, data);
        }
        let Ok(text) = std::str::from_utf8(data) else {
            return Parsed {
                model: None,
                bounds: None,
            };
        };
        let model = obj::parse(text);
        Parsed {
            bounds: crate::obj_bounds::read_bounds(model.as_ref(), text),
            model: model.map(Model::Obj),
        }
    }

    fn of_gltf(path: &str, data: &[u8]) -> Parsed {
        let Ok((doc, blob)) = gltf::open(data, path) else {
            // Bounds read files that the loader refuses.
            return Parsed {
                model: None,
                bounds: crate::model_bounds::glb_bounds(data),
            };
        };
        let mut beside = Beside(false);
        let model = gltf::read(&doc, blob, data.len(), &mut beside).ok();
        Parsed {
            bounds: crate::model_bounds::read_bounds(&doc, blob, model.as_ref()),
            model: model.map(|model| Model::Gltf {
                model,
                beside: beside.0,
            }),
        }
    }

    /// `_read_model_file_mesh`: the triangles it collides as.
    pub fn mesh(&self) -> Option<ModelMesh> {
        match self.model.as_ref()? {
            Model::Obj(d) => model_mesh::mesh_of_obj(d),
            Model::Gltf { model, .. } => model_mesh::mesh_of_gltf(model),
        }
    }
}

/// Who reads a model file.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Reader {
    Collision,
    Drawing,
}

/// One version of a model file.
struct File {
    path: String,
    /// Its bytes, from their reading to their parsing.
    bytes: Mutex<Bytes>,
    parsed: OnceLock<Parsed>,
    /// Which readers have come to it.
    collides: AtomicBool,
    drawn: AtomicBool,
}

enum Bytes {
    Unread,
    /// None: they could not be read.
    Read(Option<Deferred>),
}

impl File {
    fn came(&self, reader: Reader) -> &AtomicBool {
        match reader {
            Reader::Collision => &self.collides,
            Reader::Drawing => &self.drawn,
        }
    }
}

#[derive(Default)]
struct Files {
    open: HashMap<Stamp, Weak<File>>,
    /// Let go of by one reader, the other still to come.
    kept: HashMap<Stamp, Arc<File>>,
    /// Read-aheads that do not hold all their files yet.
    collision_to_come: usize,
    drawing_to_come: bool,
}

impl Files {
    fn awaited(&self, f: &File) -> bool {
        self.collision_to_come > 0 && !f.collides.load(Ordering::Relaxed)
            || self.drawing_to_come && !f.drawn.load(Ordering::Relaxed)
    }

    /// Take out what no one is to come to any more (dropped by the caller,
    /// the lock let go first).
    fn unawaited(&mut self) -> Vec<Arc<File>> {
        let gone: Vec<Stamp> = self
            .kept
            .iter()
            .filter(|(_, f)| !self.awaited(f))
            .map(|(s, _)| s.clone())
            .collect();
        gone.iter()
            .filter_map(|s| {
                let f = self.kept.remove(s)?;
                if Arc::strong_count(&f) == 1 {
                    self.open.remove(s);
                }
                Some(f)
            })
            .collect()
    }
}

fn files() -> MutexGuard<'static, Files> {
    static FILES: OnceLock<Mutex<Files>> = OnceLock::new();
    FILES
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

/// A model file held open by one reader.
pub struct Reading {
    file: Arc<File>,
    stamp: Stamp,
}

/// The file at `path` as it is now; None when there is none.
pub fn open(assets: &mut Assets, path: &str, reader: Reader) -> Option<Reading> {
    let stamp = assets.stamp(path)?;
    Some(open_as(path, stamp, reader))
}

/// [`open`] with the file's stamp, just taken.
pub(crate) fn open_as(path: &str, stamp: Stamp, reader: Reader) -> Reading {
    let mut files = files();
    let file = match files.open.get(&stamp).and_then(Weak::upgrade) {
        Some(f) => f,
        None => {
            let f = Arc::new(File {
                path: path.to_string(),
                bytes: Mutex::new(Bytes::Unread),
                parsed: OnceLock::new(),
                collides: AtomicBool::new(false),
                drawn: AtomicBool::new(false),
            });
            files.open.insert(stamp.clone(), Arc::downgrade(&f));
            f
        }
    };
    // (Under the lock, as `awaited` is asked under it.)
    file.came(reader).store(true, Ordering::Relaxed);
    let kept = files.kept.remove(&stamp);
    drop(files);
    drop(kept);
    Reading { file, stamp }
}

/// Whether someone holds this version of a file: it is parsed, or will be.
pub(crate) fn is_open(stamp: &Stamp) -> bool {
    files()
        .open
        .get(stamp)
        .is_some_and(|f| f.strong_count() > 0)
}

impl Reading {
    pub fn stamp(&self) -> &Stamp {
        &self.stamp
    }

    pub fn path(&self) -> &str {
        &self.file.path
    }

    /// Open the file, unless another reader has: the file access alone, so
    /// that many files are read in turn and then inflated and parsed on
    /// every core.
    pub fn read(&self, assets: &mut Assets) {
        if self.file.parsed.get().is_some() {
            return;
        }
        let mut bytes = self.file.bytes.lock().unwrap_or_else(|e| e.into_inner());
        if matches!(*bytes, Bytes::Unread) {
            *bytes = Bytes::Read(assets.bytes_deferred(&self.file.path));
        }
    }

    /// What is in the file ([`read`](Self::read) before), parsed by the
    /// first who asks.
    pub fn parsed(&self) -> &Parsed {
        self.file.parsed.get_or_init(|| {
            let bytes = std::mem::replace(
                &mut *self.file.bytes.lock().unwrap_or_else(|e| e.into_inner()),
                Bytes::Read(None),
            );
            let data = match bytes {
                Bytes::Read(Some(raw)) => raw.finish(),
                _ => None,
            };
            PARSED.fetch_add(1, Ordering::Relaxed);
            match data {
                Some(data) => {
                    fio_prof::scope!("model parse");
                    Parsed::of(&self.file.path, &data)
                }
                None => Parsed {
                    model: None,
                    bounds: None,
                },
            }
        })
    }
}

impl Drop for Reading {
    /// Let go: kept if the other reader is still to come, else, with the
    /// last who holds it, dropped.
    fn drop(&mut self) {
        let mut files = files();
        if files.awaited(&self.file) {
            files.kept.insert(self.stamp.clone(), self.file.clone());
        } else if Arc::strong_count(&self.file) == 1 {
            // (No one else can take it up: that is done under the lock.)
            files.open.remove(&self.stamp);
        }
    }
}

/// A read-ahead for collision begins, of a map whose models are drawn too:
/// files are kept for the one still to come to them, until [`all_taken`]
/// and [`drawing_settled`]. One [`all_taken`] is owed for each.
pub fn expect() {
    let mut files = files();
    files.collision_to_come += 1;
    files.drawing_to_come = true;
    EXPECTING.store(true, Ordering::Relaxed);
}

/// The read-ahead holds every file it wants.
pub fn all_taken() {
    let mut files = files();
    files.collision_to_come = files.collision_to_come.saturating_sub(1);
    let gone = files.unawaited();
    drop(files);
    drop(gone);
}

/// Whether the renderer is still expected ([`drawing_settled`] is asked
/// every frame).
static EXPECTING: AtomicBool = AtomicBool::new(false);

/// The renderer has every model it asked for: the files kept for it are let
/// go.
pub fn drawing_settled() {
    if !EXPECTING.swap(false, Ordering::Relaxed) {
        return;
    }
    let mut files = files();
    files.drawing_to_come = false;
    let gone = files.unawaited();
    drop(files);
    drop(gone);
}

/// Model files parsed so far, for measurements and tests.
static PARSED: AtomicUsize = AtomicUsize::new(0);

pub fn parsed_so_far() -> usize {
    PARSED.load(Ordering::Relaxed)
}

/// Files held open and, of those, kept for a reader still to come, for
/// measurements and tests.
pub fn held() -> (usize, usize) {
    let files = files();
    let open = files.open.values().filter(|f| f.strong_count() > 0);
    (open.count(), files.kept.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::obj_bounds::ModelBounds;

    fn bits(b: Option<Bounds>) -> Option<([u64; 3], [u64; 3])> {
        b.map(|(lo, hi)| (lo.map(f64::to_bits), hi.map(f64::to_bits)))
    }

    /// The bounds that come of parsing a model whole are, bit for bit, those
    /// found by looking through the file for them alone: for damaged files
    /// too, and where Python's two readers differ (words parted by other
    /// spaces, digits grouped by `_`).
    #[test]
    fn bounds_of_the_whole_are_the_bounds_alone() {
        let whole = "# fio:up=z\n# fio:scale=2.5e1\nv 0 -0 0\nv 16 0 0\nv 0 16 -0.0\nv 0 0 16\n\
                     vn 0 1 0\nvt 0 0\nf 1/1/1 2/1/1 3/1/1\nf 1 2 4\nf 2 3 4 1\n";
        let words = [
            "1e308",
            "nan",
            "-inf",
            "1_0",
            "x",
            "-9",
            "\n",
            "\r",
            "\t",
            "#",
            "-0.0",
            "\u{b}",
            "\u{a0}",
            "\nv\u{a0}1 2 3 4\n",
            "\n\u{b}# fio:up=y\n",
            "\nv 1 2\n",
            "\nv 9 9 9 9\n",
        ];
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        let mut any = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        let mut some = 0;
        for n in 0..4000 {
            let skip = if n % 2 == 0 { "# fio:up=z\n".len() } else { 0 };
            let mut t = whole[skip..].to_string();
            for _ in 0..any(4) {
                let at = any(t.len());
                let at = (0..=at).rev().find(|&i| t.is_char_boundary(i)).unwrap();
                t.insert_str(at, words[any(words.len())]);
            }
            let alone = ModelBounds::parse("a.obj", t.as_bytes());
            assert_eq!(
                bits(Parsed::of("a.obj", t.as_bytes()).bounds),
                bits(alone),
                "{t:?}"
            );
            some += usize::from(alone.is_some());
        }
        assert!(some > 1000);
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let reel = Assets::new(&root).bytes("assets/models/tape_reel_cream.glb");
        let reel = reel.unwrap();
        for _ in 0..200 {
            let mut b = reel.clone();
            let at = any(4000);
            b[at] = any(256) as u8;
            let alone = ModelBounds::parse("a.glb", &b);
            assert_eq!(bits(Parsed::of("a.glb", &b).bounds), bits(alone));
        }
    }

    /// Readers of one version of a file share one parsing. It is dropped
    /// with the last of them, but for a reader still expected.
    #[test]
    fn a_file_is_shared_kept_for_whom_it_awaits_and_dropped() {
        let root = std::env::temp_dir().join(format!("fio-model-file-{}", std::process::id()));
        std::fs::create_dir_all(root.join("assets/models")).unwrap();
        let path = "assets/models/shared.obj";
        let write = |t: &str| std::fs::write(root.join(path), t).unwrap();
        write("v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n");
        let mut assets = Assets::new(&root);
        let mut take = |reader| {
            let r = open(&mut assets, path, reader).unwrap();
            r.read(&mut assets);
            r
        };
        let (a, b) = (take(Reader::Drawing), take(Reader::Collision));
        assert!(std::ptr::eq(a.parsed(), b.parsed()));
        assert_eq!(a.parsed().mesh().unwrap().triangles, [[0, 1, 2]]);
        let stamp = a.stamp().clone();
        drop(a);
        assert!(is_open(&stamp));
        drop(b);
        assert!(!is_open(&stamp), "no one is expected: dropped");

        // Whoever comes first, it waits for the other, and no longer.
        for (first, second) in [
            (Reader::Drawing, Reader::Collision),
            (Reader::Collision, Reader::Drawing),
        ] {
            expect();
            let a = take(first);
            let was: *const Parsed = a.parsed();
            drop(a);
            assert!(is_open(&stamp), "kept for {second:?}");
            let b = take(second);
            assert!(std::ptr::eq(was, b.parsed()));
            drop(b);
            assert!(!is_open(&stamp));
            all_taken();
            drawing_settled();
        }
        // One that never comes is not waited for for ever.
        expect();
        drop(take(Reader::Collision));
        all_taken();
        assert!(is_open(&stamp));
        drawing_settled();
        assert!(!is_open(&stamp));

        // A changed file is another file.
        let old = take(Reader::Drawing);
        old.parsed();
        write("v 0 0 0\nv 1 0 0\nv 0 1 0\nv 1 1 0\nf 1 2 3\nf 2 3 4\n");
        let new = take(Reader::Collision);
        assert_eq!(new.parsed().mesh().unwrap().triangles.len(), 2);
        assert_eq!(old.parsed().mesh().unwrap().triangles.len(), 1);
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// A glTF that names its buffer in a file beside it: collision has none
    /// of it, and the renderer is told to read it with the file.
    #[test]
    fn a_buffer_beside_the_model_is_noted() {
        let t = br#"{"buffers":[{"uri":"b.bin","byteLength":36}],"meshes":[]}"#;
        let p = Parsed::of("a.gltf", t);
        assert!(matches!(p.model, Some(Model::Gltf { beside: true, .. })));
        assert!(p.mesh().is_none() && p.bounds.is_none());
    }
}
