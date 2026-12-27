//! Navigation drawn in the views: nodes and links flat on the floor in the
//! 3D view, thicker the nearer they are, and plain discs and lines in the 2D
//! views; the spot a suggestion is about, a route being tested, and what is
//! being dragged. One drawing for both ([`Space`]).

use egui::{pos2, vec2, Color32, Mesh, Painter, Pos2, Rect, Shape, Stroke, Vec2};
use fio_editor::gizmo::Camera;
use fio_app::view2d::View2D;
use fio_editor::ViewKind;
use fio_math::DVec3;
use fio_nav::replay::Now;
use fio_nav::{turn, Foot, Kind, LinkKind, Tone, P3};

use crate::nav_ui::{Drag, GRAVITY, Line, Net, On, Pick, Shape as Look, Tool, NOTE, OFFER, PORTAL, TROUBLE};
use crate::sheet2d::{cut, head};
use crate::App;

/// How much is seen of nodes for other gravity than the one in front.
const ASIDE: f32 = 0.14;
const DARK: Color32 = Color32::from_rgb(0x0B, 0x0E, 0x13);
/// Over a 2D view, so that navigation stands out.
const DIM: Color32 = Color32::from_rgba_premultiplied(11, 14, 19, 140);
/// A node on the floor of the 3D view: its radius, and the narrowest and
/// widest it is drawn (points).
const NODE: f64 = 11.0;
const NODE_PX: [f32; 2] = [4.5, 46.0];
/// A link there.
const WIDE: f64 = 5.0;
const WIDE_PX: [f32; 2] = [2.0, 12.0];
/// How much is left of what is behind a wall.
const BEHIND: f32 = 0.22;

/// A view, as navigation is drawn in it.
#[derive(Clone, Copy)]
pub(crate) enum Space {
    Flat { view: View2D, kind: ViewKind, rect: Rect },
    Deep { cam: Camera, rect: Rect },
}

fn dv(p: P3) -> DVec3 {
    DVec3::from_array(p)
}

impl Space {
    pub fn rect(&self) -> Rect {
        match self {
            Space::Flat { rect, .. } | Space::Deep { rect, .. } => *rect,
        }
    }

    pub fn is_3d(&self) -> bool {
        matches!(self, Space::Deep { .. })
    }

    pub fn at(&self, p: P3) -> Option<Pos2> {
        match self {
            Space::Flat { view, kind, rect } => {
                let (a, b) = kind.axes();
                let c = rect.center();
                let s = view.to_screen([f64::from(c.x), f64::from(c.y)], [p[a], p[b]]);
                Some(pos2(s[0].clamp(-1e6, 1e6) as f32, s[1].clamp(-1e6, 1e6) as f32))
            }
            Space::Deep { cam, rect } => {
                let s = cam.project(dv(p)).filter(|_| self.depth(p) > 1.0)?;
                Some(rect.min + vec2(s[0].clamp(-1e6, 1e6) as f32, s[1].clamp(-1e6, 1e6) as f32))
            }
        }
    }

    fn depth(&self, p: P3) -> f64 {
        match self {
            Space::Flat { .. } => 1.0,
            Space::Deep { cam, .. } => (dv(p) - cam.pos).dot(cam.forward),
        }
    }

    /// Points a world unit takes at `p`.
    pub fn scale(&self, p: P3) -> f64 {
        match self {
            Space::Flat { view, .. } => view.zoom,
            Space::Deep { cam, .. } => 1.0 / cam.world_per_pixel(self.depth(p)),
        }
    }

    /// A world line's ends on screen, cut at the eye.
    pub fn ends(&self, a: P3, b: P3) -> Option<[(Pos2, P3); 2]> {
        const NEAR: f64 = 4.0;
        let (da, db) = (self.depth(a), self.depth(b));
        if da < NEAR && db < NEAR && self.is_3d() {
            return None;
        }
        let to = |p: P3, dp: f64, q: P3, dq: f64| -> P3 {
            if dp >= NEAR || !self.is_3d() {
                return p;
            }
            let t = (NEAR - dp) / (dq - dp);
            std::array::from_fn(|k| p[k] + (q[k] - p[k]) * t)
        };
        let (a, b) = (to(a, da, b, db), to(b, db, a, da));
        Some([(self.at(a)?, a), (self.at(b)?, b)])
    }

    fn wide(&self, p: P3) -> f32 {
        match self {
            Space::Flat { .. } => 2.5,
            Space::Deep { .. } => ((self.scale(p) * WIDE) as f32).clamp(WIDE_PX[0], WIDE_PX[1]),
        }
    }

    /// The outline of a node of `r` times the usual size, flat on what they
    /// stand on there who are `up` ([`turn::UPS`]).
    fn outline(&self, Foot { at: p, up }: Foot, look: Look, r: f32) -> Vec<Pos2> {
        let (n, turn) = match look {
            Look::Round => (20, 0.0),
            Look::Diamond => (4, 0.0),
            Look::Square => (4, std::f32::consts::FRAC_PI_4),
        };
        // (A square and a diamond as big as the disc look bigger to fill it.)
        let r = if look == Look::Round { r } else { r * 1.3 };
        let angle = |i: usize| turn + i as f32 / n as f32 * std::f32::consts::TAU;
        match self {
            Space::Flat { .. } => {
                let c = self.at(p).unwrap_or(Pos2::ZERO);
                (0..n).map(|i| c + Vec2::angled(angle(i)) * r * 5.0).collect()
            }
            Space::Deep { cam, .. } => {
                let s = self.scale(p);
                let radius = (NODE * s).clamp(f64::from(NODE_PX[0]), f64::from(NODE_PX[1])) / s * f64::from(r);
                // Never quite edge on.
                let own = turn::local(up, p);
                let to = dv(turn::local(up, (dv(p) - cam.pos).normalize_or_zero().to_array()));
                let lean = (0.3 - to.y.abs()).max(0.0);
                (0..n)
                    .filter_map(|i| {
                        let a = f64::from(angle(i));
                        let (x, z) = (a.cos() * radius, a.sin() * radius);
                        let away = x * to.x + z * to.z;
                        self.at(turn::world(up, [own[0] + x, own[1] + away * lean, own[2] + z]))
                    })
                    .collect()
            }
        }
    }
}

