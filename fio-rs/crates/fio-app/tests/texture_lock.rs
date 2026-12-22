//! Texture Lock off, against the picture itself: every point of the world a
//! brush's face covers is drawn with the same texel before and after the
//! brush is moved and resized.

use fio_app::mapview::brush_mesh;
use fio_editor::Editor;
use fio_entities::EntityContext;
use fio_json::{Map, Value};

const PX: (u32, u32) = (64, 32);

/// One drawn face: its normal, and `uv = m * p + t` over its plane.
struct Drawn {
    normal: [f32; 3],
    corner: [f64; 3],
    uv: [f64; 2],
    grad: [[f64; 3]; 2],
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn drawn(rec: &Map) -> Vec<Drawn> {
    let (mut v, mut ix) = (Vec::new(), Vec::new());
    let mut tex = |_: &str| (0, PX);
    assert!(brush_mesh(
        rec,
        fio_world::store::brush_flags_of(rec),
        &mut v,
        &mut ix,
        Some(&mut tex)
    ));
    let mut out: Vec<Drawn> = Vec::new();
    for t in ix.chunks_exact(3) {
        let c = [0, 1, 2].map(|k| v[t[k] as usize]);
        let normal = [c[0][3], c[0][4], c[0][5]];
        if out.iter().any(|d| d.normal == normal) {
            continue;
        }
        let p = c.map(|c| [0, 1, 2].map(|k| f64::from(c[k])));
        let uv = c.map(|c| [f64::from(c[10]), f64::from(c[11])]);
        let (a, b) = (sub(p[1], p[0]), sub(p[2], p[0]));
        let (aa, ab, bb) = (dot(a, a), dot(a, b), dot(b, b));
        let det = aa * bb - ab * ab;
        let grad = [0, 1].map(|i| {
            let (da, db) = (uv[1][i] - uv[0][i], uv[2][i] - uv[0][i]);
            let (x, y) = ((da * bb - db * ab) / det, (db * aa - da * ab) / det);
            [0, 1, 2].map(|k| a[k] * x + b[k] * y)
        });
        out.push(Drawn {
            normal,
            corner: p[0],
            uv: uv[0],
            grad,
        });
    }
    out
}

/// The texel `d` shows at `p` (0 to 1 each way), as if its plane ran on.
fn texel(d: &Drawn, p: [f64; 3]) -> [f64; 2] {
    [0, 1].map(|i| d.uv[i] + dot(d.grad[i], sub(p, d.corner)))
}

#[track_caller]
fn same_picture(before: &Map, after: &Map, faces: usize) {
    let (a, b) = (drawn(before), drawn(after));
    assert_eq!((a.len(), b.len()), (faces, faces));
    for x in &a {
        let y = b
            .iter()
            .find(|y| y.normal == x.normal)
            .expect("the same faces");
        for p in [
            [0.0; 3],
            [100.0, 0.0, 0.0],
            [0.0, 70.0, 0.0],
            [0.0, 0.0, -90.0],
            [33.0, 21.0, 77.0],
        ] {
            let (u, w) = (texel(x, p), texel(y, p));
            for i in 0..2 {
                let off = (u[i] - w[i]).rem_euclid(1.0);
                assert!(
                    off.min(1.0 - off) < 2e-3,
                    "{:?} at {p:?}: {u:?} {w:?}\n{before:?}\n{after:?}",
                    x.normal
                );
            }
        }
    }
}

fn editor(rec: &str) -> (Editor, fio_world::Handle) {
    let registry = fio_editor::default_registry(None);
    let cx = EntityContext::deterministic();
    let mut ed = Editor::new_map(registry, cx).unwrap();
    let Value::Object(rec) = fio_json::parse(rec).unwrap() else {
        panic!()
    };
    let made = ed.add_records("Add", &[rec], &[]);
    let fio_world::ObjectRef::Brush(h) = made[0] else {
        panic!()
    };
    ed.set_selection([made[0]]);
    ed.texture_lock = false;
    for name in ed.natural_textures() {
        ed.texture_sizes
            .insert(name, (f64::from(PX.0), f64::from(PX.1)));
    }
    (ed, h)
}

fn set(ed: &mut Editor, h: fio_world::Handle, key: &str, v: [f64; 3]) {
    assert!(ed.set_brush_field(h, key, Value::Array(v.map(Value::Float).to_vec())));
}

const BOX: &str = r#"{"name": "B", "pos": [0.0, 32.0, 0.0], "size": [128.0, 64.0, 96.0], "operation": "add",
 "textures": {"north": "a.jpg", "south": "b.jpg", "east": "c.jpg", "west": "d.jpg", "top": "e.jpg", "down": "f.jpg"},
 "uv_scale": {"north": [2.0, 1.5], "east": [-1.0, 3.0], "top": [0.5, 2.0]},
 "uv_shift": {"north": [0.25, 0.5], "down": [0.125, 0.0]},
 "uv_angle": {"south": 90.0, "west": 180.0MORE}NATURAL}"#;

