//! What the 2D views' left button takes hold of besides an object: a brush's
//! resize handles, the group box's (scale or rotate), a brush's side, a
//! vertex, edge or face, a light volume's handles and light source, a
//! trigger's connection line, the points' drag box, and copies carried to
//! where they go (`View2D.mousePressEvent` and what it starts).
//!
//! Every hold works from the records as they were at the press, so a drag
//! back leaves no step, a cancel is exact, and crossing the opposite side
//! does not make the box creep (Python resizes from the last move). Locked
//! objects stay put in a group resize and rotate, as in every other move.

use fio_geometry::brush::{brush_has_geometry, fit_brush_to_bounds, get_shape};
use fio_geometry::convex::ConvexGeometry;
use fio_json::{Map, Value};
use fio_math::{det, DVec3};
use fio_world::{Handle, ObjectRef};

use crate::component::{self, ComponentDrag, ComponentMode, ComponentRef};
use crate::gesture::{Mods, Tool};
use crate::pick::{light_volume_box, light_volume_source, VolumeRect};
use crate::pynum::float;
use crate::{Editor, Outcome, ViewKind};

/// `COMPONENT_GRAB_PIXELS`, `SIDE_GRAB_PIXELS`, the resize handles' reach
/// (`handle_size`), `connection_snap_threshold`.
pub const COMPONENT_GRAB_PX: f64 = 9.0;
pub const SIDE_GRAB_PX: f64 = 7.0;
const HANDLE_PX: f64 = 10.0;
const CONNECT_PX: f64 = 30.0;
/// `LightVolume.MIN_SIZE`.
const VOLUME_MIN: f64 = 8.0;

/// `light_volume_handles.HANDLE_KEYS`: the side of each axis a handle moves.
pub const VOLUME_HANDLES: [(i8, i8); 8] = [
    (-1, -1),
    (1, -1),
    (-1, 1),
    (1, 1),
    (0, -1),
    (0, 1),
    (-1, 0),
    (1, 0),
];

/// A resize handle's side of each view axis, in the order the views draw
/// them (`get_resize_handles`: TL, TR, BL, BR, top, bottom, left, right).
/// Screen down is world down in the front and side views, up in the top's.
pub fn handle_sides(i: usize, y_up: bool) -> (i8, i8) {
    let (x, down) = [
        (-1, -1),
        (1, -1),
        (-1, 1),
        (1, 1),
        (0, -1),
        (0, 1),
        (-1, 0),
        (1, 0),
    ][i];
    (x, if y_up { -down } else { down })
}

/// Where the handle that moves `(x, y)` sides sits on the box `lo`-`hi`.
pub fn handle_point((x, y): (i8, i8), lo: [f64; 2], hi: [f64; 2]) -> [f64; 2] {
    let at = |s: i8, k: usize| match s {
        -1 => lo[k],
        1 => hi[k],
        _ => (lo[k] + hi[k]) / 2.0,
    };
    [at(x, 0), at(y, 1)]
}

/// The clip tool (`clip_points`, `clip_hover`, `clip_keep_positive`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ClipTool {
    pub view: Option<ViewKind>,
    pub a: Option<[f64; 2]>,
    pub b: Option<[f64; 2]>,
    /// The cursor, snapped, and as it is (`[` and `]` snap it again).
    pub hover: Option<[f64; 2]>,
    pub(crate) raw: Option<[f64; 2]>,
    /// The half on the cut's `+n` side is the one kept.
    pub keep_positive: bool,
    /// The strip chose what is kept: the cursor no longer does.
    pub(crate) fixed: bool,
    /// Both halves are.
    pub both: bool,
}

/// What is in hand.
#[derive(Clone, Debug)]
pub enum Held {
    /// A component, side or new corner, from a 2D view.
    Component {
        drag: ComponentDrag,
        view: ViewKind,
        start: [f64; 2],
        anchor: Option<DVec3>,
    },
    /// A component or face from the 3D view (`Command::Component3d`).
    Component3d {
        drag: ComponentDrag,
        map: component::ViewDrag,
    },
    /// A lone brush's handle.
    Brush {
        brush: Handle,
        before: Map,
        view: ViewKind,
        sides: (i8, i8),
    },
    /// The group box's, scaling.
    Group {
        objects: Vec<(ObjectRef, Map)>,
        lo: [f64; 2],
        hi: [f64; 2],
        view: ViewKind,
        sides: (i8, i8),
    },
    /// The group box's, turning (the free-rotate drag does the work).
    Spin,
    /// A light volume's light source (no `sides`) or box handle.
    Volume {
        thing: Handle,
        before: Map,
        view: ViewKind,
        sides: Option<(i8, i8)>,
    },
    /// A trigger's line to its target.
    Wire {
        source: Handle,
        view: ViewKind,
        zoom: f64,
        at: [f64; 2],
        target: Option<ObjectRef>,
    },
    /// The box that selects points.
    Points {
        view: ViewKind,
        start: [f64; 2],
        current: [f64; 2],
    },
    /// Copies following the cursor until a click drops them.
    Carry {
        objects: Vec<ObjectRef>,
        anchor: Option<(ViewKind, [f64; 2])>,
    },
    /// The transform gizmo.
    Gizmo(Box<crate::gizmo::GizmoDrag>),
}

