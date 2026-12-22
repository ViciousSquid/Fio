//! What the console's `sg`, `hitboxes` and `debugsounds` draw in the 3D
//! view (`engine/view_debug_draw.py`, `engine/sound_debug.py`): lines and
//! translucent fans with their colours, for the debug pass
//! (`passes/debug_draw.rs`). Built by the app where the World is home, and
//! empty (nothing uploaded, nothing drawn) while all three are off.

/// Two ends and a colour with alpha.
pub type Line = [f32; 10];
/// One vertex of a filled triangle and its colour with alpha.
pub type FillVertex = [f32; 7];

/// `_draw_spatial_grid`'s colour, and the height it is drawn at.
pub const GRID_COLOUR: [f32; 4] = [0.0, 0.8, 1.0, 1.0];
pub const GRID_Y: f32 = 1.0;
/// `hitboxes`' pink, and the segments of each of its three circles.
pub const HIT_COLOUR: [f32; 4] = [1.0, 0.08, 0.72, 1.0];
pub const HIT_SEGMENTS: usize = 32;

/// `SOUND_DEBUG_RAYS`: rays fanned about a noise to find where walls cut it.
pub const SOUND_RAYS: usize = 96;
/// `SOUND_DEBUG_MAX_AGE`: seconds a noise is shown.
pub const SOUND_MAX_AGE: f64 = 3.0;
/// `MONSTER_SIGHT_RANGE`: what a noise of loudness 1 carries.
pub const SOUND_REACH: f64 = 1024.0;
/// `SOUND_RISE`: monsters hear from this far above a noise.
pub const SOUND_RISE: f64 = 16.0;
/// `SOUND_DEBUG_FLOOR_LIFT`, clear of the floor's depth.
pub const FLOOR_LIFT: f64 = 4.0;
const FILL_ALPHA: f32 = 0.35;
const OUTLINE_ALPHA: f32 = 0.9;

/// `SOUND_DEBUG_COLORS`.
pub fn sound_colour(source: &str) -> [f32; 3] {
    match source {
        "gunfire" => [1.0, 0.55, 0.05],
        "explosion" => [1.0, 0.12, 0.08],
        "water_enter" | "water_exit" => [0.15, 0.55, 1.0],
        "portal" => [0.65, 0.25, 1.0],
        _ => [1.0, 1.0, 0.3],
    }
}

/// This frame's debug drawing.
#[derive(Default)]
pub struct DebugDraw {
    /// Moves when what is drawn changes.
    pub version: u64,
    /// Lines the scene hides, and lines drawn over it.
    pub lines: Vec<Line>,
    pub over: Vec<Line>,
    /// Triangles, three vertices each, blended (the scene hides them).
    pub fills: Vec<FillVertex>,
}

impl DebugDraw {
    /// Show these from now on (the version moves only when they differ).
    pub fn set(&mut self, lines: Vec<Line>, over: Vec<Line>, fills: Vec<FillVertex>) {
        if (&lines, &over, &fills) != (&self.lines, &self.over, &self.fills) {
            (self.lines, self.over, self.fills) = (lines, over, fills);
            self.version += 1;
        }
    }

    pub fn is_empty(&self) -> bool {
        self.lines.is_empty() && self.over.is_empty() && self.fills.is_empty()
    }
}

fn line(a: [f64; 3], b: [f64; 3], c: [f32; 4]) -> Line {
    [a[0] as f32, a[1] as f32, a[2] as f32, b[0] as f32, b[1] as f32, b[2] as f32, c[0], c[1], c[2], c[3]]
}

/// `_draw_spatial_grid`: the outline of each of the grid's filled cells.
pub fn grid_lines(cells: impl IntoIterator<Item = (i64, i64)>, cell_size: f64, out: &mut Vec<Line>) {
    let mut cells: Vec<_> = cells.into_iter().collect();
    cells.sort_unstable();
    for (cx, cz) in cells {
        let (x0, z0) = (cx as f64 * cell_size, cz as f64 * cell_size);
        let (x1, z1) = (x0 + cell_size, z0 + cell_size);
        let y = f64::from(GRID_Y);
        let ring = [[x0, y, z0], [x1, y, z0], [x1, y, z1], [x0, y, z1]];
        for k in 0..4 {
            out.push(line(ring[k], ring[(k + 1) % 4], GRID_COLOUR));
        }
    }
}

