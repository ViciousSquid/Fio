//! Where Play is seen from: First Person, Third Person or Overhead.
//!
//! Python reference: `engine/logic_camera.py` (`LogicCamera`: the Overhead
//! camera, `start_camera_transition`, `tween_view`) and
//! `engine/overhead_sprite.py` (`SpriteController`). Third Person is
//! Rust-only, by the owner's word: a camera above and behind the player,
//! who is seen as the marine the `human` monster sprites draw.
//!
//! The camera only looks. The player, their aim and everything that ticks
//! are the same in First and Third Person; Overhead aims level, as Python's
//! does ([`fio_physics::Player::aim_level`]). [`PlaySession::place_camera`]
//! works the view out once a frame, while the World is there.
//!
//! In Third Person a shot still leaves from the eye along the look, so the
//! middle of the screen is not what it hits: [`Placed::aim`] is, and the
//! crosshair is drawn there.

use fio_geometry::kinds::PASS_SHOTS;
use fio_math::det;
use fio_physics::grid::world_planes;
use fio_world::World;

use crate::players::PlayerSlot;
use crate::session::{Eye, PlaySession};
use crate::streaming::fit::Footprint;

/// `Camera` on the editor's bottom bar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CameraMode {
    #[default]
    FirstPerson,
    ThirdPerson,
    Overhead,
}

impl CameraMode {
    pub const ALL: [CameraMode; 3] = [
        CameraMode::FirstPerson,
        CameraMode::ThirdPerson,
        CameraMode::Overhead,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            CameraMode::FirstPerson => "First Person",
            CameraMode::ThirdPerson => "Third Person",
            CameraMode::Overhead => "Overhead",
        }
    }

    /// The one after it, and round again.
    pub fn next(self) -> CameraMode {
        CameraMode::ALL[(self as usize + 1) % CameraMode::ALL.len()]
    }

    /// A mode by its name or one of the `cam` command's words for it.
    pub fn parse(word: &str) -> Option<CameraMode> {
        Some(match word.trim().to_lowercase().as_str() {
            "fp" | "first" | "firstperson" | "first-person" | "first person" | "fps" | "person" => {
                CameraMode::FirstPerson
            }
            "tp" | "third" | "thirdperson" | "third-person" | "third person" | "tps" | "3rd" => {
                CameraMode::ThirdPerson
            }
            "overhead" | "top" | "topdown" | "top-down" | "td" | "down" => CameraMode::Overhead,
            _ => return None,
        })
    }
}

/// The side of a figure's picture in Overhead, a player's or a monster's.
pub const GROUND_SPRITE: f64 = 128.0;

/// `overhead_height`: Overhead's height over the player, where Big World
/// does not hold it lower ([`PlaySession::overhead_height`]).
pub const OVERHEAD_HEIGHT: f64 = 800.0;

/// Third Person: how far behind the eye the camera stands, how far above
/// it, and how much further down than the player it looks (radians).
pub const BACK: f64 = 240.0;
pub const ABOVE: f64 = 48.0;
pub const TILT: f64 = 10.0 * std::f64::consts::PI / 180.0;
/// The steepest the camera looks down.
const STEEPEST: f64 = 89.0 * std::f64::consts::PI / 180.0;
/// How far the camera keeps from what it would go into.
const MARGIN: f64 = 10.0;
/// How fast it goes back out once there is room (a share of what is left a
/// second); it comes in at once.
const EASE_OUT: f64 = 6.0;
/// Nearer than this the player would fill the view: not drawn, and faded
/// in up to twice it.
const HIDE_NEAR: f64 = 56.0;
/// The marine's height, in hulls (its pictures are two wide to three high).
const MARINE_TALL: f64 = 1.1;
/// How high and wide a player who is a flyer is: as the flying monsters are.
pub const FLYER: f64 = 160.0;
/// How far the aim is followed for the crosshair.
const AIM_REACH: f64 = 8192.0;

/// `walk_fps`, `move_epsilon` (units a tick) and `shoot_hold` of the
/// Overhead sprite's `SpriteController`.
pub const WALK_FPS: f64 = 6.0;
const MOVE_EPSILON: f64 = 0.75;
const SHOOT_HOLD: f64 = 0.18;

/// What a player seen from above has in their hands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InHand {
    /// No weapon, or an item that is none (a cigarette, a glass).
    Nothing,
    Pistol,
    /// Held in both hands: the shotgun, the rocket launcher.
    Long,
}

impl InHand {
    /// With the item of this slot in hand (`items::ITEM_IDS`).
    fn of(slot: Option<usize>) -> InHand {
        match slot {
            Some(0) => InHand::Pistol,
            Some(1 | 2) => InHand::Long,
            _ => InHand::Nothing,
        }
    }
}

