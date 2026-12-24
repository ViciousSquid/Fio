//! The curve commands against Python's (`editor/curve_commands.py`, run by
//! `diff/python/emit_curve_command_fixtures.py`), and what is one undo step.

use fio_editor::curves::PointRef;
use fio_editor::{BendCommand, BendPart, BendSettings, Command, CurveCommand, Editor, Mods, Outcome, PointCommand, Tool, ViewKind};
use fio_geometry::patch;
use fio_geometry::patch_tools::{needs_cap_kind, Along, CapKind};
use fio_json::Value;
use fio_world::ObjectRef;

fn editor() -> Editor {
    let mut ed = Editor::new_map(fio_editor::default_registry(None), fio_entities::EntityContext::deterministic()).unwrap();
    ed.grid.size = 16;
    ed
}

fn curve(ed: &mut Editor, c: CurveCommand) -> Outcome {
    ed.apply(&Command::Curve(c))
}

fn num(v: &Value) -> f64 {
    v.as_f64().unwrap()
}

fn nums<const N: usize>(v: &Value) -> [f64; N] {
    let a = v.as_array().unwrap();
    std::array::from_fn(|i| num(&a[i]))
}

/// Equal, numbers to within `tol`.
fn same(a: &Value, b: &Value, tol: f64) -> bool {
    match (a, b) {
        (Value::Array(a), Value::Array(b)) => a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(a, b, tol)),
        _ => match (a.as_f64(), b.as_f64()) {
            (Some(a), Some(b)) => (a - b).abs() <= tol,
            _ => a == b,
        },
    }
}

fn along(s: &str) -> Along {
    if s.ends_with("rows") { Along::Rows } else { Along::Columns }
}

fn command(ed: &Editor, op: &[Value], pressed: &mut [f64; 3]) -> Command {
    use BendCommand as B;
    let s = |i: usize| op[i].as_str().unwrap();
    let int = |i: usize| op[i].as_i64().unwrap();
    let view_of = |axis: usize| ViewKind::ALL.into_iter().find(|v| v.depth_axis() == axis).unwrap();
    let flat = |view: ViewKind, p: [f64; 3]| {
        let (u, v) = view.axes();
        [p[u], p[v]]
    };
    let bend = |b: BendCommand| Command::Curve(CurveCommand::Bend(b));
    Command::Curve(match s(0) {
        "select" => {
            let all = op[1..].iter().map(|i| ObjectRef::Brush(ed.world.brushes.handle(i.as_i64().unwrap() as usize)));
            return Command::Select(all.collect());
        }
        "create" => CurveCommand::Create {
            kind: s(1).into(),
            grid: (int(2) as usize, int(3) as usize),
            at: [32.0, 0.0, -64.0],
        },
        "resize" => CurveCommand::Resize { rows: int(1) as i32, cols: int(2) as i32, at: op[3].as_i64() },
        "transpose" => CurveCommand::Transpose,
        "redisperse" => {
            CurveCommand::Redisperse { along: along(s(1)), between: s(1).starts_with("intermediate") }
        }
        "space" => CurveCommand::Space(along(s(1))),
        "invert" => CurveCommand::Invert,
        "cap_texture" => CurveCommand::CapTexture,
        "cap" => {
            // The dialog's first entry, where it asks.
            let asks = ed.single_curve("Cap").is_ok_and(|h| needs_cap_kind(ed.world.brushes.record(h).unwrap()));
            CurveCommand::Cap(match op[1].as_str() {
                Some("endcap") => Some(CapKind::EndCap),
                Some(_) => Some(CapKind::Bevel),
                None => asks.then_some(CapKind::Bevel),
            })
        }
        "thicken" => CurveCommand::Thicken { amount: num(&op[1]), seams: op[2].truthy(), group: op[3].truthy() },
        "collision" => CurveCommand::Collision { curves: ed.selected_curves(), on: op[1].truthy() },
        "group" => {
            return Command::SetBrushField {
                brush: ed.world.brushes.handle(int(1) as usize),
                key: "brush_group".into(),
                value: op[2].clone(),
            }
        }
        "bend" => return bend(B::Begin { view: view_of(int(1) as usize) }),
        "set" => {
            let m = op[1].as_object().unwrap();
            let f = |k: &str| m.get(k).map(num);
            return bend(B::Set(BendSettings {
                axis: f("axis").map(|a| a as usize),
                pos: f("pos"),
                other_side: None,
                radius: f("radius"),
                angle: f("angle"),
            }));
        }
        "turn" => return bend(B::Turn(num(&op[1]))),
        "other_side" => return bend(B::OtherSide),
        "bend_size" => return bend(B::Resize(int(1) as i32)),
        "release" => return bend(B::Release),
        "end" => return bend(B::End { keep: op[1].truthy() }),
        "press" | "drag" => {
            let b = ed.bending().unwrap();
            let view = view_of(b.axis);
            let g = b.gizmo(view).unwrap();
            if s(0) == "press" {
                let part = if s(1) == "angle" { BendPart::Handle } else { BendPart::Circle };
                let out = if part == BendPart::Handle { g.reach } else { 0.0 };
                *pressed = (g.centre + g.handle * out).to_array();
                return bend(B::Press { view, part, at: flat(view, *pressed) });
            }
            let off: [f64; 3] = nums(&op[1]);
            let at = std::array::from_fn(|k| pressed[k] + off[k]);
            return bend(B::Drag { at: flat(view, at), free: op[2].truthy() });
        }
        k => panic!("{k}"),
    })
}