/// `set_grid(world_size, grid_size)`: the editor's ground grid, a line each
/// way every `step` out to `half` from the middle of the world.
pub fn editor_grid(half: i64, step: i64) -> Vec<Line> {
    const GREY: [f32; 4] = [0.2, 0.2, 0.2, 1.0];
    if step <= 0 || half <= 0 {
        return Vec::new();
    }
    let s = half as f64;
    (0..=2 * half / step)
        .flat_map(|k| {
            let i = (k * step - half) as f64;
            [line([-s, 0.0, i], [s, 0.0, i], GREY), line([i, 0.0, -s], [i, 0.0, s], GREY)]
        })
        .collect()
}

/// `hitboxes`: a sphere as three circles, one in each plane.
pub fn sphere_lines(centre: [f64; 3], radius: f64, out: &mut Vec<Line>) {
    let at = |plane: usize, k: usize| {
        let (s, c) = (std::f64::consts::TAU * (k % HIT_SEGMENTS) as f64 / HIT_SEGMENTS as f64).sin_cos();
        let mut p = centre;
        let [i, j] = [[0, 1], [0, 2], [1, 2]][plane];
        p[i] += c * radius;
        p[j] += s * radius;
        p
    };
    for plane in 0..3 {
        for k in 0..HIT_SEGMENTS {
            out.push(line(at(plane, k), at(plane, k + 1), HIT_COLOUR));
        }
    }
}

/// A noise to show (`get_recent_noise_events`' row).
#[derive(Clone, Debug)]
pub struct Noise<'a> {
    pub time: f64,
    pub source: &'a str,
    pub pos: [f64; 3],
    pub loudness: f64,
}

struct Fan {
    time: f64,
    source: String,
    centre: [f64; 3],
    rim: Vec<[f64; 3]>,
}

/// `SoundReachOverlay`: the floor each live noise carries over, worked out
/// once a noise; a frame only fades and packs them.
#[derive(Default)]
pub struct SoundReach {
    fans: Vec<Fan>,
    /// Outlines worked out so far (tests count them).
    pub computed: usize,
}

