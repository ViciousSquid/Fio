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
    /// The world ran: in Play, and not paused.
    pub running: bool,
    /// Nothing was to be drawn before it (the editor at rest): if the time
    /// since the frame before it was long, it is no frame's time.
    pub rested: bool,
}

/// How long a rest is one: moving the mouse asks for a frame at a time, and
/// the editor rests between any two.
const REST: f64 = 0.25;

#[derive(Default)]
pub struct PresentStats {
    frames: VecDeque<Frame>,
    /// Frames presented, and Play's ticks run.
    rate: Rate,
    ticks: Rate,
    total: u64,
    last: Option<f64>,
    /// The FPS as shown, and since when.
    shown: Option<(f64, f64)>,
}

/// How often something happened in a second, counted by the frames that
/// reached the window: the one count behind every FPS and TPS that Fio
/// shows. Not frames begun, nor how often the UI was laid out: the window
/// may refuse a frame, and one frame may lay it out twice.
#[derive(Default)]
struct Rate {
    /// The first frame, and how many there had been of what is counted.
    first: Option<(f64, u64)>,
    /// Those of the last second, and the one before them.
    at: VecDeque<(f64, u64)>,
}

/// How long a number shown stays, to be read: five a second.
pub const REFRESH: f64 = 0.2;

impl Rate {
    /// A frame was presented at `at`, and there have been `total` so far.
    fn presented(&mut self, at: f64, total: u64) {
        self.first.get_or_insert((at, total));
        self.at.push_back((at, total));
        while self.at.get(1).is_some_and(|&(t, _)| t <= at - 1.0) {
            self.at.pop_front();
        }
    }

    /// How many there were in the second up to the last frame. In the first
    /// second there was, and where a frame takes longer than one, by the time
    /// between. `None`: one frame tells nothing.
    fn a_second(&self) -> Option<f64> {
        let (first, &(last, total)) = (self.first?, self.at.back()?);
        let before = self.at[0];
        // (As the window over them is cut, to the last bit.)
        let whole = first.0 <= last - 1.0;
        let (since, before) = if whole { before } else { first };
        let n = (total - before) as f64;
        match last - since {
            time if time <= 0.0 => None,
            _ if whole && self.at.len() > 2 => Some(n),
            time => Some(n / time),
        }
    }
}

