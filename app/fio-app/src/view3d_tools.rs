//! Direct manipulation in the 3D view: the transform gizmo
//! (`engine/view_gizmo.py`), the vertex, edge and face handles
//! (`engine/view_components.py`), light volumes
//! (`engine/view_light_volumes.py`), the connection lines, and the wires of
//! what the console's `pick` selected (`engine/view_io_links.py`). Drawn
//! over the view each frame it is painted; the editor holds the drag.

use egui::{pos2, vec2, Color32, Pos2, Rect, Shape, Stroke};
use fio_editor::component::ComponentMode;
use fio_editor::gesture::Mods;
use fio_editor::gizmo::{
    self, plane_axes, Camera, GizmoDrag, GizmoHandle, GizmoMode, Layout, AXES,
};
use fio_editor::link::wires_of;
use fio_editor::{marks, pick, Command};
use fio_math::DVec3;
use fio_world::{Handle, ObjectRef};

use crate::sheet2d::{cut, line, rgb, rgba, text, Pen};
use crate::view2d_tools::{wedge, COLD, HOT};
use crate::App;

const AXIS_COLOURS: [[u8; 3]; 3] = [[255, 51, 82], [139, 220, 0], [40, 144, 255]];
const WHITE: [u8; 3] = [255; 3];
const DRAG_OUTLINE: [u8; 3] = [255, 140, 0];
const RADIUS: f32 = gizmo::RADIUS_PX as f32;
/// A Face Mode press moved this far is a drag of the face's plane; one let
/// go within this after all is still a click.
const FACE_DRAG_PX: f32 = 4.0;
const FACE_CLICK_PX: f32 = 12.0;
/// How near the cursor the end of a cable has to be to be taken hold of.
const CABLE_END_PX: f64 = 11.0;
/// Nearer to the eye than the end by no more than this, something is not in
/// front of it: what the cable is fastened to, or its node's own picture.
const CABLE_END_IN: f64 = 24.0;

/// The arrow of the way a selected LogicCamera looks, in world units, in the
/// colour of the 2D views' arrows.
const CAMERA_ARROW: f64 = 64.0;
const LOOKS: [u8; 3] = [255, 128, 0];

/// The left button is down in the 3D view, on something.
#[derive(Clone, Debug)]
pub(crate) enum Press3 {
    /// The gizmo or a component has it.
    Held,
    /// Face Mode's face: a click textures it, a drag moves its plane.
    Face {
        brush: Handle,
        face: String,
        from: Pos2,
        shear: bool,
        dragging: bool,
    },
}

/// The wires of what `pick` selected.
pub(crate) struct PickWires {
    of: ObjectRef,
    since: std::time::Instant,
    wires: Vec<(DVec3, DVec3, bool, String)>,
}

fn hot(c: [u8; 3]) -> [u8; 3] {
    c.map(|v| (f32::from(v) + (255.0 - f32::from(v)) * 0.55) as u8)
}

fn dv(a: [f32; 3]) -> DVec3 {
    DVec3::new(f64::from(a[0]), f64::from(a[1]), f64::from(a[2]))
}

/// The view as the gizmo needs it.
pub(crate) fn camera(cam: &crate::gfx::Camera, rect: Rect) -> Camera {
    let (f, r, u) = cam.basis();
    Camera {
        pos: dv(cam.pos),
        right: dv(r),
        up: dv(u),
        forward: dv(f),
        tan: (f64::from(cam.fov_y).to_radians() / 2.0).tan(),
        size: [f64::from(rect.width()), f64::from(rect.height())],
    }
}

/// Shapes over the 3D view.
struct Glass {
    cam: Camera,
    rect: Rect,
    out: Vec<Shape>,
}

impl Glass {
    fn px(&self, p: [f64; 2]) -> Pos2 {
        self.rect.min + vec2(p[0].clamp(-1e7, 1e7) as f32, p[1].clamp(-1e7, 1e7) as f32)
    }

    fn at(&self, p: DVec3) -> Option<Pos2> {
        self.cam.project(p).map(|p| self.px(p))
    }

