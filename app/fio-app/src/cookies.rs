//! Light cookies (`engine/light_cookies.py`): the images Lights project
//! through 360 degrees, laid out octahedrally (`fioOctahedral`), one layer
//! each of a shared `512 x 512` RGBA array with its mips (`CookieArray`).
//!
//! The scene interns each light's image (`Scene::cookies`, id = layer + 1,
//! written into the light's row: `scene::cookie_code`); here the array
//! follows that list, an image loaded once when it first appears. An image
//! that cannot be read is a white layer: the light lights as an ordinary
//! one, as Python's does. Past [`MAX_LAYERS`] a light has no cookie. Both
//! renderers read the array (group 2, binding 14) in their lamp loops
//! (`cookie_tint`, `cookie_floor` in gfx.rs). Idle frames load nothing.

/// `COOKIE_SIZE`.
pub const SIZE: u32 = 512;
/// `MAX_COOKIE_LAYERS`.
pub const MAX_LAYERS: usize = 64;
const MIPS: u32 = 10;

pub struct Cookies {
    tex: wgpu::Texture,
    pub view: wgpu::TextureView,
    /// Theirs, and Advanced's environment map's.
    pub samp: wgpu::Sampler,
    /// Layers the array has room for.
    capacity: usize,
    /// Each loaded layer's pixels with their mips (kept to fill a grown
    /// array again).
    layers: Vec<Vec<Vec<u8>>>,
    /// Bumped when the array is made again (the light group follows).
    pub bind_version: u64,
}

fn array(device: &wgpu::Device, layers: usize) -> (wgpu::Texture, wgpu::TextureView) {
    // (No image: a texel to bind, read by no light.)
    let (side, mips) = if layers > 0 { (SIZE, MIPS) } else { (1, 1) };
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("light cookies"),
        size: wgpu::Extent3d {
            width: side,
            height: side,
            depth_or_array_layers: layers.max(1) as u32,
        },
        mip_level_count: mips,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let view = tex.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    });
    (tex, view)
}

/// The light group's entries (bindings 14, and 12 for their sampler).
pub fn layout_entries() -> [wgpu::BindGroupLayoutEntry; 2] {
    let maps = wgpu::BindGroupLayoutEntry {
        binding: 14,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2Array,
            multisampled: false,
        },
        count: None,
    };
    let samp = wgpu::BindGroupLayoutEntry {
        binding: 12,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
        count: None,
    };
    [maps, samp]
}

/// `square_rgba`: the image as `SIZE x SIZE` RGBA (scaled to square, Lanczos),
/// then its mips (`glGenerateMipmap`: halved by a box filter). None when it
/// cannot be read.
fn layer_of(bytes: Option<Vec<u8>>) -> Option<Vec<Vec<u8>>> {
    let img = fio_sim::pictures::load(&bytes?).ok()?.to_rgba8();
    let img = if img.dimensions() != (SIZE, SIZE) {
        image::imageops::resize(&img, SIZE, SIZE, image::imageops::FilterType::Lanczos3)
    } else {
        img
    };
    let mut levels = vec![img.into_raw()];
    let mut s = SIZE as usize;
    while levels.len() < MIPS as usize {
        let prev = levels.last().expect("a level");
        let h = s / 2;
        let mut next = vec![0u8; h * h * 4];
        for y in 0..h {
            for x in 0..h {
                for c in 0..4 {
                    let at = |yy: usize, xx: usize| prev[(yy * s + xx) * 4 + c] as u32;
                    let sum = at(2 * y, 2 * x)
                        + at(2 * y, 2 * x + 1)
                        + at(2 * y + 1, 2 * x)
                        + at(2 * y + 1, 2 * x + 1);
                    next[(y * h + x) * 4 + c] = ((sum + 2) / 4) as u8;
                }
            }
        }
        levels.push(next);
        s = h;
    }
    Some(levels)
}

fn white() -> Vec<Vec<u8>> {
    (0..MIPS)
        .map(|m| vec![255u8; ((SIZE >> m) * (SIZE >> m) * 4) as usize])
        .collect()
}

impl Cookies {
    pub fn new(device: &wgpu::Device) -> Cookies {
        let (tex, view) = array(device, 0);
        let samp = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("light cookies"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        Cookies {
            tex,
            view,
            samp,
            capacity: 0,
            layers: Vec::new(),
            bind_version: 0,
        }
    }

    /// Load the images of `paths` (the scene's cookies, in id order) not
    /// loaded yet, reading each with `read`. Whether the array was made
    /// again (the light group must be).
    pub fn sync(
        &mut self,
        device: &wgpu::Device,
        queue: &crate::uploads::Queue,
        paths: &[String],
        mut read: impl FnMut(&str) -> Option<Vec<u8>>,
    ) -> bool {
        // (As many as the card has layers for: `card::Classic`.)
        let most = MAX_LAYERS.min(device.limits().max_texture_array_layers as usize);
        let want = paths.len().min(most);
        if want <= self.layers.len() {
            return false;
        }
        let first = self.layers.len();
        for p in &paths[first..want] {
            self.layers.push(layer_of(read(p)).unwrap_or_else(white));
        }
        let grown = want > self.capacity;
        if grown {
            self.capacity = want.next_power_of_two().min(most);
            (self.tex, self.view) = array(device, self.capacity);
            self.bind_version += 1;
        }
        let from = if grown { 0 } else { first };
        for (l, levels) in self.layers.iter().enumerate().skip(from) {
            for (m, px) in levels.iter().enumerate() {
                let s = SIZE >> m;
                queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &self.tex,
                        mip_level: m as u32,
                        origin: wgpu::Origin3d {
                            x: 0,
                            y: 0,
                            z: l as u32,
                        },
                        aspect: wgpu::TextureAspect::All,
                    },
                    px,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(s * 4),
                        rows_per_image: Some(s),
                    },
                    wgpu::Extent3d {
                        width: s,
                        height: s,
                        depth_or_array_layers: 1,
                    },
                );
            }
        }
        grown
    }
}
