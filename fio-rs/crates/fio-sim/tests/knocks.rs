//! An explosive Prop notices a hard knock whichever of a step's substeps it
//! comes in, once a landing, and nothing softer. (Python hears only a step's
//! last substep, and misses many of these.)

use std::sync::{Arc, Mutex};

use fio_game::{Event, Game, Hit, Host};
use fio_sim::input::{Action, PlayerInput};
use fio_sim::session::PlaySession;
use fio_world::{Handle, World};

/// Lets every hit land, and keeps them.
struct Ledger(Arc<Mutex<Vec<Hit>>>);

impl Game for Ledger {
    fn start(&mut self, _: &mut dyn Host) {}
    fn tick(&mut self, _: &mut dyn Host, _: f64) {}
    fn event(&mut self, _: &mut dyn Host, _: &Event) {}
    fn before_hit(&mut self, hit: &Hit) -> f64 {
        self.0.lock().unwrap().push(hit.clone());
        hit.damage
    }
    fn minds_hits(&self) -> bool {
        true
    }
    fn save(&mut self) -> Vec<u8> {
        Vec::new()
    }
    fn load(&mut self, _: &mut dyn Host, _: &[u8]) {}
    fn take_fault(&mut self) -> Option<String> {
        None
    }
    fn running(&self) -> bool {
        true
    }
}

/// A Prop of 100 health at `pos`, turned so; explosive or not.
fn drum(id: &str, pos: [f64; 3], turn: [f64; 3], explosive: bool) -> String {
    let ([x, y, z], [a, b, c]) = (pos, turn);
    format!(
        r#",{{"type":"prop_physics","pos":[{x:?},{y:?},{z:?}],"properties":{{"type":"prop_physics","name":"{id}","id":"{id}","rotation":[{a:?},{b:?},{c:?}],"render_mode":"model","model_path":"assets/models/Oil_Drum.obj","physics_enabled":true,"no_collision":false,"carry_enabled":true,"mass":20.0,"gravity":true,"explosive":{explosive},"explosive_health":100,"explosion_damage":0,"explosion_radius":10.0,"explosion_force":0.0,"burn_time":0.0,"debris":0,"scorch":false}}}}"#
    )
}

struct Play {
    w: World,
    s: PlaySession,
    asked: Arc<Mutex<Vec<Hit>>>,
}

/// A floor, a wall at z -1000, a table 400 high at x 800, the player at the
/// origin facing the wall.
fn play(things: &str) -> Play {
    let doc = format!(
        r#"{{"version":5,"mass_unit":"kg","brushes":[{{"pos":[0,-8,0],"size":[4096,16,4096],"id":"floor"}},{{"pos":[0,512,-1008],"size":[4096,1024,16],"id":"wall"}},{{"pos":[800,392,0],"size":[256,16,256],"id":"table"}}],
           "things":[{{"type":"playerstart","pos":[0,48,0],"properties":{{"name":"Start","id":"start","primary":true,"angle":90}}}}{things}]}}"#
    );
    let mut w = World::from_level(&fio_json::parse(&doc).unwrap()).unwrap();
    let mut s = PlaySession::start(&mut w).unwrap();
    let asked = Arc::default();
    s.game = Some(Box::new(Ledger(Arc::clone(&asked))));
    let mut p = Play { w, s, asked };
    p.run(4);
    assert!(p.taken().is_empty());
    p
}

impl Play {
    fn run(&mut self, ticks: usize) {
        for _ in 0..ticks {
            self.s.tick_on(&mut self.w);
        }
    }
    fn at(&self, id: &str) -> Handle {
        let t = &self.w.things;
        t.handle((0..t.len()).find(|&r| &*t.ids[r] == id).unwrap())
    }
    fn row(&self, id: &str) -> usize {
        self.s.props.row_of(self.at(id)).unwrap()
    }
    fn throw(&mut self, id: &str, v: [f64; 3]) {
        let row = self.row(id);
        self.s.props.soma.wake(row, Some(v));
    }
    /// The knocks since the last time: whose, and how hard.
    fn taken(&self) -> Vec<(String, f64)> {
        std::mem::take(&mut *self.asked.lock().unwrap()).into_iter().map(|h| (h.victim, h.damage)).collect()
    }
}

/// How hard a knock at `speed` is to 100 health.
fn harm(speed: f64) -> f64 {
    (speed - 450.0) / 5.0
}

