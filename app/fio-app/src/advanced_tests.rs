//! Classic without Advanced: nothing of Advanced's before it is picked,
//! Classic's picture as it was whatever stops Advanced, and both on cards of
//! several sizes. On whatever adapter there is (a software one will do), with
//! no window; a smaller card is this one's device given a smaller one's
//! limits, which wgpu then holds everything to.

use super::*;
use fio_app::console::Entry;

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
    a.gfx = Some(gfx);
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
        max_storage_buffers_per_shader_stage: 5,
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
    g.set_renderer(Renderer::Advanced);
    g.finish_advanced(true);
    assert_eq!(
        (g.renderer(), g.news.take()),
        (Renderer::Advanced, Some(Ok(())))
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
    g.set_renderer(Renderer::Classic);
    g.let_go();
    // (The pipelines that wireframes make when first drawn aside: none is.)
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
    plain.filter(|t| t.contains("Advanced")).collect()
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
    let saved = a.ui.settings.save_renderer(Renderer::Advanced);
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
    a.set_renderer(Renderer::Advanced, None);
    for _ in 0..2000 {
        a.sync_scene();
        if !a.gfx.as_ref().unwrap().settling() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let g = a.gfx.as_ref().unwrap();
    assert_eq!(
        (g.renderer(), g.has_advanced()),
        (Renderer::Classic, false),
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
        said[0].contains("Classic is used") && said[0].contains(says_so),
        "{fault:?}: {said:?}"
    );
    assert_eq!(a.renderer, Renderer::Classic, "what the bar shows");
    let kept = fio_app::renderers::from_settings(&a.ui.settings.read_text());
    assert_eq!(kept, Renderer::Advanced, "the saved setting");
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
        a.set_renderer(Renderer::Advanced, None);
        a.sync_scene();
        assert!(!a.gfx.as_ref().unwrap().has_advanced());
        let said = says(&a);
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(said[0].contains(why), "{said:?}");
        same(&picture(&mut a), &want, why);
    }
}

/// A card with exactly what Advanced needs draws with it (`card::ADVANCED`
/// asks for no less than its shaders take), a terrain and water too.
#[test]
fn advanced_draws_on_a_card_that_just_meets_its_needs() {
    let limits = wgpu::Limits {
        max_sampled_textures_per_shader_stage: 21,
        max_color_attachments: 2,
        ..basic()
    };
    assert_eq!(
        fio_app::card::unmet(&fio_app::card::ADVANCED, &limits),
        None
    );
    let Some(mut g) = open(Some(&limits)) else {
        return;
    };
    g.wait_for_materials();
    g.set_renderer(Renderer::Advanced);
    g.finish_advanced(true);
    assert_eq!(g.renderer(), Renderer::Advanced, "{:?}", g.news);
    let mut a = app("adv-least", "_SHOWCASE", g);
    a.renderer = Renderer::Advanced;
    picture(&mut a);
    let g = a.gfx.as_ref().unwrap();
    assert_eq!(g.renderer(), Renderer::Advanced);
    assert_eq!(g.trouble.said(), None);
}

/// Switched to while running, Advanced draws what it draws from the start,
/// and Classic again what it drew before; the toast comes when it draws.
#[test]
fn a_switch_draws_what_a_start_does() {
    let Some(mut g) = open(None) else { return };
    // (Every material map before the picture.)
    g.wait_for_materials();
    g.set_renderer(Renderer::Advanced);
    g.finish_advanced(true);
    let mut from_start = app("adv-start", MAP, g);
    from_start.renderer = Renderer::Advanced;
    let advanced = picture(&mut from_start);
    let mut g = open(None).unwrap();
    g.wait_for_materials();
    let mut a = app("adv-switch", MAP, g);
    let classic = picture(&mut a);
    assert!(classic != advanced);
    for _ in 0..2 {
        a.set_renderer(Renderer::Advanced, None);
        a.gfx.as_mut().unwrap().finish_advanced(true);
        same(&picture(&mut a), &advanced, "switched to Advanced");
        assert!(a.gfx.as_ref().unwrap().renderer() == Renderer::Advanced);
        a.set_renderer(Renderer::Classic, None);
        same(&picture(&mut a), &classic, "back to Classic");
    }
    let said = says(&a);
    // (Two that come far apart, on a slow machine, are two lines.)
    let together = said == ["Renderer: Advanced  \u{d7}2"];
    assert!(
        together || said == ["Renderer: Advanced"; 2],
        "once a switch: {said:?}"
    );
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
    a.set_renderer(Renderer::Advanced, None);
    let asked = ms(t);
    let mut meanwhile = Vec::new();
    while a.gfx.as_ref().unwrap().renderer() == Renderer::Classic {
        let (synced, all) = frame(&mut a);
        if a.gfx.as_ref().unwrap().renderer() == Renderer::Classic {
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
    a.set_renderer(Renderer::Classic, None);
    frame(&mut a);
    let t = std::time::Instant::now();
    a.set_renderer(Renderer::Advanced, None);
    println!(
        "a second switch {:.0} ms, and its frame {:.0}",
        ms(t),
        frame(&mut a).1
    );
}
