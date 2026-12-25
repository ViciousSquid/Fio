//! Trace parity against the Python reference.
//!
//! `diff/python/emit_trace_fixtures.py` runs `tools/trace_play.py`'s session
//! (the real editor, Play, 600 fixed ticks of scripted input) and writes,
//! per map, every value that tool folds into its SHA-256, itemised per tick.
//! [`replay`] runs the same script through `fio-sim` and reports, per
//! component, the first tick at which Rust and Python disagree.
//!
//! A component is one of [`COMPONENTS`]. `Verdict::Same` means every frame
//! of the trace agreed exactly (floats bit for bit); `Verdict::Differs(t)`
//! names the first frame that did not (frame 0 is the map as loaded, before
//! Play). The overall goal of the port is every component `Same` on every
//! map, at which point the running digest is `tools/trace_play.py`'s.
//!
//! `tests/diff/trace_parity.json` is the ratchet: the verdicts the tree is known
//! to reach. `tests/trace.rs` fails when a component regresses below it and
//! tells you to raise it when one improves.

pub mod numpy;
pub mod tables;

use std::path::{Path, PathBuf};

use fio_entities::{EntityContext, EntityEnv, Registry};
use fio_format::ids::OsUuids;
use fio_json::Value;
use fio_sim::input::{Keys, TickInput};
use fio_sim::publish::Frame;
use fio_sim::sha256::Sha256;
use fio_sim::PlaySession;
use fio_world::World;

/// The components compared, in report order: simulation state, then the
/// published table columns (`fio_sim::publish`), then the running digest
/// (`tools/trace_play.py`'s own output; `Same` only when everything is).
pub const COMPONENTS: [&str; 21] = [
    "player_pos",
    "player_angle",
    "player_health",
    "thing_pos",
    "monsters",
    "counts",
    "brush_bounds",
    "brush_rot",
    "brush_hidden",
    "pos",
    "hidden",
    "class_bits",
    "sprite_key_id",
    "sprite_size",
    "monster_angle",
    "model_base_matrix",
    "render_alpha",
    "sprite_fixed_yaw",
    "model_recipe_id",
    "visible",
    "digest",
];

/// Outcome for one component of one map.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Agreed on every frame.
    Same,
    /// First frame (tick number; 0 = as loaded) that disagreed, and how.
    Differs(u64, String),
}

