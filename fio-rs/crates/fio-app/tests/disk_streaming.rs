//! What the renderer is given in Play is the same whether the far world is
//! in memory or on the disk (`fio_sim::streaming::paging`), after the ticks'
//! changes and from a scene built anew.

use fio_app::scene::Scene;
use fio_editor::Editor;
use fio_entities::EntityContext;
use fio_sim::input::{Keys, TickInput};
use fio_sim::streaming::page_store::StoreOptions;
use fio_sim::streaming::paging::PagingOptions;
use fio_sim::PlaySession;

struct Side {
    ed: Editor,
    session: Option<PlaySession>,
    scene: Scene,
}

fn root() -> std::path::PathBuf {
    format!("{}/../../..", env!("CARGO_MANIFEST_DIR")).into()
}

fn play(map: &std::path::Path, disk: bool) -> Side {
    let registry = fio_editor::default_registry(None);
    let mut ed = Editor::open(map, registry, EntityContext::deterministic()).expect("open");
    let mut session =
        PlaySession::start_prepared(&mut ed.world, &root(), &mut ed.grid_prep).expect("Play");
    let options = PagingOptions {
        store: StoreOptions {
            dir: std::env::temp_dir().join("fio-disk-streaming-tests"),
            ..Default::default()
        },
        map: None,
    };
    assert!(!disk || session.stream_from_disk(&ed.world, &options));
    Side {
        ed,
        session: Some(session),
        scene: Scene::new(),
    }
}

impl Side {
    fn step(&mut self, t: u64, at: [f32; 3]) {
        let session = self.session.as_mut().unwrap();
        if t % 5 == 0 {
            session.players.body.pos = at.into();
        }
        let input = TickInput {
            keys: Keys::W,
            ..Default::default()
        };
        session.step(&mut self.ed.world, &input);
        session.step_monster_ai(&mut self.ed.world);
        let mut scene = std::mem::take(&mut self.scene);
        self.sync(&mut scene);
        self.scene = scene;
    }

    fn sync(&mut self, scene: &mut Scene) {
        let eye = self.session.as_ref().unwrap().render_eye().pos;
        scene.sync(&mut self.ed.world, &[]);
        scene.sync_entities(&self.ed.world, self.session.as_ref(), eye);
        scene.sync_effects(&self.ed.world, self.session.as_ref(), eye);
    }
}

fn same(at: &str, a: &Side, b: &Side, x: &Scene, y: &Scene) {
    // The same triangles, wherever in the tables they lie: a brush hidden in
    // memory keeps its place there, and one gone to the disk gives it up.
    let bits = |s: &Scene| -> Vec<Vec<u32>> {
        let bits = |t: &[_; 3]| t.iter().flatten().map(|f: &f32| f.to_bits()).collect();
        let mut all: Vec<Vec<u32>> = s.triangles().iter().map(bits).collect();
        all.sort_unstable();
        all
    };
    assert_eq!(
        // (Each scene's versions count from a place of its own.)
        (x.brushes_drawn, x.lights_version as u32),
        (y.brushes_drawn, y.lights_version as u32),
        "{at}"
    );
    assert!(bits(x) == bits(y), "{at}: triangles");
    for v in 0..3 {
        assert!(x.view_2d(v) == y.view_2d(v), "{at}: 2D view {v}");
    }
    assert!(
        x.portals.len() == y.portals.len() && x.cookies == y.cookies,
        "{at}"
    );
    // A parked light is drawn by nobody: its row may be an empty one.
    let lights = |side: &Side, s: &Scene| -> Vec<String> {
        let t = &side.ed.world.things;
        let hidden = fio_world::store::thing_flags::HIDDEN;
        let on = |slot: usize| {
            t.slot_row(slot as u32)
                .is_some_and(|r| t.flags[r] & hidden == 0)
        };
        let rows = s.lights.iter().zip(&s.light_shadows).enumerate();
        rows.filter(|(i, _)| on(*i))
            .map(|(i, l)| format!("{i} {l:?}"))
            .collect()
    };
    assert_eq!(lights(a, x), lights(b, y), "{at}");
}

#[test]
fn the_scene_is_the_same_from_the_disk() {
    let map = root().join("maps/Office_1970s.json");
    let (mut a, mut b) = (play(&map, false), play(&map, true));
    let mut away = 0;
    for t in 1..=400u64 {
        // Out six thousand units and back.
        let x = if t < 200 {
            t as f32 * 30.0
        } else {
            (400 - t) as f32 * 30.0
        };
        for s in [&mut a, &mut b] {
            s.step(t, [x, 260.0, x * 0.5]);
        }
        away = away.max(b.ed.world.away());
        if t % 20 == 0 {
            same(&format!("tick {t}"), &a, &b, &a.scene, &b.scene);
        }
        if t % 133 == 0 {
            let (mut x, mut y) = (Scene::new(), Scene::new());
            a.sync(&mut x);
            b.sync(&mut y);
            same(&format!("built anew at tick {t}"), &a, &b, &x, &y);
        }
    }
    assert!(away > 2500, "{away}");
    for s in [&mut a, &mut b] {
        s.session.take().unwrap().stop(&mut s.ed.world);
        let mut scene = std::mem::take(&mut s.scene);
        scene.sync(&mut s.ed.world, &[]);
        s.scene = scene;
    }
    let mut fresh = Scene::new();
    fresh.sync(&mut b.ed.world, &[]);
    assert_eq!(b.scene.brushes_drawn, fresh.brushes_drawn);
    same("after Stop", &a, &b, &a.scene, &b.scene);
}