/// Shapes over a view.
struct Sheet<'a> {
    space: Space,
    p: &'a Painter,
}

fn faded(c: Color32, a: f32) -> Color32 {
    c.gamma_multiply(a)
}

impl Sheet<'_> {
    /// A link: thicker where it is nearer. `seen`: how plain each end is.
    fn way(&self, a: P3, b: P3, c: Color32, by: f32, dash: Option<[f32; 2]>, seen: [f32; 2]) {
        let Some([(pa, wa), (pb, wb)]) = self.space.ends(a, b) else { return };
        let r = self.space.rect();
        let Some([qa, qb]) = cut(pa, pb, r.expand(20.0)) else { return };
        let (da, db) = (self.space.wide(wa) * by, self.space.wide(wb) * by);
        let len = (pb - pa).length().max(1e-3);
        let at = |q: Pos2| (q - pa).length() / len;
        let wide = |q: Pos2| egui::lerp(da..=db, at(q));
        let plain = |q: Pos2| egui::lerp(seen[0]..=seen[1], at(q));
        if let Some([on, off]) = dash {
            let w = (wide(qa) + wide(qb)) * 0.5;
            let k = (w / 2.5).max(1.0);
            self.p.extend(Shape::dashed_line(&[qa, qb], Stroke::new(w, faded(c, plain(qa).min(plain(qb)))), on * k, off * k));
        } else if da.max(db) < 3.0 && seen == [1.0; 2] {
            self.p.line_segment([qa, qb], Stroke::new((da + db) * 0.5, c));
        } else {
            let side = (qb - qa).normalized().rot90();
            // Cut in short pieces, or one very near end stretches it all.
            let mut m = Mesh::default();
            let feather = 0.8;
            for (q, w, c) in [(qa, wide(qa) * 0.5, faded(c, plain(qa))), (qb, wide(qb) * 0.5, faded(c, plain(qb)))] {
                for (s, c) in [(-w - feather, Color32::TRANSPARENT), (-w, c), (w, c), (w + feather, Color32::TRANSPARENT)] {
                    m.colored_vertex(q + side * s, c);
                }
            }
            for i in 0..3u32 {
                m.add_triangle(i, i + 1, i + 4);
                m.add_triangle(i + 1, i + 4, i + 5);
            }
            self.p.add(Shape::mesh(m));
        }
    }

    fn dot(&self, at: Foot, look: Look, r: f32, fill: Color32, pen: Stroke) {
        let points = self.space.outline(at, look, r);
        if points.len() > 2 && points.iter().any(|p| self.space.rect().expand(30.0).contains(*p)) {
            self.p.add(Shape::convex_polygon(points, fill, pen));
        }
    }

    fn dashed_dot(&self, at: Foot, r: f32, c: Color32) {
        let mut points = self.space.outline(at, Look::Round, r);
        if let Some(first) = points.first().copied() {
            points.push(first);
        }
        self.p.extend(Shape::dashed_line(&points, Stroke::new(1.5, c), 3.0, 3.0));
    }

    /// A ball round a place, as its outline.
    fn bubble(&self, at: P3, r: f64, c: Color32, filled: bool) {
        let Some(p) = self.space.at(at) else { return };
        let off = |k: usize| {
            let mut to = at;
            to[k] += r;
            self.space.at(to).map_or(0.0, |q| (q - p).length())
        };
        let r = off(0).max(off(1)).max(off(2));
        // (One that is all round the view is no help.)
        let view = self.space.rect();
        if r < 4.0 || (self.space.is_3d() && r > view.width()) || !view.expand(r).contains(p) {
            return;
        }
        if filled {
            self.p.circle_filled(p, r, c.gamma_multiply(0.12));
        }
        self.p.circle_stroke(p, r, Stroke::new(1.0, c));
    }

    /// The head of the arrow of a one-way link, in its middle.
    fn arrow(&self, a: P3, b: P3, c: Color32) {
        let mid: P3 = std::array::from_fn(|k| (a[k] + b[k]) * 0.5);
        let (Some(pa), Some([(from, _), (to, _)])) = (self.space.at(mid), self.space.ends(mid, b)) else { return };
        if !self.space.rect().contains(pa) || (to - from).length() < 9.0 {
            return;
        }
        let size = (self.space.wide(mid) * 3.0 + 4.5).min(30.0);
        let d = (to - from).normalized();
        let mut out = Vec::new();
        head(&mut out, pa + d * (size * 0.6 + 1.5), d, size + 4.0, DARK);
        head(&mut out, pa + d * size * 0.5, d, size, c);
        self.p.extend(out);
    }

    /// The jump of a portal link: a bent dashed line with its arrow.
    fn jump(&self, a: P3, b: P3, both: bool, c: Color32) {
        let Some(arc) = jump_arc(&self.space, a, b) else { return };
        let (a, b) = (arc[0], arc[24]);
        let d = b - a;
        self.p.extend(Shape::dashed_line(&arc, Stroke::new(3.5, c), 8.0, 6.0));
        let mut out = Vec::new();
        head(&mut out, arc[13] + d.normalized() * 5.0, d, 13.0, c);
        if both {
            head(&mut out, arc[11] - d.normalized() * 5.0, -d, 13.0, c);
        }
        self.p.extend(out);
        for p in [a, b] {
            self.p.circle_stroke(p, 11.0, Stroke::new(2.0, c));
        }
    }

    fn rings(&self, at: P3, r: f32, c: Color32) {
        let Some(p) = self.space.at(at) else { return };
        self.p.circle_stroke(p, r, Stroke::new(2.5, c));
        self.p.circle_stroke(p, r + 6.0, Stroke::new(1.5, faded(c, 0.45)));
        self.p.circle_stroke(p, r + 12.0, Stroke::new(1.0, faded(c, 0.2)));
    }

    /// An upright box or rectangle's silhouette.
    fn face(&self, corners: &[P3], c: Color32, pen: f32) {
        let points: Option<Vec<Pos2>> = corners.iter().map(|p| self.space.at(*p)).collect();
        let Some(points) = points.map(hull).filter(|p| p.len() > 2) else { return };
        self.p.add(Shape::convex_polygon(points, faded(c, 0.16), Stroke::new(pen, c)));
    }
}

