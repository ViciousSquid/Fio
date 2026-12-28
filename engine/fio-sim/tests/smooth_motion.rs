//! What moves is drawn at the camera's moment (`fio_sim::motion`): frames at
//! 60, 75, 120 and 144 Hz, their times a little uneven, over a camera and
//! things that go at a constant speed. How far a thing is drawn on in a frame
//! should then be its speed times the frame's time. What it is off by is
//! printed for each kind, as drawn from the last tick ("before") and as it is
//! drawn now, in ticks' worth of its own movement (1: a tick too many or too
//! few), and held to a bound.

use fio_physics::MoverRuntime;
use fio_sim::entity_table::EntityTable;
use fio_sim::input::Keys;
use fio_sim::session::{Held, PlaySession};
use fio_sim::TICK_DT;
use fio_world::{Handle, World};

type V3 = [f64; 3];

const RATES: [f64; 4] = [60.0, 75.0, 120.0, 144.0];
/// What an object may be off by, in ticks of its movement.
const BOUND: f64 = 0.02;

const START: &str = r#"{"type":"playerstart","pos":[0,48,0],"properties":{"id":"start","primary":true,"angle":0.0}}"#;
/// Goes up at one speed, once it is opened: movers and paths ease in and out.
const LIFT: &str = r#"{"id":"lift","name":"lift","pos":[600,40,0],"size":[128,16,128],"is_mover":true,"distance":0,"is_door":true,"door_speed":120,"door_distance":4000,"door_direction":"up"}"#;

