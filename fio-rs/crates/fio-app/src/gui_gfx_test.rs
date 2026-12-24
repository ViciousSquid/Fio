//! The GUI screens' pass drawn offscreen (a software adapter will do): the
//! shader and pipelines are valid, a screen shows its picture, and the
//! cursor and hover are the uniforms' work. A child of `gfx` so it builds
//! the 3D view's groups as `Gfx::new` does.

use super::*;
use fio_app::gui_screens::{GuiScreens, GUI_DRAW_DISTANCE};
use fio_world::World;

const PANEL: &str = r#"{"brushes": [
    {"id": "panel", "pos": [0, 100, 0], "size": [160, 120, 4], "textures": {"north": "tools/gui.png"},
     "gui_faces": {"north": {"size": [512, 384], "background_colour": [200, 30, 20], "elements": [
        {"type": "button", "name": "Go", "rect": [0, 0, 512, 384], "text": "",
         "fill": [20, 30, 200], "border": [20, 30, 200]}]}}}
], "things": []}"#;

struct Setup {
    device: wgpu::Device,
    queue: crate::uploads::Queue,
    ubuf: wgpu::Buffer,
    ubind: wgpu::BindGroup,
    textures: TexArray,
    light_bind: wgpu::BindGroup,
    gui: crate::gui_gfx::GuiPass,
}

fn setup() -> Option<Setup> {
    let instance = wgpu::Instance::default();
    let adapter = pollster::block_on(instance.request_adapter(&Default::default())).ok()?;
    let desc = wgpu::DeviceDescriptor {
        required_limits: crate::hd_env::limits(&adapter),
        ..Default::default()
    };
    let (device, queue) = pollster::block_on(adapter.request_device(&desc)).ok()?;
    let queue = crate::uploads::Queue::new(&device, queue);
    let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: None,
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        }],
    });
    let ubuf = buffer(
        &device,
        224 + (crate::hd_env::U_FLOATS * 4) as u64,
        wgpu::BufferUsages::UNIFORM,
    );
    let ubind = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &bgl,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: ubuf.as_entire_binding(),
        }],
    });
    let tex_layout = TexArray::layout(&device);
    let textures = TexArray::new(&device, &tex_layout);
    let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Buffer {
            ty,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    };
    let [s2, s3, s4] = crate::passes::shadows::layout_entries();
    let [e10, e11, e15, e16, e12] = crate::hd_env::layout_entries();
    let light_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("lights"),
        entries: &[
            entry(0, wgpu::BufferBindingType::Uniform),
            entry(1, wgpu::BufferBindingType::Storage { read_only: true }),
            s2,
            s3,
            s4,
            // The frame's reads (gfx.rs): colour copy, depth, sampler.
            wgpu::BindGroupLayoutEntry {
                binding: 5,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 6,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Depth,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 7,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
            e10,
            e11,
            e12,
            e15,
            e16,
            crate::passes::sun_map::layout_entry(),
            crate::cookies::layout_entry(),
        ],
    });
    let light_buf = buffer(
        &device,
        (MAX_LIGHTS * 96) as u64,
        wgpu::BufferUsages::UNIFORM,
    );
    let cluster_buf = buffer(&device, 16, wgpu::BufferUsages::STORAGE);
    let later = crate::later::Device::new(&device);
    let shadows = crate::passes::shadows::Shadows::new(&later, &queue);
    let stand_in = |format| make_tex(&device, 1, 1, format, wgpu::TextureUsages::TEXTURE_BINDING);
    let (frame_colour, frame_depth) = (stand_in(SCENE_FORMAT), stand_in(DEPTH_FORMAT));
    let frame_samp = device.create_sampler(&wgpu::SamplerDescriptor::default());
    let env = crate::hd_env::HdEnv::new(&device, &queue);
    let cookies = crate::cookies::Cookies::new(&device);
    let light_bind = light_bind_group(
        &device,
        &light_layout,
        &light_buf,
        &cluster_buf,
        &shadows,
        [&frame_colour, &frame_depth],
        &frame_samp,
        &env,
        &cookies,
    );
    let shader = later.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("map"),
        source: wgpu::ShaderSource::Wgsl((shader_3d(false) + crate::gui_gfx::GUI_WGSL).into()),
    });
    let gui = crate::gui_gfx::GuiPass::new(
        &later,
        &shader,
        [&bgl, &tex_layout, &light_layout],
        SCENE_FORMAT,
        HDR_FORMAT,
        DEPTH_FORMAT,
    );
    Some(Setup {
        device,
        queue,
        ubuf,
        ubind,
        textures,
        light_bind,
        gui,
    })
}

/// The target's side in pixels.
const SIDE: u32 = 256;

