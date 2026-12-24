//! The buffer writes of a frame, gathered into few. `wgpu::Queue::write_buffer`
//! makes a staging buffer for every call, however small. A [`Queue`] copies
//! what is written into a chunk it keeps mapped, one write after the other,
//! and copies the chunk's ranges to where they belong in one encoder before
//! the next submission. What a caller sees is what `write_buffer` promises:
//! everything written before a submission is there for all of it, and of two
//! writes to one place the later stands.

use std::ops::{Deref, Range};
use std::sync::{Arc, Mutex, MutexGuard};
use wgpu::util::StagingBelt;

/// A chunk of staging memory: several frames' small writes.
const CHUNK: u64 = 256 << 10;
/// From here on a write goes to `wgpu::Queue::write_buffer` itself.
const LARGE: usize = 64 << 10;

/// What the writes were, counted since [`Queue::take_counts`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Counts {
    /// `write_buffer` calls, and their bytes.
    pub writes: u64,
    pub bytes: u64,
    /// Of those, the ones large enough to go on their own.
    pub large: u64,
    /// Ranges copied out of the chunks, and the submissions they went with.
    pub copies: u64,
    pub batches: u64,
}

/// A range of a chunk, and where it goes.
struct Copy {
    from: (wgpu::Buffer, u64),
    to: (wgpu::Buffer, u64),
    len: u64,
}

struct Held {
    belt: StagingBelt,
    copies: Vec<Copy>,
    counts: Counts,
}

/// The device's queue. (A clone writes into the same chunks.)
#[derive(Clone)]
pub struct Queue {
    device: wgpu::Device,
    queue: wgpu::Queue,
    held: Arc<Mutex<Held>>,
}

/// Textures are written, and everything else is, as on the queue itself.
impl Deref for Queue {
    type Target = wgpu::Queue;
    fn deref(&self) -> &wgpu::Queue {
        &self.queue
    }
}

impl Queue {
    pub fn new(device: &wgpu::Device, queue: wgpu::Queue) -> Queue {
        let held = Held {
            belt: StagingBelt::new(device.clone(), CHUNK),
            copies: Vec::new(),
            counts: Counts::default(),
        };
        Queue {
            device: device.clone(),
            queue,
            held: Arc::new(Mutex::new(held)),
        }
    }

