//! The map's sections as the editor shows them: which are hidden in its
//! views, and what the Sections tab lists of each.
//!
//! The switch is the one the triggers throw in Play
//! ([`fio_sim::sections::Sections`]), so what goes with a section here is
//! what goes with it there. It writes to no record and is no undo step: the
//! map saved is the same whatever is hidden. Every section is shown when a
//! map is opened, whatever it is when Play starts.
//!
//! A map without sections costs a compare a frame; one with them, what was
//! edited.

use fio_geometry::kinds;
use fio_sim::sections::Sections;
use fio_world::{Handle, ObjectRef, World};

/// One line of the list.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub brush: Handle,
    pub name: String,
    /// Shown in the editor's views.
    pub shown: bool,
    /// How many brushes and things belong to it ([`EditorSections::count`]).
    pub brushes: usize,
    pub things: usize,
    /// "On at start" and "Only while a player is inside".
    pub at_start: bool,
    pub auto: bool,
    /// The middle of its top: where the 3D view writes its name.
    pub top: [f64; 3],
}

#[derive(Default)]
pub struct EditorSections {
    /// The sections of the world of this [`World::identity`].
    world: u64,
    run: Sections,
    /// Asked for since the last [`EditorSections::frame`].
    asked: Vec<(Handle, bool)>,
    /// The editor's revision at the last one, and how often anything was
    /// switched: what the rows are made of.
    revision: u64,
    switched: u64,
    made: Option<(u64, u64)>,
    rows: Vec<Row>,
    /// What the counts of the rows were made of.
    counted: Option<(u64, u64)>,
}

impl EditorSections {
    /// A frame of the editor: what was edited is followed, what was asked
    /// for is switched. `revision`: the editor's.
    pub fn frame(&mut self, world: &mut World, revision: u64) {
        if self.world != world.identity() {
            // Another map: nothing hidden in the last one is, here.
            *self = EditorSections {
                world: world.identity(),
                ..Default::default()
            };
        }
        self.revision = revision;
        let mut changed = self.run.sync(world);
        for (h, on) in std::mem::take(&mut self.asked) {
            changed |= self.run.set(world, h, on);
        }
        self.switched += u64::from(changed);
    }

    /// Show or hide what belongs to the section, at the next frame.
    pub fn show(&mut self, section: Handle, shown: bool) {
        self.asked.push((section, shown));
    }

    pub fn show_all(&mut self) {
        let hidden = self.run.iter().filter(|s| !s.on);
        self.asked.extend(hidden.map(|s| (s.brush, true)));
    }

    /// Whether `section` is hidden.
    pub fn hides(&self, section: Handle) -> bool {
        self.run.is_on(section) == Some(false)
    }

    /// Whether the map has none.
    pub fn is_empty(&self) -> bool {
        self.run.is_empty()
    }

    /// What belongs to the section, brushes first.
    pub fn members(&self, section: Handle) -> Vec<ObjectRef> {
        let s = self.run.get(section);
        s.map(|s| s.members().collect()).unwrap_or_default()
    }

    /// Everything live again, as Play wants it. What was hidden is again at
    /// the first frame after it.
    pub fn stop(&mut self, world: &mut World) {
        if self.world != world.identity() || self.run.is_empty() {
            return;
        }
        let hidden: Vec<_> = self.run.iter().filter(|s| !s.on).map(|s| s.brush).collect();
        self.run.release(world);
        self.asked.extend(hidden.into_iter().map(|h| (h, false)));
        self.switched += 1;
    }

    /// The list, made again only when the map or a switch has changed.
    pub fn refresh(&mut self, world: &World) {
        let now = Some((self.revision, self.switched));
        if self.made == now || (self.run.is_empty() && self.rows.is_empty()) {
            return;
        }
        self.made = now;
        let b = &world.brushes;
        let row = |s: &fio_sim::sections::Section| {
            let r = b.row(s.brush)?;
            let at = |k: usize| (s.bounds[k] + s.bounds[k + 3]) * 0.5;
            Some(Row {
                brush: s.brush,
                name: crate::hierarchy::brush_label(&b.records[r], r),
                shown: s.on,
                brushes: 0,
                things: 0,
                at_start: kinds::section_on(&b.records[r]),
                auto: s.auto,
                top: [at(0), s.bounds[4], at(2)],
            })
        };
        self.rows = self.run.iter().filter_map(row).collect();
        self.counted = None;
    }

