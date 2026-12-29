//! Classic without Advanced: nothing of Advanced's before it is picked,
//! Classic's picture as it was whatever stops Advanced, and both on cards of
//! several sizes. On whatever adapter there is (a software one will do), with
//! no window; a smaller card is this one's device given a smaller one's
//! limits, which wgpu then holds everything to.

use super::*;
use fio_app::console::Entry;
use fio_app::graphics::Graphics;
use fio_app::quality::Quality;

/// The app with `map` open and `gfx` to draw it, as `resumed` leaves it.
fn app(tag: &str, map: &str, gfx: Gfx) -> crate::App {
    let root = fio_sim::assets::default_project_root();
    let path = root.join("maps").join(map).with_extension("json");
    let ed = fio_editor::Editor::open(
        path,
        fio_editor::default_registry(Some(&root)),
        crate::new_context(),
    )
    .unwrap();
    let mut a = crate::headless_app(ed, crate::console_tests::temp_root(tag));
    a.root.clone_from(&root);
    let mut models = fio_app::models::Models::new(&root);
    models.blocking = true;
    a.scene.models = Some(models);
    a.scene.textures = Some(fio_app::textures::Textures::new(&root));
    a.scene.terrain.wait = true;
    a.scene.sky.panoramas.set_root(&root);
    a.scene.sky.panoramas.wait = true;
    let lighting = gfx.lighting();
    a.gfx = Some(gfx);
    // (With the settings' rows, as a switch leaves them.)
    a.set_lighting(lighting);
    a
}

/// The 3D view as the next frame has it.
fn picture(a: &mut crate::App) -> Vec<u8> {
    picture_from(a, |scene| crate::frame_camera(scene).0)
}

pub(super) fn picture_from(
    a: &mut crate::App,
    cam: impl Fn(&fio_app::scene::Scene) -> Camera,
) -> Vec<u8> {
    a.sync_scene();
    a.scene.textures.as_mut().unwrap().wait();
    // (The look again, where the settings' rows are another renderer's now.)
    a.sync_scene();
    // (No film grain: it moves with the clock.)
    if a.scene.look.grain != 0.0 {
        a.scene.look.grain = 0.0;
        a.scene.look_version += 1;
    }
    a.sync_scene();
    let cam = cam(&a.scene);
    let g = a.gfx.as_mut().unwrap();
    g.bench_3d(&[cam], 240, 160, true)
        .1
        .expect("read back")
        .rgba
}

pub(super) fn open(as_if: Option<&wgpu::Limits>) -> Option<Gfx> {
    match Card::open_as(wgpu::Instance::default(), None, as_if) {
        Ok(card) => Some(Gfx::make(card)),
        Err(e) => {
            eprintln!("no adapter, skipped: {e}");
            None
        }
    }
}

/// A basic card's limits, with the one more buffer that Classic needs.
fn basic() -> wgpu::Limits {
    wgpu::Limits {
        max_storage_buffers_per_shader_stage: 4,
        ..wgpu::Limits::downlevel_defaults()
    }
}

/// A map with a lamp that casts shadows, a floor and walls; nothing in it
/// moves with the clock.
const MAP: &str = "dLight_Test";

/// Shader modules, pipelines, layouts, groups, textures and samplers there
/// are now, on a card nobody else uses.
fn held(g: &Gfx) -> [usize; 7] {
    let _ = g.device.poll(wgpu::PollType::wait_indefinitely());
    let r = g.instance.generate_report().expect("wgpu-core");
    let h = r.hub_report();
    [
        &h.shader_modules,
        &h.render_pipelines,
        &h.pipeline_layouts,
        &h.bind_group_layouts,
        &h.bind_groups,
        &h.textures,
        &h.samplers,
    ]
    .map(|r| r.num_allocated)
}

/// Nothing of Advanced's is made till someone picks it: not at start, not by
/// drawing with Classic. Then all of it is; let go, none is left.
#[test]
fn nothing_of_advanced_is_made_before_it_is_picked() {
    let Some(g) = open(None) else { return };
    let mut a = app("adv-none", MAP, g);
    picture(&mut a);
    let g = a.gfx.as_mut().unwrap();
    g.later.make_all(2, |_| true);
    assert!(!g.has_advanced() && g.shadows.sun.is_none());
    assert!(!g.later.names().iter().any(|n| n.contains("_hd")));
    let classic = held(g);
    // Drawn with again: no more.
    picture(&mut a);
    let g = a.gfx.as_mut().unwrap();
    assert_eq!(held(g), classic);
    g.hd_set.wait = true;
    g.set_lighting(Lighting::Full);
    g.finish_advanced(true);
    assert_eq!(
        (g.lighting(), g.news.take()),
        (Lighting::Full, Some(Ok(())))
    );
    let both = held(g);
    println!("modules, pipelines, layouts of pipelines and groups, groups, textures, samplers: Classic {classic:?}, with Advanced {both:?}");
    // (The samplers and layouts wgpu has already are given again, so those
    // may be fewer than were asked for.)
    for (what, (c, b)) in [
        "modules",
        "pipelines",
        "pipeline layouts",
        "group layouts",
        "groups",
        "textures",
    ]
    .iter()
    .zip(classic.iter().zip(both))
    {
        assert!(b > *c, "{what}: {c} then {b}");
    }
    let hd = g.advanced.as_ref().unwrap().later.names();
    assert!(hd.is_empty(), "asked for: {hd:?}");
    g.set_lighting(Lighting::Simple);
    g.let_go();
    // (The edge filter, which each lighting makes as it first draws with it.)
    picture(&mut a);
    let g = a.gfx.as_mut().unwrap();
    assert_eq!(held(g), classic, "none of it is left");
}

fn same(a: &[u8], b: &[u8], when: &str) {
    let other = a
        .chunks_exact(4)
        .zip(b.chunks_exact(4))
        .filter(|(a, b)| a != b)
        .count();
    assert_eq!((other, a.len()), (0, b.len()), "{when}: pixels that differ");
}

fn says(a: &crate::App) -> Vec<String> {
    let plain = a.ui.console.entries().iter().map(Entry::plain);
    plain.filter(|t| t.contains("ull lighting")).collect()
}

fn g_news(a: &crate::App) -> bool {
    a.gfx.as_ref().unwrap().news.is_none()
}

