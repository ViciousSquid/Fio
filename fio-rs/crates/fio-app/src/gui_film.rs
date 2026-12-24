//! GIFs that play on GUI screens (Rust-only: Python shows a GIF's first
//! frame). An image is its first frame until its others are decoded, on a
//! thread, which also draws the screens' pictures as they come up; each
//! drawn picture is kept while there is room, so a loop is drawn once.

use crate::gui_bake::{Baker, Picture};
use crate::gui_screens::PictureKey;
use fio_json::{Map, Value};
use fio_sim::gui::{self, ElementView};
use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, OnceLock};

/// The longest side a frame is kept at: a screen's picture is no larger.
const SIDE: u32 = gui::MAX_BAKE_SIDE as u32;
/// What one GIF's frames may take; a longer one is kept at half the size.
const FILM_BYTES: usize = 192 << 20;
/// What the drawn pictures of all screens may take.
const DRAWN_BYTES: usize = 192 << 20;

/// A GIF's frames, and when each ends (seconds from the start).
pub struct Film {
    pub frames: Vec<Arc<Picture>>,
    pub ends: Vec<f64>,
    _held: fio_sim::pictures::Held,
}

impl Film {
    /// The frame at `now`, over and over.
    pub fn at(&self, now: f64) -> usize {
        let t = now.rem_euclid(*self.ends.last().expect("a frame"));
        self.ends
            .partition_point(|&e| e <= t)
            .min(self.ends.len() - 1)
    }

    /// Seconds from `now` to the next frame.
    pub fn wait(&self, now: f64) -> f64 {
        let t = now.rem_euclid(*self.ends.last().expect("a frame"));
        (self.ends[self.at(now)] - t).max(0.001)
    }
}

/// `bytes`' frames; `None` for what is no GIF, or one of a single frame.
pub fn decode(bytes: &[u8]) -> Option<Film> {
    decode_within(bytes, FILM_BYTES)
}

fn decode_within(bytes: &[u8], most: usize) -> Option<Film> {
    let (mut frames, mut ends) = (Vec::<Arc<Picture>>::new(), Vec::new());
    let (mut total, mut held, mut side) = (0.0, 0, SIDE);
    for frame in fio_sim::pictures::gif_frames(bytes)? {
        // A file cut short plays as far as it goes.
        let Ok(frame) = frame else { break };
        let (n, d) = frame.delay().numer_denom_ms();
        let seconds = n as f64 / d.max(1) as f64 / 1000.0;
        // As browsers do: no delay to speak of is a tenth of a second.
        total += if seconds < 0.015 { 0.1 } else { seconds };
        ends.push(total);
        let b = frame.into_buffer();
        let p = within(
            Picture {
                w: b.width(),
                h: b.height(),
                px: b.into_raw(),
            },
            side,
        );
        held += p.px.len();
        frames.push(Arc::new(p));
        while held > most && side > 16 {
            side /= 2;
            for f in &mut frames {
                let small = within((**f).clone(), side);
                *f = Arc::new(small);
            }
            held = frames.iter().map(|f| f.px.len()).sum();
        }
    }
    if frames.len() < 2 {
        return None;
    }
    let held = fio_sim::pictures::hold(frames.iter().map(|f| f.px.len()).sum())?;
    Some(Film {
        frames,
        ends,
        _held: held,
    })
}

fn within(p: Picture, side: u32) -> Picture {
    let long = p.w.max(p.h);
    if long <= side {
        return p;
    }
    let k = |v: u32| (v as u64 * side as u64 / long as u64).max(1) as u32;
    p.resized(k(p.w), k(p.h))
}

/// An image a baker has read.
#[derive(Clone)]
pub struct Entry {
    pub first: Arc<Picture>,
    /// The GIF's file until its frames are decoded.
    pub film: Option<Arc<Playing>>,
    pub held: Arc<fio_sim::pictures::Held>,
}

/// A GIF: its file, and its frames once decoded (`None`: it has but one).
pub struct Playing {
    pub bytes: Vec<u8>,
    pub film: OnceLock<Option<Film>>,
}

/// What bakers that share their images hold them in.
pub type Images = Arc<Mutex<HashMap<String, Option<Entry>>>>;

