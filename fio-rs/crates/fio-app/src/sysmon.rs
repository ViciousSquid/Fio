//! The System Monitor's figures (F3, `engine/sysmon.py`) and when they are
//! taken. What each says: ARCHITECTURE.md, "The figures Fio shows". The
//! panel: `sysmon_ui.rs`.
//!
//! All that is written in the opened panel is of one frame, and is changed
//! together, five times a second ([`REFRESH`]): the frame is chosen before
//! it is drawn ([`Monitor::ask`]), what the CPU knows of it is noted when it
//! was presented, and it is shown when the card has told the rest, a frame or
//! two later. What is not known is a dash. The graph alone goes on with every
//! frame.

use crate::drawn::Drawn;
use crate::gpu_memory::{Memory, Source};
pub use crate::present_stats::REFRESH;

/// `GRAPH_POINTS`.
pub const POINTS: usize = 60;
/// The frame time at the graph's top, in ms: 30 FPS.
const TOP: f64 = 1000.0 / 30.0;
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

/// The graph's points for the `times` of the last frames in ms, the oldest
/// first, in a box of [`GRAPH`]'s size, from its top left: a place for each of
/// the last sixty, the newest at the right edge, so that it moves on by one
/// place with every frame. Its scale stays: a frame time is always at the
/// same height, 16.67 ms (60 FPS) in the middle, and 33.33 ms and all above
/// it at the top.
pub fn graph(times: impl Iterator<Item = f64>) -> Vec<[f32; 2]> {
    let step = GRAPH[0] / (POINTS - 1) as f32;
    let mut points: Vec<[f32; 2]> = times
        .map(|ms| [0.0, GRAPH[1] * (1.0 - (ms / TOP).min(1.0) as f32)])
        .collect();
    let empty = POINTS - points.len();
    for (i, p) in points.iter_mut().enumerate() {
        p[0] = (empty + i) as f32 * step;
    }
    points
}

/// A figure, or a dash while it is not known, and its unit.
pub fn said(figure: Option<f64>, digits: usize, unit: &str) -> String {
    match figure {
        Some(v) => format!("{v:.digits$} {unit}"),
        None => format!("- {unit}"),
    }
}

/// The figures of one frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Counts {
    /// `PresentStats`' of the second up to this frame.
    pub fps: Option<f64>,
    pub tps: Option<f64>,
    /// What the frame recorded and the card drew of it.
    pub drawn: Drawn,
    pub world: World,
    /// GPU memory, where somebody tells ([`Source`]).
    pub memory: Option<Memory>,
}

/// What there is to draw, as the frame has it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct World {
    pub brushes: usize,
    /// All but the lights...
    pub things: usize,
    /// ... which are Lights and LightVolumes.
    pub lights: usize,
    /// Bytes: what Fio's textures take (`Textures::held`).
    pub textures: u64,
}

impl Counts {
    /// How many of the brushes the main view did not draw, in a hundred.
    pub fn culled(&self) -> f64 {
        let (all, drawn) = (self.world.brushes, self.drawn.brushes as usize);
        100.0 * all.saturating_sub(drawn) as f64 / all.max(1) as f64
    }
}

/// A line under the first.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub name: &'static str,
    pub value: String,
    /// What it says exactly, for whoever holds the mouse over it.
    pub tip: &'static str,
}

const MB: f64 = 1024.0 * 1024.0;

