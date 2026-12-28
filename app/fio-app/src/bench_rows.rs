//! `--bench N --bench-rows all` (or some rows' keys): what each value of each
//! row of Settings > Advanced costs in the 3D view as it stands. The rows are
//! switched while Fio runs, as OK in the window does; every value is drawn in
//! rounds, all of them once a round, so that a slow spell of the machine
//! falls on all alike.

use fio_app::antialias::Antialias;
use fio_app::graphics::{Graphics, Knob};
use fio_app::quality::LEVELS;

use crate::App;

/// How often every value has its turn.
const ROUNDS: usize = 3;

struct Case {
    key: &'static str,
    label: String,
    graphics: Graphics,
    shadows: bool,
    best: f64,
}

impl App {
    /// Each value's fastest of `ROUNDS` medians of `n` pictures of `size`,
    /// as a table's rows; and whether the picture is what it was once all is
    /// back. (Not where water or fog moves by the clock.)
    pub(crate) fn run_bench_rows(&mut self, keys: &str, n: u32, size: [u32; 2]) {
        let was = self.scene.graphics;
        let case = |key: &'static str, label: &str, graphics, shadows| Case {
            key,
            label: label.to_string(),
            graphics,
            shadows,
            best: f64::MAX,
        };
        let mut cases = vec![case("Automatic", "", was, true)];
        for r in fio_app::graphics::ROWS.iter() {
            for c in r.choices.iter().filter(|c| !c.stored.is_empty()) {
                let mut g = was;
                g.set(r.knob, c.value);
                if g != was {
                    cases.push(case(r.key, c.label, g, true));
                }
            }
        }
        cases.push(case("shadows_enabled", "Off", was, false));
        for level in LEVELS {
            let all = Graphics::at(level);
            cases.push(case(fio_app::quality::KEY, level.name(), all, true));
        }
        let asked: Vec<&str> = keys.split(',').collect();
        cases.retain(|c| keys == "all" || c.key == "Automatic" || asked.contains(&c.key));
        let mut apart = 0.0f64;
        self.bench_as(was, true);
        let before = self.bench_picture(size);
        for _ in 0..ROUNDS {
            for c in &mut cases {
                self.bench_as(c.graphics, c.shadows);
                let Some(g) = self.gfx.as_mut() else { return };
                let [w, h] = c.graphics.drawn_size(size);
                // (One to warm up: maps and targets made anew.)
                let cams = vec![self.cam; n as usize + 1];
                let mut ms = g.bench_3d(&cams, w, h, false).0.split_off(1);
                ms.sort_by(f64::total_cmp);
                let ms = ms[ms.len() / 2];
                if c.best < f64::MAX {
                    apart = apart.max((ms - c.best).abs() / ms.min(c.best));
                }
                c.best = c.best.min(ms);
            }
        }
        self.bench_as(was, true);
        let after = self.bench_picture(size);
        let base = cases[0].best;
        for c in &cases {
            println!(
                "| {} | {} | {:.1} | {:+.0} % |",
                c.key,
                c.label,
                c.best,
                100.0 * (c.best - base) / base
            );
        }
        println!("apart: {:.0} %", 100.0 * apart);
        let same = if before == after {
            "the same"
        } else {
            "another"
        };
        println!("picture before and after: {same}");
    }

    fn bench_picture(&mut self, size: [u32; 2]) -> Option<Vec<u8>> {
        let [w, h] = self.scene.graphics.drawn_size(size);
        // (The second, with what the first one asked for.)
        let g = self.gfx.as_mut()?;
        g.bench_3d(&[self.cam; 2], w, h, true).1.map(|c| c.rgba)
    }

    fn bench_as(&mut self, graphics: Graphics, shadows: bool) {
        self.scene.set_graphics(graphics);
        if let Some(g) = self.gfx.as_mut() {
            g.set_graphics(graphics);
            g.set_lighting(fio_app::quality::possible(graphics.lighting()));
            g.finish_advanced(self.scene.terrain.enabled());
            g.set_antialias(Antialias::Default.or_row(graphics.get(Knob::Antialiasing)));
            g.set_shadows(shadows, graphics.get(Knob::ShadowSize) as u32);
            g.set_anisotropy(graphics.get(Knob::Anisotropy) as u16);
            g.set_parallax(graphics.get(Knob::Parallax));
            g.set_lod_bias(graphics.get(Knob::LodBias));
        }
        self.sync_scene();
    }
}