/// How the player's own body is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pose {
    /// Standing, one of the marine's eight views; firing or not; dead; feet
    /// on something.
    Marine {
        firing: bool,
        dead: bool,
        grounded: bool,
    },
    /// Lying on the ground, seen from above, turned as the player faces:
    /// `SpriteController.frame()`.
    Ground { frame: &'static str, held: InHand },
}

/// The player as others see them, for the cameras that show them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Body {
    /// The middle of the sprite.
    pub pos: [f64; 3],
    /// Radians, as [`Eye::angle`].
    pub angle: f64,
    /// Width and height (a [`Pose::Ground`]: both sides of the square).
    pub size: [f64; 2],
    /// Which way is up for them.
    pub up: [f64; 3],
    pub alpha: f64,
    pub pose: Pose,
}

/// A camera far enough from `eye` that the body there is drawn whole.
fn far_from(eye: &Eye) -> Eye {
    Eye {
        pos: add(eye.pos, [0.0, 4.0 * HIDE_NEAR, 0.0]),
        ..*eye
    }
}

/// The marine `player` is, standing where `eye` looks from.
fn marine_of(
    player: &fio_physics::Player,
    eye: &Eye,
    camera: &Eye,
    firing: bool,
    dead: bool,
    flyer: bool,
) -> Option<Body> {
    let near = norm(add(camera.pos, scale(eye.pos, -1.0)));
    if near <= HIDE_NEAR {
        return None;
    }
    // From the hull's foot, a little over its top (the helmet); ducked,
    // as much shorter as the hull.
    let up = player.view_up.unwrap_or([0.0, 1.0, 0.0]);
    let middle = add(eye.pos, scale(up, -player.view_height()));
    let hull = f64::from(player.half.y) * 2.0;
    let (wide, height) = match flyer {
        true => (FLYER, FLYER),
        false => (player.stand_height * MARINE_TALL * (2.0 / 3.0), hull * MARINE_TALL),
    };
    Some(Body {
        pos: add(middle, scale(up, (height - hull) * 0.5)),
        angle: eye.angle,
        size: [wide, height],
        up,
        alpha: ((near - HIDE_NEAR) / HIDE_NEAR).min(1.0),
        pose: Pose::Marine {
            firing,
            dead,
            grounded: player.on_ground,
        },
    })
}

/// The view of one frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub eye: Eye,
    /// The player, where this camera shows them.
    pub body: Option<Body>,
    /// Where the player's aim meets the world, when that is not the middle
    /// of the view.
    pub aim: Option<[f64; 3]>,
}

/// A change of mode on its way (`camera_transition`).
#[derive(Clone, Copy, Debug)]
struct Tween {
    from: CameraMode,
    elapsed: f64,
    duration: f64,
    /// The two ends' turns as last mixed: their signs are kept, so the
    /// turn between them does not change sides (`slerp_ends`).
    ends: Option<[Quat; 2]>,
}

/// `LogicCamera`'s play camera.
#[derive(Clone, Debug, Default)]
pub struct PlayCamera {
    mode: CameraMode,
    tween: Option<Tween>,
    /// Third Person's distance now, as a share of the whole.
    reach: f64,
    /// The render clock when the view was last placed.
    at: Option<f64>,
    /// The player's position two ticks running, for the walk.
    walked: Option<(u64, [f64; 2], bool)>,
    placed: Option<Placed>,
}

impl PlayCamera {
    pub fn mode(&self) -> CameraMode {
        self.mode
    }

    /// On its way from one mode to another.
    pub fn changing(&self) -> bool {
        self.tween.is_some()
    }
}

/// The player's up: their gravity's.
fn up_of(p: &PlayerSlot) -> [f64; 3] {
    p.body.view_up.unwrap_or([0.0, 1.0, 0.0])
}

/// The middle of the player's hull, as smooth as their eye.
fn body_middle(p: &PlayerSlot, eye: &Eye) -> [f64; 3] {
    add(eye.pos, scale(up_of(p), -p.body.view_height()))
}

impl PlaySession {
    /// `set_camera_mode(mode)`: at once.
    pub fn set_camera_mode(&mut self, mode: CameraMode) {
        self.change_camera(mode, 0.0);
    }

    /// [`Self::change_camera_of`] the first player.
    pub fn change_camera(&mut self, mode: CameraMode, duration: f64) {
        self.change_camera_of(0, mode, duration);
    }

