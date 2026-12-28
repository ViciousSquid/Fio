//! "Swap these..." makes a LogicSwap of what is selected; copies, cut
//! brushes and mended ids keep its targets right.

use fio_editor::{default_registry, Command, Editor};
use fio_entities::{EntityContext, RandomIds};
use fio_json::Value;
use fio_logic::swap::{Swap, What};
use fio_world::ObjectRef;

fn editor(objects: &str) -> Editor {
    let text = format!(r#"{{"version":5,{objects}}}"#);
    let mut doc = fio_json::parse(&text).unwrap();
    // (As a map's file is opened.)
    fio_world::ids::mend(doc.as_object_mut().unwrap());
    let cx = EntityContext::new(Box::new(RandomIds::new()));
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    Editor::load_doc(&doc, default_registry(Some(&root)), cx, String::new).unwrap()
}

const ROOM: &str = r#""brushes":[
    {"name":"box","id":"box","pos":[0,0,0],"size":[128,128,128],"textures":{"top":"a.png","down":"b.png","north":"a.png"}}],
  "visgroups":[{"id":"both","name":"Both","visible":true,"ids":["bin1","bin2"]}],
  "things":[
    {"type":"prop","pos":[100,0,0],"properties":{"type":"prop","name":"bin1","id":"bin1","model_path":"assets/models/Oil_Drum.obj"}},
    {"type":"prop","pos":[300,0,0],"properties":{"type":"prop","name":"bin2","id":"bin2","model_path":"assets/models/Oil_Drum.obj"}},
    {"type":"light","pos":[0,300,0],"properties":{"type":"light","name":"lamp","id":"lamp"}}]"#;

fn named(ed: &Editor, name: &str) -> ObjectRef {
    let w = &ed.world;
    let brush = (0..w.brushes.len())
        .find(|r| w.brushes.records[*r].get("name").and_then(Value::as_str) == Some(name));
    if let Some(r) = brush {
        return ObjectRef::Brush(w.brushes.handle(r));
    }
    let of = |r: &usize| w.things.props[*r].get("name").and_then(Value::as_str) == Some(name);
    let r = (0..w.things.len()).find(of).unwrap();
    ObjectRef::Thing(w.things.handle(r))
}

fn id(ed: &Editor, o: ObjectRef) -> String {
    let w = &ed.world;
    match o {
        ObjectRef::Brush(h) => w.brushes.ids[w.brushes.row(h).unwrap()].to_string(),
        ObjectRef::Thing(h) => w.things.ids[w.things.row(h).unwrap()].to_string(),
    }
}

fn swap(ed: &Editor, o: ObjectRef) -> Swap {
    let ObjectRef::Thing(h) = o else { panic!() };
    Swap::of(&ed.world.things.props[ed.world.things.row(h).unwrap()])
}

#[test]
fn swap_these_makes_one_of_what_is_selected_and_adds_to_one_among_them() {
    let mut ed = editor(ROOM);
    let [a, b, lamp, block] = ["bin1", "bin2", "lamp", "box"].map(|n| named(&ed, n));
    ed.apply(&Command::SwapThese(vec![a, b, lamp]));
    let made = ed.selection[0];
    let s = swap(&ed, made);
    assert_eq!(s.targets, [id(&ed, a), id(&ed, b)], "a lamp is no target");
    assert_eq!(ed.position_of(made), Some([200.0, 0.0, 0.0]));
    assert_eq!(s.looks.len(), 2);
    let row = &s.looks[1].rows[0];
    assert_eq!(row.what, What::Model);
    assert_eq!(row.from, "assets/models/Oil_Drum.obj");

    ed.apply(&Command::SwapThese(vec![made, a, block]));
    assert_eq!(
        swap(&ed, made).targets,
        [id(&ed, a), id(&ed, b), id(&ed, block)]
    );
    let uses = fio_editor::swap_edit::uses(&ed.world, &swap(&ed, made).targets);
    assert_eq!(uses.models.len(), 1);
    assert_eq!(uses.textures, ["a.png", "b.png"]);
    ed.undo();
    assert_eq!(swap(&ed, made).targets.len(), 2);
    ed.undo();
    assert_eq!(ed.world.things.len(), 3);
    ed.apply(&Command::SwapThese(vec![lamp]));
    assert_eq!(ed.world.things.len(), 3, "nothing to swap");
}

#[test]
fn a_copy_swaps_the_copies_made_beside_it() {
    for paste in [false, true] {
        let mut ed = editor(ROOM);
        let (a, b) = (named(&ed, "bin1"), named(&ed, "bin2"));
        ed.apply(&Command::SwapThese(vec![a, b]));
        let made = ed.selection[0];
        // (The other bin stays out: the copy has it as it was.)
        ed.set_selection([a, made]);
        let copies = if paste {
            ed.copy_selection();
            ed.paste()
        } else {
            ed.clone_selection(None)
        };
        let copy = copies[1];
        assert_eq!(swap(&ed, copy).targets, [id(&ed, copies[0]), id(&ed, b)]);
        assert_eq!(swap(&ed, made).targets, [id(&ed, a), id(&ed, b)]);
    }
}

#[test]
fn the_pieces_of_a_cut_target_are_targets() {
    let mut ed = editor(ROOM);
    let block = named(&ed, "box");
    ed.apply(&Command::SwapThese(vec![block]));
    let made = ed.selection[0];
    let ObjectRef::Brush(h) = block else { panic!() };
    ed.hollow(h, 8.0).unwrap();
    let targets = swap(&ed, made).targets;
    assert_eq!(targets.len(), ed.world.brushes.len());
    assert!(targets.len() > 1 && targets.iter().all(|t| ed.world.lookup_id(t).is_some()));
}

#[test]
fn ids_that_are_mended_as_the_map_opens_are_followed() {
    let swap_at = r#"{"type":"logic_swap","pos":[0,0,0],"properties":{"type":"logic_swap","name":"Theme","id":"theme",
        "targets":["bin1","box"],"looks":[{"name":"A","rows":[{"what":"show","to":"both"}]}]}},{"type":"light""#;
    let ed = editor(&ROOM.replacen(r#"{"type":"light""#, swap_at, 1));
    let s = swap(&ed, named(&ed, "Theme"));
    let want = ["bin1", "box"].map(|n| id(&ed, named(&ed, n)));
    assert_eq!(s.targets, want);
    assert_ne!(s.targets[0], "bin1", "ids are UUIDs");
}
