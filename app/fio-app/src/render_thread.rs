//! The renderer's own thread: frames are recorded, submitted and presented
//! there while the UI thread builds the next one.
//!
//! Like the simulation thread (`fio_sim::runner`), ownership moves rather
//! than being shared: [`RenderThread::send`] hands the [`Gfx`] over with a
//! frame's jobs (views, egui primitives, texture changes), and
//! [`RenderThread::collect`] takes it back. Between the two the UI thread
//! handles input, runs the simulation hand-off and builds the next egui
//! frame; it collects only when it next needs the GPU (uploads and the
//! frame after), so the GPU wait of one frame overlaps the CPU work of the
//! next. Nothing is locked.

use std::sync::mpsc::{channel, Receiver, Sender};

use crate::gfx::{Capture, Gfx, ViewJob};

/// One frame for the renderer to draw.
pub struct FrameJob {
    pub views: Vec<ViewJob>,
    /// Each view target's size in pixels this frame (None: unchanged).
    pub sizes: [Option<[u32; 2]>; crate::gfx::UI_VIEWS],
    pub generation: u64,
    pub prims: Vec<egui::ClippedPrimitive>,
    pub textures: egui::TexturesDelta,
    pub ppp: f32,
    /// Read the presented frame back (`--frames` and `--screenshot`).
    pub capture: bool,
    /// The start's grey, while there is any.
    pub grey: Option<fio_app::grey_start::Grey>,
    /// The panels in windows of their own.
    pub panels: Vec<crate::gfx::PanelFrame>,
}

struct Job {
    gfx: Gfx,
    frame: FrameJob,
}

/// A drawn frame, with the renderer handed back.
pub struct Done {
    pub gfx: Gfx,
    pub capture: Option<Capture>,
    /// What the frame's recording, submission and presentation cost the
    /// render thread (it waits on the GPU in there; the UI does not).
    pub ms: f64,
    /// The frame panicked: its message (the renderer is handed back).
    pub panic: Option<String>,
}

pub struct RenderThread {
    jobs: Option<Sender<Job>>,
    done: Receiver<Done>,
    thread: Option<std::thread::JoinHandle<()>>,
    away: bool,
    /// The frame sent last, drawn and not collected yet.
    /// (Boxed: the renderer is large, and the slot is in every `App`.)
    drawn: Option<Box<Done>>,
}

const _: () = {
    const fn send<T: Send>() {}
    send::<Gfx>();
    send::<FrameJob>();
};

impl RenderThread {
    pub fn new() -> Self {
        let (jobs, rx) = channel::<Job>();
        let (tx, done) = channel::<Done>();
        let thread = std::thread::Builder::new()
            .name("fio-render".into())
            .spawn(move || {
                for Job { mut gfx, frame } in rx {
                    fio_prof::scope!("render");
                    let t0 = std::time::Instant::now();
                    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        draw(&mut gfx, frame)
                    }));
                    let ms = t0.elapsed().as_secs_f64() * 1000.0;
                    let (capture, panic) = match r {
                        Ok(c) => (c, None),
                        Err(e) => (None, Some(panic_text(&e))),
                    };
                    if tx
                        .send(Done {
                            gfx,
                            capture,
                            ms,
                            panic,
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .expect("spawn the render thread");
        Self {
            jobs: Some(jobs),
            done,
            thread: Some(thread),
            away: false,
            drawn: None,
        }
    }

    /// Hand `gfx` over to draw `frame`.
    pub fn send(&mut self, gfx: Gfx, frame: FrameJob) {
        debug_assert!(!self.away, "one frame at a time");
        self.jobs
            .as_ref()
            .expect("render thread")
            .send(Job { gfx, frame })
            .expect("render thread alive");
        self.away = true;
    }

    /// Whether the frame sent last is drawn, waiting `longest` for it at
    /// most: for who has something to do meanwhile.
    pub fn drawn_within(&mut self, longest: std::time::Duration) -> bool {
        if self.away && self.drawn.is_none() {
            use std::sync::mpsc::RecvTimeoutError::Timeout;
            match self.done.recv_timeout(longest) {
                Ok(done) => self.drawn = Some(Box::new(done)),
                Err(e) => return e != Timeout, // (`collect` says what is wrong)
            }
        }
        true
    }

    /// Wait for the frame sent last and take the renderer back (None when
    /// none is away).
    pub fn collect(&mut self) -> Option<Done> {
        if !self.away {
            return None;
        }
        self.away = false;
        if let Some(done) = self.drawn.take() {
            return Some(*done);
        }
        Some(
            self.done
                .recv()
                .expect("the render thread hands the renderer back"),
        )
    }
}

impl Drop for RenderThread {
    fn drop(&mut self) {
        self.jobs = None; // ends the thread's loop
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn draw(gfx: &mut Gfx, f: FrameJob) -> Option<Capture> {
    for (slot, size) in f.sizes.iter().enumerate() {
        if let Some([w, h]) = *size {
            gfx.view_texture(slot, w, h);
        }
    }
    gfx.frame(
        &f.views,
        f.generation,
        &f.prims,
        f.textures,
        f.ppp,
        f.capture,
        f.grey,
        f.panels,
    )
}

fn panic_text(e: &Box<dyn std::any::Any + Send>) -> String {
    if let Some(s) = e.downcast_ref::<&str>() {
        s.to_string()
    } else if let Some(s) = e.downcast_ref::<String>() {
        s.clone()
    } else {
        "render frame panicked".into()
    }
}
