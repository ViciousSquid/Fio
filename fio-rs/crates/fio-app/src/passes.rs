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
//! 3. for a view it draws, lets each pass render offscreen first
//!    ([`ScenePass::prepare`]: shadow maps, portal views);
//! 4. calls [`ScenePass::draw`] at each [`Stage`] of the view's pass, in
//!    Python's draw order (`renderer/forward/renderer.py::render_scene`;
//!    Advanced's is the same outline), passes of one stage in list order;
//! 5. for a pass that reads the depth buffer ([`ScenePass::reads_depth`]:
//!    volumetric fog), ends the view's pass after that stage, lets it work
//!    with the depth readable ([`ScenePass::resolve`]) and resumes the
//!    view's pass with colour and depth loaded. While no pass asks, the
//!    view is one render pass and its depth is never stored or sampled.
//!
//! Both renderers draw through the same passes: a pass draws Classic into
//! the scene target and Advanced into the HDR target (`View::hd`), building
//! one pipeline per target format ([`Build`]).

use fio_app::scene::Scene;

use crate::gfx::Camera;

mod collision;
mod effects;
mod models;
pub mod shadows;
mod glass;
mod sky;
mod sprites;
mod water;
mod volumetric_fog;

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

/// What a pass builds its pipelines from (once, at start).
#[allow(dead_code)] // `queue`: for passes that upload at start (models, sky images).
pub struct Build<'a> {
    pub device: &'a wgpu::Device,
    pub queue: &'a wgpu::Queue,
    /// The 3D view's bind group layouts: 0 the view's uniform (`U`), 1 the
    /// brush texture array (`texel`), 2 the lights and their grid.
    pub groups: [&'a wgpu::BindGroupLayout; 3],
    /// The 3D shader's WGSL (`U`, `texel`, `fio_light`, fog, the HD
    /// helpers): a pass's module is this plus its own entry points.
    pub prelude: &'a str,
    /// Classic's target, Advanced's, and the depth buffer's.
    pub scene_format: wgpu::TextureFormat,
    pub hdr_format: wgpu::TextureFormat,
    pub depth_format: wgpu::TextureFormat,
}

impl Build<'_> {
    /// The pass's shader module: the prelude and `wgsl`.
    pub fn module(&self, label: &str, wgsl: &str) -> wgpu::ShaderModule {
        self.device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some(label),
            source: wgpu::ShaderSource::Wgsl(format!("{}\n{}", self.prelude, wgsl).into()),
        })
    }

    /// A pipeline layout of the view's three groups and the pass's own.
    pub fn layout(&self, label: &str, own: &[&wgpu::BindGroupLayout]) -> wgpu::PipelineLayout {
        let mut groups: Vec<Option<&wgpu::BindGroupLayout>> = self.groups.iter().map(|g| Some(*g)).collect();
        groups.extend(own.iter().map(|g| Some(*g)));
        self.device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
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
    pub queue: &'a wgpu::Queue,
    pub scene: &'a mut Scene,
    /// Bytes uploaded this frame (the status bar's count): add yours.
    pub uploaded: usize,
}

/// What a pass reads back from the view while drawing it ([`ScenePass::copies`]):
/// a copy of the opaque scene's depth (taken after [`Stage::Sky`]; soft
/// edges, decals), and a copy of the frame (taken after [`Stage::Effects`];
/// heat haze). The view's pass is split there only when one is asked for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Copies {
    pub depth: bool,
    pub colour: bool,
}

