//! The editor acts by commands (`fio_editor::Command`), applied by the
//! World's owner on whichever thread holds it (`fio-app/src/owner.rs`).
//!
//! * `a_command_does_what_the_call_does`: a scripted session (selection,
//!   nudge, clone, copy/paste, a drawn brush, a placed entity, inspector
//!   edits, area select, hide/unhide, delete, undo/redo, grid) applied as
//!   commands leaves the same saved text, selection and history as the
//!   same operations called directly.
//! * `edits_on_the_owner_thread_equal_edits_here`: the same commands in
//!   uneven frame-sized batches through the owner thread (`Owner`), as the
//!   app hands them over, give the same map, selection, history and
//!   outcomes as applying them all here.

use fio_editor::area::AreaSelect;
use fio_editor::{default_registry, Arrow, Command, Editor, Mods, Outcome, Tool, ViewKind};
use fio_entities::{EntityContext, SequentialIds};
use fio_json::Value;
use fio_sim::runner::Owner;
use fio_world::ObjectRef;
use std::path::PathBuf;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

/// Simple_Map_Test (9 brushes, 3 things, every id in the file) with
/// sequential ids for what the session makes, so two runs can be compared.
fn open() -> Editor {
    Editor::open(
        root().join("maps/Simple_Map_Test.json"),
        default_registry(Some(&root())),
        EntityContext::new(Box::new(SequentialIds::new())),
    )
    .unwrap()
}

fn brush(ed: &Editor, row: usize) -> ObjectRef {
    ObjectRef::Brush(ed.world.brushes.handle(row))
}

fn thing(ed: &Editor, row: usize) -> ObjectRef {
    ObjectRef::Thing(ed.world.things.handle(row))
}

fn script(ed: &Editor) -> Vec<Command> {
    let (b0, b1, t0) = (brush(ed, 0), brush(ed, 1), thing(ed, 0));
    let (ObjectRef::Brush(h0), ObjectRef::Thing(th)) = (b0, t0) else { unreachable!() };
    let none = Mods::default();
    vec![
        Command::Select(vec![b0]),
        Command::Nudge { view: ViewKind::Top, arrow: Arrow::Right, shift: false },
        Command::Clone { view: Some(ViewKind::Top) },
        Command::Nudge { view: ViewKind::Top, arrow: Arrow::Up, shift: true },
        Command::Copy,
        Command::Paste,
        Command::Press2d { view: ViewKind::Top, tool: Tool::Brush, at: [-512.0, -512.0], mods: none, zoom: 1.0 },
        Command::Move2d { at: [-400.0, -448.0] },
        Command::Move2d { at: [-256.0, -320.0] },
        Command::Release2d { mods: none, zoom: 1.0 },
        Command::PlaceEntity { class: "Light".into(), view: ViewKind::Top, at: [64.0, 64.0] },
        Command::SetBrushField {
            brush: h0,
            key: "pos".into(),
            value: Value::Array(vec![Value::Float(32.0), Value::Float(416.0), Value::Float(16.0)]),
        },
        Command::SetThingProperty { thing: th, key: "name".into(), value: Value::Str("Renamed".into()) },
        Command::SetThingPos { thing: th, pos: [100.0, 50.0, -20.0] },
        Command::Undo,
        Command::Undo,
        Command::Redo,
        Command::ToggleSelected(t0),
        Command::Select(vec![b1]),
        Command::AreaSelect { op: AreaSelect::Touching, view: ViewKind::Top, skip_locked: false },
        Command::Hide,
        Command::UnhideAll,
        Command::Select(vec![b1]),
        Command::Delete,
        Command::Undo,
        Command::Select(vec![t0]),
        Command::ShowInPanel,
        Command::GridHalve,
        Command::GridHalve,
        Command::GridDouble,
        Command::PruneSelection,
    ]
}