/// The direct manipulation state of an editor.
#[derive(Debug, Default)]
pub struct Manip {
    pub mode: ComponentMode,
    /// The selected components and the one under the cursor.
    pub components: Vec<ComponentRef>,
    pub hover: Option<ComponentRef>,
    /// While a drag has them away from where they were pressed: the
    /// components as they were then (`components` follow the drag).
    pub(crate) pressed: Option<Vec<ComponentRef>>,
    /// `manip_mode == 'rotate'`: the group box's handles spin.
    pub group_rotate: bool,
    /// The 3D gizmo's mode (R).
    pub gizmo: crate::gizmo::GizmoMode,
    /// The clip tool, while it is on.
    pub clip: Option<ClipTool>,
    pub(crate) held: Option<Held>,
    /// A press on the group that may flip its handles on release.
    pub(crate) maybe_toggle: bool,
}

fn num3(v: Option<&Value>) -> Option<[f64; 3]> {
    let a = v?.as_array().filter(|a| a.len() >= 3)?;
    Some([float(&a[0])?, float(&a[1])?, float(&a[2])?])
}

fn plural(n: usize) -> &'static str {
    if n == 1 {
        ""
    } else {
        "s"
    }
}

/// A side dragged to `to`, its opposite kept: swapped when past it, at
/// least `min` apart.
fn slide(lo: &mut f64, hi: &mut f64, side: i8, to: f64, min: f64) {
    let (mut a, mut b) = if side < 0 { (to, *hi) } else { (*lo, to) };
    if b < a {
        std::mem::swap(&mut a, &mut b);
    }
    if b - a < min {
        if side < 0 {
            a = b - min;
        } else {
            b = a + min;
        }
    }
    (*lo, *hi) = (a, b);
}

impl Editor {
    /// What the mouse holds.
    pub fn held(&self) -> Option<&Held> {
        self.manip.held.as_ref()
    }

    /// `_selection_bounds_2d()`: the box around the whole selection.
    pub fn group_box_2d(&self, view: ViewKind) -> Option<([f64; 2], [f64; 2])> {
        let (i1, i2) = view.axes();
        let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
        for &o in &self.selection {
            let Some((a, b)) = (match o {
                ObjectRef::Brush(h) => self.bounds.bounds(h).or_else(|| self.object_bounds(o)),
                ObjectRef::Thing(h) => self.world.things.row(h).map(|r| {
                    (
                        self.world.things.pos[r].to_array(),
                        self.world.things.pos[r].to_array(),
                    )
                }),
            }) else {
                continue;
            };
            for (k, i) in [(0, i1), (1, i2)] {
                lo[k] = lo[k].min(a[i]);
                hi[k] = hi[k].max(b[i]);
            }
        }
        (lo[0] <= hi[0]).then_some((lo, hi))
    }

    /// The lone selected brush's box, when it has handles to show: unlocked,
    /// the only thing selected.
    pub fn brush_box_2d(&self, view: ViewKind) -> Option<(Handle, [f64; 2], [f64; 2])> {
        let [ObjectRef::Brush(h)] = self.selection[..] else {
            return None;
        };
        if self.is_locked(ObjectRef::Brush(h)) {
            return None;
        }
        let rec = self.world.brushes.record(h)?;
        let (p, s) = (num3(rec.get("pos"))?, num3(rec.get("size"))?);
        let (i1, i2) = view.axes();
        Some((
            h,
            [p[i1] - s[i1] / 2.0, p[i2] - s[i2] / 2.0],
            [p[i1] + s[i1] / 2.0, p[i2] + s[i2] / 2.0],
        ))
    }

    /// The selected light volume whose handles a view shows
    /// (`_handle_light_volume`): the only thing selected, unlocked.
    pub fn volume_handles(&self) -> Option<Handle> {
        let [ObjectRef::Thing(h)] = self.selection[..] else {
            return None;
        };
        let r = self.world.things.row(h)?;
        (&*self.world.things.kind[r] == "lightvolume" && !self.is_locked(ObjectRef::Thing(h)))
            .then_some(h)
    }

    /// The handle (`handle_sides`) of the box `lo`-`hi` under `p`.
    fn handle_under(
        p: [f64; 2],
        lo: [f64; 2],
        hi: [f64; 2],
        view: ViewKind,
        zoom: f64,
    ) -> Option<(i8, i8)> {
        (0..8).map(|i| handle_sides(i, view.y_up())).find(|&s| {
            let q = handle_point(s, lo, hi);
            ((q[0] - p[0]).abs() + (q[1] - p[1]).abs()) * zoom < HANDLE_PX
        })
    }

