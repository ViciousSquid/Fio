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
    rate: Rate,
}

/// The one count behind every FPS that Fio shows: frames that reached the
/// window, by when they did. Not frames begun, nor how often the UI was laid
/// out: the window may refuse a frame, and one frame may lay it out twice.
#[derive(Default)]
struct Rate {
    /// When the first was presented.
    first: Option<f64>,
    /// Those of the last second, and the one before them.
    at: VecDeque<f64>,
    /// The number as shown, and since when.
    shown: Option<(f64, f64)>,
}

/// How long a number shown stays, to be read: five a second.
const REFRESH: f64 = 0.2;

impl Rate {
    fn presented(&mut self, at: f64) {
        self.first.get_or_insert(at);
        self.at.push_back(at);
        while self.at.get(1).is_some_and(|&t| t <= at - 1.0) {
            self.at.pop_front();
        }
        if self.shown.is_none_or(|(_, since)| at - since >= REFRESH) {
            self.shown = Some((self.fps(), at));
        }
    }

    /// Frames presented in the second up to the last one. In the first second
    /// there was, and where a frame takes longer than one, by the time between.
    fn fps(&self) -> f64 {
        let (Some(first), Some(&last)) = (self.first, self.at.back()) else {
            return 0.0;
        };
        let within = self.at.iter().filter(|&&t| t > last - 1.0).count();
        let (gaps, time) = match within {
            _ if last - first < 1.0 => (within - 1, last - first),
            1 => (1, last - self.at[0]),
            n => return n as f64,
        };
        if time > 0.0 {
            gaps as f64 / time
        } else {
            0.0
        }
    }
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
        self.rate.presented(f.at);
    }

    /// Frames shown in the last second.
    pub fn fps(&self) -> f64 {
        self.rate.fps()
    }

    /// That number as the FPS counter and the System Monitor show it: taken
    /// anew five times a second, so that it can be read.
    pub fn fps_shown(&self) -> f64 {
        self.rate.shown.map_or(0.0, |(fps, _)| fps)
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
        let doubled = gaps
            .iter()
            .filter(|g| median > 0.0 && **g > 1.5 * median)
            .count();
        // Of all that are kept: their number by the time they took.
        let time = self.frames[self.frames.len() - 1].at - self.frames[0].at;
        let fps = if time > 0.0 {
            (self.frames.len() - 1) as f64 / time
        } else {
            0.0
        };
        // Play's ticks between frames: the same one shown twice, or passed by.
        let (mut same, mut skipped) = (0u64, 0u64);
        for (a, b) in pairs().filter(|(a, b)| a.serial > 0 && b.serial > 0) {
            match b.serial.saturating_sub(a.serial) {
                0 => same += 1,
                n => skipped += n - 1,
            }
        }
        let (render, present, latency) = (
            sorted(&|f| f.render_ms),
            sorted(&|f| f.present_ms),
            sorted(&|f| f.latency_ms),
        );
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
            s.record(Frame {
                at,
                render_ms: 4.0,
                present_ms: 1.0,
                latency_ms: 8.0,
                serial,
            });
        }
        assert_eq!(
            s.report("window"),
            "window     4 frames   60.0 fps  interval p50 10.00 p99 30.00 ms  doubled 1  render 4.00 ms  present p50 1.00 p95 1.00 ms  latency p50 8.00 ms  duplicates 1  skipped 2"
        );
        for i in 0..KEPT + 5 {
            s.record(Frame {
                at: i as f64,
                ..Default::default()
            });
        }
        assert!(s.report("window").contains("1200 frames"));
        s.clear();
        assert_eq!(s.report("window"), "window  no frames recorded");
    }

    /// The FPS is the number of frames presented, counted here anew: at an
    /// even rate, an uneven one, through a stall, and over a thousand a second.
    #[test]
    fn the_fps_is_the_number_of_frames_presented() {
        let even = |fps: f64, n: usize| (0..n).map(move |i| (i as f64 + 0.25) / fps);
        let uneven = (0..900).scan(0.0, |t, i| {
            *t += [0.004, 0.031, 0.0167, 0.009][i * 7 % 4];
            Some(*t)
        });
        let stalled = even(144.0, 500).map(|t| if t > 2.0 { t + 0.7 } else { t });
        let runs: [Vec<f64>; 5] = [
            even(60.0, 400).collect(),
            uneven.collect(),
            stalled.collect(),
            even(3000.0, 9000).collect(),
            even(5.0, 30).collect(),
        ];
        for (run, times) in runs.iter().enumerate() {
            let mut s = PresentStats::default();
            for (i, &at) in times.iter().enumerate() {
                let shown = s.fps_shown();
                s.record(Frame {
                    at,
                    ..Default::default()
                });
                assert!(s.fps_shown() == shown || s.fps_shown() == s.fps());
                if at - times[0] >= 1.0 {
                    let counted = times[..=i].iter().filter(|&&t| t > at - 1.0).count();
                    assert_eq!(s.fps(), counted as f64, "run {run}, frame {i}");
                }
            }
        }
        // Before a second has gone by, and with frames longer than one.
        let mut s = PresentStats::default();
        assert_eq!(s.fps(), 0.0);
        for (at, fps) in [(5.0, 0.0), (5.1, 10.0), (5.2, 10.0), (7.7, 0.4), (9.7, 0.5)] {
            s.record(Frame {
                at,
                ..Default::default()
            });
            assert!((s.fps() - fps).abs() < 1e-9, "{at}: {}", s.fps());
        }
        // `r_presentation reset` clears its own figures alone.
        s.clear();
        assert!(s.fps() > 0.0);
    }
}
