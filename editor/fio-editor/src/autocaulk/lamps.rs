//! The same light from less overlap, Autocaulk's step for lamps.
//!
//! What a lamp costs is how many places it reaches: each works it out, also
//! where it gives next to nothing. It gives (1 - d / Radius)^4.4 of what it
//! does beside it, so half of its reach is a hundredth of its light. Here
//! lamps get a smaller Radius and, where that takes light away, a higher
//! Intensity, together, so that every surface stays as bright as it was.
//!
//! - It is looked for in places all over the inside ([`Plan`]): on the
//!   surfaces a lamp shines at, on those other places near it see, and in the
//!   air, where players, models and curves are.
//! - One lamp after the other gets the Radius that is best with the others as
//!   they are, and the Intensity that goes with it, until none changes.
//! - No lamp gets a larger Radius, and none is taken away.
//! - A lamp that something else is about is left alone ([`Editor::lamp_job`]).
//! - What a lamp had is kept with it ([`WAS`]), so a second time looks for
//!   the light there was at first and finds nothing more to do.

use std::sync::Arc;

use fio_json::{Map, Value};
use fio_math::{det, DVec3};
use fio_world::Kind;

use super::cells::Whose;
use super::sight::Sight;
use super::stare::Dice;
use super::{Item, Plan, Wired};
use crate::editor::Editor;

/// `[Intensity, Radius]` as it was, then as this step left it.
pub const WAS: &str = "less_overlap";
/// The rays from a lamp, and from places in its reach.
const RAYS: usize = 48;
/// The Radii tried, as parts of the one there is.
const RADII: usize = 17;
const LEAST: f64 = 0.28;
/// How much the light may differ, of all there is from black to white: on
/// average, and at 19 of 20 places.
const MEAN: f64 = 0.018;
const MOST: f64 = 0.055;
/// What a lamp less at a place is worth, tried from the most.
const WORTH: [f64; 8] = [4e-3, 2.8e-3, 2e-3, 1.4e-3, 8e-4, 4e-4, 2e-4, 1e-4];
/// Fewer changes than this are not worth it: a twelfth of the overlap.
const GAIN: f64 = 0.92;

#[derive(Clone, Debug)]
struct Lamp {
    row: usize,
    at: DVec3,
    /// The light as it is to be ([`WAS`]), and what the lamp has now.
    want: [f64; 2],
    has: [f64; 2],
    colour: [f64; 3],
    /// The way of a Spotlight, and the cosine of its edge.
    spot: Option<(DVec3, f64)>,
}

