//! The light a portal gives in Play: its rim's glow, and what shines out of
//! it (the portal's `rim_light` and `light_through`; both off by default, and
//! a map without them costs one look at an empty list a frame).
//!
//! * **Rim light**: the rim lights what is before the portal in the Rim
//!   Colour, while the portal is in view: its picture was drawn in the last
//!   frame (`portal_views::plan`: linked, open, near enough and on the
//!   screen). One light a portal, the size of its aperture; no shadows.
//! * **Light through**: the lamps before the portal's partner shine out of the
//!   portal, as they would were the two places one: a spotlight behind the
//!   aperture, where the partner's strongest lamp stands through the pair, cut
//!   to the aperture's shape, in the lamps' colour. Its shadow map holds what
//!   stands before the portal's plane. It shines while the portal is open and
//!   near enough to be seen through (`portal_views::eyes`), in view or not:
//!   what it lights stays lit behind the player's back.
//!
//! * **A door of light** (`glare`): the same beam in the portal's own colour,
//!   from behind the middle of it, instead of the partner's lamps.
//!
//! Both fade in and out ([`FADE`]) and with the portal's own opening. The
//! lamps are gone over again only when one that counts, or could, changed.
//!
//! A row ([`LightRow`]) of either: `[place, intensity]`, `[colour, radius]`,
//! `[aperture's centre, code]`, `[its right half, minus its half height]`; the
//! code says which it is and holds the aperture's normal ([`code_of`]). The
//! shader's side is `portal_from` and `portal_lit` in gfx.rs.

use fio_sim::portals as sim;

use crate::light_table::LightTable;
use crate::portal_views::{distance_fade, Glare, PortalRow};
use crate::scene::LightRow;

type P3 = [f64; 3];

/// Seconds a light takes to come and to go.
pub const FADE: f64 = 0.3;
/// The codes (`row[11]`) under which a row is one of these: a caustic's are
/// -1 to -3 (`water_caustics`).
const FIRST: f32 = -5.0;
const BEAM: f32 = 10.0;
const RIM: f32 = 12.0;
/// A door of light: a beam, before which people are silhouettes.
const DOOR: f32 = 14.0;
/// How far the rim's glow stands out of the wall.
const STANDOFF: f64 = 24.0;
/// How far a beam may lean off the portal's normal (its sideways offset over
/// its depth), so that it always reaches into the room.
const LEAN: f64 = 0.55;
/// The least and the most a beam's light stands behind the aperture, in the
/// aperture's larger side.
const DEPTH: (f64, f64) = (0.8, 1.6);

/// How soft the edges of the shadows in a beam are (`shadow_softness`): less
/// than a lamp's, as they fall far.
const SOFTNESS: f32 = 0.6;

/// Whether `row` is a portal's light.
pub fn is_portal(row: &LightRow) -> bool {
    row[11] < FIRST
}

fn is_rim(row: &LightRow) -> bool {
    row[11] <= -RIM && row[11] > -DOOR
}

