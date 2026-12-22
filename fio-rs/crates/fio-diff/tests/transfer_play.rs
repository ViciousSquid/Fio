//! Every map there is, packed in one Fio and played in another beside the
//! map it was made of: the same world to the last bit of every brush, thing
//! and wire, and the same game tick for tick.

use fio_format::package_export::{export, Hooks, Progress};
use fio_format::package_session::PackageSession;
use fio_json::{Map, Value};
use fio_sim::input::TickInput;
use fio_sim::session::PlaySession;
use fio_world::World;
use std::path::{Path, PathBuf};

const TICKS: u64 = 240;

fn repo() -> PathBuf {
    fio_diff::workspace_root().join("..")
}

/// Where two documents first differ.
fn differ(a: &Value, b: &Value, at: &str) -> Option<String> {
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            let missing = x.keys().chain(y.keys()).find(|k| x.contains_key(k) != y.contains_key(k));
            missing.map(|k| format!("{at}.{k} is in one only")).or_else(|| x.iter().find_map(|(k, v)| differ(v, y.get(k)?, &format!("{at}.{k}"))))
        }
        (Value::Array(x), Value::Array(y)) if x.len() == y.len() => {
            x.iter().zip(y).enumerate().find_map(|(i, (v, w))| differ(v, w, &format!("{at}[{i}]")))
        }
        _ => (fio_json::dumps_compact(a) != fio_json::dumps_compact(b))
            .then(|| format!("{at}: {:.200} became {:.200}", fio_json::dumps_compact(a), fio_json::dumps_compact(b))),
    }
}

fn state(w: &World, s: &PlaySession) -> Value {
    let p = &s.players.body;
    let player = [p.pos.x as f64, p.pos.y as f64, p.pos.z as f64, p.angle, s.player_health()].map(Value::Float).to_vec();
    let mut all = Map::new();
    all.insert("player", Value::Array(player));
    all.insert("level", w.to_level());
    all.insert("places", Value::Array(w.things.pos.iter().flat_map(|p| [p.x, p.y, p.z]).map(Value::Float).collect()));
    Value::Object(all)
}

/// `None`: the same.
fn compare(name: &str, dir: &Path) -> Option<String> {
    let (a, root) = (dir.join(name.trim_end_matches(".json")), repo());
    std::fs::create_dir_all(a.join("maps")).unwrap();
    std::fs::create_dir_all(a.join("assets")).unwrap();
    // As the editor saves it now, whatever version it was of.
    let first = fio_diff::load_world(&root.join("maps").join(name)).unwrap();
    let mut level = first.to_level();
    if let Value::Object(m) = &mut level {
        m.insert("version", Value::Int(fio_format::level::MAP_VERSION));
    }
    let file = a.join("maps").join(name);
    std::fs::write(&file, fio_json::dumps(&level, &Default::default())).unwrap();
    let hooks = Hooks { own_maps: &[], font_file: &|_| String::new() };
    let pak = a.join("world.fiopak");
    export(&a, &pak, &Map::new(), &file, &hooks, &Progress::default()).unwrap();
    let session = PackageSession::open(&pak).unwrap();
    let (packed, note) = session.load_map(&format!("maps/{name}")).unwrap();
    if let Some(n) = note {
        return Some(n);
    }

    let mut here = fio_diff::load_world(&file).unwrap();
    let mut there = fio_diff::load_world_doc(&Value::Object(packed)).unwrap();
    if let Some(d) = differ(&here.to_level(), &there.to_level(), "") {
        return Some(d);
    }
    let (Some(mut p), Some(mut q)) = (PlaySession::start_in(&mut here, &root), PlaySession::start_in(&mut there, &root)) else {
        return None;
    };
    for t in 1..=TICKS {
        let input = TickInput::trace_play(t);
        for (w, s) in [(&mut here, &mut p), (&mut there, &mut q)] {
            s.step(w, &input);
            s.step_monster_ai(w);
        }
        if t % 20 == 0 {
            if let Some(d) = differ(&state(&here, &p), &state(&there, &q), "") {
                return Some(format!("tick {t}: {d}"));
            }
        }
    }
    None
}

#[test]
fn every_map_is_and_plays_the_same_from_a_package() {
    let dir = std::env::temp_dir().join(format!("fio-transfer-play-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut maps: Vec<String> = std::fs::read_dir(repo().join("maps")).unwrap().filter_map(|e| e.ok()?.file_name().into_string().ok()).collect();
    maps.retain(|n| n.ends_with(".json"));
    maps.sort();
    assert!(maps.len() > 30);
    let bad: Vec<String> = maps.iter().filter_map(|m| Some(format!("{m}: {}", compare(m, &dir)?))).collect();
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(bad.is_empty(), "{} of {}:\n{}", bad.len(), maps.len(), bad.join("\n"));
}
