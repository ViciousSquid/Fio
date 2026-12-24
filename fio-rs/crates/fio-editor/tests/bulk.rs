//! Many objects removed, undone and redone in one pass over the stores: the
//! same rows, handles, journals and ids as one after another.

use fio_editor::Editor;
use fio_entities::EntityContext;
use fio_json::{Map, Value};
use fio_world::journal::ALL;
use fio_world::{Handle, Kind, ObjectRef, World};

/// xorshift, deterministic.
struct Rng(u64);
impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as usize % n.max(1)
    }
}

/// `shared`: some have one id (who holds it after a removal is told too).
fn doc(n: usize, shared: bool) -> Value {
    let of = if shared { n - n / 5 } else { n };
    let brushes: Vec<String> = (0..n)
        .map(|i| format!(r#"{{"id":"b{}","pos":[{i},0,0],"size":[8,8,8]}}"#, i % of))
        .collect();
    let things: Vec<String> = (0..n)
        .map(|i| {
            format!(
                r#"{{"type":"light","pos":[{i},0,0],"properties":{{"id":"{}{i}","name":"L{i}"}}}}"#,
                if shared && i % 9 == 0 { "b" } else { "t" }
            )
        })
        .collect();
    let text = format!(
        r#"{{"brushes":[{}],"things":[{}]}}"#,
        brushes.join(","),
        things.join(",")
    );
    fio_json::parse(&text).unwrap()
}

/// All that can be told of a world: its document, handles, columns, ids.
fn all(w: &World) -> impl PartialEq + std::fmt::Debug {
    let b = &w.brushes;
    let t = &w.things;
    let ids: Vec<_> = (0..70)
        .flat_map(|i| [w.lookup_id(&format!("b{i}")), w.lookup_id(&format!("t{i}"))])
        .collect();
    (
        fio_json::dumps_compact(&w.to_level()),
        (0..b.len())
            .map(|r| {
                (
                    b.handle(r),
                    b.row(b.handle(r)),
                    b.pos[r].x.to_bits(),
                    b.ids[r].clone(),
                    b.revision[r],
                )
            })
            .collect::<Vec<_>>(),
        (0..t.len())
            .map(|r| {
                (
                    t.handle(r),
                    t.row(t.handle(r)),
                    t.pos[r].x.to_bits(),
                    t.names[r].clone(),
                    t.revision[r],
                )
            })
            .collect::<Vec<_>>(),
        ids,
        (w.epoch, w.thing_epoch),
    )
}

#[test]
fn many_at_once_are_the_same_as_one_after_another() {
    let mut rng = Rng(0x9E3779B97F4A7C15);
    for round in 0..120 {
        let doc = doc(60, true);
        let (mut one, mut many) = (
            World::from_level(&doc).unwrap(),
            World::from_level(&doc).unwrap(),
        );
        let cursors = |w: &mut World| (w.subscribe_brushes(ALL), w.subscribe_things(ALL));
        let (c1, c2) = (cursors(&mut one), cursors(&mut many));
        for _ in 0..4 {
            let brush = rng.below(2) == 0;
            let len = if brush {
                one.brushes.len()
            } else {
                one.things.len()
            };
            let n = [0, 1, 2, len / 3, len][rng.below(5)];
            // Some of them twice, and in any order.
            let hs: Vec<Handle> = (0..n)
                .map(|_| rng.below(len))
                .map(|r| {
                    if brush {
                        one.brushes.handle(r)
                    } else {
                        one.things.handle(r)
                    }
                })
                .collect();
            let mut gone: Vec<(usize, Map)> = Vec::new();
            for &h in &hs {
                let row = if brush {
                    one.brushes.row(h)
                } else {
                    one.things.row(h)
                };
                let rec = if brush {
                    one.remove_brush(h)
                } else {
                    one.remove_thing(h)
                };
                gone.extend(row.zip(rec));
            }
            assert_eq!(
                if brush {
                    many.remove_brushes(&hs)
                } else {
                    many.remove_things(&hs)
                },
                gone,
                "{round}"
            );
            assert_eq!(all(&one), all(&many), "{round}: {n} removed");
            // Back, the last removed first; some rounds they stay out.
            if rng.below(3) == 0 {
                continue;
            }
            gone.reverse();
            for (row, rec) in &gone {
                if brush {
                    one.insert_brush_at(*row, rec.clone());
                } else {
                    one.insert_thing_record_at(*row, rec);
                }
            }
            if brush {
                many.insert_brushes_at(gone);
            } else {
                many.insert_thing_records_at(
                    &gone.iter().map(|(r, m)| (*r, m)).collect::<Vec<_>>(),
                );
            }
            assert_eq!(all(&one), all(&many), "{round}: {n} put back");
            // And anywhere, past the end too.
            let new: Vec<(usize, Map)> = (0..rng.below(6))
                .map(|i| {
                    let text = format!(r#"{{"type":"light","pos":[0,0,0],"id":"n{i}","properties":{{"id":"n{i}"}}}}"#);
                    let Value::Object(rec) = fio_json::parse(&text).unwrap() else { unreachable!() };
                    (rng.below(80), rec)
                })
                .collect();
            for (row, rec) in &new {
                one.insert_brush_at(*row, rec.clone());
                one.insert_thing_record_at(*row, rec);
            }
            many.insert_brushes_at(new.clone());
            many.insert_thing_records_at(&new.iter().map(|(r, m)| (*r, m)).collect::<Vec<_>>());
            assert_eq!(all(&one), all(&many), "{round}: new ones");
        }
        assert_eq!(one.drain_brushes(c1.0), many.drain_brushes(c2.0), "{round}");
        assert_eq!(one.drain_things(c1.1), many.drain_things(c2.1), "{round}");
    }
}

/// Who has a name, a group or a type, kept over any edits, is who a look at
/// every object finds.
#[test]
fn what_is_filed_is_what_every_record_says() {
    let mut rng = Rng(5);
    let mut w = World::from_level(&doc(40, true)).unwrap();
    let words = ["", "a", " a", "b", "c "];
    for step in 0..3000 {
        let word = |n: usize| match n {
            5 => Value::Int(7),
            6 => Value::Null,
            n => Value::Str(words[n].into()),
        };
        let b = (!w.brushes.is_empty()).then(|| w.brushes.handle(rng.below(w.brushes.len())));
        let t = (!w.things.is_empty()).then(|| w.things.handle(rng.below(w.things.len())));
        let key = ["name", "brush_group", "lock", "hidden"][rng.below(4)];
        let v = word(rng.below(7));
        match (rng.below(8), b, t) {
            (0, Some(h), _) => drop(w.remove_brush_field(h, key)),
            (1, _, Some(h)) => drop(w.remove_thing_property(h, key)),
            (2, Some(h), _) if rng.below(3) == 0 => drop(w.remove_brushes(&[h])),
            (3, _, Some(h)) if rng.below(3) == 0 => drop(w.remove_things(&[h])),
            (4, ..) => {
                let kind = ["light", "path_node", "monster"][rng.below(3)];
                let text = format!(
                    r#"{{"type":"{kind}","pos":[0,0,0],"properties":{{"name":"a","lock":true}}}}"#
                );
                let Value::Object(rec) = fio_json::parse(&text).unwrap() else {
                    unreachable!()
                };
                match t.filter(|_| rng.below(2) == 0) {
                    Some(h) => drop(w.replace_thing_record(h, &rec)),
                    None => drop(w.insert_thing_record_at(rng.below(50), &rec)),
                }
                w.insert_brush_at(rng.below(50), rec);
            }
            (5, Some(h), _) => drop(w.set_brush_field(h, key, v)),
            (_, _, Some(h)) => drop(w.set_thing_property(h, key, v)),
            _ => {}
        }
        let named = |r: &Map, n: &str| r.get("name").and_then(Value::as_str) == Some(n);
        let truthy = |r: &Map, k: &str| r.get(k).is_some_and(Value::truthy);
        let (bs, ts) = (&w.brushes, &w.things);
        for n in ["a", "b", "c ", " a", "zz"] {
            let rows = |all: &[Map]| -> Vec<usize> {
                (0..all.len()).filter(|&r| named(&all[r], n)).collect()
            };
            assert_eq!(bs.named(n), rows(&bs.records), "{step} {n}");
            assert_eq!(ts.named(n), rows(&ts.props), "{step} {n}");
            // (With those whose group is no text.)
            let n = n.trim();
            let of = |r: &Map| match r.get("brush_group") {
                Some(Value::Str(s)) => s.trim() == n,
                v => v.is_some_and(Value::truthy),
            };
            let rows =
                |all: &[Map]| -> Vec<usize> { (0..all.len()).filter(|&r| of(&all[r])).collect() };
            assert_eq!(bs.grouped(n), rows(&bs.records), "{step} {n}");
            assert_eq!(ts.grouped(n), rows(&ts.props), "{step} {n}");
        }
        for k in ["light", "pathnode", "monster"] {
            let rows: Vec<usize> = (0..ts.len()).filter(|&r| *ts.kind[r] == *k).collect();
            assert_eq!(
                ts.of_kind(Kind::of(k)).collect::<Vec<_>>(),
                rows,
                "{step} {k}"
            );
        }
        for r in 0..bs.len() {
            let rec = &bs.records[r];
            assert_eq!(
                (bs.locked(r), bs.hidden_itself(r)),
                (truthy(rec, "lock"), truthy(rec, "hidden"))
            );
        }
        for r in 0..ts.len() {
            let rec = &ts.props[r];
            assert_eq!(
                (ts.locked(r), ts.hidden_itself(r)),
                (truthy(rec, "lock"), truthy(rec, "hidden"))
            );
        }
    }
}

/// Deleting any objects is one step that undo and redo take whole, the
/// selection with it.
#[test]
fn a_delete_of_many_is_undone_and_redone() {
    delete_undo_redo(true);
    delete_undo_redo(false);
}

fn delete_undo_redo(shared: bool) {
    let mut rng = Rng(77);
    let mut ed = Editor::load_doc(
        &doc(60, shared),
        fio_editor::default_registry(None),
        EntityContext::deterministic(),
        || "2026-01-01T00:00:00".into(),
    )
    .unwrap();
    let text = |ed: &Editor| fio_json::dumps_compact(&ed.level_data());
    let ids = |ed: &Editor| ed.selection_entries();
    let mut seen = vec![(text(&ed), ids(&ed))];
    for _ in 0..12 {
        let w = &ed.world;
        let some: Vec<ObjectRef> = (0..rng.below(14))
            .map(|_| match rng.below(2) {
                0 => ObjectRef::Brush(w.brushes.handle(rng.below(w.brushes.len()))),
                _ => ObjectRef::Thing(w.things.handle(rng.below(w.things.len()))),
            })
            .collect();
        ed.set_selection(some);
        let chosen = ids(&ed);
        let n = ed.delete_selection();
        assert_eq!(n, chosen.len());
        if n > 0 {
            seen.last_mut().unwrap().1 = chosen;
            seen.push((text(&ed), vec![]));
        }
        assert!(ed.selection.is_empty());
    }
    for _ in 0..2 {
        for was in seen.iter().rev().skip(1) {
            assert!(ed.undo());
            assert_eq!(&(text(&ed), ids(&ed)), was);
        }
        assert!(!ed.undo());
        for now in &seen[1..] {
            assert!(ed.redo());
            assert_eq!(text(&ed), now.0);
        }
        assert!(!ed.redo());
    }
}