    /// `start_camera_transition(target_mode, duration)`: to `mode` over
    /// `duration` seconds; turned back half way, from where it is.
    pub fn change_camera_of(&mut self, place: usize, mode: CameraMode, duration: f64) {
        let p = &mut self.players[place];
        let c = &mut p.camera;
        if mode != c.mode {
            if mode == CameraMode::ThirdPerson {
                c.reach = 1.0;
            }
            c.tween = (duration > 0.0).then(|| match c.tween {
                Some(t) if t.from == mode => Tween {
                    from: c.mode,
                    elapsed: (1.0 - (t.elapsed / t.duration).min(1.0)) * duration,
                    duration,
                    ends: t.ends.map(|[a, b]| [b, a]),
                },
                _ => Tween {
                    from: c.mode,
                    elapsed: 0.0,
                    duration,
                    ends: None,
                },
            });
            c.mode = mode;
        } else if duration <= 0.0 {
            c.tween = None;
        }
        p.body.aim_level = mode == CameraMode::Overhead;
    }

    /// `effective_overhead_height()`: never higher than the world round the
    /// player is live (`_set_camera_ceiling`).
    pub fn overhead_height(&self) -> f64 {
        let ceiling = self.streaming.as_ref().map(|s| s.config.activation_radius);
        ceiling
            .filter(|c| *c > 0.0)
            .map_or(OVERHEAD_HEIGHT, |c| c.min(OVERHEAD_HEIGHT))
    }

    /// Big World is told what ground the players seen from overhead see
    /// (`overhead_ground_footprint`).
    pub(crate) fn fit_streaming(&mut self) {
        if self.streaming.is_none() {
            return;
        }
        let height = self.overhead_height();
        let mut seen = [None; crate::players::MAX_PLAYERS];
        for (seen, p) in seen.iter_mut().zip(self.players.iter()) {
            *seen = (p.camera.mode == CameraMode::Overhead).then(|| {
                Footprint::below(height, p.gui.view.aspect, crate::dolly_zoom::PLAYER_FOV)
            });
        }
        let n = self.players.len();
        if let Some(s) = self.streaming.as_mut() {
            s.look(&seen[..n]);
        }
    }

    /// The view as last placed; the player's own before that.
    pub fn view(&self) -> Placed {
        self.view_of(0)
    }

    pub fn view_of(&self, place: usize) -> Placed {
        self.players[place].camera.placed.unwrap_or(Placed {
            eye: self.render_eye_of(place),
            body: None,
            aim: None,
        })
    }

    /// The vertical view angle (degrees) to draw this frame with: a
    /// cinematic's own, or the player's, widened in First Person by the
    /// dolly zoom triggers they walk through (`render_state.view_fov`).
    ///
    /// Deviation: Python culls a cinematic by its shot's angle but draws it
    /// with the player's; here its shots are drawn as they were set up (the
    /// Cutscene Wizard shows them so).
    pub fn view_fov(&self) -> f64 {
        self.view_fov_of(0)
    }

    pub fn view_fov_of(&self, place: usize) -> f64 {
        let own = crate::dolly_zoom::PLAYER_FOV;
        if let Some(shot) = &self.cutscene.state {
            return shot.fov.filter(|_| shot.cam_pos.is_some()).unwrap_or(own);
        }
        if self.cutscene.takes_view() {
            return self.still_fov.unwrap_or(own);
        }
        let c = &self.players[place].camera;
        if c.mode != CameraMode::FirstPerson || c.tween.is_some() {
            return own;
        }
        let t = (self.accumulator / crate::TICK_DT).clamp(0.0, 1.0);
        self.players[place].dolly.view_fov(own, t)
    }

    /// Work out this frame's view. A cinematic has the camera to itself; a
    /// zoomed screen takes it from here ([`PlaySession::gui_camera`]).
    pub fn place_camera(&mut self, world: &World) {
        self.place_camera_of(0, world);
    }

