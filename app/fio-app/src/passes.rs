//! The 3D view's scene passes: everything drawn besides the world's
//! surfaces, one feature to a file (`passes/*.rs`).
//!
//! A pass is a [`ScenePass`]. The renderer (`gfx.rs`) owns the list
//! ([`all`]); each frame it
//!
//! 1. hands every pass the scene to take what changed from ([`ScenePass::sync`]);
//!    a pass uploads only what moved, so an idle frame uploads nothing;
//! 2. folds every pass's [`ScenePass::key`] into the 3D view's redraw key:
//!    a view is drawn again only when something it shows changed;
//! 3. for a view it draws, asks every pass what it reads from the frame
//!    drawn so far ([`ScenePass::reads`]) and plans the view's pass from
//!    that ([`Plan`]), then lets each pass render offscreen first
//!    ([`ScenePass::prepare`]: shadow maps, portal views, the fog's bake);
//! 4. calls [`ScenePass::draw`] at each [`Stage`] of the view's pass, in
//!    Python's draw order (`renderer/forward/renderer.py::render_scene`;
//!    Advanced's is the same outline), passes of one stage in list order.
//!
//! # Reading the frame drawn so far
//!
//! One mechanism serves every pass that reads what is already drawn (heat
//! haze, decals and soft particles, water, glass, fog volumes) and
//! Advanced's own resolve (occlusion, reflections). Before a stage a pass
//! may ask ([`Read`], several flags at once) for
//!
//! * `colour`: a copy of the colour drawn so far (`_capture_glass_scene`);
//! * `depth`: the opaque scene's depth (`_capture_scene_depth`);
//! * `hook`: its [`ScenePass::hook`], run outside the view's pass, before
//!   the stage, with the depth readable and the view's colour as target.
//!
//! The renderer merges every request of the frame into a [`Plan`]: the
//! stages before which the view's pass is ended (a *split*) and begun again
//! with colour and depth loaded, and at each split the hooks (Advanced's
//! resolve first), then at most one colour copy. A colour copy is made
//! only where the copy held is stale (something drew since it was taken,
//! or a hook ran); one split serves every later depth read. A frame that
//! reads nothing is one pass, its depth never stored, nothing copied.
//!
//! The depth is not copied at all. Nothing draws depth after
//! [`Stage::Opaque`] (every later pipeline tests depth without writing
//! it), so from the first split on the view's pass holds its depth
//! read-only and the same texture is bound for sampling. **A pass drawing
//! after `Opaque` must not write depth** (`Build::depth(false)`).
//!
//! With the console's `antialiasing 2`, 4 or 8 the stages up to `Sky` (and
//! [`ScenePass::draw_surfaces`]) are drawn at that many samples a pixel
//! ([`View::samples`], `multisample.rs`), resolved before `Decals`. Nothing
//! may be read before `Decals`, and a pass drawing that early holds its
//! pipelines as [`Sampled`](crate::multisample::Sampled).
//!
//! Every pass reads the frame through the view's group 2, the lights'
//! group, whose layout holds the frame's bindings beside the lights (the
//! prelude declares them):
//!
//! ```wgsl
//! @group(2) @binding(5) var frame_colour: texture_2d<f32>;   // the copy
//! @group(2) @binding(6) var frame_depth: texture_depth_2d;   // textureLoad
//! @group(2) @binding(7) var frame_samp: sampler;             // linear, clamped
//! ```
//!
//! Until the first split those hold 1x1 stand-ins (the depth is being
//! written then); from it on, the view's copy and its depth. A pass's own
//! group 3 holds only its own data, so nothing of a pass is made again
//! when the copy is. `frame_colour` is Classic's display colour or
//! Advanced's HDR light, as the view's target holds it; it is only
//! meaningful for a pass that asked for `colour` at or before the stage it
//! reads it at, `frame_depth` for one that asked for `depth` (or a hook).
//!
//! Both renderers draw through the same passes and the same plan: a pass
//! draws Classic into the scene target and Advanced into the HDR target
//! (`View::hd`). A pass is made for Classic, and told to make what Advanced
//! draws with when Advanced is picked ([`ScenePass::advanced`], [`Both`]);
//! its data is one, whoever draws it.

use fio_app::brush_shapes::Display;
use fio_app::scene::Scene;

use crate::gfx::Camera;

mod aids;
pub mod atmosphere;
mod collision;
mod debug_draw;
mod effects;
mod fog_volumes;
mod glass;
mod models;
mod placed_decals;
pub mod shadows;
mod shapes;
mod sky;
mod sprites;
pub mod sun_map;
mod terrain;
mod water;

/// Something made once for each renderer: Classic's from the start,
/// Advanced's only while Advanced is there (advanced.rs).
pub struct Both<T> {
    classic: T,
    advanced: Option<T>,
}

impl<T> Both<T> {
    pub fn new(classic: T) -> Both<T> {
        Both {
            classic,
            advanced: None,
        }
    }

