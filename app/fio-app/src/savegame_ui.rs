//! Save games in the app: the console's `save`, `load`, `quicksave` and
//! `quickload` (`editor/console_commands.py`) and the pause menu's slots
//! (`MainWindow.save_to_slot`, `load_from_slot`). Messages are Python's.
//!
//! The session is captured and restored here, on the thread that has the
//! World, between ticks (`fio_sim::savegame`). The rest runs on a thread of
//! its own, one job at a time and in the order asked: comparing with the
//! base map, writing the file, reading one and deciding what of it to
//! restore. A save goes on being written while Play runs; a load holds
//! Play's ticks, and the commands after it, until it is in.
//!
//! What a map or a game's own code saves in a game is the whole game's
//! (`game_saves.rs`), and its loads go to the world the save was made in.

use crate::game_saves::{slot_name, Game, MAX_GAME_SAVES};
use crate::loading::Source;
use crate::ui::Dialog;
use crate::App;
use fio_app::console::ToastLevel;
use fio_app::local_time;
use fio_app::pause_menu::{Item, Page, PageKind};
use fio_app::user_paths::saves_dir;
use fio_format::savegame as doc;
use fio_json::{Map, Value};
use fio_logic::pystr::py_str;
use fio_sim::game_host::KeptApart;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::sync::Arc;
use std::time::SystemTime;

pub(crate) const QUICKSAVE_NAME: &str = "quicksave";
const SAVE_EXT: &str = ".fiosave";
/// How many saves one map's logic may keep.
const MAX_MAP_SAVES: usize = 16;
/// Saves a map may have waiting to be written: each holds the whole Play.
const MAX_MAP_WAITING: usize = MAX_GAME_SAVES;
/// Commands of a map's that may wait for a load.
const MAX_MAP_HELD: usize = 1024;
/// The pause menu's slots (`MainWindow.SAVE_SLOTS`).
const SAVE_SLOTS: u8 = 3;
/// And one more while the first official extension is played, that is only
/// its own (owner, 2026-12-26).
const OWN_SLOT: u8 = 0;
const HAS_OWN_SLOT: &str = "Multiplayer";

/// Who asked: the console (or map logic), or a slot of the pause menu.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Origin {
    Console,
    Slot(u8),
}

/// A save read from its file, waiting for a map, or for an answer.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ReadSave {
    path: PathBuf,
    data: Arc<Map>,
    /// Play goes to its world, with no question: a load in a game.
    in_play: bool,
    /// And a map's logic, or the game's code, asked for it.
    by_map: bool,
}

impl ReadSave {
    pub(crate) fn file(&self) -> String {
        file_name(&self.path)
    }
    pub(crate) fn in_play(&self) -> bool {
        self.in_play
    }

    pub(crate) fn by_map(&self) -> bool {
        self.by_map
    }
    fn into_data(self) -> Map {
        Arc::try_unwrap(self.data).unwrap_or_else(|shared| (*shared).clone())
    }
}

/// The map a delta is a delta of.
enum Base {
    /// The file (`_base_level`), read once until it changes.
    File(Option<PathBuf>),
    /// The map just opened, not read again.
    Level(Value),
    /// A Big World session's own account of what it changed, as authored,
    /// with the world's identity: its save needs no map file.
    World(Value, Map),
}

/// What was put right in the open map's ids.
type Ids = Option<std::sync::Arc<fio_editor::ids::Mended>>;

enum Job {
    Write {
        path: PathBuf,
        full: Map,
        kept: KeptApart,
        /// The folder of the stores that go along (`persistence.rs`).
        lasting: Option<PathBuf>,
        mode: String,
        base: Base,
        root: PathBuf,
        origin: Origin,
        mended: Ids,
    },
    /// Read a save, whose map is not open yet.
    Read { path: PathBuf, serial: u64 },
    /// Decide what a save restores, reading it first if need be.
    /// `world`: the identity of the Big World being played, if it is one.
    Plan {
        path: PathBuf,
        data: Option<Map>,
        base: Base,
        world: Option<Map>,
        root: PathBuf,
        map: String,
        serial: u64,
        origin: Origin,
        ask: bool,
        mended: Ids,
    },
}

enum Done {
    /// The mode it was written in, or what went wrong.
    Written {
        path: PathBuf,
        result: Result<String, String>,
        origin: Origin,
        warning: Option<String>,
    },
    Read {
        path: PathBuf,
        serial: u64,
        result: Result<Map, String>,
    },
    Planned {
        path: PathBuf,
        serial: u64,
        origin: Origin,
        result: Result<doc::Plan, Refused>,
        warning: Option<String>,
    },
}