#[test]
fn commands_do_as_pythons() {
    let text = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/diff/fixtures/curves/commands.json")).unwrap();
    let doc = fio_json::parse_bytes(&text).unwrap();
    let mut seen = 0;
    for (n, case) in doc.as_array().unwrap().iter().enumerate() {
        let case = case.as_object().unwrap();
        let mut ed = editor();
        if let Some(Value::Object(b)) = case.get("box") {
            ed.world.insert_brush_at(0, b.clone());
        }
        let start = ed.map_text(true).unwrap().0;
        let mut pressed = [0.0; 3];
        for (i, step) in case.get("steps").unwrap().as_array().unwrap().iter().enumerate() {
            let step = step.as_object().unwrap();
            let get = |k: &str| step.get(k).unwrap();
            let op = get("op").as_array().unwrap();
            let at = format!("case {n} step {i} {}", op[0].as_str().unwrap());
            let name = op[0].as_str().unwrap();
            let out = if name == "grid" {
                ed.apply(&Command::GridDouble)
            } else {
                let c = command(&ed, op, &mut pressed);
                let out = ed.apply(&c);
                if name == "press" {
                    // The fixture's press moves by its small offset at once.
                    let off = &op[2];
                    let drag = [Value::from("drag"), off.clone(), Value::Bool(false)];
                    let c = command(&ed, &drag, &mut pressed);
                    ed.apply(&c);
                }
                out
            };
            seen += 1;
            if let (Outcome::Toast(got), Some(want)) = (&out, get("toast").as_array()) {
                let want = (want[0].as_str().unwrap(), want[1].truthy());
                let got = match got {
                    Ok(m) => (m.as_str(), false),
                    Err(m) => (m.as_str(), true),
                };
                assert_eq!(got, want, "{at}");
            } else if name != "select" {
                assert_eq!(matches!(out, Outcome::Toast(_)), get("toast").as_array().is_some(), "{at}: {out:?}");
            }
            // Grouping by hand is a step here and none in the fixture.
            let brushes = get("brushes").as_array().unwrap();
            assert_eq!(ed.world.brushes.len(), brushes.len(), "{at}");
            for (r, want) in brushes.iter().enumerate() {
                let rec = &ed.world.brushes.records[r];
                let want = want.as_object().unwrap();
                for (k, v) in want.iter() {
                    match k.as_ref() as &str {
                        "texture" => assert_eq!(&patch::material_texture(rec), v, "{at}"),
                        "patch" => {
                            let p = rec.get("patch").unwrap().as_object().unwrap();
                            for (k, v) in v.as_object().unwrap().iter() {
                                let got = p.get(k).unwrap_or_else(|| panic!("{at}: no {k}"));
                                assert!(same(got, v, 1e-6), "{at}: brush {r} {k}: {got:?} {v:?}");
                            }
                        }
                        k => {
                            let got = rec.get(k).unwrap_or_else(|| panic!("{at}: no {k}"));
                            assert!(same(got, v, 1e-6), "{at}: brush {r} {k}: {got:?} {v:?}");
                        }
                    }
                }
            }
            let want: Vec<usize> = get("selected").as_array().unwrap().iter().map(|v| v.as_i64().unwrap() as usize).collect();
            let got: Vec<usize> = ed
                .selection
                .iter()
                .map(|o| match o {
                    ObjectRef::Brush(h) => ed.world.brushes.row(*h).unwrap(),
                    _ => unreachable!(),
                })
                .collect();
            assert_eq!(got, want, "{at}");
            match (ed.bending(), get("bend").as_object()) {
                (None, None) => {}
                (Some(b), Some(want)) => {
                    let w = |k: &str| num(want.get(k).unwrap());
                    assert_eq!(b.axis as f64, w("axis"), "{at}");
                    for (k, got) in [("pos", b.pos), ("side", b.side), ("steps", b.steps), ("radius", b.radius), ("angle", b.angle)] {
                        assert!((got - w(k)).abs() < 1e-6, "{at}: {k} {got} {}", w(k));
                    }
                    for (axis, want) in want.get("gizmos").unwrap().as_array().unwrap().iter().enumerate() {
                        let view = ViewKind::ALL.into_iter().find(|v| v.depth_axis() == axis).unwrap();
                        match (b.gizmo(view), want.as_object()) {
                            (None, None) => {}
                            (Some(g), Some(w)) => {
                                let v3 = |k: &str| nums::<3>(w.get(k).unwrap());
                                let near = |a: [f64; 3], b: [f64; 3]| (0..3).all(|k| (a[k] - b[k]).abs() < 1e-6);
                                assert_eq!(g.active, w.get("active").unwrap().truthy(), "{at}");
                                assert!(near(g.centre.to_array(), v3("centre")), "{at}");
                                assert!(near(g.handle.to_array(), v3("handle")), "{at}");
                                assert!((g.reach - num(w.get("reach").unwrap())).abs() < 1e-6, "{at}");
                            }
                            (a, b) => panic!("{at}: gizmo {axis}: {a:?} {b:?}"),
                        }
                    }
                }
                (a, b) => panic!("{at}: bend {a:?} {b:?}"),
            }
        }
        // Every step comes back undone.
        while ed.undo() {}
        assert_eq!(ed.map_text(true).unwrap().0, start, "case {n}: undone");
    }
    assert_eq!(seen, 1495);
}