/// Each way Advanced can fail to be made: Classic's picture is what it was,
/// one line says why, nothing of Advanced's is left, and the saved setting
/// is not written. When switched while running, and at start (`first`).
fn classic_goes_on(fault: Fault, first: bool, says_so: &str) {
    let Some(g) = open(None) else { return };
    let tag = format!("adv-{fault:?}-{first}");
    let mut a = app(&tag, MAP, g);
    let saved = a.ui.settings.save_quality(Some(Quality::High));
    saved.expect("saved");
    let want = {
        let g = open(None).unwrap();
        picture(&mut app(&(tag + "-want"), MAP, g))
    };
    if !first {
        same(&picture(&mut a), &want, "as another draws it");
    }
    let g = a.gfx.as_mut().unwrap();
    g.fail_with(Some(fault));
    a.set_lighting(Lighting::Full);
    for _ in 0..2000 {
        a.sync_scene();
        if !a.gfx.as_ref().unwrap().settling() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let g = a.gfx.as_ref().unwrap();
    assert_eq!(
        (g.lighting(), g.has_advanced()),
        (Lighting::Simple, false),
        "{fault:?}"
    );
    assert!(g.shadows.sun.is_none());
    if fault == Fault::Lost {
        // (The card is another from here on: `graphics_again`.)
        assert!(g.trouble.said().is_some());
        let mut again = app("adv-again", MAP, open(None).unwrap());
        assert!(picture(&mut again) == want);
        // (Told once, by who makes the graphics again.)
        assert!(says(&a).is_empty() && g_news(&a), "{:?}", says(&a));
        return;
    } else {
        assert!(
            g.trouble.said().is_none(),
            "{fault:?}: {:?}",
            g.trouble.said()
        );
        same(&picture(&mut a), &want, "after the failure");
    }
    let said = says(&a);
    assert_eq!(said.len(), 1, "{fault:?}: {said:?}");
    println!("{fault:?}: {}", said[0]);
    assert!(
        said[0].contains("Simple lighting is used") && said[0].contains(says_so),
        "{fault:?}: {said:?}"
    );
    assert_eq!(a.lighting, Lighting::Simple, "what the bar shows");
    let kept = Graphics::read(&a.ui.settings.read_text());
    assert_eq!(kept.lighting(), Lighting::Full, "the saved setting");
}

#[test]
fn classic_goes_on_without_a_limit() {
    classic_goes_on(Fault::Limit, true, "refused a part");
    classic_goes_on(Fault::Limit, false, "refused a part");
}

#[test]
fn classic_goes_on_without_a_feature() {
    classic_goes_on(Fault::Feature, true, "refused a part");
    classic_goes_on(Fault::Feature, false, "refused a part");
}

#[test]
fn classic_goes_on_without_a_shader() {
    classic_goes_on(Fault::Shader, true, "refused a part");
    classic_goes_on(Fault::Shader, false, "refused a part");
}

#[test]
fn classic_goes_on_without_a_pipeline() {
    classic_goes_on(Fault::Pipeline, true, "refused");
    classic_goes_on(Fault::Pipeline, false, "refused");
}

#[test]
fn classic_goes_on_without_memory() {
    classic_goes_on(Fault::Memory, true, "memory is full");
    classic_goes_on(Fault::Memory, false, "memory is full");
}

#[test]
fn classic_goes_on_on_a_card_that_was_lost() {
    classic_goes_on(Fault::Lost, true, "");
    classic_goes_on(Fault::Lost, false, "");
}

/// A card that lacks one of Advanced's needs: it is not made at all, one line
/// says what is missing, and Classic draws as on a larger card.
#[test]
fn a_card_without_its_needs_is_not_given_advanced() {
    let Some(g) = open(None) else { return };
    let want = picture(&mut app("adv-large", MAP, g));
    let basic = basic();
    let few = |n| wgpu::Limits {
        max_sampled_textures_per_shader_stage: n,
        ..basic.clone()
    };
    for (limits, why) in [
        (few(16), "21 textures read at once, and this one has 16"),
        (few(20), "21 textures read at once, and this one has 20"),
        (
            wgpu::Limits {
                max_texture_array_layers: 128,
                ..few(32)
            },
            "256 layers in a texture, and this one has 128",
        ),
    ] {
        let mut a = app("adv-small", MAP, open(Some(&limits)).unwrap());
        a.set_lighting(Lighting::Full);
        a.sync_scene();
        assert!(!a.gfx.as_ref().unwrap().has_advanced());
        let said = says(&a);
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(said[0].contains(why), "{said:?}");
        same(&picture(&mut a), &want, why);
    }
}

/// A card with exactly what Advanced needs draws with it (`card::FULL_LIGHTING`
/// asks for no less than its shaders take), a terrain and water too.
#[test]
fn advanced_draws_on_a_card_that_just_meets_its_needs() {
    let limits = wgpu::Limits {
        max_sampled_textures_per_shader_stage: 21,
        max_color_attachments: 2,
        ..basic()
    };
    assert_eq!(
        fio_app::card::unmet(&fio_app::card::FULL_LIGHTING, &limits),
        None
    );
    let Some(mut g) = open(Some(&limits)) else {
        return;
    };
    g.wait_for_materials();
    g.set_lighting(Lighting::Full);
    g.finish_advanced(true);
    assert_eq!(g.lighting(), Lighting::Full, "{:?}", g.news);
    let mut a = app("adv-least", "_SHOWCASE", g);
    a.lighting = Lighting::Full;
    picture(&mut a);
    let g = a.gfx.as_ref().unwrap();
    assert_eq!(g.lighting(), Lighting::Full);
    assert_eq!(g.trouble.said(), None);
}

/// Switched to while running, Advanced draws what it draws from the start,
/// and Classic again what it drew before; the toast comes when it is made.
#[test]
fn a_switch_draws_what_a_start_does() {
    let Some(mut g) = open(None) else { return };
    // (Every material map before the picture.)
    g.wait_for_materials();
    g.set_lighting(Lighting::Full);
    g.finish_advanced(true);
    let mut from_start = app("adv-start", MAP, g);
    from_start.lighting = Lighting::Full;
    let advanced = picture(&mut from_start);
    let mut g = open(None).unwrap();
    g.wait_for_materials();
    let mut a = app("adv-switch", MAP, g);
    let classic = picture(&mut a);
    assert!(classic != advanced);
    for _ in 0..2 {
        a.set_lighting(Lighting::Full);
        a.gfx.as_mut().unwrap().finish_advanced(true);
        same(&picture(&mut a), &advanced, "switched to Advanced");
        assert!(a.gfx.as_ref().unwrap().lighting() == Lighting::Full);
        a.set_lighting(Lighting::Simple);
        same(&picture(&mut a), &classic, "back to Classic");
    }
    // (Once it is made a switch is at once, and nothing to tell.)
    assert_eq!(says(&a), ["Full lighting is ready"]);
}

/// Cards of several sizes, down to the basic ones and below: Classic starts,
/// all of its pipelines are made, and it draws maps with everything in them
/// without wgpu refusing anything (it would panic).
#[test]
fn classic_draws_on_small_cards() {
    let basic = basic();
    let card = |textures, layers| wgpu::Limits {
        max_sampled_textures_per_shader_stage: textures,
        max_texture_array_layers: layers,
        ..basic.clone()
    };
    let large = Card::open(wgpu::Instance::default(), None);
    if large.is_err() {
        return eprintln!("no adapter: skipped");
    }
    let cards = [
        (16, 256),
        (16, 64),
        (16, 20),
        (15, 256),
        (13, 256),
        (12, 256),
        (12, 14),
    ];
    std::thread::scope(|s| {
        // (Two at a time: each makes some sixty pipelines.)
        for half in 0..2 {
            let card = &card;
            s.spawn(move || {
                for &(textures, layers) in cards.iter().skip(half).step_by(2) {
                    let limits = card(textures, layers);
                    let g = open(Some(&limits)).expect("Classic starts");
                    let has = g.device.limits();
                    assert_eq!(
                        (
                            has.max_sampled_textures_per_shader_stage,
                            has.max_texture_array_layers
                        ),
                        (textures, layers)
                    );
                    g.later.make_all(1, |_| true);
                    let mut a = app(&format!("small-{textures}-{layers}"), "_SHOWCASE", g);
                    let p = picture(&mut a);
                    let first = &p[..4];
                    assert!(
                        p.chunks_exact(4).any(|c| c != first),
                        "{textures}, {layers}: a blank picture"
                    );
                    // The sky over it, without clouds and with.
                    let up = |scene: &fio_app::scene::Scene| Camera {
                        pitch: 0.8,
                        ..crate::frame_camera(scene).0
                    };
                    let clear = picture_from(&mut a, up);
                    a.scene.look.clouds = Some(fio_app::clouds::Clouds {
                        cover: 0.7,
                        softness: 0.2,
                        wind: [0.0; 2],
                        shadows: 0.0,
                        sun: [0.0, 1.0, 0.0],
                        sun_set: false,
                        set: true,
                    });
                    a.scene.look_version += 1;
                    let clouds = picture_from(&mut a, up);
                    assert!(clear != clouds, "{textures}, {layers}: no clouds");
                    assert!(a.gfx.as_ref().unwrap().trouble.said().is_none());
                }
            });
        }
    });
}

/// A device's limits are what the adapter has at most, whatever it has; a
/// real one opens with them.
#[test]
fn a_device_is_asked_for_no_more_than_there_is() {
    let Ok(card) = Card::open(wgpu::Instance::default(), None) else {
        return eprintln!("no adapter: skipped");
    };
    let has = card.adapter.limits();
    card.device
        .limits()
        .check_limits_with_fail_fn(&has, false, |name, asked, has| {
            panic!("{name}: {asked} of {has}")
        });
}

/// What the first switch to Advanced costs while Classic draws, on
/// `SWITCH_MAP` (_SHOWCASE): `cargo test --release -p fio-app --bin fio-app
/// -- the_first_switch --ignored --nocapture`.
#[test]
#[ignore = "a measurement"]
fn the_first_switch_to_advanced_timed() {
    let Some(g) = open(None) else { return };
    let map = std::env::var("SWITCH_MAP").unwrap_or("_SHOWCASE".into());
    let mut a = app("adv-timed", &map, g);
    let (cam, _) = crate::frame_camera(&a.scene);
    let ms = |t: std::time::Instant| t.elapsed().as_secs_f64() * 1000.0;
    let frame = |a: &mut crate::App| {
        let t = std::time::Instant::now();
        a.sync_scene();
        let synced = ms(t);
        let g = a.gfx.as_mut().unwrap();
        g.bench_3d(&[cam], 1280, 800, false);
        (synced, ms(t))
    };
    for _ in 0..5 {
        frame(&mut a);
    }
    a.gfx.as_ref().unwrap().later.make_all(2, |_| true);
    // (As though the first picture were long out.)
    a.gfx.as_mut().unwrap().presented = Some((0.0, std::time::Instant::now()));
    let middle = |mut v: Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v.get(v.len() / 2).copied().unwrap_or(0.0)
    };
    let before = middle((0..9).map(|_| frame(&mut a).1).collect());
    let t = std::time::Instant::now();
    a.set_lighting(Lighting::Full);
    let asked = ms(t);
    let mut meanwhile = Vec::new();
    while a.gfx.as_ref().unwrap().lighting() == Lighting::Simple {
        let (synced, all) = frame(&mut a);
        if a.gfx.as_ref().unwrap().lighting() == Lighting::Simple {
            meanwhile.push(all);
            continue;
        }
        let waited = ms(t) - all;
        println!("{map}: a Classic frame {before:.0} ms; the switch itself {asked:.0} ms; {waited:.0} ms till Advanced drew, {} Classic frames of {:.0} ms in between (the longest {:.0})", meanwhile.len(), middle(meanwhile.clone()), meanwhile.iter().copied().fold(0.0, f64::max));
        println!("its first frame {all:.0} ms, {synced:.0} of them before drawing");
    }
    let next: Vec<f64> = (0..9).map(|_| frame(&mut a).1).collect();
    println!(
        "the next {:.0} ms, a usual one {:.0}",
        next[0],
        middle(next[1..].to_vec())
    );
    a.set_lighting(Lighting::Simple);
    frame(&mut a);
    let t = std::time::Instant::now();
    a.set_lighting(Lighting::Full);
    println!(
        "a second switch {:.0} ms, and its frame {:.0}",
        ms(t),
        frame(&mut a).1
    );
}

