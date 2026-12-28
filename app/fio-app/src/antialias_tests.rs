//! The console's `antialiasing` (`aa`), and what it draws with.

use crate::console_tests::{app, run};
use fio_app::antialias::{from_settings, Antialias};

#[test]
fn the_command_takes_its_words_answers_and_is_saved() {
    let mut a = app("antialiasing");
    assert_eq!(a.ui.settings.antialias, Antialias::Default);
    let kept = |a: &crate::App| from_settings(&a.ui.settings.read_text());
    for (line, says, is) in [
        ("antialiasing 0", "0 (off)", Antialias::Off),
        ("aa", "1 (edge filter)", Antialias::Filter),
        ("antialiasing off", "0 (off)", Antialias::Off),
        ("AA 1", "1 (edge filter)", Antialias::Filter),
        ("aa 2", "2 (2 samples a pixel)", Antialias::Samples(2)),
        ("aa 4", "4 (4 samples a pixel)", Antialias::Samples(4)),
        (
            "antialiasing 8",
            "8 (8 samples a pixel)",
            Antialias::Samples(8),
        ),
        (
            "antialiasing default",
            "default (it goes by the quality)",
            Antialias::Default,
        ),
    ] {
        assert_eq!(
            run(&mut a, line),
            [format!("[Info] Antialiasing: {says}")],
            "{line}"
        );
        assert_eq!((a.ui.settings.antialias, kept(&a)), (is, is), "{line}");
    }
    run(&mut a, "aa 4");
    for bad in ["3", "16", "-1", "0.5", "1.0", "on", "high", "2 4", "nan"] {
        assert_eq!(
            run(&mut a, &format!("aa {bad}")),
            ["[Error] Usage: aa [0|1|2|4|8|default]   (0 or off = none, 1 = edge filter, 2, 4, 8 = samples a pixel)"],
        );
    }
    assert_eq!(
        (a.ui.settings.antialias, kept(&a)),
        (Antialias::Samples(4), Antialias::Samples(4))
    );
    assert!(run(&mut a, "help")[0]
        .lines()
        .any(|l| l.starts_with("antialiasing / aa ")));
}

/// A map's own is for its Play: neither set nor saved as the user's.
#[test]
fn a_maps_choice_is_not_the_users() {
    let mut a = app("antialiasing-map");
    run(&mut a, "aa 1");
    a.toggle_play();
    a.console_command("antialiasing 4", true);
    assert_eq!(a.ui.settings.antialias, Antialias::Filter);
    assert_eq!(from_settings(&a.ui.settings.read_text()), Antialias::Filter);
    a.toggle_play();
}

const RGBA: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const HDR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const SIZE: [u32; 2] = [64, 64];

fn device() -> Option<(wgpu::Device, crate::uploads::Queue)> {
    // (The native backends: a depth texture is read with textureLoad.)
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::PRIMARY,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let adapter = pollster::block_on(instance.request_adapter(&Default::default())).ok()?;
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default())).ok()?;
    let queue = crate::uploads::Queue::new(&device, queue);
    Some((device, queue))
}

fn picture(d: &wgpu::Device, format: wgpu::TextureFormat) -> wgpu::TextureView {
    let t = d.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: SIZE[0],
            height: SIZE[1],
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    t.create_view(&Default::default())
}

/// The picture's bytes, a row of `texel` bytes a pixel after another.
fn read(
    d: &wgpu::Device,
    q: &crate::uploads::Queue,
    mut enc: wgpu::CommandEncoder,
    v: &wgpu::TextureView,
    texel: u32,
) -> Vec<u8> {
    let row = SIZE[0] * texel;
    assert_eq!(row % 256, 0);
    let buf = d.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(row * SIZE[1]),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    enc.copy_texture_to_buffer(
        v.texture().as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buf,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: None,
            },
        },
        v.texture().size(),
    );
    q.submit([enc.finish()]);
    buf.slice(..).map_async(wgpu::MapMode::Read, |_| {});
    d.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
    let data = buf.slice(..).get_mapped_range().expect("mapped").to_vec();
    data
}

