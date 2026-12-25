//! `radiosity` as the environment holds it (hd_env.rs), on a real device (a
//! software one will do): what it makes, when it makes it again, and that
//! off it leaves nothing; and, ignored, what it costs.

use super::*;
use fio_app::shadow_maps::box_tris;
use fio_app::sky::SkyView;

fn device() -> Option<(wgpu::Device, crate::uploads::Queue)> {
    let instance = wgpu::Instance::default();
    let adapter = pollster::block_on(instance.request_adapter(&Default::default())).ok()?;
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default())).ok()?;
    let queue = crate::uploads::Queue::new(&device, queue);
    Some((device, queue))
}

fn root() -> std::path::PathBuf {
    format!("{}/../..", env!("CARGO_MANIFEST_DIR")).into()
}

fn caster(lo: [f32; 3], hi: [f32; 3]) -> Arc<Caster> {
    let half = [0, 1, 2].map(|a| f64::from(hi[a] - lo[a]) * 0.5);
    let center = [0, 1, 2].map(|a| f64::from(lo[a] + hi[a]) * 0.5);
    Arc::new(Caster {
        center,
        reach: half[0].max(half[1]).max(half[2]),
        lo,
        hi,
        tris: box_tris(center, half),
        picture: Vec::new(),
    })
}

/// A floor and a roof over half of it, red on every side.
struct Room {
    env: HdEnv,
    device: wgpu::Device,
    queue: crate::uploads::Queue,
    casters: Vec<Arc<Caster>>,
    asked: std::cell::Cell<usize>,
    now: f64,
}

impl Room {
    fn new() -> Option<Room> {
        let (device, queue) = device()?;
        Some(Room {
            env: HdEnv::new(
                &crate::later::Device::new(&device),
                &queue,
                no_clouds(&device, &queue),
            ),
            device,
            queue,
            casters: vec![
                caster([-256.0, -16.0, -256.0], [256.0, 0.0, 256.0]),
                caster([-256.0, 128.0, -256.0], [0.0, 144.0, 256.0]),
            ],
            asked: Default::default(),
            now: 0.0,
        })
    }

    fn sync(&mut self, bounces: Option<Bounces>) -> bool {
        let surfaces = || {
            self.asked.set(self.asked.get() + 1);
            (vec![None; 2], Vec::new())
        };
        let bounce = bounces.map(|bounces| Bounce {
            bounces,
            surfaces: &surfaces,
        });
        let casters = self.casters.iter();
        let (d, q) = (&self.device, &self.queue);
        self.env
            .sync_volume(d, q, Sky::Panorama, casters, bounce, [0.0; 3], self.now)
    }

