//! What a 2D view shows for the tool in hand (`View2D._paint_overlays`):
//! resize, group and component handles, the clip tool, the box being drawn,
//! the flash of a paste, a connection being pulled. Drawn from the editor's state each frame it is on.

use egui::{pos2, vec2, Color32, Pos2, Rect, Shape, Stroke};
use fio_editor::component::{components, shape_of, ComponentMode, ComponentRef};
use fio_editor::gesture::Gesture2D;
use fio_editor::handles::Held;
use fio_editor::{pick, ViewKind};
use fio_math::DVec3;
use fio_world::{Handle, ObjectRef};

use crate::sheet2d::{head, rgb, rgba, Pen, Sheet};
use crate::App;

/// Handles cold, and under the cursor or selected.
pub(crate) const COLD: [u8; 3] = [120, 200, 255];
pub(crate) const HOT: [u8; 3] = [255, 170, 40];

/// The component handles of the brushes being edited (`overlay`): points,
/// and lines, each cold or hot.
#[derive(Default)]
pub(crate) struct Handles3 {
    pub points: Vec<(DVec3, bool)>,
    pub lines: Vec<([DVec3; 2], bool)>,
}

/// The last handles made, and what they were made from.
#[derive(Default)]
pub(crate) struct HandlesCache {
    key: Option<(u64, u64, ComponentMode, Vec<Handle>)>,
    made: Vec<(ComponentRef, [DVec3; 2], Vec<DVec3>)>,
}

/// Where an object is.
pub(crate) fn place(w: &fio_world::World, o: ObjectRef) -> Option<[f64; 3]> {
    match o {
        ObjectRef::Brush(h) => w.brushes.row(h).map(|r| w.brushes.pos[r].into()),
        ObjectRef::Thing(h) => w.things.row(h).map(|r| w.things.pos[r].into()),
    }
}

/// `draw_resize_handles`: a box's eight.
pub(crate) fn resize_handles(
    s: &mut Sheet<'_>,
    lo: [f64; 2],
    hi: [f64; 2],
    size: f32,
    fill: Color32,
    pen: Color32,
    round: bool,
) {
    for i in 0..8 {
        let at = s.at(fio_editor::handles::handle_point(
            fio_editor::handles::handle_sides(i, s.v.kind.y_up()),
            lo,
            hi,
        ));
        if round {
            s.disc(at, size / 2.0, fill, Stroke::new(1.0, pen));
        } else {
            s.square(at, size, fill, Stroke::new(1.0, pen));
        }
    }
}

impl App {
    /// The editor's hit tests know the models and icons decoded.
    pub(crate) fn sync_shapes(&mut self) {
        let Some(cache) = self.scene.models.as_ref().map(|m| &m.cache) else {
            return;
        };
        let icons = &self.scene.marks.icons;
        let seen = Some((cache.version, icons.len()));
        // Another editor (a map opened) starts without any.
        let told = &self.ed.shapes;
        let fresh = told.icons.is_empty() && !icons.is_empty()
            || told.models.is_empty() && cache.wires.iter().any(Option::is_some);
        if self.ui.shapes_seen != seen || fresh {
            self.ui.shapes_seen = seen;
            self.ed.shapes.version += 1;
            self.ed.shapes.icons.clone_from(icons);
            self.ed.shapes.models = cache
                .paths()
                .filter_map(|(p, w)| Some((p.into(), Some(w?.shape.clone()))))
                .collect();
        }
    }