fn dot(a: P3, b: P3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn sub(a: P3, b: P3) -> P3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// `a + b * k`.
fn along(a: P3, b: P3, k: f64) -> P3 {
    [a[0] + b[0] * k, a[1] + b[1] * k, a[2] + b[2] * k]
}

fn cross(a: P3, b: P3) -> P3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// Two unit vectors square to `right`, from which a normal's turn about it
/// is counted.
fn about(right: P3) -> [P3; 2] {
    let up = if right[1].abs() < 0.9 {
        [0.0, 1.0, 0.0]
    } else {
        [1.0, 0.0, 0.0]
    };
    let a = cross(right, up);
    let a = a.map(|v| v / dot(a, a).sqrt());
    [a, cross(right, a)]
}

/// A row's code: minus its `kind` and the normal's turn about `right`, as a
/// part of a whole one.
fn code_of(kind: f32, right: P3, normal: P3) -> f32 {
    let [a, b] = about(right);
    let turn = dot(normal, b).atan2(dot(normal, a)) / std::f64::consts::TAU;
    -(kind + turn.rem_euclid(1.0).min(0.99999) as f32)
}

/// The aperture of a portal's light: its centre, right half, normal and half
/// height.
fn aperture(row: &LightRow) -> (P3, P3, P3, f64) {
    let half = [row[12], row[13], row[14]].map(f64::from);
    let right = half.map(|v| v / dot(half, half).sqrt().max(1e-9));
    let turn = f64::from(-row[11] - if is_rim(row) { RIM } else { BEAM });
    let (s, c) = (turn * std::f64::consts::TAU).sin_cos();
    let [a, b] = about(right);
    let normal = [0, 1, 2].map(|k| a[k] * c + b[k] * s);
    let centre = [row[8], row[9], row[10]].map(f64::from);
    (centre, half, normal, -f64::from(row[15]))
}

/// The aperture's normal, for the shader.
pub fn normal(row: &LightRow) -> [f32; 3] {
    aperture(row).2.map(|v| v as f32)
}

/// The plane `(n, d)` a beam's light comes out of: what is behind it (`n . p
/// + d < 0`), the wall about the portal and the rooms beyond, casts no shadow
/// in it. None: not a beam.
pub fn plane(row: &LightRow) -> Option<[f32; 4]> {
    if !is_portal(row) || is_rim(row) {
        return None;
    }
    let (c, _, n, _) = aperture(row);
    Some([n[0], n[1], n[2], -dot(n, c)].map(|v| v as f32))
}

/// The box a portal's light may reach.
pub fn reach(row: &LightRow) -> ([f32; 3], [f32; 3]) {
    let (c, half, n, high) = aperture(row);
    let at = [row[0], row[1], row[2]].map(f64::from);
    let far = f64::from(row[7]);
    let up = cross(n, half).map(|v| v / dot(half, half).sqrt().max(1e-9) * high);
    let corners = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
        .map(|(x, y)| along(along(c, half, x), up, y));
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    let mut take = |p: P3| {
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    };
    corners.into_iter().for_each(&mut take);
    if is_rim(row) {
        return (
            lo.map(|v| (v - far - 1.0) as f32),
            hi.map(|v| (v + far + 1.0) as f32),
        );
    }
    // Its cone, to as far as it shines.
    let deep = dot(sub(c, at), n).max(1e-3);
    for p in corners {
        take(along(at, sub(p, at), far / deep));
    }
    (
        [0, 1, 2].map(|k| (lo[k].max(at[k] - far) - 1.0) as f32),
        [0, 1, 2].map(|k| (hi[k].min(at[k] + far) + 1.0) as f32),
    )
}

/// What shines on the front of a portal.
#[derive(Clone, Debug, PartialEq)]
struct Shine {
    /// Its colour, the strongest part 1, and how strong it is.
    colour: [f32; 3],
    level: f64,
    /// Where the strongest lamp stands.
    from: P3,
    /// The slots of the table's lights in it.
    lamps: Vec<u32>,
}

/// What lamp `row` brings to the middle of portal `r`, if it stands before it.
fn brings(r: &PortalRow, row: &LightRow) -> Option<f64> {
    let at = [row[0], row[1], row[2]].map(f64::from);
    let volume = row[15] > 0.0;
    // (A caustic, and another portal's light, are no lamps.)
    if (!volume && row[11] < 0.0) || dot(sub(at, r.pos), r.basis[2]) <= 1.0 {
        return None;
    }
    let level = if volume {
        // A light volume shines inside its box, which may be turned.
        let [c, s] = crate::lightgrid::turn_of(row).map(f64::from);
        let d = sub(r.pos, [row[8], row[9], row[10]].map(f64::from));
        let d = [d[0] * c - d[2] * s, d[1], d[0] * s + d[2] * c];
        let inside = |k: usize| d[k].abs() < f64::from(row[12 + k]).max(1.0) + 16.0;
        f64::from(u8::from((0..3).all(inside)))
    } else {
        let d = dot(sub(at, r.pos), sub(at, r.pos)).sqrt();
        (1.0 - d / f64::from(row[7]).max(1e-6)).max(0.0).powi(2)
    };
    let level = level * f64::from(row[3]);
    (level > 1e-4).then_some(level)
}

/// What shines on the front of portal `r`: the lit lamps and `others` (the
/// emissive brushes' and screens').
fn shine(r: &PortalRow, lights: &LightTable, others: &[LightRow]) -> Option<Shine> {
    fio_prof::tally::rows(lights.len() + others.len());
    let (mut sum, mut best, mut from, mut lamps) = ([0.0; 3], 0.0, r.pos, Vec::new());
    let mut take = |slot: Option<u32>, row: &LightRow| {
        let Some(level) = brings(r, row) else { return };
        for k in 0..3 {
            sum[k] += f64::from(row[4 + k].max(0.0)) * level;
        }
        if level > best {
            (best, from) = (level, [row[0], row[1], row[2]].map(f64::from));
        }
        lamps.extend(slot);
    };
    lights.iter().for_each(|l| take(Some(l.slot), &l.row));
    others.iter().for_each(|l| take(None, l));
    let top = sum[0].max(sum[1]).max(sum[2]);
    (top > 1e-3).then(|| Shine {
        colour: sum.map(|v| (v / top) as f32),
        level: top.min(2.0),
        from,
        lamps,
    })
}

/// The row of portal `r`'s rim light.
fn rim_row(r: &PortalRow) -> LightRow {
    let [right, _, n] = r.basis;
    let at = along(r.pos, n, STANDOFF);
    let far = match r.rim_reach > 0.0 {
        true => r.rim_reach + STANDOFF,
        false => r.width.max(r.height) * 1.4 + 64.0,
    };
    row_of(r, RIM, at, (2.4 * r.rim_light, far), r.color, right)
}

/// The row of what shines out of portal `a` when `s` shines on `b`.
fn beam_row(a: &PortalRow, b: &PortalRow, s: &Shine) -> LightRow {
    let [right, _, n] = a.basis;
    // The strongest lamp, as it stands behind the aperture through the pair.
    let lamp = sim::map_point(b.pos, &b.basis, a.pos, &a.basis, s.from);
    let v = sub(lamp, a.pos);
    let size = a.width.max(a.height);
    let deep = (-dot(v, n)).max(1.0);
    let aside = along(v, n, deep).map(|w| w / deep);
    let lean = dot(aside, aside).sqrt();
    let less = if lean > LEAN { LEAN / lean } else { 1.0 };
    let deep = deep.clamp(DEPTH.0 * size, DEPTH.1 * size);
    let at = along(along(a.pos, n, -deep), aside, less * deep);
    let far = deep
        + match a.through_reach > 0.0 {
            true => a.through_reach,
            false => (size * 10.0).clamp(512.0, 4096.0),
        };
    // As strong at the aperture as the lamps are at the partner's.
    let left = (1.0 - deep * (1.0 + (less * lean).powi(2)).sqrt() / far).powi(2);
    let level = 3.0 * a.light_through * s.level / left.max(0.1);
    row_of(a, BEAM, at, (level, far), s.colour, right)
}

/// Whether light is to shine out of `r`.
fn shines(r: &PortalRow) -> bool {
    r.light_through > 0.0 || r.glare.is_some()
}

/// The row of a door of light (`Glare`): its colour, straight out of it and
/// a little downwards, whatever lamps there are on the other side.
fn glare_row(a: &PortalRow, g: Glare) -> LightRow {
    let [right, up, n] = a.basis;
    let size = a.width.max(a.height);
    let deep = DEPTH.0 * size;
    let at = along(along(a.pos, n, -deep), up, 0.12 * size);
    let far = deep
        + match a.through_reach > 0.0 {
            true => a.through_reach,
            false => (size * 10.0).clamp(512.0, 4096.0),
        };
    let left = (1.0 - deep / far).powi(2);
    let level = 3.0 * g.level / left.max(0.1);
    row_of(a, DOOR, at, (level, far), a.color, right)
}

fn row_of(
    r: &PortalRow,
    kind: f32,
    at: P3,
    (level, far): (f64, f64),
    c: [f32; 3],
    right: P3,
) -> LightRow {
    let (p, q, h) = (
        at.map(|v| v as f32),
        r.pos.map(|v| v as f32),
        right.map(|v| (v * r.width * 0.5) as f32),
    );
    let code = code_of(kind, right, r.basis[2]);
    let high = (r.height * 0.5) as f32;
    [
        p[0],
        p[1],
        p[2],
        level as f32,
        c[0],
        c[1],
        c[2],
        far as f32,
        q[0],
        q[1],
        q[2],
        code,
        h[0],
        h[1],
        h[2],
        -high,
    ]
}

/// One portal that gives light, or did a moment ago.
#[derive(Clone, Debug)]
struct Lit {
    slot: u32,
    /// How far its lights have come up, 0..1.
    rim: f64,
    beam: f64,
    /// The beam's row at full strength, and what it was made of: the portals'
    /// rows, the lamps and the others' lights, by version.
    row: Option<LightRow>,
    lamps: Vec<u32>,
    seen: Option<(u64, u64, u64)>,
}

/// What of the frame the lights are worked out from.
pub struct Frame<'a> {
    pub rows: &'a [PortalRow],
    pub rows_version: u64,
    /// The apertures drawn in the last frame, and those near enough to be
    /// seen through with the portal each looks out of.
    pub in_view: &'a [usize],
    pub open: &'a [(usize, usize)],
    pub eye: P3,
    /// The emissive brushes' and screens' lights.
    pub others: &'a [LightRow],
    pub others_version: u64,
    /// Play's clock.
    pub clock: f64,
}