/// The convex hull of `p` (Andrew's monotone chain).
fn hull(mut p: Vec<Pos2>) -> Vec<Pos2> {
    p.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    p.dedup();
    if p.len() < 3 {
        return p;
    }
    let turn = |o: Pos2, a: Pos2, b: Pos2| (a.x - o.x) * (b.y - o.y) - (a.y - o.y) * (b.x - o.x);
    let half = |it: &mut dyn Iterator<Item = Pos2>| {
        let mut h: Vec<Pos2> = Vec::new();
        for q in it {
            while h.len() > 1 && turn(h[h.len() - 2], h[h.len() - 1], q) <= 0.0 {
                h.pop();
            }
            h.push(q);
        }
        h.pop();
        h
    };
    let mut lower = half(&mut p.iter().copied());
    lower.extend(half(&mut p.iter().rev().copied()));
    lower
}

pub(crate) fn tone(t: Tone) -> Color32 {
    match t {
        Tone::Offer => OFFER,
        Tone::Trouble => TROUBLE,
        Tone::Note => NOTE,
        Tone::Portal => PORTAL,
    }
}

/// A line's colour and how thick it is by how busy it is: from its mesh's
/// colour by yellow to red. One that keeps no count is as ever.
fn by_heat(c: Color32, heat: Option<f32>) -> (Color32, f32) {
    let Some(h) = heat.filter(|h| *h > 0.0) else { return (c, 1.0) };
    let (yellow, red) = (Color32::from_rgb(255, 214, 10), Color32::from_rgb(255, 48, 24));
    let to = |a: Color32, b: Color32, t: f32| a.lerp_to_gamma(b, t.clamp(0.0, 1.0));
    let c = if h < 0.5 { to(c, yellow, h * 2.0) } else { to(yellow, red, h * 2.0 - 1.0) };
    (c, 1.0 + 1.6 * h)
}

fn mid(a: P3, b: P3) -> P3 {
    std::array::from_fn(|k| (a[k] + b[k]) * 0.5)
}

/// What is being recorded, over the game: dots behind a wall are left out,
/// and what is new (`told`) is in yellow.
pub(crate) fn draw_recorded(p: &Painter, space: Space, net: &Net, hidden: &std::collections::HashSet<String>, told: Option<&fio_nav::record::Told>) {
    let s = Sheet { space, p };
    let seen = |i: usize| if hidden.contains(&net.dots[i].id) { 0.0 } else { 1.0 };
    for l in &net.lines {
        let (a, b) = net.ends(l);
        let see = [seen(l.a), seen(l.b)];
        if see == [0.0; 2] || l.kind == LinkKind::Portal {
            continue;
        }
        if told.is_some_and(|t| t.link == l.id) {
            s.way(a, b, OFFER, 1.0, Some([7.0, 6.0]), [1.0; 2]);
        } else {
            s.way(a, b, net.colour, 1.0, None, see);
        }
        if l.one_way {
            s.arrow(a, b, net.colour);
        }
    }
    for (i, d) in net.dots.iter().enumerate().filter(|(i, _)| seen(*i) > 0.0) {
        let new = told.is_some_and(|t| t.nodes.contains(&net.dots[i].id));
        s.dot(d.foot(), net.shape, 1.0, faded(net.colour, 0.85), if new { Stroke::new(3.0, OFFER) } else { Stroke::new(1.5, DARK) });
    }
}

/// Whole nets over the game, as the 3D view has them in the editor: what is
/// behind a wall is faint.
pub(crate) fn draw_shown<'a>(p: &Painter, space: Space, nets: &[&Net], hidden: &std::collections::HashSet<String>, portals: impl Iterator<Item = &'a [P3; 4]>) {
    let s = Sheet { space, p };
    for net in nets {
        let see = |i: usize| if hidden.contains(&net.dots[i].id) { BEHIND } else { 1.0 };
        for l in net.lines.iter().filter(|l| l.kind != LinkKind::Portal) {
            let (a, b) = net.ends(l);
            let seen = [see(l.a), see(l.b)];
            let (c, by) = by_heat(net.colour, l.heat);
            let c = if l.on { c } else { faded(c, 0.45) };
            s.way(a, b, c, by, net.dash(l), seen);
            if l.one_way || l.kind == LinkKind::Drop {
                s.arrow(a, b, faded(c, seen[0].min(seen[1])));
            }
        }
        for (i, d) in net.dots.iter().enumerate() {
            s.dot(d.foot(), net.shape, 1.0, faded(net.colour, if d.on { 0.95 } else { 0.35 } * see(i)), Stroke::new(1.5, faded(DARK, see(i))));
        }
    }
    for corners in portals {
        if let Some(mut points) = corners.iter().map(|c| s.space.at(*c)).collect::<Option<Vec<_>>>() {
            points.push(points[0]);
            p.add(Shape::line(points, Stroke::new(3.0, PORTAL)));
        }
    }
}