impl SoundReach {
    /// Bring the fans to `noises`. `ray(origin, directions, reach)` gives
    /// how far each direction gets before a wall; `floor(x, z, y)` the
    /// floor below a point.
    pub fn sync(
        &mut self,
        noises: &[Noise<'_>],
        ray: impl Fn([f64; 3], &[[f64; 3]], f64) -> Vec<f64>,
        floor: impl Fn(f64, f64, f64) -> Option<f64>,
    ) {
        self.fans.retain(|f| noises.iter().any(|n| n.time == f.time && n.source == f.source));
        for n in noises {
            if self.fans.iter().any(|f| f.time == n.time && f.source == n.source) {
                continue;
            }
            let dirs: Vec<[f64; 3]> = (0..SOUND_RAYS)
                .map(|k| {
                    let (s, c) = (std::f64::consts::TAU * k as f64 / SOUND_RAYS as f64).sin_cos();
                    [c, 0.0, s]
                })
                .collect();
            let reach = SOUND_REACH * n.loudness;
            let [x, y, z] = n.pos;
            let dist = ray([x, y + SOUND_RISE, z], &dirs, reach);
            let y = floor(x, z, y).unwrap_or(y) + FLOOR_LIFT;
            let rim = dirs.iter().zip(dist).map(|(d, r)| {
                let r = r.min(reach);
                [x + d[0] * r, y, z + d[2] * r]
            });
            self.fans.push(Fan { time: n.time, source: n.source.to_string(), centre: [x, y, z], rim: rim.collect() });
            self.computed += 1;
        }
    }

    pub fn clear(&mut self) {
        self.fans.clear();
    }

    /// The live noises at `now`, faded with age: a filled fan and its rim.
    pub fn draw(&self, now: f64, lines: &mut Vec<Line>, fills: &mut Vec<FillVertex>) {
        for f in &self.fans {
            let fade = (1.0 - (now - f.time) / SOUND_MAX_AGE).min(1.0) as f32;
            if fade <= 0.0 {
                continue;
            }
            let [r, g, b] = sound_colour(&f.source);
            let v = |p: [f64; 3]| [p[0] as f32, p[1] as f32, p[2] as f32, r, g, b, FILL_ALPHA * fade];
            for k in 0..f.rim.len() {
                let (p, q) = (f.rim[k], f.rim[(k + 1) % f.rim.len()]);
                fills.extend([v(f.centre), v(p), v(q)]);
                lines.push(line(p, q, [r, g, b, OUTLINE_ALPHA * fade]));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_grid_cell_is_its_four_edges() {
        let mut out = Vec::new();
        grid_lines([(1, -1), (0, 0)], 128.0, &mut out);
        assert_eq!(out.len(), 8);
        assert_eq!(out[0], [0.0, 1.0, 0.0, 128.0, 1.0, 0.0, 0.0, 0.8, 1.0, 1.0]);
        assert_eq!(out[4][..6], [128.0, 1.0, -128.0, 256.0, 1.0, -128.0]);
    }

    #[test]
    fn a_hit_sphere_is_three_closed_circles_on_it() {
        let mut out = Vec::new();
        sphere_lines([10.0, 20.0, 30.0], 5.0, &mut out);
        assert_eq!(out.len(), 3 * HIT_SEGMENTS);
        for l in &out {
            let d = [l[0] - 10.0, l[1] - 20.0, l[2] - 30.0];
            assert!(((d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt() - 5.0).abs() < 1e-4);
        }
        assert_eq!(out[HIT_SEGMENTS - 1][3..6], out[0][..3], "closed");
    }

    /// A wall cuts the rim, the disc lies on the floor, an outline is worked
    /// out once, and it fades to nothing at `SOUND_MAX_AGE`.
    #[test]
    fn a_noise_is_cut_by_walls_and_fades() {
        let mut s = SoundReach::default();
        let shot = [Noise { time: 1.0, source: "gunfire", pos: [0.0, 50.0, 0.0], loudness: 1.0 }];
        let ray = |o: [f64; 3], d: &[[f64; 3]], reach: f64| {
            assert_eq!(o[1], 66.0);
            d.iter().map(|d| if d[0] > 0.5 { 100.0 } else { reach * 2.0 }).collect::<Vec<_>>()
        };
        s.sync(&shot, ray, |_, _, _| Some(8.0));
        s.sync(&shot, ray, |_, _, _| Some(8.0));
        assert_eq!(s.computed, 1);
        let (mut lines, mut fills) = (Vec::new(), Vec::new());
        s.draw(2.5, &mut lines, &mut fills);
        assert_eq!((lines.len(), fills.len()), (SOUND_RAYS, 3 * SOUND_RAYS));
        assert_eq!(lines[0][..3], [100.0, 12.0, 0.0], "the wall's distance, on the floor");
        assert_eq!(lines[SOUND_RAYS / 2][0], -1024.0, "the open side: its whole reach");
        assert!((lines[0][9] - 0.45).abs() < 1e-6 && (fills[0][6] - 0.175).abs() < 1e-6, "half faded");
        lines.clear();
        s.draw(4.0, &mut lines, &mut fills);
        assert!(lines.is_empty());
        s.sync(&[], ray, |_, _, _| None);
        assert!(s.fans.is_empty());
    }

    #[test]
    fn the_version_moves_only_with_what_is_drawn() {
        let mut d = DebugDraw::default();
        d.set(Vec::new(), Vec::new(), Vec::new());
        assert_eq!(d.version, 0);
        d.set(vec![[0.0; 10]], Vec::new(), Vec::new());
        d.set(vec![[0.0; 10]], Vec::new(), Vec::new());
        assert_eq!(d.version, 1);
        assert!(!d.is_empty());
    }
}