    /// `overlay(brushes)`: the brushes' components are worked out when one
    /// changes; which are lit is looked at each time.
    pub(crate) fn component_handles(&mut self) -> Handles3 {
        let mode = self.ed.manip.mode;
        let mut out = Handles3::default();
        if mode == ComponentMode::Object {
            return out;
        }
        let targets = self.ed.component_targets();
        let key = (
            self.scene.objects_version,
            self.edits_applied,
            mode,
            targets.iter().map(|t| t.0).collect::<Vec<_>>(),
        );
        let cache = &mut self.ui.handles3;
        if cache.key.as_ref() != Some(&key) {
            cache.key = Some(key);
            cache.made.clear();
            for (h, rec) in targets {
                let Some(shape) = shape_of(rec) else { continue };
                let v = shape.verts();
                cache
                    .made
                    .extend(components(h, rec, mode).into_iter().map(|c| {
                        let ring: Vec<DVec3> = c
                            .indices
                            .iter()
                            .filter_map(|&i| v.get(i as usize).copied())
                            .collect();
                        let ends = [
                            ring.first().copied().unwrap_or(c.position),
                            ring.get(1).copied().unwrap_or(c.position),
                        ];
                        (c, ends, ring)
                    }));
            }
        }
        let m = &self.ed.manip;
        let same = |a: &ComponentRef, b: &ComponentRef| {
            a.brush == b.brush && a.kind == b.kind && a.indices == b.indices && a.plane == b.plane
        };
        for (c, ends, ring) in &cache.made {
            let hot = m.components.iter().chain(&m.hover).any(|s| same(s, c));
            match mode {
                ComponentMode::Edge => out.lines.push((*ends, hot)),
                _ => out.points.push((c.position, hot)),
            }
            if mode == ComponentMode::Face && hot {
                out.lines
                    .extend((0..ring.len()).map(|i| ([ring[i], ring[(i + 1) % ring.len()]], true)));
            }
        }
        // A new corner in hand has no place in a brush yet.
        out.points.extend(
            m.components
                .iter()
                .filter(|c| c.indices.is_empty() && c.plane.is_none())
                .map(|c| (c.position, true)),
        );
        self.part_handles(&mut out);
        out
    }

    pub(crate) fn tools_2d(
        &mut self,
        ui: &egui::Ui,
        painter: &egui::Painter,
        kind: ViewKind,
        rect: Rect,
    ) {
        let idx = ViewKind::ALL.iter().position(|k| *k == kind).unwrap_or(0);
        let (a1, a2) = kind.axes();
        let v = self.ui.views[idx];
        let mut s = Sheet {
            ctx: ui.ctx(),
            v,
            rect,
            out: Vec::new(),
        };
        let shift = ui.input(|i| i.modifiers.shift);
        self.flash_2d(&mut s);
        let editing = !self.playing();
        if editing {
            self.clip_2d(&mut s, shift);
        }
        if let Some(Gesture2D::Draw {
            view,
            start,
            current,
        }) = self.ed.gesture()
        {
            if view == kind {
                s.frame(
                    Rect::from_two_pos(s.at(start), s.at(current)),
                    Pen::Dash(1.0),
                    rgb([255, 255, 0]),
                );
            }
        }
        if editing {
            if self.ed.manip.mode != ComponentMode::Object {
                let h = self.component_handles();
                let at = |s: &Sheet<'_>, p: DVec3| s.at([p[a1], p[a2]]);
                for hot in [false, true] {
                    let c = if hot { HOT } else { COLD };
                    for (l, _) in h.lines.iter().filter(|l| l.1 == hot) {
                        let (a, b) = (at(&s, l[0]), at(&s, l[1]));
                        s.line(a, b, Pen::Solid(if hot { 2.0 } else { 1.0 }), rgb(c));
                    }
                }
                for hot in [false, true] {
                    let (c, size, alpha, pen) = if hot {
                        (HOT, 8.0, 190, 2.0)
                    } else {
                        (COLD, 6.0, 110, 1.0)
                    };
                    for (p, _) in h.points.iter().filter(|p| p.1 == hot) {
                        let q = at(&s, *p);
                        s.square(q, size, rgba(c, alpha), Stroke::new(pen, rgb(c)));
                    }
                }
            }
            if self.ed.selection.len() >= 2 && !self.ed.rotate_mode && self.ed.manip.clip.is_none()
            {
                if let Some((lo, hi)) = self.ed.group_box_2d(kind) {
                    let round = self.ed.manip.group_rotate;
                    let c = if round { [255, 150, 40] } else { [255, 235, 0] };
                    s.frame(s.box_at(lo, hi), Pen::Dash(1.0), rgb(c));
                    resize_handles(
                        &mut s,
                        lo,
                        hi,
                        9.0,
                        rgb(c),
                        rgb(c.map(|v| (v as f32 / 1.6) as u8)),
                        round,
                    );
                }
            } else if let Some((_, lo, hi)) = self.ed.brush_box_2d(kind) {
                resize_handles(&mut s, lo, hi, 8.0, Color32::WHITE, Color32::WHITE, false);
            }
            if let Some(r) = self
                .ed
                .volume_handles()
                .and_then(|h| self.ed.world.things.row(h))
            {
                let t = &self.ed.world.things;
                let rect = pick::VolumeRect::new(t.pos[r].into(), &t.props[r], kind);
                for key in fio_editor::handles::VOLUME_HANDLES {
                    if rect.own || key.0 == 0 {
                        let at = fio_editor::handles::handle_point(key, rect.lo, rect.hi);
                        let at = s.at(rect.in_view(at));
                        s.square(at, 8.0, Color32::WHITE, Stroke::new(1.0, Color32::WHITE));
                    }
                }
            }
            self.wire_2d(&mut s);
            self.terrain_handles_2d(&mut s);
        }
        painter.extend(s.out);
    }

