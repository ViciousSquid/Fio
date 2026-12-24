//! Animated GIFs on brush faces (`engine/animated_texture.py`,
//! `ResourcesMixin.animate_textures`): a GIF is an ordinary texture whose id
//! and layer never change; in Play the frame due at the play clock is
//! uploaded into its layer. Outside Play its first frame shows.
//!
//! The frames are decoded by [`gui_film`], once, on a thread, the first time
//! Play runs, and kept as the file has them (within that module's limits); a
//! frame's square layer and its mips are made on the same thread, one ahead of
//! the clock.

use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, OnceLock};

use crate::gui_bake::Picture;
use crate::gui_film::{self, Film};

type Reel = Arc<OnceLock<Option<Film>>>;
type Mips = Vec<Vec<u8>>;

/// One GIF among the textures.
struct Gif {
    id: u32,
    layer: usize,
    side: u32,
    bytes: Arc<Vec<u8>>,
    reel: Reel,
    asked: bool,
    /// The frame in the layer, and the one made ahead.
    shown: usize,
    ahead: Option<(usize, Mips)>,
    /// The frame being made.
    making: Option<usize>,
}

enum Job {
    Decode(Arc<Vec<u8>>, Reel),
    Make(usize, usize, Arc<Picture>, u32),
}

struct Worker {
    jobs: Sender<Job>,
    /// `(gif, frame, mips)`.
    made: Receiver<(usize, usize, Mips)>,
}

#[derive(Default)]
pub struct GifTextures {
    gifs: Vec<Gif>,
    // In a Mutex only so the texture table stays `Sync`; never locked.
    worker: Option<std::sync::Mutex<Worker>>,
    /// Decode and make frames where asked (scripted runs).
    pub wait: bool,
}

/// `bytes` are a GIF's.
pub fn is_gif(bytes: &[u8]) -> bool {
    bytes.starts_with(b"GIF8")
}

/// A frame as its layer holds it: `side` square, with its mips.
fn mips(p: &Picture, side: u32) -> Mips {
    let px = if (p.w, p.h) == (side, side) {
        p.px.clone()
    } else {
        p.resized(side, side).px
    };
    let mut mips = crate::textures::mip_chain(px, side);
    crate::textures::unstretch(&mut mips, side, (p.w, p.h));
    mips
}

fn start() -> Worker {
    let (jobs, asked) = channel();
    let (give, made) = channel();
    std::thread::Builder::new()
        .name("fio-gif-textures".into())
        .spawn(move || {
            while let Ok(job) = asked.recv() {
                match job {
                    Job::Decode(bytes, reel) => {
                        reel.get_or_init(|| gui_film::decode(&bytes));
                    }
                    Job::Make(gif, frame, picture, side) => {
                        if give.send((gif, frame, mips(&picture, side))).is_err() {
                            return;
                        }
                    }
                }
            }
        })
        .expect("a thread for the animated textures");
    Worker { jobs, made }
}

impl GifTextures {
    /// Texture `id`, drawn from `layer` (`side` square), is the GIF `bytes`.
    pub fn add(&mut self, id: u32, layer: usize, side: u32, bytes: Arc<Vec<u8>>) {
        self.gifs.push(Gif {
            id,
            layer,
            side,
            bytes,
            reel: Reel::default(),
            asked: false,
            shown: 0,
            ahead: None,
            making: None,
        });
    }

    /// Each GIF's layer and how large it is, for one that is kept smaller.
    pub fn sides(&mut self) -> impl Iterator<Item = (usize, &mut u32)> {
        self.gifs.iter_mut().map(|g| (g.layer, &mut g.side))
    }