fn boxed(more: &str, natural: &str) -> String {
    BOX.replace("MORE", more).replace("NATURAL", natural)
}

#[test]
fn a_box_moves_and_grows_under_its_textures() {
    for (more, natural) in [
        ("", ""),
        (
            "",
            r#", "uv_natural": {"north": true, "top": true, "south": true}"#,
        ),
    ] {
        let (mut ed, h) = editor(&boxed(more, natural));
        let first = ed.world.brushes.record(h).unwrap().clone();
        for k in 1..6 {
            let k = f64::from(k);
            set(&mut ed, h, "pos", [24.0 * k, 32.0 - 8.0 * k, 10.0 * k]);
            same_picture(&first, ed.world.brushes.record(h).unwrap(), 6);
            set(
                &mut ed,
                h,
                "size",
                [128.0 + 32.0 * k, 64.0 + 16.0 * k, 96.0 - 8.0 * k],
            );
            same_picture(&first, ed.world.brushes.record(h).unwrap(), 6);
        }
        // Undone in one step each, back to the letter.
        for _ in 0..10 {
            assert!(ed.undo());
        }
        assert_eq!(ed.world.brushes.record(h), Some(&first));
    }
}

/// A face turned part of the way keeps its place when moved.
#[test]
fn a_face_at_an_angle_keeps_its_place() {
    let (mut ed, h) = editor(&boxed(r#", "top": 30.0, "north": 12.5"#, ""));
    let first = ed.world.brushes.record(h).unwrap().clone();
    set(&mut ed, h, "pos", [40.0, 8.0, -24.0]);
    same_picture(&first, ed.world.brushes.record(h).unwrap(), 6);
}

#[test]
fn an_angled_brush_and_a_dragged_one_keep_them_too() {
    let (mut ed, h) = editor(&boxed("", ""));
    let turned = |ed: &mut Editor| {
        let mut rec = ed.world.brushes.record(h).unwrap().clone();
        assert!(fio_geometry::brush::rotate_brush(
            &mut rec,
            30.0,
            fio_math::DVec3::new(0.0, 1.0, 0.0),
            None
        ));
        ed.set_brush_record(h, "Turn", rec);
    };
    turned(&mut ed);
    let first = ed.world.brushes.record(h).unwrap().clone();
    // The arrow keys: Editor's own move of the selection.
    for _ in 0..3 {
        assert!(ed.nudge(
            fio_editor::grid::ViewKind::Top,
            fio_editor::editor::Arrow::Left,
            true
        ));
    }
    let moved = ed.world.brushes.record(h).unwrap().clone();
    assert_ne!(moved, first);
    same_picture(&first, &moved, 6);
}

#[test]
fn locked_nothing_but_the_brush_changes() {
    let (mut ed, h) = editor(&boxed("", ""));
    ed.texture_lock = true;
    let mut want = ed.world.brushes.record(h).unwrap().clone();
    set(&mut ed, h, "pos", [8.0, 8.0, 8.0]);
    want.insert("pos", Value::Array(vec![Value::Float(8.0); 3]));
    assert_eq!(ed.world.brushes.record(h), Some(&want));
}

/// A side dragged by its handle: out, held still, back, then somewhere else.
#[test]
fn a_dragged_side_shows_more_of_the_texture() {
    use fio_editor::command::Command;
    use fio_editor::gesture::{Mods, Tool};
    use fio_editor::grid::ViewKind;
    for natural in ["", r#", "uv_natural": {"north": true, "top": true}"#] {
        let (mut ed, h) = editor(&boxed("", natural));
        let first = ed.world.brushes.record(h).unwrap().clone();
        let mods = Mods::default();
        ed.apply(&Command::Press2d {
            view: ViewKind::Top,
            tool: Tool::Select,
            at: [64.0, 0.0],
            mods,
            zoom: 1.0,
        });
        for x in [96.0, 160.0, 160.0, 64.0, 64.0, 32.0, 192.0] {
            ed.apply(&Command::Move2d { at: [x, 0.0] });
            let now = ed.world.brushes.record(h).unwrap();
            let size = now.get("size").and_then(Value::as_array).unwrap()[0]
                .as_f64()
                .unwrap();
            assert_eq!(size, x + 64.0);
            same_picture(&first, now, 6);
        }
        ed.apply(&Command::Release2d { mods, zoom: 1.0 });
        same_picture(&first, ed.world.brushes.record(h).unwrap(), 6);
        assert!(ed.undo());
        assert_eq!(ed.world.brushes.record(h), Some(&first));
    }
}
