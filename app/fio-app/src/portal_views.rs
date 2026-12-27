//! What the 3D view shows of the portals in Play, GPU-free: their render
//! rows (`engine/entity_table.py`'s `portal_*` columns), which views are
//! drawn and from where (`engine/renderer/core/visibility.py`: the candidate
//! slots, the distance fade, the virtual camera, the screen rectangle; the
//! two renderers' `portals.py`: the views, their budget, the straddle).
//!
//! The renderer (`gfx.rs`, `portal_gfx.rs`) draws each view this plans into
//! its own target with the destination portal's plane as the near plane
//! (an oblique projection, `Camera::clip`), then lays it over the aperture.

use fio_json::Value;
use fio_physics::portal_holes::Basis;
use fio_sim::play_camera::Body;
use fio_sim::portals as sim;
use fio_world::World;

type P3 = [f64; 3];

/// `PortalsMixin.MAX_PORTALS`: apertures drawn a frame.
pub const MAX_PORTALS: usize = 4;
/// `VisibilityMixin.PORTAL_RENDER_DISTANCE`: the fade distance of a portal
/// that has none.
pub const RENDER_DISTANCE: f64 = 2048.0;
/// `PORTAL_FADE_BAND`: the share of the fade distance the view fades over.
pub const FADE_BAND: f64 = 0.25;
/// `PORTAL_NEAR_STRADDLE`: an eye this close to the aperture's plane, inside
/// it, sees the view over the whole screen.
pub const NEAR_STRADDLE: f64 = 0.05;
/// So near is on it: no more than the rounding of a step through it.
const ON_THE_PLANE: f64 = 0.001;
/// `_calculate_oblique_projection`'s nudge of the clip plane into the wall.
pub const CLIP_NUDGE: f64 = 0.05;
/// `entity_table.PORTAL_DIRECTION_*`.
pub const DIRECTION_FORWARD: u8 = 1;
pub const DIRECTION_REVERSE: u8 = 2;
pub const DIRECTION_BOTH: u8 = 3;
/// `entity_table.SHIMMER_FEATHER`, `SHIMMER_RIM`.
pub const SHIMMER_FEATHER: u8 = 1;
pub const SHIMMER_RIM: u8 = 2;

/// One portal as the renderer reads it (`portal_*` columns of its slot).
#[derive(Clone, Debug, PartialEq)]
pub struct PortalRow {
    /// Its thing slot.
    pub slot: u32,
    pub pos: P3,
    /// Right, up, normal (`basis_from_rotation`).
    pub basis: Basis,
    /// `portal_width_height`, at least 16 each.
    pub width: f64,
    pub height: f64,
    /// `portal_target_slot`: the partner's index in the rows.
    pub target: Option<usize>,
    pub active: bool,
    /// `portal_fade`: the thing's `_fade_alpha`, 0..1.
    pub fade: f64,
    /// `portal_fade_distance`, at least 64.
    pub fade_distance: f64,
    /// `portal_direction`: [`DIRECTION_FORWARD`], ... (0 for none).
    pub direction: u8,
    /// `portal_color`, 0..1.
    pub color: [f32; 3],
    pub show_rim: bool,
    /// `portal_shimmer`: 0 off, [`SHIMMER_FEATHER`], [`SHIMMER_RIM`].
    pub shimmer: u8,
    pub shimmer_pulse: bool,
    /// `portal_glasses`: looked straight into, it shows the player as a
    /// mirror does.
    pub glasses: bool,
    /// How strongly its rim lights what is about it, and the light of the
    /// place it shows shines out of it (`portal_lights`); 0: not at all.
    pub rim_light: f64,
    pub light_through: f64,
    /// How far each goes; 0: by the portal's size.
    pub rim_reach: f64,
    pub through_reach: f64,
    /// A door of light, if it is one.
    pub glare: Option<Glare>,
}

/// A door of light: a portal that is its Rim Colour and nothing else from
/// afar, and shines so into the room (`portal_lights`). Whoever comes near
/// gets used to it and sees through.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glare {
    /// How bright it is; 1: by itself.
    pub level: f64,
    /// From this near on one sees through, from this far on nothing but
    /// light.
    pub clear: f64,
    pub blind: f64,
    /// How much of the light stays before the eyes from near, 0..1.
    pub left: f64,
}