    /// The handle a press at `p` would take, for the cursor's shape: its
    /// sides, and whether it turns the group.
    pub fn handle_at_2d(&self, view: ViewKind, p: [f64; 2], zoom: f64) -> Option<((i8, i8), bool)> {
        if self.selection.len() >= 2 {
            let (lo, hi) = self.group_box_2d(view)?;
            return Some((
                Self::handle_under(p, lo, hi, view, zoom)?,
                self.manip.group_rotate,
            ));
        }
        let (_, lo, hi) = self.brush_box_2d(view)?;
        Some((Self::handle_under(p, lo, hi, view, zoom)?, false))
    }

    /// Grid step for component drags, 0 with snap off (`_snap_grid`).
    pub(crate) fn snap_step(&self) -> f64 {
        if self.grid.snap {
            self.grid.size as f64
        } else {
            0.0
        }
    }

    /// The component under `p` (`_pick_component`).
    fn component_under(&self, view: ViewKind, p: [f64; 2], zoom: f64) -> Option<ComponentRef> {
        component::pick_2d(
            &self.component_targets(),
            self.manip.mode,
            p,
            view.axes(),
            COMPONENT_GRAB_PX / zoom.max(1e-6),
        )
    }

    /// The pointer moved over a view with nothing pressed: the copies being
    /// carried follow, the clip preview and the lit component are its.
    pub fn hover_2d(&mut self, view: ViewKind, p: [f64; 2], zoom: f64) {
        if matches!(self.manip.held, Some(Held::Carry { .. })) {
            self.carry_to(view, p);
        } else if self.manip.clip.is_some() {
            self.clip_hover(view, p);
        } else if self.manip.mode != ComponentMode::Object {
            self.manip.hover = self.component_under(view, p, zoom);
        }
    }

    /// Whether [`Editor::hover_2d`] has anything to do.
    pub fn wants_hover(&self) -> bool {
        matches!(self.manip.held, Some(Held::Carry { .. }))
            || self.manip.clip.is_some()
            || self.manip.mode != ComponentMode::Object
    }

    /// Shift+Space: the copies, in hand until a click drops them.
    pub fn carry_clones(&mut self, view: Option<ViewKind>) -> Vec<ObjectRef> {
        self.finish_held();
        self.begin("Clone");
        let objects = self.clone_selection(view);
        if objects.is_empty() {
            self.abort();
        } else {
            self.manip.held = Some(Held::Carry {
                objects: objects.clone(),
                anchor: None,
            });
        }
        objects
    }

    /// `set_component_mode(mode)`: the toast says what a drag now does, or
    /// that there is no brush to edit.
    pub fn set_component_mode(&mut self, mode: ComponentMode) -> Result<String, String> {
        self.cancel_held();
        if mode != ComponentMode::Object {
            self.manip.clip = None;
            self.cancel_rotate();
            self.rotate_mode = false;
        }
        if self.manip.mode != mode {
            self.manip.components.clear();
            self.manip.hover = None;
            self.manip.mode = mode;
        }
        // A selected curve's corners are its control points.
        self.edit_points(mode == ComponentMode::Vertex);
        if mode != ComponentMode::Object
            && !self
                .selection
                .iter()
                .any(|o| matches!(o, ObjectRef::Brush(_)))
        {
            return Err(format!("{} mode — select a brush first", mode.label()));
        }
        Ok(match mode {
            ComponentMode::Object => "Object mode — drag brushes, drag a side to stretch",
            ComponentMode::Face => {
                "Face mode — drag a face to move its plane (Ctrl-drag shears it)"
            }
            ComponentMode::Edge => "Edge mode — drag an edge",
            ComponentMode::Vertex => "Vertex mode — drag a vertex",
        }
        .into())
    }

