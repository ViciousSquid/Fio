//! Rotate 90°, Drop to Floor and Merge.

use fio_editor::{default_registry, Editor, ViewKind};
use fio_json::{Map, Value};
use fio_world::ObjectRef;

fn editor(brushes: &str) -> Editor {
    let mut ed = Editor::new_map(default_registry(None), fio_entities::EntityContext::deterministic()).unwrap();
    let old: Vec<ObjectRef> = (0..ed.world.brushes.len()).map(|r| ObjectRef::Brush(ed.world.brushes.handle(r))).collect();
    ed.remove_objects("clear", &old);
    for b in fio_json::parse(brushes).unwrap().as_array().unwrap() {
        ed.add_brush(b.as_object().unwrap().clone());
    }
    ed.set_selection([]);
    ed
}

fn pick(ed: &mut Editor, rows: &[usize]) {
    let of: Vec<_> = rows.iter().map(|r| ObjectRef::Brush(ed.world.brushes.handle(*r))).collect();
    ed.set_selection(of);
}

fn v3(r: &Map, k: &str) -> [f64; 3] {
    let a = r.get(k).unwrap().as_array().unwrap();
    std::array::from_fn(|i| a[i].as_f64().unwrap())
}

fn rec(ed: &Editor, id: &str) -> Map {
    ed.world.brushes.records.iter().find(|r| r.get("name").and_then(Value::as_str) == Some(id)).unwrap().clone()
}

fn no_ground(_: f64, _: f64) -> Option<f64> {
    None
}

/// Each face's texture and its angle, where it has one.
fn skin(r: &Map) -> Vec<(String, Option<Value>, f64)> {
    let of = |d: &str, k: &str| r.get(d).and_then(|m| m.get(k)).cloned();
    ["north", "south", "east", "west", "top", "down"]
        .map(|k| (k.to_string(), of("textures", k), of("uv_angle", k).and_then(|v| v.as_f64()).unwrap_or(0.0)))
        .to_vec()
}

const FLOOR: &str = r#"{"name":"floor","pos":[0,-8,0],"size":[512,16,512]}"#;