/// Draw the screens into a SIDE x SIDE target of `format`; the pixels as f32.
fn draw(s: &Setup, hd: bool) -> Vec<[f32; 4]> {
    let (w, h) = (SIDE, SIDE);
    let format = if hd { HDR_FORMAT } else { SCENE_FORMAT };
    let target = s.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let depth = s.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: DEPTH_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    // World to clip: x / 100, (y - 100) / 100, depth 0.5; HD's 1 / exposure 1.
    let mut u = vec![0.0f32; 56];
    u[0] = 0.01;
    u[5] = 0.01;
    u[13] = -1.0;
    u[14] = 0.5;
    u[15] = 1.0;
    u[40] = 1.0;
    u[41] = 1.0;
    // The view distance (`right.w`): past it nothing is drawn.
    u[51] = 4096.0;
    s.queue.write_buffer(&s.ubuf, 0, bytes(&u));
    let view = target.create_view(&Default::default());
    let dview = depth.create_view(&Default::default());
    let mut enc = s.device.create_command_encoder(&Default::default());
    {
        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &dview,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Discard,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        pass.set_bind_group(0, &s.ubind, &[]);
        s.gui.draw(&mut pass, hd, &s.textures.bind, &s.light_bind);
    }
    let texel = if hd { 8u32 } else { 4 };
    let bpr = (w * texel).div_ceil(256) * 256;
    let buf = s.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: (bpr * h) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    enc.copy_texture_to_buffer(
        target.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buf,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(bpr),
                rows_per_image: Some(h),
            },
        },
        wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
    );
    s.queue.submit([enc.finish()]);
    let slice = buf.slice(..);
    slice.map_async(wgpu::MapMode::Read, |_| {});
    let _ = s.device.poll(wgpu::PollType::wait_indefinitely());
    let data = slice.get_mapped_range().expect("mapped");
    let mut out = Vec::new();
    for y in 0..h as usize {
        for x in 0..w as usize {
            let i = y * bpr as usize + x * texel as usize;
            out.push(if hd {
                let c = |k: usize| {
                    f16_to_f32(u16::from_le_bytes([data[i + 2 * k], data[i + 2 * k + 1]]))
                };
                [c(0), c(1), c(2), c(3)]
            } else {
                [0, 1, 2, 3].map(|k| data[i + k] as f32 / 255.0)
            });
        }
    }
    out
}

fn f16_to_f32(h: u16) -> f32 {
    let s = if h & 0x8000 != 0 { -1.0 } else { 1.0 };
    let e = ((h >> 10) & 0x1f) as i32;
    let m = (h & 0x3ff) as f32;
    s * match e {
        0 => m * 2f32.powi(-24),
        31 => f32::INFINITY,
        _ => (1.0 + m / 1024.0) * 2f32.powi(e - 15),
    }
}

#[test]
fn the_gui_pass_draws_a_screen_with_its_hover_and_cursor() {
    let Some(mut s) = setup() else {
        eprintln!("no wgpu adapter here: the GUI pass is not drawn");
        return;
    };
    let root = fio_sim::assets::default_project_root();
    let mut world = World::from_level(&fio_json::parse(PANEL).unwrap()).unwrap();
    let mut screens = GuiScreens::new(&root);
    // The panel's GUI face looks along +z or -z: from 300 out on its side.
    for z in [300.0, -300.0] {
        screens.sync(&mut world, None, [0.0, 100.0, z], GUI_DRAW_DISTANCE, 0.0);
        if !screens.draws.is_empty() {
            break;
        }
    }
    assert_eq!(screens.draws.len(), 1, "the screen is drawn from its side");
    s.gui.apply(&s.device, &s.queue, &mut screens);
    let px = draw(&s, false);
    let at = |px: &[[f32; 4]], x: usize, y: usize| px[y * SIDE as usize + x];
    // The middle: the button's blue fill; outside the panel: the clear.
    let mid = at(&px, 128, 128);
    assert!(
        (mid[2] - 200.0 / 255.0).abs() < 0.03 && mid[0] < 0.15,
        "{mid:?}"
    );
    assert_eq!(at(&px, 1, 1), [0.0, 0.0, 0.0, 1.0]);
    // Hovered: 18 % toward white; the cursor's dot at the middle.
    screens.draws[0].uniform.hover = [0.0, 0.0, 1.0, 1.0];
    screens.draws[0].uniform.cursor = [0.5, 0.5, 1.0, 0.0];
    screens.version += 1;
    s.gui.apply(&s.device, &s.queue, &mut screens);
    let px = draw(&s, false);
    let lit = at(&px, 80, 80);
    let want = 200.0 / 255.0 * 0.82 + 0.18;
    assert!(
        (lit[2] - want).abs() < 0.03 && lit[0] > 0.15,
        "{lit:?} want blue {want}"
    );
    let dot = at(&px, 128, 128);
    assert!(dot[0] > 0.95 && dot[1] > 0.95 && dot[2] > 0.95, "{dot:?}");
    // Advanced: the same screen, as scene light (blue the strongest).
    let hd = draw(&s, true);
    let c = at(&hd, 80, 80);
    assert!(c[2] > c[0] && c[2] > 0.0, "{c:?}");
}