    /// The brushes just pasted or cloned, in hot pink for half a second
    /// (`_flash_until`).
    fn flash_2d(&mut self, s: &mut Sheet<'_>) {
        let Some((until, _)) = &self.ui.flash else {
            return;
        };
        let left = until.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() {
            self.ui.flash = None;
            return;
        }
        s.ctx.request_repaint_after(left);
        let (a1, a2) = s.v.kind.axes();
        let c = [255, 105, 180];
        for h in &self.ui.flash.as_ref().expect("checked").1 {
            let Some(rec) = self.ed.world.brushes.record(*h) else {
                continue;
            };
            let hull: Vec<Pos2> = match fio_editor::handles::brush_shape(rec) {
                Some(shape) => shape
                    .silhouette(a1, a2)
                    .into_iter()
                    .map(|(x, y)| s.at([x, y]))
                    .collect(),
                None => {
                    let (lo, hi) = pick::brush_bounds(rec);
                    let r = s.box_at([lo[a1], lo[a2]], [hi[a1], hi[a2]]);
                    vec![
                        r.left_top(),
                        r.right_top(),
                        r.right_bottom(),
                        r.left_bottom(),
                    ]
                }
            };
            if hull.len() < 3 || !Rect::from_points(&hull).intersects(s.rect) {
                continue;
            }
            for i in 0..hull.len() {
                s.line(hull[i], hull[(i + 1) % hull.len()], Pen::Solid(2.0), rgb(c));
            }
            s.out
                .push(Shape::convex_polygon(hull, rgba(c, 60), Stroke::NONE));
        }
    }

    /// What a drag box in `view` runs between, and the objects it will
    /// catch (none of them, for a box of handles).
    pub(crate) fn marquee_2d(
        &mut self,
        view: ViewKind,
        enclose: bool,
    ) -> Option<([f64; 2], [f64; 2], Vec<ObjectRef>)> {
        match (self.ed.gesture(), self.ed.held()) {
            (
                Some(Gesture2D::Marquee {
                    view: v,
                    start,
                    current,
                }),
                _,
            ) if v == view => Some((start, current, self.ed.marquee_hits(enclose))),
            (
                _,
                Some(Held::Points {
                    view: v,
                    start,
                    current,
                }),
            ) if *v == view => Some((*start, *current, Vec::new())),
            _ => None,
        }
    }