/// A slanted edge: a light triangle at depth 0.25 over what the target was
/// cleared to; its alpha a half.
const EDGE: &str = r#"
@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let p = array<vec2<f32>, 3>(vec2<f32>(-1.0, -1.0), vec2<f32>(0.6, -1.0), vec2<f32>(-1.0, 3.0))[i];
    return vec4<f32>(p, 0.25, 1.0);
}
@fragment fn one() -> @location(0) vec4<f32> { return vec4<f32>(0.9, 0.8, 0.7, 0.5); }
struct Two { @location(0) a: vec4<f32>, @location(1) b: vec4<f32> };
@fragment fn two() -> Two { return Two(vec4<f32>(50.0, 50.0, 50.0, 0.5), vec4<f32>(0.25)); }
"#;

fn edge(
    d: &wgpu::Device,
    fs: &str,
    formats: &[wgpu::TextureFormat],
    depth: bool,
    samples: u32,
) -> wgpu::RenderPipeline {
    let module = d.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(EDGE.into()),
    });
    let targets: Vec<_> = formats.iter().map(|f| Some((*f).into())).collect();
    d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: None,
        layout: None,
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some(fs),
            compilation_options: Default::default(),
            targets: &targets,
        }),
        primitive: Default::default(),
        depth_stencil: depth.then(|| wgpu::DepthStencilState {
            format: DEPTH,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Less),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: crate::multisample::state(samples),
        multiview_mask: None,
        cache: None,
    })
}

fn attach(
    view: &wgpu::TextureView,
    clear: wgpu::Color,
) -> Option<wgpu::RenderPassColorAttachment<'_>> {
    Some(wgpu::RenderPassColorAttachment {
        view,
        depth_slice: None,
        resolve_target: None,
        ops: wgpu::Operations {
            load: wgpu::LoadOp::Clear(clear),
            store: wgpu::StoreOp::Store,
        },
    })
}

/// Classic's filter smooths the edge, leaves the rest as it was to the bit,
/// and keeps the picture's alpha.
#[test]
fn the_edge_filter_touches_the_edge_alone() {
    let Some((d, q)) = device() else {
        eprintln!("no adapter: skipped");
        return;
    };
    let scope = d.push_error_scope(wgpu::ErrorFilter::Validation);
    let filter = crate::hd_post::EdgeFilter::new(&d, RGBA);
    let from = filter.target(&d, &q, SIZE);
    let out = picture(&d, RGBA);
    let mut enc = d.create_command_encoder(&Default::default());
    let dark = wgpu::Color {
        r: 0.1,
        g: 0.1,
        b: 0.1,
        a: 1.0,
    };
    {
        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: &[attach(&from.view, dark)],
            ..Default::default()
        });
        pass.set_pipeline(&edge(&d, "one", &[RGBA], false, 1));
        pass.draw(0..3, 0..1);
    }
    filter.draw(&mut enc, &from, &out);
    let after = read(&d, &q, enc, &out, 4);
    let before = read(
        &d,
        &q,
        d.create_command_encoder(&Default::default()),
        &from.view,
        4,
    );
    assert!(pollster::block_on(scope.pop()).is_none());
    let at = |p: &[u8], x: usize, y: usize| -> [u8; 4] {
        p[(y * 64 + x) * 4..][..4].try_into().unwrap()
    };
    let mut smoothed = 0;
    for y in 2..62 {
        // Where the row goes from light to dark.
        let step = (0..64)
            .find(|&x| at(&before, x, y)[0] < 100)
            .expect("an edge");
        for x in 0..64 {
            let (a, b) = (at(&before, x, y), at(&after, x, y));
            assert_eq!(a[3], b[3], "alpha at {x}, {y}");
            if x.abs_diff(step) > 3 {
                assert_eq!(a, b, "{x}, {y}");
            } else {
                smoothed += usize::from((40..200).contains(&b[0]));
            }
        }
    }
    assert!(smoothed > 30, "{smoothed} pixels between light and dark");
}

