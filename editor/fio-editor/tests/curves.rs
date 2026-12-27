//! The curve commands, and what is one undo step.

use fio_editor::curves::PointRef;
use fio_editor::{BendCommand, Command, CurveCommand, Editor, Mods, Outcome, PointCommand, Tool, ViewKind};
use fio_geometry::patch;
use fio_world::ObjectRef;

fn editor() -> Editor {
    let mut ed = Editor::new_map(fio_editor::default_registry(None), fio_entities::EntityContext::deterministic()).unwrap();
    ed.grid.size = 16;
    ed
}

fn curve(ed: &mut Editor, c: CurveCommand) -> Outcome {
    ed.apply(&Command::Curve(c))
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

/// Every command makes what it says, each one step, and all of them undone
/// is the map as it was.
#[test]
fn each_command_is_one_step_and_comes_back_undone() {
    let mut ed = editor();
    let start = ed.map_text(true).unwrap().0;
    for (n, kind) in ["mesh", "cylinder", "bevel", "endcap", "cone", "sphere"].into_iter().enumerate() {
        curve(&mut ed, CurveCommand::Create { kind: kind.into(), grid: (3, 5), at: [32.0, 0.0, -64.0] });
        let made = ed.selected_curves();
        assert_eq!((made.len(), ed.world.brushes.len()), (1, n + 1), "{kind}");
        assert_eq!(ed.history.undo_len(), n + 1);
        let g = grid_of(&ed, made[0]);
        assert!(g.width % 2 == 1 && g.height % 2 == 1 && g.points.iter().all(|p| p.is_finite()), "{kind}");
    }
    while ed.undo() {}
    assert_eq!(ed.map_text(true).unwrap().0, start);

    let (mut ed, h) = cylinder();
    curve(&mut ed, CurveCommand::Points(PointCommand::Edit(false)));
    let first = grid_of(&ed, h);
    let steps = ed.history.undo_len();
    curve(&mut ed, CurveCommand::Resize { rows: 1, cols: 0, at: None });
    let g = grid_of(&ed, h);
    assert_eq!((g.height, g.width), (first.height + 2, first.width));
    curve(&mut ed, CurveCommand::Resize { rows: -1, cols: 0, at: None });
    assert_eq!(grid_of(&ed, h).height, first.height);
    curve(&mut ed, CurveCommand::Transpose);
    let g = grid_of(&ed, h);
    assert_eq!((g.height, g.width), (first.width, first.height));
    curve(&mut ed, CurveCommand::Transpose);
    assert_eq!(ed.history.undo_len(), steps + 4);
    // Turned inside out twice, it is as it was.
    let as_was = ed.world.brushes.record(h).unwrap().get("patch").cloned();
    curve(&mut ed, CurveCommand::Invert);
    assert_ne!(ed.world.brushes.record(h).unwrap().get("patch"), as_was.as_ref());
    curve(&mut ed, CurveCommand::Invert);
    assert_eq!(ed.world.brushes.record(h).unwrap().get("patch"), as_was.as_ref());
    // Caps close its two ends; a thickened one has a second skin.
    let n = ed.world.brushes.len();
    curve(&mut ed, CurveCommand::Cap(None));
    assert_eq!(ed.world.brushes.len(), n + 2);
    ed.set_selection([ObjectRef::Brush(h)]);
    curve(&mut ed, CurveCommand::Thicken { amount: 8.0, seams: false, group: false });
    assert_eq!(ed.world.brushes.len(), n + 3);
    while ed.history.undo_len() > steps {
        assert!(ed.undo());
    }
    assert_eq!(grid_of(&ed, h).points, first.points);
    assert_eq!(ed.world.brushes.len(), n);
}

#[test]
fn a_bend_turns_what_is_past_its_axis_and_keeps_the_rest() {
    let (mut ed, h) = cylinder();
    let before = grid_of(&ed, h);
    let bend = |ed: &mut Editor, b| curve(ed, CurveCommand::Bend(b));
    bend(&mut ed, BendCommand::Begin { view: ViewKind::Front });
    bend(&mut ed, BendCommand::Turn(40.0));
    assert_eq!(ed.bending().unwrap().angle.abs(), 40.0);
    bend(&mut ed, BendCommand::End { keep: false });
    assert_eq!(grid_of(&ed, h).points, before.points);
    let steps = ed.history.undo_len();
    bend(&mut ed, BendCommand::Begin { view: ViewKind::Front });
    bend(&mut ed, BendCommand::Turn(40.0));
    bend(&mut ed, BendCommand::End { keep: true });
    assert_eq!(ed.history.undo_len(), steps + 1);
    let after = grid_of(&ed, h);
    assert_ne!(after.points, before.points);
    // One end is where it was, and the far one is not.
    let row = |g: &patch::Grid, r: usize| (0..g.width).map(|c| g.at(r, c)).collect::<Vec<_>>();
    let same = |r: usize, q: usize| row(&before, r).iter().zip(row(&after, q)).all(|(a, b)| (*a - b).length() < 1e-6);
    let (first, last) = (same(0, 0), same(before.height - 1, after.height - 1));
    assert!(first != last, "{first} {last}");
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
