//! All who play together have the same map, or they do not play together: a
//! map one of them has changed is another world for the rest.
//!
//! The host's machine marks what it plays (a map by what is in it, a game
//! package by its file), and whoever comes is asked for the mark of their own
//! of that name (`fio_net::party`). Before Play, and before another map in
//! Play, all who are in are asked. A mark is worked out on a thread, when it
//! is asked for, and kept until the map changes.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::SystemTime;

use fio_editor::Editor;
use fio_format::package_session::PackageSession;
use fio_format::sha256::Sha256;
use fio_json::Value;
use fio_net::{Do, Mine, Played, Same, Stage, Thing};

use crate::loading::{Source, Then};
use crate::play_with::title_of;
use crate::savegame_ui::ReadSave;
use crate::App;

/// What is in a map's file and is nothing of its world: when it was made, and
/// what the editor's views show.
const NOT_THE_WORLD: [&str; 4] = ["created", "visgroups", "cordon", "logic_graph"];
/// What a map that was never saved is called here.
const UNTITLED: &str = "untitled";

/// What waits until everybody is known to have the same map.
pub(crate) enum Go {
    /// The Play button's.
    Own,
    /// The map by itself.
    Alone,
    Load(Source, Then),
    /// A save made on the open map, or on this one.
    Save(Source, ReadSave),
}

/// Which map it is, for its mark to be kept.
#[derive(Clone, Debug, PartialEq)]
enum Map {
    /// Of the open document, as it is after so many changes.
    Editor(u64, u64),
    File(PathBuf),
    /// One of the package's: its mark is the package's.
    OfPackage,
}

#[derive(Clone, Debug, PartialEq)]
struct Key {
    /// Its file and its title.
    package: Option<(PathBuf, String)>,
    map: Map,
    /// The map's.
    name: String,
}

/// The marks of files, with what the file was like then.
type Kept = Arc<Mutex<HashMap<PathBuf, (u64, Option<SystemTime>, String)>>>;

#[derive(Default)]
pub(crate) struct NetSame {
    /// The open document's number, and how many there have been.
    pub doc: u64,
    docs: u64,
    /// What the running Play began on, and whether that is as its file has it.
    began: Option<(Key, bool)>,
    /// What whoever comes is asked for.
    standing: Option<Key>,
    /// Somebody waits for its mark.
    wanted: bool,
    /// It has none, as long as Play runs.
    cannot: bool,
    known: Option<(Key, Played)>,
    work: Option<(Key, Receiver<Result<Played, String>>)>,
    go: Option<Going>,
    /// All were found to have this, just now.
    agreed: Option<Key>,
    /// As a guest: what the host asked last, and what is looked for.
    asked: Option<(u32, Played)>,
    finding: Option<Receiver<(u32, Mine)>>,
    kept: Kept,
}

struct Going {
    key: Key,
    go: Go,
    asked: bool,
    /// Whether it was wanted in Play: else it is not wanted any more.
    in_play: bool,
}

