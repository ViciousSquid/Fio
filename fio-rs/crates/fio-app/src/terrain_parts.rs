//! Vertex, Edge and Face modes on the selected terrain (Rust-only): the
//! handles round the pointer, those chosen, and the drag of them up and
//! down. (`fio_sim::terrain::parts`; a brush's are `fio_editor::component`.)

use std::sync::Arc;

use egui::Rect;
use fio_app::console::ToastLevel;
use fio_editor::component::{point_segment_2d, ComponentMode};
use fio_editor::gizmo::Camera;
use fio_editor::ViewKind;
use fio_math::DVec3;
use fio_sim::terrain::parts::{Drag, Grid, Kind, Part};
use fio_sim::terrain::sculpt::{self, Cells};
use fio_sim::terrain::Terrain;

use crate::view2d_tools::Handles3;
use crate::App;

/// How near a handle the pointer takes it, in pixels.
const GRAB_PX: f64 = 12.0;
/// Handles show this many squares round the pointer.
const REACH: i64 = 4;

type Of = (usize, ComponentMode, Grid);

/// The terrain's parts being worked on.
#[derive(Default)]
pub(crate) struct Parts {
    /// The terrain, the mode and the grid they are of.
    of: Option<Of>,
    chosen: Vec<Part>,
    hover: Option<Part>,
    /// Where the pointer was over the ground last.
    near: Option<[f64; 2]>,
    hold: Option<Hold>,
}

struct Hold {
    /// The 2D view it is dragged in; none: the 3D view.
    view: Option<ViewKind>,
    drag: Drag,
    cells: Option<Cells>,
    /// How high the part pressed was, and the pointer.
    anchor: f64,
    from: f64,
    /// World units up for each the pointer goes.
    scale: f64,
    by: f64,
}

/// The pointer over a view, this frame.
pub(crate) struct Pointer {
    pub over: bool,
    pub pressed: bool,
    pub down: bool,
    pub right: bool,
    pub shift: bool,
}

fn kind_of(m: ComponentMode) -> Option<Kind> {
    match m {
        ComponentMode::Object => None,
        ComponentMode::Vertex => Some(Kind::Vertex),
        ComponentMode::Edge => Some(Kind::Edge { along_z: false }),
        ComponentMode::Face => Some(Kind::Face),
    }
}

impl App {
    /// Whether the selected terrain has parts to edit: there is one, seen
    /// and unlocked, and no other tool out.
    pub(crate) fn terrain_has_parts(&self) -> bool {
        self.ui.terrain.selected
            && self.ed.selection.is_empty()
            && !self.playing()
            && !self.scene.terrain.hidden
            && !self.ui.terrain.brush.on
            && !self.ui.assets.face_mode
            && self.active_terrain().is_some()
            && !self.terrain_locked()
    }

    /// What is worked on now. Another terrain, mode or grid lets go of what
    /// was chosen.
    fn parts_of(&mut self) -> Option<Of> {
        let mode = self.ed.manip.mode;
        let now = (kind_of(mode).is_some() && self.terrain_has_parts())
            .then(|| {
                let (_, t) = self.ground_shown()?;
                Some((
                    self.active_terrain()?,
                    mode,
                    Grid::new(t, self.ed.grid.size as f64),
                ))
            })
            .flatten();
        if self.ui.terrain.parts.of != now {
            self.drop_parts();
            let r = self.ground_shown().map(|(_, t)| t.authored_rect());
            self.ui.terrain.parts = Parts {
                of: now,
                near: r.map(|r| [(r[0] + r[1]) / 2.0, (r[2] + r[3]) / 2.0]),
                ..Default::default()
            };
        }
        now
    }

