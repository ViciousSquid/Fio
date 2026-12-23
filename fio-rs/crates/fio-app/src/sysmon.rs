//! The System Monitor's figures (F3, `engine/sysmon.py`): the last sixty
//! frame intervals for its graph, and the readouts smoothed over half a
//! second and shown anew five times a second. The panel: `sysmon_ui.rs`.

/// `GRAPH_POINTS`.
pub const POINTS: usize = 60;
/// `DISPLAY_SMOOTHING_SECONDS`, `DISPLAY_REFRESH_INTERVAL_SEC`.
const SMOOTHING: f64 = 0.5;
const REFRESH: f64 = 0.2;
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
    /// The intervals in ms, the oldest first.
    ring: std::collections::VecDeque<f32>,
    last: Option<f64>,
    fps: f64,
    smooth: Option<[f64; 2]>,
    /// The frame time in ms and the FPS as shown, and since when.
    pub shown: [f64; 2],
    shown_at: Option<f64>,
}

impl Frames {
    /// `record_rendered_frame(timestamp)` and `_refresh_display_values`.
    pub fn frame(&mut self, now: f64) {
        if let Some(before) = self.last.replace(now) {
            if now > before {
                self.interval((now - before) * 1000.0);
            }
        }
        if self.shown_at.is_none_or(|t| now - t >= REFRESH) {
            self.shown = self.smooth.unwrap_or_default();
            self.shown_at = Some(now);
        }
    }

    /// `record_frame_time(delta_ms)`.
    fn interval(&mut self, ms: f64) {
        if self.ring.len() == POINTS {
            self.ring.pop_front();
        }
        self.ring.push_back(ms as f32);
        let sum: f64 = self.ring.iter().map(|&v| f64::from(v)).sum();
        self.fps = 1000.0 * self.ring.len() as f64 / sum;
        let to = [ms, self.fps];
        let alpha = 1.0 - (-ms / (1000.0 * SMOOTHING)).exp();
        let s = self.smooth.get_or_insert(to);
        for (s, to) in s.iter_mut().zip(to) {
            *s += alpha * (to - *s);
        }
    }

    /// The graph's points in a box of [`GRAPH`]'s size, from its top left:
    /// its height is the longest interval kept, 16.67 ms at the least.
    pub fn graph(&self) -> Vec<[f32; 2]> {
        let n = self.ring.len();
        if n < 2 {
            return Vec::new();
        }
        let top = self.ring.iter().fold(16.67f32, |a, &b| a.max(b));
        let step = GRAPH[0] / (n - 1) as f32;
        let at = |(i, ms): (usize, &f32)| [i as f32 * step, GRAPH[1] * (1.0 - ms / top)];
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

    /// The figures `SysMon` shows for the same frame times (15 at 10 ms,
    /// 80 at 20 ms, one of 50 ms; the mean over the ring's sixty).
    #[test]
    fn readouts_match_python() {
        let mut f = Frames::default();
        for ms in std::iter::repeat_n(10.0, 15).chain(std::iter::repeat_n(20.0, 80)).chain([50.0]) {
            f.interval(ms);
        }
        let [ms, fps] = f.smooth.unwrap();
        assert!((f.fps - 48.78048780487805).abs() < 1e-9, "{}", f.fps);
        assert!((ms - 22.486045784908814).abs() < 1e-4, "{ms}");
        assert!((fps - 54.50666356198821).abs() < 1e-4, "{fps}");
        let g = f.graph();
        assert_eq!((g.len(), g[59][1]), (60, 0.0));
        assert!((g[0][1] - GRAPH[1] * 0.6).abs() < 1e-4);
    }

    #[test]
    fn readouts_hold_for_a_fifth_of_a_second() {
        let mut f = Frames::default();
        f.frame(1.0);
        f.frame(1.1);
        assert_eq!(f.shown, [0.0; 2]);
        f.frame(1.25);
        let [ms, fps] = f.shown;
        assert!(ms > 100.0 && ms < 150.0 && fps > 8.0 && fps < 10.0, "{ms} {fps}");
    }

    #[test]
    fn counts_say_what_is_in_view() {
        let mut c = Counts { brushes: [200, 50], tris: [9, 4], things: 3, passes: 2, ..Default::default() };
        let said = |c: &Counts| c.lines().iter().map(|(n, v)| format!("{n} {v}")).collect::<Vec<_>>();
        assert_eq!(said(&c), ["Brushes 50 / 200", "Culled 75%", "Tris 4 / 9", "Things 3", "Passes 2"]);
        assert_eq!(Counts::default().culled(), 0.0);
        c.memory = Some([10 << 20, 64 << 20]);
        assert_eq!(said(&c)[5], "VRAM 10 / 64 MB");
        assert!(height(c.lines().len() + 1) < 150.0 && height(0) < 50.0);
    }
}
