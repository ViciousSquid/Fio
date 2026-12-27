//! Disk streaming (`fio_sim::streaming::paging`) held against the world kept
//! in memory: the same Play in both, and nothing about it may differ on any
//! tick, however far it goes, whatever is parked, damaged, late or full.

mod common;

use fio_format::savegame as doc;
use fio_json::{Map, Value};
use fio_sim::input::{Keys, TickInput};
use fio_sim::session::PlaySession;
use fio_sim::streaming::page_store::StoreOptions;
use fio_sim::streaming::paging::{PagingCounts, PagingOptions};
use fio_world::{ObjectRef, World};
use std::time::Duration;

const AT: &str = "2026-12-22T10:00:00";

fn root() -> std::path::PathBuf {
    fio_diff::workspace_root()
}

fn options(f: impl FnOnce(&mut PagingOptions)) -> PagingOptions {
    let mut o = PagingOptions {
        store: StoreOptions {
            dir: std::env::temp_dir().join("fio-disk-streaming-tests"),
            ..Default::default()
        },
        map: None,
    };
    f(&mut o);
    o
}

struct Play {
    world: World,
    session: PlaySession,
    frame: fio_sim::publish::Frame,
    /// Things the map has; what is made in Play comes after them.
    authored: usize,
}

impl Play {
    fn new(doc: &Value) -> Play {
        let mut world = fio_diff::load_world_doc(doc).expect("the map loads");
        let session = PlaySession::start_in(&mut world, &root()).expect("Play starts");
        let authored = world.things.len();
        Play {
            world,
            session,
            frame: Default::default(),
            authored,
        }
    }

    fn on_disk(doc: &Value, options: &PagingOptions) -> Play {
        let mut p = Play::new(doc);
        assert!(
            p.session.stream_from_disk(&p.world, options),
            "{:?}",
            p.session.take_notices()
        );
        p
    }

    fn step(&mut self, s: &Step) {
        if let Some(at) = s.put {
            self.session.players.body.pos = at.into();
            self.session.players.body.velocity = Default::default();
        }
        for (target, input, parameter) in &s.fire {
            self.session
                .fire_input(&mut self.world, target, input, parameter);
        }
        self.session.step(&mut self.world, &s.input);
        self.session.step_monster_ai(&mut self.world);
    }

