//! The arrays the textures are kept in on the GPU: one a size class, of the
//! brush textures (`gfx.rs`) or of Advanced's material maps
//! (`hd_material_gpu.rs`), laid out as `fio_app::texture_budget::Places`
//! says. An array is made with little to spare and made anew when more come;
//! a texture that is given a smaller place keeps its smaller levels, copied on
//! the GPU. Nothing is done while no place is given or changed.

use fio_app::texture_budget::{Place, Places};
use fio_app::textures::{mips_of, BUCKETS};

/// One size class: an RGBA8 2D array of `side`-square layers with full mip
/// chains.
pub struct Array {
    pub tex: wgpu::Texture,
    pub view: wgpu::TextureView,
    /// The textures it has room for.
    pub capacity: u32,
    pub side: u32,
}

/// What to make of [`Arrays::fit`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fit {
    /// As it was.
    Same,
    /// Some arrays are new ones: bind them.
    New,
    /// The driver has not the memory. As it was.
    Refused,
}

pub struct Arrays {
    label: &'static str,
    format: wgpu::TextureFormat,
    pub of: Vec<Option<Array>>,
    /// The places the arrays were laid out for, and `Places::moved` then.
    laid: Vec<Place>,
    moved: u64,
    /// Given up on: the driver refuses even the least.
    pub stuck: bool,
    /// More than this at once is refused, as a driver would (tests).
    #[cfg(test)]
    pub refuse_over: Option<u64>,
}

impl Arrays {
    pub fn new(label: &'static str, format: wgpu::TextureFormat) -> Arrays {
        Arrays {
            label,
            format,
            of: BUCKETS.iter().map(|_| None).collect(),
            laid: Vec::new(),
            moved: 0,
            stuck: false,
            #[cfg(test)]
            refuse_over: None,
        }
    }

    /// An array for `capacity` textures of `per` layers each; None: the
    /// driver has not the memory.
    pub fn array(
        &self,
        device: &wgpu::Device,
        side: u32,
        per: u32,
        capacity: u32,
    ) -> Option<Array> {
        #[cfg(test)]
        if self
            .refuse_over
            .is_some_and(|most| u64::from(side * side) * 16 / 3 * u64::from(per * capacity) > most)
        {
            return None;
        }
        let refusal = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(self.label),
            size: wgpu::Extent3d {
                width: side,
                height: side,
                depth_or_array_layers: per * capacity,
            },
            mip_level_count: mips_of(side),
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        if pollster::block_on(refusal.pop()).is_some() {
            return None;
        }
        let view = tex.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        Some(Array {
            tex,
            view,
            capacity,
            side,
        })
    }

    /// `Places::moved`, of the places the arrays are laid out for.
    pub fn moved(&self) -> u64 {
        self.moved
    }

    /// The array `at` is in, if there is room for it there.
    pub fn at(&self, at: Place) -> Option<&Array> {
        self.of[at.bucket]
            .as_ref()
            .filter(|a| !self.stuck && at.index < a.capacity)
    }

    /// Bytes allocated.
    pub fn bytes(&self, per: u32) -> u64 {
        let of = |(b, a): (usize, &Option<Array>)| {
            a.as_ref().map_or(0, |a| {
                u64::from(a.capacity * per) * fio_app::texture_budget::layer_bytes(b)
            })
        };
        self.of.iter().enumerate().map(of).sum()
    }

