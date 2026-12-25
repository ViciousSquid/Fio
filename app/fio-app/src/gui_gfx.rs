//! The GUI screens' pass (`engine/gui_surface_gl.py`'s `_VERT` / `_FRAG`):
//! each screen's picture over its face, unlit and unfogged, depth-tested
//! against the scene without writing depth, pulled towards the eye
//! (`glPolygonOffset(-1, -4)`) and alpha-blended; the hover, a pressed
//! button, a terminal's inverse video and scanlines, and the cursor come
//! from the screen's uniforms, so moving the aim costs no bake.
//!
//! Drawn in the view's own pass after the sprites, in Classic and Advanced
//! (Advanced's frame holds scene light: the screen's display colour goes in
//! through `display_to_scene`, as the sprites' do; Python draws the screens
//! after its finishing passes, so here the grade touches them too).
//!
//! The shader is part of the 3D view's module (`GUI_WGSL` is appended to
//! it): `u` (group 0) is the view's, group 3 is the screen's.

use fio_app::drawn::Draw as _;
use std::collections::HashMap;

use crate::passes::{Both, Build};
use fio_app::gui_bake::Picture;
use fio_app::gui_screens::{GuiScreens, GuiVertex, PictureKey, ScreenUniform};

/// Appended to the 3D shader (`gfx::SHADER`).
pub const GUI_WGSL: &str = r#"
// ---- GUI screens (gui_surface_gl._VERT / _FRAG) ----
struct G { hover: vec4<f32>, cut: vec4<f32>, cursor: vec4<f32>, canvas: vec4<f32>,
           term: vec4<f32>, glass: vec4<f32>, quad: vec4<f32>, motion: vec4<f32> };
@group(3) @binding(0) var<uniform> g: G;
@group(3) @binding(1) var gui_tex: texture_2d<f32>;
@group(3) @binding(2) var gui_samp: sampler;
struct GO { @builtin(position) pos: vec4<f32>, @location(0) uv: vec2<f32>, @location(1) wp: vec3<f32>,
            @location(2) shade: vec4<f32> };