/// One view a pass draws into.
#[allow(dead_code)] // `groups`: for the offscreen passes (shadows, portals).
pub struct View<'a> {
    /// Advanced (the HDR target) or Classic (the scene target).
    pub hd: bool,
    pub cam: &'a Camera,
    /// The target's size in pixels.
    pub size: [u32; 2],
    /// The projection's far plane (the view distance).
    pub far: f32,
    /// The view's bind groups 0..2 (as [`Build::groups`]).
    pub groups: [&'a wgpu::BindGroup; 3],
    /// The copies ([`Copies`]) of this view, when a pass asked for one
    /// (both are made then), and an id that changes when they are made
    /// again (a bind group holding them is made again then).
    pub depth_copy: Option<&'a wgpu::TextureView>,
    pub colour_copy: Option<&'a wgpu::TextureView>,
    pub copies_id: u64,
    /// For a pass's own per-view targets and uniforms (made and written
    /// in `prepare`).
    pub device: &'a wgpu::Device,
    pub queue: &'a wgpu::Queue,
    /// The view's depth buffer and an id that changes whenever it is made
    /// again, while some pass reads it ([`ScenePass::reads_depth`]);
    /// sampleable as `texture_depth_2d`.
    pub depth: Option<(&'a wgpu::TextureView, u64)>,
}

/// One feature of the 3D view.
pub trait ScenePass: Send {
    /// For the profiler and logs.
    fn name(&self) -> &'static str;

    /// Take what changed from the scene and upload it. Called every frame:
    /// compare versions, and do nothing when nothing moved.
    fn sync(&mut self, s: &mut Sync<'_>);

    /// What this pass's pixels depend on beyond the camera, the target and
    /// the scene's lights and look (already in the view's key): a version
    /// that moves whenever what it draws changes.
    fn key(&self) -> u64;

    /// Offscreen work before the view's pass, for a view that is drawn.
    fn prepare(&mut self, _enc: &mut wgpu::CommandEncoder, _view: &View<'_>) {}

    /// What it reads back from the view as it is drawn now.
    fn copies(&self) -> Copies {
        Copies::default()
    }

    /// The stages it draws at.
    fn stages(&self) -> &'static [Stage];

    /// The stage before which it reads the frame drawn so far (glass, water:
    /// `_capture_glass_scene`), when it has something to draw there. The
    /// view's pass is then broken there and the frame copied
    /// ([`ScenePass::scene_copy`]); no copy is made for a view without one.
    fn reads_scene(&self) -> Option<Stage> {
        None
    }

    /// The copy of the frame a pass that reads it binds: its colour
    /// (Classic's or Advanced's format) and depth, numbered `id` (a new
    /// number when it is made again: another size or renderer). Called
    /// before the view's pass for a view that is drawn.
    fn scene_copy(&mut self, _device: &wgpu::Device, _colour: &wgpu::TextureView, _depth: &wgpu::TextureView, _id: u64) {}

    /// Draw at `stage`. Groups 0..2 are bound when it is called; a pass
    /// that binds its own groups from 3 up leaves 0..2 as they are.
    fn draw(&self, stage: Stage, pass: &mut wgpu::RenderPass<'_>, view: &View<'_>);

    /// The stage after which this pass reads the depth buffer, this frame
    /// (`None`, the default: never). The renderer then splits the view's
    /// pass there (the earliest stage any pass names) and calls
    /// [`ScenePass::resolve`]; `View::depth` is set for `prepare` too.
    fn reads_depth(&self) -> Option<Stage> {
        None
    }

    /// Work outside the view's pass, between the stage [`reads_depth`]
    /// names and the next, with the depth written so far readable
    /// (`view.depth`); `colour` is the view's target (Advanced's HDR one,
    /// before tone mapping). Its own render passes, so it may draw over
    /// `colour`.
    ///
    /// [`reads_depth`]: ScenePass::reads_depth
    fn resolve(&self, _enc: &mut wgpu::CommandEncoder, _view: &View<'_>, _colour: &wgpu::TextureView) {}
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

/// Every pass, in draw order within each stage. A new feature adds its
/// constructor here.
pub fn all(b: &Build<'_>) -> Vec<Box<dyn ScenePass>> {
    let sky = std::sync::Arc::new(std::sync::Mutex::new(SkyShare::default()));
    vec![
        Box::new(models::Models::new(b)),
        Box::new(effects::Effects::new(b)),
        Box::new(sprites::Sprites::new(b)),
        Box::new(sky::Sky::new(b, sky.clone())),
        Box::new(water::Water::new(b, sky)),
        Box::new(glass::Glass::new(b)),
        Box::new(volumetric_fog::VolumetricFog::new(b)),
        Box::new(collision::Collision::new(b)),
    ]
}