impl Glare {
    fn read(p: &fio_json::Map) -> Option<Glare> {
        if !bool_property(p.get("glare"), false) {
            return None;
        }
        let number =
            |key, otherwise, most| at_most(float_property(p.get(key), otherwise), most, otherwise);
        let clear = number("glare_clear", GLARE_CLEAR, 8192.0);
        Some(Glare {
            level: number("glare_strength", 1.0, 8.0),
            clear,
            blind: number("glare_blind", GLARE_BLIND, 8192.0).max(clear + 1.0),
            left: number("glare_left", 0.0, 1.0),
        })
    }

    /// How much of the light an eye has before it that is `d` off: 0..1.
    pub fn at(&self, d: f64) -> f64 {
        let t = ((d - self.clear) / (self.blind - self.clear)).clamp(0.0, 1.0);
        // (Going through it, it goes: the other side has none of it.)
        let left = self.left * (d / 96.0).clamp(0.0, 1.0);
        left + (1.0 - left) * t * t * (3.0 - 2.0 * t)
    }
}

/// `glare_clear` and `glare_blind` unless set.
pub const GLARE_CLEAR: f64 = 130.0;
pub const GLARE_BLIND: f64 = 520.0;

/// What a portal's row has of its thing's properties, and the thing (with its
/// revision) it was read of.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    of: (fio_world::Handle, u32),
    fade_distance: f64,
    direction: u8,
    color: [f32; 3],
    show_rim: bool,
    shimmer: u8,
    shimmer_pulse: bool,
    glasses: bool,
    rim_light: f64,
    light_through: f64,
    rim_reach: f64,
    through_reach: f64,
    glare: Option<Glare>,
}

impl Look {
    fn read(of: (fio_world::Handle, u32), p: &fio_json::Map) -> Look {
        Look {
            of,
            fade_distance: float_property(p.get("fade_distance"), 2048.0).max(64.0),
            direction: direction_code(p.get("portal_direction")),
            color: colour_of(p.get("color")),
            show_rim: bool_property(p.get("show_rim"), true),
            shimmer: shimmer_of(p.get("shimmer")),
            shimmer_pulse: bool_property(p.get("shimmer_pulse"), true),
            glasses: bool_property(p.get("glasses"), false),
            rim_light: strength_of(p, "rim_light", "rim_light_strength"),
            light_through: strength_of(p, "light_through", "light_through_strength"),
            rim_reach: at_most(float_property(p.get("rim_light_reach"), 0.0), 8192.0, 0.0),
            through_reach: at_most(
                float_property(p.get("light_through_reach"), 0.0),
                8192.0,
                0.0,
            ),
            glare: Glare::read(p),
        }
    }
}

impl PortalRow {
    /// `_portal_slot_corners(table, slot)` (inset 0): round the aperture
    /// from (-right, -up).
    pub fn corners(&self) -> [P3; 4] {
        sim::corners(self.pos, &self.basis, self.width, self.height)
    }

    /// `_portal_slot_contains`.
    pub fn contains(&self, p: P3) -> bool {
        sim::contains_point(self.pos, &self.basis, self.width, self.height, p, 0.0)
    }

    /// `_portal_reach`: its fade distance, or [`RENDER_DISTANCE`].
    pub fn reach(&self) -> f64 {
        if self.fade_distance > 0.0 {
            self.fade_distance
        } else {
            RENDER_DISTANCE
        }
    }
}

/// `_bool_property(value, default)`.
fn bool_property(v: Option<&Value>, default: bool) -> bool {
    match v {
        None | Some(Value::Null) => default,
        Some(Value::Str(s)) => !matches!(s.trim().to_lowercase().as_str(), "false" | "0" | "no"),
        Some(v) => v.truthy(),
    }
}

/// `_float_property(value, default)`.
fn float_property(v: Option<&Value>, default: f64) -> f64 {
    match v {
        Some(Value::Str(s)) => s.trim().parse().unwrap_or(default),
        Some(Value::Bool(b)) => *b as u8 as f64,
        Some(v) => v.as_f64().unwrap_or(default),
        None => default,
    }
}

