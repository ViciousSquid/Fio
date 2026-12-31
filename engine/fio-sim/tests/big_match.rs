//! A match on several machines in a Big World (`fio_sim::streaming`): host,
//! guest and bots far from each other, each with what is round them live, are
//! one world at every tick, whichever of the machines has the far cells on
//! its disk.
//!
//! `FIO_ROUNDS`: how many matches (2). `FIO_SAYS=1` with `--nocapture`: what
//! was live, and what a tick took.

use std::collections::VecDeque;
use std::time::Instant;

use fio_format::savegame as doc;
use fio_game::{Event, Game, Hit, Host};
use fio_json::Value;
use fio_sim::input::{Action, PlayerInput};
use fio_sim::session::{Held, PlaySession, TICK_DT};
use fio_sim::streaming::page_store::StoreOptions;
use fio_sim::streaming::paging::PagingOptions;
use fio_sim::together::{differs, digest, Digest, SeatInput};
use fio_sim::together_link::{Follow, Lead};
use fio_world::World;

/// Half of the map's side, and how far apart the things that fill it are.
const HALF: i32 = 12_000;
const APART: i32 = 600;
/// Ticks out, back, and out another way.
const LEG: u64 = 1500;
/// Back is a longer way: what lies about is in it by then.
const BACK: u64 = 2200;
const ALL: u64 = 2 * LEG + BACK;

