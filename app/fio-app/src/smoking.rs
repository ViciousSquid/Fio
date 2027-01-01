//! Smoking (Rust only; owner, 2027-01-01): the cigarette does nothing as a
//! weapon, so whoever holds the attack button with it in hand takes a drag.
//! The hand comes up to the mouth, which is under the view: one sees the
//! finger that holds the cigarette, too near to be sharp, and the cigarette
//! going away from it, its end in the middle. The end glows for as long as
//! one breathes in; then the hand goes down and the smoke
//! comes out. A cigarette burns all the while, too: a thread of smoke rises
//! from it. It crackles as one breathes in, and one hears the breath go out
//! with the smoke. That is the HUD's alone; what stays in the air of it is the
//! match's (`fio_sim::smoke`).
//!
//! Lengths are in heights of the view, from its middle, y down.

use std::collections::VecDeque;

use egui::{pos2, vec2, Color32, Mesh, Painter, Pos2, Rect, TextureHandle, Vec2};

/// The picture of the item this is for. The hand itself is two photographs,
/// at rest and at the mouth, and what glows in each.
pub(crate) const PICTURE: &str = fio_sim::smoke::PICTURE;
const REST: Cut = Cut {
    path: "assets/sprites/smoking_rest.png",
    size: vec2(2000.0, 1720.0),
    tip: vec2(574.0, 56.0),
    grip: vec2(675.0, 445.0),
    most: 0.24,
};
const REST_EMBER: Cut = Cut {
    path: "assets/sprites/smoking_rest_ember.png",
    size: vec2(300.0, 180.0),
    tip: vec2(134.0, 56.0),
    grip: vec2(235.0, 445.0),
    most: 0.24,
};
const MOUTH: Cut = Cut {
    path: "assets/sprites/smoking_mouth.png",
    size: vec2(2500.0, 1260.0),
    tip: vec2(570.0, 50.0),
    grip: vec2(745.0, 610.0),
    most: LONG[1],
};
const MOUTH_EMBER: Cut = Cut {
    path: "assets/sprites/smoking_mouth_ember.png",
    size: vec2(340.0, 220.0),
    tip: vec2(150.0, 50.0),
    grip: vec2(325.0, 610.0),
    most: LONG[1],
};
/// What is heard of it: the end that burns, the lips that let go, the breath.
pub(crate) const CRACKLES: &str = "smoking_drag.ogg";
const LETS_GO: &str = "smoking_air.ogg";
/// The breath, and how many seconds of it there are.
const BREATHES: [(f32, &str); 4] = [
    (1.0, "smoking_breath1.ogg"),
    (1.9, "smoking_breath2.ogg"),
    (2.8, "smoking_breath3.ogg"),
    (3.8, "smoking_breath4.ogg"),
];
/// Seconds the hand takes up and down.
const RISES: f32 = fio_sim::smoke::RISES as f32;
const LOWERS: f32 = 0.85;
/// A click alone is a short drag. One may hold it there for as long as one
/// likes, and the longer, the more smoke comes out: to what lungs take.
const SHORTEST: f32 = fio_sim::smoke::SHORTEST as f32;
const LUNGS: f32 = fio_sim::smoke::LUNGS as f32;
/// At rest and at the mouth: how long the cigarette is from its end to the
/// fingers, and how far it leans, in degrees.
const LONG: [f32; 2] = [0.165, 0.325];
const LEANS: [f32; 2] = [14.5, 9.0];
/// The end at rest: from the right of the view, and from its middle down.
const ASIDE: Vec2 = vec2(0.265, -0.005);
/// How far up the hand is as the one photograph gives way to the other.
const TURNS: [f32; 2] = [0.47, 0.66];
/// Where the breath comes from.
const LIPS: Vec2 = vec2(0.03, 0.56);
/// A clock that stood still, or was not looked at, so long goes on afresh.
const GAP: f64 = 0.5;

/// A bit of smoke: where, which way, how wide, how old and how long it lasts.
#[derive(Clone, Copy, Debug)]
struct Puff {
    at: Vec2,
    goes: Vec2,
    wide: f32,
    age: f32,
    lasts: f32,
    seed: f32,
    /// How much thinner it is the wider it gets, and how light it is.
    thins: f32,
    light: f32,
}