    fn seg(&mut self, a: Pos2, b: Pos2, pen: Pen, c: Color32) {
        line(&mut self.out, self.rect, a, b, pen, c);
    }

    /// A world line, cut at the eye's plane.
    fn wire(&mut self, a: DVec3, b: DVec3, pen: Pen, c: Color32) {
        if let Some([a, b]) = self.ends(a, b) {
            self.seg(a, b, pen, c);
        }
    }

    fn ends(&self, a: DVec3, b: DVec3) -> Option<[Pos2; 2]> {
        const NEAR: f64 = 1e-2;
        let depth = |p: DVec3| (p - self.cam.pos).dot(self.cam.forward);
        let (da, db) = (depth(a), depth(b));
        let to = |p: DVec3, dp: f64, q: DVec3, dq: f64| {
            if dp < NEAR {
                p + (q - p) * ((NEAR - dp) / (dq - dp))
            } else {
                p
            }
        };
        if da < NEAR && db < NEAR {
            return None;
        }
        Some([self.at(to(a, da, b, db))?, self.at(to(b, db, a, da))?])
    }

    fn cuboid(
        &mut self,
        corner: impl Fn([f64; 3]) -> DVec3,
        lo: [f64; 3],
        hi: [f64; 3],
        pen: Pen,
        c: Color32,
    ) {
        let at = |i: usize| {
            corner(std::array::from_fn(|k| {
                if i >> k & 1 == 0 {
                    lo[k]
                } else {
                    hi[k]
                }
            }))
        };
        for i in 0..8usize {
            for k in 0..3 {
                if i >> k & 1 == 0 {
                    self.wire(at(i), at(i | 1 << k), pen, c);
                }
            }
        }
    }

    fn ring(&mut self, at: Pos2, r: f32, pen: f32, c: Color32) {
        self.out
            .push(Shape::circle_stroke(at, r, Stroke::new(pen, c)));
    }
}

impl App {
    /// Whether the gizmo may show: not in Face Mode, sculpting, or with
    /// the Decal tool.
    pub(crate) fn gizmo_free(&self) -> bool {
        !self.playing()
            && !self.ui.assets.face_mode
            && !self.ui.terrain.brush.on
            && !self.ui.decal.active
            && !self.ui.nav.open
            && self.ui.through.is_none()
    }

