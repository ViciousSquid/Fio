//! Effect render-row parity: `tests/diff/fixtures/effect_render`
//! (`diff/python/emit_effect_render_fixtures.py`) replays the explosion
//! fixtures' sessions (barrels damaged, set burning, chain-reacting and
//! hit by rockets; Effects exploded by their input) and records, after each
//! tick's publication, what Python's renderers read of the Effects: each
//! Effect row's family, whether it is drawn and its light (the explosions'
//! flash, the fires' flicker), the EXPLOSION instance rows
//! (`explosion_rows.py`), the particle emitter rows, the fires' heat-haze
//! rows and each fire's GIF frame. Every number must be the oracle's
//! exactly (`float32` bits): no slack.

use fio_diff::{input_of, load_world, workspace_root};
use fio_json::Value;
use fio_sim::effect_render::{fire_frame, EffectTable};
use fio_sim::PlaySession;

fn fixtures() -> Vec<std::path::PathBuf> {
    let dir = workspace_root().join("tests/diff/fixtures/effect_render");
    let mut out: Vec<_> = std::fs::read_dir(dir)
        .map(|d| {
            d.filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.extension().is_some_and(|e| e == "json"))
                .collect()
        })
        .unwrap_or_default();
    out.sort();
    out
}

fn floats(v: &Value) -> Vec<f32> {
    v.as_array().unwrap().iter().map(|x| x.as_f64().unwrap() as f32).collect()
}

fn rows(v: &Value) -> Vec<Vec<f32>> {
    v.as_array().unwrap().iter().map(floats).collect()
}

/// Bitwise, but `-0.0 == 0.0` (JSON keeps no sign of a zero NumPy wrote
/// as `0.0` either way) -- and NaN equals NaN.
fn same(a: &[f32], b: &[f32]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x == y || (x.is_nan() && y.is_nan()))
}

fn same_rows(a: &[Vec<f32>], b: &[Vec<f32>]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| same(x, y))
}

