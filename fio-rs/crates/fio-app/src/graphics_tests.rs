use super::*;
use crate::settings::{set_ini, Form};

/// Not a low-power machine, and one.
const DESKTOP: bool = false;
const BOARD: bool = true;

/// While Classic draws, whose Automatics are a low-power machine's on one.
fn classic(text: &str, machine: bool) -> Graphics {
    Graphics::read_on(text, machine)[0]
}

fn ini(key: &str, value: &str) -> String {
    format!("[Renderer]\n{key} = {value}\n")
}

/// What Fio drew before there was a choice, value for value.
#[test]
fn all_automatic_is_as_it_always_was() {
    let [g, advanced] = Graphics::read_on("", DESKTOP);
    assert_eq!(g, Graphics::default());
    // Both renderers, but for how each has always smoothed its edges.
    let smooth = |g: Graphics| g.get(Knob::Antialiasing);
    assert_eq!((smooth(g), smooth(advanced)), (0.0, 1.0));
    let mut same = advanced;
    same.set(Knob::Antialiasing, 0.0);
    assert_eq!(same, g);
    assert_eq!(g.limit(crate::hd::HD_HIGH), crate::hd::HD_HIGH);
    assert_eq!(
        g.get(Knob::ShadowSize),
        crate::shadow_maps::SHADOW_MAP_SIZE as f32
    );
    assert_eq!(
        g.get(Knob::ShadowLimit),
        crate::shadow_maps::SHADOW_MAP_SIZE_MAX
    );
    assert_eq!(
        g.get(Knob::ShadowLamps) as usize,
        crate::shadow_maps::MAX_SHADOW_LIGHTS
    );
    assert_eq!(
        g.get(Knob::Mirrors) as usize,
        crate::mirror_views::MAX_MIRRORS
    );
    assert_eq!(g.get(Knob::SkySize) as u32, crate::sky::CUBE_SIZE);
    assert_eq!(g.get(Knob::Parallax), crate::hd_material::PARALLAX_DEFAULT);
    assert_eq!((g.get(Knob::LodBias), g.get(Knob::Anisotropy)), (0.0, 0.0));
    let look = crate::hd::Look::default();
    assert_eq!(g.look(look), look);
    assert_eq!(g.drawn_size([1283, 771]), [1283, 771]);
    assert_eq!(g.frame_time(), None);
    let at_most: [(Knob, f32); 5] = [
        (Knob::ShadowEdges, 2.0),
        (Knob::Water, 2.0),
        (Knob::FogVolumes, 3.0),
        (Knob::ModelDistance, 100.0),
        (Knob::Grass, 100.0),
    ];
    for (k, v) in at_most {
        assert_eq!(g.get(k), v, "{k:?}");
    }
    assert!(ROWS
        .iter()
        .all(|r| r.shaders.iter().all(|s| !g.leaves_out(s))));
}

#[test]
fn every_row_is_whole() {
    for (i, r) in ROWS.iter().enumerate() {
        assert_eq!(r.knob as usize, i, "{}", r.key);
        let combo = matches!(r.place, Place::Quality | Place::Own);
        assert_eq!(r.label.ends_with(':'), combo, "{}", r.key);
        assert!(r.tip.len() > 20 && !r.label.contains("auto"), "{}", r.key);
        if r.place == Place::Feature {
            // A checkbox's two words are its full value and none.
            let follows = r.auto == [FOLLOWS; 3];
            assert_eq!(follows, r.knob == Knob::Radiosity);
            let full = if follows { 1.0 } else { r.auto[0] };
            assert!(full > 0.0 && r.auto[2] == r.auto[0], "{}", r.key);
            assert_eq!(r.value(r.switched(true), 0.0), full, "{}", r.key);
            assert_eq!(r.value(r.switched(false), 1.0), 0.0, "{}", r.key);
        }
        assert!(
            ROWS.iter().filter(|o| o.key == r.key).count() == 1,
            "{}",
            r.key
        );
        for v in r
            .auto
            .into_iter()
            .filter(|v| r.with_shadows.is_none() && *v != FOLLOWS)
        {
            assert!(
                r.choices.iter().any(|c| c.value == v),
                "{} has no name for {v}",
                r.key
            );
        }
        for (k, c) in r
            .choices
            .iter()
            .enumerate()
            .filter(|(_, c)| !c.stored.is_empty())
        {
            assert_eq!(r.pick(c.stored), Pick::Listed(k), "{} {}", r.key, c.stored);
        }
    }
}