    /// Everything but Play's own over the 3D view, and the left button's
    /// gizmo, component, face and selecting presses. `free`: no other tool
    /// has the button.
    pub(crate) fn view3d_tools(
        &mut self,
        ui: &egui::Ui,
        rect: Rect,
        resp: &egui::Response,
        free: bool,
    ) {
        let ctx = ui.ctx();
        let cam = camera(&self.cam, rect);
        let (at, pressed, down, right, m) = ui.input(|i| {
            (
                i.pointer.latest_pos(),
                i.pointer.primary_pressed(),
                i.pointer.primary_down(),
                i.pointer.secondary_pressed(),
                i.modifiers,
            )
        });
        let over = resp.contains_pointer() && !self.looking();
        let local = at.map(|p| [f64::from(p.x - rect.min.x), f64::from(p.y - rect.min.y)]);
        self.aim_3d(&cam, local.zip(at), down);
        let taking = self.ui.press3.is_some() || self.ui.aim.is_some();
        let gizmo_free = self.gizmo_free();

        let mine = crate::terrain_parts::Pointer {
            over: over && free && !taking,
            pressed,
            down,
            right,
            shift: m.shift,
        };
        let mine = self.parts_3d(&cam, rect, local, &mine);
        if let (Some(p), Some(q), false) = (at, local, mine) {
            if right && matches!(self.ui.press3, Some(Press3::Held)) {
                // Blender: a right click lets go of the drag.
                self.edit(Command::CancelHeld);
                self.ui.press3 = None;
            }
            match self.ui.press3.clone() {
                Some(Press3::Held) => {
                    if down {
                        self.edit(Command::Drag3d {
                            camera: cam,
                            at: q,
                            ctrl: m.command || m.ctrl,
                        });
                    } else {
                        self.edit(Command::Release3d);
                    }
                }
                Some(Press3::Face {
                    brush,
                    face,
                    from,
                    shear,
                    dragging,
                }) => {
                    let gone = p - from;
                    let far = gone.x.abs() + gone.y.abs();
                    let start = [
                        f64::from(from.x - rect.min.x),
                        f64::from(from.y - rect.min.y),
                    ];
                    if down {
                        if dragging {
                            self.edit(Command::Drag3d {
                                camera: cam,
                                at: q,
                                ctrl: false,
                            });
                        } else if far > FACE_DRAG_PX {
                            self.edit(Command::PressFace {
                                brush,
                                face: face.clone(),
                                camera: cam,
                                at: start,
                                shear,
                            });
                            self.edit(Command::Drag3d {
                                camera: cam,
                                at: q,
                                ctrl: false,
                            });
                            self.ui.press3 = Some(Press3::Face {
                                brush,
                                face,
                                from,
                                shear,
                                dragging: true,
                            });
                        }
                    } else {
                        let moved = dragging
                            && !matches!(
                                self.edit_now(Command::Release3d),
                                fio_editor::Outcome::Changed(None) | fio_editor::Outcome::Done
                            );
                        if self.ui.assets.face_mode && !moved && far <= FACE_CLICK_PX {
                            self.apply_texture_to_face(brush, &face, None);
                            self.show_surface_inspector(brush, &face);
                        }
                    }
                }
                None => {}
            }
            if !down {
                self.ui.press3 = None;
            }
            if pressed && over && free && !taking {
                self.press_3d(cam, q, p, m);
            }
        }

        let hover = local.filter(|_| over && self.ui.press3.is_none() && !down);
        if !self.owner.away()
            && self.ed.held().is_none()
            && self.ed.manip.mode != ComponentMode::Object
            && over
        {
            self.ed.manip.hover = hover.and_then(|q| self.ed.component_under_3d(&cam, q));
        }
        let mut g = Glass {
            cam,
            rect,
            out: Vec::new(),
        };
        self.components_3d(&mut g);
        if gizmo_free {
            let on = hover.and_then(|q| self.cable_end_3d(&cam, q, m.command || m.ctrl));
            if let Some(q) = on.and_then(|(_, p)| g.at(p)) {
                ctx.set_cursor_icon(egui::CursorIcon::Grab);
                g.ring(q, 7.0, 4.0, rgba([0; 3], 160));
                g.ring(q, 7.0, 2.0, rgb(DRAG_OUTLINE));
            }
            self.gizmo_3d(ctx, &mut g, hover);
        }
        self.camera_ways(ctx, &mut g);
        ui.painter_at(rect).extend(g.out);
    }

    /// Which way a selected LogicCamera looks, and the arrow dragged out of
    /// one.
    fn camera_ways(&self, ctx: &egui::Context, g: &mut Glass) {
        if let Some([a, b]) = self.aim_arrow() {
            if let Some(ends) = g.ends(a, b) {
                self.draw_aim(ctx, &mut g.out, g.rect, ends, None);
            }
            return;
        }
        let Some(ObjectRef::Thing(h)) = self.ed.primary().filter(|_| self.gizmo_free()) else {
            return;
        };
        let t = &self.ed.world.things;
        let is = |r: &usize| t.kinds[*r] == fio_world::kind::Kind::LogicCamera;
        let Some(r) = t.row(h).filter(is) else {
            return;
        };
        let (at, eye) = (t.pos[r], fio_sim::views::eye([0.0; 3], &t.props[r]));
        if let Some([a, b]) = g.ends(at, at + DVec3::from(eye.dir()) * CAMERA_ARROW) {
            g.seg(a, b, Pen::Solid(2.0), rgb(LOOKS));
            crate::sheet2d::head(&mut g.out, b, b - a, 10.0, rgb(LOOKS));
        }
    }

