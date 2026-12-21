//! Frame timings (`engine/kiosk_surface.py`, `PresentationStats`), what the console's
//! `r_presentation` prints. Python keeps one record a presentation path
//! (the 3D view inside Qt's window, the native kiosk window); Rust Fio has
//! the one: its window, presented by the render thread.

use std::collections::VecDeque;

/// Frames kept.
pub const KEPT: usize = 1200;

/// One presented frame, in milliseconds and seconds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Frame {
    /// When it was presented (seconds, any epoch).
    pub at: f64,
    /// Recording and submitting it; acquiring and presenting its image.
    pub render_ms: f64,
    pub present_ms: f64,
    /// From the frame's start on the UI thread to its presentation.
    pub latency_ms: f64,
    /// Play's tick it shows (0: not in Play).
    pub serial: u64,
}

#[derive(Default)]
pub struct PresentStats {
    frames: VecDeque<Frame>,
}

/// `_pct(values, q)`: of sorted values; 0 of none.
fn pct(sorted: &[f64], q: f64) -> f64 {
    let n = sorted.len();
    if n == 0 {
        return 0.0;
    }
    sorted[(n - 1).min((n as f64 * q) as usize)]
}

impl PresentStats {
    pub fn record(&mut self, f: Frame) {
        if self.frames.len() == KEPT {
            self.frames.pop_front();
        }
        self.frames.push_back(f);
    }

    pub fn clear(&mut self) {
        self.frames.clear();
    }

    /// `report()`'s line for the path `name`.
    pub fn report(&self, name: &str) -> String {
        if self.frames.is_empty() {
            return format!("{name:<6}  no frames recorded");
        }
        let sorted = |f: &dyn Fn(&Frame) -> f64| {
            let mut v: Vec<f64> = self.frames.iter().map(f).collect();
            v.sort_by(f64::total_cmp);
            v
        };
        let pairs = || self.frames.iter().zip(self.frames.iter().skip(1));
        let mut gaps: Vec<f64> = pairs().map(|(a, b)| (b.at - a.at) * 1000.0).collect();
        gaps.sort_by(f64::total_cmp);
        let median = pct(&gaps, 0.5);
        let doubled = gaps.iter().filter(|g| median > 0.0 && **g > 1.5 * median).count();
        let fps = if median > 0.0 { 1000.0 / median } else { 0.0 };
        // Play's ticks between frames: the same one shown twice, or passed by.
        let (mut same, mut skipped) = (0u64, 0u64);
        for (a, b) in pairs().filter(|(a, b)| a.serial > 0 && b.serial > 0) {
            match b.serial.saturating_sub(a.serial) {
                0 => same += 1,
                n => skipped += n - 1,
            }
        }
        let (render, present, latency) = (sorted(&|f| f.render_ms), sorted(&|f| f.present_ms), sorted(&|f| f.latency_ms));
        format!(
            "{name:<6}  {:4} frames  {fps:5.1} fps  interval p50 {median:.2} p99 {:.2} ms  doubled {doubled}  render {:.2} ms  present p50 {:.2} p95 {:.2} ms  latency p50 {:.2} ms  duplicates {same}  skipped {skipped}",
            self.frames.len(),
            pct(&gaps, 0.99),
            pct(&render, 0.5),
            pct(&present, 0.5),
            pct(&present, 0.95),
            pct(&latency, 0.5),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_are_reported_as_pythons_line() {
        let mut s = PresentStats::default();
        assert_eq!(s.report("window"), "window  no frames recorded");
        for (at, serial) in [(0.0, 1), (0.01, 1), (0.02, 2), (0.05, 5)] {
            s.record(Frame { at, render_ms: 4.0, present_ms: 1.0, latency_ms: 8.0, serial });
        }
        assert_eq!(
            s.report("window"),
            "window     4 frames  100.0 fps  interval p50 10.00 p99 30.00 ms  doubled 1  render 4.00 ms  present p50 1.00 p95 1.00 ms  latency p50 8.00 ms  duplicates 1  skipped 2"
        );
        for i in 0..KEPT + 5 {
            s.record(Frame { at: i as f64, ..Default::default() });
        }
        assert!(s.report("window").contains("1200 frames"));
        s.clear();
        assert_eq!(s.report("window"), "window  no frames recorded");
    }
}