/// Has the sun shine from bearing `azimuth`, 30 degrees up, on what is open.
fn sun_from(a: &mut crate::App, azimuth: f64) {
    let look = &mut a.scene.look;
    (look.sky, look.shadow_strength) = (fio_app::hd::Sky::Panorama, 1.0);
    look.sun = Some(fio_app::hd::Sun {
        dir: fio_app::hd::sun_direction(azimuth, 30.0),
        rgb: [3.0, 2.8, 2.4],
    });
    a.scene.look_version += 1;
}

/// A sun that moves takes its shadows with it: its map is drawn again from
/// where it is, once it has gone far enough to see, and else is kept.
#[test]
fn the_shadows_go_with_the_sun() {
    let Some(g) = open(None) else { return };
    let mut a = app("adv-sun", MAP, g);
    let g = a.gfx.as_mut().unwrap();
    g.hd_set.wait = true;
    g.set_lighting(Lighting::Full);
    g.finish_advanced(true);
    a.lighting = Lighting::Full;
    // (Advanced's own settings are read with its first picture.)
    picture(&mut a);
    let at = |a: &mut crate::App, azimuth: f64| {
        let still = |scene: &fio_app::scene::Scene| crate::frame_camera(scene).0;
        a.sync_scene();
        sun_from(a, azimuth);
        let p = picture_from(a, still);
        let g = a.gfx.as_ref().unwrap();
        assert_eq!(g.lighting(), Lighting::Full);
        let sun = g.shadows.sun.as_ref().unwrap();
        let (lo, hi) = sun.frame_box.unwrap();
        let (low, high) = (lo.map(|v| v - 64.0), hi.map(|v| v + 64.0));
        let size = sun.want().unwrap().size;
        let dir = fio_app::hd::sun_direction(azimuth, 30.0);
        let right = fio_app::hd::sun_frame(dir, lo, hi, low, high, size, None);
        (p, sun.version, sun.frame == Some(right))
    };
    let (first, v0, right) = at(&mut a, 120.0);
    assert!(right);
    let (again, v1, right) = at(&mut a, 120.0);
    assert!(right && v1 == v0 && again == first, "a sun that stands");
    let (_, v2, right) = at(&mut a, 120.02);
    assert!(!right && v2 == v0, "a fiftieth of a degree");
    let (_, v3, right) = at(&mut a, 120.1);
    assert!(right && v3 > v0, "a tenth");
    let (later, _, right) = at(&mut a, 160.0);
    let other = later
        .iter()
        .zip(&first)
        .filter(|(a, b)| a.abs_diff(**b) > 8);
    let share = other.count() as f64 / first.len() as f64;
    // (None at all while it stands; how many is the graphics card's affair.)
    assert!(right && share > 0.005, "the picture: {share}");
}

/// [`MAP`] with `edit` made to it, being played, for `renderer`.
fn played(
    tag: &str,
    renderer: Lighting,
    edit: impl Fn(&mut Vec<fio_json::Value>, &mut Vec<fio_json::Value>),
) -> Option<crate::App> {
    played_on(open(None)?, tag, renderer, edit)
}

/// ... on this card.
fn played_on(
    gfx: Gfx,
    tag: &str,
    renderer: Lighting,
    edit: impl Fn(&mut Vec<fio_json::Value>, &mut Vec<fio_json::Value>),
) -> Option<crate::App> {
    use fio_json::Value;
    let dir = crate::console_tests::temp_root(tag);
    std::fs::create_dir_all(&dir).unwrap();
    let from = fio_sim::assets::default_project_root().join("maps/dLight_Test.json");
    let mut map = fio_json::parse(&std::fs::read_to_string(from).unwrap()).unwrap();
    let Value::Object(m) = &mut map else { panic!() };
    let list = |k: &str| match m.get(k) {
        Some(Value::Array(l)) => l.clone(),
        _ => panic!("{k}"),
    };
    let (mut brushes, mut things) = (list("brushes"), list("things"));
    edit(&mut brushes, &mut things);
    m.insert("brushes", Value::Array(brushes));
    m.insert("things", Value::Array(things));
    let file = dir.join("map.json");
    std::fs::write(&file, fio_json::dumps_compact(&map)).unwrap();
    let mut a = app(tag, file.with_extension("").to_str().unwrap(), gfx);
    let g = a.gfx.as_mut().unwrap();
    g.hd_set.wait = true;
    g.set_lighting(renderer);
    if renderer == Lighting::Full {
        g.finish_advanced(true);
    }
    a.lighting = renderer;
    picture(&mut a);
    a.toggle_play();
    assert!(a.playing());
    picture(&mut a);
    Some(a)
}

