//! Fog volumes (`draw_fog_volumes`'s place: after the glass), Classic and
//! Advanced alike, each in one of two looks (`fio_app::fog_volume`).
//!
//! A volume is drawn as its far faces alone, whatever is in front of them,
//! so each pixel is reached once and the eye may be inside. The ray is cut
//! to the volume's sides and stopped at the opaque depth (`frame_depth`), or
//! at a sprite before it, which writes no depth there (`NearShare`).
//!
//! * **Flat** (graphics setting Low only): Quake 3's fog: the volume's flat colour, as strong as the
//!   square root of the length of ray inside it over its opaque distance.
//! * **Volumetric**: that length marched front to back with a jittered
//!   start, the density patches drifting on the wind and thinning with height. The
//!   lamps' light is baked into two small 3D textures a volume (light, mean
//!   direction; `fog_volume::bake_lamps`), drawn again only when a light, the
//!   volume or its baked window (`fog_volume::window`) changed. Both
//!   renderers light it in display colours, so a lamp shines through it
//!   alike; Advanced's sun is added, scattered through its
//!   shadow map.
//!
//! Both fade into the distance fog and are not drawn past the view distance.
//! While a volume is shown its clock moves every drawn frame, as water's.

use fio_app::drawn::{self, Begin as _, Draw as _};
use std::collections::BTreeMap;
use std::ops::Range;

use fio_app::fog_volume::{self as fog, NX, NY, NZ, SMOKE};
use fio_app::graphics::Knob;
use fio_app::see_through::Pane;
use fio_world::ObjectRef;

use super::{Both, Build, NearShare, Read, Reads, ScenePass, Sides, Stage, Sync, View};

/// `_load_3d_texture`'s file and its side.
const NOISE: &str = "assets/noise_3d.bin";
const NOISE_SIDE: u32 = 32;
/// The baked lamps' textures: the light, and the mean direction with the
/// total luminance in alpha.
const LIT_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

/// What a volume's lamps were baked from: the scene's light versions, the
/// baked window of the volume (its bits), and whether for a view with a sun
/// of its own.
type LitKey = ((u64, u64, u64, [u64; 2]), [u32; 6], bool);

/// A volumetric volume's baked lamps.
struct Lit {
    views: [wgpu::TextureView; 2],
    key: Option<LitKey>,
}

struct Volume {
    slot: u32,
    volumetric: bool,
    verts: Range<u32>,
    centre: [f64; 3],
    /// The world box: low corner, size.
    box_lo: [f32; 3],
    box_size: [f32; 3],
    /// Its baked lamps.
    lit: [wgpu::TextureView; 2],
    /// Without the sprites' depth, and with it.
    bind: wgpu::BindGroup,
    bind_near: Option<wgpu::BindGroup>,
}

struct Pipes {
    standard: crate::later::RenderPipeline,
    volumetric: crate::later::RenderPipeline,
    bake: crate::later::RenderPipeline,
}

pub struct FogVolumes {
    pipes: Both<Pipes>,
    layout: wgpu::BindGroupLayout,
    bake_layout: wgpu::BindGroupLayout,
    bake_bind: Option<wgpu::BindGroup>,
    noise: wgpu::TextureView,
    repeat: wgpu::Sampler,
    clamp: wgpu::Sampler,
    /// What a standard volume is bound with in the baked lamps' place.
    dark: [wgpu::TextureView; 2],
    /// ... and any volume in the sprites' depth's, where there are none.
    none_near: wgpu::TextureView,
    near: std::sync::Arc<std::sync::Mutex<NearShare>>,
    /// Which of `NearShare::made` the volumes are bound with.
    near_seen: u64,
    /// The view being drawn has sprites before the fog.
    near_now: bool,
    clock: wgpu::Buffer,
    table: Option<wgpu::Buffer>,
    verts: Option<wgpu::Buffer>,
    volumes: Vec<Volume>,
    /// All of them together (low corner, high corner).
    bounds: ([f32; 3], [f32; 3]),
    lit: BTreeMap<u32, Lit>,
    lights_seen: (u64, u64, u64, [u64; 2]),
    /// The fog's version and `filtered_version` taken.
    seen: Option<(u64, u64, u32)>,
    started: std::time::Instant,
    version: u64,
    /// Moves when `volumes` are made again, and their order back to front.
    made: u64,
    order: super::Order,
    /// Whose turn it is of the clouds of smoke (`prepare`).
    turn: u32,
}

fn entry(binding: u32, ty: wgpu::BindingType) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty,
        count: None,
    }
}

fn buffer(ty: wgpu::BufferBindingType) -> wgpu::BindingType {
    wgpu::BindingType::Buffer {
        ty,
        has_dynamic_offset: false,
        min_binding_size: None,
    }
}

fn volume_texture() -> wgpu::BindingType {
    wgpu::BindingType::Texture {
        sample_type: wgpu::TextureSampleType::Float { filterable: true },
        view_dimension: wgpu::TextureViewDimension::D3,
        multisampled: false,
    }
}

fn texture_3d(
    d: &wgpu::Device,
    label: &str,
    [w, h, z]: [u32; 3],
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
) -> wgpu::Texture {
    d.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: z,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D3,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | usage,
        view_formats: &[],
    })
}