    fn held(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// `wgpu::Queue::write_buffer`, at the next [`Queue::submit`].
    pub fn write_buffer(&self, buffer: &wgpu::Buffer, offset: u64, data: &[u8]) {
        let len = data.len() as u64;
        let Some(size) = wgpu::BufferSize::new(len) else {
            return;
        };
        let mut held = self.held();
        held.counts.writes += 1;
        held.counts.bytes += len;
        if data.len() >= LARGE {
            held.counts.large += 1;
            // What it has to land on top of goes first.
            if held.copies.iter().any(|c| c.to.0 == *buffer) {
                let first = held.take(&self.device);
                self.queue.submit(first);
            }
            self.queue.write_buffer(buffer, offset, data);
            return;
        }
        let align = wgpu::BufferSize::new(wgpu::COPY_BUFFER_ALIGNMENT).expect("not 0");
        let slice = held.belt.allocate(size, align);
        let Ok(mut to) = slice.get_mapped_range_mut() else {
            // The card was lost: wgpu says so, to whom it concerns.
            return self.queue.write_buffer(buffer, offset, data);
        };
        to.copy_from_slice(data);
        drop(to);
        let from = (slice.buffer().clone(), slice.offset());
        // On from the last one, on both sides: one range.
        if let Some(c) = held.copies.last_mut() {
            let on = |a: &(wgpu::Buffer, u64), b: (&wgpu::Buffer, u64)| {
                a.0 == *b.0 && a.1 + c.len == b.1
            };
            if on(&c.from, (&from.0, from.1)) && on(&c.to, (buffer, offset)) {
                c.len += len;
                return;
            }
        }
        held.copies.push(Copy {
            from,
            to: (buffer.clone(), offset),
            len,
        });
    }

    /// Submit `commands`, what was written so far before them.
    pub fn submit(
        &self,
        commands: impl IntoIterator<Item = wgpu::CommandBuffer>,
    ) -> wgpu::SubmissionIndex {
        let first = self.held().take(&self.device);
        self.queue.submit(first.into_iter().chain(commands))
    }

    /// What was written since the last call.
    pub fn take_counts(&self) -> Counts {
        std::mem::take(&mut self.held().counts)
    }
}

/// Bytes between two ranges that are written with them rather than have the
/// second be a copy of its own.
const GAP: usize = 1 << 10;

/// `ranges` (in order, none in another) with those less than [`GAP`] apart
/// made one, for elements of `size` bytes.
pub fn joined(ranges: &[Range<usize>], size: usize) -> Vec<Range<usize>> {
    let mut out: Vec<Range<usize>> = Vec::new();
    for r in ranges {
        match out.last_mut() {
            Some(last) if r.start.saturating_sub(last.end) * size < GAP => {
                last.end = last.end.max(r.end)
            }
            _ => out.push(r.clone()),
        }
    }
    out
}

/// Write the elements `ranges` of `data`, a table `buffer` is a copy of but
/// for those. Returns the bytes written.
pub fn write_ranges<T: bytemuck::Pod>(
    queue: &Queue,
    buffer: &wgpu::Buffer,
    data: &[T],
    ranges: &[Range<usize>],
) -> usize {
    let size = std::mem::size_of::<T>();
    let mut n = 0;
    for r in joined(ranges, size) {
        let bytes: &[u8] = bytemuck::cast_slice(&data[r.clone()]);
        queue.write_buffer(buffer, (r.start * size) as u64, bytes);
        n += bytes.len();
    }
    n
}

/// What frames wrote, in a line: the median, the mean and the most.
pub fn told(frames: &[Counts]) -> String {
    let of = |name: &str, get: fn(&Counts) -> u64| {
        let mut v: Vec<u64> = frames.iter().map(get).collect();
        v.sort_unstable();
        let mean = v.iter().sum::<u64>() as f64 / v.len().max(1) as f64;
        let (mid, most) = (v.get(v.len() / 2), v.last());
        format!(
            "{name} {} / {mean:.1} / {}",
            mid.unwrap_or(&0),
            most.unwrap_or(&0)
        )
    };
    [
        format!(
            "buffer uploads a frame, {} frames (median / mean / most)",
            frames.len()
        ),
        of("writes", |c| c.writes),
        of("bytes", |c| c.bytes),
        of("copies", |c| c.copies),
        of("batches", |c| c.batches),
        of("on their own", |c| c.large),
    ]
    .join(", ")
}

impl Held {
    /// The copies of what is held.
    fn take(&mut self, device: &wgpu::Device) -> Option<wgpu::CommandBuffer> {
        if self.copies.is_empty() {
            return None;
        }
        let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("uploads"),
        });
        self.counts.batches += 1;
        self.counts.copies += self.copies.len() as u64;
        for c in self.copies.drain(..) {
            enc.copy_buffer_to_buffer(&c.from.0, c.from.1, &c.to.0, c.to.1, c.len);
        }
        self.belt.finish_and_recall_on_submit(&enc);
        Some(enc.finish())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device() -> Option<(wgpu::Device, wgpu::Queue)> {
        let instance = wgpu::Instance::default();
        let adapter = pollster::block_on(instance.request_adapter(&Default::default())).ok()?;
        pollster::block_on(adapter.request_device(&Default::default())).ok()
    }