fn stem(path: &Path) -> String {
    path.file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

/// A map being marked: `v` is written one way however its file has it, the
/// keys in order and a number by its value. An id counts for which object it
/// is, not for what it says: a map without ids is given others each time it
/// is opened.
#[derive(Default)]
struct Marking {
    to: Sha256,
    ids: HashMap<String, usize>,
}

impl Marking {
    fn text(&mut self, what: char, s: &str) {
        self.to.update(format!("{what}{}:", s.len()).as_bytes());
        self.to.update(s.as_bytes());
    }

    fn value(&mut self, v: &Value) {
        match v {
            Value::Null => self.to.update(b"n"),
            Value::Bool(b) => self.to.update(if *b { b"t" } else { b"f" }),
            Value::Int(n) => self.text('i', &n.to_string()),
            Value::BigInt(n) => self.text('i', n),
            Value::Float(f) if f.fract() == 0.0 && f.abs() < 9e15 => {
                self.text('i', &(*f as i64).to_string());
            }
            Value::Float(f) => {
                self.to.update(b"d");
                self.to.update(&f.to_bits().to_le_bytes());
            }
            Value::Str(s) if fio_format::ids::is_official(s) => {
                let next = self.ids.len();
                let n = *self.ids.entry(s.clone()).or_insert(next);
                self.text('u', &n.to_string());
            }
            Value::Str(s) => self.text('s', s),
            Value::Array(all) => {
                self.to.update(b"[");
                all.iter().for_each(|v| self.value(v));
                self.to.update(b"]");
            }
            Value::Object(m) => {
                let mut all: Vec<_> = m.iter().collect();
                all.sort_by(|a, b| a.0.cmp(b.0));
                self.to.update(b"{");
                for (key, v) in all {
                    self.text('k', key);
                    self.value(v);
                }
                self.to.update(b"}");
            }
        }
    }
}

/// The mark of a map that was read: the same however often it was saved.
fn mark_read(ed: &Editor) -> String {
    let mut level = ed.level_data();
    if let Some(m) = level.as_object_mut() {
        NOT_THE_WORLD.iter().for_each(|key| drop(m.remove(key)));
    }
    let mut marking = Marking::default();
    marking.value(&level);
    marking.to.hexdigest()
}

/// The mark of the map `level`. (It is read as a file is: that puts right
/// what an older Fio wrote otherwise.)
fn mark_of(level: Value, root: &Path) -> Result<String, String> {
    let registry = fio_editor::default_registry(Some(root));
    let ed = Editor::load_doc_owned(level, registry, crate::new_context(), String::new);
    ed.map(|ed| mark_read(&ed))
        .map_err(|e| crate::loading::said(&e))
}

/// The mark of a map's file, or of a package's.
fn mark_of_file(path: &Path, root: &Path, kept: &Kept) -> Result<String, String> {
    let map = !path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("fiopak"));
    let stamp = match map {
        true => fio_format::pack_maps::size_and_time(path),
        false => std::fs::metadata(path)
            .ok()
            .map(|m| (m.len(), m.modified().ok())),
    };
    let of = |k: &Kept| {
        k.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(path)
            .cloned()
    };
    if let (Some((size, time)), Some(k)) = (stamp, of(kept)) {
        if (k.0, k.1) == (size, time) {
            return Ok(k.2);
        }
    }
    let mark = if map {
        let registry = fio_editor::default_registry(Some(root));
        let ed = Editor::open(path, registry, crate::new_context());
        mark_read(&ed.map_err(|e| crate::loading::said(&e))?)
    } else {
        let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
        fio_format::sha256::sha256_hex(&bytes)
    };
    if let Some((size, time)) = stamp {
        let mut all = kept.lock().unwrap_or_else(PoisonError::into_inner);
        all.insert(path.into(), (size, time, mark.clone()));
    }
    Ok(mark)
}

/// The mark of the one of `files` that has `mark`, or of the first. (One that
/// cannot be read has none that anything is like.)
fn best(
    files: impl Iterator<Item = PathBuf>,
    mark: &str,
    root: &Path,
    kept: &Kept,
) -> Option<String> {
    let mut first = None;
    for file in files {
        let own = mark_of_file(&file, root, kept).unwrap_or_default();
        if own == mark {
            return Some(own);
        }
        first.get_or_insert(own);
    }
    first
}

/// `work` on a thread; its answer comes to the receiver. (Not among what is
/// done in the background: somebody waits for this, and would be refused while
/// an arena's pictures are read.)
fn aside<T: Send + 'static>(
    ctx: &egui::Context,
    work: impl FnOnce() -> T + Send + 'static,
) -> Receiver<T> {
    let ((tx, rx), ctx) = (channel(), ctx.clone());
    let run = move || {
        let _ = tx.send(fio_par::with_threads(1, work));
        ctx.request_repaint();
    };
    // (Without a thread there is no answer, and that is one.)
    let _ = std::thread::Builder::new()
        .name("fio-mark".into())
        .spawn(run);
    rx
}

impl NetSame {
    /// All are being asked about what is to be played next.
    pub fn busy(&self) -> bool {
        self.go.is_some()
    }

    /// The mark of a file of this machine's.
    pub fn mark_here(&self, path: &Path, root: &Path) -> Option<String> {
        mark_of_file(path, root, &self.kept).ok()
    }

    /// Another document is open.
    pub fn opened(&mut self) {
        self.docs += 1;
        self.doc = self.docs;
    }
}

