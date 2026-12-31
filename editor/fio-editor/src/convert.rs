//! The 2D views' Convert To commands that make physics objects, each one
//! undo step: Props made prop_physics and back (`View2D.set_prop_physics`,
//! `engine.prop_entity.convert_prop`), and a brush made prop_physics and
//! back (`View2D.set_brush_physics`, `engine.physics.brush_body`).
//!
//! Python's toasts are returned: `Ok(message)` when something changed,
//! `Err(why)` when it was refused; `Ok("")` when there was nothing to do.

use fio_entities::prop::{convert_prop, is_physics_prop, PROP_PHYSICS_TYPE, PROP_TYPE};
use fio_geometry::brush::Solve;
use fio_geometry::kinds::{self, Kind};
use fio_json::{Map, Value};
use fio_physics::brush_body;
use fio_world::{Handle, ObjectRef};

use crate::Editor;

fn truthy(m: &Map, key: &str) -> bool {
    m.get(key).is_some_and(Value::truthy)
}

impl Editor {
    /// Whether the thing is a Prop (a prop_physics included): what Convert
    /// To > Prop Physics / Prop applies to.
    pub fn is_prop(&self, h: Handle) -> bool {
        self.world
            .things
            .row(h)
            .is_some_and(|r| matches!(&*self.world.things.kind[r], "prop" | "propphysics"))
    }

    /// `set_prop_physics(props, physics)`: the Props among `things` made
    /// prop_physics (`physics`) or plain Props, as one step; those already
    /// that kind are left be, and all of them end selected. A locked Prop
    /// refuses the lot.
    pub fn convert_props(&mut self, things: &[Handle], physics: bool) -> Result<String, String> {
        let props: Vec<Handle> = things
            .iter()
            .copied()
            .filter(|&h| self.is_prop(h))
            .collect();
        let targets: Vec<Handle> = props
            .iter()
            .copied()
            .filter(|&h| {
                self.world
                    .things
                    .row(h)
                    .is_some_and(|r| is_physics_prop(&self.world.things.props[r]) != physics)
            })
            .collect();
        if targets.is_empty() {
            return Ok(String::new());
        }
        if targets.iter().any(|&h| {
            self.world
                .things
                .row(h)
                .is_some_and(|r| truthy(&self.world.things.props[r], "lock"))
        }) {
            return Err("Cannot convert a locked Prop".into());
        }
        self.begin(if physics {
            "Convert To Prop Physics"
        } else {
            "Convert To Prop"
        });
        for &h in &targets {
            self.edit_thing(h, |rec| {
                if let Some(Value::Object(p)) = rec.get_mut("properties") {
                    convert_prop(p, physics);
                }
                rec.insert(
                    "type",
                    Value::Str(
                        if physics {
                            PROP_PHYSICS_TYPE
                        } else {
                            PROP_TYPE
                        }
                        .into(),
                    ),
                );
            });
        }
        self.set_selection(props.iter().map(|&h| ObjectRef::Thing(h)));
        self.commit();
        let n = targets.len();
        Ok(match (physics, n) {
            (true, 1) => "Prop made a prop_physics".into(),
            (true, _) => format!("{n} Props made prop_physics"),
            (false, 1) => "prop_physics made a plain Prop".into(),
            (false, _) => format!("{n} prop_physics made plain Props"),
        })
    }

    /// `set_brush_physics(brush, physics)`: the brush made a prop_physics
    /// (`physics`; `None`: whichever it is not) or a plain brush again, as
    /// one step, selected. A locked brush, or one that may not be a physics
    /// object (`brush_kinds.refusal`), is refused.
    pub fn set_brush_physics(
        &mut self,
        brush: Handle,
        physics: Option<bool>,
    ) -> Result<String, String> {
        let Some(row) = self.world.brushes.row(brush) else {
            return Ok(String::new());
        };
        let rec = &self.world.brushes.records[row];
        if truthy(rec, "lock") {
            return Err("Cannot convert a locked brush".into());
        }
        let now = brush_body::is_physics_brush(rec);
        let physics = physics.unwrap_or(!now);
        if physics == now {
            return Ok(String::new());
        }
        if physics {
            if let Some(why) = kinds::refusal(rec, Kind::Physics) {
                return Err(why.into());
            }
        }
        self.begin(if physics {
            "Convert To Prop Physics"
        } else {
            "Convert back to brush"
        });
        self.edit_brush(brush, |b| {
            if physics {
                brush_body::make(b)
            } else {
                brush_body::unmake(b)
            }
        });
        self.set_selection([ObjectRef::Brush(brush)]);
        self.commit();
        Ok(if physics {
            let kg = self.world.brushes.row(brush).map_or(0.0, |r| {
                brush_body::mass(&self.world.brushes.records[r], &Solve)
            });
            format!("Brush made a prop_physics ({kg:.1} kg)")
        } else {
            "Brush made a plain brush again".into()
        })
    }
}