/// What there is to hear since it was last asked for.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Heard {
    pub(crate) crackles: bool,
    /// Sounds that begin now, and how loud.
    pub(crate) begins: Vec<(&'static str, f64)>,
}

#[derive(Default)]
pub(crate) struct Smoking {
    /// The attack button is down, and nothing else has a use for it.
    pub(crate) wants: bool,
    /// How far up the hand is, from 0 to 1 and not yet eased.
    up: f32,
    /// A click is a whole drag: until it has had its time.
    drag: bool,
    /// Seconds breathed in, and those still to be breathed out; how much
    /// of all there can be that breath is.
    lungs: f32,
    out: f32,
    big: f32,
    glow: f32,
    thread: VecDeque<Puff>,
    breath: Vec<Puff>,
    /// Bits of smoke due, and a number for each.
    due: [f32; 2],
    count: u32,
    last: Option<f64>,
    /// Where the burning end was.
    tip: Option<Vec2>,
    smoke: Option<TextureHandle>,
    /// It crackled in the last step; what is to be heard.
    crackled: bool,
    heard: Heard,
}

/// How long one breathes out what was breathed in for so many seconds.
fn breath_of(seconds: f32) -> f32 {
    0.5 + seconds.min(LUNGS) * 0.53
}

/// Slow at both ends.
fn eased(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// A number from 0 to 1 for each `n`.
fn chance(n: u32) -> f32 {
    let mut h = n.wrapping_mul(0x9e37_79b9) ^ 0x5bd1_e995;
    h = (h ^ (h >> 15)).wrapping_mul(0x85eb_ca6b);
    h = (h ^ (h >> 13)).wrapping_mul(0xc2b2_ae35);
    (h ^ (h >> 16)) as f32 / u32::MAX as f32
}

/// Air that turns: three waves that do not go together, from -1 to 1.
fn stir(t: f32, seed: f32) -> f32 {
    let wave = |k: f32, s: f32| (t * k + seed * s).sin();
    wave(1.7, 6.1) * 0.5 + wave(3.9, 11.3) * 0.3 + wave(8.3, 17.9) * 0.2
}

impl Smoking {
    /// Whether the hand is not where it is otherwise held.
    pub(crate) fn lifted(&self) -> bool {
        self.up > 0.0
    }

    /// How much of the crosshair there is: none behind the cigarette.
    pub(crate) fn aims(&self) -> f32 {
        1.0 - (self.up * 3.0).min(1.0)
    }

    /// Put away.
    pub(crate) fn rest(&mut self) {
        *self = Smoking {
            wants: self.wants,
            smoke: self.smoke.take(),
            ..Default::default()
        };
    }

    /// What is to be heard. It is silent if nobody looked at it meanwhile.
    pub(crate) fn heard(&mut self) -> Heard {
        std::mem::take(&mut self.heard)
    }

    /// Where the cigarette is, this far up; `rest`: where its end is then.
    fn held(&self, rest: Vec2, now: f64) -> Held {
        let t = eased(self.up);
        // The arm turns in the elbow: sideways first, and a little low.
        let x = eased(self.up * 1.12);
        let bow = (t * std::f32::consts::PI).sin() * 0.05;
        // No hand is quite still, and one sees it the more the nearer it is.
        let time = now as f32;
        let calm = mix(0.0015, 0.004, t);
        let sway = vec2(stir(time * 0.5, 1.0), stir(time * 0.6, 2.0)) * calm;
        let leans = mix(LEANS[0], LEANS[1], t) + stir(time * 0.45, 3.0) * 0.5;
        let (s, c) = leans.to_radians().sin_cos();
        let tip = vec2(mix(rest.x, 0.0, x), mix(rest.y, 0.0, t) + bow) + sway;
        Held {
            tip,
            grip: tip + vec2(s, c) * mix(LONG[0], LONG[1], t),
        }
    }

    /// So much later. `rest` as [`Self::held`]'s.
    fn step(&mut self, now: f64, rest: Vec2) {
        let last = self.last.replace(now).unwrap_or(now);
        let dt = (now - last) as f32;
        if !(0.0..=GAP as f32).contains(&dt) {
            (self.thread, self.breath) = Default::default();
            return;
        }
        let there = self.up >= 0.97;
        self.drag = self.wants || self.drag && self.lungs < SHORTEST;
        let up = if self.drag { dt / RISES } else { -dt / LOWERS };
        self.up = (self.up + up).clamp(0.0, 1.0);
        let breathes = there && self.drag;
        if breathes {
            self.lungs = (self.lungs + dt).min(LUNGS);
        } else if self.crackled {
            self.heard.begins.push((LETS_GO, 1.0));
        }
        (self.crackled, self.heard.crackles) = (breathes, breathes);
        let (glow, fast) = if breathes { (1.0, 5.0) } else { (0.16, 1.4) };
        self.glow += (glow - self.glow) * (1.0 - (-fast * dt).exp());
        // Out it comes once the hand is out of its way.
        if !self.drag && self.lungs > 0.0 && self.up < 0.42 {
            self.big = self.lungs / LUNGS;
            self.out = breath_of(self.lungs);
            // (The first of it at once, with the sound.)
            self.due[1] = 1.0;
            let sound = BREATHES.iter().find(|b| b.0 >= self.out);
            let sound = sound.unwrap_or(&BREATHES[3]).1;
            let loud = 0.65 + 0.35 * f64::from(self.big);
            self.heard.begins.push((sound, loud));
            self.lungs = 0.0;
        }
        let h = self.held(rest, now);
        let tip = h.tip;
        // The thread.
        let was = self.tip.replace(tip).unwrap_or(tip);
        self.due[0] += dt * 90.0;
        while self.due[0] >= 1.0 {
            self.due[0] -= 1.0;
            // (As long ago as the end was there.)
            let ago = self.due[0] / 90.0;
            let back = if dt > 0.0 { (ago / dt).min(1.0) } else { 0.0 };
            self.thread.push_back(Puff {
                at: tip + (was - tip) * back - vec2(0.0, 0.2 * ago),
                goes: vec2(0.0, -0.2),
                wide: 0.0022 * (h.grip - h.tip).length() / LONG[0],
                age: ago,
                lasts: 2.4,
                seed: now as f32 - ago,
                thins: 0.0,
                light: 1.0,
            });
        }
        for p in &mut self.thread {
            p.age += dt;
            // Smooth at first; the higher, the more it curls.
            let curls = (p.age * 0.9).powi(2).min(1.6);
            p.at += (p.goes + vec2(stir(p.seed * 1.6 - p.age * 1.1, 0.4) * 0.07 * curls, 0.0)) * dt;
            p.wide += dt * (0.004 + 0.012 * curls);
        }
        while self.thread.front().is_some_and(|p| p.age > p.lasts) {
            self.thread.pop_front();
        }
        // The breath.
        if self.out > 0.0 {
            self.out -= dt;
            let big = self.big;
            self.due[1] += dt * (50.0 + 30.0 * big) * (self.out * 2.0).clamp(0.3, 1.0);
            while self.due[1] >= 1.0 {
                self.due[1] -= 1.0;
                self.count += 1;
                let r = [0, 1, 2, 3].map(|k| chance(self.count * 4 + k));
                // (Nobody blows a long breath straight ahead.)
                let wanders = stir(now as f32 * 1.6, 7.0) * 0.9 * big;
                let aside = (r[1] - 0.5) * (0.4 + 1.5 * big) + wanders;
                self.breath.push(Puff {
                    at: LIPS + vec2((r[0] - 0.5) * 0.03, 0.0),
                    goes: vec2(aside, -1.25 - r[2] * (0.7 + 0.5 * big)),
                    wide: (0.022 + r[3] * 0.02) * (0.9 + 1.1 * big),
                    age: 0.0,
                    lasts: (1.6 + r[0] * 1.1) * (1.0 + 0.9 * big),
                    seed: r[1] * 50.0,
                    thins: 1.7 * big,
                    light: 1.0 - 0.3 * big * chance(self.count * 7 + 3),
                });
            }
        }
        for p in &mut self.breath {
            p.age += dt;
            // The air takes its speed, and then it only rises.
            p.goes *= (-2.7 * dt).exp();
            p.goes += vec2(stir(p.age * 2.0, p.seed) * 0.3, -0.06) * dt;
            p.at += p.goes * dt;
            p.wide += dt * 0.26 / (0.7 + p.age);
        }
        self.breath.retain(|p| p.age < p.lasts);
    }

    /// The hand, its glow and the smoke in the view `one`; `rest` is where
    /// any item's picture (`still`) would be. `hand` gives a picture by its
    /// path, so much smaller, and as light if it is an ember.
    pub(crate) fn draw(
        &mut self,
        painter: &Painter,
        one: Rect,
        now: f64,
        (still, rest): (&TextureHandle, Rect),
        mut hand: impl FnMut(&str, f32, bool) -> Option<TextureHandle>,
    ) {
        let high = one.height();
        let middle = one.center();
        // (Put away or taken out: it is under the view.)
        let under = (rest.bottom() - one.bottom()).max(0.0) / high;
        self.wants &= under <= 0.0;
        let right = (rest.right() + 20.0 - middle.x) / high;
        let tip = vec2(right - ASIDE.x, ASIDE.y + under * 1.7);
        self.step(now, tip);
        let held = self.held(tip, now);
        let to = |v: Vec2| middle + v * high;
        let turned = eased((self.up - TURNS[0]) / (TURNS[1] - TURNS[0]));
        let glow = self.glow * (1.0 + 0.1 * stir(now as f32 * 6.0, 3.0));
        let mut seen = false;
        // The far one stays whole under the near one until that hides it.
        for (cut, ember, share) in [
            (REST, REST_EMBER, if turned < 1.0 { 1.0 } else { 0.0 }),
            (MOUTH, MOUTH_EMBER, turned),
        ] {
            let mut put = |cut: Cut, light: bool, share: f32| {
                let smaller = (cut.most * high / (cut.grip - cut.tip).length()).min(1.0);
                // (Both are read as it is taken out: none is missed halfway.)
                let Some(t) = hand(cut.path, smaller, light) else {
                    return false;
                };
                if share > 0.0 {
                    painter.add(held.mesh(&cut, t.id(), share, to));
                }
                true
            };
            seen |= put(cut, false, share);
            put(ember, true, share * glow.clamp(0.0, 1.0));
        }
        if !seen {
            let all = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            painter.image(still.id(), rest, all, Color32::WHITE);
        }
        // Its light on the air and on the fingers.
        let long = (held.grip - held.tip) * high;
        let ember = to(held.tip) + long * 0.07;
        for (wide, [r, g, b], from) in [
            (0.75, [34.0, 11.0, 2.0], 0.3),
            (0.2, [64.0, 19.0, 3.0], 0.2),
        ] {
            let k = ((glow - from) / (1.0 - from)).clamp(0.0, 1.1);
            let c = [r, g, b].map(|v: f32| (v * k) as u8);
            painter.add(shine(ember, long.length() * wide, c));
        }
        let smoke = self.smoke.get_or_insert_with(|| {
            painter
                .ctx()
                .load_texture("smoke", puff_picture(), egui::TextureOptions::LINEAR)
        });
        painter.add(thread(&self.thread, to, high));
        painter.add(breath(&self.breath, smoke.id(), to, high));
    }
}

/// A photograph cut out: its size, and where in it the burning end is and
/// where the fingers have the cigarette. `most`: the longest it is drawn
/// between the two.
struct Cut {
    path: &'static str,
    size: Vec2,
    tip: Vec2,
    grip: Vec2,
    most: f32,
}

/// Where the cigarette is.
struct Held {
    tip: Vec2,
    grip: Vec2,
}

impl Held {
    /// Where the place `at` of `cut` is, with its cigarette on this one.
    fn place(&self, cut: &Cut, at: Vec2) -> Vec2 {
        let (a, b) = (cut.grip - cut.tip, self.grip - self.tip);
        let (c, s) = (
            a.dot(b) / a.length_sq(),
            (a.x * b.y - a.y * b.x) / a.length_sq(),
        );
        let v = at - cut.tip;
        self.tip + vec2(v.x * c - v.y * s, v.x * s + v.y * c)
    }

    fn mesh(
        &self,
        cut: &Cut,
        picture: egui::TextureId,
        share: f32,
        to: impl Fn(Vec2) -> Pos2,
    ) -> Mesh {
        let mut m = Mesh::with_texture(picture);
        for uv in [
            vec2(0.0, 0.0),
            vec2(1.0, 0.0),
            vec2(1.0, 1.0),
            vec2(0.0, 1.0),
        ] {
            m.vertices.push(egui::epaint::Vertex {
                pos: to(self.place(cut, uv * cut.size)),
                uv: uv.to_pos2(),
                color: Color32::from_white_alpha((share * 255.0) as u8),
            });
        }
        m.add_triangle(0, 1, 2);
        m.add_triangle(0, 2, 3);
        m
    }
}

/// Light added to what is there, brightest in the middle.
fn shine(at: Pos2, wide: f32, [r, g, b]: [u8; 3]) -> Mesh {
    const ROUND: u32 = 24;
    const RINGS: [(f32, f32); 4] = [(0.25, 0.72), (0.5, 0.3), (0.75, 0.08), (1.0, 0.0)];
    let light = |k: f32| {
        let c = [r, g, b].map(|v| (f32::from(v) * k) as u8);
        Color32::from_rgba_premultiplied(c[0], c[1], c[2], 0)
    };
    let mut m = Mesh::default();
    m.colored_vertex(at, light(1.0));
    for (ring, (far, k)) in (0u32..).zip(RINGS) {
        for i in 0..ROUND {
            let (s, c) = (i as f32 / ROUND as f32 * std::f32::consts::TAU).sin_cos();
            m.colored_vertex(at + vec2(c, s) * far * wide, light(k));
            let (a, b) = (1 + ring * ROUND + i, 1 + ring * ROUND + (i + 1) % ROUND);
            match ring {
                0 => m.add_triangle(0, a, b),
                _ => {
                    m.add_triangle(a - ROUND, a, b);
                    m.add_triangle(a - ROUND, b, b - ROUND);
                }
            }
        }
    }
    m
}

fn grey(alpha: f32, light: f32) -> Color32 {
    let [r, g, b] = [214.0, 218.0, 224.0].map(|v: f32| (v * light) as u8);
    Color32::from_rgba_unmultiplied(r, g, b, (alpha.clamp(0.0, 1.0) * 255.0) as u8)
}

/// A ribbon through the puffs, its edges soft.
fn thread(puffs: &VecDeque<Puff>, to: impl Fn(Vec2) -> Pos2, high: f32) -> Mesh {
    let mut m = Mesh::default();
    for (i, p) in puffs.iter().enumerate() {
        let (a, b) = (
            &puffs[i.saturating_sub(1)],
            &puffs[(i + 1).min(puffs.len() - 1)],
        );
        let along = (b.at - a.at).normalized();
        let aside = match along == Vec2::ZERO {
            true => vec2(1.0, 0.0),
            false => along.rot90(),
        };
        let wide = p.wide * high;
        // Thinner the wider it is, and gone at the end.
        let share = p.age / p.lasts;
        // (So much smoke for so much time: thin where the hand went fast.)
        let drawn = (0.0045 / (b.at - a.at).length().max(1e-4)).min(1.0);
        let alpha = 0.42 * (0.004 / (p.wide + 0.002)).min(1.0).sqrt() * (1.0 - share) * drawn;
        let at = to(p.at);
        let n = m.vertices.len() as u32;
        for (k, shade) in [(-1.0, 0.0), (-0.3, alpha), (0.3, alpha), (1.0, 0.0)] {
            m.colored_vertex(at + aside * wide * k, grey(shade, 1.0));
        }
        for k in (0..3).filter(|_| i > 0) {
            m.add_triangle(n + k - 4, n + k - 3, n + k);
            m.add_triangle(n + k - 3, n + k + 1, n + k);
        }
    }
    m
}

fn breath(puffs: &[Puff], smoke: egui::TextureId, to: impl Fn(Vec2) -> Pos2, high: f32) -> Mesh {
    let mut m = Mesh::with_texture(smoke);
    for p in puffs {
        let share = p.age / p.lasts;
        let thin = (0.085 / p.wide).min(1.0).powf(p.thins);
        let alpha = 0.13 * thin * (p.age * 9.0).min(1.0) * (1.0 - share).powf(1.4);
        let (s, c) = (p.seed + p.age * 0.35 * (p.seed - 25.0).signum()).sin_cos();
        let (at, wide) = (to(p.at), p.wide * high);
        let n = m.vertices.len() as u32;
        for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            m.vertices.push(egui::epaint::Vertex {
                pos: at + vec2(x * c - y * s, x * s + y * c) * wide,
                uv: pos2(x * 0.5 + 0.5, y * 0.5 + 0.5),
                color: grey(alpha, p.light),
            });
        }
        m.add_triangle(n, n + 1, n + 2);
        m.add_triangle(n, n + 2, n + 3);
    }
    m
}