    /// A second goes by, and as much more as the disk still needs.
    fn calm(&mut self) {
        for t in 0..2000 {
            self.step(&Step::default());
            if t >= 60 && self.session.paging_settled() {
                return;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        panic!("never settled: {:?}", self.counts());
    }

    fn counts(&self) -> PagingCounts {
        self.session.paging(&self.world).expect("from the disk")
    }

    fn save(&mut self) -> Map {
        self.session.changes_here(&mut self.world);
        let (full, base, identity) = self.session.capture_cells(&self.world, "m.json", AT);
        doc::bigworld_save(full, &base, identity)
    }
}

/// What the player and the map are told on one tick.
#[derive(Default)]
struct Step {
    input: TickInput,
    put: Option<[f32; 3]>,
    fire: Vec<(String, String, String)>,
}

/// The keys two records differ in.
fn differ(a: &Map, b: &Map) -> String {
    let keys = a.keys().chain(b.keys()).filter(|k| a.get(k) != b.get(k));
    keys.map(|k| format!("{k}: {:?} / {:?}; ", a.get(k), b.get(k)))
        .collect()
}

/// What Play made, without what it drew by lot (a new object's id and an
/// effect's seed): in memory twice, those differ as well.
fn made(props: &Map) -> Map {
    let mut props = props.clone();
    props.remove("id");
    props.remove("effect_seed");
    props
}

/// Everything of `a` and `b` that can be read, compared; `b` streams from
/// the disk. What is away there is left out, but for its columns.
fn same(at: &str, a: &mut Play, b: &mut Play) {
    let (wa, wb) = (&a.world, &b.world);
    let (x, y) = (&wa.brushes, &wb.brushes);
    assert_eq!(
        (x.len(), wa.things.len(), wa.epoch),
        (y.len(), wb.things.len(), wb.epoch),
        "{at}"
    );
    assert!(
        x.ids == y.ids && x.pos == y.pos && x.size == y.size && x.flags == y.flags,
        "{at}: brush columns"
    );
    assert!(x.revision == y.revision, "{at}: brush revisions");
    for r in 0..x.len() {
        assert_eq!(x.handle(r), y.handle(r), "{at}");
        assert!(
            y.is_away(r) || x.records[r] == y.records[r],
            "{at}: brush {r}: {}",
            differ(&x.records[r], &y.records[r])
        );
    }
    let (x, y) = (&wa.things, &wb.things);
    assert!(x.names == y.names, "{at}: thing names");
    assert!(
        x.kind == y.kind && x.flags == y.flags,
        "{at}: thing columns"
    );
    assert!(
        x.revision == y.revision && x.io == y.io,
        "{at}: thing revisions"
    );
    for r in 0..x.len() {
        assert_eq!(
            (x.handle(r), x.pos[r]),
            (y.handle(r), y.pos[r]),
            "{at}: thing {}",
            x.names[r]
        );
        let props = if x.ids[r] == y.ids[r] {
            y.is_away(r) || x.props[r] == y.props[r]
        } else {
            r >= a.authored && made(&x.props[r]) == made(&y.props[r])
        };
        let shape = y.is_away(r) || x.shape[r] == y.shape[r];
        assert!(
            props && shape,
            "{at}: thing {r} {}: {}",
            x.names[r],
            differ(&x.props[r], &y.props[r])
        );
    }
    let (s, t) = (&mut a.session, &mut b.session);
    assert_eq!(
        format!("{:?}", s.players.body),
        format!("{:?}", t.players.body),
        "{at}: player"
    );
    assert_eq!(
        format!("{:?}", s.monsters.combat),
        format!("{:?}", t.monsters.combat),
        "{at}: combat"
    );
    let states = |s: &PlaySession| {
        let mut v: Vec<_> = s
            .monsters
            .ai
            .states
            .iter()
            .map(|(h, st)| (h.slot, format!("{st:?}")))
            .collect();
        v.sort();
        v
    };
    assert!(states(s) == states(t), "{at}: monster states");
    let sounds = |s: &mut PlaySession| format!("{:?}", s.take_sounds());
    assert_eq!(sounds(s), sounds(t), "{at}: sounds");
    let (s, t) = (s.streaming.as_ref().unwrap(), t.streaming.as_ref().unwrap());
    assert!(
        s.cells.active_cells() == t.cells.active_cells(),
        "{at}: cells"
    );
}

/// The tables the renderer and the debug tables read, as published now.
fn same_tables(at: &str, a: &mut Play, b: &mut Play) {
    for p in [&mut *a, &mut *b] {
        PlaySession::publish(&p.world, Some(&p.session), &mut p.frame);
    }
    for n in fio_diff::columns::names() {
        let column = |p: &Play| fio_diff::columns::column(&p.frame, n).unwrap();
        assert!(column(a) == column(b), "{at}: published {n}");
    }
}

/// The savegames of this moment, but for the ids of what Play made.
fn same_save(at: &str, a: &mut Play, b: &mut Play) {
    let text = |p: &mut Play| {
        let mut text = fio_json::dumps_compact(&Value::Object(p.save()));
        for r in p.authored..p.world.things.len() {
            text = text.replace(&*p.world.things.ids[r], &format!("made-{r}"));
            if let Some(seed) = p.world.things.props[r]
                .get("effect_seed")
                .and_then(Value::as_i64)
            {
                text = text.replace(&seed.to_string(), "a seed");
            }
        }
        text
    };
    assert!(text(a) == text(b), "{at}: savegame");
}

/// All of both, what is away in `b` brought back for it.
fn same_whole(at: &str, a: &mut Play, b: &mut Play) {
    same_save(at, a, b);
    b.session.whole_world(&mut b.world);
    assert_eq!(b.world.away(), 0);
    same(at, a, b);
    let (la, lb) = (a.session.write_log_mut(), b.session.write_log_mut());
    let brushes = (0..a.world.brushes.len()).map(|r| ObjectRef::Brush(a.world.brushes.handle(r)));
    let things = (0..a.authored).map(|r| ObjectRef::Thing(a.world.things.handle(r)));
    for o in brushes.chain(things) {
        assert!(
            la.authored(&a.world, o) == lb.authored(&b.world, o),
            "{at}: {o:?} as authored"
        );
    }
}

/// Play `steps` ticks in memory and from the disk, compared each tick, all
/// of it now and then, and after Stop. What the disk run did.
fn alike(
    name: &str,
    doc: &Value,
    options: &PagingOptions,
    steps: u64,
    script: &dyn Fn(u64) -> Step,
) -> PagingCounts {
    let mut a = Play::new(doc);
    let mut b = Play::on_disk(doc, options);
    let mut most = 0;
    for t in 1..=steps {
        let s = script(t);
        a.step(&s);
        b.step(&s);
        let at = format!("{name}, tick {t}");
        same(&at, &mut a, &mut b);
        if t % 7 == 0 {
            same_tables(&at, &mut a, &mut b);
        }
        most = most.max(b.world.away());
        if t % 701 == 0 {
            same_whole(&at, &mut a, &mut b);
        }
        if t % 397 == 0 {
            same_save(&at, &mut a, &mut b);
        }
    }
    let mut counts = b.counts();
    assert!(most > 0, "{name}: nothing went to the disk");
    counts.away = most;
    same_whole(name, &mut a, &mut b);
    let mut maps = Vec::new();
    for mut p in [a, b] {
        // Stopped with much of the world away.
        for t in 1..=60 {
            p.step(&script(steps + t));
        }
        let prep = p.session.stop(&mut p.world);
        assert_eq!(p.world.away(), 0);
        maps.push(p.world.to_level());
        // The next Play starts from what this one left.
        PlaySession::start_prepared(&mut p.world, &root(), &mut prep.unwrap()).expect("Play again");
    }
    assert!(maps[0] == maps[1], "{name}: after Stop");
    println!("{name}: {counts:?}");
    counts
}

/// The player set down along a path, `speed` units a second, walking and
/// shooting on the way.
fn along(path: Vec<[f64; 3]>, speed: f64) -> impl Fn(u64) -> Step {
    move |t| {
        let mut left = t as f64 * speed / 60.0;
        let mut at = *path.last().unwrap();
        for w in path.windows(2) {
            let d: f64 = (0..3)
                .map(|i| (w[1][i] - w[0][i]).powi(2))
                .sum::<f64>()
                .sqrt();
            if left <= d {
                at = std::array::from_fn(|i| w[0][i] + (w[1][i] - w[0][i]) * left / d);
                break;
            }
            left -= d;
        }
        Step {
            input: TickInput {
                keys: if t % 80 > 40 { Keys::S } else { Keys::W },
                mouse: (2.0, 0.0),
                shoot: t % 17 == 0,
                use_key: t % 61 == 0,
                ..Default::default()
            },
            // Between two placings the player moves as they like.
            put: (t % 4 == 0).then_some(at.map(|v| v as f32)),
            fire: Vec::new(),
        }
    }
}

fn parse(s: &str) -> Value {
    fio_json::parse(s).expect("json")
}

/// Rooms with one of everything (`common::everything`) six thousand units
/// apart, each telling the next what to do, in a field of plain brushes,
/// lights and monsters; and what else can go wrong when half of it is away.
fn hard_map() -> Value {
    const APART: f64 = 6000.0;
    let room = common::everything();
    let text = fio_json::dumps_compact(&room);
    let mut names = Vec::new();
    for key in ["brushes", "things"] {
        for o in room.get(key).unwrap().as_array().unwrap() {
            let p = o.get("properties").unwrap_or(o);
            names.push(p.get("name").unwrap().as_str().unwrap().to_string());
        }
    }
    let (mut brushes, mut things) = (Vec::new(), Vec::new());
    for k in 0..3 {
        let mut text = text.replace(
            "00000000-0000-4000-8000-",
            &format!("0000000{k}-0000-4000-8000-"),
        );
        for n in &names {
            text = text.replace(&format!("\"{n}\""), &format!("\"{n}_{k}\""));
        }
        let mut doc = parse(&text);
        for (key, out) in [("brushes", &mut brushes), ("things", &mut things)] {
            let list = doc
                .as_object_mut()
                .unwrap()
                .get_mut(key)
                .unwrap()
                .as_array_mut()
                .unwrap();
            for mut o in std::mem::take(list) {
                if k > 0
                    && key == "things"
                    && o.get("type").unwrap().as_str() == Some("playerstart")
                {
                    continue;
                }
                let at = o.get("pos").unwrap().as_vec3().unwrap();
                let at = [at[0] + k as f64 * APART, at[1], at[2]];
                o.as_object_mut().unwrap().insert("pos", Value::vec3(at));
                out.push(o);
            }
        }
    }
    let wire = |output: &str, target: &str, input: &str, parameter: &str, delay: f64| {
        format!(
            r#"{{"output":"{output}","target":"{target}","input":"{input}","parameter":"{parameter}","delay":{delay:?},"fire_once":false}}"#
        )
    };
    // Room 0's clock tells the other rooms what to do, near and far, now
    // and later.
    let far: Vec<String> = [
        ("Late_Lamp_1", "Toggle", "", 0.0),
        ("Fader_2", "FadeOut", "2.0", 1.0),
        ("Door_1", "Toggle", "", 2.5),
        ("Swing_2", "Open", "", 0.3),
        ("Lift_1", "Toggle", "", 0.0),
        ("Wall_1", "Toggle", "", 0.1),
        ("Far_Wall", "Hide", "", 5.0),
        ("Far Lamp", "Toggle", "", 0.2),
        ("Far_Guard", "Wake", "", 3.0),
        ("Far_Dead", "Kill", "", 4.0),
        ("Maker", "Spawn", "", 1.0),
        ("Gone", "Kill", "", 6.0),
        ("Store_2", "Increment", "count,1", 0.0),
    ]
    .iter()
    .map(|(t, i, p, d)| wire("OnTimer", t, i, p, *d))
    .collect();
    let mut thing = |kind: &str, name: &str, id: &str, at: [f64; 3], props: &str, io: &str| {
        things.push(parse(&format!(
            r#"{{"type":"{kind}","pos":[{:?},{:?},{:?}],"properties":{{"type":"{kind}","name":"{name}"{id}{props}}},"io_connections":[{io}]}}"#,
            at[0], at[1], at[2]
        )));
    };
    let id = |n: usize| format!(r#","id":"far-{n}""#);
    thing(
        "logic_timer",
        "Far_Clock",
        &id(1),
        [0.0, 300.0, 200.0],
        r#","interval":3.1,"timer_enabled":true,"start_on":true"#,
        &far.join(","),
    );
    thing("light", "Far Lamp", &id(2), [9000.0, 200.0, 0.0], "", "");
    thing(
        "monster",
        "Far_Guard",
        &id(3),
        [9100.0, 96.0, 300.0],
        "",
        "",
    );
    thing(
        "monster",
        "Far_Dead",
        &id(4),
        [9200.0, 96.0, -300.0],
        "",
        "",
    );
    thing("light", "Gone", &id(5), [3000.0, 200.0, 0.0], "", "");
    thing(
        "path_node",
        "Maker_Node",
        &id(6),
        [6200.0, 64.0, 1400.0],
        "",
        "",
    );
    thing(
        "logic_spawner",
        "Maker",
        &id(7),
        [6200.0, 64.0, 1300.0],
        r#","spawn_type":"Monster","target_node":"Maker_Node","max_spawn":4,"spawn_properties":{"health":30}"#,
        "",
    );
    // A pair of portals two rooms apart, a carried light, a visgroup's.
    for (n, name, to, x) in [
        (8, "Gate_A", "Gate_B", 300.0),
        (9, "Gate_B", "Gate_A", 12300.0),
    ] {
        thing(
            "portal",
            name,
            &id(n),
            [x, 96.0, -700.0],
            &format!(
                r#","portal_target":"{to}","width":128,"height":192,"rotation":[0,0,0],"active":true"#
            ),
            "",
        );
    }
    thing(
        "light",
        "Carried",
        &id(10),
        [-600.0, 90.0, 0.0],
        r#","parent_mover":"Lift_0""#,
        "",
    );
    thing("light", "In_Group", &id(11), [8000.0, 90.0, 0.0], "", "");
    // Shared ids, none at all, an empty name.
    thing("light", "Twin", &id(12), [7000.0, 90.0, 900.0], "", "");
    thing("monster", "Twin", &id(12), [1000.0, 90.0, 900.0], "", "");
    thing("light", "", "", [7100.0, 90.0, 900.0], "", "");
    thing(
        "monster",
        "",
        "",
        [7200.0, 90.0, 700.0],
        r#","awake":true"#,
        "",
    );
    // A light that reaches a long way, and monsters all over: awake, asleep,
    // of teams, flying, dead, walking after the player from cell to cell.
    thing(
        "light",
        "Sun",
        &id(13),
        [5000.0, 900.0, 0.0],
        r#","radius":3000.0"#,
        "",
    );
    for i in 0..60usize {
        let at = [
            -2500.0 + 280.0 * i as f64,
            96.0,
            500.0 * ((i % 5) as f64 - 2.0) + 90.0,
        ];
        let more = [
            r#","awake":true"#,
            r#","team":"red","awake":true"#,
            r#","team":"blue","awake":true"#,
            r#","monster_type":"flying","awake":true"#,
            r#","dead":true"#,
            r#","triggered":true"#,
            r#","can_hear":true,"sight":2000"#,
        ][i % 7];
        thing("monster", &format!("m{i}"), &id(100 + i), at, more, "");
    }
    for i in 0..90usize {
        let at = [
            -3000.0 + 190.0 * i as f64,
            160.0,
            700.0 * ((i % 4) as f64 - 1.5),
        ];
        thing(
            "light",
            &format!("l{i}"),
            &id(300 + i),
            at,
            r#","radius":256.0"#,
            "",
        );
    }
    thing(
        "bigworldsettings",
        "World",
        &id(14),
        [0.0; 3],
        r#","enabled":true,"disk_streaming":false"#,
        "",
    );

    // A tilted block's planes, as a map has them.
    let office = fio_format::pack_maps::read(&root().join("maps/Office_Floor.json")).unwrap();
    let office = fio_json::parse_bytes(&office).unwrap();
    let angled = office.get("brushes").unwrap().as_array().unwrap();
    let angled: Vec<&Value> = angled
        .iter()
        .filter_map(|b| b.get("geometry"))
        .take(12)
        .collect();
    let mut brush = |id: &str, at: [f64; 3], size: [f64; 3], more: &str| {
        brushes.push(parse(&format!(
            r#"{{{id}"pos":[{:?},{:?},{:?}],"size":[{:?},{:?},{:?}],"operation":"add"{more}}}"#,
            at[0], at[1], at[2], size[0], size[1], size[2]
        )));
    };
    for i in 0..30usize {
        let x = -2600.0 + 600.0 * i as f64;
        let id = |k: usize| format!(r#""id":"plain-{i}-{k}","#);
        brush(
            &id(0),
            [x, -16.0, 0.0],
            [600.0, 32.0, 6000.0],
            r#","name":"Ground""#,
        );
        for k in 1..14usize {
            let z = 420.0 * (k as f64 - 7.0) + 13.0 * i as f64;
            brush(
                &id(k),
                [x + 31.0 * k as f64, 48.0, z],
                [48.0, 96.0, 32.0],
                r#","tint":[0.5,0.25,1.0]"#,
            );
        }
        let g = fio_json::dumps_compact(angled[i % angled.len()]);
        brush(
            &id(20),
            [x, 80.0, 1700.0],
            [3.0, 180.0, 300.0],
            &format!(r#","geometry":{g}"#),
        );
    }
    // Across thirty cells; hidden from the start; named by the clock; of a
    // group; shared ids and none; a thing by its look but not by its keys.
    brush(
        r#""id":"wide","#,
        [6000.0, 400.0, -2800.0],
        [16000.0, 64.0, 64.0],
        "",
    );
    brush(
        r#""id":"unseen","#,
        [4000.0, 64.0, 0.0],
        [64.0, 128.0, 64.0],
        r#","hidden":true"#,
    );
    brush(
        r#""id":"far-wall","#,
        [9000.0, 64.0, 64.0],
        [64.0, 128.0, 64.0],
        r#","name":"Far_Wall""#,
    );
    for (n, x) in [(0, 6900.0), (1, 6980.0)] {
        let more = r#","brush_group":"Pair","name":"Paired""#;
        brush(
            &format!(r#""id":"pair-{n}","#),
            [x, 64.0, 300.0],
            [32.0; 3],
            more,
        );
        brush(r#""id":"same","#, [x, 64.0, 500.0], [32.0; 3], "");
        brush("", [x, 64.0, 600.0], [32.0; 3], "");
        brush(
            &format!(r#""id":"odd-{n}","#),
            [x, 64.0, 700.0],
            [32.0; 3],
            r#","somebodys_key":7"#,
        );
    }
    let mut map = Map::new();
    map.insert("mass_unit", Value::Str("kg".into()));
    map.insert("brushes", Value::Array(brushes));
    map.insert("things", Value::Array(things));
    let visgroups = r#"[{"id":"v","name":"Far things","color":[1,2,3],"visible":true,"members":["far-11"],"children":[]}]"#;
    map.insert("visgroups", parse(visgroups));
    // Loaded twice: the first load gives what has no id one the test's own
    // counter makes, which a brush here has too; the second parts them.
    let load = |doc: &Value| fio_diff::load_world_doc(doc).unwrap().to_level();
    load(&load(&Value::Object(map)))
}

/// Three rooms and back, twice, at a run and faster than any player.
fn tour(speed: f64) -> impl Fn(u64) -> Step {
    let ends = [
        [0.0, 60.0, 0.0],
        [12600.0, 60.0, 200.0],
        [13000.0, 60.0, -900.0],
        [-1500.0, 60.0, -300.0],
    ];
    let mut path: Vec<[f64; 3]> = ends.to_vec();
    path.extend(ends);
    let walk = along(path, speed);
    move |t| {
        let mut s = walk(t);
        let mut fire = |a: &str, b: &str, c: &str| s.fire.push((a.into(), b.into(), c.into()));
        match t % 500 {
            40 => fire("Barrel_1", "Damage", "17"),
            60 => fire("Wall_2", "Toggle", ""),
            90 => fire("Burnt_2", "Damage", "30"),
            130 => fire("Far things", "Toggle", ""),
            160 => fire("Twin", "Toggle", ""),
            170 => fire("m31", "Kill", ""),
            200 => fire("Nobody", "Kill", ""),
            _ => {}
        }
        s
    }
}

#[test]
fn play_is_the_same_from_the_disk() {
    let doc = hard_map();
    let c = alike(
        "hard map, 1500 u/s",
        &doc,
        &options(|_| {}),
        1500,
        &tour(1500.0),
    );
    assert!(c.away > 300 && c.back > 1000, "{c:?}");
    assert_eq!(c.lost, 0);
}

#[test]
fn a_walk_and_a_jump_are_the_same_from_the_disk() {
    let doc = hard_map();
    alike(
        "hard map, walking pace",
        &doc,
        &options(|_| {}),
        900,
        &tour(400.0),
    );
    // Set down anywhere from one tick to the next.
    let jumps = |t: u64| {
        let mut s = tour(300.0)(t);
        s.put = (t % 50 == 0).then(|| {
            [
                ((t * 7919) % 15000) as f32 - 2000.0,
                60.0,
                ((t * 104_729) % 3000) as f32 - 1500.0,
            ]
        });
        s
    };
    let c = alike("hard map, jumps", &doc, &options(|_| {}), 900, &jumps);
    assert!(c.waits > 0, "a jump has to wait: {c:?}");
}

/// Five clearings nine thousand units apart, each with a hundred plain
/// brushes and lights. The player starts in the first, whose trigger leads to
/// the second; the second's portal leads to the third.
fn far_places() -> Value {
    let (mut brushes, mut things) = (Vec::new(), Vec::new());
    for k in 0..5 {
        let x = k as f64 * 9000.0;
        brushes.push(format!(
            r#"{{"id":"floor-{k}","pos":[{x:?},-8.0,0.0],"size":[1024.0,16.0,1024.0]}}"#
        ));
        for i in 0..100 {
            let (dx, dz) = (
                (i % 10) as f64 * 50.0 - 225.0,
                (i / 10) as f64 * 50.0 - 225.0,
            );
            brushes.push(format!(
                r#"{{"id":"b-{k}-{i}","pos":[{:?},300.0,{dz:?}],"size":[16.0,16.0,16.0]}}"#,
                x + dx
            ));
            things.push(format!(
                r#"{{"type":"light","pos":[{:?},200.0,{dz:?}],"properties":{{"type":"light","id":"l-{k}-{i}","name":"L{k}_{i}","radius":64}}}}"#,
                x + dx
            ));
        }
    }
    brushes.push(
        r#"{"id":"gate","pos":[300.0,64.0,0.0],"size":[100.0,128.0,100.0],"name":"Gate","is_trigger":true,"trigger_type":"Multiple","trigger_action":"teleport","target_node":"There","trigger_poll_interval":0.25}"#
            .into(),
    );
    things.push(r#"{"type":"playerstart","pos":[0.0,40.0,0.0],"properties":{"type":"playerstart","name":"Start","id":"start","primary":true}}"#.into());
    things.push(r#"{"type":"pathnode","pos":[9000.0,40.0,0.0],"properties":{"type":"pathnode","name":"There","id":"there"}}"#.into());
    things.push(r#"{"type":"BigWorld","pos":[0.0,0.0,0.0],"properties":{"type":"BigWorld","name":"BW","id":"bw"}}"#.into());
    for (name, x, to) in [("P1", 9300.0, "P2"), ("P2", 18000.0, "P1")] {
        things.push(format!(
            r#"{{"type":"portal","pos":[{x:?},128.0,400.0],"properties":{{"type":"portal","name":"{name}","id":"{name}","portal_target":"{to}","width":100,"height":200,"active":true}}}}"#
        ));
    }
    parse(&format!(
        r#"{{"version":5,"mass_unit":"kg","brushes":[{}],"things":[{}]}}"#,
        brushes.join(","),
        things.join(",")
    ))
}

/// Where a player may be put at any time is read before they are: a respawn,
/// a teleport trigger and a portal wait for no disk, however slow. A jump
/// nobody could tell of does, and all of it is the same as from memory.
#[test]
fn the_places_a_player_may_be_put_are_read_ahead() {
    let doc = far_places();
    let slow = options(|o| o.store.read_delay = Duration::from_millis(40));
    let mut b = Play::on_disk(&doc, &slow);
    let mut a = Play::new(&doc);
    let to = |put: [f32; 3]| Step {
        put: Some(put),
        ..Default::default()
    };
    let rest = |a: &mut Play, b: &mut Play, at: &str| {
        for t in 0..400 {
            a.step(&Step::default());
            b.step(&Step::default());
            same(&format!("{at}, then {t}"), a, b);
            std::thread::sleep(Duration::from_millis(1));
            if t > 60 && b.session.paging_settled() {
                return;
            }
        }
        panic!("{at}: never settled");
    };
    let put = |a: &mut Play, b: &mut Play, at: &str, step: &Step, waits: bool| {
        let (was, x) = (b.counts(), a.session.players.body.pos.x);
        // (A trigger looks who is in it a few times a second.)
        for _ in 0..30 {
            a.step(step);
            b.step(step);
            if (a.session.players.body.pos.x - x).abs() > 4000.0 {
                break;
            }
        }
        let here = a.session.players.body.pos.x;
        assert!((here - x).abs() > 4000.0, "{at}: from {x} to {here}");
        same(at, a, b);
        assert_eq!(
            b.counts().waits > was.waits,
            waits,
            "{at}: {:?}",
            b.counts()
        );
        rest(a, b, at);
    };
    let at_first = |a: &mut Play, b: &mut Play| {
        rest(a, b, "the start");
        // (Not the second: the trigger leads there; nor the third: a portal shows it.)
        assert!(b.counts().away > 400, "{:?}", b.counts());
    };
    at_first(&mut a, &mut b);
    // Into the trigger: it leads to the second clearing.
    put(&mut a, &mut b, "a trigger", &to([300.0, 40.0, 0.0]), false);
    // Where the portal beside it leads.
    put(
        &mut a,
        &mut b,
        "a portal",
        &to([18000.0, 40.0, 350.0]),
        false,
    );
    put(&mut a, &mut b, "anywhere", &to([36000.0, 40.0, 0.0]), true);
    // Dead, and then alive again where the player began.
    for p in [&mut a, &mut b] {
        p.session.players[0].vitals.dead = true;
    }
    rest(&mut a, &mut b, "dead");
    for p in [&mut a, &mut b] {
        assert!(p.session.respawn_player(&p.world, 0, None));
    }
    let was = b.counts().waits;
    a.step(&Step::default());
    b.step(&Step::default());
    same("a respawn", &mut a, &mut b);
    assert_eq!(b.counts().waits, was, "a respawn: {:?}", b.counts());
    assert!(a.session.players.body.pos.x.abs() < 100.0);
    // Over the edge of the last clearing, and down to where a fall ends.
    put(&mut a, &mut b, "off", &to([36000.0, 40.0, 700.0]), true);
    let was = b.counts().waits;
    for t in 0.. {
        assert!(t < 600, "it fell for good");
        a.step(&Step::default());
        b.step(&Step::default());
        same(&format!("falling {t}"), &mut a, &mut b);
        std::thread::sleep(Duration::from_millis(3));
        if a.session.players.body.pos.x < 100.0 {
            break;
        }
    }
    assert_eq!(b.counts().waits, was, "a fall: {:?}", b.counts());
    same_whole("the end", &mut a, &mut b);
}

#[test]
fn neither_cores_nor_a_slow_disk_show() {
    let doc = hard_map();
    let slow = options(|o| o.store.read_delay = Duration::from_millis(30));
    for threads in [1, 4] {
        fio_par::with_threads(threads, || {
            let c = alike(
                &format!("slow disk, {threads} threads"),
                &doc,
                &slow,
                420,
                &tour(4000.0),
            );
            assert!(c.waits > 0, "{c:?}");
        });
    }
}

#[test]
fn a_full_disk_leaves_the_world_in_memory() {
    let doc = hard_map();
    let full = options(|o| o.store.full_at = Some(100_000));
    let mut b = Play::on_disk(&doc, &full);
    let mut a = Play::new(&doc);
    let mut said = Vec::new();
    for t in 1..=400 {
        for p in [&mut a, &mut b] {
            p.step(&tour(1500.0)(t));
        }
        same(&format!("full disk, tick {t}"), &mut a, &mut b);
        said.extend(
            b.session
                .take_notices()
                .into_iter()
                .filter(|n| n.contains("Disk streaming")),
        );
    }
    assert_eq!(said.len(), 1, "{said:?}");
    assert_eq!(b.world.away(), 0, "all of it is back, for good");
    same_whole("full disk", &mut a, &mut b);
    // And where no file can be made at all.
    let nowhere = root().join("maps/Elevator_Test.json/not-a-folder");
    let mut c = Play::new(&doc);
    assert!(!c
        .session
        .stream_from_disk(&c.world, &options(|o| o.store.dir = nowhere)));
    assert_eq!(c.session.take_notices().len(), 1);
    c.step(&tour(1500.0)(1));
    assert_eq!(c.world.away(), 0);
}

#[test]
fn a_damaged_record_comes_from_the_map() {
    damaged_in_play("own", |_| {});
}

/// The same when the file's ids were put right as it opened: what is away
/// has UUIDs that the file does not.
#[test]
fn a_damaged_record_comes_from_a_map_whose_ids_were_put_right() {
    damaged_in_play("mended", |doc| {
        let mended = fio_world::ids::mend(doc.as_object_mut().unwrap());
        assert!(mended.changed.len() > 100, "{} ids", mended.changed.len());
    });
}

fn damaged_in_play(tag: &str, open: impl Fn(&mut Value)) {
    let mut doc = hard_map();
    let file = fio_diff::load_world_doc(&doc).unwrap().to_level();
    open(&mut doc);
    let world = fio_diff::load_world_doc(&doc).unwrap();
    let dir = std::env::temp_dir().join(format!("fio-disk-damage-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let map = dir.join("map.json");
    std::fs::write(&map, fio_json::dumps_compact(&file)).unwrap();
    let damaged = options(|o| {
        o.store.damage_every = Some(9);
        o.map = Some(map);
    });
    let mut p = Play::on_disk(&doc, &damaged);
    let mut said = Vec::new();
    for t in 1..=600 {
        p.step(&tour(2500.0)(t));
        said.extend(
            p.session
                .take_notices()
                .into_iter()
                .filter(|n| n.contains("Disk streaming")),
        );
    }
    assert!(p.counts().lost > 10, "{:?}", p.counts());
    assert_eq!(said.len(), 1, "{said:?}");
    p.session.stop(&mut p.world);
    let (now, was) = (p.world.to_level(), world.to_level());
    for key in ["brushes", "things"] {
        let list = |v: &Value| v.get(key).unwrap().as_array().unwrap().clone();
        for (a, b) in list(&now).iter().zip(&list(&was)) {
            let id = a
                .get("properties")
                .unwrap_or(a)
                .get("id")
                .and_then(Value::as_str);
            // What has no id cannot be found in the file.
            if id.is_some() {
                assert_eq!(a, b);
            }
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_shipped_streamed_maps_play_the_same_from_the_disk() {
    let load = |n: &str| {
        fio_json::parse_bytes(
            &fio_format::pack_maps::read(&root().join(format!("maps/{n}.json"))).unwrap(),
        )
        .unwrap()
    };
    let path = vec![
        [0.0, 260.0, 0.0],
        [6000.0, 260.0, 0.0],
        [6000.0, 260.0, 6000.0],
        [-6000.0, 260.0, 6000.0],
        [-6000.0, 260.0, -6000.0],
        [0.0, 260.0, 0.0],
    ];
    let c = alike(
        "Office_1970s",
        &load("Office_1970s"),
        &options(|_| {}),
        1400,
        &along(path, 2000.0),
    );
    assert!(c.away > 2500, "{c:?}");
}

/// The same over any streamed maps: `FIO_MAPS=a.json,b.json`, the player
/// taken round each.
#[test]
#[ignore = "for maps of one's own"]
fn given_maps_play_the_same_from_the_disk() {
    for map in std::env::var("FIO_MAPS").expect("FIO_MAPS").split(',') {
        let world = fio_diff::load_world(map.as_ref()).unwrap();
        let (mut lo, mut hi) = ([f64::MAX; 2], [f64::MIN; 2]);
        for p in &world.brushes.pos {
            lo = [lo[0].min(p.x), lo[1].min(p.z)];
            hi = [hi[0].max(p.x), hi[1].max(p.z)];
        }
        let y = Play::new(&world.to_level()).session.players.body.pos.y as f64 + 30.0;
        let at = |x: f64, z: f64| [lo[0] + (hi[0] - lo[0]) * x, y, lo[1] + (hi[1] - lo[1]) * z];
        let path = vec![
            at(0.5, 0.5),
            at(0.9, 0.5),
            at(0.9, 0.9),
            at(0.1, 0.9),
            at(0.1, 0.1),
            at(0.5, 0.5),
        ];
        let walk = along(path, 1500.0);
        alike(map, &world.to_level(), &options(|_| {}), 1500, &walk);
    }
}

/// Switched off by its own property, by a map that does not stream, and by
/// nothing else.
#[test]
fn what_streams_from_the_disk() {
    let with = |more: &str| {
        let mut doc = common::everything();
        let things = doc
            .as_object_mut()
            .unwrap()
            .get_mut("things")
            .unwrap()
            .as_array_mut()
            .unwrap();
        if !more.is_empty() {
            things.push(parse(&format!(
                r#"{{"type":"bigworldsettings","pos":[0,0,0],"properties":{{"type":"bigworldsettings","name":"W","id":"w",{more}}}}}"#
            )));
        }
        let mut p = Play::new(&doc);
        p.session.stream_from_disk(&p.world, &options(|_| {}))
    };
    assert!(with(r#""enabled":true"#));
    assert!(
        with(r#""enabled":true,"disk_streaming":false"#),
        "the default, written by an old map, is no choice"
    );
    assert!(!with(
        r#""enabled":true,"disk_streaming":true,"keep_in_memory":true"#
    ));
    assert!(!with(r#""enabled":false"#));
    assert!(!with(""));
}

/// Saved with half the world away, loaded over a session that has gone on
/// (and over a new one), in both modes: the same game from there.
#[test]
fn a_load_is_the_same_from_the_disk() {
    let doc = hard_map();
    let (mut a, mut b) = (Play::new(&doc), Play::on_disk(&doc, &options(|_| {})));
    let script = tour(1500.0);
    let both = |a: &mut Play, b: &mut Play, from: u64, to: u64| {
        for t in from..=to {
            a.step(&script(t));
            b.step(&script(t));
            same(&format!("tick {t}"), a, b);
        }
    };
    both(&mut a, &mut b, 1, 450);
    assert!(b.world.away() > 200, "{}", b.world.away());
    same_save("tick 450", &mut a, &mut b);
    assert!(b.world.away() > 200, "a save brings back only what changed");
    // One save for both: what Play made has its ids from it.
    let save = b.save();
    both(&mut a, &mut b, 451, 700);
    let load = |p: &mut Play| {
        let plan = doc::plan(save.clone(), None, "m.json", false).expect("accepted");
        p.session.restore_save(&mut p.world, plan);
    };
    load(&mut a);
    load(&mut b);
    both(&mut a, &mut b, 701, 1000);
    same_whole("after the load", &mut a, &mut b);
    let (mut c, mut d) = (Play::new(&doc), Play::on_disk(&doc, &options(|_| {})));
    load(&mut c);
    load(&mut d);
    both(&mut c, &mut d, 701, 900);
    assert!(d.world.away() > 200, "{}", d.world.away());
    same_whole("a new session after the load", &mut c, &mut d);
}

/// What someone outside the simulation holds stays, and what an edit in
/// Play names stays from then on.
#[test]
fn an_edit_in_play_finds_the_object_and_keeps_it() {
    let doc = hard_map();
    let mut p = Play::on_disk(&doc, &options(|_| {}));
    p.calm();
    let light = |p: &Play, n: &str| {
        let r = p.world.things.names.iter().position(|x| **x == *n).unwrap();
        (r, ObjectRef::Thing(p.world.things.handle(r)))
    };
    // (Far from the player, and from where the portal beside them leads.)
    let ((r, held), (s, _)) = (light(&p, "l45"), light(&p, "l50"));
    assert!(p.world.things.is_away(r) && p.world.things.is_away(s));
    p.session.hold(&mut p.world, &[held]);
    p.calm();
    assert!(!p.world.things.is_away(r) && p.world.things.is_away(s));
    // An edit aims a clock at the other.
    p.session.whole_world(&mut p.world);
    assert_eq!(p.world.away(), 0);
    let (_, clock) = light(&p, "Far_Clock");
    let log = p.session.write_log_mut();
    log.write_keys(&mut p.world, clock, &["note"], false, |m| {
        m.insert("note", Value::Str("l50".into()));
    });
    p.session.hold(&mut p.world, &[]);
    p.calm();
    assert!(p.world.things.is_away(r) && !p.world.things.is_away(s));
}