/// A load in Play of a game: whose save it is, by its name.
#[derive(Clone, Copy, PartialEq)]
enum Whose {
    /// The person's own, from the console or the pause menu.
    Mine,
    /// The game's.
    Game,
    /// The open map's, from before a game had its own.
    Map,
}

enum Refused {
    /// The message, whole.
    Because(String),
    /// A delta of another map, given back so it can be forced on.
    OtherMap(Map, String),
}

/// The saves being written and the load under way.
#[derive(Default)]
pub(crate) struct Saves {
    worker: Option<(Sender<Job>, Receiver<Done>, std::thread::JoinHandle<()>)>,
    in_flight: usize,
    /// Files with a write still to come: they count as there.
    writing: Vec<PathBuf>,
    serial: u64,
    /// The load under way (its serial).
    load: Option<u64>,
    /// Commands that came after it, with whether map logic sent them.
    held: VecDeque<(String, bool)>,
    /// It is a load in Play of a game, and its save is still being read.
    in_game: Option<(Whose, Origin)>,
    /// The member of the played package that is open.
    pub(crate) world: Option<String>,
    /// The person's own map that is open in it instead.
    pub(crate) guest: Option<crate::guest_map::Guest>,
}

impl Saves {
    pub(crate) fn loading(&self) -> bool {
        self.load.is_some()
    }
    #[cfg(test)]
    pub(crate) fn waiting(&self) -> usize {
        self.writing.len()
    }
    pub(crate) fn busy(&self) -> bool {
        self.in_flight > 0
    }
    pub(crate) fn hold(&mut self, line: &str, from_map: bool) {
        if from_map && self.held.len() >= MAX_MAP_HELD {
            return;
        }
        self.held.push_back((line.to_string(), from_map));
    }

    fn send(&mut self, job: Job) {
        let (tx, ..) = self.worker.get_or_insert_with(|| {
            let (tx, jobs) = channel::<Job>();
            let (out, rx) = channel::<Done>();
            let work = move || {
                let mut bases = Bases::default();
                for job in jobs {
                    if out.send(run(job, &mut bases)).is_err() {
                        // Nobody listens; what was asked is still written.
                        continue;
                    }
                }
            };
            let thread = std::thread::Builder::new()
                .name("fio-saves".into())
                .spawn(work);
            (tx, rx, thread.expect("the save thread"))
        });
        if tx.send(job).is_ok() {
            self.in_flight += 1;
        }
    }

    pub(crate) fn take_held(&mut self) -> VecDeque<(String, bool)> {
        std::mem::take(&mut self.held)
    }
    pub(crate) fn hold_again(&mut self, held: VecDeque<(String, bool)>) {
        self.held = held;
    }

    fn start_load(&mut self) -> u64 {
        self.in_game = None;
        self.serial += 1;
        self.load = Some(self.serial);
        self.serial
    }

    /// The next finished job (`wait`: of those under way).
    fn next(&mut self, wait: bool) -> Option<Done> {
        if self.in_flight == 0 {
            return None;
        }
        let (_, rx, _) = self.worker.as_ref()?;
        let done = if wait {
            rx.recv().map_err(|_| TryRecvError::Disconnected)
        } else {
            rx.try_recv()
        };
        match done {
            Ok(d) => {
                self.in_flight -= 1;
                Some(d)
            }
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                (self.in_flight, self.load) = (0, None);
                self.writing.clear();
                self.worker = None;
                None
            }
        }
    }

    /// Wait for every save asked for to be on disk (Fio is closing).
    pub(crate) fn finish(&mut self) {
        if let Some((tx, rx, thread)) = self.worker.take() {
            drop(tx);
            let _ = thread.join();
            for d in rx.try_iter() {
                if let Done::Written { result: Err(e), .. } = d {
                    eprintln!("fio-app: {}", fio_format::user_files::said(&e));
                }
            }
        }
        self.in_flight = 0;
    }
}

impl Drop for Saves {
    fn drop(&mut self) {
        self.finish();
    }
}

/// The base map last read, kept while its file is as it was: a quickload in
/// the middle of Play reads the map once.
#[derive(Default)]
struct Bases {
    registry: Option<fio_entities::Registry>,
    last: Option<(PathBuf, SystemTime, u64, Value)>,
}

