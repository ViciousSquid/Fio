//! What it took to draw the frame in the window: passes, draws, triangles
//! and brushes (`fio_app::drawn` says what each means), for the System
//! Monitor. What they are figures *of* is written down in ARCHITECTURE.md,
//! "The figures Fio shows".
//!
//! A frame draws a view again only when it changed, and shows the picture it
//! has of the others. So the work of each view is kept with its picture, and
//! a frame's figures are those of the pictures it shows and of the interface
//! over them.
//!
//! The CPU counts as it records, always (a few additions). How much of the
//! world's surfaces the card's culling left (`Cull`, gfx.rs) the card alone
//! knows. When somebody has asked ([`FrameFigures::ask`]), each view's
//! answer is copied behind its culling into a buffer of its own, and read a
//! frame or two later, when the card says that it is done; nobody waits.

use fio_app::cull::{triangles_drawn, BrushChunks};
use fio_app::drawn::{self, Drawn};
use fio_app::gpu_memory::{Memory, Meter};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;

use crate::gfx::UI_VIEWS;

/// The figures of one frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Figures {
    /// Whose they are: what [`FrameFigures::ask`] was given.
    pub frame: u64,
    /// Triangles: the CPU's and what the culling left. Brushes: those drawn
    /// in the first 3D view itself, not in its mirrors and portals.
    pub drawn: Drawn,
    /// GPU memory. `None`: nobody tells (`gpu_memory.rs`).
    pub memory: Option<Memory>,
}

/// What the culling left of the world's surfaces in one view, with the views
/// seen in it.
#[derive(Clone, Copy, Debug, Default)]
struct Left {
    tris: u64,
    brushes: u32,
}

impl std::ops::AddAssign for Left {
    fn add_assign(&mut self, o: Left) {
        self.tris += o.tris;
        self.brushes += o.brushes;
    }
}

/// A view's picture.
#[derive(Clone, Copy)]
struct Picture {
    drawn: Drawn,
    /// `None`: nobody asked when it was drawn, or it is not read yet.
    left: Option<Left>,
    /// The lights and shadows in view are known (the first 3D view's alone).
    lit: bool,
    /// The asking it was drawn under.
    frame: Option<u64>,
}

/// One culling's answer on its way back.
struct Copy {
    slot: usize,
    /// The first 3D view's own, whose brushes count.
    own: bool,
    chunks: u32,
    /// How often it was drawn.
    uses: u32,
    buf: wgpu::Buffer,
}

const WAITING: u8 = 0;
const MAPPED: u8 = 1;
const FAILED: u8 = 2;

struct Reading {
    figures: Figures,
    chunks: BrushChunks,
    copies: Vec<(Copy, Arc<AtomicU8>)>,
}

#[derive(Default)]
pub struct FrameFigures {
    pictures: [Option<Picture>; UI_VIEWS],
    /// Drawn for the 3D view before its own drawing began: the sky's cube,
    /// a reflection probe's picture.
    before: Drawn,
    /// The view being drawn: its slot, and the counts when it began.
    view: Option<(usize, Drawn)>,
    /// The brushes counted when its own picture began; when its last
    /// culling was recorded, how often one had been drawn.
    brushes_from: u32,
    culled_from: u32,
    /// The lights and shadows in the view being drawn.
    lit: Option<[u32; 2]>,
    asked: Option<(u64, BrushChunks)>,
    copies: Vec<Copy>,
    reading: Option<Reading>,
    /// Buffers to read with again.
    spare: Vec<wgpu::Buffer>,
}

impl FrameFigures {
    /// The next frame's figures are wanted; `chunks`: the brushes the world's
    /// surfaces are of, as that frame draws them.
    pub fn ask(&mut self, frame: u64, chunks: &BrushChunks) {
        self.asked = Some((frame, chunks.clone()));
    }

    /// Whether the frame being drawn is measured.
    pub fn asked(&self) -> bool {
        self.asked.is_some()
    }

    /// What was asked for is not wanted, or its frame did not reach the window.
    pub fn drop_asked(&mut self) {
        self.asked = None;
        self.spare.extend(self.copies.drain(..).map(|c| c.buf));
    }

    /// What is on its way is not wanted.
    pub fn drop_reading(&mut self) {
        // (Not to be used again: the card may be writing to them.)
        self.reading = None;
    }

    /// `drawn` was recorded for the 3D view outside its drawing.
    pub fn before_view(&mut self, drawn: Drawn) {
        self.before += drawn;
    }

    /// Whether view `slot` must be drawn again though its picture stands: it
    /// was made when nobody asked what the culling left, and what is lit.
    pub fn wants(&self, slot: usize) -> bool {
        self.asked.is_some()
            && self.pictures[slot].is_some_and(|p| p.left.is_none() || (slot == 0 && !p.lit))
    }

    pub fn begin_view(&mut self, slot: usize) {
        self.view = Some((slot, drawn::now()));
        self.brushes_from = drawn::now().brushes;
    }

    /// The view's own picture begins: those seen in it are drawn.
    pub fn begin_own(&mut self) {
        self.brushes_from = drawn::now().brushes;
    }

