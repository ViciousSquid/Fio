//! The Surface Inspector's operations, Autocaulk and the Decal tool's
//! arithmetic, and the undo steps a burst makes.

use fio_editor::decal_edit::{self, Frame, HandleId};
use fio_editor::face_texture::{self as ft, Steps};
use fio_editor::{Command, Editor, Outcome, ViewKind};
use fio_json::{Map, Value};
use fio_math::DVec3;

/// A box 256 x 96 x 48, one picture on every face.
fn a_box() -> Map {
    let mut textures = Map::new();
    for t in fio_geometry::faces::FACE_TAGS {
        textures.insert(t, Value::Str("Dev/512.jpg".into()));
    }
    let mut rec = Map::new();
    rec.insert("id", Value::Str("box".into()));
    rec.insert("pos", Value::vec3([8.0, 16.0, -32.0]));
    rec.insert("size", Value::vec3([256.0, 96.0, 48.0]));
    rec.insert("textures", Value::Object(textures));
    rec
}

#[test]
fn a_faces_mapping_is_read_and_changed() {
    let size = (128.0, 128.0);
    let rec = a_box();
    assert_eq!(ft::face_extent(&rec, "east"), (48.0, 96.0));
    assert_eq!(ft::face_extent(&rec, "top"), (256.0, 48.0));
    assert_eq!(ft::face_extent(&rec, "south"), (256.0, 96.0));
    let t = ft::get_transform(&rec, "east", Some(size));
    assert_eq!(t.texture.as_deref(), Some("Dev/512.jpg"));
    assert_eq!(
        (t.shift, t.scale, t.angle, t.natural),
        ((0.0, 0.0), (1.0, 1.0), 0.0, false)
    );

    // Scale, shift, angle and whether it is of its picture's own size.
    let after = |change: &dyn Fn(&mut Map)| {
        let mut out = rec.clone();
        change(&mut out);
        // Only that face is changed.
        let other = ft::get_transform(&out, "west", Some(size));
        assert_eq!((other.scale, other.angle), ((1.0, 1.0), 0.0));
        let t = ft::get_transform(&out, "east", Some(size));
        (t.scale, t.shift, t.angle, t.natural)
    };
    let none = (0.0, 0.0);
    assert_eq!(
        after(&|b| ft::apply_fit(b, "east", (2.0, 1.5))),
        ((2.0, 1.5), none, 0.0, false)
    );
    // 48 x 96 units of a picture of 128.
    assert_eq!(
        after(&|b| ft::apply_natural(b, "east", size)),
        ((0.375, 0.75), none, 0.0, true)
    );
    assert_eq!(
        after(&|b| ft::apply_axial(b, "east", size)),
        ((0.375, 0.75), none, 0.0, false)
    );
    assert_eq!(
        after(&|b| ft::flip(b, "east", true, false)),
        ((-1.0, 1.0), none, 0.0, false)
    );
    assert_eq!(
        after(&|b| drop(ft::turn(b, "east", -90.0))),
        ((1.0, 1.0), none, 270.0, false)
    );
    let steps = Steps {
        shift: (0.125, 0.25),
        scale: (0.5, 0.0),
        angle: 45.0,
    };
    let odd = ft::Set {
        shift: Some((0.2, 0.3)),
        scale: Some((1.3, 1.1)),
        angle: Some(50.0),
        ..Default::default()
    };
    let snapped = after(&|b| {
        ft::set_transform(b, "east", &odd);
        ft::match_grid(b, "east", &steps);
    });
    assert_eq!(snapped, ((1.5, 1.1), (0.25, 0.25), 45.0, false));
}

fn editor(brushes: &Value) -> Editor {
    let mut level = Map::new();
    level.insert("brushes", brushes.clone());
    level.insert("things", Value::Array(Vec::new()));
    Editor::load_doc(
        &Value::Object(level),
        fio_editor::default_registry(None),
        fio_entities::EntityContext::deterministic(),
        || "2026-01-01T00:00:00".into(),
    )
    .unwrap()
}

/// Two boxes side by side, one twice as tall, and a door against the end.
const ROW: &str = r#"[
    {"id": "a", "pos": [0, 32, 0], "size": [64, 64, 64], "textures": {"east": "a.jpg", "west": "a.jpg", "top": "a.jpg"}},
    {"id": "b", "pos": [64, 64, 0], "size": [64, 128, 64], "textures": {"east": "a.jpg", "west": "a.jpg", "top": "a.jpg"}},
    {"id": "t", "pos": [0, 96, 0], "size": [64, 64, 64], "is_trigger": true}]"#;

#[test]
fn autocaulk_hides_the_faces_a_solid_covers_in_one_step() {
    let mut ed = editor(&fio_json::parse(ROW).unwrap());
    let before = ed.world.brushes.records.clone();
    let said = ed.apply(&Command::Autocaulk);
    // The short one's east face; the tall one's west face, whose middle is
    // at the short one's edge. Not the top, where only a trigger is.
    assert_eq!(
        said,
        Outcome::Toast(Ok("Autocaulk applied: caulked 2 face(s)".into()))
    );
    let hidden = |row: usize, tag: &str| {
        let r = fio_geometry::faces::box_record(&ed.world.brushes.records[row], tag);
        r.texture
            .is_some_and(|t| fio_geometry::faces::is_nodraw_texture(&t))
    };
    assert!(hidden(0, "east") && hidden(1, "west"));
    assert!(!hidden(0, "west") && !hidden(0, "top") && !hidden(1, "east"));
    assert_eq!(ed.history.undo_len(), 1);
    ed.undo();
    assert_eq!(ed.world.brushes.records, before);
}