    pub fn place_camera_of(&mut self, place: usize, world: &World) {
        let eye = self.render_eye_of(place);
        let clock = self.render_clock();
        let mut c = std::mem::take(&mut self.players[place].camera);
        if c.mode == CameraMode::ThirdPerson || c.tween.is_some() {
            self.gunfire.targets.refresh(world);
        }
        let p = &self.players[place];
        let dt = c.at.map_or(0.0, |t| (clock - t).clamp(0.0, 0.25));
        c.at = Some(clock);
        if let Some(t) = &mut c.tween {
            t.elapsed += dt;
            if t.elapsed >= t.duration {
                c.tween = None;
            }
        }
        // A cinematic's camera is its own; the player stands where they are,
        // and it sees them there (Rust only) unless its LogicCamera says not.
        let part = self.tick_part();
        let shot = match &self.cutscene.state {
            Some(s) => s.eye(part),
            None => {
                let seen = self.cutscene.views.seen(world);
                self.still_fov = seen.and_then(|(_, fov)| fov);
                seen.map(|(eye, _)| eye)
            }
        };
        let plain = Placed {
            eye: shot.unwrap_or(eye),
            body: shot
                .filter(|_| self.cutscene.shows_players(world))
                .and_then(|from| self.marine(p, &eye, &from)),
            aim: None,
        };
        let placed = if self.cutscene.takes_view()
            || (c.mode == CameraMode::FirstPerson && c.tween.is_none())
        {
            plain
        } else {
            let mode = c.mode;
            let to = self.seen_from(p, &mut c, mode, &eye, dt);
            match c.tween {
                None => Placed {
                    eye: to,
                    body: self.body(p, &mut c, &eye, &to),
                    aim: (c.mode == CameraMode::ThirdPerson).then(|| self.aim_point(world, &eye)),
                },
                Some(mut t) => {
                    let from = self.seen_from(p, &mut c, t.from, &eye, dt);
                    let s = (t.elapsed / t.duration).clamp(0.0, 1.0);
                    let between = tween(&from, &to, s * s * (3.0 - 2.0 * s), &mut t);
                    c.tween = Some(t);
                    let third =
                        c.mode == CameraMode::ThirdPerson || t.from == CameraMode::ThirdPerson;
                    Placed {
                        eye: between,
                        // The ground sprite waits for the camera to arrive;
                        // the marine comes and goes by its distance.
                        body: third.then(|| self.marine(p, &eye, &between)).flatten(),
                        aim: third.then(|| self.aim_point(world, &eye)),
                    }
                }
            }
        };
        c.placed = Some(placed);
        let me = &mut self.players[place];
        me.camera = c;
        if let (Some(p), true) = (
            &mut me.camera.placed,
            me.gui.holds_player() && shot.is_none(),
        ) {
            // A zoomed screen fills the view: nobody stands in front of it.
            (p.body, p.aim) = (None, None);
        }
    }

    /// The camera of `mode` for a player looking from `eye`.
    fn seen_from(
        &self,
        p: &PlayerSlot,
        c: &mut PlayCamera,
        mode: CameraMode,
        eye: &Eye,
        dt: f64,
    ) -> Eye {
        match mode {
            CameraMode::FirstPerson => *eye,
            CameraMode::Overhead => {
                // `_overhead_camera`: over the player's middle, north up.
                let at = body_middle(p, eye);
                Eye {
                    pos: [at[0], at[1] + self.overhead_height(), at[2]],
                    basis: Some([[0.0, -1.0, 0.0], [0.0, 0.0, -1.0]]),
                    ..*eye
                }
            }
            CameraMode::ThirdPerson => {
                let [f, u] = frame(eye);
                let up = up_of(p);
                let whole = add(scale(up, ABOVE), scale(f, -BACK));
                let length = norm(whole);
                let room = self.clear(eye.pos, scale(whole, 1.0 / length), length, MARGIN) / length;
                c.reach = if room < c.reach {
                    room
                } else {
                    room + (c.reach - room) * det::exp(-EASE_OUT * dt)
                };
                let pitch = det::asin(dot(f, up).clamp(-1.0, 1.0));
                let tilt = TILT.min(pitch + STEEPEST).max(0.0);
                let (s, k) = (det::sin(tilt), det::cos(tilt));
                Eye {
                    pos: add(eye.pos, scale(whole, c.reach)),
                    basis: Some([
                        add(scale(f, k), scale(u, -s)),
                        add(scale(u, k), scale(f, s)),
                    ]),
                    ..*eye
                }
            }
        }
    }

    fn body(&self, p: &PlayerSlot, c: &mut PlayCamera, eye: &Eye, camera: &Eye) -> Option<Body> {
        match c.mode {
            CameraMode::FirstPerson => None,
            CameraMode::ThirdPerson => self.marine(p, eye, camera),
            CameraMode::Overhead => Some(self.ground_sprite(p, c, eye)),
        }
    }

    /// The player as a mirror shows them, whatever the camera.
    pub fn reflected_body(&self) -> Option<Body> {
        self.body_seen(0)
    }

    /// The player at `place` as a mirror and the others see them.
    pub fn body_seen(&self, place: usize) -> Option<Body> {
        let p = self.players.get(place)?;
        if p.vitals.dead && p.vitals.gibbed {
            return None;
        }
        let eye = self.render_eye_of(place);
        self.marine(p, &eye, &far_from(&eye))
    }

    fn firing(&self, p: &PlayerSlot) -> bool {
        (0.0..SHOOT_HOLD).contains(&(self.clock - p.arms.last_shot))
    }

    fn marine(&self, p: &PlayerSlot, eye: &Eye, camera: &Eye) -> Option<Body> {
        let mouth = p.arms.is_mouth();
        let mut b = marine_of(&p.body, eye, camera, self.firing(p), p.vitals.dead, mouth)?;
        b.alpha *= self.gunfire.there(p.id, self.clock);
        Some(b)
    }