/// `_load_3d_texture('assets/noise_3d.bin')`; missing or the wrong size: an
/// even half, so a volume still fogs.
fn load_noise(d: &wgpu::Device, q: &crate::uploads::Queue) -> wgpu::TextureView {
    let n = NOISE_SIDE;
    let want = (n * n * n) as usize;
    let data = std::fs::read(fio_sim::assets::default_project_root().join(NOISE))
        .ok()
        .filter(|b| b.len() == want)
        .unwrap_or_else(|| vec![128; want]);
    let t = texture_3d(
        d,
        "fog noise",
        [n; 3],
        wgpu::TextureFormat::R8Unorm,
        wgpu::TextureUsages::COPY_DST,
    );
    q.write_texture(
        t.as_image_copy(),
        &data,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(n),
            rows_per_image: Some(n),
        },
        t.size(),
    );
    t.create_view(&Default::default())
}

/// Smoke, not a fog volume of the map: the slots from the last one down.
fn is_smoke(slot: u32) -> bool {
    slot > u32::MAX - 64
}

/// The cells its lamps are baked in. (A cloud is a fifth as wide as what of
/// a fog volume is baked at once, and there can be eight.)
fn cells(slot: u32) -> [u32; 3] {
    match is_smoke(slot) {
        true => SMOKE,
        false => [NX, NY, NZ],
    }
    .map(|n| n as u32)
}

fn lit_textures(d: &wgpu::Device, size: [u32; 3]) -> [wgpu::TextureView; 2] {
    std::array::from_fn(|_| {
        texture_3d(
            d,
            "fog lamps",
            size,
            LIT_FORMAT,
            wgpu::TextureUsages::RENDER_ATTACHMENT,
        )
        .create_view(&Default::default())
    })
}