    /// The left button went down at `p`: what it takes hold of before the
    /// objects get their turn. `None`: nothing here.
    pub(crate) fn press_handles(
        &mut self,
        view: ViewKind,
        tool: Tool,
        p: [f64; 2],
        mods: Mods,
        zoom: f64,
    ) -> Option<Outcome> {
        self.manip.maybe_toggle = false;
        if let Some(Held::Carry { .. }) = self.manip.held {
            return Some(self.finish_held());
        }
        self.finish_held();
        if self.rotate_mode {
            return None;
        }
        if self.manip.clip.is_some() {
            self.clip_press(view, p);
            return Some(Outcome::Done);
        }
        self.refresh_bounds();
        let (a1, a2) = view.axes();
        let tol = COMPONENT_GRAB_PX / zoom.max(1e-6);
        let mode = self.manip.mode;
        if mode == ComponentMode::Vertex && mods.ctrl {
            let targets = self.component_targets();
            if component::pick_2d(&targets, ComponentMode::Vertex, p, (a1, a2), tol).is_none() {
                if let Some(e) = component::pick_2d(&targets, ComponentMode::Edge, p, (a1, a2), tol)
                {
                    if let Some((a, b)) = self.edge_ends(&e) {
                        let at = component::closest_on_edge_2d(a, b, p, (a1, a2));
                        if self.begin_insert(&e, at, |drag| Held::Component {
                            drag,
                            view,
                            start: p,
                            anchor: Some(at),
                        }) {
                            return Some(Outcome::Done);
                        }
                    }
                }
            }
        }
        if mode != ComponentMode::Object {
            if let Some(r) = self.component_under(view, p, zoom) {
                let anchor = matches!(r.kind, ComponentMode::Vertex | ComponentMode::Edge)
                    .then_some(r.position);
                if self.begin_components(&r, mods, |drag| Held::Component {
                    drag,
                    view,
                    start: p,
                    anchor,
                }) {
                    return Some(Outcome::Done);
                }
            } else if mode == ComponentMode::Vertex {
                // On empty space or a brush being edited: the points' box.
                let targets: Vec<Handle> = self.component_targets().iter().map(|t| t.0).collect();
                let under = self.hit_2d(view, p, zoom);
                let ours =
                    under.is_none_or(|o| matches!(o, ObjectRef::Brush(h) if targets.contains(&h)));
                if !targets.is_empty() && ours {
                    self.manip.held = Some(Held::Points {
                        view,
                        start: p,
                        current: p,
                    });
                    return Some(Outcome::Done);
                }
            }
        }
        if mods.ctrl {
            if let Some(ObjectRef::Brush(h)) = self.hit_2d(view, p, zoom) {
                if self
                    .world
                    .brushes
                    .record(h)
                    .is_some_and(|r| r.get("is_trigger").is_some_and(Value::truthy))
                {
                    self.manip.held = Some(Held::Wire {
                        source: h,
                        view,
                        zoom,
                        at: p,
                        target: None,
                    });
                    return Some(Outcome::Done);
                }
            }
        }
        if self.press_volume(view, p, zoom) {
            return Some(Outcome::Done);
        }
        if self.selection.len() >= 2 {
            if let Some((lo, hi)) = self.group_box_2d(view) {
                if let Some(sides) = Self::handle_under(p, lo, hi, view, zoom) {
                    let centre = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0];
                    if self.manip.group_rotate {
                        let mut pivot = [0.0; 3];
                        (pivot[a1], pivot[a2]) = (centre[0], centre[1]);
                        self.begin_rotate_about(view, p, pivot);
                        self.manip.held = Some(Held::Spin);
                    } else {
                        let objects = self
                            .selection
                            .iter()
                            .filter(|o| !self.is_locked(**o))
                            .filter_map(|&o| Some((o, self.record_of(o)?)))
                            .collect();
                        self.begin("Resize");
                        self.manip.held = Some(Held::Group {
                            objects,
                            lo,
                            hi,
                            view,
                            sides,
                        });
                    }
                    return Some(Outcome::Done);
                }
            }
        } else if let Some((h, lo, hi)) = self.brush_box_2d(view) {
            if let Some(sides) = Self::handle_under(p, lo, hi, view, zoom) {
                let before = self.world.brushes.record(h).cloned().unwrap_or_default();
                self.begin("Resize");
                self.manip.held = Some(Held::Brush {
                    brush: h,
                    before,
                    view,
                    sides,
                });
                return Some(Outcome::Done);
            }
        }
        if tool == Tool::Select && !(mods.ctrl || mods.shift || mods.alt) {
            let (mut o, mut d) = (DVec3::ZERO, DVec3::ZERO);
            (o[a1], o[a2]) = (p[0], p[1]);
            d[view.depth_axis()] = 1.0;
            if let Some(drag) = self.side_drag(o, d, SIDE_GRAB_PX / zoom.max(1e-6)) {
                self.begin(drag.label);
                self.manip.held = Some(Held::Component {
                    drag,
                    view,
                    start: p,
                    anchor: None,
                });
                return Some(Outcome::Done);
            }
        }
        None
    }

    /// Select what a press on `r` selects and take it in hand; false when
    /// Shift let go of it instead.
    pub(crate) fn begin_components(
        &mut self,
        r: &ComponentRef,
        mods: Mods,
        hold: impl FnOnce(ComponentDrag) -> Held,
    ) -> bool {
        let refs = self.press_component(r, mods.shift);
        let shear = mods.ctrl && r.kind == ComponentMode::Face;
        let Some(drag) = self.component_drag(&refs, shear) else {
            return false;
        };
        self.begin(drag.label);
        self.manip.held = Some(hold(drag));
        true
    }

    /// A new corner on the edge `e` at `at`, in hand.
    pub(crate) fn begin_insert(
        &mut self,
        e: &ComponentRef,
        at: DVec3,
        hold: impl FnOnce(ComponentDrag) -> Held,
    ) -> bool {
        let Some(drag) = self.insert_drag(e.brush, at) else {
            return false;
        };
        self.manip.components = vec![ComponentRef {
            brush: e.brush,
            kind: ComponentMode::Vertex,
            indices: Vec::new(),
            plane: None,
            position: at,
        }];
        self.begin(drag.label);
        self.manip.held = Some(hold(drag));
        true
    }

    /// An edge's two ends.
    pub(crate) fn edge_ends(&self, e: &ComponentRef) -> Option<(DVec3, DVec3)> {
        let c = component::shape_of(self.world.brushes.record(e.brush)?)?;
        let v = c.verts();
        Some((
            *v.get(*e.indices.first()? as usize)?,
            *v.get(*e.indices.get(1)? as usize)?,
        ))
    }

    /// `get_object_at` without cycling.
    pub fn hit_2d(&mut self, view: ViewKind, p: [f64; 2], zoom: f64) -> Option<ObjectRef> {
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
        c.first().copied()
    }

    pub(crate) fn record_of(&self, o: ObjectRef) -> Option<Map> {
        match o {
            ObjectRef::Brush(h) => self.world.brushes.record(h).cloned(),
            ObjectRef::Thing(h) => Some(self.world.thing_record(self.world.things.row(h)?)),
        }
    }

    /// The pointer moved to `p`. Whether something was in hand for it.
    pub(crate) fn move_held(&mut self, p: [f64; 2]) -> bool {
        let Some(mut held) = self.manip.held.take() else {
            return false;
        };
        match &mut held {
            Held::Component {
                drag,
                view,
                start,
                anchor,
            } => {
                let (a1, a2) = view.axes();
                let mut delta = DVec3::ZERO;
                (delta[a1], delta[a2]) = (p[0] - start[0], p[1] - start[1]);
                let delta = component::snap_drag(*anchor, delta, self.snap_step(), &[a1, a2]);
                self.update_components(drag, delta);
            }
            Held::Brush {
                brush,
                before,
                view,
                sides,
            } => {
                let to = self.grid.snap2(p);
                let (a, b) = view.axes();
                let min = self.grid.size as f64;
                let (Some(pos), Some(size)) = (num3(before.get("pos")), num3(before.get("size")))
                else {
                    return true;
                };
                let mut lo: [f64; 3] = std::array::from_fn(|k| pos[k] - size[k] / 2.0);
                let mut hi: [f64; 3] = std::array::from_fn(|k| pos[k] + size[k] / 2.0);
                for (k, side, to) in [(a, sides.0, to[0]), (b, sides.1, to[1])] {
                    if side != 0 {
                        slide(&mut lo[k], &mut hi[k], side, to, min);
                    } else if hi[k] - lo[k] < min {
                        hi[k] = lo[k] + min;
                    }
                }
                let mut rec = before.clone();
                fit(&mut rec, lo, hi, [a, b]);
                self.reshape_brush(*brush, |r| *r = rec);
            }
            Held::Group {
                objects,
                lo,
                hi,
                view,
                sides,
            } => {
                let to = self.grid.snap2(p);
                let min = self.grid.size as f64;
                let (mut l, mut h) = (*lo, *hi);
                for (k, side) in [(0, sides.0), (1, sides.1)] {
                    match side {
                        -1 => l[k] = to[k].min(h[k] - min),
                        1 => h[k] = to[k].max(l[k] + min),
                        _ => {}
                    }
                }
                let s: [f64; 2] = std::array::from_fn(|k| {
                    let was = hi[k] - lo[k];
                    if was > 1e-6 {
                        (h[k] - l[k]) / was
                    } else {
                        1.0
                    }
                });
                let (a, b) = view.axes();
                let grid = self.grid.value();
                for (o, before) in objects.iter() {
                    let Some(pos) = num3(before.get("pos")) else {
                        continue;
                    };
                    let mut rec = before.clone();
                    let at = |k: usize, i: usize| l[k] + (pos[i] - lo[k]) * s[k];
                    match *o {
                        ObjectRef::Brush(b_) => {
                            let Some(size) = num3(before.get("size")) else {
                                continue;
                            };
                            let mut x: [f64; 3] = std::array::from_fn(|k| pos[k] - size[k] / 2.0);
                            let mut y: [f64; 3] = std::array::from_fn(|k| pos[k] + size[k] / 2.0);
                            for (k, i) in [(0, a), (1, b)] {
                                let half = min.max(size[i] * s[k]) / 2.0;
                                (x[i], y[i]) = (at(k, i) - half, at(k, i) + half);
                            }
                            if brush_has_geometry(&rec) {
                                fit_brush_to_bounds(
                                    &mut rec,
                                    DVec3::from_array(x),
                                    DVec3::from_array(y),
                                );
                            } else {
                                for (k, i) in [(0, a), (1, b)] {
                                    set_axis(&mut rec, "pos", i, Value::Float(at(k, i)));
                                    let v = size[i] * s[k];
                                    set_axis(
                                        &mut rec,
                                        "size",
                                        i,
                                        if v > min {
                                            Value::Float(v)
                                        } else {
                                            grid.clone()
                                        },
                                    );
                                }
                            }
                            self.reshape_brush(b_, |r| *r = rec);
                        }
                        ObjectRef::Thing(t) => {
                            set_axis(&mut rec, "pos", a, Value::Float(at(0, a)));
                            set_axis(&mut rec, "pos", b, Value::Float(at(1, b)));
                            self.edit_thing(t, |r| *r = rec);
                        }
                    }
                }
            }
            Held::Spin => {
                self.update_rotate(p);
            }
            Held::Volume {
                thing,
                before,
                view,
                sides,
            } => {
                let rec = drag_volume(before, *sides, p, *view, self.snap_step());
                self.edit_thing(*thing, |r| *r = rec);
            }
            Held::Wire {
                source,
                view,
                zoom,
                at,
                target,
            } => {
                (*target, *at) = match self.snap_target(*source, *view, p, *zoom) {
                    Some((o, q)) => (Some(o), q),
                    None => (None, p),
                };
            }
            Held::Points { current, .. } => *current = p,
            Held::Carry { .. } | Held::Component3d { .. } | Held::Gizmo(_) => {}
        }
        self.manip.held = Some(held);
        true
    }

    /// `_track_clone_placement(world_pos)`: the copies ride the cursor; the
    /// first move only says where from.
    pub(crate) fn carry_to(&mut self, view: ViewKind, p: [f64; 2]) {
        let to = self.grid.snap2(p);
        let Some(Held::Carry { objects, anchor }) = &mut self.manip.held else {
            return;
        };
        let was = anchor.replace((view, to));
        let Some((_, from)) = was.filter(|(v, _)| *v == view) else {
            return;
        };
        let d = [to[0] - from[0], to[1] - from[1]];
        if d == [0.0, 0.0] {
            return;
        }
        let (a1, a2) = view.axes();
        let mut delta = [Value::Float(0.0), Value::Float(0.0), Value::Float(0.0)];
        (delta[a1], delta[a2]) = (Value::Float(d[0]), Value::Float(d[1]));
        for o in objects.clone() {
            self.translate_world(o, &delta);
        }
    }

    /// The button came up, or something else needs the hand free: the hold
    /// ends as one undo step (none if nothing changed).
    pub fn finish_held(&mut self) -> Outcome {
        self.release_held(Mods::default(), 1.0)
    }

    pub(crate) fn release_held(&mut self, mods: Mods, zoom: f64) -> Outcome {
        let Some(held) = self.manip.held.take() else {
            return Outcome::Done;
        };
        match held {
            Held::Component { drag, .. } | Held::Component3d { drag, .. } => {
                if drag.delta != DVec3::ZERO {
                    self.finish_components(&drag);
                } else if drag.label == "add vertex" {
                    self.manip.components.clear();
                }
                if self.manip.mode == ComponentMode::Object {
                    self.manip.components.clear(); // a side, or Face Mode's face
                }
                let changed = self.commit_net();
                if changed && drag.rejected {
                    let mut l = drag.label.to_string();
                    l[..1].make_ascii_uppercase();
                    return Outcome::Toast(Ok(format!("{l} — stopped at the last valid shape")));
                }
                Outcome::Changed(changed.then(|| drag.label.to_string()))
            }
            Held::Brush { .. } | Held::Group { .. } => {
                Outcome::Changed(self.commit_net().then(|| "Resize".into()))
            }
            Held::Volume { .. } => {
                Outcome::Changed(self.commit_net().then(|| "Light volume".into()))
            }
            Held::Spin => {
                let turned = self.commit_rotate().filter(|a| a.abs() >= 1e-6);
                self.rotate = None;
                Outcome::Changed(turned.map(|a| format!("Rotated {a:.0}°")))
            }
            Held::Wire {
                source,
                target,
                view,
                at,
                zoom,
            } => {
                let target = target.or_else(|| self.hit_2d(view, at, zoom));
                match target.filter(|t| *t != ObjectRef::Brush(source)) {
                    Some(t) => self.connect_trigger(source, t),
                    None => Outcome::Done,
                }
            }
            Held::Points {
                view,
                start,
                current,
            } => self.select_points(view, start, current, mods.shift, zoom),
            Held::Carry { objects, .. } => {
                self.commit();
                Outcome::Toast(Ok(format!("Placed {} copy(s)", objects.len())))
            }
            Held::Gizmo(g) => {
                self.end_gizmo(&g);
                Outcome::Changed(self.commit_net().then(|| g.readout.clone()))
            }
        }
    }

    /// Let go with everything back as it was at the press (Esc, a right
    /// click, undo during a drag). Whether there was anything in hand.
    pub fn cancel_held(&mut self) -> bool {
        let Some(held) = self.manip.held.take() else {
            return false;
        };
        match held {
            Held::Spin => self.cancel_rotate(),
            Held::Wire { .. } | Held::Points { .. } => {}
            Held::Component { .. } | Held::Component3d { .. } => {
                self.abort();
                self.prune_components();
            }
            Held::Gizmo(_) => {
                self.abort();
                self.prune_components();
            }
            _ => self.abort(),
        }
        true
    }

    /// `_finish_component_marquee(rect, additive)`.
    fn select_points(
        &mut self,
        view: ViewKind,
        a: [f64; 2],
        b: [f64; 2],
        additive: bool,
        zoom: f64,
    ) -> Outcome {
        let min = crate::gesture::MARQUEE_CLICK_PX / zoom.max(1e-6);
        if (a[0] - b[0]).abs() < min && (a[1] - b[1]).abs() < min {
            if !additive {
                self.manip.components.clear();
            }
            return Outcome::Done;
        }
        let (i1, i2) = view.axes();
        let within = |v: f64, k: usize| a[k].min(b[k]) <= v && v <= a[k].max(b[k]);
        let mut refs = if additive {
            std::mem::take(&mut self.manip.components)
        } else {
            Vec::new()
        };
        for (h, rec) in self.component_targets() {
            for c in component::components(h, rec, ComponentMode::Vertex) {
                if within(c.position[i1], 0) && within(c.position[i2], 1) && !refs.contains(&c) {
                    refs.push(c);
                }
            }
        }
        let n = refs.len();
        self.manip.components = refs;
        if n == 0 {
            return Outcome::Done;
        }
        Outcome::Toast(Ok(format!(
            "{n} point{} selected: drag one to move them all",
            plural(n)
        )))
    }

    /// `_begin_light_volume_drag`: the light source first, then the handles.
    fn press_volume(&mut self, view: ViewKind, p: [f64; 2], zoom: f64) -> bool {
        let Some(h) = self.volume_handles() else {
            return false;
        };
        let r = self.world.things.row(h).unwrap();
        let (i1, i2) = view.axes();
        let px = 1.0 / zoom.max(1e-9);
        let (pos, props) = (self.world.things.pos[r], &self.world.things.props[r]);
        let src = light_volume_source(pos.into(), props);
        let sides = if (src[i1] - p[0]).abs().max((src[i2] - p[1]).abs()) <= 9.0 * px {
            None
        } else {
            let rect = VolumeRect::new(pos.into(), props, view);
            let (lo, hi, p) = (rect.lo, rect.hi, rect.within(p));
            let mut best: Option<(f64, (i8, i8))> = None;
            for key in VOLUME_HANDLES.into_iter().filter(|k| rect.own || k.0 == 0) {
                let q = handle_point(key, lo, hi);
                let d = (p[0] - q[0]).abs().max((p[1] - q[1]).abs());
                if d <= 10.0 * px && best.is_none_or(|b| d < b.0) {
                    best = Some((d, key));
                }
            }
            match best {
                Some((_, key)) => Some(key),
                None => return false,
            }
        };
        let before = self.world.thing_record(r);
        self.begin(if sides.is_some() {
            "Resize light volume"
        } else {
            "Move light source"
        });
        self.manip.held = Some(Held::Volume {
            thing: h,
            before,
            view,
            sides,
        });
        true
    }

    /// `_find_snap_target`: the nearest object whose centre is within reach
    /// of the cursor, with that centre.
    fn snap_target(
        &self,
        source: Handle,
        view: ViewKind,
        p: [f64; 2],
        zoom: f64,
    ) -> Option<(ObjectRef, [f64; 2])> {
        let (i1, i2) = view.axes();
        let mut best = CONNECT_PX;
        let mut found = None;
        let (brushes, things) = (&self.world.brushes, &self.world.things);
        let far = |q: DVec3| det::hypot(p[0] - q[i1], p[1] - q[i2]) * zoom;
        // (Where it is first: what else is asked of the few that are near.)
        for (r, &q) in brushes.pos.iter().enumerate() {
            let d = far(q);
            if d < best {
                let h = brushes.handle(r);
                let gone =
                    brushes.hidden_itself(r) || self.view_hidden.contains(&ObjectRef::Brush(h));
                if h != source && !gone && num3(brushes.records[r].get("pos")).is_some() {
                    best = d;
                    found = Some((ObjectRef::Brush(h), [q[i1], q[i2]]));
                }
            }
        }
        for (r, &q) in things.pos.iter().enumerate() {
            let d = far(q);
            if d < best {
                let o = ObjectRef::Thing(things.handle(r));
                if !things.hidden_itself(r) && !self.view_hidden.contains(&o) {
                    best = d;
                    found = Some((o, [q[i1], q[i2]]));
                }
            }
        }
        found
    }

    /// `_ensure_object_name(obj)`: the object's name, one made for it if it
    /// has none. Inside the caller's step.
    pub(crate) fn ensure_object_name(&mut self, o: ObjectRef) -> String {
        let Some(rec) = self.record_of(o) else {
            return String::new();
        };
        let text = |v: Option<&Value>| {
            v.and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        };
        let (held, base) = match o {
            ObjectRef::Brush(_) => (text(rec.get("name")), "brush".to_string()),
            ObjectRef::Thing(h) => {
                let r = self.world.things.row(h).unwrap();
                (
                    text(self.world.things.props[r].get("name")),
                    self.world.things.kind[r].to_string(),
                )
            }
        };
        if let Some(n) = held {
            return n;
        }
        let name = (1..)
            .map(|n| format!("{base}_{n}"))
            .find(|n| !self.name_taken(n))
            .unwrap();
        let v = Value::Str(name.clone());
        match o {
            ObjectRef::Brush(h) => self.edit_brush(h, |r| {
                r.insert("name", v);
            }),
            ObjectRef::Thing(h) => self.edit_thing(h, |r| {
                if let Some(Value::Object(p)) = r.get_mut("properties") {
                    p.insert("name", v);
                }
            }),
        };
        name
    }

    /// A trigger's line let go on `target`: its `target` is that object's
    /// name.
    fn connect_trigger(&mut self, source: Handle, target: ObjectRef) -> Outcome {
        self.begin("Connect");
        let name = self.ensure_object_name(target);
        let v = Value::Str(name.clone());
        self.edit_brush(source, |r| {
            r.insert("target", v);
        });
        self.commit();
        Outcome::Toast(Ok(format!("Connected to '{name}'")))
    }
}