    /// What `f` makes of each there is.
    pub fn map<U>(&self, f: impl Fn(&T) -> U) -> Both<U> {
        Both {
            classic: f(&self.classic),
            advanced: self.advanced.as_ref().map(f),
        }
    }

    pub fn set_advanced(&mut self, made: Option<T>) {
        self.advanced = made;
    }

    pub fn advanced_mut(&mut self) -> Option<&mut T> {
        self.advanced.as_mut()
    }

    /// Each there is.
    pub fn all_mut(&mut self) -> impl Iterator<Item = &mut T> {
        std::iter::once(&mut self.classic).chain(&mut self.advanced)
    }

    pub fn classic_mut(&mut self) -> &mut T {
        &mut self.classic
    }

    /// Advanced's (`hd`), or Classic's.
    pub fn of(&self, hd: bool) -> &T {
        match hd {
            true => (self.advanced.as_ref()).expect("full lighting draws only once it is made"),
            false => &self.classic,
        }
    }
}

/// `wgsl` as one of the two is given it: whole for Advanced; for Classic
/// without Advanced's own, which is the entry points with `_hd` in their
/// names and the lines from `//#advanced` to the next `//#both`.
pub fn wgsl_for(advanced: bool, wgsl: &str) -> String {
    if advanced {
        return wgsl.to_owned();
    }
    let own_entry = |line: &str| {
        let of = |stage: &str| line.strip_prefix(stage)?.split_once('(');
        let entry = of("@fragment fn ").or_else(|| of("@vertex fn "));
        entry.is_some_and(|(name, _)| name.contains("_hd"))
    };
    let (mut marked, mut within) = (false, false);
    let mut out = String::with_capacity(wgsl.len());
    for line in wgsl.lines() {
        match line.trim() {
            "//#advanced" => marked = true,
            "//#both" => marked = false,
            _ if marked => {}
            // To its last line: the `}` alone, or the first if it is all there.
            _ if within => within = line != "}",
            _ if own_entry(line) => within = !line.ends_with('}'),
            _ => {
                out.push_str(line);
                out.push('\n');
            }
        }
    }
    out
}

/// Blending for what shines in no one's eye in Advanced: sprites, and the
/// editor's lines, icons and tints. Its colour as ever; the frame's alpha
/// (a surface's reflectance, 0 to 1, used up by the resolve) goes below
/// nought as far as it covers, which the bloom leaves out
/// (`hd_post.rs` `enc_bilinear`).
pub const NO_BLOOM: wgpu::BlendState = wgpu::BlendState {
    color: wgpu::BlendState::ALPHA_BLENDING.color,
    alpha: wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::One,
        dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
        operation: wgpu::BlendOperation::ReverseSubtract,
    },
};

/// [`NO_BLOOM`] into Advanced's frame, plain blending into Classic's.
pub fn mark_blend(b: &Build<'_>) -> wgpu::BlendState {
    if b.hd {
        NO_BLOOM
    } else {
        wgpu::BlendState::ALPHA_BLENDING
    }
}

/// What a pass draws back to front, as each view sees it: put in order when a
/// view is made ready, and kept while neither the eye nor the rows moved.
#[derive(Default)]
pub struct Order {
    views: Vec<(OrderOf, Vec<u32>)>,
}

/// The eye, and the version of the rows.
type OrderOf = ([u32; 3], u64);

/// As many views as a frame draws, or thereabouts.
const KEPT_VIEWS: usize = 8;

impl Order {
    /// Order `rows` rows of `version` for the eye at `eye`, the farthest first
    /// (`depth`: how far each is), ties in row order.
    pub fn make(&mut self, eye: [f32; 3], version: u64, rows: usize, depth: impl Fn(usize) -> f64) {
        let of = (eye.map(f32::to_bits), version);
        self.views.retain(|v| v.0 .1 == version);
        if self.views.iter().any(|v| v.0 == of) {
            return;
        }
        if self.views.len() == KEPT_VIEWS {
            self.views.remove(0);
        }
        let mut order: Vec<(f64, u32)> = (0..rows).map(|i| (depth(i), i as u32)).collect();
        order.sort_by(|a, b| b.0.total_cmp(&a.0));
        self.views
            .push((of, order.into_iter().map(|o| o.1).collect()));
    }

    /// The order made for `eye`.
    pub fn of(&self, eye: [f32; 3], version: u64) -> &[u32] {
        let of = (eye.map(f32::to_bits), version);
        self.views.iter().find(|v| v.0 == of).map_or(&[], |v| &v.1)
    }
}

/// How far `at` is from `eye` across the ground, squared.
pub fn across(at: [f64; 3], eye: [f32; 3]) -> f64 {
    let (dx, dz) = (at[0] - f64::from(eye[0]), at[2] - f64::from(eye[2]));
    dx * dx + dz * dz
}

