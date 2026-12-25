//! GUI-screen parity: what the player aims at on an in-world screen and
//! what pressing it does, tick by tick, against the scripted sessions under
//! `tests/diff/fixtures/gui` (`diff/python/emit_gui_fixtures.py`, oracle
//! `engine/logic_gui.py::LogicGui`).
//!
//! Per tick: `published_focus()` (`carrier`, face, `u`, `v`, the button or
//! list row under the cursor, pressed), every output fired
//! (`io_manager.fire_output`: `OnGuiFocus` / `OnGuiBlur`, `On<Button>`,
//! `On<List>Select` and row outputs, `OnGuiPress`, `OnGuiPage`, the keypad's
//! `OnCodeCorrect` / `OnCodeWrong`, and what they set off) and the sounds
//! asked for (the cursor's beep; with a pistol in hand, no shot while a
//! screen takes the fire button) and the ammunition. Everything is exact
//! but `u` and `v`, which come through the view's sines and cosines
//! (`fio_math::det`'s portable ones here, glibc's in Python): within 1e-9
//! of a canvas (bit-exact on the fixtures as emitted).

use fio_diff::{input_of, load_world, workspace_root};
use fio_json::Value;
use fio_sim::sounds::SoundRequest;
use fio_sim::PlaySession;
use fio_world::{ObjectRef, World};

fn fixtures() -> Vec<std::path::PathBuf> {
    let dir = workspace_root().join("tests/diff/fixtures/gui");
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

fn carrier_name(world: &World, c: ObjectRef) -> String {
    let rec = match c {
        ObjectRef::Brush(h) => world.brushes.record(h),
        ObjectRef::Thing(h) => world.things.row(h).map(|r| &world.things.props[r]),
    };
    rec.and_then(|r| r.get("name"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

fn text(v: &Value) -> Option<String> {
    v.as_str().map(str::to_string)
}

/// The fixture's focus `[name, face, u, v, hit, pressed]` against Rust's.
fn focus_agrees(
    world: &World,
    got: &Option<fio_sim::gui_runtime::Published>,
    want: &Value,
) -> bool {
    match (got, want) {
        (None, Value::Null) => true,
        (Some(p), Value::Array(w)) => {
            let num = |v: &Value| v.as_f64().unwrap();
            let hit = match &w[4] {
                Value::Null => None,
                Value::Array(h) => Some((num(&h[0]) as usize, num(&h[1]) as i64)),
                _ => return false,
            };
            carrier_name(world, p.carrier) == w[0].as_str().unwrap()
                && p.face == w[1].as_str().unwrap()
                && (p.u - num(&w[2])).abs() <= 1e-9
                && (p.v - num(&w[3])).abs() <= 1e-9
                && p.hit == hit
                && p.pressed == w[5].truthy()
        }
        _ => false,
    }
}

#[test]
fn gui_fixtures_replay() {
    let files = fixtures();
    assert!(
        files.len() >= 3,
        "GUI fixtures missing (run diff/python/emit_gui_fixtures.py)"
    );
    let (mut focused, mut pressed, mut fired) = (0usize, 0usize, 0usize);
    for path in files {
        let fixture = fio_json::parse_bytes(&std::fs::read(&path).unwrap()).unwrap();
        let map = fixture.get("map").and_then(Value::as_str).unwrap();
        let mut world = load_world(&workspace_root().join(map)).unwrap();
        let mut session = PlaySession::start(&mut world).expect("play");
        session.gameplay.state.outputs = Some(Vec::new());
        let mut frame_out = fio_sim::publish::Frame::default();
        for frame in fixture.get("frames").and_then(Value::as_array).unwrap() {
            let t = frame.get("t").and_then(Value::as_f64).unwrap() as u64;
            if t > 0 {
                session.step(&mut world, &input_of(frame));
                let now = session.clock;
                session.explosions.shake.amplitude(now);
                PlaySession::publish(&world, Some(&session), &mut frame_out);
                session.step_monster_ai(&mut world);
            }
            let focus = session.gui_focus();
            for io in frame
                .get("io")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let a = io.as_array().unwrap();
                let s = |k: usize| a[k].as_str().unwrap();
                session.fire_input(&mut world, s(0), s(1), s(2));
            }
            let want = frame.get("focus").unwrap();
            assert!(
                focus_agrees(&world, &focus, want),
                "{} tick {t}: focus\n  rust   {:?}\n  python {want:?}",
                path.display(),
                focus.as_ref().map(|p| (carrier_name(&world, p.carrier), p))
            );
            focused += usize::from(focus.is_some());
            pressed += usize::from(focus.as_ref().is_some_and(|p| p.pressed));

            let got: Vec<(String, String, Option<String>)> =
                std::mem::take(session.gameplay.state.outputs.as_mut().unwrap())
                    .into_iter()
                    // Rust only: a spawner's `OnSpawn` tells the new object's UUID.
                    .map(|(n, o, v)| {
                        let v = v.filter(|v| o != "OnSpawn" || !fio_logic::values::is_uuid(v));
                        (n, o, v)
                    })
                    .collect();
            let want: Vec<(String, String, Option<String>)> = frame
                .get("outputs")
                .and_then(Value::as_array)
                .unwrap()
                .iter()
                .map(|o| {
                    let a = o.as_array().unwrap();
                    (text(&a[0]).unwrap(), text(&a[1]).unwrap(), text(&a[2]))
                })
                .collect();
            assert_eq!(got, want, "{} tick {t}: outputs", path.display());
            fired += want.len();

            let got: Vec<Option<String>> = session
                .take_sounds()
                .iter()
                .map(|r| match r {
                    SoundRequest::Play(p) => Some(p.file.to_string()),
                    // (`Move` is Fio's own: Python never asked it.)
                    SoundRequest::Stop(_) | SoundRequest::Move(..) => None,
                })
                .collect();
            let want: Vec<Option<String>> = frame
                .get("sounds")
                .and_then(Value::as_array)
                .unwrap()
                .iter()
                .map(text)
                .collect();
            assert_eq!(got, want, "{} tick {t}: sounds", path.display());
            let ammo = frame.get("ammo").and_then(Value::as_f64).unwrap() as i64;
            assert_eq!(
                session.players.arms.ammo,
                ammo,
                "{} tick {t}: ammunition",
                path.display()
            );
        }
        session.stop(&mut world);
    }
    assert!(
        focused >= 400 && pressed >= 140 && fired >= 90,
        "the fixtures aim, press and fire ({focused} focused, {pressed} pressed, {fired} outputs)"
    );
}