#[test]
fn a_decal_is_thrown_outlined_and_resized() {
    let near = |a: f64, b: f64| assert!((a - b).abs() <= 1e-3, "{a} {b}");
    // On a floor it is thrown down.
    let (yaw, pitch) = decal_edit::orientation_from_normal(DVec3::Y);
    assert_eq!((yaw, pitch), (0.0, -90.0));
    let mut props = Map::new();
    for (k, v) in [
        ("width", 120.0),
        ("height", 50.0),
        ("depth", 32.0),
        ("yaw", yaw),
        ("pitch", pitch),
        ("roll", 0.0),
    ] {
        props.insert(k, Value::Float(v));
    }
    let throw = decal_edit::throw(&props);
    near((throw + DVec3::Y).length(), 0.0);
    let pos = DVec3::new(13.0, 40.5, -7.25);
    let frame = Frame::of(pos, &props).unwrap();
    assert!(frame.contains(pos + throw * 15.9) && !frame.contains(pos + throw * 16.1));
    let top = ViewKind::Top;
    let outline = decal_edit::outline(&frame, top);
    for (a, b) in outline.iter().zip([
        [-12.0, 52.75],
        [-12.0, -67.25],
        [38.0, -67.25],
        [38.0, 52.75],
    ]) {
        near(a[0], b[0]);
        near(a[1], b[1]);
    }
    let handles = decal_edit::handles(&frame, top);
    assert_eq!(handles.len(), 4);
    for (id, at) in &handles {
        assert_eq!(decal_edit::handle_at(&frame, top, *at, 1.0), Some(*id));
    }
    // From the side a flat one has only its length to take hold of.
    assert_eq!(decal_edit::handles(&frame, ViewKind::Front).len(), 2);

    // Its width by the handle at z -67.25, 21.9 further out: the other end
    // stays; on the grid; and with its shape kept.
    let id = HandleId { axis: 0, sign: 1.0 };
    for (grid, keep, z, width, height) in [
        (None, false, -18.2, 141.9, 50.0),
        (Some(16.0), false, -21.625, 148.75, 50.0),
        (None, true, -18.2, 141.9, 59.125),
    ] {
        let (p, w, h) = decal_edit::resize(&frame, id, [50.3, -89.15], top, grid, keep).unwrap();
        near(w, width);
        near(h, height);
        near((p - DVec3::new(13.0, 40.5, z)).length(), 0.0);
    }
}

fn shift_east(ed: &Editor, v: f64) -> Vec<Command> {
    let mut rec = ed.world.brushes.records[0].clone();
    ft::set_transform(
        &mut rec,
        "east",
        &ft::Set {
            shift: Some((v, 0.0)),
            ..Default::default()
        },
    );
    vec![Command::SetBrushRecord {
        brush: ed.world.brushes.handle(0),
        label: "Texture".into(),
        record: rec,
    }]
}

fn turn(ed: &mut Editor, run: u64, v: f64) {
    let commands = shift_east(ed, v);
    ed.apply(&Command::Burst {
        run,
        label: "Texture".into(),
        commands,
    });
}

fn shift(ed: &Editor) -> f64 {
    ft::get_transform(&ed.world.brushes.records[0], "east", None)
        .shift
        .0
}

#[test]
fn a_run_of_edits_is_one_step_until_something_comes_between() {
    let mut ed = editor(&fio_json::parse(ROW).unwrap());
    for v in [1.0, 2.0, 3.0] {
        turn(&mut ed, 7, v);
    }
    assert_eq!(ed.history.undo_len(), 1);
    // Another run, another step.
    turn(&mut ed, 8, 4.0);
    assert_eq!(ed.history.undo_len(), 2);
    ed.undo();
    assert_eq!(shift(&ed), 3.0);
    ed.undo();
    assert_eq!(shift(&ed), 0.0);
    ed.redo();
    assert_eq!(shift(&ed), 3.0);
    // Undone and gone on with: a step of its own.
    ed.undo();
    turn(&mut ed, 7, 5.0);
    assert_eq!((ed.history.undo_len(), ed.history.redo_len()), (1, 0));
    // An edit that changes nothing makes no step.
    turn(&mut ed, 9, 5.0);
    assert_eq!(ed.history.undo_len(), 1);
}

#[test]
fn only_a_brush_clip_on_every_side_becomes_a_plain_one() {
    let mut rec = Map::new();
    rec.insert("is_door", Value::Bool(true));
    let mut textures = Map::new();
    for t in fio_geometry::faces::FACE_TAGS {
        textures.insert(t, Value::Str("tools/clip.jpg".into()));
    }
    textures.insert("top", Value::Str("Dev/512.jpg".into()));
    rec.insert("textures", Value::Object(textures));
    assert_eq!(ft::settle_clip(&mut rec), None);
    assert!(rec.get("is_door").is_some());
    let clip = ft::Set {
        texture: Some("tools/clip.jpg".into()),
        ..Default::default()
    };
    ft::set_transform(&mut rec, "top", &clip);
    assert_eq!(
        ft::settle_clip(&mut rec).as_deref(),
        Some("Brush is a clip brush now -- always solid, unseen in Play: dropped door")
    );
    assert!(rec.get("is_door").is_none());
}
