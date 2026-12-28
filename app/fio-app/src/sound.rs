//! The game's sound in the app: the simulation's requests played through
//! `fio_audio::AudioView` against the Play camera (`QtGameView`'s use of
//! `engine/view_audio.py`).
//!
//! * Start: the game's own sounds preload in the background
//!   (`_init_sound_system`); the device opens on a thread of its own.
//! * Play start: the level's `sound_file`s decode (`begin_level`).
//! * Every frame, Play or not: the queued requests play and tracked loops
//!   follow the camera (`_process_sound_queue` runs from `update_loop`).
//! * Leaving Play: every game sound stops (`stop_all_sounds`). Pausing does
//!   not stop them, as in Python.
//! * Volumes: `[Audio] sound_volume` / `music_volume` at start and whenever
//!   Settings or the pause menu's sliders change them
//!   (`_apply_audio_volumes`).
//! * A sound file not found: the console's Missing list and toast
//!   (`missing`), and the `Sound skipped` notice (Python's toast).
//!
//! The Asset Browser's preview is [`GameAudio::view`]'s `preview_bytes` /
//! `preview_file` / `stop_preview` / `previewing` (STATUS.md).

use std::path::Path;

use fio_audio::{AudioView, Listener, Play, Request};
use fio_sim::hurt_numbers::Whose;
use fio_sim::sounds::{Owner, SoundRequest};
use fio_sim::PlaySession;
use fio_world::{Handle, World};

pub struct GameAudio {
    pub view: AudioView,
    /// This frame's requests (kept: no allocation once warm).
    queue: Vec<SoundRequest>,
    engines: Engines,
    voices: Voices,
    /// The music that plays.
    music: Option<(String, f64)>,
}

/// What a rocket sounds like as it flies.
const ENGINE: &str = "rocket_engine.wav";
/// How far off it is heard, in world units, and how loud.
const ENGINE_HEARD: f64 = 1400.0;
const ENGINE_VOLUME: f64 = 0.8;
/// The rockets' owner numbers: apart from the things' and the fires'.
const ENGINES: u64 = 1 << 62;

/// A rocket in flight: which it is, how fast and how far it has flown.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Rocket {
    owner: i64,
    vel: [f32; 3],
    flown: f32,
    at: [f32; 3],
}

/// The engines of the rockets in flight. The simulation tells them by no
/// name: one flies straight, so it is known again by who fired it and its
/// course.
#[derive(Default)]
struct Engines {
    on: Vec<(u64, Rocket)>,
    next: u64,
}

impl Engines {
    /// The rockets are these now: engines start, go along and stop.
    fn follow(&mut self, now: &[Rocket], out: &mut Vec<Request>) {
        let mut was = std::mem::take(&mut self.on);
        for r in now {
            let known = was.iter().position(|(_, w)| {
                (w.owner, w.vel.map(f32::to_bits)) == (r.owner, r.vel.map(f32::to_bits))
                    && w.flown <= r.flown
            });
            let position = r.at.map(f64::from);
            let key = match known {
                Some(i) => {
                    let (owner, _) = was.remove(i);
                    out.push(Request::Move { owner, position });
                    owner
                }
                None => {
                    self.next += 1;
                    let owner = ENGINES | self.next;
                    out.push(Request::Play(Play {
                        file: ENGINE.into(),
                        volume: ENGINE_VOLUME,
                        looping: true,
                        owner: Some(owner),
                        wanted_by: String::new(),
                        position: Some(position),
                        radius: Some(ENGINE_HEARD),
                        global: false,
                    }));
                    owner
                }
            };
            self.on.push((key, *r));
        }
        out.extend(was.iter().map(|&(owner, _)| Request::Stop { owner }));
    }
}

/// The rockets of `s` in flight, where they are drawn.
fn rockets(s: &PlaySession) -> Vec<Rocket> {
    let store = &s.monsters.combat.projectiles;
    let armed = s.gunfire.armed().iter().enumerate();
    // (One that carries a light alone is no rocket.)
    armed
        .filter(|(i, a)| *i < store.len() && a.is_some_and(|a| a.blast[1] > 0.0))
        .map(|(i, _)| Rocket {
            owner: store.owner_id[i],
            vel: store.vel[i],
            flown: store.distance[i],
            at: s.drawn_shot(i),
        })
        .collect()
}

/// The voices' owner numbers: apart from the rockets' too.
const VOICES: u64 = 1 << 61;
/// How loud a voice is, and how far it is heard.
const VOICE_VOLUME: f64 = 0.8;
const VOICE_HEARD: f64 = 1400.0;

