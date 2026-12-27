//! A LogicCamera aimed by hand: Shift and the left button drag an arrow out
//! of it, in a 2D view or the 3D view, and every view shows it while it is
//! held. Let go, and the camera looks along it, in one undo step.
//!
//! And seen through: the 3D view is the camera's for a few seconds
//! ([`Through`]).

use egui::{Color32, Pos2, Rect, Shape};
use fio_editor::gesture::Mods;
use fio_editor::gizmo::{self, Camera};
use fio_editor::{Command, ComponentMode, ViewKind};
use fio_json::Value;
use fio_math::DVec3;
use fio_sim::views;
use fio_world::kind::Kind;
use fio_world::{Handle, ObjectRef};

use crate::sheet2d::{head, line, rgb, rgba, text, Pen};
use crate::App;

/// Let go within this of where it was pressed, it was a click.
const CLICK_PX: f32 = 4.0;
/// Steeper than this, a camera has no way along the ground to keep.
const STEEP: f64 = 80.0;
/// A side view shows less than this of the way along the ground: it is
/// turned into the view.
const END_ON: f64 = 0.25;
/// How long a camera is seen through, in seconds.
pub(crate) const THROUGH: f64 = 5.0;
/// As the other arrows of who looks where (`fio_app::view_marks`).
const COLOUR: [u8; 3] = [255, 128, 0];

/// An arrow being dragged out of a camera.
#[derive(Clone, Debug)]
pub(crate) struct Aim {
    camera: Handle,
    /// The 2D view it is dragged in; `None`: the 3D view.
    view: Option<ViewKind>,
    /// Where the button went down, on the screen.
    from: Pos2,
    /// The camera's place, and its rotation until now.
    pos: DVec3,
    was: [f64; 3],
    /// From the camera to the arrow's tip, once it is dragged.
    to: Option<DVec3>,
}

/// The way that looks like `d` (its two axes) in a 2D view, for a camera that
/// looks along `was`. The view from above turns it and keeps how far up it
/// looks; the others set how far up, and turn it only as far as they show.
pub(crate) fn in_view(view: ViewKind, d: [f64; 2], was: [f64; 3]) -> DVec3 {
    let (i1, i2) = view.axes();
    let mut to = [0.0; 3];
    (to[i1], to[i2]) = (d[0], d[1]);
    if view == ViewKind::Top {
        let up = if was[0].abs() > STEEP { 0.0 } else { was[0] };
        to[1] = d[0].hypot(d[1]) * up.to_radians().tan();
    } else {
        let yaw = was[1].to_radians();
        let level = [yaw.cos(), 0.0, yaw.sin()];
        let shown = level[i1].abs();
        if shown > END_ON {
            let deep = view.depth_axis();
            to[deep] = d[0].abs() * level[deep] / shown;
        }
    }
    DVec3::from(to)
}

/// From `pos` to what the ray meets at `hit`, else to where it crosses the
/// plane through `pos` that faces the eye.
pub(crate) fn in_space(cam: &Camera, at: [f64; 2], pos: DVec3, hit: Option<f64>) -> Option<DVec3> {
    let (o, d) = cam.ray(at);
    let to = match hit {
        Some(t) => o + d * t,
        None => gizmo::ray_plane(o, d, pos, cam.forward)?,
    };
    Some(to - pos)
}

/// The rotation that looks along `to`: a roll stays, and so does the way
/// along the ground when it looks straight up or down.
pub(crate) fn turned(to: DVec3, was: [f64; 3]) -> Option<[f64; 3]> {
    let mut now = views::towards(to, was[2])?;
    if to.x.hypot(to.z) < to.length() * 1e-3 {
        now[1] = was[1];
    }
    Some(now)
}

/// The 3D view is a LogicCamera's, for a while.
pub(crate) struct Through {
    camera: Handle,
    /// Seconds yet, and the clock at the last frame.
    left: f64,
    last: std::time::Instant,
    /// The editor's own camera, to go back to.
    own: crate::gfx::Camera,
    /// What was shown last.
    shown: crate::gfx::Camera,
}

/// Whether two cameras are at one place and look one way.
fn alike(a: &crate::gfx::Camera, b: &crate::gfx::Camera) -> bool {
    (a.pos, a.yaw, a.pitch, a.fov_y) == (b.pos, b.yaw, b.pitch, b.fov_y)
}

/// The arrow over a 2D view or the 3D view.
fn arrow(out: &mut Vec<Shape>, rect: Rect, a: Pos2, b: Pos2) {
    // (A dark one under it, to be seen on every wall.)
    line(out, rect, a, b, Pen::Solid(6.0), rgba([0; 3], 140));
    line(out, rect, a, b, Pen::Solid(3.0), rgb(COLOUR));
    head(out, b, b - a, 16.0, rgb(COLOUR));
}

