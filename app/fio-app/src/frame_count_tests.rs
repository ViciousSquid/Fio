//! What a frame looks at, by stage, counted (`fio_prof::tally`): on the
//! office map and on the same map with a second office far off, in the
//! editor and in Play. No stage may look at more for the second one
//! (ARCHITECTURE.md, "No reaching back"): neither while nothing changes, nor
//! while the camera or one thing near it moves. [`UNMENDED`] is what still
//! does, each within a limit, and may only shrink.

use crate::gfx::{Camera, Gfx, ViewJob};
use crate::{headless_app, App};
use fio_editor::Editor;
use fio_json::Value;
use fio_math::DVec3;
use fio_prof::tally::{self, Looked};
use fio_world::Handle;
use std::collections::{BTreeMap, HashMap};

/// A stage that looks at more on the larger map.
struct Stays {
    stage: &'static str,
    /// The frames it is of (`""`: any).
    of: &'static str,
    /// The most it may look at in one there, rows, records and lookups
    /// together.
    most: u64,
    /// What it goes over, and why that is still so. The costs are in
    /// DATA_LAYOUT.md, "In a frame".
    why: &'static str,
}

/// They can only shrink: one that looks at more than its limit fails the
/// test, and so does one listed here that no longer grows.
const UNMENDED: &[Stays] = &[
    Stays {
        stage: "effects",
        of: "",
        most: 14,
        why: "every Effect's row, those parked too: 0.08 us for 5, and no shipped map has more",
    },
    Stays {
        stage: "portals",
        of: "Play",
        most: 18,
        why: "every portal of the simulation's list, a dense row: no shipped map has more than a pair",
    },
    Stays {
        stage: "sprites",
        of: "editor",
        most: 1560,
        why: "placed and sorted again when the eye moves, those far off too; and the lit pick-ups near each fire that flickers",
    },
    Stays {
        stage: "2D wireframes",
        of: "editor",
        most: 18200,
        why: "every prop drawn as its model's wireframe is placed and sorted again when one moves (Marks2D::sync): the dearest left",
    },
    Stays {
        stage: "marks",
        of: "a light moves",
        most: 80,
        why: "the links of what moved, and that of its copy, which is wired to it by name",
    },
    Stays {
        stage: "aids",
        of: "a light moves",
        most: 250,
        why: "the 3D view's lines are one buffer, made again when an end of one moves",
    },
];

/// How far the second office is from the first.
const APART: f64 = 40_000.0;

/// What the office has none of, by its PlayerStart: a stage with nothing to
/// go over shows nothing. (The portals and the mirror are too far off to be
/// looked through: that would be more views, each drawn like the first.)
const FITTINGS: &str = r#"{"brushes": [
    {"id": "f-glass", "pos": [40, 96, -500], "size": [64, 64, 4], "shader": "Glass"},
    {"id": "f-water", "pos": [140, 60, -500], "size": [64, 16, 64], "is_water": true},
    {"id": "f-fog", "pos": [240, 96, -500], "size": [64, 64, 64], "is_fog": true},
    {"id": "f-mirror", "pos": [-200, 96, -500], "size": [64, 64, 4], "textures": {"south": "tools/mirror.jpg"}, "mirror_fade_distance": 64},
    {"id": "f-glow", "pos": [440, 96, -500], "size": [16, 16, 16], "emissive": true}
], "things": [
    {"type": "effect", "pos": [0, 96, -400], "properties": {"id": "f-fire", "name": "f-fire", "effect_type": "FIRE"}},
    {"type": "monster", "pos": [80, 96, -420], "properties": {"id": "f-m", "name": "f-m", "monster_type": "human", "non_hostile": true}},
    {"type": "prop", "pos": [60, 96, -400], "properties": {"id": "f-gun", "name": "f-gun", "render_mode": "billboard", "sprite_path": "assets/sprites/pickup.png", "collect_enabled": true, "collect_type": "weapon", "collect_item": "gun1", "collect_lit": true}},
    {"type": "decal", "pos": [20, 96, -400], "properties": {"id": "f-decal", "name": "f-decal"}},
    {"type": "portal", "pos": [-60, 96, -400], "properties": {"id": "f-a", "name": "f-a", "portal_target": "f-b", "active": true, "fade_distance": 64}},
    {"type": "portal", "pos": [-160, 96, -400], "properties": {"id": "f-b", "name": "f-b", "portal_target": "f-a", "active": true, "fade_distance": 64}},
    {"type": "reflectionprobe", "pos": [120, 96, -400], "properties": {"id": "f-probe", "name": "f-probe", "radius": 256}}
]}"#;

