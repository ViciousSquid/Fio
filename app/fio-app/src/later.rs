//! Render pipelines made when they are first drawn with, or before that by
//! a few threads of their own.
//!
//! Fio has some 130 pipelines and a map's first picture needs a few of them.
//! Making one is nearly all the driver's work (it compiles the shaders), and
//! making all of them was most of what a start waited for. So a pass
//! describes its pipelines here as it would to wgpu, and holds them as it
//! would wgpu's:
//!
//! * [`Device`] stands for the `wgpu::Device` it dereferences to. Its
//!   `create_shader_module` and `create_render_pipeline` only write down what
//!   is asked.
//! * [`RenderPipeline`] is made by whoever first needs it, and dereferences
//!   to wgpu's: `pass.set_pipeline(&self.pipe)` is as ever. A shader module
//!   is parsed when the first of its pipelines is made.
//! * [`Device::make`] has threads make what is still to make, in the order
//!   the renderer names. One that is needed meanwhile is made where it is
//!   needed, or waited for if a thread has begun it.
//!
//! What a pipeline is does not depend on who made it, or when.
//!
//! A shader or pipeline wgpu refuses panics where it is made, as it always
//! has. On a thread of these that panic is in the crash log (its hook sees
//! every thread), and drawing with the pipeline panics again: the frame's
//! failure is then told as any other's (`App::render_home`).
//!
//! Advanced's are made by a [`Device::checked`], which asks instead: what is
//! refused is kept to be told ([`Device::refused`]), and Advanced is not
//! drawn with before all of them are there ([`Device::ready`]).

use std::collections::VecDeque;
use std::ops::Deref;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::thread::JoinHandle;
use std::time::Instant;

/// What a panic left behind is whole here: a slot's description is taken
/// away only once its pipeline is made.
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// `FIO_LOAD_TIMES`: how long something beside the splash's stages took.
pub fn load_time(what: &str, since: Instant) {
    if std::env::var_os("FIO_LOAD_TIMES").is_some() {
        let s = since.elapsed().as_secs_f64();
        eprintln!("load, meanwhile: {s:7.3} s: {what}");
    }
}

/// Made once from its description, which is dropped then.
struct Slot<D, T> {
    from: Mutex<Option<D>>,
    made: OnceLock<T>,
}

impl<D, T> Slot<D, T> {
    fn new(from: D) -> Slot<D, T> {
        Slot {
            from: Mutex::new(Some(from)),
            made: OnceLock::new(),
        }
    }

    fn get(&self, make: impl FnOnce(&D) -> T) -> &T {
        self.made.get_or_init(|| {
            let mut from = lock(&self.from);
            let made = make(from.as_ref().expect("described until made"));
            *from = None;
            made
        })
    }
}

/// Do `make` and say what the card or its driver had against it: a limit, a
/// shader or pipeline refused, memory refused, or a panic of the driver's.
pub fn asked<T>(device: &wgpu::Device, make: impl FnOnce() -> T) -> Result<T, String> {
    use wgpu::ErrorFilter as F;
    let scopes = [F::Validation, F::OutOfMemory, F::Internal].map(|f| device.push_error_scope(f));
    let made = catch_unwind(AssertUnwindSafe(make));
    let mut said = None;
    for scope in scopes.into_iter().rev() {
        said = said.or(pollster::block_on(scope.pop()));
    }
    match (made, said) {
        (_, Some(e)) => Err(plain(&e)),
        (Err(panic), _) => {
            let said = panic.downcast_ref::<String>().map(String::as_str);
            let said = said.or_else(|| panic.downcast_ref::<&str>().copied());
            Err(first_words(said.unwrap_or("the driver failed")))
        }
        (Ok(made), None) => Ok(made),
    }
}

/// What is said when the card gives no more memory.
pub const FULL: &str = "the graphics card's memory is full";

/// What wgpu refused, in a line.
pub fn plain(e: &wgpu::Error) -> String {
    match e {
        wgpu::Error::OutOfMemory { .. } => FULL.into(),
        e => first_words(&e.to_string()),
    }
}