/// A floor full of pillars, loose props, lamps, pickups, lifts and sleepers,
/// with free lanes along both axes; six bots of two teams, in pairs: by the
/// start, and far out on either side of it, where nobody is for long.
fn level(big: bool) -> Value {
    let side = 2 * HALF + 4000;
    let mut brushes = vec![format!(
        r#"{{"id":"floor","name":"floor","pos":[0,-8,0],"size":[{side},16,{side}]}}"#
    )];
    let mut things = vec![
        r#"{"type":"playerstart","pos":[0,48,0],"properties":{"name":"Start","id":"start","primary":true,"angle":0,"starting_weapon":"gun5","friendly_fire":true}}"#.to_string(),
    ];
    if big {
        things.push(
            r#"{"type":"bigworldsettings","pos":[0,32,0],"properties":{"id":"bw","name":"bw","enabled":true,"disk_streaming":true,"activation_radius":2048.0,"deactivation_radius":2304.0}}"#.into(),
        );
    }
    let mut n = 0;
    for x in (-HALF..=HALF).step_by(APART as usize) {
        for z in (-HALF..=HALF).step_by(APART as usize) {
            if x.abs() < 2 * APART / 3 || z.abs() < 2 * APART / 3 {
                continue;
            }
            n += 1;
            let high = 64 + n % 5 * 64;
            brushes.push(format!(
                r#"{{"id":"b{n}","name":"b{n}","pos":[{x},{},{z}],"size":[96,{high},96]}}"#,
                high / 2
            ));
            let (tx, tz) = (x + 150, z + 150);
            // (Some fall as soon as anybody is near.)
            let up = if n % 3 == 0 { 700 } else { 20 };
            things.push(format!(
                r#"{{"type":"prop_physics","pos":[{tx},{up},{tz}],"properties":{{"id":"p{n}","name":"p{n}","model_path":"m.obj","no_collision":false,"physics_enabled":true,"gravity":true,"collision_size":[32,32,32],"mass":8{}}}}}"#,
                if n % 7 == 0 { r#","explosive":true,"explosive_health":10,"explosion_damage":10,"explosion_radius":160.0,"debris":3"# } else { "" }
            ));
            let (tx, tz) = (x - 150, z + 150);
            things.push(match n % 4 {
                0 => format!(r#"{{"type":"light","pos":[{tx},200,{tz}],"properties":{{"id":"l{n}","name":"l{n}","radius":400}}}}"#),
                1 => format!(r#"{{"type":"pickup","pos":[{tx},24,{tz}],"properties":{{"id":"h{n}","name":"h{n}","item_type":"health","respawns":true}}}}"#),
                2 => format!(r#"{{"type":"monster","pos":[{tx},64,{tz}],"properties":{{"id":"m{n}","name":"m{n}","monster_type":"human","triggered":true,"health":60}}}}"#),
                _ => format!(r#"{{"type":"monster","pos":[{tx},64,{tz}],"properties":{{"id":"m{n}","name":"m{n}","monster_type":"human","health":60}}}}"#),
            });
            if n % 9 == 0 {
                let x = x - 200;
                brushes.push(format!(
                    r#"{{"id":"v{n}","name":"v{n}","pos":[{x},8,{z}],"size":[96,16,96],"is_mover":true,"speed":60,"distance":160,"start_on":true,"loop":true}}"#
                ));
            }
        }
    }
    // Two that fight by the start; two on either side far out, who walk up
    // and down a lane with nobody to fight.
    for (n, x) in [200, -200, 9000, 10200, -9000, -10200]
        .into_iter()
        .enumerate()
    {
        let team = [["orange", "green"][n % 2], "orange", "green"][n / 2];
        let walks = match n {
            0 | 1 => r#","awake":true"#.to_string(),
            _ => format!(
                r#","wake_on_sight":false,"patrol":true,"patrol_target":"way{n}","patrol_mode":"loop""#
            ),
        };
        things.push(format!(
            r#"{{"type":"monster","pos":[{x},64,0],"properties":{{"id":"bot{n}","name":"bot{n}","monster_type":"human","team":"{team}","health":100000,"speed":4{walks}}}}}"#
        ));
        if n > 1 {
            for (name, next, at) in [("way", "back", x + 1000), ("back", "way", x - 1000)] {
                things.push(format!(
                    r#"{{"type":"pathnode","pos":[{at},40,0],"properties":{{"id":"{name}{n}","name":"{name}{n}","next_node":"{next}{n}"}}}}"#
                ));
            }
        }
    }
    let doc = format!(
        r#"{{"version":5,"brushes":[{}],"things":[{}]}}"#,
        brushes.join(","),
        things.join(",")
    );
    fio_json::parse(&doc).unwrap()
}

/// What a machine's world is, tick by tick: the digest, and what is parked.
type Mark = (Digest, u64);

struct Machine {
    w: World,
    s: PlaySession,
    /// By tick, since the last beginning.
    marks: Vec<Mark>,
    /// Seconds in ticks, and the most things and brushes live.
    took: f64,
    live: (usize, usize),
}

impl Machine {
    fn begins(
        level: &Value,
        players: usize,
        mine: usize,
        key: [u8; 16],
        save: Option<fio_json::Map>,
    ) -> Machine {
        let mut w = World::from_level(level).unwrap();
        let mut s = PlaySession::start(&mut w).unwrap();
        let had = save.as_ref().map_or(1, |s| {
            s.get(doc::PLAYERS)
                .and_then(Value::as_array)
                .map_or(1, |p| p.len())
        });
        let mut other = key;
        other[0] ^= 0x80;
        s.share(0, other);
        while s.players.len() < had {
            s.add_player(&w).unwrap();
        }
        if let Some(save) = save {
            let plan = doc::plan(save, Some(level), "map", false).ok().unwrap();
            s.restore_save(&mut w, plan);
        }
        while s.players.len() < players {
            s.add_player(&w).unwrap();
        }
        // (They are shot at all the way, and are to come where they go.)
        for p in 0..s.players.len() {
            s.players[p].vitals.god_mode = true;
        }
        s.share(mine, key);
        Machine {
            w,
            s,
            marks: Vec::new(),
            took: 0.0,
            live: (0, 0),
        }
    }

    fn from_disk(mut self, name: &str) -> Machine {
        let options = PagingOptions {
            store: StoreOptions {
                dir: std::env::temp_dir().join("fio-big-match").join(name),
                ..Default::default()
            },
            map: None,
        };
        assert!(self.s.stream_from_disk(&self.w, &options));
        self
    }

    /// Every frame there is is run, one at a time: one that is behind goes
    /// up to four times as fast, so no more than a fifth of a tick at once.
    fn runs(&mut self) {
        while self.s.together.as_ref().unwrap().waiting() > 0 {
            let at = Instant::now();
            let ran = self.s.advance(&mut self.w, TICK_DT / 5.0, Held::default());
            self.took += at.elapsed().as_secs_f64();
            if ran == 0 {
                continue;
            }
            assert_eq!(ran, 1);
            let parked = |flags: &[u16]| {
                flags.iter().fold(1u64, |a, f| {
                    (a.rotate_left(23) ^ u64::from(*f)).wrapping_mul(0x9E37_79B9_7F4A_7C15)
                })
            };
            let (b, t) = (&self.w.brushes, &self.w.things);
            self.marks.push((
                digest(&self.s, &self.w),
                parked(&b.flags) ^ parked(&t.flags).rotate_left(1),
            ));
            let live = (
                (0..t.len()).filter(|&r| !t.is_parked(r)).count(),
                (0..b.len()).filter(|&r| !b.is_parked(r)).count(),
            );
            self.live = (self.live.0.max(live.0), self.live.1.max(live.1));
        }
    }

    fn at(&self, place: usize) -> [f64; 3] {
        self.s.players[place].body.pos.to_array().map(f64::from)
    }

    fn bot(&self, n: usize) -> usize {
        let id = format!("bot{n}");
        let row = |t: &fio_world::store::ThingStore| t.ids.iter().position(|i| **i == *id);
        row(&self.w.things).unwrap()
    }
}

fn number(n: &mut u64) -> u64 {
    *n ^= *n << 13;
    *n ^= *n >> 7;
    *n ^= *n << 17;
    *n
}

/// What the player at `place` does in `tick`: out, back, out another way,
/// the other the other way.
fn does(place: usize, tick: u64, luck: &mut u64) -> SeatInput {
    let mut input = PlayerInput::default();
    let way = [1.0, -1.0][place % 2];
    match tick {
        0..LEG => input.move_z = way,
        _ if tick < LEG + BACK => input.move_z = -way,
        _ => input.move_x = way,
    }
    let n = number(luck);
    input.actions.set(Action::Jump, n.is_multiple_of(60));
    if n.is_multiple_of(311) {
        input.slots.push((n % 5) as u8 + 1);
    }
    SeatInput {
        input,
        click: n.is_multiple_of(9),
        ..SeatInput::default()
    }
}

fn apart(a: [f64; 3], b: [f64; 3]) -> f64 {
    (a[0] - b[0]).hypot(a[2] - b[2])
}

/// One match: two machines, the guest's from the disk; a third comes when the
/// two are far apart, and all begin again from the host's world, as the app
/// does it.
fn a_match(round: u64) {
    let map = level(true);
    let mut key = [round as u8 + 1; 16];
    let mut all = vec![
        Machine::begins(&map, 2, 0, key, None),
        Machine::begins(&map, 2, 1, key, None).from_disk("guest"),
    ];
    let mut luck = [
        0x1234_5678_9abc + round,
        0xfeed_beef_0042 + round,
        77 + round,
    ];
    let mut late = 5 + round;
    let (mut lead, mut follow) = (Lead::new(1, &[None, Some(9)]), vec![Follow::new(1)]);
    // Frames under way to each guest: they run some ticks behind, now more
    // and now less.
    let mut on_the_way: Vec<VecDeque<Vec<Vec<u8>>>> = vec![VecDeque::new()];
    let (mut farthest, mut nearest) = (0.0f64, f64::MAX);
    let mut alone = 0;
    let (mut waits, mut told) = (0, 0);
    let mut went = [0.0f64; 4];
    let from: Vec<_> = (0..6).map(|n| all[0].w.things.pos[all[0].bot(n)]).collect();
    for tick in 0..ALL {
        if tick == LEG - 100 {
            // Somebody comes: everybody has run what there was, and begins
            // from the host's save.
            for (g, m) in all.iter_mut().skip(1).enumerate() {
                for packets in on_the_way[g].drain(..) {
                    for f in packets.iter().flat_map(|p| follow[g].hear(p).unwrap()) {
                        m.s.together.as_mut().unwrap().push(f);
                    }
                }
                m.runs();
            }
            one_world(&mut all, tick);
            waits += all[1].s.paging(&all[1].w).unwrap().waits;
            let host = &mut all[0];
            host.s.whole_world(&mut host.w);
            host.s.players.act_as(0);
            let save = host.s.capture_save(&host.w, "map", "now");
            key[1] ^= 0x55;
            let took: Vec<f64> = all.iter().map(|m| m.took).collect();
            all = vec![
                Machine::begins(&map, 3, 0, key, Some(save.clone())).from_disk("host"),
                Machine::begins(&map, 3, 1, key, Some(save.clone())),
                Machine::begins(&map, 3, 2, key, Some(save)).from_disk("third"),
            ];
            for (m, t) in all.iter_mut().zip(took) {
                m.took = t;
            }
            lead = Lead::new(2, &[None, Some(9), Some(8)]);
            follow = vec![Follow::new(2), Follow::new(2)];
            on_the_way = vec![VecDeque::new(); 2];
        }
        // What the guests do, the frame, and the host's tick.
        for g in 0..follow.len() {
            follow[g].does(&does(g + 1, tick, &mut luck[g + 1]).as_sent());
            let packet = follow[g].packet(all[g + 1].s.together.as_ref().unwrap().ran);
            if let Some(p) = packet {
                assert_eq!(lead.hear([9, 8][g], &p), Some(None));
            }
        }
        let host = &mut all[0];
        let bodies = match lead.roomy() {
            true => host.s.bodies_to_tell(&host.w),
            false => Vec::new(),
        };
        told += bodies.len();
        let frame = lead.make_with(&does(0, tick, &mut luck[0]), bodies);
        all[0].s.together.as_mut().unwrap().push(frame);
        all[0].runs();
        for g in 0..follow.len() {
            on_the_way[g].push_back(lead.packets([9, 8][g]));
            let behind = number(&mut late) as usize % 12;
            while on_the_way[g].len() > behind {
                for p in on_the_way[g].pop_front().unwrap() {
                    for f in follow[g].hear(&p).unwrap() {
                        all[g + 1].s.together.as_mut().unwrap().push(f);
                    }
                }
            }
            all[g + 1].runs();
        }
        one_world(&mut all, tick);
        let d = apart(all[0].at(0), all[0].at(1));
        if tick % 100 == 0 && std::env::var_os("FIO_WAY").is_some() {
            println!("{tick}: {:.0?} {:.0?}", all[0].at(0), all[0].at(1));
        }
        farthest = farthest.max(d);
        if tick > LEG {
            nearest = nearest.min(d);
        }
        // A bot nobody is near is live, and so is the floor under it.
        let m = &all[0];
        for (n, went) in went.iter_mut().enumerate() {
            let at = m.w.things.pos[m.bot(n + 2)];
            *went = went.max((at - from[n + 2]).length());
        }
        let bot = m.bot(2);
        let at = m.w.things.pos[bot].to_array();
        assert!(!m.w.things.is_parked(bot), "tick {tick}");
        let near = (0..m.s.players.len()).any(|p| apart(m.at(p), at) < 3000.0);
        alone += u64::from(!near);
    }
    assert!(
        farthest > 6000.0 && nearest < 1500.0,
        "{farthest} {nearest}"
    );
    assert!(alone > LEG, "{alone}");
    assert!(told > 100, "{told} loose things that move were told of");
    let m = &all[0];
    assert!(
        went.iter().all(|d| *d > 300.0),
        "the bots alone walked {went:?}"
    );
    let (t, b) = (m.w.things.len(), m.w.brushes.len());
    assert!(m.live.0 < t && m.live.1 < b, "{:?}", m.live);
    let away: Vec<_> = all
        .iter()
        .map(|m| m.s.paging(&m.w).map(|c| (c.away, c.waits, c.lost)))
        .collect();
    assert!(
        away[0].unwrap().0 > 0 && away[1].is_none() && away[2].unwrap().0 > 0,
        "{away:?}"
    );
    if std::env::var_os("FIO_SAYS").is_some() {
        println!(
            "round {round}: {farthest:.0} apart, then {nearest:.0}; of {t} things and {b} brushes at most {:?} live; away, waited for, lost: {away:?} ({waits} before); ms a tick {:?}",
            m.live,
            all.iter().map(|m| (m.took * 1000.0 / ALL as f64 * 100.0).round() / 100.0).collect::<Vec<_>>(),
        );
    }
}

/// Every tick that two machines have both run, alike in both.
fn one_world(all: &mut [Machine], tick: u64) {
    let have = all.iter().map(|m| m.marks.len()).min().unwrap();
    for n in 0..have {
        for m in 1..all.len() {
            let (a, b) = (all[0].marks[n], all[m].marks[n]);
            assert!(
                a == b,
                "apart by tick {tick}: machine {m}: {:?}, parked alike: {}",
                differs(&a.0, &b.0),
                a.1 == b.1
            );
        }
    }
    all.iter_mut().for_each(|m| drop(m.marks.drain(..have)));
}

#[test]
fn far_apart_with_bots_they_are_one_world() {
    let rounds = std::env::var("FIO_ROUNDS").map_or(2, |v| v.parse().unwrap());
    (0..rounds).for_each(a_match);
}

/// A match's code, as far as the streaming is concerned: it makes the bots
/// `0..n` its own, as Multiplayer does (`make_ready`).
struct Match(usize);

impl Game for Match {
    fn start(&mut self, host: &mut dyn Host) {
        for n in 0..self.0 {
            assert!(host.set_property(&format!("bot{n}"), "careful_fire", "true"));
        }
    }
    fn tick(&mut self, _: &mut dyn Host, _: f64) {}
    fn event(&mut self, _: &mut dyn Host, _: &Event) {}
    fn before_hit(&mut self, hit: &Hit) -> f64 {
        hit.damage
    }
    fn minds_hits(&self) -> bool {
        false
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

/// Which of the four bots far from the one player are live to the end of ten
/// seconds, and how far each has walked.
fn alone(code: Option<Match>, disk: Option<&str>) -> [(bool, f64); 4] {
    let mut w = World::from_level(&level(true)).unwrap();
    let mut s = PlaySession::start(&mut w).unwrap();
    s.players[0].vitals.god_mode = true;
    if let Some(name) = disk {
        let options = PagingOptions {
            store: StoreOptions {
                dir: std::env::temp_dir().join("fio-big-match").join(name),
                ..Default::default()
            },
            map: None,
        };
        assert!(s.stream_from_disk(&w, &options));
    }
    s.game = code.map(|c| Box::new(c) as Box<dyn Game>);
    let bots: [usize; 4] = std::array::from_fn(|n| {
        let id = format!("bot{}", n + 2);
        w.things.ids.iter().position(|i| **i == *id).unwrap()
    });
    let from = bots.map(|r| w.things.pos[r]);
    let mut live = [true; 4];
    for tick in 0..600 {
        s.advance(&mut w, TICK_DT, Held::default());
        // (The code has had its first turn, and the cells theirs.)
        if tick > 5 {
            for (live, &r) in live.iter_mut().zip(&bots) {
                *live &= !w.things.is_parked(r);
            }
        }
    }
    assert!(s.together.is_none());
    std::array::from_fn(|n| (live[n], (w.things.pos[bots[n]] - from[n]).length()))
}

/// Of a match played alone too the bots play on with nobody near. What has a
/// team on a map played by itself is parked as ever, and so is what the
/// match has not made its own.
#[test]
fn the_bots_of_one_player_alone_play_on() {
    for disk in [None, Some("alone")] {
        let far = alone(Some(Match(6)), disk);
        assert!(far.iter().all(|b| b.0 && b.1 > 300.0), "{disk:?}: {far:?}");
        let far = alone(Some(Match(4)), disk);
        assert!(far[..2].iter().all(|b| b.0 && b.1 > 300.0), "{far:?}");
        assert!(far[2..].iter().all(|b| *b == (false, 0.0)), "{far:?}");
        let far = alone(None, disk);
        assert!(far.iter().all(|b| *b == (false, 0.0)), "{disk:?}: {far:?}");
    }
}