/// One picture of `views`, as a frame of the app makes it.
fn frame(a: &mut crate::App, views: &[ViewJob]) {
    a.sync_scene();
    let g = a.gfx.as_mut().unwrap();
    for v in views {
        g.view_texture(v.slot(), 96, 64);
    }
    g.bench_views(views);
}

/// However far the sun goes between two pictures of a game, its map is drawn
/// again for one in so many of them; and once it stands, it is right.
#[test]
fn a_moving_sun_is_drawn_by_the_pictures() {
    use crate::passes::sun_map::SUN_PICTURES;
    let Some(mut a) = played("sun-pictures", Lighting::Full, |_, _| {}) else {
        return;
    };
    let mut at = |azimuth: f64| {
        sun_from(&mut a, azimuth);
        let view = crate::frame_camera(&a.scene).0;
        frame(&mut a, &[ViewJob::D3(view)]);
        let g = a.gfx.as_ref().unwrap();
        assert!(g.playing);
        let sun = g.shadows.sun.as_ref().unwrap();
        let dir = fio_app::hd::sun_direction(azimuth, 30.0);
        (sun.version, sun.want().unwrap().dir == dir, sun.pending())
    };
    at(100.0);
    let (mut last, _, _) = at(100.0);
    let mut draws = 0;
    for i in 1..=60 {
        let (now, _, _) = at(100.0 + 0.4 * f64::from(i));
        draws += u32::from(now != last);
        last = now;
    }
    assert!(
        (8..=60 / SUN_PICTURES + 1).contains(&draws),
        "{draws} of 60"
    );
    // It stands: a picture more is asked for till the map is of there.
    let waited = (0..20).take_while(|_| at(124.0).2).count();
    assert!(waited < SUN_PICTURES as usize, "{waited}");
    assert!(at(124.0).1, "where it stands");
    let settled = at(124.0).0;
    assert_eq!(at(124.0).0, settled);
    // Put elsewhere, not gone there: at once.
    at(124.4);
    assert!(at(200.0).1);
}

/// Once something has moved, the sun's map is its standing map with what
/// moves drawn over a copy: the picture is the one of a map drawn whole, to
/// the byte, and only what moves is drawn each time.
#[test]
fn what_moves_is_drawn_over_the_suns_standing_map() {
    use fio_json::Value;
    let made = |brushes: &mut Vec<Value>, things: &mut Vec<Value>| {
        // No ceiling: the sun shines in, on a fan that turns, a post that
        // stands, a drum that stands and a drum that falls.
        let high = |b: &Value| match b.get("pos") {
            Some(Value::Array(p)) => p.get(1).and_then(Value::as_f64),
            _ => None,
        };
        brushes.retain(|b| high(b) != Some(280.0));
        for b in [
            r#"{"name":"fan","pos":[-64,-150,64],"size":[420,20,40],"is_mover":true,"start_on":true,"rotate":true,"rot_axis":[0,1,0],"speed":40.0,"distance":0.0}"#,
            r#"{"name":"post","pos":[150,-200,300],"size":[40,208,40]}"#,
        ] {
            brushes.push(fio_json::parse(b).unwrap());
        }
        let drum = |name: &str, kind: &str, pos: &str, more: &str| {
            let t = format!(
                r#"{{"type":"{kind}","pos":{pos},"properties":{{"name":"{name}","id":"{name}","render_mode":"model","model_path":"assets/models/Oil_Drum.obj","no_collision":false{more}}}}}"#
            );
            fio_json::parse(&t).unwrap()
        };
        things.push(drum("stands", "prop", "[-250,-304,250]", ""));
        let falls = r#","physics_enabled":true,"gravity":true,"mass":190.0"#;
        things.push(drum("falls", "prop_physics", "[150,100,-150]", falls));
    };
    // The pictures of 30 ticks, and the brushes' triangles drawn for each.
    let run = |tag: &str, whole: bool| {
        let mut a = played(tag, Lighting::Full, made)?;
        let look = &mut a.scene.look;
        (look.sky, look.shadow_strength) = (fio_app::hd::Sky::Panorama, 1.0);
        look.sun = Some(fio_app::hd::Sun {
            dir: fio_app::hd::sun_direction(120.0, 70.0),
            rgb: [3.0, 2.8, 2.4],
        });
        a.scene.look_version += 1;
        let view = crate::frame_camera(&a.scene).0;
        frame(&mut a, &[ViewJob::D3(view)]);
        a.gfx.as_mut().unwrap().shadows.sun.as_mut().unwrap().whole = whole;
        let (mut pictures, mut drawn) = (Vec::new(), Vec::new());
        for _ in 0..30 {
            let s = a.session.as_mut().unwrap();
            s.step(&mut a.ed.world, &Default::default());
            let was = a.gfx.as_ref().unwrap().shadows.sun.as_ref().unwrap().version;
            frame(&mut a, &[ViewJob::D3(view)]);
            let g = a.gfx.as_ref().unwrap();
            let sun = g.shadows.sun.as_ref().unwrap();
            assert!(sun.version > was, "the fan turns: the map is made again");
            pictures.push(g.read_target(0).unwrap().rgba);
            drawn.push(sun.last_brushes);
        }
        Some((pictures, drawn))
    };
    let Some((parts, few)) = run("sun-parts", false) else {
        return;
    };
    let (whole, all) = run("sun-whole", true).unwrap();
    assert!(parts[4] != parts[24], "something moves in the picture");
    for (i, (a, b)) in parts.iter().zip(&whole).enumerate() {
        assert!(a == b, "the picture after {} ticks", i + 1);
    }
    // The fan's triangles, against every brush's each time.
    assert!(all[29] >= 100 && all[29] == all[10], "{all:?}");
    assert!(few[29] > 0 && few[29] * 4 <= all[29], "{few:?} of {all:?}");
    // The standing map is drawn when the fan first turns, and when the drum
    // first falls: not again while the same things move.
    let again = few.iter().filter(|n| **n > few[29]).count();
    assert!((1..=3).contains(&again), "{few:?}");
}