impl Net {
    /// How a link's line is broken: one that is off, or of those that fly.
    fn dash(&self, l: &Line) -> Option<[f32; 2]> {
        match l.kind {
            _ if !l.on => Some([2.0, 5.0]),
            _ if self.flies && self.shape == Look::Round => Some([8.0, 5.0]),
            _ => None,
        }
    }
}

impl App {
    /// Which of the 3D view's dots are behind something: a few looked at a
    /// frame, those longest left first.
    pub(crate) fn nav_look(&mut self, space: &Space, ctx: &egui::Context) {
        const EACH: usize = 40;
        let eye = self.cam.pos;
        let Space::Deep { rect, .. } = *space else { return };
        let nav = &self.ui.nav;
        let dots = nav.nets.iter().filter(|n| n.visible || nav.on.as_ref() == Some(&n.on)).flat_map(|n| &n.dots);
        let stale: Vec<(String, P3)> = (dots)
            .filter(|d| nav.unseen.get(&d.id).is_none_or(|(_, at)| *at != eye))
            .filter(|d| space.at(d.pos).is_some_and(|p| rect.contains(p)))
            .map(|d| (d.id.clone(), turn::above(d.up, d.pos, 4.0)))
            .collect();
        if stale.len() > EACH {
            ctx.request_repaint();
        }
        // Another each frame first, so that all have their turn while flying.
        let from = if stale.is_empty() { 0 } else { self.ui.nav.runs as usize * EACH % stale.len() };
        if stale.len() > EACH {
            self.ui.nav.runs += 1;
        }
        let o = DVec3::new(f64::from(eye[0]), f64::from(eye[1]), f64::from(eye[2]));
        for (id, pos) in stale.iter().cycle().skip(from).take(stale.len().min(EACH)) {
            let to = dv(*pos) - o;
            let far = to.length();
            let hit = self.surface_at(o, to / far.max(1e-6));
            let hidden = hit.is_some_and(|(p, _)| (p - o).length() < far - 10.0);
            self.ui.nav.unseen.insert(id.clone(), (hidden, eye));
        }
        self.ui.nav.unseen.retain(|_, (_, at)| *at == eye || !stale.is_empty());
    }

    /// Everything of navigation in one view.
    pub(crate) fn nav_draw(&mut self, painter: &Painter, space: Space) {
        let s = Sheet { space, p: painter };
        if !space.is_3d() {
            painter.rect_filled(space.rect(), 0.0, DIM);
        }
        self.nav_draw_gravity(&s);
        self.nav_draw_missed(&s);
        let nav = &self.ui.nav;
        let aside = |net: &Net, i: usize| nav.volumes && !net.flies && !nav.facing.has(net.dots[i].up);
        let plain = |net: &Net, i: usize| match space {
            // (It is there with other gravity than is looked at now.)
            _ if aside(net, i) => ASIDE,
            Space::Deep { .. } if nav.unseen.get(&net.dots[i].id).is_some_and(|u| u.0) => BEHIND,
            _ => 1.0,
        };
        let edited = nav.net();
        let others = nav.nets.iter().filter(|n| n.visible && edited.is_none_or(|e| e.on != n.on));
        let moved: Option<&[(String, P3)]> = match &nav.hold {
            Some(h) => match &h.drag {
                Drag::Dots { was, moved: true } => Some(was),
                _ => None,
            },
            None => None,
        };
        for net in others.chain(edited) {
            let mine = edited.is_some_and(|e| e.on == net.on);
            let chosen = |p: Pick| mine && nav.picked.contains(&p);
            for l in &net.lines {
                let (a, b) = net.ends(l);
                if l.kind == LinkKind::Portal {
                    if let Some(arc) = jump_arc(&space, a, b).filter(|_| chosen(Pick::Line(l.id.clone()))) {
                        painter.add(Shape::line(arc, Stroke::new(7.0, Color32::from_white_alpha(150))));
                    }
                    s.jump(a, b, !l.one_way, if l.on { PORTAL } else { faded(PORTAL, 0.4) });
                    continue;
                }
                let seen = [plain(net, l.a), plain(net, l.b)];
                let (c, by) = by_heat(net.colour, l.heat);
                let c = if l.on { c } else { faded(c, 0.45) };
                if chosen(Pick::Line(l.id.clone())) {
                    s.way(a, b, Color32::WHITE, if space.is_3d() { 1.9 } else { 3.2 }, None, [1.0; 2]);
                    s.way(a, b, c, if space.is_3d() { 1.0 } else { 1.6 }, None, [1.0; 2]);
                } else {
                    s.way(a, b, c, by, net.dash(l), seen);
                }
                if l.one_way || l.kind == LinkKind::Drop {
                    s.arrow(a, b, faded(c, seen[0].min(seen[1])));
                }
            }
            for (i, d) in net.dots.iter().enumerate() {
                let see = plain(net, i);
                // The open air round it: a bubble.
                if let Some((air, middle)) = d.air.filter(|_| mine) {
                    let own = chosen(Pick::Dot(d.id.clone()));
                    s.bubble(middle, air, faded(net.colour, if own { 0.9 } else { 0.3 } * see), own);
                }
                let fill = faded(net.colour, if d.on { 0.95 } else { 0.35 } * see);
                if chosen(Pick::Dot(d.id.clone())) {
                    s.dot(d.foot(), net.shape, 1.4, Color32::WHITE, Stroke::new(2.0, net.colour));
                } else if d.held {
                    s.dot(d.foot(), net.shape, 1.0, fill, Stroke::new(1.5, faded(DARK, see)));
                } else {
                    // It waits for gravity to turn.
                    s.dot(d.foot(), net.shape, 1.0, faded(net.colour, 0.2 * see), Stroke::NONE);
                    s.dashed_dot(d.foot(), 1.15, faded(GRAVITY, see));
                }
            }
            // A chosen link's ends, and its middle to bend it by.
            for l in net.lines.iter().filter(|l| chosen(Pick::Line(l.id.clone()))) {
                let (a, b) = net.ends(l);
                for p in [l.a, l.b].map(|i| net.dots[i].foot()) {
                    s.dot(p, net.shape, 1.4, net.colour, Stroke::new(1.5, Color32::WHITE));
                }
                if l.kind != LinkKind::Portal {
                    if let Some(p) = space.at(mid(a, b)) {
                        let q = [vec2(0.0, -8.5), vec2(8.5, 0.0), vec2(0.0, 8.5), vec2(-8.5, 0.0)].map(|v| p + v);
                        painter.add(Shape::convex_polygon(q.to_vec(), Color32::WHITE, Stroke::new(2.0, net.colour)));
                    }
                }
            }
        }
        self.nav_draw_portals(&s);
        // A dot in hand: a ghost where it was, and what it takes in.
        if let (Some(was), Some(net)) = (moved, edited) {
            for (i, (id, from)) in was.iter().enumerate() {
                let Some(d) = net.dot(id) else { continue };
                s.dashed_dot(Foot { at: *from, up: d.up }, 1.0, Color32::WHITE);
                if let (Some(a), Some(b)) = (space.at(*from), space.at(d.pos)) {
                    painter.extend(Shape::dashed_line(&[a, b], Stroke::new(1.5, Color32::WHITE), 3.0, 3.0));
                }
                if i == 0 {
                    if let Some(p) = space.at(d.pos) {
                        painter.circle_filled(p, 22.0, faded(net.colour, 0.15));
                        let round: Vec<Pos2> = (0..=40).map(|i| p + Vec2::angled(i as f32 / 40.0 * std::f32::consts::TAU) * 22.0).collect();
                        painter.extend(Shape::dashed_line(&round, Stroke::new(1.0, net.colour), 4.0, 3.0));
                    }
                }
            }
        }
        if let (Some(Drag::Link { from, to, over }), Some(net)) = (nav.hold.as_ref().map(|h| &h.drag), edited) {
            if let Some(d) = net.dot(from) {
                s.way(d.pos, *to, Color32::WHITE, if space.is_3d() { 0.5 } else { 1.2 }, Some([8.0, 6.0]), [1.0; 2]);
                let r = if over.is_some() { 1.5 } else { 1.0 };
                let there = net.foot_at(*to);
                s.dot(there, net.shape, r, faded(net.colour, 0.35), Stroke::NONE);
                s.dashed_dot(there, r * 1.15, Color32::WHITE);
            }
        }
        if let Some(h) = nav.hold.as_ref().filter(|h| matches!(h.drag, Drag::Box { .. })) {
            if let Drag::Box { from, .. } = h.drag {
                let now = painter.ctx().input(|i| i.pointer.latest_pos()).unwrap_or(from);
                if painter.clip_rect() == space.rect() && (now - from).length() > 3.0 && h.view == self.nav_view_of(&space) {
                    let r = Rect::from_two_pos(from, now);
                    painter.rect_filled(r, 0.0, Color32::from_white_alpha(14));
                    painter.rect_stroke(r, 0.0, Stroke::new(1.0, Color32::WHITE), egui::StrokeKind::Inside);
                }
            }
        }
        self.nav_draw_route(&s);
        self.nav_draw_scout(&s);
        self.nav_draw_told(&s);
    }