    /// `draw_clip_overlay`, less its words, which are on the 3D view's strip.
    fn clip_2d(&self, s: &mut Sheet<'_>, shift: bool) {
        let Some(clip) = self.ed.manip.clip.as_ref() else {
            return;
        };
        let split = shift || clip.both;
        if clip.view.is_some_and(|v| v != s.v.kind) {
            return;
        }
        let (cut, white) = (rgb([255, 210, 0]), Stroke::new(2.0, Color32::WHITE));
        let Some(a) = clip.a else { return };
        let pa = s.at(a);
        let Some(b) = clip.b else {
            if let Some(h) = clip.hover {
                let ph = s.at(h);
                s.line(pa, ph, Pen::Dash(1.0), cut);
            }
            s.disc(pa, 4.0, Color32::TRANSPARENT, white);
            return;
        };
        let pb = s.at(b);
        let u = (pb - pa).normalized() * (s.rect.width() + s.rect.height());
        s.line(pa - u, pb + u, Pen::Dash(1.0), cut);
        for p in [pa, pb] {
            s.disc(p, 4.0, Color32::TRANSPARENT, white);
        }
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let reach = 32.0 / s.v.zoom / dx.hypot(dy).max(1e-9);
        let mid = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
        let mut marker = |sign: f64, c: [u8; 3]| {
            let at = s.at([mid[0] + dy * sign * reach, mid[1] - dx * sign * reach]);
            let m = s.at(mid);
            s.line(m, at, Pen::Solid(2.0), rgb(c));
            s.disc(at, 5.0, Color32::TRANSPARENT, Stroke::new(2.0, rgb(c)));
            s.text(at + vec2(8.0, 4.0), "keep", 10.0, true, rgb(c));
        };
        if split {
            marker(1.0, [80, 200, 255]);
            marker(-1.0, [80, 200, 255]);
        } else {
            marker(if clip.keep_positive { 1.0 } else { -1.0 }, [60, 220, 90]);
        }
    }

    /// `draw_connection_drag`: a trigger's line being pulled to its target.
    fn wire_2d(&self, s: &mut Sheet<'_>) {
        let Some(Held::Wire {
            source,
            view,
            at,
            target,
            ..
        }) = self.ed.held()
        else {
            return;
        };
        if *view != s.v.kind {
            return;
        }
        let (a1, a2) = view.axes();
        let on = |o: ObjectRef| place(&self.ed.world, o).map(|p| [p[a1], p[a2]]);
        let Some(from) = on(ObjectRef::Brush(*source)) else {
            return;
        };
        let (a, b) = (s.at(from), s.at(target.and_then(on).unwrap_or(*at)));
        let (c, w) = if target.is_some() {
            ([0, 255, 0], 3.0)
        } else {
            ([255, 80, 80], 2.0)
        };
        s.arrow(a, b, Pen::Solid(w), rgb(c), 10.0);
        s.disc(a, 8.0, rgba(c, 100), Stroke::new(2.0, rgb(c)));
        if target.is_some() {
            s.disc(b, 12.0, rgba(c, 80), Stroke::new(2.0, rgb(c)));
        }
    }
}

// -- Ctrl+K ----------------------------------------------------------------------

/// Link Entities (`entity_linking.EntityLinkTool`): the source, and the
/// drag from it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct LinkTool {
    pub source: ObjectRef,
    pub dragging: bool,
}

impl App {
    /// Ctrl+K.
    pub(crate) fn begin_link(&mut self) {
        self.ui.link = None;
        self.ui.status = if self.playing() {
            "Leave Play mode to link entities."
        } else if let [source] = self.ed.selection[..] {
            self.stop_look();
            self.ui.link = Some(LinkTool {
                source,
                dragging: false,
            });
            "Drag to the destination and release. Esc cancels."
        } else {
            "Select one source entity, then press Ctrl+K."
        }
        .into();
    }