/// The same of a lamp: once a fan has turned in its light, the parts of its
/// map the fan is in are the standing map's copy with the fan drawn over,
/// and the picture is the one of all that shows there drawn afresh, to the
/// byte (`FIO_SHADOW_SPLIT=0`).
#[test]
fn what_moves_is_drawn_over_a_lamps_standing_map() {
    use fio_json::Value;
    let made = |brushes: &mut Vec<Value>, things: &mut Vec<Value>| {
        // (No ceiling, to see in from above.)
        let high = |b: &Value| match b.get("pos") {
            Some(Value::Array(p)) => p.get(1).and_then(Value::as_f64),
            _ => None,
        };
        brushes.retain(|b| high(b) != Some(280.0));
        for b in [
            r#"{"name":"fan","pos":[-64,-150,64],"size":[420,20,40],"is_mover":true,"start_on":true,"rotate":true,"rot_axis":[0,1,0],"speed":40.0,"distance":0.0}"#,
            r#"{"name":"post","pos":[150,-200,300],"size":[40,208,40]}"#,
        ] {
            brushes.push(fio_json::parse(b).unwrap());
        }
        let drum = |name: &str, kind: &str, pos: &str, more: &str| {
            let t = format!(
                r#"{{"type":"{kind}","pos":{pos},"properties":{{"name":"{name}","id":"{name}","render_mode":"model","model_path":"assets/models/Oil_Drum.obj","no_collision":false{more}}}}}"#
            );
            fio_json::parse(&t).unwrap()
        };
        things.push(drum("stands", "prop", "[-250,-304,250]", ""));
        let falls = r#","physics_enabled":true,"gravity":true,"mass":190.0"#;
        things.push(drum("falls", "prop_physics", "[150,100,-150]", falls));
    };
    // The pictures of 40 ticks, and what was drawn into the lamps' maps for
    // each: triangles of brushes, and models.
    let run = |tag: &str, split: bool| {
        let mut a = played(tag, Lighting::Full, made)?;
        let view = crate::frame_camera(&a.scene).0;
        a.gfx.as_mut().unwrap().shadows.split = split;
        frame(&mut a, &[ViewJob::D3(view)]);
        let (mut pictures, mut drawn) = (Vec::new(), Vec::new());
        for _ in 0..40 {
            let s = a.session.as_mut().unwrap();
            s.step(&mut a.ed.world, &Default::default());
            frame(&mut a, &[ViewJob::D3(view)]);
            let g = a.gfx.as_ref().unwrap();
            pictures.push(g.read_target(0).unwrap().rgba);
            drawn.push(g.shadows.drawn_last);
        }
        Some((pictures, drawn))
    };
    let Some((parts, few)) = run("lamp-parts", true) else {
        return;
    };
    let (whole, all) = run("lamp-whole", false).unwrap();
    assert!(parts[4] != parts[34], "something moves in the picture");
    for (i, (a, b)) in parts.iter().zip(&whole).enumerate() {
        assert!(a == b, "the picture after {} ticks", i + 1);
    }
    // The fan's triangles in each part it is in, against those of every
    // brush that shows there; and no model that stands.
    let (few, all) = (few[39], all[39]);
    assert!(all.0 >= 100 && all.1 >= 1, "{all:?}");
    assert!(few.0 > 0 && few.0 * 3 <= all.0 && few.1 < all.1, "{few:?} of {all:?}");
}

/// What a frame costs on this card while things move under the sun: the
/// standing map against the one map drawn whole, turn about. `cargo test
/// --release -p fio-app --bin fio-app standing_map -- --include-ignored
/// --nocapture --test-threads=1` (`SUN_MAP`: another map than the unfinished
/// office; `SUN_QUALITY`: medium, high or ultra; `SUN_FRAMES`: 60).
#[test]
#[ignore = "a measurement"]
fn the_suns_standing_map_timed() {
    let Some(g) = open(None) else { return };
    let ask = |key: &str| std::env::var(key).ok();
    let map = ask("SUN_MAP").unwrap_or_else(|| "Office_1970s_unfinished".into());
    let level = ask("SUN_QUALITY").and_then(|q| fio_app::quality::Quality::parse(&q));
    let frames = ask("SUN_FRAMES").and_then(|n| n.parse().ok()).unwrap_or(60usize);
    let mut a = app("sun-standing-timed", &map, g);
    a.choose_quality(Some(level.unwrap_or(fio_app::quality::Quality::Medium)));
    let g = a.gfx.as_mut().unwrap();
    g.hd_set.wait = true;
    g.set_lighting(Lighting::Full);
    g.finish_advanced(true);
    a.lighting = Lighting::Full;
    let card = g.adapter_info.name.clone();
    println!("on {card}, {map}, {}", a.quality_name());
    a.toggle_play();
    assert!(a.playing());
    // A tick of the scripted walk, and the picture the player has of it:
    // how long it took, and whether the sun's map was made again for it.
    let mut tick = 0;
    let mut frame = |a: &mut crate::App| {
        let s = a.session.as_mut().unwrap();
        s.step(&mut a.ed.world, &fio_sim::input::TickInput::trace_play(tick));
        s.step_monster_ai(&mut a.ed.world);
        tick += 1;
        let cam = crate::play_camera_of(a.session.as_ref().unwrap(), 0);
        a.sync_scene();
        let g = a.gfx.as_mut().unwrap();
        let was = g.shadows.sun.as_ref().map_or(0, |s| s.version);
        let ms = g.bench_3d(&[cam], 1280, 800, false).0[0];
        (ms, g.shadows.sun.as_ref().map_or(0, |s| s.version) > was)
    };
    // (The world comes in, and what falls has fallen.)
    for _ in 0..2 * frames {
        frame(&mut a);
    }
    a.scene.textures.as_mut().unwrap().wait();
    let mut medians = [Vec::new(), Vec::new()];
    for turn in 1..=3 {
        for whole in [true, false] {
            let sun = a.gfx.as_mut().unwrap().shadows.sun.as_mut();
            sun.expect("a sun that casts shadows").whole = whole;
            // (The first is another map: the standing one drawn.)
            for _ in 0..4 {
                frame(&mut a);
            }
            let of: Vec<(f64, bool)> = (0..frames).map(|_| frame(&mut a)).collect();
            let mut ms: Vec<f64> = of.iter().map(|f| f.0).collect();
            ms.sort_by(f64::total_cmp);
            let made = of.iter().filter(|f| f.1).count();
            let brushes = a.gfx.as_ref().unwrap().shadows.sun.as_ref().unwrap().last_brushes;
            println!(
                "turn {turn}, {}: a frame's median {:.2} ms, least {:.2}, most {:.2}; the sun's map made again in {made} of {frames} frames, {brushes} triangles of brushes the last time",
                if whole { "the one map whole" } else { "the standing map  " },
                ms[ms.len() / 2],
                ms[0],
                ms[ms.len() - 1],
            );
            medians[usize::from(!whole)].push(ms[ms.len() / 2]);
        }
    }
    println!("medians, ms: the one map whole {:.2?}, the standing map {:.2?}", medians[0], medians[1]);
}

/// In a world too wide for one map each of two views has its own, and a sun
/// that stands has neither drawn again; one view alone has one map.
#[test]
fn two_views_of_a_wide_world_have_a_sun_map_each() {
    let wide = |brushes: &mut Vec<fio_json::Value>, _: &mut Vec<fio_json::Value>| {
        let mut far = brushes[6].clone();
        let fio_json::Value::Object(m) = &mut far else {
            panic!()
        };
        let at = [30000.0, 16.0, 0.0].map(fio_json::Value::Float);
        m.insert("pos", fio_json::Value::Array(at.to_vec()));
        m.insert("id", "a8699259-69df-4a29-9ab2-dac3703377d0".into());
        brushes.push(far);
    };
    let Some(mut a) = played("sun-two-views", Lighting::Full, wide) else {
        return;
    };
    sun_from(&mut a, 100.0);
    let one = Camera {
        pos: [0.0, 100.0, 0.0],
        ..crate::frame_camera(&a.scene).0
    };
    let two = Camera {
        pos: [30000.0, 300.0, 300.0],
        ..one
    };
    let both = [ViewJob::D3(one), ViewJob::Second(two)];
    let version = |a: &crate::App| {
        a.gfx
            .as_ref()
            .unwrap()
            .shadows
            .sun
            .as_ref()
            .unwrap()
            .version
    };
    for _ in 0..3 {
        frame(&mut a, &both);
    }
    let was = version(&a);
    for _ in 0..5 {
        frame(&mut a, &both);
    }
    assert_eq!(version(&a), was, "drawn again for nothing");
    // Each view is as it is with nobody beside it.
    let shot = |a: &crate::App, slot| a.gfx.as_ref().unwrap().read_target(slot).unwrap().rgba;
    let together = [shot(&a, 0), shot(&a, SECOND_SLOT)];
    frame(&mut a, &[ViewJob::D3(one)]);
    frame(&mut a, &[ViewJob::D3(one)]);
    assert!(shot(&a, 0) == together[0], "the first player's");
    let g = a.gfx.as_ref().unwrap();
    assert!(g.shadows.sun.as_ref().unwrap().one_alone());
    frame(&mut a, &both);
    assert!(shot(&a, SECOND_SLOT) == together[1], "the second's");
}