    /// Show each GIF's frame at `clock` seconds of Play (`None`: not
    /// playing, the first). Returns the layers to upload: `(layer, texture
    /// id, mips)`.
    pub fn animate(&mut self, clock: Option<f64>) -> Vec<(usize, u32, Mips)> {
        if self.gifs.is_empty() || (clock.is_none() && self.gifs.iter().all(|g| g.shown == 0)) {
            return Vec::new();
        }
        let wait = self.wait;
        let worker = self
            .worker
            .get_or_insert_with(|| std::sync::Mutex::new(start()));
        let worker = worker.get_mut().unwrap_or_else(|e| e.into_inner());
        while let Ok((gif, frame, m)) = worker.made.try_recv() {
            let g = &mut self.gifs[gif];
            g.making = None;
            g.ahead = Some((frame, m));
        }
        let mut out = Vec::new();
        for (k, g) in self.gifs.iter_mut().enumerate() {
            if wait {
                g.reel.get_or_init(|| gui_film::decode(&g.bytes));
            } else if !g.asked {
                let _ = worker
                    .jobs
                    .send(Job::Decode(g.bytes.clone(), g.reel.clone()));
            }
            g.asked = true;
            // Still decoding, or a single frame.
            let Some(Some(film)) = g.reel.get() else {
                continue;
            };
            let due = clock.map_or(0, |t| film.at(t.max(0.0)));
            if wait {
                if due != g.shown {
                    g.shown = due;
                    out.push((g.layer, g.id, mips(&film.frames[due], g.side)));
                }
                continue;
            }
            if due != g.shown {
                // The one made last, if it is due, or late but newer.
                if let Some((frame, m)) = g.ahead.take() {
                    if frame != g.shown {
                        g.shown = frame;
                        out.push((g.layer, g.id, m));
                    }
                }
            }
            // The frame due, or the next one, made ahead of its time.
            let next = if due != g.shown {
                due
            } else if clock.is_some() {
                (due + 1) % film.frames.len()
            } else {
                due
            };
            let have = g.shown == next || g.ahead.as_ref().is_some_and(|a| a.0 == next);
            if !have && g.making.is_none() {
                g.making = Some(next);
                let _ = worker
                    .jobs
                    .send(Job::Make(k, next, film.frames[next].clone(), g.side));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui_film::tests::{gif, COLOURS};

    fn one(wait: bool) -> GifTextures {
        let mut t = GifTextures {
            wait,
            ..Default::default()
        };
        t.add(7, 3, 64, Arc::new(gif(&COLOURS, 100, 8)));
        t
    }

    #[test]
    fn a_frame_is_uploaded_when_it_is_due() {
        let mut t = one(true);
        assert!(t.animate(None).is_empty(), "the editor shows the first");
        assert!(t.animate(Some(0.05)).is_empty());
        let up = t.animate(Some(0.15));
        assert_eq!((up.len(), up[0].0, up[0].1), (1, 3, 7));
        assert_eq!((up[0].2.len(), &up[0].2[0][..3]), (7, &COLOURS[1][..]));
        assert!(t.animate(Some(0.19)).is_empty(), "once a frame");
        assert_eq!(t.animate(Some(0.25))[0].2[0][..3], COLOURS[2]);
        assert_eq!(t.animate(Some(0.35))[0].2[0][..3], COLOURS[0], "over again");
        t.animate(Some(0.15));
        assert_eq!(t.animate(None)[0].2[0][..3], COLOURS[0], "Play stopped");
        assert!(t.animate(None).is_empty());
    }

    #[test]
    fn frames_made_on_the_thread_arrive() {
        let mut t = one(false);
        let mut until = |clock: Option<f64>, c: usize| {
            for _ in 0..2000 {
                let up = t.animate(clock);
                if up.iter().any(|u| u.2[0][..3] == COLOURS[c]) {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            panic!("frame {c} never came");
        };
        until(Some(0.15), 1);
        until(Some(0.25), 2);
        until(None, 0);
    }

    #[test]
    fn a_still_gif_stays() {
        let mut t = GifTextures {
            wait: true,
            ..Default::default()
        };
        t.add(1, 0, 64, Arc::new(gif(&COLOURS[..1], 100, 8)));
        assert!(t.animate(Some(9.0)).is_empty());
    }
}
