//! Differential test against the Python editor.
//!
//! `diff/python/test_emit_editor_fixtures.py` drives an offscreen Python
//! `MainWindow` through scripted gestures and records, after every step, the
//! saved level and the selection. This replays the same steps through
//! `fio_editor::Editor` (the same press / move / release entry points the
//! app uses) and requires both to be identical: the level as compact JSON
//! (CRC-32 for large maps, and full structural equality where the fixture
//! carries the level) and the selection as `[kind, row]` pairs.
//!
//! Normalisation matches the emitter: sequential uuids renamed by first
//! appearance, `created` and `_flash_until` dropped.

use fio_editor::{default_registry, Arrow, Editor, Mods, Tool, ViewKind};
use fio_entities::EntityContext;
use fio_json::Value;
use fio_world::ObjectRef;
use std::path::{Path, PathBuf};

const ID_PREFIX: &str = "00000000-0000-4000-8000-";

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn view(v: &Value) -> ViewKind {
    match v.as_str().unwrap() {
        "top" => ViewKind::Top,
        "front" => ViewKind::Front,
        "side" => ViewKind::Side,
        other => panic!("view {other}"),
    }
}

fn pt(v: &Value) -> [f64; 2] {
    let a = v.as_array().unwrap();
    [a[0].as_f64().unwrap(), a[1].as_f64().unwrap()]
}

/// Whether `s` begins with a UUID as `str(uuid4())` writes it.
fn uuid_at(s: &str) -> Option<&str> {
    let id = s.get(..36)?;
    id.bytes()
        .enumerate()
        .all(|(i, c)| match i {
            8 | 13 | 18 | 23 => c == b'-',
            _ => c.is_ascii_hexdigit(),
        })
        .then_some(id)
}

/// Rename the ids issued since the map file `source` by first appearance
/// (the emitter's `normalise`): the editor's sequential ones, and those the
/// load gives objects without one or sharing one.
fn rename_ids(text: &str, source: &str) -> String {
    let mut names: Vec<String> = Vec::new();
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find('"') {
        out.push_str(&rest[..i + 1]);
        rest = &rest[i + 1..];
        let Some(id) = uuid_at(rest) else { continue };
        if !id.starts_with(ID_PREFIX) && source.contains(id) {
            continue;
        }
        let k = names.iter().position(|n| n == id).unwrap_or_else(|| {
            names.push(id.to_string());
            names.len() - 1
        });
        out.push_str(&format!("#{}", k + 1));
        rest = &rest[36..];
    }
    out.push_str(rest);
    out
}

fn normalised(ed: &Editor, source: &str) -> (String, Value) {
    let Value::Object(mut level) = ed.level_data() else {
        unreachable!()
    };
    level.remove("created");
    if let Some(Value::Array(bs)) = level.get_mut("brushes") {
        for b in bs {
            if let Value::Object(m) = b {
                m.remove("_flash_until");
            }
        }
    }
    let text = rename_ids(&fio_json::dumps_compact(&Value::Object(level)), source);
    let v = fio_json::parse(&text).unwrap();
    (text, v)
}

fn selection(ed: &Editor) -> Vec<(String, usize)> {
    ed.selection
        .iter()
        .map(|o| match o {
            ObjectRef::Brush(h) => ("brush".to_string(), ed.world.brushes.row(*h).unwrap()),
            ObjectRef::Thing(h) => ("thing".to_string(), ed.world.things.row(*h).unwrap()),
        })
        .collect()
}

/// The first path at which two values differ, for the failure message.
fn first_diff(a: &Value, b: &Value, path: &str) -> Option<String> {
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            let kx: Vec<_> = x.keys().collect();
            let ky: Vec<_> = y.keys().collect();
            if kx != ky {
                return Some(format!("{path}: keys {kx:?} vs {ky:?}"));
            }
            for (k, v) in x.iter() {
                if let Some(d) = first_diff(v, y.get(k).unwrap(), &format!("{path}.{k}")) {
                    return Some(d);
                }
            }
            None
        }
        (Value::Array(x), Value::Array(y)) => {
            if x.len() != y.len() {
                return Some(format!("{path}: length {} vs {}", x.len(), y.len()));
            }
            x.iter()
                .zip(y)
                .enumerate()
                .find_map(|(i, (p, q))| first_diff(p, q, &format!("{path}[{i}]")))
        }
        _ if a == b => None,
        _ => Some(format!(
            "{path}: {} vs {}",
            fio_json::dumps_compact(a),
            fio_json::dumps_compact(b)
        )),
    }
}