/// A cloud: rough in the middle, nothing at the edge.
fn puff_picture() -> egui::ColorImage {
    const N: usize = 96;
    let at = |x: i32, y: i32, of: i32| {
        chance((x.rem_euclid(of) + y.rem_euclid(of) * 57 + of * 7919) as u32)
    };
    let noise = |x: f32, y: f32, of: i32| {
        let (x, y) = (x * of as f32, y * of as f32);
        let (i, j) = (x.floor() as i32, y.floor() as i32);
        let (u, v) = (eased(x.fract()), eased(y.fract()));
        let row = |j| mix(at(i, j, of), at(i + 1, j, of), u);
        mix(row(j), row(j + 1), v)
    };
    let texel = |n: usize| {
        let (x, y) = ((n % N) as f32 / N as f32, (n / N) as f32 / N as f32);
        let far = vec2(x - 0.5, y - 0.5).length() * 2.0;
        let rough = noise(x, y, 4) * 0.5 + noise(x, y, 9) * 0.3 + noise(x, y, 19) * 0.2;
        let body =
            (1.0 - far + (rough - 0.5) * 0.8).clamp(0.0, 1.0) * (1.0 - far).clamp(0.0, 1.0).sqrt();
        Color32::from_white_alpha((eased(body * 1.3) * 255.0) as u8)
    };
    egui::ColorImage::new([N, N], (0..N * N).map(texel).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: Vec2 = vec2(0.62, -0.005);

    /// Seconds of sixty frames each.
    fn goes_on(s: &mut Smoking, clock: &mut f64, seconds: f64) {
        for _ in 0..(seconds * 60.0) as usize {
            *clock += 1.0 / 60.0;
            s.step(*clock, AT);
        }
    }

    #[test]
    fn held_it_comes_up_to_the_middle_glows_and_goes_down_again() {
        let (mut s, mut clock) = (Smoking::default(), 5.0);
        goes_on(&mut s, &mut clock, 1.0);
        assert!(!s.lifted() && s.glow < 0.2 && !s.thread.is_empty());
        // At rest it is where the HUD has it.
        assert!((s.held(AT, clock).tip - AT).length() < 0.003);
        s.wants = true;
        goes_on(&mut s, &mut clock, 2.0);
        let tip = s.held(AT, clock).tip;
        assert!(tip.length() < 0.01, "{tip:?}");
        assert!(s.glow > 0.9 && s.breath.is_empty() && s.aims() == 0.0);
        s.wants = false;
        goes_on(&mut s, &mut clock, 0.8);
        assert!(!s.breath.is_empty(), "breathed out");
        goes_on(&mut s, &mut clock, 6.0);
        assert!(!s.lifted() && s.breath.is_empty() && s.glow < 0.25);
    }

    #[test]
    fn a_click_is_a_whole_drag() {
        let (mut s, mut clock) = (Smoking::default(), 5.0);
        s.wants = true;
        goes_on(&mut s, &mut clock, 0.1);
        s.wants = false;
        let (mut most, mut glow) = (0.0f32, 0.0f32);
        for _ in 0..240 {
            goes_on(&mut s, &mut clock, 1.1 / 60.0);
            (most, glow) = (most.max(s.up), glow.max(s.glow));
        }
        assert!(most == 1.0 && glow > 0.8, "{most} {glow}");
        assert!(!s.lifted());
    }

    /// It stays there, burning, for as long as the button is down; then the
    /// longer that was, the more comes out and the longer: to a limit.
    #[test]
    fn the_longer_it_is_held_the_more_smoke_there_is() {
        let held = |seconds: f64| {
            let (mut s, mut clock) = (Smoking::default(), 5.0);
            s.wants = true;
            goes_on(&mut s, &mut clock, seconds);
            assert!(
                s.up == 1.0 && s.glow > 0.8 && s.breath.is_empty(),
                "{seconds}"
            );
            assert!(s.heard().crackles);
            s.wants = false;
            let (mut out, mut wide, mut sound) = (0.0, 0.0f32, None);
            for _ in 0..600 {
                goes_on(&mut s, &mut clock, 1.1 / 60.0);
                out += if s.out > 0.0 { 1.0f32 / 60.0 } else { 0.0 };
                wide = wide.max(s.breath.iter().map(|p| p.wide * p.wide).sum());
                let breath = |b: &(&'static str, f64)| (b.0 != LETS_GO).then_some(b.0);
                sound = sound.or(s.heard().begins.iter().find_map(breath));
            }
            (out, wide, sound.unwrap())
        };
        let all = [1.4, 3.0, 4.6, 7.0].map(held);
        for two in all.windows(2) {
            assert!(
                two[1].0 > two[0].0 + 0.5 && two[1].1 > two[0].1 * 1.3,
                "{all:?}"
            );
            assert_ne!(two[0].2, two[1].2);
        }
        let more = held(30.0);
        assert!((more.0 - all[3].0).abs() < 0.05 && more.1 < all[3].1 * 1.1);
        assert_eq!(more.2, all[3].2);
    }

    /// It crackles for as long as one breathes in, then the lips let go, and
    /// the breath is heard as the smoke comes out.
    #[test]
    fn what_is_heard_goes_with_what_is_seen() {
        let (mut s, mut clock) = (Smoking::default(), 5.0);
        let (mut crackled, mut begun) = (0, Vec::new());
        for n in 0..300 {
            s.wants = (30..150).contains(&n);
            goes_on(&mut s, &mut clock, 1.1 / 60.0);
            let heard = s.heard();
            assert!(!heard.crackles || s.drag && s.up >= 0.97, "{n}");
            crackled += usize::from(heard.crackles);
            for b in heard.begins {
                assert_eq!(b.0 != LETS_GO, s.breath.len() == 1, "{n}");
                begun.push((n, b.0));
            }
        }
        assert!((80..90).contains(&crackled), "{crackled}");
        assert!(
            matches!(begun[..], [(150, LETS_GO), (170..=185, _)]),
            "{begun:?}"
        );
        assert_eq!(s.heard(), Heard::default());
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        for file in BREATHES.map(|b| b.1).into_iter().chain([CRACKLES, LETS_GO]) {
            assert!(root.join("assets/sounds").join(file).is_file(), "{file}");
        }
    }

    /// Where a photograph ends is never in the view, wide or narrow: it goes
    /// on under it, and on the right there is nothing at its edge.
    #[test]
    fn the_hand_is_never_seen_cut_off() {
        let mut s = Smoking::default();
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        for cut in [REST, MOUTH] {
            let bytes = std::fs::read(root.join(cut.path)).unwrap();
            let picture = crate::settings_ui::png_rgba(&bytes).unwrap();
            let [w, h] = picture.resolution();
            assert_eq!(vec2(w as f32, h as f32), cut.size, "{}", cut.path);
            let edge = (0..h).map(|y| picture.pixels()[y * w + w - 1].a());
            assert_eq!(edge.max(), Some(0), "{}", cut.path);
        }
        for half in [0.67, 0.89, 1.2] {
            for n in 0..=100 {
                s.up = n as f32 / 100.0;
                let h = s.held(vec2(half - ASIDE.x, ASIDE.y), 0.0);
                for (cut, from, seen) in [
                    (REST, 900.0, s.up < TURNS[1]),
                    (MOUTH, 60.0, s.up > TURNS[0]),
                ] {
                    let low = h.place(&cut, vec2(from, cut.size.y)).y;
                    let ok = !seen || low > 0.499;
                    assert!(ok, "{} {half} {n}: ends at {low}", cut.path);
                }
            }
        }
    }
}
