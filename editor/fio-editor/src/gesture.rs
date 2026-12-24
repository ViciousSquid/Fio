//! Mouse gestures in the 2D and 3D views, as `View2D.mousePressEvent` /
//! `mouseMoveEvent` / `mouseReleaseEvent` and the 3D view's click handle them.
//! The app forwards raw world-space input here; the oracle replay does too.

use crate::editor::Editor;
use crate::grid::ViewKind;
use crate::pick;
use fio_math::DVec3;
use fio_world::ObjectRef;

/// The base 2D tool (`MainWindow.tool_mode`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Tool {
    #[default]
    Select,
    Brush,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub shift: bool,
    pub alt: bool,
    pub ctrl: bool,
}

/// A 2D gesture in progress (besides an object drag, see `Editor::dragging`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Gesture2D {
    /// Brush tool on empty space: the snapped corners of the box being drawn.
    Draw {
        view: ViewKind,
        start: [f64; 2],
        current: [f64; 2],
    },
    /// Select tool on empty space: the rubber band (unsnapped).
    Marquee {
        view: ViewKind,
        start: [f64; 2],
        current: [f64; 2],
    },
}

/// What a press started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pressed {
    Nothing,
    Drag,
    Draw,
    Marquee,
}

/// Entity hit square in a 2D view, in pixels (`get_object_at`'s 12 px).
pub const THING_PICK_PX: f64 = 12.0;
/// A marquee smaller than this many pixels both ways is a click.
pub const MARQUEE_CLICK_PX: f64 = 3.0;

impl Editor {
    /// Left press in a 2D view at `world` (view axes, unsnapped). `zoom` is
    /// pixels per world unit (entity hit square and click threshold).
    pub fn press_2d(
        &mut self,
        view: ViewKind,
        tool: Tool,
        world: [f64; 2],
        mods: Mods,
        zoom: f64,
    ) -> Pressed {
        self.gesture = None;
        let tol = THING_PICK_PX / zoom.max(1e-6);
        self.refresh_bounds();
        let cands = {
            let mut idx = std::mem::take(&mut self.bounds);
            let c = pick::candidates_2d_indexed(
                &self.world,
                &self.shapes,
                &mut idx,
                view,
                world,
                tol,
                |o| self.skips_2d(o),
            );
            self.bounds = idx;
            c
        };
        let mut clicked = if mods.alt {
            pick::cycle_pick(&cands, self.primary())
        } else {
            cands.first().copied()
        };
        // The Brush tool draws: a plain click on a brush is empty space.
        if tool == Tool::Brush && matches!(clicked, Some(ObjectRef::Brush(_))) && !mods.shift {
            clicked = None;
        }
        match clicked {
            Some(o) if mods.shift => self.toggle_selected(o),
            // Keep the group; a click that drags nothing flips its handles.
            Some(o) if self.is_selected(o) && self.selection.len() > 1 => {
                self.manip.maybe_toggle = true
            }
            other => {
                self.set_selection(other);
                self.manip.group_rotate = false;
            }
        }
        match clicked {
            Some(o) if !mods.shift => {
                if self.drag_begin(view, o, world) {
                    Pressed::Drag
                } else {
                    Pressed::Nothing
                }
            }
            Some(_) => Pressed::Nothing,
            None => {
                if tool == Tool::Brush {
                    let s = self.grid.snap2(world);
                    self.gesture = Some(Gesture2D::Draw {
                        view,
                        start: s,
                        current: s,
                    });
                    Pressed::Draw
                } else {
                    self.gesture = Some(Gesture2D::Marquee {
                        view,
                        start: world,
                        current: world,
                    });
                    Pressed::Marquee
                }
            }
        }
    }

    /// Mouse move with the left button held.
    pub fn move_2d(&mut self, world: [f64; 2]) {
        if self.dragging().is_some() {
            self.drag_to(world);
            return;
        }
        let snapped = self.grid.snap2(world);
        match self.gesture.as_mut() {
            Some(Gesture2D::Draw { current, .. }) => *current = snapped,
            Some(Gesture2D::Marquee { current, .. }) => *current = world,
            None => {}
        }
    }

