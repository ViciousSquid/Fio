//! The GUI Editor's writes (`editor/gui_editor.py`): a face's layout under
//! `gui_faces`, every edit made at once (the views follow it) and one burst
//! of edits (a drag, a word typed, a run of nudges: Python closes it after
//! a pause) one undo step.

use crate::delta::Patch;
use crate::editor::Editor;
use crate::history::{Change, Kind};
use fio_json::{Map, Value};
use fio_world::ObjectRef;

const KEY: &str = "gui_faces";

impl Editor {
    /// Give `face` of `object` the GUI `layout` (`gui_surface.set_layout`).
    /// Edits with the same `burst` (not 0) are one step while nothing else
    /// was done, undone or saved between them.
    pub fn edit_gui(
        &mut self,
        object: ObjectRef,
        face: &str,
        layout: &Map,
        label: &str,
        burst: u64,
    ) -> bool {
        let joins = burst != 0
            && self.gui_burst == Some((burst, self.history.top_serial()))
            && self.is_modified()
            && !self.in_operation();
        let write = |rec: &mut Map| {
            let mut held = rec
                .get(KEY)
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            held.insert(face, Value::Object(layout.clone()));
            rec.insert(KEY, Value::Object(held));
        };
        let edit = |ed: &mut Editor| match object {
            ObjectRef::Brush(h) => ed.edit_brush(h, write),
            ObjectRef::Thing(h) => ed.edit_thing(h, |rec| {
                if let Some(Value::Object(p)) = rec.get_mut("properties") {
                    write(p);
                }
            }),
        };
        let mut changed = false;
        if joins {
            self.amend_top(|ed| changed = edit(ed));
            if changed {
                self.fold_top();
            }
        } else {
            self.begin(label);
            changed = edit(self);
            self.commit();
            if changed {
                self.gui_burst = (burst != 0).then(|| (burst, self.history.top_serial()));
            }
        }
        changed
    }

    /// The top step's last two edits of one record made one, so a long drag
    /// keeps one before and one after, not a change a frame.
    fn fold_top(&mut self) {
        let Some(top) = self.history.undo.back_mut() else {
            return;
        };
        let n = top.changes.len();
        if n < 2 {
            return;
        }
        let (
            Change::Edit {
                kind: k0,
                row: r0,
                patch: p0,
            },
            Change::Edit {
                kind,
                row,
                patch: p1,
            },
        ) = (&top.changes[n - 2], &top.changes[n - 1])
        else {
            return;
        };
        if (k0, r0) != (kind, row) {
            return;
        }
        let (kind, row) = (*kind, *row);
        let now = match kind {
            Kind::Brush => self.world.brushes.records[row].clone(),
            Kind::Thing => self.world.thing_record(row),
        };
        let first = p0.apply(&p1.apply(&now, false), false);
        top.changes.truncate(n - 2);
        top.changes.push(Change::Edit {
            kind,
            row,
            patch: Patch::diff(first, now),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::{Command, Outcome};
    use fio_entities::EntityContext;

    const MAP: &str = r#"{"brushes": [{"id": "b", "pos": [0,0,0], "size": [64,64,8]}],
        "things": [{"type": "prop", "pos": [0,0,0], "properties": {"name": "p"}}]}"#;

    fn editor() -> Editor {
        let doc = fio_json::parse(MAP).unwrap();
        Editor::load_doc(
            &doc,
            crate::default_registry(None),
            EntityContext::deterministic(),
            || "2026-01-01T00:00:00".into(),
        )
        .unwrap()
    }

    fn layout(n: i64) -> Map {
        let mut m = Map::new();
        m.insert("size", Value::Array(vec![Value::Int(n), Value::Int(n)]));
        m
    }

    fn edit(ed: &mut Editor, o: ObjectRef, n: i64, burst: u64) {
        let c = Command::EditGui {
            object: o,
            face: "north".into(),
            layout: layout(n),
            label: "GUI".into(),
            burst,
        };
        assert!(matches!(ed.apply(&c), Outcome::Changed(Some(_))));
    }

    #[test]
    fn a_burst_is_one_step_and_a_pause_or_anything_else_ends_it() {
        let mut ed = editor();
        for o in [
            ObjectRef::Brush(ed.world.brushes.handle(0)),
            ObjectRef::Thing(ed.world.things.handle(0)),
        ] {
            let start = ed.history.undo_len();
            let before = fio_json::dumps_compact(&ed.level_data());
            for n in 1..40 {
                edit(&mut ed, o, n, 7);
            }
            assert_eq!(ed.history.undo_len(), start + 1);
            assert_eq!(
                ed.history.undo_steps().last().unwrap().changes.len(),
                1,
                "one change kept"
            );
            let after = fio_json::dumps_compact(&ed.level_data());
            ed.apply(&Command::Undo);
            assert_eq!(fio_json::dumps_compact(&ed.level_data()), before);
            ed.apply(&Command::Redo);
            assert_eq!(fio_json::dumps_compact(&ed.level_data()), after);
            // The next burst, and one without a burst: steps of their own.
            edit(&mut ed, o, 50, 8);
            edit(&mut ed, o, 51, 0);
            edit(&mut ed, o, 52, 0);
            assert_eq!(ed.history.undo_len(), start + 4);
            // Undone meanwhile: a new step, the redo branch cleared.
            edit(&mut ed, o, 60, 9);
            ed.apply(&Command::Undo);
            edit(&mut ed, o, 61, 9);
            assert_eq!(ed.history.undo_len(), start + 5);
            assert!(!ed.history.can_redo());
        }
    }

    #[test]
    fn a_save_ends_the_burst_so_the_map_is_unsaved_after_it() {
        let mut ed = editor();
        let o = ObjectRef::Brush(ed.world.brushes.handle(0));
        edit(&mut ed, o, 1, 3);
        let p = std::env::temp_dir().join(format!("fio-gui-edit-{}.json", std::process::id()));
        ed.save_as(&p).unwrap();
        assert!(!ed.is_modified());
        edit(&mut ed, o, 2, 3);
        assert!(ed.is_modified());
        let _ = std::fs::remove_file(p);
    }
}