/// The strength in `key` of a light that is on by `on` (off by default, and
/// then 0).
fn strength_of(p: &fio_json::Map, on: &str, key: &str) -> f64 {
    if !bool_property(p.get(on), false) {
        return 0.0;
    }
    at_most(float_property(p.get(key), 1.0), 8.0, 1.0)
}

/// `v` from 0 to `most`, or `otherwise` when it is no number.
fn at_most(v: f64, most: f64, otherwise: f64) -> f64 {
    if v.is_finite() {
        v.clamp(0.0, most)
    } else {
        otherwise
    }
}

/// `_portal_direction_code`: `str(value or 'both')`, trimmed, lower case.
fn direction_code(v: Option<&Value>) -> u8 {
    let s = match v {
        Some(Value::Str(s)) if !s.is_empty() => s.trim().to_lowercase(),
        Some(v) if v.truthy() => String::new(),
        _ => "both".to_string(),
    };
    match s.as_str() {
        "forward" => DIRECTION_FORWARD,
        "reverse" => DIRECTION_REVERSE,
        "both" => DIRECTION_BOTH,
        _ => 0,
    }
}

/// `shimmer_of(props)`.
fn shimmer_of(v: Option<&Value>) -> u8 {
    match v {
        None => SHIMMER_FEATHER,
        Some(Value::Str(s)) => match s.trim().to_lowercase().as_str() {
            "feather" => SHIMMER_FEATHER,
            "rim" => SHIMMER_RIM,
            _ => 0,
        },
        Some(Value::Bool(true)) => SHIMMER_FEATHER,
        Some(_) => 0,
    }
}

/// The `color` property as `portal_color`: `[r, g, b] / 255` clipped to
/// 0..1, white when it is not three numbers.
fn colour_of(v: Option<&Value>) -> [f32; 3] {
    let white = [1.0; 3];
    let Some(Value::Array(a)) = v else {
        return white;
    };
    if a.len() < 3 {
        return white;
    }
    let mut out = [0.0f32; 3];
    for (o, c) in out.iter_mut().zip(a.iter()) {
        let Some(f) = float_like(c) else { return white };
        *o = ((f as f32) / 255.0).clamp(0.0, 1.0);
    }
    out
}

fn float_like(v: &Value) -> Option<f64> {
    match v {
        Value::Str(s) => s.trim().parse().ok(),
        Value::Bool(b) => Some(*b as u8 as f64),
        v => v.as_f64(),
    }
}

/// The render rows of Play's portals, in the runtime's order (the things'
/// order): position, frame, size, partner, active state and fade from the
/// runtime ([`sim::Portals`]), the look from the thing's properties as
/// `EntityTable._resolve_row` reads them.
/// `looks`: what the last call read of the things, read again only for those
/// written since.
pub fn rows_of(
    world: &World,
    portals: &sim::Portals,
    motion: Option<&fio_sim::motion::Motion>,
    looks: &mut Vec<Look>,
    out: &mut Vec<PortalRow>,
) {
    fio_prof::tally::rows(portals.rows.len());
    out.clear();
    looks.truncate(portals.rows.len());
    let t = &world.things;
    // A portal just deleted has no row here, and its partner no way through:
    // `target` counts the runtime's rows, those after it are one further on.
    let gone = |i: usize| {
        portals
            .rows
            .get(i)
            .is_none_or(|r| t.row(r.handle).is_none())
    };
    let before = |i: usize| {
        portals.rows[..i]
            .iter()
            .filter(|r| t.row(r.handle).is_none())
            .count()
    };
    for (i, r) in portals.rows.iter().enumerate() {
        let Some(row) = t.row(r.handle) else { continue };
        let of = (r.handle, t.revision[row]);
        if looks.get(i).is_none_or(|l| l.of != of) {
            looks.truncate(i);
            looks.resize(i + 1, Look::read(of, &t.props[row]));
        }
        let look = looks[i];
        // (One on a mover goes with it.)
        let (pos, basis) = match motion.and_then(|m| m.thing(r.handle)) {
            Some(d) => (d.at, r.basis.map(|v| d.turned(v))),
            None => (r.pos, r.basis),
        };
        out.push(PortalRow {
            slot: r.handle.slot,
            pos,
            basis,
            width: r.width.max(16.0),
            height: r.height.max(16.0),
            target: r
                .target
                .map(|i| i as usize)
                .filter(|&i| !gone(i))
                .map(|i| i - before(i)),
            active: r.active,
            fade: r.fade_alpha.clamp(0.0, 1.0),
            fade_distance: look.fade_distance,
            direction: look.direction,
            color: look.color,
            show_rim: look.show_rim,
            shimmer: look.shimmer,
            shimmer_pulse: look.shimmer_pulse,
            glasses: look.glasses,
            rim_light: look.rim_light,
            light_through: look.light_through,
            rim_reach: look.rim_reach,
            through_reach: look.through_reach,
            glare: look.glare,
        });
    }
}

