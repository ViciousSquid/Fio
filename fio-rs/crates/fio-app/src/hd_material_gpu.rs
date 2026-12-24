//! Advanced's material maps on the GPU (the data side is
//! `fio_app::hd_material`): per size class one texture array holding each
//! texture's normal map (height in alpha) and material map as two
//! neighbouring layers, a row per texture id (relief depth, emission gain,
//! where its maps are), and two numbers for the whole frame (the global
//! parallax scale, the texture LOD bias as a gradient scale) in a uniform.
//! Bind group 3 of Advanced's surface pipeline (bindings from 8 up: the
//! GUI pass's group 3 is its own, declared in the same module).
//!
//! Journal rule: a texture is resolved and its maps decoded once
//! (`Materials`), uploaded once, at most [`UPLOADS_PER_FRAME`] a frame
//! (Python's `MATERIAL_UPLOADS_PER_FRAME`; a surface shades flat until its
//! maps are in); the rows are written only when a texture's maps arrive or
//! the texture table grows; the two knobs are one 16-byte write when they
//! change. An idle frame does nothing here. Nothing is resolved while
//! Classic draws: switching to Advanced starts it.

use fio_app::hd_material::{Materials, Ready};
use fio_app::textures::{mips_of, BUCKETS};

/// `MATERIAL_UPLOADS_PER_FRAME`.
pub const UPLOADS_PER_FRAME: usize = 2;
/// Two layers a texture, and wgpu's default array-layer limit.
const MAX_SLOTS: u32 = 128;
const FIRST_BINDING: u32 = 8;
const ROWS_BINDING: u32 = 14;
const PARAMS_BINDING: u32 = 15;

