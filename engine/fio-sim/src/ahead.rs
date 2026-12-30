//! One's own steps before the host has said so (`crate::together`).
//!
//! What a guest does comes back in a frame a little later. The view does not
//! wait for that: after each tick a copy of one's own body goes on from where
//! the world has it, by everything done since that is in no frame yet, and
//! the eye is where the copy is. It begins at the true body each time, so
//! that a wrong guess never grows; and it only looks: nothing of the world is
//! touched, no number drawn, nothing set off.
//!
//! Where the frames then say otherwise (a rocket's push, two inputs in one
//! tick), the eye does not jump: what is missing melts away. The place one
//! is seen from is all that does; the way one looks and shoots is as it is.
//!
//! One's own shot is seen and heard at once too: its flash, its light and its
//! sound, and not again when the frame with it comes. Whom it hits, what is
//! left to shoot and where a rocket flies is the frames' alone.

use fio_math::DVec3;
use fio_physics::gravity_frame;
use fio_physics::rules::SV_GRAVITY;
use fio_physics::{GravityState, Ground, MoveInput, Player, Scene};
use fio_world::{Handle, World};

use crate::input::Action;
use crate::session::{eye_of, turned, PlaySession, PUT_THERE, TICK_DT};
use crate::together::SeatInput;

/// No more ticks than these are guessed: then one stands until a frame comes.
const FAR: usize = 30;
/// What is left of an error after another tick.
const MELTS: f64 = 0.8;
/// So near to an open portal the portals decide where one is.
const NEAR_HOLE: f64 = 96.0;

/// What was done in a tick that is in no frame yet.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Open {
    pub look: (f64, f64),
    turn: (f64, f64),
    go: MoveInput,
    click: bool,
    /// Another weapon was asked for.
    switches: bool,
    /// Its shot was seen and heard already.
    pub shot: bool,
}

impl Open {
    pub fn of(does: &SeatInput) -> Open {
        let i = &does.input;
        let next = i.does(Action::NextWeapon) || i.does(Action::PrevWeapon);
        Open {
            click: does.click,
            switches: next || !i.slots.is_empty(),
            shot: false,
            look: i.look,
            turn: i.turn,
            go: MoveInput {
                x: i.move_x as f32,
                z: i.move_z as f32,
                jump: i.does(Action::Jump),
                crouch: i.does(Action::Crouch),
                sprint: i.does(Action::Sprint),
            },
        }
    }
}

/// How far the frames were from what was shown.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Errors {
    /// How often it was looked at, and how often something was missing.
    pub looked: u64,
    pub wrong: u64,
    /// All of it, and the most at once.
    pub sum: f64,
    pub most: f64,
    /// Shots that were shown at once, and those of them that never were.
    pub shots: u64,
    pub blanks: u64,
}

#[derive(Debug, Default)]
pub(crate) struct Ahead {
    /// It is shown so now.
    on: bool,
    /// Where the copy's eye came to, and what of the errors is still to melt.
    end: DVec3,
    off: DVec3,
    /// The eye as shown at one's own last two ticks, and how far it is
    /// between them.
    was: DVec3,
    now: DVec3,
    part: f64,
    /// Where the true body was, and at which tick.
    body: DVec3,
    ran: u64,
    /// The shot of the tick that runs was seen and heard already.
    pub heard: bool,
    /// Inputs sent since it was looked at last.
    pub fresh: usize,
    /// What one stands on, and where that was.
    lift: Option<(Handle, DVec3)>,
    pub errors: Errors,
}

/// What `sounds` were only in one player's ears comes from `at`, where they
/// are.
pub(crate) fn from_there(sounds: &mut [crate::sounds::SoundRequest], at: [f64; 3]) {
    for s in sounds {
        if let crate::sounds::SoundRequest::Play(p) = s {
            if p.position.is_none() && p.owner.is_none() && !p.global {
                p.position = Some(at);
            }
        }
    }
}

fn v3(a: [f64; 3]) -> DVec3 {
    DVec3::from_array(a)
}

impl PlaySession {
    /// The mover the player at `place` stands on, and where it is.
    fn stands_on(&self, place: usize) -> Option<(Handle, DVec3)> {
        use fio_physics::MoverRuntime;
        let Some(Ground::Brush(h)) = self.players[place].body.ground_object else {
            return None;
        };
        let at = self.gameplay.state.movers.runtime(h)?;
        Some((h, v3(at.centre)))
    }

