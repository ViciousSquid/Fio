//! Advanced, made when someone picks it and not before (owner: "Make Classic
//! independent. Do not construct the Advanced pipeline unless it is selected
//! and supported. A failure to initialise Advanced should never prevent
//! Classic from starting.").
//!
//! [`Gfx`] is Classic. All that is Advanced's alone is in [`Advanced`], in
//! the `Both`s of the passes, and in the shadow maps' `SunMap`; there is none
//! of it until [`Gfx::set_renderer`] is asked for it on a card that meets its
//! needs (`card::ADVANCED`). Then
//!
//! 1. everything but its pipelines is made at once, and asked whether the
//!    card took it (`later::asked`);
//! 2. its pipelines are made by threads (`later::Device::checked`), while
//!    Classic goes on drawing;
//! 3. when they are all there, Advanced draws ([`Gfx::settle`]). (The
//!    ground's are by far the slowest: a map without any does not wait for
//!    them.)
//!
//! Whatever is refused on the way, Classic goes on, all of Advanced's is let
//! go, and [`Gfx::news`] has the reason for the app to tell. Once it draws,
//! what goes wrong is noted by the card's callbacks ([`Trouble`]), and the app
//! makes the graphics again, with Classic (`App::graphics_again`).
//!
//! Advanced has no lesser forms and nothing in it to fall back on: Classic is
//! what it falls back on.

use super::*;
use fio_app::renderers::Renderer;

/// What there is of Advanced beside the passes' own.
pub struct Advanced {
    /// What its pipelines are made with.
    pub later: crate::later::Device,
    pub(super) pipeline: Sampled,
    pub(super) line_pipe: Option<Sampled>,
    /// Its material maps (normal, height, ORM), the parallax scale and the
    /// LOD bias: the surface pipeline's group 3.
    pub(super) materials: crate::hd_material_gpu::HdMaterials,
    /// Its environment (hd_env.rs).
    pub(super) env: crate::hd_env::HdEnv,
    /// Its finishing passes.
    pub(super) post: crate::hd_post::Post,
    /// Group 2 with its environment.
    pub(super) light_layout: wgpu::BindGroupLayout,
    pub(super) light_bind: wgpu::BindGroup,
    /// Every pipeline is there, the ground's too.
    whole: bool,
    /// The ground's have been asked for.
    ground_asked: bool,
}

/// Its settings, set whether it is there or not.
#[derive(Clone, Copy)]
pub struct Set {
    parallax: f32,
    lod_bias: f32,
    /// Scripted runs: every material map before drawing, every pipeline
    /// before the first frame.
    wait: bool,
}

impl Default for Set {
    fn default() -> Set {
        Set {
            parallax: fio_app::hd_material::PARALLAX_DEFAULT,
            lod_bias: 0.0,
            wait: false,
        }
    }
}

/// A failure asked for, to see that Classic goes on (`FIO_ADVANCED_FAILS`,
/// by these names; the tests).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    Limit,
    Feature,
    Shader,
    Pipeline,
    Memory,
    Lost,
    /// Lost once Advanced is drawing.
    LostLater,
}