fn cylinder() -> (Editor, fio_world::Handle) {
    let mut ed = editor();
    curve(&mut ed, CurveCommand::Create { kind: "cylinder".into(), grid: (3, 3), at: [0.0, 64.0, 0.0] });
    let h = ed.selected_curves()[0];
    curve(&mut ed, CurveCommand::Points(PointCommand::Edit(true)));
    (ed, h)
}

fn grid_of(ed: &Editor, h: fio_world::Handle) -> patch::Grid {
    patch::world_grid(ed.world.brushes.record(h).unwrap()).unwrap()
}

/// A drag box over a whole row, seen from the front.
fn take_row(ed: &mut Editor, h: fio_world::Handle, row: usize, add: bool) {
    let y = grid_of(ed, h).at(row, 0).y;
    let area = Some(([400.0, y + 4.0], [-400.0, y - 4.0]));
    curve(ed, CurveCommand::Points(PointCommand::Box { view: ViewKind::Front, area, add }));
}

/// Vertex Mode takes a curve's control points; every way out of it lets go.
#[test]
fn vertex_mode_is_the_curves_points() {
    use fio_editor::component::ComponentMode as M;
    let (mut ed, h) = cylinder();
    ed.apply(&Command::SetComponentMode(M::Object));
    assert!(ed.point_curves().is_empty());
    ed.apply(&Command::SetComponentMode(M::Vertex));
    assert_eq!(ed.point_curves(), [h]);
    take_row(&mut ed, h, 0, false);
    // Choosing it again keeps what is chosen.
    ed.apply(&Command::SetComponentMode(M::Vertex));
    assert!(!ed.chosen_points().is_empty());
    ed.apply(&Command::SetComponentMode(M::Edge));
    assert!(ed.point_curves().is_empty() && ed.chosen_points().is_empty());
    ed.apply(&Command::SetComponentMode(M::Vertex));
    ed.apply(&Command::SetClipMode(true));
    assert!(ed.point_curves().is_empty());
}

