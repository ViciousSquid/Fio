//! The System Monitor's figures (F3, `engine/sysmon.py`): the last sixty
//! frame intervals for its graph, and the readouts smoothed over half a
//! second and shown anew five times a second. The panel: `sysmon_ui.rs`.

/// `GRAPH_POINTS`.
pub const POINTS: usize = 60;
/// `DISPLAY_SMOOTHING_SECONDS`, `DISPLAY_REFRESH_INTERVAL_SEC`.
const SMOOTHING: f64 = 0.5;
const REFRESH: f64 = 0.2;
/// The panel's layout.
pub const WIDTH: f32 = 360.0;
pub const HEADER: f32 = 23.0;
pub const EXPANDED: f32 = 248.0;
pub const GRAPH: [f32; 2] = [351.0, 45.0];
pub const GAP: f32 = 4.0;
pub const COLLAPSED: f32 = HEADER + GAP + GRAPH[1] + GAP + 1.0;
pub const LINE: f32 = 18.0;
pub const MARGIN: f32 = 9.0;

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
    pub fn vram(&self) -> String {
        let mb = |b: u64| b as f64 / (1024.0 * 1024.0);
        match self.memory {
            Some([used, held]) => format!("VRAM:     {:.0} MB (reserved: {:.0} MB)", mb(used), mb(held)),
            None => "VRAM:     N/A".into(),
        }
    }

    /// `Culled: X%`, of the brushes.
    pub fn culled(&self) -> String {
        let [all, seen] = self.brushes;
        let gone = 100.0 * all.saturating_sub(seen) as f64 / all.max(1) as f64;
        format!("Culled: {gone:.1}%")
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
        assert!((g[0][1] - 27.0).abs() < 1e-4);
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
    fn counts_read_as_python_writes_them() {
        let c = Counts { brushes: [200, 50], ..Default::default() };
        assert_eq!(c.culled(), "Culled: 75.0%");
        assert_eq!(Counts::default().culled(), "Culled: 0.0%");
        assert_eq!(c.vram(), "VRAM:     N/A");
    }
}