/// Every value of every row, through the window's form and the file.
#[test]
fn every_row_goes_through_the_file_and_back() {
    let before = "; mine\n[Renderer]\nsomething_else = 7\n\n[Other]\nbloom = kept\n";
    for r in ROWS.iter().filter(|r| r.place != Place::Own) {
        for c in r.choices.iter().filter(|c| !c.stored.is_empty()) {
            let mut form = Form::load(before);
            assert_eq!(form.get(SECTION, r.key), AUTO);
            form.set(SECTION, r.key, c.stored.into());
            let out = form.apply(before);
            assert_eq!(get_ini(&out, SECTION, r.key).as_deref(), Some(c.stored));
            assert_eq!(Form::load(&out), form, "{} {}", r.key, c.stored);
            for machine in [DESKTOP, BOARD] {
                let auto = Graphics::read_on(before, machine);
                for (g, auto) in Graphics::read_on(&out, machine).into_iter().zip(auto) {
                    assert_eq!(g.get(r.knob), c.value, "{} {} by hand", r.key, c.stored);
                    // The other rows stay as they were (but for those that go
                    // with Shadow quality).
                    let goes = |o: &Row| r.knob == Knob::ShadowSize && o.with_shadows.is_some();
                    for o in ROWS.iter().filter(|o| o.knob != r.knob && !goes(o)) {
                        assert_eq!(g.get(o.knob), auto.get(o.knob), "{} moved {}", r.key, o.key);
                    }
                }
            }
            for line in before.lines() {
                assert!(out.lines().any(|l| l == line), "lost {line:?}");
            }
            // Back to Automatic: the key stays, and says so.
            form.all_automatic();
            let back = form.apply(&out);
            assert_eq!(get_ini(&back, SECTION, r.key).as_deref(), Some(AUTO));
            assert_eq!(
                Graphics::read_on(&back, BOARD),
                Graphics::read_on("", BOARD)
            );
        }
    }
}

/// OK without a choice leaves no key of these behind in a file without one.
#[test]
fn automatic_writes_nothing_new() {
    let out = Form::load("").apply("");
    let keys = ROWS.iter().map(|r| r.key);
    for key in keys.chain(["texture_memory", LOW_POWER_KEY]) {
        assert_eq!(get_ini(&out, SECTION, key), None, "{key}");
    }
}

/// Files from before the table: Python's, and the console's numbers.
#[test]
fn what_older_files_say_still_counts() {
    let read = |key: &str, v: &str| classic(&ini(key, v), BOARD);
    assert_eq!(
        read("shadow_map_size", "1024").get(Knob::ShadowSize),
        1024.0
    );
    assert_eq!(read("shadow_map_size", "700").get(Knob::ShadowSize), 700.0);
    assert_eq!(
        read("shadow_map_size", "9000").get(Knob::ShadowSize),
        2048.0
    );
    assert_eq!(read("sky_cubemap_size", "10").get(Knob::SkySize), 64.0);
    assert_eq!(read("parallax", "1.7").get(Knob::Parallax), 1.7);
    assert_eq!(
        read("parallax", "99").get(Knob::Parallax),
        crate::hd_material::PARALLAX_MAX
    );
    assert_eq!(read("lodbias", "-3").get(Knob::LodBias), -3.0);
    for (v, want) in [("1", 2.0), ("3", 2.0), ("7.9", 4.0), ("99", 16.0)] {
        assert_eq!(read("anisotropy", v).get(Knob::Anisotropy), want, "{v}");
    }
    // Its old "Default" is Automatic, as is what cannot be read.
    let auto = classic("", BOARD);
    for (key, v) in [
        ("anisotropy", "0"),
        ("parallax", "nan"),
        ("bloom", "maybe"),
        ("mirrors", "3"),
    ] {
        assert_eq!(read(key, v), auto, "{key} = {v}");
    }
    // A number of the console's own goes through the window unharmed.
    let text = ini("parallax", "1.7");
    assert_eq!(
        Form::load(&text)
            .apply(&text)
            .matches("parallax = 1.7")
            .count(),
        1
    );
    // configparser's other words for a switch.
    assert!(!classic(&ini("bloom", "no"), DESKTOP).on(Knob::Bloom));
    assert!(read("bloom", "ON").on(Knob::Bloom));
}