#[derive(Clone, Debug, Default)]
pub struct PortalLights {
    /// The rims' lights, and a version moved whenever one changes. (The beams
    /// stand in the light table, in their portals' slots.)
    pub rims: Vec<LightRow>,
    pub version: u64,
    /// The rows that are to give light, and the version they were found at.
    with: Vec<usize>,
    with_seen: Option<u64>,
    lit: Vec<Lit>,
    clock: f64,
}

impl PortalLights {
    /// Whether light shines out of a portal now.
    pub fn beams(&self) -> bool {
        self.lit.iter().any(|l| l.beam > 0.0 && l.row.is_some())
    }

    /// Bring the lights up to date. Whether one in `table` changed.
    pub fn sync(&mut self, f: &Frame<'_>, table: &mut LightTable) -> bool {
        if self.with_seen != Some(f.rows_version) {
            self.with_seen = Some(f.rows_version);
            fio_prof::tally::rows(f.rows.len());
            let gives = |r: &PortalRow| r.rim_light > 0.0 || shines(r);
            self.with.clear();
            self.with
                .extend((0..f.rows.len()).filter(|&i| gives(&f.rows[i])));
        }
        let step = ((f.clock - self.clock) / FADE).clamp(0.0, 1.0);
        self.clock = f.clock;
        if self.with.is_empty() && self.lit.is_empty() {
            return false;
        }
        let near = |now: f64, to: f64| now + (to - now).clamp(-step, step);
        let mut was = std::mem::take(&mut self.lit);
        let (mut rims, mut changed) = (Vec::new(), false);
        for &i in &self.with {
            let r = &f.rows[i];
            let through = (f.open.iter()).find(|p| p.0 == i && shines(r));
            let in_view = r.rim_light > 0.0 && f.in_view.contains(&i);
            let to = [in_view, through.is_some()].map(|on| f64::from(u8::from(on)));
            let held = was.iter().position(|l| l.slot == r.slot);
            let mut l = match held {
                Some(at) => was.swap_remove(at),
                None if to == [0.0; 2] => continue,
                None => Lit {
                    slot: r.slot,
                    rim: 0.0,
                    beam: 0.0,
                    row: None,
                    lamps: Vec::new(),
                    seen: None,
                },
            };
            (l.rim, l.beam) = (near(l.rim, to[0]), near(l.beam, to[1]));
            if let Some(&(a, b)) = through {
                l.aim(f, table, &f.rows[a], &f.rows[b]);
            }
            // (Both as open as the portal is.)
            let open = r.fade * distance_fade(r, f.eye);
            if l.rim * open > 0.001 {
                let mut row = rim_row(r);
                row[3] *= (l.rim * open) as f32;
                rims.push(row);
            }
            let row = l.row.filter(|_| l.beam * open > 0.001).map(|mut row| {
                row[3] *= (l.beam * open) as f32;
                (row, Some([SOFTNESS, 0.0, 0.0]), false)
            });
            changed |= table.set(l.slot, row);
            if l.rim > 0.0 || l.beam > 0.0 || to != [0.0; 2] {
                self.lit.push(l);
            }
        }
        // Those whose portal is gone, or gives none any more.
        for l in was {
            // (Its slot may be another thing's by now, and that a lamp.)
            if table.get(l.slot).is_some_and(|l| is_portal(&l.row)) {
                changed |= table.set(l.slot, None);
            }
        }
        if rims != self.rims {
            self.rims = rims;
            self.version += 1;
        }
        changed
    }
}

