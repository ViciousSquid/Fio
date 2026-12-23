//! The Cutscene Wizard's actors: entities that stand in the map to be
//! selected and moved like any other, and are no part of it. They carry
//! `_cutscene_temporary`; saving and undo leave them out
//! (`EditorState.get_level_data`).
//!
//! One is added without an undo step, at the end of the entities. Moving it
//! is a step like any other while it is there. When it goes, the history is
//! rewritten as it would be had it never been: its changes are taken out,
//! and every row after it moves up one.

use crate::editor::Editor;
use crate::history::{Change, Kind, SelEntry, Step};
use fio_json::{Map, Value};
use fio_world::{Handle, ObjectRef};

/// The property that marks one.
pub const TEMPORARY: &str = "_cutscene_temporary";

fn marked(rec: &Map) -> bool {
    rec.get("properties")
        .and_then(|p| p.get(TEMPORARY))
        .is_some_and(Value::truthy)
}

/// The rows the entities that go have at one moment of the history, and
/// the id of the one that goes (all of them without).
struct Rows<'a>(Vec<usize>, Option<&'a str>);

impl Rows<'_> {
    fn goes(&self, rec: &Map) -> bool {
        let id = rec
            .get("properties")
            .and_then(|p| p.get("id"))
            .and_then(Value::as_str);
        marked(rec) && self.1.is_none_or(|x| id == Some(x))
    }
    /// `row` as it is without them.
    fn without(&self, row: usize) -> usize {
        row - self.0.iter().filter(|t| **t < row).count()
    }
    fn holds(&self, row: usize) -> bool {
        self.0.contains(&row)
    }
    /// An entity came in at `row`.
    fn came(&mut self, row: usize, goes: bool) {
        for t in &mut self.0 {
            *t += (*t >= row) as usize;
        }
        if goes {
            self.0.push(row);
        }
    }
    /// The one at `row` left.
    fn left(&mut self, row: usize) {
        self.0.retain(|t| *t != row);
        for t in &mut self.0 {
            *t -= (*t > row) as usize;
        }
    }

    /// Take one change over, in the direction it is replayed: what is left
    /// of it without the temporary entities.
    fn change(&mut self, mut c: Change, forward: bool) -> Option<Change> {
        let (Change::Insert {
            kind: Kind::Thing, ..
        }
        | Change::Remove {
            kind: Kind::Thing, ..
        }
        | Change::Edit {
            kind: Kind::Thing, ..
        }) = c
        else {
            return Some(c);
        };
        let comes = match &c {
            Change::Insert { rec, .. } => forward.then(|| self.goes(rec)),
            Change::Remove { rec, .. } => (!forward).then(|| self.goes(rec)),
            Change::Edit { .. } | Change::Level { .. } | Change::Navigation { .. } => None,
        };
        let edit = matches!(c, Change::Edit { .. });
        let (Change::Insert { row, .. } | Change::Remove { row, .. } | Change::Edit { row, .. }) =
            &mut c
        else {
            return Some(c);
        };
        let (was, held) = (*row, self.holds(*row));
        *row = self.without(was);
        let goes = comes.unwrap_or(held);
        match comes {
            Some(t) => self.came(was, t),
            None if !edit => self.left(was),
            None => {}
        }
        (!goes).then_some(c)
    }

    fn entries(&self, sel: &mut Vec<SelEntry>) {
        sel.retain(|e| e.kind == Kind::Brush || !self.holds(e.row));
        for e in sel {
            if e.kind == Kind::Thing {
                e.row = self.without(e.row);
            }
        }
    }
}

impl Editor {
    /// Put a temporary entity in the map: no undo step, and the map is as
    /// saved as it was.
    pub fn add_temporary(&mut self, mut rec: Map) -> Handle {
        self.end_operation();
        if let Some(Value::Object(p)) = rec.get_mut("properties") {
            p.insert(TEMPORARY, Value::Bool(true));
        }
        self.revision += 1;
        self.world
            .insert_thing_record_at(self.world.things.len(), &rec)
    }

    pub fn is_temporary(&self, h: Handle) -> bool {
        self.world.things.row(h).is_some_and(|r| {
            self.world.things.props[r]
                .get(TEMPORARY)
                .is_some_and(Value::truthy)
        })
    }

    /// Change an entity for the eye only (the cutscene preview): not an
    /// edit, and to be put back by whoever does it.
    pub fn show_thing(&mut self, h: Handle, rec: &Map) -> bool {
        self.revision += 1;
        self.world.replace_thing_record(h, rec)
    }

