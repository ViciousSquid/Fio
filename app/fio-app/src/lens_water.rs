//! `engine/lens_water.py`: water on the camera's lens after the player's eye
//! comes up out of the water, and on its lower half while they stand waist
//! deep. Drops run down (the bigger the faster, in fits and starts), leave
//! beads, merge, dry and are gone within [`LENS_WATER_SECONDS`]; turning
//! the camera pushes them. The drops alone, GPU-free; `lens_gfx.rs` draws
//! them.

/// Drops on the glass at once, at most (the shader's array).
pub const MAX_DROPS: usize = 64;
const SPLASH_DROPS: usize = 46;
const SPLASH_RADIUS: [f64; 2] = [0.006, 0.04];
const SPLASH_BIAS: f64 = 1.7;
/// Below this radius a bead clings to the glass and only creeps.
const PIN_RADIUS: f64 = 0.011;
const RUN_RADIUS: f64 = 0.045;
const RUN_SPEED: f64 = 0.55;
const MAX_SPEED: f64 = 0.9;
const CREEP_SPEED: f64 = 0.006;
const SNAG: f64 = 0.3;
const SLIP_RATE: f64 = 0.6;
const WANDER: f64 = 0.012;
const TRAIL_GAP: [f64; 2] = [1.3, 2.4];
const TRAIL_BEAD: [f64; 2] = [0.16, 0.3];
const TRAIL_LIFE: [f64; 2] = [0.8, 2.2];
const DRY_SECONDS: [f64; 2] = [1.5, 4.5];
const STRETCH_PER_SPEED: f64 = 1.6;
const MAX_STRETCH: f64 = 1.7;
const AIR_PUSH: f64 = 0.18;
/// From the moment the eye surfaces, the glass is dry again by then.
pub const LENS_WATER_SECONDS: f64 = 6.0;
const FADE_SECONDS: f64 = 1.2;
const WAIST_DEPTH: f64 = 0.5;
const WADE_PER_SECOND: f64 = 3.0;
const WADE_BAND: [f64; 2] = [0.5, 0.97];
const WADE_RADIUS: [f64; 2] = [0.004, 0.016];
const WADE_STRENGTH: f64 = 0.5;
const WADE_SECONDS: f64 = 3.0;
const WADE_FADE: f64 = 0.8;
/// `LENS_TURN_FOR_FULL_PUSH`: turning this fast (radians a second) pushes
/// the drops as hard as they are pushed.
const TURN_FOR_FULL_PUSH: f64 = 4.0;
const TAU: f64 = 6.2831853;

/// `wets_bottom_half`: waist deep or more, the eye above the surface.
pub fn wets_bottom_half(depth_frac: f64, eye_under: bool) -> bool {
    !eye_under && depth_frac >= WAIST_DEPTH
}

/// One drop: x across and y down as shares of the view, the radius of its
/// height.
#[derive(Clone, Debug)]
struct Drop {
    x: f64,
    y: f64,
    /// Where it would be without wandering.
    x0: f64,
    r: f64,
    wet: f64,
    phase: f64,
    /// How far it runs before it leaves its next bead.
    gap: f64,
    seed: f64,
    /// A trail bead's seconds before it fades off.
    life: Option<f64>,
    speed: f64,
    dry: f64,
    /// The lens's clock by which it is gone, and how long before it fades.
    deadline: f64,
    fade_for: f64,
    strength: f64,
}

impl Drop {
    fn stretch(&self) -> f64 {
        (1.0 + self.speed * STRETCH_PER_SPEED).min(MAX_STRETCH)
    }
}

/// `run_speed`: view heights a second, on average.
fn run_speed(r: f64) -> f64 {
    if r <= PIN_RADIUS {
        return CREEP_SPEED;
    }
    let t = (r - PIN_RADIUS) / (RUN_RADIUS - PIN_RADIUS);
    if t <= 1.0 {
        return CREEP_SPEED + (RUN_SPEED - CREEP_SPEED) * t.powf(1.5);
    }
    (RUN_SPEED * (r / RUN_RADIUS).powf(1.5)).min(MAX_SPEED)
}

/// `_slip`: stick and slip, 1 on average.
fn slip(phase: f64) -> f64 {
    let pulse = phase.sin().max(0.0).powi(2);
    SNAG + (1.0 - SNAG) * 4.0 * pulse
}