    /// Make the arrays what `places` needs, `longest` textures at the most in
    /// each, what is in them kept.
    pub fn fit(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        places: &Places,
        longest: u32,
    ) -> Fit {
        let now = places.all();
        if self.stuck || (self.laid.len() == now.len() && self.moved == places.moved) {
            return Fit::Same;
        }
        // The arrays something leaves, comes to by moving, or outgrows.
        let mut anew = [false; BUCKETS.len()];
        if self.moved != places.moved {
            for (was, at) in self.laid.iter().zip(now).filter(|(was, at)| was != at) {
                anew[was.bucket] = true;
                anew[at.bucket] = true;
            }
        }
        for (b, anew) in anew.iter_mut().enumerate() {
            let have = self.of[b].as_ref().map_or(0, |a| a.capacity);
            *anew |= places.count(b).min(longest) > have;
            // (The budget fell: nor is the room to spare what it was.)
            *anew |= self.moved != places.moved && have > places.room(b, longest);
        }
        let per = places.per();
        let mut made: Vec<(usize, Option<Array>)> = Vec::new();
        for b in (0..BUCKETS.len()).filter(|&b| anew[b]) {
            let capacity = places.room(b, longest);
            let array = (capacity > 0).then(|| self.array(device, BUCKETS[b], per, capacity));
            match array {
                Some(None) => return Fit::Refused,
                array => made.push((b, array.flatten())),
            }
        }
        if !made.is_empty() {
            let mut enc = device.create_command_encoder(&Default::default());
            for (b, array) in &made {
                let Some(array) = array else { continue };
                // Neighbours that were neighbours are one copy.
                let mut run: Option<(Place, u32, u32)> = None;
                let kept = self.laid.iter().zip(now).filter(|(_, at)| at.bucket == *b);
                for (was, at) in kept {
                    match &mut run {
                        Some((from, to, n))
                            if from.bucket == was.bucket
                                && from.index + *n == was.index
                                && *to + *n == at.index =>
                        {
                            *n += 1;
                        }
                        _ => {
                            self.copy(&mut enc, per, run.take(), array);
                            run = Some((*was, at.index, 1));
                        }
                    }
                }
                self.copy(&mut enc, per, run, array);
            }
            queue.submit([enc.finish()]);
        }
        let new = !made.is_empty();
        for (b, array) in made {
            self.of[b] = array;
        }
        self.laid = now.to_vec();
        self.moved = places.moved;
        if new {
            Fit::New
        } else {
            Fit::Same
        }
    }

    /// `(from, to, n)`: the `n` textures from place `from` on, to layer `to`
    /// of `array` on, less the levels it does not have.
    fn copy(
        &self,
        enc: &mut wgpu::CommandEncoder,
        per: u32,
        run: Option<(Place, u32, u32)>,
        array: &Array,
    ) {
        let Some((from, to, n)) = run else { return };
        let Some(old) = self.of[from.bucket].as_ref() else {
            return;
        };
        // (Past what an array may hold there was nothing.)
        let n = n
            .min(old.capacity.saturating_sub(from.index))
            .min(array.capacity.saturating_sub(to));
        if n == 0 {
            return;
        }
        let skip = (old.side / array.side).trailing_zeros();
        let layer = |texture, mip_level, z| wgpu::TexelCopyTextureInfo {
            texture,
            mip_level,
            origin: wgpu::Origin3d { x: 0, y: 0, z },
            aspect: wgpu::TextureAspect::All,
        };
        for mip in 0..mips_of(array.side) {
            let side = (array.side >> mip).max(1);
            enc.copy_texture_to_texture(
                layer(&old.tex, mip + skip, from.index * per),
                layer(&array.tex, mip, to * per),
                wgpu::Extent3d {
                    width: side,
                    height: side,
                    depth_or_array_layers: n * per,
                },
            );
        }
    }
}