fn world(brushes: &[&str], things: &[&str]) -> World {
    let floor = r#"{"id":"floor","pos":[0,-8,0],"size":[32768,16,32768]}"#;
    let brushes = [&[floor], brushes].concat().join(",");
    let things = [&[START], things].concat().join(",");
    let doc = format!(r#"{{"version":5,"brushes":[{brushes}],"things":[{things}]}}"#);
    World::from_level(&fio_json::parse(&doc).unwrap()).unwrap()
}

fn thing(w: &World, id: &str) -> Handle {
    let r = (0..w.things.len()).find(|&r| &*w.things.ids[r] == id);
    w.things.handle(r.unwrap_or_else(|| panic!("no {id}")))
}

/// Frame times about `hz`, each up to an eighth off.
struct Pace(f64, u32);

impl Pace {
    fn next(&mut self) -> f64 {
        self.1 = self.1.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let r = f64::from(self.1 >> 8) / f64::from(1u32 << 24);
        (1.0 + (r - 0.5) * 0.25) / self.0
    }
}

struct Game {
    w: World,
    s: PlaySession,
    table: EntityTable,
    held: Held,
    look: f64,
    /// Drawn between ticks, or from the last one as it used to be.
    now: bool,
}

impl Game {
    fn new(w: World) -> Game {
        let mut w = w;
        let s = PlaySession::start(&mut w).unwrap();
        Game {
            w,
            s,
            table: EntityTable::default(),
            held: Held::default(),
            look: 0.0,
            now: true,
        }
    }
    /// With its lift on its way for `ticks`.
    fn up(w: World, ticks: u32) -> Game {
        let mut g = Game::new(w);
        g.settle(20);
        g.s.fire_input(&mut g.w, "lift", "Open", "");
        g.settle(ticks);
        g
    }
    fn settle(&mut self, ticks: u32) {
        for _ in 0..ticks {
            self.s.tick(&mut self.w, self.held);
        }
    }
    fn frame(&mut self, dt: f64) {
        self.s.add_mouse(self.look * dt, 0.0);
        self.s.advance(&mut self.w, dt, self.held);
        if self.now {
            self.s.place_things(&self.w);
        }
        self.table.begin_frame(&self.w, Some(&self.s));
    }
    fn at(&self, h: Handle) -> V3 {
        self.table.pos(self.w.things.row(h).unwrap())
    }
    fn brush(&self, row: usize) -> fio_geometry::placement::Runtime {
        let h = self.w.brushes.handle(row);
        match self.now {
            true => self.s.drawn_runtime().runtime(h),
            false => self.s.brush_runtime().runtime(h),
        }
        .unwrap()
    }
}

fn len(v: V3) -> f64 {
    v.iter().map(|x| x * x).sum::<f64>().sqrt()
}
fn sub(a: V3, b: V3) -> V3 {
    std::array::from_fn(|k| a[k] - b[k])
}

/// Two seconds of frames: the largest and the mean error of `what`, which
/// goes at `v` a second, in ticks of a movement of `speed`.
fn off(g: &mut Game, hz: f64, v: V3, speed: f64, what: &dyn Fn(&Game) -> V3) -> (f64, f64) {
    let mut pace = Pace(hz, 7);
    for _ in 0..20 {
        g.frame(pace.next());
    }
    let (mut last, mut worst, mut sum) = (what(g), 0.0f64, 0.0);
    let frames = (2.0 * hz) as usize;
    for _ in 0..frames {
        let dt = pace.next();
        g.frame(dt);
        let at = what(g);
        let e = len(sub(sub(at, last), v.map(|x| x * dt))) / (speed * TICK_DT);
        (worst, sum) = (worst.max(e), sum + e);
        last = at;
    }
    (worst, sum / frames as f64)
}

/// Measure `what` of the game `make` makes at every rate, before and now.
fn measure(
    kind: &str,
    make: &dyn Fn() -> Game,
    v: V3,
    speed: f64,
    bound: f64,
    what: &dyn Fn(&Game) -> V3,
) {
    let mut line = format!("{kind:<28}");
    let mut worst = 0.0f64;
    for hz in RATES {
        let mut g = make();
        g.now = false;
        let (a, am) = off(&mut g, hz, v, speed, what);
        let mut g = make();
        let (b, bm) = off(&mut g, hz, v, speed, what);
        line += &format!(" | {hz:>3} Hz {a:.2} ({am:.2}) -> {b:.3} ({bm:.3})");
        worst = worst.max(b);
    }
    println!("{line}");
    assert!(worst <= bound, "{kind}: {worst} ticks off");
}

const PATROL: &str = r#"{"type":"path_node","pos":[4000,96,-500],"properties":{"id":"far","name":"far"}},
    {"type":"monster","pos":[0,96,-500],"properties":{"id":"m","name":"m","wake_on_sight":false,"non_hostile":true,"patrol":true,"patrol_target":"far","sprite_width":128,"sprite_height":192}}"#;

fn prop(at: &str, more: &str) -> String {
    format!(
        r#"{{"type":"prop_physics","pos":{at},"properties":{{"id":"p","name":"p","model_path":"assets/models/none.obj","collision_size":[32,32,32],"linear_damping":0.0{more}}}}}"#
    )
}

fn sliding(g: &mut Game, row: usize, v: V3) {
    g.s.props.soma.wake(row, Some(v));
    g.settle(4);
}

#[test]
fn what_moves_is_drawn_by_the_frames_time() {
    let camera = || {
        let mut g = Game::new(world(&[], &[]));
        g.held.forward = true;
        g.settle(120);
        g
    };
    let walk = {
        let mut g = camera();
        let a = g.s.eye_now().pos;
        g.settle(60);
        sub(g.s.eye_now().pos, a)
    };
    let speed = len(walk);
    measure("camera", &camera, walk, speed, BOUND, &|g| {
        g.s.render_eye().pos
    });

    let monster = || {
        let mut g = Game::new(world(&[], &[PATROL]));
        g.settle(121);
        g
    };
    let (m, v) = {
        let mut g = monster();
        let m = thing(&g.w, "m");
        let at = |g: &Game| g.w.things.pos[g.w.things.row(m).unwrap()].to_array();
        let a = at(&g);
        g.settle(60);
        (m, sub(at(&g), a))
    };
    assert!(len(v) > 50.0, "it walks: {v:?}");
    measure("monster", &monster, v, len(v), BOUND, &|g| g.at(m));

    let p = prop(
        "[0,300,-200]",
        r#","physics_enabled":true,"no_collision":false,"gravity":false"#,
    );
    let v = [150.0, 0.0, 40.0];
    let loose = || {
        let mut g = Game::new(world(&[], &[&p]));
        g.settle(2);
        sliding(&mut g, 0, v);
        g
    };
    measure("physics prop", &loose, v, len(v), BOUND, &|g| {
        g.at(thing(&g.w, "p"))
    });

    let brush = r#"{"id":"b","pos":[0,300,-200],"size":[64,64,64],"is_physics":true,"physics_gravity":false,"physics_linear_damping":0.0}"#;
    let body = || {
        let mut g = Game::new(world(&[brush], &[]));
        g.settle(2);
        sliding(&mut g, 0, v);
        g
    };
    measure("physics brush", &body, v, len(v), BOUND, &|g| {
        g.brush(1).centre
    });

    let lift = || Game::up(world(&[LIFT], &[]), 30);
    let up = [0.0, 120.0, 0.0];
    measure("lift, door", &lift, up, 120.0, BOUND, &|g| {
        g.brush(1).centre
    });

    let wheel = r#"{"id":"r","pos":[600,100,0],"size":[64,128,16],"is_mover":true,"start_on":true,"rotate":true,"rotation_speed":90,"rotation_axis":[0,1,0],"distance":0}"#;
    let turning = || {
        let mut g = Game::new(world(&[wheel], &[]));
        g.settle(10);
        g
    };
    let v = {
        let mut g = turning();
        g.now = false;
        let a = g.brush(1).angle;
        g.settle(30);
        (g.brush(1).angle - a) * 2.0
    };
    assert!(v.abs() > 1.0, "it turns");
    // (From 0 again at each full turn: told from where it was.)
    measure(
        "turning brush (its angle)",
        &turning,
        [v, 0.0, 0.0],
        v.abs(),
        BOUND,
        &|g| [g.brush(1).angle, 0.0, 0.0],
    );

    let shot = || {
        let mut g = Game::new(world(&[], &[]));
        let store = &mut g.s.monsters.combat.projectiles;
        store.add([0.0, 900.0, 0.0], [600.0, 0.0, 0.0], 5, 1.0, 60.0);
        g.settle(2);
        g
    };
    measure("projectile", &shot, [600.0, 0.0, 0.0], 600.0, BOUND, &|g| {
        let at = match g.now {
            true => g.s.drawn_shot(0),
            false => g.s.monsters.combat.projectiles.pos[0],
        };
        at.map(f64::from)
    });

    let two = || {
        let mut g = Game::new(world(&[], &[]));
        g.s.add_player(&g.w).unwrap();
        g.s.set_input(1, Keys::W);
        for _ in 0..120 {
            g.s.set_input(1, Keys::W);
            g.settle(1);
        }
        g
    };
    measure("second player", &two, walk, speed, BOUND, &|g| {
        g.s.body_seen(1).unwrap().pos
    });

    // Carried by a mover.
    let lamp = r#"{"type":"light","pos":[600,80,0],"properties":{"id":"l","name":"l","parent_mover":"lift"}}"#;
    let lit = || Game::up(world(&[LIFT], &[lamp]), 30);
    measure("light on a mover", &lit, up, 120.0, BOUND, &|g| {
        g.at(thing(&g.w, "l"))
    });
    let decal = r#"{"type":"decal","pos":[600,48,10],"properties":{"id":"k","name":"k","parent_mover":"lift"}}"#;
    let marked = || Game::up(world(&[LIFT], &[decal]), 30);
    measure("decal on a mover", &marked, up, 120.0, BOUND, &|g| {
        g.at(thing(&g.w, "k"))
    });
}

/// The Rotate animation: how far the drawn matrix has turned.
/// The streaming of a Big World map takes in who moved too: neither has the
/// list to itself.
#[test]
fn a_lift_in_a_big_world_is_drawn_by_the_frames_time() {
    let big = r#"{"type":"bigworldsettings","pos":[0,32,0],"properties":{"id":"bw","name":"bw","enabled":true,"disk_streaming":false,"activation_radius":2048.0,"deactivation_radius":3072.0,"sim_near_radius":1024.0}}"#;
    let mut g = Game::up(world(&[LIFT], &[big]), 30);
    assert!(g.s.streaming.is_some());
    let up = [0.0, 120.0, 0.0];
    let (most, _) = off(&mut g, 144.0, up, 120.0, &|g| g.brush(1).centre);
    assert!(most < BOUND, "{most} ticks off");
}

#[test]
fn a_turning_model_is_drawn_by_the_frames_time() {
    let fan = r#"{"type":"prop","pos":[0,100,-200],"properties":{"id":"f","name":"f","model_path":"assets/models/none.obj","rotate_enabled":true,"rotate_autostart":true,"rotate_speed":60,"rotate_axis":"y","rotate_mode":"continuous"}}"#;
    let make = || {
        let mut g = Game::new(world(&[], &[fan]));
        g.settle(10);
        g
    };
    measure(
        "model's Rotate (its angle)",
        &make,
        [60.0, 0.0, 0.0],
        60.0,
        BOUND,
        &|g| {
            let m = g
                .table
                .model_base_matrix(g.w.things.row(thing(&g.w, "f")).unwrap());
            [
                f64::from(m[8]).atan2(f64::from(m[0])).to_degrees(),
                0.0,
                0.0,
            ]
        },
    );
}

/// In the hands: as the drawn eye sees it, it stays where it is, walking and
/// turning; and what is on a lift keeps its height over the drawn lift.
#[test]
fn what_is_carried_does_not_slide() {
    for (kind, more, view) in [
        (
            "held prop (a body)",
            r#","physics_enabled":true,"no_collision":false,"carry_enabled":true"#,
            0.0,
        ),
        (
            "held prop (no body)",
            r#","physics_enabled":false,"carry_enabled":true,"no_collision":true"#,
            0.0,
        ),
        (
            "held prop (a body), turning",
            r#","physics_enabled":true,"no_collision":false,"carry_enabled":true"#,
            300.0,
        ),
        (
            "held prop (no body), turning",
            r#","physics_enabled":false,"carry_enabled":true,"no_collision":true"#,
            300.0,
        ),
    ] {
        let p = prop("[0,40,60]", more);
        let make = || {
            let mut g = Game::new(world(&[], &[&p]));
            g.settle(30);
            let d = sub(g.w.things.pos[1].to_array(), g.s.eye_now().pos);
            g.s.players[0].body.angle = d[0].atan2(d[2]);
            g.s.players[0].body.pitch = d[1].atan2(d[0].hypot(d[2]));
            g.s.queue_use_key();
            g.settle(1);
            assert_eq!(
                g.s.players[0].hands.held_thing(),
                Some(thing(&g.w, "p")),
                "{kind}"
            );
            g.held.forward = true;
            g.settle(1);
            g.look = view;
            for _ in 0..120 {
                g.s.add_mouse(view * TICK_DT, 0.0);
                g.settle(1);
            }
            g
        };
        // (In ticks of the player's walk.)
        measure(kind, &make, [0.0; 3], 320.0, 0.05, &|g| {
            let eye = g.s.render_eye();
            let d = sub(g.at(thing(&g.w, "p")), eye.pos);
            let (s, c) = eye.angle.sin_cos();
            [d[0] * c - d[2] * s, d[1], d[0] * s + d[2] * c]
        });
    }

    let riders = [
        ("prop on a lift", prop("[600,64.5,0]", r#","physics_enabled":true,"no_collision":false"#)),
        (
            "monster on a lift",
            r#"{"type":"monster","pos":[600,144,0],"properties":{"id":"p","name":"p","wake_on_sight":false,"non_hostile":true,"sprite_width":128,"sprite_height":192}}"#.to_string(),
        ),
    ];
    for (kind, rider) in &riders {
        let make = || {
            let mut g = Game::new(world(&[LIFT], &[rider]));
            // (Awake here; asleep: `sleepers_do_not_sink_into_a_fast_lift`.)
            g.s.props.soma.controls.sleep_enabled = false;
            if !g.s.props.soma.is_empty() {
                g.s.props.soma.wake(0, None);
            }
            g.settle(10);
            g.s.fire_input(&mut g.w, "lift", "Open", "");
            g.settle(90);
            g
        };
        measure(kind, &make, [0.0, 120.0, 0.0], 120.0, 0.05, &|g| {
            g.at(thing(&g.w, "p"))
        });
        measure(
            &format!("{kind}: over it"),
            &make,
            [0.0; 3],
            120.0,
            0.05,
            &|g| sub(g.at(thing(&g.w, "p")), g.brush(1).centre),
        );
    }
    let make = || {
        let mut g = Game::new(world(&[LIFT], &[]));
        g.s.players[0].body.pos = fio_math::Vec3::new(600.0, 100.0, 0.0);
        g.settle(60);
        g.s.fire_input(&mut g.w, "lift", "Open", "");
        g.settle(90);
        g
    };
    let raft = r#"{"id":"b","pos":[600,300,0],"size":[256,64,256],"is_physics":true,"physics_gravity":false,"physics_linear_damping":0.0,"physics_density":50}"#;
    let afloat = || {
        let mut g = Game::new(world(&[raft], &[]));
        g.s.props.soma.controls.sleep_enabled = false;
        g.s.players[0].body.pos = fio_math::Vec3::new(600.0, 375.0, 0.0);
        g.settle(30);
        sliding(&mut g, 0, [120.0, 0.0, 0.0]);
        g.settle(30);
        g
    };
    measure(
        "player on a physics brush",
        &afloat,
        [120.0, 0.0, 0.0],
        120.0,
        0.05,
        &|g| g.s.render_eye().pos,
    );
    measure(
        "player on a physics brush: over it",
        &afloat,
        [0.0; 3],
        120.0,
        0.05,
        &|g| sub(g.s.render_eye().pos, g.brush(1).centre),
    );
    measure(
        "player on a lift",
        &make,
        [0.0, 120.0, 0.0],
        120.0,
        0.05,
        &|g| g.s.render_eye().pos,
    );
    measure(
        "player on a lift: over it",
        &make,
        [0.0; 3],
        120.0,
        0.05,
        &|g| sub(g.s.render_eye().pos, g.brush(1).centre),
    );
}

/// Put somewhere (a teleport, a respawn, the console), a thing is drawn there
/// at once, however near it is; what a game puts a little further on every
/// tick moves.
#[test]
fn what_is_put_somewhere_is_drawn_there() {
    let p = prop(
        "[0,300,-200]",
        r#","physics_enabled":true,"no_collision":false,"gravity":false"#,
    );
    let lamp = r#"{"type":"light","pos":[0,80,0],"properties":{"id":"l","name":"l"}}"#;
    let mut g = Game::new(world(&[], &[PATROL, &p, lamp]));
    g.settle(120);
    sliding(&mut g, 0, [100.0, 0.0, 0.0]);
    for (id, dt) in [("m", 0.004), ("p", 0.006), ("m", 0.009), ("p", 0.003)] {
        let h = thing(&g.w, id);
        g.frame(dt);
        let now = g.w.things.pos[g.w.things.row(h).unwrap()].to_array();
        let to = [now[0], now[1] + 200.0, now[2] + 20.0];
        g.s.place_thing(&mut g.w, h, to);
        // (Seen at once, before any tick.)
        g.s.place_things(&g.w);
        g.table.begin_frame(&g.w, Some(&g.s));
        assert_eq!(g.at(h), to, "{id}");
        // Its first tick there may move it on; none of the way there is seen.
        for _ in 0..12 {
            g.frame(0.004);
            // (From where the game has it: Soma puts a body it is just
            // stepping back where that was.)
            let is = g.w.things.pos[g.w.things.row(h).unwrap()].to_array();
            let off = len(sub(g.at(h), is));
            assert!(off < 20.0, "{id}: {off} from {is:?}, put at {to:?}");
        }
    }
    let h = thing(&g.w, "l");
    let mut at = g.w.things.pos[g.w.things.row(h).unwrap()].to_array();
    let mut seen = Vec::new();
    for _ in 0..80 {
        // (As in the tick the next frame has: every second one has one.)
        let before = g.s.ticks;
        g.frame(TICK_DT * 0.5);
        seen.push(g.at(h)[0]);
        if g.s.ticks == before {
            at[0] += 2.0;
            g.s.place_thing(&mut g.w, h, at);
        }
    }
    let steps: Vec<f64> = seen[20..].windows(2).map(|w| w[1] - w[0]).collect();
    assert!(steps.iter().all(|s| (s - 1.0).abs() < 0.1), "{steps:?}");
}

/// Once it stands still a thing is drawn just where it is, and nothing of it
/// is left in the table.
#[test]
fn what_stops_is_where_it_is_and_costs_nothing() {
    let door = r#"{"id":"d","name":"d","pos":[600,100,0],"size":[64,128,16],"is_door":true,"door_speed":300,"door_distance":100,"door_direction":"up","door_open_time":100}"#;
    let p = prop(
        "[0,40,-200]",
        r#","physics_enabled":true,"no_collision":false"#,
    );
    let mut g = Game::new(world(&[door], &[&p]));
    g.s.fire_input(&mut g.w, "d", "Open", "");
    g.s.props.soma.wake(0, Some([80.0, 40.0, 0.0]));
    let mut pace = Pace(144.0, 3);
    let mut most = 0;
    for _ in 0..144 * 6 {
        g.frame(pace.next());
        most = most.max(g.s.motion.len());
    }
    assert!(most >= 2, "both were on their way");
    assert!(g.s.motion.on() && g.s.motion.is_empty(), "{:?}", g.s.motion);
    let p = thing(&g.w, "p");
    let row = g.w.things.row(p).unwrap();
    assert_eq!(g.at(p), g.w.things.pos[row].to_array());
    let h = g.w.brushes.handle(1);
    assert_eq!(
        g.s.drawn_runtime().runtime(h),
        g.s.brush_runtime().runtime(h)
    );
    let still = g.s.drawn_runtime().generation();
    g.frame(pace.next());
    assert_eq!(
        g.s.drawn_runtime().generation(),
        still,
        "a reader has nothing to do"
    );
    // As a fresh table has it.
    let mut fresh = EntityTable::default();
    fresh.begin_frame(&g.w, Some(&g.s));
    assert_eq!(fresh.model_base_matrix(row), g.table.model_base_matrix(row));
}

fn busy() -> (World, &'static str) {
    let p = prop(
        "[0,300,-200]",
        r#","physics_enabled":true,"no_collision":false,"carry_enabled":true"#,
    );
    let b = r#"{"id":"b","pos":[200,300,-200],"size":[64,64,64],"is_physics":true,"physics_topples":true}"#;
    let lamp = r#"{"type":"light","pos":[600,80,0],"properties":{"id":"l","name":"l","parent_mover":"lift"}}"#;
    (world(&[LIFT, b], &[PATROL, &p, lamp]), "Open")
}

/// Drawing between ticks changes nothing of the game: the same ticks, with
/// the things placed at every frame and with nobody asking, leave the same
/// saved game.
#[test]
fn the_game_goes_as_it_goes_unseen() {
    let play = |seen: bool| {
        let (w, open) = busy();
        let mut g = Game::new(w);
        g.now = seen;
        g.held.forward = true;
        g.s.fire_input(&mut g.w, "lift", open, "");
        let mut pace = Pace(144.0, 11);
        for _ in 0..400 {
            g.frame(pace.next());
        }
        let mut save = g.s.capture_save(&g.w, "map", "now");
        save.remove("level");
        (
            g.s.ticks,
            format!("{:?}", g.s.players[0].body),
            fio_json::dumps_compact(&fio_json::Value::Object(save)),
        )
    };
    assert_eq!(play(true), play(false));
}

/// A frame that falls just on a tick (`--frames`: a tick a frame) is drawn as
/// the tick left everything, as it always was.
#[test]
fn a_frame_on_a_tick_is_drawn_as_the_tick_left_it() {
    let (w, open) = busy();
    let mut g = Game::new(w);
    g.s.fire_input(&mut g.w, "lift", open, "");
    for _ in 0..90 {
        g.frame(TICK_DT);
        assert!(!g.s.motion.on());
        let mut old = EntityTable::default();
        old.begin_frame(&g.w, Some(&g.s));
        for row in 0..g.w.things.len() {
            assert_eq!(old.pos(row), g.table.pos(row));
            assert_eq!(old.model_base_matrix(row), g.table.model_base_matrix(row));
        }
        for row in 1..3 {
            let h = g.w.brushes.handle(row);
            assert_eq!(
                g.s.drawn_runtime().runtime(h),
                g.s.brush_runtime().runtime(h)
            );
        }
    }
    let m = g.w.things.row(thing(&g.w, "m")).unwrap();
    assert_eq!(
        g.table.pos(m),
        g.w.things.pos[m].to_array(),
        "where its step put it"
    );
}

/// Picked up, let go of, on and off a lift, stepping more often or less: the
/// drawn place never jumps further than the thing goes.
#[test]
fn nothing_jumps_when_what_it_goes_with_changes() {
    let p = prop(
        "[0,40,60]",
        r#","physics_enabled":true,"no_collision":false,"carry_enabled":true"#,
    );
    let mut g = Game::new(world(&[], &[&p]));
    g.settle(30);
    let d = sub(g.w.things.pos[1].to_array(), g.s.eye_now().pos);
    g.s.players[0].body.angle = d[0].atan2(d[2]);
    g.s.players[0].body.pitch = d[1].atan2(d[0].hypot(d[2]));
    let (h, mut pace) = (thing(&g.w, "p"), Pace(144.0, 5));
    g.frame(0.001);
    g.frame(0.001);
    let mut last = g.at(h);
    for i in 0..600 {
        if i % 150 == 20 {
            g.s.queue_use_key();
        }
        g.held.forward = i > 60;
        let dt = pace.next();
        g.frame(dt);
        let at = g.at(h);
        let went = len(sub(at, last));
        // (The hands are quick, but no quicker than Soma lets a held body be.)
        assert!(went <= 1500.0 * dt + 0.5, "frame {i}: {went} in {dt}");
        last = at;
    }
}

/// What it costs with hundreds on their way at once. Run with
/// `cargo test --release -p fio-sim --test smooth_motion -- --ignored --nocapture`.
#[test]
#[ignore]
fn many_at_once() {
    // The lifts by themselves, and with the monsters going among them.
    for z in [-3000, 1000] {
        println!("lifts at z {z}");
        many(z);
    }
}

fn many(z: i32) {
    let mut things = Vec::new();
    for i in 0..500 {
        let at = format!("[{},{},{}]", i % 25 * 60, 300 + i / 25 * 60, -900);
        let p = prop(&at, r#","physics_enabled":true,"gravity":false"#);
        things.push(p.replace(r#""id":"p""#, &format!(r#""id":"p{i}""#)));
    }
    things.push(
        r#"{"type":"path_node","pos":[9000,96,900],"properties":{"id":"far","name":"far"}}"#.into(),
    );
    for i in 0..100 {
        things.push(format!(r#"{{"type":"monster","pos":[{},96,{}],"properties":{{"id":"m{i}","name":"m{i}","wake_on_sight":false,"non_hostile":true,"patrol":true,"patrol_target":"far","sprite_width":128,"sprite_height":192}}}}"#, i % 10 * 200, 900 + i / 10 * 200));
    }
    let lifts: Vec<String> = (0..50)
        .map(|i| {
            LIFT.replace("600,40,0", &format!("{},340,{z}", i * 40))
                .replace(r#""lift""#, &format!(r#""lift{i}""#))
        })
        .collect();
    let things: Vec<&str> = things.iter().map(String::as_str).collect();
    let lifts: Vec<&str> = lifts.iter().map(String::as_str).collect();
    let mut g = Game::new(world(&lifts, &things));
    for i in 0..50 {
        g.s.fire_input(&mut g.w, &format!("lift{i}"), "Open", "");
    }
    for row in 0..500 {
        g.s.props.soma.wake(row, Some([40.0, 0.0, 0.0]));
    }
    g.settle(4);
    fio_prof::set_enabled(true);
    let _ = fio_prof::take();
    let (mut pace, mut rows) = (Pace(144.0, 2), 0);
    let (mut place, mut before, frames) = (0.0, 0.0, 720);
    let ticks = g.s.ticks;
    for _ in 0..frames {
        g.s.advance(&mut g.w, pace.next(), g.held);
        let from = std::time::Instant::now();
        g.table.begin_frame(&g.w, Some(&g.s));
        before += from.elapsed().as_secs_f64();
        let from = std::time::Instant::now();
        g.s.place_things(&g.w);
        place += from.elapsed().as_secs_f64();
        rows += g.s.motion.len();
    }
    let ticks = (g.s.ticks - ticks) as f64;
    let mut spent = std::collections::BTreeMap::<&str, f64>::new();
    for span in fio_prof::take().into_iter().flat_map(|t| t.spans) {
        *spent.entry(span.name).or_default() += (span.end_ns - span.start_ns) as f64 * 1e-6;
    }
    fio_prof::set_enabled(false);
    println!("{} on their way", rows / frames);
    println!(
        "a frame: placed in {:.4} ms (the entity table {:.4} ms)",
        place * 1e3 / frames as f64,
        before * 1e3 / frames as f64
    );
    for name in ["motion", "physics", "monster ai", "tick"] {
        println!(
            "a tick: {name} {:.4} ms",
            spent.get(name).unwrap_or(&f64::NAN) / ticks
        );
    }
}

/// Two crates that sleep on a lift, one on the other, are drawn as far over
/// the drawn lift as they lie, however fast it goes.
#[test]
fn sleepers_do_not_sink_into_a_fast_lift() {
    for speed in [120, 600] {
        let lift = LIFT.replace(":120,", &format!(":{speed},"));
        let more = r#","physics_enabled":true,"no_collision":false"#;
        let crates = [("a", 64.0), ("b", 96.0)].map(|(id, y)| {
            prop(&format!("[600,{y:?},0]"), more).replace(r#""p""#, &format!(r#""{id}""#))
        });
        let mut g = Game::new(world(&[&lift], &[&crates[0], &crates[1]]));
        g.settle(200);
        assert_eq!(g.s.props.soma.rows.awake, [false, false]);
        g.s.fire_input(&mut g.w, "lift", "Open", "");
        g.settle(60);
        let y = g.brush(1).centre[1];
        for frame in 0..200 {
            g.frame(1.0 / 144.0);
            for (id, over) in [("a", 24.0), ("b", 56.0)] {
                let d = g.at(thing(&g.w, id))[1] - g.brush(1).centre[1];
                assert!((d - over).abs() < 0.01, "{speed}, {frame}: {id} at {d}");
            }
        }
        assert!(g.brush(1).centre[1] - y > speed as f64, "it went");
    }
}

/// Bodies on what moves are drawn where they lie on it, seen from it as it is
/// drawn: at rest or awake, one on another, on a slope, on what turns, on what
/// goes its way in corners, and on a model that turns.
#[test]
fn what_rides_stays_on_the_drawn_mover() {
    let body = |id: &str, at: [f64; 3]| {
        prop(
            &format!("{at:?}"),
            r#","physics_enabled":true,"no_collision":false"#,
        )
        .replace(r#""p""#, &format!(r#""{id}""#))
    };
    let stack = |x: f64, top: f64| {
        [16.0, 48.0, 80.0]
            .map(|y| body(&format!("c{y:.0}"), [x, top + y, 0.0]))
            .to_vec()
    };
    let one = |at: [f64; 3]| vec![body("c", at)];
    let brush = |more: &str| {
        format!(
            r#"{{"id":"lift","name":"lift","pos":[600,40,0],"size":[256,16,256],"is_mover":true{more}}}"#
        )
    };
    let (a, b) = (15f64.to_radians().sin(), 15f64.to_radians().cos());
    let sides = [[1, 0, 0], [-1, 0, 0], [0, 0, 1], [0, 0, -1]];
    let plane = |n: String, d: f64| format!(r#"{{"n":{n},"d":{d},"texture":"default.png"}}"#);
    let mut planes = sides.map(|n| plane(format!("{n:?}"), 128.0)).to_vec();
    planes.push(plane("[0,-1,0]".into(), 40.0));
    planes.push(plane(format!("[{a},{b},0]"), 0.0));
    let slope = format!(
        r#","distance":600,"speed":160,"direction":[0,1,0],"geometry":{{"planes":[{}]}}"#,
        planes.join(",")
    );
    let turns = r#","distance":0,"speed":60,"rotate":true,"rot_axis":[0,1,0]"#;
    let train = r#","distance":0,"speed":160,"path_target":"n0""#;
    let nodes = [[600, 40, 0], [900, 40, 0], [900, 40, -300], [600, 40, -300]];
    let nodes = (0..4).map(|i| {
        let next = (i + 1) % 4;
        format!(r#"{{"type":"path_node","pos":{:?},"properties":{{"id":"n{i}","name":"n{i}","next_node":"n{next}","speed":2.0}}}}"#, nodes[i])
    });
    let wheel = r#"{"type":"prop","pos":[600,40,0],"properties":{"id":"lift","name":"lift","render_mode":"model","model_path":"assets/models/Oil_Drum.obj","scale":[6.0,1.0,6.0],"no_collision":false,"collision_shape":"mesh","rotate_enabled":true,"rotate_axis":"y","rotate_autostart":true,"rotate_mode":"continuous","rotate_speed":60.0}}"#;
    let cases = [
        (
            "a crate on a lift",
            LIFT.to_string(),
            one([600.0, 64.0, 0.0]),
        ),
        ("a stack on a lift", LIFT.into(), stack(600.0, 48.0)),
        (
            "a crate on a tilted lift",
            brush(&slope),
            one([600.0, 58.0, 0.0]),
        ),
        ("a stack on a turntable", brush(turns), stack(680.0, 48.0)),
        ("a stack on a train", brush(train), {
            let mut all = stack(600.0, 48.0);
            all.extend(nodes);
            all
        }),
        (
            "a crate on a turning model",
            String::new(),
            vec![wheel.into(), body("c", [650.0, 110.0, 0.0])],
        ),
    ];
    let mut slipped = Vec::new();
    for (what, mover, things) in &cases {
        let model = mover.is_empty();
        let make = |asleep: bool| {
            let things: Vec<&str> = things.iter().map(String::as_str).collect();
            let brushes: Vec<&str> = [mover.as_str()].into_iter().filter(|_| !model).collect();
            let mut g = Game::new(world(&brushes, &things));
            g.settle(150);
            let bodies = g.s.props.things.len();
            assert!(bodies > 0, "{what}");
            if !asleep {
                g.s.props.soma.controls.sleep_enabled = false;
                (0..bodies).for_each(|row| g.s.props.soma.wake(row, None));
            }
            let input = match model {
                true => "StartRotate",
                false if what.contains("train") => "FollowPath",
                false => "Open",
            };
            g.s.fire_input(&mut g.w, "lift", input, "");
            g.settle(40);
            g
        };
        // A place as something at `at`, turned by `turn` about up, sees it.
        let from = |(at, turn): (V3, f64), p: V3| {
            let (d, (s, c)) = (sub(p, at), turn.sin_cos());
            [d[0] * c - d[2] * s, d[1], d[0] * s + d[2] * c]
        };
        let yaw = |g: &Game, h: Handle| {
            let m = g.table.model_base_matrix(g.w.things.row(h).unwrap());
            f64::from(-m[2]).atan2(f64::from(m[0]))
        };
        for asleep in [true, false] {
            // What each slides or hops there by itself, in a step of the
            // bodies: the simulation, tick by tick.
            let mut g = make(asleep);
            let (mut own, mut last) = (0.0f64, Vec::new());
            let mut steps = g.s.props.soma.physics_steps;
            for _ in 0..130 {
                g.settle(1);
                let soma = &g.s.props.soma;
                if std::mem::replace(&mut steps, soma.physics_steps) == steps {
                    continue;
                }
                let there = match model {
                    true => {
                        let row = g.w.things.row(thing(&g.w, "lift")).unwrap();
                        let turn = g.s.gameplay.state.rotations.items()[0].turn();
                        (g.w.things.pos[row].to_array(), turn.angle.to_radians())
                    }
                    false => {
                        let h = g.w.brushes.handle(1);
                        let rt = g.s.brush_runtime().runtime(h).unwrap();
                        (rt.centre, (rt.angle * rt.axis[1]).to_radians())
                    }
                };
                let now = soma.rows.position.iter().map(|&p| from(there, p));
                let now: Vec<V3> = now.collect();
                for (a, b) in now.iter().zip(&last) {
                    own = own.max(len(sub(*a, *b)));
                }
                last = now;
            }
            for hz in [60.0, 120.0, 144.0] {
                let mut g = make(asleep);
                let bodies: Vec<Handle> = g.s.props.things.clone();
                let there = |g: &Game| match model {
                    true => {
                        let h = thing(&g.w, "lift");
                        (g.at(h), yaw(g, h))
                    }
                    false => {
                        let rt = g.brush(1);
                        (rt.centre, (rt.angle * rt.axis[1]).to_radians())
                    }
                };
                let seen = |g: &Game, h: Handle| {
                    let there = there(g);
                    (from(there, g.at(h)), yaw(g, h) - there.1)
                };
                let mut pace = Pace(hz, 5);
                (0..20).for_each(|_| g.frame(pace.next()));
                let began = there(&g);
                let was: Vec<_> = bodies.iter().map(|&h| seen(&g, h)).collect();
                let (mut most, mut turned) = (0.0f64, 0.0f64);
                let (mut last, mut jump) = (was.clone(), 0.0f64);
                for _ in 0..(hz * 1.5) as usize {
                    g.frame(pace.next());
                    for (k, &h) in bodies.iter().enumerate() {
                        let now = seen(&g, h);
                        most = most.max(len(sub(now.0, was[k].0)));
                        jump = jump.max(len(sub(now.0, last[k].0)));
                        turned = turned.max((now.1 - was[k].1).sin().abs());
                        last[k] = now;
                    }
                }
                let to = there(&g);
                let went = len(sub(to.0, began.0)) + (to.1 - began.1).sin().abs() * 50.0;
                println!(
                    "{what}, asleep {asleep}, {hz} Hz: {most:.4} off its place, {jump:.4} in a frame ({own:.4} a step by itself), turned {turned:.4}"
                );
                assert!(went > 10.0, "{what}: it went {went}");
                // (A frame is up to an eighth longer; a step is two ticks.)
                let bound = own * 1.125 * 30.0 / hz + 0.01;
                let still = !asleep || most < 0.01 && turned < 1e-3;
                if jump > bound || !still {
                    slipped.push(format!(
                        "{what}, asleep {asleep}, {hz} Hz: {most} off, {jump} in a frame, turned {turned}"
                    ));
                }
            }
        }
    }
    assert!(slipped.is_empty(), "{}", slipped.join("\n"));
}

/// A ring that turns once in 30 seconds takes the pickups on it round: a
/// quarter of the way after 7.5 seconds, and home again after 30.
#[test]
fn a_turning_ring_takes_its_pickups_round() {
    let hub = r#"{"id":"hub","name":"hub","pos":[0,600,0],"size":[64,16,64],"brush_group":"Ring","is_mover":true,"start_on":true,"rotate":true,"rot_axis":[0,1,0],"speed":12.0,"distance":0.0}"#;
    let deck = r#"{"id":"deck","name":"deck","pos":[770,600,0],"size":[200,16,200],"brush_group":"Ring"}"#;
    let health = r#"{"type":"pickup","pos":[770,650,0],"properties":{"id":"health","name":"Health","brush_group":"Ring","pickup_type":"health"}}"#;
    let mut g = Game::new(world(&[hub, deck], &[health]));
    let row = |g: &Game| g.w.things.pos[g.w.things.row(thing(&g.w, "health")).unwrap()].to_array();
    let ticks = |s: f64| (s / TICK_DT).round() as u32;
    g.settle(ticks(7.5));
    let p = row(&g);
    assert!(p[0].abs() < 8.0 && (p[2].abs() - 770.0).abs() < 1.0, "a quarter: {p:?}");
    assert!((p[1] - 650.0).abs() < 1e-6, "{p:?}");
    g.settle(ticks(22.5));
    let p = row(&g);
    assert!((p[0] - 770.0).abs() < 1.0 && p[2].abs() < 8.0, "once round: {p:?}");
}