impl Pipes {
    fn new(
        b: &Build<'_>,
        layout: &wgpu::BindGroupLayout,
        bake_layout: &wgpu::BindGroupLayout,
    ) -> Pipes {
        let module = b.module("fog volumes", &format!("{COMMON}{VOLUMES}"));
        let pl = b.layout("fog volumes", &[layout]);
        // `colour * T + light`: the fog's light as it is, the view's colour
        // times its alpha (what shows through).
        let blend = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::SrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::Zero,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
        };
        let mut over = b.depth(false);
        over.depth_compare = Some(wgpu::CompareFunction::Always);
        let pipe = |fs: &str| {
            b.device
                .create_render_pipeline(&crate::later::RenderPipelineDescriptor {
                    label: Some("fog volume"),
                    layout: Some(&pl),
                    vertex: crate::later::VertexState {
                        module: &module,
                        entry_point: Some("fog_vs"),
                        compilation_options: Default::default(),
                        buffers: &[Some(wgpu::VertexBufferLayout {
                            array_stride: 12,
                            step_mode: wgpu::VertexStepMode::Vertex,
                            attributes: &wgpu::vertex_attr_array![0 => Float32x3],
                        })],
                    },
                    fragment: Some(crate::later::FragmentState {
                        module: &module,
                        entry_point: Some(&b.fs(fs)),
                        compilation_options: Default::default(),
                        targets: &[Some(wgpu::ColorTargetState {
                            format: b.format,
                            blend: Some(blend),
                            write_mask: wgpu::ColorWrites::ALL,
                        })],
                    }),
                    primitive: wgpu::PrimitiveState {
                        cull_mode: Some(wgpu::Face::Front),
                        ..Default::default()
                    },
                    depth_stencil: Some(over.clone()),
                    multisample: Default::default(),
                    multiview_mask: None,
                    cache: None,
                })
        };
        let bake_module = b.module("fog bake", &format!("{COMMON}{}", bake_wgsl()));
        let bake_pl = b.layout("fog bake", &[bake_layout]);
        let bake = b
            .device
            .create_render_pipeline(&crate::later::RenderPipelineDescriptor {
                label: Some("fog bake"),
                layout: Some(&bake_pl),
                vertex: crate::later::VertexState {
                    module: &bake_module,
                    entry_point: Some("fog_bake_vs"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(crate::later::FragmentState {
                    module: &bake_module,
                    entry_point: Some("fog_bake_fs"),
                    compilation_options: Default::default(),
                    targets: &[Some(LIT_FORMAT.into()), Some(LIT_FORMAT.into())],
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            });
        Pipes {
            standard: pipe("fog_fs"),
            volumetric: pipe("march_fs"),
            bake,
        }
    }
}

impl FogVolumes {
    pub fn new(b: &Build<'_>, near: std::sync::Arc<std::sync::Mutex<NearShare>>) -> FogVolumes {
        use wgpu::{BufferBindingType as B, SamplerBindingType::Filtering};
        let layout = b
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("fog volume"),
                entries: &[
                    entry(0, buffer(B::Storage { read_only: true })),
                    entry(1, buffer(B::Uniform)),
                    entry(2, volume_texture()),
                    entry(3, wgpu::BindingType::Sampler(Filtering)),
                    entry(4, wgpu::BindingType::Sampler(Filtering)),
                    entry(5, volume_texture()),
                    entry(6, volume_texture()),
                    entry(
                        7,
                        wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Depth,
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                    ),
                ],
            });
        let bake_layout = b
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("fog bake"),
                entries: &[entry(0, buffer(B::Storage { read_only: true }))],
            });
        let sampler = |mode| {
            b.device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("fog"),
                address_mode_u: mode,
                address_mode_v: mode,
                address_mode_w: mode,
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            })
        };
        FogVolumes {
            pipes: Both::new(Pipes::new(b, &layout, &bake_layout)),
            layout,
            bake_layout,
            bake_bind: None,
            noise: load_noise(b.device, b.queue),
            repeat: sampler(wgpu::AddressMode::Repeat),
            clamp: sampler(wgpu::AddressMode::ClampToEdge),
            dark: lit_textures(b.device, [1; 3]),
            none_near: b
                .device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("no sprites' depth"),
                    size: wgpu::Extent3d {
                        width: 1,
                        height: 1,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: b.depth_format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&Default::default()),
            near,
            near_seen: 0,
            turn: 0,
            near_now: false,
            clock: b.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("fog clock"),
                size: 16,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            table: None,
            verts: None,
            volumes: Vec::new(),
            bounds: ([0.0; 3], [0.0; 3]),
            lit: BTreeMap::new(),
            lights_seen: (0, 0, 0, [0; 2]),
            seen: None,
            started: std::time::Instant::now(),
            version: 0,
            made: 0,
            order: Default::default(),
        }
    }

    fn bind(
        &self,
        d: &wgpu::Device,
        table: &wgpu::Buffer,
        lit: &[wgpu::TextureView; 2],
        near: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        use wgpu::BindingResource as R;
        let entries: Vec<wgpu::BindGroupEntry<'_>> = [
            table.as_entire_binding(),
            self.clock.as_entire_binding(),
            R::TextureView(&self.noise),
            R::Sampler(&self.repeat),
            R::Sampler(&self.clamp),
            R::TextureView(&lit[0]),
            R::TextureView(&lit[1]),
            R::TextureView(near),
        ]
        .into_iter()
        .enumerate()
        .map(|(i, resource)| wgpu::BindGroupEntry {
            binding: i as u32,
            resource,
        })
        .collect();
        d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fog volume"),
            layout: &self.layout,
            entries: &entries,
        })
    }

    /// The volumes' vertices, their table and their bind groups.
    fn rebuild(&mut self, s: &mut Sync<'_>, detail: f32) {
        self.volumes.clear();
        self.near_seen = 0;
        self.bounds = ([f32::MAX; 3], [f32::MIN; 3]);
        // (0: none; 1, the graphics setting Low: flat, without the march.)
        let marched = detail >= 2.0;
        let filtered = &s.scene.filtered;
        let panes: Vec<(u32, &Pane)> = s
            .scene
            .see_through
            .fog
            .iter()
            .filter(|(_, p)| detail > 0.0 && !filtered.contains(&ObjectRef::Brush(p.handle)))
            .map(|(slot, p)| (*slot, p))
            // (Smoke hides who is in it, whatever the graphics settings.)
            .chain((0..).map(|i| u32::MAX - i).zip(&s.scene.see_through.haze))
            .collect();
        self.lit
            .retain(|slot, _| panes.iter().any(|(s, _)| s == slot && marched));
        if panes.is_empty() {
            (self.table, self.verts, self.bake_bind) = (None, None, None);
            return;
        }
        let mut upload = |label: &str, data: &[u8], usage: wgpu::BufferUsages| {
            let b = s.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: data.len() as u64,
                usage: usage | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            s.queue.write_buffer(&b, 0, data);
            s.uploaded += data.len();
            b
        };
        let rows = fog::table(&panes.iter().map(|(_, p)| *p).collect::<Vec<_>>());
        let table = upload(
            "fog volumes",
            bytemuck::cast_slice(&rows),
            wgpu::BufferUsages::STORAGE,
        );
        let verts: Vec<[f32; 3]> = panes
            .iter()
            .flat_map(|(_, p)| p.tris.iter().map(|v| [v[0], v[1], v[2]]))
            .collect();
        self.verts = Some(upload(
            "fog volumes",
            bytemuck::cast_slice(&verts),
            wgpu::BufferUsages::VERTEX,
        ));
        self.bake_bind = Some(s.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fog bake"),
            layout: &self.bake_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: table.as_entire_binding(),
            }],
        }));
        let mut first = 0;
        for (slot, p) in panes {
            let lit = if marched {
                &self
                    .lit
                    .entry(slot)
                    .or_insert_with(|| Lit {
                        views: lit_textures(s.device, cells(slot)),
                        key: None,
                    })
                    .views
            } else {
                &self.dark
            }
            .clone();
            let bind = self.bind(s.device, &table, &lit, &self.none_near);
            let (lo, hi) = fog::world_box(p);
            for k in 0..3 {
                self.bounds.0[k] = self.bounds.0[k].min(lo[k]);
                self.bounds.1[k] = self.bounds.1[k].max(hi[k]);
            }
            let n = p.tris.len() as u32;
            self.volumes.push(Volume {
                slot,
                volumetric: marched,
                verts: first..first + n,
                centre: p.centre,
                box_lo: lo,
                box_size: std::array::from_fn(|k| hi[k] - lo[k]),
                lit,
                bind,
                bind_near: None,
            });
            first += n;
        }
        self.table = Some(table);
    }
}

