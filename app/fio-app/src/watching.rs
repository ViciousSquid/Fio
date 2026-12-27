//! Spectating (Rust only; owner, 2026-12-27; `docs/PARITY.md`, "Spectating"):
//! whoever watches a match sees it through a fighter's eyes, with what that
//! one has on the HUD, or from behind it with the camera turned about it by
//! the mouse. The game says who there is to see (`spectate <who> ...`).

use egui::{vec2, Align2, Color32, FontId, Painter, Rect};
use fio_sim::session::Eye;
use fio_world::{Handle, World};

use crate::{App, CameraMode};

/// Seconds without the mouse after which the camera goes back behind.
const RESTS: f64 = 5.0;
/// How fast it does, and how fast a look follows the one watched.
const EASE: f64 = 3.0;
const FOLLOW: f64 = 12.0;
/// From behind it looks down a little.
const DOWN: f64 = -0.17;
const STEEP: f64 = 1.4;
/// The controls come, stay and go, in seconds.
const COMES: f64 = 0.4;
const STAYS: f64 = 4.0;
const GOES: f64 = 1.0;
/// Farther than this in one frame it has been put there, not walked.
const JUMP: f64 = 200.0;

/// What the HUD shows of the one watched.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Has {
    pub(crate) health: f64,
    pub(crate) ammo: i64,
    /// The slot of the weapon in its hand; a flyer has none.
    pub(crate) slot: Option<usize>,
    pub(crate) flies: bool,
}

/// What the mouse and the keys ask for.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Asks {
    pub(crate) left: bool,
    pub(crate) right: bool,
    pub(crate) free: bool,
    pub(crate) mouse: (f64, f64),
}

#[derive(Default)]
pub(crate) struct Watching {
    /// Whom there is to see; empty: nobody spectates.
    who: Vec<Handle>,
    /// What else the game has to say on its keys.
    more: String,
    /// Who is watched, and whether from behind.
    at: Option<Handle>,
    behind: bool,
    /// The camera's own angle and pitch, how far back it is (a share) and how
    /// long the mouse has rested.
    look: [f64; 2],
    reach: f64,
    rested: f64,
    /// Where the one watched was.
    was: Option<[f64; 3]>,
    /// Its name, and how long the controls have been shown.
    name: String,
    shown: f64,
    has: Option<Has>,
    /// The right button and Space, until the next frame.
    pub(crate) right: bool,
    space: bool,
}

/// The way from `a` to `b` round the circle, the short one.
fn turn(a: f64, b: f64) -> f64 {
    let t = std::f64::consts::TAU;
    (b - a + t / 2.0).rem_euclid(t) - t / 2.0
}

impl Watching {
    /// Somebody spectates.
    pub(crate) fn on(&self) -> bool {
        !self.who.is_empty()
    }

    /// Who is watched.
    pub(crate) fn at(&self) -> Option<Handle> {
        self.at
    }

    /// Who is not to be seen: one does not see oneself.
    pub(crate) fn unseen(&self) -> Option<Handle> {
        self.at.filter(|_| !self.behind)
    }

    /// These are to be seen from now on; with none it is over.
    pub(crate) fn see(&mut self, who: Vec<Handle>, more: &str) {
        let new = !self.on();
        if who.is_empty() {
            *self = Watching::default();
            return;
        }
        self.at = self.at.filter(|h| who.contains(h));
        (self.who, self.more) = (who, more.into());
        if new {
            self.shown = 0.0;
        }
    }

    fn go(&mut self, to: Option<Handle>, behind: bool) {
        (self.at, self.behind, self.was) = (to, behind, None);
        (self.reach, self.rested, self.shown) = (0.0, RESTS, 0.0);
        self.has = None;
    }

    /// The one after who is watched; `first` if nobody is.
    fn next(&self, first: Option<Handle>) -> Option<Handle> {
        match self.at.and_then(|h| self.who.iter().position(|w| *w == h)) {
            Some(i) => Some(self.who[(i + 1) % self.who.len()]),
            None => first.or(self.who.first().copied()),
        }
    }

    /// The buttons and the mouse of a frame of `dt` seconds; `first` is who
    /// is looked at as one flies about.
    pub(crate) fn ask(&mut self, asks: Asks, first: Option<Handle>, dt: f64) {
        self.shown += dt;
        if asks.free && self.at.is_some() {
            return self.go(None, false);
        }
        if asks.left {
            // (From behind one it is that one's eyes first.)
            let to = if self.behind {
                self.at
            } else {
                self.next(first)
            };
            self.go(to, false);
        } else if asks.right {
            let to = if self.at.is_some() && !self.behind {
                self.at
            } else {
                self.next(first)
            };
            self.go(to, true);
        }
        let (dx, dy) = asks.mouse;
        if self.behind && (dx, dy) != (0.0, 0.0) {
            let k = fio_sim::session::MOUSE_SENSITIVITY;
            self.look[0] -= dx * k;
            self.look[1] = (self.look[1] - dy * k).clamp(-STEEP, STEEP);
            self.rested = 0.0;
        } else {
            self.rested += dt;
        }
    }