impl Verdict {
    /// Frames that agreed before the first divergence (`None` = all).
    pub fn first_bad(&self) -> Option<u64> {
        match self {
            Verdict::Same => None,
            Verdict::Differs(t, _) => Some(*t),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Report {
    pub map: String,
    pub ticks: u64,
    pub components: Vec<(&'static str, Verdict)>,
    /// Rust's running digest after the last frame (the `digest` component's
    /// own value, whatever Python's was): the whole published state of
    /// every tick, for comparing Rust with itself across machines.
    pub rust_digest: String,
}

impl Report {
    pub fn get(&self, name: &str) -> &Verdict {
        &self
            .components
            .iter()
            .find(|(n, _)| *n == name)
            .expect("component")
            .1
    }
}

/// What Python did and Fio does better, as Python did it, so that a Play can be
/// compared with its recordings: monsters that miss the terrain, a player whom
/// a wall that meets them throws up or down, leaves that stop for a box.
pub fn rules_of_python(s: &mut PlaySession) {
    s.grid.monsters_miss_terrain = true;
    s.players.body.boxes_throw = true;
    s.gameplay.state.movers.leaves_are_boxes = true;
}

/// The top of the repository (the workspace root), from this crate's manifest.
pub fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The file of the map `path`: where it says, or, for a map that is shipped
/// no more, or has changed since, where it is kept because Python's recordings
/// are of it (`tests/diff/fixtures/maps`, or a pack in `../assets` there).
pub fn map_file(path: &Path) -> PathBuf {
    let kept = path
        .file_name()
        .map(|name| workspace_root().join("tests/diff/fixtures/maps").join(name));
    kept.filter(|kept| fio_format::pack_maps::is_file(kept))
        .unwrap_or_else(|| path.to_path_buf())
}

/// Every trace fixture present, sorted by file name.
pub fn fixtures() -> Vec<PathBuf> {
    let dir = workspace_root().join("tests/diff/fixtures/trace");
    let mut out: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|d| {
            d.filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.extension().is_some_and(|e| e == "json"))
                .collect()
        })
        .unwrap_or_default();
    out.sort();
    out
}

/// Load a map as the editor does: core classes plus the shipped plugins.
pub fn load_world(path: &Path) -> Result<World, String> {
    let bytes = fio_format::pack_maps::read(&map_file(path))
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let doc = fio_json::parse_bytes(&bytes).map_err(|e| format!("{}: {e:?}", path.display()))?;
    load_world_doc(&doc)
}

/// [`load_world`] from a parsed map document (tests that build maps).
pub fn load_world_doc(doc: &Value) -> Result<World, String> {
    let mut reg = Registry::core(EntityEnv::default());
    fio_entities::plugins::register_shipped_plugins(&mut reg).map_err(|e| format!("{e:?}"))?;
    let mut cx = EntityContext::deterministic();
    let mut ids = OsUuids;
    let (world, _) = fio_world::load::load_map(doc, &reg, &mut cx, &mut ids, || {
        "1970-01-01T00:00:00".into()
    })
    .map_err(|e| format!("load_map: {e:?}"))?;
    Ok(world)
}

fn num(v: &Value) -> f64 {
    v.as_f64().unwrap_or(f64::NAN)
}

fn same(a: f64, b: f64) -> bool {
    a.to_bits() == b.to_bits() || (a == b)
}

/// A fixture frame's scripted input.
pub fn input_of(frame: &Value) -> TickInput {
    let Some(i) = frame.get("in") else {
        return TickInput::default();
    };
    let mut keys = Keys::NONE;
    for c in i.get("keys").and_then(Value::as_str).unwrap_or("").chars() {
        keys = keys
            | match c {
                'W' => Keys::W,
                'S' => Keys::S,
                'A' => Keys::A,
                'D' => Keys::D,
                ' ' => Keys::SPACE,
                'C' => Keys::C,
                '^' => Keys::SHIFT,
                _ => Keys::NONE,
            };
    }
    let m = i.get("mouse").and_then(Value::as_array);
    TickInput {
        keys,
        mouse: m.map(|m| (num(&m[0]), num(&m[1]))).unwrap_or((0.0, 0.0)),
        use_key: i.get("use").is_some_and(Value::truthy),
        shoot: i.get("shoot").is_some_and(Value::truthy),
        // Weapon slot keys (the combat fixtures only).
        weapon_slots: i
            .get("slots")
            .and_then(Value::as_array)
            .map(|a| a.iter().map(|v| num(v) as u8).collect())
            .unwrap_or_default(),
    }
}

struct Track {
    verdicts: Vec<(&'static str, Verdict)>,
}

impl Track {
    fn new() -> Self {
        Track {
            verdicts: COMPONENTS.iter().map(|n| (*n, Verdict::Same)).collect(),
        }
    }
    fn fail(&mut self, name: &str, tick: u64, why: impl FnOnce() -> String) {
        let slot = &mut self
            .verdicts
            .iter_mut()
            .find(|(n, _)| *n == name)
            .expect("component")
            .1;
        if *slot == Verdict::Same {
            *slot = Verdict::Differs(tick, why());
        }
    }
}

/// Replay one fixture through `fio-sim` and compare every frame.
pub fn replay(fixture: &Value) -> Result<Report, String> {
    let map = fixture
        .get("map")
        .and_then(Value::as_str)
        .ok_or("fixture has no map")?
        .to_string();
    let frames = fixture
        .get("frames")
        .and_then(Value::as_array)
        .ok_or("fixture has no frames")?;
    let ticks = fixture.get("ticks").and_then(Value::as_f64).unwrap_or(0.0) as u64;
    let mut world = load_world(&workspace_root().join(&map))?;
    // A streamed map's editor holds only the records resident around the
    // PlayerStart (frame 0); Play runs on the whole world.
    let edit = fio_sim::streaming::edit_view(&world);
    let mut track = Track::new();

    // The reference state, rebuilt from the deltas.
    let mut want_player: Option<[f64; 5]> = None;
    let mut want_things: Vec<Option<[f64; 3]>> = Vec::new();
    let mut want_monsters: Vec<Option<(f64, [bool; 4])>> = Vec::new();
    let mut want_count = [0usize; 3];
    let mut want_hash: Vec<(String, String)> = Vec::new();
    let mut published = Frame::default();
    let mut digest = Sha256::new();

    let mut session: Option<PlaySession> = None;
    for frame in frames {
        let t = num(frame.get("t").ok_or("frame has no t")?) as u64;
        if t == 1 {
            // (A light volume is parked by its middle in what Python recorded.)
            world.light_volumes_as_python = true;
            session = PlaySession::start(&mut world);
            if let Some(s) = session.as_mut() {
                rules_of_python(s);
                // Nor do they go by the streaming's tiers (`fio_ai::pace`).
                s.monsters.ai.same_pace = true;
            }
            if session.is_none() && fixture.get("play").is_some_and(Value::truthy) {
                track.fail("player_pos", 1, || "Rust did not start Play".into());
            }
        }
        if t >= 1 {
            if let Some(s) = session.as_mut() {
                s.step(&mut world, &input_of(frame));
            }
        }
        // -- fold this frame's deltas into the reference state --
        if let Some(p) = frame.get("player") {
            want_player = p
                .as_array()
                .map(|a| [num(&a[0]), num(&a[1]), num(&a[2]), num(&a[3]), num(&a[4])]);
        }
        if let Some(c) = frame.get("count") {
            for (k, name) in ["things", "brushes", "entities"].iter().enumerate() {
                if let Some(v) = c.get(name) {
                    want_count[k] = num(v) as usize;
                }
            }
        }
        want_things.resize(want_count[0].max(want_things.len()), None);
        want_monsters.resize(want_count[0].max(want_monsters.len()), None);
        for rec in frame
            .get("things")
            .and_then(Value::as_array)
            .map(|a| a.as_slice())
            .unwrap_or(&[])
        {
            let a = rec.as_array().ok_or("bad thing record")?;
            let i = num(&a[0]) as usize;
            if i >= want_things.len() {
                want_things.resize(i + 1, None);
            }
            want_things[i] = Some([num(&a[1]), num(&a[2]), num(&a[3])]);
        }
        for rec in frame
            .get("monsters")
            .and_then(Value::as_array)
            .map(|a| a.as_slice())
            .unwrap_or(&[])
        {
            let a = rec.as_array().ok_or("bad monster record")?;
            let i = num(&a[0]) as usize;
            if i >= want_monsters.len() {
                want_monsters.resize(i + 1, None);
            }
            want_monsters[i] = Some((
                num(&a[1]),
                [a[2].truthy(), a[3].truthy(), a[4].truthy(), a[5].truthy()],
            ));
        }

        if let Some(h) = frame.get("hash").and_then(Value::as_object) {
            for (k, v) in h.iter() {
                let v = v.as_str().unwrap_or("").to_string();
                match want_hash.iter_mut().find(|(n, _)| n == k) {
                    Some(slot) => slot.1 = v,
                    None => want_hash.push((k.to_string(), v)),
                }
            }
        }

        // -- publish, and fold the frame as trace_play._digest does --
        {
            let shown: &World = match (&session, &edit) {
                (None, Some(e)) => e,
                _ => &world,
            };
            PlaySession::publish(shown, session.as_ref(), &mut published);
        }
        // `tests/helpers/session.py::step`: the frame is projected inside
        // the logic tick, then the monster AI runs (every other tick).
        if t >= 1 {
            if let Some(s) = session.as_mut() {
                s.step_monster_ai(&mut world);
            }
        }
        // The world the oracle's `state.things` is: the resident view in
        // Edit on a streaming map, the live world otherwise.
        let shown: &World = match (&session, &edit) {
            (None, Some(e)) => e,
            _ => &world,
        };
        if let Some(s) = session.as_ref() {
            let p = &s.players.body;
            for v in [
                p.pos.x as f64,
                p.pos.y as f64,
                p.pos.z as f64,
                p.angle,
                s.player_health(),
            ] {
                digest.update(&v.to_le_bytes());
            }
        }
        for i in 0..shown.things.len() {
            let g = shown.things.pos[i];
            for v in [g.x, g.y, g.z] {
                digest.update(&v.to_le_bytes());
            }
            if &*shown.things.kind[i] == "monster" {
                let props = &shown.things.props[i];
                digest.update(
                    &props
                        .get("angle")
                        .and_then(Value::as_f64)
                        .unwrap_or(0.0)
                        .to_le_bytes(),
                );
                for k in ["dead", "awake", "is_shooting", "hidden"] {
                    let on = shown.things.live_value(i, k).is_some_and(Value::truthy);
                    digest.update(&[on as u8]);
                }
            }
        }
        let columns: Vec<(&str, Vec<u8>)> = numpy::names()
            .map(|name| (name, numpy::column(&published, name).unwrap_or_default()))
            .map(|(name, bytes)| (name, hang_the_globe(shown, name, bytes)))
            .collect();
        // (A table of no rows has nothing to digest.)
        for (_, bytes) in &columns {
            digest.update(bytes);
        }

        // -- compare --
        for (k, name) in [(1, "brushes"), (2, "entities")] {
            let got = if k == 1 {
                published.brushes.count()
            } else {
                published.entities.count()
            };
            if got != want_count[k] {
                track.fail("counts", t, || {
                    format!("{name}: rust {got} python {}", want_count[k])
                });
            }
        }
        for (name, want) in &want_hash {
            let Some(component) = COMPONENTS.iter().find(|c| **c == name.as_str()) else {
                continue;
            };
            match columns.iter().find(|c| c.0 == name.as_str()).map(|c| &c.1) {
                None => track.fail(component, t, || "not published by rust".into()),
                Some(bytes) => {
                    let got = &fio_sim::sha256::sha256_hex(bytes)[..16];
                    if got != want {
                        track.fail(component, t, || {
                            format!("{} bytes, sha rust {got} python {want}", bytes.len())
                        });
                    }
                }
            }
        }
        if let Some(want) = frame.get("digest").and_then(Value::as_str) {
            let got = &digest.clone().hexdigest()[..16];
            if got != want {
                track.fail("digest", t, || format!("rust {got} python {want}"));
            }
        }
        if let (Some(w), Some(s)) = (want_player, session.as_ref()) {
            let p = &s.players.body;
            let got = [p.pos.x as f64, p.pos.y as f64, p.pos.z as f64];
            if (0..3).any(|k| !same(got[k], w[k])) {
                track.fail("player_pos", t, || {
                    format!("rust {got:?} python {:?}", &w[..3])
                });
            }
            if !same(p.angle, w[3]) {
                track.fail("player_angle", t, || {
                    format!("rust {} python {}", p.angle, w[3])
                });
            }
            let health = s.player_health();
            if !same(health, w[4]) {
                track.fail("player_health", t, || {
                    format!("rust {health} python {}", w[4])
                });
            }
        }
        if shown.things.len() != want_count[0] {
            track.fail("counts", t, || {
                format!(
                    "things: rust {} python {}",
                    shown.things.len(),
                    want_count[0]
                )
            });
        }
        for (i, w) in want_things.iter().enumerate().take(want_count[0]) {
            let Some(w) = w else { continue };
            let Some(g) = shown.things.pos.get(i) else {
                track.fail("thing_pos", t, || format!("thing {i} missing in rust"));
                break;
            };
            let got = [g.x, g.y, g.z];
            if (0..3).any(|k| !same(got[k], w[k])) {
                let kind = shown.things.kind[i].to_string();
                track.fail("thing_pos", t, || {
                    format!("thing {i} ({kind}): rust {got:?} python {w:?}")
                });
                break;
            }
        }
        for (i, w) in want_monsters.iter().enumerate().take(want_count[0]) {
            let Some((angle, flags)) = w else { continue };
            let Some(props) = shown.things.props.get(i) else {
                track.fail("monsters", t, || format!("monster {i} missing in rust"));
                break;
            };
            let got_angle = props.get("angle").and_then(Value::as_f64).unwrap_or(0.0);
            let got = ["dead", "awake", "is_shooting", "hidden"]
                .map(|k| shown.things.live_value(i, k).is_some_and(Value::truthy));
            if !same(got_angle, *angle) || got != *flags {
                track.fail("monsters", t, || {
                    format!("monster {i}: rust angle {got_angle} {got:?} python angle {angle} {flags:?} (dead, awake, is_shooting, hidden)")
                });
                break;
            }
        }
    }
    if let Some(s) = session {
        s.stop(&mut world);
    }
    Ok(Report {
        map,
        ticks,
        components: track.verdicts,
        rust_digest: digest.hexdigest(),
    })
}

/// Python hangs Big World's marker, a globe, in the played map; this port
/// leaves it out (PARITY.md, "The shipped plugins"). Put back for the
/// comparison, so that everything else about those maps is still compared.
fn hang_the_globe(world: &World, name: &str, mut bits: Vec<u8>) -> Vec<u8> {
    if name != "class_bits" {
        return bits;
    }
    for (row, kind) in world.things.kind.iter().enumerate() {
        if kind.eq_ignore_ascii_case("bigworld") {
            if let Some(b) = bits.get_mut(row * 2) {
                *b |= fio_sim::entity_rows::ENT_MODE_BILLBOARD as u8;
            }
        }
    }
    bits
}

/// Replay a fixture file.
pub fn replay_file(path: &Path) -> Result<Report, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let doc = fio_json::parse_bytes(&bytes).map_err(|e| format!("{}: {e:?}", path.display()))?;
    replay(&doc)
}

/// One line per component: `same` or the first divergent tick.
pub fn render(report: &Report) -> String {
    let mut out = format!("{} ({} ticks)\n", report.map, report.ticks);
    for (name, v) in &report.components {
        match v {
            Verdict::Same => out.push_str(&format!("  {name:<14} same\n")),
            Verdict::Differs(t, why) => {
                out.push_str(&format!("  {name:<14} differs at tick {t}: {why}\n"))
            }
        }
    }
    out
}

/// The Rust Debug Tables export of `map` (a path; repo-relative paths are
/// read from the Python checkout root): Edit, or Play after `ticks` ticks of
/// `tools/trace_play.py`'s input. What `diff/python/export_debug_tables.py`
/// does to the Python editor.
pub fn export_tables(map: &Path, ticks: u64) -> Result<Vec<u8>, String> {
    let path = if map.exists() {
        map.to_path_buf()
    } else {
        workspace_root().join(map)
    };
    let mut world = load_world(&path)?;
    let (snap, _session) = fio_sim::debug_tables::scripted(&mut world, ticks);
    let extras = fio_sim::debug_tables::Extras {
        renderer: "-".into(),
        ..Default::default()
    };
    fio_sim::debug_tables::export_zip(&snap, &extras)
}