impl ScenePass for FogVolumes {
    fn name(&self) -> &'static str {
        "fog volumes"
    }

    fn advanced(&mut self, b: Option<&Build<'_>>) {
        let made = b.map(|b| Pipes::new(b, &self.layout, &self.bake_layout));
        self.pipes.set_advanced(made);
    }

    fn sync(&mut self, s: &mut Sync<'_>) {
        self.lights_seen = (
            s.scene.lights_version,
            s.scene.effects.lights_version,
            s.scene.effects.lamps_version,
            [
                s.scene.portal_lights.version,
                // (The shadows in what shines out of a portal.)
                match s.scene.portal_lights.beams() {
                    true => s.scene.caster_changes.version(),
                    false => 0,
                },
            ],
        );
        let detail = s.scene.graphics.get(Knob::FogVolumes);
        let key = (
            s.scene.see_through.versions[fio_app::see_through::Kind::Fog as usize],
            s.scene.filtered_version,
            detail.to_bits(),
        );
        if self.seen != Some(key) {
            self.seen = Some(key);
            self.version += 1;
            self.made += 1;
            self.rebuild(s, detail);
            self.near.lock().expect("the sprites' depth").fog =
                (!self.volumes.is_empty()).then_some(self.bounds);
        }
        if self.volumes.is_empty() {
            return;
        }
        // The clock: it moves every frame a volume is drawn.
        let time = fio_app::clock::since(self.started) as f32;
        s.queue.write_buffer(
            &self.clock,
            0,
            bytemuck::cast_slice(&[time, f32::from(detail < 3.0), 0.0, 0.0]),
        );
        s.uploaded += 16;
        self.version += 1;
    }

    fn key(&self) -> u64 {
        self.version
    }

    fn shown(&self, display: fio_app::brush_shapes::Display) -> bool {
        use fio_app::brush_shapes::Display;
        matches!(display, Display::Textured | Display::Overlay)
    }

    fn stages(&self) -> &'static [Stage] {
        &[Stage::Translucent]
    }

    fn reads(&self, r: &mut Reads, sides: &Sides) {
        if !self.volumes.is_empty() && sides.see(self.bounds.0, self.bounds.1) {
            r.before(Stage::Translucent, Read::DEPTH);
        }
    }

    /// Bake the lamps into the volumes a light, their box or the renderer
    /// changed for: one slice a pass, the instance naming volume and slice.
    fn prepare(&mut self, enc: &mut wgpu::CommandEncoder, view: &View<'_>) {
        // Python draws them in row order; a volume seen through another
        // blends right only behind it, so: back to front, ties in row order.
        let (eye, volumes) = (view.cam.pos, &self.volumes);
        let far = |i: usize| {
            (0..3)
                .map(|k| (volumes[i].centre[k] - f64::from(eye[k])).powi(2))
                .sum()
        };
        self.order.make(eye, self.made, volumes.len(), far);
        let (Some(bind), Some(table)) = (self.bake_bind.as_ref(), self.table.as_ref()) else {
            return;
        };
        {
            // (Taken: a probe's view has no sprites, and draws none.)
            let mut near = self.near.lock().expect("the sprites' depth");
            self.near_now = std::mem::take(&mut near.drawn);
            if let Some((depth, _)) = near.depth.as_ref().filter(|_| self.near_now) {
                if self.near_seen != near.made {
                    self.near_seen = near.made;
                    let made = self.volumes.iter();
                    let made: Vec<_> = made
                        .map(|v| self.bind(view.device, table, &v.lit, depth))
                        .collect();
                    for (v, bind) in self.volumes.iter_mut().zip(made) {
                        v.bind_near = Some(bind);
                    }
                }
            }
        }
        fio_prof::tally::rows(self.volumes.len());
        let clouds = self.volumes.iter().filter(|v| is_smoke(v.slot)).count();
        self.turn = (self.turn + 1) % clouds.max(1) as u32;
        let turn = u32::MAX - self.turn;
        for (i, v) in self.volumes.iter().enumerate() {
            let Some(lit) = self.lit.get_mut(&v.slot).filter(|_| v.volumetric) else {
                continue;
            };
            let (l, s) = fog::window(v.box_lo, v.box_size, view.cam.pos);
            // Where this view's bake is (a portal's view is submitted
            // before the next one writes its own).
            let at = ((i * fog::ROWS + 4) * 16) as u64;
            view.queue.write_buffer(
                table,
                at,
                bytemuck::cast_slice(&[[l[0], l[1], l[2], 0.0], [s[0], s[1], s[2], 0.0]]),
            );
            let key = (
                self.lights_seen,
                [l[0], l[1], l[2], s[0], s[1], s[2]].map(f32::to_bits),
                view.own_sun,
            );
            if lit.key == Some(key) {
                continue;
            }
            // (Clouds of smoke take turns: one a view, or a fight among
            // eight of them bakes them all in every frame.)
            let smoke = is_smoke(v.slot);
            let moved = lit.key.is_none_or(|k| (k.1, k.2) != (key.1, key.2));
            if smoke && !moved && v.slot != turn {
                continue;
            }
            fio_prof::scope!("fog bake");
            lit.key = Some(key);
            for z in 0..cells(v.slot)[2] {
                let attach = |v| {
                    Some(wgpu::RenderPassColorAttachment {
                        view: v,
                        depth_slice: Some(z),
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                            store: wgpu::StoreOp::Store,
                        },
                    })
                };
                let mut pass = enc.begin_counted(&wgpu::RenderPassDescriptor {
                    label: Some("fog bake"),
                    color_attachments: &[attach(&lit.views[0]), attach(&lit.views[1])],
                    ..Default::default()
                });
                pass.set_pipeline(&self.pipes.of(view.hd).bake);
                for (g, group) in view.groups.iter().enumerate() {
                    pass.set_bind_group(g as u32, *group, &[]);
                }
                pass.set_bind_group(3, bind, &[]);
                let at = i as u32 * NZ as u32 + z;
                pass.draw_list(0..3, at..at + 1);
            }
        }
    }

    fn draw(&self, _stage: Stage, pass: &mut wgpu::RenderPass<'_>, view: &View<'_>) {
        let Some(verts) = &self.verts else { return };
        drawn::brushes(self.volumes.len());
        pass.set_vertex_buffer(0, verts.slice(..));
        let p = self.pipes.of(view.hd);
        for &i in self.order.of(view.cam.pos, self.made) {
            let v = &self.volumes[i as usize];
            let near = v.bind_near.as_ref().filter(|_| self.near_now);
            pass.set_bind_group(3, near.unwrap_or(&v.bind), &[]);
            pass.set_pipeline(if v.volumetric {
                &p.volumetric
            } else {
                &p.standard
            });
            pass.draw_list(v.verts.clone(), i..i + 1);
        }
    }
}