/// `_wander`: mostly straight, now and then a jink.
fn wander(y: f64, seed: f64) -> f64 {
    let w = y * 9.0 + seed;
    (3.0 * w).sin() * w.sin().powi(6)
}

/// The drops on the glass, and what the player's eye did last.
#[derive(Debug)]
pub struct LensWater {
    drops: Vec<Drop>,
    /// Seconds while it has been wet.
    clock: f64,
    wade_carry: f64,
    rng: u64,
    was_under: bool,
    look: Option<[f64; 2]>,
}

impl Default for LensWater {
    fn default() -> LensWater {
        LensWater {
            drops: Vec::new(),
            clock: 0.0,
            wade_carry: 0.0,
            rng: 0x9E37_79B9_7F4A_7C15,
            was_under: false,
            look: None,
        }
    }
}

impl LensWater {
    /// Whether there is water on the glass.
    pub fn active(&self) -> bool {
        !self.drops.is_empty()
    }

    /// Dry, as before Play.
    pub fn clear(&mut self) {
        self.drops.clear();
        self.wade_carry = 0.0;
        self.was_under = false;
        self.look = None;
    }

    /// `_draw_lens_water`: `dt` seconds on, the eye under water or not, the
    /// player wading, looking along (angle, pitch).
    pub fn frame(&mut self, dt: f64, under: bool, wading: bool, look: [f64; 2]) {
        if under {
            self.drops.clear();
            self.wade_carry = 0.0;
        } else if self.was_under {
            self.surfaced();
        }
        self.was_under = under;
        if wading && !under {
            self.standing_in_water(dt);
        }
        let before = self.look.replace(look);
        if self.drops.is_empty() {
            return;
        }
        let motion = match before {
            Some(was) if dt > 1.0e-4 => {
                use std::f64::consts::PI;
                let turn = (look[0] - was[0] + PI).rem_euclid(2.0 * PI) - PI;
                let full = TURN_FOR_FULL_PUSH * dt;
                // Turning right lowers the angle; looking up moves the view
                // up the screen.
                [-turn / full, -(look[1] - was[1]) / full]
            }
            _ => [0.0; 2],
        };
        self.update(dt, motion);
    }

    /// 0..1.
    fn random(&mut self) -> f64 {
        // xorshift64*: only looks depend on it.
        self.rng ^= self.rng >> 12;
        self.rng ^= self.rng << 25;
        self.rng ^= self.rng >> 27;
        (self.rng.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11) as f64 / (1u64 << 53) as f64
    }

    fn uniform(&mut self, [lo, hi]: [f64; 2]) -> f64 {
        lo + (hi - lo) * self.random()
    }

    fn drop(&mut self, x: f64, y: f64, r: f64, deadline: f64) -> Drop {
        Drop {
            x,
            y,
            x0: x,
            r,
            wet: 1.0,
            phase: self.random() * TAU,
            gap: r * self.uniform(TRAIL_GAP),
            seed: self.random() * 100.0,
            life: None,
            speed: 0.0,
            dry: DRY_SECONDS[0] + (DRY_SECONDS[1] - DRY_SECONDS[0]) * (r / RUN_RADIUS).min(1.0),
            deadline,
            fade_for: FADE_SECONDS,
            strength: 1.0,
        }
    }

    /// `surfaced`: splashed all over, in place of what was there.
    fn surfaced(&mut self) {
        self.drops.clear();
        let [lo, hi] = SPLASH_RADIUS;
        for _ in 0..SPLASH_DROPS {
            let r = lo + (hi - lo) * self.random().powf(SPLASH_BIAS);
            let (x, y) = (self.random(), self.random() * 0.92);
            let d = self.drop(x, y, r, self.clock + LENS_WATER_SECONDS);
            self.drops.push(d);
        }
        self.merge();
    }

    /// `standing_in_water`: drops land on the lower half.
    fn standing_in_water(&mut self, dt: f64) {
        self.wade_carry += WADE_PER_SECOND * dt.clamp(0.0, 0.25);
        while self.wade_carry >= 1.0 {
            self.wade_carry -= 1.0;
            let r = self.uniform(WADE_RADIUS);
            let (x, y) = (self.random(), self.uniform(WADE_BAND));
            let mut d = self.drop(x, y, r, self.clock + WADE_SECONDS);
            d.fade_for = WADE_FADE;
            d.strength = WADE_STRENGTH;
            d.dry = d.dry.min(WADE_SECONDS);
            if self.drops.len() >= MAX_DROPS {
                // The smallest gives way.
                let least = (0..self.drops.len()).min_by(|&a, &b| self.drops[a].r.total_cmp(&self.drops[b].r));
                self.drops.remove(least.unwrap_or(0));
            }
            self.drops.push(d);
        }
    }