    fn buffer(device: &wgpu::Device, size: u64, more: wgpu::BufferUsages) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size,
            usage: wgpu::BufferUsages::COPY_DST | more,
            mapped_at_creation: false,
        })
    }

    #[test]
    fn ranges_that_nearly_touch_are_one() {
        assert_eq!(joined(&[0..2, 3..5, 400..401], 16), [0..5, 400..401]);
        assert_eq!(joined(&[0..2, 65..70, 135..136], 16), [0..70, 135..136]);
        assert!(joined(&[], 16).is_empty());
    }

    /// Small writes over each other, a large one on top of them and small
    /// ones on top of it: each lands in its turn, before the commands
    /// submitted next, however the writes were gathered.
    #[test]
    fn writes_land_in_order_and_before_the_next_submission() {
        let Some((device, raw)) = device() else {
            eprintln!("no adapter: skipped");
            return;
        };
        let queue = Queue::new(&device, raw);
        let size = (LARGE * 2) as u64;
        let b = buffer(&device, size, wgpu::BufferUsages::COPY_SRC);
        let mut want = vec![0u8; size as usize];
        let mut write = |at: usize, bytes: &[u8]| {
            queue.write_buffer(&b, at as u64, bytes);
            want[at..at + bytes.len()].copy_from_slice(bytes);
        };
        for i in 0..600usize {
            write(i * 16, &[i as u8; 16]);
        }
        write(8, &[200; 16]);
        write(1024, &vec![7; LARGE]);
        write(4096, &[9; 32]);
        write(4128, &[10; 32]);
        write(0, &[]);
        let read = |queue: &Queue| {
            let to = buffer(&device, size, wgpu::BufferUsages::MAP_READ);
            let mut enc = device.create_command_encoder(&Default::default());
            enc.copy_buffer_to_buffer(&b, 0, &to, 0, size);
            queue.submit([enc.finish()]);
            to.slice(..)
                .map_async(wgpu::MapMode::Read, |r| r.expect("map"));
            device
                .poll(wgpu::PollType::wait_indefinitely())
                .expect("poll");
            let bytes = to.slice(..).get_mapped_range().expect("mapped").to_vec();
            bytes
        };
        assert!(read(&queue) == want);
        let c = queue.take_counts();
        // The 600 follow each other on both sides: one copy.
        assert_eq!((c.writes, c.large, c.copies, c.batches), (604, 1, 3, 2));
        // The next frames' (the chunks come round again).
        for k in 0..20u8 {
            queue.write_buffer(&b, u64::from(k) * 64, &[k; 64]);
            want[usize::from(k) * 64..][..64].fill(k);
            assert!(read(&queue) == want);
        }
        assert_eq!(queue.take_counts().batches, 20);
    }

    /// What gathering saves the CPU: `cargo test --release -p fio-app --bin
    /// fio-app uploads -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn what_writes_cost() {
        let Some((device, raw)) = device() else {
            eprintln!("no adapter: skipped");
            return;
        };
        println!("{:?}", device.adapter_info());
        let queue = Queue::new(&device, raw.clone());
        let b = buffer(&device, 1 << 24, wgpu::BufferUsages::STORAGE);
        println!("a frame's writes, apart in one buffer: us a frame, each on its own / gathered");
        for (n, len) in [
            (5, 80),
            (20, 80),
            (20, 1024),
            (200, 16),
            (200, 1024),
            (1000, 1024),
        ] {
            let data = vec![1u8; len];
            let time = |gathered: bool| {
                let mut us = Vec::new();
                for _ in 0..200 {
                    let t = std::time::Instant::now();
                    for i in 0..n as u64 {
                        if gathered {
                            queue.write_buffer(&b, i * 8192, &data);
                        } else {
                            raw.write_buffer(&b, i * 8192, &data);
                        }
                    }
                    match gathered {
                        true => queue.submit([]),
                        false => raw.submit([]),
                    };
                    us.push(t.elapsed().as_secs_f64() * 1e6);
                    device
                        .poll(wgpu::PollType::wait_indefinitely())
                        .expect("poll");
                }
                us.sort_by(f64::total_cmp);
                us[us.len() / 2]
            };
            let (own, gathered) = (time(false), time(true));
            println!("{n:5} of {len:5} bytes: {own:9.1} {gathered:9.1}");
        }
    }
}