fn office() -> Value {
    let root = fio_sim::assets::default_project_root();
    let bytes = fio_format::pack_maps::read(&root.join("maps/Office_1970s.json")).unwrap();
    let mut doc = fio_json::parse_bytes(&bytes).unwrap();
    let more = fio_json::parse(FITTINGS).unwrap();
    for list in ["brushes", "things"] {
        let mut all = doc.get(list).unwrap().as_array().unwrap().to_vec();
        all.extend_from_slice(more.get(list).unwrap().as_array().unwrap());
        doc.as_object_mut().unwrap().insert(list, Value::Array(all));
    }
    doc
}

/// `v` with every name and id of the map another one.
fn renamed(v: &Value, names: &HashMap<String, String>) -> Value {
    match v {
        Value::Str(s) => Value::Str(names.get(s).cloned().unwrap_or_else(|| s.clone())),
        Value::Array(a) => Value::Array(a.iter().map(|v| renamed(v, names)).collect()),
        Value::Object(m) => {
            let mut out = m.clone();
            for (k, v) in m.iter() {
                out.insert(k, renamed(v, names));
            }
            Value::Object(out)
        }
        v => v.clone(),
    }
}

fn kind(thing: &Value) -> &str {
    thing.get("type").and_then(Value::as_str).unwrap_or("")
}

/// The map with all of it again, [`APART`] along z, but for what a map has
/// one of.
fn doubled(mut doc: Value) -> Value {
    let lists = ["brushes", "things"];
    let mut names = HashMap::new();
    for rec in lists
        .iter()
        .flat_map(|l| doc.get(l).unwrap().as_array().unwrap())
    {
        for of in [Some(rec), rec.get("properties")].into_iter().flatten() {
            for key in ["id", "name"] {
                if let Some(s) = of.get(key).and_then(Value::as_str) {
                    names.insert(s.to_string(), format!("{s}~2"));
                }
            }
        }
    }
    for list in lists {
        let mut all = doc.get(list).unwrap().as_array().unwrap().to_vec();
        let one = ["playerstart", "bigworldsettings"];
        let more: Vec<Value> = all
            .iter()
            .filter(|r| !one.contains(&kind(r)))
            .map(|r| {
                let mut r = renamed(r, &names);
                shift(&mut r);
                r
            })
            .collect();
        all.extend(more);
        doc.as_object_mut().unwrap().insert(list, Value::Array(all));
    }
    doc
}

/// A record moved [`APART`].
fn shift(rec: &mut Value) {
    let rec = rec.as_object_mut().unwrap();
    let mut at: Vec<Value> = rec.get("pos").unwrap().as_array().unwrap().to_vec();
    at[2] = Value::Float(at[2].as_f64().unwrap() + APART);
    rec.insert("pos", Value::Array(at));
    // An angled brush is where its planes are.
    let planes = rec
        .get_mut("geometry")
        .and_then(Value::as_object_mut)
        .and_then(|g| g.get_mut("planes"));
    if let Some(Value::Array(planes)) = planes {
        for p in planes.iter_mut().filter_map(Value::as_object_mut) {
            let n = p
                .get("normal")
                .and_then(Value::as_array)
                .map(|n| n[2].as_f64().unwrap());
            if let (Some(n), Some(d)) = (n, p.get("distance").and_then(Value::as_f64)) {
                p.insert("distance", Value::Float(d + n * APART));
            }
        }
    }
}