/// The sounds that go along with somebody (`PlaySession::voices`).
#[derive(Default)]
struct Voices {
    on: Vec<(u64, Whose, String)>,
    next: u64,
}

impl Voices {
    /// These are they now, and there: they begin, go along and end.
    fn follow(&mut self, now: &[(Whose, &str, [f64; 3])], out: &mut Vec<Request>) {
        let mut was = std::mem::take(&mut self.on);
        for &(who, file, position) in now {
            let known = was.iter().position(|v| v.1 == who && v.2 == file);
            let owner = match known {
                Some(i) => {
                    let owner = was.remove(i).0;
                    out.push(Request::Move { owner, position });
                    owner
                }
                None => {
                    self.next += 1;
                    let owner = VOICES | self.next;
                    out.push(Request::Play(Play {
                        file: file.into(),
                        volume: VOICE_VOLUME,
                        looping: true,
                        owner: Some(owner),
                        wanted_by: String::new(),
                        position: Some(position),
                        radius: Some(VOICE_HEARD),
                        global: false,
                    }));
                    owner
                }
            };
            self.on.push((owner, who, file.into()));
        }
        out.extend(was.iter().map(|v| Request::Stop { owner: v.0 }));
    }
}

/// The music's owner number: apart from all others.
const MUSIC: u64 = 1 << 60;

/// Where whoever has a voice is drawn.
fn voices<'a>(s: &'a PlaySession, world: &World) -> Vec<(Whose, &'a str, [f64; 3])> {
    let place = |who: Whose| match who {
        Whose::Player(n) => s.players.get(n).map(|p| p.pos()),
        Whose::Monster(h) => {
            let at = world.things.pos[world.things.row(h)?].to_array();
            let by = s.motion.thing(h).map_or([0.0; 3], |d| d.shift);
            Some(std::array::from_fn(|k| at[k] + by[k]))
        }
    };
    let there = |(who, file): &'a (Whose, String)| Some((*who, &**file, place(*who)?));
    s.voices.iter().filter_map(there).collect()
}

/// The owner as the view's number: a thing's handle, a fire's apart.
fn owner_key(o: Owner) -> u64 {
    let (fire, h) = match o {
        Owner::Thing(h) => (0, h),
        Owner::Fire(h) => (1u64 << 63, h),
    };
    fire | ((h.gen as u64) << 32) | h.slot as u64
}

fn thing_name(world: &World, h: Handle) -> String {
    world
        .things
        .row(h)
        .and_then(|r| world.things.props[r].get("name"))
        .and_then(fio_json::Value::as_str)
        .unwrap_or("?")
        .to_string()
}

/// A simulation request as the view's.
pub fn request(world: &World, r: &SoundRequest) -> Request {
    match r {
        SoundRequest::Stop(o) => Request::Stop {
            owner: owner_key(*o),
        },
        SoundRequest::Move(o, position) => Request::Move {
            owner: owner_key(*o),
            position: *position,
        },
        SoundRequest::Play(p) => Request::Play(Play {
            file: p.file.to_string(),
            volume: p.volume,
            looping: p.looping,
            owner: p.owner.map(owner_key),
            wanted_by: p.owner.map_or(String::new(), |o| {
                let (Owner::Thing(h) | Owner::Fire(h)) = o;
                format!("entity {}", thing_name(world, h))
            }),
            position: p.position,
            radius: p.radius,
            global: p.global,
        }),
    }
}

/// What a thing on its way gives out is heard from where it is drawn.
fn place(queue: &mut [SoundRequest], motion: &fio_sim::motion::Motion) {
    for r in queue {
        let SoundRequest::Play(p) = r else { continue };
        let Some(Owner::Thing(h) | Owner::Fire(h)) = p.owner else {
            continue;
        };
        if let (Some(at), Some(d)) = (p.position.as_mut(), motion.thing(h)) {
            at.iter_mut().zip(d.shift).for_each(|(at, by)| *at += by);
        }
    }
}

/// The listener for a camera at `pos` looking along `forward`.
pub fn listener(pos: [f32; 3], forward: [f32; 3]) -> Listener {
    let l = (forward[0] * forward[0] + forward[1] * forward[1] + forward[2] * forward[2]).sqrt();
    let front = if l > 0.0 {
        forward.map(|v| v / l)
    } else {
        [0.0, 0.0, -1.0]
    };
    Listener { pos, front }
}