    /// The handles on show: those round the pointer and those chosen.
    fn parts_shown(&self, t: &Terrain, grid: &Grid, mode: ComponentMode) -> Vec<Part> {
        let p = &self.ui.terrain.parts;
        let mut out = match (kind_of(mode), p.near) {
            (Some(kind), Some([x, z])) if p.hold.is_none() => grid.around(t, kind, x, z, REACH),
            _ => Vec::new(),
        };
        out.extend(
            p.chosen
                .iter()
                .copied()
                .filter(|c| !out.contains(c))
                .collect::<Vec<_>>(),
        );
        out
    }

    /// The nearest part shown to the pointer. `at`: where a view has a
    /// place, in pixels; `under`: the ground under the pointer, whose face
    /// is the one meant wherever it is pressed.
    fn part_near(
        &self,
        (_, mode, grid): Of,
        at: impl Fn(DVec3) -> Option<[f64; 2]>,
        p: [f64; 2],
        under: Option<[f64; 2]>,
    ) -> Option<Part> {
        let (_, t) = self.ground_shown()?;
        if let (ComponentMode::Face, Some([x, z])) = (mode, under) {
            let part = Part {
                kind: Kind::Face,
                at: grid.square(x, z),
            };
            return grid.middle(t, part).map(|_| part);
        }
        let place = |g| grid.point(t, g).and_then(|q| at(DVec3::from_array(q)));
        let far = |part: &Part| -> Option<f64> {
            match part.kind {
                Kind::Vertex => {
                    place(part.at).map(|q| fio_math::det::hypot(q[0] - p[0], q[1] - p[1]))
                }
                Kind::Edge { .. } => {
                    let e = part.points();
                    Some(point_segment_2d(p, place(e[0])?, place(e[1])?))
                }
                Kind::Face => {
                    let q = at(DVec3::from_array(grid.middle(t, *part)?))?;
                    Some(fio_math::det::hypot(q[0] - p[0], q[1] - p[1]))
                }
            }
        };
        let shown = self.parts_shown(t, &grid, mode);
        let near = shown
            .into_iter()
            .filter_map(|p| Some((far(&p)?, p)))
            .filter(|(d, _)| *d <= GRAB_PX);
        // From the side many are one behind another: a chosen one first.
        let chosen = &self.ui.terrain.parts.chosen;
        let near = near.map(|(d, p)| (if chosen.contains(&p) { d - 2.0 } else { d }, p));
        near.min_by(|a, b| a.0.total_cmp(&b.0)).map(|n| n.1)
    }

    /// Press `part`: choose it (Shift: as well, or no more) and take what is
    /// chosen in hand.
    fn press_part(
        &mut self,
        (i, _, grid): Of,
        part: Part,
        shift: bool,
        view: Option<ViewKind>,
        from: f64,
        scale: Option<f64>,
    ) {
        let chosen = &mut self.ui.terrain.parts.chosen;
        match (shift, chosen.iter().position(|c| *c == part)) {
            (true, Some(k)) => {
                chosen.remove(k);
                return;
            }
            (true, None) => chosen.push(part),
            (false, None) => *chosen = vec![part],
            (false, Some(_)) => {}
        }
        let Some(scale) = scale else { return };
        self.sim_home();
        if self.active_terrain() != Some(i) || !self.scene.terrain.settle(&self.ed.world) {
            return;
        }
        let Some((_, t)) = self.ground_shown() else {
            return;
        };
        let Some(at) = grid.middle(t, part) else {
            return;
        };
        let drag = Drag::new(t, &grid, &self.ui.terrain.parts.chosen);
        self.ui.terrain.parts.hold = Some(Hold {
            view,
            drag,
            cells: None,
            anchor: at[1],
            from,
            scale,
            by: 0.0,
        });
    }