/// The map's lamps, to be worked out on another thread.
pub struct LampJob {
    lamps: Vec<Lamp>,
    left: usize,
    exposure: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LampReport {
    /// Lamps there are to work with, those left alone, and those changed.
    pub lamps: usize,
    pub left: usize,
    pub changed: usize,
    /// How many of them reach a place on average, before and after.
    pub reach: (f64, f64),
    /// How much the light differs, 1 being from black to white: on average,
    /// and at the most at 19 of 20 places.
    pub differs: (f64, f64),
    pub places: usize,
}

impl LampReport {
    pub fn text(&self) -> String {
        if self.changed == 0 {
            return "Lamps: nothing to gain.".into();
        }
        let n = super::number;
        format!(
            "Lamps: {} of {} changed; {:.1} reach a place, {:.1} before. Seen from {} places, the light differs by {:.1}% on average, and by {:.1}% or less at 19 of 20.",
            n(self.changed),
            n(self.lamps + self.left),
            self.reach.1,
            self.reach.0,
            n(self.places),
            self.differs.0 * 100.0,
            self.differs.1 * 100.0,
        )
    }
}

/// What [`LampJob::work`] found, and [`Editor::apply_lamps`] does.
pub struct LampPlan {
    /// Row, what it had, what it gets, and what it had at first.
    gets: Vec<(usize, [f64; 2], [f64; 2], [f64; 2])>,
    pub report: LampReport,
}

/// A place in a lamp's reach: which, how far, and how much of the lamp's
/// light a surface there takes (it leans away, or the cone ends).
struct Met {
    place: u32,
    d: f64,
    takes: f64,
}

/// A light on the screen, 0 to 1 (the tone curve of full lighting, on a
/// surface of middling brightness).
fn shown(light: f64, exposure: f64) -> f64 {
    let x = 0.336 * exposure * light;
    det::powf(((x * (1.0 + x / 16.0) / (1.0 + x)).min(1.0) + 0.003).max(0.0), 1.0 / 2.2)
}

fn bright(c: &[f64; 3]) -> f64 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

/// So much of a lamp is left at `d`.
fn left_at(d: f64, radius: f64) -> f64 {
    let u = 1.0 - d / radius;
    if u <= 0.0 {
        return 0.0;
    }
    det::powf(u, 4.4)
}

impl Lamp {
    /// How much of its light goes along `way` (from the lamp, one long).
    fn cone(&self, way: DVec3) -> f64 {
        let Some((to, edge)) = self.spot else { return 1.0 };
        let whole = edge + (1.0 - edge) * 0.45;
        let t = ((way.dot(to) - edge) / (whole - edge).max(1e-9)).clamp(0.0, 1.0);
        det::powf(t * t * (3.0 - 2.0 * t), 2.2)
    }
}

/// How one lamp is set: its place in [`RADII`], and its Intensity ^ 2.2.
type Set = (usize, f64);

fn part(i: usize) -> f64 {
    1.0 - (1.0 - LEAST) * i as f64 / (RADII - 1) as f64
}

impl LampJob {
    /// Find how the lamps can overlap less; changes nothing.
    pub fn work(self, plan: &Plan) -> LampPlan {
        let mut report = LampReport { lamps: self.lamps.len(), left: self.left, ..LampReport::default() };
        let none = |report| LampPlan { gets: Vec::new(), report };
        if self.lamps.is_empty() {
            return none(report);
        }
        let (places, faces) = self.places(plan);
        report.places = places.len();
        if places.is_empty() {
            return none(report);
        }
        let met: Vec<Vec<Met>> = fio_par::map(&self.lamps, 1, |l| meets(l, &places, &faces));
        // How bright each place is to be, and what a little more light there
        // is on the screen.
        let mut want = vec![[0.0f64; 3]; places.len()];
        for (l, met) in self.lamps.iter().zip(&met) {
            let a = det::powf(l.want[0], 2.2);
            for m in met {
                let v = a * m.takes * left_at(m.d, l.want[1]);
                (0..3).for_each(|c| want[m.place as usize][c] += v * l.colour[c]);
            }
        }
        let weight: Vec<f64> = (want.iter())
            .map(|w| {
                let (e, by) = (bright(w), 1e-3 + bright(w) * 1e-3);
                let steep = (shown(e + by, self.exposure) - shown(e, self.exposure)) / by;
                steep * steep / places.len() as f64
            })
            .collect();
        // What is left of each lamp at each place, for every Radius tried.
        let left: Vec<Vec<f32>> = fio_par::map_range(met.len(), 1, |k| {
            let r = self.lamps[k].want[1];
            let all = (0..RADII).flat_map(|i| met[k].iter().map(move |m| (left_at(m.d, r * part(i)) * m.takes) as f32));
            all.collect()
        });
        let fits = Fits { lamps: &self.lamps, met: &met, left: &left, want: &want, weight: &weight };
        // (Several at once: each is on its own.)
        let tried = fio_par::map(&WORTH, 1, |w| {
            let set = fits.fit(*w);
            (fits.differs(&set, self.exposure), set)
        });
        let good = |d: (f64, f64)| d.0 <= MEAN && d.1 <= MOST;
        let Some((differs, set)) = tried.into_iter().find(|t| good(t.0)) else {
            return none(report);
        };
        let gets: Vec<[f64; 2]> = (self.lamps.iter().zip(&set))
            .map(|(l, s)| match s.0 {
                0 if (s.1 / det::powf(l.want[0], 2.2) - 1.0).abs() < 0.02 => l.want,
                _ => {
                    let round = |v: f64, by: f64| (v * by).round() / by;
                    [round(det::powf(s.1, 1.0 / 2.2), 1000.0), round(l.want[1] * part(s.0), 10.0)]
                }
            })
            .collect();
        let reach = |of: &dyn Fn(usize) -> f64| {
            let n: usize = met.iter().enumerate().map(|(k, m)| m.iter().filter(|m| m.d < of(k)).count()).sum();
            n as f64 / places.len() as f64
        };
        report.reach = (reach(&|k| self.lamps[k].has[1]), reach(&|k| gets[k][1]));
        report.differs = differs;
        if report.reach.1 > report.reach.0 * GAIN {
            return none(report);
        }
        let gets = self.lamps.iter().zip(gets).filter(|(l, g)| l.has != *g);
        let gets: Vec<_> = gets.map(|(l, g)| (l.row, l.has, g, l.want)).collect();
        report.changed = gets.len();
        LampPlan { gets, report }
    }