/// What `sound` commands play, in LogicCommands and in wires to them.
fn told_sounds(world: &World) -> Vec<String> {
    let things = world
        .things
        .props
        .iter()
        .zip(&world.things.io)
        .map(|(p, io)| (p.get("command").and_then(fio_json::Value::as_str), &io[..]));
    let wires = world
        .brushes
        .records
        .iter()
        .filter_map(|b| b.get("io_connections")?.as_array());
    things
        .chain(wires.map(|io| (None, &io[..])))
        .flat_map(|(command, io)| fio_format::package::object_sounds(command, io))
        .collect()
}

impl GameAudio {
    /// The project at `root`: its sounds, played on the default device
    /// (`device` false: on nothing, as with no sound card).
    pub fn new(root: &Path, device: bool) -> GameAudio {
        let mut view = if device {
            AudioView::with_device(root)
        } else {
            AudioView::silent(root)
        };
        // An end user's own packs in assets/ (`asset_bytes`).
        let mut assets = fio_sim::assets::Assets::new(root);
        view.library
            .set_user_packs(Box::new(move |rel| assets.bytes(rel)));
        view.library.start_preload();
        GameAudio {
            view,
            queue: Vec::new(),
            engines: Engines::default(),
            voices: Voices::default(),
            music: None,
        }
    }

    /// `_apply_audio_volumes`: percentages, 0-100.
    pub fn set_volumes(&mut self, sound: i32, music: i32) {
        self.view.sound_volume = sound.clamp(0, 100) as f64 / 100.0;
        self.view.music_volume = music.clamp(0, 100) as f64 / 100.0;
    }

    /// `begin_level(things)`: every thing's `sound_file`, loaded as Play
    /// starts; and the sounds the map's console commands play (Rust only).
    pub fn begin_level(&mut self, world: &World) -> usize {
        let files: Vec<String> = world
            .things
            .props
            .iter()
            .filter_map(|p| p.get("sound_file"))
            .filter_map(|v| match v {
                fio_json::Value::Str(s) if !s.is_empty() => Some(s.to_string()),
                fio_json::Value::Int(i) if *i != 0 => Some(i.to_string()),
                fio_json::Value::Float(f) if *f != 0.0 => Some(f.to_string()),
                _ => None,
            })
            .chain(told_sounds(world))
            .collect();
        self.view.begin_level(files.iter().map(String::as_str))
    }

    /// `_process_sound_queue()`: the session's requests (if it is here),
    /// played against the listeners: each player's ears.
    pub fn frame(
        &mut self,
        session: Option<&mut PlaySession>,
        world: &World,
        listeners: &[Listener],
    ) {
        let (mut flying, mut along) = (Vec::new(), Vec::new());
        let mut music = None;
        if let Some(s) = session {
            music = Some(s.music.clone());
            s.drain_sounds(&mut self.queue);
            place(&mut self.queue, &s.motion);
            flying = rockets(s);
            along = voices(s, world);
        }
        let mut requests: Vec<Request> = self.queue.drain(..).map(|r| request(world, &r)).collect();
        self.engines.follow(&flying, &mut requests);
        self.voices.follow(&along, &mut requests);
        if let Some(music) = music {
            self.play_music(music, &mut requests);
        }
        self.view.frame_at(requests, listeners);
    }

    /// The music is `now` this. It begins once it is loaded, which a long
    /// one does while the game goes on.
    fn play_music(&mut self, now: Option<(String, f64)>, out: &mut Vec<Request>) {
        if self.music == now {
            return;
        }
        if let Some((was, _)) = self.music.take() {
            out.push(Request::Stop { owner: MUSIC });
            // (Minutes of it are tens of megabytes.)
            if now.as_ref().is_none_or(|n| n.0 != was) {
                self.view.library.forget(&was);
            }
        }
        let Some((file, volume)) = now else { return };
        if self.view.is_open() && !self.view.library.fetch(&file) {
            return;
        }
        out.push(Request::Play(Play {
            file: file.clone(),
            volume,
            looping: true,
            owner: Some(MUSIC),
            wanted_by: "music".into(),
            position: None,
            radius: None,
            global: true,
        }));
        self.music = Some((file, volume));
    }

    /// `stop_all_sounds()`: the game's sounds stop and the requests still
    /// queued are dropped.
    pub fn stop_all(&mut self, session: Option<&mut PlaySession>) {
        if let Some(s) = session {
            s.gameplay.state.sounds.clear();
        }
        self.queue.clear();
        self.engines.on.clear();
        self.voices.on.clear();
        self.music = None;
        self.view.stop_all();
    }