impl App {
    /// The row of the LogicCamera `h`, while it is one.
    fn camera_row(&self, h: Handle) -> Option<usize> {
        let t = &self.ed.world.things;
        t.row(h).filter(|&r| t.kinds[r] == Kind::LogicCamera)
    }

    /// Shift and the left button went down on `o`: whether it is a camera to
    /// be aimed.
    fn begin_aim(&mut self, o: ObjectRef, view: Option<ViewKind>, from: Pos2) -> bool {
        let ObjectRef::Thing(camera) = o else {
            return false;
        };
        let Some(r) = self.camera_row(camera).filter(|_| !self.ed.is_locked(o)) else {
            return false;
        };
        let things = &self.ed.world.things;
        self.ui.aim = Some(Aim {
            camera,
            view,
            from,
            pos: things.pos[r],
            was: views::rotation(&things.props[r]),
            to: None,
        });
        true
    }

    /// The pointer of a drag is at `at`, and the arrow's tip at `to`.
    fn drag_aim(&mut self, at: Pos2, to: Option<DVec3>) {
        let Some(aim) = &mut self.ui.aim else { return };
        if aim.to.is_none() && at.distance(aim.from) < CLICK_PX {
            return;
        }
        let begins = aim.to.is_none();
        // (A way that is none leaves the arrow as it was.)
        aim.to = to.filter(|t| turned(*t, aim.was).is_some()).or(aim.to);
        let o = ObjectRef::Thing(aim.camera);
        if begins && aim.to.is_some() && self.ed.selection != [o] {
            // Its numbers are in Properties.
            self.edit(Command::Select(vec![o]));
        }
    }

    /// The button is up. Whether the camera was aimed: else it was a click.
    fn end_aim(&mut self) -> bool {
        let Some(aim) = self.ui.aim.take() else {
            return false;
        };
        let Some(now) = aim.to.and_then(|to| turned(to, aim.was)) else {
            return false;
        };
        self.edit(Command::SetThingProperty {
            thing: aim.camera,
            key: views::ROTATION.into(),
            value: Value::Array(now.map(Value::Float).to_vec()),
        });
        self.ui.status = format!("Camera aimed: pitch {:.1}°, yaw {:.1}°", now[0], now[1]);
        true
    }