#[test]
fn a_quarter_turn_leaves_a_box_a_box_and_four_are_none() {
    let mut ed = editor(r#"[{"name":"a","pos":[64,0,32],"size":[128,32,64],"textures":{"north":"n.png","east":"e.png","top":"t.png"}}]"#);
    pick(&mut ed, &[0]);
    let before = rec(&ed, "a");
    let id = before.get("id").cloned();
    assert_eq!(ed.quarter_turn(ViewKind::Top, false), 1);
    let r = rec(&ed, "a");
    assert!(!r.contains_key("geometry"), "{r:?}");
    assert_eq!((v3(&r, "pos"), v3(&r, "size")), ([64.0, 0.0, 32.0], [64.0, 32.0, 128.0]));
    assert_eq!(r.get("id").cloned(), id);
    // Clockwise seen from above: north (+z, down the screen) goes west.
    let t = r.get("textures").unwrap();
    let at = |k: &str| t.get(k).and_then(Value::as_str);
    assert_eq!((at("west"), at("north"), at("top")), (Some("n.png"), Some("e.png"), Some("t.png")), "{t:?}");
    assert!(ed.undo());
    assert_eq!(rec(&ed, "a"), before);
    for view in [ViewKind::Top, ViewKind::Side, ViewKind::Front] {
        ed.quarter_turn(view, false);
        ed.quarter_turn(view, true);
        let r = rec(&ed, "a");
        assert_eq!((v3(&r, "pos"), v3(&r, "size")), (v3(&before, "pos"), v3(&before, "size")), "{view:?}");
        assert_eq!(skin(&r), skin(&before), "{view:?}");
        for _ in 0..4 {
            ed.quarter_turn(view, false);
        }
        assert_eq!(skin(&rec(&ed, "a")), skin(&before), "{view:?}");
    }
}

#[test]
fn things_drop_onto_what_is_below_them() {
    let drop = |brushes: &str, rows: &[usize]| {
        let mut ed = editor(brushes);
        pick(&mut ed, rows);
        let by = ed.drops(&no_ground).unwrap();
        ed.lower(&by);
        ed
    };
    let ed = drop(&format!(r#"[{FLOOR},{{"name":"a","pos":[0,200,0],"size":[64,64,64]}}]"#), &[1]);
    assert_eq!(v3(&rec(&ed, "a"), "pos"), [0.0, 32.0, 0.0]);
    // Onto the table in the way, not beside it or the wall it touches.
    let wall = r#"{"name":"wall","pos":[48,100,0],"size":[32,400,512]}"#;
    let table = r#"{"name":"table","pos":[-20,20,0],"size":[16,40,16]}"#;
    let ed = drop(&format!(r#"[{FLOOR},{{"name":"a","pos":[0,200,0],"size":[64,64,64]}},{wall},{table}]"#), &[1]);
    assert_eq!(v3(&rec(&ed, "a"), "pos"), [0.0, 72.0, 0.0]);
    // A stack comes down as one; sunk in the floor, up onto it.
    let ed = drop(&format!(r#"[{FLOOR},{{"name":"a","pos":[0,100,0],"size":[64,64,64]}},{{"name":"b","pos":[0,164,0],"size":[64,64,64]}}]"#), &[1, 2]);
    assert_eq!((v3(&rec(&ed, "a"), "pos")[1], v3(&rec(&ed, "b"), "pos")[1]), (32.0, 96.0));
    let ed = drop(&format!(r#"[{FLOOR},{{"name":"a","pos":[0,20,0],"size":[64,64,64]}}]"#), &[1]);
    assert_eq!(v3(&rec(&ed, "a"), "pos")[1], 32.0);
    // Resting already: nothing to do. Nothing below: said.
    let mut ed = editor(&format!(r#"[{FLOOR},{{"name":"a","pos":[0,32,0],"size":[64,64,64]}}]"#));
    pick(&mut ed, &[1]);
    assert_eq!(ed.drops(&no_ground), Ok(vec![]));
    pick(&mut ed, &[0]);
    assert!(ed.drops(&no_ground).unwrap_err().contains("nothing below"));
    assert_eq!(ed.drops(&|_, _| Some(-100.0)).unwrap()[0].1, 84.0);
}

#[test]
fn a_box_rests_on_a_slope_by_its_edge() {
    let mut ed = editor(r#"[{"name":"ramp","pos":[0,0,0],"size":[512,16,128]},{"name":"a","pos":[0,300,0],"size":[64,64,64]}]"#);
    let ramp = ed.world.brushes.handle(0);
    ed.begin("ramp");
    ed.edit_brush(ramp, |r| {
        fio_geometry::brush::rotate_brush(r, 45.0, fio_math::DVec3::new(0.0, 0.0, 1.0), None);
    });
    ed.commit();
    pick(&mut ed, &[1]);
    let down = ed.drops(&no_ground).unwrap()[0].1;
    // The ramp's top at the box's higher edge, x = 32.
    let top = 32.0 + 8.0 * 2f64.sqrt();
    assert!((268.0 - down - top).abs() < 0.02, "{down} {top}");
}

#[test]
fn brushes_that_make_one_solid_are_merged() {
    let mut ed = editor(
        r#"[{"name":"a","pos":[0,0,0],"size":[64,64,64],"textures":{"west":"w.png","east":"in.png"}},
            {"name":"b","pos":[64,0,0],"size":[64,64,64],"textures":{"west":"in.png","east":"e.png"}},
            {"name":"c","pos":[80,0,0],"size":[64,64,64]},
            {"name":"d","pos":[200,0,0],"size":[64,64,64]}]"#,
    );
    let id = rec(&ed, "a").get("id").cloned();
    pick(&mut ed, &[0, 1]);
    assert_eq!(ed.merge(), Ok(2));
    let r = rec(&ed, "a");
    assert_eq!((v3(&r, "pos"), v3(&r, "size")), ([32.0, 0.0, 0.0], [128.0, 64.0, 64.0]));
    assert!(!r.contains_key("geometry"));
    assert_eq!(r.get("id").cloned(), id);
    let t = r.get("textures").unwrap();
    assert_eq!((t.get("west").and_then(Value::as_str), t.get("east").and_then(Value::as_str)), (Some("w.png"), Some("e.png")));
    assert_eq!(ed.world.brushes.len(), 3);
    // Overlapping ones too; ones apart, or with a step, are not.
    pick(&mut ed, &[0, 1]);
    assert_eq!(ed.merge(), Ok(2));
    assert_eq!(v3(&rec(&ed, "a"), "size"), [144.0, 64.0, 64.0]);
    pick(&mut ed, &[0, 1]);
    assert!(ed.merge().unwrap_err().contains("gap"));
    assert_eq!(ed.world.brushes.len(), 2);
    assert!(ed.undo() && ed.undo());
    assert_eq!(ed.world.brushes.len(), 4);
}

#[test]
fn two_wedges_make_the_box_they_were_cut_from() {
    let mut ed = editor(r#"[{"name":"a","pos":[0,0,0],"size":[64,64,64]}]"#);
    pick(&mut ed, &[0]);
    let n = fio_math::DVec3::new(1.0, 1.0, 0.0).normalize_or_zero();
    assert_eq!(ed.clip_selection(fio_editor::clip::Cut { normal: n, offset: 5.0, keep_positive: true }, true), 1);
    assert_eq!(ed.selection.len(), 2);
    assert_eq!(ed.merge(), Ok(2));
    let r = &ed.world.brushes.records[0];
    assert_eq!(v3(r, "size").map(|v| v.round()), [64.0; 3]);
    let points = fio_geometry::brush::brush_points(r, &fio_geometry::brush::Solve);
    assert_eq!(points.len(), 8);
}

#[test]
fn the_wired_brush_is_the_one_kept() {
    let id = "0b7c1d8e-3f52-4a6b-9c0d-1e2f3a4b5c6d";
    let wire = format!(r#""io_connections":[{{"output":"OnUse","target":"b","target_id":"{id}","input":"Hide"}}]"#);
    let mut ed = editor(&format!(
        r#"[{{"name":"a","pos":[0,0,0],"size":[64,64,64]}},{{"name":"b","id":"{id}","pos":[64,0,0],"size":[64,64,64]}},
            {{"name":"s","pos":[900,0,0],"size":[64,64,64],{wire}}},{{"name":"t","pos":[964,0,0],"size":[64,64,64],"is_trigger":true}}]"#
    ));
    pick(&mut ed, &[0, 1]);
    assert_eq!(ed.merge(), Ok(2));
    let r = rec(&ed, "b");
    assert_eq!((r.get("id").and_then(Value::as_str), v3(&r, "size")), (Some(id), [128.0, 64.0, 64.0]));
    // Two wired ones, or a trigger: refused, and nothing changed.
    pick(&mut ed, &[0, 1]);
    assert!(ed.merge().unwrap_err().contains("connections"));
    pick(&mut ed, &[1, 2]);
    assert!(ed.merge().unwrap_err().contains("plain"));
    assert_eq!(ed.world.brushes.len(), 3);
}

#[test]
fn a_kept_side_holds_whatever_the_cursor_does() {
    use fio_editor::{clip::Keep, Command, Mods, Tool};
    let mut ed = editor(r#"[{"name":"a","pos":[0,0,0],"size":[64,64,64]}]"#);
    pick(&mut ed, &[0]);
    ed.apply(&Command::SetClipMode(true));
    let click = |ed: &mut Editor, at: [f64; 2]| {
        ed.apply(&Command::Press2d { view: ViewKind::Top, tool: Tool::Select, at, mods: Mods::default(), zoom: 1.0 });
        ed.apply(&Command::Release2d { mods: Mods::default(), zoom: 1.0 });
    };
    click(&mut ed, [0.0, -64.0]);
    click(&mut ed, [0.0, 64.0]);
    let hover = |ed: &mut Editor, x: f64| {
        ed.apply(&Command::Hover2d { view: ViewKind::Top, at: [x, 0.0], zoom: 1.0 });
        ed.manip.clip.unwrap().keeps()
    };
    assert_ne!(hover(&mut ed, -50.0), hover(&mut ed, 50.0));
    let chosen = hover(&mut ed, 50.0);
    ed.apply(&Command::KeepClip(chosen));
    assert_eq!(hover(&mut ed, -50.0), chosen);
    ed.apply(&Command::KeepClip(Keep::Both));
    ed.apply(&Command::ApplyClip { split: false });
    assert_eq!(ed.world.brushes.len(), 2);
}

#[test]
fn what_is_selected_snaps_onto_the_grid_without_changing_size() {
    let mut ed = editor(
        r#"[{"name":"a","pos":[35,9,-70],"size":[64,32,64]},{"name":"odd","pos":[100.5,0,0],"size":[10,16,16]},
            {"name":"g1","pos":[3,8,8],"size":[16,16,16],"brush_group":"g"},{"name":"g2","pos":[23,8,8],"size":[16,16,16],"brush_group":"g"}]"#,
    );
    let was = ed.world.brushes.records.clone();
    ed.grid.snap = false;
    // Nothing selected: nothing to move.
    assert!(ed.off_grid().is_empty());
    pick(&mut ed, &[0, 1, 2]);
    assert_eq!(ed.snap_selection(), 4, "the group goes whole");
    assert!(ed.grid.snap);
    let at = |ed: &Editor, n: &str| v3(&rec(ed, n), "pos");
    // Sides at 3..67 and -102..-38 go to 0..64 and -96..-32; -7..25 to 0..32 or -16..16.
    assert_eq!(at(&ed, "a"), [32.0, 16.0, -64.0]);
    assert!(rec(&ed, "a").get("pos").unwrap().as_array().unwrap().iter().all(|v| matches!(v, Value::Int(_))));
    // The nearer side goes: 95.5 to 96.
    assert_eq!((at(&ed, "odd")[0], v3(&rec(&ed, "odd"), "size")), (101.0, [10.0, 16.0, 16.0]));
    assert_eq!(at(&ed, "g2")[0] - at(&ed, "g1")[0], 20.0);
    // All are on it now, at this grid; at a coarser one they are not.
    assert!(ed.off_grid().is_empty());
    ed.undo();
    assert_eq!(ed.world.brushes.records, was, "one step");
    ed.redo();
    ed.grid.size = 128;
    assert!(!ed.off_grid().is_empty());
}

#[test]
fn a_curve_and_a_turned_brush_snap_too() {
    let mut ed = editor(r#"[{"name":"b","pos":[7,16,300],"size":[70,32,64]}]"#);
    ed.apply(&fio_editor::Command::Curve(fio_editor::CurveCommand::Create { kind: "bevel".into(), grid: (3, 3), at: [35.0, 3.0, -61.0] }));
    pick(&mut ed, &[0]);
    assert_eq!(ed.quarter_turn(ViewKind::Top, false), 1);
    pick(&mut ed, &[0, 1]);
    let shapes: Vec<_> = ed.world.brushes.records.iter().map(|r| fio_editor::pick::brush_bounds(r)).collect();
    assert!(ed.snap_selection() > 0);
    for (r, (lo, hi)) in ed.world.brushes.records.iter().zip(shapes) {
        let (a, b) = fio_editor::pick::brush_bounds(r);
        for k in 0..3 {
            assert!(((b[k] - a[k]) - (hi[k] - lo[k])).abs() < 1e-6, "same size");
            assert!([a[k], b[k]].iter().any(|v| (v / 16.0 - (v / 16.0).round()).abs() < 1e-6), "{a:?} {b:?}");
        }
    }
}