/// The names of the images `layout` shows (the background too).
pub fn names(layout: &Map, views: &[ElementView]) -> Vec<String> {
    fn of(v: Option<&Value>) -> Option<&str> {
        v.and_then(Value::as_str)
            .filter(|n| !n.is_empty() && !n.starts_with('@'))
    }
    let elements = gui::elements(layout).iter().zip(views);
    let elements = elements
        .filter(|(_, v)| v.shown)
        .filter_map(|(e, _)| e.as_object());
    let shown = elements
        .filter(|e| gui::kind_of(e) == "image")
        .map(|e| of(e.get("image")));
    let mut names: Vec<String> = shown
        .chain([of(layout.get("background"))])
        .flatten()
        .map(String::from)
        .collect();
    names.sort();
    names.dedup();
    names
}

/// A screen's picture without its moving elements, and theirs.
#[derive(Clone)]
pub struct Shown {
    pub screen: Arc<Picture>,
    pub elements: Vec<(u32, Arc<Picture>)>,
}

impl Shown {
    fn bytes(&self) -> usize {
        self.screen.px.len() + self.elements.iter().map(|(_, p)| p.px.len()).sum::<usize>()
    }
}

type Content = (Arc<Map>, Arc<Vec<ElementView>>);

/// A picture drawn: whose, of what, at which clock, and the seconds it took;
/// or a split-flap board's characters.
enum Made {
    Screen(PictureKey, Content, f64, Shown, f64),
    Atlas(PictureKey, Picture),
}

enum Job {
    Decode(Arc<Playing>),
    Bake(PictureKey, Content, f64),
    Atlas([u8; 3], [u8; 3]),
}

/// One screen with GIFs on it.
struct Screen {
    content: Content,
    films: Vec<Arc<Playing>>,
    /// The frames its picture shows now.
    shows: Vec<usize>,
    drawn: HashMap<Vec<usize>, Arc<Shown>>,
    /// The last picture drawn, not shown yet: shown if its moment is past.
    late: Option<(Vec<usize>, Arc<Shown>)>,
    /// Seconds the last one took.
    cost: f64,
}

/// The playing screens, and the thread that draws them.
pub struct Films {
    jobs: Sender<Job>,
    made: Receiver<Made>,
    screens: HashMap<PictureKey, Screen>,
    /// GIFs sent to be decoded.
    asked: Vec<Arc<Playing>>,
    /// Bakes on the thread.
    busy: Vec<PictureKey>,
    held: usize,
}

fn same(a: &Content, b: &Content) -> bool {
    Arc::ptr_eq(&a.0, &b.0) && Arc::ptr_eq(&a.1, &b.1)
}

fn frames(films: &[Arc<Playing>], now: f64) -> Vec<usize> {
    let at = |p: &Arc<Playing>| {
        p.film
            .get()
            .and_then(Option::as_ref)
            .map_or(0, |f| f.at(now))
    };
    films.iter().map(at).collect()
}

impl Films {
    /// `baker`: one of the same project, sharing its images.
    pub fn new(mut baker: Baker) -> Films {
        let (jobs, asked) = channel();
        let (give, made) = channel();
        std::thread::Builder::new()
            .name("fio-gui-films".into())
            .spawn(move || {
                while let Ok(job) = asked.recv() {
                    match job {
                        Job::Decode(p) => {
                            p.film.get_or_init(|| decode(&p.bytes));
                        }
                        Job::Bake(key, content, now) => {
                            baker.now = now;
                            let began = std::time::Instant::now();
                            let p = baker.pictures(&content.0, &content.1, true);
                            let cost = began.elapsed().as_secs_f64();
                            if give.send(Made::Screen(key, content, now, p, cost)).is_err() {
                                return;
                            }
                        }
                        Job::Atlas(flap, ink) => {
                            let p = crate::gui_flap::atlas(flap, ink);
                            if give
                                .send(Made::Atlas(PictureKey::Flaps(flap, ink), p))
                                .is_err()
                            {
                                return;
                            }
                        }
                    }
                }
            })
            .expect("a thread for the GUI screens' GIFs");
        Films {
            jobs,
            made,
            screens: HashMap::new(),
            asked: Vec::new(),
            busy: Vec::new(),
            held: 0,
        }
    }

