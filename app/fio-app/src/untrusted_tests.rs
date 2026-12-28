//! Maps and games from strangers: what they name and run reaches no file but
//! the project's, changes nothing of the user's for good, and leaves the
//! user able to stop them.

use crate::loading::Source;
use crate::{headless_app, App};
use fio_editor::Editor;
use fio_sim::io_host::LevelChange;
use std::path::PathBuf;

const MAP: &str = r#"{"brushes": [{"id": "floor", "name": "floor", "pos": [0, -32, 0], "size": [2048, 64, 2048]}],
  "things": [{"type": "playerstart", "pos": [0, 40, 0], "properties": {"name": "start", "id": "s"}},
             {"type": "light", "pos": [0, 100, 0], "properties": {"name": "lamp", "id": "t-lamp"}}]}"#;

/// `<temp>/project` with a map open, and files of the user's beside it.
fn app(tag: &str) -> (App, PathBuf) {
    let dir = std::env::temp_dir().join(format!("fio-untrusted-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let root = dir.join("project");
    std::fs::create_dir_all(root.join("maps")).unwrap();
    std::fs::create_dir_all(root.join("cutscenes")).unwrap();
    std::fs::write(root.join("maps/one.json"), MAP).unwrap();
    std::fs::write(dir.join("mine.json"), MAP).unwrap();
    std::fs::write(dir.join("scene.json"), r#"{"camera": [], "name": "mine"}"#).unwrap();
    image::RgbaImage::from_pixel(8, 4, image::Rgba([9, 9, 9, 255]))
        .save(dir.join("mine.png"))
        .unwrap();
    let ed = Editor::open(
        root.join("maps/one.json"),
        fio_editor::default_registry(None),
        crate::new_context(),
    )
    .unwrap();
    (headless_app(ed, root), dir)
}

fn said(a: &App) -> String {
    a.ui.console
        .entries()
        .iter()
        .map(|e| e.plain())
        .collect::<Vec<_>>()
        .join("\n")
}

/// What the map's logic, or a game's code, runs.
fn from_map(a: &mut App, lines: impl IntoIterator<Item = String>) {
    a.session
        .as_mut()
        .unwrap()
        .gameplay
        .state
        .console_commands
        .extend(lines);
    a.run_map_commands();
}

#[test]
fn a_level_changer_leads_to_no_file_outside_the_project() {
    let (mut a, dir) = app("level");
    let whole = dir.join("mine.json");
    let whole = whole.to_str().unwrap();
    a.toggle_play();
    for map in [
        "../mine.json",
        "maps/../../mine.json",
        whole,
        "\\\\server\\share\\mine.json",
        "//server/share/mine.json",
    ] {
        let Source::File(p) = a.find_map(map) else {
            panic!("{map}")
        };
        assert!(!p.is_file(), "{map}");
        let change = LevelChange {
            target_map: Some(map.into()),
            destination_spawn: String::new(),
            generate: false,
            generator_params: None,
        };
        a.follow_level_change(change);
        assert!(
            a.ed.path.as_ref().unwrap().ends_with("maps/one.json"),
            "{map}"
        );
        assert!(a.session.is_some());
    }
    for map in [
        "../mine",
        "../../mine.json",
        whole,
        "\\\\server\\share\\mine",
    ] {
        from_map(&mut a, [format!("map {map}")]);
        assert!(
            a.ed.path.as_ref().unwrap().ends_with("maps/one.json"),
            "{map}"
        );
    }
    assert!(
        said(&a).contains("is outside the maps folder"),
        "{}",
        said(&a)
    );
    // Naming one in the form does not read it either.
    assert!(fio_app::forms::start_names(&a.root, "../../mine.json").is_empty());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn pictures_and_cutscenes_come_from_the_project_and_the_console_says_so() {
    let (mut a, dir) = app("pictures");
    for name in [
        "../mine.png",
        dir.join("mine.png").to_str().unwrap(),
        "assets/../../mine.png",
    ] {
        let mut assets = fio_sim::assets::Assets::new(&a.root);
        assert!(
            assets.bytes(name).is_none() && assets.stamp(name).is_none() && !assets.exists(name),
            "{name}"
        );
        assert!(
            a.ui.assets.fresh_index(&a.root).bytes(name).is_none(),
            "{name}"
        );
        let mut skies = fio_app::sky::Panoramas::default();
        skies.set_root(&a.root);
        skies.want(&[name]);
        while skies.loading() {
            std::thread::sleep(std::time::Duration::from_millis(5));
            skies.want(&[name]);
        }
        assert!(skies.get(name).is_none(), "{name}");
    }
    a.drain_missing();
    assert!(
        said(&a)
            .contains("'../mine.png' was not opened: a map may only use the files of its project"),
        "{}",
        said(&a)
    );
    assert!(fio_sim::cutscene::cutscene_file_path(&a.root, "cutscenes/../../scene.json").is_none());
    a.load_cutscene("../scene.json");
    assert!(a.ui.cutscene.data.camera.is_empty());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_maps_commands_leave_the_settings_as_they_are() {
    let (mut a, dir) = app("settings");
    a.toggle_play();
    let before = a.ui.settings.read_text();
    let numbers = |a: &App| (a.ui.settings.parallax, a.ui.settings.lod_bias);
    let had = numbers(&a);
    // Every command a map may run, with arguments that suit some of them.
    let mut lines = Vec::new();
    for c in fio_logic::commands::MAP_MAY {
        if matches!(
            *c,
            "map"
                | "load"
                | "loadgame"
                | "quickload"
                | "ql"
                | "save"
                | "savegame"
                | "quicksave"
                | "qs"
        ) {
            continue;
        }
        lines.extend(
            [
                "",
                " 1",
                " 0.5",
                " off",
                " 3 3 3",
                " lamp",
                " lamp hidden true",
            ]
            .map(|v| format!("{c}{v}")),
        );
    }
    for part in lines.chunks(20) {
        from_map(&mut a, part.iter().cloned());
        while !a
            .session
            .as_ref()
            .unwrap()
            .gameplay
            .state
            .console_commands
            .is_empty()
        {
            a.run_map_commands();
        }
    }
    assert_eq!(a.ui.settings.read_text(), before);
    assert_eq!(numbers(&a), had);
    // The user's own word is kept.
    a.console_submit("r_parallax 0.5");
    assert_ne!(a.ui.settings.read_text(), before);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn what_a_map_queued_ends_with_its_play() {
    let (mut a, dir) = app("ends");
    let authored = fio_json::dumps_compact(&a.ed.level_data());
    a.toggle_play();
    a.session
        .as_mut()
        .unwrap()
        .gameplay
        .state
        .console_commands
        .extend(["delete lamp".to_string(), "setprop start name x".into()]);
    a.toggle_play();
    a.run_map_commands();
    assert_eq!(fio_json::dumps_compact(&a.ed.level_data()), authored);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A flood of commands is run over several frames, in order, and none twice.
#[test]
fn a_flood_of_commands_leaves_the_user_their_frames() {
    let (mut a, dir) = app("flood");
    a.toggle_play();
    let (mut frames, mut longest) = (0, 0.0f64);
    a.session
        .as_mut()
        .unwrap()
        .gameplay
        .state
        .console_commands
        .extend((0..4000).map(|_| "clone lamp".to_string()));
    while !a
        .session
        .as_ref()
        .unwrap()
        .gameplay
        .state
        .console_commands
        .is_empty()
    {
        let t = std::time::Instant::now();
        a.run_map_commands();
        longest = longest.max(t.elapsed().as_secs_f64());
        frames += 1;
    }
    assert_eq!(a.ed.world.things.len(), 4002);
    assert!(
        frames > 1 && longest < 1.0,
        "{frames} frames, the longest {longest} s"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A map's slots are plain files of its own, few of them waiting.
#[test]
fn a_maps_saves_are_plain_files_and_do_not_pile_up() {
    let (mut a, dir) = app("saves");
    a.toggle_play();
    from_map(
        &mut a,
        [
            "save a:b".to_string(),
            "save CON".into(),
            "save ../../x?y".into(),
        ],
    );
    a.poll_saves(true);
    let mut names: Vec<_> = std::fs::read_dir(a.root.join("saves"))
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    assert_eq!(
        names,
        ["CON", "a_b", "x_y"].map(|n| format!("{}{n}.fiosave", a.map_prefix()))
    );
    for _ in 0..200 {
        a.console_command("save again", true);
    }
    assert!(a.saves.waiting() <= 32);
    a.poll_saves(true);
    assert!(!dir.join("x").exists());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// (The fault is none a map can cause: the bodies are spoilt by hand.)
#[test]
fn a_fault_in_play_ends_the_play_and_the_users_map_is_back() {
    for command in [true, false] {
        let (_, dir) = app("fault");
        let root = dir.join("project");
        let drum = r#"{"type": "prop_physics", "pos": [0, 200, 90], "properties": {"name": "drum", "id": "t-drum", "render_mode": "model", "model_path": "assets/models/Oil_Drum.obj", "physics_enabled": true, "no_collision": false, "mass": 20.0, "gravity": true}}, "#;
        std::fs::write(
            root.join("maps/two.json"),
            MAP.replace(
                r#"{"type": "light""#,
                &format!(r#"{drum}{{"type": "light""#),
            ),
        )
        .unwrap();
        let ed = Editor::open(
            root.join("maps/two.json"),
            fio_editor::default_registry(None),
            crate::new_context(),
        )
        .unwrap();
        let mut a = headless_app(ed, root);
        let lamp = |a: &App| {
            a.ed.world
                .things
                .props
                .iter()
                .find(|p| p.get("name").and_then(|n| n.as_str()) == Some("lamp"))
                .map(fio_json::Map::len)
        };
        let authored = lamp(&a);
        assert!(authored.is_some());
        a.toggle_play();
        a.play_frame(1.0 / 30.0);
        let s = a.session.as_mut().unwrap();
        assert!(!s.props.soma.tier.is_empty());
        if !command {
            s.props.soma.mass.clear();
            s.props.soma.tier.clear();
            s.props.soma.friction.clear();
            s.props.soma.solid.clear();
        }
        if command {
            a.play_failed("the map's command 'x'", &"why");
        } else {
            for _ in 0..3 {
                a.play_frame(1.0 / 30.0);
            }
        }
        assert!(!a.playing(), "{command}");
        assert!(said(&a).contains("Play stopped: "), "{}", said(&a));
        assert_eq!(lamp(&a), authored);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

/// Values that no map should have.
const ODD: [&str; 36] = [
    "",
    "0",
    "-1",
    "1",
    "nan",
    "inf",
    "-inf",
    "1e308",
    "-1e308",
    "1e-320",
    "9223372036854775807",
    "-9223372036854775808",
    "1e39",
    "2147483648",
    "4294967296",
    "true",
    "false",
    "[]",
    "{}",
    "null",
    "[1]",
    "[1,2,3]",
    "[nan,nan,nan]",
    "[1e308,1e308,1e308]",
    "[-1,-1,-1]",
    "0 0 0",
    "1e300 1e300 1e300",
    "nan nan nan",
    "\u{0}",
    "é漢🙂",
    "../../x.png",
    "\"",
    "x=y",
    "!player",
    "[[[[]]]]",
    "0.0000001",
];

/// A game that asks everything it can, with anything: what the sandbox hands
/// on to the simulation, without the sandbox.
struct Anything {
    rng: u64,
    ids: Vec<String>,
}

impl Anything {
    fn any(&mut self, n: usize) -> usize {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        (self.rng % n as u64) as usize
    }
    fn odd(&mut self) -> &'static str {
        ODD[self.any(ODD.len())]
    }
    fn who(&mut self) -> String {
        match self.any(12) {
            0 => self.odd().into(),
            1 => "!player".into(),
            2 => "!player9".into(),
            _ if self.ids.is_empty() => String::new(),
            _ => {
                let i = self.any(self.ids.len());
                self.ids[i].clone()
            }
        }
    }
    // (The sandbox takes no number past 1e9, and none that is not one.)
    fn number(&mut self) -> f64 {
        [0.0, -0.0, 1.0, -1.0, 1e-300, 1e9, -1e9, 300.0, 63.999, 0.5][self.any(10)]
    }
}

impl fio_game::Game for Anything {
    fn start(&mut self, _: &mut dyn fio_game::Host) {}
    fn tick(&mut self, host: &mut dyn fio_game::Host, _: f64) {
        self.ids = host.find("");
        let registry = crate::props_ui::io_registry();
        for _ in 0..40 {
            let (who, odd) = (self.who(), self.odd());
            let keys = [
                "pos",
                "size",
                "rotation",
                "hidden",
                "scale",
                "mass",
                "health",
                "model_path",
                "texture",
                "color",
                "io_connections",
                "type",
                "_x",
                "intensity",
                "speed",
                "radius",
                "state",
                "name",
                "disabled",
                "gravity",
                "triggers",
            ];
            let key = keys[self.any(keys.len())];
            match self.any(12) {
                0 => drop(host.position(&who)),
                1 => drop(host.property(&who, key)),
                2 | 3 => drop(host.set_property(&who, key, odd)),
                4 => {
                    let about = [
                        "distance:",
                        "nearest:",
                        "prop:",
                        "sees:",
                        "count:",
                        "health",
                        "speed",
                        "holding",
                        "x",
                        "",
                    ][self.any(10)];
                    let of = if self.any(2) == 0 {
                        self.who()
                    } else {
                        odd.into()
                    };
                    drop(host.value(&who, &format!("{about}{of}")));
                }
                5 | 6 => {
                    let kind = [
                        "monster",
                        "door",
                        "light",
                        "prop_physics",
                        "speaker",
                        "logic_timer",
                        "spawner",
                        "player",
                        "particle_emitter",
                    ][self.any(9)];
                    let names = registry.get_input_names(kind);
                    if !names.is_empty() {
                        host.input(&who, &names[self.any(names.len())], odd);
                    }
                }
                7 => {
                    let (x, z, speed) = (self.number(), self.number(), self.number());
                    host.walk(&who, x, z, speed);
                }
                8 => {
                    let mut at = || std::array::from_fn(|_| self.number());
                    let (from, to) = (at(), at());
                    host.ray(from, to, &who);
                }
                9 => {
                    let (from, to) = ([who, self.who()], self.ids.clone());
                    let (radius, sight) = (self.number(), self.any(2) == 0);
                    // (More than `NEAR_LINES` the sandbox refuses: it could not be paid for.)
                    if !sight
                        || to.len() as f64 * (1.0 + radius / 1024.0)
                            <= fio_game::limits::NEAR_LINES as f64
                    {
                        host.near(&from, &to, radius, 64, sight);
                    }
                }
                10 => host.listen(&who, ["OnTick", "", "OnDeath", "OnTrigger"][self.any(4)]),
                _ => {
                    host.log(odd);
                    host.random();
                    host.time();
                }
            }
        }
    }
    fn event(&mut self, _: &mut dyn fio_game::Host, _: &fio_game::Event) {}
    fn before_hit(&mut self, _: &fio_game::Hit) -> f64 {
        self.number()
    }
    fn minds_hits(&self) -> bool {
        true
    }
    fn save(&mut self) -> Vec<u8> {
        vec![0; 9]
    }
    fn load(&mut self, _: &mut dyn fio_game::Host, _: &[u8]) {}
    fn take_fault(&mut self) -> Option<String> {
        None
    }
    fn running(&self) -> bool {
        true
    }
}

/// Ends the test run, naming the command, when one takes longer than the
/// time it has: an endless walk cannot be caught as a panic is.
struct Watchdog(std::sync::Arc<std::sync::Mutex<Option<(std::time::Instant, String)>>>);

impl Watchdog {
    fn new() -> Self {
        let now: std::sync::Arc<std::sync::Mutex<Option<(std::time::Instant, String)>>> =
            Default::default();
        let (seen, secs) = (
            std::sync::Arc::downgrade(&now),
            env_or("FIO_FUZZ_SECONDS", 60),
        );
        std::thread::spawn(move || {
            while let Some(now) = seen.upgrade() {
                if let Some((_, line)) = now
                    .lock()
                    .unwrap()
                    .as_ref()
                    .filter(|(at, _)| at.elapsed().as_secs() >= secs)
                {
                    eprintln!("ENDLESS (over {secs} s): {line}");
                    std::process::abort();
                }
                drop(now);
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
        });
        Self(now)
    }
    fn on(&self, line: String) {
        *self.0.lock().unwrap() = Some((std::time::Instant::now(), line));
    }
    fn off(&self) {
        *self.0.lock().unwrap() = None;
    }
}

fn env_or(key: &str, or: u64) -> u64 {
    std::env::var(key)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(or)
}

/// One command and the frame after it. `false`: it panicked. `#n` in the
/// line is the nth object of the map as it is then: what Play makes has a
/// UUID that is another in every run.
fn command_and_frame(a: &mut App, line: &str) -> bool {
    let w = &a.ed.world;
    let named = |word: &str| {
        let n = word.strip_prefix('#')?.parse::<usize>().ok()?
            % (w.brushes.len() + w.things.len()).max(1);
        Some(
            w.brushes
                .ids
                .get(n)
                .or_else(|| w.things.ids.get(n - w.brushes.len()))?
                .to_string(),
        )
    };
    let line = &line
        .split(' ')
        .map(|word| named(word).unwrap_or_else(|| word.into()))
        .collect::<Vec<_>>()
        .join(" ");
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        a.console_command(line, true);
        a.play_frame(1.0 / 60.0);
    }))
    .is_ok()
}

/// The fewest of `lines` after which the same thing happens (`fails` runs
/// them from a new start): halves, quarters, ... left out while it does.
fn fewest(mut lines: Vec<String>, fails: impl Fn(&[String]) -> bool) -> Vec<String> {
    if !fails(&lines) {
        lines.insert(0, "(does not happen again from a new start)".into());
        return lines;
    }
    let mut size = lines.len().div_ceil(2);
    loop {
        let mut at = 0;
        while at < lines.len() {
            let mut less = lines.clone();
            less.drain(at..(at + size).min(lines.len()));
            if fails(&less) {
                lines = less
            } else {
                at += size
            }
        }
        if size == 1 {
            return lines;
        }
        size = size.div_ceil(2);
    }
}

/// Places that are no place, by every way in: the command, a list a game
/// writes and a brush's property. Refused, or at the world's edge, and Play goes on.
#[test]
fn nothing_is_put_out_of_the_world() {
    use fio_world::reach::in_world;
    let (mut a, dir) = app("reach");
    a.toggle_play();
    a.play_frame(1.0 / 60.0);
    let ends = |a: &App| {
        let s = a.session.as_ref().expect("Play goes on");
        assert!(
            s.players.iter().all(|p| in_world(p.pos())),
            "{:?}",
            s.players.body.pos
        );
        let w = &a.ed.world;
        assert!(w
            .things
            .pos
            .iter()
            .chain(&w.brushes.pos)
            .all(|p| in_world(p.to_array())));
        assert!(w
            .brushes
            .records
            .iter()
            .all(|r| r.get("pos").and_then(|p| p.as_vec3()).is_none_or(in_world)));
    };
    let things = a.ed.world.things.len();
    for far in ["1e300 1e300 1e300", "0 -1e8 0", "0 0 10000001"] {
        for c in [
            "setpos",
            "teleport lamp",
            "setpos lamp",
            "setpos !player",
            "clone lamp",
            "respawn !player",
            "push !player",
            "push lamp",
        ] {
            let before = a.session.as_ref().unwrap().players.body.pos;
            a.console_command(&format!("{c} {far}"), true);
            if !c.starts_with("push") {
                assert_eq!(
                    a.session.as_ref().unwrap().players.body.pos,
                    before,
                    "{c} {far}"
                );
            }
            for _ in 0..3 {
                a.play_frame(1.0 / 60.0);
            }
            ends(&a);
        }
    }
    assert_eq!(a.ed.world.things.len(), things, "no clone was made there");
    // Moved behind every command's back, a player is back where it was.
    for v in [f32::NAN, f32::INFINITY, 2e7] {
        let was = a.session.as_ref().unwrap().players.body.pos;
        a.session.as_mut().unwrap().players.body.pos.x = v;
        a.play_frame(1.0 / 60.0);
        ends(&a);
        assert!((a.session.as_ref().unwrap().players.body.pos - was).length() < 100.0);
        a.session.as_mut().unwrap().players.body.velocity.x = v * 1e30;
        a.play_frame(1.0 / 60.0);
        ends(&a);
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// (`portal_views::rows_of`: the partner's row was counted as if the
/// deleted one's were there.)
#[test]
fn a_portal_deleted_while_paused_leaves_the_others_drawn() {
    let project = fio_sim::assets::default_project_root();
    let doc = fio_json::parse_bytes(&std::fs::read(project.join("maps/Portal_Test.json")).unwrap())
        .unwrap();
    for first in [false, true] {
        let ed = Editor::load_doc(
            &doc,
            fio_editor::default_registry(Some(&project)),
            fio_entities::EntityContext::deterministic(),
            || "2026-01-01T00:00:00".into(),
        )
        .unwrap();
        let mut a = headless_app(ed, project.clone());
        a.ui.settings.path =
            std::env::temp_dir().join(format!("fio-untrusted-portal-{}.ini", std::process::id()));
        a.toggle_play();
        a.play_frame(1.0 / 60.0);
        a.console_command("pause", true);
        let partners = |a: &App| {
            let (w, portals) = (
                &a.ed.world,
                &a.session.as_ref().expect("Play goes on").portals,
            );
            let mut rows = Vec::new();
            fio_app::portal_views::rows_of(w, portals, None, &mut Vec::new(), &mut rows);
            for r in &rows {
                fio_app::portal_views::eyes(&rows, r.pos);
            }
            let there: Vec<_> = portals
                .rows
                .iter()
                .filter(|r| w.things.row(r.handle).is_some())
                .map(|r| r.handle)
                .collect();
            assert_eq!(there.len(), rows.len());
            there
                .iter()
                .zip(&rows)
                .map(|(h, r)| (*h, r.target.map(|t| there[t])))
                .collect::<Vec<_>>()
        };
        let before = partners(&a);
        assert!(before.iter().any(|p| p.1.is_some()));
        let gone = if first {
            before[0].0
        } else {
            before.iter().rev().find(|p| p.1.is_some()).unwrap().0
        };
        let id = a.ed.world.things.ids[a.ed.world.things.row(gone).unwrap()].to_string();
        a.console_command(&format!("delete {id}"), true);
        let mut left: Vec<_> = before.into_iter().filter(|p| p.0 != gone).collect();
        left.iter_mut()
            .filter(|p| p.1 == Some(gone))
            .for_each(|p| p.1 = None);
        assert_eq!(partners(&a), left);
        a.play_frame(1.0 / 60.0);
        partners(&a);
    }
}

/// Every command, property and input a map may use, with values no map
/// should have, on maps of every kind of thing: nothing panics.
fn fuzz(
    maps: &[&str],
    rounds: usize,
    seed: u64,
    code: bool,
) -> std::collections::BTreeMap<String, String> {
    use std::sync::{Arc, Mutex};
    let mut rng = seed;
    let mut any = move |n: usize| {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        (rng % n as u64) as usize
    };
    let project = fio_sim::assets::default_project_root();
    let mut faults = std::collections::BTreeMap::new();
    let at = Arc::new(Mutex::new(String::new()));
    let hook = std::panic::take_hook();
    let seen = at.clone();
    std::panic::set_hook(Box::new(move |i| {
        *seen.lock().unwrap() = i.to_string().replace('\n', " ")
    }));
    let dog = Watchdog::new();
    // (Slow: only when asked for, to find what led to a fault.)
    let shorten = env_or("FIO_FUZZ_SHORTEN", 0) != 0;
    for name in maps {
        let doc = fio_json::parse_bytes(
            &fio_format::pack_maps::read(&project.join("maps").join(name)).unwrap(),
        )
        .unwrap();
        let fresh = || {
            let ed = Editor::load_doc(
                &doc,
                fio_editor::default_registry(Some(&project)),
                fio_entities::EntityContext::deterministic(),
                || "2026-01-01T00:00:00".into(),
            )
            .unwrap();
            let mut a = headless_app(ed, project.clone());
            // (A Level Changer notes the map among the recent files.)
            a.ui.settings.path =
                std::env::temp_dir().join(format!("fio-untrusted-{}.ini", std::process::id()));
            a.toggle_play();
            if let (Some(s), true) = (a.session.as_mut(), code) {
                s.game = Some(Box::new(Anything {
                    rng: seed ^ 0x5555,
                    ids: Vec::new(),
                }));
            }
            a
        };
        let mut a = fresh();
        if a.session.is_none() {
            continue;
        }
        let mut lines: Vec<String> = Vec::new();
        let registry = crate::props_ui::io_registry();
        for _ in 0..rounds {
            let w = &a.ed.world;
            let (b, t) = (w.brushes.len(), w.things.len());
            let n = any(b + t);
            let (record, id) = (
                if n < b {
                    &w.brushes.records[n]
                } else {
                    &w.things.props[n - b]
                },
                format!("#{n}"),
            );
            let keys: Vec<String> = record.keys().map(|k| k.to_string()).collect();
            let kind = if n < b {
                "door".to_string()
            } else {
                w.things.kind[n - b].to_string()
            };
            let odd = ODD[any(ODD.len())];
            let line = match any(4) {
                0 | 1 if !keys.is_empty() => {
                    format!("setprop {id} {} {odd}", keys[any(keys.len())])
                }
                2 => {
                    let inputs = registry.get_input_names(&kind);
                    if inputs.is_empty() {
                        continue;
                    }
                    format!("fire {id} {} {odd}", inputs[any(inputs.len())])
                }
                _ => {
                    let c = fio_logic::commands::MAP_MAY[any(fio_logic::commands::MAP_MAY.len())];
                    if ["map", "load", "save", "quick", "q", "each"]
                        .iter()
                        .any(|p| c.starts_with(p))
                    {
                        continue;
                    }
                    match any(3) {
                        0 => format!("{c} {odd}"),
                        1 => format!("{c} {id} {odd}"),
                        _ => format!("{c} {id} {odd} {}", ODD[any(ODD.len())]),
                    }
                }
            };
            dog.on(format!(
                "{name}, code {code}, seed {seed}, after {} others: {line}",
                lines.len()
            ));
            let bad = !command_and_frame(&mut a, &line);
            dog.off();
            lines.push(line.clone());
            let ended = a.session.is_none();
            if bad || ended {
                let why = at.lock().unwrap().clone();
                if !why.is_empty() {
                    faults
                        .entry(
                            why.split(" at ")
                                .nth(1)
                                .unwrap_or(&why)
                                .chars()
                                .take(4000)
                                .collect(),
                        )
                        .or_insert_with(|| {
                            let place = |why: &str| {
                                why.split(" at ")
                                    .nth(1)
                                    .and_then(|w| w.split(": ").next())
                                    .map(str::to_string)
                            };
                            let kept = if shorten {
                                fewest(std::mem::take(&mut lines), |some| {
                                    let mut b = fresh();
                                    at.lock().unwrap().clear();
                                    some.iter().any(|l| {
                                        !command_and_frame(&mut b, l) || b.session.is_none()
                                    }) && place(&at.lock().unwrap()) == place(&why)
                                })
                            } else {
                                vec![line]
                            };
                            format!("{name}: {}", kept.join("\n      "))
                        });
                }
                at.lock().unwrap().clear();
                lines.clear();
                a = fresh();
            }
        }
    }
    std::panic::set_hook(hook);
    faults
}

#[test]
#[ignore = "long: FIO_FUZZ=rounds, FIO_SEED, FIO_FUZZ_MAP, FIO_FUZZ_SHORTEN=1, FIO_FUZZ_SECONDS"]
fn odd_values_on_shipped_maps_for_long() {
    let (rounds, seed) = (env_or("FIO_FUZZ", 2_000) as usize, env_or("FIO_SEED", 1));
    let only = std::env::var("FIO_FUZZ_MAP").ok();
    let mut maps = vec![
        "Simple_Map_Test.json",
        "Key_Test.json",
        "Glass_Test.json",
        "Spawner_Test.json",
        "Speaker_Test.json",
        "Portal_Test.json",
        "Elevator_Test.json",
        "Email_Terminals_Test.json",
        "Light_Test.json",
        "Fog_Test.json",
        "MonsterTest.json",
        "Terrain_Test_small.json",
    ];
    maps.extend([
        "Office_1970s.json",
        "gravity_test.json",
        "physics_test.json",
        "portal_test_moving.json",
        "gui_screens_test.json",
        "gui_control_test.json",
        "splitflap_test.json",
        "DevTest.json",
        "Reel_To_Reel_Test.json",
        "Topdown_example.json",
        "button_test.json",
        "Angled_Brush_Test.json",
        "Projector_Test.json",
    ]);
    maps.retain(|m| only.as_ref().is_none_or(|o| o == m));
    let mut faults = fuzz(&maps, rounds, seed, false);
    faults.extend(fuzz(&maps, rounds, seed, true));
    for (at, how) in &faults {
        println!("FAULT {at}\n   {how}");
    }
    assert!(faults.is_empty());
}

/// A project with code of its own, as Fio opens it.
fn app_with_code(tag: &str, body: &str) -> (App, PathBuf) {
    let (_, dir) = app(tag);
    let root = dir.join("project");
    std::fs::create_dir_all(root.join("game")).unwrap();
    std::fs::write(
        root.join(fio_game::CODE_PATH),
        wat::parse_str(body).unwrap(),
    )
    .unwrap();
    let ed = Editor::open(
        root.join("maps/one.json"),
        fio_editor::default_registry(None),
        crate::new_context(),
    )
    .unwrap();
    (headless_app(ed, root), dir)
}

/// The whole way, from the file to the console: what only the user may run
/// is refused, and no path leads out.
#[test]
fn a_games_code_reaches_no_file_and_no_setting() {
    let lines = [
        "bind x quit",
        "quit",
        "stop",
        "condump ../mine.txt",
        "vsync off",
        "phys_mode off",
        "r_renderer hd",
        "nonsense",
        "map ../../mine",
        "load ../../mine",
        "save ../../mine",
        "r_parallax 0",
        "r_lodbias 2",
        "sky ../mine.png",
        "setprop lamp texture ../mine.png",
    ];
    let mut data = String::new();
    let mut calls = String::new();
    for (i, l) in lines.iter().enumerate() {
        data += &format!("(data (i32.const {}) \"{l}\")", 1024 + i * 64);
        calls += &format!(
            "(drop (call $command (i32.const {}) (i32.const {})))",
            1024 + i * 64,
            l.len()
        );
    }
    let (mut a, dir) = app_with_code(
        "code",
        &format!(
            r#"(module (import "fio" "command" (func $command (param i32 i32) (result i32)))
                (memory (export "memory") 1) {data}
                (func (export "fio_api") (result i32) (i32.const {}))
                (func (export "fio_tick") (param f64) {calls}))"#,
            fio_game::API_VERSION
        ),
    );
    a.ui.settings.path = dir.join("settings.ini");
    std::fs::write(&a.ui.settings.path, "[Settings]\nx = 1\n").unwrap();
    let before = std::fs::read(&a.ui.settings.path).unwrap();
    let mine = std::fs::read(dir.join("mine.json")).unwrap();
    a.toggle_play();
    for _ in 0..5 {
        a.play_frame(1.0 / 30.0);
        a.drain_missing();
    }
    a.poll_saves(true);
    assert!(a.playing(), "{}", said(&a));
    assert!(
        a.session
            .as_ref()
            .unwrap()
            .game
            .as_ref()
            .is_some_and(|g| g.running()),
        "{}",
        said(&a)
    );
    assert!(
        said(&a).contains("is outside the maps folder"),
        "{}",
        said(&a)
    );
    assert!(a.ed.path.as_ref().unwrap().ends_with("maps/one.json"));
    assert_eq!(std::fs::read(&a.ui.settings.path).unwrap(), before);
    assert_eq!(std::fs::read(dir.join("mine.json")).unwrap(), mine);
    let mut there: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    there.sort();
    assert_eq!(
        there,
        [
            "mine.json",
            "mine.png",
            "project",
            "scene.json",
            "settings.ini"
        ]
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

/// One that never stops asking leaves the user able to press Stop.
#[test]
fn a_games_flood_leaves_the_user_able_to_stop() {
    for (what, line) in [
        ("spawn", "spawn light"),
        ("clone", "clone lamp"),
        ("log", ""),
        ("each", "each light clone 0 0 0"),
        ("save", "save x"),
        ("load", "quickload"),
    ] {
        let (mut a, dir) = app_with_code(
            &format!("flood-{what}"),
            &format!(
                r#"(module (import "fio" "command" (func $command (param i32 i32) (result i32)))
                    (import "fio" "log" (func $log (param i32 i32) (result i32)))
                    (memory (export "memory") 1) (data (i32.const 1024) "{line}")
                    (func (export "fio_api") (result i32) (i32.const {}))
                    (func (export "fio_tick") (param f64) (local $i i32)
                        (loop $l
                            (drop (call $command (i32.const 1024) (i32.const {})))
                            (drop (call $log (i32.const 1024) (i32.const 4000)))
                            (br_if $l (i32.lt_u (local.tee $i (i32.add (local.get $i) (i32.const 1))) (i32.const 900))))))"#,
                fio_game::API_VERSION,
                line.len()
            ),
        );
        a.toggle_play();
        assert!(a.session.as_ref().unwrap().game.is_some(), "{}", said(&a));
        let mut worst = std::time::Duration::ZERO;
        for _ in 0..25 {
            let begun = std::time::Instant::now();
            a.play_frame(1.0 / 60.0);
            worst = worst.max(begun.elapsed());
        }
        let begun = std::time::Instant::now();
        if a.playing() {
            a.toggle_play();
        }
        println!(
            "{what}: a frame at most {worst:?}, stop {:?}, {}",
            begun.elapsed(),
            a.ui.console.entries().len()
        );
        // (Debug code, on a machine that does other things as well.)
        assert!(
            worst.as_secs() < 5 && begun.elapsed().as_secs() < 5,
            "{what}: {worst:?}"
        );
        assert_eq!(a.ed.world.things.len(), 2);
        a.poll_saves(true);
        drop(a);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

/// What an object is, how it is wired and what the engine keeps are not a
/// map's to write by `setprop`; the user may.
#[test]
fn a_maps_setprop_keeps_to_what_a_game_may_write() {
    let (mut a, dir) = app("setprop");
    a.toggle_play();
    let lamp = |a: &App| {
        let row = (0..a.ed.world.things.len())
            .find(|r| *a.ed.world.things.ids[*r] == *"t-lamp")
            .unwrap();
        fio_json::dumps_compact(&fio_json::Value::Object(
            a.ed.world.things.props[row].clone(),
        ))
    };
    let was = lamp(&a);
    for line in [
        "type monster",
        "io_connections []",
        "_kept 1",
        "id x",
        "bw_active false",
    ] {
        from_map(
            &mut a,
            [
                format!("setprop lamp {line}"),
                format!("set t-lamp {line}"),
                format!("each light setprop {line}"),
            ],
        );
        a.console_command(&format!("setprop lamp {line}"), true);
        assert_eq!(lamp(&a), was, "{line}");
    }
    assert!(
        said(&a).contains("'_kept' is not for a map to set"),
        "{}",
        said(&a)
    );
    from_map(&mut a, ["setprop lamp intensity 3".to_string()]);
    assert_ne!(lamp(&a), was);
    a.console_submit("setprop lamp _kept 1");
    assert!(lamp(&a).contains("_kept"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_map_does_not_clear_the_console() {
    let (mut a, dir) = app("clear");
    a.toggle_play();
    a.log("Info", "before");
    from_map(&mut a, ["clear".to_string()]);
    assert!(said(&a).contains("before") && said(&a).contains("'clear' cannot be run by map logic"));
    a.console_submit("clear");
    assert!(!said(&a).contains("before"));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The recent files are those the user opened.
#[test]
fn where_a_map_leads_is_no_recent_file() {
    let (mut a, dir) = app("recent");
    a.ui.settings.path = dir.join("settings.ini");
    std::fs::write(&a.ui.settings.path, "[Settings]\nx = 1\n").unwrap();
    std::fs::write(a.root.join("maps/two.json"), MAP).unwrap();
    std::fs::write(a.root.join("maps/three.json"), MAP).unwrap();
    let before = a.ui.settings.read_text();
    a.toggle_play();
    from_map(&mut a, ["map two".to_string()]);
    assert!(a.ed.path.as_ref().unwrap().ends_with("two.json"));
    let change = LevelChange {
        target_map: Some("maps/three.json".into()),
        destination_spawn: String::new(),
        generate: false,
        generator_params: None,
    };
    a.follow_level_change(change);
    assert!(a.ed.path.as_ref().unwrap().ends_with("three.json"));
    assert_eq!(a.ui.settings.read_text(), before);
    a.console_submit("map two");
    assert!(a.ui.settings.read_text().contains("two.json"));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// How the user has the view set, as `r_list` and its like would say.
fn view(a: &App) -> String {
    let (v, h) = (&a.ui.view_distance, &a.play_hud.look);
    let look = (
        h.style,
        h.font,
        h.opacity,
        h.fade,
        h.show_fps,
        h.runtime_visible,
    );
    let scene = (
        a.scene.water_cheap,
        a.scene.no_reflections,
        a.scene.radiosity(),
        a.scene.placed.fade,
        a.scene.picture,
    );
    let ui = (a.ui.display, a.ui.display_before, a.ui.camera_mode);
    format!(
        "{v:?} {look:?} {scene:?} {ui:?} {} {:?}",
        a.tools.sounds, a.collision.vis
    )
}

const VIEW: [&str; 21] = [
    "r_viewdistance 900",
    "r_distancefog off",
    "r_fogstart 10",
    "r_fogend 200",
    "r_fogdensity 3",
    "r_fogcolor 1 0 0",
    "ambient 0.9",
    "r_brightness 2",
    "r_contrast 2",
    "r_exposure 2",
    "wireframe on",
    "waterquality",
    "reflections off",
    "radiosity 2",
    "decalfade 300",
    "debugsounds on",
    "showcollision all",
    "hudstyle 2",
    "hudopacity 20",
    "hudfade",
    "fps",
];

/// What a map sets of the view is for its Play; what the user sets stays.
#[test]
fn a_maps_view_settings_end_with_its_play() {
    let (mut a, dir) = app("view");
    // (Play begins with the HUD as the settings have it.)
    a.toggle_play();
    let (before, had) = (view(&a), a.ui.view_distance.clone());
    from_map(
        &mut a,
        VIEW.iter().map(|l| l.to_string()).chain(["cam 2 0".into()]),
    );
    from_map(
        &mut a,
        ["r_fogcolor 0 1 0".to_string(), "r_viewdistance 700".into()],
    );
    let set = view(&a);
    assert_ne!(set, before);
    // On another level of it they are as it set them.
    std::fs::write(a.root.join("maps/two.json"), MAP).unwrap();
    let fog = a.ui.view_distance.clone();
    from_map(&mut a, ["map two".to_string()]);
    assert!(a.playing() && a.ed.path.as_ref().unwrap().ends_with("two.json"));
    assert_eq!(a.ui.view_distance, fog);
    a.toggle_play();
    assert_eq!(view(&a), before);
    // The user's own word, before the map's and after it.
    a.toggle_play();
    a.console_submit("r_fogstart 50");
    from_map(
        &mut a,
        [
            "r_fogstart 10".to_string(),
            "r_fogend 200".into(),
            "r_viewdistance 900".into(),
        ],
    );
    a.console_submit("r_fogend 600");
    a.toggle_play();
    let v = &a.ui.view_distance;
    assert_eq!(
        (v.fog_start(), v.fog_end(), v.distance()),
        (Some(50.0), Some(600.0), had.distance())
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Links a stranger packed in their assets lead no reader out, and no list
/// has what is behind them.
#[cfg(unix)]
#[test]
fn assets_that_are_links_out_of_the_project_are_not_there() {
    use std::os::unix::fs::symlink;
    let (mut a, dir) = app("links");
    let textures = a.root.join("assets/textures");
    std::fs::create_dir_all(&textures).unwrap();
    std::fs::create_dir_all(a.root.join("assets/sounds")).unwrap();
    std::fs::create_dir_all(dir.join("own")).unwrap();
    std::fs::copy(dir.join("mine.png"), dir.join("own/deep.png")).unwrap();
    std::fs::copy(dir.join("mine.png"), textures.join("real.png")).unwrap();
    std::fs::write(dir.join("own/a.wav"), "RIFF").unwrap();
    symlink("../../../mine.png", textures.join("out.png")).unwrap();
    symlink("../../../own", textures.join("own")).unwrap();
    symlink("../../../own/a.wav", a.root.join("assets/sounds/a.wav")).unwrap();
    symlink("../../scene.json", a.root.join("cutscenes/scene.json")).unwrap();
    // Round and round, twice over.
    for name in ["round", "again"] {
        symlink(".", textures.join(name)).unwrap();
    }
    let index = a.ui.assets.fresh_index(&a.root);
    let mut assets = fio_sim::assets::Assets::new(&a.root);
    assert!(
        index.bytes("assets/textures/real.png").is_some()
            && assets.exists("assets/textures/real.png")
    );
    for out in ["assets/textures/out.png", "assets/textures/own/deep.png"] {
        assert!(
            index.bytes(out).is_none() && !index.exists(out) && assets.bytes(out).is_none(),
            "{out}"
        );
    }
    let names = |all: Vec<String>| {
        all.iter()
            .filter(|n| n.contains("deep") || n.contains("own"))
            .count()
    };
    for loose in [true, false] {
        assert_eq!(
            names(fio_app::asset_browser::files_under(
                &index,
                "assets/textures",
                &["png", ".png"],
                loose
            )),
            0
        );
    }
    assert_eq!(
        fio_app::forms::asset_files(&a.root, "assets/textures", &["png"]),
        ["assets/textures/real.png"]
    );
    assert!(fio_sim::cutscene::cutscene_file_path(&a.root, "cutscenes/scene.json").is_none());
    a.audio.view.library.get("a.wav");
    assert!(a.audio.view.library.get("assets/sounds/a.wav").is_none());
    a.drain_missing();
    assert!(
        said(&a).contains("'assets/textures/out.png' was not opened"),
        "{}",
        said(&a)
    );
    std::fs::remove_dir_all(&dir).unwrap();
}