    /// The end of a cable under the cursor that a press would take hold of:
    /// its node, and where that is. Not one behind something, or whose node
    /// the view leaves out, or with something else that takes the press.
    fn cable_end_3d(&mut self, cam: &Camera, at: [f64; 2], ctrl: bool) -> Option<(Handle, DVec3)> {
        if self.owner.away()
            || self.ed.manip.mode != ComponentMode::Object
            || self.ed.takes_press_3d(cam, at, ctrl)
        {
            return None;
        }
        let off = |p: DVec3| {
            let q = cam.project(p)?;
            Some((q[0] - at[0]).hypot(q[1] - at[1])).filter(|d| *d <= CABLE_END_PX)
        };
        let mut best: Option<(f64, DVec3, Box<str>)> = None;
        for (_, hung, _) in self.scene.cables_drawn() {
            for (p, id) in [(hung.from, &hung.ids[0]), (hung.to, &hung.ids[1])] {
                if let Some(d) = off(p) {
                    if best.as_ref().is_none_or(|b| d < b.0) {
                        best = Some((d, p, id.clone()));
                    }
                }
            }
        }
        let (_, p, id) = best?;
        let Some(ObjectRef::Thing(node)) = self.ed.world.lookup_id(&id) else {
            return None;
        };
        let o = ObjectRef::Thing(node);
        if self.ed.view_hidden.contains(&o) || self.ed.is_locked(o) {
            return None;
        }
        let far = (p - cam.pos).length() - CABLE_END_IN;
        let clear = self
            .ed
            .nearest_3d(cam, at)
            .is_none_or(|(n, d)| n == o || d > far);
        clear.then_some((node, p))
    }

    /// The left button went down (`mousePressEvent`'s order).
    fn press_3d(&mut self, cam: Camera, q: [f64; 2], p: Pos2, m: egui::Modifiers) {
        let ctrl = m.command || m.ctrl;
        if matches!(
            self.ed.held(),
            Some(fio_editor::handles::Held::Carry { .. })
        ) {
            // Copies carried in a 2D view are put down from here too.
            self.edit(Command::Release3d);
            return;
        }
        if self.ui.assets.face_mode {
            if let Some((brush, face)) = self.ui.assets.hover_face.clone() {
                self.ui.press3 = Some(Press3::Face {
                    brush,
                    face,
                    from: p,
                    shear: ctrl,
                    dragging: false,
                });
            }
            return;
        }
        let mods = Mods {
            shift: m.shift,
            alt: m.alt,
            ctrl,
        };
        if self.press_aim_3d(&cam, q, p, mods) {
            return;
        }
        if self.gizmo_free() && self.ed.takes_press_3d(&cam, q, ctrl) {
            self.edit(Command::Press3d {
                camera: cam,
                at: q,
                mods,
            });
            self.ui.press3 = Some(Press3::Held);
            return;
        }
        if self.gizmo_free() && !m.shift && !m.alt {
            if let Some((node, _)) = self.cable_end_3d(&cam, q, ctrl) {
                self.edit(Command::PressCable {
                    node,
                    camera: cam,
                    at: q,
                });
                self.ui.press3 = Some(Press3::Held);
                return;
            }
        }
        // Shift+click selects, a plain click when Settings say so; Alt goes
        // on to what is behind.
        if ctrl || !(m.shift || self.ui.settings.prefs.click_select_3d && !m.alt) {
            return;
        }
        if !m.alt {
            let (o, d) = cam.ray(q);
            if let Some((i, far)) = self.terrain_under(o.to_array(), d.to_array()) {
                if self.ed.nearest_3d(&cam, q).is_none_or(|(_, d)| far < d) {
                    self.select_terrain(i);
                    return;
                }
            }
        }
        self.edit(Command::Pick3d {
            camera: cam,
            at: q,
            cycle: m.alt,
        });
    }

    /// `draw_component_overlay`: over the geometry they belong to.
    fn components_3d(&mut self, g: &mut Glass) {
        if self.ed.manip.mode == ComponentMode::Object {
            return;
        }
        let h = self.component_handles();
        for on in [false, true] {
            let (c, pen) = if on { (HOT, 2.0) } else { (COLD, 1.0) };
            for (l, _) in h.lines.iter().filter(|l| l.1 == on) {
                g.wire(l[0], l[1], Pen::Solid(pen), rgb(c));
            }
        }
        for on in [false, true] {
            let (c, size) = if on { (HOT, 8.0) } else { (COLD, 6.0) };
            for (p, _) in h.points.iter().filter(|p| p.1 == on) {
                if let Some(q) = g.at(*p).filter(|q| g.rect.expand(size).contains(*q)) {
                    g.out.push(Shape::rect_filled(
                        Rect::from_center_size(q, vec2(size, size)),
                        0.0,
                        rgb(c),
                    ));
                }
            }
        }
    }