/// Where in the 3D view's pass a pass draws, in draw order (the order of
/// the variants).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Stage {
    /// After the world's opaque surfaces: terrain, glow brushes, models.
    Opaque,
    /// The sky and backgrounds, behind what the opaque passes left uncovered
    /// (`_draw_background_image(behind=True)`).
    Sky,
    /// On the opaque world, before the sprites: decals.
    Decals,
    /// The Effects drawn over the decals: fire animations, explosions.
    Effects,
    /// Over a copy of the frame so far: heat haze; then the particles.
    Haze,
    /// Blended, before the sprites: trigger volumes and water
    /// (`draw_water_brushes`; sprites go after water).
    Blended,
    /// The sprites, back to front (`draw_sprites`).
    Sprites,
    /// After the sprites: glass, fog volumes.
    Translucent,
    /// Over everything, after the GUI screens: editor overlays.
    Overlay,
}

impl Stage {
    /// Every stage, in draw order.
    pub const ALL: [Stage; 9] = [
        Stage::Opaque,
        Stage::Sky,
        Stage::Decals,
        Stage::Effects,
        Stage::Haze,
        Stage::Blended,
        Stage::Sprites,
        Stage::Translucent,
        Stage::Overlay,
    ];
}

/// What a pass reads from the frame drawn so far, before one stage (see
/// the module's doc). Requests combine with `|`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Read {
    /// A copy of the colour drawn so far (`frame_colour`).
    pub colour: bool,
    /// The opaque depth (`frame_depth`).
    pub depth: bool,
    /// Its [`ScenePass::hook`], outside the view's pass.
    pub hook: bool,
}

impl Read {
    pub const COLOUR: Read = Read {
        colour: true,
        depth: false,
        hook: false,
    };
    pub const DEPTH: Read = Read {
        colour: false,
        depth: true,
        hook: false,
    };
    pub const HOOK: Read = Read {
        colour: false,
        depth: false,
        hook: true,
    };

    pub fn any(self) -> bool {
        self.colour || self.depth || self.hook
    }
}

impl std::ops::BitOr for Read {
    type Output = Read;
    fn bitor(self, o: Read) -> Read {
        Read {
            colour: self.colour || o.colour,
            depth: self.depth || o.depth,
            hook: self.hook || o.hook,
        }
    }
}

/// A frame's reads: one [`Read`] a stage ([`ScenePass::reads`] adds its own).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Reads([Read; Stage::ALL.len()]);

impl Reads {
    /// Ask for `r` before `stage`.
    pub fn before(&mut self, stage: Stage, r: Read) {
        let at = &mut self.0[stage as usize];
        *at = *at | r;
    }

    pub fn at(&self, stage: Stage) -> Read {
        self.0[stage as usize]
    }
}

/// What the renderer does where it ends the view's pass before a stage.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Split {
    /// Run the hooks asked for here (Advanced's resolve first).
    pub hooks: bool,
    /// Then copy the colour drawn so far (the copy held is stale).
    pub copy_colour: bool,
}

/// Where a frame's view pass is split, from its [`Reads`]: as few splits
/// and copies as give every reader what it asked for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Plan([Option<Split>; Stage::ALL.len()]);

impl Plan {
    /// The plan for `reads`; `draws(stage)` says whether anything may draw
    /// colour at that stage (a copy taken before it is stale after it).
    pub fn new(reads: &Reads, draws: impl Fn(Stage) -> bool) -> Plan {
        let mut plan = Plan::default();
        // Whether the view's pass has been split (its depth readable from
        // then on), and whether the colour copy holds the frame as it is.
        let mut split = false;
        let mut fresh = false;
        for st in Stage::ALL {
            let r = reads.at(st);
            debug_assert!(
                st != Stage::Opaque || !r.any(),
                "nothing is read before the opaque passes"
            );
            if r.hook || (r.colour && !fresh) || (r.depth && !split) {
                // A hook may draw over the colour (the fog) or move it to
                // another target (Advanced's resolve): a copy after it is new.
                let copy_colour = r.colour && (r.hook || !fresh);
                plan.0[st as usize] = Some(Split {
                    hooks: r.hook,
                    copy_colour,
                });
                split = true;
                fresh = copy_colour || (fresh && !r.hook);
            }
            if draws(st) {
                fresh = false;
            }
        }
        plan
    }

    /// The split before `stage`, if there is one.
    pub fn at(&self, stage: Stage) -> Option<Split> {
        self.0[stage as usize]
    }

    /// Whether the view's pass is split at all (its depth is then kept and
    /// read).
    pub fn splits(&self) -> bool {
        self.0.iter().any(Option::is_some)
    }

    /// The splits and the colour copies it makes.
    pub fn counts(&self) -> (u32, u32) {
        let splits = self.0.iter().flatten().count() as u32;
        let copies = self.0.iter().flatten().filter(|s| s.copy_colour).count() as u32;
        (splits, copies)
    }
}