    /// What is in hand goes where the pointer is, onto the grid.
    fn drag_parts(&mut self, to: f64) {
        let step = if self.ed.grid.snap {
            self.ed.grid.size as f64
        } else {
            0.0
        };
        let Some(shown) = self.ground_shown().map(|g| g.0) else {
            return;
        };
        let Some(h) = &mut self.ui.terrain.parts.hold else {
            return;
        };
        let raw = (to - h.from) * h.scale;
        // Under half a step is no move, though it stood off the grid.
        let by = match step {
            s if s <= 0.0 => raw,
            s if raw.abs() < s / 2.0 => 0.0,
            s => ((h.anchor + raw) / s).round() * s - h.anchor,
        };
        if by == h.by {
            return;
        }
        fio_prof::scope!("terrain part");
        h.by = by;
        let cells = h.drag.raised(by);
        h.cells = Some(cells.clone());
        let rect = h.drag.rect;
        let view = &mut self.scene.terrain;
        if let Some(src) = view.ground.source() {
            let set = src.set.sculpted(shown, Arc::new(cells));
            view.touch(Arc::new(set), None, &[rect]);
        }
    }

    /// The button came up: one undo step.
    fn release_parts(&mut self) {
        let Some(h) = self.ui.terrain.parts.hold.take() else {
            return;
        };
        match h.cells {
            Some(cells) if h.by != 0.0 => {
                self.write_parts("Move Terrain Points", &cells, &h.drag);
                // (Once: each line is one of the console's.)
                self.ui.status = format!("Height {:.0}  ({:+.0})", h.anchor + h.by, h.by);
            }
            Some(_) => self.scene.terrain.untouch(),
            None => {}
        }
    }

    fn write_parts(&mut self, label: &str, cells: &Cells, drag: &Drag) {
        let Some(i) = self.active_terrain() else {
            return;
        };
        let Some(res) = self.ground_shown().map(|(_, t)| t.sculpt_grid_resolution) else {
            return;
        };
        self.edit_terrain(i, label, 0, |r| sculpt::write(r, cells, res, &drag.touched));
    }

    /// Let go of what is in hand: the ground is as it was. Whether anything
    /// was.
    pub(crate) fn drop_parts(&mut self) -> bool {
        let Some(h) = self.ui.terrain.parts.hold.take() else {
            return false;
        };
        if h.cells.is_some() {
            self.scene.terrain.untouch();
        }
        true
    }

    /// Delete: the chosen points' sculpt goes. Whether there were any.
    pub(crate) fn clear_parts(&mut self) -> bool {
        let Some((_, _, grid)) = self.parts_of() else {
            return false;
        };
        if self.ui.terrain.parts.chosen.is_empty() || self.ui.terrain.parts.hold.is_some() {
            return false;
        }
        self.sim_home();
        if !self.scene.terrain.settle(&self.ed.world) {
            return true;
        }
        let Some((_, t)) = self.ground_shown() else {
            return true;
        };
        let drag = Drag::new(t, &grid, &self.ui.terrain.parts.chosen);
        let cells = drag.cleared();
        if cells != **t.sculpt_cells() {
            self.write_parts("Reset Terrain Points", &cells, &drag);
        }
        true
    }

    /// The left button in the 3D view. Whether it is a part's.
    pub(crate) fn parts_3d(
        &mut self,
        cam: &Camera,
        rect: Rect,
        at: Option<[f64; 2]>,
        m: &Pointer,
    ) -> bool {
        let Some(of) = self.parts_of() else {
            return false;
        };
        let Some(q) = at else { return false };
        match self.ui.terrain.parts.hold.as_ref().map(|h| h.view) {
            Some(None) => {
                if m.right {
                    self.drop_parts();
                } else if m.down {
                    self.drag_parts(q[1]);
                } else {
                    self.release_parts();
                }
                return true;
            }
            Some(Some(_)) => return false,
            None => {}
        }
        if !m.over || m.down && !m.pressed {
            return false;
        }
        let (o, d) = cam.ray(q);
        let d = d * (1.0 / d.length().max(1e-9));
        let hit = self
            .ground_shown()
            .and_then(|(_, t)| crate::terrain_brush::raycast(t, o.to_array(), d.to_array()));
        if let Some([x, _, z]) = hit {
            self.ui.terrain.parts.near = Some([x, z]);
        }
        // (`Camera::project` is in the view's own pixels.)
        debug_assert!(cam.size[0] == f64::from(rect.width()));
        let part = self.part_near(of, |p| cam.project(p), q, hit.map(|h| [h[0], h[2]]));
        self.ui.terrain.parts.hover = part;
        let Some(part) = part.filter(|_| m.pressed) else {
            return false;
        };
        // (What is lit is what a press takes, whatever stands before it: a
        // brush's corners are the same.)
        let there = self.ground_shown().and_then(|(_, t)| of.2.middle(t, part));
        let away = there.map_or(1.0, |p| (DVec3::from_array(p) - cam.pos).length());
        self.press_part(
            of,
            part,
            m.shift,
            None,
            q[1],
            Some(-cam.world_per_pixel(away)),
        );
        true
    }