    /// The camera's angle and pitch this frame, for one at `pos` that looks
    /// along `angle` and `pitch`.
    fn turned(&mut self, pos: [f64; 3], angle: f64, pitch: f64, dt: f64) -> [f64; 2] {
        let far = |was: [f64; 3]| {
            (0..3)
                .map(|k| (was[k] - pos[k]).powi(2))
                .sum::<f64>()
                .sqrt()
        };
        let fresh = self.was.is_none_or(|was| far(was) > JUMP);
        self.was = Some(pos);
        let to = [angle, if self.behind { DOWN } else { pitch }];
        if fresh {
            self.look = to;
        } else if !self.behind || self.rested >= RESTS {
            let k = 1.0 - (-dt * if self.behind { EASE } else { FOLLOW }).exp();
            self.look[0] += turn(self.look[0], to[0]) * k;
            self.look[1] += (to[1] - self.look[1]) * k;
        }
        self.look
    }

    /// How much is seen of the controls: 0 to 1.
    fn alpha(&self) -> f64 {
        let t = self.shown;
        (t / COMES)
            .min((COMES + STAYS + GOES - t) / GOES)
            .clamp(0.0, 1.0)
    }

    fn controls(&self) -> String {
        let own: &[&str] = match (self.at.is_some(), self.behind) {
            (false, _) => &[
                "Left click: a player's eyes",
                "Right click: follow a player",
            ],
            (_, false) => &[
                "Left click: next player",
                "Right click: from behind",
                "Space: fly free",
            ],
            (_, true) => &[
                "Mouse: look round",
                "Right click: next player",
                "Left click: their eyes",
                "Space: fly free",
            ],
        };
        let more = Some(&self.more[..]).filter(|m| !m.is_empty());
        own.iter()
            .copied()
            .chain(more)
            .collect::<Vec<_>>()
            .join("      ")
    }

    /// The name and the controls, over the Play view.
    pub(crate) fn draw(&self, painter: &Painter, view: Rect) {
        let alpha = self.alpha() as f32;
        if !self.on() || alpha <= 0.0 {
            return;
        }
        painter.ctx().request_repaint();
        let unit = view.height() / 720.0;
        let text = |up: f32, size: f32, text: &str, colour: Color32| {
            // (No wider than the view.)
            let wide = text.len() as f32 * size * 0.5;
            let font = FontId::proportional(
                size * unit * (view.width() * 0.94 / (wide * unit).max(1.0)).min(1.0),
            );
            let at = view.center_bottom() - vec2(0.0, up * unit);
            let ink = |c: Color32| c.gamma_multiply(alpha);
            painter.text(
                at + vec2(2.0, 2.0) * unit,
                Align2::CENTER_BOTTOM,
                text,
                font.clone(),
                ink(Color32::BLACK),
            );
            painter.text(at, Align2::CENTER_BOTTOM, text, font, ink(colour));
        };
        let title = if self.at.is_some() {
            &self.name
        } else {
            "Spectating"
        };
        text(118.0, 34.0, title, Color32::from_rgb(255, 150, 40));
        text(90.0, 18.0, &self.controls(), Color32::WHITE);
    }
}

fn props(world: &World, h: Handle) -> Option<&fio_json::Map> {
    world.things.row(h).map(|r| &world.things.props[r])
}

/// What monster `h` has, as a player's HUD says it.
fn what_it_has(s: &fio_sim::session::PlaySession, world: &World, h: Handle) -> Option<Has> {
    use fio_sim::items::ITEM_IDS;
    let p = props(world, h)?;
    let stock = s.monsters.ai.stock(world, h);
    let flies = fio_ai::props::monster_type(p) == "flying";
    let items = &s.players.arms.items;
    let slot_of = |id: &str| ITEM_IDS.iter().position(|i| *i == id);
    let carried = stock.carried();
    let slot = slot_of(stock.in_hand())
        .filter(|&i| carried.count(ITEM_IDS[i]) > 0)
        // (It has not fired yet: what it would take up.)
        .or_else(|| slot_of(fio_sim::monster_arms::choose(&stock, items, 400.0)?.id))
        .or_else(|| ITEM_IDS.iter().position(|i| carried.count(i) > 0))
        .filter(|_| !flies);
    let rockets = slot
        .and_then(|i| items.by_slot(i)?.weapon.as_ref())
        .is_some_and(|w| w.rockets);
    let dead = p.get("dead").is_some_and(fio_json::Value::truthy);
    Some(Has {
        health: if dead {
            0.0
        } else {
            stock.health().max(0) as f64
        },
        ammo: if rockets {
            carried.count(fio_ai::supplies::ROCKETS)
        } else {
            stock.ammo()
        }
        .max(0),
        slot,
        flies,
    })
}