/// The time of `b`, the frame after `a`, in ms.
fn frame_time(a: &Frame, b: &Frame) -> Option<f64> {
    (!b.rested).then_some((b.at - a.at) * 1000.0)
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
    pub fn record(&mut self, mut f: Frame) {
        // (Not the first either: nothing was before it.)
        f.rested = self
            .last
            .replace(f.at)
            .is_none_or(|t| f.rested && f.at - t >= REST);
        if f.rested {
            (self.rate, self.ticks, self.shown) = Default::default();
        }
        // Another Play's ticks begin anew.
        if !f.running || self.ticks.at.back().is_some_and(|b| f.serial < b.1) {
            self.ticks = Default::default();
        }
        if self.frames.len() == KEPT {
            self.frames.pop_front();
        }
        self.frames.push_back(f);
        self.total += 1;
        self.rate.presented(f.at, self.total);
        if f.running {
            self.ticks.presented(f.at, f.serial);
        }
        if self.shown.is_none_or(|(_, since)| f.at - since >= REFRESH) {
            self.shown = self.fps().map(|fps| (fps, f.at));
        }
    }

    /// Frames shown in the last second. `None`: not known yet, the first
    /// after a rest.
    pub fn fps(&self) -> Option<f64> {
        self.rate.a_second()
    }

    /// Ticks that Play ran in the last second, counted at the frames that
    /// show them: none while it is paused, and out of Play. `None`: not
    /// known yet.
    pub fn tps(&self) -> Option<f64> {
        match self.frames.back() {
            Some(f) if f.running => self.ticks.a_second(),
            f => f.map(|_| 0.0),
        }
    }

    /// The FPS as the FPS counter shows it: taken anew five times a second,
    /// so that it can be read.
    pub fn fps_shown(&self) -> Option<f64> {
        self.shown.map(|(fps, _)| fps)
    }

    /// The times of the last `n` frames in ms, the oldest first: each from
    /// the frame before it. A frame after a rest has none.
    pub fn times(&self, n: usize) -> impl Iterator<Item = f64> + '_ {
        let from = self.frames.len().saturating_sub(n + 1);
        self.pairs()
            .skip(from)
            .filter_map(|(a, b)| frame_time(a, b))
    }

    fn pairs(&self) -> impl Iterator<Item = (&Frame, &Frame)> {
        self.frames.iter().zip(self.frames.iter().skip(1))
    }

    /// `r_presentation reset`: its own figures and the graph, not the FPS.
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
        let mut gaps: Vec<f64> = self.times(KEPT).collect();
        gaps.sort_by(f64::total_cmp);
        let median = pct(&gaps, 0.5);
        let doubled = gaps
            .iter()
            .filter(|g| median > 0.0 && **g > 1.5 * median)
            .count();
        // Of all that are kept: their number by the time they took.
        let time = gaps.iter().sum::<f64>() / 1000.0;
        let fps = if time > 0.0 {
            gaps.len() as f64 / time
        } else {
            0.0
        };
        // Play's ticks between frames: the same one shown twice, or passed by.
        let (mut same, mut skipped) = (0u64, 0u64);
        for (a, b) in self.pairs().filter(|(a, b)| a.serial > 0 && b.serial > 0) {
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
                ..Default::default()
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
                if times[0] <= at - 1.0 {
                    let counted = times[..=i].iter().filter(|&&t| t > at - 1.0).count();
                    assert_eq!(s.fps(), Some(counted as f64), "run {run}, frame {i}");
                }
            }
        }
        // Before a second has gone by, and with frames longer than one.
        let mut s = PresentStats::default();
        assert_eq!(s.fps(), None);
        s.record(Frame {
            at: 5.0,
            ..Default::default()
        });
        assert_eq!(s.fps(), None, "one frame tells nothing");
        for (at, fps) in [(5.1, 10.0), (5.2, 10.0), (7.7, 0.4), (9.7, 0.5)] {
            s.record(Frame {
                at,
                ..Default::default()
            });
            assert!((s.fps().unwrap() - fps).abs() < 1e-9, "{at}: {:?}", s.fps());
        }
        // `r_presentation reset` clears its own figures alone.
        s.clear();
        assert!(s.fps().unwrap() > 0.0);
    }

    /// The editor draws when something happens. The minute it stood still is
    /// no frame's time: the FPS, the graph and `r_presentation` begin anew.
    #[test]
    fn a_rest_is_not_a_long_frame() {
        let mut s = PresentStats::default();
        let mut at = 0.0;
        let mut frame = |s: &mut PresentStats, after: f64, rested: bool| {
            at += after;
            s.record(Frame {
                at,
                rested,
                ..Default::default()
            });
        };
        for _ in 0..100 {
            frame(&mut s, 0.01, false);
        }
        frame(&mut s, 60.0, true);
        assert_eq!((s.fps(), s.fps_shown()), (None, None));
        frame(&mut s, 0.02, false);
        assert_eq!(s.fps().unwrap().round(), 50.0);
        assert_eq!(s.fps(), s.fps_shown());
        // The mouse moves: a frame at a time, no rest between them.
        for _ in 0..60 {
            frame(&mut s, 0.02, true);
        }
        assert_eq!(s.fps(), Some(50.0));
        assert!(s.times(KEPT).all(|ms| ms < 21.0) && s.times(60).count() == 60);
        assert!(s.report("window").contains("p99 20.00 ms"));
        // A stall while there was something to draw is one.
        frame(&mut s, 3.0, false);
        assert!((s.times(1).next().unwrap() - 3000.0).abs() < 1e-6);
        assert!((s.fps().unwrap() - 1.0 / 3.0).abs() < 1e-9);
    }

    /// The TPS is the ticks run in the last second, whatever the frames'
    /// pace: counted here anew.
    #[test]
    fn the_tps_is_the_ticks_run_in_the_last_second() {
        for fps in [7.0, 30.0, 60.0, 144.0, 1000.0] {
            let mut s = PresentStats::default();
            let mut frames: Vec<(f64, u64)> = Vec::new();
            for i in 0..(fps * 3.0) as usize {
                let at = i as f64 / fps;
                let serial = (at * 60.0 + 1e-9) as u64;
                frames.push((at, serial));
                s.record(Frame {
                    at,
                    serial,
                    running: true,
                    ..Default::default()
                });
                if i == 0 {
                    assert_eq!(s.tps(), None, "one frame tells nothing");
                } else if at >= 1.0 {
                    let before = frames.iter().rfind(|f| f.0 <= at - 1.0).unwrap().1;
                    assert_eq!(s.tps(), Some((serial - before) as f64));
                }
            }
            // 60 a second, but for the ticks a frame bundles.
            let bundle = (60.0 / fps).ceil();
            assert!(
                (s.tps().unwrap() - 60.0).abs() <= bundle,
                "{fps}: {:?}",
                s.tps()
            );
        }
        let mut s = PresentStats::default();
        let mut frame = |at: f64, serial, running| {
            s.record(Frame {
                at,
                serial,
                running,
                ..Default::default()
            });
            s.tps()
        };
        assert_eq!(frame(0.0, 0, false), Some(0.0), "not in Play");
        assert_eq!(frame(0.1, 0, true), None);
        assert_eq!(frame(0.2, 6, true).map(f64::round), Some(60.0));
        // Paused: none, at once; and then not a mean over the pause.
        assert_eq!(frame(0.3, 6, false), Some(0.0));
        assert_eq!(frame(9.0, 6, true), None);
        assert_eq!(frame(9.1, 12, true).map(f64::round), Some(60.0));
        // Another map: its ticks begin at nought.
        assert_eq!(frame(9.2, 0, true), None);
    }
}