/// What a pass builds its pipelines from: Classic's at start, Advanced's when
/// it is picked.
#[allow(dead_code)] // `queue`: for passes that upload at start (models, sky images).
pub struct Build<'a> {
    pub device: &'a crate::later::Device,
    pub queue: &'a crate::uploads::Queue,
    /// The 3D view's bind group layouts: 0 the view's uniform (`U`), 1 the
    /// brush texture array (`texel`), 2 the lights and their grid, with
    /// Advanced's environment in its own.
    pub groups: [&'a wgpu::BindGroupLayout; 3],
    /// The renderer's 3D WGSL (`U`, `texel`, fog; Advanced's with
    /// `fio_light` and the rest of its own): a pass's module is this plus
    /// its own entry points.
    pub prelude: &'a str,
    /// Whether these are Advanced's.
    pub hd: bool,
    /// The target's format, and the depth buffer's.
    pub format: wgpu::TextureFormat,
    pub depth_format: wgpu::TextureFormat,
    /// What Classic makes do with on this card (Advanced asks for all).
    pub card: fio_app::card::Fits,
}

impl Build<'_> {
    /// Classic's entry point `name`, or Advanced's of the same.
    pub fn fs(&self, name: &str) -> String {
        name.to_owned() + if self.hd { "_hd" } else { "" }
    }

    /// The pass's shader module: the prelude and `wgsl` ([`wgsl_for`]).
    pub fn module(&self, label: &'static str, wgsl: &str) -> crate::later::ShaderModule {
        let wgsl = format!("{}\n{}", self.prelude, wgsl_for(self.hd, wgsl));
        self.device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(wgsl.into()),
            })
    }

    /// The same shader again, for a [`Sampled`](crate::multisample::Sampled).
    pub fn again(
        &self,
        label: &'static str,
        wgsl: fn() -> String,
    ) -> impl Fn(u32) -> crate::later::ShaderModule {
        let device = wgpu::Device::clone(self.device);
        let (subgroups, hd) = (self.subgroups(), self.hd);
        let rows = crate::gfx::light_rows(&device);
        move |_| {
            let prelude = crate::gfx::shader_3d(subgroups, hd, true, rows);
            let wgsl = format!("{prelude}\n{}", wgsl_for(hd, &wgsl()));
            crate::later::Device::new(&device).create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(wgsl.into()),
            })
        }
    }

    /// Whether its shaders walk their lights once a subgroup.
    pub fn subgroups(&self) -> bool {
        self.prelude.contains("subgroupOr(")
    }

    /// A pipeline layout of the view's three groups and the pass's own.
    pub fn layout(&self, label: &str, own: &[&wgpu::BindGroupLayout]) -> wgpu::PipelineLayout {
        let mut groups: Vec<Option<&wgpu::BindGroupLayout>> =
            self.groups.iter().map(|g| Some(*g)).collect();
        groups.extend(own.iter().map(|g| Some(*g)));
        self.device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: &groups,
                immediate_size: 0,
            })
    }

    /// The depth state of an opaque pass (tests and writes) or a blended one
    /// (tests only).
    pub fn depth(&self, write: bool) -> wgpu::DepthStencilState {
        wgpu::DepthStencilState {
            format: self.depth_format,
            depth_write_enabled: Some(write),
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: Default::default(),
            bias: Default::default(),
        }
    }
}

/// What a pass takes its data from each frame.
pub struct Sync<'a> {
    pub device: &'a wgpu::Device,
    pub queue: &'a crate::uploads::Queue,
    pub scene: &'a mut Scene,
    /// Advanced's material maps, while there is Advanced.
    pub materials: Option<&'a crate::hd_material_gpu::HdMaterials>,
    /// Whether Advanced draws.
    pub advanced: bool,
    /// The reflection probes and their pictures.
    pub probes: &'a crate::probe_gfx::Probes,
    /// The clouds' noise (one texel until a map has clouds).
    pub clouds: &'a wgpu::TextureView,
    /// Bytes uploaded this frame (the status bar's count): add yours.
    pub uploaded: usize,
}

/// The four sides of what a view sees.
#[derive(Clone, Copy, PartialEq)]
pub struct Sides([[f32; 4]; 4]);

impl Sides {
    /// Of the view-projection matrix `vp`.
    pub fn of(vp: &[f32; 16]) -> Sides {
        let [a, b, c, d, ..] = fio_app::cull::planes_of(vp);
        Sides([a, b, c, d])
    }

    /// Whether anything in the box may show, before the eye or behind it
    /// (never no where something does).
    pub fn see(&self, lo: [f32; 3], hi: [f32; 3]) -> bool {
        self.0.iter().all(|p| {
            let far = |k: usize| p[k] * if p[k] >= 0.0 { hi[k] } else { lo[k] };
            let len = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
            far(0) + far(1) + far(2) + p[3] >= -0.01 * len - 1e-4 * p[3].abs()
        })
    }

    /// [`Sides::see`] of a ball (centre, radius), for a loop over many.
    pub fn see_ball(&self) -> impl Fn(&[f32; 4]) -> bool + use<> {
        // To the unit length, with the slack in.
        let sides = self.0.map(|p| {
            let len = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
            let slack = 0.01 * len + 1e-4 * p[3].abs();
            [p[0], p[1], p[2], p[3] + slack].map(|v| v / len.max(1e-12))
        });
        move |b| {
            sides
                .iter()
                .all(|p| p[0] * b[0] + p[1] * b[1] + p[2] * b[2] + p[3] >= -b[3])
        }
    }
}