    /// `key`'s picture was drawn at `now` with `films` on it.
    pub fn baked(
        &mut self,
        key: &PictureKey,
        content: Content,
        films: Vec<Arc<Playing>>,
        now: f64,
    ) {
        self.forget(key);
        if films.is_empty() {
            return;
        }
        for p in &films {
            if p.film.get().is_none() && !self.asked.iter().any(|a| Arc::ptr_eq(a, p)) {
                self.asked.push(p.clone());
                let _ = self.jobs.send(Job::Decode(p.clone()));
            }
        }
        let shows = frames(&films, now);
        self.screens.insert(
            key.clone(),
            Screen {
                content,
                films,
                shows,
                drawn: HashMap::new(),
                late: None,
                cost: 0.0,
            },
        );
    }

    pub fn forget(&mut self, key: &PictureKey) {
        if let Some(s) = self.screens.remove(key) {
            self.held -= s.drawn.values().map(|p| p.bytes()).sum::<usize>();
        }
    }

    /// Have a split-flap board's characters drawn; [`collect`](Self::collect)
    /// gives them.
    pub fn ask_atlas(&self, flap: [u8; 3], ink: [u8; 3]) {
        let _ = self.jobs.send(Job::Atlas(flap, ink));
    }

    /// Whether `key` has a GIF that plays, or may once it is decoded.
    pub fn plays(&self, key: &PictureKey) -> bool {
        let may = |p: &Arc<Playing>| p.film.get().is_none_or(Option::is_some);
        self.screens
            .get(key)
            .is_some_and(|s| s.films.iter().any(may))
    }

    /// Whether a GIF of `key`'s is still to be decoded.
    pub fn decoding(&self, key: &PictureKey) -> bool {
        let waits = |p: &Arc<Playing>| p.film.get().is_none();
        self.screens
            .get(key)
            .is_some_and(|s| s.films.iter().any(waits))
    }

    /// Whether nothing is on its way.
    pub fn idle(&self) -> bool {
        self.busy.is_empty() && !self.any_decoding()
    }

    pub fn any_decoding(&self) -> bool {
        self.screens.keys().any(|k| self.decoding(k))
    }

    /// Take what the thread has drawn; the boards' atlases among it.
    pub fn collect(&mut self) -> Vec<(PictureKey, Arc<Picture>)> {
        let mut atlases = Vec::new();
        while let Ok(made) = self.made.try_recv() {
            let (key, content, now, picture, cost) = match made {
                Made::Screen(key, content, now, picture, cost) => {
                    (key, content, now, picture, cost)
                }
                Made::Atlas(key, p) => {
                    atlases.push((key, Arc::new(p)));
                    continue;
                }
            };
            self.busy.retain(|k| *k != key);
            let Some(s) = self
                .screens
                .get_mut(&key)
                .filter(|s| same(&s.content, &content))
            else {
                continue;
            };
            let size = picture.bytes();
            if self.held + size > DRAWN_BYTES {
                self.held -= s.drawn.drain().map(|(_, p)| p.bytes()).sum::<usize>();
            }
            let at = frames(&s.films, now);
            let picture = Arc::new(picture);
            s.cost = cost.min(1.0);
            s.late = Some((at.clone(), picture.clone()));
            if s.drawn.insert(at, picture).is_none() {
                self.held += size;
            }
        }
        atlases
    }