fn dist2(a: P3, b: P3) -> f64 {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)
}

/// `_portal_candidate_slots`: linked portals that are open or still fading,
/// within their fade distance of `eye`.
pub fn candidates(rows: &[PortalRow], eye: P3) -> Vec<usize> {
    (0..rows.len())
        .filter(|&i| {
            let r = &rows[i];
            r.target.is_some()
                && (r.active || r.fade > 0.01)
                && dist2(r.pos, eye) < r.reach() * r.reach()
        })
        .collect()
}

/// `_portal_distance_fade`: 1 near the portal, falling (smoothstep) to 0 at
/// its fade distance over the last [`FADE_BAND`] of it.
pub fn distance_fade(row: &PortalRow, eye: P3) -> f64 {
    let reach = row.reach();
    let d = dist2(row.pos, eye).sqrt();
    let start = reach * (1.0 - FADE_BAND);
    if d <= start {
        return 1.0;
    }
    let t = ((d - start) / (reach - start).max(1e-6)).min(1.0);
    1.0 - t * t * (3.0 - 2.0 * t)
}

/// `_draw_portal_views`' list: (aperture, destination) of every candidate
/// as its direction allows, each pair once, in order.
pub fn view_pairs(rows: &[PortalRow], candidates: &[usize]) -> Vec<(usize, usize)> {
    let mut views: Vec<(usize, usize)> = Vec::new();
    let mut add = |v: (usize, usize)| {
        if !views.contains(&v) {
            views.push(v);
        }
    };
    for &a in candidates {
        let Some(b) = rows[a].target else { continue };
        let d = rows[a].direction;
        if d == DIRECTION_FORWARD || d == DIRECTION_BOTH {
            add((a, b));
        }
        if d == DIRECTION_REVERSE || d == DIRECTION_BOTH {
            add((b, a));
        }
    }
    views
}

/// Where a view through aperture `a` out of `b` is seen from:
/// `_portal_build_virtual_view` -- the eye, its forward and up carried
/// through the pair (`map_point`, `map_direction`), normalised.
pub fn virtual_eye(
    rows: &[PortalRow],
    a: usize,
    b: usize,
    eye: P3,
    forward: P3,
    up: P3,
) -> (P3, P3, P3) {
    let (ra, rb) = (&rows[a], &rows[b]);
    let pos = sim::map_point(ra.pos, &ra.basis, rb.pos, &rb.basis, eye);
    let norm = |v: P3| {
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-12);
        [v[0] / l, v[1] / l, v[2] / l]
    };
    let f = norm(sim::map_direction(&ra.basis, &rb.basis, forward));
    let u = norm(sim::map_direction(&ra.basis, &rb.basis, up));
    (pos, f, u)
}

/// The views of [`view_pairs`] that may be drawn, by eye alone: what each
/// would see is worked out before it is known which are on the screen.
pub fn eyes(rows: &[PortalRow], eye: P3) -> Vec<((usize, usize), P3)> {
    view_pairs(rows, &candidates(rows, eye))
        .into_iter()
        .filter(|&(a, _)| rows[a].fade * distance_fade(&rows[a], eye) > 0.001)
        .take(2 * MAX_PORTALS)
        .map(|(a, b)| {
            let (ra, rb) = (&rows[a], &rows[b]);
            let from = sim::map_point(ra.pos, &ra.basis, rb.pos, &rb.basis, eye);
            ((a, b), from)
        })
        .collect()
}