/// What the adapter says it can draw it can: the targets of both renderers
/// and what resolves them are made without a word from the validation. A
/// count it cannot draw becomes one it can.
#[test]
fn a_count_the_adapter_names_can_be_drawn() {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::PRIMARY,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let Ok(adapter) = pollster::block_on(instance.request_adapter(&Default::default())) else {
        eprintln!("no adapter: skipped");
        return;
    };
    let own = wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES;
    for features in [wgpu::Features::empty(), adapter.features() & own] {
        let d = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            required_features: features,
            ..Default::default()
        }))
        .expect("device")
        .0;
        let can = |n| crate::multisample::can_draw(&adapter, &d, &[RGBA, HDR, DEPTH], n);
        // (WebGPU promises 4 of these everywhere.)
        assert!(can(4));
        for wanted in [2, 4, 8] {
            let Antialias::Samples(n) = Antialias::Samples(wanted).within(can) else {
                assert!(!can(2), "{wanted}");
                continue;
            };
            eprintln!("{features:?}: {wanted} a pixel is drawn as {n}");
            assert!(n <= wanted && can(n));
            let scope = d.push_error_scope(wgpu::ErrorFilter::Validation);
            for (format, hd) in [(RGBA, false), (HDR, true)] {
                let r = crate::multisample::Resolver::new(&d, n, [format, DEPTH], hd);
                r.targets(&d, SIZE);
            }
            let error = pollster::block_on(scope.pop());
            assert!(error.is_none(), "{n}: {error:?}");
        }
    }
}

/// Advanced's samples: a pixel half lamp, half dark wall is shown between
/// the two (a plain mean is all lamp); its depth, reflectance and data are
/// the farthest sample's. Away from the edge nothing is changed.
#[test]
fn a_bright_edge_is_resolved_as_it_will_be_seen() {
    let Some((d, q)) = device() else {
        eprintln!("no adapter: skipped");
        return;
    };
    let scope = d.push_error_scope(wgpu::ErrorFilter::Validation);
    let resolver = crate::multisample::Resolver::new(&d, 4, [HDR, DEPTH], true);
    let multi = resolver.targets(&d, SIZE);
    multi.begin(&q, 1.0);
    let (colour, data, depth) = (picture(&d, HDR), picture(&d, HDR), picture(&d, DEPTH));
    let dark = wgpu::Color {
        r: 0.05,
        g: 0.05,
        b: 0.05,
        a: 1.0,
    };
    let mut enc = d.create_command_encoder(&Default::default());
    {
        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: &[
                attach(&multi.colour, dark),
                attach(multi.data.as_ref().unwrap(), wgpu::Color::WHITE),
            ],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &multi.depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(0.75),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        pass.set_pipeline(&edge(&d, "two", &[HDR, HDR], true, 4));
        pass.draw(0..3, 0..1);
    }
    resolver.resolve(&mut enc, &multi, Some([&colour, &data]), &depth);
    let colours = read(&d, &q, enc, &colour, 8);
    let again = || d.create_command_encoder(&Default::default());
    let datas = read(&d, &q, again(), &data, 8);
    let depths = read(&d, &q, again(), &depth, 4);
    assert!(pollster::block_on(scope.pop()).is_none());
    // A half float, of those there are here (normal, above nought).
    let half = |p: &[u8], i: usize| {
        let h = u16::from_le_bytes([p[i * 2], p[i * 2 + 1]]);
        (1.0 + f32::from(h & 0x3ff) / 1024.0) * 2f32.powi(i32::from(h >> 10) - 15)
    };
    let shown = |c: f32| c / (1.0 + c);
    let mut between = 0;
    for i in 0..64 * 64 {
        let (r, a, n) = (
            half(&colours, i * 4),
            half(&colours, i * 4 + 3),
            half(&datas, i * 4),
        );
        let z = f32::from_le_bytes(depths[i * 4..][..4].try_into().unwrap());
        // All of the lamp's or all of the wall's, whichever is farthest.
        let lamp = z == 0.25;
        assert!(lamp || z == 0.75, "depth {z}");
        assert_eq!((a, n), if lamp { (0.5, 0.25) } else { (1.0, 1.0) });
        if lamp {
            assert!((r - 50.0).abs() < 0.1, "{r}");
        } else if r > 0.06 {
            between += 1;
            // One to three samples of four: as much of the way as they are.
            let part = (shown(r) - shown(0.05)) / (shown(50.0) - shown(0.05));
            let near = (part * 4.0).round();
            assert!((1.0..=3.0).contains(&near), "{part}");
            assert!((part - near / 4.0).abs() < 0.02, "{part}");
        }
    }
    assert!(between > 30, "{between} pixels of the edge");
}