impl Lit {
    /// Work the beam's row out again if a portal, or a lamp that shines on
    /// `b` or now could, has changed since it was.
    fn aim(&mut self, f: &Frame<'_>, table: &LightTable, a: &PortalRow, b: &PortalRow) {
        let now = (f.rows_version, table.changes.version(), f.others_version);
        let Some(was) = self.seen.replace(now) else {
            return self.make(f, table, a, b);
        };
        if was == now {
            return;
        }
        let counts = |slot: &u32| match table.get(*slot) {
            Some(l) if is_portal(&l.row) => false,
            Some(l) => self.lamps.contains(slot) || brings(b, &l.row).is_some(),
            None => self.lamps.contains(slot),
        };
        let lamps = table.changes.since(was.1);
        if (was.0, was.2) != (now.0, now.2) || lamps.is_none_or(|s| s.iter().any(counts)) {
            self.make(f, table, a, b);
        }
    }

    fn make(&mut self, f: &Frame<'_>, table: &LightTable, a: &PortalRow, b: &PortalRow) {
        if let Some(g) = a.glare {
            self.row = Some(glare_row(a, g));
            self.lamps.clear();
            return;
        }
        let s = shine(b, table, f.others);
        self.row = s.as_ref().map(|s| beam_row(a, b, s));
        self.lamps = s.map(|s| s.lamps).unwrap_or_default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn portal(slot: u32, pos: P3, yaw: f64, target: usize) -> PortalRow {
        PortalRow {
            slot,
            pos,
            basis: sim::basis_from_rotation([yaw, 0.0, 0.0]),
            width: 100.0,
            height: 200.0,
            target: Some(target),
            active: true,
            fade: 1.0,
            fade_distance: 2048.0,
            direction: crate::portal_views::DIRECTION_BOTH,
            color: [1.0, 0.5, 0.0],
            show_rim: true,
            shimmer: crate::portal_views::SHIMMER_RIM,
            shimmer_pulse: false,
            glasses: false,
            rim_light: 1.0,
            light_through: 1.0,
            rim_reach: 0.0,
            glare: None,
            through_reach: 0.0,
        }
    }

    /// A pair, the second lit by a white lamp before it.
    fn pair() -> (Vec<PortalRow>, LightTable) {
        let rows = vec![
            portal(3, [0.0, 100.0, 0.0], 0.0, 1),
            portal(4, [5000.0, 100.0, 0.0], 90.0, 0),
        ];
        let mut lamp = [0.0; 16];
        lamp[..8].copy_from_slice(&[5300.0, 200.0, 40.0, 1.0, 1.0, 1.0, 1.0, 900.0]);
        let mut table = LightTable::default();
        table.set(9, Some((lamp, None, true)));
        (rows, table)
    }

    fn frame<'a>(
        rows: &'a [PortalRow],
        version: u64,
        in_view: &'a [usize],
        open: &'a [(usize, usize)],
        clock: f64,
    ) -> Frame<'a> {
        Frame {
            rows,
            rows_version: version,
            in_view,
            open,
            eye: [0.0, 100.0, 300.0],
            others: &[],
            others_version: 0,
            clock,
        }
    }

    #[test]
    fn a_portal_out_of_sight_or_closed_gives_no_light() {
        let (mut rows, mut table) = pair();
        let mut p = PortalLights::default();
        // Never in view, and too far to be seen through: nothing at all.
        assert!(!p.sync(&frame(&rows, 1, &[], &[], 0.0), &mut table));
        assert!(p.rims.is_empty() && table.get(3).is_none());
        // In view and open: both come up over the fade.
        p.sync(&frame(&rows, 1, &[0], &[(0, 1)], 0.15), &mut table);
        let half = (p.rims[0][3], table.get(3).unwrap().row[3]);
        p.sync(&frame(&rows, 1, &[0], &[(0, 1)], 0.4), &mut table);
        let full = (p.rims[0][3], table.get(3).unwrap().row[3]);
        assert!((half.0 * 2.0 - full.0).abs() < 1e-3 && (half.1 * 2.0 - full.1).abs() < 1e-3);
        assert_eq!(p.rims[0][4..7], [1.0, 0.5, 0.0], "the rim's colour");
        // A frame in which nothing changed changes nothing.
        let (v, t) = (p.version, table.changes.version());
        assert!(!p.sync(&frame(&rows, 1, &[0], &[(0, 1)], 0.5), &mut table));
        assert_eq!((p.version, table.changes.version()), (v, t));
        // Out of view: the rim's light goes; what shines out of it stays.
        p.sync(&frame(&rows, 1, &[], &[(0, 1)], 0.6), &mut table);
        assert!(p.rims[0][3] < full.0, "it fades");
        p.sync(&frame(&rows, 1, &[], &[(0, 1)], 1.0), &mut table);
        assert!(p.rims.is_empty() && table.get(3).is_some());
        // Closed: none of either, and nothing is kept.
        (rows[0].active, rows[0].fade) = (false, 0.0);
        p.sync(&frame(&rows, 2, &[], &[], 1.01), &mut table);
        assert!(p.rims.is_empty() && table.get(3).is_none());
        p.sync(&frame(&rows, 2, &[], &[], 2.0), &mut table);
        assert!(p.lit.is_empty());
        assert_eq!(table.len(), 1, "the lamp alone");
    }

    /// A thing made in the slot of a portal that is gone keeps its light.
    #[test]
    fn the_slot_of_a_portal_that_is_gone_may_be_a_lamps() {
        let (rows, mut table) = pair();
        let mut p = PortalLights::default();
        p.sync(&frame(&rows, 1, &[0], &[(0, 1)], 1.0), &mut table);
        assert!(is_portal(&table.get(3).unwrap().row));
        let lamp = table.get(9).unwrap().row;
        table.set(3, Some((lamp, None, true)));
        p.sync(&frame(&[], 2, &[], &[], 1.1), &mut table);
        assert_eq!(table.get(3).map(|l| l.row), Some(lamp));
        assert!(p.lit.is_empty() && p.rims.is_empty());
        // And one whose slot nobody has taken is dark.
        p.sync(&frame(&rows, 3, &[0], &[(0, 1)], 2.0), &mut table);
        p.sync(&frame(&[], 4, &[], &[], 2.1), &mut table);
        assert!(table.get(3).is_none());
    }

    #[test]
    fn a_portal_without_the_properties_is_never_looked_at() {
        let (mut rows, mut table) = pair();
        for r in &mut rows {
            (r.rim_light, r.light_through) = (0.0, 0.0);
        }
        let mut p = PortalLights::default();
        assert!(!p.sync(&frame(&rows, 1, &[0], &[(0, 1)], 1.0), &mut table));
        assert!(p.with.is_empty() && p.rims.is_empty() && table.len() == 1);
    }

    #[test]
    fn strength_and_reach_are_as_they_are_set() {
        let (mut rows, mut table) = pair();
        let at = |rows: &[PortalRow], table: &mut LightTable| {
            let mut p = PortalLights::default();
            p.sync(&frame(rows, 1, &[0], &[(0, 1)], 1.0), table);
            (p.rims[0], table.get(3).unwrap().row)
        };
        let (rim, beam) = at(&rows, &mut table);
        (rows[0].rim_light, rows[0].light_through) = (0.5, 2.0);
        (rows[0].rim_reach, rows[0].through_reach) = (100.0, 700.0);
        let (rim2, beam2) = at(&rows, &mut table);
        assert!((rim2[3] / rim[3] - 0.5).abs() < 1e-5);
        assert_eq!(rim2[7], 124.0);
        // The beam's lamp stands behind the aperture: it reaches 700 before it.
        assert!((beam2[7] + beam2[2] - 700.0).abs() < 1e-2, "{beam2:?}");
        assert!(beam2[3] > beam[3]);
    }

    #[test]
    fn a_turned_light_volume_shines_through_where_its_box_is() {
        let r = portal(4, [0.0, 100.0, 0.0], 0.0, 0);
        let mut v = [0.0; 16];
        v[..8].copy_from_slice(&[0.0, 100.0, 100.0, 1.0, 1.0, 1.0, 1.0, 500.0]);
        v[8..11].copy_from_slice(&[150.0, 100.0, 150.0]);
        v[12..].copy_from_slice(&[250.0, 100.0, 10.0, 1.0]);
        assert!(brings(&r, &v).is_none(), "it lies beside the portal");
        for (yaw, there) in [(-45.0f32, true), (45.0, false)] {
            v[11] = (yaw.to_radians() / 2.0).tan();
            assert_eq!(brings(&r, &v).is_some(), there, "{yaw}");
        }
    }

    #[test]
    fn the_beam_comes_from_behind_and_goes_by_the_lamps() {
        let (rows, mut table) = pair();
        let mut p = PortalLights::default();
        p.sync(&frame(&rows, 1, &[], &[(0, 1)], 1.0), &mut table);
        let row = table.get(3).unwrap().row;
        assert!(row[2] < -79.0, "behind the aperture: {row:?}");
        assert_eq!(row[4..7], [1.0; 3]);
        // Its plane is the portal's, and its box is before it and no more.
        let [x, y, z, d] = plane(&row).unwrap();
        assert!(x.abs() < 1e-3 && y.abs() < 1e-3 && (z - 1.0).abs() < 1e-3 && d.abs() < 1e-3);
        let (lo, hi) = reach(&row);
        assert!(lo[2] > -2.0 && hi[2] > 800.0, "{lo:?} {hi:?}");
        // The lamp turns red, and so does the beam; another far off is not
        // even added up.
        let mut lamp = table.get(9).unwrap().row;
        (lamp[5], lamp[6]) = (0.0, 0.0);
        table.set(9, Some((lamp, None, true)));
        p.sync(&frame(&rows, 1, &[], &[(0, 1)], 1.1), &mut table);
        assert_eq!(table.get(3).unwrap().row[4..7], [1.0, 0.0, 0.0]);
        // Out: no light comes through.
        table.set(9, None);
        p.sync(&frame(&rows, 1, &[], &[(0, 1)], 1.2), &mut table);
        assert!(table.get(3).is_none());
    }
}