/// The same session, by calling the operations.
fn call(ed: &mut Editor, script: &[Command]) {
    for c in script {
        match c {
            Command::Select(o) => ed.set_selection(o.iter().copied()),
            Command::ToggleSelected(o) => ed.toggle_selected(*o),
            Command::PruneSelection => ed.prune_selection(),
            Command::Press2d { view, tool, at, mods, zoom } => {
                ed.press_2d(*view, *tool, *at, *mods, *zoom);
            }
            Command::Move2d { at } => ed.move_2d(*at),
            Command::Release2d { mods, zoom } => {
                ed.release_2d(*mods, *zoom);
            }
            Command::Nudge { view, arrow, shift } => {
                ed.nudge(*view, *arrow, *shift);
            }
            Command::Clone { view } => {
                ed.clone_selection(*view);
            }
            Command::Copy => {
                ed.copy_selection();
            }
            Command::Paste => {
                ed.paste();
            }
            Command::PlaceEntity { class, view, at } => {
                ed.place_entity(class, *view, *at).unwrap();
            }
            Command::SetBrushField { brush, key, value } => {
                ed.set_brush_field(*brush, key, value.clone());
            }
            Command::SetThingProperty { thing, key, value } => {
                ed.set_thing_property(*thing, key, value.clone());
            }
            Command::SetThingPos { thing, pos } => {
                ed.set_thing_pos(*thing, *pos);
            }
            Command::Undo => {
                ed.undo();
            }
            Command::Redo => {
                ed.redo();
            }
            Command::AreaSelect { op, view, skip_locked } => {
                let _ = ed.area_select(*op, *view, *skip_locked);
            }
            Command::Hide => {
                ed.hide_selection();
            }
            Command::UnhideAll => {
                ed.unhide_all();
            }
            Command::Delete => {
                ed.delete_selection();
            }
            Command::ShowInPanel => ed.show_in_panel(),
            Command::GridHalve => ed.grid.halve(),
            Command::GridDouble => ed.grid.double(),
            other => panic!("not in the script: {other:?}"),
        }
    }
}

/// What a session leaves: the saved text, the selection (as ids), the
/// history, the grid.
fn state(ed: &Editor) -> (String, Vec<String>, (usize, usize, Option<String>), i64) {
    let (text, _) = ed.map_text(false).unwrap();
    let sel = ed
        .selection
        .iter()
        .map(|o| match o {
            ObjectRef::Brush(h) => ed.world.brushes.ids[ed.world.brushes.row(*h).unwrap()].to_string(),
            ObjectRef::Thing(h) => ed.world.things.ids[ed.world.things.row(*h).unwrap()].to_string(),
        })
        .collect();
    let hist = (ed.history.undo_len(), ed.history.redo_len(), ed.history.undo_label().map(String::from));
    (text, sel, hist, ed.grid.size)
}

#[test]
fn a_command_does_what_the_call_does() {
    let mut a = open();
    let mut b = open();
    let s = script(&a);
    let before = state(&a);
    let outcomes = a.apply_all(s.clone());
    call(&mut b, &s);
    assert_eq!(state(&a), state(&b));
    assert_ne!(state(&a).0, before.0, "the session changed the map");
    // What the app reports from.
    let find = |want: fn(&Command) -> bool| outcomes.iter().find(|(c, _)| want(c)).map(|(_, o)| o.clone()).unwrap();
    assert!(matches!(find(|c| matches!(c, Command::Clone { .. })), Outcome::Made(v) if v.len() == 1));
    assert!(matches!(find(|c| matches!(c, Command::Paste)), Outcome::Made(v) if v.len() == 1));
    assert!(matches!(find(|c| matches!(c, Command::Release2d { .. })), Outcome::Changed(Some(_))));
    assert!(matches!(find(|c| matches!(c, Command::PlaceEntity { .. })), Outcome::Placed(Ok(_))));
    assert!(matches!(find(|c| matches!(c, Command::Delete)), Outcome::Count(1)));
    assert!(matches!(find(|c| matches!(c, Command::Undo)), Outcome::Stepped(Some(_))));
    assert!(matches!(find(|c| matches!(c, Command::AreaSelect { .. })), Outcome::Area(Ok(_))));
}

fn apply(ed: &mut Editor, commands: Vec<Command>) -> Vec<(Command, Outcome)> {
    ed.apply_all(commands)
}

#[test]
fn edits_on_the_owner_thread_equal_edits_here() {
    let mut here = open();
    let s = script(&here);
    let want = here.apply_all(s.clone());

    let mut owner: Owner<Editor, Vec<Command>, Vec<(Command, Outcome)>> = Owner::new("fio-sim", apply);
    let mut ed = Some(open());
    let mut got = Vec::new();
    let mut rest = s.as_slice();
    let mut frame = 0;
    while !rest.is_empty() || owner.away() {
        // As the app: the last frame's edits come home, then this frame's go.
        if let Some(back) = owner.collect() {
            assert!(back.panic.is_none());
            got.extend(back.report.unwrap());
            ed = Some(back.state);
        }
        let n = [1, 3, 0, 5, 2][frame % 5].min(rest.len());
        frame += 1;
        let (batch, more) = rest.split_at(n);
        rest = more;
        if !batch.is_empty() {
            owner.send(ed.take().unwrap(), batch.to_vec());
        }
    }
    let there = ed.unwrap();
    assert_eq!(state(&here), state(&there));
    assert_eq!(want, got);
}