/// One view a pass draws into.
#[allow(dead_code)] // `groups`: for the offscreen passes (shadows, portals).
pub struct View<'a> {
    /// View > Display's mode.
    pub display: Display,
    /// Advanced (the HDR target) or Classic (the scene target).
    pub hd: bool,
    /// Advanced's own sun shines on it: the lamps that stand in for the sun
    /// ("Follows the sun") do not.
    pub own_sun: bool,
    pub cam: &'a Camera,
    /// The view is a mirror's or a portal's picture: which list of
    /// `Sprites::mirrored` (the mirrors' `nodes`, then `portal_views`).
    pub seen_from: Option<usize>,
    /// The view is a reflection probe's: as in Play, of what stands still
    /// (no monster, effect or billboard).
    pub probe: bool,
    pub sides: Sides,
    pub probes: &'a crate::probe_gfx::Probes,
    /// The target's size in pixels.
    pub size: [u32; 2],
    /// How many samples a pixel the stages up to [`Stage::Sky`] are drawn
    /// with (multisample.rs); the later ones always with 1.
    pub samples: u32,
    /// The projection's far plane (the view distance).
    pub far: f32,
    /// The view's bind groups 0..2 (as [`Build::groups`]); group 2 with
    /// the frame's copy and depth when the frame is split (see the
    /// module's doc), as a hook binds it.
    pub groups: [&'a wgpu::BindGroup; 3],
    /// For a pass's own per-view targets and uniforms (made and written
    /// in `prepare`).
    pub device: &'a wgpu::Device,
    pub queue: &'a crate::uploads::Queue,
}

/// A model in a lamp's reach: what it is and how it stands (what its shadow
/// is drawn from), and where the model pass has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct LampCaster {
    pub model: u32,
    /// Its ball in the world: centre and radius, as bits.
    pub place: [u32; 4],
    pub turn: u32,
    pub run: u32,
    pub instance: u32,
    /// It has moved before: in no lamp's standing map (shadows.rs, `Still`).
    pub restless: bool,
}

impl LampCaster {
    /// What its shadow is drawn from.
    pub fn shape(&self) -> (u32, [u32; 4], u32) {
        (self.model, self.place, self.turn)
    }

    /// The box about its ball.
    pub fn bounds(&self) -> ([f32; 3], [f32; 3]) {
        let [x, y, z, r] = self.place.map(f32::from_bits);
        ([x - r, y - r, z - r], [x + r, y + r, z + r])
    }
}

/// Which of a pass's casters go into the sun's map ([`ScenePass::draw_sun_casters`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SunCasters {
    All,
    /// Those of the standing map.
    Standing,
    /// Those that have moved, or came after the standing map was drawn.
    Moving,
}

/// One feature of the 3D view.
pub trait ScenePass: Send {
    /// For the profiler and logs.
    fn name(&self) -> &'static str;