/// The lines under the first; `memory`: who tells of the GPU's.
pub fn lines(shown: Option<&Counts>, memory: Source) -> Vec<Line> {
    let line = |name, tip, of: &dyn Fn(&Counts) -> String| Line {
        name,
        value: shown.map_or_else(|| "-".to_string(), of),
        tip,
    };
    let mb = |b: u64| format!("{:.0}", b as f64 / MB);
    let told = |c: &Counts, more: &str| match c.memory {
        None => "-".to_string(),
        Some(Memory { used, taken: None }) => format!("{} MB{more}", mb(used)),
        Some(Memory {
            used,
            taken: Some(taken),
        }) => format!("{} / {} MB{more}", mb(used), mb(taken)),
    };
    vec![
        line(
            "Brushes",
            "Brushes drawn in the view / all in the map.",
            &|c| format!("{} / {}", c.drawn.brushes, c.world.brushes),
        ),
        line("Culled", "Brushes not drawn, in a hundred.", &|c| {
            format!("{:.0}%", c.culled())
        }),
        line("Tris", "Triangles given to the graphics card.", &|c| {
            c.drawn.tris.to_string()
        }),
        line("Things", "Things in the map, without the lights.", &|c| {
            c.world.things.to_string()
        }),
        line(
            "Lights",
            "Lights that are on and whose reach comes into the view / all lights in the map. \
             Walls between are not looked at.",
            &|c| format!("{} / {}", c.drawn.lights, c.world.lights),
        ),
        line(
            "Shadows",
            "Shadows in view: one for each light in view that has a shadow map and each object that casts \
             within its reach, and in Advanced one for each object the sun's shadow map draws.",
            &|c| c.drawn.shadows.to_string(),
        ),
        line("Passes", "Render passes of the frame.", &|c| {
            c.drawn.passes.to_string()
        }),
        match memory {
            Source::Allocator => line(
                "GPU mem",
                "Used by Fio's buffers and textures / taken from the driver to hold them. \
                 Fio's own count, not the driver's.",
                &|c| told(c, ""),
            ),
            Source::Metal { shared: true } => line(
                "GPU mem",
                "All the graphics memory that Fio has, as Metal counts it. This card has none of \
                 its own: it is part of the computer's memory, shared with everything else.",
                &|c| told(c, " shared"),
            ),
            Source::Metal { shared: false } => line(
                "GPU mem",
                "All the graphics memory that Fio has, as Metal counts it.",
                &|c| told(c, ""),
            ),
            Source::Textures => line(
                "Textures",
                "Graphics memory that textures take. Fio's own count, and of textures alone: \
                 this driver does not tell how much is in use.",
                &|c| format!("{} MB", mb(c.world.textures)),
            ),
        },
    ]
}

/// The frame whose figures are on their way.
#[derive(Clone, Copy, Debug)]
struct Asked {
    frame: u64,
    /// When it was asked for.
    at: f64,
    counts: Counts,
    /// It reached the window, and a view of it was drawn, not kept.
    presented: bool,
    drew: bool,
}

/// What figures belong to: another map, renderer, Play or pause, and those
/// shown are of something that is no more.
pub type Of = (u64, bool, bool, u8);

/// When the opened panel's figures are taken, and which are shown. Times in
/// seconds, from any beginning.
#[derive(Debug, Default)]
pub struct Monitor {
    shown: Option<Counts>,
    /// They are of more than a repainted interface, and nobody has seen them.
    unseen: bool,
    asked: Option<Asked>,
    /// When a frame was asked for last.
    last: Option<f64>,
    /// A view was drawn since, or something is to be shown at all.
    behind: bool,
    frame: u64,
    of: Option<Of>,
}

/// How long the card may take to answer before it is asked again.
const PATIENCE: f64 = 1.0;

impl Monitor {
    pub fn shown(&self) -> Option<&Counts> {
        self.shown.as_ref()
    }

    /// Nothing of before is shown or awaited.
    pub fn anew(&mut self) {
        *self = Monitor {
            frame: self.frame,
            of: self.of,
            behind: true,
            ..Default::default()
        };
    }

    /// What the next frame shows.
    pub fn of(&mut self, of: Of) {
        if self.of.replace(of).is_some_and(|was| was != of) {
            self.anew();
        }
    }

    /// Whether the frame now sent is to be measured.
    fn due(&mut self, now: f64) -> bool {
        if self.asked.is_some_and(|a| now - a.at > PATIENCE) {
            self.asked = None;
            self.behind = true;
        }
        self.asked.is_none() && self.last.is_none_or(|t| now - t >= REFRESH)
    }

    /// The frame sent `now` is measured, if it is time; `world`: what there is
    /// as it shows it. Its name.
    pub fn ask(&mut self, now: f64, world: World) -> Option<u64> {
        if !self.due(now) {
            return None;
        }
        self.frame += 1;
        (self.last, self.behind) = (Some(now), false);
        self.asked = Some(Asked {
            frame: self.frame,
            at: now,
            counts: Counts {
                world,
                ..Default::default()
            },
            presented: false,
            drew: false,
        });
        Some(self.frame)
    }

    /// The frame sent last reached the window, with the FPS and TPS as they
    /// then were; `drew`: a view was drawn for it.
    pub fn presented(&mut self, drew: bool, fps: Option<f64>, tps: Option<f64>) {
        match self.asked.as_mut().filter(|a| !a.presented) {
            Some(a) => {
                (a.presented, a.drew) = (true, drew);
                (a.counts.fps, a.counts.tps) = (fps, tps);
            }
            None => self.behind |= drew,
        }
    }

    /// The window refused the frame sent last. Whether that was measured.
    pub fn refused(&mut self) -> bool {
        let was = self.asked.take_if(|a| !a.presented).is_some();
        self.behind |= was;
        was
    }

