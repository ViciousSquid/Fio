//! What Fio asks of a graphics card, in tables: the limits of its device
//! ([`asked`]), what Advanced needs ([`ADVANCED`]), and what Classic makes do
//! with on a card that has less than it would like ([`Classic::on`]).
//!
//! **Classic is for the weakest cards, Advanced for capable ones** (owner).
//! So a limit is never asked for that the card does not have; Classic gives
//! up what the table below says, in its order, and never its shadows; and
//! Advanced has no lesser forms: a card that lacks one of its needs is not
//! offered it ([`crate::renderers::advanced_here`]).

/// What Fio would like: wgpu's own defaults, room for a big map's textures
/// in one array, and as many textures at once as Advanced reads.
pub fn wanted() -> wgpu::Limits {
    wgpu::Limits {
        max_texture_array_layers: crate::textures::MAX_LAYERS,
        max_sampled_textures_per_shader_stage: 32,
        ..Default::default()
    }
}

/// What a device is asked for: of each limit the lesser of what is wanted
/// and what the card has (for an alignment, the coarser).
pub fn asked(has: &wgpu::Limits) -> wgpu::Limits {
    wanted().or_worse_values_from(has)
}

/// What a shader of Classic's reads at once, whatever it draws: the six
/// sizes of brush textures, the shadow maps, the light cookies, the copy of
/// the frame and its depth.
pub const CLASSIC_TEXTURES: u32 = 10;
/// The same of Advanced's: the sky light's volume, the environment map, the
/// sun's shadow map and the noise besides.
pub const ADVANCED_TEXTURES: u32 = CLASSIC_TEXTURES + 4;

/// One need: what it is, how much of it, and how much a card has.
pub struct Need {
    pub what: &'static str,
    pub least: u32,
    pub has: fn(&wgpu::Limits) -> u32,
}

/// Advanced's needs. (Of the textures: [`ADVANCED_TEXTURES`] and a world's
/// or a model's six sizes of material maps, or the water's own six. Of the
/// layers: 128 materials of a size, two maps each.)
pub const ADVANCED: [Need; 4] = [
    Need {
        what: "textures read at once",
        least: ADVANCED_TEXTURES + 6,
        has: |l| l.max_sampled_textures_per_shader_stage,
    },
    Need {
        what: "layers in a texture",
        least: 256,
        has: |l| l.max_texture_array_layers,
    },
    Need {
        what: "buffers read at once",
        least: 4,
        has: |l| l.max_storage_buffers_per_shader_stage,
    },
    Need {
        what: "pictures drawn into at once",
        least: 2,
        has: |l| l.max_color_attachments,
    },
];

/// ... and what it does with each kind of picture, by its format.
const ADVANCED_FORMATS: [(wgpu::TextureFormat, wgpu::TextureFormatFeatureFlags); 3] = {
    use wgpu::TextureFormatFeatureFlags as F;
    [
        (
            wgpu::TextureFormat::Rgba16Float,
            F::FILTERABLE.union(F::BLENDABLE),
        ),
        (wgpu::TextureFormat::Rg16Float, F::FILTERABLE),
        (wgpu::TextureFormat::R8Unorm, F::FILTERABLE),
    ]
};

/// Classic's: less than this and Fio cannot draw at all.
pub const CLASSIC: [Need; 4] = [
    Need {
        what: "textures read at once",
        least: CLASSIC_TEXTURES,
        has: |l| l.max_sampled_textures_per_shader_stage,
    },
    Need {
        what: "layers in a texture",
        least: 14,
        has: |l| l.max_texture_array_layers,
    },
    Need {
        what: "groups of bindings",
        least: 4,
        has: |l| l.max_bind_groups,
    },
    Need {
        what: "buffers read at once",
        least: 3,
        has: |l| l.max_storage_buffers_per_shader_stage,
    },
];

/// The first of `needs` that `has` does not meet, in plain words.
pub fn unmet(needs: &[Need], has: &wgpu::Limits) -> Option<String> {
    let short = |n: &&Need| (n.has)(has) < n.least;
    needs.iter().find(short).map(|n| {
        let (what, least) = (n.what, n.least);
        format!("it needs {least} {what}, and this one has {}", (n.has)(has))
    })
}

/// Why Advanced cannot run on `adapter`, whose limits are held to `limits`
/// (what the device was given); None: it can.
pub fn advanced_unmet(adapter: &wgpu::Adapter, limits: &wgpu::Limits) -> Option<String> {
    unmet(&ADVANCED, limits).or_else(|| {
        let use_ = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
        ADVANCED_FORMATS.iter().find_map(|(format, flags)| {
            let has = adapter.get_texture_format_features(*format);
            let can = has.flags.contains(*flags) && has.allowed_usages.contains(use_);
            (!can).then(|| format!("it needs pictures of the kind {format:?}"))
        })
    })
}

