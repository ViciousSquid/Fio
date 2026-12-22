//! The System Monitor's frame times (`engine/sysmon.py`): the last 60
//! intervals for the graph, and the smoothed frame time and FPS, shown five
//! times a second.

/// `GRAPH_POINTS`.
pub const POINTS: usize = 60;
/// `DISPLAY_SMOOTHING_SECONDS`, `DISPLAY_REFRESH_INTERVAL_SEC`.
const SMOOTH: f64 = 0.5;
const REFRESH: f64 = 0.2;
/// The editor draws only when something changes: a longer gap between two
/// frames is the editor waiting, not a slow frame.
const IDLE: f64 = 0.25;

#[derive(Default)]
pub struct FrameTimes {
    /// Milliseconds, oldest first.
    times: std::collections::VecDeque<f64>,
    last: Option<f64>,
    smooth: Option<(f64, f64)>,
    shown: (f64, f64),
    shown_at: Option<f64>,
}

impl FrameTimes {
    /// A frame was drawn at `now` (seconds).
    pub fn frame(&mut self, now: f64) {
        let gap = self.last.replace(now).map(|l| now - l);
        if let Some(gap) = gap.filter(|g| *g > 0.0 && *g < IDLE) {
            self.record(gap * 1000.0);
        }
        if self.shown_at.is_none_or(|t| now - t >= REFRESH) {
            self.shown = self.smooth.unwrap_or_default();
            self.shown_at = Some(now);
        }
    }

    /// `record_frame_time(delta_ms)`.
    fn record(&mut self, ms: f64) {
        if self.times.len() == POINTS {
            self.times.pop_front();
        }
        self.times.push_back(ms);
        let fps = 1000.0 * self.times.len() as f64 / self.times.iter().sum::<f64>();
        let a = 1.0 - (-ms / (1000.0 * SMOOTH)).exp();
        self.smooth = Some(match self.smooth {
            None => (ms, fps),
            Some((m, f)) => (m + a * (ms - m), f + a * (fps - f)),
        });
    }

    /// The frame time and FPS to show.
    pub fn shown(&self) -> (f64, f64) {
        self.shown
    }

    /// The graph: each frame's height, 0 at the bottom to 1 for the slowest
    /// (or 16.67 ms, if every frame was faster).
    pub fn graph(&self) -> Vec<f32> {
        let most = self.times.iter().copied().fold(16.67, f64::max);
        self.times.iter().map(|t| (t / most) as f32).collect()
    }
}

/// How many times a second a count that was `then` and is `now` goes up;
/// `None` when it went back (another Play).
pub fn rate(then: (f64, u64), now: (f64, u64)) -> Option<f64> {
    let (dt, n) = (now.0 - then.0, now.1.checked_sub(then.1)?);
    (dt > 0.0).then(|| n as f64 / dt)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Values from Python's `SysMon.record_frame_time`.
    #[test]
    fn frame_times_smooth_as_in_python() {
        let mut t = FrameTimes::default();
        for ms in [16.0, 20.0, 8.0, 40.0] {
            t.record(ms);
        }
        let (ms, fps) = t.smooth.unwrap();
        assert!((ms - 17.870475).abs() < 1e-3 && (fps - 61.191779).abs() < 1e-3, "{ms} {fps}");
        assert_eq!(t.graph(), [0.4, 0.5, 0.2, 1.0]);
    }

    #[test]
    fn a_wait_is_not_a_frame() {
        let mut t = FrameTimes::default();
        t.frame(1.0);
        t.frame(9.0);
        t.frame(9.016);
        assert_eq!(t.times.len(), 1);
        for k in 0..300 {
            t.frame(9.02 + f64::from(k) * 0.01);
        }
        assert_eq!(t.times.len(), POINTS);
        assert!((t.shown().0 - 10.0).abs() < 1.0);
        assert_eq!(rate((1.0, 10), (3.0, 130)), Some(60.0));
        assert_eq!(rate((1.0, 10), (3.0, 0)), None);
    }
}