impl Bases {
    /// `_base_level`: the map file as an untouched load of it holds it;
    /// `None` (a full save, then) without one, `Err` says why it was not read.
    fn get(
        &mut self,
        path: Option<&Path>,
        root: &Path,
        mend: bool,
    ) -> Result<Option<&Value>, String> {
        let Some(path) = path else { return Ok(None) };
        let Ok(meta) = std::fs::metadata(path) else {
            return Ok(None);
        };
        let stamp = (
            meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
            meta.len(),
        );
        let kept = matches!(&self.last, Some((p, t, n, _)) if p == path && (*t, *n) == stamp);
        if !kept {
            self.last = None;
            let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
            let mut raw = fio_json::parse_bytes(&bytes).map_err(|e| format!("{e:?}"))?;
            drop(bytes);
            // (As the open map was.)
            if let Some(level) = raw.as_object_mut().filter(|_| mend) {
                fio_editor::ids::mend(level);
            }
            let registry = self
                .registry
                .get_or_insert_with(|| fio_editor::default_registry(Some(root)));
            let mut ids = fio_format::ids::OsUuids;
            let mut cx = crate::new_context();
            let (world, _) = fio_world::load::load_map_owned(
                raw,
                registry,
                &mut cx,
                &mut ids,
                fio_editor::editor::now_iso,
            )
            .map_err(|e| format!("{e:?}"))?;
            let mut level = world.to_level();
            doc::forget_runtime_data(&mut level);
            self.last = Some((path.to_path_buf(), stamp.0, stamp.1, level));
        }
        Ok(self.last.as_ref().map(|(.., level)| level))
    }
}

/// Run `job`; a panic in it is a failure of that job alone.
fn run(job: Job, bases: &mut Bases) -> Done {
    let caught = |f: &mut dyn FnMut() -> Result<(), String>| {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(f))
            .unwrap_or_else(|_| Err("an internal error".to_string()))
    };
    match job {
        Job::Write {
            path,
            full,
            kept,
            lasting,
            mode,
            base,
            root,
            origin,
            mended,
        } => {
            let (mut full, mut warning, mut used) = (Some((full, kept)), None, String::new());
            let result = caught(&mut || {
                let (mut full, kept) = full.take().expect("the snapshot");
                kept.put_in(&mut full);
                if let Some(dir) = &lasting {
                    crate::persistence::put_in(&mut full, dir);
                }
                if let Base::World(base, identity) = &base {
                    let save = doc::bigworld_save(full, base, identity.clone());
                    used = format!("{}/{}", doc::SAVE_MODE_DELTA, doc::WORLD_MODE_BIGWORLD);
                    return doc::write(&path, &save).map_err(|e| e.to_string());
                }
                let level = match &base {
                    Base::Level(l) | Base::World(l, _) => Some(l),
                    Base::File(_) if mode == doc::SAVE_MODE_FULL => None,
                    Base::File(p) => bases
                        .get(p.as_deref(), &root, mended.is_some())
                        .unwrap_or_else(|e| {
                            warning = Some(e);
                            None
                        }),
                };
                let save = doc::with_mode(full, &mode, level);
                used = save
                    .get("save_mode")
                    .map_or(doc::SAVE_MODE_FULL.into(), py_str);
                doc::write(&path, &save).map_err(|e| e.to_string())
            });
            let result = result
                .map(|_| used)
                .map_err(|e| format!("Save failed: {e}"));
            Done::Written {
                path,
                result,
                origin,
                warning,
            }
        }
        Job::Read { path, serial } => {
            let mut data = None;
            let result = caught(&mut || {
                data = Some(doc::read(&path).map_err(|e| e.to_string())?);
                Ok(())
            });
            let result = result.map(|_| data.expect("a save read"));
            Done::Read {
                path,
                serial,
                result,
            }
        }
        Job::Plan {
            path,
            mut data,
            base,
            world,
            root,
            map,
            serial,
            origin,
            ask,
            mended,
        } => {
            let (mut plan, mut warning, mut other) = (None, None, None);
            let missing = format!("Save file not found: {}", path.display());
            let result = caught(&mut || {
                let mut data = match data.take() {
                    Some(d) => d,
                    None => doc::read(&path).map_err(|e| match e {
                        doc::SaveError::Io(e) if e.kind() == std::io::ErrorKind::NotFound => {
                            missing.clone()
                        }
                        e => format!("Load failed: {e}"),
                    })?,
                };
                // A Big World save asks only which world is being played.
                let world = world.as_ref().filter(|_| doc::is_bigworld(&data));
                if let (Some(ids), Some(_), Base::File(p)) = (&mended, world, &base) {
                    // (Its identity is of its map's ids.)
                    ids.follow_save(
                        &mut data,
                        bases.get(p.as_deref(), &root, true).ok().flatten(),
                        &map,
                    );
                }
                let mut own;
                let level = match &base {
                    _ if world.is_some() => None,
                    Base::Level(l) | Base::World(l, _) => {
                        own = l.clone();
                        doc::forget_runtime_data(&mut own);
                        Some(&own)
                    }
                    Base::File(p) => bases
                        .get(p.as_deref(), &root, mended.is_some())
                        .unwrap_or_else(|e| {
                            warning = Some(e);
                            None
                        }),
                };
                if let Some(ids) = mended.as_ref().filter(|_| world.is_none()) {
                    ids.follow_save(&mut data, level, &map);
                }
                // Kept for the question, should there be one.
                let delta =
                    data.get("save_mode").and_then(Value::as_str) == Some(doc::SAVE_MODE_DELTA);
                let copy = (ask && delta).then(|| data.clone());
                let decided = match world {
                    Some(identity) => doc::plan_bigworld(data, identity, false),
                    None => doc::plan(data, level, &map, false),
                };
                plan = Some(decided.map_err(|e| {
                    let e = format!("Load failed: {e}");
                    other = copy.filter(|_| doc::can_be_forced(&e));
                    e
                })?);
                Ok(())
            });
            let result = match (result, other) {
                (Ok(()), _) => Ok(plan.expect("a plan")),
                (Err(e), Some(data)) => Err(Refused::OtherMap(data, e)),
                (Err(e), None) => Err(Refused::Because(e)),
            };
            Done::Planned {
                path,
                serial,
                origin,
                result,
                warning,
            }
        }
    }
}

