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
    let (cam, _) = crate::frame_camera(&a.scene);
    a.sync_scene();
    a.scene.textures.as_mut().unwrap().wait();
    a.sync_scene();
    let g = a.gfx.as_mut().unwrap();
    g.bench_3d(&[cam], 240, 160, true)
        .1
        .expect("read back")
        .rgba
}

fn open(as_if: Option<&wgpu::Limits>) -> Option<Gfx> {
    match Card::open_as(wgpu::Instance::default(), None, as_if) {
        Ok(card) => Some(Gfx::make(card)),
        Err(e) => {
            eprintln!("no adapter, skipped: {e}");
            None
        }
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
    g.later.make_all(2);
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

fn says(a: &crate::App) -> Vec<String> {
    let plain = a.ui.console.entries().iter().map(Entry::plain);
    plain.filter(|t| t.contains("Advanced")).collect()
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
        assert!(picture(&mut a) == want, "{fault:?}: as another draws it");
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
    } else {
        assert!(
            g.trouble.said().is_none(),
            "{fault:?}: {:?}",
            g.trouble.said()
        );
        assert!(picture(&mut a) == want, "{fault:?}: another picture");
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
    classic_goes_on(Fault::Limit, true, "");
    classic_goes_on(Fault::Limit, false, "");
}

#[test]
fn classic_goes_on_without_a_feature() {
    classic_goes_on(Fault::Feature, true, "");
    classic_goes_on(Fault::Feature, false, "");
}

#[test]
fn classic_goes_on_without_a_shader() {
    classic_goes_on(Fault::Shader, true, "");
    classic_goes_on(Fault::Shader, false, "");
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
    classic_goes_on(Fault::Lost, true, "stopped answering");
    classic_goes_on(Fault::Lost, false, "stopped answering");
}

/// A card that lacks one of Advanced's needs: it is not made at all, one line
/// says what is missing, and Classic draws as on a larger card.
#[test]
fn a_card_without_its_needs_is_not_given_advanced() {
    let Some(g) = open(None) else { return };
    let want = picture(&mut app("adv-large", MAP, g));
    let basic = wgpu::Limits::downlevel_defaults();
    let few = |n| wgpu::Limits {
        max_sampled_textures_per_shader_stage: n,
        ..basic.clone()
    };
    for (limits, why) in [
        (few(16), "20 textures read at once, and this one has 16"),
        (few(19), "20 textures read at once, and this one has 19"),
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
        assert!(picture(&mut a) == want, "{why}: another picture");
    }
}

/// Cards of several sizes, down to the basic ones and below: Classic starts,
/// all of its pipelines are made, and it draws maps with everything in them
/// without wgpu refusing anything (it would panic).
#[test]
fn classic_draws_on_small_cards() {
    let basic = wgpu::Limits::downlevel_defaults();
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
                    g.later.make_all(1);
                    let mut a = app(&format!("small-{textures}-{layers}"), "_SHOWCASE", g);
                    let p = picture(&mut a);
                    let first = &p[..4];
                    assert!(
                        p.chunks_exact(4).any(|c| c != first),
                        "{textures}, {layers}: a blank picture"
                    );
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