/// `tests/curves/test_curve_point_marquee.py`.
#[test]
fn a_drag_box_takes_rows_and_one_point_moves_them_all() {
    let (mut ed, h) = cylinder();
    let before = grid_of(&ed, h);
    take_row(&mut ed, h, 0, false);
    assert_eq!(ed.chosen_points().len(), before.width);
    take_row(&mut ed, h, 2, true);
    assert_eq!(ed.chosen_points().len(), 2 * before.width);
    take_row(&mut ed, h, 2, false);
    let steps = ed.history.undo_len();
    let point: PointRef = ed.chosen_points()[0];
    curve(&mut ed, CurveCommand::Points(PointCommand::Press { point, add: false, axes: vec![0, 1] }));
    for dy in [8.0, 16.0, 24.0, 33.0] {
        curve(&mut ed, CurveCommand::Points(PointCommand::Drag([0.0, dy, 0.0])));
    }
    let out = curve(&mut ed, CurveCommand::Points(PointCommand::Release));
    assert!(matches!(out, Outcome::Changed(Some(_))));
    let after = grid_of(&ed, h);
    for r in 0..3 {
        for c in 0..before.width {
            let want = before.at(r, c).y + if r == 2 { 32.0 } else { 0.0 };
            assert!((after.at(r, c).y - want).abs() < 1e-9);
        }
    }
    assert_eq!(ed.history.undo_len(), steps + 1);
    // A click beside them lets them go; the curve stays selected.
    curve(&mut ed, CurveCommand::Points(PointCommand::Box { view: ViewKind::Front, area: None, add: false }));
    assert!(ed.chosen_points().is_empty());
    assert_eq!(ed.selected_curves(), [h]);
}

#[test]
fn a_held_point_put_back_or_not_moved_is_no_step() {
    let (mut ed, h) = cylinder();
    let (before, steps) = (grid_of(&ed, h), ed.history.undo_len());
    let press = |ed: &mut Editor| {
        curve(ed, CurveCommand::Points(PointCommand::Press { point: (h, 4), add: false, axes: vec![0, 1] }));
    };
    press(&mut ed);
    curve(&mut ed, CurveCommand::Points(PointCommand::Drag([64.0, 0.0, 0.0])));
    curve(&mut ed, CurveCommand::Points(PointCommand::Cancel));
    press(&mut ed);
    assert_eq!(curve(&mut ed, CurveCommand::Points(PointCommand::Release)), Outcome::Changed(None));
    assert_eq!((grid_of(&ed, h).points, ed.history.undo_len()), (before.points, steps));
    // A point is found under the pointer in 2D and in 3D.
    let p = ed.point_position((h, 4)).unwrap();
    let hit = ed.point_at_2d(ViewKind::Top, [p.x + 1.0, p.z], 9.0).unwrap();
    let at = ed.point_position(hit).unwrap();
    assert!((at.x - p.x).abs() < 1e-9 && (at.z - p.z).abs() < 1e-9);
    let eye = p + fio_math::DVec3::new(300.0, 40.0, 0.0);
    assert_eq!(ed.point_at_3d(eye, p - eye, 0.01), Some((h, 4)));
}

#[test]
fn an_edit_during_a_bend_keeps_the_bend_and_undo_takes_it_back() {
    let (mut ed, h) = cylinder();
    let before = grid_of(&ed, h);
    let steps = ed.history.undo_len();
    let bend = |ed: &mut Editor, b| curve(ed, CurveCommand::Bend(b));
    bend(&mut ed, BendCommand::Begin { view: ViewKind::Front });
    bend(&mut ed, BendCommand::Turn(45.0));
    // The bend has the mouse.
    ed.apply(&Command::Press2d { view: ViewKind::Front, tool: Tool::Select, at: [900.0, 900.0], mods: Mods::default(), zoom: 1.0 });
    assert!(ed.bending().is_some() && ed.selected_curves() == [h]);
    ed.apply(&Command::Hide);
    assert!(ed.bending().is_none());
    assert_eq!(ed.history.undo_len(), steps + 2);
    ed.apply(&Command::Undo);
    assert_ne!(grid_of(&ed, h).points, before.points);
    ed.apply(&Command::Undo);
    assert_eq!(grid_of(&ed, h).points, before.points);
}