/// A lamp that stands in for the sun has its next map drawn a few faces a
/// picture beside the one it shows, and seldom; once it stands, its shadows
/// are those of a lamp that was always there.
#[test]
fn a_suns_lamp_is_drawn_a_few_faces_a_picture() {
    let lamp = |follows: bool| {
        move |_: &mut Vec<fio_json::Value>, things: &mut Vec<fio_json::Value>| {
            things.remove(0);
            let text = format!(
                r#"{{"type": "light", "pos": [-300, 200, 300], "properties": {{
                "type": "light", "name": "Sun", "intensity": 2.0, "radius": 3000.0,
                "state": "on", "casts_shadows": true, "follows_sun": {follows},
                "id": "903958e5-f84a-47d1-b363-3ba597237e44"}}, "io_connections": []}}"#
            );
            things.push(fio_json::parse(&text).unwrap());
        }
    };
    let run = |tag: &str, follows: bool| {
        let mut a = played(tag, Lighting::Simple, lamp(follows))?;
        let row = (0..a.ed.world.things.len()).find(|&r| {
            let name = a.ed.world.things.props[r].get("name");
            name.and_then(fio_json::Value::as_str) == Some("Sun")
        });
        let h = a.ed.world.things.handle(row.unwrap());
        let view = Camera {
            pos: [200.0, 200.0, 400.0],
            ..crate::frame_camera(&a.scene).0
        };
        let mut faces = Vec::new();
        for i in 0..90 {
            // (It stands from the sixtieth on.)
            let z = 300.0 - 4.0 * f64::from(i.min(60));
            let to = fio_math::DVec3::new(-300.0, 200.0, z);
            a.ed.world.set_thing_pos(h, to);
            frame(&mut a, &[ViewJob::D3(view)]);
            faces.push(a.gfx.as_ref().unwrap().shadows.faces_drawn_last);
        }
        let g = a.gfx.as_ref().unwrap();
        assert!(!g.shadows.pending(), "up to date");
        let shot = g.read_target(0).unwrap().rgba;
        Some((faces, shot))
    };
    let Some((faces, shot)) = run("sun-lamp", true) else {
        return;
    };
    let (_, other) = run("any-lamp", false).unwrap();
    let moving = &faces[2..60];
    println!("faces a picture: {faces:?}");
    assert!(moving.iter().all(|n| *n <= 2), "{faces:?}");
    let all: usize = moving.iter().sum();
    assert!((30..=66).contains(&all), "{all}");
    assert_eq!(faces[80..].iter().sum::<usize>(), 0, "{faces:?}");
    let off = shot.iter().zip(&other).filter(|(a, b)| a != b).count();
    assert_eq!(off, 0, "its shadows where it stands");
}

/// A lamp that stands in for the sun is out where Advanced has a sun of its
/// own that shines, with its shadow maps; not in Classic, nor when that sun
/// is out.
#[test]
fn there_is_one_sun_not_two() {
    let lamp = |things: &mut Vec<fio_json::Value>, follows: bool| {
        let text = format!(
            r#"{{"type": "light", "pos": [-300, 200, 300], "properties": {{
            "type": "light", "name": "Sun", "intensity": 2.0, "radius": 3000.0,
            "state": "on", "casts_shadows": true, "follows_sun": {follows},
            "id": "903958e5-f84a-47d1-b363-3ba597237e44"}}, "io_connections": []}}"#
        );
        things.push(fio_json::parse(&text).unwrap());
    };
    // (`None`: no such lamp.) The picture, and the lamps with a map.
    let shot = |tag: &str, renderer, follows: Option<bool>, sun: f64| {
        let with = |_: &mut Vec<fio_json::Value>, things: &mut Vec<fio_json::Value>| {
            things.remove(0);
            if let Some(f) = follows {
                lamp(things, f);
            }
        };
        let mut a = played(tag, renderer, with)?;
        if renderer == Lighting::Full {
            sun_from(&mut a, 100.0);
            let look = &mut a.scene.look;
            look.sun.as_mut().unwrap().rgb = [sun; 3];
        }
        let view = Camera {
            pos: [200.0, 200.0, 400.0],
            // (That view goes by all there is, the lamp too.)
            yaw: 230f32.to_radians(),
            pitch: -0.3,
            ..crate::frame_camera(&a.scene).0
        };
        frame(&mut a, &[ViewJob::D3(view)]);
        let g = a.gfx.as_ref().unwrap();
        Some((g.read_target(0).unwrap().rgba, g.shadows.with_maps()))
    };
    let Some(none) = shot("one-sun-0", Lighting::Full, None, 3.0) else {
        return;
    };
    let stands_in = shot("one-sun-1", Lighting::Full, Some(true), 3.0).unwrap();
    assert!(stands_in == none && none.1 == 0, "one sun");
    let any = shot("one-sun-2", Lighting::Full, Some(false), 3.0).unwrap();
    assert!(any.0 != none.0 && any.1 == 1, "any other lamp shines");
    let alone = shot("one-sun-3", Lighting::Full, Some(true), 0.0).unwrap();
    let other = shot("one-sun-4", Lighting::Full, Some(false), 0.0).unwrap();
    assert!(alone == other && alone.1 == 1, "no sun: the lamp");
    let classic = shot("one-sun-5", Lighting::Simple, Some(true), 0.0).unwrap();
    let other = shot("one-sun-6", Lighting::Simple, Some(false), 0.0).unwrap();
    assert!(classic == other && classic.1 == 1, "Classic has no other");
}