impl App {
    fn package_key(p: &PackageSession) -> (PathBuf, String) {
        (p.path.clone(), title_of(p))
    }

    /// The map in the editor, by itself.
    fn editor_key(&self) -> Key {
        let map = Map::Editor(self.net.same.doc, self.ed.revision);
        let name = self.ed.path.as_deref().map_or(UNTITLED.into(), stem);
        Key {
            package: None,
            map,
            name,
        }
    }

    /// What is played here, or would be; None: nothing another could have.
    fn net_key(&self) -> Option<Key> {
        let Some(p) = &self.package else {
            if self.playing() {
                return self.net.same.began.as_ref().map(|b| b.0.clone());
            }
            return self.ed.path.is_some().then(|| self.editor_key());
        };
        let package = Some(Self::package_key(p));
        let (map, name) = match &self.saves.guest {
            Some(g) if g.of_the_editor() => {
                let (ed, doc) = self.own_match.editor()?;
                (Map::Editor(doc, ed.revision), stem(Path::new(g.name())))
            }
            Some(g) => (Map::File(g.map.clone()), stem(&g.map)),
            None => (
                Map::OfPackage,
                self.saves
                    .world
                    .as_deref()
                    .map_or(String::new(), |w| stem(Path::new(w))),
            ),
        };
        Some(Key { package, map, name })
    }

    fn go_key(&mut self, go: &Go) -> Key {
        let source = match go {
            Go::Own | Go::Alone if self.package.is_some() => {
                return self.net_key().unwrap_or_else(|| self.editor_key())
            }
            Go::Alone => return self.editor_key(),
            Go::Own => {
                let package = self
                    .played_with(true)
                    .game()
                    .map(|m| Self::package_key(&m.offer.package));
                return Key {
                    package,
                    ..self.editor_key()
                };
            }
            Go::Load(source, _) | Go::Save(source, _) => source,
        };
        match source {
            Source::File(p) => Key {
                package: None,
                map: Map::File(p.clone()),
                name: stem(p),
            },
            Source::Package(p, member) => {
                let package = Some(Self::package_key(p));
                Key {
                    package,
                    map: Map::OfPackage,
                    name: stem(Path::new(member)),
                }
            }
            Source::Guest(p, g) => {
                let map = match self.own_match.editor() {
                    Some((ed, doc)) if g.of_the_editor() => Map::Editor(doc, ed.revision),
                    _ => Map::File(g.map.clone()),
                };
                Key {
                    package: Some(Self::package_key(p)),
                    map,
                    name: stem(Path::new(g.name())),
                }
            }
        }
    }

    /// Whether somebody is in whose map may be another.
    fn net_has_guests(&self) -> bool {
        let shown = self.net.net.as_ref().map(|n| n.shown());
        shown.is_some_and(|s| {
            s.stage == Stage::Host && s.machines.iter().any(|m| !m.you && !m.waits)
        })
    }

    /// Whether `go` may be done now. Where others are in they are asked first,
    /// and it follows by itself once all have the same.
    pub(crate) fn net_lets(&mut self, go: Go) -> Option<Go> {
        if !self.net_has_guests() {
            return Some(go);
        }
        let key = self.go_key(&go);
        if self.net.same.agreed.as_ref() == Some(&key) {
            return Some(go);
        }
        self.net.same.go = Some(Going {
            key,
            go,
            asked: false,
            in_play: self.playing(),
        });
        self.net_line("Asking whether everybody has the same map".into());
        self.request_redraw();
        None
    }

    /// A made map is about to be played, which nobody else can have.
    pub(crate) fn net_refuses_made(&mut self) -> bool {
        let refuses = self.playing() && self.net_has_guests();
        if refuses {
            self.net_line("Not started: nobody else has the map that would be made here".into());
        }
        refuses
    }

    /// A line of the network's, where it is seen.
    pub(crate) fn net_line(&mut self, line: String) {
        self.log("Info", format!("Networking: {line}"));
        match self.playing() {
            true => self.play_toast(line),
            false => self.ui.status = line,
        }
    }