/// wgpu's errors tell where they came from first and what it was last: that,
/// on one line. (Under a shader's comes a picture of the place, whose lines
/// begin with no letter.)
fn first_words(said: &str) -> String {
    let lines = said.lines().map(str::trim);
    let lines = lines.filter(|l| l.starts_with(char::is_alphabetic));
    let last = lines.last().unwrap_or(said);
    last.chars().take(200).collect()
}

/// The first thing refused.
type Refused = Arc<Mutex<Option<String>>>;

struct Source {
    device: wgpu::Device,
    label: Option<String>,
    source: wgpu::ShaderSource<'static>,
}

/// A shader module, parsed when a pipeline needs it.
#[derive(Clone)]
pub struct ShaderModule(Arc<Slot<Source, wgpu::ShaderModule>>);

impl ShaderModule {
    fn get(&self) -> &wgpu::ShaderModule {
        self.0.get(|s| {
            s.device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: s.label.as_deref(),
                source: s.source.clone(),
            })
        })
    }
}

/// `wgpu::VertexState`, of a [`ShaderModule`] of these. (No pipeline of Fio's
/// sets compilation options: there are none to set.)
pub struct VertexState<'a> {
    pub module: &'a ShaderModule,
    pub entry_point: Option<&'a str>,
    #[allow(dead_code)]
    pub compilation_options: (),
    pub buffers: &'a [Option<wgpu::VertexBufferLayout<'a>>],
}

/// `wgpu::FragmentState`, as [`VertexState`].
pub struct FragmentState<'a> {
    pub module: &'a ShaderModule,
    pub entry_point: Option<&'a str>,
    #[allow(dead_code)]
    pub compilation_options: (),
    pub targets: &'a [Option<wgpu::ColorTargetState>],
}

/// `wgpu::RenderPipelineDescriptor`, of [`ShaderModule`]s of these.
pub struct RenderPipelineDescriptor<'a> {
    pub label: Option<&'a str>,
    pub layout: Option<&'a wgpu::PipelineLayout>,
    pub vertex: VertexState<'a>,
    pub primitive: wgpu::PrimitiveState,
    pub depth_stencil: Option<wgpu::DepthStencilState>,
    pub multisample: wgpu::MultisampleState,
    pub fragment: Option<FragmentState<'a>>,
    pub multiview_mask: Option<std::num::NonZeroU32>,
    pub cache: Option<&'a wgpu::PipelineCache>,
}

#[derive(Clone)]
struct Buffer {
    stride: u64,
    step: wgpu::VertexStepMode,
    attributes: Vec<wgpu::VertexAttribute>,
}

#[derive(Clone)]
struct Stage<T> {
    module: ShaderModule,
    entry: Option<String>,
    of: Vec<Option<T>>,
}

/// A [`RenderPipelineDescriptor`] that borrows nothing.
#[derive(Clone)]
struct Described {
    device: wgpu::Device,
    /// Of a checked device: where a refusal is noted.
    refused: Option<Refused>,
    label: Option<String>,
    layout: Option<wgpu::PipelineLayout>,
    vertex: Stage<Buffer>,
    primitive: wgpu::PrimitiveState,
    depth_stencil: Option<wgpu::DepthStencilState>,
    multisample: wgpu::MultisampleState,
    fragment: Option<Stage<wgpu::ColorTargetState>>,
    multiview_mask: Option<std::num::NonZeroU32>,
    cache: Option<wgpu::PipelineCache>,
}