/// Classic has a sun of its own where the map says how bright: with it the
/// lamps that stand in for it are out, and without its shadows, on a card
/// with no room for them, or when it has gone out, they shine as ever.
#[test]
fn classic_has_a_sun_where_the_map_asks() {
    let shot = |tag: &str, small: bool, follows: Option<bool>, strength: f64, of: f64, on: bool| {
        let with = |_: &mut Vec<fio_json::Value>, things: &mut Vec<fio_json::Value>| {
            things.remove(0);
            if let Some(f) = follows {
                let text = format!(
                    r#"{{"type": "light", "pos": [-300, 200, 300], "properties": {{
                    "type": "light", "name": "Sun", "intensity": 2.0, "radius": 3000.0,
                    "state": "on", "casts_shadows": true, "follows_sun": {f},
                    "id": "903958e5-f84a-47d1-b363-3ba597237e44"}}, "io_connections": []}}"#
                );
                things.push(fio_json::parse(&text).unwrap());
            }
        };
        let limits = basic();
        let mut a = played_on(
            open(small.then_some(&limits))?,
            tag,
            Lighting::Simple,
            with,
        )?;
        sun_from(&mut a, 100.0);
        a.scene.look.classic_sun = strength;
        a.scene.look.sun.as_mut().unwrap().rgb = [of; 3];
        if !on {
            a.gfx.as_mut().unwrap().shadows.set_settings(false, 512);
        }
        let view = Camera {
            pos: [200.0, 200.0, 400.0],
            yaw: 230f32.to_radians(),
            pitch: -0.3,
            ..crate::frame_camera(&a.scene).0
        };
        frame(&mut a, &[ViewJob::D3(view)]);
        let g = a.gfx.as_ref().unwrap();
        let maps = (g.shadows.with_maps(), g.shadows.sun.is_some());
        Some((g.read_target(0).unwrap().rgba, maps))
    };
    let Some(dark) = shot("classic-sun-0", false, None, 0.0, 3.4, true) else {
        return;
    };
    assert_eq!(dark.1, (0, false), "not asked for, nothing made");
    let lamp = shot("classic-sun-1", false, Some(true), 0.0, 3.4, true).unwrap();
    assert!(lamp.0 != dark.0 && lamp.1 == (1, false), "the lamp");
    let sun = shot("classic-sun-2", false, None, 1.0, 3.4, true).unwrap();
    assert!(sun.0 != dark.0 && sun.0 != lamp.0 && sun.1 == (0, true));
    let one = shot("classic-sun-3", false, Some(true), 1.0, 3.4, true).unwrap();
    assert!(one == sun, "one sun, not two");
    let any = shot("classic-sun-4", false, Some(false), 1.0, 3.4, true).unwrap();
    assert!(any.0 != sun.0 && any.1 == (1, true), "any other lamp shines");
    let out = shot("classic-sun-5", false, Some(true), 1.0, 0.0, true).unwrap();
    assert!(out == lamp, "it has gone out");
    let bare = shot("classic-sun-6", false, Some(true), 0.0, 3.4, false).unwrap();
    let off = shot("classic-sun-7", false, Some(true), 1.0, 3.4, false).unwrap();
    assert!(off == bare && !off.1.1, "shadows are off: the lamp");
    let small = shot("classic-sun-8", true, Some(true), 1.0, 3.4, true).unwrap();
    let lamp = shot("classic-sun-9", true, Some(true), 0.0, 3.4, true).unwrap();
    assert!(small == lamp && small.1 == (1, false), "no room for its map");
}

/// Classic's own sun beside a lamp that stands in for it: `SUN_MAP=...
/// cargo test -p fio-app --bin fio-app a_sun_in_classic_timed -- --ignored
/// --nocapture`, of a map with one lamp that follows the sun.
#[test]
#[ignore = "a measurement"]
fn a_sun_in_classic_timed() {
    let Some(g) = open(None) else { return };
    let map = std::env::var("SUN_MAP").expect("SUN_MAP");
    let mut a = app("classic-sun-timed", &map, g);
    let base = crate::frame_camera(&a.scene).0;
    let views = [
        ("hall", [-262.0, 278.0, 1900.0], 300f32, -6f32),
        ("corridor", [1098.0, 92.0, 1772.0], 88.0, -7.0),
        ("roof", [-1800.0, 1800.0, 900.0], 45.0, -40.0),
    ];
    let frame = |a: &mut crate::App, cam: Camera, az: f64, sun: f64| {
        a.sync_scene();
        sun_from(a, az);
        a.scene.look.classic_sun = sun;
        a.sync_scene();
        a.gfx.as_mut().unwrap().bench_3d(&[cam], 640, 400, false).0[0]
    };
    let lamp = (0..a.ed.world.things.len())
        .find(|&r| {
            let p = &a.ed.world.things.props[r];
            p.get("follows_sun").is_some_and(fio_json::Value::truthy)
        })
        .map(|r| a.ed.world.things.handle(r));
    let home = lamp.map(|h| a.ed.world.things.pos[a.ed.world.things.row(h).unwrap()]);
    let cams = views.map(|(_, pos, yaw, pitch)| Camera {
        pos,
        yaw: yaw.to_radians(),
        pitch: pitch.to_radians(),
        ..base
    });
    for sun in [0.0, 1.0, 0.0, 1.0] {
        frame(&mut a, cams[0], 235.0, sun);
        a.scene.textures.as_mut().unwrap().wait();
    }
    // What each has drawn, still and moved, and how it looks.
    for (v, cam) in cams.iter().enumerate() {
        for sun in [0.0, 1.0] {
            let mut drawn = Vec::new();
            for az in [235.0, 235.0, 236.0] {
                if let (Some(h), Some(home)) = (lamp, home) {
                    let to = home + fio_math::DVec3::new(0.0, 0.0, az - 235.0);
                    a.ed.world.set_thing_pos(h, to);
                }
                let before = fio_app::drawn::now();
                frame(&mut a, *cam, az, sun);
                let d = fio_app::drawn::now().since(before);
                drawn.push(format!("{} draws {} tris", d.draws, d.tris));
            }
            println!("{} sun {sun}: {}", views[v].0, drawn.join(", "));
            if let Ok(dir) = std::env::var("SUN_PICTURES") {
                let g = a.gfx.as_mut().unwrap();
                let p = g.bench_3d(&[*cam], 960, 600, true).1.unwrap();
                let file = format!("{dir}/{}_{sun}.png", views[v].0);
                image::save_buffer(file, &p.rgba, p.width, p.height, image::ColorType::Rgba8).unwrap();
            }
        }
    }
    let middle = |mut v: Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v[v.len() / 2]
    };
    eprintln!("open");
    for (v, cam) in cams.iter().enumerate() {
        // By turns, so that what else the computer does falls on both.
        let mut took: [Vec<f64>; 4] = Default::default();
        for round in 0..3 {
            for (k, sun) in [0.0, 1.0].into_iter().enumerate() {
                for i in 0..5 {
                    let t = frame(&mut a, *cam, 235.0, sun);
                    if i > 1 {
                        took[k].push(t);
                    }
                }
                for i in 0..3 {
                    let gone = f64::from(round * 3 + i);
                    if let (Some(h), Some(home)) = (lamp, home) {
                        let to = home + fio_math::DVec3::new(0.0, 0.0, gone);
                        a.ed.world.set_thing_pos(h, to);
                    }
                    took[2 + k].push(frame(&mut a, *cam, 235.0 + gone * 0.2, sun));
                }
            }
        }
        let [lamp, own, lamp_moved, own_moved] = took.map(middle);
        println!(
            "{}: the lamp {lamp:.2} ms, the sun {own:.2}; moved every picture {lamp_moved:.2}, {own_moved:.2}",
            views[v].0
        );
    }
}