impl Fault {
    pub const ALL: [(&'static str, Fault); 7] = [
        ("limit", Fault::Limit),
        ("feature", Fault::Feature),
        ("shader", Fault::Shader),
        ("pipeline", Fault::Pipeline),
        ("memory", Fault::Memory),
        ("lost", Fault::Lost),
        ("lost later", Fault::LostLater),
    ];

    fn asked() -> Option<Fault> {
        let name = std::env::var("FIO_ADVANCED_FAILS").ok()?;
        Self::ALL.iter().find(|(n, _)| *n == name).map(|f| f.1)
    }

    /// Have the card refuse something of the kind.
    fn bring_about(self, b: &crate::passes::Build<'_>) {
        let device: &wgpu::Device = b.device;
        match self {
            // A layout of more textures at once than the device was given.
            Fault::Limit => {
                let n = device.limits().max_sampled_textures_per_shader_stage + 1;
                let entries: Vec<_> = (0..n)
                    .map(|binding| wgpu::BindGroupLayoutEntry {
                        binding,
                        ..crate::passes::sun_map::layout_entry()
                    })
                    .collect();
                let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                    label: Some("too many"),
                    entries: &entries,
                });
                let _ = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some("too many"),
                    bind_group_layouts: &[Some(&layout)],
                    immediate_size: 0,
                });
            }
            // A picture of a kind that is a feature no device here is given.
            Fault::Feature => {
                make_tex(
                    device,
                    4,
                    4,
                    wgpu::TextureFormat::Bc1RgbaUnorm,
                    wgpu::TextureUsages::TEXTURE_BINDING,
                );
            }
            Fault::Shader | Fault::Pipeline => {
                let wgsl = match self {
                    Fault::Shader => "@fragment fn grid_fs_hd() { this is no shader }",
                    _ => "@fragment fn another() {}",
                };
                let module = b.module("refused", wgsl);
                let own = b.layout("refused", &[]);
                b.device
                    .create_render_pipeline(&crate::later::RenderPipelineDescriptor {
                        label: Some("refused"),
                        layout: Some(&own),
                        vertex: crate::later::VertexState {
                            module: &module,
                            entry_point: Some("vs_hd"),
                            compilation_options: (),
                            buffers: &[],
                        },
                        fragment: None,
                        primitive: Default::default(),
                        depth_stencil: Some(b.depth(false)),
                        multisample: Default::default(),
                        multiview_mask: None,
                        cache: None,
                    });
            }
            // As much as may be asked for, till there is no more.
            Fault::Memory => {
                let l = device.limits();
                let side = l.max_texture_dimension_2d;
                let mut held = Vec::new();
                for _ in 0..4096 {
                    let scope = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
                    held.push(device.create_texture(&wgpu::TextureDescriptor {
                        label: Some("all of it"),
                        size: wgpu::Extent3d {
                            width: side,
                            height: side,
                            depth_or_array_layers: l.max_texture_array_layers,
                        },
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format: HDR_FORMAT,
                        usage: wgpu::TextureUsages::TEXTURE_BINDING,
                        view_formats: &[],
                    }));
                    if pollster::block_on(scope.pop()).is_some() {
                        break;
                    }
                }
                // (The same again, for who made Advanced to hear of.)
                let last = held.last().map(|t| t.size());
                if let Some(size) = last {
                    let _ = device.create_texture(&wgpu::TextureDescriptor {
                        label: Some("one more"),
                        size,
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format: HDR_FORMAT,
                        usage: wgpu::TextureUsages::TEXTURE_BINDING,
                        view_formats: &[],
                    });
                }
            }
            Fault::Lost => device.destroy(),
            Fault::LostLater => {}
        }
    }
}

/// The ground's pipelines (passes/terrain.rs), by name.
fn ground(name: &str) -> bool {
    let name = name.strip_suffix("_hd").unwrap_or(name);
    crate::gfx_start::TERRAIN.contains(&name)
}

impl Gfx {
    /// Draw the 3D view with `r`: Classic from the next frame on; Advanced
    /// too if it is made, else once it is. ([`Gfx::renderer`]: what draws
    /// now.)
    pub fn set_renderer(&mut self, r: Renderer) {
        if self.trouble.said().is_some() {
            return; // (nothing more is made on it)
        }
        self.wanted = r;
        if r == Renderer::Classic {
            return self.show(r);
        }
        if self.advanced.is_none() {
            if let Err(why) = self.make_advanced() {
                return self.advanced_failed(&why);
            }
        }
        // (Its next `apply` has it draw, when its pipelines are there.)
        if self.advanced.as_ref().is_some_and(|a| a.whole) {
            self.show(r);
        }
    }

    pub fn wanted(&self) -> Renderer {
        self.wanted
    }

    /// Whether there is anything of Advanced's.
    pub fn has_advanced(&self) -> bool {
        self.advanced.is_some()
    }

    /// Whether Advanced is asked for and not all there yet: the frames go on
    /// till it is.
    pub fn settling(&self) -> bool {
        self.wanted == Renderer::Advanced && self.advanced.as_ref().is_some_and(|a| !a.whole)
    }

    fn show(&mut self, r: Renderer) {
        let advanced = r == Renderer::Advanced;
        // (After a trouble all that follows is noted: `Trouble::note`.)
        let lost = self.trouble.any.load(Ordering::Acquire);
        self.trouble
            .advanced
            .store(advanced || lost, Ordering::Release);
        if self.renderer != r {
            self.renderer = r;
            self.free_antialias();
            // Each renderer's own anisotropy (Classic 2x..4x, Advanced 8x..16x).
            self.set_anisotropy(self.anisotropy_setting);
        }
    }

