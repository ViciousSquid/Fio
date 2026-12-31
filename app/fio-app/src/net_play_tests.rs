//! Matches on several machines, each a whole Fio without a window, with
//! nothing between them but UDP on this computer.

use super::*;
use crate::net_same::tests::{host, join, until, Desk};
use fio_sim::together::Digest;
use std::collections::BTreeMap;
use std::net::UdpSocket;
use std::sync::atomic::{AtomicU64, Ordering};
use winit::keyboard::KeyCode;

/// A hall with monsters who chase, things to pick up, a portal pair and
/// props that lie about.
fn hall() -> String {
    let id = |n: u32| format!("7d444840-9dc0-41d1-b245-5ffdce74{n:04x}");
    let mut things = vec![format!(
        r#"{{"type":"playerstart","pos":[0,48,0],"properties":{{"id":"{}","name":"start","primary":true,"angle":90,"starting_weapon":"gun2","friendly_fire":true,"game_keys":"R"}}}}"#,
        id(1)
    )];
    for n in 0..5 {
        let (x, z) = (n as i32 * 150 - 300, -500 - n as i32 * 40);
        things.push(format!(
            r#"{{"type":"monster","pos":[{x},64,{z}],"properties":{{"id":"{}","name":"M{n}","monster_type":"human","health":60,"awake":true}}}}"#,
            id(16 + n)
        ));
    }
    for n in 0..5 {
        things.push(format!(
            r#"{{"type":"pickup","pos":[{},24,-200],"properties":{{"id":"{}","name":"H{n}","item_type":"health","respawns":true}}}}"#,
            n as i32 * 80 - 160,
            id(32 + n)
        ));
    }
    for (n, x, to) in [(48, 600, "PB"), (49, -600, "PA")] {
        let name = if to == "PB" { "PA" } else { "PB" };
        things.push(format!(
            r#"{{"type":"portal","pos":[{x},64,-600],"properties":{{"id":"{}","name":"{name}","angle":0,"target":"{to}","width":128,"height":128}}}}"#,
            id(n)
        ));
    }
    format!(
        r#"{{"version":5,"brushes":[{{"pos":[0,-8,0],"size":[4096,16,4096],"name":"floor","id":"{}"}}],"things":[{}]}}"#,
        id(2),
        things.join(",")
    )
}

/// Somebody at a keyboard who presses this and that.
pub(super) struct Hand(pub u64);