#[test]
fn low_power_is_the_users_word_or_the_machines() {
    let haze = |text: &str, m: bool| classic(text, m).on(Knob::HeatHaze);
    assert!(haze("", DESKTOP) && !haze("", BOARD));
    assert!(!haze(&ini(LOW_POWER_KEY, "True"), DESKTOP));
    assert!(haze(&ini(LOW_POWER_KEY, "False"), BOARD));
    assert!(!haze(&ini(LOW_POWER_KEY, "auto"), BOARD));
    // By hand, both ways.
    let forced = ini(LOW_POWER_KEY, "True") + "heat_haze = True\nrender_scale = 200\n";
    assert!(haze(&forced, BOARD));
    assert_eq!(classic(&forced, BOARD).drawn_size([100, 50]), [200, 100]);
    let spared = ini("heat_haze", "False");
    assert!(!haze(&spared, DESKTOP));
    let form = Form::load(&ini(LOW_POWER_KEY, "yes"));
    assert_eq!(
        (form.get(SECTION, LOW_POWER_KEY), form.low_power()),
        ("True", true)
    );
}

/// Advanced's Automatic knows no low power, neither the machine's nor the
/// user's, and what is set by hand counts in it too.
#[test]
fn advanced_is_in_full_on_every_machine() {
    let full = Graphics::read_on("", DESKTOP)[1];
    for m in [DESKTOP, BOARD] {
        for low in ["auto", "True", "False"] {
            let g = Graphics::read_on(&ini(LOW_POWER_KEY, low), m)[1];
            assert_eq!(g, full, "{m} {low}");
            assert_eq!(g.limit(crate::hd::HD_HIGH), crate::hd::HD_HIGH);
        }
    }
    let less = Graphics::read_on(&ini("shadow_map_size", "256"), BOARD)[1];
    let sun = less.limit(crate::hd::HD_HIGH).shadow_size;
    assert_eq!((less.get(Knob::ShadowSize), sun), (256.0, 1024));
}

/// One drop-down for the shadows: what has no row of its own goes with it,
/// unless the file says otherwise.
#[test]
fn shadow_quality_brings_the_edges_and_the_suns_size() {
    use Knob::{ShadowEdges, ShadowLimit, SunShadowSize};
    let of = |g: Graphics| [ShadowLimit, ShadowEdges, SunShadowSize].map(|k| g.get(k));
    for (size, want) in [
        ("256", [512.0, 0.0, 1024.0]),
        ("512", [1024.0, 1.0, 1024.0]),
        ("700", [1024.0, 1.0, 1024.0]),
        ("1024", [4096.0, 2.0, 2048.0]),
        ("2048", [4096.0, 2.0, 4096.0]),
    ] {
        let g = Graphics::read_on(&ini("shadow_map_size", size), BOARD);
        assert_eq!(g.map(of), [want; 2], "{size}");
    }
    assert_eq!(of(classic("", BOARD)), [1024.0, 1.0, 1024.0]);
    let text = ini("shadow_map_size", "256") + "shadow_edges = 2\n";
    assert_eq!(of(classic(&text, DESKTOP)), [512.0, 2.0, 1024.0]);
}