    /// Places the light is seen at, and which way the surface there faces
    /// (none: in the air).
    fn places(&self, plan: &Plan) -> (Vec<DVec3>, Vec<Option<DVec3>>) {
        let sight = Sight::new(plan.items.iter().map(Item::looks).collect());
        let inside = |p: DVec3| plan.whose[plan.space.at(p) as usize] == Whose::Inside;
        let of: Vec<Vec<(DVec3, Option<DVec3>)>> = fio_par::map_range(self.lamps.len(), 1, |k| {
            let l = &self.lamps[k];
            let mut dice = Dice(0x4C41_4D50 ^ (k as u64) << 20);
            let mut out = Vec::new();
            let mut look = |o: DVec3, way: DVec3, dice: &mut Dice| {
                let far = l.want[1] * 1.2;
                let hit = sight.face(o, way).filter(|h| h.0 < far);
                if let Some((t, n)) = hit {
                    let at = o + way * t;
                    if inside(at + n * 2.0) {
                        out.push((at + n * 0.1, Some(n)));
                    }
                }
                let mid = o + way * (hit.map_or(far, |h| h.0) * dice.next());
                if dice.next() < 0.35 && inside(mid) {
                    out.push((mid, None));
                }
            };
            for _ in 0..RAYS {
                // (Into the cone of a Spotlight.)
                let way = (0..400).map(|_| dice.way()).find(|w| l.cone(*w) > 0.0);
                if let Some(way) = way {
                    look(l.at, way, &mut dice);
                }
            }
            for _ in 0..RAYS {
                let o = (0..20).map(|_| l.at + dice.way() * (l.want[1] * det::cbrt(dice.next()))).find(|p| inside(*p));
                if let Some(o) = o {
                    let way = dice.way();
                    look(o, way, &mut dice);
                }
            }
            out
        });
        of.concat().into_iter().unzip()
    }
}

/// The places in a lamp's reach.
fn meets(l: &Lamp, places: &[DVec3], faces: &[Option<DVec3>]) -> Vec<Met> {
    let mut out = Vec::new();
    for (i, (p, n)) in places.iter().zip(faces).enumerate() {
        let v = *p - l.at;
        let d = v.length();
        if d >= l.want[1] {
            continue;
        }
        let way = v / d.max(1e-6);
        // (In the air: whatever stands there faces the lamp somewhere.)
        let faces = n.map_or(0.6, |n| (-n.dot(way)).max(0.0));
        out.push(Met { place: i as u32, d, takes: faces * l.cone(way) });
    }
    out
}

struct Fits<'a> {
    lamps: &'a [Lamp],
    met: &'a [Vec<Met>],
    /// For every Radius in turn, what is left at every place met.
    left: &'a [Vec<f32>],
    want: &'a [[f64; 3]],
    weight: &'a [f64],
}

impl Fits<'_> {
    fn at(&self, k: usize, i: usize) -> &[f32] {
        let n = self.met[k].len();
        &self.left[k][i * n..(i + 1) * n]
    }

    /// `light` more by `by` times lamp `k` with Radius `i`.
    fn add(&self, light: &mut [[f64; 3]], k: usize, (i, a): Set, by: f64) {
        for (m, v) in self.met[k].iter().zip(self.at(k, i)) {
            let v = *v as f64 * a * by;
            (0..3).for_each(|c| light[m.place as usize][c] += v * self.lamps[k].colour[c]);
        }
    }

    /// The best there is when a lamp less at a place is worth `worth`.
    fn fit(&self, worth: f64) -> Vec<Set> {
        let of = |l: &Lamp| det::powf(l.want[0], 2.2);
        let mut set: Vec<Set> = self.lamps.iter().map(|l| (0, of(l))).collect();
        // What is there less what is to be there.
        let mut more = vec![[0.0f64; 3]; self.want.len()];
        let worth = worth / self.want.len() as f64;
        for _ in 0..40 {
            let mut moved = 0.0f64;
            for (k, l) in self.lamps.iter().enumerate() {
                self.add(&mut more, k, set[k], -1.0);
                let colour: f64 = l.colour.iter().map(|c| c * c).sum();
                let mut best = (f64::MAX, set[k]);
                for i in 0..RADII {
                    let (mut with, mut own, mut n) = (0.0, 0.0, 0usize);
                    let r = l.want[1] * part(i);
                    for (m, v) in self.met[k].iter().zip(self.at(k, i)) {
                        n += usize::from(m.d < r);
                        let (v, p) = (*v as f64, m.place as usize);
                        if v > 0.0 {
                            let w = self.weight[p] * v;
                            let e = &more[p];
                            with -= w * (e[0] * l.colour[0] + e[1] * l.colour[1] + e[2] * l.colour[2]);
                            own += w * v * colour;
                        }
                    }
                    let a = if own > 0.0 { with / own } else { of(l) };
                    let a = a.clamp(of(l) * 0.4, of(l) * 12.0);
                    let cost = a * a * own - 2.0 * a * with + worth * n as f64;
                    if cost < best.0 {
                        best = (cost, (i, a));
                    }
                }
                moved = moved.max((best.1 .1 / set[k].1 - 1.0).abs()).max(best.1 .0.abs_diff(set[k].0) as f64);
                set[k] = best.1;
                self.add(&mut more, k, set[k], 1.0);
            }
            if moved < 5e-3 {
                break;
            }
        }
        set
    }

    /// How much what is seen differs: on average, and at 19 of 20 places.
    fn differs(&self, set: &[Set], exposure: f64) -> (f64, f64) {
        let mut light = vec![[0.0f64; 3]; self.want.len()];
        (0..set.len()).for_each(|k| self.add(&mut light, k, set[k], 1.0));
        let of = |(a, b): (&[f64; 3], &[f64; 3])| (shown(bright(a), exposure) - shown(bright(b), exposure)).abs();
        let mut all: Vec<f64> = light.iter().zip(self.want).map(of).collect();
        all.sort_by(f64::total_cmp);
        (all.iter().sum::<f64>() / all.len() as f64, all[(all.len() * 19 / 20).min(all.len() - 1)])
    }
}