/// The WGSL of the material maps: group 3's declarations, the lookups,
/// `fioParallax` and the material part of `_TEXTURED_MAIN` (used by
/// `vs_hd` / `fs_hd` in gfx.rs).
pub const WGSL: &str = r#"
// ---- Advanced's material maps (hd_material_gpu.rs; surface.py) ----
@group(3) @binding(8) var maps64: texture_2d_array<f32>;
@group(3) @binding(9) var maps128: texture_2d_array<f32>;
@group(3) @binding(10) var maps256: texture_2d_array<f32>;
@group(3) @binding(11) var maps512: texture_2d_array<f32>;
@group(3) @binding(12) var maps1024: texture_2d_array<f32>;
@group(3) @binding(13) var maps2048: texture_2d_array<f32>;
// Per texture id: x the relief's depth (world units), y the gain on the
// map's emission, z where its maps are (`bucket << 16 | slot`, -1: none).
@group(3) @binding(14) var<storage, read> mat_rows: array<vec4<f32>>;
// x the global parallax scale (r_parallax), y exp2(LOD bias) (r_lodbias),
// z EMISSIVE_GAIN.
struct MatParams { p: vec4<f32> };
@group(3) @binding(15) var<uniform> mat_params: MatParams;
fn mat_row(id: u32) -> vec4<f32> {
    if (id >= arrayLength(&mat_rows)) { return vec4<f32>(0.0, 0.0, -1.0, 0.0); }
    return mat_rows[id];
}
// Layer `which` (0 normal + height, 1 material) of the maps in `slot`.
fn map_texel(slot: u32, which: i32, uv: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>) -> vec4<f32> {
    let l = i32(slot & 0xffffu) * 2 + which;
    var t: vec4<f32>;
    switch (slot >> 16u) {
        case 0u: { t = textureSampleGrad(maps64, samp, uv, l, dx, dy); }
        case 1u: { t = textureSampleGrad(maps128, samp, uv, l, dx, dy); }
        case 2u: { t = textureSampleGrad(maps256, samp, uv, l, dx, dy); }
        case 3u: { t = textureSampleGrad(maps512, samp, uv, l, dx, dy); }
        case 4u: { t = textureSampleGrad(maps1024, samp, uv, l, dx, dy); }
        default: { t = textureSampleGrad(maps2048, samp, uv, l, dx, dy); }
    }
    return t;
}
// fioParallax: steep parallax with a linear refinement, the coordinate the
// view ray reaches in the height field (the normal map's alpha). A step is
// a texel of the mip level the lookups read: no finer.
fn fio_parallax(slot: u32, start: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>, reach: vec2<f32>, nov: f32) -> vec2<f32> {
    let size = vec2<f32>(f32(64u << (slot >> 16u)));
    let texels = abs(reach) * size;
    let fx = dx * size;
    let fy = dy * size;
    let footprint = max(sqrt(max(dot(fx, fx), dot(fy, fy))), 1.0);
    let span = max(texels.x, texels.y) / footprint;
    if (span < 0.5) { return start; }
    let count = min(mix(20.0, 8.0, nov), max(ceil(span), 4.0));
    let layer = 1.0 / count;
    let delta = reach * layer;
    var uv = start;
    var depth = 0.0;
    var here = 1.0 - map_texel(slot, 0, uv, dx, dy).a;
    var before = here;
    for (var k = 0; k < 20; k++) {
        if (depth >= here) { break; }
        uv += delta;
        depth += layer;
        before = here;
        here = 1.0 - map_texel(slot, 0, uv, dx, dy).a;
    }
    let under = depth - here;
    let over = before - (depth - layer);
    return uv - delta * clamp(under / max(under + over, 1e-5), 0.0, 1.0);
}
// What a fragment's material maps give it (_TEXTURED_MAIN): the texture
// coordinate after parallax, the shading normal, roughness, metalness,
// occlusion and the emission factor on its albedo. Without maps: its own
// coordinate and normal, the environment's roughness and metalness.
struct HdSurface { uv: vec2<f32>, n: vec3<f32>, rough: f32, metal: f32, occlusion: f32, glow: f32 };
fn hd_surface(uv: vec2<f32>, mat: vec4<f32>, tu: vec3<f32>, tv: vec3<f32>, ng: vec3<f32>, to_eye: vec3<f32>,
              dx: vec2<f32>, dy: vec2<f32>) -> HdSurface {
    var s = HdSurface(uv, ng, u.hd.w, u.hd_fog.w, 1.0, 0.0);
    if (mat.z >= 0.0) {
        let slot = u32(mat.z + 0.5);
        let lu = dot(tu, tu);
        let lv = dot(tv, tv);
        if (lu > 1e-10 && lv > 1e-10) {
            let eye_dist = length(to_eye);
            let v = to_eye / max(eye_dist, 1e-4);
            let nov = max(dot(ng, v), 0.0);
            let deep = mat.x * mat_params.p.x * (1.0 - smoothstep(600.0, 1100.0, eye_dist));
            if (deep > 0.0) {
                let vt = v - ng * dot(ng, v);
                let reach = -vec2<f32>(dot(vt, tu) / lu, dot(vt, tv) / lv) * (deep / max(nov, 0.3));
                s.uv = fio_parallax(slot, uv, dx, dy, reach, nov);
            }
            // v runs down the picture here (the UVs flip it: Python
            // uploads images bottom row first), so the picture's up, where
            // a normal map's green points, is -tv.
            let tn = map_texel(slot, 0, s.uv, dx, dy).xyz * 2.0 - 1.0;
            s.n = normalize(tu * (tn.x * inverseSqrt(lu)) - tv * (tn.y * inverseSqrt(lv)) + ng * tn.z);
        }
        let mm = map_texel(slot, 1, s.uv, dx, dy);
        s.occlusion = mm.r;
        s.rough = mm.g;
        s.metal = mm.b;
        s.glow = (1.0 - mm.a) * mat.y * mat_params.p.z;
    }
    return s;
}
"#;

/// One size class's maps: `2 * capacity` layers with full mip chains.
struct MapArray {
    tex: wgpu::Texture,
    view: wgpu::TextureView,
    capacity: u32,
    side: u32,
}

impl MapArray {
    fn new(device: &wgpu::Device, side: u32, capacity: u32) -> MapArray {
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("material maps"),
            size: wgpu::Extent3d {
                width: side,
                height: side,
                depth_or_array_layers: 2 * capacity,
            },
            mip_level_count: mips_of(side),
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = tex.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        MapArray {
            tex,
            view,
            capacity,
            side,
        }
    }
}