/// Dropped from 15 heights, at speeds of one to four substeps a step: heard
/// every time, once, and as hard as it fell.
#[test]
fn a_barrel_dropped_hard_notices_from_any_height() {
    for (n, high) in (840..960).step_by(8).enumerate() {
        for speed in [500.0, 700.0] {
            let mut p = play(&drum("B", [0.0, high as f64, -400.0], [0.0; 3], true));
            // (Three times of the world, too: other steps.)
            p.s.props.soma.time_scale = [1.0, 0.5, 1.5][n % 3];
            let row = p.row("B");
            p.throw("B", [0.0, -speed, 0.0]);
            let (mut hits, mut fell) = (Vec::new(), 0.0f64);
            for _ in 0..400 {
                fell = fell.max(-p.s.props.soma.rows.velocity[row][1]);
                p.run(1);
                hits.extend(p.taken());
                if p.s.explosions.is_exploded(p.at("B")) {
                    break;
                }
            }
            assert_eq!(hits.len(), 1, "from {high} at {speed}: {hits:?}");
            // (The last step's own gravity comes on top.)
            let (least, most) = (harm(fell).min(100.0), harm(fell + 45.0).min(100.0));
            assert!((least - 1e-6..=most).contains(&hits[0].1), "from {high} at {speed}: fell at {fell}, {hits:?}");
        }
    }
}

