//! The System Monitor's figures against scenes whose counts are worked out by
//! hand, drawn by the renderer itself (a software card will do), without a
//! window: what the interface adds is not in them.

use crate::frame_figures::Figures;
use crate::gfx::{Gfx, ViewJob};
use crate::{headless_app, App};
use fio_app::drawn::Drawn;
use fio_app::renderers::Renderer;
use fio_editor::Editor;

struct Stage {
    app: App,
    dir: std::path::PathBuf,
}

impl Drop for Stage {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn open(dir: &std::path::Path, map: &str) -> Editor {
    let file = dir.join("maps/map.json");
    std::fs::write(&file, map).unwrap();
    let registry = fio_editor::default_registry(Some(&fio_sim::assets::default_project_root()));
    Editor::open(&file, registry, crate::new_context()).unwrap()
}

impl Stage {
    /// An app with a renderer, looking from the origin along -z; `None`:
    /// there is no card here.
    fn new(tag: &str) -> Option<Stage> {
        let dir = std::env::temp_dir().join(format!("fio-figures-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("maps")).unwrap();
        let Some(mut gfx) = Gfx::windowless(320, 200) else {
            eprintln!("no wgpu adapter here: the figures are not measured");
            return None;
        };
        let mut app = headless_app(open(&dir, &map(&[], &[], "")), dir.clone());
        let mut models = fio_app::models::Models::new(&fio_sim::assets::default_project_root());
        models.blocking = true;
        app.scene.models = Some(models);
        app.ui.ground_grid = false;
        gfx.wait_for_materials();
        gfx.fog = app.ui.view_distance.uniform();
        gfx.view_texture(0, 320, 200);
        app.gfx = Some(gfx);
        app.cam.pos = [0.0; 3];
        (app.cam.yaw, app.cam.pitch) = (-std::f32::consts::FRAC_PI_2, 0.0);
        Some(Stage { app, dir })
    }

    fn show(&mut self, renderer: Renderer, map: &str) {
        self.app.ed = open(&self.dir, map);
        let cam = self.app.cam;
        self.app.after_load();
        self.app.cam = cam;
        self.app.renderer = renderer;
        // (A map's terrain is made in the background.)
        while self.app.scene.terrain.loading() {
            std::thread::sleep(std::time::Duration::from_millis(5));
            self.app.sync_scene();
        }
    }

    /// The figures of the 3D view, drawn now.
    fn figures(&mut self) -> Figures {
        self.app.sync_scene();
        // (Advanced is made as it is picked.)
        let g = self.app.gfx.as_mut().unwrap();
        if g.settling() {
            g.finish_advanced(true);
            self.app.sync_scene();
        }
        let chunks = self.app.scene.pools.brush_chunks.clone();
        let views = [ViewJob::D3(self.app.cam)];
        let g = self.app.gfx.as_mut().unwrap();
        g.figures_now(&views, &chunks).expect("figures")
    }

    fn drawn(&mut self) -> Drawn {
        self.figures().drawn
    }
}

fn cube(id: &str, at: [i32; 3], more: &str) -> String {
    let [x, y, z] = at;
    format!(
        r#"{{"id": "{id}", "name": "{id}", "pos": [{x}, {y}, {z}], "size": [16, 16, 16]{more}}}"#
    )
}

fn map(brushes: &[String], things: &[String], more: &str) -> String {
    format!(
        r#"{{"version": 5, "brushes": [{}], "things": [{}]{more}}}"#,
        brushes.join(","),
        things.join(",")
    )
}

/// Thirty-two cubes in a row at `z`: 384 triangles, six chunks of the
/// culling's 64.
fn row(z: i32) -> Vec<String> {
    let one = |i: i32| cube(&format!("c{z}-{i}"), [i * 20 - 310, 0, z], "");
    (0..32).map(one).collect()
}

const ROW: u64 = 32 * 12;

/// What Advanced draws over the whole picture at 320 x 200, a triangle and a
/// pass each: the occlusion and its blur, six blurrier frames for the
/// reflections, the resolve; five levels of bloom down and four up, the
/// compose and the edges' filter.
const FULL: u32 = 2 + 6 + 1 + 5 + 4 + 2;

/// `(passes, draws, triangles, brushes)` of the view itself: Classic draws it
/// in one pass. Advanced draws the opaque world in one, the rest in another,
/// which its resolve parts in two.
fn is(r: Renderer, d: Drawn, draws: u32, tris: u64, brushes: u32, what: &str) {
    let (passes, full) = match r {
        Renderer::Classic => (1, 0),
        Renderer::Advanced => (3, FULL),
    };
    let want = [passes + full, draws + full, brushes];
    assert_eq!(
        [d.passes, d.draws, d.brushes],
        want,
        "{what}, {}: passes, draws, brushes",
        r.name()
    );
    assert_eq!(
        d.tris,
        tris + u64::from(full),
        "{what}, {}: triangles",
        r.name()
    );
}

const BOTH: [Renderer; 2] = [Renderer::Classic, Renderer::Advanced];

#[test]
fn the_figures_are_those_counted_by_hand() {
    let Some(mut s) = Stage::new("by-hand") else {
        return;
    };
    let light = r#"{"type": "light", "pos": [0, 60, -400], "properties": {"type": "light", "name": "l", "id": "l", "casts_shadows": true, "radius": 1000, "state": "on"}}"#;
    let ball = r#"{"type": "prop", "pos": [0, 60, -300], "properties": {"type": "prop", "name": "m", "id": "m", "render_mode": "model", "model_path": "assets/models/ball.obj"}}"#;
    let terrain = r#", "terrain_data": {"enabled": true, "biome": "Rocky Mountains", "chunk_size": 256.0, "min_chunk_x": 0, "max_chunk_x": 0, "min_chunk_z": -2, "max_chunk_z": 1, "offset_y": -100.0, "grass_enabled": false, "appearance": {"strata": false}}"#;
    for r in BOTH {
        // In view, behind the eye, and hidden: hidden ones exist, and are
        // in no table.
        let hidden =
            (0..5).map(|i| cube(&format!("h{i}"), [i * 20, 0, -300], r#", "hidden": true"#));
        let all: Vec<_> = [row(-500), row(500), hidden.collect()].concat();
        s.show(r, &map(&all, &[], ""));
        is(r, s.drawn(), 1, ROW, 32, "one row of two");
        assert_eq!(s.app.ed.world.brushes.len(), 69);
        // Turned about: the other row. Up: none.
        s.app.cam.yaw += std::f32::consts::PI;
        is(r, s.drawn(), 1, ROW, 32, "the other row");
        s.app.cam.pitch = 1.5;
        is(r, s.drawn(), 1, 0, 0, "nothing in view");
        (s.app.cam.yaw, s.app.cam.pitch) = (-std::f32::consts::FRAC_PI_2, 0.0);

        // The card is given whole chunks of 64 triangles: of cubes before
        // and behind the eye by turns, all are drawn.
        let turns: Vec<_> = row(-500)
            .into_iter()
            .zip(row(500))
            .flat_map(|(a, b)| [a, b])
            .collect();
        s.show(r, &map(&turns, &[], ""));
        is(r, s.drawn(), 1, 2 * ROW, 64, "by turns");

        // A light that casts shadows: the six faces of its map, every caster
        // in reach in each; once, for nothing moves.
        s.show(r, &map(&row(-500), &[light.into()], ""));
        let first = s.drawn();
        let again = s.drawn();
        is(r, again, 1, ROW, 32, "a shadow map that stands");
        assert_eq!(first.passes, again.passes + 6, "{}", r.name());
        assert_eq!(first.draws, again.draws + 6);
        assert_eq!(first.tris, again.tris + 6 * ROW);
        assert_eq!(first.brushes, again.brushes);

        // A model of 80 triangles in one group.
        s.show(r, &map(&row(-500), &[ball.into()], ""));
        is(r, s.drawn(), 2, ROW + 80, 32, "a model");

        // Glass: a brush that its own pass draws, over a copy of the frame,
        // for which the view's pass is parted once more.
        let glass = cube("glass", [0, 40, -200], r#", "shader": "Glass""#);
        s.show(r, &map(&[row(-500), vec![glass]].concat(), &[], ""));
        let mut d = s.drawn();
        d.passes -= 1;
        is(r, d, 2, ROW + 12, 33, "glass");

        // Terrain: two of four chunks before the eye, two triangles a square.
        s.show(r, &map(&row(-500), &[], terrain));
        let d = s.drawn();
        let chunks = &s.app.scene.terrain.ground.tables[0].chunks;
        assert_eq!(chunks.len(), 4);
        assert!(chunks.values().all(|c| c.res == 48));
        let tris = 2 * (2 * 48 * 48);
        is(r, d, 1 + 2, ROW + tris, 32, "terrain");
    }
}

/// A mirror shows the row behind the eye: its triangles are drawn and count,
/// but the brushes drawn are those of the view itself.
#[test]
fn a_mirrors_picture_counts_but_its_brushes_do_not() {
    let Some(mut s) = Stage::new("mirror") else {
        return;
    };
    let glass = r#"{"id": "mirror", "name": "mirror", "pos": [0, 0, -300], "size": [200, 200, 16], "textures": {"south": "tools/mirror.jpg", "north": "tools/mirror.jpg"}}"#;
    // (Cubes out of sight, to fill whole chunks.)
    let far = |n: i32| (0..n).map(|i| cube(&format!("f{i}"), [i * 20, 9000, 9000], ""));
    let all: Vec<_> = far(16).chain(row(500)).chain([glass.to_string()]).collect();
    s.show(Renderer::Classic, &map(&all, &[], ""));
    let d = s.drawn();
    // The mirror's view of the row; then the view itself, the mirror's brush
    // and over it the picture, two triangles.
    assert_eq!((d.passes, d.draws, d.brushes), (2, 3, 1));
    assert_eq!(d.tris, ROW + 12 + 2);
}

/// As a frame does it: asked, sent, and read when the card is done, which
/// nobody waits for; not asked, nothing is copied and nothing comes.
#[test]
fn the_card_is_asked_and_not_waited_for() {
    let Some(mut s) = Stage::new("asked") else {
        return;
    };
    s.show(
        Renderer::Classic,
        &map(&[row(-500), row(500)].concat(), &[], ""),
    );
    s.app.sync_scene();
    let views = [ViewJob::D3(s.app.cam)];
    let chunks = s.app.scene.pools.brush_chunks.clone();
    let g = s.app.gfx.as_mut().unwrap();
    g.bench_views(&views);
    g.figures
        .sent(&g.device, &g.memory, [0].into_iter(), Drawn::default());
    assert_eq!(g.figures.read(&g.device), None, "nobody asked");
    // The picture stands, but nobody read what the culling left of it.
    assert!(!g.figures.wants(0));
    g.figures.ask(7, &chunks);
    assert!(g.figures.wants(0));
    g.bench_views(&views);
    let ui = Drawn {
        passes: 1,
        draws: 5,
        tris: 100,
        ..Default::default()
    };
    g.figures.sent(&g.device, &g.memory, [0].into_iter(), ui);
    let began = std::time::Instant::now();
    let f = loop {
        if let Some(f) = g.figures.read(&g.device) {
            break f;
        }
        assert!(began.elapsed().as_secs() < 60, "it never came");
        std::thread::yield_now();
    };
    assert_eq!((f.frame, f.drawn.passes, f.drawn.draws), (7, 2, 6));
    assert_eq!((f.drawn.tris, f.drawn.brushes), (ROW + 100, 32));
    // Kept with the picture: a frame that draws the interface alone.
    g.figures.ask(8, &chunks);
    assert!(!g.figures.wants(0));
    g.figures.sent(&g.device, &g.memory, [0].into_iter(), ui);
    let f = g.figures.read(&g.device).expect("nothing to wait for");
    assert_eq!((f.frame, f.drawn.tris, f.drawn.brushes), (8, ROW + 100, 32));
    // One not wanted any more does not come.
    g.figures.ask(9, &chunks);
    g.bench_views(&views);
    g.figures.sent(&g.device, &g.memory, [0].into_iter(), ui);
    g.figures.drop_reading();
    assert_eq!(g.figures.read(&g.device), None);
}

fn thing(kind: &str, id: &str, at: [i32; 3], more: &str) -> String {
    let [x, y, z] = at;
    format!(
        r#"{{"type": "{kind}", "pos": [{x}, {y}, {z}], "properties": {{"type": "{kind}", "name": "{id}", "id": "{id}"{more}}}}}"#
    )
}

/// A light; `on`, reaching `radius`, with shadows or not.
fn light(id: &str, at: [i32; 3], radius: i32, on: bool, shadows: bool) -> String {
    let state = if on { "on" } else { "off" };
    thing(
        "light",
        id,
        at,
        &format!(r#", "radius": {radius}, "state": "{state}", "casts_shadows": {shadows}"#),
    )
}

const BALL: &str = r#", "render_mode": "model", "model_path": "assets/models/ball.obj""#;

impl Stage {
    /// `[lights in view, shadows in view, lights, things]`, as the opened
    /// panel has them.
    fn lit(&mut self) -> [usize; 4] {
        (self.app.sysmon.on, self.app.sysmon.expanded) = (true, true);
        let d = self.drawn();
        self.app.count_for_sysmon();
        let w = self.app.sysmon.world;
        [d.lights as usize, d.shadows as usize, w.lights, w.things]
    }
}

#[test]
fn lights_shadows_and_things_are_those_counted_by_hand() {
    let Some(mut s) = Stage::new("lit") else {
        return;
    };
    for r in BOTH {
        let name = r.name();
        let about = |s: &mut Stage| s.app.cam.yaw += std::f32::consts::PI;
        // Over a row of 32 before the eye: one that shines on all of it and
        // on the ball; one that casts nothing; one that is off; a volume;
        // one behind the eye, over a row of its own, whose reach (z 300 to
        // 700) does not come to the eye.
        let lights = [
            light("over", [0, 60, -400], 1000, true, true),
            light("bare", [0, 0, -300], 100, true, false),
            light("off", [0, 0, -300], 500, false, true),
            thing(
                "lightvolume",
                "volume",
                [0, 0, -200],
                r#", "volume_size": [64, 64, 64], "state": "on""#,
            ),
            light("behind", [0, 0, 500], 200, true, true),
        ];
        let ball = thing("prop", "ball", [0, 60, -300], BALL);
        let sprite = thing("prop", "sprite", [40, 60, -300], "");
        let things = [&lights[..], &[ball.clone(), sprite]].concat();
        let rows = [row(-500), row(500)].concat();
        s.show(r, &map(&rows, &things, ""));
        // (Behind: "over" reaches 600 past the eye and its z = 500 row, at
        // 902 and more from it.)
        assert_eq!(s.lit(), [3, 64 - out_of_reach() + 1, 5, 2], "{name}");
        about(&mut s);
        // Both that cast, of which "behind" has the cubes within 200 of it.
        let near = (0..32).filter(|i| ((i * 20 - 310i32).abs() - 8) < 200);
        let near = near.count();
        let [seen, shadows, ..] = s.lit();
        assert_eq!(seen, 2, "{name}: over and behind");
        assert_eq!(shadows, 64 - out_of_reach() + 1 + near, "{name}");
        about(&mut s);

        // Its map holds what is within twice its reach; what is out of its
        // reach casts no shadow in it.
        let small = light("small", [0, 0, -490], 100, true, true);
        let far = thing("prop", "far", [0, 0, -340], BALL);
        s.show(r, &map(&row(-500), &[small.clone(), far], ""));
        let near = |i: &i32| ((i * 20 - 310).abs() - 8) < 100;
        let cubes = (0..32).filter(near).count();
        assert_eq!(cubes, 10);
        assert_eq!(s.lit(), [1, cubes, 1, 1], "{name}: a small one");
        // Out of view, shadows off, nothing lit.
        about(&mut s);
        assert_eq!(s.lit(), [0, 0, 1, 1], "{name}: out of view");
        about(&mut s);
        let g = s.app.gfx.as_mut().unwrap();
        g.set_shadows(false, 1024);
        assert_eq!(s.lit(), [1, 0, 1, 1], "{name}: shadows off");
        s.app.gfx.as_mut().unwrap().set_shadows(true, 1024);
        assert_eq!(s.lit(), [1, cubes, 1, 1], "{name}: and on");
        s.app.ui.display = fio_app::brush_shapes::Display::Wireframe;
        assert_eq!(s.lit(), [1, 0, 1, 1], "{name}: nothing is lit in lines");
        s.app.ui.display = Default::default();

        // Ten, each in a gap with a cube on either side: eight have a map.
        let ten: Vec<_> = (0..10)
            .map(|k| light(&format!("l{k}"), [k * 40 - 180, 0, -500], 5, true, true))
            .collect();
        s.show(r, &map(&row(-500), &ten, ""));
        assert_eq!(s.lit(), [10, 16, 10, 0], "{name}: more than have maps");
    }
}

/// The cubes at z = 500 that the light at (0, 60, -400) does not reach with
/// 1000: from their nearest corner, 892 along z and 52 down.
fn out_of_reach() -> usize {
    let out = |i: &i32| {
        let x = (i * 20 - 310).abs() - 8;
        x * x + 892 * 892 + 52 * 52 >= 1000 * 1000
    };
    (0..32).filter(out).count()
}

/// The sun's: Advanced's alone, one for each brush and model its map draws.
#[test]
fn the_suns_shadows_are_counted_where_they_show() {
    let Some(mut s) = Stage::new("sun") else {
        return;
    };
    let sky = thing(
        "playerstart",
        "start",
        [0, 0, 0],
        r#", "hd_sky": "procedural", "hd_sun": true"#,
    );
    let ball = thing("prop", "ball", [0, 60, -300], BALL);
    let small = light("small", [0, 0, -490], 100, true, true);
    let glass = cube("glass", [0, 40, -200], r#", "shader": "Glass""#);
    let brushes = [row(-500), row(500), vec![glass]].concat();
    for r in BOTH {
        s.show(r, &map(&brushes, &[sky.clone(), ball.clone()], ""));
        let sun = if r == Renderer::Advanced { 64 + 1 } else { 0 };
        assert_eq!(s.lit(), [0, sun, 0, 2], "{}", r.name());
        let things = [sky.clone(), ball.clone(), small.clone()];
        s.show(r, &map(&brushes, &things, ""));
        assert_eq!(s.lit(), [1, sun + 10, 1, 2], "{}: and a light", r.name());
    }
}

/// Nothing is counted, asked for or read back while the panel is hidden or
/// closed.
#[test]
fn a_closed_monitor_asks_for_nothing() {
    let Some(mut s) = Stage::new("closed") else {
        return;
    };
    let small = light("small", [0, 0, -490], 100, true, true);
    s.show(Renderer::Classic, &map(&row(-500), &[small], ""));
    s.app.sync_scene();
    let views = [ViewJob::D3(s.app.cam)];
    for on in [false, true] {
        (s.app.sysmon.on, s.app.sysmon.expanded) = (on, false);
        s.app.count_for_sysmon();
        assert_eq!(s.app.sysmon.world, Default::default(), "nothing counted");
        let mut g = s.app.gfx.take().unwrap();
        s.app.ask_figures(&mut g);
        assert!(!g.figures.asked() && !g.figures.wants(0));
        g.bench_views(&views);
        let d = g.figures.picture(0);
        assert_eq!([d.lights, d.shadows], [0; 2], "nothing looked for");
        s.app.gfx = Some(g);
        assert_eq!(s.app.sysmon_wait(), std::time::Duration::MAX);
    }
    // Opened: the picture that stands is drawn once more, to be told of.
    s.app.sysmon.expanded = true;
    s.app.count_for_sysmon();
    let mut g = s.app.gfx.take().unwrap();
    s.app.ask_figures(&mut g);
    assert!(g.figures.wants(0));
    g.bench_views(&views);
    let d = g.figures.picture(0);
    assert_eq!([d.lights, d.shadows], [1, 10]);
    s.app.gfx = Some(g);
}