    /// The left button in a 2D view, `at` in its world: from the side they
    /// are dragged, from the top only chosen. Whether it is a part's.
    pub(crate) fn parts_2d(
        &mut self,
        view: ViewKind,
        at: Option<[f64; 2]>,
        zoom: f64,
        m: &Pointer,
    ) -> bool {
        let Some(of) = self.parts_of() else {
            return false;
        };
        let Some(p) = at else { return false };
        match self.ui.terrain.parts.hold.as_ref().map(|h| h.view) {
            Some(Some(v)) if v == view => {
                if m.right {
                    self.drop_parts();
                } else if m.down {
                    self.drag_parts(p[1]);
                } else {
                    self.release_parts();
                }
                return true;
            }
            Some(_) => return false,
            None => {}
        }
        if !m.over || m.down && !m.pressed {
            return false;
        }
        let (a1, a2) = view.axes();
        let top = view == ViewKind::Top;
        if top {
            self.ui.terrain.parts.near = Some(p);
        }
        let px = |q: DVec3| Some([q[a1] * zoom, q[a2] * zoom]);
        let part = self.part_near(of, px, [p[0] * zoom, p[1] * zoom], top.then_some(p));
        self.ui.terrain.parts.hover = part;
        let Some(part) = part.filter(|_| m.pressed) else {
            return false;
        };
        self.press_part(of, part, m.shift, Some(view), p[1], (!top).then_some(1.0));
        true
    }

    /// The parts among the component handles.
    pub(crate) fn part_handles(&mut self, out: &mut Handles3) {
        let Some((_, mode, grid)) = self.parts_of() else {
            return;
        };
        let Some((_, t)) = self.ground_shown() else {
            return;
        };
        let p = &self.ui.terrain.parts;
        let place = |g| grid.point(t, g).map(DVec3::from_array);
        for part in self.parts_shown(t, &grid, mode) {
            let hot = p.hover == Some(part) || p.chosen.contains(&part);
            match part.kind {
                Kind::Vertex => out.points.extend(place(part.at).map(|q| (q, hot))),
                Kind::Edge { .. } => {
                    let e = part.points();
                    if let (Some(a), Some(b)) = (place(e[0]), place(e[1])) {
                        out.lines.push(([a, b], hot));
                    }
                }
                Kind::Face => {
                    let Some(at) = grid.middle(t, part) else {
                        continue;
                    };
                    out.points.push((DVec3::from_array(at), hot));
                    if hot {
                        // A block's own top, not its neighbours'.
                        let ring: Vec<DVec3> = part
                            .points()
                            .into_iter()
                            .filter_map(place)
                            .map(|q| {
                                if grid.upright() {
                                    DVec3::new(q.x, at[1], q.z)
                                } else {
                                    q
                                }
                            })
                            .collect();
                        out.lines.extend(
                            (0..ring.len()).map(|i| ([ring[i], ring[(i + 1) % ring.len()]], true)),
                        );
                    }
                }
            }
        }
    }

