//! What the tests that play whole maps share: loading a map, reading an
//! input that is written down, and Fio's own recordings.
//!
//! A recording is what Fio itself did, kept in `tests/diff` so that a change
//! of it is seen: digests ([`digest_of_play`], [`check_digests`]) of the whole
//! state, and plays told in words (`tests/plays.rs`). `FIO_DIFF_BLESS=1`
//! writes them anew, after a change that is meant.

pub mod columns;
pub mod tables;

use std::path::{Path, PathBuf};

use fio_entities::{EntityContext, EntityEnv, Registry};
use fio_format::ids::OsUuids;
use fio_json::{Map, Value};
use fio_sim::input::{Keys, TickInput};
use fio_sim::publish::Frame;
use fio_sim::sha256::Sha256;
use fio_sim::PlaySession;
use fio_world::World;

/// The top of the repository (the workspace root), from this crate's manifest.
pub fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Load a map as the editor does: a file, or a map of a pack.
pub fn load_world(path: &Path) -> Result<World, String> {
    let bytes =
        fio_format::pack_maps::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let doc = fio_json::parse_bytes(&bytes).map_err(|e| format!("{}: {e:?}", path.display()))?;
    load_world_doc(&doc)
}

/// [`load_world`] from a parsed map document (tests that build maps).
pub fn load_world_doc(doc: &Value) -> Result<World, String> {
    let reg = Registry::core(EntityEnv::default());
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

/// An input written down: `{"keys": "WASD ^C", "mouse": [x, y], "use": true,
/// "shoot": true, "slots": [2]}`, each only where it is.
pub fn input_of(i: &Value) -> TickInput {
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
        weapon_slots: i
            .get("slots")
            .and_then(Value::as_array)
            .map(|a| a.iter().map(|v| num(v) as u8).collect())
            .unwrap_or_default(),
    }
}

/// The digest of a play of the map at `path`: `ticks` ticks of the scripted
/// walk ([`TickInput::trace_play`]), and at every one of them the player, the
/// things, the monsters and all that is published to be drawn. The first
/// frame is the map as loaded, before Play.
pub fn digest_of_play(path: &Path, ticks: u64) -> Result<String, String> {
    let mut world = load_world(path)?;
    // (Of a streamed map the editor holds what is round the PlayerStart.)
    let edit = fio_sim::streaming::edit_view(&world);
    let mut digest = Sha256::new();
    let mut frame = Frame::default();
    let shown = edit.as_ref().unwrap_or(&world);
    PlaySession::publish(shown, None, &mut frame);
    fold(&mut digest, shown, None, &frame);
    let mut s = PlaySession::start(&mut world).ok_or("no Play: no PlayerStart?")?;
    for t in 1..=ticks {
        s.step(&mut world, &TickInput::trace_play(t));
        PlaySession::publish(&world, Some(&s), &mut frame);
        s.step_monster_ai(&mut world);
        fold(&mut digest, &world, Some(&s), &frame);
    }
    s.stop(&mut world);
    Ok(digest.hexdigest())
}

fn fold(digest: &mut Sha256, world: &World, s: Option<&PlaySession>, frame: &Frame) {
    if let Some(s) = s {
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
    for i in 0..world.things.len() {
        for v in world.things.pos[i].to_array() {
            digest.update(&v.to_le_bytes());
        }
        if &*world.things.kind[i] == "monster" {
            let angle = world.things.props[i].get("angle").and_then(Value::as_f64);
            digest.update(&angle.unwrap_or(0.0).to_le_bytes());
            for k in ["dead", "awake", "is_shooting", "hidden"] {
                let on = world.things.live_value(i, k).is_some_and(Value::truthy);
                digest.update(&[on as u8]);
            }
        }
    }
    for name in columns::names() {
        // (A table of no rows has nothing to digest.)
        digest.update(&columns::column(frame, name).unwrap_or_default());
    }
}

/// Holds digests to those in `tests/diff/portable_digests.json`, which are
/// the same on every system; with `FIO_DIFF_BLESS=1` writes them there.
pub fn check_digests(now: &[(String, String)]) {
    let path = workspace_root().join("tests/diff/portable_digests.json");
    let read = std::fs::read(&path).ok();
    let mut kept = read
        .and_then(|b| fio_json::parse_bytes(&b).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_else(Map::new);
    if std::env::var_os("FIO_DIFF_BLESS").is_some() {
        for (name, digest) in now {
            kept.insert(name.as_str(), Value::Str(digest.clone()));
        }
        let text = fio_json::dumps_indent(&Value::Object(kept), 1);
        std::fs::write(&path, text + "\n").expect("write digests");
        return;
    }
    let wrong: Vec<String> = now
        .iter()
        .filter(|(name, digest)| kept.get(name).and_then(Value::as_str) != Some(digest))
        .map(|(name, digest)| format!("{name}: {digest} (file says {:?})", kept.get(name)))
        .collect();
    assert!(
        wrong.is_empty(),
        "not as in {}:\n  {}",
        path.display(),
        wrong.join("\n  ")
    );
}

/// The Debug Tables export of `map` (a path; one that is not there is sought
/// from the workspace's root): in Edit, or in Play after `ticks` ticks of the
/// scripted walk ([`TickInput::trace_play`]).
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