/// Fio never takes a map's shadows away: no Automatic comes to none, and the
/// switch is on until the user turns it off.
#[test]
fn shadows_are_never_switched_off_by_fio() {
    for m in [DESKTOP, BOARD] {
        for low in ["auto", "True", "False"] {
            for g in Graphics::read_on(&ini(LOW_POWER_KEY, low), m) {
                for k in [
                    Knob::ShadowSize,
                    Knob::ShadowLimit,
                    Knob::ShadowLamps,
                    Knob::SunShadows,
                    Knob::SunShadowSize,
                ] {
                    assert!(g.on(k), "{k:?}");
                }
                assert_eq!(g.get(Knob::ShadowLamps), 8.0, "nor from any one lamp");
            }
        }
    }
    let on = crate::shadow_maps::read_settings;
    assert!(on("") && on(&ini(LOW_POWER_KEY, "True")) && !on(&ini("shadows_enabled", "False")));
    let mut form = Form::load(&ini("shadows_enabled", "False"));
    form.all_automatic();
    assert_eq!(form.get(SECTION, "shadows_enabled"), "True");
}

#[test]
fn a_switch_limits_the_look_and_never_adds_to_it() {
    let own = crate::hd::HD_HIGH;
    let mut g = Graphics::default();
    for k in [
        Knob::Bloom,
        Knob::AmbientOcclusion,
        Knob::ScreenReflections,
        Knob::SunShafts,
        Knob::CloudShadows,
        Knob::SunShadows,
    ] {
        g.set(k, 0.0);
    }
    let p = g.limit(own);
    assert_eq!(
        (p.bloom, p.ambient_occlusion, p.reflections),
        (0.0, 0.0, false)
    );
    assert_eq!(
        (p.sun_shafts, p.cloud_shadows, p.shadow_size),
        (0.0, 0.0, 0)
    );
    let look = crate::hd::Look {
        bloom: 0.7,
        ao: 0.4,
        ..Default::default()
    };
    let fx = crate::hd::Effects::new(&look, &p);
    assert!(!fx.resolves() && fx.bloom == 0.0);
    // On is the map's own strength.
    let fx = crate::hd::Effects::new(&look, &Graphics::default().limit(own));
    assert_eq!(fx, crate::hd::Effects::new(&look, &own));
    // The last pass's: nothing to work out.
    g.set(Knob::FilmGrain, 0.0);
    g.set(Knob::Vignette, 0.0);
    let look = crate::hd::Look {
        grain: 0.3,
        vignette: 0.4,
        ..look
    };
    let left = g.look(look);
    assert_eq!((left.grain, left.vignette, left.bloom), (0.0, 0.0, 0.7));
    // `--hd-preset`'s own values stand.
    let asked = crate::hd::HdPreset {
        ssr_steps: 9,
        bloom: 0.5,
        ..own
    };
    assert_eq!(Graphics::default().limit(asked), asked);
}

#[test]
fn a_feature_that_is_off_has_no_pipeline_made_ahead() {
    for r in ROWS.iter().filter(|r| !r.shaders.is_empty()) {
        let mut g = Graphics::default();
        g.set(r.knob, 0.0);
        for s in r.shaders {
            assert!(g.leaves_out(s) && g.leaves_out(&format!("{s}_hd")), "{s}");
        }
        assert!(!g.leaves_out("fs") && !g.leaves_out("compose_fs"));
    }
}

#[test]
fn the_render_scale_stays_within_what_a_card_takes() {
    let at = |v: f32, size| {
        let mut g = Graphics::default();
        g.set(Knob::RenderScale, v);
        g.drawn_size(size)
    };
    assert_eq!(at(50.0, [1280, 801]), [640, 401]);
    assert_eq!(at(200.0, [5000, 100]), [8192, 164]);
    assert_eq!(at(50.0, [1, 1]), [1, 1]);
    let text = set_ini("", SECTION, "frame_limit", "60");
    let t = classic(&text, DESKTOP).frame_time().unwrap();
    assert!((t.as_secs_f64() - 1.0 / 60.0).abs() < 1e-6);
}
