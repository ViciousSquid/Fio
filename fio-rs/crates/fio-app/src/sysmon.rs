//! The System Monitor's figures (F3, `engine/sysmon.py`): the last sixty
//! frame intervals for its graph, and the readouts, which are the FPS
//! counter's (`present_stats.rs`): frames that reached the window. The panel: `sysmon_ui.rs`.

/// `GRAPH_POINTS`.
pub const POINTS: usize = 60;
/// The frame time at the graph's top, in ms: 30 FPS.
const TOP: f32 = 1000.0 / 30.0;
/// The panel's layout: a quarter of the room of Python's (owner,
/// 2026-12-23: "too large, not compact enough").
pub const WIDTH: f32 = 180.0;
pub const HEADER: f32 = 18.0;
pub const GAP: f32 = 3.0;
pub const GRAPH: [f32; 2] = [WIDTH - 2.0 * GAP, 24.0];
pub const LINE: f32 = 14.0;
pub const MARGIN: f32 = 6.0;

/// Its height with `lines` lines under the graph.
pub fn height(lines: usize) -> f32 {
    HEADER + GAP + GRAPH[1] + GAP + lines as f32 * LINE + if lines > 0 { GAP } else { 0.0 }
}

#[derive(Default)]
pub struct Frames {
    /// Times between frames shown, in ms, the oldest first.
    ring: std::collections::VecDeque<f32>,
    last: Option<f64>,
    /// The mean frame time in ms and the FPS.
    pub shown: [f64; 2],
}

impl Frames {
    /// A frame reached the window at `now`; `fps`: how many did in a second
    /// (`PresentStats::fps_shown`, the FPS counter's own number).
    pub fn frame(&mut self, now: f64, fps: f64) {
        if let Some(before) = self.last.replace(now) {
            if now > before {
                if self.ring.len() == POINTS {
                    self.ring.pop_front();
                }
                self.ring.push_back(((now - before) * 1000.0) as f32);
            }
        }
        self.shown = [if fps > 0.0 { 1000.0 / fps } else { 0.0 }, fps];
    }

    /// The graph's points in a box of [`GRAPH`]'s size, from its top left: a
    /// place for each of the last sixty frames shown, the newest at the right
    /// edge, so that it moves on by one place with every frame. Its scale stays:
    /// a frame time is always at the same height, 16.67 ms (60 FPS) in the
    /// middle, and 33.33 ms and all above it at the top.
    pub fn graph(&self) -> Vec<[f32; 2]> {
        let step = GRAPH[0] / (POINTS - 1) as f32;
        let empty = POINTS - self.ring.len();
        let at = |(i, ms): (usize, &f32)| {
            [
                (empty + i) as f32 * step,
                GRAPH[1] * (1.0 - (ms / TOP).min(1.0)),
            ]
        };
        self.ring.iter().enumerate().map(at).collect()
    }
}

/// What the expanded panel lists, worked out once a second
/// (`_rebuild_stats_cache`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Counts {
    /// Bytes of GPU memory in use and reserved, where the driver's API says.
    pub memory: Option<[u64; 2]>,
    pub things: usize,
    pub passes: u32,
    pub brushes: [usize; 2],
    pub tris: [usize; 2],
    pub tps: f64,
}

impl Counts {
    /// The lines under the first, as name and value: what is in view, of
    /// all there is. Nothing is said of what is not known.
    pub fn lines(&self) -> Vec<(&'static str, String)> {
        let of = |[all, seen]: [usize; 2]| format!("{seen} / {all}");
        let mut lines = vec![
            ("Brushes", of(self.brushes)),
            ("Culled", format!("{:.0}%", self.culled())),
            ("Tris", of(self.tris)),
            ("Things", self.things.to_string()),
            ("Passes", self.passes.to_string()),
        ];
        if let Some([used, held]) = self.memory {
            let mb = |b: u64| b as f64 / (1024.0 * 1024.0);
            lines.push(("VRAM", format!("{:.0} / {:.0} MB", mb(used), mb(held))));
        }
        lines
    }

    /// How many of the brushes are out of view, in a hundred.
    pub fn culled(&self) -> f64 {
        let [all, seen] = self.brushes;
        100.0 * all.saturating_sub(seen) as f64 / all.max(1) as f64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every point is a frame's own time, one place for each frame, at the
    /// height that its time always has.
    #[test]
    fn the_graph_is_of_the_last_sixty_frames_each_at_its_time() {
        let (mut f, mut t) = (Frames::default(), 0.0);
        f.frame(t, 0.0);
        assert!(f.graph().is_empty());
        let times: Vec<f64> = (0..200)
            .map(|i| [16.0, 8.0, 1000.0 / 60.0, 25.0, 90.0][i * 3 % 5])
            .collect();
        let step = GRAPH[0] / 59.0;
        for (i, ms) in times.iter().enumerate() {
            t += ms / 1000.0;
            f.frame(t, 50.0);
            let g = f.graph();
            assert_eq!(g.len(), (i + 1).min(60));
            for (back, p) in g.iter().rev().enumerate() {
                let high = (times[i - back] as f32 * 30.0 / 1000.0).min(1.0);
                assert!(
                    (p[0] - (GRAPH[0] - back as f32 * step)).abs() < 1e-3,
                    "{i} {back}"
                );
                assert!((p[1] - GRAPH[1] * (1.0 - high)).abs() < 1e-3, "{i} {back}");
            }
        }
        assert_eq!(f.shown, [20.0, 50.0]);
    }

    #[test]
    fn counts_say_what_is_in_view() {
        let mut c = Counts {
            brushes: [200, 50],
            tris: [9, 4],
            things: 3,
            passes: 2,
            ..Default::default()
        };
        let said = |c: &Counts| {
            c.lines()
                .iter()
                .map(|(n, v)| format!("{n} {v}"))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            said(&c),
            [
                "Brushes 50 / 200",
                "Culled 75%",
                "Tris 4 / 9",
                "Things 3",
                "Passes 2"
            ]
        );
        assert_eq!(Counts::default().culled(), 0.0);
        c.memory = Some([10 << 20, 64 << 20]);
        assert_eq!(said(&c)[5], "VRAM 10 / 64 MB");
        assert!(height(c.lines().len() + 1) < 150.0 && height(0) < 50.0);
    }
}
