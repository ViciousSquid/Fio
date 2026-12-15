//! The sprite pass (`renderer/forward/instancing.py::draw_sprites_instanced`,
//! Advanced's the same): one instanced strip per sprite, back to front,
//! blended, depth-tested without depth writes. The instances are built by
//! `fio_app::sprites` (only when the entity table or the eye changed); the
//! shader is the 3D prelude's `sprite_vs` / `sprite_fs` / `sprite_fs_hd`.

use super::{Build, ScenePass, Stage, Sync, View};

pub struct Sprites {
    classic: wgpu::RenderPipeline,
    hd: wgpu::RenderPipeline,
    buf: wgpu::Buffer,
    count: u32,
    /// `scene.sprites.version` uploaded.
    seen: Option<u64>,
}

impl Sprites {
    pub fn new(b: &Build<'_>) -> Sprites {
        let module = b.module("sprites", SHADER);
        let layout = b.layout("sprites", &[]);
        let attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2, 2 => Float32, 3 => Float32, 4 => Uint32];
        let pipe = |entry: &str, format: wgpu::TextureFormat| {
            b.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("sprites"),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("sprite_vs"),
                    compilation_options: Default::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<fio_app::sprites::SpriteInstance>() as u64,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &attrs,
                    })],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleStrip, ..Default::default() },
                depth_stencil: Some(wgpu::DepthStencilState {
                    depth_compare: Some(wgpu::CompareFunction::Less),
                    ..b.depth(false)
                }),
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        Sprites {
            classic: pipe("sprite_fs", b.scene_format),
            hd: pipe("sprite_fs_hd", b.hdr_format),
            buf: b.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("sprites"),
                size: 32,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            count: 0,
            seen: None,
        }
    }
}

impl ScenePass for Sprites {
    fn name(&self) -> &'static str {
        "sprites"
    }

    /// The instances, when they changed (an edit, or the eye moved and the
    /// back-to-front order with it).
    fn sync(&mut self, s: &mut Sync<'_>) {
        let sprites = &s.scene.sprites;
        if self.seen == Some(sprites.version) {
            return;
        }
        self.seen = Some(sprites.version);
        let data: &[u8] = bytemuck::cast_slice(&sprites.instances);
        if data.len() as u64 > self.buf.size() {
            self.buf = s.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("sprites"),
                size: (data.len() as u64).next_power_of_two(),
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        if !data.is_empty() {
            s.queue.write_buffer(&self.buf, 0, data);
        }
        self.count = sprites.instances.len() as u32;
        s.uploaded += data.len();
    }

    fn key(&self) -> u64 {
        self.seen.unwrap_or(u64::MAX)
    }

    fn stages(&self) -> &'static [Stage] {
        &[Stage::Sprites]
    }

    fn draw(&self, _stage: Stage, pass: &mut wgpu::RenderPass<'_>, view: &View<'_>) {
        if self.count == 0 {
            return;
        }
        pass.set_pipeline(if view.hd { &self.hd } else { &self.classic });
        pass.set_vertex_buffer(0, self.buf.slice(..));
        pass.draw(0..4, 0..self.count);
    }
}

const SHADER: &str = r#"
// The sprite pass (`sprite.vert` / `sprite.frag`, instanced): a quad about
// the row's centre, sized by its `sprite_size`, facing the camera or
// turned to its fixed yaw (or stood along another up: a monster in a
// gravity volume, -20001 - k). Python flips images for GL (v up); these
// are stored top row first, so v runs down. Texels under 0.1 alpha are
// discarded; the rest are fogged and blended at the row's opacity.
struct SO {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) @interpolate(flat) tex_id: u32,
    @location(2) wp: vec3<f32>,
    @location(3) @interpolate(flat) alpha: f32,
};
@vertex fn sprite_vs(@builtin(vertex_index) vi: u32, @location(0) c: vec3<f32>, @location(1) size: vec2<f32>,
                     @location(2) yaw: f32, @location(3) alpha: f32, @location(4) tex: u32) -> SO {
    let a = vec2<f32>(f32(vi & 1u) - 0.5, f32(vi >> 1u) - 0.5);
    var right = u.right.xyz;
    var up = u.up.xyz;
    if (yaw > -9999.0) {
        right = vec3<f32>(cos(yaw), 0.0, -sin(yaw));
        up = vec3<f32>(0.0, 1.0, 0.0);
    }
    if (yaw < -20000.5) {
        let k = -20001.0 - yaw;
        var local_up = vec3<f32>(-1.0, 0.0, 0.0);
        if (k < 0.5) { local_up = vec3<f32>(0.0, 1.0, 0.0); }
        else if (k < 1.5) { local_up = vec3<f32>(0.0, -1.0, 0.0); }
        else if (k < 2.5) { local_up = vec3<f32>(0.0, 0.0, 1.0); }
        else if (k < 3.5) { local_up = vec3<f32>(0.0, 0.0, -1.0); }
        else if (k < 4.5) { local_up = vec3<f32>(1.0, 0.0, 0.0); }
        let back = cross(u.right.xyz, u.up.xyz);
        let upright = local_up - back * dot(local_up, back);
        if (dot(upright, upright) > 1e-4) {
            up = normalize(upright);
            right = normalize(cross(up, back));
        }
    }
    let wp = c + right * a.x * size.x + up * a.y * size.y;
    var o: SO;
    o.pos = u.vp * vec4<f32>(wp, 1.0);
    o.uv = vec2<f32>(a.x + 0.5, 0.5 - a.y);
    o.tex_id = tex_map[tex];
    o.wp = wp;
    o.alpha = alpha;
    return o;
}
fn sprite_texel(i: SO) -> vec4<f32> {
    let t = texel(i.uv, i.tex_id, dpdx(i.uv), dpdy(i.uv));
    if (t.a < 0.1) { discard; }
    return t;
}
@fragment fn sprite_fs(i: SO) -> @location(0) vec4<f32> {
    let t = sprite_texel(i);
    return vec4<f32>(mix(t.rgb, u.fog_col.rgb, fog_amount(i.wp)), t.a * i.alpha);
}
// Advanced: the sprite's display colour as scene light (the HDR target
// holds linear light), fogged with the scene-light fog.
@fragment fn sprite_fs_hd(i: SO) -> @location(0) vec4<f32> {
    let t = sprite_texel(i);
    return vec4<f32>(mix(display_to_scene(t.rgb), u.hd_fog.rgb, fog_amount(i.wp)), t.a * i.alpha);
}
"#;