    /// Which way up somebody is at a place: as at the dot there.
    fn nav_foot_at(&self, at: P3) -> Foot {
        self.ui.nav.net().map_or(at.into(), |n| n.foot_at(at))
    }

    /// The gravity volumes: the side that is the floor in each, an arrow the
    /// way it pulls, and a fainter one each way that a wire may turn it.
    fn nav_draw_gravity(&self, s: &Sheet) {
        let nav = &self.ui.nav;
        let Some(scene) = nav.scene_now().filter(|_| nav.volumes) else { return };
        for t in scene.turnings() {
            let up = nav.gravity.iter().find(|g| g.0 == t.id).map_or(t.up(), |g| g.1);
            let size = [0, 1, 2].map(|k| t.hi[k] - t.lo[k]);
            let middle = mid(t.lo, t.hi);
            // Its floor, in the frame of whoever stands on it.
            let (a, b) = (turn::local(up, t.lo), turn::local(up, t.hi));
            let low = a[1].min(b[1]);
            let floor = [[a[0], a[2]], [b[0], a[2]], [b[0], b[2]], [a[0], b[2]]].map(|c| turn::world(up, [c[0], low, c[1]]));
            if let Some(points) = floor.iter().map(|p| s.space.at(*p)).collect::<Option<Vec<_>>>() {
                let edge = points.iter().chain(points.first()).copied().collect();
                s.p.add(Shape::convex_polygon(hull(points), faded(GRAVITY, 0.08), Stroke::NONE));
                s.p.add(Shape::line(edge, Stroke::new(1.5, faded(GRAVITY, 0.8))));
            }
            for (i, &way) in [up].iter().chain(t.ups.iter().filter(|u| **u != up)).enumerate() {
                let down = turn::UPS[usize::from(way)].map(|v| 0.0 - v);
                let deep: f64 = (0..3).map(|k| size[k] * down[k].abs()).sum();
                let long = (deep * 0.3).clamp(24.0, 160.0);
                let tip = [0, 1, 2].map(|k| middle[k] + down[k] * long);
                let c = faded(GRAVITY, if i == 0 { 1.0 } else { 0.4 });
                let (Some(p), Some(q)) = (s.space.at(middle), s.space.at(tip)) else { continue };
                if (q - p).length() < 5.0 {
                    // Straight at the one who looks, or away: a point or a cross.
                    let r = if i == 0 { 7.0 } else { 11.0 };
                    s.p.circle_stroke(p, r, Stroke::new(2.0, c));
                    let kind = match s.space {
                        Space::Flat { kind, .. } => kind,
                        Space::Deep { .. } => continue,
                    };
                    let away = if kind == ViewKind::Top { way == 0 } else { way % 2 == 0 };
                    if away {
                        for d in [vec2(4.0, 4.0), vec2(4.0, -4.0)] {
                            s.p.line_segment([p - d, p + d], Stroke::new(1.5, c));
                        }
                    } else {
                        s.p.circle_filled(p, 2.5, c);
                    }
                    continue;
                }
                let d = (q - p).normalized();
                s.p.line_segment([p, q], Stroke::new(if i == 0 { 3.0 } else { 2.0 }, c));
                let mut out = Vec::new();
                head(&mut out, q, d, 12.0, c);
                s.p.extend(out);
            }
            if let Some(p) = s.space.at(middle).filter(|p| s.space.rect().contains(*p)) {
                let word = crate::nav_edit::pull_word(up).to_lowercase();
                let mut say = format!("{} pulls {word}", t.name);
                if t.ups.len() > 1 {
                    say += ", can turn";
                }
                let f = egui::FontId::proportional(11.0);
                let g = s.p.layout_no_wrap(say, f, GRAVITY);
                let r = Rect::from_min_size(p + vec2(14.0, -g.size().y * 0.5), g.size());
                s.p.rect_filled(r.expand2(vec2(4.0, 2.0)), 3.0, faded(DARK, 0.7));
                s.p.galley(r.min, g, GRAVITY);
            }
        }
    }

