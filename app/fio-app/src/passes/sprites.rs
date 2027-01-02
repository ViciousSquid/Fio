//! The sprite pass (`renderer/forward/instancing.py::draw_sprites_instanced`,
//! Advanced's the same): one instanced strip per sprite, back to front,
//! blended, depth-tested without depth writes. The instances are built by
//! `fio_app::sprites` (only when the entity table or the eye changed); the
//! shader is the 3D prelude's `sprite_vs` / `sprite_fs` / `sprite_fs_hd`.
//! The weapon pickups are rows of the same instances: the shader draws a
//! row with pickup columns as `core/pickup_pass.py`'s `sprite_pickup`
//! program does (turned plate or coin, its edge, lit by the world).
//!
//! In Play the pass then draws what `qt_game_view` draws after the scene,
//! in its order: the bullet marks (`draw_bullet_marks`: black cubes,
//! opaque), the rockets (additive billboards) and the monsters'
//! projectiles (blended billboards), each list uploaded only when the
//! simulation changed it.

use super::{Both, Build, NearShare, ScenePass, Stage, Sync, View};
use fio_app::drawn::{Begin as _, Draw as _};
use std::sync::{Arc, Mutex};

struct Pipes {
    blended: crate::later::RenderPipeline,
    /// A rocket's glow.
    additive: crate::later::RenderPipeline,
    /// The bullet marks' cubes.
    /// The shadows of monsters and players on what is behind them.
    shade: crate::later::RenderPipeline,
    mark: crate::later::RenderPipeline,
    /// How near they are, for the fog ([`NearShare`]): no colour.
    near: crate::later::RenderPipeline,
}

/// How many players and monsters throw a shadow at once.
const MOST_SHADES: usize = 12;

pub struct Sprites {
    /// Players and monsters throw shadows (`Knob::PlayerShadows`).
    shades: bool,
    /// Which rows do: the nearest [`MOST_SHADES`].
    shading: Vec<u32>,
    pipes: Both<Pipes>,
    buf: wgpu::Buffer,
    count: u32,
    /// `scene.sprites.version` uploaded.
    seen: Option<u64>,
    /// The same as each mirror and portal view sees them
    /// (`sprites.mirrored`).
    mirror_buf: wgpu::Buffer,
    mirror_ranges: Vec<std::ops::Range<u32>>,
    mirror_seen: Option<u64>,
    /// Play's billboards: rockets (additive), then projectiles (blended).
    play_buf: wgpu::Buffer,
    rockets: u32,
    play_count: u32,
    play_seen: Option<u64>,
    /// The bullet marks' cubes.
    mark_buf: wgpu::Buffer,
    mark_vertices: u32,
    marks_seen: Option<u64>,
    near: Arc<Mutex<NearShare>>,
    depth_format: wgpu::TextureFormat,
}

fn vertex_buffer(device: &wgpu::Device, label: &str, size: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

/// Write `data` to `buf`, grown (to a power of two) when it does not fit.
fn upload(s: &mut Sync<'_>, buf: &mut wgpu::Buffer, label: &str, data: &[u8]) {
    if data.len() as u64 > buf.size() {
        *buf = vertex_buffer(s.device, label, (data.len() as u64).next_power_of_two());
    }
    if !data.is_empty() {
        s.queue.write_buffer(buf, 0, data);
    }
    s.uploaded += data.len();
}

/// `GL_SRC_ALPHA, GL_ONE`: a rocket's glow.
const ADDITIVE: wgpu::BlendState = wgpu::BlendState {
    color: wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::SrcAlpha,
        dst_factor: wgpu::BlendFactor::One,
        operation: wgpu::BlendOperation::Add,
    },
    alpha: wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::SrcAlpha,
        dst_factor: wgpu::BlendFactor::One,
        operation: wgpu::BlendOperation::Add,
    },
};

impl Pipes {
    fn new(b: &Build<'_>) -> Pipes {
        let module = b.module("sprites", SHADER);
        let layout = b.layout("sprites", &[]);
        let attrs = wgpu::vertex_attr_array![
            0 => Float32x3, 1 => Float32x2, 2 => Float32, 3 => Float32, 4 => Uint32,
            5 => Float32x4, 6 => Float32x3, 7 => Float32x3, 8 => Float32x4,
            9 => Float32x2
        ];
        let pipe = |blend: wgpu::BlendState| {
            b.device
                .create_render_pipeline(&crate::later::RenderPipelineDescriptor {
                    label: Some("sprites"),
                    layout: Some(&layout),
                    vertex: crate::later::VertexState {
                        module: &module,
                        entry_point: Some("sprite_vs"),
                        compilation_options: Default::default(),
                        buffers: &[Some(wgpu::VertexBufferLayout {
                            array_stride: std::mem::size_of::<fio_app::sprites::SpriteInstance>()
                                as u64,
                            step_mode: wgpu::VertexStepMode::Instance,
                            attributes: &attrs,
                        })],
                    },
                    fragment: Some(crate::later::FragmentState {
                        module: &module,
                        entry_point: Some(&b.fs("sprite_fs")),
                        compilation_options: Default::default(),
                        targets: &[Some(wgpu::ColorTargetState {
                            format: b.format,
                            blend: Some(blend),
                            write_mask: wgpu::ColorWrites::ALL,
                        })],
                    }),
                    primitive: wgpu::PrimitiveState {
                        topology: wgpu::PrimitiveTopology::TriangleStrip,
                        ..Default::default()
                    },
                    depth_stencil: Some(wgpu::DepthStencilState {
                        depth_compare: Some(wgpu::CompareFunction::Less),
                        ..b.depth(false)
                    }),
                    multisample: Default::default(),
                    multiview_mask: None,
                    cache: None,
                })
        };
        // The bullet marks: `simple` in black at alpha 1. Python writes
        // depth; here, as every pass after the opaque one, the marks only
        // test it (the frame's depth is read-only from then on, passes.rs).
        // A mark lies flat on its wall, so nothing drawn later can tell.
        let mark_attrs = wgpu::vertex_attr_array![0 => Float32x3];
        let shade = b
            .device
            .create_render_pipeline(&crate::later::RenderPipelineDescriptor {
                label: Some("bodies' shadows"),
                layout: Some(&layout),
                vertex: crate::later::VertexState {
                    module: &module,
                    entry_point: Some("shade_vs"),
                    compilation_options: Default::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<fio_app::sprites::SpriteInstance>()
                            as u64,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &attrs,
                    })],
                },
                fragment: Some(crate::later::FragmentState {
                    module: &module,
                    entry_point: Some(&b.fs("shade_fs")),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: b.format,
                        blend: Some(match b.hd {
                            true => super::NO_BLOOM,
                            false => wgpu::BlendState::ALPHA_BLENDING,
                        }),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState {
                    cull_mode: Some(wgpu::Face::Front),
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    depth_compare: Some(wgpu::CompareFunction::Always),
                    ..b.depth(false)
                }),
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            });
        let mark = b
            .device
            .create_render_pipeline(&crate::later::RenderPipelineDescriptor {
                label: Some("bullet marks"),
                layout: Some(&layout),
                vertex: crate::later::VertexState {
                    module: &module,
                    entry_point: Some("mark_vs"),
                    compilation_options: Default::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: 12,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &mark_attrs,
                    })],
                },
                fragment: Some(crate::later::FragmentState {
                    module: &module,
                    entry_point: Some("mark_fs"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: b.format,
                        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    depth_compare: Some(wgpu::CompareFunction::Less),
                    ..b.depth(false)
                }),
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            });
        let near = b
            .device
            .create_render_pipeline(&crate::later::RenderPipelineDescriptor {
                label: Some("sprites' depth"),
                layout: Some(&layout),
                vertex: crate::later::VertexState {
                    module: &module,
                    entry_point: Some("sprite_vs"),
                    compilation_options: Default::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<fio_app::sprites::SpriteInstance>()
                            as u64,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &attrs,
                    })],
                },
                fragment: Some(crate::later::FragmentState {
                    module: &module,
                    entry_point: Some("near_fs"),
                    compilation_options: Default::default(),
                    targets: &[],
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleStrip,
                    ..Default::default()
                },
                depth_stencil: Some(b.depth(true)),
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            });
        Pipes {
            near,
            blended: pipe(match b.hd {
                true => super::NO_BLOOM,
                false => wgpu::BlendState::ALPHA_BLENDING,
            }),
            additive: pipe(ADDITIVE),
            mark,
            shade,
        }
    }
}