    /// `_draw_overhead_sprite`: a square on the ground under the player.
    fn ground_sprite(&self, p: &PlayerSlot, c: &mut PlayCamera, eye: &Eye) -> Body {
        let at = [f64::from(p.body.pos.x), f64::from(p.body.pos.z)];
        // Moving: as of the last tick that ran (Python: the last frame).
        let moving = match c.walked {
            Some((tick, _, moving)) if tick == self.ticks => moving,
            Some((tick, was, _)) => {
                let far = det::hypot(at[0] - was[0], at[1] - was[1]);
                far > MOVE_EPSILON * self.ticks.saturating_sub(tick).max(1) as f64
            }
            None => false,
        };
        c.walked = Some((self.ticks, at, moving));
        let armed = p.arms.active.is_some();
        let step = (self.clock * WALK_FPS) as i64 % 2 == 0;
        let frame = match (armed, moving) {
            (true, _) if self.firing(p) => "player_shoot_g",
            (true, false) => "player1_g",
            (true, true) if step => "player2_g",
            (true, true) => "player3_g",
            (false, false) => "player1",
            (false, true) if step => "player2",
            (false, true) => "player3",
        };
        let mut pos = body_middle(p, eye);
        pos[1] += 2.0;
        Body {
            pos,
            angle: eye.angle,
            size: [GROUND_SPRITE; 2],
            up: [0.0, 1.0, 0.0],
            alpha: 1.0,
            pose: Pose::Ground {
                frame,
                held: InHand::of(p.arms.active),
            },
        }
    }

    /// Where the look from `eye` meets the world or a monster (of the shots'
    /// targets, just refreshed).
    fn aim_point(&self, world: &World, eye: &Eye) -> [f64; 3] {
        let d = eye.dir();
        let far = self.clear(eye.pos, d, AIM_REACH, 0.0);
        let near = (self.gunfire.targets.living(world))
            .filter_map(|t| crate::combat::ray_sphere(eye.pos, d, t.centre, t.radius))
            .fold(far, f64::min);
        add(eye.pos, scale(d, near))
    }

    /// The camera behind and above `at`, looking along `angle` and `pitch`,
    /// as near as the walls let it; `reach` is how far back it was, 0 to 1.
    pub fn behind(
        &mut self,
        world: &World,
        at: [f64; 3],
        angle: f64,
        pitch: f64,
        reach: &mut f64,
        dt: f64,
    ) -> Eye {
        self.gunfire.targets.refresh(world);
        let mut eye = Eye {
            pos: at,
            angle,
            pitch,
            basis: None,
        };
        let whole = add([0.0, ABOVE, 0.0], scale(eye.dir(), -BACK));
        let length = norm(whole);
        let room = self.clear(at, scale(whole, 1.0 / length), length, MARGIN) / length;
        *reach = if room < *reach {
            room
        } else {
            room + (*reach - room) * det::exp(-EASE_OUT * dt)
        };
        eye.pos = add(at, scale(whole, *reach));
        eye
    }

    /// How far a ray gets, up to `reach`, before it comes within `margin`
    /// of a brush, a curve, a solid model or the ground. What shots pass
    /// (clip brushes) does not count, nor does a loose body.
    fn clear(&self, from: [f64; 3], dir: [f64; 3], reach: f64, margin: f64) -> f64 {
        let mut best = reach;
        let grid = &self.grid;
        let cells = grid.cells();
        // One column of cells may hold the whole of a steep ray, but not
        // the margin beside it.
        let end = add(from, scale(dir, reach));
        let cs = grid.cell_size;
        let mut along = grid.cells_along_ray(from, dir, reach);
        if margin > 0.0 {
            let of = |v: f64| (v / cs).floor() as i64;
            let span =
                |k: usize| of(from[k].min(end[k]) - margin)..=of(from[k].max(end[k]) + margin);
            along = span(0).flat_map(|x| span(2).map(move |z| (x, z))).collect();
        }
        let mut rows: Vec<u32> = along
            .iter()
            .filter_map(|c| cells.get(c))
            .flatten()
            .chain(grid.off_range())
            .copied()
            .collect();
        rows.sort_unstable();
        rows.dedup();
        for row in rows {
            // (A mesh proxy is met by its triangles, below.)
            if grid.row_passes(row) & PASS_SHOTS != 0
                || grid.row_kind(row) & fio_physics::grid::kind::PROXY != 0
            {
                continue;
            }
            let b = grid.row_aabb(row);
            let boxed = [
                [1.0, 0.0, 0.0, b[3]],
                [-1.0, 0.0, 0.0, -b[0]],
                [0.0, 1.0, 0.0, b[4]],
                [0.0, -1.0, 0.0, -b[1]],
                [0.0, 0.0, 1.0, b[5]],
                [0.0, 0.0, -1.0, -b[2]],
            ];
            let Some(near) = enters(&boxed, from, dir, best, margin) else {
                continue;
            };
            let hit = match grid.row_shape(row).filter(|s| !s.planes.is_empty()) {
                Some(shape) => enters(&world_planes(shape), from, dir, best, margin),
                None => Some(near),
            };
            best = hit.map_or(best, |t| t.min(best));
        }
        let lo: [f64; 3] = std::array::from_fn(|k| from[k].min(end[k]));
        let hi: [f64; 3] = std::array::from_fn(|k| from[k].max(end[k]));
        for proxy in self.meshes.there() {
            let (l, h) = proxy.bounds;
            if (0..3).all(|k| l[k] <= hi[k] && h[k] >= lo[k]) {
                let t = crate::combat::ray_mesh(&proxy.triangles, from, dir, best);
                if t < f64::INFINITY {
                    best = best.min((t - margin).max(0.0));
                }
            }
        }
        // The ground, stepped along (further apart far away). From under it
        // (a cave cut in it) it does not count.
        if let Some(ground) = &self.terrain {
            let over = |t: f64| {
                let p = add(from, scale(dir, t));
                ground
                    .height_at_safe(p[0], p[2])
                    .map(|h| p[1] - h - margin.min(t))
            };
            let (mut t, mut was) = (0.0, over(0.0));
            while t < best && was.is_none_or(|w| w >= 0.0) {
                let next = (t + (t * 0.03).max(8.0)).min(best);
                let now = over(next);
                if let (Some(a), Some(b)) = (was, now) {
                    if b < 0.0 {
                        best = t + (next - t) * a / (a - b);
                        break;
                    }
                }
                (t, was) = (next, now);
            }
        }
        best
    }
}