/// What both modules share: the volumes' table (`fog_volume::table`).
const COMMON: &str = r#"
@group(3) @binding(0) var<storage, read> fog_rows: array<vec4<f32>>;
// Six rows a volume: colour, the distance it is opaque at; its first plane
// (y), how many (z); its world box's low corner; its size;
// the corner and size of what its lamps are baked for.
fn fog_row(i: u32, k: u32) -> vec4<f32> { return fog_rows[i * 6u + k]; }
"#;

/// Both looks (appended to the 3D prelude: `u`, `frame_depth`,
/// `fog_amount`, `display_to_scene`, the sun's map).
const VOLUMES: &str = r#"
@group(3) @binding(1) var<uniform> fog_clock: vec4<f32>;
@group(3) @binding(2) var fog_noise: texture_3d<f32>;
@group(3) @binding(3) var fog_repeat: sampler;
@group(3) @binding(4) var fog_clamp: sampler;
@group(3) @binding(5) var lit_light: texture_3d<f32>;
@group(3) @binding(6) var lit_dir: texture_3d<f32>;
// How near the sprites are; one pixel: there are none.
@group(3) @binding(7) var near_depth: texture_depth_2d;
struct FogO {
    @builtin(position) pos: vec4<f32>,
    @location(0) wp: vec3<f32>,
    @location(1) @interpolate(flat) i: u32,
};
// The far faces whatever their depth: past the far plane they still say
// which pixels look into the volume.
@vertex fn fog_vs(@location(0) p: vec3<f32>, @builtin(instance_index) i: u32) -> FogO {
    var o = FogO(clip_of(p), p, i);
    o.pos.z = 0.5 * o.pos.w;
    return o;
}