    /// The picture `key` changes to at `now`, if it is drawn; what comes up
    /// is asked for ahead.
    pub fn turn(&mut self, key: &PictureKey, now: f64) -> Option<Arc<Shown>> {
        let s = self.screens.get_mut(key)?;
        let at = frames(&s.films, now);
        let wait = |p: &Arc<Playing>| p.film.get().and_then(Option::as_ref).map(|f| f.wait(now));
        let next = now
            + s.films
                .iter()
                .filter_map(wait)
                .fold(f64::INFINITY, f64::min)
            + 1e-4;
        if !next.is_finite() {
            return None;
        }
        let wanted = [now + s.cost, next].into_iter().find(|&t| {
            let f = frames(&s.films, t);
            f != s.shows && !s.drawn.contains_key(&f)
        });
        if let (Some(t), false) = (wanted, self.busy.contains(key)) {
            self.busy.push(key.clone());
            let _ = self.jobs.send(Job::Bake(key.clone(), s.content.clone(), t));
        }
        if at == s.shows {
            return None;
        }
        let kept = s.drawn.get(&at).cloned();
        let (at, p) = kept.map(|p| (at, p)).or_else(|| s.late.take())?;
        if at == s.shows {
            return None;
        }
        s.shows = at;
        s.late = None;
        Some(p)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A GIF of one colour a frame, `ms` each.
    pub(crate) fn gif(colours: &[[u8; 3]], ms: u32, side: u32) -> Vec<u8> {
        let mut out = Vec::new();
        let mut e = image::codecs::gif::GifEncoder::new(&mut out);
        for c in colours {
            let b = image::RgbaImage::from_pixel(side, side, image::Rgba([c[0], c[1], c[2], 255]));
            let delay = image::Delay::from_numer_denom_ms(ms, 1);
            e.encode_frame(image::Frame::from_parts(b, 0, 0, delay))
                .unwrap();
        }
        drop(e);
        out
    }

    pub(crate) const COLOURS: [[u8; 3]; 3] = [[255, 0, 0], [0, 255, 0], [0, 0, 255]];

    #[test]
    fn a_gif_plays_over_and_over() {
        let f = decode(&gif(&COLOURS, 100, 8)).unwrap();
        assert_eq!(f.frames.len(), 3);
        let seen: Vec<usize> = (0..8).map(|k| f.at(k as f64 * 0.1 + 0.05)).collect();
        assert_eq!(seen, [0, 1, 2, 0, 1, 2, 0, 1]);
        assert!((f.wait(0.13) - 0.07).abs() < 1e-9);
        assert!(decode(&gif(&COLOURS[..1], 100, 8)).is_none(), "a still");
        // No delay: a tenth of a second.
        assert!((decode(&gif(&COLOURS, 0, 8)).unwrap().ends[2] - 0.3).abs() < 1e-9);
    }

    #[test]
    fn a_gif_too_big_to_hold_is_held_smaller() {
        let f = decode_within(&gif(&COLOURS, 100, 64), 64 * 64 * 4).unwrap();
        assert_eq!(
            f.frames.iter().map(|p| p.w).collect::<Vec<_>>(),
            [32, 32, 32]
        );
    }

    /// A screen's picture changes with its GIF, each drawn once.
    #[test]
    fn a_screen_shows_each_frame() {
        let dir = std::env::temp_dir().join(format!("fio-films-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("assets/textures")).unwrap();
        std::fs::write(dir.join("assets/textures/three.gif"), gif(&COLOURS, 100, 8)).unwrap();
        let mut baker = Baker::new(&dir);
        let layout = r#"{"size": [64, 64], "elements": [{"type": "image", "image": "three.gif", "rect": [0, 0, 64, 64]}]}"#;
        let layout = Arc::new(
            fio_json::parse(layout)
                .unwrap()
                .as_object()
                .unwrap()
                .clone(),
        );
        let views = Arc::new(gui::resolve(&layout, &gui::NoLookup));
        let key = PictureKey::Terminal;
        let mut films = Films::new(baker.sharing());
        let first = baker.bake(&layout, &views);
        assert_eq!(first.px[..3], [255, 0, 0]);
        films.baked(
            &key,
            (layout.clone(), views.clone()),
            baker.films(&layout, &views),
            0.0,
        );
        assert!(films.plays(&key));
        let mut shown = |now: f64, c: usize| {
            for _ in 0..2000 {
                films.collect();
                if let Some(p) = films
                    .turn(&key, now)
                    .filter(|p| p.screen.px[..3] == COLOURS[c])
                {
                    return p;
                }
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            panic!("no picture at {now}");
        };
        let two = [
            shown(0.15, 1),
            shown(0.25, 2),
            shown(0.35, 0),
            shown(0.45, 1),
        ];
        assert!(Arc::ptr_eq(&two[0], &two[3]), "kept");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
