//! Every object has a UUID (`brush['id']`, `thing.properties['id']`): the
//! identity I/O connections, BigWorld and the selection hold. These check
//! what Python's editor guarantees:
//!
//! * every shipped map, opened: every brush and thing has a non-empty id,
//!   ids are unique across both, an id the file gave (once) is kept
//!   verbatim, and an id the load minted is a version-4 UUID;
//! * Clone and Paste give each copy a fresh id;
//! * minted ids are version-4 UUIDs, never repeated.

use fio_editor::{default_registry, Editor};
use fio_entities::{EntityContext, IdGen, RandomIds};
use fio_json::Value;
use fio_world::ObjectRef;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn is_uuid4(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 36
        && [8, 13, 18, 23].iter().all(|&i| b[i] == b'-')
        && b.iter().enumerate().all(|(i, c)| [8, 13, 18, 23].contains(&i) || c.is_ascii_hexdigit())
        && b[14] == b'4'
        && matches!(b[19], b'8' | b'9' | b'a' | b'b')
}

fn open(path: &std::path::Path) -> Editor {
    Editor::open(path, default_registry(Some(&root())), EntityContext::new(Box::new(RandomIds::new()))).unwrap()
}

/// (brush ids, thing ids) in row order.
fn ids(ed: &Editor) -> (Vec<String>, Vec<String>) {
    (
        ed.world.brushes.ids.iter().map(|s| s.to_string()).collect(),
        ed.world.things.ids.iter().map(|s| s.to_string()).collect(),
    )
}

fn assert_unique(ed: &Editor, what: &str) {
    let (b, t) = ids(ed);
    let mut seen = HashSet::new();
    for id in b.iter().chain(&t) {
        assert!(!id.is_empty(), "{what}: an object without an id");
        assert!(seen.insert(id.clone()), "{what}: id {id} held twice");
    }
}

fn file_id(v: &Value, brush: bool) -> Option<String> {
    let id = if brush { v.get("id") } else { v.get("properties").and_then(|p| p.get("id")) };
    id.and_then(Value::as_str).map(String::from)
}

#[test]
fn every_shipped_map_opens_with_unique_ids_and_keeps_its_own() {
    let mut maps: Vec<_> = std::fs::read_dir(root().join("maps"))
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .collect();
    maps.sort();
    assert!(maps.len() > 30);
    let (mut kept, mut minted) = (0, 0);
    for map in maps {
        let name = map.file_name().unwrap().to_string_lossy().to_string();
        let doc = fio_json::parse_bytes(&std::fs::read(&map).unwrap()).unwrap();
        let ed = open(&map);
        assert_unique(&ed, &name);
        let (b, t) = ids(&ed);
        for (brush, now, list) in [(true, &b, "brushes"), (false, &t, "things")] {
            let given: Vec<Option<String>> = doc
                .get(list)
                .and_then(Value::as_array)
                .map(|a| a.iter().map(|v| file_id(v, brush)).collect())
                .unwrap_or_default();
            assert_eq!(given.len(), now.len(), "{name}: {list} count");
            let mut count: HashMap<&str, usize> = HashMap::new();
            for g in given.iter().flatten() {
                *count.entry(g.as_str()).or_default() += 1;
            }
            for (g, n) in given.iter().zip(now) {
                match g {
                    Some(g) if count[g.as_str()] == 1 => {
                        assert_eq!(g, n, "{name}: {list} id changed on load");
                        kept += 1;
                    }
                    _ => {
                        if !is_uuid4(n) && g.as_deref() != Some(n.as_str()) {
                            panic!("{name}: minted {list} id {n} is not a UUID-4");
                        }
                        minted += 1;
                    }
                }
            }
        }
    }
    println!("ids kept {kept}, minted or first-of-a-duplicate {minted}");
}

#[test]
fn clone_and_paste_give_every_copy_a_fresh_id() {
    let ed_path = root().join("maps/MonsterTest.json");
    let mut ed = open(&ed_path);
    let all: Vec<ObjectRef> = (0..ed.world.brushes.len())
        .map(|r| ObjectRef::Brush(ed.world.brushes.handle(r)))
        .chain((0..ed.world.things.len()).map(|r| ObjectRef::Thing(ed.world.things.handle(r))))
        .collect();
    let before = ed.world.brushes.len() + ed.world.things.len();
    ed.set_selection(all.clone());
    let clones = ed.clone_selection(None);
    assert!(!clones.is_empty());
    assert_unique(&ed, "after Clone");
    ed.set_selection(all);
    assert!(ed.copy_selection() > 0);
    let pasted = ed.paste();
    assert!(!pasted.is_empty());
    assert_unique(&ed, "after Paste");
    assert_eq!(ed.world.brushes.len() + ed.world.things.len(), before + clones.len() + pasted.len());
}