impl Sprites {
    pub fn new(b: &Build<'_>, near: Arc<Mutex<NearShare>>) -> Sprites {
        Sprites {
            near,
            depth_format: b.depth_format,
            shades: false,
            shading: Vec::new(),
            pipes: Both::new(Pipes::new(b)),
            buf: vertex_buffer(b.device, "sprites", 128),
            count: 0,
            seen: None,
            mirror_buf: vertex_buffer(b.device, "mirrored sprites", 128),
            mirror_ranges: Vec::new(),
            mirror_seen: None,
            play_buf: vertex_buffer(b.device, "projectiles", 128),
            rockets: 0,
            play_count: 0,
            play_seen: None,
            mark_buf: vertex_buffer(b.device, "bullet marks", 128),
            mark_vertices: 0,
            marks_seen: None,
        }
    }
}

impl Sprites {
    /// What a view shows of them.
    fn rows(&self, view: &View<'_>) -> (&wgpu::Buffer, std::ops::Range<u32>) {
        match view.seen_from {
            None => (&self.buf, 0..self.count),
            Some(i) => (
                &self.mirror_buf,
                self.mirror_ranges.get(i).cloned().unwrap_or(0..0),
            ),
        }
    }
}

impl ScenePass for Sprites {
    fn name(&self) -> &'static str {
        "sprites"
    }

    fn advanced(&mut self, b: Option<&Build<'_>>) {
        self.pipes.set_advanced(b.map(Pipes::new));
    }

    fn in_probes(&self) -> bool {
        false
    }

    /// The instances, when they changed (an edit, or the eye moved and the
    /// back-to-front order with it).
    fn sync(&mut self, s: &mut Sync<'_>) {
        self.shades = s.scene.graphics.on(fio_app::graphics::Knob::PlayerShadows);
        let (version, play_version, marks_version) = (
            s.scene.sprites.version,
            s.scene.sprites.play_version,
            s.scene.sprites.marks_version,
        );
        if self.seen != Some(version) {
            self.seen = Some(version);
            let sprites = &mut s.scene.sprites;
            let changed = sprites.take_changed();
            let instances = sprites.instances();
            // (The farthest come first.)
            self.shading.clear();
            let bodies = instances.iter().enumerate().rev();
            let bodies =
                bodies.filter(|(_, i)| (1.5..3.5).contains(&i.spin[3]) && i.offset == [0.0; 2]);
            self.shading
                .extend(bodies.map(|(row, _)| row as u32).take(MOST_SHADES));
            self.count = instances.len() as u32;
            let data: &[u8] = bytemuck::cast_slice(instances);
            let size = std::mem::size_of::<fio_app::sprites::SpriteInstance>();
            let whole = data.len() as u64 > self.buf.size();
            if whole {
                self.buf =
                    vertex_buffer(s.device, "sprites", (data.len() as u64).next_power_of_two());
            }
            // Those written since; all into a new buffer.
            let (a, b) = match whole {
                true => (0, data.len()),
                false => (
                    changed.start.min(instances.len()) * size,
                    changed.end.min(instances.len()) * size,
                ),
            };
            if a < b {
                s.queue.write_buffer(&self.buf, a as u64, &data[a..b]);
                s.uploaded += b - a;
            }
        }
        let mirrored = s.scene.sprites.mirrored_version;
        if self.mirror_seen != Some(mirrored) {
            self.mirror_seen = Some(mirrored);
            let instances = std::mem::take(&mut s.scene.sprites.mirrored);
            upload(
                s,
                &mut self.mirror_buf,
                "mirrored sprites",
                bytemuck::cast_slice(&instances),
            );
            s.scene.sprites.mirrored = instances;
        }
        self.mirror_ranges
            .clone_from(&s.scene.sprites.mirror_ranges);
        if self.play_seen != Some(play_version) {
            self.play_seen = Some(play_version);
            let play = std::mem::take(&mut s.scene.sprites.play);
            upload(
                s,
                &mut self.play_buf,
                "projectiles",
                bytemuck::cast_slice(&play),
            );
            self.play_count = play.len() as u32;
            self.rockets = s.scene.sprites.rockets as u32;
            s.scene.sprites.play = play;
        }
        if self.marks_seen != Some(marks_version) {
            self.marks_seen = Some(marks_version);
            let marks = std::mem::take(&mut s.scene.sprites.marks);
            upload(
                s,
                &mut self.mark_buf,
                "bullet marks",
                bytemuck::cast_slice(&marks),
            );
            self.mark_vertices = marks.len() as u32;
            s.scene.sprites.marks = marks;
        }
    }

    fn key(&self) -> u64 {
        let v = [self.seen, self.play_seen, self.marks_seen].map(|v| v.unwrap_or(u64::MAX));
        let mirrored = self.mirror_seen.unwrap_or(u64::MAX).rotate_left(11);
        v[0].wrapping_mul(0x9e37_79b9_7f4a_7c15)
            ^ v[1].rotate_left(21)
            ^ v[2].rotate_left(42)
            ^ mirrored
    }

    fn reads(&self, r: &mut super::Reads, _sides: &super::Sides) {
        // (The bodies' shadows lie on what the frame shows.)
        if self.shades && self.count > 0 {
            r.before(Stage::Decals, super::Read::DEPTH);
        }
    }

    fn stages(&self) -> &'static [Stage] {
        &[Stage::Decals, Stage::Sprites]
    }

    /// Where the view looks at fog: how near the sprites are, and the
    /// projectiles (not a rocket's glow).
    fn prepare(&mut self, enc: &mut wgpu::CommandEncoder, view: &View<'_>) {
        let mut near = self.near.lock().expect("the sprites' depth");
        near.drawn = false;
        let (buf, rows) = self.rows(view);
        let play = self.rockets..self.play_count;
        let looks = near.fog.is_some_and(|(lo, hi)| view.sides.see(lo, hi));
        if !looks || rows.is_empty() && play.is_empty() {
            return;
        }
        let has = near.depth.as_ref().map_or([0; 2], |d| d.1);
        if has[0] < view.size[0] || has[1] < view.size[1] {
            let size = [0, 1].map(|k| has[k].max(view.size[k]).max(2));
            let made = view.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("sprites' depth"),
                size: wgpu::Extent3d {
                    width: size[0],
                    height: size[1],
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: self.depth_format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            near.depth = Some((made.create_view(&Default::default()), size));
            near.made += 1;
        }
        let (depth, _) = near.depth.as_ref().expect("made above");
        let mut pass = enc.begin_counted(&wgpu::RenderPassDescriptor {
            label: Some("sprites' depth"),
            color_attachments: &[],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        pass.set_viewport(0.0, 0.0, view.size[0] as f32, view.size[1] as f32, 0.0, 1.0);
        pass.set_pipeline(&self.pipes.of(view.hd).near);
        for (g, group) in view.groups.iter().enumerate() {
            pass.set_bind_group(g as u32, *group, &[]);
        }
        for (buf, rows) in [(buf, rows), (&self.play_buf, play)] {
            if !rows.is_empty() {
                pass.set_vertex_buffer(0, buf.slice(..));
                pass.draw_strip(0..4, rows);
            }
        }
        drop(pass);
        near.drawn = true;
    }

    fn draw(&self, stage: Stage, pass: &mut wgpu::RenderPass<'_>, view: &View<'_>) {
        let (buf, rows) = self.rows(view);
        let p = self.pipes.of(view.hd);
        if stage == Stage::Decals {
            if !rows.is_empty() && self.shades {
                pass.set_pipeline(&p.shade);
                pass.set_vertex_buffer(0, buf.slice(..));
                if view.seen_from.is_some() {
                    let last =
                        rows.end - rows.start.max(rows.end.saturating_sub(MOST_SHADES as u32));
                    pass.draw_list(0..36, rows.end - last..rows.end);
                } else {
                    for &row in &self.shading {
                        pass.draw_list(0..36, row..row + 1);
                    }
                }
            }
            return;
        }
        if !rows.is_empty() {
            pass.set_pipeline(&p.blended);
            pass.set_vertex_buffer(0, buf.slice(..));
            pass.draw_strip(0..4, rows);
        }
        if self.mark_vertices > 0 {
            pass.set_pipeline(&p.mark);
            pass.set_vertex_buffer(0, self.mark_buf.slice(..));
            pass.draw_list(0..self.mark_vertices, 0..1);
        }
        if self.play_count > 0 {
            pass.set_vertex_buffer(0, self.play_buf.slice(..));
            if self.rockets > 0 {
                pass.set_pipeline(&p.additive);
                pass.draw_strip(0..4, 0..self.rockets);
            }
            if self.play_count > self.rockets {
                pass.set_pipeline(&p.blended);
                pass.draw_strip(0..4, self.rockets..self.play_count);
            }
        }
    }
}

const SHADER: &str = r#"
// The sprite pass (`sprite.vert` / `sprite.frag`, instanced): a quad about
// the row's centre, sized by its `sprite_size`, facing the camera or
// turned to its fixed yaw (or stood along another up: a monster in a
// gravity volume, -20001 - k; or laid on the ground, -40000 - 1000 * turn). Python flips images for GL (v up); these
// are stored top row first, so v runs down. Texels under 0.1 alpha are
// discarded; the rest are fogged and blended at the row's opacity.
struct SO {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) @interpolate(flat) tex_id: u32,
    @location(2) wp: vec3<f32>,
    @location(3) @interpolate(flat) alpha: f32,
    // The pickup pass's: the quad's local position (widened by a spinning
    // pickup's thickness), its spin (shape, angle, thickness, lit), edge
    // colour and light.
    @location(4) local: vec2<f32>,
    @location(5) @interpolate(flat) spin: vec4<f32>,
    @location(6) @interpolate(flat) edge: vec3<f32>,
    @location(7) @interpolate(flat) light: vec3<f32>,
    @location(8) @interpolate(flat) pick: vec4<f32>,
    @location(9) @interpolate(flat) wound: vec3<f32>,
    // Where the water's light finds it (`water_light`).
    @location(10) across: vec2<f32>,
    // Its right hand side in the world: a body is rounded about it.
    @location(11) @interpolate(flat) right: vec3<f32>,
};
@vertex fn sprite_vs(@builtin(vertex_index) vi: u32, @location(0) c: vec3<f32>, @location(1) size: vec2<f32>,
                     @location(2) yaw: f32, @location(3) alpha: f32, @location(4) tex: u32,
                     @location(5) spin: vec4<f32>, @location(6) edge: vec3<f32>, @location(7) light: vec3<f32>,
                     @location(8) pick: vec4<f32>, @location(9) offset: vec2<f32>) -> SO {
    let a = vec2<f32>(f32(vi & 1u) - 0.5, f32(vi >> 1u) - 0.5);
    var right = u.right.xyz;
    var up = u.up.xyz;
    if (yaw > -9999.0) {
        right = vec3<f32>(cos(yaw), 0.0, -sin(yaw));
        up = vec3<f32>(0.0, 1.0, 0.0);
    }
    if (yaw < -39999.5) {
        // Lying on the ground, its top the way it faces (the Overhead
        // camera's player, `overhead_sprite.py`).
        let turn = (-40000.0 - yaw) / 1000.0;
        right = vec3<f32>(cos(turn), 0.0, -sin(turn));
        up = vec3<f32>(sin(turn), 0.0, cos(turn));
    } else if (yaw < -20000.5) {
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
    // A spinning pickup's quad is wider by its thickness: its edge shows
    // beside its face as it turns.
    var widen = 1.0;
    if (spin.x > 0.5) { widen = 1.0 + spin.z; }
    let local = vec2<f32>(a.x * widen, a.y);
    let wp = c + right * (local.x * size.x + offset.x) + up * (a.y * size.y + offset.y);
    var o: SO;
    o.pos = clip_of(wp);
    o.uv = vec2<f32>(a.x + 0.5, 0.5 - a.y);
    o.tex_id = tex_slot(tex);
    o.wp = wp;
    // Wound amount/pattern share the opacity attribute; ordinary sprites
    // carry a value in 0..1 and therefore decode to zero wounds.
    var packed_wound = floor(alpha * 0.5);
    o.alpha = alpha - 2.0 * packed_wound;
    // 256 more: an Angel's.
    let eyed = step(255.5, packed_wound);
    packed_wound -= 256.0 * eyed;
    o.wound = vec3<f32>(
        (packed_wound - 16.0 * floor(packed_wound / 16.0)) / 15.0,
        floor(packed_wound / 16.0),
        eyed
    );
    o.local = local;
    o.spin = spin;
    o.edge = edge;
    o.light = light;
    o.pick = pick;
    o.right = right;
    o.across = vec2<f32>(dot(c.xz, vec2<f32>(0.7071)) + local.x * size.x + offset.x, c.y + a.y * size.y + offset.y);
    return o;
}
// A Neon tile's clear margin, and how far its edge starts under the face
// (so the face's soft border lies on the edge, not on nothing): 96ths.
const TILE_MARGIN: f32 = 0.020833334;
const SEAM: f32 = 0.03125;
// A Flat badge's disc, in sprite widths.
const COIN_RADIUS: f32 = 0.49;

// Irregular blotches confined to opaque actor texels. Two noise scales make
// marks coalesce into bruised, soaked areas as wound count rises.
fn wound_hash(p: vec2<f32>) -> f32 {
    return fract(sin(dot(p, vec2<f32>(127.1, 311.7))) * 43758.5453);
}
fn wound_noise(p: vec2<f32>) -> f32 {
    let cell = floor(p);
    var f = fract(p);
    f = f * f * (vec2<f32>(3.0) - 2.0 * f);
    let a = mix(wound_hash(cell), wound_hash(cell + vec2<f32>(1.0, 0.0)), f.x);
    let b = mix(wound_hash(cell + vec2<f32>(0.0, 1.0)), wound_hash(cell + vec2<f32>(1.0, 1.0)), f.x);
    return mix(a, b, f.y);
}
fn wounded_colour(colour: vec3<f32>, uv: vec2<f32>, wound: vec3<f32>) -> vec3<f32> {
    let amount = wound.x;
    let seed = vec2<f32>(wound.y * 7.31, wound.y * 3.17);
    // (Its outline is drawn along the threads of the cloth, and runs down.)
    let thread = wound_noise(uv * vec2<f32>(150.0, 60.0) + seed) - 0.5;
    let blot = 0.58 * wound_noise(uv * 7.0 + seed)
             + 0.27 * wound_noise(uv * vec2<f32>(19.0, 11.0) + seed * 2.0)
             + 0.15 * wound_noise(uv * vec2<f32>(48.0, 29.0) + seed * 3.0)
             + 0.05 * thread;
    let d = (uv - vec2<f32>(0.5, 0.42)) * vec2<f32>(2.4, 1.7);
    let body = exp(-dot(d, d) * mix(1.6, 0.85, amount));
    let cover = mix(0.72, 0.46, amount);
    let soaked = blot * body - cover;
    // Damp at the edge, where the cloth still shows; wet and dark inside.
    let damp = smoothstep(-0.015, 0.05, soaked) * (0.88 + 0.24 * thread);
    let wet = smoothstep(0.02, 0.16, soaked);
    let through = mix(vec3<f32>(0.66, 0.085, 0.07), vec3<f32>(0.36, 0.022, 0.02), wet);
    let shade = dot(colour, vec3<f32>(0.299, 0.587, 0.114));
    let blood = mix(colour, vec3<f32>(shade), 0.6) * through + vec3<f32>(0.022, 0.001, 0.001) * wet;
    // An Angel's eye and its lids stay clean.
    let eye = length((uv - vec2<f32>(0.504, 0.513)) / vec2<f32>(0.088, 0.128));
    let clean = wound.z * (1.0 - smoothstep(0.95, 1.3, eye));
    return mix(colour, blood, clamp(damp, 0.0, 1.0) * (1.0 - clean));
}
// The dancing light water casts (its caustics), as it falls on a body: a
// monster, a player or a lit pickup. (Also finds whether a door of light
// stands behind it: `door_behind`.) Those are drawn bright whatever the
// lamps, so of the frame's lights they take only this. A picture has no
// shape to turn from the light, so it is lit as a rounded thing is.
var<private> door_behind: f32 = 0.0;
fn water_light(wp: vec3<f32>, across: vec2<f32>, fine: bool) -> vec3<f32> {
    light_face = vec3<f32>(0.0);
    light_fine = fine;
    // Finer than on a wall, so that a body shows more than one line of it.
    light_across = vec3<f32>(across * 2.2, 1.0);
    var cell = cell_bits(wp);
    var sum = vec3<f32>(0.0);
    for (var word = 0u; word < LIGHT_WORDS; word++) {
        var bits = cell[word >> 2u][word & 3u];
        while (bits != 0u) {
            let k = i32(word * 32u + firstTrailingBit(bits));
            bits = bits & (bits - 1u);
            if (portal_light(k)) { door_behind = max(door_behind, before_door(k, wp, u.cam.xyz)); continue; }
            if (lights.l[6 * k + 2].w >= 0.0) { continue; }
            let b = lights.l[6 * k + 1];
            let d = length(caustic_from(k, wp));
            if (d >= b.w) { continue; }
            let att = 1.0 - d / b.w;
            sum += 1.1 * lights.l[6 * k].w * att * att * b.rgb * caustic_tint(k, wp);
        }
    }
    return sum;
}
// The light on a body: a monster or a player. Each pixel is lit where it is
// in the world, so that the shadow of a beam runs over whoever walks under
// it. It gets what a wall there would get and no more: whoever stands in the
// dark is hidden. A picture has no depth: it is taken as rounded.
fn body_normal(i: SO) -> vec3<f32> {
    let up = u.up.xyz;
    var front = cross(i.right, up);
    front = front / max(length(front), 1e-3);
    if (dot(front, u.cam.xyz - i.wp) < 0.0) { front = -front; }
    return normalize(front + i.right * (i.local.x * 1.2) + up * 0.45);
}
fn body_turned(n: vec3<f32>, l: vec3<f32>) -> f32 { return max(dot(n, l), 0.0); }
// How much of volume `k` there is at `wp` (`model_lamps`), its last part to
// the power `p`.
fn body_volume(k: i32, wp: vec3<f32>, p: f32) -> f32 {
    let fit = lights.l[6 * k + 4];
    let off = volume_off(k, wp);
    let past = clamp((off - fit.xyz) / 16.0, vec3<f32>(0.0), vec3<f32>(1.0));
    let inside = 1.0 - past * past * (3.0 - 2.0 * past);
    let fall = inside.x * inside.y * inside.z;
    if (lights.l[6 * k + 3].w >= 1.5) { return fall; }
    let q = min(off / fit.xyz, vec3<f32>(1.0));
    return fall * pow(clamp(1.0 - dot(q, q) / 3.0, 0.0, 1.0), p);
}
fn body_light(i: SO, n: vec3<f32>, px: f32) -> vec3<f32> {
    var cell = cell_bits(i.wp);
    var sum = vec3<f32>(0.1) + u.ambient.xyz;
    if (u.sun_dir.w > 0.0) {
        sum += u.sun_col.rgb * body_turned(n, u.sun_dir.xyz) * classic_sun_level(i.wp, u.sun_dir.xyz);
    }
    for (var word = 0u; word < LIGHT_WORDS; word++) {
        var bits = cell[word >> 2u][word & 3u];
        while (bits != 0u) {
            let k = i32(word * 32u + firstTrailingBit(bits));
            bits = bits & (bits - 1u);
            // (The water's is `water_light`'s.)
            if (sun_instead(k) || (lights.l[6 * k + 2].w < 0.0 && !portal_light(k))) { continue; }
            let to = light_from(k, i.wp);
            let d = length(to);
            var c = lights.l[6 * k + 1].rgb * lights.l[6 * k].w * cookie_tint(k, i.wp, px) * source_fade(k, to);
            if (lights.l[6 * k + 3].w > 0.0) {
                sum += c * body_volume(k, i.wp, 2.0) * body_turned(n, to / max(d, 1e-6));
                continue;
            }
            let far = lights.l[6 * k + 1].w;
            if (d * d >= lights.l[6 * k + 4].w) { continue; }
            c *= (1.0 - d / far) * (1.0 - d / far) * body_turned(n, to / max(d, 1e-6));
            let si = shadow_slot(k);
            if (si >= 0 && any(c != vec3<f32>(0.0))) { c *= cookie_lit(k, 1.0 - point_shadow(si, to, far, 1.0)); }
            sum += c;
        }
    }
    return sum;
}
//#advanced
// ... as scene light.
fn body_light_hd(i: SO, n: vec3<f32>, px: f32) -> vec3<f32> {
    var cell = cell_bits(i.wp);
    let open = sky_visible(i.wp, n);
    var sum = sky_light(n, open) + to_lin(vec3<f32>(0.1) + u.ambient.xyz);
    if (u.sun_col.r + u.sun_col.g + u.sun_col.b > 0.0) {
        var lit = body_turned(n, u.sun_dir.xyz) * sun_shadow(i.wp, u.sun_dir.xyz);
        if (u.cloud_off.z > 0.0 && i.wp.y < u.cloud.z) {
            let q = i.wp.xz + u.sun_dir.xz * ((u.cloud.z - i.wp.y) / max(u.sun_dir.y, 0.15));
            lit *= 1.0 - cloud_shade(q, u.cloud, u.cloud_off) * u.cloud_off.z;
        }
        sum += u.sun_col.rgb * lit;
    }
    for (var word = 0u; word < LIGHT_WORDS; word++) {
        var bits = cell[word >> 2u][word & 3u];
        while (bits != 0u) {
            let k = i32(word * 32u + firstTrailingBit(bits));
            bits = bits & (bits - 1u);
            if (is_stand_in(k) || (lights.l[6 * k + 2].w < 0.0 && !portal_light(k))) { continue; }
            let to = light_from(k, i.wp);
            let lin = lights.l[6 * k + 5].rgb;
            if (lights.l[6 * k + 3].w > 0.0) {
                sum += lin * body_volume(k, i.wp, 4.4) * pow(source_fade(k, to), 2.2) * body_turned(n, to / max(length(to), 1e-6));
                continue;
            }
            let d = length(to);
            let far = lights.l[6 * k + 1].w;
            if (d * d >= lights.l[6 * k + 4].w) { continue; }
            let att = (1.0 - d / far) * (1.0 - d / far);
            var c = lin * pow(max(lights.l[6 * k].w * att * source_fade(k, to), 0.0), 2.2) * to_lin(cookie_tint(k, i.wp, px));
            c *= body_turned(n, to / max(d, 1e-6));
            let si = shadow_slot(k);
            if (si >= 0 && any(c != vec3<f32>(0.0))) { c *= cookie_lit(k, 1.0 - point_shadow_hd(si, to, far, 1.0)); }
            sum += c;
        }
    }
    return sum;
}
//#both
// `sprite.frag` for an ordinary sprite; `PICKUP_FRAGMENT` for a pickup:
// turned by spin.y about the vertical axis, the face squeezed to |cos| of
// its width, the edge shown as |sin| of the thickness on the side turning
// towards the viewer; then, lit by world, times the light at it.
fn is_body(i: SO) -> bool { return i.spin.w > 1.5 && i.spin.w < 2.5 && i.spin.y <= 0.0; }
fn sprite_colour(i: SO, fine: bool) -> vec4<f32> {
    let shape = i.spin.x;
    let c = cos(i.spin.y);
    let s = sin(i.spin.y);
    let ac = abs(c);
    let t = i.spin.z;
    let x = i.local.x;
    let y = i.local.y;
    // Where the face sits (the same for the whole quad).
    var shift = 0.0;
    if (shape > 0.5 && shape < 1.5) {
        var side = -1.0;
        if (s * c >= 0.0) { side = 1.0; }
        shift = -side * t * abs(s) * 0.5;
    } else if (shape >= 1.5) {
        let e = 0.5 * t * abs(s);
        shift = e;
        if (s * c > 0.0) { shift = -e; }
    }
    var uv = i.uv;
    if (shape > 0.5) { uv = vec2<f32>((x - shift) / max(ac, 1e-3) + 0.5, 0.5 - y); }
    // An Angel that dies goes in on itself (`Imploding`; spin.y: how far):
    // it swells a little, then its wing tips are drawn into its eye first,
    // turning, until a point of light is left, and nothing.
    var gone = 0.0;
    if (shape < 0.5) { gone = i.spin.y; }
    var inside = true;
    if (gone > 0.0) {
        let p = max(gone - 0.12, 0.0) / 0.88;
        let q = i.uv - vec2<f32>(0.5);
        let r = length(q);
        let swell = 1.0 - 0.09 * sin(min(gone / 0.12, 1.0) * PI);
        let pull = swell * (1.0 + p * p * (3.0 + 26.0 * r) + 22.0 * pow(p, 6.0));
        let turn = -4.0 * p * p * (0.3 + 1.6 * r);
        let w = q * pull;
        uv = vec2<f32>(w.x * cos(turn) - w.y * sin(turn), w.x * sin(turn) + w.y * cos(turn)) + vec2<f32>(0.5);
        inside = all(uv >= vec2<f32>(0.0)) && all(uv <= vec2<f32>(1.0));
    }
    let tx = texel(uv, i.tex_id, dpdx(uv), dpdy(uv));
    var colour = tx;
    if (!inside) { colour.a = 0.0; }
    if (shape < -0.5) {
        // Tinted: the magenta in it is cloth (`monster_looks`), and takes
        // the row's colour.
        let k = max(min(tx.r, tx.b) - tx.g, 0.0);
        colour = vec4<f32>(tx.rgb - vec3<f32>(k, 0.0, k) + k * i.edge, colour.a);
    }
    if (shape > 0.5) {
        let glint = pow(max(0.0, cos(i.spin.y * 2.0 - 0.6)), 12.0);
        var edge = vec4<f32>(0.0);
        var light = 1.0;
        if (shape < 1.5) {
            // A square plate, its edge the border's colour.
            let e = t * abs(s);
            var side = -1.0;
            if (s * c >= 0.0) { side = 1.0; }
            let near = shift + side * 0.5 * ac * (1.0 - 2.0 * TILE_MARGIN);
            if (e > 1e-4 && abs(y) <= 0.5 - TILE_MARGIN - 1.0 / 96.0) {
                let p = near - side * SEAM;
                let q = near + side * e;
                if (x >= min(p, q) && x <= max(p, q)) { edge = vec4<f32>(i.edge, 1.0); }
            }
            light = 0.75 + 0.25 * ac + 0.3 * glint;
        } else {
            // A coin, its rim the badge's colour, rounded by the light.
            let e = 0.5 * t * abs(s);
            if (abs(y) < COIN_RADIUS) {
                let r = y / COIN_RADIUS;
                let hw = COIN_RADIUS * ac * sqrt(max(0.0, 1.0 - r * r));
                let x0 = -hw - e;
                let x1 = hw + e;
                if (x >= x0 && x <= x1) {
                    let k = (x - x0) / max(x1 - x0, 1e-5);
                    let shade = clamp(0.55 + 0.45 * cos((k - 0.35) * PI), 0.0, 1.0);
                    edge = vec4<f32>(mix(i.edge * 0.8, i.edge, shade), 1.0);
                }
            }
            light = 0.72 + 0.28 * ac + 0.25 * glint;
        }
        var f = vec4<f32>(0.0);
        if (ac > 1e-3 && uv.x >= 0.0 && uv.x <= 1.0) { f = tx; }
        f = vec4<f32>(min(f.rgb * light, vec3<f32>(1.0)), f.a);
        colour = f;
        if (edge.a > 0.0) { colour = vec4<f32>(mix(edge.rgb, f.rgb, f.a), 1.0); }
    }
    if (gone > 0.0) {
        // White hot as it closes, with a glow that is gone at once.
        let d = length(i.local * vec2<f32>(1.45, 1.0));
        let hot = smoothstep(0.45, 0.95, gone);
        colour = vec4<f32>(mix(colour.rgb, vec3<f32>(1.0), hot * 0.85), colour.a);
        let lit = smoothstep(0.5, 0.82, gone) * (1.0 - smoothstep(0.86, 1.0, gone));
        let glow = lit * exp(-d * d * 90.0);
        let a = max(colour.a, glow);
        colour = vec4<f32>(mix(colour.rgb, mix(i.edge, vec3<f32>(1.0), 0.75), clamp(glow * 1.2, 0.0, 1.0)), a);
        if (a < 0.02) { discard; }
    } else if (colour.a < 0.1) { discard; }
    if (beyond(i.wp)) { discard; }
    // Lit by world: the light at the pickup and the level's ambient,
    // never brighter than the pickup drawn full bright.
    if (i.spin.w > 0.5 && i.spin.w < 1.5) {
        colour = vec4<f32>(colour.rgb * clamp(i.light + u.ambient.xyz, vec3<f32>(0.0), vec3<f32>(1.0)), colour.a);
    }
    if (i.spin.w > 0.5 && !is_body(i)) {
        // Part takes the body's colour, part glances off it: the light is
        // the water's blue, and a green suit's colour alone would eat it.
        let w = water_light(i.wp, i.across, fine);
        colour = vec4<f32>(colour.rgb + w * (0.6 * colour.rgb + 0.3), colour.a);
        // Before a door of light: a dark figure.
        colour = vec4<f32>(colour.rgb * (1.0 - 0.95 * door_behind), colour.a);
    }
    if (i.wound.x > 0.0) {
        colour = vec4<f32>(wounded_colour(colour.rgb, i.uv, i.wound), colour.a);
    }
    if (!is_body(i)) { colour = vec4<f32>(mix(colour.rgb, i.pick.rgb, i.pick.a), colour.a); }
    return colour;
}
// How near it is, for the fog volumes: where more of it shows than of what is
// behind it.
@fragment fn near_fs(i: SO) {
    if (sprite_colour(i, false).a * i.alpha < 0.5) { discard; }
}
@fragment fn sprite_fs(i: SO) -> @location(0) vec4<f32> {
    let px = light_pixel(i.wp, false);
    var t = sprite_colour(i, false);
    if (is_body(i)) {
        let w = water_light(i.wp, i.across, false);
        var c = t.rgb * body_light(i, body_normal(i), px) + w * (0.6 * t.rgb + 0.3);
        c *= 1.0 - 0.95 * door_behind;
        t = vec4<f32>(mix(c, i.pick.rgb, i.pick.a), t.a);
    }
    return vec4<f32>(mix(t.rgb, u.fog_col.rgb, fog_amount(i.wp)), t.a * i.alpha);
}
// Advanced: the sprite's display colour as scene light (the HDR target
// holds linear light), fogged with the scene-light fog.
@fragment fn sprite_fs_hd(i: SO) -> @location(0) vec4<f32> {
    let px = light_pixel(i.wp, true);
    let t = sprite_colour(i, true);
    var c = display_to_scene(t.rgb);
//#advanced
    if (is_body(i)) {
        let w = water_light(i.wp, i.across, true);
        c = to_lin(t.rgb) * body_light_hd(i, body_normal(i), px) + display_to_scene(w * (0.6 * t.rgb + 0.3));
        c = mix(c * (1.0 - 0.95 * door_behind), display_to_scene(i.pick.rgb), i.pick.a);
    }
//#both
    return vec4<f32>(mix(c, u.hd_fog.rgb, fog_amount(i.wp)), t.a * i.alpha);
}
// The bullet marks (`simple`, colour black, alpha 1): world-space cubes.
// ---- The shadows of monsters and players ----
// Each is a box round the body. What the frame shows in it looks to each
// light that falls there: where the body's picture, stood facing that light,
// is in between, the light's share of all the light there is taken away.
const SHADE_REACH: f32 = 420.0;
const SHADE_FAR: f32 = 1800.0;
struct ShadeO {
    @builtin(position) pos: vec4<f32>,
    @location(0) wp: vec3<f32>,
    @location(1) @interpolate(flat) c: vec3<f32>,
    @location(2) @interpolate(flat) size: vec2<f32>,
    @location(3) @interpolate(flat) tex_id: u32,
    @location(4) @interpolate(flat) there: f32,
};
@vertex fn shade_vs(@builtin(vertex_index) vi: u32, @location(0) c: vec3<f32>, @location(1) size: vec2<f32>,
                    @location(4) tex: u32, @location(5) spin: vec4<f32>, @location(9) offset: vec2<f32>) -> ShadeO {
    var o: ShadeO;
    let far = distance(c, u.cam.xyz);
    // (Not a pickup, nor what a player wears, nor one that is no more.)
    if (spin.w < 1.5 || spin.w > 3.5 || spin.y > 0.0 || any(offset != vec2<f32>(0.0)) || far > SHADE_FAR) {
        o.pos = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        return o;
    }
    let face = vi / 6u;
    var corners = array<vec2<f32>, 6>(vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, -1.0), vec2<f32>(1.0, 1.0),
                                      vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, 1.0), vec2<f32>(-1.0, 1.0));
    let q = corners[vi % 6u];
    let sg = select(-1.0, 1.0, (face & 1u) == 1u);
    var p: vec3<f32>;
    if (face < 2u) { p = vec3<f32>(sg, q.x * sg, q.y); }
    else if (face < 4u) { p = vec3<f32>(q.y, sg, q.x * sg); }
    else { p = vec3<f32>(q.x * sg, q.y, sg); }
    o.wp = c + p * vec3<f32>(SHADE_REACH, size.y * 0.5 + 130.0, SHADE_REACH);
    o.pos = clip_of(o.wp);
    o.c = c;
    o.size = size;
    o.tex_id = tex_slot(tex);
    o.there = 1.0 - smoothstep(0.7, 1.0, far / SHADE_FAR);
    return o;
}
// How much of the light that comes to `p` along `to` the body keeps off.
fn shade_of(i: ShadeO, p: vec3<f32>, to: vec3<f32>) -> f32 {
    var h = p.xz + to.xz - i.c.xz;
    let hl = length(h);
    h = select(vec2<f32>(1.0, 0.0), h / max(hl, 1e-3), hl > 1.0);
    let along = dot(to.xz, h);
    if (along < 1e-3) { return 0.0; }
    let t = dot(i.c.xz - p.xz, h) / along;
    if (t <= 0.0 || t >= 1.0) { return 0.0; }
    let q = p + to * t - i.c;
    let st = vec2<f32>(dot(q.xz, vec2<f32>(-h.y, h.x)) / i.size.x, q.y / i.size.y);
    if (any(abs(st) > vec2<f32>(0.5))) { return 0.0; }
    // The farther from the body, the softer and the fainter.
    let away = length(to) * t;
    let soft = 0.006 + 0.05 * clamp(away / SHADE_REACH, 0.0, 1.0);
    let a = texel(vec2<f32>(st.x + 0.5, 0.5 - st.y), i.tex_id, vec2<f32>(soft, 0.0), vec2<f32>(0.0, soft)).a;
    return smoothstep(0.1, 0.9, a) * (1.0 - smoothstep(0.55, 1.0, away / SHADE_REACH));
}
struct ShadeAt { p: vec3<f32>, n: vec3<f32>, ok: bool };
fn shade_at(i: ShadeO) -> ShadeAt {
    let dims = vec2<i32>(textureDimensions(frame_depth));
    let depth = textureLoad(frame_depth, clamp(vec2<i32>(i.pos.xy), vec2<i32>(0), dims - vec2<i32>(1)), 0);
    // The place along the pixel's ray that has that depth.
    let ray = i.wp - u.cam.xyz;
    let c0 = clip_of(u.cam.xyz);
    let c1 = clip_of(i.wp) - c0;
    var at: ShadeAt;
    at.p = u.cam.xyz + ray * ((depth * c0.w - c0.z) / (c1.z - depth * c1.w));
    at.n = normalize(cross(dpdx(at.p), dpdy(at.p)) + vec3<f32>(0.0, 1e-9, 0.0));
    if (dot(at.n, u.cam.xyz - at.p) < 0.0) { at.n = -at.n; }
    let off = abs(at.p - i.c);
    at.ok = depth < 0.99999 && all(off < vec3<f32>(SHADE_REACH, i.size.y * 0.5 + 130.0, SHADE_REACH));
    return at;
}
// Where it stands, or hangs over: darker, whatever light there is.
fn shade_foot(i: ShadeO, at: ShadeAt) -> f32 {
    let under = i.c.y - i.size.y * 0.5 - at.p.y;
    let d = (at.p.xz - i.c.xz) / (0.24 * i.size.x);
    return 0.42 * exp(-dot(d, d)) * max(at.n.y, 0.0) * (1.0 - smoothstep(20.0, 130.0, under)) * step(-24.0, under);
}
fn lum(c: vec3<f32>) -> f32 { return dot(c, vec3<f32>(0.3, 0.55, 0.15)); }
@fragment fn shade_fs(i: ShadeO) -> @location(0) vec4<f32> {
    let at = shade_at(i);
    if (!at.ok) { discard; }
    var cell = cell_bits(at.p);
    let foot = shade_foot(i, at);
    // Most of the box is in nobody's shadow, and ends here.
    var any_shade = foot;
    for (var word = 0u; word < LIGHT_WORDS; word++) {
        var bits = cell[word >> 2u][word & 3u];
        while (bits != 0u) {
            let k = i32(word * 32u + firstTrailingBit(bits));
            bits = bits & (bits - 1u);
            if (lights.l[6 * k + 3].w > 0.0) { continue; }
            any_shade = max(any_shade, shade_of(i, at.p, light_from(k, at.p)));
        }
    }
    if (u.sun_dir.w > 0.0) { any_shade = max(any_shade, shade_of(i, at.p, u.sun_dir.xyz * 4000.0)); }
    if (any_shade < 0.01) { discard; }
    var all_of_it = lum(vec3<f32>(0.1) + u.ambient.xyz);
    var kept = 0.0;
    if (u.sun_dir.w > 0.0) {
        let s = lum(u.sun_col.rgb) * max(dot(at.n, u.sun_dir.xyz), 0.0) * classic_sun_level(at.p, u.sun_dir.xyz);
        all_of_it += s;
        kept += s * shade_of(i, at.p, u.sun_dir.xyz * 4000.0);
    }
    for (var word = 0u; word < LIGHT_WORDS; word++) {
        var bits = cell[word >> 2u][word & 3u];
        while (bits != 0u) {
            let k = i32(word * 32u + firstTrailingBit(bits));
            bits = bits & (bits - 1u);
            if (sun_instead(k) || (lights.l[6 * k + 2].w < 0.0 && !portal_light(k))) { continue; }
            let to = light_from(k, at.p);
            if (lights.l[6 * k + 3].w > 0.0) {
                all_of_it += lum(lights.l[6 * k + 1].rgb) * lights.l[6 * k].w * body_volume(k, at.p, 2.0) * source_fade(k, to);
                continue;
            }
            let d = length(to);
            let far = lights.l[6 * k + 1].w;
            if (d * d >= lights.l[6 * k + 4].w) { continue; }
            let att = (1.0 - d / far) * (1.0 - d / far);
            let turned = max(dot(at.n, to / max(d, 1e-6)), 0.0);
            var c = lum(lights.l[6 * k + 1].rgb) * lights.l[6 * k].w * att * source_fade(k, to) * lum(cookie_tint(k, at.p, 1.0)) * turned;
            let si = shadow_slot(k);
            if (si >= 0 && c > 0.0) { c *= 1.0 - point_shadow(si, to, far, turned); }
            all_of_it += c;
            kept += c * shade_of(i, at.p, to);
        }
    }
    let amount = 1.0 - (1.0 - foot) * (1.0 - clamp(kept / max(all_of_it, 1e-4), 0.0, 0.92));
    return vec4<f32>(0.0, 0.0, 0.0, amount * i.there);
}
//#advanced
@fragment fn shade_fs_hd(i: ShadeO) -> @location(0) vec4<f32> {
    let at = shade_at(i);
    if (!at.ok) { discard; }
    var cell = cell_bits(at.p);
    let foot = shade_foot(i, at);
    // Most of the box is in nobody's shadow, and ends here.
    var any_shade = foot;
    for (var word = 0u; word < LIGHT_WORDS; word++) {
        var bits = cell[word >> 2u][word & 3u];
        while (bits != 0u) {
            let k = i32(word * 32u + firstTrailingBit(bits));
            bits = bits & (bits - 1u);
            if (lights.l[6 * k + 3].w > 0.0) { continue; }
            any_shade = max(any_shade, shade_of(i, at.p, light_from(k, at.p)));
        }
    }
    if (u.sun_dir.w > 0.0) { any_shade = max(any_shade, shade_of(i, at.p, u.sun_dir.xyz * 4000.0)); }
    if (any_shade < 0.01) { discard; }
    var all_of_it = lum(to_lin(vec3<f32>(0.1) + u.ambient.xyz) + sky_light(at.n, sky_visible(at.p, at.n)));
    var kept = 0.0;
    if (u.sun_col.r + u.sun_col.g + u.sun_col.b > 0.0) {
        let s = lum(u.sun_col.rgb) * max(dot(at.n, u.sun_dir.xyz), 0.0) * sun_shadow(at.p, u.sun_dir.xyz);
        all_of_it += s;
        kept += s * shade_of(i, at.p, u.sun_dir.xyz * 4000.0);
    }
    for (var word = 0u; word < LIGHT_WORDS; word++) {
        var bits = cell[word >> 2u][word & 3u];
        while (bits != 0u) {
            let k = i32(word * 32u + firstTrailingBit(bits));
            bits = bits & (bits - 1u);
            if (is_stand_in(k) || (lights.l[6 * k + 2].w < 0.0 && !portal_light(k))) { continue; }
            let to = light_from(k, at.p);
            if (lights.l[6 * k + 3].w > 0.0) {
                all_of_it += lum(lights.l[6 * k + 5].rgb) * body_volume(k, at.p, 4.4) * pow(source_fade(k, to), 2.2);
                continue;
            }
            let d = length(to);
            let far = lights.l[6 * k + 1].w;
            if (d * d >= lights.l[6 * k + 4].w) { continue; }
            let att = (1.0 - d / far) * (1.0 - d / far);
            let turned = max(dot(at.n, to / max(d, 1e-6)), 0.0);
            var c = lum(lights.l[6 * k + 5].rgb) * pow(max(lights.l[6 * k].w * att * source_fade(k, to), 0.0), 2.2) * lum(to_lin(cookie_tint(k, at.p, 1.0))) * turned;
            let si = shadow_slot(k);
            if (si >= 0 && c > 0.0) { c *= 1.0 - point_shadow_hd(si, to, far, turned); }
            all_of_it += c;
            kept += c * shade_of(i, at.p, to);
        }
    }
    let amount = 1.0 - (1.0 - foot) * (1.0 - clamp(kept / max(all_of_it, 1e-4), 0.0, 0.92));
    return vec4<f32>(0.0, 0.0, 0.0, amount * i.there);
}
//#both
@vertex fn mark_vs(@location(0) p: vec3<f32>) -> @builtin(position) vec4<f32> {
    return clip_of(p);
}
@fragment fn mark_fs() -> @location(0) vec4<f32> {
    return vec4<f32>(0.0, 0.0, 0.0, 1.0);
}
"#;