fn app(tag: &str, doc: &Value) -> App {
    let root = fio_sim::assets::default_project_root();
    let ed = Editor::load_doc(
        doc,
        fio_editor::default_registry(Some(&root)),
        fio_entities::EntityContext::deterministic(),
        || "2026-01-01T00:00:00".into(),
    )
    .unwrap();
    // (Its settings are read and written apart from the project's.)
    let own = std::env::temp_dir().join(format!("fio-counts-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&own).unwrap();
    let mut a = headless_app(ed, own);
    a.scene.textures = Some(fio_app::textures::Textures::new(&root));
    a.scene.models = Some(fio_app::models::Models::new(&root));
    a.gui_screens = fio_app::gui_screens::GuiScreens::new(&root);
    a.gui_screens.bake_budget = std::time::Duration::MAX;
    a.scene.sky.panoramas.set_root(&root);
    a.root = root;
    let start = fio_sim::session::pick_start(&a.ed.world).expect("a PlayerStart");
    a.cam.pos = start.pos.map(|v| v as f32);
    a
}

/// Two renderers on the display there is. `None`: there is none, and the
/// renderer's side of a frame is not looked at.
fn renderers() -> [Option<Gfx>; 2] {
    #[cfg(target_os = "linux")]
    if std::env::var_os("DISPLAY").is_some() {
        use winit::platform::x11::EventLoopBuilderExtX11;
        let el = winit::event_loop::EventLoop::builder()
            .with_any_thread(true)
            .build()
            .expect("an event loop");
        // (Drawn into their own targets: the windows are never shown.)
        let made = [(); 2].map(|_| {
            let hidden = winit::window::Window::default_attributes().with_visible(false);
            #[allow(deprecated)]
            let window = el.create_window(hidden).expect("a window");
            Some(Gfx::new(std::sync::Arc::new(window)).expect("a renderer"))
        });
        // The windows' display goes with the loop: it stays.
        std::mem::forget(el);
        return made;
    }
    [None, None]
}

/// A frame as `redraw` makes one, its UI left out: the scene brought up to
/// date and drawn.
fn frame(a: &mut App, drawn: bool) {
    if a.playing() {
        // (No time passes: no tick is run.)
        a.play_frame(0.0);
    } else {
        a.sync_scene();
    }
    let cam: Camera = a.play_cam.filter(|_| a.playing()).unwrap_or(a.cam);
    a.sync_view_limit();
    let mut views = vec![ViewJob::D3(cam)];
    if !a.playing() {
        // The editor's three 2D views, on the first office.
        for (idx, kind) in fio_editor::ViewKind::ALL.into_iter().enumerate() {
            let (i, j) = kind.axes();
            let mut v = a.ui.views[idx];
            v.center = [f64::from(cam.pos[i]), f64::from(cam.pos[j])];
            let u = a.view2d_uniform(kind, &v, 1.0);
            views.push(ViewJob::D2 {
                slot: 1 + idx,
                pool: idx,
                u,
            });
        }
    }
    if let Some(g) = a.gfx.as_mut().filter(|_| drawn) {
        g.record_views(&views);
    }
}

type Counts = BTreeMap<&'static str, Looked>;

/// Four such frames and nothing else, for a profiler that counts
/// instructions (`tests/bench/loops_in_a_frame.sh`).
#[inline(never)]
#[no_mangle]
fn fio_frames(a: &mut App, change: &mut dyn FnMut(&mut App, usize)) {
    for n in 0..4 {
        change(a, n);
        frame(a, true);
    }
}

/// What the dearest of a few such frames looked at, by stage.
fn looked(a: &mut App, change: &mut dyn FnMut(&mut App, usize), of: &str) -> Counts {
    if std::env::var_os("FIO_FRAMES_TIMED").is_some() {
        timed(a, change, of);
        return Counts::new();
    }
    if std::env::var_os("FIO_FRAMES_OF").is_some() {
        fio_frames(a, change);
        return Counts::new();
    }
    let mut worst = Counts::new();
    for n in 0..4 {
        change(a, n);
        tally::begin();
        frame(a, true);
        let mut now = Counts::new();
        for (stage, l) in tally::take() {
            now.insert(stage, l);
        }
        for (stage, l) in now {
            let w = worst.entry(stage).or_default();
            w.rows = w.rows.max(l.rows);
            w.records = w.records.max(l.records);
            w.lookups = w.lookups.max(l.lookups);
        }
    }
    worst
}

/// The thing of the first office nearest the camera that `wanted` takes.
fn near(a: &App, wanted: impl Fn(&fio_world::store::ThingStore, usize) -> bool) -> Handle {
    let t = &a.ed.world.things;
    let from = DVec3::new(
        f64::from(a.cam.pos[0]),
        f64::from(a.cam.pos[1]),
        f64::from(a.cam.pos[2]),
    );
    let d2 = |r: usize| (t.pos[r] - from).length_squared();
    let row = (0..t.len())
        .filter(|&r| !t.hidden(r) && wanted(t, r))
        .min_by(|&a, &b| d2(a).total_cmp(&d2(b)))
        .expect("one is there");
    t.handle(row)
}

/// Whether anything is still being read. The pictures are not waited for with
/// no renderer: it is what takes them up.
fn coming(a: &App) -> bool {
    // (A screen's colour, measured in the background, has its light made anew.)
    if a.scene.aux_lights.measuring() {
        return true;
    }
    if a.gfx.is_some() {
        return a.scene.arriving();
    }
    a.scene.models.as_ref().is_some_and(|m| m.cache.loading()) || a.scene.terrain.loading()
}

/// Everything loaded, and frames until nothing is left to do.
fn settle(a: &mut App) {
    // (A second of Play, so that what its start left to do is done.)
    if a.playing() {
        for _ in 0..60 {
            a.play_frame(crate::TICK_DT);
        }
    }
    let since = std::time::Instant::now();
    // (What has come may ask for more: a soldier's pictures for his steps.)
    let mut quiet = 0;
    while quiet < 8 {
        // (Drawn once all has come: a picture is there when it is uploaded.)
        frame(a, quiet > 0);
        if !coming(a) {
            quiet += 1;
            continue;
        }
        quiet = 0;
        assert!(since.elapsed().as_secs() < 600, "{:?}", a.scene.waiting());
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    for _ in 0..4 {
        frame(a, true);
    }
}

/// The profiles [`counted_by_a_profiler`] makes, in order.
const FRAMES: [&str; 12] = [
    "editor, still",
    "editor, camera",
    "editor, a light moves",
    "editor, a prop moves",
    "editor, a monster moves",
    "editor, a brush moves",
    "Play, still",
    "Play, camera",
    "Play, a light moves",
    "Play, a prop moves",
    "Play, a monster moves",
    "Play, a brush moves",
];

/// The counts of every kind of frame of `a`, editing or playing as it is.
fn frames(a: &mut App, of: &str, out: &mut BTreeMap<String, Counts>) {
    settle(a);
    let mut take = |what: &str, a: &mut App, change: &mut dyn FnMut(&mut App, usize)| {
        let what = format!("{of}, {what}");
        let counts = looked(a, change, &what);
        out.insert(what, counts);
    };
    take("still", a, &mut |_, _| {});
    take("camera", a, &mut |a, n| {
        let by = [1.0f32, 5.0, -3.0, 2.0][n];
        a.cam.pos[0] += by;
        a.cam.yaw += 0.2;
        if let Some(s) = a.session.as_mut() {
            s.players.body.pos.x += by;
            s.players.body.angle += 0.2;
        }
    });
    let lamp = near(a, |t, r| &*t.kind[r] == "light");
    let prop = near(a, |t, r| &*t.kind[r] == "prop" && &*t.ids[r] != "f-gun");
    let monster = near(a, |t, r| &*t.kind[r] == "monster");
    for (what, thing) in [
        ("a light moves", lamp),
        ("a prop moves", prop),
        ("a monster moves", monster),
    ] {
        take(what, a, &mut |a, _| {
            let row = a.ed.world.things.row(thing).unwrap();
            let to = a.ed.world.things.pos[row] + DVec3::new(0.5, 0.0, 0.0);
            a.ed.world.set_thing_pos(thing, to);
        });
    }
    let wall =
        a.ed.world
            .brushes
            .ids
            .iter()
            .position(|id| &**id == "f-glow");
    let wall = a.ed.world.brushes.handle(wall.unwrap());
    take("a brush moves", a, &mut |a, n| {
        let to = Value::Array([440.0 + n as f64, 96.0, -500.0].map(Value::Float).to_vec());
        a.ed.world.set_brush_field(wall, "pos", to);
    });
}

fn of_map(tag: &str, doc: &Value, gfx: Option<Gfx>) -> BTreeMap<String, Counts> {
    use fio_app::quality::Lighting;
    let mut out = BTreeMap::new();
    let mut a = app(tag, doc);
    a.gfx = gfx;
    if let Some(g) = a.gfx.as_mut() {
        // (Small: what is counted does not depend on it.)
        g.set_shadows(true, 128);
    }
    let profiled = std::env::var_os("FIO_FRAMES_OF").is_some();
    for renderer in [Lighting::Simple, Lighting::Full] {
        if profiled && renderer == Lighting::Simple {
            continue;
        }
        if a.gfx.is_none() && renderer == Lighting::Full {
            continue;
        }
        a.set_lighting(renderer);
        frames(&mut a, &format!("{renderer:?}, editor"), &mut out);
        a.toggle_play();
        assert!(a.playing(), "{}", a.ui.status);
        frames(&mut a, &format!("{renderer:?}, Play"), &mut out);
        a.toggle_play();
    }
    let _ = std::fs::remove_dir_all(a.ui.settings.path.parent().unwrap());
    out
}

/// How long such frames take the processor, the renderer's side left out: run
/// in a release build with `FIO_FRAMES_TIMED`, and `FIO_FRAMES_OF` as below.
#[inline(never)]
fn timed(a: &mut App, change: &mut dyn FnMut(&mut App, usize), of: &str) {
    let mut us = Vec::new();
    for n in 0..400 {
        change(a, n % 4);
        let from = std::time::Instant::now();
        frame(a, false);
        us.push(from.elapsed().as_secs_f64() * 1e6);
    }
    us.sort_unstable_by(f64::total_cmp);
    println!(
        "{of}: median {:.1} us, 90 in 100 within {:.1}",
        us[200], us[360]
    );
}

/// The frames of one map, Advanced alone, for the profiler: `FIO_FRAMES_OF` is
/// `one` or `two`, the office or the office twice.
#[test]
#[ignore = "run under callgrind by tests/bench/loops_in_a_frame.sh"]
fn counted_by_a_profiler() {
    let mut doc = office();
    if std::env::var("FIO_FRAMES_OF").is_ok_and(|v| v == "two") {
        doc = doubled(doc);
    }
    let [gfx, _] = renderers();
    let made = fio_par::with_threads(1, || of_map("profiled", &doc, gfx));
    println!("profiles, in order: {:?}", FRAMES);
    assert_eq!(made.len(), FRAMES.len());
}

#[test]
#[cfg_attr(not(debug_assertions), ignore = "counted in debug builds alone")]
fn no_stage_looks_at_more_on_a_larger_map() {
    let one = office();
    let two = doubled(one.clone());
    let [gfx, other] = renderers();
    let drawn = gfx.is_some();
    if !drawn {
        println!("no display: the renderer's stages are not looked at");
    }
    // (With no renderer no picture comes, and the 16 sprites near the eye that
    // wait for theirs are placed in every frame, on either map.)
    let waiting = if drawn { 0 } else { 16 };
    // (Each thread counts for itself.)
    let (one, two) = std::thread::scope(|s| {
        let two = s.spawn(|| of_map("two", &two, other));
        (of_map("one", &one, gfx), two.join().unwrap())
    });
    let mut faults = Vec::new();
    let mut found = vec![false; UNMENDED.len()];
    for (what, stages) in &two {
        for (stage, l2) in stages {
            let l1 = one[what].get(stage).copied().unwrap_or_default();
            if l1.total() + l2.total() > 0 {
                println!("{what} | {stage} | {l1:?} | {l2:?}");
            }
            let more = l2.rows > l1.rows || l2.records > l1.records || l2.lookups > l1.lookups;
            if !more {
                continue;
            }
            let known = UNMENDED
                .iter()
                .position(|s| s.stage == *stage && what.contains(s.of));
            match known {
                Some(k) => {
                    found[k] = true;
                    let Stays { most, why, .. } = UNMENDED[k];
                    if l2.total() > most + waiting {
                        faults.push(format!("{what}: {stage}: {l2:?}, at most {most}: {why}"));
                    }
                }
                None => faults.push(format!("{what}: {stage}: {l1:?} became {l2:?}")),
            }
        }
    }
    assert!(faults.is_empty(), "{}", faults.join("\n"));
    if drawn {
        for (known, found) in UNMENDED.iter().zip(found) {
            assert!(
                found,
                "{} ({}) looks at no more: take it out of the list",
                known.stage, known.of
            );
        }
    }
}
