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

/// Somebody blown to pieces within so many units of the camera, before it,
/// spatters it with blood: less from farther off.
const BLOOD_NEAR: f64 = 420.0;
const BLOOD_DROPS: [f64; 2] = [12.0, 42.0];
/// The small ones about each large one, and how large that is.
const BLOOD_ABOUT: usize = 3;
const BLOOD_LARGE: f64 = 0.017;
const BLOOD_RADIUS: [f64; 2] = [0.003, 0.034];
const BLOOD_SECONDS: f64 = 5.0;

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
    /// Not water.
    blood: bool,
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
    /// The time of the last of `Explosions::gibs` that was looked at.
    bled: f64,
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
            bled: 0.0,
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
        self.bled = 0.0;
    }

    /// Of those blown to pieces of late, where and when: who was near enough
    /// to `eye`, which looks along `to`, and since the last call.
    pub fn bloodied(&mut self, gibs: &[([f64; 3], f64)], eye: [f64; 3], to: [f64; 3]) {
        for (at, when) in gibs {
            if *when <= self.bled {
                continue;
            }
            let by: [f64; 3] = std::array::from_fn(|k| at[k] - eye[k]);
            let far = by.iter().map(|v| v * v).sum::<f64>().sqrt();
            let ahead = (0..3).map(|k| by[k] * to[k]).sum::<f64>();
            if far < BLOOD_NEAR && ahead > 0.3 * far {
                self.spattered(1.0 - far / BLOOD_NEAR);
            }
        }
        let last = gibs.iter().map(|g| g.1).fold(self.bled, f64::max);
        self.bled = last;
    }

    /// Blood on it, the more the nearer (0 to 1) it was.
    fn spattered(&mut self, near: f64) {
        let [few, most] = BLOOD_DROPS;
        for _ in 0..(few + (most - few) * near).round() as usize {
            if self.drops.len() >= MAX_DROPS {
                return;
            }
            let [lo, hi] = BLOOD_RADIUS;
            let r = lo + (hi - lo) * self.random().powf(SPLASH_BIAS) * (0.5 + 0.5 * near);
            let (x, y) = (self.random(), self.random() * 0.9);
            self.stains(x, y, r);
            for _ in 0..if r > BLOOD_LARGE { BLOOD_ABOUT } else { 0 } {
                let (way, far) = (self.random() * TAU, r * (1.9 + 2.2 * self.random()));
                let small = r * (0.10 + 0.22 * self.random());
                self.stains(x + far * way.cos() * 0.6, y + far * way.sin(), small);
            }
        }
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
            blood: false,
        }
    }

    fn stains(&mut self, x: f64, y: f64, r: f64) {
        if self.drops.len() < MAX_DROPS {
            let mut d = self.drop(x, y, r, self.clock + BLOOD_SECONDS);
            // (It is thicker than water, and dries later.)
            (d.blood, d.dry) = (true, 2.0 * BLOOD_SECONDS);
            self.drops.push(d);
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
            let mut speed = run_speed(d.r) * if d.blood { 0.5 } else { 1.0 };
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
                    bead.blood = d.blood;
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
                if gone[j] || a.blood != b.blood || (a.x - b.x).hypot(a.y - b.y) >= (a.r + b.r) * 0.8 {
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

    /// `frame`: per drop x, y (up), radius, wetness, stretch, and 1 for blood,
    /// for the pass.
    pub fn rows(&self) -> impl Iterator<Item = [f32; 8]> + '_ {
        self.drops.iter().map(|d| {
            let fade = ((d.deadline - self.clock) / d.fade_for).clamp(0.0, 1.0);
            let wet = d.wet.clamp(0.0, 1.0) * d.strength * fade;
            [d.x, 1.0 - d.y, d.r, wet, d.stretch(), f64::from(u8::from(d.blood)), 0.0, 0.0].map(|v| v as f32)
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

    /// Somebody bursts near by, before the camera: drops, red, once, and
    /// gone in the end. Not from far off or behind.
    #[test]
    fn who_bursts_near_by_leaves_blood_on_it() {
        let ahead = [1.0, 0.0, 0.0];
        let drops = |x: f64| {
            let mut l = LensWater::default();
            l.bloodied(&[([x, 0.0, 0.0], 1.0)], [0.0; 3], ahead);
            l
        };
        assert!(!drops(500.0).active() && !drops(-100.0).active());
        assert!(drops(100.0).drops.len() > drops(400.0).drops.len());
        let mut l = drops(100.0);
        assert!((12..=MAX_DROPS).contains(&l.drops.len()) && l.rows().all(|r| r[5] == 1.0));
        let before = l.drops.len();
        l.bloodied(&[([100.0, 0.0, 0.0], 1.0)], [0.0; 3], ahead);
        assert_eq!(l.drops.len(), before, "once");
        for _ in 0..(BLOOD_SECONDS / DT) as usize + 2 {
            l.frame(DT, false, false, [0.0; 2]);
        }
        assert!(!l.active());
    }

    /// A small drop hangs, a big one runs; left alone they run down the
    /// glass, and a thin one is gone.
    #[test]
    fn drops_run_by_their_size() {
        assert!(run_speed(0.002) < 0.01 && run_speed(0.02) < 0.1);
        assert!((run_speed(0.045) - 0.55).abs() < 1e-9 && (run_speed(0.2) - 0.9).abs() < 1e-9);
        assert!((0..100).all(|i| run_speed(0.001 * i as f64) <= run_speed(0.001 * (i + 1) as f64)));
        let mut l = LensWater::default();
        for (x, radius) in [(0.2, 0.005), (0.5, 0.045)] {
            let mut d = l.drop(x, 0.1, radius, 2.0);
            // (No beads left behind, which chance has a part in.)
            d.gap = 1.0e9;
            l.drops.push(d);
        }
        let at = |l: &LensWater| l.rows().map(|r| (r[0], 1.0 - r[1])).collect::<Vec<_>>();
        let before = at(&l);
        for _ in 0..10 {
            l.update(0.05, [0.0; 2]);
        }
        let after = at(&l);
        assert_eq!(after.len(), 2);
        let down = |i: usize| after[i].1 - before[i].1;
        assert!(down(1) > 0.05 && down(1) > 5.0 * down(0).abs(), "{before:?} {after:?}");
        assert!(after.iter().zip(&before).all(|(a, b)| (a.0 - b.0).abs() < 0.05));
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