/// What a sun that moves costs and how smoothly its shadows go: `SUN_MAP=...
/// cargo test --release -p fio-app --bin fio-app a_moving_sun_timed --
/// --ignored --nocapture`.
#[test]
#[ignore = "a measurement"]
fn a_moving_sun_timed() {
    let Some(g) = open(None) else { return };
    let map = std::env::var("SUN_MAP").expect("SUN_MAP");
    let mut a = app("sun-timed", &map, g);
    let middle = |mut v: Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v[v.len() / 2]
    };
    let views = [
        ("corridor", [1098.0, 92.0, 1772.0], 88f32, -7f32),
        ("hall", [-262.0, 278.0, 1900.0], 300.0, -6.0),
    ];
    let cams = |a: &crate::App| {
        let base = crate::frame_camera(&a.scene).0;
        views.map(|(_, pos, yaw, pitch)| Camera {
            pos,
            yaw: yaw.to_radians(),
            pitch: pitch.to_radians(),
            ..base
        })
    };
    let frame = |a: &mut crate::App, cam: Camera| {
        a.sync_scene();
        a.gfx.as_mut().unwrap().bench_3d(&[cam], 1280, 800, false).0[0]
    };
    let eyes = cams(&a);
    // Classic: a lamp that stands, one that is put elsewhere each frame.
    for _ in 0..5 {
        frame(&mut a, eyes[0]);
    }
    a.scene.textures.as_mut().unwrap().wait();
    let sun = (0..a.ed.world.things.len())
        .find(|&r| {
            let name = a.ed.world.things.props[r].get("name");
            name.and_then(fio_json::Value::as_str) == Some("Rooms/Atrium_Sun")
        })
        .map(|r| a.ed.world.things.handle(r));
    for (v, cam) in eyes.iter().enumerate() {
        let still = middle((0..60).map(|_| frame(&mut a, *cam)).collect());
        let Some(h) = sun else { continue };
        let home = a.ed.world.things.pos[a.ed.world.things.row(h).unwrap()];
        let to = |a: &mut crate::App, z: f64| {
            a.ed.world
                .set_thing_pos(h, home + fio_math::DVec3::new(0.0, 0.0, z))
        };
        let moved = middle(
            (0..60)
                .map(|i| {
                    to(&mut a, f64::from(i));
                    frame(&mut a, *cam)
                })
                .collect(),
        );
        to(&mut a, 0.0);
        println!(
            "Classic {}: {still:.2} ms, its lamp moved {moved:.2}",
            views[v].0
        );
    }
    a.set_lighting(Lighting::Full);
    a.gfx.as_ref().unwrap().later.make_all(2, |_| true);
    let mut az = 235.0;
    for (v, cam) in eyes.iter().enumerate() {
        for _ in 0..20 {
            sun_from(&mut a, az);
            frame(&mut a, *cam);
        }
        let still = middle((0..60).map(|_| frame(&mut a, *cam)).collect());
        let looked = middle(
            (0..60)
                .map(|i| {
                    sun_from(&mut a, az + f64::from(i % 2) * 0.01);
                    frame(&mut a, *cam)
                })
                .collect(),
        );
        let moved = middle(
            (0..60)
                .map(|_| {
                    az += 0.1;
                    sun_from(&mut a, az);
                    frame(&mut a, *cam)
                })
                .collect(),
        );
        println!("Advanced {}: {still:.2} ms; the look alone changed {looked:.2}; its map drawn again {moved:.2}", views[v].0);
    }
    let s = &a.gfx.as_ref().unwrap().shadows;
    let sun = s.sun.as_ref().unwrap();
    let texel = sun.frame.unwrap().texel;
    println!(
        "a map of {}, a texel {texel:.2} units, {} shadows of brushes and models",
        sun.want().unwrap().size,
        s.shown(|_| false, Some(0))
    );
    // How far a picture goes from one step to the next, and how much of that
    // is there and back (edges that crawl).
    a.scene.look.grain = 0.0;
    for step in [0.0, 0.05, 0.1, 0.2, 0.4f64] {
        for (v, cam) in eyes.iter().enumerate() {
            let shots: Vec<Vec<u8>> = (0..(4.0 / step).min(40.0) as usize)
                .map(|i| {
                    a.sync_scene();
                    sun_from(&mut a, 218.0 + i as f64 * step);
                    a.scene.look.grain = 0.0;
                    a.sync_scene();
                    let g = a.gfx.as_mut().unwrap();
                    let p = g.bench_3d(&[*cam], 1280, 800, true).1.unwrap().rgba;
                    p.chunks_exact(4).map(|c| c[1]).collect()
                })
                .collect();
            let (mut most, mut way, mut back) = (vec![0u32; 256], 0u64, 0u64);
            for p in 0..shots[0].len() {
                let (mut one, mut all) = (0u8, 0u32);
                for w in shots.windows(2) {
                    let d = w[0][p].abs_diff(w[1][p]);
                    one = one.max(d);
                    all += u32::from(d);
                }
                most[one as usize] += 1;
                // (Of the pixels an edge went over once: lit to dark or back.)
                let net = u32::from(shots[0][p].abs_diff(shots.last().unwrap()[p]));
                if net > 24 {
                    way += u64::from(all);
                    back += u64::from(all - net);
                }
            }
            let over =
                |n: usize| most[n..].iter().sum::<u32>() as f64 * 100.0 / shots[0].len() as f64;
            println!("{step} degrees, {}: pixels that jump by more than 8 / 16 / 32 of 255 in a step: {:.2} / {:.2} / {:.2}%; there and back {:.0}% of the way", views[v].0, over(9), over(17), over(33), back as f64 * 100.0 / way.max(1) as f64);
        }
    }
}

/// The Player Start's Picture: each row changes what it says it does with
/// simple and with full lighting, and the usual values change nothing.
#[test]
fn the_picture_of_a_map_is_its_player_starts() {
    let Some(g) = open(None) else { return };
    let mut a = app("picture", MAP, g);
    let start = a.ed.primary_start().unwrap();
    let mut shot = |a: &mut crate::App, more: &str| {
        let r = a.ed.world.things.row(start).unwrap();
        let old = a.ed.world.things.props[r].clone();
        let mut p = old.clone();
        for (k, v) in fio_json::parse(more).unwrap().as_object().unwrap().iter() {
            p.insert(k.clone(), v.clone());
        }
        a.ed.set_thing_props(start, "Picture", p);
        let rgba = picture(a);
        a.ed.set_thing_props(start, "Picture", old);
        let sum: u64 = rgba
            .chunks(4)
            .flat_map(|c| &c[..3])
            .map(|v| u64::from(*v))
            .sum();
        (sum as f64 / (rgba.len() / 4 * 3) as f64, rgba)
    };
    for full in [false, true] {
        if full {
            let g = a.gfx.as_mut().unwrap();
            g.hd_set.wait = true;
            g.set_lighting(Lighting::Full);
            g.finish_advanced(true);
            a.lighting = Lighting::Full;
            picture(&mut a);
        }
        let own = shot(&mut a, "{}");
        let usual =
            r#"{"hd_brightness": 1, "hd_ambient": 0.1, "hd_ambient_color": [255, 255, 255]}"#;
        assert!(
            shot(&mut a, usual).1 == own.1,
            "full {full}: the usual values"
        );
        let mean = |a: &mut crate::App, more: &str| {
            let m = shot(a, more).0;
            println!("full {full}: {more} {m:.1}, its own {:.1}", own.0);
            m
        };
        let half = mean(&mut a, r#"{"hd_brightness": 0.5}"#);
        assert!((0.35..0.65).contains(&(half / own.0)), "{half}");
        assert!(mean(&mut a, r#"{"hd_brightness": 1.5}"#) > own.0 * 1.15);
        // (The editor's own marks are drawn over it, as bright as ever.)
        assert!(mean(&mut a, r#"{"hd_brightness": 0}"#) < own.0 * 0.2);
        assert!(mean(&mut a, r#"{"hd_ambient": 0.4}"#) > own.0 * 1.1);
        assert!(mean(&mut a, r#"{"hd_ambient": 0}"#) < own.0);
        // (These two are full lighting's alone.)
        for more in [r#"{"hd_exposure": 1}"#, r#"{"hd_contrast": 1.6}"#] {
            assert_eq!(shot(&mut a, more).1 != own.1, full, "{more}");
        }
        assert!(shot(&mut a, "{}").1 == own.1, "and back again");
    }
}
