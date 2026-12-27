//! The editor worked by hand, as scripts: presses, moves and releases in the
//! 2D views, clones, clips, conversions, wires, area selection, hiding, undo
//! and redo (`gestures/gestures.json`, on small maps). After each
//! step, what is selected and which objects are other than before is compared
//! with Fio's own recording, `gestures/recorded.txt`. A change of the editor
//! that is meant is recorded with `FIO_DIFF_BLESS=1`; read the difference in
//! git before you commit it.

use fio_editor::{default_registry, Arrow, Command, ComponentMode, Editor, Mods, Tool, ViewKind};
use fio_entities::EntityContext;
use fio_json::Value;
use fio_world::ObjectRef;
use std::path::{Path, PathBuf};

const ID_PREFIX: &str = "00000000-0000-4000-8000-";

fn dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/gestures")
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

/// The ids issued since the map file `source`, named by first appearance.
fn rename_ids(text: &str, source: &str, names: &mut Vec<String>) -> String {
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

/// `v` with its keys sorted and its numbers to a millionth.
fn tidy(v: &Value) -> Value {
    match v {
        Value::Object(m) => {
            let mut keys: Vec<_> = m.keys().filter(|k| !k.starts_with('_')).collect();
            keys.sort_unstable();
            let mut out = fio_json::Map::new();
            for k in keys {
                out.insert(k, tidy(m.get(k).unwrap()));
            }
            Value::Object(out)
        }
        Value::Array(a) => Value::Array(a.iter().map(tidy).collect()),
        // (-0.0 is 0.)
        Value::Float(f) => Value::Float((f * 1e6).round() / 1e6 + 0.0),
        v => v.clone(),
    }
}

/// Every object of the level, one a line.
fn objects(ed: &Editor, source: &str, names: &mut Vec<String>) -> Vec<String> {
    let level = ed.level_data();
    let mut out = Vec::new();
    for kind in ["brushes", "things"] {
        for v in level.get(kind).and_then(Value::as_array).unwrap() {
            let text = fio_json::dumps_compact(&tidy(v));
            out.push(format!("{kind} {}", rename_ids(&text, source, names)));
        }
    }
    out
}

fn selection(ed: &Editor) -> String {
    let of = |o: &ObjectRef| match o {
        ObjectRef::Brush(h) => format!(" brush {}", ed.world.brushes.row(*h).unwrap()),
        ObjectRef::Thing(h) => format!(" thing {}", ed.world.things.row(*h).unwrap()),
    };
    ed.selection.iter().map(of).collect()
}

fn object(ed: &Editor, v: &Value) -> ObjectRef {
    let e = v.as_array().unwrap();
    let i = e[1].as_i64().unwrap() as usize;
    match e[0].as_str().unwrap() {
        "brush" => ObjectRef::Brush(ed.world.brushes.handle(i)),
        _ => ObjectRef::Thing(ed.world.things.handle(i)),
    }
}

/// A command as the app sends it; an error it reports is not a failure
/// here (the level and selection tell).
fn run(ed: &mut Editor, c: Command) {
    ed.apply(&c);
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
                ..Default::default()
            };
            ed.press_2d(v, Tool::Select, pt(op.get("at").unwrap()), m, 1.0);
            ed.release_2d(m, 1.0);
        }
        "marquee" => {
            let v = view(op.get("view").unwrap());
            let m = Mods {
                shift: false,
                alt: op.get("alt").is_some_and(Value::truthy),
                ..Default::default()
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
        "gesture" => {
            let on = |k: &str| op.get(k).is_some_and(Value::truthy);
            let mods = Mods {
                shift: on("shift"),
                alt: on("alt"),
                ctrl: on("ctrl"),
            };
            let at = pt(op.get("from").unwrap());
            run(
                ed,
                Command::Press2d {
                    view: view(op.get("view").unwrap()),
                    tool: Tool::Select,
                    at,
                    mods,
                    zoom: 1.0,
                },
            );
            for p in op.get("path").unwrap().as_array().unwrap() {
                run(ed, Command::Move2d { at: pt(p) });
            }
            run(ed, Command::Release2d { mods, zoom: 1.0 });
        }
        "cmode" => {
            let mode = match op.get("mode").unwrap().as_str().unwrap() {
                "vertex" => ComponentMode::Vertex,
                "edge" => ComponentMode::Edge,
                "face" => ComponentMode::Face,
                _ => ComponentMode::Object,
            };
            run(ed, Command::SetComponentMode(mode));
        }
        "clip" => {
            let v = view(op.get("view").unwrap());
            run(ed, Command::SetClipMode(true));
            for k in ["a", "b"] {
                run(
                    ed,
                    Command::Press2d {
                        view: v,
                        tool: Tool::Select,
                        at: pt(op.get(k).unwrap()),
                        mods,
                        zoom: 1.0,
                    },
                );
                run(ed, Command::Release2d { mods, zoom: 1.0 });
            }
            run(
                ed,
                Command::Hover2d {
                    view: v,
                    at: pt(op.get("keep").unwrap()),
                    zoom: 1.0,
                },
            );
            run(
                ed,
                Command::ApplyClip {
                    split: op.get("split").is_some_and(Value::truthy),
                },
            );
            run(ed, Command::SetClipMode(false));
        }
        "gravity" => {
            let rows = op.get("brushes").unwrap().as_array().unwrap();
            let brushes = rows
                .iter()
                .map(|i| ed.world.brushes.handle(i.as_i64().unwrap() as usize))
                .collect();
            run(ed, Command::ToggleGravityVolumes(brushes));
        }
        "light_volume" => {
            let h = ed
                .world
                .brushes
                .handle(op.get("brush").unwrap().as_i64().unwrap() as usize);
            run(ed, Command::LightVolumeFromBrush(h));
        }
        "inside" => {
            let brush = ed
                .world
                .brushes
                .handle(op.get("brush").unwrap().as_i64().unwrap() as usize);
            run(
                ed,
                Command::SelectInside {
                    brush,
                    view: view(op.get("view").unwrap()),
                },
            );
        }
        "link" => {
            let (source, target) = (
                object(ed, op.get("from").unwrap()),
                object(ed, op.get("to").unwrap()),
            );
            run(ed, Command::Link { source, target });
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
                .map(|e| object(ed, e))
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
            run(ed, Command::Delete);
        }
        "place" => {
            let class = op.get("class").unwrap().as_str().unwrap();
            let (v, at) = (view(op.get("view").unwrap()), pt(op.get("at").unwrap()));
            if class == "PortalPair" {
                run(ed, Command::PlacePortalPair { view: v, at });
                return;
            }
            ed.place_entity(
                if class == "PropPhysics" {
                    "prop_physics"
                } else {
                    class
                },
                v,
                at,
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
            let _ = ed.area_select(kind, view(op.get("view").unwrap()), false);
        }
        other => panic!("unknown op {other}"),
    }
}

/// What one script does, step by step.
fn replay(script: &Value, out: &mut String) {
    use std::fmt::Write;
    let text = |k: &str| script.get(k).unwrap().as_str().unwrap();
    let source = std::fs::read_to_string(dir().join(text("map"))).unwrap();
    let doc = fio_json::parse(&source).unwrap();
    let reg = default_registry(None);
    let mut ed =
        Editor::load_doc(&doc, reg, EntityContext::deterministic(), || "x".into()).unwrap();
    let mut names = Vec::new();
    let mut before = objects(&ed, &source, &mut names);
    writeln!(out, "## {}", text("name")).unwrap();
    for step in script.get("steps").unwrap().as_array().unwrap() {
        apply(&mut ed, step);
        // The property panel shows the primary again after every step.
        ed.show_in_panel();
        let after = objects(&ed, &source, &mut names);
        writeln!(out, "> {}", fio_json::dumps_compact(step)).unwrap();
        writeln!(out, "selected:{}", selection(&ed)).unwrap();
        for gone in before.iter().filter(|o| !after.contains(o)) {
            // (What it was can be read further up; its id will do.)
            let kind = gone.split(' ').next().unwrap();
            let v = fio_json::parse(&gone[kind.len() + 1..]).unwrap();
            let own = v.get("id").or_else(|| v.get("properties")?.get("id"));
            writeln!(
                out,
                "- {kind} {}",
                own.and_then(Value::as_str).unwrap_or("?")
            )
            .unwrap();
        }
        for new in after.iter().filter(|o| !before.contains(o)) {
            writeln!(out, "+ {new}").unwrap();
        }
        before = after;
    }
}

#[test]
fn scripts_worked_by_hand_do_what_they_did() {
    let scripts =
        fio_json::parse_bytes(&std::fs::read(dir().join("gestures.json")).unwrap()).unwrap();
    let mut got = String::new();
    for script in scripts.as_array().unwrap() {
        replay(script, &mut got);
    }
    let path = dir().join("recorded.txt");
    if std::env::var_os("FIO_DIFF_BLESS").is_some() {
        std::fs::write(&path, &got).unwrap();
        return;
    }
    let want = std::fs::read_to_string(&path).unwrap();
    let mut script = "";
    let mut step = "";
    for (n, (g, w)) in got.lines().zip(want.lines()).enumerate() {
        assert_eq!(g, w, "line {} of recorded.txt: {script}, {step}", n + 1);
        if g.starts_with("## ") {
            script = g;
        } else if g.starts_with("> ") {
            step = g;
        }
    }
    assert_eq!(got.lines().count(), want.lines().count());
}
