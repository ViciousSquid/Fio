//! The light of a shot (Rust only): where it is dark, whatever is near the
//! muzzle is lit for [`LASTS`] seconds, a player's shot and a monster's
//! alike. Where it is light already nobody would see it, and there is none:
//! what a shot costs there is one look at the lamps that reach the place.
//!
//! The simulation says where shots went off ([`fio_sim::combat::Flashes`]).
//! At most [`MOST`] shine at once, the nearest to the eye, and none that is
//! too far off or wholly behind it. They cast no shadows, and Advanced's
//! exposure does not go by them.

use std::collections::HashMap;

use fio_sim::combat::Flashes;

use crate::light_table::LightTable;
use crate::lightgrid;
use crate::scene::LightRow;

type P3 = [f64; 3];

/// Seconds, and how many at once.
pub const LASTS: f64 = 0.07;
pub const MOST: usize = 3;
const CELL: f64 = 96.0;
/// How far one reaches, and how far off it is still worth having.
const REACH: f64 = 420.0;
const FAR: f64 = 2400.0;
const BRIGHT: f64 = 2.6;
const COLOUR: [f32; 3] = [1.0, 0.74, 0.42];
/// Light at which a shot begins to lose its own, and where it has none.
const DIM: f64 = 0.12;
const LIT: f64 = 0.55;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Shot {
    at: P3,
    born: f64,
    strength: f64,
}

#[derive(Default)]
pub struct MuzzleLights {
    /// What shines now, and a version that moves with it.
    pub rows: Vec<LightRow>,
    pub version: u64,
    seen: Option<u64>,
    shots: Vec<Shot>,
    /// Whether the sun reaches a place ([`CELL`] wide), looked up once, and
    /// the sun it was looked up for.
    sunny: HashMap<[i32; 3], bool>,
    sun: Option<P3>,
}

/// What a frame tells of the world.
pub struct Frame<'a> {
    pub flashes: &'a Flashes,
    pub clock: f64,
    pub eye: P3,
    pub ahead: P3,
    pub lights: &'a LightTable,
    pub others: &'a [LightRow],
    /// Toward the sun, while there is one.
    pub sun: Option<P3>,
    pub sight: &'a dyn Fn(P3, P3) -> bool,
}

fn sub(a: P3, b: P3) -> P3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: P3, b: P3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// How bright lamp `row` is at `p`, walls not counted.
fn lamp(row: &LightRow, p: P3) -> f64 {
    let at = [row[0], row[1], row[2]].map(f64::from);
    let d = sub(p, at);
    let far = dot(d, d).sqrt();
    let (reach, volume) = (f64::from(row[7]), row[15] > 0.0);
    // (Water's light, and a portal's, which is a beam of its own colour.)
    if far >= reach || (!volume && row[11] < 0.0) {
        return 0.0;
    }
    if let Some(cone) = lightgrid::spot_cone(row) {
        if dot(d, cone.way.map(f64::from)) < f64::from(cone.cos) * far {
            return 0.0;
        }
    }
    let colour = row[4].max(row[5]).max(row[6]).max(0.0);
    (1.0 - far / reach).powi(2) * f64::from(row[3].max(0.0) * colour)
}

impl Frame<'_> {
    /// What the lamps bring to `p`: enough of it to know whether it is dark.
    fn lamps(&self, p: P3) -> f64 {
        let mut sum = 0.0;
        for l in self.lights.iter() {
            let more = lamp(&l.row, p);
            if more > 0.01 {
                let at = [l.row[0], l.row[1], l.row[2]].map(f64::from);
                if l.shadow.is_none() || (self.sight)(p, at) {
                    sum += more;
                }
            }
            if sum >= LIT {
                return sum;
            }
        }
        sum + self.others.iter().map(|r| lamp(r, p)).sum::<f64>()
    }

    /// Whether the sun shines at `p` or on something near it: a room with
    /// sunlight in it is light in its shadows, too.
    fn sunny(&self, p: P3, sun: P3) -> bool {
        let shines = |at: P3| (self.sight)(at, [0, 1, 2].map(|k| at[k] + sun[k] * 6000.0));
        // (From over the furniture.)
        let p = [p[0], p[1] + 100.0, p[2]];
        shines(p)
            || (0..16).any(|k| {
                let (z, x) = (f64::from(k) * std::f64::consts::FRAC_PI_8).sin_cos();
                let at = |far: f64| [p[0] + x * far, p[1], p[2] + z * far];
                [120.0, 240.0, 360.0, 480.0, 600.0]
                    .into_iter()
                    .take_while(|far| (self.sight)(p, at(*far)))
                    .any(|far| shines(at(far)))
            })
    }

    /// Whether a flash at `p` would light anything in view.
    fn shows(&self, p: P3) -> bool {
        let d = sub(p, self.eye);
        dot(d, d) < FAR * FAR && dot(d, self.ahead) > -REACH
    }
}