    fn update(&mut self, dt: f64, mut motion: [f64; 2]) {
        let dt = dt.clamp(0.0, 0.25);
        self.clock += dt;
        let m = motion[0].hypot(motion[1]);
        if m > 1.0 {
            motion = motion.map(|v| v / m);
        }
        let mut beads = Vec::new();
        let mut kept = Vec::with_capacity(self.drops.len());
        for mut d in std::mem::take(&mut self.drops) {
            if self.clock >= d.deadline {
                continue;
            }
            let fades = d.life.as_mut().is_some_and(|l| {
                *l -= dt;
                *l <= 0.0
            });
            d.wet -= if fades { dt * 1.5 } else { dt / d.dry };
            if d.wet <= 0.0 {
                continue;
            }
            let running = d.r > PIN_RADIUS;
            let mut speed = run_speed(d.r);
            if running {
                d.phase += dt * TAU * SLIP_RATE * (1.0 + (d.r / RUN_RADIUS).min(1.0));
                speed *= slip(d.phase);
            }
            let dy = speed * dt;
            d.y += dy;
            // The air pushes it back against the camera's movement.
            let push = AIR_PUSH * (d.r / RUN_RADIUS).min(1.5) * dt;
            d.x0 -= motion[0] * push;
            d.y -= motion[1] * push;
            d.x = d.x0 + if running { WANDER * wander(d.y, d.seed) } else { 0.0 };
            d.speed = speed;
            if running {
                d.gap -= dy;
                if d.gap <= 0.0 {
                    d.gap = d.r * self.uniform(TRAIL_GAP);
                    let b = d.r * self.uniform(TRAIL_BEAD);
                    // Behind its tail, just clear of it.
                    let back = (d.r + b) * 0.85 + d.r * (d.stretch() - 1.0);
                    let mut bead = self.drop(d.x, d.y - back, b, d.deadline);
                    bead.life = Some(self.uniform(TRAIL_LIFE));
                    (bead.wet, bead.fade_for, bead.strength) = (d.wet, d.fade_for, d.strength);
                    beads.push(bead);
                    d.r = (d.r * d.r - b * b).max(PIN_RADIUS * PIN_RADIUS * 0.5).sqrt();
                }
            }
            let off = d.y - d.r > 1.0 || d.y + d.r < 0.0 || d.x + d.r < -0.1 || d.x - d.r > 1.1;
            if !off {
                kept.push(d);
            }
        }
        beads.truncate(MAX_DROPS.saturating_sub(kept.len()));
        kept.append(&mut beads);
        self.drops = kept;
        self.merge();
        if self.drops.is_empty() {
            self.clock = 0.0;
        }
    }

    /// `_merge`: drops that touch run together into one.
    fn merge(&mut self) {
        let drops = &mut self.drops;
        let mut gone = vec![false; drops.len()];
        for i in 0..drops.len() {
            if gone[i] {
                continue;
            }
            for j in i + 1..drops.len() {
                let (a, b) = (&drops[i], &drops[j]);
                if gone[j] || (a.x - b.x).hypot(a.y - b.y) >= (a.r + b.r) * 0.8 {
                    continue;
                }
                // Area adds; the bigger keeps its place and its way.
                let (big, small) = if a.r >= b.r { (i, j) } else { (j, i) };
                let s = drops[small].clone();
                let d = &mut drops[big];
                d.r = d.r.hypot(s.r);
                d.wet = d.wet.max(s.wet);
                d.life = d.life.zip(s.life).map(|(a, b)| a.max(b));
                d.dry = d.dry.max(s.dry);
                d.strength = d.strength.max(s.strength);
                if s.deadline < d.deadline {
                    (d.deadline, d.fade_for) = (s.deadline, s.fade_for);
                }
                gone[small] = true;
                if big == j {
                    break;
                }
            }
        }
        let mut k = 0;
        drops.retain(|_| {
            k += 1;
            !gone[k - 1]
        });
    }

