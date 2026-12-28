//! The game is asked before a hit lands, and who did it is told
//! (`fio_sim::hits`): each kind of blow with a game that keeps what it was
//! asked and answers as the test says. A floor, a wall at z -1000, the start
//! at the origin facing -z, and what each test adds.

use std::sync::{Arc, Mutex};

use fio_ai::blow::{Blow, By};
use fio_game::{Event, Game, Hit, Host};
use fio_json::Value;
use fio_sim::input::{Action, Actions, PlayerInput};
use fio_sim::session::PlaySession;
use fio_world::{Handle, World};

type Asked = Arc<Mutex<Vec<Hit>>>;

struct Judge {
    asked: Asked,
    answer: Box<dyn Fn(&Hit) -> f64 + Send>,
    minds: bool,
}

impl Game for Judge {
    fn start(&mut self, _: &mut dyn Host) {}
    fn tick(&mut self, _: &mut dyn Host, _: f64) {}
    fn event(&mut self, _: &mut dyn Host, _: &Event) {}
    fn before_hit(&mut self, hit: &Hit) -> f64 {
        assert!(self.minds, "not asked");
        self.asked.lock().unwrap().push(hit.clone());
        (self.answer)(hit)
    }
    fn minds_hits(&self) -> bool {
        self.minds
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

/// The console's `hurt`, by nobody.
fn order() -> Blow {
    Blow::new("command", By::Nobody)
}

const M: &str = "10000000-0000-4000-8000-000000000001";
const N: &str = "10000000-0000-4000-8000-000000000002";
const B: &str = "20000000-0000-4000-8000-000000000001";
const D: &str = "30000000-0000-4000-8000-000000000001";

/// What an object's outputs tell the command `cmd`: who, and a blank wire.
fn wires(output: &str) -> String {
    format!(
        r#""io_connections":[{{"output":"{output}","target":"cmd","input":"RunCommand","parameter":"{output}={{value}}","delay":0,"fire_once":false}},
           {{"output":"{output}","target":"cmd","input":"RunCommand","parameter":"","delay":0,"fire_once":false}}]"#
    )
}

fn play(gun: &str, brushes: &str, things: &str) -> (World, PlaySession) {
    let doc = format!(
        r#"{{"version":5,"mass_unit":"kg","items":{{"custom1":{{"name":"Fan","weapon":{{"mode":"hitscan","damage":9,"pellets":5,"spread":2.0,"ammo":9}}}}}},"brushes":[{{"pos":[0,-8,0],"size":[4096,16,4096],"id":"floor"}},{{"pos":[0,128,-1000],"size":[4096,512,16],"id":"wall"}}{brushes}],
           "things":[{{"type":"playerstart","pos":[0,48,0],"properties":{{"name":"Start","id":"start","primary":true,"angle":90{gun}}},{}}},
           {{"type":"logic_command","pos":[0,0,0],"properties":{{"type":"logic_command","name":"cmd","id":"cmd","command":"own"}}}}{things}]}}"#,
        wires("OnPlayerDeath")
    );
    let mut w = World::from_level(&fio_json::parse(&doc).unwrap()).unwrap();
    let s = PlaySession::start(&mut w).unwrap();
    (w, s)
}

