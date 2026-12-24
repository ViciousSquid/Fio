//! What a frame's lights, shadow casters, models, sprites, decals and
//! emissive brushes look at (ARCHITECTURE.md, "No reaching back"): with
//! nothing changed nothing, and with one thing changed no more on a map nine
//! times as large. Counted, not timed. And what they keep by the changes is
//! what they make afresh.

use fio_app::scene::Scene;
use fio_app::shadow_maps::{CasterPool, Drawn, ShadowLight};
use fio_app::textures::Textures;
use fio_editor::Editor;
use fio_entities::EntityContext;
use fio_json::Value;
use fio_math::DVec3;
use fio_physics::MoverRuntime;
use fio_sim::session::{Held, PlaySession};
use fio_world::ObjectRef;

fn root() -> std::path::PathBuf {
    format!("{}/../../..", env!("CARGO_MANIFEST_DIR")).into()
}

/// `n` by `n` rooms, each with a wall, a lift, a glowing tube, two lamps (one
/// casts shadows), a drum, two pick-ups, a monster, a stain and a probe.
fn rooms(n: usize) -> Editor {
    let (brushes, things) = furnished(n, "");
    load(brushes, things)
}

fn furnished(n: usize, monster: &str) -> (Vec<String>, Vec<String>) {
    let (mut brushes, mut things) = (Vec::new(), Vec::new());
    for i in 0..n * n {
        let (x, z) = ((i % n) as f64 * 700.0, (i / n) as f64 * 700.0);
        brushes.extend([
            format!(r#"{{"id":"w{i}","pos":[{x},0,{z}],"size":[64,64,16]}}"#),
            format!(r#"{{"id":"l{i}","pos":[{},0,{z}],"size":[64,16,64],"is_mover":true}}"#, x + 100.0),
            format!(r#"{{"id":"g{i}","pos":[{},90,{z}],"size":[64,8,8],"shader":"Glow","emissive":true,"colour":[1,1,0]}}"#, x + 50.0),
        ]);
        let mut thing = |kind: &str, dx: f64, y: f64, props: &str| {
            let k = things.len();
            things.push(format!(
                r#"{{"type":"{kind}","pos":[{},{y},{z}],"properties":{{"name":"{kind}{k}","id":"t{k}"{props}}}}}"#,
                x + dx
            ));
        };
        thing("light", 0.0, 80.0, r#","radius":300,"casts_shadows":true"#);
        thing("light", 40.0, 80.0, r#","radius":200"#);
        thing(
            "prop_physics",
            20.0,
            8.0,
            r#","render_mode":"model","model_path":"assets/models/Oil_Drum.obj""#,
        );
        for dx in [60.0, 70.0] {
            thing(
                "prop_physics",
                dx,
                8.0,
                r#","render_mode":"billboard","sprite_path":"assets/sprites/bluekey.png","collect_enabled":true,"collect_type":"key""#,
            );
        }
        thing("monster", -40.0, 40.0, monster);
        thing(
            "decal",
            10.0,
            0.0,
            r#","texture":"staindecal02.png","width":64.0,"height":64.0,"depth":8.0"#,
        );
        thing("reflectionprobe", -10.0, 30.0, r#","radius":128"#);
    }
    (brushes, things)
}

fn load(brushes: Vec<String>, things: Vec<String>) -> Editor {
    let doc = format!(
        r#"{{"version":5,"brushes":[{}],"things":[{}]}}"#,
        brushes.join(","),
        things.join(",")
    );
    Editor::load_doc(
        &fio_json::parse(&doc).unwrap(),
        fio_editor::default_registry(None),
        EntityContext::deterministic(),
        || "2026-01-01T00:00:00".into(),
    )
    .unwrap()
}

/// The same rooms to play in, each with a lift that carries a lamp and a
/// stain, a glass and a glowing door, and a drum that floats.
fn playrooms(n: usize) -> Editor {
    let still = r#","non_hostile":true,"wake_on_sight":false"#;
    let (mut brushes, mut things) = furnished(n, still);
    brushes.push(r#"{"id":"floor","pos":[-9000,-8,-9000],"size":[512,16,512]}"#.into());
    things.push(r#"{"type":"playerstart","pos":[-9000,48,-9000],"properties":{"name":"S","id":"s","primary":true}}"#.into());
    for i in 0..n * n {
        let (x, z) = ((i % n) as f64 * 700.0 + 300.0, (i / n) as f64 * 700.0);
        for (what, dx, more) in [
            ("up", 0.0, ""),
            ("pane", 80.0, r#","shader":"Glass""#),
            ("tube", 160.0, r#","shader":"Glow","emissive":true"#),
        ] {
            brushes.push(format!(
                r#"{{"id":"{what}{i}","name":"{what}{i}","pos":[{},40,{z}],"size":[64,16,64],"is_mover":true,"distance":0,"is_door":true,"door_speed":120,"door_distance":100,"door_direction":"up","door_open_time":10000{more}}}"#,
                x + dx
            ));
        }
        let on = format!(r#","parent_mover":"up{i}""#);
        things.extend([
            format!(r#"{{"type":"light","pos":[{x},80,{z}],"properties":{{"name":"on{i}","id":"on{i}","radius":100{on}}}}}"#),
            format!(r#"{{"type":"decal","pos":[{x},48,{z}],"properties":{{"name":"in{i}","id":"in{i}","texture":"staindecal02.png","width":32.0,"height":32.0,"depth":8.0{on}}}}}"#),
            format!(r#"{{"type":"prop_physics","pos":[{x},300,{}],"properties":{{"name":"loose{i}","id":"loose{i}","render_mode":"model","model_path":"assets/models/Oil_Drum.obj","collision_size":[32,48,32],"physics_enabled":true,"no_collision":false,"gravity":false}}}}"#, z + 200.0),
        ]);
    }
    load(brushes, things)
}

/// The scene and what the shadow pass keeps, as `passes/shadows.rs` does.
struct Frame {
    ed: Editor,
    scene: Scene,
    pools: [CasterPool; 2],
    seen: Option<(u64, u64)>,
    /// One shadow light's map.
    map: Option<(Drawn, [u64; 2])>,
    /// Play, drawn between its ticks.
    session: Option<PlaySession>,
}

/// What one frame looked at, by stage.
#[derive(Clone, Debug, Default, PartialEq)]
struct Looked {
    table: usize,
    sprites: usize,
    models: usize,
    decals: usize,
    glows: usize,
    casters: usize,
    faces: usize,
    /// Brushes asked where they are, and rows of the table written.
    poses: usize,
    written: usize,
}

fn assets() -> (Textures, fio_app::models::Models) {
    let mut models = fio_app::models::Models::new(&root());
    models.blocking = true;
    (Textures::new(&root()), models)
}

impl Frame {
    fn new(n: usize) -> Frame {
        let mut scene = Scene::new();
        let (textures, models) = assets();
        (scene.textures, scene.models) = (Some(textures), Some(models));
        let mut f = Frame {
            ed: rooms(n),
            scene,
            pools: Default::default(),
            seen: None,
            map: None,
            session: None,
        };
        f.settle();
        f
    }

    /// [`playrooms`] in Play, all in them come to rest.
    fn playing(n: usize) -> Frame {
        let mut f = Frame::new(1);
        f.ed = playrooms(n);
        f.seen = None;
        f.map = None;
        f.scene = Scene::new();
        f.pools = Default::default();
        let (textures, models) = assets();
        (f.scene.textures, f.scene.models) = (Some(textures), Some(models));
        // (As the app has it.)
        f.scene.set_prefs(true, true);
        let mut s = PlaySession::start(&mut f.ed.world).unwrap();
        for _ in 0..180 {
            s.tick(&mut f.ed.world, Held::default());
        }
        f.session = Some(s);
        f.settle();
        f
    }

    /// Set a room's lift, pane and tube going, and its loose drum.
    fn set_going(&mut self, room: usize) {
        let (s, w) = (self.session.as_mut().unwrap(), &mut self.ed.world);
        for what in ["up", "pane", "tube"] {
            s.fire_input(w, &format!("{what}{room}"), "Open", "");
        }
        self.push_drum(room, 40.0);
    }

    fn push_drum(&mut self, room: usize, speed: f64) {
        let drum = (0..self.ed.world.things.len())
            .find(|&r| *self.ed.world.things.ids[r] == *format!("loose{room}"));
        let drum = self.thing(drum.unwrap());
        let s = self.session.as_mut().unwrap();
        let row = s.props.row_of(drum).unwrap();
        s.props.soma.wake(row, Some([speed, 0.0, 0.0]));
    }

    fn moving(&self) -> usize {
        self.session.as_ref().unwrap().motion.len()
    }

    /// Until every picture has come.
    fn settle(&mut self) {
        for _ in 0..3 {
            self.frame();
            self.scene.textures.as_mut().unwrap().wait();
        }
        self.frame();
    }

    fn frame(&mut self) -> Looked {
        let (s, world) = (&mut self.scene, &mut self.ed.world);
        if let Some(p) = self.session.as_mut() {
            p.advance(world, 1.0 / 144.0, Held::default());
            p.place_things(world);
        }
        let session = self.session.as_ref();
        let runtime = session.map(|p| p.drawn_runtime());
        let runtime = runtime.as_ref().map(|r| r as &dyn MoverRuntime);
        let before = s.entities.version();
        s.sync(world, &self.ed.selection);
        s.sync_brush_poses(world, runtime);
        s.sync_entities(world, session, [300.0, 50.0, 400.0]);
        s.sync_effects(world, session, [300.0, 50.0, 400.0]);
        s.aux_lights.sync(&root(), world, runtime, &[], 0, 0.0);
        let [brushes, models] = &mut self.pools;
        for p in [&*brushes, &*models] {
            p.looked.set(0);
        }
        let t = &s.entities;
        let caster = |row: u32| {
            let r = row as usize;
            fio_app::shadow_maps::is_model_caster(t.class_bits(r), t.hidden(r))
                .then(|| (t.pos(r), [8.0; 3]))
        };
        let changes = self
            .seen
            .and_then(|(a, b)| Some((s.caster_changes.since(a)?, t.changes_since(b)?)));
        match changes {
            Some((slots, rows)) => {
                slots
                    .iter()
                    .for_each(|&slot| brushes.sync_brush(slot, s.shadow_caster(slot)));
                rows.iter()
                    .for_each(|&row| models.sync_model(row, caster(row)));
            }
            None => {
                brushes.sync_brushes(s.shadow_casters());
                models.sync_models((0..t.count() as u32).filter_map(|r| Some((r, caster(r)?))));
            }
        }
        self.seen = Some((s.caster_changes.version(), t.version()));
        let l = s.lights.iter().find(|l| l.shadow.is_some()).unwrap();
        let light = ShadowLight {
            key: l.slot,
            packed: Some(0),
            pos: [l.row[0], l.row[1], l.row[2]],
            radius: l.row[7],
            filter: [0.0; 3],
        };
        let pools = [&*brushes, &*models];
        let versions = pools.map(|p| p.changes.version());
        let faces = match self.map.as_mut().filter(|m| m.0.is_of(&light, 256)) {
            Some((d, seen)) => {
                let mut n = [false; 6];
                for (p, v) in pools.into_iter().zip(*seen) {
                    let some = d.follow(p, p.changes.since(v).unwrap(), &light);
                    n = std::array::from_fn(|f| n[f] || some[f]);
                }
                *seen = versions;
                n.iter().filter(|f| **f).count()
            }
            None => {
                self.map = Some((Drawn::now(pools, &light, 256), versions));
                6
            }
        };
        let casters = pools.iter().map(|p| p.looked.get()).sum();
        assert_eq!(self.map.as_ref().unwrap().0, Drawn::now(pools, &light, 256));
        Looked {
            // (Not even called where nothing changed.)
            table: if t.version() == before {
                0
            } else {
                t.rows_read()
            },
            sprites: s.sprites.rows_read,
            models: s.models.as_ref().unwrap().rows_read,
            decals: s.placed.rows_made,
            glows: s.aux_lights.looked,
            casters,
            faces,
            poses: s.poses_looked,
            written: t
                .changes_since(before)
                .map_or(usize::MAX, |rows| rows.len()),
        }
    }

    fn thing(&self, row: usize) -> fio_world::Handle {
        self.ed.world.things.handle(row)
    }

    /// Everything the renderer would take, by what it is of.
    fn drawn(&self) -> Vec<String> {
        let s = &self.scene;
        let m = s.models.as_ref().unwrap();
        // (Told by their places in the map: the rows may have gaps.)
        let rows = s.sprites.sprite_rows.iter();
        let rows: Vec<usize> = rows.map(|&row| s.entities.rank(row as usize)).collect();
        let mut out = vec![
            format!("{:?}", s.sprites.instances()),
            format!("{rows:?}"),
            format!("{:?}", s.lights.iter().collect::<Vec<_>>()),
            format!("{:?}", s.probes),
            format!("{:?} {:?}", s.placed.rows, s.placed.counts),
            format!("{:?} {:?}", s.aux_lights.rows, s.aux_lights.sizes),
        ];
        out.extend(m.runs.iter().map(|r| {
            let at = r.instances.start as usize..r.instances.end as usize;
            format!("{} {:?} {:?}", r.class, r.opaque, &m.instances[at])
        }));
        out
    }
}

const STILL: Looked = Looked {
    table: 0,
    sprites: 0,
    models: 0,
    decals: 0,
    glows: 0,
    casters: 0,
    faces: 0,
    poses: 0,
    written: 0,
};

#[test]
fn a_still_frame_looks_at_nothing() {
    let mut f = Frame::new(3);
    assert_eq!(f.frame(), STILL);
}

/// One thing of each kind moved, hidden, brought back, or its look changed:
/// as much is looked at in nine rooms as in eighty-one.
#[test]
fn one_change_costs_the_same_on_a_larger_map() {
    let run = |n: usize| -> Vec<Looked> {
        let mut f = Frame::new(n);
        let mut out = Vec::new();
        // The last room's: far from the camera and the light.
        let first = f.ed.world.things.len() - 8;
        for row in first..first + 8 {
            let h = f.thing(row);
            let p = f.ed.world.things.pos[row];
            f.ed.world
                .set_thing_pos(h, p + DVec3::from_array([1.0, 2.0, 3.0]));
            out.push(f.frame());
            f.ed.world
                .set_thing_property(h, "hidden", Value::Bool(true));
            out.push(f.frame());
            f.ed.world
                .set_thing_property(h, "hidden", Value::Bool(false));
            out.push(f.frame());
        }
        for back in 1..=3 {
            let h = f.ed.world.brushes.handle(f.ed.world.brushes.len() - back);
            f.ed.world.set_brush_field(h, "hidden", Value::Bool(true));
            out.push(f.frame());
            f.ed.world.set_brush_field(h, "hidden", Value::Bool(false));
            out.push(f.frame());
        }
        assert_eq!(f.frame(), STILL);
        out
    };
    let (small, large) = (run(3), run(9));
    for (i, (a, b)) in small.iter().zip(&large).enumerate() {
        println!("{i}: {a:?}\n   {b:?}");
        assert!(
            a.faces == 0 && b.faces == 0,
            "step {i}: the light is out of reach"
        );
        // (A model's run is laid out whole when one of its rows leaves it; a
        // glowing brush that comes or goes has all of them listed; a light
        // that changed is held against every lit pick-up.)
        let light = [0, 1, 2, 3, 4, 5].contains(&i) || i >= 24;
        let but = |l: &Looked| Looked {
            models: 0,
            glows: 0,
            sprites: if light { 0 } else { l.sprites },
            ..l.clone()
        };
        assert_eq!(but(a), but(b), "step {i}");
    }
}

/// One thing of each kind comes, and one goes, of the last room's and of the
/// first's, with all the others after it: as much is looked at in nine rooms
/// as in eighty-one, and the next frame looks at nothing.
#[test]
fn one_coming_and_one_going_cost_the_same_on_a_larger_map() {
    // Each step's, and whether it was a light that came or went.
    let run = |n: usize| -> Vec<(Looked, bool)> {
        let mut f = Frame::new(n);
        let numbered = f.scene.entities.rows_version();
        let mut out = Vec::new();
        let mut look = |f: &mut Frame, light: bool| {
            out.push((f.frame(), light));
            // (A soldier's step is looked for in the frame after it came.)
            f.frame();
            assert_eq!(f.frame(), STILL);
        };
        for kind in 0..8 {
            let last = n * n * 8 - 8;
            let is_light = |f: &Frame, row: usize| &*f.ed.world.things.kind[row] == "light";
            let (rec, light) = (f.ed.world.thing_record(last), is_light(&f, last));
            let new = f.ed.world.add_thing_record(&rec);
            look(&mut f, light);
            f.ed.world.remove_thing(new);
            look(&mut f, light);
            // The first room's, which the camera and the lamp are in; put
            // last again, so that both ends have the next kind.
            let (old, light) = (f.thing(0), is_light(&f, 0));
            assert_eq!(light, kind < 2);
            let rec = f.ed.world.remove_thing(old).unwrap();
            look(&mut f, light);
            f.ed.world.add_thing_record(&rec);
            look(&mut f, light);
        }
        let t = &f.scene.entities;
        assert_eq!(t.rows_version(), numbered, "no row was numbered anew");
        assert_eq!((t.len(), t.count()), (n * n * 8, n * n * 8 + 16));
        out
    };
    let (small, large) = (run(3), run(9));
    for (i, ((a, light), (b, same))) in small.iter().zip(&large).enumerate() {
        println!("{i}: {a:?}\n   {b:?}");
        assert_eq!(light, same);
        assert!(a.table <= 1, "step {i}: {a:?}");
        // (The run of drums is laid out whole when one joins or leaves it; a
        // light is held against the lit pick-ups.
        // The first room's lamp has the shadow map: as it goes, and as it is
        // back, another lamp takes that, and finds its casters by cell.)
        let taken = i == 2 || i == 3;
        assert_eq!(a.faces == 6, taken, "step {i}: a lamp takes the map");
        let but = |l: &Looked| Looked {
            models: 0,
            sprites: if *light { 0 } else { l.sprites },
            casters: if taken { 0 } else { l.casters },
            ..l.clone()
        };
        assert_eq!(but(a), but(b), "step {i}");
    }
}

/// In Play, drawn between ticks at 144 Hz: a lift with a lamp and a stain on
/// it, two doors and a drum on their way are looked at while they go and in
/// the one frame in which each comes to rest, and nothing else is, on a map
/// nine times as large as on the small one. Then nothing is.
#[test]
fn what_moves_is_looked_at_until_it_rests_and_nothing_else_is() {
    let run = |n: usize| -> Vec<Looked> {
        let mut f = Frame::playing(n);
        assert_eq!((f.moving(), f.frame()), (0, STILL), "in Play, at rest");
        f.set_going(n * n - 1);
        let mut out = Vec::new();
        let (mut went, mut rested) = (false, 0);
        for frame in 0..144 * 6 {
            if frame == 200 {
                f.push_drum(n * n - 1, 0.0);
            }
            let looked = f.frame();
            // (Between the ticks as at them: three brushes and three things,
            // each perhaps where the tick left it and where it is drawn.)
            assert!(
                looked.poses <= 6 && looked.written <= 16 && looked.decals <= 1,
                "frame {frame}: {looked:?}"
            );
            went |= f.moving() == 6;
            rested = match looked == STILL {
                true => rested + 1,
                false => 0,
            };
            out.push(looked);
            if went && rested == 60 {
                break;
            }
        }
        assert!(went, "all were on their way");
        let last = &out[out.len() - 3..];
        assert_eq!(
            rested,
            60,
            "{} still go; {last:?}: come to rest, they cost nothing",
            f.moving()
        );
        assert_eq!(f.moving(), 0);
        // As a table made afresh has it.
        let mut fresh = fio_sim::entity_table::EntityTable::default();
        fresh.begin_frame(&f.ed.world, f.session.as_ref());
        for r in 0..fresh.count() {
            let t = &f.scene.entities;
            let row = t.row(fresh.handle(r).unwrap()).unwrap();
            assert_eq!(fresh.pos(r), t.pos(row));
            assert_eq!(fresh.model_base_matrix(r), t.model_base_matrix(row));
        }
        out
    };
    let (large, small) = std::thread::scope(|s| {
        let small = s.spawn(|| run(3));
        (run(9), small.join().unwrap())
    });
    assert_eq!(small.len(), large.len());
    for (frame, (a, b)) in small.iter().zip(&large).enumerate() {
        // (The cells the pick-ups about a light are looked for in: at most
        // 36 for each place one of the two lights was and is drawn at, or
        // all there are, if there are fewer.)
        let most = 8 * 36 + 8;
        assert!(a.sprites <= most && b.sprites <= most, "{a:?}, {b:?}");
        let but = |l: &Looked| Looked {
            sprites: 0,
            ..l.clone()
        };
        assert_eq!(but(a), but(b), "frame {frame}");
    }
    println!("{} frames; the first: {:?}", small.len(), &small[..4]);
}

/// A shadow map is drawn again, and only the faces reached, when a caster in
/// its light's reach changed.
#[test]
fn a_shadow_map_is_drawn_again_for_what_is_in_its_reach() {
    let mut f = Frame::new(3);
    // The first room's drum, the last room's, the first room's wall.
    let (near, far) = (f.thing(2), f.thing(8 * 8 + 2));
    let wall = f.ed.world.brushes.handle(0);
    let nudge = |f: &mut Frame, h| {
        let row = f.ed.world.things.row(h).unwrap();
        let p = f.ed.world.things.pos[row];
        f.ed.world
            .set_thing_pos(h, p + DVec3::from_array([0.0, 0.0, 1.0]));
        f.frame().faces
    };
    assert!((1..6).contains(&nudge(&mut f, near)));
    assert_eq!(nudge(&mut f, far), 0);
    f.ed.world
        .set_brush_field(wall, "hidden", Value::Bool(true));
    assert!(f.frame().faces > 0);
    assert_eq!(f.frame().faces, 0);
}

/// A model that turns casts the box it did: its lamp's map stands.
#[test]
fn a_model_turning_in_place_draws_no_shadow_map_again() {
    let mut f = Frame::new(3);
    let drum = f.thing(2);
    let turned = Value::Array([0, 45, 0].map(Value::Int).to_vec());
    f.ed.world.set_thing_property(drum, "rotation", turned);
    let looked = f.frame();
    assert_eq!((looked.models, looked.faces), (1, 0));
}

/// Things and brushes changed at random, many at once and few, come and go:
/// what the frames kept is what a scene made afresh has.
#[test]
fn what_is_kept_is_what_is_made_afresh() {
    let mut f = Frame::new(3);
    let mut seed = 11u64;
    let mut roll = move |n: usize| {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (seed >> 33) as usize % n
    };
    for step in 0..60 {
        for _ in 0..[1, 1, 2, 40][roll(4)] {
            let w = &mut f.ed.world;
            let row = roll(w.things.len());
            let h = w.things.handle(row);
            match roll(11) {
                0..=2 => {
                    let p = w.things.pos[row];
                    let by = [0; 3].map(|_| roll(200) as f64 - 100.0);
                    w.set_thing_pos(h, p + DVec3::from_array(by));
                }
                3 | 4 => {
                    w.set_thing_property(h, "hidden", Value::Bool(roll(2) == 0));
                }
                5 => {
                    let mode = ["model", "billboard"][roll(2)];
                    w.set_thing_property(h, "render_mode", Value::Str(mode.into()));
                }
                6 => {
                    w.set_thing_property(h, "radius", Value::Int(100 + roll(300) as i64));
                }
                7 => {
                    let b = w.brushes.handle(roll(w.brushes.len()));
                    w.set_brush_field(b, "hidden", Value::Bool(roll(2) == 0));
                }
                // (The first room's lamp stays: the frame draws its map.)
                8 if row > 0 => {
                    w.remove_thing(h);
                }
                9 => {
                    let rec = w.thing_record(row);
                    w.add_thing_record(&rec);
                }
                _ => {
                    w.set_thing_property(h, "angle", Value::Int(roll(360) as i64));
                }
            }
        }
        // Some of what changed is selected.
        let row = roll(f.ed.world.things.len());
        f.ed.selection = match roll(3) {
            0 => vec![ObjectRef::Thing(f.thing(row))],
            _ => Vec::new(),
        };
        // (The pick-ups are lit by the glowing brushes of the frame before.)
        f.frame();
        f.frame();
        let mut fresh = Frame {
            ed: Editor::load_doc(
                &fio_json::parse(r#"{"version":5,"brushes":[],"things":[]}"#).unwrap(),
                fio_editor::default_registry(None),
                EntityContext::deterministic(),
                || "2026-01-01T00:00:00".into(),
            )
            .unwrap(),
            scene: Scene::new(),
            pools: Default::default(),
            seen: None,
            map: None,
            session: None,
        };
        // (The same world, seen for the first time; its pictures are loaded.)
        std::mem::swap(&mut fresh.ed, &mut f.ed);
        fresh.scene.textures = f.scene.textures.take();
        fresh.scene.models = Some(assets().1);
        fresh.frame();
        fresh.frame();
        f.scene.textures = fresh.scene.textures.take();
        std::mem::swap(&mut fresh.ed, &mut f.ed);
        for (a, b) in f.drawn().iter().zip(fresh.drawn()) {
            assert_eq!(*a, b, "step {step}");
        }
    }
}

/// What the loops that are left cost (DATA_LAYOUT.md, "The renderer's rows"):
/// `cargo test --release -p fio-app --test frame_rows -- --ignored --nocapture`.
#[test]
#[ignore]
fn what_the_loops_left_cost() {
    use std::time::Instant;
    let median = |mut v: Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v[v.len() / 2]
    };
    for n in [10usize, 32] {
        let mut f = Frame::new(n);
        let things = f.ed.world.things.len();
        println!(
            "{things} things, {} brushes, {} lights, {} sprites, {} models",
            f.ed.world.brushes.len(),
            f.scene.lights.len(),
            f.scene.sprites.sprite_rows.len(),
            f.scene.models.as_ref().unwrap().instances.len()
        );
        // The scene's part of a frame after `change`, the eye at `eye`.
        let mut run = |what: &str, change: &mut dyn FnMut(&mut Editor, usize) -> [f64; 3]| {
            let took = (0..40).map(|i| {
                let eye = change(&mut f.ed, i);
                f.scene.sync(&mut f.ed.world, &[]);
                let t = Instant::now();
                f.scene.sync_entities(&f.ed.world, None, eye);
                let t = t.elapsed().as_secs_f64() * 1e6;
                let from = Instant::now();
                f.scene
                    .aux_lights
                    .sync(&root(), &mut f.ed.world, None, &[], 0, 0.0);
                (t, from.elapsed().as_secs_f64() * 1e6)
            });
            let (entities, glows): (Vec<_>, Vec<_>) = took.unzip();
            println!(
                "  {what:<34} entities {:8.1} us, glows {:6.1} us",
                median(entities),
                median(glows)
            );
        };
        let still = [300.0, 50.0, 400.0];
        run("nothing", &mut |_, _| still);
        run("the camera", &mut |_, i| [300.0 + i as f64, 50.0, 400.0]);
        let shift = |ed: &mut Editor, row: usize, i: usize| {
            let h = ed.world.things.handle(row);
            let p = ed.world.things.pos[row];
            let by = if i % 2 == 0 { 1.0 } else { -1.0 };
            ed.world
                .set_thing_pos(h, p + DVec3::from_array([by, 0.0, 0.0]));
            still
        };
        run("a monster moves", &mut |ed, i| shift(ed, things - 3, i));
        run("a light moves", &mut |ed, i| shift(ed, things - 8, i));
        let hide = |ed: &mut Editor, row: usize, i: usize| {
            let h = ed.world.things.handle(row);
            ed.world
                .set_thing_property(h, "hidden", Value::Bool(i % 2 == 0));
            still
        };
        run("a drum is hidden, shown", &mut |ed, i| {
            hide(ed, things - 6, i)
        });
        run("a decal is hidden, shown", &mut |ed, i| {
            hide(ed, things - 2, i)
        });
        run("a glowing brush is hidden, shown", &mut |ed, i| {
            let h = ed.world.brushes.handle(2);
            ed.world
                .set_brush_field(h, "hidden", Value::Bool(i % 2 == 0));
            still
        });
        run("a thing comes, goes", &mut |ed, i| {
            if i % 2 == 0 {
                let rec = ed.world.thing_record(3);
                ed.world.add_thing_record(&rec);
            } else {
                let last = ed.world.things.handle(ed.world.things.len() - 1);
                ed.world.remove_thing(last);
            }
            still
        });
        run("a decal comes, goes", &mut |ed, i| {
            if i % 2 == 0 {
                let rec = ed.world.thing_record(6);
                ed.world.add_thing_record(&rec);
            } else {
                let last = ed.world.things.handle(ed.world.things.len() - 1);
                ed.world.remove_thing(last);
            }
            still
        });
        run("the map's first thing goes, comes", &mut |ed, i| {
            if i % 2 == 0 {
                let first = ed.world.things.handle(0);
                let rec = ed.world.remove_thing(first).unwrap();
                ed.world.add_thing_record(&rec);
            }
            still
        });
        // As many gaps among the rows as there may be: some come in one
        // frame and go in the next.
        let some = fio_sim::entity_table::MOST_GAPS.max(things / 4) / 25;
        let pass = |ed: &mut Editor, i: usize, some: usize| {
            for _ in 0..some {
                if i % 2 == 0 {
                    let rec = ed.world.thing_record(0);
                    ed.world.add_thing_record(&rec);
                } else {
                    let last = ed.world.things.handle(ed.world.things.len() - 1);
                    ed.world.remove_thing(last);
                }
            }
            still
        };
        run(&format!("{some} come, go"), &mut |ed, i| pass(ed, i, some));
        run("the camera, with the gaps", &mut |_, i| {
            [300.0 + i as f64, 50.0, 400.0]
        });
        let (rows, numbered) = (f.scene.entities.count(), f.scene.entities.rows_version());
        let mut i = 0;
        let last = loop {
            pass(&mut f.ed, i, 1);
            i += 1;
            f.scene.sync(&mut f.ed.world, &[]);
            let from = Instant::now();
            f.scene.sync_entities(&f.ed.world, None, still);
            if f.scene.entities.rows_version() != numbered {
                break from.elapsed().as_secs_f64() * 1e6;
            }
        };
        println!("  {rows} rows; the frame that squeezes the gaps out {last:8.1} us");
        // The shadow lights, and a pool of casters.
        let lights: Vec<ShadowLight> = f
            .scene
            .lights
            .iter()
            .map(|l| ShadowLight {
                key: l.slot,
                packed: None,
                pos: [l.row[0], l.row[1], l.row[2]],
                radius: l.row[7],
                filter: [0.0; 3],
            })
            .collect();
        let time = |what: &str, f: &mut dyn FnMut(usize)| {
            let took = (0..200).map(|i| {
                let t = Instant::now();
                f(i);
                t.elapsed().as_secs_f64() * 1e6
            });
            println!("  {what:<34} {:8.2} us", median(took.collect()));
        };
        let mut picked = fio_app::shadow_maps::Picked::default();
        time("the nearest shadow lights, afresh", &mut |i| {
            picked.update(&lights, i as u64 + 1, [i as f64, 0.0, 0.0]);
        });
        time("the same, a step on", &mut |i| {
            picked.update(&lights, 200, [199.0 + i as f64 * 0.1, 0.0, 0.0])
        });
        let mut pool = CasterPool::default();
        pool.sync_brushes(f.scene.shadow_casters());
        time("a light's casters, by cell", &mut |i| {
            std::hint::black_box(pool.in_reach([i as f64 * 7.0, 50.0, 300.0], 300.0));
        });
        time("the same, every caster tried", &mut |i| {
            let l = [i as f64 * 7.0, 50.0, 300.0];
            let near = |e: &&fio_app::shadow_maps::Entry| {
                fio_app::shadow_maps::brush_in_reach(e.center, e.half, l, 300.0)
            };
            std::hint::black_box(pool.entries.values().filter(near).count());
        });
        time("the sun's framing box", &mut |_| {
            let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
            for c in f.scene.standing_shadow_casters() {
                for a in 0..3 {
                    lo[a] = lo[a].min(c.lo[a]);
                    hi[a] = hi[a].max(c.hi[a]);
                }
            }
            std::hint::black_box((lo, hi));
        });
    }
}

/// Two ways of the loops that stay, over as many rows as real maps have and
/// more (the most of any shipped map: 530 lights, 9,458 model props, 9,406
/// brushes, 5 Effects, 81 movers).
#[test]
#[ignore]
fn two_ways_of_the_loops_left() {
    use fio_app::cells::Cells;
    use std::collections::BTreeSet;
    use std::hint::black_box;
    use std::time::Instant;
    let time = |f: &mut dyn FnMut(usize)| {
        let mut took: Vec<f64> = (0..300)
            .map(|i| {
                let t = Instant::now();
                f(i);
                t.elapsed().as_secs_f64() * 1e6
            })
            .collect();
        took.sort_by(f64::total_cmp);
        took[took.len() / 2]
    };
    let mut seed = 3u64;
    let mut roll = move || {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (seed >> 40) as f32 / (1u64 << 24) as f32
    };
    for n in [8usize, 64, 530, 2000, 9500, 40000] {
        // As thick on the ground as the office map's.
        let across = (n as f32).sqrt() * 120.0;
        let balls: Vec<[f32; 4]> = (0..n)
            .map(|_| [roll() * across, roll() * 400.0, roll() * across, 40.0])
            .collect();
        // What of the models is within the view distance.
        let far = 3000.0f32;
        let eye = |i: usize| [across * 0.5 + i as f32, 60.0, across * 0.5];
        let all = time(&mut |i| {
            let e = eye(i);
            let near = |b: &&[f32; 4]| {
                (0..3).map(|k| (b[k] - e[k]).powi(2)).sum::<f32>().sqrt() - b[3] <= far
            };
            black_box(balls.iter().filter(near).count());
        });
        let mut cells = Cells::default();
        for (b, i) in balls.iter().zip(0u32..) {
            cells.insert([b[0], b[1], b[2]].map(f64::from), 40.0, i);
        }
        let mut found: Vec<u32> = Vec::new();
        let filed = time(&mut |i| {
            found.clear();
            cells.near(eye(i).map(f64::from), f64::from(far), |k| {
                found.extend_from_slice(k)
            });
            // (Drawn in the order they lie in.)
            found.sort_unstable();
            black_box(found.len());
        });
        // The box about them, one having moved.
        let whole = time(&mut |_| {
            let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
            for b in &balls {
                for a in 0..3 {
                    lo[a] = lo[a].min(b[a]);
                    hi[a] = hi[a].max(b[a]);
                }
            }
            black_box((lo, hi));
        });
        let mut edges: [BTreeSet<(u32, u32)>; 3] = Default::default();
        for (b, i) in balls.iter().zip(0u32..) {
            (0..3).for_each(|a| assert!(edges[a].insert((b[a].to_bits(), i))));
        }
        let sorted = time(&mut |i| {
            let (i, b) = (i as u32 % n as u32, balls[i % n]);
            for a in 0..3 {
                edges[a].remove(&(b[a].to_bits(), i));
                edges[a].insert((b[a].to_bits(), i));
                black_box((edges[a].first(), edges[a].last()));
            }
        });
        let lamps = time(&mut |_| {
            let lamps = balls.iter().map(|b| (1.0, f64::from(b[0]) + 1.0, [0.5; 3]));
            black_box(fio_app::hd::lamp_light(lamps));
        });
        println!(
            "{n:>6} rows: within the view {all:7.2} us, by cell {filed:7.2}; their box {whole:7.2}, kept sorted {sorted:6.2}; lamps' light {lamps:7.2}"
        );
    }
    // Glowing brushes and waters: one of them hidden or shown, and all their
    // rows laid out again by slot, or its own row taken out or put in.
    for n in [9usize, 100, 1024, 8192] {
        type Row = ([f32; 16], f32);
        let kept: std::collections::BTreeMap<u32, Row> = (0..n as u32)
            .map(|i| (i * 3, ([i as f32; 16], 1.0)))
            .collect();
        let (mut now, mut rows) = (kept.clone(), Vec::<Row>::new());
        let some = |i: usize| (i / 2 * 7 % n) as u32 * 3;
        let whole = time(&mut |i| {
            match i % 2 {
                0 => now.remove(&some(i)),
                _ => now.insert(some(i), kept[&some(i)]),
            };
            let fresh: Vec<Row> = now.values().copied().collect();
            if fresh.len() != rows.len() || fresh.iter().zip(&rows).any(|(a, b)| a != b) {
                rows = fresh;
            }
            black_box(rows.len());
        });
        let (mut now, mut rows) = (kept.clone(), kept.values().copied().collect::<Vec<_>>());
        let mut ids: Vec<u32> = kept.keys().copied().collect();
        let own = time(&mut |i| {
            let slot = some(i);
            match (i % 2, ids.binary_search(&slot)) {
                (0, Ok(at)) => {
                    now.remove(&slot);
                    ids.remove(at);
                    rows.remove(at);
                }
                (_, Err(at)) => {
                    now.insert(slot, kept[&slot]);
                    ids.insert(at, slot);
                    rows.insert(at, kept[&slot]);
                }
                _ => unreachable!(),
            }
            black_box(rows.len());
        });
        println!(
            "{n:>6} rows by slot, one comes or goes: all again {whole:7.2} us, its own {own:6.2}"
        );
    }
    // The Effects, each frame: explosions that are not playing.
    for n in [5usize, 100, 1000] {
        let things: Vec<String> = (0..n)
            .map(|i| {
                format!(
                    r#"{{"type":"effect","pos":[{i},0,0],"properties":{{"name":"E{i}","id":"e{i}","effect_type":"EXPLOSION"}}}}"#
                )
            })
            .collect();
        let doc = format!(
            r#"{{"version":5,"brushes":[],"things":[{}]}}"#,
            things.join(",")
        );
        let world = fio_world::World::from_level(&fio_json::parse(&doc).unwrap()).unwrap();
        let mut effects = fio_app::effects::Effects::default();
        effects.note_changes(None);
        let us = time(&mut |i| effects.sync(&world, None, [0.0; 3], i as f64 * 0.016, None));
        println!("{n:>6} idle Effects: {us:7.2} us a frame");
    }
}