#[test]
fn minted_ids_are_uuid4_and_never_repeat() {
    let mut g = RandomIds::new();
    let mut seen = HashSet::new();
    for _ in 0..100_000 {
        let id = g.new_id();
        assert!(is_uuid4(&id), "{id}");
        assert!(seen.insert(id));
    }
    // Two generators (two sessions) share nothing.
    let mut h = RandomIds::new();
    assert!(!seen.contains(&h.new_id()));
}

#[test]
fn a_legacy_map_gets_ids_where_it_has_none_and_the_first_of_a_duplicate_keeps_its_own() {
    let doc = fio_json::parse(
        r#"{"brushes": [
            {"pos": [0, 0, 0], "size": [64, 64, 64]},
            {"id": "dup", "pos": [100, 0, 0], "size": [64, 64, 64]},
            {"id": "dup", "pos": [200, 0, 0], "size": [64, 64, 64]}],
           "things": [
            {"type": "light", "pos": [0, 100, 0], "properties": {"name": "a"}},
            {"type": "light", "pos": [0, 100, 0], "properties": {"name": "b", "id": "dup"}}]}"#,
    )
    .unwrap();
    let ed = Editor::load_doc(&doc, default_registry(None), EntityContext::new(Box::new(RandomIds::new())), || {
        "2026-01-01T00:00:00".into()
    })
    .unwrap();
    assert_unique(&ed, "legacy map");
    let (b, t) = ids(&ed);
    assert!(is_uuid4(&b[0]), "{}", b[0]);
    assert_eq!(b[1], "dup");
    assert!(is_uuid4(&b[2]), "{}", b[2]);
    assert!(is_uuid4(&t[0]), "{}", t[0]);
    assert!(is_uuid4(&t[1]), "{}", t[1]);
}

/// `brush_groups.regroup_copies`: copies leave their originals' groups; two
/// or more copies of one group form `'<name> (copy)'`, a lone copy is
/// ungrouped; undo takes the whole step back.
#[test]
fn copies_leave_their_originals_groups() {
    let doc = fio_json::parse(
        r#"{"brushes": [
            {"id": "b0", "pos": [0, 0, 0], "size": [64, 64, 64], "brush_group": "lift"},
            {"id": "b1", "pos": [100, 0, 0], "size": [64, 64, 64], "brush_group": "lift"},
            {"id": "b2", "pos": [200, 0, 0], "size": [64, 64, 64], "brush_group": "lift (copy)"},
            {"id": "b3", "pos": [300, 0, 0], "size": [64, 64, 64], "brush_group": "door"}],
           "things": [
            {"type": "light", "pos": [0, 100, 0], "properties": {"name": "lamp", "id": "t0", "brush_group": "lift"}}]}"#,
    )
    .unwrap();
    let mut ed = Editor::load_doc(&doc, default_registry(None), EntityContext::new(Box::new(RandomIds::new())), || {
        "2026-01-01T00:00:00".into()
    })
    .unwrap();
    let group = |ed: &Editor, o: ObjectRef| match o {
        ObjectRef::Brush(h) => ed.world.brushes.record(h).unwrap().get("brush_group").cloned(),
        ObjectRef::Thing(h) => ed.world.things.props[ed.world.things.row(h).unwrap()].get("brush_group").cloned(),
    };
    let b = |r: usize| ObjectRef::Brush(ed.world.brushes.handle(r));
    let sel = vec![b(0), b(3), ObjectRef::Thing(ed.world.things.handle(0))];
    ed.set_selection(sel);
    let clones = ed.clone_selection(None);
    assert_eq!(clones.len(), 3);
    // "lift (copy)" is taken, so the lift's copies (brush and lamp) become
    // "lift (copy 2)"; the lone door copy is ungrouped.
    let lift2 = Some(Value::Str("lift (copy 2)".into()));
    assert_eq!(group(&ed, clones[0]), lift2);
    assert_eq!(group(&ed, clones[1]), None);
    assert_eq!(group(&ed, clones[2]), lift2);
    // The originals keep theirs.
    assert_eq!(group(&ed, ObjectRef::Brush(ed.world.brushes.handle(0))), Some(Value::Str("lift".into())));
    // Paste of one lift member: alone, so ungrouped.
    let one = ObjectRef::Brush(ed.world.brushes.handle(1));
    ed.set_selection(vec![one]);
    ed.copy_selection();
    let pasted = ed.paste();
    assert_eq!(group(&ed, pasted[0]), None);
    // One undo removes the paste; one more removes the clone, regrouping
    // and all.
    let (nb, nt) = (ed.world.brushes.len(), ed.world.things.len());
    assert!(ed.undo());
    assert_eq!(ed.world.brushes.len(), nb - 1);
    assert!(ed.undo());
    assert_eq!((ed.world.brushes.len(), ed.world.things.len()), (nb - 3, nt - 1));
}
