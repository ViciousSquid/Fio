//! A split-flap board's flaps against Python's
//! (`diff/python/emit_splitflap_quads_fixtures.py`), and the screens' moving
//! elements in Play.

use fio_app::gui_flap::board_quads;
use fio_app::gui_screens::{GuiScreens, PictureKey, GUI_DRAW_DISTANCE};
use fio_json::Value;
use fio_sim::input::TickInput;
use fio_sim::session::PlaySession;
use fio_sim::{gui, splitflap};
use fio_world::World;

#[test]
fn the_flaps_are_pythons() {
    let p = fio_diff::workspace_root().join("tests/diff/fixtures/splitflap_quads.json");
    let runs = fio_json::parse(&std::fs::read_to_string(p).unwrap()).unwrap();
    let mut seen = 0;
    for run in runs.as_array().unwrap() {
        let brush = run.get("brush").unwrap().as_object().unwrap();
        let face = run.get("face").unwrap().as_str().unwrap();
        let layout = gui::layout_for(brush, face).unwrap();
        let e = gui::elements(layout)[0].as_object().unwrap();
        let solver = fio_geometry::brush::GeoCache::default();
        let frame = gui::brush_face_frame(brush, face, Some(layout), &solver, None).unwrap();
        let (rows, cols, align, rate) = splitflap::board_shape(e);
        let key = splitflap::board_key(brush.get("id").unwrap().as_str().unwrap(), face, 0);
        let mut board: Option<splitflap::BoardMotion> = None;
        for m in run.get("moments").unwrap().as_array().unwrap() {
            let m = m.as_array().unwrap();
            let now = m[0].as_f64().unwrap();
            let cells = splitflap::board_cells(m[1].as_str().unwrap(), rows, cols, &align);
            let board = board.get_or_insert_with(|| splitflap::BoardMotion::new(cells.clone(), now));
            board.update(cells, now, rate, &key);
            let mut got = Vec::new();
            board_quads(&mut got, &frame, layout, e, board, now, [0.0, 90.0, 900.0]);
            let mut got: Vec<Vec<f64>> = got
                .iter()
                .map(|v| v.pos.iter().chain(&v.uv).chain(&v.shade[..1]).map(|&v| v as f64).collect())
                .collect();
            let mut want: Vec<Vec<f64>> = m[2]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect())
                .collect();
            assert_eq!(got.len(), want.len(), "{key} {now}");
            // The order differs (the falling flaps last): quad by quad.
            let order = |v: &mut Vec<Vec<f64>>| {
                let mut quads: Vec<Vec<Vec<f64>>> = v.chunks(6).map(<[_]>::to_vec).collect();
                let of = |q: &Vec<Vec<f64>>| {
                    let mean = |k: usize| q.iter().map(|v| v[k]).sum::<f64>();
                    [mean(3), mean(4), mean(0), mean(1), mean(2)].map(|v| (v * 100.0).round() as i64)
                };
                quads.sort_by_key(of);
                *v = quads.concat();
            };
            order(&mut got);
            order(&mut want);
            for (g, w) in got.iter().zip(&want) {
                assert!(g.iter().zip(w).all(|(a, b)| (a - b).abs() < 2e-3), "{key} {now}: {g:?} {w:?}");
                seen += 1;
            }
        }
    }
    assert!(seen > 500, "{seen}");
}

fn play(elements: &str) -> (World, PlaySession, GuiScreens) {
    let text = format!(
        r#"{{"brushes": [{{"id": "panel", "name": "Panel", "pos": [0, 100, 0], "size": [160, 120, 4],
            "textures": {{"north": "tools/gui.png"}},
            "gui_faces": {{"north": {{"size": [512, 384], "elements": [{elements}]}}}}}}],
          "things": [{{"type": "playerstart", "pos": [0, 48, 230],
            "properties": {{"name": "PlayerStart", "primary": true, "angle": 0}}}}]}}"#
    );
    let mut w = World::from_level(&fio_json::parse(&text).unwrap()).unwrap();
    let s = PlaySession::start(&mut w).unwrap();
    let screens = GuiScreens::new(&fio_sim::assets::default_project_root());
    (w, s, screens)
}