/// Where a ray enters the solid `planes` bound (`n . p <= d`), grown by
/// `margin`, before `reach`. From inside the margin only the solid itself
/// counts, and from inside that nothing does.
fn enters(
    planes: &[[f64; 4]],
    from: [f64; 3],
    dir: [f64; 3],
    reach: f64,
    margin: f64,
) -> Option<f64> {
    let (mut t0, mut t1) = (f64::NEG_INFINITY, reach);
    for p in planes {
        let n = [p[0], p[1], p[2]];
        let out = dot(n, from) - p[3] - margin;
        let along = dot(n, dir);
        if along.abs() < 1e-12 {
            if out > 0.0 {
                return None;
            }
        } else if along < 0.0 {
            t0 = t0.max(-out / along);
        } else {
            t1 = t1.min(-out / along);
        }
        if t0 > t1 {
            return None;
        }
    }
    if t0 >= 0.0 {
        Some(t0)
    } else if margin > 0.0 {
        enters(planes, from, dir, reach, 0.0)
    } else {
        None
    }
}

/// `eye`'s forward and up.
fn frame(eye: &Eye) -> [[f64; 3]; 2] {
    if let Some(b) = eye.basis {
        return b;
    }
    let f = eye.dir();
    let right = [-det::cos(eye.angle), 0.0, det::sin(eye.angle)];
    [f, cross(right, f)]
}

/// `tween_view` with the position: `t` of the way from `a` to `b`.
fn tween(a: &Eye, b: &Eye, t: f64, track: &mut Tween) -> Eye {
    let mut q = [quat(frame(a)), quat(frame(b))];
    match track.ends {
        None => {
            if qdot(q[0], q[1]) < 0.0 {
                q[1] = q[1].map(|v| -v);
            }
        }
        Some(was) => {
            for k in 0..2 {
                if qdot(q[k], was[k]) < 0.0 {
                    q[k] = q[k].map(|v| -v);
                }
            }
            // Most of a full turn apart: the short way from here on.
            if qdot(q[0], q[1]) < -0.5 {
                q[1] = q[1].map(|v| -v);
            }
        }
    }
    track.ends = Some(q);
    let mixed: Quat = std::array::from_fn(|k| q[0][k] + (q[1][k] - q[0][k]) * t);
    let length = qdot(mixed, mixed).sqrt().max(1e-9);
    let mixed = mixed.map(|v| v / length);
    Eye {
        pos: std::array::from_fn(|k| a.pos[k] + (b.pos[k] - a.pos[k]) * t),
        basis: Some([
            turned(mixed, [0.0, 0.0, -1.0]),
            turned(mixed, [0.0, 1.0, 0.0]),
        ]),
        ..*b
    }
}

/// `x, y, z, w`.
type Quat = [f64; 4];

/// `glm.quatLookAt(forward, up)`.
fn quat([f, u]: [[f64; 3]; 2]) -> Quat {
    let r = cross(f, u);
    // Columns right, up, back.
    let m = [r, u, f.map(|v| -v)];
    let trace = m[0][0] + m[1][1] + m[2][2];
    let big = (0..3).fold(0, |b, k| if m[k][k] > m[b][b] { k } else { b });
    if trace > m[big][big] {
        let s = (trace + 1.0).max(0.0).sqrt() * 2.0;
        return [
            (m[1][2] - m[2][1]) / s,
            (m[2][0] - m[0][2]) / s,
            (m[0][1] - m[1][0]) / s,
            s / 4.0,
        ];
    }
    let (i, j, k) = (big, (big + 1) % 3, (big + 2) % 3);
    let s = (1.0 + m[i][i] - m[j][j] - m[k][k]).max(0.0).sqrt() * 2.0;
    let mut q = [0.0; 4];
    q[i] = s / 4.0;
    q[j] = (m[i][j] + m[j][i]) / s;
    q[k] = (m[i][k] + m[k][i]) / s;
    q[3] = (m[j][k] - m[k][j]) / s;
    q
}