    fn gizmo_3d(&self, ctx: &egui::Context, g: &mut Glass, hover: Option<[f64; 2]>) {
        let Some(centre) = self.ed.gizmo_centre() else {
            return;
        };
        let drag = self.ed.gizmo_drag();
        if let Some(d) = drag {
            self.drag_outline(g, d);
            constraint(g, d);
        }
        if let Some(lay) = gizmo::layout(self.ed.gizmo_mode(), centre, &g.cam) {
            let over = drag
                .map(|d| d.handle)
                .or_else(|| gizmo::hit_test(&lay, hover?));
            paint(g, &lay, over, drag);
        }
        let Some(d) = drag.filter(|d| !d.readout.is_empty()) else {
            return;
        };
        let hint = format!(
            "   Ctrl: snap {}   Esc: cancel",
            if self.ed.grid.snap { "off" } else { "on" }
        );
        let at = g.rect.min + vec2(18.0, 71.0);
        let mut words = Vec::new();
        let a = text(ctx, &mut words, at, &d.readout, 10.0, true, Color32::WHITE);
        let b = text(
            ctx,
            &mut words,
            pos2(a.max.x, at.y),
            &hint,
            10.0,
            true,
            Color32::from_gray(160),
        );
        g.out.push(Shape::rect_filled(
            a.union(b).expand2(vec2(10.0, 5.0)),
            0.0,
            rgba([20; 3], 210),
        ));
        g.out.append(&mut words);
    }

    /// Where what is dragged is going: its edges in dark orange.
    fn drag_outline(&self, g: &mut Glass, d: &GizmoDrag) {
        let (pen, c) = (Pen::Solid(2.0), rgb(DRAG_OUTLINE));
        let w = &self.ed.world;
        for (o, _) in &d.group {
            let r = match o {
                ObjectRef::Brush(h) => {
                    let Some(rec) = w.brushes.record(*h) else {
                        continue;
                    };
                    match fio_editor::handles::brush_shape(rec) {
                        Some(shape) => {
                            let v = shape.verts();
                            for &(a, b) in shape.edges() {
                                g.wire(v[a as usize], v[b as usize], pen, c);
                            }
                        }
                        None => {
                            let (lo, hi) = pick::brush_bounds(rec);
                            g.cuboid(DVec3::from_array, lo, hi, pen, c);
                        }
                    }
                    continue;
                }
                ObjectRef::Thing(h) => w.things.row(*h),
            };
            let Some(r) = r else { continue };
            let (pos, props, kind) = (w.things.pos[r], &w.things.props[r], &*w.things.kind[r]);
            if kind == "lightvolume" {
                let (lo, hi) = pick::light_volume_box([0.0; 3], props);
                let corner = |p| pos + DVec3::from_array(pick::light_volume_place(p, props));
                g.cuboid(corner, lo, hi, pen, c);
                continue;
            }
            let model = marks::drawn_model(kind, props).and_then(|(path, scale, rot)| {
                let (lo, hi) = self.ed.shapes.models.get(path)?.as_ref()?.bounds()?;
                Some((lo, hi, scale, gizmo::model_matrix(rot)))
            });
            match model {
                Some((lo, hi, s, m)) => {
                    let corner = |p: [f64; 3]| {
                        pos + DVec3::from_array(
                            m.map(|row| (0..3).map(|k| row[k] * s[k] * p[k]).sum()),
                        )
                    };
                    g.cuboid(corner, lo, hi, pen, c);
                }
                None => g.cuboid(|p| pos + DVec3::from_array(p), [-8.0; 3], [8.0; 3], pen, c),
            }
        }
    }