    /// The scout on its way, and where it has been; and those that are back
    /// and are watched.
    fn nav_draw_scout(&self, s: &Sheet) {
        for (c, flies, now) in self.ui.nav.watch.scouts() {
            self.nav_draw_one(s, c, flies, now);
        }
        let Some(walk) = &self.ui.nav.scout else { return };
        let c = walk.colour;
        let (trail, all) = (walk.trail(), walk.seen());
        // (As many as can be told apart, spread over all there is.)
        for f in all.iter().step_by(all.len() / 1500 + 1) {
            if let Some(p) = s.space.at(f.at).filter(|p| s.space.rect().contains(*p)) {
                s.p.circle_filled(p, 1.5, faded(c, 0.55));
            }
        }
        for (i, w) in trail.windows(2).enumerate() {
            let see = (i + 1) as f32 / trail.len() as f32;
            if fio_nav::distance(w[0].at, w[1].at) < 200.0 {
                s.way(w[0].at, w[1].at, faded(c, see), if s.space.is_3d() { 0.8 } else { 1.0 }, None, [1.0; 2]);
            }
        }
        if let Some(&here) = trail.last() {
            // (The way it went last.)
            let before = trail.len().checked_sub(2).map_or(here.at, |i| trail[i].at);
            let went = turn::local(here.up, here.at);
            let was = turn::local(here.up, before);
            let far = (went[0] - was[0]).hypot(went[2] - was[2]);
            let faces = match far > 0.01 {
                true => [0, 1, 2].map(|k| (here.at[k] - before[k]) / far),
                false => [0.0; 3],
            };
            self.nav_draw_one(s, c, walk.flies, Now { foot: here, faces });
        }
    }

    /// One scout: a dot at its feet, an arrow the way it faces, and the
    /// monster it is; its sign over it where its picture is not there.
    fn nav_draw_one(&self, s: &Sheet, c: Color32, flies: bool, now: Now) {
        let Now { foot, faces } = now;
        let ahead = [0, 1, 2].map(|k| foot.at[k] + faces[k] * 48.0);
        if let (Some(p), Some(q)) = (s.space.at(foot.at), s.space.at(ahead)) {
            s.p.line_segment([p, q], Stroke::new(3.0, Color32::WHITE));
        }
        s.dot(foot, Look::Round, 1.8, c, Stroke::new(2.0, Color32::WHITE));
        if crate::nav_looks::draw(s.p, &s.space, &self.root, flies, now) {
            return;
        }
        if let Some(p) = s.space.at(turn::above(foot.up, foot.at, 64.0)) {
            s.p.circle(p, 13.0, faded(DARK, 0.85), Stroke::new(1.5, c));
            crate::nav_bar::icon(s.p, p, crate::nav_bar::Icon::Feet, Color32::WHITE);
        }
    }

    /// 0: the 3D view, else 1 and the 2D view's place.
    pub(crate) fn nav_view_of(&self, space: &Space) -> usize {
        match space {
            Space::Deep { .. } => 0,
            Space::Flat { kind, .. } => 1 + ViewKind::ALL.iter().position(|k| k == kind).unwrap_or(0),
        }
    }

    /// The portals a mesh's links go through, outlined, with the nodes beyond
    /// as they are seen through them.
    fn nav_draw_portals(&self, s: &Sheet) {
        let nav = &self.ui.nav;
        let (Some(net), Some(crate::nav_ui::On::Mesh(id))) = (nav.net(), &nav.on) else { return };
        if !s.space.is_3d() || !net.lines.iter().any(|l| l.kind == LinkKind::Portal) {
            return;
        }
        let doc = self.nav_doc();
        let Some(mesh) = doc.mesh(id) else { return };
        let portals = fio_nav::scene::portals_of(&self.ed.world);
        for l in &mesh.links {
            let Some(known) = fio_nav::scene::portal_link(&portals, l) else { continue };
            for id in [&known.from.0, &known.to.0] {
                if let Some(p) = portals.iter().find(|p| p.id == *id) {
                    let c = if known.open { PORTAL } else { faded(PORTAL, 0.4) };
                    if let Some(points) = portal_corners(p).iter().map(|c| s.space.at(*c)).collect::<Option<Vec<_>>>() {
                        let mut points = points;
                        points.push(points[0]);
                        s.p.add(Shape::line(points, Stroke::new(3.0, c)));
                    }
                }
            }
        }
    }