    /// Play begins on the open map: what that is, before it changes it.
    pub(crate) fn net_play_begins(&mut self) {
        // (All begin again on the same.)
        if self.net.play.turns {
            return;
        }
        self.share_when_it_runs();
        let key = self.editor_key();
        let filed = self.ed.path.is_some() && !self.ed.is_modified();
        let marked = |k: Option<&Key>| k == Some(&key);
        let same = &self.net.same;
        let known =
            marked(same.known.as_ref().map(|k| &k.0)) || marked(same.work.as_ref().map(|w| &w.0));
        if self.net_stage() == Stage::Host && self.package.is_none() && !filed && !known {
            self.net_mark(key.clone());
        }
        self.net.same.began = Some((key, filed));
    }

    /// Have `key`'s mark worked out.
    fn net_mark(&mut self, key: Key) {
        self.sim_home();
        let mut level = None;
        let mut file = None;
        match &key.map {
            Map::OfPackage => {}
            Map::File(p) => file = Some(p.clone()),
            Map::Editor(doc, _) => match self.own_match.editor() {
                Some((ed, d)) if d == *doc => level = Some(ed.level_data()),
                _ if !self.playing() => level = Some(self.ed.level_data()),
                // (Play has changed it: what it was is in its file, or nowhere.)
                _ if self.net.same.began.as_ref().is_some_and(|b| b.1) => {
                    file.clone_from(&self.ed.path)
                }
                _ => {}
            },
        }
        if key.map != Map::OfPackage && level.is_none() && file.is_none() {
            return self.net_cannot(
                "The Host plays a map with changes that are not saved. The Host has to stop Play once before you can join",
                "stop Play once: your map has changes that are not saved, and cannot be compared while it is played",
            );
        }
        let (root, kept, of) = (self.root.clone(), self.net.same.kept.clone(), key.clone());
        let work = move || {
            let package = match of.package {
                Some((path, name)) => Some(Thing {
                    name,
                    mark: mark_of_file(&path, &root, &kept)?,
                }),
                None => None,
            };
            let mark = match (level, file) {
                (Some(level), _) => Some(mark_of(level, &root)?),
                (_, Some(file)) => Some(mark_of_file(&file, &root, &kept)?),
                _ => None,
            };
            let map = mark.map(|mark| Thing {
                name: of.name,
                mark,
            });
            Ok(Played { package, map })
        };
        self.net.same.work = Some((key, aside(&self.egui_ctx, work)));
    }

    fn net_cannot(&mut self, theirs: &str, ours: &str) {
        (self.net.same.wanted, self.net.same.cannot, self.net.same.go) = (false, true, None);
        self.net_act(Do::Same(Same::Cannot(theirs.into(), ours.into())));
    }

    /// The host asks what this machine has.
    pub(crate) fn net_asked(&mut self, n: u32, this: Played) {
        self.net.same.asked = Some((n, this));
    }

    /// All who are in have answered.
    pub(crate) fn net_all(&mut self, same: bool) {
        let Some(g) = self.net.same.go.take_if(|g| g.asked) else {
            return;
        };
        // (What was asked about is no more what whoever comes is to have.)
        self.net.same.standing = None;
        if !same {
            return self.net_line("Play did not go on: everybody must have the same map".into());
        }
        // (The map may have changed since.)
        let key = self.go_key(&g.go);
        if key != g.key {
            self.net.same.go = Some(Going {
                key,
                asked: false,
                ..g
            });
            return;
        }
        self.net_go(g);
    }

    fn net_go(
        &mut self,
        Going {
            key, go, in_play, ..
        }: Going,
    ) {
        if self.playing() != in_play {
            return;
        }
        self.net.same.agreed = Some(key);
        match go {
            Go::Own => self.play_own(),
            Go::Alone => self.play_alone(),
            Go::Load(source, then) => drop(self.load(source, then)),
            Go::Save(map, save) => self.load_onto_map(map, save),
        }
        self.net.same.agreed = None;
    }

    /// Somebody waits for the mark of what is played here.
    pub(crate) fn net_wanted(&mut self) {
        self.net.same.wanted = true;
    }