    /// What belongs to each, counted: only the list needs it.
    pub fn count(&mut self) {
        if self.counted == self.made {
            return;
        }
        self.counted = self.made;
        for row in &mut self.rows {
            let Some(s) = self.run.get(row.brush) else {
                continue;
            };
            let brushes = s.members().filter(|o| matches!(o, ObjectRef::Brush(_)));
            row.brushes = brushes.count();
            row.things = s.members().len() - row.brushes;
        }
    }

    /// The list as [`EditorSections::refresh`] last made it.
    pub fn rows(&self) -> &[Row] {
        &self.rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::Scene;
    use fio_editor::{Command, Editor};

    /// Two rooms side by side with a post they share, a section round each.
    const MAP: &str = r#"{"version": 5, "brushes": [
      {"id": "left", "name": "left", "pos": [-200, 0, 0], "size": [64, 64, 64]},
      {"id": "right", "name": "right", "pos": [200, 0, 0], "size": [64, 64, 64]},
      {"id": "post", "name": "post", "pos": [0, 0, 0], "size": [32, 64, 32]},
      {"id": "far", "name": "far", "pos": [5000, 0, 0], "size": [64, 64, 64]},
      {"id": "a", "name": "West", "pos": [-150, 0, 0], "size": [320, 256, 256], "is_section": true, "section_on": false},
      {"id": "b", "name": "East", "pos": [150, 0, 0], "size": [320, 256, 256], "is_section": true, "section_auto": true}],
      "things": [{"type": "light", "pos": [-200, 100, 0], "properties": {"name": "lamp", "id": "lamp", "radius": 100}}]}"#;

    fn load(doc: &str) -> Editor {
        Editor::load_doc(
            &fio_json::parse(doc).unwrap(),
            fio_editor::default_registry(None),
            fio_entities::EntityContext::deterministic(),
            || "2026-01-01T00:00:00".into(),
        )
        .unwrap()
    }

    fn frame(s: &mut EditorSections, ed: &mut Editor) {
        s.frame(&mut ed.world, ed.revision);
        s.refresh(&ed.world);
        s.count();
    }

    fn brush(ed: &Editor, id: &str) -> Handle {
        match ed.world.lookup_id(id) {
            Some(ObjectRef::Brush(h)) => h,
            other => panic!("{id}: {other:?}"),
        }
    }

    /// The ids of the brushes out of the views.
    fn gone(ed: &Editor) -> Vec<&str> {
        let b = &ed.world.brushes;
        let off = (0..b.len()).filter(|&r| b.is_section_off(r));
        off.map(|r| &*b.ids[r]).collect()
    }

    #[test]
    fn the_list_says_what_each_section_has_and_all_are_shown_at_first() {
        let mut ed = load(MAP);
        let mut s = EditorSections::default();
        frame(&mut s, &mut ed);
        let row = |r: &Row| {
            let ticks = (r.shown, r.at_start, r.auto);
            (r.name.clone(), r.brushes, r.things, ticks)
        };
        let rows: Vec<_> = s.rows().iter().map(row).collect();
        assert_eq!(
            rows,
            [
                ("West".into(), 2, 1, (true, false, false)),
                ("East".into(), 2, 0, (true, true, true)),
            ]
        );
        assert_eq!(s.rows()[0].top, [-150.0, 128.0, 0.0]);
        assert_eq!(gone(&ed), [""; 0], "off at start is shown in the editor");

        // Renamed and ticked, the list follows.
        let a = brush(&ed, "a");
        for (key, value) in [("name", "Cellar".into()), ("section_on", true.into())] {
            ed.apply(&Command::SetBrushField {
                brush: a,
                key: key.into(),
                value,
            });
        }
        frame(&mut s, &mut ed);
        assert_eq!((&*s.rows()[0].name, s.rows()[0].at_start), ("Cellar", true));
    }

    #[test]
    fn hiding_one_writes_nothing_and_leaves_what_it_shares() {
        let mut ed = load(MAP);
        let (mut s, mut scene) = (EditorSections::default(), Scene::new());
        scene.set_editing(true);
        frame(&mut s, &mut ed);
        scene.sync(&mut ed.world, &[]);
        let before = (ed.map_text(false).unwrap().0, ed.undo_serial(), ed.revision);
        let whole = scene.view_2d(0);
        assert!(scene.filtered.is_empty());

        let (a, b) = (brush(&ed, "a"), brush(&ed, "b"));
        s.show(a, false);
        frame(&mut s, &mut ed);
        scene.sync(&mut ed.world, &[]);
        assert_eq!(gone(&ed), ["left"], "the post is the other's too");
        assert!(s.hides(a) && !s.rows()[0].shown && s.rows()[1].shown);
        let lamp = ed.world.lookup_id("lamp").unwrap();
        let left = ObjectRef::Brush(brush(&ed, "left"));
        assert_eq!(
            scene.filtered,
            [lamp, left].into(),
            "in no view, nor picked"
        );
        assert_ne!(scene.view_2d(0), whole);
        assert_eq!(scene.lights.len(), 0);

        s.show(b, false);
        frame(&mut s, &mut ed);
        assert_eq!(gone(&ed), ["left", "right", "post"]);
        // Nothing of it is in the map, nor in undo.
        let after = (ed.map_text(false).unwrap().0, ed.undo_serial(), ed.revision);
        assert!(after == before && !ed.undo());

        s.show_all();
        frame(&mut s, &mut ed);
        scene.sync(&mut ed.world, &[]);
        assert!(gone(&ed).is_empty() && scene.filtered.is_empty());
        assert_eq!(scene.lights.len(), 1);
        assert_eq!(scene.view_2d(0), whole);
    }

    /// Play has everything, and what was hidden is again after it.
    #[test]
    fn play_starts_with_nothing_hidden_here() {
        let mut ed = load(MAP);
        let mut s = EditorSections::default();
        frame(&mut s, &mut ed);
        s.show(brush(&ed, "a"), false);
        frame(&mut s, &mut ed);
        s.stop(&mut ed.world);
        assert!(gone(&ed).is_empty() && ed.world.brushes.section_off() == 0);
        frame(&mut s, &mut ed);
        assert_eq!(gone(&ed), ["left"]);
        assert!(!s.rows()[0].shown);

        // Another map opens with all of it shown.
        let mut other = load(MAP);
        frame(&mut s, &mut other);
        assert!(gone(&other).is_empty() && s.rows()[0].shown);
    }

    #[test]
    fn made_and_unmade_the_list_and_what_is_hidden_follow() {
        let mut ed = load(MAP);
        let mut s = EditorSections::default();
        frame(&mut s, &mut ed);
        let a = brush(&ed, "a");
        s.show(a, false);
        frame(&mut s, &mut ed);
        ed.apply(&Command::ToggleSections(vec![a]));
        frame(&mut s, &mut ed);
        assert_eq!((s.rows().len(), gone(&ed).len()), (1, 0));
        assert!(ed.undo());
        frame(&mut s, &mut ed);
        assert_eq!(s.rows().len(), 2);
        // The last of them gone, there is no list.
        ed.apply(&Command::ToggleSections(vec![a, brush(&ed, "b")]));
        frame(&mut s, &mut ed);
        assert!(s.is_empty() && s.rows().is_empty() && gone(&ed).is_empty());
    }

    /// Nothing changed, nothing is looked at; one thing changed, no more than
    /// on a small map; and without sections, nothing ever.
    #[test]
    #[cfg_attr(not(debug_assertions), ignore = "counted in debug builds alone")]
    fn a_frame_looks_at_what_was_edited_alone() {
        let rows = |s: &mut EditorSections, ed: &mut Editor| {
            fio_prof::tally::begin();
            frame(s, ed);
            let looked = fio_prof::tally::take();
            looked.iter().map(|(_, l)| l.total()).sum::<u64>()
        };
        let edited = |doc: &str| {
            let (mut ed, mut s) = (load(doc), EditorSections::default());
            let first = rows(&mut s, &mut ed);
            assert_eq!(rows(&mut s, &mut ed), 0);
            ed.apply(&Command::SetBrushField {
                brush: brush(&ed, "left"),
                key: "name".into(),
                value: "x".into(),
            });
            (first, rows(&mut s, &mut ed))
        };
        let more: String = (0..400)
            .map(|i| format!(r#"{{"id": "m{i}", "pos": [{i}, 0, 0], "size": [8, 8, 8]}},"#))
            .collect();
        let large = MAP.replacen("[", &format!("[{more}"), 1);
        let (small, large) = (edited(MAP), edited(&large));
        println!("{small:?} {large:?}");
        assert!(small.1 > 0 && large.0 > small.0);
        assert_eq!(small.1, large.1);
        let plain = MAP.replace(r#""is_section": true"#, r#""lock": false"#);
        assert_eq!(edited(&plain), (0, 0));
    }
}