fn set_axis(rec: &mut Map, key: &str, i: usize, v: Value) {
    if let Some(Value::Array(a)) = rec.get_mut(key) {
        if let Some(slot) = a.get_mut(i) {
            *slot = v;
        }
    }
}

/// `resize_brush`'s write: the brush in the box `lo`-`hi`, changed on the
/// two axes `ax` (an angled brush is stretched to it).
fn fit(rec: &mut Map, lo: [f64; 3], hi: [f64; 3], ax: [usize; 2]) {
    if brush_has_geometry(rec)
        && fit_brush_to_bounds(rec, DVec3::from_array(lo), DVec3::from_array(hi))
    {
        return;
    }
    for k in ax {
        let size = hi[k] - lo[k];
        set_axis(rec, "pos", k, Value::Float(lo[k] + size / 2.0));
        set_axis(rec, "size", k, Value::Float(size));
    }
}

/// `light_volume_handles.resize` / `move_source`: the volume's record with
/// its light source (no `sides`) or the sides of its box at `p`.
fn drag_volume(
    before: &Map,
    sides: Option<(i8, i8)>,
    p: [f64; 2],
    view: ViewKind,
    grid: f64,
) -> Map {
    let (i1, i2) = view.axes();
    let mut rec = before.clone();
    let empty = Map::new();
    let props = before
        .get("properties")
        .and_then(Value::as_object)
        .unwrap_or(&empty);
    let Some(centre) = num3(before.get("pos")) else {
        return rec;
    };
    let snap = |v: f64| {
        if grid > 0.0 {
            (v / grid).round_ties_even() * grid
        } else {
            v
        }
    };
    let source = light_volume_source(centre, props);
    let (mut lo, mut hi) = light_volume_box(centre, props);
    let old_size: [f64; 3] = std::array::from_fn(|k| hi[k] - lo[k]);
    let old_offset: [f64; 3] = std::array::from_fn(|k| source[k] - centre[k]);
    let (mut pos, mut size, mut offset) = (centre, old_size, old_offset);
    match sides {
        None => (offset[i1], offset[i2]) = (snap(p[0]) - centre[i1], snap(p[1]) - centre[i2]),
        Some(s) => {
            // One that is turned: along its own sides, by steps of the grid
            // from its middle.
            let rect = VolumeRect::new(centre, props, view);
            let (p, from) = match rect.turned() {
                true => (rect.within(p), [centre[i1], centre[i2]]),
                false => (p, [0.0; 2]),
            };
            for (k, side, to, from) in [(i1, s.0, p[0], from[0]), (i2, s.1, p[1], from[1])] {
                if side != 0 {
                    let to = from + snap(to - from);
                    slide(&mut lo[k], &mut hi[k], side, to, VOLUME_MIN);
                }
            }
            pos = std::array::from_fn(|k| (lo[k] + hi[k]) / 2.0);
            [pos[i1], pos[i2]] = rect.in_view([pos[i1], pos[i2]]);
            size = std::array::from_fn(|k| hi[k] - lo[k]);
            offset = std::array::from_fn(|k| source[k] - pos[k]);
        }
    }
    let same = |a: [f64; 3], b: [f64; 3]| (0..3).all(|k| (a[k] - b[k]).abs() < 1e-6);
    if same(pos, centre) && same(size, old_size) && same(offset, old_offset) {
        return rec;
    }
    rec.insert("pos", Value::vec3(pos));
    if let Some(Value::Object(m)) = rec.get_mut("properties") {
        m.insert("volume_size", Value::vec3(size));
        m.insert("source_offset", Value::vec3(offset));
    }
    rec
}

/// A brush's shape in the world, for the views to outline.
pub fn brush_shape(rec: &Map) -> Option<std::sync::Arc<ConvexGeometry>> {
    get_shape(rec, component::solver()).filter(|c| c.is_valid())
}