/// What a right-click in a 2D view may convert (`View2D.contextMenuEvent`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ConvertTargets {
    /// The selected brush under the cursor (`get_brush_at`, then only when
    /// selected; never a curve): its conversions and "Select Inside".
    pub brush: Option<Handle>,
    /// That brush is a prop_physics already.
    pub brush_physics: bool,
    /// Whether that brush is locked (its Terrain entry is not offered).
    pub brush_locked: bool,
    /// `selected_brushes()`, when no curve is among them: "Gravity
    /// Volume" and "Section", or back to plain brushes.
    pub gravity: Vec<Handle>,
    /// All of `gravity` are gravity volumes.
    pub all_gravity: bool,
    /// All of `gravity` are sections.
    pub all_sections: bool,
    /// `prop_conversion_targets`: the selected Props.
    pub props: Vec<Handle>,
    /// Some of `props` are plain Props ("Prop Physics" offered).
    pub any_plain: bool,
    /// Some of `props` are prop_physics ("Prop" offered).
    pub any_physics: bool,
    /// The selected curve under the cursor (then not `brush`).
    pub curve: Option<Handle>,
    /// The click was on an object (a selected brush or Thing): the menu
    /// offers no new Things (`on_object`).
    pub on_object: bool,
}

impl Editor {
    /// `get_brush_at`: the last brush (not hidden, nor locked when locked
    /// brushes are not selectable) whose pos/size box holds `p` on the view's
    /// axes.
    pub fn brush_at_2d(&self, view: crate::ViewKind, p: [f64; 2]) -> Option<Handle> {
        self.brush_at_2d_of(view, p, |_| true)
    }

    fn brush_at_2d_of(
        &self,
        view: crate::ViewKind,
        p: [f64; 2],
        among: impl Fn(Handle) -> bool,
    ) -> Option<Handle> {
        let (i1, i2) = view.axes();
        let b = &self.world.brushes;
        (0..b.len()).rev().find_map(|r| {
            let inside = |i: usize, q: f64| {
                let (p, half) = (b.pos[r][i], b.size[r][i] / 2.0);
                (p - half).min(p + half) <= q && q <= (p - half).max(p + half)
            };
            if !inside(i1, p[0]) || !inside(i2, p[1]) {
                return None;
            }
            let h = b.handle(r);
            let gone = b.hidden_itself(r)
                || self.view_hidden.contains(&ObjectRef::Brush(h))
                || (self.locked_not_selectable_2d && b.locked(r));
            (!gone && among(h)).then_some(h)
        })
    }

    /// `get_object_at`: the first 2D candidate (a Thing before a brush).
    pub fn object_at_2d(
        &mut self,
        view: crate::ViewKind,
        p: [f64; 2],
        zoom: f64,
    ) -> Option<ObjectRef> {
        self.objects_at_2d(view, p, zoom).first().copied()
    }

    fn objects_at_2d(&mut self, view: crate::ViewKind, p: [f64; 2], zoom: f64) -> Vec<ObjectRef> {
        let tol = crate::gesture::THING_PICK_PX / zoom.max(1e-6);
        self.refresh_bounds();
        let mut idx = std::mem::take(&mut self.bounds);
        let c = crate::pick::candidates_2d_indexed(
            &self.world,
            &self.shapes,
            &mut idx,
            view,
            p,
            tol,
            |o| self.skips_2d(o),
        );
        self.bounds = idx;
        c
    }