@vertex fn gui_vs(@location(0) p: vec3<f32>, @location(1) uv: vec2<f32>, @location(2) shade: vec4<f32>) -> GO {
    var o: GO;
    o.pos = clip_of(p);
    o.uv = uv;
    o.wp = p;
    o.shade = shade;
    return o;
}
fn gui_colour(i: GO) -> vec4<f32> {
    // An animated element's scroll and fade (`offset`, `alpha`).
    var c = textureSample(gui_tex, gui_samp, i.uv + g.motion.xy);
    if (beyond(i.wp)) { discard; }
    let f = g.quad.xy + i.uv * g.quad.zw;
    // A terminal's glass goes on under the frame round it, beyond the
    // picture (`gui_models::Screen::open`): `gui_bake`'s tint of it.
    let under = g.canvas.w >= 0.0 && (any(f < vec2<f32>(0.0)) || any(f > vec2<f32>(1.0)));
    if (under) {
        let t = vec3<f32>(floor(g.canvas.w / 65536.0), floor(g.canvas.w / 256.0) % 256.0, g.canvas.w % 256.0);
        let q = f * 2.0 - 1.0;
        let shade = clamp(1.25 - (q.x * q.x * 0.55 + q.y * q.y * 0.75), 0.35, 1.25);
        c = vec4<f32>(t / 255.0 * shade, c.a);
    }
    c.a = c.a * g.motion.z;
    // Only the cursor, over what moves.
    if (g.motion.w > 0.5) { c = vec4<f32>(0.0); }
    // `_FLAP_FRAG`: a flap's light, and a glint as it turns up into it.
    c = vec4<f32>(c.rgb * i.shade.rgb + max(i.shade.rgb - 1.0, vec3<f32>(0.0)) * 0.10, c.a * i.shade.a);
    var lit = g.hover.x >= 0.0 && f.x >= g.hover.x && f.x <= g.hover.z
           && f.y >= g.hover.y && f.y <= g.hover.w;
    if (lit && g.cut.x > 0.5) {
        let p = f * g.canvas.xy;
        let h = g.hover * vec4<f32>(g.canvas.xy, g.canvas.xy);
        let corner = i32(g.cut.x + 0.5);
        var across = h.z - p.x;
        if (corner == 1 || corner == 3) { across = p.x - h.x; }
        var down = h.w - p.y;
        if (corner == 1 || corner == 2) { down = p.y - h.y; }
        lit = across + down >= g.cut.y;
    }
    if (lit) {
        if (g.term.a > 0.5) {
            // Inverse video.
            var rgb = abs(g.term.rgb - c.rgb);
            if (g.cut.z > 0.5) { rgb = rgb * 0.6; }
            c = vec4<f32>(rgb, c.a);
        } else if (g.cut.z > 0.5) {
            c = vec4<f32>(c.rgb * 0.72, c.a);
        } else {
            c = vec4<f32>(mix(c.rgb, vec3<f32>(1.0), 0.18), c.a);
        }
    }
    if (g.term.a > 0.5 && (under || (f.x >= g.glass.x && f.x <= g.glass.z
            && f.y >= g.glass.y && f.y <= g.glass.w))) {
        c = vec4<f32>(c.rgb * (0.84 + 0.16 * cos(f.y * g.canvas.z * 6.2831853)), c.a);
    }
    if (g.cursor.z > 0.5) {
        let d = (i.uv - g.cursor.xy) * g.canvas.xy;
        let r = length(d);
        let ring = g.canvas.x / 96.0;
        var lc = vec3<f32>(1.0);
        if (g.term.a > 0.5) { lc = g.term.rgb; }
        if (r < ring) { c = vec4<f32>(lc, 1.0); }
        else if (r < ring * 1.6) { c = vec4<f32>(0.0, 0.0, 0.0, max(c.a, 0.8)); }
    }
    // (Python leaves the distance fog out of a screen, which then shines
    // through it and pops at the clip.)
    return vec4<f32>(mix(c.rgb * g.cut.w, u.fog_col.rgb, fog_amount(i.wp)), c.a);
}
@fragment fn gui_fs(i: GO) -> @location(0) vec4<f32> {
    return gui_colour(i);
}
// Advanced: the screen's display colour as scene light.
@fragment fn gui_fs_hd(i: GO) -> @location(0) vec4<f32> {
    var c = gui_colour(i);
    if (g.motion.w < -0.5) {
        // An element over its screen, blended here in scene light: its
        // soft edges as they come out where it is baked into the picture.
        let a = clamp(c.a, 0.0, 1.0);
        let bright = dot(c.rgb, vec3<f32>(0.299, 0.587, 0.114));
        c.a = mix(1.0 - pow(1.0 - a, 2.2), pow(a, 2.2), clamp(bright, 0.0, 1.0));
    }
    return vec4<f32>(display_to_scene(c.rgb), c.a);
}
"#;

const UNIFORM_SIZE: u64 = std::mem::size_of::<ScreenUniform>() as u64;

struct Held {
    bind: wgpu::BindGroup,
    view: wgpu::TextureView,
}

/// The GPU side of [`GuiScreens`]: a texture per picture, the screens'
/// triangles, one uniform slot per screen drawn.
pub struct GuiPass {
    pipe: Both<crate::later::RenderPipeline>,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    /// The animated elements': they wrap round.
    sampler_wrap: wgpu::Sampler,
    align: u64,
    ubuf: wgpu::Buffer,
    vbuf: wgpu::Buffer,
    flaps: wgpu::Buffer,
    flaps_seen: Option<u64>,
    pictures: HashMap<PictureKey, Held>,
    draws: Vec<(PictureKey, u32, u32, u32, bool)>,
    verts_seen: Option<u64>,
    seen: Option<u64>,
    /// Moves when what the pass draws changed (for the view's redraw key).
    pub version: u64,
}

fn mip_chain(p: &Picture) -> Vec<(u32, u32, Vec<u8>)> {
    let mut out = vec![(p.w, p.h, p.px.clone())];
    loop {
        let (w, h, px) = out.last().expect("level");
        if *w == 1 && *h == 1 {
            break;
        }
        let (nw, nh) = ((*w / 2).max(1), (*h / 2).max(1));
        let mut next = vec![0u8; (nw * nh * 4) as usize];
        for y in 0..nh {
            for x in 0..nw {
                let mut sum = [0u32; 4];
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let sx = (x * 2 + dx).min(w - 1);
                    let sy = (y * 2 + dy).min(h - 1);
                    let i = ((sy * w + sx) * 4) as usize;
                    for k in 0..4 {
                        sum[k] += px[i + k] as u32;
                    }
                }
                let o = ((y * nw + x) * 4) as usize;
                for k in 0..4 {
                    next[o + k] = ((sum[k] + 2) / 4) as u8;
                }
            }
        }
        out.push((nw, nh, next));
    }
    out
}