// Where the ray from the eye along `rd` is in the volume and in front of
// what is there: its start and end.
fn fog_span(i: FogO, rd: vec3<f32>) -> vec2<f32> {
    let more = fog_row(i.i, 1u);
    let eye = u.cam.xyz;
    // The ray, from the eye, inside every side of the volume.
    var start = 0.0;
    var end = u.right.w;
    let first = u32(more.y);
    for (var k = 0u; k < u32(more.z); k++) {
        let q = fog_rows[first + k];
        let gap = q.w - dot(q.xyz, eye);
        let s = dot(q.xyz, rd);
        if (abs(s) < 1e-6) {
            if (gap < 0.0) { discard; }
        } else if (s > 0.0) {
            end = min(end, gap / s);
        } else {
            start = max(start, gap / s);
        }
    }
    // The opaque scene along it: where its clip z / w is the depth's (any
    // projection, a portal view's cut one too).
    var depth = textureLoad(frame_depth, vec2<i32>(i.pos.xy), 0);
    // (Or a sprite before it.)
    if (textureDimensions(near_depth).x > 1u) {
        depth = min(depth, textureLoad(near_depth, vec2<i32>(i.pos.xy), 0));
    }
    if (depth < 1.0) {
        let c0 = clip_of(eye);
        let c1 = u.vp * vec4<f32>(rd, 0.0);
        let below = c1.z - depth * c1.w;
        if (abs(below) > 1e-12) {
            let t = (depth * c0.w - c0.z) / below;
            if (t > 0.0) { end = min(end, t); }
        }
    }
    if (end <= start) { discard; }
    return vec2<f32>(start, end);
}
// Smoke (fio_physics::smoke): how far out in the cloud a point is, 0 to 1,
// and how thick it is so far out.
fn is_smoke(i: u32) -> bool { return fog_row(i, 1u).x > 0.0; }
// x: how far out; y: how whole it is there, near where a wall cuts it off.
fn smoke_out(i: u32, p: vec3<f32>) -> vec2<f32> {
    let size = fog_row(i, 3u);
    let less = vec3<f32>(fog_row(i, 1u).x, fog_row(i, 2u).w, size.w);
    let low = p - fog_row(i, 2u).xyz;
    let edge = smoothstep(vec3<f32>(0.0), vec3<f32>(40.0), min(low, size.xyz - low));
    return vec2<f32>(
        length((low - less) / (vec3<f32>(420.0, 240.0, 420.0) * fog_row(i, 1u).w)),
        edge.x * edge.y * edge.z,
    );
}
// The part of `at` along `rd` that is in the round of it: no step is made
// elsewhere.
fn smoke_span(i: u32, rd: vec3<f32>, at: vec2<f32>) -> vec2<f32> {
    let less = vec3<f32>(fog_row(i, 1u).x, fog_row(i, 2u).w, fog_row(i, 3u).w);
    let half = vec3<f32>(420.0, 240.0, 420.0) * fog_row(i, 1u).w;
    let o = (u.cam.xyz - fog_row(i, 2u).xyz - less) / half;
    let d = rd / half;
    let a = dot(d, d);
    let b = dot(o, d);
    let inner = b * b - a * (dot(o, o) - 0.98);
    if (inner <= 0.0) { discard; }
    let root = sqrt(inner);
    let span = vec2<f32>(max(at.x, (-b - root) / a), min(at.y, (root - b) / a));
    if (span.y <= span.x) { discard; }
    return span;
}
fn smoke_thick(out: f32) -> f32 {
    return 1.0 - smoothstep(0.3, 0.92, out);
}
// How thick it is at a point, and its curls there, 0 to 1: billows that
// break up into wisps towards the edge, turn over one another and rise.
fn smoke_at(i: u32, p: vec3<f32>) -> vec2<f32> {
    let here = smoke_out(i, p);
    let out = here.x;
    if (out > 0.99) { return vec2<f32>(0.0, 0.5); }
    let q = p - vec3<f32>(3.0, 7.0, 2.0) * fog_clock.x;
    let a = textureSampleLevel(fog_noise, fog_repeat, q / 430.0, 0.0).r;
    let turn = vec3<f32>(a - 0.5, 0.5 * (a - 0.5), 0.5 - a) * 260.0;
    let b = textureSampleLevel(fog_noise, fog_repeat, (q + turn) / 190.0, 0.0).r;
    let c = textureSampleLevel(fog_noise, fog_repeat, (q * 1.3 - turn) / 84.0, 0.0).r;
    let curls = smoothstep(0.36, 0.64, 0.45 * a + 0.33 * b + 0.22 * c);
    let whole = here.y * (1.0 - smoothstep(0.8, 0.99, out));
    return vec2<f32>(smoke_thick(out + (0.5 - curls) * 0.75) * whole * (0.7 + 1.7 * curls), curls);
}
// Quake 3's fog (fog_volume::opacity).
@fragment fn fog_fs(i: FogO) -> @location(0) vec4<f32> { return fog_standard(i, false); }
@fragment fn fog_fs_hd(i: FogO) -> @location(0) vec4<f32> { return fog_standard(i, true); }
fn fog_standard(i: FogO, hd: bool) -> vec4<f32> {
    let c = fog_row(i.i, 0u);
    let rd = normalize(i.wp - u.cam.xyz);
    var at = fog_span(i, rd);
    if (is_smoke(i.i)) {
        at = smoke_span(i.i, rd, at);
        // As thick as the other look has it.
        var much = 0.0;
        for (var k = 0u; k < 8u; k++) {
            let t = mix(at.x, at.y, (f32(k) + fog_jitter(i.pos.xy)) * 0.125);
            let here = smoke_out(i.i, u.cam.xyz + rd * t);
            much += smoke_thick(here.x) * here.y;
        }
        let h = 1.0 - exp(-0.375 * much * (at.y - at.x) / c.w);
        let grey = c.rgb * (vec3<f32>(0.55) + u.ambient.xyz);
        if (hd) { return vec4<f32>(display_to_scene(grey) * h, 1.0 - h); }
        return vec4<f32>(grey * h, 1.0 - h);
    }
    let hidden = sqrt(clamp((at.y - at.x) / c.w, 0.0, 1.0));
    // Far off, the volume fades into the distance fog as all else does.
    let far = fog_at(at.x);
    if (hd) {
        // Blended as light, which shows a thin fog stronger than the
        // display colours Classic blends: evened out.
        let h = pow(hidden, 1.6);
        return vec4<f32>(mix(display_to_scene(c.rgb), u.hd_fog.rgb, far) * h, 1.0 - h);
    }
    return vec4<f32>(mix(c.rgb, u.fog_col.rgb, far) * hidden, 1.0 - hidden);
}