impl Described {
    fn name<'a>(d: &RenderPipelineDescriptor<'a>) -> &'a str {
        let fs = d.fragment.as_ref().and_then(|f| f.entry_point);
        fs.or(d.vertex.entry_point).unwrap_or("")
    }

    fn new(device: &wgpu::Device, d: &RenderPipelineDescriptor<'_>) -> Described {
        let buffer = |b: &wgpu::VertexBufferLayout<'_>| Buffer {
            stride: b.array_stride,
            step: b.step_mode,
            attributes: b.attributes.to_vec(),
        };
        Described {
            device: device.clone(),
            refused: None,
            label: d.label.map(str::to_owned),
            layout: d.layout.cloned(),
            vertex: Stage {
                module: d.vertex.module.clone(),
                entry: d.vertex.entry_point.map(str::to_owned),
                of: (d.vertex.buffers.iter())
                    .map(|b| b.as_ref().map(buffer))
                    .collect(),
            },
            primitive: d.primitive,
            depth_stencil: d.depth_stencil.clone(),
            multisample: d.multisample,
            fragment: d.fragment.as_ref().map(|f| Stage {
                module: f.module.clone(),
                entry: f.entry_point.map(str::to_owned),
                of: f.targets.to_vec(),
            }),
            multiview_mask: d.multiview_mask,
            cache: d.cache.cloned(),
        }
    }

    fn put(&mut self, module: &ShaderModule) {
        self.vertex.module = module.clone();
        if let Some(f) = &mut self.fragment {
            f.module = module.clone();
        }
    }

    fn make(&self) -> wgpu::RenderPipeline {
        let Some(refused) = &self.refused else {
            return self.create();
        };
        // (What wgpu refused it still gives, to be drawn with by nobody.)
        let mut made = None;
        let asked = asked(&self.device, || made = Some(self.create()));
        if let Err(said) = asked {
            let what = self.label.as_deref().unwrap_or("a pipeline");
            lock(refused).get_or_insert(format!("{what}: {said}"));
        }
        made.expect("the driver failed over it")
    }

    fn create(&self) -> wgpu::RenderPipeline {
        let buffers: Vec<_> = (self.vertex.of.iter())
            .map(|b| {
                b.as_ref().map(|b| wgpu::VertexBufferLayout {
                    array_stride: b.stride,
                    step_mode: b.step,
                    attributes: &b.attributes,
                })
            })
            .collect();
        self.device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: self.label.as_deref(),
                layout: self.layout.as_ref(),
                vertex: wgpu::VertexState {
                    module: self.vertex.module.get(),
                    entry_point: self.vertex.entry.as_deref(),
                    compilation_options: Default::default(),
                    buffers: &buffers,
                },
                primitive: self.primitive,
                depth_stencil: self.depth_stencil.clone(),
                multisample: self.multisample,
                fragment: self.fragment.as_ref().map(|f| wgpu::FragmentState {
                    module: f.module.get(),
                    entry_point: f.entry.as_deref(),
                    compilation_options: Default::default(),
                    targets: &f.of,
                }),
                multiview_mask: self.multiview_mask,
                cache: self.cache.as_ref(),
            })
    }
}

/// A render pipeline, made when first drawn with.
#[derive(Clone)]
pub struct RenderPipeline(Arc<Slot<Described, wgpu::RenderPipeline>>);

impl Deref for RenderPipeline {
    type Target = wgpu::RenderPipeline;

    fn deref(&self) -> &wgpu::RenderPipeline {
        self.0.get(Described::make)
    }
}

/// What a pipeline is but for its shader: kept, to have the same one at more
/// samples a pixel (multisample.rs). No thread is ever asked for those.
pub struct Kept(Described);

impl Kept {
    pub fn new(device: &Device, d: &RenderPipelineDescriptor<'_>) -> Kept {
        let mut kept = Described::new(&device.device, d);
        // (The shader is let go, as its other pipelines let go of it.)
        let none = Device::new(&device.device).create_shader_module(wgpu::ShaderModuleDescriptor {
            label: None,
            source: wgpu::ShaderSource::Wgsl("".into()),
        });
        kept.put(&none);
        Kept(kept)
    }

    /// At `samples` a pixel, of `module`: the same shader written again.
    pub fn at(&self, samples: u32, module: &ShaderModule) -> RenderPipeline {
        let mut d = self.0.clone();
        d.multisample.count = samples;
        d.put(module);
        RenderPipeline(Arc::new(Slot::new(d)))
    }
}

/// The pipelines still to make, and the threads making them.
#[derive(Default)]
struct Shop {
    /// Described, and asked of no thread yet: by their names.
    described: Mutex<Vec<(String, RenderPipeline)>>,
    asked: Mutex<VecDeque<RenderPipeline>>,
    /// Every one of a checked device's, by name.
    every: Mutex<Vec<(String, RenderPipeline)>>,
    threads: Mutex<Vec<JoinHandle<()>>>,
}

