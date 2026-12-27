//! Subtract, Hollow and Room: what is left is the old brush less the cut.

use fio_editor::{default_registry, Editor};
use fio_json::{Map, Value};
use fio_world::ObjectRef;

fn editor(brushes: &Value) -> Editor {
    let mut ed = Editor::new_map(default_registry(None), fio_entities::EntityContext::deterministic()).unwrap();
    let old: Vec<ObjectRef> = (0..ed.world.brushes.len()).map(|r| ObjectRef::Brush(ed.world.brushes.handle(r))).collect();
    ed.remove_objects("clear", &old);
    for b in brushes.as_array().unwrap() {
        ed.add_brush(b.as_object().unwrap().clone());
    }
    ed
}

fn records(ed: &Editor) -> Vec<Map> {
    ed.world.brushes.records.iter().map(|r| r.iter().filter(|(k, _)| *k != "id" && !k.starts_with('_')).map(|(k, v)| (k.clone(), v.clone())).collect()).collect()
}

fn v3(r: &Map, k: &str) -> [f64; 3] {
    r.get(k).unwrap().as_vec3().unwrap()
}

/// How much of box `a` is in box `b`.
fn shared(a: &Map, b: &Map) -> f64 {
    let (p, s, q, t) = (v3(a, "pos"), v3(a, "size"), v3(b, "pos"), v3(b, "size"));
    let side = |k: usize| (p[k] + s[k] / 2.0).min(q[k] + t[k] / 2.0) - (p[k] - s[k] / 2.0).max(q[k] - t[k] / 2.0);
    side(0).max(0.0) * side(1).max(0.0) * side(2).max(0.0)
}

fn volume(b: &Map) -> f64 {
    v3(b, "size").iter().product()
}

fn is_wall(r: &Map) -> bool {
    r.get("name").and_then(Value::as_str).unwrap().starts_with("wall")
}

/// `whole` is what `pieces` make, each apart from the others and from `hole`.
fn are_what_is_left(pieces: &[Map], whole: &Map, hole: &Map) {
    let near = |a: f64, b: f64| assert!((a - b).abs() < 1e-6 * volume(whole), "{a} {b}");
    for (i, p) in pieces.iter().enumerate() {
        near(shared(p, whole), volume(p));
        near(shared(p, hole), 0.0);
        for q in &pieces[..i] {
            near(shared(p, q), 0.0);
        }
        assert_eq!(p.get("textures").unwrap().get("top"), whole.get("textures").unwrap().get("top"));
    }
    near(pieces.iter().map(volume).sum(), volume(whole) - shared(whole, hole));
}

/// A wall 512 x 256 x 16 and a cutter.
fn wall_and(pos: [f64; 3], size: [f64; 3]) -> Editor {
    let skin = r#"{"north":"a.jpg","south":"b.jpg","east":"c.jpg","west":"d.jpg","top":"e.jpg","down":"f.jpg"}"#;
    let scene = format!(
        r#"[{{"id":"cut","name":"cut","pos":{pos:?},"size":{size:?}}},
            {{"id":"wall","name":"wall","pos":[0,128,0],"size":[512,256,16],"textures":{skin}}}]"#
    );
    editor(&fio_json::parse(&scene).unwrap())
}

#[test]
fn what_is_cut_away_is_the_cutter_and_no_more() {
    // A door, a corner, a window, and a cutter that only touches.
    for (pos, size, pieces) in [
        ([40.0, 48.0, 0.0], [64.0, 96.0, 64.0], 3),
        ([256.0, 256.0, 16.0], [100.0, 100.0, 33.0], 3),
        ([3.3, 60.0, 1.0], [20.0, 20.7, 6.0], 6),
        ([0.0, 320.0, 0.0], [128.0, 128.0, 128.0], 1),
    ] {
        let mut ed = wall_and(pos, size);
        let before = records(&ed);
        let h = ed.world.brushes.handle(0);
        ed.set_selection([ObjectRef::Brush(h)]);
        ed.subtract(h);
        let got = records(&ed);
        let walls: Vec<Map> = got.iter().filter(|r| is_wall(r)).cloned().collect();
        assert_eq!(walls.len(), pieces, "{pos:?}");
        are_what_is_left(&walls, &before[1], &before[0]);
        // One step, and back as it was.
        assert!(ed.undo());
        assert_eq!(records(&ed), before);
    }
    // A cutter around all of it leaves nothing.
    let mut ed = wall_and([0.0, 0.0, 0.0], [5000.0; 3]);
    let h = ed.world.brushes.handle(0);
    ed.subtract(h).unwrap();
    assert!(!records(&ed).iter().any(is_wall));
}

#[test]
fn hollow_and_room_leave_the_inside_free() {
    for room in [false, true] {
        let scene = r#"[{"id":"b","name":"b","pos":[10.5,-8,3],"size":[1024,300,777],"textures":{"top":"a.jpg"}}]"#;
        let mut ed = editor(&fio_json::parse(scene).unwrap());
        let before = records(&ed);
        let things = ed.world.things.len();
        let h = ed.world.brushes.handle(0);
        let out = if room { ed.make_room(h, 16.0) } else { ed.hollow(h, 16.0) };
        out.unwrap();
        assert_eq!(ed.world.brushes.len(), 6);
        // (The walls are 16 thick inside the box it was.)
        let mut inside = before[0].clone();
        inside.insert("size", Value::vec3([1024.0 - 32.0, 300.0 - 32.0, 777.0 - 32.0]));
        are_what_is_left(&records(&ed), &before[0], &inside);
        // A room is lit, from inside.
        let lights: Vec<_> = (things..ed.world.things.len()).map(|r| ed.world.things.pos[r]).collect();
        assert_eq!(lights.is_empty(), !room);
        assert!(lights.iter().all(|p| (p.x - 10.5).abs() < 496.0 && (p.y + 8.0).abs() < 134.0 && (p.z - 3.0).abs() < 372.5));
        assert!(ed.undo());
        assert_eq!((records(&ed), ed.world.things.len()), (before, things));
    }
}

#[test]
fn special_brushes_are_not_flattened_and_refusals_say_why() {
    let scene = r#"[{"id":"c","pos":[0,0,0],"size":[64,64,64]},
        {"id":"t","pos":[10,0,0],"size":[64,64,64],"is_trigger":true},
        {"id":"w","pos":[-10,0,0],"size":[64,64,64]},
        {"id":"l","pos":[0,900,0],"size":[64,64,64],"lock":true}]"#;
    let mut ed = editor(&fio_json::parse(scene).unwrap());
    let h = ed.world.brushes.handle(0);
    assert_eq!(ed.subtract_leaves(h), 1);
    let done = ed.subtract(h).unwrap();
    assert_eq!((done.cut, done.left), (1, 1));
    assert!(ed.world.brushes.records.iter().any(|r| r.get("is_trigger").is_some()));
    let locked = (0..ed.world.brushes.len()).find(|&r| ed.world.brushes.records[r].contains_key("lock")).unwrap();
    let locked = ed.world.brushes.handle(locked);
    assert!(ed.hollow(locked, 8.0).unwrap_err().contains("locked"));
    assert!(ed.hollow(ed.world.brushes.handle(1), 32.0).unwrap_err().contains("too small"));
}