/// `os.path.basename`, of either kind of path (a save's map may have been
/// written on another system).
fn base_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or("")
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The save that is slot `n` of the pause menu.
fn slot_file(n: u8) -> String {
    match n {
        OWN_SLOT => format!("slot-{HAS_OWN_SLOT}"),
        n => format!("slot{n}"),
    }
}

fn slot_title(n: u8) -> String {
    match n {
        OWN_SLOT => HAS_OWN_SLOT.into(),
        n => format!("Slot {n}"),
    }
}

fn has_ext(name: &str) -> bool {
    name.to_lowercase().ends_with(SAVE_EXT)
}

impl App {
    /// `_resolve_save_path`: a save's name as a file in the saves folder,
    /// only its last part honoured. Map logic keeps to its map's own slots,
    /// or its game's.
    fn save_path(&mut self, name: &str, from_map: bool, writing: bool) -> Option<PathBuf> {
        let name = name.trim();
        let mut name = base_name(if name.is_empty() {
            QUICKSAVE_NAME
        } else {
            name
        })
        .to_string();
        let dir = saves_dir(&self.root);
        if from_map {
            if has_ext(&name) {
                name.truncate(name.len() - SAVE_EXT.len());
            }
            name = match self.game() {
                Some(game) => self.game_save_name(&game, &dir, &name, writing)?,
                None => self.map_save_name(&dir, &name, writing)?,
            };
        }
        if !has_ext(&name) {
            name.push_str(SAVE_EXT);
        }
        Some(dir.join(name))
    }

    /// `_map_save_name`: the slot a map's own `save` writes and its `load`
    /// reads, `loose-<map>-<hash>-<name>`; `None` when it would be one too
    /// many. The hash is of where the map is, so that two of one name do not
    /// share a slot. They did (`map-<map>-<name>`), and what was saved then
    /// is still loaded until there is a new one; it is never written to.
    fn map_save_name(&mut self, dir: &Path, name: &str, writing: bool) -> Option<String> {
        let prefix = self.map_prefix();
        // (`a:b` is no file of its own on Windows but a stream hidden in the
        // file `a`, and what a map calls a slot may be anything.)
        let name: String = name
            .chars()
            .map(|c| {
                if c.is_control() || "<>:\"|?*".contains(c) {
                    '_'
                } else {
                    c
                }
            })
            .take(100)
            .collect();
        let slot = self.slot_of(
            dir,
            &prefix,
            &name,
            writing.then_some(("map", MAX_MAP_SAVES)),
        )?;
        Some(if writing {
            slot
        } else {
            self.or_older(dir, slot, &name)
        })
    }

    /// `slot`, or when that is not there the open map's own `name`, by the
    /// newer or the older of its names, when that is.
    fn or_older(&self, dir: &Path, slot: String, name: &str) -> String {
        let there = |slot: &String| self.save_exists(&dir.join(format!("{slot}{SAVE_EXT}")));
        if there(&slot) {
            return slot;
        }
        let mine = [self.map_prefix(), format!("map-{}-", self.map_stem())];
        mine.into_iter()
            .map(|p| format!("{p}{name}"))
            .find(there)
            .unwrap_or(slot)
    }

    pub(crate) fn map_prefix(&self) -> String {
        let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        let path = self.ed.path.as_deref().map(real).unwrap_or_default();
        // From the project's folder, when it is in it: that may be moved.
        let place = path.strip_prefix(real(&self.root)).unwrap_or(&path);
        let place: Vec<_> = place
            .components()
            .map(|c| c.as_os_str().to_string_lossy())
            .collect();
        let hash = fio_sim::sha256::sha256_hex(place.join("/").as_bytes());
        format!("loose-{}-{}-", self.map_stem(), &hash[..8])
    }

