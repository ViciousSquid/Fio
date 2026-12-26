//! What Fio asks of a graphics card, in tables: the limits of its device
//! ([`asked`]), what Advanced needs ([`ADVANCED`]), and what Classic makes do
//! with on a card that has less than it would like ([`Classic::on`]).
//!
//! **Classic is for the weakest cards, Advanced for capable ones** (owner).
//! So a limit is never asked for that the card does not have; Classic gives
//! up what the table below says, in its order, and never its shadows; and
//! Advanced has no lesser forms: a card that lacks one of its needs is not
//! offered it ([`crate::renderers::advanced_here`]).

use std::borrow::Cow;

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
/// The same of Advanced's: the sky light's volume and the light bounced in
/// it, the environment map, the sun's shadow map and the noise besides.
pub const ADVANCED_TEXTURES: u32 = CLASSIC_TEXTURES + 5;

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
        least: 5,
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
    // (The sky's two pictures with the rest.)
    Need {
        what: "textures read at once",
        least: CLASSIC_TEXTURES + 2,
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
        // (By a terrain's corners: its own two, the 3D view's faces and
        // objects (mesh_table.rs), and the textures' places.)
        what: "buffers read at once",
        least: 5,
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
/// | layers than a size of brush textures needs | the rest a size smaller each (`texture_budget::Places`) |
/// | layers than 64 | as many light cookies, frames of an animation and pictures of decals as fit |
/// | layers than 48 | shadow maps for as many lights as fit, 6 layers each |
/// | layers than a terrain's painted tiles | the tiles past them plain (as ever) |
/// | texture width than a shadow map's, a view's, a sky's or a screen's | each no wider than that |
/// | textures at once than 17 | no sun of Classic's own: the lamps that stand in for it shine |
/// | than 16 | water without the reflections of fires and explosions |
/// | than 15 | no fires, explosions, particles, blood |
/// | than 13 | no fog volumes |
/// | than 12 | (not run: [`CLASSIC`]) |
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Classic {
    /// Layers in a texture.
    pub layers: u32,
    /// Lights with a shadow map at a time.
    pub shadows: u32,
    /// The sun's shadow map (sun_map.rs), and so the sun.
    pub sun: bool,
    pub water_fires: bool,
    pub effects: bool,
    pub fog: bool,
}

impl Classic {
    /// Everything.
    pub const ALL: Classic = Classic {
        layers: crate::textures::MAX_LAYERS,
        shadows: crate::shadow_maps::MAX_SHADOW_LIGHTS as u32,
        sun: true,
        water_fires: true,
        effects: true,
        fog: true,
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
            sun: textures >= CLASSIC_TEXTURES + 7,
            water_fires: textures >= CLASSIC_TEXTURES + 6,
            effects: textures >= CLASSIC_TEXTURES + 5,
            fog: textures >= CLASSIC_TEXTURES + 3,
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

/// A `width` x `height` picture (RGBA8), halved till neither side is more than
/// `most`: the widest the card has.
pub fn within(width: u32, height: u32, rgba: &[u8], most: u32) -> (u32, u32, Cow<'_, [u8]>) {
    let (mut w, mut h, mut px) = (width, height, Cow::Borrowed(rgba));
    while w.max(h) > most.max(1) {
        let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
        let mut half = Vec::with_capacity((nw * nh * 4) as usize);
        for (y, x) in (0..nh).flat_map(|y| (0..nw).map(move |x| (y, x))) {
            for c in 0..4 {
                let at = |x: u32, y: u32| {
                    u32::from(px[((y.min(h - 1) * w + x.min(w - 1)) * 4 + c) as usize])
                };
                let (x, y) = (2 * x, 2 * y);
                let sum = at(x, y) + at(x + 1, y) + at(x, y + 1) + at(x + 1, y + 1);
                half.push(((sum + 2) / 4) as u8);
            }
        }
        (w, h, px) = (nw, nh, Cow::Owned(half));
    }
    (w, h, px)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_held_to_the_cards_width() {
        let rgba: Vec<u8> = (0..8 * 4 * 4).map(|i| i as u8).collect();
        assert!(matches!(within(8, 4, &rgba, 8), (8, 4, Cow::Borrowed(_))));
        let (w, h, px) = within(8, 4, &rgba, 3);
        assert_eq!((w, h, px.len()), (2, 1, 2 * 4));
    }

    /// Over every limit there is, on adapters of several sizes: no more is
    /// asked for than the adapter has, and no less than is wanted where it
    /// has it.
    #[test]
    fn no_limit_is_asked_for_that_the_adapter_lacks() {
        let basic = wgpu::Limits::downlevel_defaults();
        let below = wgpu::Limits {
            max_texture_array_layers: 40,
            max_sampled_textures_per_shader_stage: 12,
            max_texture_dimension_2d: 1024,
            max_buffer_size: 1 << 20,
            min_uniform_buffer_offset_alignment: 1024,
            ..wgpu::Limits::downlevel_webgl2_defaults()
        };
        let adapters = [
            wgpu::Limits::unlimited(),
            wgpu::Limits::default(),
            basic,
            wgpu::Limits::downlevel_webgl2_defaults(),
            below,
        ];
        for (i, has) in adapters.iter().enumerate() {
            let asks = asked(has);
            asks.check_limits_with_fail_fn(has, false, |name, asks, has| {
                panic!("adapter {i}, {name}: {asks} asked for, {has} there")
            });
            // Each is the one or the other's: asked again of a card that has
            // exactly that, nothing changes; and nothing is above what is
            // wanted.
            assert_eq!(asked(&asks), asks);
            asks.check_limits_with_fail_fn(&wanted(), false, |name, asks, wants| {
                panic!("adapter {i}, {name}: {asks} asked for, {wants} wanted")
            });
        }
        assert_eq!(asked(&adapters[0]), wanted());
        let small = asked(&adapters[4]);
        assert_eq!(small.max_texture_array_layers, 40);
        assert_eq!(small.max_sampled_textures_per_shader_stage, 12);
        assert_eq!(small.min_uniform_buffer_offset_alignment, 1024);
    }

    /// The table of what goes first; never the shadows.
    #[test]
    fn classic_gives_up_in_its_order() {
        let on = |textures, layers| {
            Classic::on(&wgpu::Limits {
                max_sampled_textures_per_shader_stage: textures,
                max_texture_array_layers: layers,
                ..wgpu::Limits::downlevel_defaults()
            })
        };
        // The basic card has everything but the sun, which is not said: a map
        // that asks for one has its lamps.
        let basic = on(16, 256);
        assert_eq!(
            Classic {
                layers: 2048,
                sun: true,
                ..basic
            },
            Classic::ALL
        );
        assert_eq!(basic.told(), None);
        assert!(!basic.sun && on(17, 256).sun);
        let parts = |c: Classic| [c.water_fires, c.effects, c.fog];
        let mut had = 3;
        for textures in (12..=16).rev() {
            let c = on(textures, 256);
            let has = parts(c).iter().filter(|p| **p).count();
            assert!(has <= had && c.shadows == 8, "{textures}: {c:?}");
            // The first of the table go first.
            assert!(parts(c).windows(2).all(|w| w[0] <= w[1]), "{c:?}");
            had = has;
        }
        assert_eq!(had, 0);
        for layers in [14, 20, 48, 64, 255] {
            let c = on(16, layers);
            assert!(c.shadows >= 1 && c.shadows * 6 <= layers, "{c:?}");
            assert!(c.told().is_some());
        }
        println!("{}", on(12, 20).told().unwrap());
    }

    /// Advanced's needs, each short by one.
    #[test]
    fn what_advanced_lacks_is_said() {
        let large = wanted();
        assert_eq!(unmet(&ADVANCED, &large), None);
        // Of a basic card's all but the buffers are enough.
        let mut basic = wgpu::Limits::downlevel_defaults();
        assert!(unmet(&CLASSIC, &basic).unwrap().contains("5 buffers"));
        basic.max_storage_buffers_per_shader_stage = 5;
        assert_eq!(unmet(&CLASSIC, &basic), None);
        let mut small = large.clone();
        small.max_sampled_textures_per_shader_stage = 20;
        let why = unmet(&ADVANCED, &small).unwrap();
        assert_eq!(
            why,
            "it needs 21 textures read at once, and this one has 20"
        );
        small = large.clone();
        small.max_texture_array_layers = 255;
        assert!(unmet(&ADVANCED, &small).unwrap().contains("256 layers"));
    }
}