fn gun(id: &str) -> String {
    format!(r#","starting_weapon":"{id}""#)
}

fn judge(s: &mut PlaySession, answer: impl Fn(&Hit) -> f64 + Send + 'static) -> Asked {
    let asked = Asked::default();
    s.game = Some(Box::new(Judge { asked: asked.clone(), answer: Box::new(answer), minds: true }));
    asked
}

fn taken(asked: &Asked) -> Vec<Hit> {
    std::mem::take(&mut asked.lock().unwrap())
}

fn run(s: &mut PlaySession, w: &mut World, ticks: usize) {
    for _ in 0..ticks {
        s.tick_on(w);
    }
}

fn fire(s: &mut PlaySession, w: &mut World, place: usize) {
    s.set_input(place, PlayerInput { actions: Actions::NONE.with(Action::Fire), ..Default::default() });
    s.tick_on(w);
    s.set_input(place, PlayerInput::default());
}

fn asleep(id: &str, x: i32, z: i32, more: &str) -> String {
    format!(
        r#",{{"type":"monster","pos":[{x},96,{z}],"properties":{{"id":"{id}","name":"{id}","health":60,"sprite_width":128,"sprite_height":192,"wake_on_sight":false,"triggered":true{more}}},{}}}"#,
        wires("OnDeath")
    )
}

fn hunter(id: &str, z: i32, more: &str) -> String {
    format!(
        r#",{{"type":"monster","pos":[0,96,{z}],"properties":{{"id":"{id}","name":"{id}","health":60,"damage":5,"sprite_width":128,"sprite_height":192,"wake_on_sight":true{more}}}}}"#
    )
}

fn barrel(x: i32, z: i32, more: &str) -> String {
    format!(
        r#",{{"type":"prop_physics","pos":[{x},40,{z}],"properties":{{"type":"prop_physics","name":"{B}","id":"{B}","explosive":true,"explosive_health":15,"explosion_damage":400,"explosion_radius":200.0,"explosion_force":0.0,"burn_time":0.0,"debris":0,"scorch":false{more}}}}}"#
    )
}

fn drum(x: i32, y: i32, z: i32, mass: f64) -> String {
    format!(
        r#",{{"type":"prop_physics","pos":[{x},{y},{z}],"properties":{{"type":"prop_physics","name":"{D}","id":"{D}","render_mode":"model","model_path":"assets/models/Oil_Drum.obj","physics_enabled":true,"no_collision":false,"mass":{mass},"gravity":true}}}}"#
    )
}

fn at(w: &World, id: &str) -> Handle {
    let t = &w.things;
    t.handle((0..t.len()).find(|&r| &*t.ids[r] == id).unwrap())
}
fn props<'a>(w: &'a World, id: &str) -> &'a fio_json::Map {
    &w.things.props[w.things.row(at(w, id)).unwrap()]
}
fn health(w: &World, id: &str) -> i64 {
    props(w, id).get("health").and_then(Value::as_i64).unwrap()
}
fn said(s: &mut PlaySession) -> Vec<String> {
    std::mem::take(&mut s.gameplay.state.console_commands)
}

fn hit(victim: &str, attacker: &str, kind: &'static str, weapon: &str, damage: f64, health: f64) -> impl Fn(&Hit) -> bool {
    let want = (victim.to_string(), attacker.to_string(), kind, weapon.to_string(), damage, health);
    move |h: &Hit| {
        (h.victim.clone(), h.attacker.clone(), h.kind, h.weapon.clone(), h.damage, h.health) == want
    }
}