    /// The left button in a 2D view, for aiming: whether it has it. `free`:
    /// it went down here and nothing else has it.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn aim_2d(
        &mut self,
        view: ViewKind,
        at: Option<(Pos2, [f64; 2])>,
        free: bool,
        down: bool,
        mods: Mods,
        zoom: f64,
    ) -> bool {
        if self.playing() {
            return false;
        }
        let Some((p, w)) = at else {
            return self.ui.aim.is_some();
        };
        if free && self.may_aim(mods) && self.ed.manip.clip.is_none() && !self.ed.rotate_mode {
            self.sim_home();
            let hit = self.ed.hit_2d(view, w, zoom);
            return hit.is_some_and(|o| self.begin_aim(o, Some(view), p));
        }
        let Some(aim) = self.ui.aim.as_ref().filter(|a| a.view == Some(view)) else {
            return self.ui.aim.is_some();
        };
        if down {
            let (i1, i2) = view.axes();
            let from = aim.pos.to_array();
            let to = in_view(view, [w[0] - from[i1], w[1] - from[i2]], aim.was);
            self.drag_aim(p, Some(to));
        } else if !self.end_aim() {
            // A click, as ever.
            let tool = self.ui.tool;
            self.ui.props_after = Some(self.ed.selection.clone());
            self.edit(Command::Press2d {
                view,
                tool,
                at: w,
                mods,
                zoom,
            });
            self.edit(Command::Release2d { mods, zoom });
        }
        true
    }

    fn may_aim(&self, m: Mods) -> bool {
        m.shift && !m.alt && !m.ctrl && self.ed.manip.mode == ComponentMode::Object
    }

    /// The left button went down in the 3D view: whether it aims a camera.
    pub(crate) fn press_aim_3d(&mut self, cam: &Camera, q: [f64; 2], p: Pos2, m: Mods) -> bool {
        if !self.may_aim(m) || !self.gizmo_free() {
            return false;
        }
        self.sim_home();
        let hit = self.under_3d(cam, q).and_then(|(o, _)| o);
        hit.is_some_and(|o| self.begin_aim(o, None, p))
    }

    /// What is under the pixel, and how far: the ground, if it is nearer, is
    /// no object.
    fn under_3d(&mut self, cam: &Camera, q: [f64; 2]) -> Option<(Option<ObjectRef>, f64)> {
        let (o, d) = cam.ray(q);
        let ground = self.terrain_under(o.to_array(), d.to_array());
        let ground = ground.map(|(_, far)| (None, far));
        let hit = self.ed.nearest_3d(cam, q).map(|(o, far)| (Some(o), far));
        match (hit, ground) {
            (Some(a), Some(b)) => Some(if b.1 < a.1 { b } else { a }),
            (a, b) => a.or(b),
        }
    }

    /// A drag begun in the 3D view goes on; let go in place it was a click,
    /// as ever.
    pub(crate) fn aim_3d(&mut self, cam: &Camera, at: Option<([f64; 2], Pos2)>, down: bool) {
        let Some(aim) = self.ui.aim.clone().filter(|a| a.view.is_none()) else {
            return;
        };
        let Some((q, p)) = at else { return };
        if down {
            let own = Some(ObjectRef::Thing(aim.camera));
            let hit = self.under_3d(cam, q).filter(|(o, _)| *o != own);
            self.drag_aim(p, in_space(cam, q, aim.pos, hit.map(|h| h.1)));
        } else if !self.end_aim() {
            self.edit(Command::Pick3d {
                camera: *cam,
                at: q,
                cycle: false,
            });
        }
    }

    /// The arrow being dragged, in the world.
    pub(crate) fn aim_arrow(&self) -> Option<[DVec3; 2]> {
        let aim = self.ui.aim.as_ref()?;
        Some([aim.pos, aim.pos + aim.to?])
    }

    /// It and what it stands for, drawn from `ends` on the screen.
    pub(crate) fn draw_aim(
        &self,
        ctx: &egui::Context,
        out: &mut Vec<Shape>,
        rect: Rect,
        ends: [Pos2; 2],
        view: Option<ViewKind>,
    ) {
        let Some(aim) = &self.ui.aim else { return };
        arrow(out, rect, ends[0], ends[1]);
        let now = aim.to.and_then(|to| turned(to, aim.was));
        if let Some([pitch, yaw, _]) = now.filter(|_| aim.view == view) {
            let say = format!("Pitch {pitch:.1}°   Yaw {yaw:.1}°   Esc: cancel");
            let mut words = Vec::new();
            let at = ends[1] + egui::vec2(18.0, -14.0);
            let r = text(ctx, &mut words, at, &say, 10.0, true, Color32::WHITE);
            out.push(Shape::rect_filled(r.expand(4.0), 3.0, rgba([20; 3], 210)));
            out.append(&mut words);
        }
    }

    // Seen through.

    /// The camera the 3D view is shown through, if any.
    pub(crate) fn seen_through(&self) -> Option<Handle> {
        self.ui.through.as_ref().map(|t| t.camera)
    }

    /// The eye button of `camera`: its view, or back again.
    pub(crate) fn look_through(&mut self, camera: Handle) {
        let was = self.seen_through();
        self.end_look_through();
        if was == Some(camera) || self.playing() {
            return;
        }
        self.stop_look();
        let Some(shown) = self.camera_of(camera) else {
            return;
        };
        self.ui.through = Some(Through {
            camera,
            left: THROUGH,
            last: std::time::Instant::now(),
            own: self.cam,
            shown,
        });
        self.cam = shown;
    }

    /// What the LogicCamera `h` sees, as Play shows it.
    fn camera_of(&self, h: Handle) -> Option<crate::gfx::Camera> {
        let r = self.camera_row(h)?;
        let t = &self.ed.world.things;
        let mut cam = crate::camera_from_eye(&views::eye(t.pos[r].to_array(), &t.props[r]));
        if let Some(fov) = views::own_fov(&t.props[r]) {
            cam.fov_y = fov as f32;
        }
        Some(cam)
    }

    /// The editor's own camera again, where it was.
    pub(crate) fn end_look_through(&mut self) {
        if let Some(t) = self.ui.through.take() {
            self.cam = t.own;
        }
    }

    /// Before each frame's scene: as the camera is set now, until the time
    /// is over.
    pub(crate) fn look_through_frame(&mut self) {
        let Some(t) = self.ui.through.as_mut() else {
            return;
        };
        let now = std::time::Instant::now();
        let gone = std::mem::replace(&mut t.last, now);
        t.left -= match self.opts.max_frames {
            Some(_) => crate::TICK_DT,
            None => (now - gone).as_secs_f64(),
        };
        let (camera, over, own) = (t.camera, t.left <= 0.0, t.own);
        if !alike(&self.cam, &t.shown) {
            // Something else moved the view (Focus, a jump): it stays there.
            self.ui.through = None;
            self.cam = crate::gfx::Camera {
                pos: self.cam.pos,
                yaw: self.cam.yaw,
                pitch: self.cam.pitch,
                ..own
            };
            return;
        }
        let Some(shown) = self.camera_of(camera).filter(|_| !over && !self.playing()) else {
            return self.end_look_through();
        };
        self.cam = shown;
        if let Some(t) = &mut self.ui.through {
            t.shown = shown;
        }
    }

    /// What the 3D view says meanwhile.
    pub(crate) fn through_label(&self) -> Option<String> {
        let t = self.ui.through.as_ref()?;
        let r = self.camera_row(t.camera)?;
        let name = &self.ed.world.things.names[r];
        let left = t.left.ceil().max(1.0);
        Some(format!("Through {name} · {left} s · Esc: back"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Where a camera with this rotation looks.
    fn way(rotation: [f64; 3]) -> DVec3 {
        let mut p = fio_json::Map::new();
        p.insert(
            views::ROTATION,
            Value::Array(rotation.map(Value::Float).to_vec()),
        );
        DVec3::from(views::eye([0.0; 3], &p).dir())
    }

    /// Whatever it looked like before, in the view it is dragged in it looks
    /// along the arrow.
    #[test]
    fn it_looks_along_the_arrow_in_the_view_it_is_dragged_in() {
        for view in ViewKind::ALL {
            let (i1, i2) = view.axes();
            for was in [
                [0.0; 3],
                [-35.0, 130.0, 7.0],
                [20.0, 91.0, 0.0],
                [89.0, -60.0, 0.0],
            ] {
                for d in [[3.0, 4.0], [-50.0, 10.0], [8.0, -60.0], [-1.0, -1.0]] {
                    let now = turned(in_view(view, d, was), was).unwrap();
                    let w = way(now).to_array();
                    let (seen, long) = ([w[i1], w[i2]], d[0].hypot(d[1]));
                    let same = (seen[0] * d[0] + seen[1] * d[1]) / long / seen[0].hypot(seen[1]);
                    assert!(same > 0.9999, "{view:?} {was:?} {d:?}: {now:?}");
                    assert_eq!(now[2], was[2], "the roll stays");
                }
            }
        }
    }

    #[test]
    fn from_above_it_keeps_how_far_up_it_looks() {
        let now = |was| turned(in_view(ViewKind::Top, [0.0, 9.0], was), was).unwrap();
        assert_eq!(now([-30.0, 10.0, 5.0]), [-30.0, 90.0, 5.0]);
        // Straight down there is nothing to turn: it looks level.
        assert_eq!(now([-90.0, 0.0, 0.0]), [0.0, 90.0, 0.0]);
    }

    #[test]
    fn from_the_side_it_keeps_its_way_and_turns_only_about() {
        let now = |d, was| turned(in_view(ViewKind::Front, d, was), was).unwrap();
        let [_, yaw, _] = now([5.0, 5.0], [0.0, 30.0, 0.0]);
        assert_eq!(yaw, 30.0);
        let [_, yaw, _] = now([-5.0, 5.0], [0.0, 30.0, 0.0]);
        assert_eq!(yaw, 150.0, "the other side, as far into the view");
        // It looks into the view: the arrow turns it.
        assert_eq!(now([5.0, 5.0], [0.0, 90.0, 0.0]), [45.0, 0.0, 0.0]);
        assert_eq!(now([0.0, -5.0], [0.0, 30.0, 2.0]), [-90.0, 30.0, 2.0]);
    }

    #[test]
    fn in_the_3d_view_it_looks_at_what_is_under_the_pointer() {
        // The eye looks to -Z from 100 in front.
        let cam = Camera {
            pos: DVec3::new(0.0, 0.0, 100.0),
            right: DVec3::X,
            up: DVec3::Y,
            forward: -DVec3::Z,
            tan: 1.0,
            size: [200.0, 200.0],
        };
        // Half way to the right, at a wall 200 behind the camera's plane.
        let (_, d) = cam.ray([150.0, 100.0]);
        let far = 300.0 / -d.z;
        let to = in_space(&cam, [150.0, 100.0], DVec3::ZERO, Some(far)).unwrap();
        assert!(to.distance(DVec3::new(150.0, 0.0, -200.0)) < 1e-6, "{to:?}");
        // At nothing: across the view.
        let to = in_space(&cam, [150.0, 50.0], DVec3::ZERO, None).unwrap();
        assert!(to.distance(DVec3::new(50.0, 50.0, 0.0)) < 1e-6, "{to:?}");
        assert_eq!(turned(DVec3::ZERO, [0.0; 3]), None);
    }
}