    /// Whether this machine's player is moved ahead of the frames now.
    fn may_foresee(&self, place: usize) -> bool {
        let p = &self.players[place];
        let at = p.pos();
        let near = |lo: [f64; 3], hi: [f64; 3]| {
            (0..3).all(|k| at[k] > lo[k] - NEAR_HOLE && at[k] < hi[k] + NEAR_HOLE)
        };
        !(p.vitals.dead
            || p.gui.holds_player()
            || p.gui.pointer.is_some()
            || self.cutscene.takes_view()
            || p.passage.is_some()
            || self.portals.holes().iter().any(|h| near(h.lo, h.hi)))
    }

    /// After a frame's ticks, where this machine is a guest's: its player's
    /// view goes on by what the host has not said yet. `part`: how much of
    /// one's own next tick has gone by.
    pub fn foresee(&mut self, world: &World, part: f64) {
        let place = self.seat();
        let Some(mut t) = self.together.take() else {
            return;
        };
        let (fresh, news) = (std::mem::take(&mut t.ahead.fresh), t.ahead.ran != t.ran);
        t.ahead.part = part.clamp(0.0, 1.0);
        if t.follows() && t.foresees && (news || fresh > 0) {
            let may = self.may_foresee(place);
            let drawn = v3(self.render_eye_of(place).pos);
            let ends = match may {
                true => {
                    self.shoot_ahead(place, t.open(), fresh);
                    self.go_ahead(world, place, t.open())
                }
                false => Vec::new(),
            };
            let body = v3(self.players[place].pos());
            let lift = self.stands_on(place);
            let a = &mut t.ahead;
            let ticks = t.ran.saturating_sub(a.ran).max(1) as f64;
            let put = (body - a.body).length() > PUT_THERE * ticks;
            // (With what carries one, all that is shown goes along.)
            if let (Some((h, at)), Some((on, was))) = (lift, a.lift) {
                let by = if h == on { at - was } else { DVec3::ZERO };
                (a.end, a.was, a.now) = (a.end + by, a.was + by, a.now + by);
            }
            (a.body, a.ran, a.lift) = (body, t.ran, lift);
            if !may {
                a.on = false;
            } else {
                // (`ends`: before any open input, and after each.)
                let known = ends.len() - 1 - fresh.min(ends.len() - 1);
                let end = ends[known];
                if a.on && !put {
                    let missing = a.end - end;
                    let far = missing.length();
                    if news {
                        a.errors.looked += 1;
                    }
                    if far > 0.01 {
                        a.errors.wrong += 1;
                        a.errors.sum += far;
                        a.errors.most = a.errors.most.max(far);
                    }
                    a.off += missing;
                } else {
                    // It begins where one was seen from last.
                    let off = drawn - end;
                    let near = off.length() < PUT_THERE && !put;
                    a.off = if near { off } else { DVec3::ZERO };
                    a.now = end + a.off;
                    a.was = a.now;
                }
                a.end = end;
                a.on = true;
                for end in &ends[known + 1..] {
                    a.off *= MELTS;
                    a.was = a.now;
                    (a.end, a.now) = (*end, *end + a.off);
                }
            }
        }
        self.together = Some(t);
    }

    /// The shots of the last `fresh` of `open` are seen and heard, where the
    /// frames will have them as far as can be told.
    fn shoot_ahead(&mut self, place: usize, open: &mut [Open], fresh: usize) {
        let from = open.len() - fresh.min(open.len());
        for k in from..open.len() {
            let p = &self.players[place];
            let Some(weapon) = p.arms.held_weapon().filter(|w| open[k].click && w.fires()) else {
                continue;
            };
            let busy = p.arms.switch.is_some()
                || p.arms.gui_lower != 0.0
                || open.iter().any(|o| o.switches);
            let holds = p.hands.held.is_some() || p.gui.focus.is_some();
            let shot = open[..k].iter().filter(|o| o.shot).count() as i64;
            let left = p.arms.shots_for(weapon) >= weapon.ammo_per_shot * (shot + 1);
            let wait = weapon.cooldown / p.arms.fires;
            let last = open[..k].iter().rposition(|o| o.shot);
            let since = match last {
                Some(at) => (k - at) as f64 * TICK_DT,
                None => self.clock + (k + 1) as f64 * TICK_DT - p.arms.last_shot,
            };
            if busy || holds || !left || since + 1e-6 < wait {
                continue;
            }
            let (sound, held) = (weapon.sound.clone(), !p.arms.uses_mouth());
            let eye = self.render_eye_of(place);
            let ahead = eye.dir();
            open[k].shot = true;
            if !sound.is_empty() {
                let play = crate::sounds::Play::new(sound, 1.0);
                let sounds = &mut self.gameplay.state.sounds;
                sounds.push(crate::sounds::SoundRequest::Play(play));
            }
            if held {
                let at = std::array::from_fn(|i| eye.pos[i] + 36.0 * ahead[i]);
                self.monsters.combat.flashes.note(at);
            }
        }
    }