/// On a corner it comes down on one after the other: one landing.
#[test]
fn a_landing_is_one_knock_however_it_turns() {
    for turn in [[20.0, 0.0, 0.0], [45.0, 30.0, 0.0], [70.0, 0.0, 15.0], [90.0, 0.0, 0.0]] {
        for speed in [400.0, 500.0, 600.0] {
            let mut p = play(&drum("B", [0.0, 150.0, -400.0], turn, true));
            let row = p.row("B");
            p.throw("B", [60.0, -speed, 0.0]);
            let mut fell = 0.0f64;
            let mut harmed = 0.0;
            for _ in 0..300 {
                let v = p.s.props.soma.rows.velocity[row];
                fell = fell.max((v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt());
                p.run(1);
                harmed += p.taken().iter().map(|h| h.1).sum::<f64>();
            }
            // (A corner may move a little faster than the middle, spinning.)
            assert!(harmed > 0.0 && harmed <= harm(fell + 130.0), "{turn:?} at {speed}: {harmed}, fell at {fell}");
        }
    }
}

#[test]
fn a_barrel_thrown_at_a_wall_notices() {
    for speed in [600.0, 650.0, 700.0, 750.0, 800.0, 850.0, 900.0] {
        let mut p = play(&drum("B", [0.0, 300.0, -600.0], [0.0; 3], true));
        p.throw("B", [0.0, 150.0, -speed]);
        p.run(40);
        let hits = p.taken();
        assert_eq!(hits.len(), 1, "at {speed}: {hits:?}");
        assert!(hits[0].1 > harm(speed * 0.85) && hits[0].1 < harm(speed + 30.0), "at {speed}: {hits:?}");
    }
}

/// Struck by another Prop, both notice, and it is the thrower's doing.
#[test]
fn a_barrel_struck_by_another_prop_notices() {
    for speed in [700.0, 760.0, 820.0, 880.0, 940.0] {
        for both in [false, true] {
            let things = drum("B", [0.0, 0.0, -500.0], [0.0; 3], true) + &drum("D", [0.0, 6.0, -380.0], [0.0; 3], both);
            let mut p = play(&things);
            let row = p.row("D");
            let id = p.s.players[0].id;
            p.s.props.soma.acting = id;
            p.s.props.soma.blame_player(row);
            p.throw("D", [0.0, 40.0, -speed]);
            p.run(24);
            let hits = std::mem::take(&mut *p.asked.lock().unwrap());
            let of = |who: &str| hits.iter().filter(|h| h.victim == who).count();
            assert_eq!((of("B"), of("D")), (1, usize::from(both)), "at {speed}: {hits:?}");
            assert!(hits.iter().all(|h| h.kind == "impact" && h.attacker == "!player"), "{hits:?}");
        }
    }
}

/// Over the edge of a high table; and from a low one, which is no harm.
#[test]
fn a_barrel_pushed_over_an_edge_notices_when_it_is_high() {
    for push in [260.0, 300.0, 340.0] {
        let mut p = play(&drum("B", [900.0, 400.0, 0.0], [0.0; 3], true));
        p.throw("B", [push, 0.0, 0.0]);
        p.run(240);
        let high = p.taken();
        let y = p.w.things.pos[p.w.things.row(p.at("B")).unwrap()].y;
        assert!(y < 60.0, "it fell: {y}");
        let g = p.s.props.soma.gravity.abs();
        assert_eq!(!high.is_empty(), (2.0 * g * 400.0).sqrt() > 450.0, "{high:?}");
        assert!(high.len() <= 1, "{high:?}");
    }
}

#[test]
fn several_barrels_at_once_each_notice() {
    let ids = ["B0", "B1", "B2", "B3", "B4", "B5", "B6", "B7"];
    let things: String = ids
        .iter()
        .enumerate()
        .map(|(k, id)| drum(id, [k as f64 * 120.0 - 420.0, 300.0 + 37.0 * k as f64, -500.0], [0.0; 3], true))
        .collect();
    let run = |cores: usize| {
        fio_par::with_threads(cores, || {
            let mut p = play(&things);
            for id in ids {
                p.throw(id, [0.0, -650.0, 0.0]);
            }
            p.run(120);
            p.taken()
        })
    };
    let hits = run(1);
    let mut who: Vec<_> = hits.iter().map(|h| &*h.0).collect();
    who.sort_unstable();
    assert_eq!(who, ids, "{hits:?}");
    assert_eq!(hits, run(4), "whatever the core count");
}

/// Standing, a little above the floor as Play starts, rolling, stacked,
/// carried about and set down: nothing.
#[test]
fn a_barrel_at_rest_or_in_the_hands_is_not_knocked() {
    let things: String = [2.0, 8.0, 24.0]
        .iter()
        .enumerate()
        .map(|(k, y)| drum(&format!("S{k}"), [300.0 + 90.0 * k as f64, *y, -300.0], [0.0; 3], true))
        .collect::<String>()
        + &drum("T0", [300.0, 0.0, 300.0], [0.0; 3], true)
        + &drum("T1", [300.0, 70.0, 300.0], [0.0; 3], true)
        + &drum("R", [-300.0, 20.0, 300.0], [90.0, 0.0, 0.0], true)
        + &drum("H", [0.0, 70.0, -80.0], [0.0; 3], true);
    let mut p = play(&things);
    for id in ["S0", "S1", "S2", "T0", "T1"] {
        p.throw(id, [0.0; 3]);
    }
    p.throw("R", [120.0, 0.0, 0.0]);
    p.s.players[0].input.press(Action::Use);
    p.run(5);
    let h = p.row("H");
    assert!(p.s.props.soma.is_held(h));
    // Swung about against the floor and the wall.
    for k in 0..240 {
        let input = PlayerInput { move_z: 1.0, look: (if k % 40 < 20 { 60.0 } else { -60.0 }, 0.0), ..Default::default() };
        p.s.set_input(0, input);
        p.run(1);
    }
    p.s.set_input(0, PlayerInput::default());
    p.s.players[0].input.press(Action::Use);
    p.run(120);
    assert!(!p.s.props.soma.is_held(h));
    assert_eq!(p.taken(), []);
}

/// What plugins hear of the same contacts (`physics.landed`,
/// `physics.contact`) is as hard as it was, too.
#[test]
fn what_is_told_of_a_landing_is_how_hard_it_was() {
    use fio_sim::plugin_events::PluginEvent;
    for high in (560..640).step_by(8) {
        let mut p = play(&drum("B", [0.0, high as f64, -700.0], [0.0; 3], false));
        p.s.plugin_events.listen("physics.landed");
        p.s.plugin_events.listen("physics.contact");
        p.throw("B", [0.0, -100.0, -900.0]);
        let (mut landed, mut met) = (Vec::new(), Vec::new());
        for _ in 0..120 {
            p.run(1);
            for e in p.s.plugin_events.drain() {
                match e {
                    PluginEvent::Landed { speed, .. } => landed.push(speed),
                    PluginEvent::Contact { speed, .. } => met.push(speed),
                    _ => {}
                }
            }
        }
        assert!(landed.iter().any(|&v| v > 700.0), "from {high}: {landed:?}");
        assert!(met.iter().any(|&v| v > 700.0), "from {high}: {met:?}");
    }
}

/// The maps that come with Fio and have explosive Props: none is hurt by
/// where the map puts it, when all of them are let go as Play starts.
#[test]
fn no_shipped_maps_barrels_are_hurt_as_play_starts() {
    let root = fio_sim::assets::default_project_root();
    let mut files: Vec<_> = std::fs::read_dir(root.join("maps")).unwrap().map(|f| f.unwrap().path()).collect();
    files.retain(|f| f.extension().is_some_and(|e| e == "json"));
    files.sort();
    let mut seen = 0;
    for file in files {
        let doc = fio_json::parse_bytes(&std::fs::read(&file).unwrap()).unwrap();
        for woken in [false, true] {
            let Ok(mut w) = World::from_level(&doc) else { continue };
            let barrels: Vec<Handle> = (0..w.things.len())
                .map(|r| w.things.handle(r))
                .filter(|&h| fio_sim::explosions::thing_is_explosive(&w, h))
                .collect();
            if barrels.is_empty() {
                continue;
            }
            seen += 1;
            let mut s = PlaySession::start_in(&mut w, &root).unwrap();
            for tick in 0..600 {
                if tick == 4 && woken {
                    for &h in &barrels {
                        if let Some(row) = s.props.row_of(h) {
                            s.props.soma.wake(row, None);
                        }
                    }
                }
                s.tick_on(&mut w);
            }
            for &h in &barrels {
                assert!(!s.explosions.is_exploded(h) && s.explosions.damage_taken.is_empty(), "{}", file.display());
            }
        }
    }
    assert!(seen >= 2, "physics_test: {seen}");
}
