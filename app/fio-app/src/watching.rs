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
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Has {
    pub(crate) health: f64,
    pub(crate) ammo: i64,
    /// The slot of the weapon it shoots with; a flyer without one has its
    /// mouth.
    pub(crate) slot: Option<usize>,
    pub(crate) flies: bool,
    /// The keys it has, and the pictures shown as such (Haste's).
    pub(crate) keys: Vec<String>,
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
    /// A player is dead and sees their killer from behind (`deathcam`): what
    /// is said of it.
    death: Option<String>,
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

    /// A dead player watches their killer, or where they lie.
    pub(crate) fn dying(&self) -> bool {
        self.death.is_some()
    }

    #[cfg(test)]
    pub(crate) fn death(&self) -> Option<&str> {
        self.death.as_deref()
    }

    /// `killer`, if anybody, is followed from behind at once, and `said`.
    fn die(&mut self, killer: Option<Handle>, said: &str) {
        *self = Watching::default();
        self.go(killer, true);
        self.death = Some(said.into());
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

    /// The one after who is watched, or before; `first` if nobody is.
    fn next(&self, first: Option<Handle>, after: bool) -> Option<Handle> {
        let many = self.who.len();
        match self.at.and_then(|h| self.who.iter().position(|w| *w == h)) {
            Some(i) => Some(self.who[(i + if after { 1 } else { many - 1 }) % many]),
            None => first.or(self.who.first().copied()),
        }
    }

    /// The buttons and the mouse of a frame of `dt` seconds; `first` is who
    /// is looked at as one flies about.
    pub(crate) fn ask(&mut self, asks: Asks, first: Option<Handle>, dt: f64) {
        self.shown += dt;
        // (The dead only look round.)
        let asks = match self.death {
            Some(_) => Asks { mouse: asks.mouse, ..Asks::default() },
            None => asks,
        };
        // Space goes from their eyes to behind them, and on to free flight.
        if asks.free && self.at.is_some() {
            let to = self.at.filter(|_| !self.behind);
            return self.go(to, to.is_some());
        }
        if asks.left || asks.right {
            let to = self.next(first, asks.left);
            self.go(to, self.behind);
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

    /// What the keys do, beside the mouse's buttons.
    fn controls(&self) -> String {
        let space = match (self.at.is_some(), self.behind) {
            (false, _) => "Space: up      C: down",
            (_, false) => "Space: from behind",
            (_, true) => "Space: fly free",
        };
        let own = [space, &self.more];
        let own: Vec<&str> = own.into_iter().filter(|t| !t.is_empty()).collect();
        own.join("      ")
    }

    /// The name and the controls, over the Play view.
    pub(crate) fn draw(&self, painter: &Painter, view: Rect) {
        let alpha = self.alpha() as f32;
        if let Some(said) = &self.death {
            return draw_death(painter, view, said, &self.name, self.shown);
        }
        if !self.on() || alpha <= 0.0 {
            return;
        }
        painter.ctx().request_repaint();
        let unit = view.height() / 720.0;
        let text = |up: f32, size: f32, text: &str, colour: Color32| {
            // (No wider than the view.)
            let wide = text.len() as f32 * size * 0.4;
            let font = terminal(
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
        text(122.0, 44.0, title, Color32::from_rgb(255, 150, 40));
        text(44.0, 22.0, &self.controls(), Color32::WHITE);
        // The two buttons, each beside what it does.
        let font = terminal(30.0 * unit);
        let (high, gap) = (38.0 * unit, 8.0 * unit);
        let ink = |c: Color32| c.gamma_multiply(alpha);
        let said = ["Next player", "Previous player"].map(|t| {
            painter.layout_no_wrap(t.into(), font.clone(), ink(Color32::WHITE))
        });
        let wide = |n: usize| high + gap + said[n].size().x;
        let between = 40.0 * unit;
        let mut x = view.center().x - (wide(0) + between + wide(1)) / 2.0;
        let y = view.bottom() - 92.0 * unit;
        for (n, words) in said.iter().enumerate() {
            let icon = Rect::from_center_size(egui::pos2(x + high / 2.0, y), vec2(high, high));
            crate::key_hud::draw_mouse_button_icon(painter, icon, alpha, n == 0);
            let at = egui::pos2(x + high + gap, y - words.size().y / 2.0);
            let shade = ink(Color32::BLACK);
            painter.galley_with_override_text_color(
                at + vec2(2.0, 2.0) * unit,
                words.clone(),
                shade,
            );
            painter.galley(at, words.clone(), Color32::WHITE);
            x += wide(n) + between;
        }
    }
}

/// The font of Multiplayer's menu.
fn terminal(size: f32) -> FontId {
    FontId::new(size, egui::FontFamily::Name("terminal".into()))
}

/// The same of the killer's name below, which goes after eight seconds.
fn name_of_killer(t: f64) -> f64 {
    (9.0 - t).clamp(0.0, 1.0)
}

/// How much is seen of DEAD and who did it, `t` seconds after: they are out
/// of the killer's way before long.
fn words_of_death(t: f64) -> f64 {
    (4.0 - t).clamp(0.0, 1.0)
}

/// DEAD, who did it and with what, and the click that brings one back: with
/// nothing behind it.
fn draw_death(painter: &Painter, view: Rect, said: &str, killer: &str, t: f64) {
    let words = words_of_death(t);
    painter.ctx().request_repaint();
    let unit = view.height() / 720.0;
    let ink = |down: f32, size: f32, text: &str, colour: Color32, alpha: f64| {
        // (No wider than the view.)
        let wide = text.chars().count() as f32 * size * 0.4 * unit;
        let size = size * unit * (view.width() * 0.94 / wide.max(1.0)).min(1.0);
        let at = view.center() + vec2(0.0, down * unit);
        let font = terminal(size);
        let shade = at + vec2(2.0, 2.0) * unit;
        painter.text(shade, Align2::CENTER_CENTER, text, font.clone(), Color32::BLACK.gamma_multiply(alpha as f32));
        painter.text(at, Align2::CENTER_CENTER, text, font, colour.gamma_multiply(alpha as f32))
    };
    ink(-250.0, 124.0, "DEAD", Color32::from_rgb(232, 34, 24), words);
    ink(-180.0, 40.0, said, Color32::WHITE, words);
    // (Who is followed: for a little longer.)
    ink(222.0, 44.0, killer, Color32::from_rgb(255, 150, 40), name_of_killer(t));
    let word = ink(264.0, 32.0, "     to respawn", Color32::WHITE, 1.0);
    let high = 40.0 * unit;
    let at = egui::pos2(word.left() + 14.0 * unit, word.center().y);
    let icon = Rect::from_center_size(at, vec2(high, high));
    crate::key_hud::draw_mouse_button_icon(painter, icon, 1.0, true);
}

fn props(world: &World, h: Handle) -> Option<&fio_json::Map> {
    world.things.row(h).map(|r| &world.things.props[r])
}

/// Whether what a monster carries as `name` is among a player's keys.
fn is_key(name: &str) -> bool {
    let name = name.to_lowercase();
    name.contains("key") || name.ends_with(".png") || name.ends_with(".webp")
}

/// What monster `h` has, as a player's HUD says it.
fn what_it_has(s: &fio_sim::session::PlaySession, world: &World, h: Handle) -> Option<Has> {
    use fio_sim::items::ITEM_IDS;
    const LAUNCHER: usize = 2;
    let p = props(world, h)?;
    let stock = s.monsters.ai.stock(world, h);
    let flies = fio_ai::props::monster_type(p) == "flying";
    let items = &s.players.arms.items;
    let slot_of = |id: &str| ITEM_IDS.iter().position(|i| *i == id);
    let carried = stock.carried();
    let slot = slot_of(stock.in_hand())
        .filter(|&i| carried.count(ITEM_IDS[i]) > 0)
        // (A flyer whose launcher is empty is back to its mouth.)
        .filter(|&i| !flies || i != LAUNCHER || carried.count(fio_ai::supplies::ROCKETS) > 0)
        // (It has not fired yet: what it would take up.)
        .or_else(|| slot_of(fio_sim::monster_arms::choose(&stock, items, 400.0)?.id))
        .or_else(|| ITEM_IDS.iter().position(|i| carried.count(i) > 0).filter(|_| !flies));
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
        keys: carried.names().filter(|n| is_key(n)).map(String::from).collect(),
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

    /// `deathcam <killer or none> [| what is said [| who is dead]]`,
    /// `deathcam off [| who]`: the first player, unless one is named. It is
    /// seen at the machine they play at.
    pub(crate) fn cmd_deathcam(&mut self, a: &str) {
        if !self.require_play("deathcam") {
            return;
        }
        let (who, said) = a.split_once('|').unwrap_or((a, ""));
        let (said, dead) = match who.trim() {
            "off" => ("", said),
            _ => said
                .rsplit_once('|')
                .filter(|(_, dead)| fio_logic::player_word(dead.trim()).is_some())
                .unwrap_or((said, "")),
        };
        let dead = match dead.trim() {
            "" => Some(0),
            word => fio_logic::player_word(word),
        };
        let mut seen = false;
        if let Some(s) = self.session.as_mut() {
            let place = match dead {
                Some(0) => Some(0),
                id => id.and_then(|id| s.players.place(id)),
            };
            let Some(place) = place else {
                return self.log("Error", format!("deathcam: there is no player {}", a.trim()));
            };
            s.players.get_mut(place).expect("a place of theirs").deathcam = who.trim() != "off";
            seen = place == s.seat();
        }
        match who.trim() {
            _ if !seen => {}
            "" => self.log("Error", "Usage: deathcam <killer or none> [| what is said [| who is dead]], deathcam off [| who]   (example: deathcam Gooch | Killed by Gooch with Pistol)"),
            "off" => {
                if self.watching.dying() {
                    self.watching = Watching::default();
                }
            }
            who => {
                let killer = match fio_app::console::find_object(&self.ed.world, who) {
                    Some(fio_world::ObjectRef::Thing(h)) => Some(h),
                    _ => None,
                };
                self.watching.die(killer, said.trim());
            }
        }
    }

    /// The frame's buttons, mouse and keys, if somebody spectates: what is
    /// left of them is the free flight's.
    pub(crate) fn feed_watching(
        &mut self,
        s: &mut fio_sim::session::PlaySession,
        held: &mut fio_sim::session::Held,
        mouse: &mut (f64, f64),
        dt: f64,
    ) {
        if self.watching.dying() {
            // A click is the game's: it brings them back.
            if std::mem::take(&mut self.shot) {
                match s.together.is_some() {
                    true => self.game_input.tap("Mouse1"),
                    false => {
                        s.queue_game_key(0, "Mouse1", true);
                        s.queue_game_key(0, "Mouse1", false);
                    }
                }
            }
        } else if !self.watching.on() {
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
        let w = &self.watching;
        w.at.filter(|_| !w.dying()).and(w.has.clone())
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
        let space = Asks {
            free: true,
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
        assert_eq!(seen(&w), (Some(who[2]), false));
        // Space: from behind, where the buttons do the same, and away.
        w.ask(space, None, 0.1);
        assert_eq!((seen(&w), w.unseen()), ((Some(who[2]), true), None));
        w.ask(left, None, 0.1);
        assert_eq!(seen(&w), (Some(who[0]), true));
        w.ask(space, None, 0.1);
        assert_eq!(seen(&w), (None, false));
        w.ask(left, None, 0.1);
        assert_eq!(seen(&w), (Some(who[0]), false));
        w.ask(right, None, 0.1);
        // Who leaves the match is watched no more.
        w.see(who[..1].to_vec(), "");
        assert_eq!(seen(&w), (None, false));
        w.ask(right, None, 0.1);
        w.ask(space, None, 0.1);
        w.ask(space, None, 0.1);
        assert_eq!(w.at, None);
        w.see(Vec::new(), "");
        assert!(!w.on());
    }

    /// The mouse turns the camera about; five seconds after, it goes back.
    #[test]
    fn the_camera_goes_back_behind_five_seconds_after_the_mouse() {
        let mut w = Watching::default();
        w.see(all(1), "");
        w.go(Some(all(1)[0]), true);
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
    fn the_dead_follow_their_killer_and_look_round_only() {
        let mut w = Watching::default();
        let killer = all(1)[0];
        w.die(Some(killer), "Killed by Gooch with Pistol");
        assert_eq!([0.0, 3.0, 3.5, 9.0].map(words_of_death), [1.0, 1.0, 0.5, 0.0]);
        assert_eq!([0.0, 8.0, 8.5, 9.0].map(name_of_killer), [1.0, 1.0, 0.5, 0.0]);
        assert!(w.dying() && !w.on() && w.at() == Some(killer));
        assert_eq!(w.unseen(), None);
        w.turned([0.0; 3], 1.0, 0.0, 0.01);
        let asks = Asks {
            left: true,
            right: true,
            free: true,
            mouse: (100.0, 0.0),
        };
        w.ask(asks, None, 0.01);
        assert!(w.at() == Some(killer) && w.behind);
        assert_ne!(w.turned([0.0; 3], 1.0, 0.0, 0.01)[0], 1.0);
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