    /// The sound files not found since the last call, for the console's
    /// Missing list.
    pub fn missing(&mut self) -> Vec<fio_audio::library::Missing> {
        std::mem::take(&mut self.view.library.reports)
    }

    /// What to tell the console since the last call: `(category, line)`.
    pub fn messages(&mut self) -> Vec<(&'static str, String)> {
        let lib = &mut self.view.library;
        let mut out = Vec::new();
        for t in lib.toasts.drain(..) {
            out.push(("Notice", t));
        }
        for e in lib.errors.drain(..) {
            out.push(("Audio", e));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_sound_commands_play_is_loaded_with_the_level() {
        let level = r#"{"brushes": [{"id": "b", "pos": [0, 0, 0], "size": [64, 64, 64], "io_connections": [{"input": "RunCommand", "target_id": "k", "parameter": "sound step.wav"}]}],
            "things": [{"type": "logic_command", "pos": [0, 0, 0], "properties": {"id": "k", "command": "god; sound music/song.ogg !player"},
                        "io_connections": [{"input": "SetCommand", "target_id": "k", "parameter": "sound a.mp3"}]}]}"#;
        let world = World::from_level(&fio_json::parse(level).unwrap()).unwrap();
        assert_eq!(
            told_sounds(&world),
            [
                "assets/music/song.ogg",
                "assets/sounds/a.mp3",
                "assets/sounds/step.wav"
            ]
        );
    }

    #[test]
    fn a_voice_goes_along_and_comes_to_its_end() {
        let mut v = Voices::default();
        let who = Whose::Player(0);
        let mut step = |now: &[(Whose, &str, [f64; 3])]| {
            let mut out = Vec::new();
            v.follow(now, &mut out);
            out
        };
        let first = step(&[(who, "a.wav", [0.0; 3])]);
        let [Request::Play(p)] = &first[..] else {
            panic!("{first:?}");
        };
        let owner = p.owner.unwrap();
        assert!(p.looping);
        let position = [1.0; 3];
        let goes = step(&[(who, "a.wav", position)]);
        assert_eq!(goes, [Request::Move { owner, position }]);
        assert_eq!(step(&[]), [Request::Stop { owner }]);
        assert_eq!(step(&[]), []);
    }

    /// Each rocket has one engine from its launch to its end, whichever row
    /// of the simulation's it is in.
    #[test]
    fn a_rocket_is_heard_as_long_as_it_flies() {
        let rocket = |owner, x: f32, flown| Rocket {
            owner,
            vel: [x, 0.0, 0.0],
            flown,
            at: [flown, 0.0, 0.0],
        };
        let mut e = Engines::default();
        let mut step = |now: &[Rocket]| {
            let mut out = Vec::new();
            e.follow(now, &mut out);
            out.iter()
                .map(|r| match r {
                    Request::Play(p) => ('+', p.owner.unwrap() & 0xFF, p.position.unwrap()[0]),
                    Request::Move { owner, position } => ('>', owner & 0xFF, position[0]),
                    Request::Stop { owner } => ('-', owner & 0xFF, 0.0),
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(step(&[rocket(1, 950.0, 0.0)]), [('+', 1, 0.0)]);
        let two = [rocket(2, 950.0, 0.0), rocket(1, 950.0, 16.0)];
        assert_eq!(step(&two), [('+', 2, 0.0), ('>', 1, 16.0)]);
        assert_eq!(
            step(&[rocket(2, 950.0, 16.0)]),
            [('>', 2, 16.0), ('-', 1, 0.0)]
        );
        // The next of the same shooter's, on the same course.
        let new = [rocket(2, 950.0, 0.0)];
        assert_eq!(step(&new), [('+', 3, 0.0), ('-', 2, 0.0)]);
        assert_eq!(step(&[]), [('-', 3, 0.0)]);
        let root = fio_sim::assets::default_project_root();
        assert!(root.join("assets/sounds").join(ENGINE).is_file());
    }

    #[test]
    fn owners_keep_apart() {
        let h = Handle { slot: 3, gen: 2 };
        assert_ne!(owner_key(Owner::Thing(h)), owner_key(Owner::Fire(h)));
        assert_ne!(
            owner_key(Owner::Thing(h)),
            owner_key(Owner::Thing(Handle { slot: 3, gen: 3 }))
        );
    }
}