    /// As frames go by, until the volume is what is asked for.
    fn settle(&mut self, bounces: Option<Bounces>) -> usize {
        let mut made = 0;
        for _ in 0..2000 {
            self.now += 0.05;
            made += usize::from(self.sync(bounces));
            if !self.env.pending {
                return made;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        panic!("the volume never came");
    }

    /// How the uniform says the volume is read.
    fn mode(&self) -> f32 {
        let look = Look::default();
        self.env.uniforms(Sky::Panorama, &look, false, false, 0.0)[3]
    }
}

#[test]
fn off_there_is_nothing_of_it_and_on_it_is_made_once() {
    let Some(mut room) = Room::new() else { return };
    // Off: as it was, and the surfaces are not asked for.
    assert_eq!(room.settle(None), 1);
    assert_eq!((room.mode(), room.asked.get()), (1.0, 0));
    assert_eq!(room.settle(None), 0);
    let format = |r: &Room| r.env.vol_view.texture().format();
    assert_eq!(format(&room), wgpu::TextureFormat::Rg16Float);
    let bytes = |r: &Room| r.env.vol_view.texture().size();
    let size = bytes(&room);
    let dark = |r: &Room| {
        let t = r.env.bounce_view.texture();
        (t.size().width, t.size().depth_or_array_layers, t.format())
    };
    let none = (1, 1, wgpu::TextureFormat::Rg11b10Ufloat);
    assert_eq!(dark(&room), none);
    // On: a second volume beside it, of half as many cells each way, for
    // each of six sides; and that whatever the number.
    let small = (
        size.width.div_ceil(2),
        size.depth_or_array_layers.div_ceil(2) * 6,
        none.2,
    );
    let mut asked = 0;
    for bounces in [1, 2, 8] {
        assert_eq!(room.settle(Some((bounces, None))), 1);
        asked += 1;
        assert_eq!((room.mode(), room.asked.get()), (5.0, asked));
        assert_eq!(
            (format(&room), bytes(&room)),
            (wgpu::TextureFormat::Rg16Float, size)
        );
        assert_eq!(dark(&room), small);
        for _ in 0..5 {
            assert_eq!(room.settle(Some((bounces, None))), 0);
        }
    }
    // The sun shone, and moved: made again, once each.
    let sun = |x| Some((8, radiosity::Sun::new([x, 0.8, 0.0], [3.0; 3], [1.0; 3])));
    assert_eq!(room.settle(sun(0.6)), 1);
    assert_eq!(room.settle(sun(0.6)), 0);
    assert_eq!(room.settle(sun(-0.6)), 1);
    assert_eq!(room.asked.get(), asked + 2);
    // Off again: nothing is left.
    assert_eq!(room.settle(None), 1);
    assert_eq!((room.mode(), room.asked.get()), (1.0, asked + 2));
    assert_eq!(dark(&room), none);
    assert!(room.env.colourless.is_empty());
}

/// Without `radiosity` the volume's texels are the light's own, to the bit.
#[test]
fn off_the_texels_are_the_lights() {
    let casters = [
        caster([-256.0, -16.0, -256.0], [256.0, 0.0, 256.0]),
        caster([-256.0, 128.0, -256.0], [0.0, 144.0, 256.0]),
    ];
    let grid = skylight::grid_for([-256.0, -16.0, -256.0], [256.0, 144.0, 256.0], None);
    let solids: Vec<_> = casters
        .iter()
        .filter_map(|c| skylight::solid_of(c))
        .collect();
    let solid = skylight::voxelise(&solids, &grid);
    let light = skylight::spread(&solid, &grid, skylight::SPREAD);
    let texels = skylight::texels(&light, &solid);
    let was: Vec<u16> = texels.iter().flatten().map(|v| f16_bits(*v)).collect();
    let is = make_volume(&grid, &casters, None).texels;
    assert!(bytemuck::cast_slice::<u32, u16>(&is) == was);
}

/// A sky cycle fades from one panorama to the next: the bounce is a share
/// of whatever the sky's light is, and nothing is made again.
#[test]
fn a_sky_cycle_does_not_remake_it() {
    let Some(mut room) = Room::new() else { return };
    let sky_of = |name: &str| format!("assets/backgrounds/{name}_panorama.webp");
    let (day, dusk) = (sky_of("city_day"), sky_of("city_dusk"));
    let mut sky = SkyView::default();
    sky.panoramas.wait = true;
    sky.panoramas.set_root(&root());
    sky.panoramas.want(&[&day, &dusk]);
    sky.frame = fio_app::sky::SkyFrame {
        base: day.clone(),
        next: dusk,
        exposure_sky: day,
        ..Default::default()
    };
    let look = Look {
        sky: Sky::Panorama,
        sun: Some(fio_app::hd::Sun {
            dir: [0.6, 0.8, 0.0],
            rgb: [3.0, 2.8, 2.5],
        }),
        ..Default::default()
    };
    let (mut made, mut skies) = (0, 0);
    for step in 0..=16 {
        sky.frame.blend = step as f32 / 16.0;
        let (d, q) = (room.device.clone(), room.queue.clone());
        let env = &mut room.env;
        skies += usize::from(env.sync_map(&d, &q, 0.0, [0.0; 3], &look, &sky, [0.0; 3]));
        let sun = room.env.bounce_sun(&look);
        assert!(sun.is_some());
        made += room.settle(Some((2, sun)));
    }
    assert_eq!((made, skies, room.asked.get()), (1, 17, 1));
}

/// What a volume costs, off and on: `FIO_MAP=/a/map.json cargo test
/// --release -p fio-app --bin fio-app volume_cost -- --ignored --nocapture`.
#[test]
#[ignore]
fn volume_cost() {
    use std::time::Instant;
    let path = std::env::var("FIO_MAP").expect("FIO_MAP");
    let mut ed = fio_editor::Editor::open(
        std::path::Path::new(&path),
        fio_editor::default_registry(None),
        fio_entities::EntityContext::deterministic(),
    )
    .expect("open");
    let mut textures = fio_app::textures::Textures::new(&root());
    textures.wait();
    let mut scene = fio_app::scene::Scene::new();
    scene.textures = Some(textures);
    scene.sync(&mut ed.world, &[]);
    scene.textures.as_mut().unwrap().wait();
    let ms = |t: Instant| t.elapsed().as_secs_f64() * 1e3;
    let t = Instant::now();
    scene.set_radiosity(true);
    let skins_ms = ms(t);
    let casters: Vec<_> = scene.standing_shadow_casters().cloned().collect();
    let (mut low, mut high) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for c in &casters {
        for a in 0..3 {
            low[a] = low[a].min(f64::from(c.lo[a]));
            high[a] = high[a].max(f64::from(c.hi[a]));
        }
    }
    let grid = skylight::grid_for(low.map(f64::floor), high.map(f64::ceil), Some([0.0; 3]));
    let cells = grid.shape.iter().product::<usize>();
    let sun = radiosity::Sun::new([0.6, 0.7, 0.4], [3.0; 3], [1.0; 3]);
    let t = Instant::now();
    let gather = || {
        let means = scene.textures.as_ref().unwrap().means().to_vec();
        let skins: Vec<_> = scene.standing_skins().map(|s| s.cloned()).collect();
        (skins, means)
    };
    let worn = gather().0.iter().flatten().count();
    let gather_ms = ms(t);
    let best = |f: &dyn Fn() -> Volume| {
        let mut all: Vec<f64> = Vec::new();
        for _ in 0..7 {
            let t = Instant::now();
            std::hint::black_box(f());
            all.push(ms(t));
        }
        all.sort_by(f64::total_cmp);
        (all[0], all[3])
    };
    let bounced = make_volume(&grid, &casters, Some(((8, sun), gather())))
        .bounced
        .unwrap();
    println!(
        "{path}: {} casters, {:?} cells of {} = {cells}; {} KB, and {} KB with bounces, of which 8 are {}\n  \
         switching on: colours of {worn} brushes {skins_ms:.2} ms, {} KB; handing them over {gather_ms:.2} ms",
        casters.len(),
        grid.shape,
        grid.cell,
        cells * 4 / 1024,
        bounced.texels.len() * 4 / 1024,
        bounced.bounces,
        worn * (std::mem::size_of::<radiosity::Skin>() + 16) / 1024,
    );
    for bounces in [0, 1, 2, 4, 8] {
        let on = |sun| (bounces > 0).then(|| ((bounces, sun), gather()));
        let (plain, sunny) = (
            best(&|| make_volume(&grid, &casters, on(None))),
            best(&|| make_volume(&grid, &casters, on(sun))),
        );
        println!(
            "  {bounces} bounces (best / median of 7): {:.1} / {:.1} ms, with a sun {:.1} / {:.1}",
            plain.0, plain.1, sunny.0, sunny.1
        );
    }
}