/// `_portal_mirror_point` for a whole body: the player reflected in
/// aperture `a` and carried out of `b`, facing back at who looks in.
pub fn reflected(rows: &[PortalRow], (a, b): (usize, usize), body: &Body) -> Body {
    let (ra, rb) = (&rows[a], &rows[b]);
    let ahead = [body.angle.sin(), 0.0, body.angle.cos()];
    let n = ra.basis[2];
    let turn = |v: P3| {
        let k = 2.0 * (v[0] * n[0] + v[1] * n[1] + v[2] * n[2]);
        let v = [v[0] - k * n[0], v[1] - k * n[1], v[2] - k * n[2]];
        sim::map_direction(&ra.basis, &rb.basis, v)
    };
    let f = turn(ahead);
    Body {
        pos: sim::mirror_point(ra.pos, &ra.basis, rb.pos, &rb.basis, body.pos),
        angle: f[0].atan2(f[2]),
        up: turn(body.up),
        ..*body
    }
}

/// The world plane `(n, d)` (inside where `n . p + d >= 0`) a view out of
/// portal `b` is clipped to: its normal, nudged [`CLIP_NUDGE`] into the
/// wall (`_calculate_oblique_projection`).
pub fn clip_plane(row: &PortalRow) -> [f64; 4] {
    let n = row.basis[2];
    let p = [
        row.pos[0] - n[0] * CLIP_NUDGE,
        row.pos[1] - n[1] * CLIP_NUDGE,
        row.pos[2] - n[2] * CLIP_NUDGE,
    ];
    [n[0], n[1], n[2], -(n[0] * p[0] + n[1] * p[1] + n[2] * p[2])]
}

/// Whether `eye`, looking `forward`, is so near aperture `row` that what is
/// behind it fills its view (`straddle`, depth 1): over the aperture, and
/// through its plane by less than [`NEAR_STRADDLE`], or on it and looking in.
/// One who looks away there has just come out: before them is the room
/// (Python, and Fio before 2026-12-27, showed the other side then: what is
/// behind the wall there, for one frame). Before the plane the aperture
/// itself is drawn, however near, where the near plane does not cut it
/// (`near_clip`: it does).
pub fn straddles(row: &PortalRow, eye: P3, forward: P3, near_clip: bool) -> bool {
    let n = row.basis[2];
    let d =
        (eye[0] - row.pos[0]) * n[0] + (eye[1] - row.pos[1]) * n[1] + (eye[2] - row.pos[2]) * n[2];
    let looks_in = forward[0] * n[0] + forward[1] * n[1] + forward[2] * n[2] < 0.0;
    let before = if near_clip {
        NEAR_STRADDLE
    } else {
        ON_THE_PLANE
    };
    let fills = d < -ON_THE_PLANE || (d < before && looks_in);
    d > -NEAR_STRADDLE
        && fills
        && row.contains([eye[0] - d * n[0], eye[1] - d * n[1], eye[2] - d * n[2]])
}

/// `_clip_polygon`: Sutherland-Hodgman against `distance(p) >= 0`.
fn clip_polygon(poly: &[[f64; 4]], distance: impl Fn(&[f64; 4]) -> f64) -> Vec<[f64; 4]> {
    let mut out = Vec::with_capacity(poly.len() + 2);
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
        let (da, db) = (distance(&a), distance(&b));
        if da >= 0.0 {
            out.push(a);
        }
        if (da >= 0.0) != (db >= 0.0) {
            let t = da / (da - db);
            out.push(std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t));
        }
    }
    out
}