/// Advanced's material maps: the resolver and what is on the GPU.
pub struct HdMaterials {
    cpu: Option<Materials>,
    pub layout: wgpu::BindGroupLayout,
    arrays: Vec<Option<MapArray>>,
    /// Slots used per size class.
    counts: [u32; BUCKETS.len()],
    /// Per texture id (the GPU's copy is `rows_buf`).
    rows: Vec<[f32; 4]>,
    rows_dirty: bool,
    rows_buf: wgpu::Buffer,
    params_buf: wgpu::Buffer,
    placeholder: wgpu::TextureView,
    pub bind: wgpu::BindGroup,
    /// Moves when what is bound is another texture or buffer.
    pub bound: u64,
    /// The global parallax scale and the LOD bias, as set.
    parallax: f32,
    lod_bias: f32,
    params_dirty: bool,
    /// Moves whenever what Advanced's surfaces show changes here (the 3D
    /// view's redraw key).
    pub version: u64,
    /// Scripted runs: wait for every decode and upload them all at once.
    pub wait: bool,
}

const ROW_NONE: [f32; 4] = [0.0, 0.0, -1.0, 0.0];

impl HdMaterials {
    /// The bindings of the maps (8 up), for a group that holds them.
    pub fn layout_entries() -> Vec<wgpu::BindGroupLayoutEntry> {
        let mut entries: Vec<wgpu::BindGroupLayoutEntry> = (0..BUCKETS.len() as u32)
            .map(|b| wgpu::BindGroupLayoutEntry {
                binding: FIRST_BINDING + b,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2Array,
                    multisampled: false,
                },
                count: None,
            })
            .collect();
        entries.push(wgpu::BindGroupLayoutEntry {
            binding: ROWS_BINDING,
            visibility: wgpu::ShaderStages::VERTEX,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only: true },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        });
        entries.push(wgpu::BindGroupLayoutEntry {
            binding: PARAMS_BINDING,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        });
        entries
    }

    /// What is bound to them now (see [`HdMaterials::bound`]).
    pub fn entries(&self) -> Vec<wgpu::BindGroupEntry<'_>> {
        Self::entries_of(
            &self.arrays,
            &self.placeholder,
            &self.rows_buf,
            &self.params_buf,
        )
    }

    pub fn new(device: &wgpu::Device) -> HdMaterials {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("material maps"),
            entries: &Self::layout_entries(),
        });
        let placeholder = MapArray::new(device, 1, 1).view;
        let rows_buf = Self::rows_buffer(device, 256);
        let params_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("material params"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let arrays: Vec<Option<MapArray>> = (0..BUCKETS.len()).map(|_| None).collect();
        let bind = Self::bind_group(
            device,
            &layout,
            &arrays,
            &placeholder,
            &rows_buf,
            &params_buf,
        );
        HdMaterials {
            cpu: None,
            layout,
            arrays,
            counts: [0; BUCKETS.len()],
            rows: Vec::new(),
            rows_dirty: true,
            rows_buf,
            params_buf,
            placeholder,
            bind,
            bound: 0,
            parallax: fio_app::hd_material::PARALLAX_DEFAULT,
            lod_bias: 0.0,
            params_dirty: true,
            version: 0,
            wait: false,
        }
    }

    fn rows_buffer(device: &wgpu::Device, entries: usize) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("material rows"),
            size: (entries * 16) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    fn bind_group(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        arrays: &[Option<MapArray>],
        placeholder: &wgpu::TextureView,
        rows: &wgpu::Buffer,
        params: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        let entries = Self::entries_of(arrays, placeholder, rows, params);
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("material maps"),
            layout,
            entries: &entries,
        })
    }

    fn entries_of<'a>(
        arrays: &'a [Option<MapArray>],
        placeholder: &'a wgpu::TextureView,
        rows: &'a wgpu::Buffer,
        params: &'a wgpu::Buffer,
    ) -> Vec<wgpu::BindGroupEntry<'a>> {
        let mut entries: Vec<wgpu::BindGroupEntry> = arrays
            .iter()
            .enumerate()
            .map(|(i, a)| wgpu::BindGroupEntry {
                binding: FIRST_BINDING + i as u32,
                resource: wgpu::BindingResource::TextureView(
                    a.as_ref().map_or(placeholder, |a| &a.view),
                ),
            })
            .collect();
        entries.push(wgpu::BindGroupEntry {
            binding: ROWS_BINDING,
            resource: rows.as_entire_binding(),
        });
        entries.push(wgpu::BindGroupEntry {
            binding: PARAMS_BINDING,
            resource: params.as_entire_binding(),
        });
        entries
    }

    /// The global parallax scale (`r_parallax`; the environment's
    /// `parallax`, 0 off).
    pub fn set_parallax(&mut self, scale: f32) {
        if scale != self.parallax {
            self.parallax = scale;
            self.params_dirty = true;
        }
    }

    /// The texture LOD bias (`r_lodbias`): gradients scaled by 2^bias.
    pub fn set_lod_bias(&mut self, bias: f32) {
        if bias != self.lod_bias {
            self.lod_bias = bias;
            self.params_dirty = true;
        }
    }

    /// Resolve the textures named since the last frame, upload the maps
    /// that have arrived (a few a frame) and write what changed. Returns
    /// the bytes uploaded. Called only while Advanced draws.
    pub fn sync(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        t: &fio_app::textures::Textures,
    ) -> usize {
        let cpu = self.cpu.get_or_insert_with(|| Materials::new(t.root()));
        cpu.sync(&t.named, &t.pictures);
        if self.wait {
            cpu.wait();
        } else {
            cpu.poll();
        }
        let mut bytes = 0;
        if self.rows.len() < t.map.len() {
            self.rows.resize(t.map.len(), ROW_NONE);
            self.rows_dirty = true;
        }
        let mut rebind = false;
        let budget = if self.wait {
            usize::MAX
        } else {
            UPLOADS_PER_FRAME
        };
        let ready: Vec<Ready> = {
            let n = cpu.ready.len().min(budget);
            cpu.ready.drain(..n).collect()
        };
        for r in ready {
            let b = r.maps.bucket;
            if self.counts[b] >= MAX_SLOTS {
                continue; // the class is full: this texture stays flat
            }
            let slot = self.counts[b];
            self.counts[b] += 1;
            rebind |= self.grow(device, queue, b, slot + 1);
            let array = self.arrays[b].as_ref().expect("grown above");
            for (which, mips) in [&r.maps.normal, &r.maps.material].into_iter().enumerate() {
                for (mip, px) in mips.iter().enumerate() {
                    let side = (array.side >> mip).max(1);
                    queue.write_texture(
                        wgpu::TexelCopyTextureInfo {
                            texture: &array.tex,
                            mip_level: mip as u32,
                            origin: wgpu::Origin3d {
                                x: 0,
                                y: 0,
                                z: 2 * slot + which as u32,
                            },
                            aspect: wgpu::TextureAspect::All,
                        },
                        px,
                        wgpu::TexelCopyBufferLayout {
                            offset: 0,
                            bytes_per_row: Some(side * 4),
                            rows_per_image: Some(side),
                        },
                        wgpu::Extent3d {
                            width: side,
                            height: side,
                            depth_or_array_layers: 1,
                        },
                    );
                    bytes += px.len();
                }
            }
            let i = r.id as usize;
            if self.rows.len() <= i {
                self.rows.resize(i + 1, ROW_NONE);
            }
            self.rows[i] = [
                r.parallax,
                r.emission,
                ((b as u32) << 16 | slot) as f32,
                0.0,
            ];
            self.rows_dirty = true;
        }
        if self.rows_dirty {
            self.rows_dirty = false;
            let need = (self.rows.len() * 16) as u64;
            if need > self.rows_buf.size() {
                self.rows_buf = Self::rows_buffer(device, self.rows.len().next_power_of_two());
                rebind = true;
            }
            queue.write_buffer(&self.rows_buf, 0, bytemuck::cast_slice(&self.rows));
            bytes += need as usize;
            self.version += 1;
        }
        if self.params_dirty {
            self.params_dirty = false;
            let p = [
                self.parallax,
                self.lod_bias.exp2(),
                fio_app::hd::EMISSIVE_GAIN as f32,
                0.0,
            ];
            queue.write_buffer(&self.params_buf, 0, bytemuck::cast_slice(&p));
            bytes += 16;
            self.version += 1;
        }
        if rebind {
            self.bound += 1;
            self.bind = Self::bind_group(
                device,
                &self.layout,
                &self.arrays,
                &self.placeholder,
                &self.rows_buf,
                &self.params_buf,
            );
        }
        bytes
    }

    /// The texture LOD bias as a scale on the gradients.
    pub fn lod_scale(&self) -> f32 {
        self.lod_bias.exp2()
    }

    /// The normal maps of the terrain's layers (texture `ids`): each one's
    /// layer, -1 without, and the array they are in, with a number that
    /// moves when the array is replaced. One size class serves them all:
    /// the first's (Fio's own are of one size).
    pub fn layer_maps(&self, ids: [u32; 4]) -> ([f32; 4], Option<(&wgpu::TextureView, u64)>) {
        let slots = ids.map(|id| {
            self.rows
                .get(id as usize)
                .filter(|r| r[2] >= 0.0)
                .map(|r| r[2] as u32)
        });
        let Some(b) = slots.iter().flatten().next().map(|s| s >> 16) else {
            return ([-1.0; 4], None);
        };
        let layers = slots.map(|s| {
            s.filter(|s| s >> 16 == b)
                .map_or(-1.0, |s| ((s & 0xffff) * 2) as f32)
        });
        let array = self.arrays[b as usize].as_ref();
        (
            layers,
            array.map(|a| (&a.view, u64::from(b) << 32 | u64::from(a.capacity))),
        )
    }

    /// Whether maps are still being decoded or wait to be uploaded.
    pub fn loading(&self) -> bool {
        self.cpu
            .as_ref()
            .is_some_and(|c| c.loading() || !c.ready.is_empty())
    }

    /// Room for `slots` in class `b` (doubling, old layers copied on the
    /// GPU). Returns whether the array was replaced.
    fn grow(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, b: usize, slots: u32) -> bool {
        let have = self.arrays[b].as_ref().map_or(0, |a| a.capacity);
        if slots <= have {
            return false;
        }
        let cap = slots.next_power_of_two().clamp(4, MAX_SLOTS);
        let grown = MapArray::new(device, BUCKETS[b], cap);
        if let Some(old) = &self.arrays[b] {
            let mut enc = device.create_command_encoder(&Default::default());
            for mip in 0..mips_of(old.side) {
                let side = (old.side >> mip).max(1);
                enc.copy_texture_to_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &old.tex,
                        mip_level: mip,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    wgpu::TexelCopyTextureInfo {
                        texture: &grown.tex,
                        mip_level: mip,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    wgpu::Extent3d {
                        width: side,
                        height: side,
                        depth_or_array_layers: 2 * old.capacity,
                    },
                );
            }
            queue.submit([enc.finish()]);
        }
        self.arrays[b] = Some(grown);
        true
    }
}