    /// The open map's name as part of a file's.
    fn map_stem(&self) -> String {
        let map = self.ed.path.as_deref().map(file_name).unwrap_or_default();
        let stem = map.rsplit_once('.').map_or(map.as_str(), |(s, _)| s);
        let stem = if stem.is_empty() { "untitled" } else { stem };
        stem.chars()
            .map(|c| {
                if c.is_alphanumeric() || "-_".contains(c) {
                    c
                } else {
                    '_'
                }
            })
            .collect()
    }

    /// The slot of `game` that `name` is; to load, the open map's own from
    /// before, when the game has none of that name.
    fn game_save_name(
        &mut self,
        game: &Game,
        dir: &Path,
        name: &str,
        writing: bool,
    ) -> Option<String> {
        let slot = self.slot_of(
            dir,
            &game.prefix(),
            &slot_name(name),
            writing.then_some(("game", MAX_GAME_SAVES)),
        )?;
        Some(if writing {
            slot
        } else {
            self.or_older(dir, slot, name)
        })
    }

    /// `<prefix><name>`; `None` when, to write it, `whose` would have more
    /// than its `most`.
    fn slot_of(
        &mut self,
        dir: &Path,
        prefix: &str,
        name: &str,
        limit: Option<(&str, usize)>,
    ) -> Option<String> {
        let slot = format!("{prefix}{name}");
        let Some((whose, most)) = limit else {
            return Some(slot);
        };
        if self.save_exists(&dir.join(format!("{slot}{SAVE_EXT}"))) {
            return Some(slot);
        }
        let on_disk = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path());
        let mut kept: Vec<PathBuf> = on_disk.chain(self.saves.writing.iter().cloned()).collect();
        kept.retain(|p| {
            let f = file_name(p);
            f.starts_with(prefix) && has_ext(&f)
        });
        kept.sort();
        kept.dedup();
        if kept.len() >= most {
            let held = kept.len();
            self.log(
                "Error",
                format!("save: this {whose} already keeps {held} saves; '{name}' was not written."),
            );
            return None;
        }
        Some(slot)
    }

    fn save_exists(&self, path: &Path) -> bool {
        path.exists() || self.saves.writing.iter().any(|p| p == path)
    }

    /// `_save_mode`: `[Settings] save_mode`, full unless it names another.
    fn save_mode(&self) -> String {
        let text = self.ui.settings.read_text();
        let mode = fio_app::settings::get_ini(&text, "Settings", "save_mode").unwrap_or_default();
        let mode = mode.trim().to_lowercase();
        if doc::VALID_SAVE_MODES.contains(&mode.as_str()) {
            mode
        } else {
            doc::SAVE_MODE_FULL.into()
        }
    }

    /// `cmd_save`: the session as it is now, to `saves/<name>.fiosave`.
    /// Whether it was captured; the message comes when it is written.
    pub(crate) fn cmd_save(&mut self, name: &str, from_map: bool, origin: Origin) -> bool {
        if self.not_while_shared() {
            return false;
        }
        if !self.playing() {
            self.log(
                "Error",
                "save: enter Play Mode first (nothing to save in the editor).",
            );
            return false;
        }
        let Some(path) = self.save_path(name, from_map, true) else {
            return false;
        };
        if from_map && self.saves.writing.len() >= MAX_MAP_WAITING {
            self.log(
                "Error",
                format!(
                    "save: {MAX_MAP_WAITING} saves are still being written; '{}' was not.",
                    file_name(&path)
                ),
            );
            return false;
        }
        self.sim_home();
        let (map, mode) = (self.world_name(), self.save_mode());
        let saved_at = local_time::local(SystemTime::now()).iso();
        let lasting = self.persistence_for_save();
        let Some(s) = self.session.as_mut() else {
            self.log("Error", "save: no active play session.");
            return false;
        };
        // (What the game's code keeps is made text by the thread that writes.)
        let (full, kept, base) = if s.saves_by_cell() {
            s.changes_here(&mut self.ed.world);
            let ((full, base, identity), kept) =
                s.capture_apart(|s| s.capture_cells(&self.ed.world, &map, &saved_at));
            (full, kept, Base::World(base, identity))
        } else {
            let (full, kept) = s.capture_apart(|s| s.capture_save(&self.ed.world, &map, &saved_at));
            (full, kept, Base::File(self.ed.path.clone()))
        };
        self.saves.writing.push(path.clone());
        self.saves.send(Job::Write {
            path,
            full,
            kept,
            lasting,
            mode,
            base,
            root: self.root.clone(),
            origin,
            mended: self.ed.mended.clone(),
        });
        true
    }

    /// `cmd_load`: into the running session, or from the editor onto the
    /// save's own map. Whether a load began.
    pub(crate) fn cmd_load(&mut self, name: &str, from_map: bool, origin: Origin) -> bool {
        if self.not_while_shared() {
            return false;
        }
        let Some(path) = self.save_path(name, from_map, false) else {
            return false;
        };
        if !self.save_exists(&path) {
            self.log(
                "Error",
                format!("load: save not found: {}", file_name(&path)),
            );
            return false;
        }
        if self.playing() && self.game().is_none() {
            self.plan_here(path, None, origin);
            return true;
        }
        // Where it was made is to be known first.
        let in_game = self.playing().then(|| {
            let whose = match from_map {
                false => Whose::Mine,
                true if file_name(&path).starts_with("game-") => Whose::Game,
                true => Whose::Map,
            };
            (whose, origin)
        });
        let serial = self.saves.start_load();
        self.saves.in_game = in_game;
        self.saves.send(Job::Read { path, serial });
        self.request_redraw();
        true
    }

    /// A load into the running session (`data`: the save, already read).
    fn plan_here(&mut self, path: PathBuf, data: Option<Map>, origin: Origin) {
        let serial = self.saves.start_load();
        let (base, world) = (Base::File(self.ed.path.clone()), self.world_identity());
        let (root, map) = (self.root.clone(), self.world_name());
        self.saves.send(Job::Plan {
            path,
            data,
            base,
            world,
            root,
            map,
            serial,
            origin,
            ask: false,
            mended: self.ed.mended.clone(),
        });
        self.request_redraw();
    }

    /// A save is read, in Play of a game: into the session, when it was made
    /// in the open world, else into its own world, once that is open. One of
    /// no world of this game is the person's alone to load, as ever.
    fn load_in_game(&mut self, path: PathBuf, data: Map, whose: Whose, origin: Origin) {
        let refused = |why: &str| format!("Load failed: '{}' {why}", file_name(&path));
        if whose == Whose::Map && !self.made_here(&data) {
            return self.load_failed(refused("was made in another game's world"), origin);
        }
        let name = data
            .get("map")
            .filter(|m| m.truthy())
            .map(py_str)
            .unwrap_or_default();
        let world = self.game().and_then(|g| self.world_of(&g, &name));
        match world.filter(|_| whose != Whose::Map) {
            Some(world) if !self.is_open_world(&world) => {
                let save = ReadSave {
                    path,
                    data: Arc::new(data),
                    in_play: true,
                    by_map: whose != Whose::Mine,
                };
                if !self.load(world, crate::loading::Then::Save(save)) && self.pause.is_some() {
                    self.refresh_slots("Load failed (see the console)".into());
                }
            }
            // (A world with no name, made by a LevelChanger, is only here.)
            None if whose == Whose::Game && !(name.is_empty() && self.world_name().is_empty()) => {
                self.load_failed(refused("was not made in a world of this game"), origin);
            }
            _ => self.plan_here(path, Some(data), origin),
        }
    }

    /// The identity of the Big World being played, if it is one.
    fn world_identity(&mut self) -> Option<Map> {
        self.sim_home();
        let map = self.world_name();
        let s = self.session.as_ref().filter(|s| s.saves_by_cell())?;
        Some(s.world_identity(&self.ed.world, &map))
    }

    /// Whether Play waits for a load, or for the question about one.
    pub(crate) fn load_pending(&self) -> bool {
        self.saves.loading() || matches!(self.ui.dialog, Dialog::ForceDelta(..))
    }

    /// Play ended: a load meant for it is dropped, with what waited on it.
    pub(crate) fn drop_load(&mut self) {
        if matches!(self.ui.dialog, Dialog::ForceDelta(..)) {
            self.ui.dialog = Dialog::None;
        }
        if self.saves.load.take().is_some() {
            self.log(
                "Warning",
                "load: Play ended before the save was in; it was not loaded.",
            );
        }
        self.saves.held.clear();
    }

    /// Take in the jobs that are done (all of them, with `wait`), then the
    /// commands that waited on a load.
    pub(crate) fn poll_saves(&mut self, wait: bool) {
        loop {
            while let Some(done) = self.saves.next(wait) {
                self.save_done(done);
            }
            // (A load may be waiting for its world.)
            if self.load_pending() || self.loading.is_some() {
                return;
            }
            let Some((line, from_map)) = self.saves.held.pop_front() else {
                return;
            };
            self.console_command(&line, from_map);
        }
    }

    fn save_done(&mut self, done: Done) {
        match done {
            Done::Written {
                path,
                result,
                origin,
                warning,
            } => {
                if let Some(i) = self.saves.writing.iter().position(|p| *p == path) {
                    self.saves.writing.remove(i);
                }
                self.base_warning(warning);
                let file = file_name(&path);
                let ok = result.is_ok();
                match result {
                    Ok(mode) => {
                        self.log("Info", format!("Saved play session to '{file}' ({mode})"));
                        self.ui
                            .console
                            .toast(ToastLevel::Success, format!("Saved: {file}"), None);
                    }
                    Err(e) => self.log("Error", e),
                }
                if let Origin::Slot(n) = origin {
                    self.refresh_slots(if ok {
                        format!("Saved to {}", slot_title(n))
                    } else {
                        "Save failed (see the console)".into()
                    });
                }
            }
            Done::Read {
                path,
                serial,
                result,
            } => {
                if self.saves.load != Some(serial) {
                    return;
                }
                self.saves.load = None;
                match (result, self.saves.in_game.take()) {
                    (Ok(data), Some((whose, origin))) => {
                        self.load_in_game(path, data, whose, origin)
                    }
                    (Err(e), Some((_, origin))) => {
                        self.load_failed(format!("Load failed: {e}"), origin)
                    }
                    (Ok(data), None) => self.load_from_editor(ReadSave {
                        path,
                        data: Arc::new(data),
                        in_play: false,
                        by_map: false,
                    }),
                    (Err(e), None) => self.log("Error", format!("load failed: {e}")),
                }
            }
            Done::Planned {
                path,
                serial,
                origin,
                result,
                warning,
            } => {
                if self.saves.load != Some(serial) {
                    return;
                }
                self.saves.load = None;
                self.base_warning(warning);
                match result {
                    Ok(plan) => {
                        let mut said = format!("Loaded play session from '{}'", file_name(&path));
                        if !plan.warning.is_empty() {
                            said.push_str(&format!(" — {}", plan.warning));
                        }
                        self.restore(plan, &path, said, origin);
                    }
                    Err(Refused::OtherMap(data, refusal)) => {
                        // The question needs the mouse.
                        self.grab(false);
                        self.want_grab = false;
                        self.ui.dialog = Dialog::ForceDelta(
                            ReadSave {
                                path,
                                data: Arc::new(data),
                                in_play: false,
                                by_map: false,
                            },
                            refusal,
                        );
                    }
                    Err(Refused::Because(e)) => self.load_failed(e, origin),
                }
            }
        }
        self.request_redraw();
    }

    fn base_warning(&mut self, warning: Option<String>) {
        if let Some(e) = warning {
            self.log(
                "Warning",
                format!("save: could not read base map for delta: {e}"),
            );
        }
    }

    fn load_failed(&mut self, message: String, origin: Origin) {
        self.log("Error", message);
        if origin != Origin::Console {
            self.refresh_slots("Load failed (see the console)".into());
        }
    }

    /// Put `plan` back over the running session, between two ticks.
    fn restore(&mut self, plan: doc::Plan, path: &Path, said: String, origin: Origin) {
        self.sim_home();
        let Some(s) = self.session.as_mut() else {
            return self.load_failed("Enter play mode before loading a session.".into(), origin);
        };
        let lasting = crate::persistence::in_save(&plan.runtime);
        s.restore_save(&mut self.ed.world, plan);
        self.persistence_from_save(lasting);
        self.scene.sprites.forget_bodies();
        // What the player was doing belongs to the session left behind.
        self.clear_play_input();
        self.log("Info", said);
        self.ui.console.toast(
            ToastLevel::Success,
            format!("Loaded: {}", file_name(path)),
            None,
        );
        if origin != Origin::Console {
            self.close_pause();
        }
    }

    /// `_load_from_editor`: the save's own map is opened first (looked up
    /// by name in `maps/` only: a save is shareable input, and the map
    /// becomes the editor's save target).
    fn load_from_editor(&mut self, save: ReadSave) {
        let map = save.data.get("map").filter(|m| m.truthy()).map(py_str);
        let Some(map) = map else {
            self.log(
                "Warning",
                "load: save has no map reference; using the currently loaded world.",
            );
            return self.play_save(save, false);
        };
        let named = self.game().and_then(|g| self.world_of(&g, &map));
        let source = named.unwrap_or_else(|| self.find_map(&format!("maps/{}", base_name(&map))));
        // A save on a played package's map: that package, still open.
        if matches!(source, Source::Package(..) | Source::Guest(..)) && self.is_open_world(&source)
        {
            return self.play_save(save, false);
        }
        if source.there() {
            self.guard_unsaved(crate::ui::Pending::LoadSave(source, save));
        } else {
            self.log(
                "Warning",
                format!(
                    "load: map '{map}' not found; applying to the currently loaded world instead."
                ),
            );
            self.play_save(save, false);
        }
    }

    /// The unsaved changes are settled: open `map` and play `save` on it. A
    /// map already open as it is on disk is not read again.
    pub(crate) fn load_onto_map(&mut self, map: Source, mut save: ReadSave) {
        self.sim_home();
        let open = !self.ed.is_modified() && self.is_open_world(&map);
        if open {
            let Some(crate::net_same::Go::Save(_, this)) = self.net_lets(crate::net_same::Go::Save(map, save)) else {
                return;
            };
            save = this;
            if self.playing() {
                self.toggle_play();
            }
        } else {
            self.load(map, crate::loading::Then::Save(save));
            return;
        }
        self.play_save(save, true);
    }

    /// Start Play on the open map and load `save` into it. `as_saved`: the
    /// map is as its file has it.
    pub(crate) fn play_save(&mut self, save: ReadSave, as_saved: bool) {
        self.sim_home();
        let base = if as_saved {
            Base::Level(self.ed.level_data())
        } else {
            Base::File(self.ed.path.clone())
        };
        if !self.playing() {
            self.toggle_play();
        }
        if !self.playing() {
            return self.log(
                "Error",
                "load: failed to enter play mode (is there a Player Start in the world?).",
            );
        }
        let serial = self.saves.start_load();
        let (path, map, root, ask) = (
            save.path.clone(),
            self.world_name(),
            self.root.clone(),
            !save.in_play,
        );
        let data = Some(save.into_data());
        let world = self.world_identity();
        self.saves.send(Job::Plan {
            path,
            data,
            base,
            world,
            root,
            map,
            serial,
            origin: Origin::Console,
            ask,
            mended: self.ed.mended.clone(),
        });
        self.request_redraw();
    }

    /// The answer to "Apply its changes to the current map anyway?"; No
    /// leaves the `refusal` as it was.
    pub(crate) fn force_delta(&mut self, save: ReadSave, refusal: String, yes: bool) {
        self.want_grab = self.playing();
        self.last = std::time::Instant::now();
        if !yes {
            return self.log("Error", refusal);
        }
        let (path, file) = (save.path.clone(), save.file());
        match doc::plan(save.into_data(), None, &self.world_name(), true) {
            Ok(plan) => {
                let said = format!(
                    "Loaded play session from '{file}' — forced delta onto the current map (missing entities skipped)"
                );
                self.restore(plan, &path, said, Origin::Console);
            }
            Err(e) => self.log("Error", format!("Load failed: {e}")),
        }
    }

    // -- the pause menu's slots ---------------------------------------------

    /// `_pause_slots_page`.
    pub(crate) fn slots_page(&self, save: bool) -> Page {
        use fio_app::pause_menu::Act;
        let dir = saves_dir(&self.root);
        let own = matches!(self.game(), Some(Game::Package(p)) if p.title.trim() == HAS_OWN_SLOT);
        let items = own
            .then_some(OWN_SLOT)
            .into_iter()
            .chain(1..=SAVE_SLOTS)
            .map(|n| {
                let file = dir.join(slot_file(n) + SAVE_EXT);
                let when = std::fs::metadata(file).and_then(|m| m.modified()).ok();
                let label = when.map_or("Empty".to_string(), |t| local_time::local(t).slot());
                let act = if save {
                    Act::SaveSlot(n)
                } else {
                    Act::LoadSlot(n)
                };
                Item::act(format!("{}    {label}", slot_title(n)), act)
                    .enabled(save || when.is_some())
            })
            .collect();
        Page::new(if save { "Save Game" } else { "Load Game" }, items)
    }

    /// `save_to_slot` / `load_from_slot`, as the menu's row runs them.
    pub(crate) fn run_slot(&mut self, n: u8, save: bool) {
        // One at a time: a load is about to replace the session.
        if self.saves.loading() {
            return;
        }
        let name = slot_file(n);
        let began = if save {
            self.cmd_save(&name, false, Origin::Slot(n))
        } else {
            self.cmd_load(&name, false, Origin::Slot(n))
        };
        if !began {
            let what = if save { "Save" } else { "Load" };
            self.refresh_slots(format!("{what} failed (see the console)"));
        }
    }

    /// The slots page, if it is the one showing, with its times as they are
    /// now and `notice` under its title.
    fn refresh_slots(&mut self, notice: String) {
        let Some(m) = self.pause.as_mut() else { return };
        let kind = match m.page().title.as_str() {
            "Save Game" => PageKind::Save,
            "Load Game" => PageKind::Load,
            _ => return,
        };
        let selected = m.selected();
        m.back();
        let page = self.slots_page(kind == PageKind::Save);
        let m = self.pause.as_mut().expect("the menu");
        m.push(page);
        m.select(selected);
        m.notice = notice;
        self.request_redraw();
    }
}