/// `_portal_screen_rect`: the aperture's pixel rectangle `(x, y, w, h)` in a
/// `viewport` of `(x, y, w, h)` (y up), through the column-major
/// view-projection `vp` (clip depth -w..w as GL's, or 0..w: only the near
/// plane differs, `near_clip`); `w` or `h` 0 when none of it is in view.
/// `near_clip` false is for an aperture drawn depth-clamped: only what is
/// behind the eye is cut away.
pub fn screen_rect(
    corners: &[P3; 4],
    vp: &[f64; 16],
    viewport: [i32; 4],
    near_clip: bool,
    zero_to_one: bool,
) -> [i32; 4] {
    let [vx, vy, vw, vh] = viewport;
    let off = [vx, vy, 0, 0];
    let poly: Vec<[f64; 4]> = corners
        .iter()
        .map(|c| {
            std::array::from_fn(|r| vp[r] * c[0] + vp[4 + r] * c[1] + vp[8 + r] * c[2] + vp[12 + r])
        })
        .collect();
    let lower = |p: &[f64; 4], axis: usize| if axis == 2 && zero_to_one { 0.0 } else { -p[3] };
    for axis in 0..3 {
        if (poly.iter().all(|p| p[axis] < lower(p, axis)) && (near_clip || axis != 2))
            || poly.iter().all(|p| p[axis] > p[3])
        {
            return off;
        }
    }
    let mut poly = poly;
    if near_clip {
        poly = clip_polygon(&poly, |p| p[2] - lower(p, 2));
        if poly.is_empty() {
            return off;
        }
    }
    poly = clip_polygon(&poly, |p| p[3] - 1e-5);
    if poly.is_empty() {
        return off;
    }
    let (mut minx, mut miny, mut maxx, mut maxy) = (
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    );
    for p in &poly {
        let sx = vx as f64 + (p[0] / p[3] * 0.5 + 0.5) * vw as f64;
        let sy = vy as f64 + (p[1] / p[3] * 0.5 + 0.5) * vh as f64;
        minx = minx.min(sx);
        maxx = maxx.max(sx);
        miny = miny.min(sy);
        maxy = maxy.max(sy);
    }
    let pad = 2.0;
    let minx = (vx as f64).max(minx - pad);
    let miny = (vy as f64).max(miny - pad);
    let maxx = ((vx + vw) as f64).min(maxx + pad);
    let maxy = ((vy + vh) as f64).min(maxy + pad);
    if maxx <= minx || maxy <= miny {
        return off;
    }
    [
        minx as i32,
        miny as i32,
        (maxx - minx).ceil() as i32,
        (maxy - miny).ceil() as i32,
    ]
}

/// One portal view to draw this frame.
#[derive(Clone, Debug, PartialEq)]
pub struct View {
    /// The aperture it is seen through and the portal it looks out of.
    pub aperture: usize,
    pub target: usize,
    /// The aperture's opacity: its fade times its distance fade.
    pub fade: f64,
    /// The eye stands on the aperture: the view covers the screen.
    pub straddle: bool,
    /// How much of a door's light is before the eye (`Glare::at`).
    pub glare: f64,
    /// The virtual eye, its forward and up, and the plane it is clipped to.
    pub eye: P3,
    pub forward: P3,
    pub up: P3,
    pub clip: [f64; 4],
}

impl View {
    /// Nothing but the door's light is seen: nothing of the far side.
    pub fn dazzles(&self) -> bool {
        self.glare >= 1.0
    }
}