// Henyey-Greenstein, 1 for an isotropic medium (fog_volume::phase_hg).
const FOG_G: f32 = 0.55;
fn phase_hg(c: f32, g: f32) -> f32 {
    let g2 = g * g;
    return (1.0 - g2) / pow(max(1.0 + g2 - 2.0 * g * c, 1e-6), 1.5);
}
// Interleaved gradient noise (Jimenez 2014): a per-pixel offset in 0..1
// whose neighbours differ evenly, so the steps' bands break up.
fn fog_jitter(p: vec2<f32>) -> f32 {
    return fract(52.9829189 * fract(dot(p, vec2<f32>(0.06711056, 0.00583715))));
}
// The baked lamps' light a point of fog scatters along -rd, towards the
// eye (fog_volume::baked_scatter).
fn fog_lamps(uvw: vec3<f32>, rd: vec3<f32>) -> vec3<f32> {
    let light = textureSampleLevel(lit_light, fog_clamp, uvw, 0.0).rgb;
    if (all(light <= vec3<f32>(0.0))) { return vec3<f32>(0.0); }
    let d = textureSampleLevel(lit_dir, fog_clamp, uvw, 0.0);
    let m = d.xyz / max(d.w, 1e-6);
    let len = min(length(m), 1.0);
    var c = 0.0;
    if (len > 1e-6) { c = clamp(dot(rd, m) / len, -1.0, 1.0); }
    return light * phase_hg(c, FOG_G * len);
}
// The sun's light, as much as reaches a point of fog, scattered towards the
// eye: Advanced's, and Classic's own.
fn fog_sun(p: vec3<f32>, rd: vec3<f32>) -> vec3<f32> {
    if (u.sun_col.r + u.sun_col.g + u.sun_col.b <= 0.0) { return vec3<f32>(0.0); }
    return u.sun_col.rgb * sun_reaches(p) * phase_hg(dot(rd, u.sun_dir.xyz), FOG_G);
}
// Drifting patches (0..1) at a world point: two octaves of the noise.
fn fog_patches(p: vec3<f32>) -> f32 {
    let t = fog_clock.x;
    let a = textureSampleLevel(fog_noise, fog_repeat, (p - vec3<f32>(14.0, 1.0, 6.0) * t) / 900.0, 0.0).r;
    let b = textureSampleLevel(fog_noise, fog_repeat, (p - vec3<f32>(10.0, 2.0, 20.0) * t) / 340.0, 0.0).r;
    return smoothstep(0.38, 0.64, 0.65 * a + 0.35 * b);
}
fn fog_march(i: FogO, hd: bool) -> vec4<f32> {
    let c = fog_row(i.i, 0u);
    let lo = fog_row(i.i, 2u).xyz;
    let size = max(fog_row(i.i, 3u).xyz, vec3<f32>(1e-3));
    let lit_lo = fog_row(i.i, 4u).xyz;
    let lit_size = max(fog_row(i.i, 5u).xyz, vec3<f32>(1e-3));
    // The sides the bake stops short of the volume's: lamps fade there.
    let cut = lit_size < size * 0.999;
    let eye = u.cam.xyz;
    let rd = normalize(i.wp - eye);
    let smoke = is_smoke(i.i);
    var at = fog_span(i, rd);
    if (smoke) { at = smoke_span(i.i, rd, at); }
    let start = at.x;
    let end = at.y;
    // As thick as the flat one: 95% hidden over the opaque distance.
    let sigma = 3.0 / c.w;
    // The fog's own colour, a little of it whatever the light.
    // (Both renderers light the fog in display colours, so a lamp shines
    // through it alike; Advanced turns the sum into scene light at the end.)
    let own = c.rgb * (vec3<f32>(0.55) + u.ambient.xyz);
    // Lamps show their own colour in it, tinted by the fog's.
    let tint = mix(vec3<f32>(1.0), c.rgb / max(max(c.r, max(c.g, c.b)), 1e-3), 0.6);
    // Even steps through a room; through a long stretch, more of them, and
    // closer together near the eye, where the detail is.
    let len = end - start;
    let bunch = smoothstep(512.0, 2048.0, len);
    var n = u32(mix(32.0, 56.0, bunch));
    // (Smoke has less far to go: a step for every 40 units.)
    if (smoke) { n = u32(clamp(len / 40.0, 6.0, 20.0)); }
    if (fog_clock.y > 0.0) { n = n / 2u; }
    let jitter = fog_jitter(i.pos.xy);
    let within = 1.0 - smoothstep(0.0, 60.0, start);
    // A tall volume (round a whole level) is about even all the way up.
    let settle = 1.2 * min(1.0, 384.0 / size.y);
    let lid = min(0.3 * size.y, 128.0) / size.y;
    var trans = 1.0;
    var colour = vec3<f32>(0.0);
    var sun = vec3<f32>(0.0);
    for (var k = 0u; k < n; k++) {
        let s = (f32(k) + jitter) / f32(n);
        var t = start + len * s * mix(1.0, s, bunch);
        var ds = len / f32(n) * mix(1.0, 2.0 * s, bunch);
        if (smoke) {
            // From within it the nearest hides the rest: closest there. (And
            // the steps add up to all of it, or the grain shows.)
            let ends = vec2<f32>(f32(k), f32(k + 1u)) / f32(n);
            let e = mix(ends, ends * ends, within);
            t = start + len * mix(e.x, e.y, jitter);
            ds = len * (e.y - e.x);
        }
        let p = eye + rd * t;
        let up = (p.y - lo.y) / size.y;
        let uvw = (p - lit_lo) / lit_size;
        let inside = min(uvw, vec3<f32>(1.0) - uvw) * lit_size;
        let near = select(vec3<f32>(1.0), smoothstep(vec3<f32>(0.0), vec3<f32>(384.0), inside), cut);
        let glow = near.x * near.y * near.z;
        // Thicker low down, gone at the top, so no lid shows.
        let height = exp(-settle * up) * (1.0 - smoothstep(1.0 - lid, 1.0, up));
        var rho = height * (0.25 + 1.75 * fog_patches(p));
        var curls = 0.0;
        if (smoke) {
            let now = smoke_at(i.i, p);
            if (now.x <= 0.002) { continue; }
            rho = now.x;
            curls = now.y;
        }
        let alpha = 1.0 - exp(-sigma * rho * ds);
        var light = own + fog_lamps(uvw, rd) * tint * glow;
        // (However many lamps light it, smoke is grey, and dazzles nobody;
        // where it is thick it is in its own shade, and lighter on top.)
        if (smoke) {
            light /= 1.0 + max(light.r, max(light.g, light.b)) / 0.62;
            light *= mix(1.2, 0.72, curls) * mix(0.8, 1.12, up);
        }
        let far = fog_at(t);
        var shaft = vec3<f32>(0.0);
        if (!smoke || fog_clock.y == 0.0) {
            shaft = trans * alpha * (1.0 - far) * fog_sun(p, rd) * tint * select(0.4, 0.1, smoke);
        }
        if (hd) { sun += shaft; } else { colour += shaft; }
        colour += trans * alpha * mix(light, u.fog_col.rgb, far);
        trans *= 1.0 - alpha;
        if (trans < select(0.01, 0.03, smoke)) { break; }
    }
    // A lamp seen through thick fog would clip to a flat white disc: its
    // light rolls off above a knee instead.
    let knee = 0.6;
    let over = max(colour - vec3<f32>(knee), vec3<f32>(0.0));
    colour = min(colour, vec3<f32>(knee)) + (1.0 - knee) * (vec3<f32>(1.0) - exp(-over / (1.0 - knee)));
    if (hd) {
        // The fog's own colour, without how much of it there is, as light.
        let much = max(1.0 - trans, 1e-4);
        colour = display_to_scene(colour / much) * much + sun;
    }
    return vec4<f32>(colour, trans);
}
@fragment fn march_fs(i: FogO) -> @location(0) vec4<f32> { return fog_march(i, false); }
@fragment fn march_fs_hd(i: FogO) -> @location(0) vec4<f32> { return fog_march(i, true); }
"#;