    /// Advanced's pipelines looked at, while some are still being made:
    /// have it draw as soon as those the map needs are there (`ground`: it
    /// has a terrain), or tell what was refused.
    pub(super) fn settle(&mut self, has_ground: bool) {
        let Some(a) = &mut self.advanced else { return };
        // (A device lost says so here, not where something is asked of it.)
        let _ = self.device.poll(wgpu::PollType::Poll);
        if let Some(why) = self.trouble.said().or_else(|| a.later.refused()) {
            return self.advanced_failed(&why);
        }
        // (Nobody who has no ground waits for them for his first picture.)
        if !a.ground_asked && (has_ground || self.hd_set.wait || self.presented.is_some()) {
            a.ground_asked = true;
            crate::gfx_start::advanced(&a.later, ground);
        }
        a.whole = a.later.ready(|_| true);
        let ready = a.whole || (!has_ground && a.later.ready(|name| !ground(name)));
        if ready && self.renderer != Renderer::Advanced {
            self.news = Some(Ok(()));
        }
        self.show(match ready {
            true => Renderer::Advanced,
            false => Renderer::Classic,
        });
    }

    /// Wait until Advanced draws, if it is asked for, or cannot (at start:
    /// the first picture is its own).
    pub fn finish_advanced(&mut self, has_ground: bool) {
        while self.settling() {
            self.settle(has_ground);
            if self.renderer == Renderer::Advanced && !self.hd_set.wait {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }

    /// Classic goes on, all of Advanced's goes, and the app is told why.
    fn advanced_failed(&mut self, why: &str) {
        self.wanted = Renderer::Classic;
        self.show(Renderer::Classic);
        self.let_go();
        let _ = self.device.poll(wgpu::PollType::Poll);
        if self.trouble.said().is_some() {
            // The card is lost to Classic too: the app makes it all again,
            // and tells it (`App::graphics_again`).
            self.lost_to_advanced = true;
            return;
        }
        // (What a card lacks is said as a whole sentence already.)
        let here = self
            .advanced_unmet()
            .map(|why| fio_app::renderers::not_here(&why));
        // (What wgpu or the driver said is for the log.)
        let plain = match why == crate::later::FULL {
            true => why,
            false => "the graphics card or its driver refused a part of it",
        };
        if here.is_none() {
            eprintln!("fio-app: Advanced was refused: {why}");
        }
        self.news = Some(Err(here.unwrap_or_else(|| {
            format!("The Advanced renderer could not be started: {plain}. Classic is used.")
        })));
    }

    fn let_go(&mut self) {
        self.advanced = None;
        self.passes.iter_mut().for_each(|p| p.advanced(None));
        self.gui.advanced(None);
        self.portal.advanced(None);
        self.mirror.advanced(None);
        self.shadows.sun_map(None);
        self.targets.iter_mut().flatten().for_each(|t| {
            t.hd = None;
            t.frame_bind = None;
        });
        (self.hd_sky, self.env_scene_seen) = (Default::default(), None);
    }

    /// What of Advanced's needs this card does not meet.
    fn advanced_unmet(&self) -> Option<String> {
        fio_app::card::advanced_unmet(&self.adapter, &self.device.limits())
    }

    /// Make all of it but the pipelines, and have threads make those.
    fn make_advanced(&mut self) -> Result<(), String> {
        if let Some(why) = self.advanced_unmet() {
            return Err(why);
        }
        let began = std::time::Instant::now();
        let device = self.device.clone();
        let made = crate::later::asked(&device, || {
            let a = self.build_advanced();
            self.advanced = Some(Box::new(a));
            // Room for the 3D view's frame, the most memory it takes at once.
            // (A start does not know its size yet: `make_targets`.)
            let post = &self.advanced.as_ref().expect("just made").post;
            let preset = &self.hd_preset;
            if let Some(t) = self.targets[0].as_mut().filter(|t| t.size != [1, 1]) {
                t.hd = (t.depth.as_ref()).map(|depth| post.target(&device, t.size, depth, preset));
            }
        });
        if let Err(why) = made {
            self.let_go();
            return Err(why);
        }
        let a = self.advanced.as_ref().expect("just made");
        crate::gfx_start::advanced(&a.later, |name| !ground(name));
        crate::later::load_time("Advanced, but for its pipelines", began);
        Ok(())
    }

    fn build_advanced(&mut self) -> Advanced {
        let later = crate::later::Device::checked(&self.device);
        let prelude = shader_3d(
            self.device.features().contains(wgpu::Features::SUBGROUP),
            true,
            true,
            crate::gfx::light_rows(&self.device),
        );
        let light_layout = light_layout(&self.device, true, true);
        let (view_layout, tex_layout) = (self.view_layout.clone(), self.tex_layout.clone());
        let queue = self.queue.clone();
        let b = crate::passes::Build {
            device: &later,
            queue: &queue,
            groups: [&view_layout, &tex_layout, &light_layout],
            prelude: &prelude,
            hd: true,
            format: HDR_FORMAT,
            depth_format: DEPTH_FORMAT,
            card: fio_app::card::Classic::ALL,
        };
        if let Some(fault) = self.fault {
            fault.bring_about(&b);
        }
        let shader = b.module("map", crate::gui_gfx::GUI_WGSL);
        let mut materials = crate::hd_material_gpu::HdMaterials::new(&self.device);
        materials.set_parallax(self.hd_set.parallax);
        materials.set_lod_bias(self.hd_set.lod_bias);
        materials.wait = self.hd_set.wait;
        let pipeline = world_pipe(&b, &shader, &[&materials.layout], false);
        let lines = self
            .device
            .features()
            .contains(wgpu::Features::POLYGON_MODE_LINE);
        let line_pipe = lines.then(|| world_pipe(&b, &shader, &[], true));
        self.passes.iter_mut().for_each(|p| p.advanced(Some(&b)));
        self.gui.advanced(Some((&b, &shader)));
        self.portal.advanced(Some(&b));
        self.mirror.advanced(Some(&b));
        let sun = crate::passes::sun_map::SunMap::new(&later, &self.queue, &self.tex_layout);
        self.shadows.sun_map(Some(sun));
        let env = crate::hd_env::HdEnv::new(&later, &self.queue, self.clouds.clone());
        let post = crate::hd_post::Post::new(
            &later,
            HDR_FORMAT,
            SCENE_FORMAT,
            env.env_view.clone(),
            env.noise.clone(),
        );
        let f = &self.frame_stand_in;
        let light_bind = light_bind_group(
            &self.device,
            &light_layout,
            &self.light_buf,
            &self.cluster_buf,
            &self.shadows,
            [&f.colour, &f.depth],
            &f.samp,
            Some(&env),
            true,
            &self.cookies,
        );
        drop(b);
        Advanced {
            later,
            pipeline,
            line_pipe,
            materials,
            env,
            post,
            light_layout,
            light_bind,
            whole: false,
            ground_asked: false,
        }
    }

    /// The targets Advanced's frame of each of `views` is drawn into, when
    /// one is new or another size: the most memory it takes at once. Refused,
    /// this frame is Classic's already.
    pub(super) fn make_targets(&mut self, views: &[ViewJob]) {
        if self.fault == Some(Fault::LostLater) {
            self.fault = None;
            self.device.destroy();
        }
        let Some(a) = &self.advanced else { return };
        let mut made = Ok(());
        for slot in views.iter().map(ViewJob::slot).filter(|s| is_3d(*s)) {
            let Some(t) = self.targets[slot].as_mut().filter(|t| t.hd.is_none()) else {
                continue;
            };
            let Some(depth) = t.depth.as_ref() else {
                continue;
            };
            made = crate::later::asked(&self.device, || {
                t.hd = Some(a.post.target(&self.device, t.size, depth, &self.hd_preset))
            });
            if made.is_err() {
                break;
            }
        }
        if let Err(why) = made {
            self.advanced_failed(&why);
        }
    }

    /// Have the next making of Advanced fail (tests).
    #[cfg(test)]
    pub fn fail_with(&mut self, fault: Option<Fault>) {
        self.fault = fault;
    }

    pub(super) fn fault_asked() -> Option<Fault> {
        Fault::asked()
    }

    /// Advanced's global parallax scale (`r_parallax`), live.
    pub fn set_parallax(&mut self, scale: f32) {
        self.hd_set.parallax = scale;
        if let Some(a) = &mut self.advanced {
            a.materials.set_parallax(scale);
        }
    }

    /// Advanced's texture LOD bias (`r_lodbias`), live.
    pub fn set_lod_bias(&mut self, bias: f32) {
        self.hd_set.lod_bias = bias;
        if let Some(a) = &mut self.advanced {
            a.materials.set_lod_bias(bias);
        }
    }

    /// Scripted runs: decode and upload every material map before drawing.
    pub fn wait_for_materials(&mut self) {
        self.hd_set.wait = true;
        if let Some(a) = &mut self.advanced {
            a.materials.wait = true;
        }
    }

    /// Whether Advanced's material maps are still arriving, or it is itself
    /// still being made.
    pub fn materials_loading(&self) -> bool {
        let shown = self.renderer == Renderer::Advanced;
        self.settling()
            || (shown
                && self
                    .advanced
                    .as_ref()
                    .is_some_and(|a| a.materials.loading()))
    }
}

#[cfg(test)]
#[path = "picture_shadow_tests.rs"]
mod picture_shadow_tests;
#[cfg(test)]
#[path = "advanced_tests.rs"]
mod tests;
