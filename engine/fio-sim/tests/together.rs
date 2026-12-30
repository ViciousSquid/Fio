//! One match on several machines (`fio_sim::together`): two sessions that
//! have nothing between them but packets, of which many are lost, are the
//! same world at every tick.

use std::collections::{BTreeSet, VecDeque};

use fio_logic::pystr::py_str;
use fio_sim::input::{Action, PlayerInput};
use fio_sim::session::{Held, PlaySession, TICK_DT};
use fio_sim::together::{bodies_alone, differs, digest, SeatInput};
use fio_sim::together_link::{Follow, Lead};
use fio_world::World;

const KEY: [u8; 16] = [7; 16];

/// A floor with monsters, pickups, a portal pair, loose props and a spawner.
/// `calm`: nobody there who hurts anybody, and boxes to run into.
fn level(calm: bool) -> fio_json::Value {
    let mut things = vec![
        r#"{"type":"playerstart","pos":[0,48,0],"properties":{"name":"Start","id":"start","primary":true,"angle":90,"starting_weapon":"gun2","friendly_fire":true,"game_keys":"R"}}"#.to_string(),
        r#"{"type":"path_node","pos":[-2000,96,-2000],"properties":{"id":"n1","name":"N1"}}"#.into(),
        r#"{"type":"portal","pos":[600,64,-600],"properties":{"id":"pa","name":"PA","angle":0,"target":"PB","width":128,"height":128}}"#.into(),
        r#"{"type":"portal","pos":[-600,64,-600],"properties":{"id":"pb","name":"PB","angle":180,"target":"PA","width":128,"height":128}}"#.into(),
    ];
    for n in 0..if calm { 0 } else { 6 } {
        let (x, z) = (n * 150 - 400, -500 - n * 40);
        things.push(format!(
            r#"{{"type":"monster","pos":[{x},64,{z}],"properties":{{"id":"m{n}","name":"M{n}","monster_type":"human","health":60,"awake":true}}}}"#
        ));
    }
    for n in 0..5 {
        things.push(format!(
            r#"{{"type":"pickup","pos":[{},24,-200],"properties":{{"id":"h{n}","name":"H{n}","item_type":"health","respawns":true}}}}"#,
            n * 80 - 160
        ));
    }
    // Loose things to run into, in heaps.
    for n in 0..30 {
        let (x, y, z) = (n % 6 * 90 - 225, 20 + n / 18 * 40, 150 + n / 6 % 3 * 70);
        things.push(format!(
            r#"{{"type":"prop_physics","pos":[{x},{y},{z}],"properties":{{"id":"p{n}","name":"P{n}","model_path":"m.obj","physics_enabled":true,"no_collision":false,"collision_size":[32,32,32],"mass":8}}}}"#
        ));
    }
    // And some that burst, into pieces that are things of their own.
    for n in 0..if calm { 0 } else { 12 } {
        let (x, z) = (n % 4 * 120 - 180, -140 - n / 4 * 120);
        things.push(format!(
            r#"{{"type":"prop_physics","pos":[{x},20,{z}],"properties":{{"id":"x{n}","name":"X{n}","model_path":"m.obj","physics_enabled":true,"no_collision":false,"collision_size":[40,40,40],"mass":20,"explosive":true,"explosive_health":10,"explosion_damage":10,"explosion_radius":160.0,"debris":6}}}}"#
        ));
    }
    let mut boxes = String::new();
    for n in 0..if calm { 60 } else { 0 } {
        let (x, z) = (n % 8 * 180 - 600, n / 8 * 180 - 500);
        let high = 16 + n % 3 * 40;
        boxes += &format!(
            r#",{{"pos":[{x},{},{z}],"size":[64,{high},64],"id":"b{n}"}}"#,
            high / 2
        );
    }
    let doc = format!(
        r#"{{"version":5,"brushes":[{{"pos":[0,-8,0],"size":[8192,16,8192],"id":"floor"}}{boxes}],"things":[{}]}}"#,
        things.join(",")
    );
    fio_json::parse(&doc).unwrap()
}