/// The bake (appended to the 3D prelude: `lights`, `cell_bits`): each cell
/// of a volume its lamps' light and their light-weighted direction
/// (`fog_volume::bake_lamps`), in display units (a halo wants a little more
/// than a lit surface).
fn bake_wgsl() -> String {
    format!(
        r#"
const FOG_N = vec3<f32>({NX}.0, {NY}.0, {NZ}.0);
const SMOKE_N = vec3<f32>({}.0, {}.0, {}.0);
struct BakeVo {{ @builtin(position) pos: vec4<f32>, @location(0) @interpolate(flat) at: vec2<u32> }};
struct BakeOut {{ @location(0) light: vec4<f32>, @location(1) dir: vec4<f32> }};
@vertex fn fog_bake_vs(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> BakeVo {{
    let p = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    return BakeVo(vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0), vec2<u32>(ii / {NZ}u, ii % {NZ}u));
}}
@fragment fn fog_bake_fs(v: BakeVo) -> BakeOut {{
    // The cell's centre: texel (x, y, z) is sampled at (i + 0.5) / N.
    let cell = vec3<f32>(floor(v.pos.xy), f32(v.at.y)) + 0.5;
    let p = fog_row(v.at.x, 4u).xyz + cell / select(FOG_N, SMOKE_N, fog_row(v.at.x, 1u).x > 0.0) * fog_row(v.at.x, 5u).xyz;
    var light = vec3<f32>(0.0);
    var portals = vec3<f32>(0.0);
    var dir = vec3<f32>(0.0);
    var weight = 0.0;
    var bits = cell_bits(p);
    for (var word = 0u; word < LIGHT_WORDS; word++) {{
      var b = bits[word >> 2u][word & 3u];
      while (b != 0u) {{
        let k = i32(word * 32u + firstTrailingBit(b));
        b = b & (b - 1u);
        if (is_stand_in(k)) {{ continue; }}
        let a = lights.l[6 * k];
        let r = lights.l[6 * k + 1];
        // Light volumes light surfaces, not the fog.
        if (lights.l[6 * k + 3].w > 0.0) {{ continue; }}
        // (A portal's rim glows from its nearest side.)
        let to = select(a.xyz - p, light_from(k, p), portal_light(k));
        let d2 = dot(to, to);
        if (d2 >= lights.l[6 * k + 4].w) {{ continue; }}
        let d = sqrt(d2);
        var att = 1.0 - d / r.w;
        att = att * att;
        // (A Spotlight's beam is a shaft in the fog.)
        var shaft = spot_lit(k, p);
        if (shaft <= 0.0) {{ continue; }}
        // What shines out of a portal has the shadows of what stands in it.
        // (It is looked straight into, as a lamp seldom is: less of it, and
        // scattered more evenly.)
        var even = 1.0;
        if (portal_light(k)) {{
            shaft *= 0.25;
            even = 0.4;
            let si = shadow_slot(k);
            if (si >= 0) {{ shaft *= 1.0 - point_shadow(si, to, r.w, 1.0); }}
        }}
        let l = r.rgb * (a.w * att * 1.5 * shaft);
        let lum = dot(l, vec3<f32>(0.2126, 0.7152, 0.0722));
        if (portal_light(k)) {{ portals += l; }} else {{ light += l; }}
        dir += lum * even * (to / max(d, 1e-3));
        weight += lum;
      }}
    }}
    // Held under what the fog can show, all three colours alike: clipped one
    // by one they are another colour.
    light += portals / (1.0 + 2.0 * max(portals.r, max(portals.g, portals.b)));
    return BakeOut(vec4<f32>(light, 1.0), vec4<f32>(dir, weight));
}}
"#,
        SMOKE[0], SMOKE[1], SMOKE[2]
    )
}
