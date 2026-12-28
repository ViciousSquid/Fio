//! `--no-window`: Fio's own 3D view drawn with no window, no display and no
//! event loop. The map is opened, played and drawn by what draws it in the
//! window (`play_frame`, `sync_scene`, the renderer's `draw_views`); only the
//! editor round it is left out, and there is no sound. On macOS nothing comes
//! up in the Dock; on Linux no X server is needed.
//!
//! `fio-app --no-window --map M [--play] [--renderer R] [--frames N]
//! [--view-size WxH] [--camera x,y,z,yaw,pitch --view-shot FILE]
//! [--shot x,y,z,yaw,pitch=FILE ...]`
//!
//! Each `--shot` is one more picture out of the same run: the player (the
//! camera, without `--play`) is put there and N frames later (8, unless
//! `--frames` says) it is taken, so a map is loaded once for any number of
//! them. A FILE that ends in .png is a PNG, any other a PPM.

use crate::gfx::{Capture, ViewJob};
use crate::{gfx_start, App};
use fio_app::graphics::Knob;
use fio_app::texture_budget::Budget;
use std::path::{Path, PathBuf};

/// Frames before a picture, unless `--frames` says: the streaming round the
/// place, the shadows and the probes have come by then.
pub(crate) const FRAMES: u32 = 8;

/// A place to stand, a look (degrees) and the file its picture goes to.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Shot {
    pub(crate) at: Option<[f32; 5]>,
    pub(crate) file: PathBuf,
}

impl Shot {
    /// `x,y,z,yaw,pitch=FILE`.
    pub(crate) fn read(text: &str) -> Result<Shot, String> {
        let wrong = || format!("--shot needs x,y,z,yaw,pitch=FILE, not {text}");
        let (at, file) = text.split_once('=').ok_or_else(wrong)?;
        let at: Result<Vec<f32>, _> = at.split(',').map(|n| n.trim().parse()).collect();
        let at = at.ok().and_then(|n| n.try_into().ok()).ok_or_else(wrong)?;
        if file.is_empty() {
            return Err(wrong());
        }
        Ok(Shot {
            at: Some(at),
            file: file.into(),
        })
    }
}

/// `c` as a PNG where the name says so, else a PPM.
pub(crate) fn write(c: &Capture, file: &Path) -> Result<(), String> {
    if !file
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("png"))
    {
        return c.write_ppm(file).map_err(|e| e.to_string());
    }
    // (The target's alpha is the renderer's own business.)
    let rgb: Vec<u8> = c
        .rgba
        .chunks_exact(4)
        .flat_map(|p| [p[0], p[1], p[2]])
        .collect();
    image::save_buffer(file, &rgb, c.width, c.height, image::ColorType::Rgb8)
        .map_err(|e| e.to_string())
}

impl App {
    /// The renderer with no window to draw to, set as `resumed` sets one.
    fn graphics_unseen(&mut self) -> Result<(), String> {
        let mut gfx = gfx_start::finish_unseen(self.start.take())?;
        let text = self.ui.settings.drawn_text();
        println!("fio-app: {}", fio_app::machine::opened(&gfx.adapter_info));
        self.ui.settings.read_graphics();
        let lighting = fio_app::quality::possible(self.ui.settings.graphics.lighting());
        let wanted = self.ui.settings.edges();
        let antialias = self.fit_gfx(&mut gfx, lighting);
        if antialias != wanted {
            self.log("Warning", antialias.instead_of(wanted));
        }
        let budget = Budget::new(&text, &gfx.adapter_info);
        if let Some(t) = self.scene.textures.as_mut() {
            t.set_budget(budget);
        }
        self.gfx = Some(gfx);
        Ok(())
    }

    /// One frame of the 3D view, as `redraw` makes it.
    pub(crate) fn frame_unseen(&mut self, size: [u32; 2]) -> Result<(), String> {
        self.sim_home();
        if self.playing() {
            self.play_frame(crate::TICK_DT);
            self.sim_home();
        }
        self.sync_scene();
        self.sync_view_limit();
        self.frames += 1;
        let cam = match self.play_cam.filter(|_| self.playing()) {
            Some(c) => c,
            None => self.preview_camera(self.cam),
        };
        let [w, h] = self.scene.graphics.drawn_size(size);
        let wet = self.scene.graphics.on(Knob::LensWater);
        let g = self.gfx.as_mut().ok_or("no renderer")?;
        for (drops, lens) in g.lens_drops.iter_mut().zip([&self.lens, &self.split.lens]) {
            drops.clear();
            if wet {
                drops.extend(lens.rows());
            }
        }
        g.view_texture(0, w, h);
        g.bench_views(&[ViewJob::D3(cam)]);
        match g.trouble.said() {
            Some(why) => Err(why),
            None => Ok(()),
        }
    }

    /// The player (the camera, in Edit) put at `at`.
    fn stand(&mut self, [x, y, z, yaw, pitch]: [f32; 5]) {
        self.sim_home();
        if let Some(s) = self.session.as_mut() {
            let body = &mut s.players.body;
            body.pos = fio_math::Vec3::new(x, y, z);
            body.velocity = Default::default();
            body.angle = std::f64::consts::FRAC_PI_2 - f64::from(yaw).to_radians();
            body.pitch = f64::from(pitch).to_radians();
        }
        self.cam.pos = [x, y, z];
        (self.cam.yaw, self.cam.pitch) = (yaw.to_radians(), pitch.to_radians());
        // Eyes that open here, not ones that come from the place before.
        if let Some(g) = self.gfx.as_mut() {
            g.look_afresh();
        }
    }

    /// The whole run: every picture asked for, one after another.
    pub(crate) fn run_unseen(&mut self, shots: &[Shot], size: [u32; 2]) -> Result<(), String> {
        self.graphics_unseen()?;
        let frames = self.opts.max_frames.unwrap_or(FRAMES).max(1);
        for shot in shots {
            if let Some(at) = shot.at {
                self.stand(at);
            }
            for n in 0..frames {
                self.frame_unseen(size)?;
                let film = self.opts.film.as_ref().filter(|_| n % 2 == 0);
                if let (Some(f), Some(g)) = (film, &self.gfx) {
                    use std::io::Write;
                    let c = g.read_target(0).ok_or("no 3D view")?;
                    let put = f.borrow_mut().write_all(&c.ppm());
                    put.map_err(|e| format!("--film: {e}"))?;
                }
            }
            let g = self.gfx.as_ref().ok_or("no renderer")?;
            let c = g.read_target(0).ok_or("no 3D view")?;
            let name = shot.file.display();
            write(&c, &shot.file).map_err(|e| format!("{name}: {e}"))?;
            println!(
                "fio-app: 3D view written to {name} ({}x{})",
                c.width, c.height
            );
        }
        // `--bench N --bench-rows ...`: what they cost from the last picture's
        // place.
        if let (Some((n, w, h)), Some(keys)) = (self.opts.bench, self.opts.bench_rows.take()) {
            self.run_bench_rows(&keys, n, [w, h]);
        }
        println!("fio-app: rendered {} frames, exiting", self.frames);
        Ok(())
    }
}