    /// Take temporary entities out, and out of the history: the one with
    /// this id, or all. How many were in the map.
    pub fn remove_temporary(&mut self, id: Option<&str>) -> usize {
        self.end_operation();
        let things = &self.world.things;
        let now: Vec<usize> = (0..things.len())
            .filter(|&r| things.props[r].get(TEMPORARY).is_some_and(Value::truthy))
            .filter(|&r| id.is_none_or(|id| *things.ids[r] == *id))
            .collect();
        let going: Vec<Handle> = now.iter().map(|&r| things.handle(r)).collect();
        let mut rows = Rows(now.clone(), id);
        let mut undo = Vec::new();
        for mut step in std::mem::take(&mut self.history.undo).into_iter().rev() {
            rows.entries(&mut step.sel_after);
            let mut changes: Vec<Change> = step
                .changes
                .into_iter()
                .rev()
                .filter_map(|c| rows.change(c, false))
                .collect();
            changes.reverse();
            rows.entries(&mut step.sel_before);
            undo.push(Step { changes, ..step });
        }
        undo.reverse();
        let mut rows = Rows(now, id);
        let mut redo = Vec::new();
        for mut step in std::mem::take(&mut self.history.redo).into_iter().rev() {
            rows.entries(&mut step.sel_before);
            let changes = step
                .changes
                .into_iter()
                .filter_map(|c| rows.change(c, true))
                .collect();
            rows.entries(&mut step.sel_after);
            redo.push(Step { changes, ..step });
        }
        redo.reverse();
        // A step that was only theirs is gone; the map saved after one is
        // the map as it was after the step before.
        let mut last = 0;
        for s in &undo {
            if !s.changes.is_empty() {
                last = s.serial;
            } else if s.serial == self.saved_serial {
                self.saved_serial = last;
            }
        }
        undo.retain(|s: &Step| !s.changes.is_empty());
        redo.retain(|s: &Step| !s.changes.is_empty());
        self.history.undo = undo.into();
        self.history.redo = redo;
        for &h in &going {
            self.selection.retain(|s| *s != ObjectRef::Thing(h));
            self.world.remove_thing(h);
        }
        self.revision += 1;
        going.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fio_entities::{EntityContext, EntityEnv, Registry};

    fn thing(id: &str, x: f64) -> Map {
        let doc = format!(
            r#"{{"type": "light", "pos": [{x}, 0, 0], "properties": {{"id": "{id}", "name": "{id}"}}}}"#
        );
        fio_json::parse(&doc).unwrap().as_object().unwrap().clone()
    }

    fn empty() -> Editor {
        Editor::new_map(
            Registry::core(EntityEnv::default()),
            EntityContext::deterministic(),
        )
        .unwrap()
    }

    fn at(ed: &Editor, id: &str) -> Option<f64> {
        let t = &ed.world.things;
        (0..t.len()).find(|&r| *t.ids[r] == *id).map(|r| t.pos[r].x)
    }

    fn go(ed: &mut Editor, id: &str, x: f64) {
        let Some(ObjectRef::Thing(h)) = ed.world.lookup_id(id) else {
            panic!("{id}")
        };
        assert!(ed.set_thing_pos(h, [x, 0.0, 0.0]));
    }

    fn text(ed: &Editor) -> String {
        fio_json::dumps_compact(&ed.level_data())
    }

    /// The same edits with and without temporary entities among them leave
    /// the same map at every undo and redo.
    #[test]
    fn the_history_is_as_if_they_had_never_been() {
        let run = |with: bool| {
            let mut ed = empty();
            ed.add_records("a", &[], &[thing("a", 1.0), thing("b", 2.0)]);
            ed.add_records("undone", &[], &[thing("c", 3.0)]);
            ed.undo();
            if with {
                ed.add_temporary(thing("t1", 10.0));
                ed.set_selection([ed.world.lookup_id("t1").unwrap()]);
            }
            ed.redo();
            if with {
                go(&mut ed, "t1", 11.0);
                ed.add_temporary(thing("t2", 20.0));
            }
            ed.add_records("d", &[], &[thing("d", 4.0)]);
            let Some(ObjectRef::Thing(b)) = ed.world.lookup_id("b") else {
                panic!()
            };
            ed.remove_objects("Delete", &[ObjectRef::Thing(b)]);
            if with {
                let t1 = ed.world.lookup_id("t1").unwrap();
                ed.remove_objects("Delete", &[t1]);
            }
            go(&mut ed, "d", 5.0);
            go(&mut ed, "c", 6.0);
            if with {
                assert!(!text(&ed).contains("\"t2\""), "never saved");
                go(&mut ed, "t2", 21.0);
                ed.undo();
            }
            ed.undo();
            if with {
                assert_eq!(ed.remove_temporary(None), 1, "t1 was deleted");
            }
            ed
        };
        let (mut a, mut b) = (run(false), run(true));
        assert_eq!(text(&a), text(&b));
        assert!(a.redo() && b.redo());
        assert_eq!(text(&a), text(&b));
        assert!(!a.redo() && !b.redo());
        while a.undo() {
            assert!(b.undo());
            assert_eq!(text(&a), text(&b));
        }
        assert!(!b.undo());
        while a.redo() {
            assert!(b.redo());
            assert_eq!(text(&a), text(&b));
        }
    }

    #[test]
    fn a_saved_map_is_still_saved_when_they_go() {
        let mut ed = empty();
        ed.add_records("a", &[], &[thing("a", 1.0)]);
        let dir = std::env::temp_dir().join(format!("fio-temporary-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        ed.add_temporary(thing("t1", 0.0));
        ed.add_temporary(thing("t2", 0.0));
        go(&mut ed, "t1", 1.0);
        ed.save_as(dir.join("m.json")).unwrap();
        go(&mut ed, "t2", 1.0);
        assert!(ed.is_modified());
        // One goes; the other stays where it was put.
        assert_eq!(ed.remove_temporary(Some("t1")), 1);
        assert_eq!(at(&ed, "t2"), Some(1.0));
        assert!(ed.is_modified());
        assert_eq!(ed.remove_temporary(None), 1);
        assert!(!ed.is_modified());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