fn turned(q: Quat, v: [f64; 3]) -> [f64; 3] {
    let a = [q[0], q[1], q[2]];
    let t = scale(cross(a, v), 2.0);
    add(add(v, scale(t, q[3])), cross(a, t))
}

fn qdot(a: Quat, b: Quat) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2] + a[3] * b[3]
}
fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn add(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn scale(a: [f64; 3], s: f64) -> [f64; 3] {
    a.map(|v| v * s)
}
fn norm(a: [f64; 3]) -> f64 {
    dot(a, a).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::Held;

    /// A player on a floor, facing +Z, with `more` brushes.
    fn play(more: &str) -> (World, PlaySession) {
        let doc = fio_json::parse(&format!(
            r#"{{"version":5,"brushes":[{{"id":"f","pos":[0,-8,0],"size":[4096,16,4096],"textures":{{}}}}{more}],"things":[{{"type":"playerstart","pos":[0,50,0],"properties":{{"name":"PlayerStart","primary":true,"creation_index":0,"angle":0}}}}]}}"#
        ))
        .unwrap();
        let mut world = World::from_level(&doc).unwrap();
        let mut s = PlaySession::start(&mut world).unwrap();
        s.players.body.angle = 0.0;
        s.players.body.pitch = 0.0;
        run(&mut world, &mut s, 0.5);
        (world, s)
    }

    fn run(world: &mut World, s: &mut PlaySession, seconds: f64) {
        for _ in 0..(seconds * 60.0).round() as usize {
            s.advance(world, 1.0 / 60.0, Held::default());
            s.place_camera(world);
        }
    }

    #[test]
    fn third_person_stands_behind_and_above() {
        let (world, mut s) = play("");
        assert_eq!(s.view().eye, s.render_eye());
        assert_eq!(s.view().body, None);
        s.set_camera_mode(CameraMode::ThirdPerson);
        s.place_camera(&world);
        let (eye, v) = (s.render_eye(), s.view());
        assert!((v.eye.pos[2] - (eye.pos[2] - BACK)).abs() < 1e-6);
        assert!((v.eye.pos[1] - (eye.pos[1] + ABOVE)).abs() < 1e-6);
        let [f, u] = v.eye.basis.unwrap();
        assert!((f[1] + det::sin(TILT)).abs() < 1e-9 && f[2] > 0.9);
        assert!(dot(f, u).abs() < 1e-9 && u[1] > 0.9);
        // The marine's feet are on the floor.
        let b = v.body.unwrap();
        assert!((b.pos[1] - b.size[1] / 2.0).abs() < 1.0, "{b:?}");
        assert_eq!(b.alpha, 1.0);
        // The aim is on the player's own line of sight.
        let aim = v.aim.unwrap();
        assert!((aim[1] - eye.pos[1]).abs() < 1e-6 && aim[2] > 1000.0);
    }

    #[test]
    fn a_wall_behind_brings_the_camera_in_and_it_goes_back_out() {
        // A wall 100 behind the player.
        let (mut world, mut s) =
            play(r#",{"id":"w","pos":[0,200,-108],"size":[600,400,16],"textures":{}}"#);
        s.set_camera_mode(CameraMode::ThirdPerson);
        s.place_camera(&world);
        let z = s.view().eye.pos[2];
        assert!((z - (-100.0 + MARGIN)).abs() < 1e-3, "{z}");
        assert!(s.view().body.unwrap().alpha < 1.0);
        // Turned round there is room again: not at once, but soon.
        s.players.body.angle = std::f64::consts::PI;
        run(&mut world, &mut s, 0.1);
        let z = s.view().eye.pos[2];
        assert!(z > 90.0 && z < BACK - 10.0, "{z}");
        run(&mut world, &mut s, 2.0);
        assert!((s.view().eye.pos[2] - BACK).abs() < 1.0);
        // Now the wall is what the aim meets.
        assert!((s.view().aim.unwrap()[2] + 100.0).abs() < 1e-3);
    }

    #[test]
    fn a_slope_counts_by_its_planes_and_a_clip_brush_not_at_all() {
        let box6 = |d: f64| {
            [
                [0.0, 0.0, 1.0, d],
                [0.0, 0.0, -1.0, d],
                [1.0, 0.0, 0.0, d],
                [-1.0, 0.0, 0.0, d],
                [0.0, 1.0, 0.0, d],
                [0.0, -1.0, 0.0, d],
            ]
        };
        let from = [0.0, 0.0, -100.0];
        let z = [0.0, 0.0, 1.0];
        assert_eq!(enters(&box6(10.0), from, z, 500.0, 0.0), Some(90.0));
        assert_eq!(enters(&box6(10.0), from, z, 500.0, 8.0), Some(82.0));
        assert_eq!(enters(&box6(10.0), from, z, 50.0, 0.0), None);
        // From inside the margin, not from inside the solid.
        assert_eq!(
            enters(&box6(10.0), [0.0, 0.0, -12.0], z, 500.0, 8.0),
            Some(2.0)
        );
        assert_eq!(enters(&box6(10.0), [0.0; 3], z, 500.0, 8.0), None);
        // The corner cut off lets the ray by.
        let mut cut = box6(10.0).to_vec();
        let k = std::f64::consts::FRAC_1_SQRT_2;
        cut.push([k, k, 0.0, 0.0]);
        assert_eq!(enters(&cut, [8.0, 8.0, -100.0], z, 500.0, 0.0), None);
    }

    #[test]
    fn overhead_looks_down_north_up_and_aims_level() {
        let (world, mut s) = play("");
        s.players.body.pitch = 0.5;
        s.set_camera_mode(CameraMode::Overhead);
        s.place_camera(&world);
        let v = s.view();
        let middle = body_middle(&s.players[0], &s.render_eye());
        assert_eq!(v.eye.pos, [middle[0], middle[1] + 800.0, middle[2]]);
        assert_eq!(v.eye.basis, Some([[0.0, -1.0, 0.0], [0.0, 0.0, -1.0]]));
        assert!(matches!(v.body.unwrap().pose, Pose::Ground { .. }));
        assert_eq!(v.aim, None);
        assert_eq!(crate::combat::aim(&s.players.body).1.y, 0.0);
        s.set_camera_mode(CameraMode::FirstPerson);
        assert!(crate::combat::aim(&s.players.body).1.y > 0.4);
    }

    #[test]
    fn a_change_blends_and_turns_back_from_where_it_is() {
        let (mut world, mut s) = play("");
        s.change_camera(CameraMode::Overhead, 1.0);
        run(&mut world, &mut s, 0.25);
        let up = |s: &PlaySession| s.view().eye.pos[1] - s.render_eye().pos[1];
        let (part, [f, u]) = (up(&s), s.view().eye.basis.unwrap());
        assert!(part > 50.0 && part < 300.0, "{part}");
        assert!((norm(f) - 1.0).abs() < 1e-9 && dot(f, u).abs() < 1e-9);
        // Hidden until the camera is there.
        assert_eq!(s.view().body, None);
        s.change_camera(CameraMode::FirstPerson, 1.0);
        run(&mut world, &mut s, 0.02);
        assert!((up(&s) - part).abs() < 60.0, "{part} {}", up(&s));
        run(&mut world, &mut s, 0.3);
        assert!(!s.players.camera.changing());
        assert_eq!(s.view().eye, s.render_eye());
    }

    #[test]
    fn a_quaternion_turns_as_the_frame_it_was_made_of() {
        for (yaw, pitch) in [(0.0, 0.0), (2.0, 0.7), (3.1, -1.4), (-1.6, 1.2), (4.7, 0.1)] {
            let e = Eye {
                pos: [0.0; 3],
                angle: yaw,
                pitch,
                basis: None,
            };
            let [f, u] = frame(&e);
            let q = quat([f, u]);
            let (g, v) = (turned(q, [0.0, 0.0, -1.0]), turned(q, [0.0, 1.0, 0.0]));
            for k in 0..3 {
                assert!((f[k] - g[k]).abs() < 1e-9 && (u[k] - v[k]).abs() < 1e-9);
            }
            assert!(u[1] > 0.0);
        }
    }

    #[test]
    fn modes_go_round_and_have_pythons_words() {
        let mut m = CameraMode::FirstPerson;
        for want in [
            CameraMode::ThirdPerson,
            CameraMode::Overhead,
            CameraMode::FirstPerson,
        ] {
            m = m.next();
            assert_eq!(m, want);
            assert_eq!(CameraMode::parse(m.name()), Some(m));
        }
        assert_eq!(CameraMode::parse("topdown"), Some(CameraMode::Overhead));
        assert_eq!(CameraMode::parse("side"), None);
    }

    #[test]
    fn what_is_in_hand_is_what_is_seen_from_above() {
        let held = [None, Some(0), Some(1), Some(2), Some(3), Some(4)].map(InHand::of);
        let (none, long) = (InHand::Nothing, InHand::Long);
        assert_eq!(held, [none, InHand::Pistol, long, long, none, none]);
    }
}