/// What Classic does with less than it would like, in the order it gives
/// things up. The shadows are not among them: they may only get smaller.
///
/// | The card has fewer | Classic |
/// |---|---|
/// | layers than a size of brush textures needs | the rest a size smaller each, then larger ([`Room`]) |
/// | layers than 64 | as many light cookies, frames of an animation and pictures of decals as fit |
/// | layers than 48 | shadow maps for as many lights as fit, 6 layers each |
/// | layers than a terrain's painted tiles | the tiles past them plain (as ever) |
/// | texture width than a shadow map's or a view's | the map and the view no wider than that |
/// | textures at once than 16 | water without the reflections of fires and explosions |
/// | than 15 | no fires, explosions, particles, blood |
/// | than 13 | no fog volumes |
/// | than 12 | no water, no terrain |
/// | than 11 | no sky picture, no placed decals, mirrors or portals: not run, see [`CLASSIC`] |
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Classic {
    /// Layers in a texture.
    pub layers: u32,
    /// Lights with a shadow map at a time.
    pub shadows: u32,
    pub water_fires: bool,
    pub effects: bool,
    pub fog: bool,
    pub ground: bool,
}

impl Classic {
    /// Everything.
    pub const ALL: Classic = Classic {
        layers: crate::textures::MAX_LAYERS,
        shadows: crate::shadow_maps::MAX_SHADOW_LIGHTS as u32,
        water_fires: true,
        effects: true,
        fog: true,
        ground: true,
    };

    /// On a device given `limits`, as [`Classic`]'s table has it.
    pub fn on(limits: &wgpu::Limits) -> Classic {
        let (textures, layers) = (
            limits.max_sampled_textures_per_shader_stage,
            limits.max_texture_array_layers,
        );
        Classic {
            layers: layers.min(Classic::ALL.layers),
            shadows: (layers / 6).clamp(1, Classic::ALL.shadows),
            water_fires: textures >= CLASSIC_TEXTURES + 6,
            effects: textures >= CLASSIC_TEXTURES + 5,
            fog: textures >= CLASSIC_TEXTURES + 3,
            ground: textures >= CLASSIC_TEXTURES + 2,
        }
    }

    /// The line in the log for what is less than everything; None: nothing is.
    pub fn told(&self) -> Option<String> {
        let mut less = Vec::new();
        // (256 is what most have, and no map of Fio's own needs more.)
        if self.layers < 256 {
            less.push(format!("textures a size smaller past {}", self.layers));
        }
        if self.shadows < Classic::ALL.shadows {
            less.push(format!("shadow maps for {} lights at once", self.shadows));
        }
        for (there, what) in [
            (self.water_fires, "no fires reflected in water"),
            (self.effects, "no fires, explosions, particles or blood"),
            (self.fog, "no fog volumes"),
            (self.ground, "no terrain or water"),
        ] {
            if !there {
                less.push(what.to_owned());
            }
        }
        (!less.is_empty()).then(|| {
            format!(
                "The graphics card has less than Classic would like: {}",
                less.join("; ")
            )
        })
    }
}

/// Where a brush texture goes whose size class has no layer left on this
/// card: the classes' layers taken so far, and how many a class may have.
pub struct Room<'a> {
    pub taken: &'a mut [u32],
    pub most: u32,
}

impl Room<'_> {
    /// A layer for a texture of `class`: in its own, else the nearest smaller
    /// one with room, else the nearest larger; None: every one is full.
    pub fn take(&mut self, class: usize) -> Option<(usize, u32)> {
        let smaller = (0..=class).rev();
        let mut order = smaller.chain(class + 1..self.taken.len());
        let at = order.find(|&c| self.taken[c] < self.most)?;
        self.taken[at] += 1;
        Some((at, self.taken[at] - 1))
    }
}

/// A picture's levels (level 0 first, `side` wide, RGBA8) for a class
/// `to` wide: its own from there down, or doubled up to it.
pub fn levels_for(mut mips: Vec<Vec<u8>>, mut side: u32, to: u32) -> Vec<Vec<u8>> {
    while side > to && mips.len() > 1 {
        mips.remove(0);
        side /= 2;
    }
    while side < to {
        let (small, w) = (&mips[0], side as usize * 4);
        let row =
            |r: &[u8]| -> Vec<u8> { r.chunks_exact(4).flat_map(|p| [p, p].concat()).collect() };
        let big = small
            .chunks_exact(w)
            .flat_map(|r| [row(r), row(r)].concat())
            .collect();
        mips.insert(0, big);
        side *= 2;
    }
    mips
}