/// The views of this frame (`draw_portals` at depth 1, recursion 1): for
/// each pair of [`view_pairs`] while fewer than [`MAX_PORTALS`] are drawn,
/// skipping an aperture faded out (its fade times [`distance_fade`] at most
/// 0.001) or with no pixel on screen (`on_screen(corners)` false; not
/// asked for a straddled one).
pub fn plan(
    rows: &[PortalRow],
    eye: P3,
    forward: P3,
    up: P3,
    near_clip: bool,
    mut on_screen: impl FnMut(&[P3; 4]) -> bool,
) -> Vec<View> {
    let mut out = Vec::new();
    let cands = candidates(rows, eye);
    for (a, b) in view_pairs(rows, &cands) {
        if out.len() >= MAX_PORTALS {
            break;
        }
        let fade = rows[a].fade * distance_fade(&rows[a], eye);
        if fade <= 0.001 {
            continue;
        }
        let straddle = straddles(&rows[a], eye, forward, near_clip);
        if !straddle && !on_screen(&rows[a].corners()) {
            continue;
        }
        let (veye, f, u) = virtual_eye(rows, a, b, eye, forward, up);
        out.push(View {
            aperture: a,
            target: b,
            fade,
            straddle,
            glare: match rows[a].glare {
                Some(g) => g.at(dist2(rows[a].pos, eye).sqrt()),
                None => 0.0,
            },
            eye: veye,
            forward: f,
            up: u,
            clip: clip_plane(&rows[b]),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(pos: P3, yaw: f64, target: Option<usize>) -> PortalRow {
        PortalRow {
            slot: 0,
            pos,
            basis: sim::basis_from_rotation([yaw, 0.0, 0.0]),
            width: 200.0,
            height: 256.0,
            target,
            active: true,
            fade: 1.0,
            fade_distance: 2048.0,
            direction: DIRECTION_BOTH,
            color: [1.0; 3],
            show_rim: false,
            shimmer: SHIMMER_FEATHER,
            shimmer_pulse: true,
            glasses: false,
            rim_light: 0.0,
            light_through: 0.0,
            rim_reach: 0.0,
            through_reach: 0.0,
            glare: None,
        }
    }

    /// Portal_Test's pair.
    fn pair() -> Vec<PortalRow> {
        vec![
            row([1072.0, 192.0, -800.0], 180.0, Some(1)),
            row([480.0, 192.0, -448.0], 270.0, Some(0)),
        ]
    }

    #[test]
    fn pairs_each_once_as_direction_allows() {
        let mut rows = pair();
        assert_eq!(view_pairs(&rows, &[0, 1]), [(0, 1), (1, 0)]);
        rows[0].direction = DIRECTION_FORWARD;
        rows[1].direction = 0;
        assert_eq!(view_pairs(&rows, &[0, 1]), [(0, 1)]);
        rows[0].direction = DIRECTION_REVERSE;
        assert_eq!(view_pairs(&rows, &[0]), [(1, 0)]);
    }

    /// A door of light: nothing but light from afar, the far side from near,
    /// and in between more of it with each step.
    #[test]
    fn a_door_of_light_clears_as_one_comes_near() {
        let mut p = fio_json::Map::new();
        assert_eq!(Glare::read(&p), None);
        p.insert("glare", fio_json::Value::Bool(true));
        let mut rows = pair();
        rows[0].glare = Glare::read(&p);
        let at = |d: f64| {
            let r = &rows[0];
            let n = r.basis[2];
            let eye = std::array::from_fn(|k| r.pos[k] + n[k] * d);
            let views = plan(&rows, eye, n.map(|v| -v), [0.0, 1.0, 0.0], false, |_| true);
            let v = views.iter().find(|v| v.aperture == 0).unwrap();
            assert_eq!(v.dazzles(), v.glare >= 1.0);
            v.glare
        };
        assert_eq!((at(GLARE_BLIND), at(1000.0)), (1.0, 1.0));
        assert_eq!((at(GLARE_CLEAR), at(20.0)), (0.0, 0.0));
        let steps: Vec<f64> = (0..20).map(|i| at(140.0 + 18.0 * f64::from(i))).collect();
        assert!(steps.windows(2).all(|w| w[0] < w[1]), "{steps:?}");
        // One that keeps some of its light has none on the other side.
        rows[0].glare = Some(Glare {
            left: 0.45,
            ..rows[0].glare.unwrap()
        });
        let g = rows[0].glare.unwrap();
        assert_eq!((g.at(120.0), g.at(0.0)), (0.45, 0.0));
    }

    #[test]
    fn candidates_and_fade_follow_the_distance() {
        let mut rows = pair();
        let eye = [1120.0, 184.0, -1056.0];
        assert_eq!(candidates(&rows, eye), [0, 1]);
        rows[1].fade_distance = 64.0;
        assert_eq!(candidates(&rows, eye), [0]);
        rows[0].active = false;
        rows[0].fade = 0.005;
        assert!(candidates(&rows, eye).is_empty());
        // Smoothstep over the last quarter.
        let r = row([0.0; 3], 0.0, Some(0));
        assert_eq!(distance_fade(&r, [1536.0, 0.0, 0.0]), 1.0);
        assert!((distance_fade(&r, [1792.0, 0.0, 0.0]) - 0.5).abs() < 1e-12);
        assert_eq!(distance_fade(&r, [2048.0, 0.0, 0.0]), 0.0);
    }

    #[test]
    fn the_eye_goes_through_as_the_player_does() {
        let rows = pair();
        let eye = [1120.0, 184.0, -1056.0];
        let (p, f, u) = virtual_eye(&rows, 0, 1, eye, [0.0, 0.0, 1.0], [0.0, 1.0, 0.0]);
        let q = sim::map_point(
            rows[0].pos,
            &rows[0].basis,
            rows[1].pos,
            &rows[1].basis,
            eye,
        );
        assert_eq!(p, q);
        assert!((u[1] - 1.0).abs() < 1e-12);
        // Looking into Portal_2 (normal -z) is looking out of Portal_1
        // along its normal (-x).
        assert!((f[0] + 1.0).abs() < 1e-9, "{f:?}");
        // The clip plane keeps what is in front of Portal_1, not the eye.
        let c = clip_plane(&rows[1]);
        let side = |q: P3| c[0] * q[0] + c[1] * q[1] + c[2] * q[2] + c[3];
        assert!(side(p) < 0.0);
        assert!(side([rows[1].pos[0] - 100.0, 192.0, -448.0]) > 0.0);
    }

    #[test]
    fn screen_rect_rejects_what_is_behind() {
        // An identity view-projection: clip space is world space.
        let id: [f64; 16] = std::array::from_fn(|i| if i % 5 == 0 { 1.0 } else { 0.0 });
        let quad = |z: f64| {
            [
                [-0.5, -0.5, z],
                [0.5, -0.5, z],
                [0.5, 0.5, z],
                [-0.5, 0.5, z],
            ]
        };
        assert_eq!(
            screen_rect(&quad(0.5), &id, [0, 0, 100, 100], true, true),
            [23, 23, 54, 54]
        );
        assert_eq!(
            screen_rect(&quad(-0.5), &id, [0, 0, 100, 100], true, true)[2],
            0
        );
        // Depth-clamped: nearer than the near plane still counts.
        assert_eq!(
            screen_rect(&quad(-0.5), &id, [0, 0, 100, 100], false, true)[2],
            54
        );
    }

    #[test]
    fn straddle_needs_the_plane_and_the_aperture() {
        let rows = pair();
        let r = &rows[0];
        let n = r.basis[2];
        let (into, away) = (n.map(|v| -v), n);
        let at = |d: f64| [1072.0 + d * n[0], 192.0, -800.0 + d * n[2]];
        for near_clip in [false, true] {
            let fills = |d, look| straddles(r, at(d), look, near_clip);
            // Through it, whichever way one looks (backwards into it); on it
            // only for who looks in: who came out of it has the room before
            // them, to the rounding of the step.
            assert!(fills(-0.02, into) && fills(-0.02, away));
            assert!(fills(0.0, into) && fills(1e-9, into) && fills(-1e-9, into));
            assert!(!fills(0.0, away) && !fills(1e-9, away) && !fills(-1e-9, away));
            assert!(!fills(0.02, away) && !fills(0.2, into) && !fills(-0.2, into));
            // Just before it the aperture is drawn, if it can be.
            assert_eq!(fills(0.02, into), near_clip);
            assert!(!straddles(r, [1272.0, 192.0, -800.0], into, near_clip));
        }
    }

    #[test]
    fn properties_read_as_the_entity_table() {
        let num = |v: f64| Value::from(v);
        assert_eq!(direction_code(None), DIRECTION_BOTH);
        assert_eq!(
            direction_code(Some(&Value::Str(" Forward ".into()))),
            DIRECTION_FORWARD
        );
        assert_eq!(direction_code(Some(&Value::Str("sideways".into()))), 0);
        assert_eq!(shimmer_of(None), SHIMMER_FEATHER);
        assert_eq!(shimmer_of(Some(&Value::Str("Rim".into()))), SHIMMER_RIM);
        assert_eq!(shimmer_of(Some(&Value::Bool(false))), 0);
        assert_eq!(
            colour_of(Some(&Value::Array(vec![num(255.0), num(0.0), num(510.0)]))),
            [1.0, 0.0, 1.0]
        );
        assert_eq!(colour_of(Some(&Value::Array(vec![num(1.0)]))), [1.0; 3]);
        assert!(!bool_property(Some(&Value::Str("No".into())), true));
        assert!(bool_property(None, true));
    }
}