    /// Make what it draws with in Advanced (`b` is Advanced's), or with None
    /// let it go. Classic's is not touched.
    fn advanced(&mut self, b: Option<&Build<'_>>);

    /// Take what changed from the scene and upload it. Called every frame:
    /// compare versions, and do nothing when nothing moved.
    fn sync(&mut self, s: &mut Sync<'_>);

    /// What this pass's pixels depend on beyond the camera, the target and
    /// the scene's lights and look (already in the view's key): a version
    /// that moves whenever what it draws changes.
    fn key(&self) -> u64;

    /// Whether it draws in this display mode (Wireframe leaves out what is
    /// seen through, Solid Lit what is painted on).
    fn shown(&self, _display: Display) -> bool {
        true
    }

    /// Whether it draws in a reflection probe's view.
    fn in_probes(&self) -> bool {
        true
    }

    /// Offscreen work before the view's pass, for a view that is drawn.
    fn prepare(&mut self, _enc: &mut wgpu::CommandEncoder, _view: &View<'_>) {}

    /// The stages it draws at.
    fn stages(&self) -> &'static [Stage];

    /// Let go of the pipelines made for `View::samples` above 1: another
    /// count, or none, was chosen. For a pass drawing up to [`Stage::Sky`].
    fn free_samples(&mut self) {}

    /// Draw at `stage`. Groups 0..2 are bound when it is called; a pass
    /// that binds its own groups from 3 up leaves 0..2 as they are.
    fn draw(&self, stage: Stage, pass: &mut wgpu::RenderPass<'_>, view: &View<'_>);

    /// Whether, after [`Stage::Translucent`], something it blended there
    /// hides what comes later (the GUI screens) and is to be put in the
    /// depth: a pass of its own, so only when there is any.
    fn covers(&self, _view: &View<'_>) -> bool {
        false
    }

    /// Draw that depth (no colour).
    fn draw_covers(&self, _pass: &mut wgpu::RenderPass<'_>, _view: &View<'_>) {}

    /// Advanced only: draw opaque surfaces in the world's own pass
    /// ("hd opaque", Python's `_env_phase` 1), whose second target is the
    /// surfaces' data (`hd_post::DATA_FORMAT`: normal, sky light,
    /// roughness) that the resolve's reflections read. For a pass whose
    /// opaque rows are surface programs in Python (`fioShade`), which
    /// then leaves them out of its `Stage::Opaque` draw. Groups 0..2 are
    /// bound; nothing, the default.
    fn draw_surfaces(&self, _pass: &mut wgpu::RenderPass<'_>, _view: &View<'_>) {}

    /// Advanced's sun map (sun_map.rs): draw the meshes that cast the
    /// sun's shadow, vertex buffer 0 a model's vertices
    /// (`model_obj::ModelVertex`), 1 its instances (`models::ModelInstance`);
    /// the pipeline and group 0 are bound. Nothing, the default.
    /// `which` of them: all, or those of the standing map, or the others
    /// ([`ScenePass::sun_settle`]).
    fn draw_sun_casters(&self, _pass: &mut wgpu::RenderPass<'_>, _texel: f32, _which: SunCasters) {}

    /// Whether some of what `draw_sun_casters` draws has moved before (it is
    /// in no standing map), and whether what it draws as standing is where
    /// the standing map has it.
    fn sun_restless(&self) -> (bool, bool) {
        (false, true)
    }

    /// The sun's standing map is drawn again (`standing`): what has not
    /// moved is of it from now on. Or the sun has no standing map: nothing is.
    fn sun_settle(&mut self, _standing: bool) {}

    /// How many objects `draw_sun_casters` draws.
    fn sun_casters(&self) -> usize {
        0
    }

    /// Moves when what `draw_sun_casters` draws may have.
    fn sun_casters_key(&self) -> u64 {
        0
    }

    /// Whether any of it that moved since the key was `since` shows in the
    /// sun's map drawn with the matrix `frame`.
    fn sun_casters_moved(&self, _since: u64, _frame: &[f32; 16]) -> bool {
        false
    }

    /// The lamps' shadow maps (shadows.rs): moves when a model that casts
    /// came, went, moved or turned.
    fn lamp_casters_key(&self) -> u64 {
        0
    }

    /// Whether any did since the key was `since` in the reach `far` of a
    /// lamp at `at`.
    fn lamp_casters_moved(&self, _since: u64, _at: [f32; 3], _far: f32) -> bool {
        false
    }

    /// The models that cast in the light of a lamp at `at` reaching `far`,
    /// in a map where a texel is `texel` wide a unit away: one that is
    /// smaller than a texel there is left out.
    fn lamp_casters(&self, _at: [f32; 3], _far: f32, _texel: f32, _out: &mut Vec<LampCaster>) {}

    /// Draw those of `lamp_casters`, the vertex buffers as for the sun's map;
    /// the pipeline and group 0 are bound.
    fn draw_lamp_casters(
        &self,
        _pass: &mut wgpu::RenderPass<'_>,
        _casters: &[LampCaster],
        _lamp: [f32; 3],
    ) {
    }

    /// What it reads from the frame drawn so far, this frame, before
    /// which stages (`r.before(stage, Read::...)`; see the module's doc).
    /// Asked once a drawn view, before `prepare`; nothing, the default. A
    /// split or a copy is the whole frame's: what `sides` do not see at all
    /// is not worth one.
    fn reads(&self, _r: &mut Reads, _sides: &Sides) {}

    /// Work outside the view's pass, before `stage` (where [`reads`] asked
    /// for a hook), with the depth drawn so far readable through
    /// `view.groups[2]`; `colour` is the view's target (Advanced's HDR
    /// one, before tone mapping). Its own render passes, so it may draw
    /// over `colour`.
    ///
    /// [`reads`]: ScenePass::reads
    fn hook(
        &self,
        _stage: Stage,
        _enc: &mut wgpu::CommandEncoder,
        _view: &View<'_>,
        _colour: &wgpu::TextureView,
    ) {
    }
}

/// The map's sky panorama as the sky pass holds it, for the passes that
/// reflect it (water: `_background_panorama_texture`). Written by the sky
/// pass's sync, which runs before theirs.
#[derive(Default)]
pub struct SkyShare {
    /// The equirectangular picture (repeat across, clamped at the poles).
    pub pano: Option<wgpu::TextureView>,
    /// Moves when `pano` does.
    pub version: u64,
}

/// The Effects' animations as the effects pass holds them (one texture
/// array of frames each, in `fio_app::effects` `anims` order), for the
/// water's reflections of them (`water.frag` `reflectEffects`). Written by
/// the effects pass's sync, which runs before the water's.
#[derive(Default)]
pub struct EffectShare {
    pub anims: Vec<wgpu::TextureView>,
}

/// How near the sprites are, for the fog volumes: they write no depth of
/// their own, so fog behind a monster would be laid over it. The fog's sync
/// says where fog is; the sprites' `prepare`, which runs before the fog's,
/// draws them into `depth` for a view that looks there.
#[derive(Default)]
pub struct NearShare {
    /// The box round every fog volume; None: there is none.
    pub fog: Option<([f32; 3], [f32; 3])>,
    /// At least as large as every view that asked; its size.
    pub depth: Option<(wgpu::TextureView, [u32; 2])>,
    /// Moves when `depth` is made again; 0: never was.
    pub made: u64,
    /// It holds the view being made ready.
    pub drawn: bool,
}

/// Every pass, in draw order within each stage. A new feature adds its
/// constructor here. (`b` is Classic's. What the card has too few textures
/// for is left out: `card::Classic`.)
pub fn all(b: &Build<'_>) -> Vec<Box<dyn ScenePass>> {
    let sky = std::sync::Arc::new(std::sync::Mutex::new(SkyShare::default()));
    let fx = std::sync::Arc::new(std::sync::Mutex::new(EffectShare::default()));
    let near = std::sync::Arc::new(std::sync::Mutex::new(NearShare::default()));
    let mut all: Vec<Box<dyn ScenePass>> = Vec::new();
    all.push(Box::new(terrain::Terrain::new(b)));
    all.push(Box::new(models::Models::new(b)));
    all.push(Box::new(placed_decals::PlacedDecals::new(b)));
    if b.card.effects {
        all.push(Box::new(effects::Effects::new(b, fx.clone())));
    }
    all.push(Box::new(sprites::Sprites::new(b, near.clone())));
    all.push(Box::new(sky::Sky::new(b, sky.clone())));
    all.push(Box::new(atmosphere::Atmo::default()));
    all.push(Box::new(shapes::Wire::new(b)));
    // The volumes of one stage before the water, as Python draws them.
    all.push(Box::new(shapes::Tools::new(b)));
    all.push(Box::new(water::Water::new(b, sky, fx)));
    all.push(Box::new(glass::Glass::new(b)));
    if b.card.fog {
        all.push(Box::new(fog_volumes::FogVolumes::new(b, near)));
    }
    all.push(Box::new(aids::Aids::new(b)));
    all.push(Box::new(collision::Collision::new(b)));
    all.push(Box::new(debug_draw::DebugDraw::new(b)));
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan(reads: &[(Stage, Read)], drawn: &[Stage]) -> Plan {
        let mut r = Reads::default();
        for &(st, read) in reads {
            r.before(st, read);
        }
        Plan::new(&r, |st| drawn.contains(&st))
    }

    const EVERY: [Stage; 9] = Stage::ALL;

    #[test]
    fn nothing_read_is_one_pass() {
        let p = plan(&[], &EVERY);
        assert!(!p.splits());
        assert_eq!(p.counts(), (0, 0));
    }

    #[test]
    fn one_split_serves_every_depth_read() {
        // Decals, the fog, water's depth: the first split makes the depth
        // readable for the rest of the frame.
        let p = plan(
            &[
                (Stage::Decals, Read::DEPTH),
                (Stage::Blended, Read::DEPTH),
                (Stage::Translucent, Read::DEPTH),
            ],
            &EVERY,
        );
        assert_eq!(
            p.at(Stage::Decals),
            Some(Split {
                hooks: false,
                copy_colour: false
            })
        );
        assert_eq!(p.counts(), (1, 0));
    }

    #[test]
    fn a_copy_is_made_again_only_when_stale() {
        // The haze, water and glass, with every stage drawing: a copy each.
        let all = [
            (Stage::Decals, Read::DEPTH),
            (Stage::Haze, Read::COLOUR),
            (Stage::Blended, Read::COLOUR | Read::DEPTH),
            (Stage::Translucent, Read::COLOUR),
        ];
        assert_eq!(plan(&all, &EVERY).counts(), (4, 3));
        // Nothing drawn at Haze or Blended or Sprites: the haze's copy
        // serves the water and the glass too.
        let p = plan(
            &all,
            &[
                Stage::Opaque,
                Stage::Sky,
                Stage::Decals,
                Stage::Effects,
                Stage::Overlay,
            ],
        );
        assert_eq!(p.counts(), (2, 1));
        assert_eq!(
            p.at(Stage::Haze),
            Some(Split {
                hooks: false,
                copy_colour: true
            })
        );
        assert_eq!(p.at(Stage::Blended), None);
        // Two readers at one stage share one copy.
        assert_eq!(
            plan(
                &[
                    (Stage::Blended, Read::COLOUR),
                    (Stage::Blended, Read::COLOUR | Read::DEPTH)
                ],
                &EVERY
            )
            .counts(),
            (1, 1)
        );
    }

    #[test]
    fn hooks_split_and_stale_the_copy() {
        // A hook always splits; a copy asked with it is taken after it.
        let p = plan(&[(Stage::Effects, Read::DEPTH | Read::HOOK)], &EVERY);
        assert_eq!(
            p.at(Stage::Effects),
            Some(Split {
                hooks: true,
                copy_colour: false
            })
        );
        let p = plan(
            &[
                (Stage::Haze, Read::COLOUR),
                (Stage::Blended, Read::HOOK | Read::COLOUR),
            ],
            &[],
        );
        assert_eq!(
            p.at(Stage::Blended),
            Some(Split {
                hooks: true,
                copy_colour: true
            })
        );
        // A copy before a hook is stale after it, even with nothing drawn.
        let p = plan(
            &[
                (Stage::Decals, Read::HOOK),
                (Stage::Effects, Read::COLOUR),
                (Stage::Haze, Read::HOOK),
                (Stage::Blended, Read::COLOUR),
            ],
            &[],
        );
        assert_eq!(p.counts(), (4, 2));
    }

    /// What is beside the view or behind the eye is not seen; what is in it,
    /// about the eye or past every side is.
    #[test]
    fn sides_see_what_may_show() {
        let cam = Camera {
            pos: [100.0, 50.0, 0.0],
            yaw: 0.0,
            pitch: 0.0,
            fov_y: 90.0,
            near: 0.1,
            view: None,
            clip: None,
        };
        let sides = Sides::of(&cam.view_proj(1.5, 1000.0));
        let see = |c: [f32; 3], h: f32| sides.see(c.map(|v| v - h), c.map(|v| v + h));
        assert!(see([300.0, 50.0, 0.0], 10.0) && see([100.0, 50.0, 0.0], 10.0));
        assert!(see([300.0, 50.0, 320.0], 40.0), "over the edge");
        assert!(see([0.0, 0.0, 0.0], 5000.0), "all about");
        assert!(!see([-200.0, 50.0, 0.0], 10.0), "behind");
        assert!(!see([300.0, 50.0, 500.0], 40.0) && !see([300.0, 500.0, 0.0], 40.0));
        // A ball: the same, and yes wherever a point of it is on the screen.
        let ball = sides.see_ball();
        let see = |[x, y, z]: [f32; 3], r: f32| ball(&[x, y, z, r]);
        assert!(see([300.0, 50.0, 0.0], 10.0) && see([100.0, 50.0, 0.0], 10.0));
        assert!(see([0.0, 0.0, 0.0], 5000.0), "all about");
        assert!(!see([-200.0, 50.0, 0.0], 10.0), "behind");
        assert!(!see([300.0, 50.0, 500.0], 40.0) && !see([300.0, 500.0, 0.0], 40.0));
        let vp = cam.view_proj(1.5, 1000.0);
        let on_screen = |p: [f32; 3]| {
            let at = |r: usize| vp[r] * p[0] + vp[4 + r] * p[1] + vp[8 + r] * p[2] + vp[12 + r];
            at(3) > 0.0 && at(0).abs() <= at(3) && at(1).abs() <= at(3)
        };
        let (mut shown, mut left) = (0, 0);
        for i in 0..40_000u32 {
            // Points all about, each on the rim of a ball.
            let part = |k: u32| (i.wrapping_mul(k) >> 7) as f32 / (1u32 << 25) as f32 * 2.0 - 1.0;
            let p = [
                part(2_654_435_769),
                part(1_103_515_245),
                part(3_266_489_917),
            ];
            let p = [100.0 + p[0] * 900.0, 50.0 + p[1] * 900.0, p[2] * 900.0];
            let r = 5.0 + (i % 60) as f32;
            let to = [part(668_265_263), part(374_761_393), part(2_246_822_519)];
            let len = to.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-3);
            let c = [0, 1, 2].map(|k| p[k] + to[k] / len * r);
            if on_screen(p) {
                shown += 1;
                assert!(see(c, r), "{p:?} shows, of the ball at {c:?}, {r}");
            }
            left += u32::from(!see(c, r));
        }
        assert!(
            shown > 2_000 && left > 20_000,
            "{shown} shown, {left} left out"
        );
    }

    /// Classic's WGSL is without Advanced's entry points and marked lines.
    #[test]
    fn classic_is_given_nothing_of_advanced() {
        let wgsl = "fn a() {}\n@fragment fn b_fs() -> f32 {\n    x\n}\n@fragment fn b_fs_hd() -> f32 {\n    if (p) { y }\n    y\n}\n\
                    @fragment fn c_hd_blend() { z }\n//#advanced\nvar sun: f32;\n//#both\nfn d() {}\n";
        assert_eq!(wgsl_for(true, wgsl), wgsl);
        let classic = "fn a() {}\n@fragment fn b_fs() -> f32 {\n    x\n}\nfn d() {}\n";
        assert_eq!(wgsl_for(false, wgsl), classic);
    }

    #[test]
    fn stages_are_in_draw_order() {
        assert!(Stage::ALL.windows(2).all(|w| w[0] < w[1]));
        assert_eq!(Stage::ALL.len(), Stage::Overlay as usize + 1);
    }
}