    /// `IOLinkOverlay.paint`: the picked entity's wires over Play. The world
    /// stands still while `pick` waits, so they are worked out once.
    pub(crate) fn pick_wires(&mut self, ui: &egui::Ui, rect: Rect) {
        let Some(of) = self.console_pick.as_ref().and_then(|p| p.selected) else {
            self.ui.pick_wires = None;
            return;
        };
        if self.ui.pick_wires.as_ref().is_none_or(|w| w.of != of) {
            self.sim_home();
            let runtime = self.session.as_ref().map(|s| s.brush_runtime());
            let w = &self.ed.world;
            let at = |o: ObjectRef| match o {
                ObjectRef::Brush(h) => {
                    let rt = runtime
                        .as_ref()
                        .and_then(|r| fio_physics::MoverRuntime::runtime(r, h));
                    let (lo, hi) = pick::brush_bounds_at(w.brushes.record(h)?, rt.as_ref());
                    Some((DVec3::from_array(lo) + DVec3::from_array(hi)) * 0.5)
                }
                ObjectRef::Thing(h) => w.things.row(h).map(|r| w.things.pos[r]),
            };
            let wires = wires_of(w, of)
                .into_iter()
                .filter_map(|(o, out, label)| {
                    let (me, it) = (at(of)?, at(o)?);
                    Some(if out {
                        (me, it, out, label)
                    } else {
                        (it, me, out, label)
                    })
                })
                .collect();
            self.ui.pick_wires = Some(PickWires {
                of,
                since: std::time::Instant::now(),
                wires,
            });
        }
        let (Some(w), Some(cam)) = (&self.ui.pick_wires, self.play_cam) else {
            return;
        };
        if w.wires.is_empty() {
            return;
        }
        let mut g = Glass {
            cam: camera(&cam, rect),
            rect,
            out: Vec::new(),
        };
        // Dashes two widths long and apart, running at 60 px a second.
        let phase = (w.since.elapsed().as_secs_f32() * 60.0) % 16.0;
        let shadow = Color32::from_black_alpha(170);
        let mut labels: Vec<([Pos2; 2], [u8; 3], Vec<&str>)> = Vec::new();
        for (a, b, out, label) in &w.wires {
            let Some([a, b]) = g.ends(*a, *b) else {
                continue;
            };
            let c = if *out { [255, 170, 40] } else { [70, 210, 255] };
            let len = (b - a).length();
            g.seg(a, b, Pen::Solid(7.0), shadow);
            if let Some(ends) = cut(a, b, rect.expand(8.0)) {
                let u = (b - a) / len.max(1e-6);
                let from = (ends[0] - a).length();
                let to = (ends[1] - a).length();
                let mut t = ((from - phase) / 16.0).floor() * 16.0 + phase;
                while t < to {
                    let (p, q) = (t.max(from), (t + 8.0).min(to));
                    if q > p {
                        g.out.push(Shape::line_segment(
                            [a + u * p, a + u * q],
                            Stroke::new(4.0, rgb(c)),
                        ));
                    }
                    t += 16.0;
                }
                if len >= 24.0 {
                    let tip = b - u * 10.0;
                    let side = vec2(-u.y, u.x) * 6.6;
                    g.out.push(Shape::convex_polygon(
                        vec![tip, tip - u * 11.0 + side, tip - u * 11.0 - side],
                        rgb(c),
                        Stroke::new(1.5, shadow),
                    ));
                    g.out.push(Shape::circle_filled(a, 4.0, rgb(c)));
                }
            }
            // One label for a line of the screen, whatever shares it.
            match labels
                .iter_mut()
                .find(|l| l.0[0].distance(a) < 1.0 && l.0[1].distance(b) < 1.0)
            {
                Some(l) => l.2.push(label),
                None => labels.push(([a, b], c, vec![label])),
            }
        }
        for ([a, b], c, texts) in labels {
            let mid = a + (b - a) / 2.0;
            let light = rgb(c.map(|v| (f32::from(v) * 1.3).min(255.0) as u8));
            let sizes: Vec<egui::Vec2> = texts
                .iter()
                .map(|t| text(ui.ctx(), &mut Vec::new(), mid, t, 12.0, true, light).size())
                .collect();
            let line = sizes[0].y;
            let size = vec2(
                sizes.iter().map(|s| s.x).fold(0.0, f32::max) + 10.0,
                line * texts.len() as f32 + 5.0,
            );
            let tab = Rect::from_center_size(mid, size);
            g.out
                .push(Shape::rect_filled(tab, 0.0, rgba([10, 12, 16], 200)));
            g.out.push(Shape::rect_stroke(
                tab,
                0.0,
                Stroke::new(1.0, rgb(c)),
                egui::StrokeKind::Middle,
            ));
            for (i, t) in texts.iter().enumerate() {
                let at = pos2(
                    mid.x - sizes[i].x / 2.0,
                    tab.min.y + 2.5 + line * (i as f32 + 0.8),
                );
                text(ui.ctx(), &mut g.out, at, t, 12.0, true, light);
            }
        }
        ui.painter_at(rect).extend(g.out);
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(33));
    }
}