impl Hand {
    pub fn number(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    pub fn plays(&mut self, app: &mut App) {
        let n = self.number();
        for (i, key) in [
            KeyCode::KeyW,
            KeyCode::KeyA,
            KeyCode::KeyS,
            KeyCode::KeyD,
            KeyCode::Space,
            KeyCode::ShiftLeft,
        ]
        .into_iter()
        .enumerate()
        {
            if (n >> (8 * i)) & 0xff < 6 {
                match app.keys.contains(&key) {
                    true => app.keys.remove(&key),
                    false => app.keys.insert(key),
                };
            }
        }
        let n = self.number();
        app.mouse.0 += (n % 41) as f64 - 20.0;
        app.mouse.1 += (n / 41 % 9) as f64 - 4.0;
        app.shot |= n.is_multiple_of(7);
        if n.is_multiple_of(97) {
            app.gui_play.use_button();
        }
        if n.is_multiple_of(211) {
            app.slot = Some((n % 5) as u8 + 1);
        }
    }
}

/// One frame of each, and what the network brings meanwhile.
pub(super) fn frame(all: &mut [&mut Desk]) {
    for d in all.iter_mut() {
        d.app.net_frame();
        let dt = d.real.replace(Instant::now()).map(|t| t.elapsed());
        if dt.is_none() {
            d.real = None;
        }
        if d.app.playing() {
            d.app
                .play_frame(dt.map_or(TICK_DT, |t| t.as_secs_f64().min(0.1)));
            d.app.sim_home();
        }
    }
    let real = all.iter().any(|d| d.real.is_some());
    std::thread::sleep(Duration::from_millis(if real { 7 } else { 1 }));
}

pub(super) fn frames_until(what: &str, all: &mut [&mut Desk], done: impl Fn(&[&mut Desk]) -> bool) {
    let end = Instant::now() + Duration::from_secs(40);
    while !done(all) {
        let said = |d: &&mut Desk| d.app.ui.status.clone();
        let more = |d: &&mut Desk| {
            (
                ran(d),
                d.app.net.play.epoch,
                d.app.playing(),
                d.app.net_stage(),
                d.app.net.play.waiting.clone(),
            )
        };
        assert!(
            Instant::now() < end,
            "{what}: {:?} {:?}",
            all.iter().map(said).collect::<Vec<_>>(),
            all.iter().map(more).collect::<Vec<_>>()
        );
        frame(all);
    }
}

pub(super) fn ran(d: &Desk) -> u64 {
    let play = d.app.session.as_ref();
    play.and_then(|s| s.together.as_ref()).map_or(0, |t| t.ran)
}

/// All that two machines both noted is the same; how much that was.
pub(super) fn agree(a: &Desk, b: &Desk) -> usize {
    let of = |d: &Desk| -> BTreeMap<(u32, u64), Digest> {
        d.app
            .net
            .play
            .digests
            .iter()
            .map(|(e, n, d)| ((*e, *n), *d))
            .collect()
    };
    let (a, b) = (of(a), of(b));
    let mut both = 0;
    for (at, d) in &a {
        if let Some(theirs) = b.get(at) {
            assert_eq!(
                fio_sim::together::differs(d, theirs),
                Vec::<&str>::new(),
                "at {at:?}"
            );
            both += 1;
        }
    }
    both
}

/// Two machines connected, each with `maps` and the first of them open; the
/// second goes `through` a port to the first.
pub(super) fn two(tag: &str, maps: &[(&str, &str)], through: impl Fn(u16) -> u16) -> (Desk, Desk) {
    let mut a = Desk::new(tag, "Ada", maps);
    let mut b = Desk::new(tag, "Bob", maps);
    let port = host(&mut a);
    join(&mut b, through(port));
    until("they are together", &mut [&mut a, &mut b], |d| {
        d[1].app.net_stage() == Stage::Joined && !d[0].app.net.play.friends.is_empty()
    });
    (a, b)
}

/// A way between two that loses packets and takes its time.
pub(super) fn bad_way(host: u16, lost: u64, slow: Duration, jitter: Duration) -> u16 {
    let front = UdpSocket::bind("127.0.0.1:0").unwrap();
    let back = UdpSocket::bind("127.0.0.1:0").unwrap();
    let port = front.local_addr().unwrap().port();
    for s in [&front, &back] {
        s.set_nonblocking(true).unwrap();
    }
    std::thread::spawn(move || {
        let mut hand = Hand(0x9E37_79B9_7F4A_7C15);
        let mut guest = None;
        let mut under_way: Vec<(Instant, bool, Vec<u8>)> = Vec::new();
        let mut buf = [0u8; 2048];
        let mut quiet = Instant::now();
        while quiet.elapsed() < Duration::from_secs(30) {
            for out in [true, false] {
                let from = if out { &front } else { &back };
                while let Ok((n, who)) = from.recv_from(&mut buf) {
                    quiet = Instant::now();
                    if out {
                        guest = Some(who);
                    }
                    if hand.number() % 100 >= lost {
                        let more = jitter.mul_f64((hand.number() % 1000) as f64 / 1000.0);
                        under_way.push((Instant::now() + slow + more, out, buf[..n].to_vec()));
                    }
                }
            }
            under_way.retain(|(when, out, packet)| {
                if *when > Instant::now() {
                    return true;
                }
                let _ = match (out, guest) {
                    (true, _) => back.send_to(packet, ("127.0.0.1", host)),
                    (false, Some(g)) => front.send_to(packet, g),
                    _ => Ok(0),
                };
                false
            });
            std::thread::sleep(Duration::from_micros(500));
        }
    });
    port
}

#[test]
fn what_a_match_begins_from_is_read_as_it_was_written() {
    let look = ["hazmat", "", "", "", ""].map(String::from);
    let begin = || Begin {
        epoch: 7,
        package: Some(("Game".into(), "ab12".into())),
        member: Some("maps/a.json".into()),
        kit: None,
        map: "a.json".into(),
        level: Some(fio_json::parse(r#"{"things":[]}"#).unwrap()),
        save: object([("version", Value::Float(0.1))]),
        navigation: None,
        key: [9; 16],
        seats: vec![
            Seat {
                machine: None,
                name: "Ada".into(),
                look: look.clone(),
                id: 0,
            },
            Seat {
                machine: Some(3),
                name: "Bob".into(),
                look: look.clone(),
                id: 0,
            },
        ],
        physics: true,
        roll: Some(u64::MAX),
        gore: 2,
        memory: "m\n".into(),
        see_through: vec!["glass".into()],
        data: vec![("maps.txt".into(), "a\nb\n".into())],
        code: None,
        commands: vec!["note a; b".into()],
        whole: true,
    };
    let bytes = packed(begin().said());
    let b = Begin::heard(unpacked(&bytes, MOST).unwrap()).unwrap();
    assert_eq!(b.seats, begin().seats);
    assert_eq!(Value::Object(b.said()), Value::Object(begin().said()));
    // Cut short or changed it is none, or one that can be read.
    for n in 0..bytes.len() {
        assert!(unpacked(&bytes[..n], MOST).is_none(), "{n}");
        let mut bad = bytes.clone();
        bad[n] ^= 0x55;
        let _ = unpacked(&bad, MOST).and_then(Begin::heard);
    }
    assert!(
        unpacked(&bytes, 100).is_none(),
        "no more than was asked for"
    );
    let mut many = begin();
    many.seats = vec![many.seats[1].clone(); 9];
    assert!(Begin::heard(many.said()).is_none());
}

/// Play on the host's machine is Play on both, on the same world, and what
/// each does is done in both.
#[test]
fn two_play_in_one_world() {
    let hall = hall();
    let (mut a, mut b) = two("play-two", &[("Hall", &hall)], |p| p);
    a.app.play_or_open();
    frames_until("both play", &mut [&mut a, &mut b], |d| {
        ran(d[0]) > 1 && ran(d[1]) > 1
    });
    let (mut left, mut right) = (Hand(77), Hand(1234));
    let began = Instant::now();
    while ran(&a) < 3000 {
        left.plays(&mut a.app);
        right.plays(&mut b.app);
        frame(&mut [&mut a, &mut b]);
        assert!(began.elapsed() < Duration::from_secs(120));
        assert!(b.app.playing(), "{}", b.app.ui.status);
    }
    println!("3000 ticks in {:?}", began.elapsed());
    let both = agree(&a, &b);
    assert!(both >= 45, "{both}");
    assert_eq!(a.app.net.play.epoch, 1, "it was not begun again");
    let s = b.app.session.as_ref().unwrap();
    assert_eq!((s.seat(), s.players.len()), (1, 2));
}

fn plays_until(tick: u64, a: &mut Desk, b: &mut Desk, hands: &mut [Hand; 2]) {
    let end = Instant::now() + Duration::from_secs(150);
    while ran(a) < tick {
        hands[0].plays(&mut a.app);
        hands[1].plays(&mut b.app);
        frame(&mut [a, b]);
        assert!(
            Instant::now() < end,
            "{} {} {:?}",
            ran(a),
            ran(b),
            b.app.ui.status
        );
        assert!(b.app.playing(), "{}", b.app.ui.status);
    }
}

/// A way that loses the first copy of every piece of a message the host sends
/// (`fio_net::udp`: kind 3), and nothing else; and how many it lost.
fn way_that_loses_each_message_once(host: u16) -> (u16, Arc<AtomicU64>) {
    let front = UdpSocket::bind("127.0.0.1:0").unwrap();
    let back = UdpSocket::bind("127.0.0.1:0").unwrap();
    let port = front.local_addr().unwrap().port();
    let lost = Arc::new(AtomicU64::new(0));
    let count = lost.clone();
    for s in [&front, &back] {
        s.set_nonblocking(true).unwrap();
    }
    std::thread::spawn(move || {
        let (mut guest, mut seen) = (None, std::collections::HashSet::new());
        let (mut buf, mut quiet) = ([0u8; 2048], Instant::now());
        while quiet.elapsed() < Duration::from_secs(30) {
            while let Ok((n, who)) = front.recv_from(&mut buf) {
                (guest, quiet) = (Some(who), Instant::now());
                let _ = back.send_to(&buf[..n], ("127.0.0.1", host));
            }
            while let Ok((n, _)) = back.recv_from(&mut buf) {
                quiet = Instant::now();
                if n > 3 && buf[3] == 3 && seen.insert(buf[..n].to_vec()) {
                    count.fetch_add(1, Ordering::Relaxed);
                } else if let Some(g) = guest {
                    let _ = front.send_to(&buf[..n], g);
                }
            }
            std::thread::sleep(Duration::from_micros(500));
        }
    });
    (port, lost)
}

/// What a match begins from is sent until it has come: neither waits for the
/// other for ever, at the first beginning or at the next.
#[test]
fn a_beginning_that_is_lost_comes_again() {
    let hall = hall();
    let lost = std::cell::OnceCell::new();
    let way = |host| {
        let (port, count) = way_that_loses_each_message_once(host);
        lost.set(count).unwrap();
        port
    };
    let (mut a, mut b) = two("play-lost", &[("Hall", &hall)], way);
    let lost = || lost.get().unwrap().load(Ordering::Relaxed);
    let mut before = lost();
    a.app.play_or_open();
    for epoch in 1..=2 {
        frames_until("both play", &mut [&mut a, &mut b], |d| {
            d.iter()
                .all(|d| ran(d) > 60 && d.app.net.play.epoch == epoch)
        });
        assert!(lost() > before, "it was lost at first");
        before = lost();
        a.app.share_anew();
    }
    assert!(agree(&a, &b) > 0);
}

/// 15 % of all packets lost, 25 to 35 ms on the way each way: still one
/// world, and nobody stands still for it for long.
#[test]
fn a_bad_connection_keeps_them_in_one_world() {
    let hall = hall();
    let way = |port| {
        bad_way(
            port,
            15,
            Duration::from_millis(25),
            Duration::from_millis(10),
        )
    };
    let (mut a, mut b) = two("play-bad", &[("Hall", &hall)], way);
    a.app.play_or_open();
    frames_until("both play", &mut [&mut a, &mut b], |d| {
        ran(d[0]) > 1 && ran(d[1]) > 1
    });
    let mut hands = [Hand(77), Hand(1234)];
    // (As fast as the clock goes, for the way to be as long as it would be.)
    let (began, mut still, mut frames) = (Instant::now(), 0, 0);
    let mut was = 0;
    while ran(&a) < 900 {
        let next = Instant::now() + Duration::from_micros(16_600);
        hands[0].plays(&mut a.app);
        hands[1].plays(&mut b.app);
        frame(&mut [&mut a, &mut b]);
        frames += 1;
        still += u32::from(ran(&b) == was);
        was = ran(&b);
        assert!(began.elapsed() < Duration::from_secs(90) && b.app.playing());
        std::thread::sleep(next.saturating_duration_since(Instant::now()));
    }
    println!(
        "900 ticks in {:?}, {frames} frames, the guest stood still in {still}, is {} behind",
        began.elapsed(),
        ran(&a) - ran(&b)
    );
    assert!(agree(&a, &b) >= 13);
    assert_eq!(a.app.net.play.epoch, 1);
    assert!(still * 8 < frames, "{still} of {frames}");
    // Both know how bad the way is.
    let guest = a.app.net.play.seats[1].machine.unwrap();
    let lost = [
        a.app.net.play.lost(guest, false),
        b.app.net.play.lost(0, true),
    ];
    assert!(
        lost.iter()
            .flatten()
            .filter(|n| (5..=30).contains(*n))
            .count()
            == 2,
        "{lost:?}"
    );
    // The host's game says nothing for a while: that is shown, and is over
    // with the first word.
    assert!(!b.app.net.play.stuck());
    let from = Instant::now();
    while !b.app.net.play.stuck() {
        frame(&mut [&mut b]);
        std::thread::sleep(Duration::from_millis(16));
        assert!(from.elapsed() < Duration::from_secs(5));
    }
    frame(&mut [&mut b]);
    assert!(b.app.play_hud.stuck);
    frames_until("it goes on", &mut [&mut a, &mut b], |d| {
        !d[1].app.net.play.stuck()
    });
}

/// Somebody comes while it is played, leaves, and the match goes on; then
/// the host stops, and the guest has their own map back as it was, with what
/// they had not saved.
#[test]
fn who_comes_late_is_in_and_who_leaves_ends_nothing() {
    let hall = hall();
    let maps: &[(&str, &str)] = &[("Hall", &hall)];
    let mut a = Desk::new("play-late", "Ada", maps);
    let mut b = Desk::new("play-late", "Bob", maps);
    let port = host(&mut a);
    a.app.play_or_open();
    let mut hand = Hand(5);
    for _ in 0..300 {
        hand.plays(&mut a.app);
        frame(&mut [&mut a]);
    }
    assert!(!a.app.shares_play() && a.app.session.as_ref().unwrap().players.len() == 1);
    let health = |d: &Desk| d.app.session.as_ref().unwrap().players[0].vitals.health;
    let (at, had) = (
        a.app.session.as_ref().unwrap().players[0].body.pos,
        health(&a),
    );

    b.change();
    let own = b.app.ed.level_data();
    join(&mut b, port);
    let two_in = |d: &[&mut Desk]| ran(d[0]) > 0 && ran(d[1]) > 0;
    // (The host stands where they stood.)
    a.app.keys.clear();
    frames_until("Bob is in", &mut [&mut a, &mut b], two_in);
    let now = a.app.session.as_ref().unwrap().players[0].body.pos;
    assert!(
        (now - at).length() < 200.0 && (health(&a) - had).abs() < 60.0,
        "{at:?} {now:?}"
    );
    let mut hands = [Hand(6), Hand(7)];
    plays_until(400, &mut a, &mut b, &mut hands);
    assert!(agree(&a, &b) >= 5);
    let names = |d: &Desk| -> Vec<String> {
        let players = d.app.session.as_ref().unwrap().players.iter();
        players.map(|p| p.name.clone()).collect()
    };
    assert_eq!([names(&a), names(&b)], [["Ada", "Bob"], ["Ada", "Bob"]]);

    // Bob stops: Ada plays on, alone.
    b.app.toggle_play();
    frames_until("Bob has left", &mut [&mut a, &mut b], |d| {
        d[1].app.net_stage() == Stage::Off && d[0].app.session.as_ref().unwrap().players.len() == 1
    });
    assert!(!b.app.playing() && a.app.playing());
    assert_eq!(b.app.ed.level_data(), own, "Bob's own map is as it was");
    assert!(b.app.ed.is_modified());
    let was = ran(&a);
    frames_until("Ada plays on", &mut [&mut a], |d| ran(d[0]) > was + 60);

    // Bob comes again, and Ada stops.
    join(&mut b, port);
    let epoch = a.app.net.play.epoch;
    frames_until("Bob is in again", &mut [&mut a, &mut b], |d| {
        d[0].app.net.play.epoch > epoch && ran(d[0]) > 0 && ran(d[1]) > 0
    });
    plays_until(200, &mut a, &mut b, &mut hands);
    a.app.toggle_play();
    frames_until("it is over", &mut [&mut a, &mut b], |d| !d[1].app.playing());
    assert!(b.said("Ada has ended the match"));
    assert_eq!(
        b.app.net_stage(),
        Stage::Joined,
        "and they are still together"
    );
    assert_eq!(b.app.ed.level_data(), own);
    // And another begins for both.
    a.app.play_or_open();
    frames_until("another", &mut [&mut a, &mut b], two_in);
    // The connection ends: so does the match, there.
    a.app.net_act(Do::Leave);
    frames_until("Ada is gone", &mut [&mut a, &mut b], |d| {
        !d[1].app.playing()
    });
    frames_until("she plays on alone", &mut [&mut a], |d| {
        d[0].app.playing() && !d[0].app.shares_play()
    });
    assert_eq!(
        names(&a),
        [""],
        "at one computer nobody is told apart by name"
    );
    assert_eq!(b.app.ed.level_data(), own);
}

/// A world that has become another is found out, and put right.
#[test]
fn a_world_that_differs_is_put_right() {
    let hall = hall();
    let (mut a, mut b) = two("play-apart", &[("Hall", &hall)], |p| p);
    a.app.play_or_open();
    frames_until("both play", &mut [&mut a, &mut b], |d| {
        ran(d[0]) > 1 && ran(d[1]) > 1
    });
    let mut hands = [Hand(77), Hand(1234)];
    plays_until(100, &mut a, &mut b, &mut hands);
    let s = b.app.session.as_mut().unwrap();
    s.players[0].vitals.health -= 1.0;
    b.app.net.play.digests.clear();
    frames_until("it is begun anew", &mut [&mut a, &mut b], |d| {
        d[0].app.net.play.epoch == 2 && ran(d[0]) > 0
    });
    assert!(a.said("was not the same as here"));
    [&mut a, &mut b]
        .into_iter()
        .for_each(|d| d.app.net.play.digests.clear());
    plays_until(400, &mut a, &mut b, &mut hands);
    assert!(agree(&a, &b) >= 5);
    assert_eq!(a.app.net.play.epoch, 2);
}

/// Loose things that lie elsewhere on the guest's machine are put right in the
/// same match: nothing is begun anew, and nobody is put out.
#[test]
fn loose_things_out_of_place_are_put_right_in_the_same_match() {
    let hall = hall();
    let prop = |n: u32| {
        format!(
            r#",{{"type":"prop_physics","pos":[{},20,900],"properties":{{"id":"7d444840-9dc0-41d1-b245-5ffdce75{n:04x}","name":"P{n}","model_path":"m.obj","physics_enabled":true,"collision_size":[32,32,32],"mass":8}}}}"#,
            n * 90
        )
    };
    let props: String = (0..12).map(prop).collect();
    let hall = format!("{}{props}]}}", hall.strip_suffix("]}").unwrap());
    let (mut a, mut b) = two("play-loose", &[("Hall", &hall)], |p| p);
    a.app.play_or_open();
    let mut most = 0;
    for round in 1..=5u64 {
        frames_until("they lie still", &mut [&mut a, &mut b], |d| {
            ran(d[0]) > round * 200 && ran(d[1]) > round * 200
        });
        let rows = &mut b.app.session.as_mut().unwrap().props.soma.rows;
        assert_eq!(rows.position.len(), 12);
        for r in round as usize..round as usize + 4 {
            rows.position[r][2] += 40.0;
            rows.velocity[r] = [50.0, 200.0, 0.0];
            (rows.awake[r], rows.still[r]) = (true, 0.0);
        }
        b.app.net.play.digests.clear();
        a.app.net.play.digests.clear();
        most = round * 200 + 400;
    }
    assert!(a.said("they are put right"), "{}", warnings(&a));
    frames_until("a while more", &mut [&mut a, &mut b], |d| ran(d[0]) > most);
    [&mut a, &mut b]
        .into_iter()
        .for_each(|d| d.app.net.play.digests.clear());
    frames_until("and more", &mut [&mut a, &mut b], |d| {
        ran(d[0]) > most + 400
    });
    assert!(agree(&a, &b) >= 5);
    assert_eq!(a.app.net.play.epoch, 1, "{}", warnings(&a));
    assert!(b.app.playing());
}

/// Another map on the host's machine is another map for both, with what they
/// carry; and what one of them alone would do to the world is not done.
#[test]
fn they_go_to_another_map_together() {
    let hall = hall();
    let yard = hall
        .replace("[4096,16,4096]", "[3000,16,3000]")
        .replace("7d444840", "7d444841");
    let (mut a, mut b) = two("play-next", &[("Hall", &hall), ("Yard", &yard)], |p| p);
    a.app.play_or_open();
    frames_until("both play", &mut [&mut a, &mut b], |d| {
        ran(d[0]) > 1 && ran(d[1]) > 1
    });
    let mut hands = [Hand(77), Hand(1234)];
    plays_until(200, &mut a, &mut b, &mut hands);

    // Bob's console and keys do nothing to it.
    for line in [
        "map Yard",
        "god",
        "spawn monster",
        "save x",
        "phys_gravity 10",
        "splitscreen",
    ] {
        b.app.console_command(line, false);
    }
    b.app.toggle_split_screen();
    b.app.open_pause();
    assert!(!b.app.world_paused());
    for _ in 0..80 {
        frame(&mut [&mut a, &mut b]);
    }
    b.app.close_pause();
    plays_until(400, &mut a, &mut b, &mut hands);
    assert_eq!(a.app.net.play.epoch, 1);

    let id = b.app.session.as_ref().unwrap().players[1].id;
    a.app.console_command("map Yard", false);
    frames_until("both are there", &mut [&mut a, &mut b], |d| {
        d.iter().all(|d| d.app.net.play.epoch == 2 && ran(d) > 0)
    });
    for d in [&a, &b] {
        let floor = d.app.ed.world.brushes.handle(0);
        let r = d.app.ed.world.brushes.row(floor).unwrap();
        assert_eq!(d.app.ed.world.brushes.size[r].to_array()[0], 3000.0);
        assert_eq!(d.app.session.as_ref().unwrap().players.len(), 2);
    }
    let _ = id;
    plays_until(300, &mut a, &mut b, &mut hands);
    assert!(agree(&a, &b) >= 10);
    assert_eq!(a.app.net.play.epoch, 2);
}

/// `frame`, a number of times.
fn frames(all: &mut [&mut Desk], n: usize) {
    (0..n).for_each(|_| frame(all));
}

/// It has the Multiplayer that comes with Fio.
fn has_the_game(d: &Desk) {
    let shipped = fio_sim::assets::default_project_root().join("packages/Multiplayer.fiopak");
    std::fs::create_dir_all(d.root.join("packages")).unwrap();
    std::fs::copy(&shipped, d.root.join("packages/Multiplayer.fiopak")).unwrap();
}

/// Two of them, the first with the Multiplayer that comes with Fio open.
fn two_with_the_game(tag: &str, through: impl Fn(u16) -> u16) -> (Desk, Desk) {
    two_with(tag, through, has_the_game)
}

fn two_with(tag: &str, through: impl Fn(u16) -> u16, has: impl Fn(&Desk)) -> (Desk, Desk) {
    let hall = hall();
    let (mut a, mut b) = two(tag, &[("Hall", &hall)], through);
    [&a, &b].into_iter().for_each(has);
    a.app
        .play_package(&a.root.join("packages/Multiplayer.fiopak"));
    until("the package is open", &mut [&mut a, &mut b], |d| {
        d[0].app.package.is_some()
    });
    (a, b)
}

/// Where the button of the menu is on the first machine's view.
fn button(d: &mut Desk, name: &str, along: f64) -> (f64, f64) {
    let App { ed, session, .. } = &mut *d.app;
    let s = session.as_mut().unwrap();
    let aspect = s.players[s.seat()].gui.view.aspect;
    let seat = s.seat();
    for gui in s.screen_guis(&ed.world, seat) {
        let elements = gui
            .layout
            .get("elements")
            .and_then(Value::as_array)
            .unwrap();
        let is = |e: &&Value| e.get("name").and_then(Value::as_str) == Some(name);
        let Some(rect) = elements
            .iter()
            .find(is)
            .and_then(|e| e.get("rect")?.as_array())
        else {
            continue;
        };
        let rect: Vec<f64> = rect.iter().filter_map(Value::as_f64).collect();
        let [x, y, wide, high] = fio_sim::gui_on_screen::place(&gui.layout, aspect);
        let (cw, ch) = fio_sim::gui::canvas_size(&gui.layout);
        let across = x + wide * (rect[0] + rect[2] * along) / cw as f64 - aspect / 2.0;
        return (across, y + high * (rect[1] + rect[3] / 2.0) / ch as f64);
    }
    panic!("no {name} in {}: {}", d.app.world_name(), d.app.ui.status);
}

/// The host, the first of `all`, presses a button of the menu, with the mouse.
fn clicks(all: &mut [&mut Desk], name: &str, along: f64) {
    all[0].app.gui_play.at = Some(button(all[0], name, along));
    // (As many ticks as that, however long a frame is.)
    let ticks = |all: &mut [&mut Desk], n: u64| {
        frames(all, 1);
        let (epoch, until) = (all[0].app.net.play.epoch, ran(all[0]) + n - 1);
        frames_until(name, all, |d| {
            ran(d[0]) >= until || d[0].app.net.play.epoch != epoch
        });
    };
    ticks(all, 3);
    all[0].app.shot = true;
    ticks(all, 6);
}

/// What the console of this machine warned of.
fn warnings(d: &Desk) -> String {
    let all = d.app.ui.console.entries().iter().map(|e| e.plain());
    all.filter(|l| l.contains("Networking"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn fighters(d: &mut Desk) -> Vec<crate::multiplayer_tests::Row> {
    crate::multiplayer_tests::rows(&mut d.app)
        .into_iter()
        .filter(|r| !r.out)
        .collect()
}

/// The first of `all` hosts, and the others are in: a match as it is set up in
/// Multiplayer's menu, with `bots` bots. Its epoch.
fn the_match_begins(all: &mut [&mut Desk], arena: Option<&str>, bots: usize) -> u32 {
    all[0].app.play_or_open();
    frames_until("all are in", all, |d| {
        ran(d[0]) > 30 && d.iter().all(|d| ran(d) > 1) && !d[0].app.play_awaits()
    });
    clicks(all, "Host", 0.5);
    if let Some(arena) = arena {
        clicks(all, "ArenaPick", 0.5);
        let name = |a: &mut Desk, n: usize| {
            crate::example_game_tests::on_screen(&mut a.app, "Menu", &format!("Arena{n}Name"))
        };
        let at = (1..=6)
            .find(|n| name(all[0], *n).as_deref() == Some(arena))
            .expect(arena);
        clicks(all, &format!("Arena{at}"), 0.5);
    }
    clicks(all, "Bots", 0.02 + 0.96 * bots as f64 / 8.0);
    // The hardest.
    let hardest = (1..=5).rev().find(|n| {
        crate::example_game_tests::on_screen(&mut all[0].app, "Menu", &format!("Skill{n}"))
            .is_some()
    });
    clicks(all, &format!("Skill{}", hardest.unwrap()), 0.5);
    clicks(all, "Next", 0.5);
    let epoch = all[0].app.net.play.epoch;
    clicks(all, "Play", 0.5);
    let goes = arena.is_some();
    frames_until("the match", all, |d| {
        d.iter()
            .all(|d| ran(d) > 0 && d.app.net.play.epoch == epoch + u32::from(goes))
    });
    all[0].app.net.play.epoch
}

/// A match as the host sets it up in Multiplayer's menu, with `bots` bots:
/// `minutes` of it on both machines.
fn a_match_with_bots(
    tag: &str,
    arena: Option<&str>,
    bots: usize,
    minutes: f64,
    way: impl Fn(u16) -> u16,
) {
    let _one = crate::files_tests::one_package();
    let two = two_with_the_game(tag, way);
    the_two_play(tag, two, arena, bots, minutes, |_, _| ());
}

/// That match on the two, with a look at them after every frame.
fn the_two_play(
    tag: &str,
    (mut a, mut b): (Desk, Desk),
    arena: Option<&str>,
    bots: usize,
    minutes: f64,
    mut look: impl FnMut(&mut Desk, &mut Desk),
) {
    let epoch = the_match_begins(&mut [&mut a, &mut b], arena, bots);
    let mut hands = [Hand(31), Hand(97)];
    let (began, from) = (Instant::now(), ran(&a));
    let ticks = (minutes * 3600.0) as u64;
    while ran(&a) < from + ticks {
        hands[0].plays(&mut a.app);
        hands[1].plays(&mut b.app);
        frame(&mut [&mut a, &mut b]);
        look(&mut a, &mut b);
        if !b.app.playing() || a.app.net.play.epoch != epoch {
            panic!("{}\n{}", b.app.ui.status, warnings(&a));
        }
        assert!(
            began.elapsed() < Duration::from_secs(500),
            "{} {}",
            ran(&a),
            ran(&b)
        );
    }
    let both = agree(&a, &b);
    let rows = fighters(&mut a);
    println!(
        "{tag}: {ticks} ticks in {:?}, {both} digests the same; {rows:?}",
        began.elapsed()
    );
    assert_eq!(rows.iter().filter(|r| r.bot).count(), bots);
    assert_eq!(rows.iter().filter(|r| !r.bot).count(), 2);
    assert!(
        rows.iter().map(|r| r.deaths).sum::<i32>() > 0,
        "somebody died"
    );
    assert!(both as u64 > ticks / 60 - 5, "{both}");
    assert_eq!(a.app.net.play.epoch, epoch, "it was never put right");
    for d in [a, b] {
        std::fs::remove_dir_all(&d.root).unwrap();
    }
}

#[test]
fn deathmatch_with_bots_is_one_match_on_two_machines() {
    a_match_with_bots("play-dm", None, 6, 1.0, |p| p);
}

#[test]
fn flags_with_bots_is_one_match_on_a_bad_connection() {
    let way = |port| {
        bad_way(
            port,
            5,
            Duration::from_millis(10),
            Duration::from_millis(10),
        )
    };
    a_match_with_bots("play-ctf", Some("CTF TUNNEL"), 6, 1.0, way);
}

/// The menu over the match, on the host's machine: a bot more, bots fewer,
/// and the end of it are the same on both machines.
#[test]
fn bots_that_come_and_go_and_the_end_are_the_same_on_both() {
    let _one = crate::files_tests::one_package();
    let (mut a, mut b) = two_with_the_game("play-over", |p| p);
    let epoch = the_match_begins(&mut [&mut a, &mut b], None, 3);
    let mut hands = [Hand(5), Hand(6)];
    let on = ran(&a) + 240;
    plays_until(on, &mut a, &mut b, &mut hands);
    let bots = |d: &mut Desk| fighters(d).iter().filter(|r| r.bot).count();
    assert_eq!(bots(&mut a), 3);
    // (The two let go of everything: the mouse is the menu's.)
    for d in [&mut a, &mut b] {
        d.app.keys.clear();
        (d.app.mouse, d.app.shot, d.app.slot) = ((0.0, 0.0), false, None);
    }
    // (From the pause menu: its first page is over the match. M closes it.)
    let opens = |a: &mut Desk, b: &mut Desk| {
        a.app.gui_play.open();
        goes_on(a, b, 8);
    };
    let closes = |a: &mut Desk, b: &mut Desk| {
        let m = || crate::game_input::Press::Key(KeyCode::KeyM);
        a.app.game_press(m(), false);
        goes_on(a, b, 4);
        a.app.game_release(m());
        goes_on(a, b, 4);
    };
    opens(&mut a, &mut b);
    for (button, left) in [
        ("AddBot", 4),
        ("RemoveBot", 3),
        ("RemoveBot", 2),
        ("AddBot", 3),
    ] {
        clicks(&mut [&mut a, &mut b], button, 0.5);
        one_moment(&mut a, &mut b);
        assert_eq!([bots(&mut a), bots(&mut b)], [left; 2], "{button}");
    }
    // They fight on for a while, and then it is over.
    closes(&mut a, &mut b);
    let on = ran(&a) + 300;
    plays_until(on, &mut a, &mut b, &mut hands);
    for d in [&mut a, &mut b] {
        d.app.keys.clear();
        (d.app.mouse, d.app.shot, d.app.slot) = ((0.0, 0.0), false, None);
    }
    opens(&mut a, &mut b);
    clicks(&mut [&mut a, &mut b], "Exit", 0.5);
    one_moment(&mut a, &mut b);
    assert_eq!([bots(&mut a), bots(&mut b)], [0; 2]);
    let on = ran(&a) + 180;
    plays_until(on, &mut a, &mut b, &mut hands);
    one_moment(&mut a, &mut b);
    assert!(agree(&a, &b) >= 10);
    assert_eq!(a.app.net.play.epoch, epoch, "it was never put right");
    for d in [a, b] {
        std::fs::remove_dir_all(&d.root).unwrap();
    }
}

/// So many ticks more of the first's.
fn goes_on(a: &mut Desk, b: &mut Desk, ticks: u64) {
    let to = ran(a) + ticks;
    frames_until("some ticks more", &mut [a, b], |d| ran(d[0]) >= to);
}

/// Go on until both have run the same ticks: they are one world then, and
/// their fighters are the same.
fn one_moment(a: &mut Desk, b: &mut Desk) {
    let end = Instant::now() + Duration::from_secs(20);
    let at = |d: &Desk| d.app.session.as_ref().unwrap().ticks;
    let mut turns = 0;
    while at(a) != at(b) {
        assert!(Instant::now() < end, "{} {}", at(a), at(b));
        // (Who is behind goes on alone: both together may stay one tick apart
        // for ever. Now and then both, for what was lost.)
        turns += 1;
        match at(b) < at(a) && turns % 100 != 0 {
            true => frame(&mut [&mut *b]),
            false => frame(&mut [&mut *a, &mut *b]),
        }
    }
    let of = |d: &Desk| fio_sim::together::digest(d.app.session.as_ref().unwrap(), &d.app.ed.world);
    let apart = fio_sim::together::differs(&of(a), &of(b));
    assert_eq!(apart, Vec::<&str>::new(), "at tick {}", at(a));
    assert_eq!(fighters(a), fighters(b));
}

/// The Multiplayer that comes with Fio, one arena of it made a Big World
/// that is live only so far round everybody.
fn with_a_big_world(arena: &str, radius: f64) -> Vec<u8> {
    use fio_format::fiopak::FioPackage;
    use fio_format::package::{write_package, MapSource, PackagedMap};
    let shipped = fio_sim::assets::default_project_root().join("packages/Multiplayer.fiopak");
    let mut from = FioPackage::open(&shipped).unwrap();
    let mut doc = from.load_map(arena).unwrap();
    let Some(Value::Array(things)) = doc.get_mut("things") else {
        panic!("{arena} has things")
    };
    let settings = format!(
        r#"{{"type":"bigworldsettings","pos":[0,0,0],"properties":{{"type":"bigworldsettings","name":"Big","id":"big-world-of-the-test","enabled":true,"disk_streaming":true,"activation_radius":{radius:?},"deactivation_radius":{:?}}}}}"#,
        radius + 128.0
    );
    things.push(fio_json::parse(&settings).unwrap());
    let map = PackagedMap {
        archive_path: arena.to_string(),
        source: MapSource::Json {
            doc: Value::Object(doc),
            minified: true,
        },
        paint: None,
    };
    let rest: BTreeMap<String, Vec<u8>> = from
        .namelist()
        .into_iter()
        .filter(|n| n != "metadata.json" && n != arena && !n.ends_with('/'))
        .map(|n| (n.clone(), from.read_raw(&n).unwrap().unwrap()))
        .collect();
    write_package(Vec::new(), from.metadata(), &[map], &BTreeMap::new(), &rest).unwrap()
}

/// The world is live round each of them and each bot, on both machines alike,
/// each draws its own part of that, and the rest is on each one's disk.
#[test]
fn a_big_world_with_bots_is_one_match() {
    let _one = crate::files_tests::one_package();
    // (One file, for both.)
    let game = with_a_big_world("maps/CTF_Tunnel.json", 1024.0);
    let has = |d: &Desk| {
        std::fs::create_dir_all(d.root.join("packages")).unwrap();
        std::fs::write(d.root.join("packages/Multiplayer.fiopak"), &game).unwrap();
    };
    let two = two_with("play-big", |p| p, has);
    // On each machine: the most that was parked, that was live for the
    // others alone, and that was on the disk; and looks at them.
    let mut most = [[0; 3]; 2];
    let mut looks = 0;
    the_two_play("play-big", two, Some("CTF TUNNEL"), 6, 1.0, |a, b| {
        looks += 1;
        if looks % 20 != 0 {
            return;
        }
        for (d, most) in [a, b].into_iter().zip(&mut most) {
            d.app.sync_scene();
            let w = &d.app.ed.world;
            let s = d.app.session.as_ref().unwrap();
            let parked = (0..w.brushes.len()).filter(|&r| w.brushes.is_parked(r));
            let now = [
                parked.count(),
                d.app.scene.bubble.out().0.len(),
                s.paging(w).expect("on the disk").away,
            ];
            for (most, now) in most.iter_mut().zip(now) {
                *most = now.max(*most);
            }
        }
    });
    println!("parked, drawn by others alone, on the disk, at most: {most:?}");
    assert!(most.iter().flatten().all(|n| *n > 0), "{most:?}");
}

#[path = "net_far_tests.rs"]
mod far;