    /// A culling was recorded into `enc`, its answer `chunks` draws in
    /// `args`; `own`: for the first 3D view's own picture.
    pub fn culling(
        &mut self,
        device: &wgpu::Device,
        enc: &mut wgpu::CommandEncoder,
        args: &wgpu::Buffer,
        chunks: u32,
        own: bool,
    ) {
        self.end_culling();
        if self.asked.is_none() {
            return;
        }
        let size = u64::from(chunks) * 16;
        let buf = match self.spare.iter().position(|b| b.size() >= size) {
            Some(i) => self.spare.swap_remove(i),
            None => device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("what the culling left"),
                size: size.next_power_of_two(),
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            }),
        };
        enc.copy_buffer_to_buffer(args, 0, &buf, 0, size);
        let slot = self.view.map_or(0, |v| v.0);
        self.copies.push(Copy {
            slot,
            own,
            chunks,
            uses: 0,
            buf,
        });
    }

    /// The lights and the shadows in the first 3D view, being drawn.
    pub fn lit(&mut self, lights: u32, shadows: u32) {
        self.lit = Some([lights, shadows]);
    }

    /// How often the last culling was drawn is known: another, or the end.
    fn end_culling(&mut self) {
        let now = drawn::now().culled;
        if let Some(c) = self.copies.last_mut() {
            c.uses += now.wrapping_sub(self.culled_from);
        }
        self.culled_from = now;
    }

    pub fn end_view(&mut self) {
        self.end_culling();
        let Some((slot, from)) = self.view.take() else {
            return;
        };
        let mut drawn = drawn::now().since(from);
        drawn.brushes = 0;
        if slot == 0 {
            drawn.brushes = drawn::now().brushes.wrapping_sub(self.brushes_from);
            drawn += std::mem::take(&mut self.before);
        }
        let lit = self.lit.take();
        [drawn.lights, drawn.shadows] = lit.unwrap_or_default();
        // Nothing culled was drawn: nothing to be read.
        let left = (drawn.culled == 0).then(Left::default);
        let frame = self.asked.as_ref().map(|a| a.0);
        self.pictures[slot] = Some(Picture {
            drawn,
            left,
            lit: lit.is_some(),
            frame,
        });
    }

    /// What view `slot`'s picture took, without what the culling left.
    pub fn picture(&self, slot: usize) -> Drawn {
        self.pictures[slot].map_or_else(Drawn::default, |p| p.drawn)
    }

    /// The frame that shows `views` is submitted; `rest`: what it drew
    /// besides them. If it was asked for, its figures are on their way.
    pub fn sent(
        &mut self,
        device: &wgpu::Device,
        meter: &Meter,
        views: impl Iterator<Item = usize>,
        rest: Drawn,
    ) {
        let Some((frame, chunks)) = self.asked.take() else {
            return;
        };
        let mut drawn = rest;
        drawn.brushes = 0;
        for p in views.filter_map(|slot| self.pictures[slot]) {
            drawn += p.drawn;
            // (Those drawn now are among the copies.)
            if let Some(left) = p.left {
                drawn.tris += left.tris;
                drawn.brushes += left.brushes;
            }
        }
        let memory = meter.read(device);
        let copies = self.copies.drain(..).map(|c| {
            let state = Arc::new(AtomicU8::new(WAITING));
            let done = state.clone();
            c.buf
                .map_async(wgpu::MapMode::Read, 0..u64::from(c.chunks) * 16, move |r| {
                    done.store(if r.is_ok() { MAPPED } else { FAILED }, Ordering::Release);
                });
            (c, state)
        });
        self.reading = Some(Reading {
            figures: Figures {
                frame,
                drawn,
                memory,
            },
            chunks,
            copies: copies.collect(),
        });
    }

    /// The figures on their way, if the card is done with them; it is asked,
    /// not waited for.
    pub fn read(&mut self, device: &wgpu::Device) -> Option<Figures> {
        let r = self.reading.as_ref()?;
        let state = |c: &(Copy, Arc<AtomicU8>)| c.1.load(Ordering::Acquire);
        if r.copies.iter().any(|c| state(c) == WAITING) {
            let _ = device.poll(wgpu::PollType::Poll);
        }
        if r.copies.iter().any(|c| state(c) == FAILED) {
            self.reading = None;
            return None;
        }
        if r.copies.iter().any(|c| state(c) == WAITING) {
            return None;
        }
        let Reading {
            mut figures,
            chunks,
            copies,
        } = self.reading.take()?;
        let mut left = [Left::default(); UI_VIEWS];
        for (c, _) in copies {
            {
                let bytes = c.buf.get_mapped_range(0..u64::from(c.chunks) * 16).ok()?;
                let args: &[[u32; 4]] = bytemuck::cast_slice(&bytes);
                left[c.slot] += Left {
                    tris: triangles_drawn(args) * u64::from(c.uses),
                    brushes: if c.own && c.uses > 0 {
                        chunks.drawn(args)
                    } else {
                        0
                    },
                };
            }
            c.buf.unmap();
            self.spare.push(c.buf);
        }
        for (p, left) in self.pictures.iter_mut().zip(left) {
            figures.drawn.tris += left.tris;
            figures.drawn.brushes += left.brushes;
            if let Some(p) = p
                .as_mut()
                .filter(|p| p.left.is_none() && p.frame == Some(figures.frame))
            {
                p.left = Some(left);
            }
        }
        Some(figures)
    }
}
