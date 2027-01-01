use super::*;
use crate::quality::{KEY, LOW_POWER_KEY};
use crate::settings::{set_ini, Form};

/// What suits a desktop, and a small board.
const DESKTOP: Quality = Quality::High;
const BOARD: Quality = Quality::Low;

fn read(text: &str, suits: Quality) -> Graphics {
    Graphics::read_on(text, suits)
}

fn ini(key: &str, value: &str) -> String {
    format!("[Renderer]\n{key} = {value}\n")
}

/// High is what Fio drew before there was a choice, value for value.
#[test]
fn high_is_as_it_always_was() {
    let g = read("", DESKTOP);
    assert_eq!(g, Graphics::default());
    assert_eq!(g.lighting(), Lighting::Full);
    assert_eq!(g.get(Knob::Antialiasing), 1.0);
    assert_eq!(g.limit(crate::hd::HD_HIGH), crate::hd::HD_HIGH);
    assert_eq!(
        g.get(Knob::ShadowSize),
        crate::shadow_maps::SHADOW_MAP_SIZE as f32
    );
    assert_eq!(
        g.get(Knob::ShadowLimit),
        crate::shadow_maps::SHADOW_MAP_SIZE_MAX
    );
    assert_eq!(g.get(Knob::ShadowLamps), 2.0);
    assert_eq!(
        g.get(Knob::Mirrors) as usize,
        crate::mirror_views::MAX_MIRRORS
    );
    assert_eq!(g.get(Knob::SkySize) as u32, crate::sky::CUBE_SIZE);
    assert_eq!(g.get(Knob::Parallax), crate::hd_material::PARALLAX_DEFAULT);
    let filter = g.get(Knob::Anisotropy) as u16;
    assert_eq!(filter, crate::settings::surface_anisotropy(0));
    assert_eq!(g.get(Knob::LodBias), 0.0);
    let look = crate::hd::Look::default();
    assert_eq!(g.look(look), look);
    assert_eq!(g.drawn_size([1283, 771]), [1283, 771]);
    assert_eq!(g.inner_size([1283, 771]), [1283, 771]);
    assert_eq!(g.frame_time(), None);
    let at_most: [(Knob, f32); 12] = [
        (Knob::ShadowEdges, 2.0),
        (Knob::Water, 2.0),
        (Knob::FogVolumes, 3.0),
        (Knob::ModelDistance, 100.0),
        (Knob::Grass, 100.0),
        (Knob::ModelDetail, 100.0),
        (Knob::SmallObjects, 0.0),
        (Knob::TerrainDetail, 100.0),
        (Knob::LightsAtOnce, crate::lightgrid::MASK_LIGHTS as f32),
        (Knob::ProbeSize, 128.0),
        (Knob::WaterGrid, 64.0),
        (
            Knob::GuiDistance,
            crate::gui_screens::GUI_DRAW_DISTANCE as f32,
        ),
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
        assert!(
            !r.label.contains(':') && !r.label.contains("auto"),
            "{}",
            r.key
        );
        assert!(r.tip.len() > 20 && r.tip.ends_with('.'), "{}", r.key);
        let follows = r.auto[Quality::High as usize] == FOLLOWS;
        assert_eq!(follows, r.knob == Knob::Radiosity);
        // Its slider: the least work at the left end, the most at the right.
        let stops = r.stops();
        assert!(
            stops.len() > 1 && stops.len() == r.choices.len(),
            "{}",
            r.key
        );
        for (k, c) in stops.iter().enumerate() {
            assert!(
                k == 0 || r.work(stops[k - 1].value) < r.work(c.value),
                "{}",
                r.key
            );
            assert_eq!(
                r.along(c.value),
                k as f32 / (stops.len() - 1) as f32,
                "{}",
                r.key
            );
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
    for r in ROWS.iter() {
        for c in r.choices.iter().filter(|c| !c.stored.is_empty()) {
            let mut form = Form::load(before);
            assert_eq!(form.get(SECTION, r.key), AUTO);
            form.set(SECTION, r.key, c.stored.into());
            let out = form.apply(before);
            assert_eq!(get_ini(&out, SECTION, r.key).as_deref(), Some(c.stored));
            assert_eq!(Form::load(&out), form, "{} {}", r.key, c.stored);
            for level in LEVELS {
                let (auto, g) = (read(before, level), read(&out, level));
                assert_eq!(g.get(r.knob), c.value, "{} {} by hand", r.key, c.stored);
                // The other rows stay as they were (but for those that go
                // with Shadow quality).
                let goes = |o: &Row| r.knob == Knob::ShadowSize && o.with_shadows.is_some();
                for o in ROWS.iter().filter(|o| o.knob != r.knob && !goes(o)) {
                    assert_eq!(g.get(o.knob), auto.get(o.knob), "{} moved {}", r.key, o.key);
                }
            }
            for line in before.lines() {
                assert!(out.lines().any(|l| l == line), "lost {line:?}");
            }
            // Back to Automatic: the key stays, and says so.
            form.all_automatic();
            let back = form.apply(&out);
            assert_eq!(get_ini(&back, SECTION, r.key).as_deref(), Some(AUTO));
            assert_eq!(read(&back, BOARD), read("", BOARD));
        }
    }
}

/// OK without a choice leaves no key of these behind in a file without one.
#[test]
fn automatic_writes_nothing_new() {
    let out = Form::load("").apply("");
    let keys = ROWS.iter().map(|r| r.key);
    for key in keys.chain(["texture_memory", KEY, LOW_POWER_KEY]) {
        assert_eq!(get_ini(&out, SECTION, key), None, "{key}");
    }
}

/// A slider's handle stands on its stop, or between two for a number of the
/// file's own; "no limit" is the most.
#[test]
fn a_sliders_handle_is_where_the_value_is() {
    assert_eq!(row(Knob::RenderScale).along(50.0), 0.0);
    assert_eq!(row(Knob::ShadowSize).along(768.0), 1.5 / 3.0);
    assert_eq!(row(Knob::SmallObjects).along(0.0), 1.0);
    assert_eq!(row(Knob::LodBias).along(-9.0), 1.0);
    for k in [Knob::FrameLimit, Knob::GuiDistance] {
        assert_eq!(row(k).along(0.0), 1.0);
    }
    assert_eq!(
        row(Knob::GuiDistance).along(9000.0),
        4.0 / 5.0,
        "short of any distance"
    );
    assert_eq!(along(&[1.0, 2.0], 9.0), 1.0);
    // The file's 0, and what is less, is any distance, as it was.
    for (v, want) in [
        ("0", f64::INFINITY),
        ("-5", f64::INFINITY),
        ("3000", 3000.0),
    ] {
        assert_eq!(
            read(&ini("gui_draw_distance", v), BOARD).gui_distance(),
            want
        );
    }
}

/// Files from before the table: Python's, and the console's numbers.
#[test]
fn what_older_files_say_still_counts() {
    let by_hand = |key: &str, v: &str| read(&ini(key, v), BOARD);
    assert_eq!(
        by_hand("shadow_map_size", "1024").get(Knob::ShadowSize),
        1024.0
    );
    assert_eq!(
        by_hand("shadow_map_size", "700").get(Knob::ShadowSize),
        700.0
    );
    assert_eq!(
        by_hand("shadow_map_size", "9000").get(Knob::ShadowSize),
        2048.0
    );
    assert_eq!(by_hand("sky_cubemap_size", "10").get(Knob::SkySize), 64.0);
    assert_eq!(by_hand("parallax", "1.7").get(Knob::Parallax), 1.7);
    assert_eq!(
        by_hand("parallax", "99").get(Knob::Parallax),
        crate::hd_material::PARALLAX_MAX
    );
    assert_eq!(by_hand("lodbias", "-3").get(Knob::LodBias), -3.0);
    for (v, want) in [("1", 2.0), ("3", 2.0), ("7.9", 4.0), ("99", 16.0)] {
        assert_eq!(by_hand("anisotropy", v).get(Knob::Anisotropy), want, "{v}");
    }
    // Its old "Default" is Automatic, as is what cannot be read.
    let auto = read("", BOARD);
    for (key, v) in [
        ("anisotropy", "0"),
        ("parallax", "nan"),
        ("bloom", "maybe"),
        ("mirrors", "3"),
    ] {
        assert_eq!(by_hand(key, v), auto, "{key} = {v}");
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
    assert!(!read(&ini("bloom", "no"), DESKTOP).on(Knob::Bloom));
    assert!(by_hand("bloom", "ON").on(Knob::Bloom));
}

#[test]
fn the_level_is_the_users_word_or_the_machines() {
    let haze = |text: &str, m: Quality| read(text, m).on(Knob::HeatHaze);
    assert!(haze("", DESKTOP) && !haze("", BOARD));
    assert!(!haze(&ini(KEY, "low"), DESKTOP));
    assert!(haze(&ini(KEY, "High"), BOARD));
    assert!(!haze(&ini(KEY, "auto"), BOARD));
    // What it was before there were levels.
    assert!(!haze(&ini(LOW_POWER_KEY, "True"), DESKTOP));
    assert!(haze(&ini(LOW_POWER_KEY, "False"), BOARD));
    // By hand, both ways.
    let forced = ini(KEY, "low") + "heat_haze = True\nrender_scale = 200\n";
    assert!(haze(&forced, BOARD));
    assert_eq!(read(&forced, BOARD).drawn_size([100, 50]), [200, 100]);
    let spared = ini("heat_haze", "False");
    assert!(!haze(&spared, DESKTOP));
    let form = Form::load(&ini(KEY, "low"));
    assert_eq!((form.quality(), form.level()), (Some(BOARD), BOARD));
}

/// No level asks for more work than the one above it, in any row.
#[test]
fn every_level_does_at_least_what_the_one_below_does() {
    for pair in LEVELS.windows(2) {
        let [less, more] = [pair[0], pair[1]].map(Graphics::at);
        for r in ROWS.iter().filter(|r| r.knob != Knob::Radiosity) {
            let (a, b) = (less.get(r.knob), more.get(r.knob));
            assert!(
                r.work(a) <= r.work(b),
                "{}: {a} at {pair:?}, {b} above",
                r.key
            );
        }
        assert_ne!(less, more, "{pair:?}");
    }
    // The lowest is what draws the weakest machines; any other is lit in full.
    let lit = LEVELS.map(|q| Graphics::at(q).lighting());
    assert_eq!(
        (lit[0], &lit[1..]),
        (Lighting::Simple, &[Lighting::Full; 3][..])
    );
}

/// Low is the least each row can be, by hand or not (owner, 2026-12-28: "as
/// low as Classic could have possibly gone"). Only what is no quality has no
/// part in it: the frame rate limit. Shadows as such are the user's alone.
#[test]
fn low_is_the_least_there_is() {
    let low = Graphics::at(Quality::Low);
    for r in ROWS.iter().filter(|r| r.knob != Knob::FrameLimit) {
        assert_eq!(low.get(r.knob), r.stops()[0].value, "{}", r.key);
        // Nor less in the file. (But for the ranges of older files' numbers,
        // far past what is any use.)
        let wide = matches!(r.knob, Knob::LodBias | Knob::GuiDistance);
        if let Some((from, to)) = r.between.filter(|_| !wide) {
            assert!(
                r.work(low.get(r.knob)) <= r.work(from).min(r.work(to)),
                "{}",
                r.key
            );
        }
    }
    assert_eq!(low.get(Knob::FrameLimit), 0.0);
}

/// Mirrors and portals: a quarter of the pixels each way at Low, never none.
#[test]
fn inner_views_scale() {
    let low = Graphics::at(Quality::Low);
    assert_eq!(low.inner_size([1281, 720]), [321, 180]);
    assert_eq!(low.inner_size([1, 1]), [1, 1]);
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
        for level in LEVELS {
            let g = read(&ini("shadow_map_size", size), level);
            assert_eq!(of(g), want, "{size}");
        }
    }
    assert_eq!(of(read("", BOARD)), [512.0, 0.0, 1024.0]);
    let text = ini("shadow_map_size", "256") + "shadow_edges = 2\n";
    assert_eq!(of(read(&text, DESKTOP)), [512.0, 2.0, 1024.0]);
}

/// Fio never takes a map's shadows away: no Automatic comes to none, and the
/// switch is on until the user turns it off.
#[test]
fn shadows_are_never_switched_off_by_fio() {
    for g in LEVELS.map(Graphics::at) {
        for k in [Knob::ShadowSize, Knob::ShadowLimit, Knob::ShadowLamps] {
            assert!(g.on(k), "{k:?}");
        }
    }
    // Only Low, which is the least there is, has fewer of them.
    for g in LEVELS[1..].iter().map(|q| Graphics::at(*q)) {
        assert!(g.on(Knob::SunShadows));
        assert_eq!(g.get(Knob::ShadowLamps), 2.0, "two lamps' at most, at every level");
        // (What an older settings.ini asks for counts no more.)
        assert_eq!(read(&ini("shadow_lamps", "8"), DESKTOP).get(Knob::ShadowLamps), 2.0);
    }
    let on = crate::shadow_maps::read_settings;
    assert!(on("") && on(&ini(KEY, "low")) && !on(&ini("shadows_enabled", "False")));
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

/// The signs of a map and the blood of Play are never left out, and at Low
/// 100 bodies lie about, not 250 (owner, 2027-01-01).
#[test]
fn signs_and_blood_are_never_left_out() {
    let low = Graphics::at(Quality::Low);
    assert!(!low.on(Knob::Decals));
    for s in [
        "decal_fs",
        "blood_spec_fs",
        "stain_fs",
        "emissive_fs",
        "wet_fs",
    ] {
        assert!(!low.leaves_out(s), "{s}");
    }
    assert_eq!(
        LEVELS.map(|q| Graphics::at(q).get(Knob::Bodies)),
        [100.0, 250.0, 250.0, 250.0]
    );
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
    let t = read(&text, DESKTOP).frame_time().unwrap();
    assert!((t.as_secs_f64() - 1.0 / 60.0).abs() < 1e-6);
}