    /// The Convert To targets of a right-click at `p` (world, on the view's
    /// axes) at `zoom`.
    pub fn convert_targets(
        &mut self,
        view: crate::ViewKind,
        p: [f64; 2],
        zoom: f64,
    ) -> ConvertTargets {
        let mut t = ConvertTargets::default();
        let selected_brushes: Vec<Handle> = self
            .selection
            .iter()
            .filter_map(|o| match *o {
                ObjectRef::Brush(h) if self.world.brushes.row(h).is_some() => Some(h),
                _ => None,
            })
            .collect();
        let records = || {
            selected_brushes
                .iter()
                .filter_map(|&h| self.world.brushes.record(h))
        };
        if !records().any(fio_geometry::patch::is_curve) {
            t.all_gravity = !selected_brushes.is_empty()
                && records().all(fio_geometry::kinds::is_gravity_volume);
            t.all_sections =
                !selected_brushes.is_empty() && records().all(fio_geometry::kinds::is_section);
            t.gravity = selected_brushes.clone();
        }
        // Python asks only the last brush there, so a floor made later hid a
        // selected brush's menu; here the selected one under the cursor.
        t.brush = self.brush_at_2d_of(view, p, |h| selected_brushes.contains(&h));
        if let Some(r) = t.brush.and_then(|h| self.world.brushes.row(h)) {
            let rec = &self.world.brushes.records[r];
            t.brush_physics = brush_body::is_physics_brush(rec);
            t.brush_locked = truthy(rec, "lock");
            if fio_geometry::patch::is_curve(rec) {
                t.curve = t.brush.take();
                t.brush_physics = false;
            }
        }
        // (Python takes any Thing there. One that is not selected is not what
        // is meant: a model that covers half a map left no place in it to put
        // an entity.)
        let on_thing = !self.selection.is_empty()
            && self
                .objects_at_2d(view, p, zoom)
                .iter()
                .any(|o| matches!(o, ObjectRef::Thing(_)) && self.selection.contains(o));
        t.props = self
            .selection
            .iter()
            .filter_map(|o| match *o {
                ObjectRef::Thing(h) if self.is_prop(h) => Some(h),
                _ => None,
            })
            .collect();
        for &h in &t.props {
            let physics = self
                .world
                .things
                .row(h)
                .is_some_and(|r| is_physics_prop(&self.world.things.props[r]));
            t.any_physics |= physics;
            t.any_plain |= !physics;
        }
        t.on_object = t.brush.is_some() || t.curve.is_some() || on_thing;
        t
    }
}

#[cfg(test)]
mod tests {
    use crate::{Command, Editor, Outcome};
    use fio_json::Value;
    use fio_world::ObjectRef;

    fn editor(doc: &str) -> Editor {
        Editor::load_doc(
            &fio_json::parse(doc).unwrap(),
            crate::default_registry(None),
            fio_entities::EntityContext::deterministic(),
            || "2026-01-01T00:00:00".into(),
        )
        .unwrap()
    }

    /// Over a model that is not selected the menu offers new Things, as over
    /// nothing; over a selected one what that can become.
    #[test]
    fn a_right_click_on_what_is_not_selected_offers_new_things() {
        let mut ed = editor(
            r#"{"version":5,"brushes":[],"things":[{"type":"prop","pos":[0,0,0],"properties":{"type":"prop","name":"P","model_path":"assets/models/Oil_Drum.obj","render_mode":"model","scale":[9,1,9]}}]}"#,
        );
        let prop = ed.world.things.handle(0);
        let top = crate::ViewKind::Top;
        let at = [1.0, 1.0];
        assert!(ed.object_at_2d(top, at, 1.0).is_some(), "it is there");
        let t = ed.convert_targets(top, at, 1.0);
        assert!(!t.on_object && t.props.is_empty() && !t.any_plain);
        ed.apply(&Command::Select(vec![ObjectRef::Thing(prop)]));
        let t = ed.convert_targets(top, at, 1.0);
        assert!(t.on_object && t.any_plain && t.props == [prop]);
        assert!(!ed.convert_targets(top, [5000.0, 0.0], 1.0).on_object);
    }