/// The eye in front of the panel.
const EYE: [f64; 3] = [0.0, 100.0, 300.0];
const EYE_BACK: [f64; 3] = [0.0, 100.0, -300.0];

fn eye_of(w: &mut World, s: &mut PlaySession, g: &mut GuiScreens) -> [f64; 3] {
    for eye in [EYE, EYE_BACK] {
        g.sync(w, Some(s), eye, GUI_DRAW_DISTANCE, 0.0);
        if !g.draws.is_empty() {
            return eye;
        }
    }
    panic!("the panel is not drawn");
}

/// A sign with nothing to press scrolls and blinks: by its uniform, with
/// nothing baked after the first picture; a paused clock holds it still.
#[test]
fn what_moves_is_moved_without_baking() {
    let (mut w, mut s, mut g) = play(
        r#"{"type": "text", "name": "Up", "rect": [0, 0, 256, 120], "text": "UP", "animation": "scroll_up", "anim_speed": 60},
           {"type": "text", "name": "Blink", "rect": [256, 192, 256, 96], "text": "ON", "animation": "blink", "anim_speed": 2},
           {"type": "text", "name": "Still", "rect": [0, 192, 256, 96], "text": "STILL"}"#,
    );
    let eye = eye_of(&mut w, &mut s, &mut g);
    assert_eq!(g.uploads.len(), 3, "the screen and its two moving elements");
    g.uploads.clear();
    let mut at = |g: &mut GuiScreens, now: f64| {
        g.sync(&mut w, Some(&mut s), eye, GUI_DRAW_DISTANCE, now);
        assert!(g.uploads.is_empty() && g.animating);
        g.version
    };
    at(&mut g, 0.4);
    assert_eq!(g.draws.len(), 2, "the blinking one is out");
    let u = g.draws[1].uniform;
    assert!(matches!(g.draws[1].picture, PictureKey::Element(_, _, 0)));
    assert_eq!(u.motion, [0.0, 0.2, 1.0, -1.0]);
    assert_eq!(u.quad, [0.0, 0.0, 0.5, 120.0 / 384.0]);
    let v = at(&mut g, 1.1);
    assert_eq!(g.draws.len(), 3);
    assert_eq!(at(&mut g, 1.1), v, "paused: nothing is drawn again");
}

/// A board at rest is worked out once; told another text, its flaps turn
/// with no picture baked.
#[test]
fn a_board_turns_without_baking() {
    let (mut w, mut s, mut g) =
        play(r#"{"type": "flapboard", "name": "Flaps", "rect": [0, 0, 512, 384], "rows": 2, "cols": 8, "text": "AB"}"#);
    let eye = eye_of(&mut w, &mut s, &mut g);
    let step = |w: &mut World, s: &mut PlaySession, g: &mut GuiScreens| {
        s.step(w, &TickInput::default());
        let now = s.render_clock();
        g.sync(w, Some(s), eye, GUI_DRAW_DISTANCE, now);
    };
    for _ in 0..2000 {
        step(&mut w, &mut s, &mut g);
        if g.draws.iter().any(|d| d.flaps) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(g.flap_verts.len(), 16 * 12, "every cell at rest");
    assert!(!g.animating);
    let (version, flaps) = (g.version, g.flaps_version);
    step(&mut w, &mut s, &mut g);
    assert_eq!((g.version, g.flaps_version), (version, flaps), "at rest nothing is done");
    g.uploads.clear();
    let h = w.brushes.handle(0);
    let mut faces = w.brushes.record(h).unwrap().get("gui_faces").unwrap().clone();
    let e = faces.as_object_mut().unwrap().get_mut("north").unwrap().as_object_mut().unwrap();
    let Some(Value::Array(e)) = e.get_mut("elements") else { panic!() };
    e[0].as_object_mut().unwrap().insert("text", Value::Str("DEF".into()));
    w.set_brush_field(h, "gui_faces", faces);
    let mut turned = 0;
    for _ in 0..180 {
        step(&mut w, &mut s, &mut g);
        turned += usize::from(g.animating && g.flap_verts.len() > 16 * 12);
        assert!(g.uploads.is_empty(), "nothing baked");
    }
    assert!(turned > 20, "{turned}");
    assert!(!g.animating);
    assert_eq!(g.flap_verts.len(), 16 * 12);
}