/// `_paint_move`, `_paint_rotate`, `_paint_scale`. `over`: the handle under
/// the cursor, or in hand; while one is dragged only it is drawn.
fn paint(g: &mut Glass, lay: &Layout, over: Option<GizmoHandle>, drag: Option<&GizmoDrag>) {
    use GizmoHandle as H;
    let shows = |h: H| drag.is_none_or(|d| d.handle == h);
    let lit = |h: H, c: [u8; 3]| if over == Some(h) { hot(c) } else { c };
    let centre = g.px(lay.centre_px);
    if lay.mode == GizmoMode::Rotate {
        if over == Some(H::Trackball) {
            g.out.push(Shape::circle_filled(
                centre,
                RADIUS,
                Color32::from_white_alpha(28),
            ));
        }
        if shows(H::RotateView) || drag.is_some_and(|d| d.handle == H::Trackball) {
            let pen = if over == Some(H::RotateView) {
                2.6
            } else {
                1.6
            };
            g.ring(
                centre,
                gizmo::VIEW_RING as f32 * RADIUS,
                pen,
                rgba(WHITE, 230),
            );
        }
        for (i, points) in lay.rings.iter().enumerate() {
            let h = H::RotateAxis(i);
            if !shows(h) {
                continue;
            }
            let stroke = Stroke::new(
                if over == Some(h) { 3.2 } else { 2.4 },
                rgb(lit(h, AXIS_COLOURS[i])),
            );
            for run in points.split(|p| !p.1 && drag.is_none()) {
                if run.len() > 1 {
                    let run = run.iter().map(|p| g.px(p.0)).collect();
                    g.out.push(Shape::line(run, stroke));
                }
            }
        }
        if let Some(d) = drag {
            dial(g, lay, d);
        }
        return;
    }
    let scale = lay.mode == GizmoMode::Scale;
    for (n, c) in lay.planes.iter().enumerate() {
        let h = if scale {
            H::ScalePlane(n)
        } else {
            H::MovePlane(n)
        };
        if let Some(c) = c.filter(|_| shows(h)) {
            let col = lit(h, AXIS_COLOURS[n]);
            let fill = rgba(col, if over == Some(h) { 200 } else { 120 });
            let quad = c.iter().map(|p| g.px(*p)).collect();
            g.out.push(Shape::convex_polygon(
                quad,
                fill,
                Stroke::new(1.0, rgba(col, 230)),
            ));
        }
    }
    // The ones that point at the viewer last.
    let mut axes: Vec<_> = (0..3).filter_map(|i| Some((i, lay.axes[i]?))).collect();
    axes.sort_by(|a, b| b.1.alpha.total_cmp(&a.1.alpha));
    for (i, a) in axes {
        let h = if scale {
            H::ScaleAxis(i)
        } else {
            H::MoveAxis(i)
        };
        if a.alpha <= 0.0 || !shows(h) {
            continue;
        }
        let c = rgba(lit(h, AXIS_COLOURS[i]), (a.alpha * 255.0) as u8);
        let pen = Stroke::new(if over == Some(h) { 3.0 } else { 2.2 }, c);
        let (start, mut tip) = (g.px(a.start), g.px(a.tip));
        if scale {
            if let Some(d) = drag {
                // The handle in hand stretches with the scale.
                tip = g
                    .at(lay.centre + AXES[i] * (lay.radius * d.factors[i]))
                    .unwrap_or(tip);
            }
            g.out.push(Shape::line_segment([start, tip], pen));
            let s = if over == Some(h) { 12.0 } else { 10.0 };
            g.out.push(Shape::rect_filled(
                Rect::from_center_size(tip, vec2(s, s)),
                0.0,
                c,
            ));
            continue;
        }
        let d = tip - start;
        if d.length() < 1e-3 {
            continue;
        }
        let u = d.normalized();
        let head = (d.length() * 0.45).min(16.0);
        let base = tip - u * head;
        let side = vec2(-u.y, u.x) * head * 0.38;
        g.out.push(Shape::line_segment([start, base], pen));
        g.out.push(Shape::convex_polygon(
            vec![tip, base + side, base - side],
            c,
            Stroke::NONE,
        ));
    }
    let h = if scale { H::ScaleUniform } else { H::MoveView };
    if shows(h) {
        let on = over == Some(h);
        if scale {
            let grown = drag.map_or(1.0, |d| d.factors.into_iter().fold(0.0, f64::max)) as f32;
            g.ring(
                centre,
                gizmo::VIEW_RING as f32 * RADIUS * grown,
                if on { 2.6 } else { 1.6 },
                rgba(WHITE, 230),
            );
        } else {
            g.ring(
                centre,
                gizmo::CENTRE_RING as f32 * RADIUS,
                if on { 2.6 } else { 1.8 },
                Color32::WHITE,
            );
        }
    }
}