    /// What a drag does in `mode`, said when it is taken up on a terrain.
    pub(crate) fn say_terrain_mode(&mut self, mode: ComponentMode) {
        let what = match mode {
            ComponentMode::Object => return,
            ComponentMode::Vertex => "Vertex mode — drag a point of the terrain up or down",
            ComponentMode::Edge => "Edge mode — drag an edge of the terrain up or down",
            ComponentMode::Face => "Face mode — drag a square of the terrain up or down",
        };
        self.terrain_toast(ToastLevel::Info, what);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fio_editor::Command;

    const X: f64 = -448.0;
    const DOWN: Pointer = Pointer {
        over: true,
        pressed: true,
        down: true,
        right: false,
        shift: false,
    };
    const HELD: Pointer = Pointer {
        pressed: false,
        ..DOWN
    };
    const UP: Pointer = Pointer {
        pressed: false,
        down: false,
        ..DOWN
    };

    fn app(tag: &str) -> App {
        let mut app = crate::console_tests::app(tag);
        let mut rec = fio_sim::terrain::edit::new_terrain("a");
        fio_sim::terrain::edit::set_biome_value(
            &mut rec,
            "height_scale",
            fio_json::Value::Float(0.0),
        );
        assert!(app.add_terrain_record("Add Terrain", rec));
        app.ed.grid.size = 64;
        app.ed.grid.snap = false;
        sync(&mut app);
        app
    }

    /// What a frame does before the views are drawn.
    fn sync(app: &mut App) {
        app.sim_home();
        let eye = fio_app::terrain::Eye {
            pos: [0.0; 3],
            forward: [1.0, 0.0, 0.0],
        };
        app.scene
            .terrain
            .sync(&app.ed.world, None, &eye, 0, ([0.0; 3], [0.0; 3]), None);
        assert!(app.scene.terrain.settle(&app.ed.world));
    }

    fn high(app: &mut App, x: f64, z: f64) -> f64 {
        sync(app);
        app.ground_shown().unwrap().1.height_at_safe(x, z).unwrap()
    }

    #[test]
    fn a_terrains_points_are_dragged_in_every_view() {
        let mut app = app("terrain-parts");
        let base = high(&mut app, X, 0.0);
        app.set_component_mode(ComponentMode::Vertex);
        assert!(app.ui.status.contains("terrain"), "{}", app.ui.status);
        assert!(!app.ui.terrain.open, "the Terrain Editor need not be");
        // The 3D view: from the south, a little above.
        let rect = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(800.0, 600.0));
        let s = 0.5f64.sqrt();
        let cam = Camera {
            pos: DVec3::new(X, base + 300.0, 300.0),
            right: DVec3::new(1.0, 0.0, 0.0),
            up: DVec3::new(0.0, s, -s),
            forward: DVec3::new(0.0, -s, -s),
            tan: 0.7,
            size: [800.0, 600.0],
        };
        let q = cam.project(DVec3::new(X, base, 0.0)).unwrap();
        assert!(!app.parts_3d(&cam, rect, Some(q), &UP), "over it only");
        assert!(app.ui.terrain.parts.hover.is_some());
        assert!(app.parts_3d(&cam, rect, Some(q), &DOWN));
        assert!(app.parts_3d(&cam, rect, Some([q[0], q[1] - 50.0]), &HELD));
        let shown = app
            .ground_shown()
            .unwrap()
            .1
            .height_at_safe(X, 0.0)
            .unwrap();
        assert!(!app.ui.status.starts_with("Height"));
        assert!(
            shown > base + 20.0,
            "seen while it is dragged: {shown} from {base}"
        );
        assert!(app.parts_3d(&cam, rect, Some([q[0], q[1] - 50.0]), &UP));
        assert!(app.ui.status.starts_with("Height"), "{}", app.ui.status);
        let up = high(&mut app, X, 0.0);
        assert!(
            (up - shown).abs() < 1e-3 && (high(&mut app, X + 128.0, 0.0) - base).abs() < 1e-3,
            "{up}"
        );
        app.edit_now(Command::Undo);
        assert_eq!(high(&mut app, X, 0.0), base);
        app.edit_now(Command::Redo);
        assert_eq!(high(&mut app, X, 0.0), up);

        // Let go of with a right click: as it was.
        let q = cam.project(DVec3::new(X, up, 0.0)).unwrap();
        assert!(
            app.parts_3d(&cam, rect, Some(q), &DOWN)
                && app.parts_3d(&cam, rect, Some([q[0], q[1] + 80.0]), &HELD)
        );
        assert!(app.parts_3d(
            &cam,
            rect,
            Some(q),
            &Pointer {
                right: true,
                ..HELD
            }
        ));
        assert_eq!(high(&mut app, X, 0.0), up);

        // A face chosen from the top, another with Shift, dragged from the side.
        app.set_component_mode(ComponentMode::Face);
        assert!(app.parts_2d(ViewKind::Top, Some([200.0, 200.0]), 1.0, &DOWN));
        assert!(app.parts_2d(
            ViewKind::Top,
            Some([270.0, 200.0]),
            1.0,
            &Pointer {
                shift: true,
                ..DOWN
            }
        ));
        assert_eq!(app.ui.terrain.parts.chosen.len(), 2);
        app.ed.grid.snap = true;
        assert!(app.parts_2d(ViewKind::Front, Some([224.0, base]), 1.0, &DOWN));
        assert!(app.parts_2d(ViewKind::Front, Some([224.0, base + 130.0]), 1.0, &HELD));
        assert!(app.parts_2d(ViewKind::Front, Some([224.0, base + 130.0]), 1.0, &UP));
        let top = high(&mut app, 224.0, 224.0);
        assert!(
            (top / 64.0 - (top / 64.0).round()).abs() < 1e-3 && top > base + 90.0,
            "on the grid: {top}"
        );
        assert!((high(&mut app, 288.0, 224.0) - top).abs() < 1e-3, "both");
        // Delete: as the biome made it.
        assert!(app.clear_parts());
        assert!((high(&mut app, 224.0, 224.0) - base).abs() < 1e-3);
        // Another mode: nothing chosen, and Delete is not theirs.
        app.set_component_mode(ComponentMode::Edge);
        assert!(!app.clear_parts());
        app.set_component_mode(ComponentMode::Object);
        assert!(!app.parts_3d(&cam, rect, Some(q), &DOWN));
    }
    /// Review, REVIEW.md: on a terrain at Scale 2x a point goes as far as
    /// the pointer does, not twice as far.
    #[test]
    fn a_scaled_terrains_point_goes_as_far_as_the_pointer() {
        for scale in [1.0, 2.0] {
            let mut app = app(&format!("terrain-parts-scale-{scale}"));
            app.edit_terrain(0, "Scale", 0, |r| {
                fio_sim::terrain::edit::set_mesh_scale(r, scale)
            });
            sync(&mut app);
            app.set_component_mode(ComponentMode::Vertex);
            let base = high(&mut app, X, 0.0);
            // Taken up in the front view, at the height of the ground, and
            // raised 100 units, off the grid.
            assert!(
                app.parts_2d(ViewKind::Top, Some([X, 0.0]), 1.0, &DOWN),
                "chosen from above"
            );
            let part = app.ui.terrain.parts.chosen[0];
            assert!(app.parts_2d(ViewKind::Front, Some([X, base]), 1.0, &DOWN));
            assert_eq!(app.ui.terrain.parts.chosen, [part]);
            assert!(app.parts_2d(ViewKind::Front, Some([X, base + 100.0]), 1.0, &HELD));
            assert!(app.parts_2d(ViewKind::Front, Some([X, base + 100.0]), 1.0, &UP));
            sync(&mut app);
            let (_, _, grid) = app.parts_of().unwrap();
            let (_, t) = app.ground_shown().unwrap();
            let now = grid.point(t, part.at).unwrap()[1];
            assert!(
                (now - base - 100.0).abs() < 1e-3,
                "Scale {scale}x: raised {} for 100",
                now - base
            );
        }
    }
}