#[test]
fn a_shot_is_asked_about_once_a_pellet_and_its_killer_told() {
    let (mut w, mut s) = play(&gun("gun1"), "", &asleep(M, 0, -400, ""));
    run(&mut s, &mut w, 30);
    let asked = judge(&mut s, |h| h.damage);
    fire(&mut s, &mut w, 0);
    let hits = taken(&asked);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert!(hit(M, "!player", "bullet", "gun1", 17.0, 60.0)(&hits[0]), "{hits:?}");
    assert_eq!((hits[0].from[0], hits[0].from[2]), (0.0, 0.0), "from the player");
    // The game may make it worse.
    judge(&mut s, |_| 1000.0);
    run(&mut s, &mut w, 60);
    fire(&mut s, &mut w, 0);
    assert_eq!(health(&w, M), 43 - 1000);
    // Who did it goes to the wire that asks; the blank one runs its own.
    assert_eq!(said(&mut s), ["OnDeath=!player", "own"]);
    s.stop(&mut w);

    let (mut w, mut s) = play("", "", &asleep(M, 0, -400, r#","health":6000"#));
    s.players[0].arms.give_weapon(3, true);
    s.players[0].arms.ammo = 9;
    run(&mut s, &mut w, 30);
    let asked = judge(&mut s, |h| h.damage);
    let before = health(&w, M);
    fire(&mut s, &mut w, 0);
    let hits = taken(&asked);
    assert!(hits.len() > 1, "each pellet: {hits:?}");
    assert_eq!(before - health(&w, M), hits.iter().map(|h| h.damage as i64).sum::<i64>());
    assert!(hits.windows(2).all(|p| p[1].health == p[0].health - p[0].damage), "one after the other");
}

/// The shotgun's pellets spread: from near all of them land, from afar the
/// fewer the farther. What lands is one blow, with a mark on the wall for
/// every pellet that went by, and no two shots make the same pattern.
#[test]
fn a_shotgun_spreads() {
    let shot = |z: i32| {
        let (mut w, mut s) = play(&gun("gun2"), "", &asleep(M, 0, z, r#","health":6000"#));
        run(&mut s, &mut w, 30);
        let asked = judge(&mut s, |h| h.damage);
        fire(&mut s, &mut w, 0);
        let hits = taken(&asked);
        assert!(hits.len() <= 1, "one blow: {hits:?}");
        let by = s.gunfire.marks.len() as i64;
        let landed = hits.first().map_or(0, |h| h.damage as i64);
        assert_eq!(landed + 11 * by, 77, "{landed} landed, {by} went by");
        landed
    };
    let landed = [-200, -500, -650, -950].map(shot);
    assert_eq!(landed[..3], [77; 3]);
    assert!((22..77).contains(&landed[3]), "{landed:?}");

    let (mut w, mut s) = play(&gun("gun2"), "", "");
    run(&mut s, &mut w, 30);
    fire(&mut s, &mut w, 0);
    run(&mut s, &mut w, 70);
    fire(&mut s, &mut w, 0);
    let marks: Vec<_> = s.gunfire.marks.iter().map(|m| m.pos.to_array()).collect();
    assert_eq!(marks.len(), 14);
    assert!(marks[..7].iter().all(|m| !marks[7..].contains(m)));
}

/// Spikes: a `hurt` trigger with Monsters ticked wears down who flies into it,
/// and nobody beside it. The game is asked, as for every blow.
#[test]
fn a_hurt_trigger_hurts_who_flies_into_it() {
    let spikes = |who: &str, amount: i64| {
        format!(r#",{{"pos":[600,96,0],"size":[200,200,200],"id":"spikes","is_trigger":true,"trigger_type":"Multiple","trigger_activation":"touch","trigger_action":"hurt","hurt_amount":{amount},"trigger_poll_interval":0.25,"trigger_filters":{who}}}"#)
    };
    let flyer = r#","monster_type":"flying""#;
    let things = format!("{}{}", asleep(M, 600, 0, flyer), asleep(N, 900, 0, flyer));
    let after = |who: &str, amount: i64, ticks: usize| {
        let (mut w, mut s) = play("", &spikes(who, amount), &things);
        let asked = judge(&mut s, |hit| hit.damage);
        run(&mut s, &mut w, ticks);
        let blows = taken(&asked).iter().filter(|h| h.victim == M).count() as i64;
        (blows, health(&w, M), health(&w, N))
    };
    let (blows, hurt, beside) = after(r#"["player","monsters"]"#, 15, 40);
    assert!(blows > 0);
    assert_eq!((hurt, beside), (60 - 15 * blows, 60));
    assert_eq!(after(r#"["player","monsters"]"#, 60, 40), (1, 0, 60), "it dies of it");
    // Player alone ticked, as every map before: monsters pass through.
    assert_eq!(after(r#"["player"]"#, 60, 100), (0, 60, 60));
}

#[test]
fn a_blow_turned_to_nothing_leaves_no_trace() {
    let both = format!("{}{}", asleep(M, 0, -400, ""), hunter(N, -700, ""));
    for silent in [0.0, 0.4] {
        let (mut w, mut s) = play(&gun("gun1"), "", &both);
        s.gameplay.state.outputs = Some(Vec::new());
        run(&mut s, &mut w, 30);
        let was = props(&w, M).clone();
        s.gameplay.state.sounds.clear();
        judge(&mut s, move |h| if h.victim == M { silent } else { 0.0 });
        fire(&mut s, &mut w, 0);
        run(&mut s, &mut w, 240);
        assert_eq!(props(&w, M), &was);
        assert!(s.gunfire.blood.is_empty() && s.gunfire.marks.is_empty());
        let v = &s.players.vitals;
        assert_eq!((v.health, v.hits, v.last_pain, v.damage_marks.len()), (100.0, 0, None, 0));
        assert!(said(&mut s).is_empty());
    }
    // An explosive Prop, too: not even the damage so far.
    let (mut w, mut s) = play(&gun("gun1"), "", &barrel(0, -400, ""));
    run(&mut s, &mut w, 30);
    let asked = judge(&mut s, |_| 0.0);
    fire(&mut s, &mut w, 0);
    let hits = taken(&asked);
    assert_eq!(hits.len(), 1);
    assert!(hit(B, "!player", "bullet", "gun1", 17.0, 15.0)(&hits[0]), "{hits:?}");
    run(&mut s, &mut w, 60);
    assert!(!s.explosions.is_exploded(at(&w, B)) && s.explosions.blame.is_empty());
}

#[test]
fn below_nothing_heals_to_the_top_and_no_number_is_no_answer() {
    let (mut w, mut s) = play(&gun("gun1"), "", &asleep(M, 0, -400, ""));
    run(&mut s, &mut w, 2);
    let m = at(&w, M);
    s.hurt_monster(&mut w, m, 40, order());
    assert_eq!(health(&w, M), 20);
    let asked = judge(&mut s, |_| -30.0);
    let m = at(&w, M);
    s.hurt_monster(&mut w, m, 7, order());
    assert!(hit(M, "", "command", "", 7.0, 20.0)(&taken(&asked)[0]));
    assert_eq!(health(&w, M), 50);
    let m = at(&w, M);
    s.hurt_monster(&mut w, m, 7, order());
    assert_eq!(health(&w, M), 60, "what it began with");
    s.players.vitals.health = 80.0;
    s.hurt_player(0, 7, order());
    run(&mut s, &mut w, 1);
    assert!(taken(&asked).iter().any(hit("!player", "", "command", "", 7.0, 80.0)));
    assert_eq!(s.players.vitals.health, 100.0);
    for answer in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        judge(&mut s, move |_| answer);
        s.players.vitals.health = 100.0;
        s.hurt_player(0, 7, order());
        run(&mut s, &mut w, 1);
        assert_eq!(s.players.vitals.health, 93.0, "{answer}");
    }
    // One dead already is nobody to ask about.
    let asked = judge(&mut s, |_| -50.0);
    s.players.vitals.health = 7.0;
    s.hurt_player(0, 7, order());
    s.players.vitals.health = 0.0;
    run(&mut s, &mut w, 2);
    assert!(taken(&asked).is_empty() && s.players.vitals.dead);
}

#[test]
fn a_game_that_lets_all_land_or_minds_none_changes_nothing() {
    let both = format!("{}{}{}", asleep(M, 0, -400, ""), hunter(N, -700, r#","health":1000"#), barrel(300, -300, ""));
    let played = |game: Option<bool>| {
        let (mut w, mut s) = play(&gun("gun2"), "", &both);
        let asked = Asked::default();
        s.game = game.map(|minds| {
            Box::new(Judge { asked: asked.clone(), answer: Box::new(|h| h.damage), minds }) as Box<dyn Game>
        });
        for tick in 0..900 {
            match tick % 90 {
                30 => fire(&mut s, &mut w, 0),
                _ => s.tick_on(&mut w),
            }
        }
        assert_eq!(s.game.is_some(), game.is_some(), "the session has it back");
        let n = asked.lock().unwrap().len();
        let state = (w.to_level(), s.players.vitals.health, s.monsters.combat.rng.random(), said(&mut s));
        (state, n)
    };
    let (plain, _) = played(None);
    let (minding, n) = played(Some(true));
    assert!(n > 5 && plain.1 < 100.0, "{n} hits");
    assert!(minding == plain);
    assert!(played(Some(false)).0 == plain);
}

#[test]
fn a_game_may_keep_players_from_each_other() {
    let start = gun("gun1") + r#","friendly_fire":true"#;
    let (mut w, mut s) = play(&start, "", "");
    s.add_player(&w).unwrap();
    let id = s.players[1].id;
    s.players[1].body.pos.x = 0.0;
    s.players[1].body.pos.z = -300.0;
    run(&mut s, &mut w, 30);
    let asked = judge(&mut s, |h| if h.attacker.starts_with("!player") { 0.0 } else { h.damage });
    fire(&mut s, &mut w, 0);
    let other = format!("!player{id}");
    let hits = taken(&asked);
    assert_eq!(hits.len(), 1);
    assert!(hit(&other, "!player", "bullet", "gun1", 17.0, 100.0)(&hits[0]), "{hits:?}");
    assert_eq!(s.players[1].vitals.health, 100.0);
    s.hurt_player(id, 10, order());
    run(&mut s, &mut w, 1);
    assert_eq!(s.players[1].vitals.health, 90.0, "nobody's blow lands");
    // Without the game's say it does; the last one's killer is told.
    s.game = None;
    for _ in 0..6 {
        run(&mut s, &mut w, 40);
        fire(&mut s, &mut w, 0);
    }
    run(&mut s, &mut w, 2);
    assert!(s.players[1].dead());
    assert_eq!(said(&mut s), ["OnPlayerDeath=!player", "own"]);
}

#[test]
fn monsters_bullets_bites_and_bolts_are_asked_about() {
    for (z, more, kind) in [
        (-500, "", "bullet"),
        (-40, r#","monster_type":"flying""#, "melee"),
        (-500, r#","monster_type":"flying""#, "projectile"),
    ] {
        let (mut w, mut s) = play("", "", &hunter(M, z, more));
        let asked = judge(&mut s, |h| h.damage);
        run(&mut s, &mut w, 400);
        let hits = taken(&asked);
        assert!(!hits.is_empty(), "{kind}");
        let first = &hits[0];
        assert_eq!((&*first.victim, &*first.attacker, first.kind, first.health), ("!player", M, kind, 100.0));
        assert_eq!(s.players.vitals.health, (100.0 - hits.iter().map(|h| h.damage).sum::<f64>()).max(0.0));
        // It kills.
        judge(&mut s, |_| 1e6);
        run(&mut s, &mut w, 400);
        assert_eq!(said(&mut s), [format!("OnPlayerDeath={M}"), "own".into()], "{kind}");
    }
    // A monster's shot at a monster.
    let things = format!("{}{}", hunter(N, -900, r#","team":2"#), asleep(M, 0, -500, r#","team":3,"health":10"#));
    let (mut w, mut s) = play("", "", &things);
    let asked = judge(&mut s, |h| h.damage);
    run(&mut s, &mut w, 400);
    assert!(taken(&asked).iter().any(|h| h.victim == M && h.attacker == N && h.kind == "bullet"));
    assert_eq!(said(&mut s)[0], format!("OnDeath={N}"));
}

#[test]
fn an_explosion_is_whoevers_set_it_off() {
    // A rocket: its own weight, then its blast.
    let (mut w, mut s) = play(&gun("gun3"), "", &asleep(M, 0, -500, r#","health":6000"#));
    run(&mut s, &mut w, 30);
    let asked = judge(&mut s, |h| h.damage);
    fire(&mut s, &mut w, 0);
    run(&mut s, &mut w, 60);
    let hits = taken(&asked);
    let kinds: Vec<_> = hits.iter().map(|h| (&*h.attacker, h.kind, &*h.weapon)).collect();
    assert_eq!(kinds, [("!player", "projectile", "gun3"), ("!player", "explosion", "gun3")]);

    // A barrel the player shoots, beside a monster.
    let things = format!("{}{}", barrel(0, -400, ""), asleep(M, 120, -400, ""));
    let (mut w, mut s) = play(&gun("gun1"), "", &things);
    run(&mut s, &mut w, 30);
    let asked = judge(&mut s, |h| h.damage);
    fire(&mut s, &mut w, 0);
    run(&mut s, &mut w, 10);
    let hits = taken(&asked);
    assert_eq!(hits.len(), 2, "{hits:?}");
    assert!(hit(M, "!player", "explosion", "", 400.0, 60.0)(&hits[1]), "{hits:?}");
    assert_eq!(said(&mut s), ["OnDeath=!player", "own"]);

    // Set off by a wire it is nobody's but the barrel's.
    let (mut w, mut s) = play("", "", &things);
    let asked = judge(&mut s, |h| h.damage);
    s.fire_input(&mut w, B, "Damage", "30");
    assert!(hit(B, "", "command", "", 30.0, 15.0)(&taken(&asked)[0]));
    run(&mut s, &mut w, 10);
    assert_eq!(said(&mut s), [format!("OnDeath={B}"), "own".into()]);
}

#[test]
fn a_thrown_prop_is_its_throwers_and_one_that_fell_its_own() {
    for thrown in [true, false] {
        let things = format!("{}{}", asleep(M, 0, -400, ""), drum(0, 100, -200, 200.0));
        let (mut w, mut s) = play("", "", &things);
        s.add_player(&w).unwrap();
        let id = s.players[1].id;
        let asked = judge(&mut s, |h| h.damage);
        let row = s.props.row_of(at(&w, D)).unwrap();
        if thrown {
            s.props.soma.acting = id;
            s.props.soma.blame_player(row);
        }
        s.props.soma.wake(row, Some([0.0, 100.0, -600.0]));
        run(&mut s, &mut w, 60);
        let hits = taken(&asked);
        let by = if thrown { format!("!player{id}") } else { D.into() };
        assert!(!hits.is_empty(), "it met the monster");
        assert_eq!((&*hits[0].victim, &*hits[0].attacker, hits[0].kind), (M, &*by, "impact"));
        assert_eq!(said(&mut s), [format!("OnDeath={by}"), "own".into()]);
    }
}

/// Taken and thrown with their own hands, it is the second player's.
#[test]
fn whoever_throws_it_is_known() {
    let light = drum(0, 70, -80, 20.0).replace(r#""gravity":true"#, r#""gravity":true,"carry_enabled":true"#);
    let (mut w, mut s) = play("", "", &light);
    s.add_player(&w).unwrap();
    let id = s.players[1].id;
    s.players[0].body.pos.x = 600.0;
    s.players[1].body.pos.x = 0.0;
    s.players[1].body.pos.z = 0.0;
    let row = s.props.row_of(at(&w, D)).unwrap();
    s.players[1].input.press(Action::Use);
    run(&mut s, &mut w, 5);
    assert!(s.props.soma.is_held(row));
    s.players[1].input.press(Action::Fire);
    run(&mut s, &mut w, 1);
    assert!(!s.props.soma.is_held(row));
    assert_eq!((s.props.soma.blame[row], s.props.soma.blamer[row]), (true, id));
}

/// A burning barrel's fire is an explosion's, of whoever lit it.
#[test]
fn a_fire_is_whoevers_lit_it() {
    let things = format!("{}{}", barrel(0, -400, "").replace(r#""burn_time":0.0"#, r#""burn_time":60.0,"fuse":"fixed""#), asleep(M, 60, -400, r#","sprite_width":64,"sprite_height":64"#));
    let (mut w, mut s) = play(&gun("gun1"), "", &things);
    run(&mut s, &mut w, 30);
    let asked = judge(&mut s, |h| if h.kind == "explosion" { h.damage } else { h.damage.min(20.0) });
    fire(&mut s, &mut w, 0);
    run(&mut s, &mut w, 240);
    let hits = taken(&asked);
    assert_eq!((&*hits[0].victim, hits[0].kind), (B, "bullet"));
    // (It runs from the fire, at the player.)
    let burnt: Vec<_> = hits.iter().filter(|h| h.victim == M).collect();
    assert!(!burnt.is_empty() && burnt.iter().all(|h| (&*h.attacker, h.kind) == ("!player", "explosion")), "{hits:?}");
    assert_eq!(60 - health(&w, M), burnt.iter().map(|h| h.damage as i64).sum::<i64>());
}

#[test]
fn a_crush_and_a_trigger_are_asked_about() {
    let (mut w, mut s) = play("", "", &drum(0, 400, 0, 2000.0));
    let row = s.props.row_of(at(&w, D)).unwrap();
    s.props.soma.wake(row, None);
    let asked = judge(&mut s, |_| 0.0);
    run(&mut s, &mut w, 90);
    assert!(taken(&asked).iter().any(|h| h.kind == "crush" && h.attacker == D && h.victim == "!player"));
    assert_eq!(s.players.vitals.health, 100.0);
    // Nobody does what a trigger does.
    let hurt = r#",{"pos":[0,64,0],"size":[128,128,128],"id":"H","name":"H","is_trigger":true,"trigger_type":"multiple","trigger_action":"hurt","hurt_amount":60}"#;
    let (mut w, mut s) = play("", hurt, "");
    let asked = judge(&mut s, |h| h.damage);
    run(&mut s, &mut w, 200);
    assert!(hit("!player", "", "trigger", "", 60.0, 100.0)(&taken(&asked)[0]));
    assert_eq!(said(&mut s), ["OnPlayerDeath=", "own"]);
}

/// A barrel thrown down so hard that it goes off: no monster blames the
/// thrower for it (as in Python), but the dead were killed by them.
#[test]
fn a_thrown_barrels_blast_is_its_throwers() {
    let bomb = barrel(0, -400, "").replace("[0,40,", "[0,900,").replace(
        r#""burn_time":0.0"#,
        r#""burn_time":0.0,"render_mode":"model","model_path":"assets/models/Oil_Drum.obj","physics_enabled":true,"no_collision":false,"mass":20.0,"gravity":true"#,
    );
    let (mut w, mut s) = play("", "", &format!("{bomb}{}", asleep(M, 120, -400, "")));
    s.add_player(&w).unwrap();
    let id = s.players[1].id;
    run(&mut s, &mut w, 5);
    let asked = judge(&mut s, |h| h.damage);
    let row = s.props.row_of(at(&w, B)).unwrap();
    s.props.soma.acting = id;
    s.props.soma.blame_player(row);
    s.props.soma.wake(row, Some([0.0, -950.0, 0.0]));
    run(&mut s, &mut w, 240);
    let (by, hits) = (format!("!player{id}"), taken(&asked));
    let who: Vec<_> = hits.iter().map(|h| (&*h.victim, &*h.attacker, h.kind)).collect();
    assert_eq!(who, [(B, &*by, "impact"), (M, &*by, "explosion")]);
    assert_eq!(said(&mut s), [format!("OnDeath={by}"), "own".into()]);
}

/// `OnDamaged` says it the same way.
#[test]
fn a_hurt_monster_tells_by_whom() {
    let m = asleep(M, 0, -400, "").replace("OnDeath", "OnDamaged");
    let (mut w, mut s) = play(&gun("gun1"), "", &m);
    run(&mut s, &mut w, 30);
    fire(&mut s, &mut w, 0);
    assert_eq!(said(&mut s), ["OnDamaged=!player", "own"]);
    let h = at(&w, M);
    s.hurt_monster(&mut w, h, 5, order());
    assert_eq!(said(&mut s), ["OnDamaged=", "own"]);
}

/// The console's `hurt` with a name on it is a hit by them.
#[test]
fn an_ordered_blow_is_by_whom_it_says() {
    let things = format!("{}{}{}", asleep(M, 0, -400, ""), asleep(N, 600, -400, ""), barrel(120, -400, ""));
    let (mut w, mut s) = play("", "", &things);
    run(&mut s, &mut w, 2);
    let asked = judge(&mut s, |h| h.damage);
    let [m, n, b, other] = [M, N, B, "cmd"].map(|id| at(&w, id));
    let by_n = Blow::new("melee", n.into()).from([600.0, 96.0, -400.0]);
    s.hurt_monster(&mut w, m, 10, by_n);
    s.hurt_player(0, 10, by_n);
    run(&mut s, &mut w, 1);
    let hits = taken(&asked);
    assert!(hit(M, N, "melee", "", 10.0, 60.0)(&hits[0]) && hit("!player", N, "melee", "", 10.0, 100.0)(&hits[1]), "{hits:?}");
    assert_eq!(hits[1].from, [600.0, 96.0, -400.0]);
    assert_eq!(s.players.vitals.damage_marks.len(), 1);
    assert!(props(&w, M).contains_key("_aggro_target"));
    // A barrel set off so is theirs too, whatever they are.
    s.hurt_prop(&mut w, b, 30, Blow::new("projectile", other.into()));
    run(&mut s, &mut w, 10);
    let hits = taken(&asked);
    assert!(hit(B, "cmd", "projectile", "", 30.0, 15.0)(&hits[0]), "{hits:?}");
    assert!(hits.iter().any(|h| (&*h.victim, &*h.attacker, h.kind) == (M, "cmd", "explosion")), "{hits:?}");
    assert_eq!(said(&mut s), ["OnDeath=cmd", "own"]);
}