impl Editor {
    /// The lamps that can be worked with. Not one that casts shadows, stands
    /// in for the sun, has a cookie, moves, is off or can be switched.
    pub fn lamp_job(&self) -> LampJob {
        let t = &self.world.things;
        let wired = Wired::of(self);
        let (mut lamps, mut left) = (Vec::new(), 0);
        let mut exposure = 0.0;
        for row in 0..t.len() {
            let q = &t.props[row];
            let on = |k: &str| q.get(k).is_some_and(Value::truthy);
            let num = |k: &str, d: f64| q.get(k).and_then(Value::as_f64).filter(|v| v.is_finite()).unwrap_or(d);
            if t.kinds[row] == Kind::PlayerStart && on("primary") {
                exposure = num("hd_exposure", 0.0);
            }
            if t.kinds[row] != Kind::Light {
                continue;
            }
            let has = [num("intensity", 1.0), num("radius", 256.0)];
            let still = ["casts_shadows", "follows_sun", "cookie_enabled", "parent_mover", "path_target"];
            let off = q.get("state").and_then(Value::as_str) == Some("off");
            let named = ["id", "name"].iter().any(|k| q.get(k).and_then(Value::as_str).is_some_and(|s| wired.names(s)));
            if still.iter().any(|k| on(k)) || off || named || has[0] <= 0.0 || has[1] <= 0.0 {
                left += 1;
                continue;
            }
            // (Changed by hand since: as it is now is how it is to be.)
            let was: Vec<f64> = q.get(WAS).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_f64).collect();
            let want = if was.len() == 4 && was[2..] == has { [was[0], was[1]] } else { has };
            let colour = q.get("colour").and_then(Value::as_array);
            let colour = |c: usize| colour.and_then(|a| a.get(c)).and_then(Value::as_f64).unwrap_or(255.0);
            let spot = on("spot_enabled").then(|| {
                let (yaw, pitch) = (num("spot_yaw", 0.0).to_radians(), num("spot_pitch", -90.0).to_radians());
                let edge = det::cos((num("spot_angle", 45.0).clamp(2.0, 170.0) / 2.0).to_radians());
                let way = DVec3::new(det::cos(pitch) * det::cos(yaw), det::sin(pitch), -det::cos(pitch) * det::sin(yaw));
                (way, edge)
            });
            lamps.push(Lamp {
                row,
                at: t.pos[row],
                want,
                has,
                colour: [0, 1, 2].map(|c| det::powf((colour(c) / 255.0).clamp(0.0, 1.0), 2.2)),
                spot,
            });
        }
        LampJob { lamps, left, exposure: det::powf(2.0, exposure) }
    }

    /// Change the lamps of `plan`: one undo step. (A lamp that is not as it
    /// was when the plan was made is left alone.)
    pub fn apply_lamps(&mut self, plan: &Arc<LampPlan>) -> LampReport {
        let mut report = plan.report.clone();
        if plan.gets.is_empty() {
            return report;
        }
        self.begin("Same Light, Less Overlap");
        report.changed = 0;
        let lamps: Vec<_> = plan.gets.iter().map(|g| (self.world.things.handle(g.0), g)).collect();
        for (h, (_, has, gets, want)) in lamps {
            let changed = self.edit_thing(h, |rec| {
                let Some(q) = rec.get_mut("properties").and_then(Value::as_object_mut) else { return };
                let num = |q: &Map, k: &str| q.get(k).and_then(Value::as_f64);
                if num(q, "intensity") != Some(has[0]) || num(q, "radius") != Some(has[1]) {
                    return;
                }
                q.insert("intensity", Value::Float(gets[0]));
                q.insert("radius", Value::Float(gets[1]));
                if gets == want {
                    q.remove(WAS);
                } else {
                    let all = [want[0], want[1], gets[0], gets[1]].map(Value::Float);
                    q.insert(WAS, Value::Array(all.to_vec()));
                }
            });
            report.changed += usize::from(changed);
        }
        self.commit();
        report
    }
}