    /// Once a frame.
    pub(crate) fn net_same_frame(&mut self) {
        self.net_find();
        if self.net_stage() != Stage::Host {
            let s = &mut self.net.same;
            (s.standing, s.wanted, s.cannot) = (None, false, false);
            // (Nobody is left to ask.)
            if let Some(g) = s.go.take() {
                self.net_go(g);
            }
            return;
        }
        if self.net.same.go.is_some() && !self.net_has_guests() {
            if let Some(g) = self.net.same.go.take() {
                self.net_go(g);
            }
        }
        if let Some((key, rx)) = self.net.same.work.take() {
            match rx.try_recv() {
                Ok(Ok(played)) => self.net.same.known = Some((key, played)),
                Err(TryRecvError::Empty) => self.net.same.work = Some((key, rx)),
                Ok(Err(_)) | Err(TryRecvError::Disconnected) => {
                    if self.net.same.go.take_if(|g| g.key == key).is_some() {
                        self.net_line(format!("Not started: '{}' could not be read", key.name));
                    }
                    self.net_cannot(
                        "The Host's map could not be read",
                        "your map could not be read",
                    );
                }
            }
        }
        let key = self.net_key();
        let s = &mut self.net.same;
        let again = s.cannot && self.session.is_none() && !self.owner.away();
        if key != s.standing || again {
            s.cannot = false;
            // (While somebody builds, it is marked only when it is asked for.)
            let doc = |k: &Option<Key>| match k.as_ref()?.map {
                Map::Editor(doc, _) => Some(doc),
                _ => None,
            };
            s.wanted |= key.is_some() && (doc(&key).is_none() || doc(&key) != doc(&s.standing));
            s.standing.clone_from(&key);
            self.net_act(Do::Same(if key.is_some() {
                Same::Soon
            } else {
                Same::Nothing
            }));
        }
        let s = &mut self.net.same;
        // Before Play the others are asked for what is to be played.
        if let Some(g) = &mut s.go {
            let known = s.known.as_ref().filter(|k| k.0 == g.key);
            match known.map(|k| k.1.clone()) {
                Some(played) if !g.asked => {
                    g.asked = true;
                    self.net_act(Do::Ask(played));
                }
                Some(_) => {}
                None if s.work.is_none() => {
                    let key = g.key.clone();
                    self.net_mark(key);
                }
                None => {}
            }
            return;
        }
        let Some(key) = key.filter(|_| s.wanted && !s.cannot) else {
            return;
        };
        match s.known.as_ref().filter(|k| k.0 == key).map(|k| k.1.clone()) {
            Some(played) => {
                s.wanted = false;
                self.net_act(Do::Same(Same::Known(played)));
            }
            None if s.work.is_none() => self.net_mark(key),
            None => {}
        }
    }

    /// As a guest: look for what the host asks about, and answer.
    fn net_find(&mut self) {
        if let Some(rx) = self.net.same.finding.take() {
            match rx.try_recv() {
                Ok((n, mine)) => self.net_act(Do::Answer(n, mine)),
                Err(TryRecvError::Empty) => {
                    self.net.same.finding = Some(rx);
                    return;
                }
                Err(TryRecvError::Disconnected) => {}
            }
        }
        let Some((n, this)) = self.net.same.asked.take() else {
            return;
        };
        let maps = this
            .map
            .as_ref()
            .map_or(Vec::new(), |t| self.maps_called(&t.name));
        let packages = this.package.as_ref().map_or(Vec::new(), |_| {
            let open = self.package.as_ref().map(|p| p.path.clone());
            open.into_iter()
                .chain(crate::play_with::packages(&self.root))
                .collect()
        });
        let (root, kept) = (self.root.clone(), self.net.same.kept.clone());
        let work = move || {
            let titled = |p: &PathBuf, t: &Thing| {
                PackageSession::open(p).is_ok_and(|p| title_of(&p) == t.name)
            };
            let mine = Mine {
                package: this.package.and_then(|t| {
                    let of_it = packages.into_iter().filter(|p| titled(p, &t));
                    best(of_it, &t.mark, &root, &kept)
                }),
                map: this
                    .map
                    .and_then(|t| best(maps.into_iter(), &t.mark, &root, &kept)),
            };
            (n, mine)
        };
        self.net.same.finding = Some(aside(&self.egui_ctx, work));
    }
}

#[cfg(test)]
#[path = "net_same_tests.rs"]
pub(crate) mod tests;