impl App {
    /// `spectate <who> ... [| more]`, `spectate off`.
    pub(crate) fn cmd_spectate(&mut self, a: &str) {
        if !self.require_play("spectate") {
            return;
        }
        let (who, more) = a.split_once('|').unwrap_or((a, ""));
        let names: Vec<&str> = who
            .split_whitespace()
            .filter(|w| !w.eq_ignore_ascii_case("off"))
            .collect();
        let of = |name: &&str| match fio_app::console::find_object(&self.ed.world, name) {
            Some(fio_world::ObjectRef::Thing(h)) => Some(h),
            _ => None,
        };
        let all: Vec<Handle> = names.iter().filter_map(of).collect();
        self.log("Info", format!("{} to spectate", all.len()));
        self.watching.see(all, more.trim());
    }

    /// The frame's buttons, mouse and keys, if somebody spectates: what is
    /// left of them is the free flight's.
    pub(crate) fn feed_watching(
        &mut self,
        held: &mut fio_sim::session::Held,
        mouse: &mut (f64, f64),
        dt: f64,
    ) {
        if !self.watching.on() {
            return;
        }
        let space = std::mem::replace(&mut self.watching.space, held.jump);
        let was = self.watching.at();
        let asks = Asks {
            left: std::mem::take(&mut self.shot),
            right: std::mem::take(&mut self.watching.right),
            free: held.jump && !space,
            mouse: *mouse,
        };
        let first = self.looked_at();
        self.watching.ask(asks, first, dt);
        if was.is_some() || self.watching.at().is_some() {
            *mouse = (0.0, 0.0);
            *held = Default::default();
        }
    }

    /// Which of those to see is nearest the middle of the view.
    fn looked_at(&self) -> Option<Handle> {
        let cam = self.play_cam?;
        let f = cam.forward();
        let along = |h: &Handle| {
            let at = self.scene.entities.pos(self.scene.entities.row(*h)?);
            let d = [0, 1, 2].map(|k| at[k] - f64::from(cam.pos[k]));
            let long = d.iter().map(|v| v * v).sum::<f64>().sqrt().max(1.0);
            Some((0..3).map(|k| d[k] * f64::from(f[k])).sum::<f64>() / long)
        };
        let all = self
            .watching
            .who
            .iter()
            .filter_map(|h| Some((*h, along(h)?)));
        all.max_by(|a, b| a.1.total_cmp(&b.1)).map(|(h, _)| h)
    }

    /// The camera of who is watched, instead of the player's own.
    pub(crate) fn watched_camera(&mut self, dt: f64) -> Option<(crate::gfx::Camera, CameraMode)> {
        self.scene.watched = self.watching.unseen();
        let h = self.watching.at()?;
        let world = &self.ed.world;
        let entities = &self.scene.entities;
        let (row, p) = (entities.row(h)?, props(world, h)?);
        let s = self.session.as_mut()?;
        let rise = |p| fio_ai::constants::monster_eye_rise(p);
        let mut pos = entities.pos(row);
        pos[1] += rise(p);
        let angle = entities.monster_angle(row).to_radians();
        // Up or down to whom it is after.
        let pitch = (s.monsters.ai.after(world, h))
            .and_then(|foe| {
                let mut at = entities.pos(entities.row(foe)?);
                at[1] += rise(props(world, foe)?);
                let d = [0, 1, 2].map(|k| at[k] - pos[k]);
                Some(d[1].atan2(d[0].hypot(d[2]).max(1.0)))
            })
            .unwrap_or(0.0);
        let w = &mut self.watching;
        w.name = p
            .get("name")
            .and_then(fio_json::Value::as_str)
            .unwrap_or("")
            .into();
        let [angle, pitch] = w.turned(pos, angle, pitch, dt);
        w.has = what_it_has(s, world, h);
        Some(if w.behind {
            let eye = s.behind(world, pos, angle, pitch, &mut w.reach, dt);
            (crate::camera_from_eye(&eye), CameraMode::ThirdPerson)
        } else {
            let eye = Eye {
                pos,
                angle,
                pitch,
                basis: None,
            };
            (crate::camera_from_eye(&eye), CameraMode::FirstPerson)
        })
    }