/// Blender's dial: a wedge from where the drag started to now.
fn dial(g: &mut Glass, lay: &Layout, d: &GizmoDrag) {
    if d.turned.abs() < 1e-6 {
        return;
    }
    let (poly, c, fill, edge) = match d.handle {
        GizmoHandle::RotateView => {
            let centre = g.px(lay.centre_px);
            let start = (g.px(d.mouse0) - centre).angle();
            let r = gizmo::VIEW_RING as f32 * RADIUS;
            (
                wedge(centre, r, start, -d.turned.to_radians() as f32),
                WHITE,
                50,
                200,
            )
        }
        GizmoHandle::RotateAxis(i) => {
            let v = d.start_vec.normalize_or_zero() * lay.radius;
            let k = d.axis.normalize_or_zero();
            let n = ((d.turned.abs() / 3.0) as usize).max(4);
            let mut poly = vec![g.px(lay.centre_px)];
            poly.extend((0..=n).filter_map(|j| {
                let (s, c) = (d.turned * j as f64 / n as f64).to_radians().sin_cos();
                g.at(lay.centre + v * c + k.cross(v) * s + k * (k.dot(v) * (1.0 - c)))
            }));
            (poly, hot(AXIS_COLOURS[i]), 70, 220)
        }
        _ => return,
    };
    // Not convex past half a turn: a fan from the centre, then its edge.
    let mut mesh = egui::Mesh::default();
    for p in &poly {
        mesh.colored_vertex(*p, rgba(c, fill));
    }
    for i in 1..poly.len() as u32 - 1 {
        mesh.add_triangle(0, i, i + 1);
    }
    g.out.push(Shape::mesh(mesh));
    g.out
        .push(Shape::closed_line(poly, Stroke::new(1.2, rgba(c, edge))));
}

/// The dashed line, or lines, a move or scale is held to.
fn constraint(g: &mut Glass, d: &GizmoDrag) {
    use GizmoHandle as H;
    let axes = match d.handle {
        H::MoveAxis(i) | H::ScaleAxis(i) => vec![i],
        H::MovePlane(n) | H::ScalePlane(n) => plane_axes(n).to_vec(),
        _ => return,
    };
    let Some(c) = g.at(d.centre) else { return };
    let near = (d.centre - g.cam.pos).length() * 0.1;
    for k in axes {
        let Some(tip) = g.at(d.centre + AXES[k] * near) else {
            continue;
        };
        let u = tip - c;
        if u.length() > 1e-3 {
            let u = u.normalized() * (g.rect.width() + g.rect.height());
            g.seg(c - u, c + u, Pen::Dash(1.4), rgba(AXIS_COLOURS[k], 210));
        }
    }
}