#[cfg(test)]
mod tests {
    /// The 3D shader with the material maps parses and validates
    /// (uniformity included: the parallax loop sits before the
    /// derivatives of the shading normal), with and without subgroups.
    #[test]
    fn the_3d_shader_validates() {
        use wgpu::naga;
        for subgroups in [false, true] {
            for advanced in [false, true] {
                let src = crate::gfx::shader_3d(subgroups, advanced)
                    + &crate::passes::wgsl_for(advanced, crate::gui_gfx::GUI_WGSL);
                let module = naga::front::wgsl::parse_str(&src)
                    .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&src)));
                let caps = if subgroups {
                    naga::valid::Capabilities::all()
                } else {
                    naga::valid::Capabilities::default()
                };
                naga::valid::Validator::new(naga::valid::ValidationFlags::all(), caps)
                    .subgroup_stages(naga::valid::ShaderStages::all())
                    .subgroup_operations(naga::valid::SubgroupOperationSet::all())
                    .validate(&module)
                    .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&src)));
                // Classic's has nothing of Advanced's.
                for (entry, both) in [
                    ("vs_hd", false),
                    ("fs_hd", false),
                    ("vs", true),
                    ("fs", true),
                ] {
                    let there = module.entry_points.iter().any(|e| e.name == entry);
                    assert_eq!(there, advanced || both, "{entry}");
                }
            }
        }
    }
}
