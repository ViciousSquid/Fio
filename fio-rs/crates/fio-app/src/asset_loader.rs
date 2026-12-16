//! The Asset Browser's thumbnail service (`ThumbnailLoader`): pictures
//! made on demand, off the UI thread, newest request first.
//!
//! The UI asks only for the tiles it draws ([`Loader::want`]); one
//! dispatcher thread takes the newest requests, as many as there are
//! workers, and makes them together on the background pool
//! (`fio_par::background`), so a folder scrolled past gives way to the one
//! scrolled to. Results come back through [`Loader::drain`] on the UI
//! thread, which uploads them; the UI is woken when there are some.
//!
//! Python decodes images on a `QThreadPool`, renders models one at a time
//! and draws wireframes on the UI thread. Here every kind runs on the pool
//! (deviation: models render several at once, wireframes off the UI
//! thread); nothing is made twice while it is on its way.

use crate::asset_index::AssetIndex;
use crate::asset_thumbs::{self as thumbs, Picture};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};

/// What is wanted of an asset.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum What {
    /// An image's thumbnail (no more than 90 a slot), and for a GIF
    /// whether it is animated.
    Image,
    /// A model's picture: its `.png` sidecar, else rendered (or drawn as a
    /// wireframe when `wireframe`).
    Model { wireframe: bool },
    /// An animated GIF's frames fitted to a box (the tile's preview).
    Frames { w: u32, h: u32 },
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Key {
    pub path: String,
    pub what: What,
}

/// What came back.
#[derive(Debug)]
pub enum Made {
    /// None: could not be made (a model then shows its type's label).
    Picture { pic: Option<Picture>, animated: bool },
    Frames(Vec<(Picture, f64)>),
    /// The image sizes of one listing (generation, `(path, (w, h))`).
    Sizes(u64, Vec<(String, (u32, u32))>),
}

enum Job {
    One(Key),
    Sizes(u64, Vec<String>),
}

struct State {
    stack: Vec<Job>,
    pending: HashSet<Key>,
    index: Arc<AssetIndex>,
    cache_dir: PathBuf,
    quit: bool,
}

struct Shared {
    state: Mutex<State>,
    ready: Condvar,
    waker: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
}

pub struct Loader {
    shared: Arc<Shared>,
    rx: Receiver<(Option<Key>, Made)>,
    thread: Option<std::thread::JoinHandle<()>>,
    /// Requests made and results received (tests, the debug tables).
    pub stats: Stats,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub requested: u64,
    pub made: u64,
}

impl Loader {
    pub fn new(index: Arc<AssetIndex>, cache_dir: PathBuf) -> Loader {
        let shared = Arc::new(Shared {
            state: Mutex::new(State { stack: Vec::new(), pending: HashSet::new(), index, cache_dir, quit: false }),
            ready: Condvar::new(),
            waker: Mutex::new(None),
        });
        let (tx, rx) = channel();
        let s = shared.clone();
        let thread = std::thread::Builder::new()
            .name("fio-thumbs".into())
            .spawn(move || dispatch(s, tx))
            .ok();
        Loader { shared, rx, thread, stats: Stats::default() }
    }

    /// Called when results arrive (the UI's repaint request).
    pub fn set_waker(&self, f: Arc<dyn Fn() + Send + Sync>) {
        *self.shared.waker.lock().unwrap() = Some(f);
    }

    /// The assets changed (a rescan): later requests read the new index.
    pub fn set_index(&self, index: Arc<AssetIndex>) {
        self.shared.state.lock().unwrap().index = index;
    }

    /// Ask for `key` unless it is already on its way.
    pub fn want(&mut self, key: Key) {
        let mut st = self.shared.state.lock().unwrap();
        if st.pending.insert(key.clone()) {
            st.stack.push(Job::One(key));
            self.stats.requested += 1;
            self.shared.ready.notify_one();
        }
    }

    /// Read the sizes of `paths` (one listing's images) from their headers.
    pub fn read_sizes(&mut self, generation: u64, paths: Vec<String>) {
        if paths.is_empty() {
            return;
        }
        let mut st = self.shared.state.lock().unwrap();
        st.stack.push(Job::Sizes(generation, paths));
        self.shared.ready.notify_one();
    }

    pub fn is_pending(&self, key: &Key) -> bool {
        self.shared.state.lock().unwrap().pending.contains(key)
    }

    /// A new folder: drop what has not started (what is running finishes).
    pub fn cancel(&mut self) {
        let mut st = self.shared.state.lock().unwrap();
        let dropped: Vec<Key> = st
            .stack
            .drain(..)
            .filter_map(|j| match j {
                Job::One(k) => Some(k),
                Job::Sizes(..) => None,
            })
            .collect();
        for k in dropped {
            st.pending.remove(&k);
        }
    }