    /// The link tool over one view: where its source is on screen, and what
    /// is under a point. Whether the view's other gestures are to wait.
    pub(crate) fn link_over(
        &mut self,
        ui: &egui::Ui,
        rect: Rect,
        hovered: bool,
        at: impl Fn(&App, ObjectRef) -> Option<Pos2>,
        under: impl Fn(&mut App, Pos2) -> Option<ObjectRef>,
    ) -> bool {
        let Some(mut tool) = self.ui.link else {
            return false;
        };
        if place(&self.ed.world, tool.source).is_none() || self.playing() {
            self.ui.link = None;
            return false;
        }
        if !hovered {
            return true;
        }
        ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
        let (p, pressed, released, right) = ui.input(|i| {
            (
                i.pointer.latest_pos(),
                i.pointer.primary_pressed(),
                i.pointer.primary_released(),
                i.pointer.secondary_pressed(),
            )
        });
        if right {
            self.ui.link = None;
            return true;
        }
        let Some(p) = p else { return true };
        tool.dragging |= pressed;
        let target = under(self, p).filter(|o| *o != tool.source);
        if released && tool.dragging {
            self.ui.link = None;
            if let Some(target) = target {
                self.edit(fio_editor::Command::Link {
                    source: tool.source,
                    target,
                });
            }
            return true;
        }
        self.ui.link = Some(tool);
        let Some(a) = at(self, tool.source) else {
            return true;
        };
        let b = target.and_then(|t| at(self, t)).unwrap_or(p);
        let c = if target.is_some() {
            rgb([0x64, 0xdc, 0x78])
        } else {
            rgb([0xf0, 0x80, 0x00])
        };
        let mut out = Vec::new();
        crate::sheet2d::line(&mut out, rect, a, b, Pen::Dash(2.0), c);
        head(&mut out, b, b - a, 14.0, c);
        let say = "Link entities: drag to a destination · release to connect · Esc / right-click to cancel";
        crate::sheet2d::text(
            ui.ctx(),
            &mut out,
            rect.min + vec2(12.0, 44.0),
            say,
            9.0,
            false,
            c,
        );
        ui.painter_at(rect).extend(out);
        true
    }
}

/// Where a centre and radius put a dial's wedge: from `start`, by `sweep`
/// (radians, clockwise on screen).
pub(crate) fn wedge(centre: Pos2, r: f32, start: f32, sweep: f32) -> Vec<Pos2> {
    let n = ((sweep.abs().to_degrees() / 3.0) as usize).max(4);
    let mut out = vec![centre];
    out.extend((0..=n).map(|k| {
        let a = start + sweep * k as f32 / n as f32;
        pos2(centre.x + r * a.cos(), centre.y + r * a.sin())
    }));
    out
}

/// The wheel's turn this frame in notches (Qt's 120), away from the user
/// positive. Read as it came: Shift and Ctrl make other gestures of it.
pub(crate) fn wheel_notches(ui: &egui::Ui) -> f32 {
    ui.input(|i| {
        i.events
            .iter()
            .map(|e| match e {
                egui::Event::MouseWheel { unit, delta, .. } => {
                    let d = if delta.y == 0.0 { delta.x } else { delta.y };
                    match unit {
                        egui::MouseWheelUnit::Point => d / 50.0,
                        egui::MouseWheelUnit::Line => d,
                        egui::MouseWheelUnit::Page => d * 3.0,
                    }
                }
                _ => 0.0,
            })
            .sum()
    })
}

impl crate::ui::UiState {
    /// Half a second of hot pink for the brushes just made.
    pub(crate) fn flash_brushes(&mut self, made: &[ObjectRef]) {
        let brushes: Vec<Handle> = made
            .iter()
            .filter_map(|o| match o {
                ObjectRef::Brush(h) => Some(*h),
                ObjectRef::Thing(_) => None,
            })
            .collect();
        if !brushes.is_empty() {
            self.flash = Some((
                std::time::Instant::now() + std::time::Duration::from_millis(500),
                brushes,
            ));
        }
    }
}

type Span = [f64; 2];

/// `get_terrain_bounds()`: across x and z.
fn ground(t: &fio_sim::terrain::Terrain) -> [Span; 2] {
    let span = |lo: i64, hi: i64, o: f64| {
        [
            lo as f64 * t.chunk_size + o,
            (hi + 1) as f64 * t.chunk_size + o,
        ]
    };
    [
        span(t.min_chunk_x, t.max_chunk_x, t.offset_x),
        span(t.min_chunk_z, t.max_chunk_z, t.offset_z),
    ]
}