fn pipe(
    b: &Build<'_>,
    module: &crate::later::ShaderModule,
    layout: &wgpu::BindGroupLayout,
) -> crate::later::RenderPipeline {
    let pl = b.layout("gui screens", &[layout]);
    let attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2, 2 => Float32x4];
    b.device
        .create_render_pipeline(&crate::later::RenderPipelineDescriptor {
            label: Some("gui screens"),
            layout: Some(&pl),
            vertex: crate::later::VertexState {
                module,
                entry_point: Some("gui_vs"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<GuiVertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &attrs,
                })],
            },
            fragment: Some(crate::later::FragmentState {
                module,
                entry_point: Some(&b.fs("gui_fs")),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: b.format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            // `glDisable(GL_CULL_FACE)`: the screens facing away are
            // left out before they get here.
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: b.depth_format,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                // `glPolygonOffset(-1.0, -4.0)`.
                bias: wgpu::DepthBiasState {
                    constant: -4,
                    slope_scale: -1.0,
                    clamp: 0.0,
                },
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        })
}

impl GuiPass {
    /// `module` holds [`GUI_WGSL`].
    pub fn new(b: &Build<'_>, module: &crate::later::ShaderModule) -> GuiPass {
        let device = b.device;
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("gui screen"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: true,
                        min_binding_size: wgpu::BufferSize::new(UNIFORM_SIZE),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let sampler_for = |wrap: wgpu::AddressMode| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("gui screens"),
                address_mode_u: wrap,
                address_mode_v: wrap,
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                mipmap_filter: wgpu::MipmapFilterMode::Linear,
                ..Default::default()
            })
        };
        let sampler = sampler_for(wgpu::AddressMode::ClampToEdge);
        let sampler_wrap = sampler_for(wgpu::AddressMode::Repeat);
        let align = (device.limits().min_uniform_buffer_offset_alignment as u64).max(UNIFORM_SIZE);
        let ubuf = Self::uniform_buffer(device, align * 4);
        let vbuf = Self::vertex_buffer(device, 64);
        let flaps = Self::vertex_buffer(device, 64);
        GuiPass {
            pipe: Both::new(pipe(b, module, &layout)),
            layout,
            sampler,
            sampler_wrap,
            align,
            ubuf,
            vbuf,
            flaps,
            flaps_seen: None,
            pictures: HashMap::new(),
            draws: Vec::new(),
            verts_seen: None,
            seen: None,
            version: 0,
        }
    }

    /// As `ScenePass::advanced`, with Advanced's module of [`GUI_WGSL`].
    pub fn advanced(&mut self, b: Option<(&Build<'_>, &crate::later::ShaderModule)>) {
        let made = b.map(|(b, module)| pipe(b, module, &self.layout));
        self.pipe.set_advanced(made);
    }

    fn uniform_buffer(device: &wgpu::Device, size: u64) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("gui uniforms"),
            size,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    fn vertex_buffer(device: &wgpu::Device, size: u64) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("gui screens"),
            size: size.max(64),
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    fn bind(
        &self,
        device: &wgpu::Device,
        key: &PictureKey,
        view: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        let sampler = if matches!(key, PictureKey::Element(..)) {
            &self.sampler_wrap
        } else {
            &self.sampler
        };
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("gui screen"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &self.ubuf,
                        offset: 0,
                        size: wgpu::BufferSize::new(UNIFORM_SIZE),
                    }),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
            ],
        })
    }

    fn upload(
        &mut self,
        device: &wgpu::Device,
        queue: &crate::uploads::Queue,
        key: PictureKey,
        p: &Picture,
    ) {
        // (No wider than the card's pictures: `card::Classic`.)
        let most = device.limits().max_texture_dimension_2d;
        let mut levels = mip_chain(p);
        levels.retain(|(w, h, _)| (*w).max(*h) <= most);
        let size = wgpu::Extent3d {
            width: levels[0].0,
            height: levels[0].1,
            depth_or_array_layers: 1,
        };
        if let Some(h) = self
            .pictures
            .get(&key)
            .filter(|h| h.view.texture().size() == size)
        {
            // The next frame of a GIF, or a changed value.
            Self::write(queue, h.view.texture(), &levels);
            return;
        }
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("gui screen"),
            size,
            mip_level_count: levels.len() as u32,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            // Sampled as stored, as Python's GL_RGBA texture is.
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        Self::write(queue, &texture, &levels);
        let view = texture.create_view(&Default::default());
        let bind = self.bind(device, &key, &view);
        self.pictures.insert(key, Held { bind, view });
    }

    fn write(
        queue: &crate::uploads::Queue,
        texture: &wgpu::Texture,
        levels: &[(u32, u32, Vec<u8>)],
    ) {
        for (level, (w, h, px)) in levels.iter().enumerate() {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture,
                    mip_level: level as u32,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                px,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(w * 4),
                    rows_per_image: Some(*h),
                },
                wgpu::Extent3d {
                    width: *w,
                    height: *h,
                    depth_or_array_layers: 1,
                },
            );
        }
    }

    /// Take what `screens` changed: pictures, triangles, this frame's
    /// screens and their uniforms.
    pub fn apply(
        &mut self,
        device: &wgpu::Device,
        queue: &crate::uploads::Queue,
        screens: &mut GuiScreens,
    ) {
        for key in screens.forget.drain(..) {
            self.pictures.remove(&key);
        }
        for (key, p) in std::mem::take(&mut screens.uploads) {
            self.upload(device, queue, key, &p);
        }
        if self.verts_seen != Some(screens.verts_version) {
            self.verts_seen = Some(screens.verts_version);
            let data: &[u8] = bytemuck::cast_slice(&screens.verts);
            if data.len() as u64 > self.vbuf.size() {
                self.vbuf = Self::vertex_buffer(device, (data.len() as u64).next_power_of_two());
            }
            if !data.is_empty() {
                queue.write_buffer(&self.vbuf, 0, data);
            }
        }
        if self.flaps_seen != Some(screens.flaps_version) {
            self.flaps_seen = Some(screens.flaps_version);
            let data: &[u8] = bytemuck::cast_slice(&screens.flap_verts);
            if data.len() as u64 > self.flaps.size() {
                self.flaps = Self::vertex_buffer(device, (data.len() as u64).next_power_of_two());
            }
            if !data.is_empty() {
                queue.write_buffer(&self.flaps, 0, data);
            }
        }
        if self.seen == Some(screens.version) {
            return;
        }
        self.seen = Some(screens.version);
        self.version += 1;
        let need = self.align * screens.draws.len().max(1) as u64;
        if need > self.ubuf.size() {
            self.ubuf = Self::uniform_buffer(device, need.next_power_of_two());
            // The bind groups name the buffer: made again for the new one.
            let views: Vec<(PictureKey, wgpu::TextureView)> = self
                .pictures
                .iter()
                .map(|(k, h)| (k.clone(), h.view.clone()))
                .collect();
            for (k, view) in views {
                let bind = self.bind(device, &k, &view);
                if let Some(h) = self.pictures.get_mut(&k) {
                    h.bind = bind;
                }
            }
        }
        let mut data = vec![0u8; (self.align * screens.draws.len() as u64) as usize];
        self.draws.clear();
        for (i, d) in screens.draws.iter().enumerate() {
            let at = i * self.align as usize;
            data[at..at + UNIFORM_SIZE as usize].copy_from_slice(bytemuck::bytes_of(&d.uniform));
            self.draws
                .push((d.picture.clone(), d.first, d.count, at as u32, d.flaps));
        }
        if !data.is_empty() {
            queue.write_buffer(&self.ubuf, 0, &data);
        }
    }

    /// Record the screens into the view's pass (`hd`: its HDR target).
    pub fn draw(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        hd: bool,
        tex: &wgpu::BindGroup,
        lights: &wgpu::BindGroup,
    ) {
        if self.draws.is_empty() {
            return;
        }
        pass.set_pipeline(self.pipe.of(hd));
        pass.set_bind_group(1, tex, &[]);
        pass.set_bind_group(2, lights, &[]);
        pass.set_vertex_buffer(0, self.vbuf.slice(..));
        let mut held = false;
        for (key, first, count, offset, flaps) in &self.draws {
            let Some(h) = self.pictures.get(key) else {
                continue;
            };
            if *flaps != held {
                held = *flaps;
                pass.set_vertex_buffer(0, if held { &self.flaps } else { &self.vbuf }.slice(..));
            }
            pass.set_bind_group(3, &h.bind, &[*offset]);
            pass.draw_list(*first..*first + *count, 0..1);
        }
    }
}