    /// Whatever has been made since the last call.
    pub fn drain(&mut self) -> Vec<(Option<Key>, Made)> {
        let out: Vec<_> = self.rx.try_iter().collect();
        self.stats.made += out.iter().filter(|(k, _)| k.is_some()).count() as u64;
        out
    }

    /// Whether nothing is queued or in flight.
    pub fn idle(&self) -> bool {
        let st = self.shared.state.lock().unwrap();
        st.stack.is_empty() && st.pending.is_empty()
    }
}

impl Drop for Loader {
    fn drop(&mut self) {
        self.shared.state.lock().unwrap().quit = true;
        self.shared.ready.notify_all();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn dispatch(shared: Arc<Shared>, tx: Sender<(Option<Key>, Made)>) {
    let batch = (fio_par::threads()).max(2);
    loop {
        let (jobs, index, dir) = {
            let mut st = shared.state.lock().unwrap();
            while st.stack.is_empty() && !st.quit {
                st = shared.ready.wait(st).unwrap();
            }
            if st.quit {
                return;
            }
            // Newest first.
            let n = st.stack.len().min(batch);
            let at = st.stack.len() - n;
            let mut jobs: Vec<Job> = st.stack.drain(at..).collect();
            jobs.reverse();
            (jobs, st.index.clone(), st.cache_dir.clone())
        };
        let made: Vec<(Option<Key>, Made)> = fio_par::background(|| {
            fio_par::map_owned(jobs, 1, |job| match job {
                Job::One(key) => {
                    let m = make(&index, &dir, &key);
                    (Some(key), m)
                }
                Job::Sizes(g, paths) => {
                    let sizes = fio_par::map_owned(paths, 8, |p| {
                        let s = thumbs::read_size(&index, &p);
                        (p, s)
                    });
                    (None, Made::Sizes(g, sizes))
                }
            })
        });
        {
            let mut st = shared.state.lock().unwrap();
            for (k, _) in &made {
                if let Some(k) = k {
                    st.pending.remove(k);
                }
            }
        }
        for m in made {
            if tx.send(m).is_err() {
                return;
            }
        }
        if let Some(w) = shared.waker.lock().unwrap().clone() {
            w();
        }
    }
}

/// Make one thing (any thread).
pub fn make(index: &AssetIndex, cache_dir: &std::path::Path, key: &Key) -> Made {
    match key.what {
        What::Image => {
            let bytes = index.bytes(&key.path);
            let pic = bytes.as_deref().and_then(thumbs::decode_rgba).map(|p| thumbs::shrink(p, thumbs_edge()));
            let animated = key.path.to_lowercase().ends_with(".gif") && bytes.as_deref().is_some_and(thumbs::is_animated_gif);
            Made::Picture { pic, animated }
        }
        What::Model { wireframe } => {
            if let Some(side) = thumbs::sidecar(index, &key.path) {
                return Made::Picture { pic: thumbs::decode_image(index, &side, thumbs_edge()), animated: false };
            }
            let mut pic = None;
            if !wireframe {
                if let Some(stamp) = index.stamp(&key.path) {
                    pic = thumbs::model_thumbnail(index, &key.path, &stamp, cache_dir);
                }
            }
            if pic.is_none() {
                pic = thumbs::wireframe(index, &key.path, thumbs_edge());
            }
            Made::Picture { pic, animated: false }
        }
        What::Frames { w, h } => Made::Frames(index.bytes(&key.path).map(|b| thumbs::gif_frames(&b, (w, h))).unwrap_or_default()),
    }
}

fn thumbs_edge() -> u32 {
    crate::asset_browser::THUMBNAIL_EDGE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn makes_what_is_wanted_once() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let index = Arc::new(AssetIndex::loose(&root));
        let dir = std::env::temp_dir().join(format!("fio-loader-test-{}", std::process::id()));
        let mut l = Loader::new(index, dir.clone());
        let k = Key { path: "assets/textures/Cardboard.png".into(), what: What::Image };
        l.want(k.clone());
        l.want(k.clone());
        assert_eq!(l.stats.requested, 1);
        let mut got = Vec::new();
        let t0 = std::time::Instant::now();
        while got.is_empty() && t0.elapsed().as_secs() < 30 {
            got = l.drain();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(got.len(), 1);
        match &got[0] {
            (Some(key), Made::Picture { pic: Some(p), animated: false }) => {
                assert_eq!(key, &k);
                assert!(p.w <= 90 && p.h <= 90 && p.w.max(p.h) == 90);
            }
            other => panic!("{other:?}"),
        }
        assert!(l.idle());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