/// How much of its light a shot has where it is so light.
fn strength(light: f64) -> f64 {
    let t = ((LIT - light) / (LIT - DIM)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl MuzzleLights {
    /// Nothing shines (outside Play, or with the setting off).
    pub fn clear(&mut self) {
        self.seen = None;
        self.shots.clear();
        self.sunny.clear();
        self.show(Vec::new());
    }

    fn show(&mut self, rows: Vec<LightRow>) {
        if rows != self.rows {
            self.rows = rows;
            self.version += 1;
        }
    }

    /// How light it is at `p`.
    fn light(&mut self, f: &Frame<'_>, p: P3) -> f64 {
        if self.sun != f.sun {
            self.sun = f.sun;
            self.sunny.clear();
        }
        let cell = p.map(|v| (v / CELL).floor() as i32);
        let sunny = |sun| *self.sunny.entry(cell).or_insert_with(|| f.sunny(p, sun));
        if f.sun.is_some_and(sunny) {
            return 1.0;
        }
        f.lamps(p)
    }

    pub fn sync(&mut self, f: &Frame<'_>) {
        let count = f.flashes.count;
        // (The first look: what was shot before it is over.)
        let seen = self.seen.replace(count).filter(|s| *s <= count);
        let new = count - seen.unwrap_or(count);
        if new == 0 && self.shots.is_empty() {
            return;
        }
        let over = |s: &Shot| (0.0..LASTS).contains(&(f.clock - s.born));
        self.shots.retain(over);
        for at in f.flashes.last(new) {
            if !f.shows(at) {
                continue;
            }
            let strength = strength(self.light(f, at));
            if strength > 0.05 {
                let born = f.clock;
                self.shots.push(Shot { at, born, strength });
            }
        }
        let near = |s: &Shot| {
            let d = sub(s.at, f.eye);
            dot(d, d)
        };
        self.shots.sort_by(|a, b| near(a).total_cmp(&near(b)));
        self.shots.truncate(MOST);
        let row = |s: &Shot| {
            let left = 1.0 - (f.clock - s.born) / LASTS;
            let [x, y, z] = s.at.map(|v| v as f32);
            let level = (BRIGHT * s.strength * left) as f32;
            let [r, g, b] = COLOUR;
            let mut row = [0.0; 16];
            row[..8].copy_from_slice(&[x, y, z, level, r, g, b, REACH as f32]);
            row
        };
        let rows = self.shots.iter().map(row).collect();
        self.show(rows);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lamp_at(x: f32, bright: f32) -> LightRow {
        let mut row = [0.0; 16];
        row[..8].copy_from_slice(&[x, 0.0, 0.0, bright, 1.0, 1.0, 1.0, 500.0]);
        row
    }

    fn frame<'a>(
        flashes: &'a Flashes,
        lights: &'a LightTable,
        clock: f64,
        sight: &'a dyn Fn(P3, P3) -> bool,
    ) -> Frame<'a> {
        Frame {
            flashes,
            clock,
            eye: [0.0; 3],
            ahead: [1.0, 0.0, 0.0],
            lights,
            others: &[],
            sun: None,
            sight,
        }
    }

    #[test]
    fn a_shot_lights_the_dark_and_not_the_light() {
        let clear = |_: P3, _: P3| true;
        let (mut flashes, mut lights) = (Flashes::default(), LightTable::default());
        let mut m = MuzzleLights::default();
        m.sync(&frame(&flashes, &lights, 0.0, &clear));
        flashes.note([40.0, 0.0, 0.0]);
        m.sync(&frame(&flashes, &lights, 1.0, &clear));
        assert_eq!(m.rows.len(), 1);
        let first = m.rows[0][3];
        m.sync(&frame(&flashes, &lights, 1.0 + LASTS * 0.5, &clear));
        assert!(m.rows[0][3] < first, "it goes out");
        m.sync(&frame(&flashes, &lights, 1.0 + LASTS, &clear));
        assert!(m.rows.is_empty());
        let version = m.version;
        // Beside a lamp there is none, and nothing is packed again.
        lights.set(1, Some((lamp_at(50.0, 1.0), None, false)));
        flashes.note([40.0, 0.0, 0.0]);
        m.sync(&frame(&flashes, &lights, 2.0, &clear));
        assert_eq!((m.rows.len(), m.version), (0, version));
        // Nor in the sun; in its shade there is.
        lights.set(1, None);
        for (seen, many) in [(true, 0), (false, 1)] {
            let sight = |_: P3, _: P3| seen;
            flashes.note([40.0, 0.0, 0.0]);
            let mut f = frame(&flashes, &lights, 3.0, &sight);
            f.sun = Some([0.0, 1.0, 0.0]);
            m.sunny.clear();
            m.sync(&f);
            assert_eq!(m.rows.len(), many);
        }
    }

    #[test]
    fn the_nearest_few_in_view_shine() {
        let clear = |_: P3, _: P3| true;
        let (mut flashes, lights) = (Flashes::default(), LightTable::default());
        let mut m = MuzzleLights::default();
        m.sync(&frame(&flashes, &lights, 0.0, &clear));
        for x in [900.0, -600.0, 100.0, 5000.0, 300.0, 200.0] {
            flashes.note([x, 0.0, 0.0]);
        }
        m.sync(&frame(&flashes, &lights, 1.0, &clear));
        let at: Vec<f32> = m.rows.iter().map(|r| r[0]).collect();
        assert_eq!(at, [100.0, 200.0, 300.0]);
        m.clear();
        assert!(m.rows.is_empty());
    }
}