#[test]
fn effect_render_rows_replay_exactly() {
    let files = fixtures();
    assert!(files.len() >= 4, "effect render fixtures missing (run diff/python/emit_effect_render_fixtures.py)");
    let (mut explosions, mut particles, mut hazes, mut frames_seen, mut flashes) = (0, 0, 0, 0, 0);
    for path in files {
        let fixture = fio_json::parse_bytes(&std::fs::read(&path).unwrap()).unwrap();
        let map = fixture.get("map").and_then(Value::as_str).unwrap();
        let camera = floats(fixture.get("camera").unwrap());
        let camera_xz = Some((camera[0] as f64, camera[2] as f64));
        let origin = fixture.get("origin").and_then(Value::as_f64).unwrap();
        let fire01 = floats(fixture.get("fire01").unwrap());
        let mut world = load_world(&workspace_root().join(map)).unwrap();
        let mut session = PlaySession::start(&mut world).expect("play");
        let mut table = EffectTable::new(origin);
        // The renderer's way: only the things the journal names are read
        // again; it must hold the same rows as a full read every frame.
        let mut journalled = EffectTable::new(origin);
        let cursor = world.subscribe_things(fio_world::journal::ALL);
        journalled.sync(&world, Some(&session.explosions.effects), None);
        for frame in fixture.get("frames").and_then(Value::as_array).unwrap() {
            let t = frame.get("t").and_then(Value::as_f64).unwrap() as u64;
            session.step(&mut world, &input_of(frame));
            session.step_monster_ai(&mut world);
            let now = session.clock;
            // As the renderer: re-resolved when things came or went, the
            // store's rows when its generation moved, the clock's share.
            table.sync(&world, Some(&session.explosions.effects), None);
            table.advance(now, true);
            let changed: Vec<u32> = match world.drain_things(cursor) {
                fio_world::journal::Drained::Rows(rows) => rows.into_iter().map(|(s, _)| s).collect(),
                fio_world::journal::Drained::Overflow => panic!("journal overflow"),
            };
            journalled.sync(&world, Some(&session.explosions.effects), Some(&changed));
            journalled.advance(now, true);
            assert_eq!(journalled.rows, table.rows, "journal-driven rows differ from a full read");
            let want = frame.get("render").unwrap();
            let at = format!("{} tick {t}", path.display());

            let effects = want.get("effects").and_then(Value::as_array).unwrap();
            assert_eq!(effects.len(), table.rows.len(), "{at}: Effect rows");
            for (e, row) in effects.iter().zip(&table.rows) {
                let name = e.get("name").and_then(Value::as_str).unwrap();
                let r = world.things.row(row.thing).unwrap();
                let got_name = world.things.props[r].get("name").and_then(Value::as_str).unwrap_or("");
                assert_eq!(got_name, name, "{at}: row order");
                let who = format!("{at}: {name}");
                assert_eq!(e.get("family").and_then(Value::as_f64).unwrap() as u8, row.family, "{who}: family");
                assert_eq!(e.get("alive").and_then(Value::as_bool).unwrap(), row.alive, "{who}: alive");
                assert_eq!(e.get("light_on").and_then(Value::as_bool).unwrap(), row.light_on, "{who}: light on");
                let light = floats(e.get("light").unwrap());
                assert!(
                    same(&light, &[row.light_intensity, row.look.params[3]]),
                    "{who}: light {light:?} rust {} {}",
                    row.light_intensity,
                    row.look.params[3]
                );
                assert!(same(&floats(e.get("light_colour").unwrap()), &row.look.light_colour), "{who}: light colour");
                assert!(same(&floats(e.get("pos").unwrap()), &row.pos), "{who}: pos");
                if row.light_on && row.family == 1 {
                    flashes += 1;
                }
            }

            let got: Vec<Vec<f32>> = table.explosion_rows(camera_xz).iter().map(|r| r.to_vec()).collect();
            let want_rows = rows(want.get("explosions").unwrap());
            assert!(same_rows(&got, &want_rows), "{at}: explosion rows\n  rust   {got:?}\n  python {want_rows:?}");
            explosions += got.len();

            let got: Vec<Vec<f32>> = table.particle_rows(now, camera_xz).iter().map(|r| r.to_vec()).collect();
            let want_rows = rows(want.get("particles").unwrap());
            assert!(same_rows(&got, &want_rows), "{at}: particle rows\n  rust   {got:?}\n  python {want_rows:?}");
            particles += got.len();

            let got: Vec<Vec<f32>> = table.haze_rows(camera_xz).iter().map(|r| r.to_vec()).collect();
            let want_rows = rows(want.get("haze").unwrap());
            assert!(same_rows(&got, &want_rows), "{at}: haze rows\n  rust   {got:?}\n  python {want_rows:?}");
            hazes += got.len();

            for pair in want.get("fire_frames").and_then(Value::as_array).unwrap() {
                let p = pair.as_array().unwrap();
                let (slot, index) = (p[0].as_f64().unwrap() as usize, p[1].as_f64().unwrap() as usize);
                let h = world.things.handle(slot);
                let row = table.rows.iter().find(|r| r.thing == h).expect("a fire's row");
                assert_eq!(fire_frame(row.elapsed, row.phase, &fire01, true), index, "{at}: fire frame of slot {slot}");
                frames_seen += 1;
            }

            for io in frame.get("io").and_then(Value::as_array).into_iter().flatten() {
                let a = io.as_array().unwrap();
                let s = |k: usize| a[k].as_str().unwrap();
                session.fire_input(&mut world, s(0), s(1), s(2));
            }
        }
        session.stop(&mut world);
    }
    assert!(explosions > 100 && particles > 100 && hazes > 50 && frames_seen > 50 && flashes > 50,
            "the fixtures draw fireballs, emitters, haze and fires ({explosions}, {particles}, {hazes}, {frames_seen}, {flashes})");
}