    /// `frame`: per drop x, y (up), radius, wetness, stretch, for the pass.
    pub fn rows(&self) -> impl Iterator<Item = [f32; 8]> + '_ {
        self.drops.iter().map(|d| {
            let fade = ((d.deadline - self.clock) / d.fade_for).clamp(0.0, 1.0);
            let wet = d.wet.clamp(0.0, 1.0) * d.strength * fade;
            [d.x, 1.0 - d.y, d.r, wet, d.stretch(), 0.0, 0.0, 0.0].map(|v| v as f32)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f64 = 1.0 / 60.0;

    fn wet() -> LensWater {
        let mut l = LensWater::default();
        l.frame(DT, true, false, [0.0; 2]);
        assert!(!l.active(), "no drops on a lens in the water");
        l.frame(DT, false, false, [0.0; 2]);
        l
    }

    /// `diff/python/emit_lens_water_fixtures.py`: speeds, slips, wanders,
    /// and drops advanced without a bead (what chance has no part in).
    #[test]
    fn drops_run_as_pythons_do() {
        let text = include_str!("../../../tests/diff/fixtures/water/lens.json");
        let v: fio_json::Value = fio_json::parse(text).unwrap();
        let list = |v: &fio_json::Value| -> Vec<f64> {
            v.as_array().unwrap().iter().map(|x| x.as_f64().unwrap()).collect()
        };
        let near = |a: f64, b: f64| assert!((a - b).abs() < 1e-9, "{a} {b}");
        for r in v.get("functions").unwrap().as_array().unwrap() {
            let r = list(r);
            near(run_speed(r[0]), r[1]);
            near(slip(r[0] * 100.0), r[2]);
            near(wander(r[0], r[0] * 50.0), r[3]);
        }
        let mut l = LensWater::default();
        for d in v.get("start").unwrap().as_array().unwrap() {
            let d = list(d);
            let mut n = l.drop(d[0], d[1], d[2], d[5]);
            (n.phase, n.seed, n.gap) = (d[3], d[4], 1.0e9);
            l.drops.push(n);
        }
        for step in v.get("steps").unwrap().as_array().unwrap() {
            l.update(0.05, [0.6, -1.4]);
            let want = step.as_array().unwrap();
            let rows: Vec<_> = l.rows().collect();
            assert_eq!(rows.len(), want.len());
            for (row, want) in rows.iter().zip(want) {
                let want = list(want);
                near(f64::from(row[0] - want[0] as f32), 0.0);
                near(f64::from(row[1] - (1.0 - want[1]) as f32), 0.0);
                for k in 2..5 {
                    near(f64::from(row[k] - want[k] as f32), 0.0);
                }
            }
        }
    }

    #[test]
    fn surfacing_wets_the_glass_and_it_is_dry_in_time() {
        let mut l = wet();
        assert!(l.drops.len() > 20 && l.drops.len() <= MAX_DROPS);
        let mut t = 0.0;
        while l.active() {
            l.frame(DT, false, false, [0.0; 2]);
            assert!(l.drops.len() <= MAX_DROPS);
            t += DT;
        }
        assert!(t > 2.0 && t <= LENS_WATER_SECONDS + 2.0 * DT, "{t}");
    }

    #[test]
    fn going_under_again_clears_it() {
        let mut l = wet();
        l.frame(DT, true, true, [0.0; 2]);
        assert!(!l.active());
    }

    #[test]
    fn wading_wets_the_lower_half_alone() {
        assert!(wets_bottom_half(0.5, false) && !wets_bottom_half(0.49, false));
        assert!(!wets_bottom_half(1.0, true));
        let mut l = LensWater::default();
        for _ in 0..600 {
            l.frame(DT, false, true, [0.0; 2]);
            assert!(l.drops.iter().all(|d| d.y > 0.45 && d.strength <= WADE_STRENGTH));
        }
        assert!((2..=12).contains(&l.drops.len()));
    }

    #[test]
    fn turning_pushes_the_drops_back() {
        let mean = |l: &LensWater| l.drops.iter().map(|d| d.x0).sum::<f64>() / l.drops.len() as f64;
        let mut still = wet();
        let mut turned = wet();
        for k in 1..12 {
            still.frame(DT, false, false, [0.0; 2]);
            // To the right.
            turned.frame(DT, false, false, [-0.1 * f64::from(k), 0.0]);
        }
        assert!(mean(&turned) < mean(&still) - 0.001);
    }
}