/// The device the passes make their pipelines with (see the module's doc).
pub struct Device {
    device: wgpu::Device,
    shop: Arc<Shop>,
    refused: Option<Refused>,
}

impl Deref for Device {
    type Target = wgpu::Device;

    fn deref(&self) -> &wgpu::Device {
        &self.device
    }
}

/// `FIO_NO_DISCARD=1`, a measurement and not a way to draw: the shaders of
/// the 3D view leave no pixel out (a hole in a picture is drawn black, and so
/// is what lies past the view distance). On a graphics chip that sorts out
/// what is hidden before it shades (Apple's), a shader that may leave a pixel
/// out loses that; this says how much of a frame it is.
fn without_discards(source: wgpu::ShaderSource<'static>) -> wgpu::ShaderSource<'static> {
    static OFF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let off = OFF.get_or_init(|| std::env::var("FIO_NO_DISCARD").is_ok_and(|v| v.trim() == "1"));
    match source {
        wgpu::ShaderSource::Wgsl(text) if *off && text.contains("fn shade_classic(") => {
            wgpu::ShaderSource::Wgsl(text.replace("discard;", "").into())
        }
        other => other,
    }
}

impl Device {
    /// (One nobody calls [`make`](Device::make) on: its pipelines are made
    /// when drawn with, and only then.)
    pub fn new(device: &wgpu::Device) -> Device {
        Device {
            device: device.clone(),
            shop: Default::default(),
            refused: None,
        }
    }

    /// One whose pipelines may be refused.
    pub fn checked(device: &wgpu::Device) -> Device {
        let mut checked = Device::new(device);
        checked.refused = Some(Default::default());
        checked
    }

    /// What was refused first of a checked device's.
    pub fn refused(&self) -> Option<String> {
        lock(self.refused.as_ref()?).clone()
    }

    /// Whether a checked device's pipelines are made, of those `wanted` by
    /// name.
    pub fn ready(&self, wanted: impl Fn(&str) -> bool) -> bool {
        let every = lock(&self.shop.every);
        let made = |(name, p): &(String, RenderPipeline)| !wanted(name) || p.0.made.get().is_some();
        every.iter().all(made)
    }

    pub fn create_shader_module(&self, d: wgpu::ShaderModuleDescriptor<'static>) -> ShaderModule {
        ShaderModule(Arc::new(Slot::new(Source {
            device: self.device.clone(),
            label: d.label.map(str::to_owned),
            source: without_discards(d.source),
        })))
    }

    pub fn create_render_pipeline(&self, d: &RenderPipelineDescriptor<'_>) -> RenderPipeline {
        let described = Described {
            refused: self.refused.clone(),
            ..Described::new(&self.device, d)
        };
        let pipe = RenderPipeline(Arc::new(Slot::new(described)));
        let name = Described::name(d).to_owned();
        if self.refused.is_some() {
            lock(&self.shop.every).push((name.clone(), pipe.clone()));
        }
        lock(&self.shop.described).push((name, pipe.clone()));
        pipe
    }

    /// Have `threads` more threads make the pipelines that `turn` gives a
    /// turn, by name (their fragment shader's, or their vertex shader's
    /// without one): those of a lower one first.
    pub fn make(&self, threads: usize, turn: impl Fn(&str) -> Option<u8>) {
        let (mut now, later) = std::mem::take(&mut *lock(&self.shop.described))
            .into_iter()
            .partition::<Vec<_>, _>(|(name, _)| turn(name).is_some());
        now.sort_by_key(|(name, _)| turn(name));
        *lock(&self.shop.described) = later;
        if now.is_empty() {
            return;
        }
        lock(&self.shop.asked).extend(now.into_iter().map(|(_, pipe)| pipe));
        for i in 0..threads.max(1) {
            let shop = self.shop.clone();
            let made = std::thread::Builder::new()
                .name(format!("fio-pipes-{i}"))
                .spawn(move || shop.work());
            // (No thread: they are made when drawn with.)
            lock(&self.shop.threads).extend(made.ok());
        }
    }

    /// Make every pipeline `wanted` by name, and wait for them. The first
    /// that wgpu refuses panics here.
    pub fn make_all(&self, threads: usize, wanted: impl Fn(&str) -> bool) {
        let all: Vec<_> = (lock(&self.shop.described).iter())
            .filter(|(name, _)| wanted(name))
            .map(|(_, pipe)| pipe.clone())
            .collect();
        self.make(threads, |name| wanted(name).then_some(0));
        self.join();
        for pipe in all {
            let _: &wgpu::RenderPipeline = &pipe;
        }
    }

    #[cfg(test)]
    pub fn names(&self) -> Vec<String> {
        let all = lock(&self.shop.described);
        all.iter().map(|(name, _)| name.clone()).collect()
    }

    /// End the threads, each after the pipeline it is at. The program ends
    /// after them: a driver still compiling while its own library is taken
    /// down may crash.
    pub fn stop(&self) {
        lock(&self.shop.asked).clear();
        self.join();
    }

    /// Wait for the threads to have made what they were asked for.
    pub fn join(&self) {
        for t in std::mem::take(&mut *lock(&self.shop.threads)) {
            let _ = t.join();
        }
    }
}

impl Shop {
    fn work(&self) {
        let (began, mut made) = (Instant::now(), 0);
        loop {
            let Some(pipe) = lock(&self.asked).pop_front() else {
                return load_time(&format!("{made} pipelines on a thread"), began);
            };
            made += 1;
            // (The crash log has the panic; drawing with it panics again.)
            let _ = catch_unwind(AssertUnwindSafe(|| {
                let _: &wgpu::RenderPipeline = &pipe;
            }));
        }
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn made_once_whoever_asks() {
        let made = AtomicUsize::new(0);
        let slot = Slot::new(7);
        std::thread::scope(|s| {
            for _ in 0..8 {
                s.spawn(|| {
                    let v = slot.get(|d| {
                        made.fetch_add(1, Ordering::Relaxed);
                        std::thread::sleep(std::time::Duration::from_millis(5));
                        d * 6
                    });
                    assert_eq!(*v, 42);
                });
            }
        });
        assert_eq!(made.into_inner(), 1);
        assert!(lock(&slot.from).is_none(), "its description is let go");
    }

    #[test]
    fn one_that_fails_fails_again() {
        let slot = Slot::new(7);
        for _ in 0..2 {
            let r = catch_unwind(AssertUnwindSafe(|| *slot.get(|_| -> i32 { panic!("no") })));
            assert!(r.is_err());
        }
        assert_eq!(*slot.get(|d| d + 1), 8);
    }

    /// A pipeline wgpu refuses: the threads go on to the next, and it is
    /// told where it is drawn with, or by `make_all`.
    #[test]
    fn a_refused_pipeline_is_told() {
        let Ok(card) = crate::gfx::Card::open(wgpu::Instance::default(), None) else {
            eprintln!("no adapter: skipped");
            return;
        };
        let device = Device::new(&card.device);
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: None,
            source: wgpu::ShaderSource::Wgsl(
                "@vertex fn vs() -> @builtin(position) vec4<f32> { return vec4(0.0); }
                 @fragment fn good() -> @location(0) vec4<f32> { return vec4(1.0); }"
                    .into(),
            ),
        });
        let pipe = |fs: &str| {
            device.create_render_pipeline(&RenderPipelineDescriptor {
                label: None,
                layout: None,
                vertex: VertexState {
                    module: &module,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(FragmentState {
                    module: &module,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::TextureFormat::Rgba8Unorm.into())],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let (bad, good) = (pipe("bad"), pipe("good"));
        device.make(1, |_| Some(0));
        device.join();
        assert!(good.0.made.get().is_some() && bad.0.made.get().is_none());
        let draw = |p: &RenderPipeline| {
            let _: &wgpu::RenderPipeline = p;
        };
        draw(&good);
        assert!(catch_unwind(AssertUnwindSafe(|| draw(&bad))).is_err());
        let _bad = pipe("bad");
        assert!(catch_unwind(AssertUnwindSafe(|| device.make_all(2, |_| true))).is_err());
    }
}