    /// How many shots of the player at `place` were seen: those that are to
    /// come too, if they were.
    pub fn shots_seen(&self, place: usize) -> u64 {
        let early = self.together.as_ref().filter(|t| t.mine == place);
        self.players[place].arms.shots + early.map_or(0, |t| t.shots_early())
    }

    /// The player at `place` has had their turn to shoot, `shots` of theirs
    /// and `from` sounds having been before it. In a match on several
    /// machines what others do is heard from where they are, and what was
    /// heard already not again.
    pub(crate) fn hear_shots(&mut self, place: usize, shots: u64, from: usize) {
        let seat = self.seat();
        let Some(t) = self.together.as_mut() else {
            return;
        };
        let p = &self.players[place];
        let sounds = &mut self.gameplay.state.sounds;
        if place != seat {
            let from = from.min(sounds.len());
            return from_there(&mut sounds[from..], p.pos());
        }
        if !std::mem::take(&mut t.ahead.heard) {
            return;
        }
        t.ahead.errors.shots += 1;
        if p.arms.shots == shots {
            t.ahead.errors.blanks += 1;
            return;
        }
        let own = p.arms.held_weapon().map(|w| &w.sound[..]);
        let is = |s: &crate::sounds::SoundRequest| s.file().is_some() && s.file() == own;
        let first = sounds.iter().skip(from).position(is);
        if let Some(at) = first {
            sounds.remove(from + at);
        }
    }

    /// Where the eye of the player at `place` would be now, and after each of
    /// `open`, by a copy of its body.
    fn go_ahead(&self, world: &World, place: usize, open: &[Open]) -> Vec<DVec3> {
        let mut body: Player = self.players[place].body.clone();
        let mut ends = vec![v3(eye_of(&body).pos)];
        if open.is_empty() {
            return ends;
        }
        let state = self.gravity_of_seat;
        let bodies = self.props.colliders_seen(&body);
        let scene = Scene {
            world,
            grid: Some(&self.grid),
            moving: &self.moving,
            runtime: &self.gameplay.state.movers,
            terrain: self.terrain.as_deref().map(|t| t as _),
            solver: &self.solver,
            gravity: None,
            zero_g: false,
        };
        let extras = fio_physics::Extras {
            holes: self.portals.holes(),
            meshes: Some(&self.meshes),
            frame: None,
            bodies: &bodies,
        };
        for o in &open[..open.len().min(FAR)] {
            (body.angle, body.pitch) = turned(body.angle, body.pitch, o.look, o.turn, TICK_DT);
            let mut go = o.go;
            go.sprint = go.sprint != self.always_run;
            step(&mut body, state.as_ref(), go, &scene, &extras);
            ends.push(v3(eye_of(&body).pos));
        }
        ends.resize(open.len() + 1, ends[ends.len() - 1]);
        ends
    }

    /// Where the eye of the player at `place` is shown, if ahead of the
    /// frames.
    pub(crate) fn eye_ahead(&self, place: usize) -> Option<[f64; 3]> {
        let t = self.together.as_ref()?;
        let a = &t.ahead;
        if !a.on || t.mine != place {
            return None;
        }
        // (What one stands on is drawn on its way, between two ticks.)
        let drawn = a
            .lift
            .and_then(|(h, at)| Some(v3(self.motion.mover_drawn(h)?) - at));
        let at = a.was + (a.now - a.was) * a.part + drawn.unwrap_or(DVec3::ZERO);
        Some(at.to_array())
    }

    /// Where this machine's own eye is shown, if ahead of the frames.
    pub fn foreshown(&self) -> Option<[f64; 3]> {
        self.eye_ahead(self.seat())
    }

    /// What was shown wrongly so far.
    pub fn foreseen(&self) -> Errors {
        self.together
            .as_ref()
            .map_or(Errors::default(), |t| t.ahead.errors)
    }
}

/// One tick of `body`, as `player_phase` moves a player.
fn step(
    body: &mut Player,
    state: Option<&GravityState>,
    go: MoveInput,
    scene: &Scene<'_>,
    ex: &fio_physics::Extras<'_>,
) {
    match state {
        None => body.update_with(TICK_DT, go, scene, ex),
        Some(state) => {
            gravity_frame::step_player_with(body, state, TICK_DT, -SV_GRAVITY, go, scene, ex)
        }
    }
}
