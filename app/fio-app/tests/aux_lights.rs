//! The emissive brushes' and screens' lights against Python's
//! (`tests/diff/fixtures/aux_lights`, written by
//! `diff/python/emit_aux_light_fixtures.py`).

use fio_app::aux_lights::{
    auto_radius, colour_class, group, light_colour, shape, AuxLights, ColourClass, Screen, Shows,
};
use fio_app::gui_screens::{GuiScreens, GUI_DRAW_DISTANCE};
use fio_app::scene::LightRow;
use fio_json::Value;

fn fixture() -> Value {
    let p = fio_diff::workspace_root().join("tests/diff/fixtures/aux_lights/cases.json");
    fio_json::parse_bytes(&std::fs::read(p).unwrap()).unwrap()
}

fn list(v: &Value) -> &[Value] {
    v.as_array().unwrap()
}

fn num(v: &Value) -> f64 {
    v.as_f64().unwrap()
}

fn nums<const N: usize>(v: &Value) -> [f64; N] {
    std::array::from_fn(|i| num(&list(v)[i]))
}

/// A row as Python has it: position, colour, intensity, radius, size,
/// volume, offset.
fn flat(v: &Value) -> Vec<f64> {
    list(v)
        .iter()
        .flat_map(|v| match v {
            Value::Array(a) => a.iter().map(num).collect(),
            v => vec![num(v)],
        })
        .collect()
}

fn ours((r, size): &(LightRow, f32)) -> Vec<f64> {
    let r = r.map(f64::from);
    let volume = r[15] > 0.0;
    let offset = [0, 1, 2].map(|k| if volume { r[k] - r[8 + k] } else { 0.0 });
    let mut out = vec![
        r[0],
        r[1],
        r[2],
        r[4],
        r[5],
        r[6],
        r[3],
        r[7],
        f64::from(*size),
    ];
    out.extend(&r[12..]);
    out.extend(offset);
    out
}

/// The same lights in any order; `colour`: how far a colour may be off.
fn compare(got: &[(LightRow, f32)], want: &[Value], colour: f64, at: &str) {
    assert_eq!(got.len(), want.len(), "{at}");
    let mut left: Vec<Vec<f64>> = want.iter().map(flat).collect();
    for g in got {
        let g = ours(g);
        let near = |w: &Vec<f64>| {
            g.iter().zip(w).enumerate().all(|(i, (a, b))| {
                let most = if (3..6).contains(&i) {
                    colour
                } else {
                    1e-3 + b.abs() * 1e-5
                };
                (a - b).abs() <= most
            })
        };
        let i = left
            .iter()
            .position(near)
            .unwrap_or_else(|| panic!("{at}: {g:?} not in {left:#?}"));
        left.swap_remove(i);
    }
}

#[test]
fn colours_and_their_bins_as_pythons() {
    for c in list(fixture().get("colours").unwrap()) {
        let c = list(c);
        let mean = nums::<3>(&c[0]);
        let (got, want) = (light_colour(mean), nums::<3>(&c[1]));
        assert!((0..3).all(|k| (got[k] - want[k]).abs() < 1e-9), "{c:?}");
        let bin = list(&c[2]);
        let n = |i: usize| bin[i].as_i64().unwrap();
        let want = match bin[0].as_str().unwrap() {
            "dark" => ColourClass::Dark,
            "grey" => ColourClass::Grey(n(1)),
            _ => ColourClass::Hue(n(1), n(2)),
        };
        assert_eq!(colour_class(mean), want, "{c:?}");
    }
}

#[test]
fn screens_share_lights_as_pythons() {
    for (i, case) in list(fixture().get("groups").unwrap()).iter().enumerate() {
        let case = list(case);
        let screens: Vec<Screen> = list(&case[0])
            .iter()
            .map(|s| {
                let s = list(s);
                let a = num(&s[1]).to_radians();
                let (width, height, setting) = (num(&s[2]), num(&s[3]), num(&s[5]));
                Screen {
                    centre: nums(&s[0]),
                    normal: [a.sin(), 0.0, a.cos()],
                    right: [a.cos(), 0.0, -a.sin()],
                    up: [0.0, 1.0, 0.0],
                    width,
                    height,
                    intensity: num(&s[4]),
                    radius: if setting > 0.0 {
                        setting
                    } else {
                        auto_radius(width * height)
                    },
                    shows: Shows::Still(nums(&s[6])),
                }
            })
            .collect();
        let got: Vec<_> = group(&screens)
            .iter()
            .map(|g| shape(&screens, g, 0.0))
            .collect();
        compare(&got, list(&case[1]), 1e-5, &format!("case {i}"));
    }
}

/// Shipped maps' lights as the editor shows them. The bakes are Rust's own
/// (its text is not Pillow's to the pixel), so a screen's colour may differ a
/// little.
#[test]
fn shipped_maps_are_lit_as_pythons() {
    let doc = fixture();
    let root = fio_sim::assets::default_project_root();
    // Measure at once.
    fio_app::clock::set_scripted(0.0);
    for (name, want) in doc.get("maps").unwrap().as_object().unwrap().iter() {
        let map = if &**name == "made" {
            doc.get("made").unwrap().clone()
        } else {
            fio_json::parse_bytes(
                &fio_format::pack_maps::read(&fio_diff::map_file(
                    &root.join(format!("maps/{}.json", &**name)),
                ))
                .unwrap(),
            )
            .unwrap()
        };
        let mut world = fio_editor::Editor::load_doc(
            &map,
            fio_editor::default_registry(None),
            fio_entities::EntityContext::deterministic(),
            || "2026-01-01T00:00:00".into(),
        )
        .unwrap()
        .world;
        let mut screens = GuiScreens::new(&root);
        let mut lights = AuxLights::new();
        screens.sync(&mut world, None, [0.0; 3], GUI_DRAW_DISTANCE, 0.0);
        lights.sync(
            &root,
            &mut world,
            None,
            &screens.emitters,
            screens.emitters_version,
            0.0,
        );
        let version = lights.version;
        let want = list(want);
        let brushes = list(&want[0]).len();
        let got: Vec<_> = lights
            .rows
            .iter()
            .copied()
            .zip(lights.sizes.iter().copied())
            .collect();
        println!("{} {} {}", &**name, brushes, got.len());
        assert_eq!(got.len(), brushes + list(&want[1]).len(), "{}", &**name);
        compare(&got[..brushes], list(&want[0]), 1e-5, name);
        compare(&got[brushes..], list(&want[1]), 0.15, name);
        // Nothing changed: nothing to pack again.
        screens.sync(&mut world, None, [50.0; 3], GUI_DRAW_DISTANCE, 0.1);
        lights.sync(
            &root,
            &mut world,
            None,
            &screens.emitters,
            screens.emitters_version,
            0.0,
        );
        assert_eq!(lights.version, version, "{}", &**name);
    }
}