    /// The card has told of `frame`.
    pub fn arrived(&mut self, frame: u64, drawn: Drawn, memory: Option<Memory>) {
        let Some(a) = self.asked.take_if(|a| a.presented && a.frame == frame) else {
            return;
        };
        self.unseen |= a.drew || self.shown.is_none();
        self.shown = Some(Counts {
            drawn,
            memory,
            ..a.counts
        });
    }

    /// What is shown was painted.
    pub fn painted(&mut self) {
        self.unseen = false;
    }

    /// In how many seconds a frame is wanted though nothing else asks for
    /// one: the last picture's figures are to be seen when the editor comes
    /// to rest. It then rests: a frame that only repaints the interface is
    /// followed by none.
    pub fn wait(&self, now: f64) -> Option<f64> {
        if self.unseen || self.asked.is_some_and(|a| a.drew || self.shown.is_none()) {
            return Some(0.0);
        }
        self.behind
            .then(|| self.last.map_or(0.0, |t| (t + REFRESH - now).max(0.0)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every point is a frame's own time, one place for each frame, at the
    /// height that its time always has.
    #[test]
    fn the_graph_is_of_the_last_sixty_frames_each_at_its_time() {
        assert!(graph([].into_iter()).is_empty());
        let times: Vec<f64> = (0..200)
            .map(|i| [16.0, 8.0, 1000.0 / 60.0, 25.0, 90.0][i * 3 % 5])
            .collect();
        let step = GRAPH[0] / 59.0;
        for i in 0..times.len() {
            let g = graph(times[(i + 1).saturating_sub(POINTS)..=i].iter().copied());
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
    }

    fn some(brushes: u32) -> Drawn {
        Drawn {
            passes: 2,
            tris: 4,
            brushes,
            ..Default::default()
        }
    }

    #[test]
    fn what_is_not_known_is_a_dash() {
        let mut c = Counts {
            world: World {
                brushes: 200,
                things: 3,
                lights: 7,
                textures: 5 << 20,
            },
            drawn: Drawn {
                lights: 2,
                shadows: 11,
                ..some(50)
            },
            ..Default::default()
        };
        let all = |c: Option<&Counts>, memory| {
            let lines = lines(c, memory);
            assert!(lines.iter().all(|l| l.tip.ends_with('.')));
            let lines = lines.iter().map(|l| format!("{} {}", l.name, l.value));
            lines.collect::<Vec<_>>()
        };
        assert_eq!(
            all(Some(&c), Source::Allocator),
            [
                "Brushes 50 / 200",
                "Culled 75%",
                "Tris 4",
                "Things 3",
                "Lights 2 / 7",
                "Shadows 11",
                "Passes 2",
                "GPU mem -"
            ]
        );
        assert_eq!(
            all(None, Source::Allocator),
            [
                "Brushes -",
                "Culled -",
                "Tris -",
                "Things -",
                "Lights -",
                "Shadows -",
                "Passes -",
                "GPU mem -"
            ]
        );
        assert_eq!(Counts::default().culled(), 0.0);
        // Whoever tells of the memory, the line says no more than they do.
        assert_eq!(all(Some(&c), Source::Textures)[7], "Textures 5 MB");
        c.memory = Some(Memory {
            used: 10 << 20,
            taken: Some(64 << 20),
        });
        assert_eq!(all(Some(&c), Source::Allocator)[7], "GPU mem 10 / 64 MB");
        c.memory = Some(Memory {
            used: 312 << 20,
            taken: None,
        });
        let metal = |shared| all(Some(&c), Source::Metal { shared })[7].clone();
        assert_eq!(metal(true), "GPU mem 312 MB shared");
        assert_eq!(metal(false), "GPU mem 312 MB");
        // (Two lines more than when it was made this small.)
        let high = height(lines(None, Source::Allocator).len() + 1);
        assert!(high < 150.0 + 2.0 * LINE && height(0) < 50.0);
        assert_eq!(said(None, 1, "ms"), "- ms");
        assert_eq!(said(Some(1000.0 / 60.0), 1, "ms"), "16.7 ms");
    }

    const OF: Of = (1, false, false, 0);

    fn of_two(brushes: usize, things: usize) -> World {
        World {
            brushes,
            things,
            ..Default::default()
        }
    }

    /// Frames 10 ms apart, the card two behind: a new set five times a
    /// second, each wholly of the frame that was asked about.
    #[test]
    fn the_figures_shown_are_of_one_frame() {
        let mut m = Monitor::default();
        let (mut on_way, mut sets) = (None::<(usize, u64)>, Vec::new());
        for i in 0..100usize {
            let now = i as f64 * 0.0101;
            m.of(OF);
            // The frame before was presented; its FPS says which it was.
            if i > 0 {
                m.presented(true, Some(i as f64 - 1.0), Some(0.0));
            }
            if let Some((at, frame)) = on_way.filter(|(at, _)| i >= at + 3) {
                m.arrived(frame, some(at as u32), None);
                on_way = None;
            }
            if let Some(c) = m.shown() {
                let of = c.fps.unwrap() as usize;
                assert_eq!(
                    (c.drawn.brushes, c.world.brushes, c.world.things),
                    (of as u32, of, of + 7)
                );
                assert!(i - of < 24, "{i}: {of}");
                if sets.last() != Some(&of) {
                    sets.push(of);
                }
            }
            if let Some(frame) = m.ask(now, of_two(i, i + 7)) {
                assert!(on_way.is_none(), "one at a time");
                on_way = Some((i, frame));
            }
        }
        assert_eq!(sets, [0, 20, 40, 60, 80]);
    }

    /// Another map, renderer, Play or a pause: what was shown is no more, and
    /// what was on its way neither.
    #[test]
    fn nothing_stale_is_shown() {
        for of in [
            (2, false, false, 0),
            (1, true, false, 0),
            (1, false, true, 0),
            (1, false, false, 1),
        ] {
            let mut m = Monitor::default();
            m.of(OF);
            let a = m.ask(0.0, of_two(1, 1)).unwrap();
            m.presented(true, None, None);
            m.arrived(a, some(1), None);
            assert!(m.shown().is_some());
            let late = m.ask(0.3, of_two(1, 1)).unwrap();
            m.presented(true, None, None);
            m.of(OF);
            assert!(m.shown().is_some(), "the same still");
            m.of(of);
            assert!(m.shown().is_none());
            // Asked at once; the old frame's answer is not taken for it.
            let b = m.ask(0.31, of_two(2, 2)).unwrap();
            m.arrived(late, some(9), None);
            m.presented(true, None, None);
            m.arrived(late, some(9), None);
            assert!(m.shown().is_none());
            m.arrived(b, some(2), None);
            assert_eq!(m.shown().map(|c| c.drawn.brushes), Some(2));
        }
    }

    /// The editor at rest draws no frame for the panel's sake, but those that
    /// bring the figures of what is on the screen onto it.
    #[test]
    fn the_editor_comes_to_rest_with_the_last_pictures_figures_shown() {
        let mut m = Monitor::default();
        m.of(OF);
        m.anew();
        let mut now = 0.0;
        // (Each: what woke it drew a view, or only the panel is painted.)
        let mut run = |m: &mut Monitor, mut drew: bool, card: usize| {
            let (mut frames, mut sent) = (0, None::<(u64, usize)>);
            loop {
                frames += 1;
                assert!(frames < 20, "it rests");
                m.painted();
                if let Some(f) = m.ask(now, of_two(5, 5)) {
                    sent = Some((f, frames));
                    // (A view without its figures is drawn again.)
                    drew = true;
                }
                now += 0.01;
                m.presented(std::mem::take(&mut drew), None, None);
                if let Some((f, _)) = sent.filter(|s| frames >= s.1 + card) {
                    m.arrived(f, some(3), None);
                    sent = None;
                }
                match m.wait(now) {
                    Some(t) => now += t,
                    None => return frames,
                }
            }
        };
        assert!(run(&mut m, true, 2) <= 4);
        // A view drawn just after: its figures too, when it is time.
        assert!(run(&mut m, true, 2) <= 5);
        assert!(!m.unseen && m.asked.is_none() && !m.behind);
        // The interface alone repainted, soon after: nothing follows.
        assert_eq!(run(&mut m, false, 0), 1);
    }

    #[test]
    fn a_frame_the_window_refused_has_no_figures() {
        let mut m = Monitor::default();
        m.of(OF);
        let a = m.ask(0.0, of_two(1, 1)).unwrap();
        assert!(m.refused() && !m.refused());
        m.arrived(a, some(1), None);
        assert!(m.shown().is_none());
        assert!((m.wait(0.05).unwrap() - 0.15).abs() < 1e-9, "tried again");
        // A card that never answers is asked again.
        let b = m.ask(0.2, of_two(1, 1)).unwrap();
        m.presented(true, None, None);
        assert_eq!(m.ask(0.9, of_two(1, 1)), None);
        assert!(m.ask(1.3, of_two(1, 1)).is_some_and(|c| c > b));
    }
}