    /// What the marquee drawn from `start` to `current` takes: what it
    /// touches, or (`enclosed`) only what is wholly in it.
    fn objects_between(
        &mut self,
        view: ViewKind,
        start: [f64; 2],
        current: [f64; 2],
        enclosed: bool,
    ) -> Vec<ObjectRef> {
        self.refresh_bounds();
        let mut idx = std::mem::take(&mut self.bounds);
        let hits = pick::objects_in_rect_indexed(
            &self.world,
            &mut idx,
            view,
            start,
            current,
            enclosed,
            |o| self.skips_2d(o),
        );
        self.bounds = idx;
        hits
    }

    /// What letting go of the marquee now would select (`marquee_hits`).
    pub fn marquee_hits(&mut self, enclosed: bool) -> Vec<ObjectRef> {
        match self.gesture {
            Some(Gesture2D::Marquee {
                view,
                start,
                current,
            }) => self.objects_between(view, start, current, enclosed),
            _ => Vec::new(),
        }
    }

    /// Left release. Returns whether the scene changed.
    pub fn release_2d(&mut self, mods: Mods, zoom: f64) -> bool {
        if self.dragging().is_some() {
            let before = self.history.undo_len();
            self.drag_end();
            return self.history.undo_len() != before;
        }
        match self.gesture.take() {
            Some(Gesture2D::Draw {
                view,
                start,
                current,
            }) => self.draw_box(view, start, current).is_some(),
            Some(Gesture2D::Marquee {
                view,
                start,
                current,
            }) => {
                let min_world = MARQUEE_CLICK_PX / zoom.max(1e-6);
                let (w, h) = ((current[0] - start[0]).abs(), (current[1] - start[1]).abs());
                if w < min_world && h < min_world {
                    self.set_selection([]);
                } else {
                    let hits = self.objects_between(view, start, current, mods.alt);
                    self.set_selection(hits);
                    self.manip.group_rotate = false;
                }
                false
            }
            None => false,
        }
    }

    /// The nearest object a world ray meets, of what the 3D view shows.
    pub fn along(&mut self, o: DVec3, d: DVec3) -> Option<(ObjectRef, f64)> {
        self.refresh_bounds();
        pick::pick_ray_indexed(&self.world, &mut self.bounds, o, d, |o| {
            self.view_hidden.contains(&o)
        })
    }

    /// The face it meets first.
    pub fn face_along(&mut self, o: DVec3, d: DVec3) -> Option<(fio_world::Handle, String)> {
        self.refresh_bounds();
        pick::pick_face_indexed(&self.world, &mut self.bounds, o, d, |o| {
            self.view_hidden.contains(&o)
        })
    }

    /// The nearest object under the pixel `at` of the 3D view, and how far.
    pub fn nearest_3d(
        &mut self,
        cam: &crate::gizmo::Camera,
        at: [f64; 2],
    ) -> Option<(ObjectRef, f64)> {
        self.refresh_bounds();
        let (o, d) = cam.ray(at);
        let mut best: Option<(ObjectRef, f64)> = None;
        pick::ray_hits(
            &self.world,
            &mut self.bounds,
            o,
            d,
            Some((cam, at)),
            |o| self.view_hidden.contains(&o),
            |o, t| {
                if best.is_none_or(|b| pick::goes_first(&self.world, (o, t), b)) {
                    best = Some((o, t));
                }
            },
        );
        best
    }

    /// The object under the pixel `at` of the 3D view; `cycle` (Alt) goes on
    /// to the next one behind the primary.
    pub fn under_3d(
        &mut self,
        cam: &crate::gizmo::Camera,
        at: [f64; 2],
        cycle: bool,
    ) -> Option<ObjectRef> {
        self.refresh_bounds();
        let (o, d) = cam.ray(at);
        let found = pick::drill_ray(&self.world, &mut self.bounds, o, d, Some((cam, at)), |o| {
            self.view_hidden.contains(&o)
        });
        if cycle {
            pick::cycle_pick(&found, self.primary())
        } else {
            let first = *found.first()?;
            // Alone, a brush the eye is inside is looked through.
            let inside = matches!(first, ObjectRef::Brush(h) if self.world.brushes.record(h).is_some_and(|r| pick::brush_ray_entry(r, o, d).is_none()));
            (!inside).then_some(first)
        }
    }
}