impl App {
    /// The cursor over a 2D view: what a press there would take.
    pub(crate) fn tool_cursor(
        &self,
        ui: &egui::Ui,
        view: ViewKind,
        at: Option<[f64; 2]>,
        zoom: f64,
    ) {
        use egui::CursorIcon as I;
        let handle = at.and_then(|p| {
            let t = self
                .terrain_handle_at(view, p, zoom)
                .map(|(a, b)| ((a as i8, b as i8), false));
            t.or_else(|| self.ed.handle_at_2d(view, p, zoom))
        });
        let icon = if self.ed.manip.clip.is_some() || self.ed.rotate_mode {
            I::Crosshair
        } else {
            match handle {
                Some((_, true)) => I::Grab,
                Some(((0, _), _)) => I::ResizeVertical,
                Some(((_, 0), _)) => I::ResizeHorizontal,
                Some(((a, b), _)) if (a == b) != view.y_up() => I::ResizeNwSe,
                Some(_) => I::ResizeNeSw,
                None if self.ui.tool == fio_editor::gesture::Tool::Brush
                    && self.ed.manip.mode == ComponentMode::Object =>
                {
                    I::Crosshair
                }
                None => return,
            }
        };
        ui.ctx().set_cursor_icon(icon);
    }

    /// Shift+click in the Top view with nothing under the cursor: the
    /// unlocked terrain there (`_terrain_at_point`).
    pub(crate) fn press_terrain_2d(
        &mut self,
        view: ViewKind,
        p: [f64; 2],
        shift: bool,
        zoom: f64,
    ) -> bool {
        if !shift
            || view != ViewKind::Top
            || self.owner.away()
            || self.scene.terrain.hidden
            || self.ed.hit_2d(view, p, zoom).is_some()
        {
            return false;
        }
        let Some(src) = self.scene.terrain.ground.source() else {
            return false;
        };
        let records = fio_sim::terrain::records(&self.ed.world);
        let mut hits = src.set.terrains.iter().enumerate().filter(|(i, t)| {
            let [x, z] = ground(t);
            t.enabled
                && records
                    .get(*i)
                    .is_some_and(|r| !fio_sim::terrain::edit::is_locked(r))
                && (x[0]..=x[1]).contains(&p[0])
                && (z[0]..=z[1]).contains(&p[1])
        });
        // One on top of others first.
        let first = hits.next();
        let Some((i, _)) = hits.filter(|h| h.1.stacked).last().or(first) else {
            return false;
        };
        self.select_terrain(i);
        true
    }

    /// The selected terrain, if its handles show, and its span along the
    /// view's axes: its bounds across the ground, its surface's lowest and
    /// highest point up Y.
    fn handled_terrain(&self, view: ViewKind) -> Option<(usize, [Span; 2])> {
        if !self.ui.terrain.selected
            || !self.ed.selection.is_empty()
            || self.playing()
            || self.owner.away()
        {
            return None;
        }
        let i = self.active_terrain().filter(|_| !self.terrain_locked())?;
        let src = self.scene.terrain.ground.source()?;
        let t = src
            .set
            .terrains
            .get(i)
            .filter(|t| t.rect() == t.authored_rect())?;
        let [x, z] = ground(t);
        let (a1, a2) = view.axes();
        let mut seen = self.ui.terrain_range.borrow_mut();
        let key = std::sync::Arc::as_ptr(&src.set) as usize;
        let mut span = |axis: usize| match axis {
            0 => x,
            2 => z,
            // Its surface is measured once, not every frame.
            _ => match *seen {
                Some((k, n, r)) if (k, n) == (key, i) => r,
                _ => {
                    let r = t.own_range();
                    *seen = Some((key, i, r));
                    r
                }
            },
        };
        Some((i, [span(a1), span(a2)]))
    }

    /// The handle of the selected terrain within 10 pixels of `p`.
    fn terrain_handle_at(&self, view: ViewKind, p: [f64; 2], zoom: f64) -> Option<(i32, i32)> {
        let (_, [u, v]) = self.handled_terrain(view)?;
        let on = |s: Span, side: i32| match side {
            -1 => s[0],
            0 => (s[0] + s[1]) / 2.0,
            _ => s[1],
        };
        let mut best: Option<(f64, (i32, i32))> = None;
        for side in (-1..=1)
            .flat_map(|a| (-1..=1).map(move |b| (a, b)))
            .filter(|s| *s != (0, 0))
        {
            let d = ((on(u, side.0) - p[0]).abs() + (on(v, side.1) - p[1]).abs()) * zoom;
            if d < 10.0 && best.is_none_or(|b| d < b.0) {
                best = Some((d, side));
            }
        }
        best.map(|b| b.1)
    }