    /// Flying free again begins where the camera was.
    pub(crate) fn leave_watched(&mut self, from: Option<crate::gfx::Camera>) {
        let (Some(cam), Some(s)) = (from, self.session.as_mut()) else {
            return;
        };
        let b = &mut s.players.body;
        let up = fio_math::DVec3::from(fio_sim::session::eye_of(b).pos) - b.pos.as_dvec3();
        b.pos = (fio_math::DVec3::from(cam.pos.map(f64::from)) - up).as_vec3();
        b.velocity = fio_math::Vec3::ZERO;
        (b.angle, b.pitch) = (
            std::f64::consts::FRAC_PI_2 - f64::from(cam.yaw),
            f64::from(cam.pitch),
        );
    }

    pub(crate) fn watched_has(&self) -> Option<Has> {
        self.watching.at.and(self.watching.has)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(n: u32) -> Vec<Handle> {
        (0..n).map(|slot| Handle { slot, gen: 1 }).collect()
    }

    #[test]
    fn clicks_go_from_player_to_player_and_space_leaves_them() {
        let who = all(3);
        let mut w = Watching::default();
        w.see(who.clone(), "V: join");
        let left = Asks {
            left: true,
            ..Asks::default()
        };
        let right = Asks {
            right: true,
            ..Asks::default()
        };
        let seen = |w: &Watching| (w.at, w.behind);
        w.ask(left, Some(who[2]), 0.1);
        assert_eq!(
            (seen(&w), w.unseen()),
            ((Some(who[2]), false), Some(who[2]))
        );
        w.ask(left, Some(who[2]), 0.1);
        assert_eq!(seen(&w), (Some(who[0]), false));
        w.ask(right, None, 0.1);
        assert_eq!((seen(&w), w.unseen()), ((Some(who[0]), true), None));
        w.ask(right, None, 0.1);
        assert_eq!(seen(&w), (Some(who[1]), true));
        w.ask(left, None, 0.1);
        assert_eq!(seen(&w), (Some(who[1]), false));
        // Who leaves the match is watched no more.
        w.see(who[..1].to_vec(), "");
        assert_eq!(seen(&w), (None, false));
        w.ask(right, None, 0.1);
        w.ask(
            Asks {
                free: true,
                ..Asks::default()
            },
            None,
            0.1,
        );
        assert_eq!(w.at, None);
        w.see(Vec::new(), "");
        assert!(!w.on());
    }

    /// The mouse turns the camera about; five seconds after, it goes back.
    #[test]
    fn the_camera_goes_back_behind_five_seconds_after_the_mouse() {
        let mut w = Watching::default();
        w.see(all(1), "");
        w.ask(
            Asks {
                right: true,
                ..Asks::default()
            },
            None,
            0.0,
        );
        let at = [0.0; 3];
        assert_eq!(w.turned(at, 1.0, 0.0, 0.1), [1.0, DOWN]);
        w.ask(
            Asks {
                mouse: (-500.0, 100.0),
                ..Asks::default()
            },
            None,
            0.1,
        );
        let there = w.turned(at, 1.0, 0.0, 0.1);
        assert!((there[0] - 2.0).abs() < 1e-9 && there[1] < DOWN);
        for _ in 0..48 {
            w.ask(Asks::default(), None, 0.1);
            assert_eq!(w.turned(at, 1.0, 0.0, 0.1), there);
        }
        let mut last = 2.0;
        for i in 0..40 {
            w.ask(Asks::default(), None, 0.1);
            let [a, _] = w.turned(at, 1.0, 0.0, 0.1);
            assert!(a <= last && (i > 2 || a > 1.3), "not at once: {a}");
            last = a;
        }
        assert!((last - 1.0).abs() < 0.01);
    }

    #[test]
    fn the_controls_come_and_go() {
        let mut w = Watching::default();
        w.see(all(1), "V: join");
        assert_eq!(w.alpha(), 0.0);
        w.ask(Asks::default(), None, 1.0);
        assert_eq!(w.alpha(), 1.0);
        assert!(w.controls().ends_with("V: join"));
        w.ask(Asks::default(), None, 6.0);
        assert_eq!(w.alpha(), 0.0);
        w.ask(
            Asks {
                left: true,
                ..Asks::default()
            },
            None,
            0.0,
        );
        w.ask(Asks::default(), None, 1.0);
        assert_eq!(w.alpha(), 1.0);
    }
}
