//! Navigation files that are vast, damaged, or made to do harm, and what a
//! large one costs.

use fio_nav::{Navigation, P3};
use fio_sim::input::TickInput;
use fio_sim::session::PlaySession;
use fio_world::World;
use std::fmt::Write;
use std::sync::Arc;
use std::time::Instant;

const PEOPLE: &str = r#""id":"7c1e0a52-93bd-4f6e-a1d0-52b8c3f4e917","used_by":"human""#;

fn id(n: usize) -> String {
    format!("00000000-0000-4000-8000-{n:012x}")
}

/// A map of rooms with `monsters` in it that all want to be elsewhere.
fn world(monsters: usize, brushes: &str) -> World {
    let mut b = String::from(r#"{"id":"floor","name":"floor","pos":[0,-8,0],"size":[8192,16,8192]}"#);
    for i in 0..15 {
        for j in 0..16 {
            let (x, z) = (i as f64 * 512.0 - 3584.0, j as f64 * 512.0 - 3840.0);
            let _ = write!(b, r#",{{"id":"w{i}_{j}","name":"w","pos":[{x},128,{z}],"size":[16,256,384]}}"#);
        }
    }
    b.push_str(brushes);
    let mut t = String::from(r#"{"type":"playerstart","pos":[3900,96,3900],"properties":{"id":"Start","name":"Start","primary":true}}"#);
    for i in 0..monsters {
        let (x, z) = ((i % 16) as f64 * 512.0 - 3840.0, (i / 16) as f64 * 100.0 - 3700.0);
        let to = [-x, -z];
        let _ = write!(t, r#",{{"type":"monster","pos":[{x},96,{z}],"properties":{{"id":"m{i}","name":"m{i}","monster_type":"human","sprite_width":128,"sprite_height":192,"health":100,"damage":0,"wake_on_sight":false,"non_hostile":true,"walk_to":"{} 0 {}"}}}}"#, to[0], to[1]);
    }
    World::from_level(&fio_json::parse(&format!(r#"{{"version":5,"brushes":[{b}],"things":[{t}]}}"#)).unwrap()).unwrap()
}

/// The text of a mesh: `more` its other members, links as (a, b, more).
fn text(more: &str, nodes: &[P3], links: impl IntoIterator<Item = (usize, usize, String)>) -> String {
    let mut t = format!(r#"{{"meshes":[{{{PEOPLE}{more},"nodes":["#);
    for (i, p) in nodes.iter().enumerate() {
        let _ = write!(t, r#"{}{{"id":"{}","pos":{p:?}}}"#, if i > 0 { "," } else { "" }, id(i));
    }
    t.push_str(r#"],"links":["#);
    for (i, (a, b, more)) in links.into_iter().enumerate() {
        let _ = write!(t, r#"{}{{"id":"{}","a":"{}","b":"{}"{more}}}"#, if i > 0 { "," } else { "" }, id(1 << 40 | i), id(a), id(b));
    }
    t + "]}]}"
}

fn read(t: &str) -> Navigation {
    Navigation::from_value(&fio_json::parse(t).unwrap(), &mut 0).unwrap()
}

/// `n` by `n` nodes over the whole floor, each joined to its neighbours.
fn grid(n: usize, more: &dyn Fn(usize) -> String) -> String {
    let step = 7680.0 / (n - 1) as f64;
    let nodes: Vec<P3> = (0..n * n).map(|i| [(i % n) as f64 * step - 3840.0, 0.0, (i / n) as f64 * step - 3840.0]).collect();
    let mut links = Vec::new();
    for i in 0..n * n {
        if i % n + 1 < n {
            links.push((i, i + 1));
        }
        if i / n + 1 < n {
            links.push((i, i + n));
        }
    }
    text("", &nodes, links.into_iter().enumerate().map(|(k, (a, b))| (a, b, more(k))))
}

/// How long the monsters' ticks took, in ms, and the session. `switch`: a
/// link is switched before every tick.
fn timed(w: &mut World, nav: Option<Navigation>, n: usize, switch: bool) -> (Vec<f64>, PlaySession) {
    let mut s = PlaySession::start(w).unwrap();
    s.players.vitals.god_mode = true;
    s.set_navigation(w, nav.map(Arc::new));
    let mut all = Vec::new();
    for _ in 0..n {
        s.step(w, &TickInput::default());
        let t = Instant::now();
        if let Some(nav) = s.monsters.ai.nav.as_mut().filter(|_| switch) {
            nav.switch(&[(id(1 << 40), fio_ai::nav::Switch::Toggle)]);
        }
        s.step_monster_ai(w);
        all.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    (all, s)
}

/// The mean and the longest tick of the monsters, in ms, and the session.
fn ticks(w: &mut World, nav: Option<Navigation>, n: usize) -> (f64, f64, PlaySession) {
    let (all, s) = timed(w, nav, n, false);
    (all.iter().sum::<f64>() / n as f64, all.iter().fold(0.0, |a, b| b.max(a)), s)
}

#[test]
#[ignore = "a measurement"]
fn what_a_large_mesh_costs() {
    for switch in [false, true] {
        for n in [0, 50, 100, 200] {
            for monsters in [20, 100, 200] {
                let nav = (n > 0).then(|| read(&grid(n, &|_| String::new())));
                let mut w = world(monsters, "");
                let from: Vec<_> = w.things.pos.clone();
                let (all, s) = timed(&mut w, nav, 900, switch);
                let mut sorted = all.clone();
                sorted.sort_by(f64::total_cmp);
                let over = all.iter().filter(|t| **t > 8.0).count();
                let at = all.iter().position(|t| *t == sorted[899]).unwrap();
                let went: f64 = from.iter().zip(&w.things.pos).map(|(a, b)| (*a - *b).length() as f64).sum::<f64>() / monsters as f64;
                let worked = s.monsters.ai.nav.as_ref().map_or(0, |n| n.worked_out);
                println!(
                    "switched {switch}, {} nodes, {monsters} monsters: mean {:.2} ms, 99 in 100 {:.2}, longest {:.2} (tick {at}), {over} of 900 over 8 ms; {worked} worked out, went {went:.0}",
                    n * n,
                    all.iter().sum::<f64>() / 900.0,
                    sorted[891],
                    sorted[899]
                );
            }
        }
    }
}

#[test]
#[ignore = "a measurement"]
fn what_doors_and_keys_cost() {
    let door = r#",{"id":"door","name":"door","pos":[0,64,0],"size":[16,128,64],"is_door":true}"#;
    for (what, more) in [
        ("door links", &(|_: usize| r#","kind":"door","object":"door""#.to_string()) as &dyn Fn(usize) -> String),
        ("a key each", &|k| format!(r#","needs":"k{k}""#)),
        ("portals not there", &|k| format!(r#","kind":"portal","object":"p{k}""#)),
    ] {
        for n in [20, 50, 100, 200] {
            let t = Instant::now();
            let nav = read(&grid(n, more));
            let read = t.elapsed().as_secs_f64();
            let (mean, most, _) = ticks(&mut world(20, door), Some(nav), 40);
            println!("{what}, {} nodes: read in {read:.2} s, {mean:.2} ms, longest {most:.2}", n * n);
        }
    }
}

fn near(a: P3, b: P3, by: f64) -> bool {
    (a[0] - b[0]).hypot(a[2] - b[2]) <= by
}

#[test]
fn a_vast_file_is_refused_and_odd_numbers_do_no_harm() {
    let open = |t: &str| Navigation::from_value(&fio_json::parse(t).unwrap(), &mut 0);
    let many: Vec<P3> = vec![[0.0; 3]; 50_001];
    assert!(open(&text("", &many, [])).unwrap_err().contains("50000 nodes"));
    let few = [[-300.0, 0.0, 0.0], [300.0, 0.0, 0.0], [1e300, 0.0, 0.0], [0.0, -1e19, 0.0]];
    assert!(open(&text("", &few, (0..100_001).map(|_| (0, 1, String::new())))).unwrap_err().contains("100000 links"));
    // (A body of 1e300 would be looked for in every square there is.)
    for odd in ["1e300", "1e9", "-1e300", "0", "null", "[]", "1e-300", "99999999999999999999999"] {
        let more = format!(r#","wide":{odd},"tall":{odd},"step_up":{odd}"#);
        let nav = open(&text(&more, &few, [(0, 1, String::new())])).unwrap();
        assert_eq!(nav.meshes[0].nodes.len(), 2);
        let mut w = world(4, "");
        let (_, most, s) = ticks(&mut w, Some(nav), 60);
        drop(s);
        assert!(most < 3000.0, "{odd}: {most} ms");
        assert!((0..w.things.len()).all(|r| w.things.pos[r].to_array().iter().all(|v| v.is_finite() && v.abs() < 1e5)), "{odd}");
    }
}

/// A lift's path of many stops in one place, and many links that ride it.
#[test]
fn a_long_path_and_many_rides_end() {
    let stops = |n: usize| -> String {
        (0..n).map(|i| format!(r#",{{"type":"pathnode","pos":[{},0,0],"properties":{{"id":"p{i}","name":"p{i}","next_node":"p{}"}}}}"#, i % 2, (i + 1) % n)).collect()
    };
    for n in [900, 20_000] {
        let lift = r#"{"id":"lift","name":"lift","pos":[0,-8,0],"size":[128,16,128],"is_mover":true,"path_target":"p0","start_on":true,"speed":100}"#;
        let start = r#"{"type":"playerstart","pos":[3900,96,3900],"properties":{"id":"Start","name":"Start","primary":true}},
            {"type":"monster","pos":[-100,96,0],"properties":{"id":"m","name":"m","monster_type":"human","non_hostile":true,"walk_to":"900 0 0"}}"#;
        let mut w = World::from_level(&fio_json::parse(&format!(r#"{{"version":5,"brushes":[{lift}],"things":[{start}{}]}}"#, stops(n))).unwrap()).unwrap();
        let ride = r#","kind":"mover","object":"lift""#;
        let nav = read(&text("", &[[-100.0, 0.0, 0.0], [100.0, 0.0, 0.0]], (0..5000).map(|_| (0, 1, ride.into()))));
        assert_eq!(nav.meshes[0].links.len(), 1000);
        let began = Instant::now();
        ticks(&mut w, Some(nav), 5);
        assert!(began.elapsed().as_secs() < 60, "{n}: {:?}", began.elapsed());
    }
}

#[test]
fn a_flood_of_switches_ends_and_the_last_word_counts() {
    use fio_ai::nav::Switch::{Off, On, Toggle};
    let mut nav = read(&grid(100, &|_| String::new()));
    for n in nav.meshes[0].nodes.iter_mut().take(3) {
        n.name = "bridge".into();
    }
    let mut nav = fio_ai::nav::Nav::new(Arc::new(nav), Default::default()).unwrap();
    let on = |nav: &fio_ai::nav::Nav| [0, 1, 2, 3].map(|i| nav.doc.meshes[0].nodes[i].on);
    let ask = |rows: &[(&str, fio_ai::nav::Switch)]| rows.iter().map(|(n, h)| (n.to_string(), *h)).collect::<Vec<_>>();
    nav.switch(&ask(&[("bridge", Off), (&id(1), Toggle), (&id(2), On), ("bridge", Toggle)]));
    assert_eq!(on(&nav), [true, false, false, true]);
    nav.switch(&ask(&[("nobody", Off), (&id(3), Toggle), (&id(1), Toggle)]));
    assert_eq!(on(&nav), [true, true, false, false]);
    let began = Instant::now();
    let flood: Vec<_> = (0..100_001).map(|i| (if i % 2 == 0 { "bridge".into() } else { id(i % 9000) }, Toggle)).collect();
    nav.switch(&flood);
    assert!(began.elapsed().as_secs() < 5, "{:?}", began.elapsed());
}

/// A wire that switches a link before every tick: what is looked at in a
/// tick has an end, everybody still gets a way and goes it, and it is the
/// same on any number of threads.
#[test]
fn a_mesh_switched_every_tick_is_not_worked_out_every_tick() {
    let all = |threads| {
        fio_par::with_threads(threads, || {
            let mut w = world(30, "");
            let from = w.things.pos.clone();
            let mut s = PlaySession::start(&mut w).unwrap();
            s.players.vitals.god_mode = true;
            s.set_navigation(&w, Some(Arc::new(read(&grid(80, &|_| String::new())))));
            let mut had = 0;
            for _ in 0..400 {
                s.step(&mut w, &TickInput::default());
                let nav = s.monsters.ai.nav.as_mut().unwrap();
                nav.switch(&[(id(1 << 40), fio_ai::nav::Switch::Toggle)]);
                s.step_monster_ai(&mut w);
                let nodes = s.monsters.ai.nav.as_ref().unwrap().nodes;
                assert!(nodes - had <= 20_000, "{}", nodes - had);
                had = nodes;
            }
            let went = from.iter().zip(&w.things.pos).filter(|(a, b)| (**a - **b).length() > 200.0).count();
            assert!(went >= 25, "{went} of 30 went anywhere");
            (w.things.pos.iter().map(|p| p.to_array()).collect::<Vec<_>>(), had)
        })
    };
    assert_eq!(all(1), all(4));
}

/// A brush of the whole world is in the recorder's way as any other.
#[test]
fn a_vast_brush_is_a_floor() {
    let vast = r#"{"id":"f","name":"f","pos":[0,-8,0],"size":[1e9,16,1e9]}"#;
    let w = World::from_level(&fio_json::parse(&format!(r#"{{"version":5,"brushes":[{vast}],"things":[]}}"#)).unwrap()).unwrap();
    let began = Instant::now();
    let scene = fio_nav::Scene::of(&w, None);
    assert_eq!(scene.floor([5000.0, 4.0, -70_000.0], 0.0), Some(0.0));
    assert!(began.elapsed().as_secs() < 5);
}

/// Files damaged at random, with a fixed seed: read, played for a little,
/// recorded into, saved and read again.
#[test]
fn damaged_files_do_no_harm() {
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut any = move |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n.max(1) as u64) as usize
    };
    let kinds = ["walk", "drop", "door", "mover", "portal"];
    let whole = grid(6, &|k| format!(r#","kind":"{}","object":"w{}_3","needs":"k""#, kinds[k % 5], k % 7));
    let words = ["1e308", "-1e308", "-5", "null", "[]", "{}", "\"\"", "true", "0", "1e-320", "999999999", "\"door\""];
    let (mut n, mut played) = (0, 0);
    while n < 10_000 {
        n += 1;
        let mut t = whole.clone();
        for _ in 0..1 + any(8) {
            // One value for another.
            let at = any(t.len());
            let Some(from) = t[at..].find([':', ',', '[']).map(|i| at + i + 1) else { continue };
            let to = t[from..].find([',', ']', '}']).map_or(t.len(), |i| from + i);
            t.replace_range(from..to, words[any(words.len())]);
        }
        let Ok(doc) = fio_json::parse(&t) else { continue };
        let Ok(nav) = Navigation::from_value(&doc, &mut 0) else { continue };
        assert_eq!(Navigation::from_value(&nav.to_value(), &mut 0).as_ref(), Ok(&nav));
        if n % 20 != 0 {
            continue;
        }
        played += 1;
        let mut w = world(6, "");
        let (_, most, mut s) = ticks(&mut w, Some(nav), 20);
        let _ = s.nav_record(None);
        s.step(&mut w, &TickInput::default());
        s.nav_finish();
        assert!(most < 5000.0);
        assert!(near(w.things.pos[1].to_array(), [0.0; 3], 1e5));
    }
    println!("{n} files, {played} played");
}