    /// `draw_terrain_handles`: outline and handles; while one is dragged,
    /// the size.
    fn terrain_handles_2d(&self, s: &mut Sheet<'_>) {
        let Some((i, [u, v])) = self.handled_terrain(s.v.kind) else {
            return;
        };
        let (lo, hi) = ([u[0], v[0]], [u[1], v[1]]);
        let r = s.box_at(lo, hi);
        s.frame(r, Pen::Dash(1.0), rgb([255, 200, 80]));
        resize_handles(s, lo, hi, 8.0, Color32::WHITE, Color32::WHITE, false);
        if self.ui.terrain_pull.is_none() {
            return;
        }
        let Some(t) = self
            .scene
            .terrain
            .ground
            .source()
            .and_then(|g| g.set.terrains.get(i))
        else {
            return;
        };
        let [x, z] = ground(t).map(|s| s[1] - s[0]);
        let high = t.own_range();
        let cs = t.chunk_size;
        let text = format!(
            "{x} x {z}  ({} x {} chunks)  height {:.0}",
            (x / cs).round(),
            (z / cs).round(),
            high[1] - high[0]
        );
        let at = r.left_top() - vec2(0.0, 6.0);
        s.text(
            at + vec2(1.0, 1.0),
            &text,
            9.0,
            true,
            Color32::from_black_alpha(160),
        );
        s.text(at, &text, 9.0, true, rgb([255, 230, 160]));
    }

    /// A press on one of the selected terrain's handles, and the drag of
    /// it (`_begin_terrain_resize` and the rest); one undo step. True while
    /// the handle has the mouse.
    pub(crate) fn pull_terrain(
        &mut self,
        ui: &egui::Ui,
        view: ViewKind,
        at: Option<[f64; 2]>,
        pressed: bool,
        down: bool,
        zoom: f64,
    ) -> bool {
        if pressed && self.ui.terrain_pull.is_none() {
            let sides = at.and_then(|p| self.terrain_handle_at(view, p, zoom));
            let held = sides
                .zip(self.active_terrain())
                .and_then(|(sides, terrain)| {
                    let from = fio_sim::terrain::edit::Resizing::begin(&self.ed.world, terrain)?;
                    let run = ui.input(|i| i.time).to_bits() | 1;
                    Some(TerrainPull {
                        view,
                        terrain,
                        sides,
                        from,
                        run,
                        last: ([0; 4], None),
                    })
                });
            self.ui.terrain_pull = held;
            return self.ui.terrain_pull.is_some();
        }
        let Some(mut pull) = self.ui.terrain_pull.take_if(|p| p.view == view) else {
            return false;
        };
        if !down {
            return true;
        }
        if let Some(p) = at {
            let (a1, a2) = view.axes();
            let grid = self.ed.grid.snap.then_some(self.ed.grid.size as f64);
            let next = pull
                .from
                .aim([(a1, pull.sides.0, p[0]), (a2, pull.sides.1, p[1])], grid);
            // Only a new size is work.
            if next != pull.last {
                pull.last = next;
                let rec = pull.from.record(next.0, next.1);
                self.edit_terrain(pull.terrain, "Terrain Size", pull.run, |r| *r = rec);
            }
        }
        self.ui.terrain_pull = Some(pull);
        true
    }

    /// Esc: the terrain as it was. Whether one was being pulled.
    pub(crate) fn drop_terrain_pull(&mut self) -> bool {
        let Some(pull) = self.ui.terrain_pull.take() else {
            return false;
        };
        let was = pull.from.start().clone();
        self.edit_terrain(pull.terrain, "Terrain Size", pull.run, |r| *r = was);
        true
    }
}

/// A terrain's handle in hand.
pub(crate) struct TerrainPull {
    view: ViewKind,
    terrain: usize,
    sides: (i32, i32),
    from: fio_sim::terrain::edit::Resizing,
    run: u64,
    last: ([i64; 4], Option<(i32, f64)>),
}
