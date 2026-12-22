//! Split screen's Player 2 (`LogicPlayer.player2`): a second body in the
//! same Play. It walks, swims, turns and rides as the first does, under its
//! own gravity (`update_player2`); doors give way to it.
//!
//! Where Python stops there, this goes on (PARITY, "Split screen"): movers
//! carry it, it goes through portals, and triggers take it as a player: what
//! they do happens to the player who touched them. Monsters, pickups and
//! the use key know Player 1 only, as in Python.

use crate::session::{PlaySession, TICK_DT};
use fio_physics::gravity_frame;
use fio_physics::gravity_volumes::AFFECTS_PLAYER;
use fio_physics::rules::SV_GRAVITY;
use fio_physics::{GravityState, MoveInput, Player, Scene};
use fio_world::World;

/// `game_state.set_p2_input(...)`: axes from -1 to 1, forward and left
/// positive, a look to the right and up positive.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Input {
    pub move_x: f64,
    pub move_z: f64,
    pub look_dx: f64,
    pub look_dy: f64,
    pub jump: bool,
    pub crouch: bool,
}

/// How far beside the PlayerStart Player 2 begins.
pub const BESIDE: f64 = 32.0;
/// `[Controls] p2_turn_sensitivity`, unless it is set.
pub const TURN_SENSITIVITY: f64 = 10.0;

#[derive(Debug)]
pub struct Player2 {
    pub body: Player,
    pub input: Input,
    pub turn_sensitivity: f64,
    pub health: f64,
    pub max_health: f64,
    pub dead: bool,
    /// Its eye before the latest tick, for the frames between two.
    pub(crate) prev_eye: [f64; 3],
    /// Where the portals last saw it (`Portals.prev_player_pos`).
    pub(crate) portal_pos: Option<[f64; 3]>,
    /// A trigger teleported it just now.
    pub(crate) teleported: bool,
    /// Which Player 2 this is, for the gravity that follows it.
    serial: u64,
}

impl Player2 {
    /// Put where it now is, not walked there: no portal was crossed on the
    /// way, and nothing is drawn between.
    pub(crate) fn put_there(&mut self) {
        self.portal_pos = None;
        self.prev_eye = crate::session::eye_of(&self.body).pos;
    }
}

impl PlaySession {
    pub fn player2(&self) -> Option<&Player2> {
        self.gameplay.state.player2.as_deref()
    }
    pub fn player2_mut(&mut self) -> Option<&mut Player2> {
        self.gameplay.state.player2.as_deref_mut()
    }

    /// `_toggle_splitscreen`'s Player 2: beside the PlayerStart, standing as
    /// Player 1 begins; or gone.
    pub fn set_player2(&mut self, on: bool) {
        self.gameplay.io.triggers.forget_player2();
        if !on {
            self.gameplay.state.player2 = None;
            return;
        }
        let mut body = crate::session::spawn(&self.start);
        let at = self.start.pos;
        body.pos.x = (at[0] + BESIDE) as f32;
        body.kill_height = self.kill_height;
        self.gameplay.state.player2_serial += 1;
        let mut p = Player2 {
            body,
            input: Input::default(),
            turn_sensitivity: TURN_SENSITIVITY,
            health: 100.0,
            max_health: 100.0,
            dead: false,
            prev_eye: [0.0; 3],
            portal_pos: None,
            teleported: false,
            serial: self.gameplay.state.player2_serial,
        };
        p.prev_eye = crate::session::eye_of(&p.body).pos;
        self.gameplay.state.player2 = Some(Box::new(p));
    }

    /// `update_player2(delta)`: its look, movement and physics for one tick.
    pub(crate) fn update_player2(&mut self, world: &mut World) {
        let Some(mut two) = self.gameplay.state.player2.take() else {
            return;
        };
        two.prev_eye = crate::session::eye_of(&two.body).pos;
        if !two.dead {
            self.move_player2(world, &mut two);
        }
        self.gameplay.state.player2 = Some(two);
    }