    /// A Prop made a prop_physics and back: one step each, undone whole;
    /// its mass the standard one scaled with its volume.
    #[test]
    fn a_prop_is_converted_and_back_with_undo() {
        let mut ed = editor(
            r#"{"version":5,"mass_unit":"kg","brushes":[],"things":[{"type":"prop","pos":[0,0,0],"properties":{"type":"prop","name":"P","model_path":"assets/models/Oil_Drum.obj","render_mode":"model","scale":[2,1,1]}}]}"#,
        );
        let h = ed.world.things.handle(0);
        let before = ed.world.to_level();
        let o = ed.apply(&Command::ConvertProps {
            things: vec![h],
            physics: true,
        });
        assert_eq!(o, Outcome::Converted(Ok("Prop made a prop_physics".into())));
        assert_eq!(&*ed.world.things.kind[0], "propphysics");
        let p = &ed.world.things.props[0];
        assert_eq!(p.get("type"), Some(&Value::Str("prop_physics".into())));
        assert_eq!(p.get("mass"), Some(&Value::Float(380.0)));
        assert_eq!(p.get("topples"), Some(&Value::Bool(true)));
        assert_eq!(ed.selection, [ObjectRef::Thing(h)]);
        // Already one: nothing to do, no step.
        let o = ed.apply(&Command::ConvertProps {
            things: vec![h],
            physics: true,
        });
        assert_eq!(o, Outcome::Converted(Ok(String::new())));
        ed.apply(&Command::ConvertProps {
            things: vec![h],
            physics: false,
        });
        assert_eq!(&*ed.world.things.kind[0], "prop");
        assert!(ed.world.things.props[0].get("mass").is_none());
        ed.apply(&Command::Undo);
        assert_eq!(&*ed.world.things.kind[0], "propphysics");
        ed.apply(&Command::Undo);
        assert_eq!(ed.world.to_level(), before);
    }

    #[test]
    fn a_locked_prop_or_brush_is_refused() {
        let mut ed = editor(
            r#"{"version":5,"brushes":[{"id":"b","pos":[0,32,0],"size":[64,64,64],"lock":true}],"things":[{"type":"prop","pos":[0,0,0],"properties":{"type":"prop","name":"P","lock":true}}]}"#,
        );
        let (t, b) = (ed.world.things.handle(0), ed.world.brushes.handle(0));
        let o = ed.apply(&Command::ConvertProps {
            things: vec![t],
            physics: true,
        });
        assert_eq!(
            o,
            Outcome::Converted(Err("Cannot convert a locked Prop".into()))
        );
        let o = ed.apply(&Command::SetBrushPhysics {
            brush: b,
            physics: None,
        });
        assert_eq!(
            o,
            Outcome::Converted(Err("Cannot convert a locked brush".into()))
        );
        assert_eq!(ed.apply(&Command::Undo), Outcome::Stepped(None));
    }

    /// A brush made a prop_physics weighs its volume; back, its settings go.
    #[test]
    fn a_brush_is_made_a_physics_object_and_back() {
        let mut ed = editor(
            r#"{"version":5,"brushes":[{"id":"b","pos":[0,32,0],"size":[128,64,64]}],"things":[]}"#,
        );
        let b = ed.world.brushes.handle(0);
        let before = ed.world.to_level();
        let o = ed.apply(&Command::SetBrushPhysics {
            brush: b,
            physics: None,
        });
        assert_eq!(
            o,
            Outcome::Converted(Ok("Brush made a prop_physics (40.0 kg)".into()))
        );
        assert!(fio_physics::brush_body::is_physics_brush(
            &ed.world.brushes.records[0]
        ));
        assert_eq!(ed.selection, [ObjectRef::Brush(b)]);
        let o = ed.apply(&Command::SetBrushPhysics {
            brush: b,
            physics: None,
        });
        assert_eq!(
            o,
            Outcome::Converted(Ok("Brush made a plain brush again".into()))
        );
        assert_eq!(ed.world.to_level(), before);
        ed.apply(&Command::Undo);
        ed.apply(&Command::Undo);
        assert_eq!(ed.world.to_level(), before);
    }
}