/// Upload a mip chain to `layer` of `array`. Returns its bytes.
pub fn upload(queue: &wgpu::Queue, array: &Array, layer: u32, mips: &[Vec<u8>]) -> usize {
    for (mip, px) in mips.iter().enumerate() {
        let side = (array.side >> mip).max(1);
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &array.tex,
                mip_level: mip as u32,
                origin: wgpu::Origin3d {
                    x: 0,
                    y: 0,
                    z: layer,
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
    }
    mips.iter().map(Vec::len).sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use fio_app::texture_budget::{layer_bytes, Budget};
    use fio_app::textures::Textures;

    fn device() -> Option<(wgpu::Device, crate::uploads::Queue)> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::PRIMARY,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let adapter = pollster::block_on(instance.request_adapter(&Default::default())).ok()?;
        let (device, queue) =
            pollster::block_on(adapter.request_device(&Default::default())).ok()?;
        let queue = crate::uploads::Queue::new(&device, queue);
        Some((device, queue))
    }

    /// The first level of what is in place `at`.
    fn pixels(d: &wgpu::Device, q: &wgpu::Queue, a: &Arrays, at: Place) -> Vec<u8> {
        let array = a.at(at).expect("its place is there");
        let side = array.side;
        let buf = d.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: u64::from(side * side * 4),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = d.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &array.tex,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: 0,
                    y: 0,
                    z: at.index,
                },
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buf,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(side * 4),
                    rows_per_image: Some(side),
                },
            },
            wgpu::Extent3d {
                width: side,
                height: side,
                depth_or_array_layers: 1,
            },
        );
        q.submit([enc.finish()]);
        buf.slice(..).map_async(wgpu::MapMode::Read, |r| r.unwrap());
        d.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        buf.slice(..).get_mapped_range().unwrap().to_vec()
    }

    fn files(sides: &[u32]) -> Vec<(String, Vec<u8>)> {
        let png = |side: u32, i: usize| {
            let mut png = Vec::new();
            let at = |x: u32, y: u32| image::Luma([(x * 5 ^ y * 3) as u8 ^ (i * 40) as u8]);
            image::GrayImage::from_fn(side, side, at)
                .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
                .unwrap();
            png
        };
        let of = |(i, &side): (usize, &u32)| (i.to_string(), png(side, i));
        sides.iter().enumerate().map(of).collect()
    }

    /// Textures on the GPU already, cut down there when the budget falls or
    /// others come: what is in each one's place is what it would have been
    /// under that budget from the start.
    #[test]
    fn a_texture_is_cut_down_on_the_gpu() {
        let Some((d, q)) = device() else { return };
        let sides = [1024, 256, 1024, 512, 100, 1024, 256];
        let budget = || Budget::of(2 * layer_bytes(4) + 3 * layer_bytes(3) + (1 << 20));
        let mut first = Textures::new(&std::env::temp_dir());
        first.set_budget(budget());
        first.preload_bytes(files(&sides));
        first.wait();
        let mut t = Textures::new(&std::env::temp_dir());
        let mut a = crate::gfx::TexArray::for_tests(&d);
        // Four at first, whole; then the budget; then the rest.
        let mut all = files(&sides);
        let rest = all.split_off(4);
        t.preload_bytes(all);
        t.wait();
        a.sync_textures(&d, &q, &mut t);
        assert_eq!(t.places.smaller(), 0);
        t.set_budget(budget());
        a.sync_textures(&d, &q, &mut t);
        t.preload_bytes(rest);
        t.wait();
        a.sync_textures(&d, &q, &mut t);
        assert_eq!(t.places.all(), first.places.all());
        assert!(t.places.smaller() > 0);
        for (layer, l) in first.layers.iter().enumerate() {
            let at = first.places.at(layer);
            assert!(
                pixels(&d, &q, a.arrays(), at) == l.mips[0],
                "{layer} at {at:?}"
            );
            let place = fio_app::textures::texture_id(at.bucket, at.index);
            assert_eq!(t.map[layer] & 0xff_ffff, place, "and is drawn from there");
        }
        // Little is allocated that is not used.
        assert!(a.arrays().bytes(1) <= t.places.held() + t.places.most() / 10);
    }

    /// A driver that has not the memory: less is asked for until it has, and
    /// everything shows.
    #[test]
    fn a_refusal_makes_the_textures_smaller() {
        let Some((d, q)) = device() else { return };
        for (most, side) in [(4 * layer_bytes(4), 1024), (2 << 20, 1024), (1 << 18, 512)] {
            let mut t = Textures::new(&std::env::temp_dir());
            let mut a = crate::gfx::TexArray::for_tests(&d);
            a.refuse_over(most);
            t.preload_bytes(files(&[side; 6]));
            t.wait();
            a.sync_textures(&d, &q, &mut t);
            assert!(t.budget.lowered && t.places.smaller() > 0);
            assert!(!a.arrays().stuck);
            for i in 0..6 {
                assert!(t.is_shown(t.lookup_path(&i.to_string()).unwrap()));
            }
        }
        // None at all: Fio goes on without them.
        let mut t = Textures::new(&std::env::temp_dir());
        let mut a = crate::gfx::TexArray::for_tests(&d);
        a.refuse_over(100);
        t.preload_bytes(files(&[512; 6]));
        t.wait();
        a.sync_textures(&d, &q, &mut t);
        assert!(a.arrays().stuck && t.ready.is_empty());
        t.preload_bytes(vec![("more".into(), files(&[64]).remove(0).1)]);
        t.wait();
        a.sync_textures(&d, &q, &mut t);
    }

    /// The driver's own refusal is caught, not only the test's.
    #[test]
    fn the_drivers_refusal_is_no_panic() {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::PRIMARY,
            memory_budget_thresholds: wgpu::MemoryBudgetThresholds {
                for_resource_creation: Some(0),
                for_device_loss: None,
            },
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let Ok(adapter) = pollster::block_on(instance.request_adapter(&Default::default())) else {
            return;
        };
        let Ok((d, _)) = pollster::block_on(adapter.request_device(&Default::default())) else {
            return;
        };
        let a = Arrays::new("test", wgpu::TextureFormat::Rgba8Unorm);
        // (A driver that does not tell its budget grants it.)
        let refused = a.array(&d, 2048, 1, 4).is_none();
        eprintln!("refused by the driver: {refused}");
        assert!(a.array(&d, 64, 1, 1).is_none() == refused);
    }
}