    fn move_player2(&mut self, world: &World, two: &mut Player2) {
        let input = two.input;
        let p = &mut two.body;
        p.angle -= input.look_dx * two.turn_sensitivity * TICK_DT;
        p.pitch = (p.pitch - input.look_dy * 0.002).clamp(-1.5, 1.5);
        p.kill_height = self.kill_height;
        let at = self.start.pos;
        p.respawn_point = Some([at[0] + BESIDE, at[1], at[2]]);
        let scene = Scene {
            world,
            grid: Some(&self.grid),
            movers: &self.movers,
            doors: &self.doors,
            runtime: &self.gameplay.state.movers,
            terrain: self.terrain.as_deref().map(|t| t as _),
            solver: &self.solver,
            gravity: None,
            zero_g: false,
        };
        self.portals
            .release_second(p, &mut two.portal_pos, &scene, Some(&self.meshes));
        let volumes = &mut self.gameplay.state.gravity;
        let pulled = volumes.active && volumes.affects & AFFECTS_PLAYER != 0;
        let state = if !pulled && !gravity_frame::has_view_basis(p) {
            None
        } else if !volumes.active {
            Some(GravityState::WORLD)
        } else {
            let at = [p.pos.x as f64, p.pos.y as f64, p.pos.z as f64];
            Some(volumes.player2_gravity(&self.grid, at, TICK_DT, two.serial))
        };
        // (`volumes` was borrowed from what `scene` reads.)
        let scene = Scene {
            runtime: &self.gameplay.state.movers,
            ..scene
        };
        let mut bodies = std::mem::take(&mut self.body_colliders);
        self.props.body_colliders(p, &mut bodies);
        let extras = fio_physics::Extras {
            holes: self.portals.holes(),
            meshes: Some(&self.meshes),
            frame: None,
            bodies: &bodies,
        };
        let go = MoveInput {
            x: input.move_x as f32,
            z: input.move_z as f32,
            jump: input.jump,
            crouch: input.crouch,
            sprint: false,
        };
        match state {
            None => p.update_with(TICK_DT, go, &scene, &extras),
            Some(state) => {
                gravity_frame::step_player_with(p, &state, TICK_DT, -SV_GRAVITY, go, &scene, &extras)
            }
        }
        self.body_colliders = bodies;
    }

    /// Player 2 through the portals, after Player 1.
    pub(crate) fn transit_player2(&mut self, world: &mut World) {
        let Some(mut two) = self.gameplay.state.player2.take() else {
            return;
        };
        if !two.dead {
            let scene = Scene {
                world,
                grid: Some(&self.grid),
                movers: &self.movers,
                doors: &self.doors,
                runtime: &self.gameplay.state.movers,
                terrain: None,
                solver: &self.solver,
                gravity: None,
                zero_g: false,
            };
            self.portals.transit_second(
                world,
                &mut two.body,
                &mut two.portal_pos,
                &scene,
                Some(&self.meshes),
                &mut self.gameplay.state.gravity,
                TICK_DT,
            );
        }
        self.gameplay.state.player2 = Some(two);
        self.dispatch_portal_events(world);
    }

    /// What the triggers did to Player 2's health this tick.
    pub(crate) fn hurt_player2(&mut self) {
        let hurt = std::mem::take(&mut self.gameplay.state.pending_player2_damage);
        let combat = &self.monsters.combat;
        let (safe, floor) = (combat.god_mode, if combat.buddha_mode { 2.0 } else { 0.0 });
        let Some(two) = self.gameplay.state.player2.as_deref_mut() else {
            return;
        };
        if hurt == 0 || two.dead || safe {
            return;
        }
        two.health = (two.health - hurt as f64).max(floor);
        two.dead = two.health <= 0.0;
        // A cry in turn: Player 1's draws stay as they were.
        use crate::sounds::{cry, player_at, DEATH_SOUND, PAIN_SOUNDS};
        let file = if two.dead {
            DEATH_SOUND
        } else {
            PAIN_SOUNDS[self.ticks as usize % PAIN_SOUNDS.len()]
        };
        let sound = cry(file, player_at(&two.body));
        self.gameplay.state.sounds.push(sound);
    }

    /// Player 2's eye between the last two ticks ([`PlaySession::render_eye`]).
    pub fn player2_eye(&self) -> Option<crate::session::Eye> {
        let two = self.player2()?;
        let mut eye = crate::session::eye_of(&two.body);
        let t = self.tick_part();
        for (k, at) in eye.pos.iter_mut().enumerate() {
            // Not from one end of a portal, or of the map, to the other.
            if (*at - two.prev_eye[k]).abs() < 64.0 {
                *at = two.prev_eye[k] + (*at - two.prev_eye[k]) * t;
            }
        }
        Some(eye)
    }
}