/// The surfaces' shader for samples: both renderers' cut-out edges are in it,
/// it is a valid module, and the one for one sample a pixel has none of it.
#[test]
fn the_shader_for_samples_validates() {
    use wgpu::naga;
    for (subgroups, advanced) in [(false, false), (true, false), (false, true), (true, true)] {
        let one = crate::gfx::shader_3d(subgroups, advanced, true, crate::gfx::LIGHT_ROWS);
        assert!(!one.contains("sample_mask"));
        let src = crate::gfx::shader_3d_many(subgroups, advanced, true, 4, crate::gfx::LIGHT_ROWS);
        // (Classic's has its own edge alone.)
        let edges = 1 + usize::from(advanced);
        assert_eq!(src.matches("cover = clamp").count(), edges);
        assert_eq!(src.matches("let edge = fwidth(t.a)").count(), edges);
        let module = naga::front::wgsl::parse_str(&src)
            .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&src)));
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::all(),
        )
        .subgroup_stages(naga::valid::ShaderStages::all())
        .subgroup_operations(naga::valid::SubgroupOperationSet::all())
        .validate(&module)
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&src)));
    }
}

/// The pipelines for samples are never offered to the threads that make the
/// rest at a start (gfx_start.rs): they are made when drawn with, once, and
/// again for another count.
#[test]
fn a_start_makes_no_pipeline_for_samples() {
    use crate::later;
    let Some((d, _)) = device() else {
        eprintln!("no adapter: skipped");
        return;
    };
    let d = later::Device::new(&d);
    let shader = |d: &later::Device| {
        d.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: None,
            source: wgpu::ShaderSource::Wgsl(EDGE.into()),
        })
    };
    let module = shader(&d);
    let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let again = {
        let (d, asked) = ((*d).clone(), asked.clone());
        move |samples| {
            asked.lock().unwrap().push(samples);
            shader(&later::Device::new(&d))
        }
    };
    let mut pipe = crate::multisample::Sampled::new(
        &d,
        again,
        &later::RenderPipelineDescriptor {
            label: None,
            layout: None,
            vertex: later::VertexState {
                module: &module,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(later::FragmentState {
                module: &module,
                entry_point: Some("one"),
                compilation_options: Default::default(),
                targets: &[Some(RGBA.into())],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        },
    );
    assert_eq!(d.names(), ["one"]);
    d.make_all(1, |_| true);
    let _: &wgpu::RenderPipeline = pipe.at(1);
    assert!(asked.lock().unwrap().is_empty());
    for _ in 0..2 {
        let _: &wgpu::RenderPipeline = pipe.at(4);
    }
    assert_eq!(*asked.lock().unwrap(), [4]);
    assert!(d.names().is_empty());
    pipe.free();
    let _: &wgpu::RenderPipeline = pipe.at(4);
    assert_eq!(*asked.lock().unwrap(), [4, 4]);
}