fn apply(ed: &mut Editor, op: &Value) {
    let mods = Mods::default();
    match op.get("op").and_then(Value::as_str).unwrap() {
        "load" | "tool" | "copy" if op.get("op").unwrap().as_str() != Some("copy") => {}
        "copy" => {
            ed.copy_selection();
        }
        "draw" => {
            let v = view(op.get("view").unwrap());
            ed.press_2d(v, Tool::Brush, pt(op.get("a").unwrap()), mods, 1.0);
            ed.move_2d(pt(op.get("b").unwrap()));
            ed.release_2d(mods, 1.0);
        }
        "click" => {
            let v = view(op.get("view").unwrap());
            let m = Mods {
                shift: op.get("shift").is_some_and(Value::truthy),
                alt: op.get("alt").is_some_and(Value::truthy),
            };
            ed.press_2d(v, Tool::Select, pt(op.get("at").unwrap()), m, 1.0);
            ed.release_2d(m, 1.0);
        }
        "marquee" => {
            let v = view(op.get("view").unwrap());
            let m = Mods {
                shift: false,
                alt: op.get("alt").is_some_and(Value::truthy),
            };
            ed.press_2d(
                v,
                Tool::Select,
                pt(op.get("a").unwrap()),
                Mods::default(),
                1.0,
            );
            ed.move_2d(pt(op.get("b").unwrap()));
            ed.release_2d(m, 1.0);
        }
        "drag" => {
            let v = view(op.get("view").unwrap());
            ed.press_2d(v, Tool::Select, pt(op.get("from").unwrap()), mods, 1.0);
            for p in op.get("path").unwrap().as_array().unwrap() {
                ed.move_2d(pt(p));
            }
            ed.release_2d(mods, 1.0);
        }
        "nudge" => {
            let key = match op.get("key").unwrap().as_str().unwrap() {
                "up" => Arrow::Up,
                "down" => Arrow::Down,
                "left" => Arrow::Left,
                _ => Arrow::Right,
            };
            ed.nudge(
                view(op.get("view").unwrap()),
                key,
                op.get("shift").is_some_and(Value::truthy),
            );
        }
        "select" => {
            let objs: Vec<ObjectRef> = op
                .get("objects")
                .unwrap()
                .as_array()
                .unwrap()
                .iter()
                .map(|e| {
                    let e = e.as_array().unwrap();
                    let i = e[1].as_i64().unwrap() as usize;
                    match e[0].as_str().unwrap() {
                        "brush" => ObjectRef::Brush(ed.world.brushes.handle(i)),
                        _ => ObjectRef::Thing(ed.world.things.handle(i)),
                    }
                })
                .collect();
            ed.set_selection(objs);
        }
        "clone" => {
            ed.clone_selection(Some(view(op.get("view").unwrap())));
        }
        "paste" => {
            ed.paste();
        }
        "delete" => {
            ed.delete_selection();
        }
        "place" => {
            let class = op.get("class").unwrap().as_str().unwrap();
            ed.place_entity(
                class,
                view(op.get("view").unwrap()),
                pt(op.get("at").unwrap()),
            )
            .unwrap();
        }
        "undo" => {
            ed.undo();
        }
        "redo" => {
            ed.redo();
        }
        "grid" => ed.grid.set(op.get("size").unwrap().as_f64().unwrap()),
        "hide" => {
            ed.hide_selection();
        }
        "unhide" => {
            ed.unhide_all();
        }
        "area" => {
            use fio_editor::area::AreaSelect;
            let kind = match op.get("kind").unwrap().as_str().unwrap() {
                "touching" => AreaSelect::Touching,
                "inside" => AreaSelect::Inside,
                "partial_tall" => AreaSelect::PartialTall,
                _ => AreaSelect::CompleteTall,
            };
            let skip = ed.locked_not_selectable_2d;
            let _ = ed.area_select(kind, view(op.get("view").unwrap()), skip);
        }
        "locked" => ed.locked_not_selectable_2d = op.get("on").is_some_and(Value::truthy),
        other => panic!("unknown op {other}"),
    }
}

fn replay(path: &Path) -> Result<usize, String> {
    let fx = fio_json::parse_bytes(&std::fs::read(path).unwrap()).unwrap();
    let map = repo().join(fx.get("map").unwrap().as_str().unwrap());
    let source = std::fs::read_to_string(&map).unwrap();
    let doc = fio_json::parse(&source).unwrap();
    let reg = default_registry(Some(&repo()));
    let mut ed =
        Editor::load_doc(&doc, reg, EntityContext::deterministic(), || "x".into()).unwrap();
    let steps = fx.get("steps").unwrap().as_array().unwrap();
    for (i, step) in steps.iter().enumerate() {
        let op = step.get("op").unwrap();
        apply(&mut ed, op);
        // The Python property panel re-shows the primary after every step.
        ed.show_in_panel();
        let what = format!("step {i} ({})", fio_json::dumps_compact(op));
        let (text, level) = normalised(&ed, &source);
        if let Some(want) = step.get("level") {
            if let Some(d) = first_diff(&level, want, "level") {
                return Err(format!("{what}: {d}"));
            }
        }
        let crc = fio_format::crc32::crc32(text.as_bytes()) as i64;
        let want_crc = step.get("crc").unwrap().as_i64().unwrap();
        if crc != want_crc {
            let counts = (ed.world.brushes.len(), ed.world.things.len());
            return Err(format!(
                "{what}: level CRC {crc} vs {want_crc} (counts {counts:?} vs {})",
                fio_json::dumps_compact(step.get("counts").unwrap())
            ));
        }
        let want_sel: Vec<(String, usize)> = step
            .get("selection")
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .map(|e| {
                let e = e.as_array().unwrap();
                (
                    e[0].as_str().unwrap().to_string(),
                    e[1].as_i64().unwrap() as usize,
                )
            })
            .collect();
        if selection(&ed) != want_sel {
            return Err(format!(
                "{what}: selection {:?} vs {want_sel:?}",
                selection(&ed)
            ));
        }
    }
    Ok(steps.len())
}

#[test]
fn editor_operations_match_python() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../diff/fixtures/editor");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        eprintln!("no editor fixtures: skipped");
        return;
    };
    let mut paths: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .collect();
    paths.sort();
    let mut failures = Vec::new();
    let mut total = 0;
    for p in &paths {
        match replay(p) {
            Ok(n) => {
                total += n;
                eprintln!(
                    "{}: {n} steps same",
                    p.file_name().unwrap().to_string_lossy()
                );
            }
            Err(e) => failures.push(format!("{}: {e}", p.file_name().unwrap().to_string_lossy())),
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {} scenarios differ:\n{}",
        failures.len(),
        paths.len(),
        failures.join("\n")
    );
    assert!(total > 0);
}