fn begin(mine: usize) -> (World, PlaySession) {
    begin_on(level(false), mine)
}

fn begin_on(level: fio_json::Value, mine: usize) -> (World, PlaySession) {
    let mut w = World::from_level(&level).unwrap();
    let mut s = PlaySession::start(&mut w).unwrap();
    s.add_player(&w).unwrap();
    s.share(mine, KEY);
    (w, s)
}

/// Somebody who walks, turns, jumps, shoots and reaches for things.
struct Hand(u64);

impl Hand {
    fn number(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn peaceful(&mut self, tick: u64, calm: bool) -> SeatInput {
        let mut does = self.does(tick);
        does.click &= !calm;
        does
    }

    fn does(&mut self, tick: u64) -> SeatInput {
        let mut input = PlayerInput::default();
        let way = self.0 >> 32;
        if tick.is_multiple_of(37) {
            self.number();
        }
        (input.move_x, input.move_z) = ((way % 3) as f64 - 1.0, (way / 3 % 3) as f64 - 1.0);
        let n = self.number();
        input.look = ((n % 41) as f64 - 20.0, (n / 41 % 9) as f64 - 4.0);
        input.actions.set(Action::Jump, n.is_multiple_of(50));
        input.actions.set(Action::Use, n.is_multiple_of(71));
        if n.is_multiple_of(97) {
            input.keys.push(("R", n.is_multiple_of(2)));
        }
        if n.is_multiple_of(211) {
            input.slots.push((n % 5) as u8 + 1);
        }
        SeatInput {
            input,
            click: n.is_multiple_of(5),
            ..SeatInput::default()
        }
    }
}

/// The ids of what things burst into, those there are now.
fn burst(w: &World, ids: &mut BTreeSet<String>) {
    for (props, id) in w.things.props.iter().zip(&w.things.ids) {
        let name = props.get("name").and_then(|n| n.as_str());
        if name.is_some_and(|n| n.contains("_debris")) && !ids.contains(&id[..]) {
            ids.insert(id.to_string());
        }
    }
}

/// Packets under way: each with the tick it arrives in.
#[derive(Default)]
struct Air(VecDeque<(u64, Vec<u8>)>);

impl Air {
    fn send(&mut self, at: u64, packet: Vec<u8>) {
        self.0.push_back((at, packet));
    }
    fn come(&mut self, now: u64) -> Vec<Vec<u8>> {
        let (here, on) = std::mem::take(&mut self.0)
            .into_iter()
            .partition(|p| p.0 <= now);
        self.0 = on;
        let here: VecDeque<(u64, Vec<u8>)> = here;
        here.into_iter().map(|p| p.1).collect()
    }
}

/// What is between the two: of 100 packets so many are lost, each is `far`
/// ticks under way and up to `jitter` more, and they arrive in every
/// `bunch`th tick alone.
#[derive(Clone, Copy, Debug)]
struct Way {
    lost: u64,
    far: u64,
    jitter: u64,
    bunch: u64,
    /// From this tick on nothing arrives for so many ticks, once.
    stuck: (u64, u64),
}

/// How a guest saw it.
#[derive(Debug, Default)]
struct Felt {
    /// Ticks in which the world stood still.
    stood: u64,
    /// Ticks until what they did was in their world, on average.
    late: f64,
    /// How far the eye was from where what they had done took them, on
    /// average, and the farthest it went in one tick.
    off: f64,
    leap: f64,
    /// How late things were in the second before that hiccup, and in the one
    /// after it.
    before: f64,
    after: f64,
}

/// `ticks` of the two playing; `foresees`: the guest's own steps are shown at
/// once.
fn play_together(ticks: u64, way: Way, foresees: bool) -> Felt {
    play_on(false, ticks, way, foresees)
}

fn play_on(calm: bool, ticks: u64, way: Way, foresees: bool) -> Felt {
    let Way {
        lost,
        far,
        jitter,
        bunch,
        stuck,
    } = way;
    let arrives = |tick: u64| {
        let tick = tick.div_ceil(bunch) * bunch;
        match (stuck.0..stuck.0 + stuck.1).contains(&tick) {
            true => stuck.0 + stuck.1,
            false => tick,
        }
    };
    let mut lates = Vec::new();
    let (mut hw, mut host) = begin_on(level(calm), 0);
    let (mut gw, mut guest) = begin_on(level(calm), 1);
    assert_eq!(digest(&host, &hw), digest(&guest, &gw));
    let (mut lead, mut follow) = (Lead::new(1, &[None, Some(9)]), Follow::new(1));
    let mut hands = [Hand(0x1234_5678_9abc), Hand(0xfeed_beef_0042)];
    let mut luck = Hand(99);
    let (mut there, mut back) = (Air::default(), Air::default());
    let (mut compared, mut most, mut bytes) = (0, 0, 0);
    guest.together.as_mut().unwrap().foresees = foresees;
    let mut felt = Felt::default();
    let (mut pieces, mut theirs) = (BTreeSet::new(), BTreeSet::new());
    // By input: where the eye was shown then, and where it took them.
    let (mut shown, mut true_at, mut late) = (Vec::new(), Vec::new(), 0);
    for tick in 1..=ticks {
        // The host: what came, a frame, its tick.
        for packet in there.come(tick) {
            assert_eq!(lead.hear(9, &packet), Some(None), "apart at tick {tick}");
        }
        let bodies = match lead.roomy() {
            true => host.bodies_to_tell(&hw),
            false => Vec::new(),
        };
        most = most.max(bodies.len());
        let frame = lead.make_with(&hands[0].peaceful(tick, calm), bodies);
        host.together.as_mut().unwrap().push(frame);
        assert_eq!(host.advance(&mut hw, TICK_DT * 1.0001, Held::default()), 1);
        lead.came_to(std::mem::take(&mut host.together.as_mut().unwrap().digests));
        burst(&hw, &mut pieces);
        for packet in lead.packets(9) {
            bytes += packet.len();
            if luck.number() % 100 >= lost {
                back.send(arrives(tick + far + luck.number() % (jitter + 1)), packet);
            }
        }
        // The guest: what came, what its player does, the ticks there are.
        for packet in back.come(tick) {
            let frames = follow.hear(&packet).expect("a packet of the host's");
            for f in frames {
                assert!(guest.together.as_mut().unwrap().push(f));
            }
        }
        let does = hands[1].peaceful(tick, calm).as_sent();
        assert!(follow.does(&does));
        guest.together.as_mut().unwrap().sent(&does);
        let ran = guest.advance(&mut gw, TICK_DT, Held::default());
        felt.stood += u64::from(ran == 0);
        burst(&gw, &mut theirs);
        guest.foresee(&gw, 1.0);
        let place = |at: [f64; 3]| fio_math::DVec3::from_array(at);
        shown.push(match guest.foreshown() {
            Some(at) => place(at),
            None => place(guest.eye_now().pos),
        });
        while true_at.len() + guest.together.as_ref().unwrap().on_the_way() < shown.len() {
            late += shown.len() - 1 - true_at.len();
            lates.push((shown.len() - 1 - true_at.len()) as f64);
            true_at.push(place(guest.eye_now().pos));
        }
        let t = guest.together.as_mut().unwrap();
        let came = std::mem::take(&mut t.digests);
        compared += came.len();
        follow.came_to(came);
        let packet = follow.packet(t.ran);
        if let Some(packet) = packet.filter(|_| luck.number() % 100 >= lost) {
            there.send(arrives(tick + far + luck.number() % (jitter + 1)), packet);
        }
    }
    // The guest runs what is left, and is where the host is.
    for tick in ticks + 1..ticks + 200 {
        for packet in lead.packets(9) {
            back.send(tick, packet);
        }
        for packet in back.come(tick) {
            for f in follow.hear(&packet).expect("a packet of the host's") {
                guest.together.as_mut().unwrap().push(f);
            }
        }
        if let Some(packet) = follow.packet(guest.together.as_ref().unwrap().ran) {
            lead.hear(9, &packet);
        }
        guest.advance(&mut gw, TICK_DT, Held::default());
        burst(&gw, &mut theirs);
    }
    assert_eq!((host.ticks, guest.ticks), (ticks, ticks));
    assert_eq!(digest(&host, &hw), digest(&guest, &gw));
    assert!(compared as u64 >= ticks / 60 - 4, "{compared}");
    let both = shown.iter().zip(&true_at);
    felt.off = both.map(|(a, b)| (*a - *b).length()).sum::<f64>() / true_at.len() as f64;
    if stuck.1 > 0 {
        let mean = |from: u64| lates[from as usize..from as usize + 60].iter().sum::<f64>() / 60.0;
        (felt.before, felt.after) = (mean(stuck.0 - 90), mean(stuck.0 + stuck.1 + 15));
    }
    felt.late = late as f64 / true_at.len() as f64;
    let leaps = shown.windows(2).map(|w| (w[1] - w[0]).length());
    felt.leap = leaps.filter(|l| *l < 200.0).fold(0.0, f64::max);
    println!(
        "{ticks} ticks, {way:?}, own steps at once: {foresees}: {felt:.2?} {:.2?}",
        guest.foreseen()
    );
    // Not only the numbers of the digest: the whole of what a save keeps.
    let bodies = &host.props.soma.rows.position;
    let moved = (0..bodies.len()).filter(|&n| {
        let from = [(n % 6 * 90) as f64 - 225.0, (150 + n / 6 % 3 * 70) as f64];
        (bodies[n][0] - from[0]).abs() + (bodies[n][2] - from[1]).abs() > 8.0
    });
    let (moved, bodies) = (moved.count(), bodies.len());
    let kb = bytes as f64 / 1000.0 / (ticks as f64 * TICK_DT);
    println!("{moved} of {bodies} loose things were moved, at most {most} told of at once; {kb:.1} KB/s to the guest");
    assert!(most > 0);
    assert!(bodies >= 30, "{bodies}");
    assert_eq!(pieces.is_empty(), calm, "something burst");
    assert_eq!(pieces, theirs, "pieces have one id on both machines");
    let mut ids: Vec<_> = hw.things.ids.iter().map(|i| i.to_string()).collect();
    ids.sort();
    let all = ids.len();
    ids.dedup();
    assert_eq!(ids.len(), all, "no two things have one id");
    let whole = |s: &mut PlaySession, w: &World| {
        s.players.act_as(0);
        let mut save = s.capture_save(w, "map", "now");
        if let Some(level) = save.get_mut("level").and_then(|l| l.as_object_mut()) {
            level.remove("created");
        }
        py_str(&fio_json::Value::Object(save))
    };
    let (a, b) = (whole(&mut host, &hw), whole(&mut guest, &gw));
    assert!(a == b, "the saves differ");
    let hurt: f64 = host.players.iter().map(|p| p.vitals.health).sum();
    assert_eq!(hurt < 200.0, !calm, "in a fight somebody is hurt");
    felt
}

const CABLE: Way = Way {
    lost: 0,
    far: 1,
    jitter: 0,
    bunch: 1,
    stuck: (0, 0),
};
const BAD: Way = Way {
    lost: 20,
    far: 2,
    jitter: 3,
    ..CABLE
};
/// As wireless ones do: nothing for a while, and then all of it.
const BUNCHES: Way = Way {
    lost: 5,
    jitter: 1,
    bunch: 6,
    ..CABLE
};
/// A good one that stops for a fifth of a second, once.
const HICCUP: Way = Way {
    jitter: 1,
    stuck: (1000, 12),
    ..CABLE
};

#[test]
fn two_machines_are_one_world() {
    play_together(3000, CABLE, true);
}

#[test]
fn and_over_a_bad_connection() {
    play_together(3000, BAD, true);
}

/// One's own steps are seen at once, wherever the frames are, and the world
/// is the same as without.
#[test]
fn own_steps_are_shown_before_the_host_has_said_so() {
    for way in [BAD, BUNCHES] {
        let without = play_on(true, 3000, way, false);
        let with = play_on(true, 3000, way, true);
        assert_eq!((with.stood, with.late), (without.stood, without.late));
        assert!(with.off < without.off / 3.0, "{with:?} {without:?}");
        assert!(
            with.leap < 2.0 * without.leap + 20.0,
            "{with:?} {without:?}"
        );
    }
}

/// The view turns with the mouse at once, though the tick that takes the turn
/// is still to come.
#[test]
fn the_own_view_turns_at_once() {
    let (_w, mut guest) = begin(1);
    let was = guest.render_eye().angle;
    let t = guest.together.as_mut().unwrap();
    t.unsent = (100.0, 0.0);
    let mut turn = SeatInput::default();
    turn.input.look = (100.0, 0.0);
    let turned = guest.render_eye().angle;
    assert!(turned < was - 0.01);
    guest.together.as_mut().unwrap().sent(&turn);
    assert_eq!(guest.render_eye().angle, turned);
    assert_eq!(guest.render_eye_of(0).angle, was);
}

/// Who leaves is out of the list at the same tick, and who sees through whose
/// eyes stays so.
#[test]
fn a_player_leaves_on_every_machine() {
    let (mut w, mut s) = begin(1);
    let mut lead = Lead::new(1, &[None, Some(9), Some(8)]);
    s.players.act_as(0);
    s.add_player(&w).unwrap();
    s.share(2, KEY);
    let third = s.players[2].id;
    lead.leave(9);
    let frame = lead.make(&SeatInput::default());
    s.together.as_mut().unwrap().push(frame);
    assert_eq!(s.advance(&mut w, TICK_DT * 1.0001, Held::default()), 1);
    assert_eq!((s.players.len(), s.seat()), (2, 1));
    assert_eq!(s.players[1].id, third);
    assert_eq!(s.players.id, third);
    // With no frame it stands still.
    assert_eq!(s.advance(&mut w, 1.0, Held::default()), 0);
    assert!(!s.unfinished());
}

/// Loose things that are somewhere else on one machine, however that came, are
/// put right by the frames alone: those that move at once, those that lie
/// still once the worlds were compared.
#[test]
fn loose_things_are_put_right() {
    let (mut hw, mut host) = begin_on(level(true), 0);
    let (mut gw, mut guest) = begin_on(level(true), 1);
    let (mut lead, mut follow) = (Lead::new(1, &[None, Some(9)]), Follow::new(1));
    let (mut luck, mut back) = (Hand(5), Air::default());
    let push = |s: &mut PlaySession, row: usize, by: f64| {
        let rows = &mut s.props.soma.rows;
        rows.position[row][0] += by;
        rows.velocity[row] = [by, 300.0, -by];
        (rows.awake[row], rows.still[row]) = (true, 0.0);
    };
    let (mut apart, mut empty) = (0, 0);
    for tick in 1..=1500u64 {
        // One falls otherwise there as all fall; one that lies is thrown
        // about there alone; and one is thrown about on both, not alike.
        match tick {
            20 => push(&mut guest, 25, 9.0),
            500 => push(&mut guest, 3, 40.0),
            800 => {
                push(&mut host, 12, 30.0);
                push(&mut guest, 12, -50.0);
            }
            _ => {}
        }
        if let Some(packet) = follow.packet(guest.together.as_ref().unwrap().ran) {
            if let Some(a) = lead.hear(9, &packet).unwrap() {
                assert!(bodies_alone(&a.parts), "{:?}", a.parts);
                host.tell_all_bodies();
                apart += 1;
            }
        }
        let bodies = host.bodies_to_tell(&hw);
        empty += u32::from(bodies.is_empty());
        let frame = lead.make_with(&SeatInput::default(), bodies);
        host.together.as_mut().unwrap().push(frame);
        assert_eq!(host.advance(&mut hw, TICK_DT * 1.0001, Held::default()), 1);
        lead.came_to(std::mem::take(&mut host.together.as_mut().unwrap().digests));
        for packet in lead.packets(9) {
            if luck.number() % 100 >= 20 {
                back.send(tick + 1 + luck.number() % 4, packet);
            }
        }
        for packet in back.come(tick) {
            for f in follow.hear(&packet).expect("a packet of the host's") {
                guest.together.as_mut().unwrap().push(f);
            }
        }
        follow.does(&SeatInput::default());
        guest.advance(&mut gw, TICK_DT, Held::default());
        follow.came_to(std::mem::take(
            &mut guest.together.as_mut().unwrap().digests,
        ));
        if tick == 700 || tick == 1400 {
            // (A box that lies askew on another rocks for good, told of or not.)
            assert!(host.props.soma.going().count() <= 2, "they lie still");
        }
    }
    while guest.together.as_ref().unwrap().ran < 1500 {
        for f in lead.packets(9).iter().flat_map(|p| follow.hear(p).unwrap()) {
            guest.together.as_mut().unwrap().push(f);
        }
        guest.advance(&mut gw, TICK_DT, Held::default());
    }
    assert_eq!(differs(&digest(&host, &hw), &digest(&guest, &gw)), [""; 0]);
    assert!(apart > 0 && apart < 6, "{apart}");
    assert!(empty > 600, "nothing is told of what lies still: {empty}");
}

/// After a hiccup things are soon as quick as they were before it.
#[test]
fn a_hiccup_is_over_when_the_line_is_back() {
    let felt = play_on(true, 1500, HICCUP, true);
    assert!(felt.after < felt.before + 2.0, "{felt:?}");
}

/// A guest's own shot is heard and seen in the tick in which they click, and
/// once; the other's is heard from where they stand.
#[test]
fn an_own_shot_is_heard_at_once_and_once() {
    use fio_sim::sounds::SoundRequest;
    let shots = |s: &mut PlaySession| {
        let of = s.players[0].arms.held_weapon().unwrap().sound.clone();
        assert!(!of.is_empty());
        let all = std::mem::take(&mut s.gameplay.state.sounds);
        let shot = all.into_iter().filter_map(|r| match r {
            SoundRequest::Play(p) if p.file == of => Some(p.position),
            _ => None,
        });
        shot.collect::<Vec<_>>()
    };
    let (mut w, mut s) = begin_on(level(true), 1);
    let mut lead = Lead::new(1, &[None, Some(9)]);
    let mut follow = Follow::new(1);
    let mut on_the_way: VecDeque<Vec<u8>> = VecDeque::new();
    let (mut heard, mut clicked) = (Vec::new(), Vec::new());
    for tick in 0..240u64 {
        let mut does = SeatInput::default();
        // (Faster than the weapon goes: some of them are none.)
        does.click = tick % 20 == 0 && tick < 200;
        let other = SeatInput {
            click: tick == 100,
            ..SeatInput::default()
        };
        follow.does(&does);
        s.together.as_mut().unwrap().sent(&does);
        lead.hear(9, &follow.packet(0).unwrap());
        let f = lead.make(&other);
        // (Ten ticks there and back.)
        on_the_way.push_back(lead.packets(9).remove(0));
        let _ = f;
        if on_the_way.len() > 10 {
            for f in follow.hear(&on_the_way.pop_front().unwrap()).unwrap() {
                s.together.as_mut().unwrap().push(f);
            }
        }
        s.advance(&mut w, TICK_DT * 1.0001, Held::default());
        let seen = s.shots_seen(1);
        s.foresee(&w, 1.0);
        clicked.extend((s.shots_seen(1) > seen).then_some(tick));
        heard.extend(shots(&mut s).into_iter().map(|at| (tick, at)));
    }
    let own: Vec<u64> = heard
        .iter()
        .filter(|h| h.1.is_none())
        .map(|h| h.0)
        .collect();
    let others: Vec<_> = heard.iter().filter(|h| h.1.is_some()).collect();
    assert_eq!(own, clicked, "each when it was clicked, and not again");
    assert_eq!(own.len() as u64, s.players[1].arms.shots, "{own:?}");
    assert!(own.iter().all(|t| t % 20 == 0) && own.len() >= 3, "{own:?}");
    assert_eq!(others.len(), 1, "{others:?}");
    let e = s.foreseen();
    assert_eq!((e.shots, e.blanks), (own.len() as u64, 0));
}