    fn nav_draw_route(&self, s: &Sheet) {
        let nav = &self.ui.nav;
        const ROUTE: Color32 = Color32::WHITE;
        if let Some(Some(r)) = &nav.route {
            for (i, w) in r.points.windows(2).enumerate() {
                // (Into a portal and out of its partner is no line.)
                let link = i.checked_sub(1).and_then(|i| r.links.get(i));
                let jump = link.is_some_and(|l| nav.net().and_then(|n| n.line(l)).is_some_and(|l| l.kind == LinkKind::Portal));
                if !jump {
                    s.way(w[0], w[1], ROUTE, 1.7, None, [1.0; 2]);
                    s.arrow(w[0], w[1], ROUTE);
                }
            }
        }
        for (i, p) in nav.ends.iter().enumerate() {
            s.dot(*p, Look::Round, 1.7, if i == 0 { Color32::from_rgb(0x2E, 0x7D, 0x32) } else { Color32::from_rgb(0xE8, 0x7A, 0) }, Stroke::new(2.0, ROUTE));
        }
    }

    /// The place the suggestion is about.
    /// The floors the last scout did not get to, hatched red: those of the
    /// mesh that is edited; the one that is pointed at stands out.
    fn nav_draw_missed(&self, s: &Sheet) {
        let nav = &self.ui.nav;
        let Some(On::Mesh(id)) = &nav.on else { return };
        let Some((_, all)) = nav.missed.iter().find(|m| m.0 == *id) else { return };
        let told = self.nav_told().filter(|t| t.kind == Kind::Missed).map(|t| t.at);
        // (Only what the list has: there may be nodes by now.)
        let listed = |m: &fio_nav::Missed| nav.advice.iter().any(|a| a.kind == Kind::Missed && a.at == m.at);
        for m in all.iter().filter(|m| m.matters && listed(m)) {
            let own = told == Some(m.at);
            let c = faded(tone(Tone::Trouble), if own { 0.45 } else { 0.2 });
            let g = fio_nav::missed::SQUARE * 0.5;
            for q in &m.squares {
                let y = q[1] + 1.0;
                let corners = [[q[0] - g, y, q[2] - g], [q[0] + g, y, q[2] - g], [q[0] + g, y, q[2] + g], [q[0] - g, y, q[2] + g]];
                let Some(points) = corners.iter().map(|p| s.space.at(*p)).collect::<Option<Vec<_>>>() else { continue };
                let Some(rect) = Some(Rect::from_points(&points)).filter(|r| s.space.rect().intersects(*r)) else { continue };
                if rect.width() < 1.0 || rect.height() < 1.0 {
                    s.p.line_segment([rect.min, rect.max], Stroke::new(2.0, c));
                } else {
                    s.p.add(Shape::convex_polygon(points, c, Stroke::NONE));
                }
            }
        }
    }

    fn nav_draw_told(&self, s: &Sheet) {
        let Some(t) = self.nav_told() else { return };
        let c = tone(t.tone);
        if let Some((a, b)) = t.line {
            if t.tone == Tone::Portal {
                s.jump(a, b, true, c);
            } else {
                s.way(a, b, c, if s.space.is_3d() { 0.6 } else { 1.2 }, Some([7.0, 6.0]), [1.0; 2]);
            }
        }
        if !s.space.is_3d() {
            s.rings(t.at, if t.tone == Tone::Trouble { 8.0 } else { 17.0 }, c);
            return;
        }
        let w = &self.ed.world;
        let solid = self.ui.nav.scene_now().and_then(|m| m.solid(&t.object).map(|d| (d.lo, d.hi)));
        if let Some((lo, hi)) = solid {
            let corners: Vec<P3> = (0..8).map(|i| std::array::from_fn(|k| if i >> k & 1 == 0 { lo[k] } else { hi[k] })).collect();
            s.face(&corners, c, 2.5);
        } else if let Some(p) = fio_nav::scene::portals_of(w).iter().find(|p| !t.object.is_empty() && p.id == t.object) {
            s.face(&portal_corners(p), c, 3.0);
        } else if let Some((lo, hi)) = t.gap {
            let corners = [lo, [hi[0], lo[1], hi[2]], hi, [lo[0], hi[1], lo[2]]];
            s.face(&corners, c, 2.5);
        }
        if t.tone == Tone::Trouble || (t.object.is_empty() && t.gap.is_none()) {
            s.dot(self.nav_foot_at(t.at), Look::Round, 2.4, faded(c, 0.35), Stroke::new(2.0, c));
        }
        // The nodes it would join.
        if let Some((a, b)) = t.line {
            for p in [a, b] {
                s.dashed_dot(self.nav_foot_at(p), 1.5, Color32::WHITE);
            }
        }
    }
}

/// The four corners of a portal's opening.
pub(crate) fn portal_corners(p: &fio_nav::scene::Portal) -> [P3; 4] {
    let n = dv(p.normal);
    let side = if n.y.abs() > 0.99 { DVec3::X } else { DVec3::Y.cross(n).normalize_or_zero() };
    let up = n.cross(side).normalize_or_zero();
    let (w, h) = (side * p.width * 0.5, up * p.height * 0.5);
    let c = dv(p.pos);
    [c - w - h, c + w - h, c + w + h, c - w + h].map(|v| v.to_array())
}

/// The bow a portal link is drawn as in a 2D view, in 25 points. (The 3D view
/// has the portals themselves.)
fn jump_arc(space: &Space, a: P3, b: P3) -> Option<Vec<Pos2>> {
    let (a, b) = (space.at(a)?, space.at(b).filter(|_| !space.is_3d())?);
    let d = b - a;
    Some((0..=24).map(|i| i as f32 / 24.0).map(|t| a + d * t - d.rot90() * (0.72 * t * (1.0 - t))).collect())
}

/// Where a pick is on screen, and what is there: the nearest dot under `at`,
/// else a line.
pub(crate) fn under(net: &Net, space: &Space, at: Pos2) -> Option<Pick> {
    const REACH: f32 = 6.0;
    let far = |p: Pos2| (p - at).length();
    let dots = net.dots.iter().filter_map(|d| {
        let p = space.at(d.pos)?;
        let reach = match space {
            Space::Flat { .. } => 10.0,
            Space::Deep { .. } => ((NODE * space.scale(d.pos)) as f32).clamp(9.0, NODE_PX[1]),
        };
        Some((far(p), d)).filter(|(f, _)| *f <= reach)
    });
    if let Some((_, d)) = dots.min_by(|a, b| a.0.total_cmp(&b.0)) {
        return Some(Pick::Dot(d.id.clone()));
    }
    let lines = net.lines.iter().filter_map(|l| {
        let (a, b) = net.ends(l);
        let to = |pa: Pos2, pb: Pos2| {
            let d = pb - pa;
            let t = ((at - pa).dot(d) / d.length_sq().max(1e-6)).clamp(0.0, 1.0);
            far(pa + d * t)
        };
        let off = if l.kind == LinkKind::Portal {
            jump_arc(space, a, b)?.windows(2).map(|w| to(w[0], w[1])).min_by(f32::total_cmp)?
        } else {
            let [(pa, _), (pb, _)] = space.ends(a, b)?;
            to(pa, pb)
        };
        Some((off, l)).filter(|(f, _)| *f <= REACH)
    });
    lines.min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, l)| Pick::Line(l.id.clone()))
}

/// Whether the handle in the middle of a link is under `at`.
pub(crate) fn middle_under(net: &Net, line: &str, space: &Space, at: Pos2) -> bool {
    let Some(l) = net.line(line).filter(|l| l.kind != LinkKind::Portal) else { return false };
    let (a, b) = net.ends(l);
    space.at(mid(a, b)).is_some_and(|p| (p - at).length() <= 11.0)
}

/// The tip shown with a tool in hand.
///
/// `volumes`: the map has gravity volumes.
pub(crate) fn tip(tool: Tool, path: bool, ends: usize, volumes: bool) -> Option<(&'static str, &'static str)> {
    match (tool, path) {
        (Tool::AddNode, false) if volumes => Some(("Add node:", "press on the floor; in a gravity volume that is the side its arrow points to, be it a wall or the ceiling. On a link, the node goes into it.")),
        (Tool::TestRoute, _) if volumes && ends == 0 => Some(("Test route:", "press where it starts. Gravity in the bar has the volumes turned or not.")),
        (Tool::AddLink, false) => Some(("Add link:", "drag from a node. Let go on empty floor to make a new node there.")),
        (Tool::AddLink, true) => Some(("Add link:", "drag from a stop to the one it leads to. Let go on empty floor to make a new stop there.")),
        (Tool::AddNode, false) => Some(("Add node:", "press on the floor. On a link, the node goes into it.")),
        (Tool::AddNode, true) => Some(("Add stop:", "press where the way goes on to. On a leg, the stop goes into it.")),
        (Tool::TestRoute, _) if ends == 0 => Some(("Test route:", "press where it starts.")),
        (Tool::TestRoute, _) if ends == 1 => Some(("Test route:", "press where it is to go.")),
        (Tool::TestRoute, _) => Some(("Test route:", "the white line is the way. Press again for another.")),
        (Tool::Select, false) => Some(("Select:", "click a node or link, or drag a box. Drag a node to move it, the middle of a chosen link to bend it.")),
        (Tool::Select, true) => Some(("Select:", "click a stop or leg. Drag a stop to move it, the middle of a chosen leg to bend it.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hull_goes_round_the_outside() {
        let p = [(0.0, 0.0), (4.0, 0.0), (2.0, 1.0), (4.0, 4.0), (0.0, 4.0), (0.0, 0.0)];
        let h = hull(p.iter().map(|p| pos2(p.0, p.1)).collect());
        assert_eq!(h, [pos2(0.0, 0.0), pos2(4.0, 0.0), pos2(4.0, 4.0), pos2(0.0, 4.0)]);
    }

    #[test]
    fn the_nearest_dot_is_taken_before_a_line() {
        let ids = &mut fio_format::ids::OsUuids;
        let mut m = fio_nav::Navigation::default().meshes.remove(0);
        let (a, b) = (m.add_node([0.0, 0.0, 0.0], ids), m.add_node([100.0, 0.0, 0.0], ids));
        let l = m.add_link(&a, &b, ids).unwrap();
        let net = crate::nav_ui::mesh_net(&m);
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 400.0));
        let mut view = View2D::new(ViewKind::Top);
        (view.center, view.zoom) = ([50.0, 0.0], 2.0);
        let space = Space::Flat { view, kind: ViewKind::Top, rect };
        let at = space.at([0.0, 0.0, 0.0]).unwrap();
        assert_eq!(under(&net, &space, at + vec2(6.0, 0.0)), Some(Pick::Dot(a)));
        let half = space.at([50.0, 0.0, 0.0]).unwrap();
        assert_eq!(under(&net, &space, half + vec2(0.0, 4.0)), Some(Pick::Line(l.clone())));
        assert!(middle_under(&net, &l, &space, half));
        assert_eq!(under(&net, &space, half + vec2(0.0, 40.0)), None);
        // One through a portal is where its bow is, and not straight between.
        m.links[0].kind = LinkKind::Portal;
        let net = crate::nav_ui::mesh_net(&m);
        let bow = jump_arc(&space, [0.0; 3], [100.0, 0.0, 0.0]).unwrap()[12];
        assert_eq!(under(&net, &space, bow), Some(Pick::Line(l)));
        assert_eq!(under(&net, &space, half), None);
    }
}
