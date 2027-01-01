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
use fio_json::Value;
use fio_sim::hurt_numbers::Whose;
use fio_sim::sounds::{Owner, SoundRequest};
use fio_sim::PlaySession;
use fio_world::{Handle, World};

pub struct GameAudio {
    pub view: AudioView,
    /// This frame's requests (kept: no allocation once warm).
    queue: Vec<SoundRequest>,
    /// Those of the thing in hand, and the one of them that goes on.
    own: Vec<Request>,
    in_hand: Option<String>,
    engines: Engines,
    voices: Voices,
    /// The music that plays.
    music: Option<(String, f64)>,
    /// The level's Speakers in rooms of their own, and whether somebody is
    /// where one of them stops all other music.
    rooms: Vec<Room>,
    hushed: bool,
    /// The session's clock at the last frame, and how long nobody has been
    /// there.
    clock: f64,
    left: f64,
    /// Whether that is an area and no lift: there the music fades out, and in
    /// again afterwards; so much of it is left, 0 to 1.
    area: bool,
    level: f64,
    /// Whether a lift goes with a listener in it, and the music has died away
    /// for that.
    going: bool,
    faded: bool,
    /// The song that is loaded, or loading.
    song: Option<String>,
}

/// A Speaker that stops other music (`stops_music`) or that walls and doors
/// block (`walls_block`), and its room: a box about it, on the lift it rides,
/// or as far as it is heard.
#[derive(Debug)]
struct Room {
    speaker: Handle,
    alone: bool,
    walls: bool,
    /// How much of it comes through, once that is known.
    through: Option<f64>,
    /// The box's middle from the Speaker, and half of it.
    lift: Option<[[f64; 3]; 2]>,
    /// The lift, and where the Speaker is from its middle.
    car: Option<(Handle, [f64; 3])>,
    /// None: everywhere.
    radius: Option<f64>,
}

impl Room {
    /// Those of `world`, as it is before anything moves.
    fn all(world: &World) -> Vec<Room> {
        let t = &world.things;
        let has = |r: usize, key| t.props[r].get(key).is_some_and(Value::truthy);
        // (Elevator music has the rules of it without being told.)
        let lifts = |r: usize| {
            let file = t.props[r].get("sound_file").and_then(Value::as_str);
            file.is_some_and(|f| {
                let name = f.rsplit(['/', '\\']).next().unwrap_or(f);
                name.to_ascii_lowercase().starts_with("elevator")
            })
        };
        let is = |r: &usize| has(*r, "stops_music") || has(*r, "walls_block") || lifts(*r);
        let of = |r: usize| {
            let p = &t.props[r];
            let global = p.get("global").is_some_and(Value::truthy);
            let radius = p.get("radius").and_then(Value::as_f64).unwrap_or(512.0);
            let (car, lift) = lift_of(world, r).unzip();
            Room {
                speaker: t.handle(r),
                alone: has(r, "stops_music") || lifts(r),
                walls: has(r, "walls_block") || (lifts(r) && car.is_some()),
                through: None,
                lift,
                car,
                radius: (!global).then_some(radius),
            }
        };
        (0..t.len()).filter(is).map(of).collect()
    }

    /// Whether `ear` is there; a little further off counts for who `was`.
    fn hears(&self, speaker: [f64; 3], ear: [f32; 3], was: bool) -> bool {
        self.within(speaker, ear, if was { 16.0 } else { 0.0 })
    }

    fn within(&self, speaker: [f64; 3], ear: [f32; 3], more: f64) -> bool {
        let from: [f64; 3] = std::array::from_fn(|k| f64::from(ear[k]) - speaker[k]);
        match (self.lift, self.radius) {
            (Some([middle, half]), _) => {
                (0..3).all(|k| (from[k] - middle[k]).abs() <= half[k] + more)
            }
            (None, Some(radius)) => from.iter().map(|d| d * d).sum::<f64>().sqrt() <= radius + more,
            (None, None) => true,
        }
    }

    /// Whether it can be heard at `ear`, past walls and doors: `clear` tells
    /// if nothing is between two points.
    fn comes_to(
        &self,
        speaker: [f64; 3],
        ear: [f32; 3],
        clear: &dyn Fn([f32; 3], [f32; 3]) -> bool,
    ) -> bool {
        let far = |r: f64| {
            (0..3)
                .map(|k| (f64::from(ear[k]) - speaker[k]).powi(2))
                .sum::<f64>()
                > r * r
        };
        if self.lift.is_some() && self.hears(speaker, ear, false) {
            return true;
        }
        if self.radius.is_some_and(far) {
            return false;
        }
        let Some([middle, half]) = self.lift else {
            return clear(ear, speaker.map(|v| v as f32));
        };
        // (Somewhere in the lift, as high as the ear: its doorway need not be
        // straight ahead.)
        let at = |k: usize, by: f64| speaker[k] + middle[k] + by * half[k];
        let high = f64::from(ear[1]).clamp(at(1, -0.5), at(1, 0.5));
        let spots = [(0.0, 0.0), (0.6, 0.0), (-0.6, 0.0), (0.0, 0.6), (0.0, -0.6)];
        spots
            .iter()
            .any(|&(x, z)| clear(ear, [at(0, x), high, at(2, z)].map(|v| v as f32)))
    }
}

/// The room on the lift that the Speaker in row `r` rides: over its floor, to
/// a little above the Speaker.
fn lift_of(world: &World, r: usize) -> Option<((Handle, [f64; 3]), [[f64; 3]; 2])> {
    let p = &world.things.props[r];
    let name = p.get("parent_mover")?.as_str().filter(|n| !n.is_empty())?;
    let row = world.brushes.records.iter().position(|b| {
        b.get("is_mover").is_some_and(Value::truthy)
            && b.get("name").and_then(Value::as_str) == Some(name)
    })?;
    let mover = &world.brushes.records[row];
    let three = |v: Option<&Value>| -> Option<[f64; 3]> {
        let v = v?.as_array()?;
        let of = |k: usize| v.get(k).and_then(Value::as_f64);
        Some([of(0)?, of(1)?, of(2)?])
    };
    let (at, size) = (three(mover.get("pos"))?, three(mover.get("size"))?);
    let speaker = world.things.pos[r].to_array();
    // (As `parenting` has it: an offset of its own, or where it stands.)
    let own = three(p.get("parent_offset")).filter(|o| *o != [0.0; 3]);
    let over = own.unwrap_or(std::array::from_fn(|k| speaker[k] - at[k]));
    let high = (over[1] + 64.0).max(160.0);
    let room = [
        [-over[0], high / 2.0 - over[1], -over[2]],
        [size[0] / 2.0, high / 2.0, size[2] / 2.0],
    ];
    Some(((world.brushes.handle(row), over), room))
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

/// That of what the player has in hand.
const IN_HAND: u64 = 1 << 59;

/// How long whoever has left a room with music of its own waits for the other,
/// in seconds: nobody can have songs begin over and over at a doorway.
const AWAY: f64 = 1.5;

/// How long the music takes to fade out in an area with sound of its own, and
/// to come back afterwards, in seconds.
const FADES: f64 = 2.0;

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
            own: Vec::new(),
            in_hand: None,
            engines: Engines::default(),
            voices: Voices::default(),
            music: None,
            rooms: Vec::new(),
            hushed: false,
            clock: 0.0,
            left: 0.0,
            area: false,
            level: 1.0,
            going: false,
            faded: false,
            song: None,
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
        self.rooms = Room::all(world);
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

    /// What is heard of the thing in the player's own hand, and by them
    /// alone: `goes_on` for as long as it is given, and what begins now, so loud.
    pub fn in_hand(&mut self, goes_on: Option<&str>, begins: &[(&str, f64)]) {
        let play = |file: &str, volume: f64, looping: bool| {
            Request::Play(Play {
                file: file.into(),
                volume,
                looping,
                owner: looping.then_some(IN_HAND),
                wanted_by: String::new(),
                position: None,
                radius: None,
                global: true,
            })
        };
        if self.in_hand.as_deref() != goes_on {
            self.in_hand = goes_on.map(String::from);
            self.own.push(match goes_on {
                Some(file) => play(file, 1.0, true),
                None => Request::Fade { owner: IN_HAND },
            });
        }
        let begins = begins.iter().map(|b| play(b.0, b.1, false));
        self.own.extend(begins);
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
        let (mut music, mut passed) = (None, 0.0);
        if let Some(s) = session {
            music = Some(s.music.clone());
            s.drain_sounds(&mut self.queue);
            place(&mut self.queue, &s.motion);
            flying = rockets(s);
            along = voices(s, world);
            passed = (s.clock - self.clock).clamp(0.0, 0.1);
            self.clock = s.clock;
            let v = fio_math::Vec3::from_array;
            let clear = |a: [f32; 3], b: [f32; 3]| s.grid.has_line_of_sight(v(a), v(b), true);
            let (mut alone, mut going, mut in_lift) = (false, false, false);
            for room in &mut self.rooms {
                let owner = owner_key(Owner::Thing(room.speaker));
                let Some(r) = world.things.row(room.speaker) else {
                    continue;
                };
                // The lift itself says where it is, and that it goes or is
                // about to: whoever is in it then hears its music alone.
                let movers = &s.gameplay.state.movers;
                let lift = room.car.and_then(|(car, over)| {
                    let at = movers.position_of(car)?;
                    let goes = movers.mover_view(car).is_some_and(|m| m.running);
                    Some((std::array::from_fn(|k| at[k] + over[k]), goes))
                });
                let (at, goes) = lift.unwrap_or((world.things.pos[r].to_array(), false));
                let aboard = goes && listeners.iter().any(|l| room.within(at, l.pos, 24.0));
                let heard = aboard
                    || listeners.iter().any(|l| match room.walls {
                        true => room.comes_to(at, l.pos, &clear),
                        false => room.hears(at, l.pos, self.hushed),
                    });
                // (One that is silent stops nothing.)
                if room.alone && self.view.plays(owner) {
                    alone |= heard;
                    in_lift |= heard && room.car.is_some();
                    going |= aboard;
                }
                if room.walls {
                    // (A third of a second from none of it to all.)
                    let to = f64::from(u8::from(heard));
                    let was = room.through.unwrap_or(to);
                    let now = was + (to - was).clamp(-3.0 * passed, 3.0 * passed);
                    if room.through != Some(now) {
                        room.through = Some(now);
                        self.view.set_through(owner, now);
                    }
                }
            }
            // (Whoever goes in and out does not hear a song begin over and over.)
            self.left = if alone { 0.0 } else { self.left + passed };
            self.hushed = alone || (self.hushed && self.left < AWAY);
            self.going = going;
            if alone {
                self.area = !in_lift;
            }
        }
        let mut requests: Vec<Request> = self.queue.drain(..).map(|r| request(world, &r)).collect();
        requests.append(&mut self.own);
        self.engines.follow(&flying, &mut requests);
        self.voices.follow(&along, &mut requests);
        if let Some(music) = music {
            self.play_music(music, passed, &mut requests);
        }
        self.view.frame_at(requests, listeners);
    }

    /// The music is to be `wanted`, or none while that of a Speaker is alone:
    /// after it, it begins anew. It begins once it is loaded, which a long
    /// one does while the game goes on. There is never more than one: what is
    /// still heard of the last dies away as one begins, and as a lift goes.
    /// In an area with sound of its own it fades, `passed` seconds a call.
    fn play_music(&mut self, wanted: Option<(String, f64)>, passed: f64, out: &mut Vec<Request>) {
        // (Minutes of it are tens of megabytes.)
        if let Some((file, _)) = &wanted {
            if self.song.as_ref() != Some(file) {
                if let Some(was) = self.song.replace(file.clone()) {
                    self.view.library.forget(&was);
                }
            }
        }
        if self.going && !std::mem::replace(&mut self.faded, self.going) {
            out.push(Request::Fade { owner: MUSIC });
            self.music = None;
        }
        self.faded = self.going;
        let was_level = self.level;
        self.level = match (self.hushed, self.area) {
            (true, true) if self.music.is_none() => 0.0,
            (true, true) => (self.level - passed / FADES).max(0.0),
            (true, false) => 1.0,
            (false, _) => (self.level + passed / FADES).min(1.0),
        };
        let fading = self.hushed && self.area && self.level > 0.0;
        let now = wanted.filter(|_| !self.hushed || fading);
        if self.level != was_level {
            if let Some((_, volume)) = &self.music {
                self.view.set_volume(MUSIC, volume * self.level);
            }
        }
        if self.music == now {
            return;
        }
        if let (Some(was), Some(now)) = (&mut self.music, &now) {
            if was.0 == now.0 {
                was.1 = now.1;
                self.view.set_volume(MUSIC, now.1 * self.level);
                return;
            }
        }
        let was = self.music.take().is_some();
        let Some((file, volume)) = now else {
            if was {
                out.push(Request::Stop { owner: MUSIC });
            }
            return;
        };
        if was {
            out.push(Request::Fade { owner: MUSIC });
        }
        if self.view.is_open() && !self.view.library.fetch(&file) {
            return;
        }
        if !was {
            out.push(Request::Fade { owner: MUSIC });
        }
        out.push(Request::Play(Play {
            file: file.clone(),
            volume: volume * self.level,
            looping: true,
            owner: Some(MUSIC),
            wanted_by: "music".into(),
            position: None,
            radius: None,
            global: true,
        }));
        self.music = Some((file, volume));
    }

    /// The song that plays, apart from one that comes to its end.
    pub fn music(&self) -> Option<&str> {
        self.music.as_ref().map(|m| m.0.as_str())
    }

    /// `stop_all_sounds()`: the game's sounds stop and the requests still
    /// queued are dropped.
    pub fn stop_all(&mut self, session: Option<&mut PlaySession>) {
        if let Some(s) = session {
            s.gameplay.state.sounds.clear();
        }
        self.queue.clear();
        self.own.clear();
        self.in_hand = None;
        self.engines.on.clear();
        self.voices.on.clear();
        self.music = None;
        (self.hushed, self.area, self.level) = (false, false, 1.0);
        (self.going, self.faded) = (false, false);
        self.rooms.iter_mut().for_each(|r| r.through = None);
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

    /// However one goes in and out of a lift, there is one song at a time.
    #[test]
    fn a_lift_and_a_song_never_play_over_each_other() {
        let mut a = GameAudio::new(Path::new("."), false);
        let song = Some(("music/a.ogg".to_string(), 0.5));
        let mut step = |hushed, going, wanted: &Option<(String, f64)>| {
            let mut out = Vec::new();
            (a.hushed, a.going) = (hushed, going);
            a.play_music(wanted.clone(), 0.016, &mut out);
            let tell = |r: &Request| match r {
                Request::Play(_) => 'p',
                Request::Stop { .. } => 'e',
                Request::Fade { .. } => 'f',
                Request::Move { .. } => 'm',
            };
            out.iter().map(tell).collect::<String>()
        };
        // It begins; the doors open: its end; the lift goes: that dies away.
        assert_eq!(step(false, false, &song), "fp");
        assert_eq!(step(false, false, &song), "");
        assert_eq!(step(true, false, &song), "e");
        assert_eq!(step(true, true, &song), "f");
        assert_eq!(step(true, true, &song), "");
        assert_eq!(step(true, false, &song), "");
        assert_eq!(step(false, false, &song), "fp");
        // The lift goes at once, with no door before it.
        assert_eq!(step(true, true, &song), "f");
        assert_eq!(step(true, false, &song), "");
        // Out again while an end is still heard: that is gone first.
        assert_eq!(step(false, false, &song), "fp");
        assert_eq!(step(true, false, &song), "e");
        assert_eq!(step(false, false, &song), "fp");
        // Louder: it goes on. Another: the first dies away. None: its end.
        assert_eq!(step(false, false, &Some(("music/a.ogg".into(), 0.3))), "");
        assert_eq!(step(false, false, &Some(("music/b.ogg".into(), 0.3))), "fp");
        assert_eq!(step(false, false, &None), "e");
        // A match that ends in the lift begins nothing outside.
        assert_eq!(step(false, false, &song), "fp");
        assert_eq!(step(true, true, &None), "f");
        assert_eq!(step(false, false, &None), "");
    }

    /// An area with sound of its own: the music fades out as one goes in,
    /// stays away until one has left, and fades in again.
    #[test]
    fn in_an_area_the_music_fades_out_and_comes_back_afterwards() {
        let mut a = GameAudio::new(Path::new("."), false);
        let song = Some(("music/a.ogg".to_string(), 0.5));
        let mut step = |hushed, seconds: f64| {
            let mut out = Vec::new();
            (a.hushed, a.area) = (hushed, true);
            for _ in 0..(seconds * 20.0).round() as usize {
                a.play_music(song.clone(), 0.05, &mut out);
            }
            let begins = out.iter().filter(|r| matches!(r, Request::Play(_))).count();
            let ends = out
                .iter()
                .filter(|r| matches!(r, Request::Stop { .. }))
                .count();
            (
                begins,
                ends,
                (a.level * 100.0).round() as i32,
                a.music().is_some(),
            )
        };
        assert_eq!(step(false, 0.5), (1, 0, 100, true));
        assert_eq!(step(true, 1.0), (0, 0, 50, true), "half way out");
        assert_eq!(step(false, 0.5), (0, 0, 75, true), "back: the same song");
        assert_eq!(step(true, 3.0), (0, 1, 0, false));
        assert_eq!(step(true, 60.0), (0, 0, 0, false), "not while one is there");
        assert_eq!(step(false, 1.0), (1, 0, 50, true), "outside: it fades in");
        assert_eq!(step(false, 5.0), (0, 0, 100, true));
    }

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

    /// Lift music stops the game's for whoever is in the lift, not at its
    /// door; and a Speaker anywhere else as far as it is heard.
    #[test]
    fn music_in_a_lift_is_alone_there() {
        let level = r#"{"brushes": [{"id": "l", "name": "Lift", "is_mover": true, "pos": [100, -4, 0], "size": [300, 8, 200]}],
            "things": [{"type": "speaker", "pos": [100, 146, 50], "properties": {"stops_music": true, "parent_mover": "Lift", "radius": 500}},
                       {"type": "speaker", "pos": [0, 0, 900], "properties": {"stops_music": true, "radius": 100}},
                       {"type": "speaker", "pos": [0, 0, 0], "properties": {"radius": 100}}]}"#;
        let world = World::from_level(&fio_json::parse(level).unwrap()).unwrap();
        let all = Room::all(&world);
        assert_eq!(all.len(), 2);
        // (It has gone up by 1000.)
        let in_lift = |ear, was| all[0].hears([100.0, 1146.0, 50.0], ear, was);
        assert!(in_lift([-40.0, 1090.0, -90.0], false));
        assert!(!in_lift([100.0, 1090.0, 110.0], false), "at the door");
        assert!(in_lift([100.0, 1090.0, 110.0], true), "not quite out");
        assert!(!in_lift([100.0, 1090.0, 120.0], true));
        assert!(!in_lift([100.0, 90.0, 0.0], false), "under it");
        // Past walls: whoever is in the lift, or near it and nothing between.
        let there = |ear, open| all[0].comes_to([100.0, 1146.0, 50.0], ear, &|_, _| open);
        assert!(there([100.0, 1090.0, 0.0], false));
        assert!(!there([100.0, 1090.0, 200.0], false) && there([100.0, 1090.0, 200.0], true));
        assert!(!there([100.0, 1090.0, 700.0], true), "too far");
        assert!(all[1].hears([0.0, 0.0, 900.0], [0.0, 60.0, 850.0], false));
        assert!(!all[1].hears([0.0, 0.0, 900.0], [0.0, 60.0, 800.0], false));
    }

    /// The lifts of Multiplayer's arenas that have music: it is a file that
    /// Fio has, and whoever stands in one hears no other.
    #[test]
    fn the_arenas_lifts_have_their_music() {
        let root = fio_sim::assets::default_project_root();
        let mut audio = GameAudio::new(&root, false);
        for (map, lifts) in [("DM_Retro", 1)] {
            let file = root.join(format!("sdk/examples/multiplayer/maps/{map}.json"));
            let level = fio_json::parse(&std::fs::read_to_string(file).unwrap()).unwrap();
            let world = World::from_level(&level).unwrap();
            let all = Room::all(&world);
            assert_eq!(all.len(), lifts, "{map}");
            for lift in all {
                assert!(lift.alone && lift.walls);
                let r = world.things.row(lift.speaker).unwrap();
                let name = world.things.props[r].get("sound_file").unwrap();
                let pcm = audio.view.library.get(name.as_str().unwrap());
                assert!(pcm.is_some_and(|p| p.seconds() > 20.0), "{map}: {name:?}");
                let at = world.things.pos[r].to_array();
                let [middle, half] = lift.lift.expect("it rides the lift");
                let floor = at[1] + middle[1] - half[1];
                let ear = |by: f64| {
                    [
                        (at[0] + middle[0] + by) as f32,
                        floor as f32 + 100.0,
                        (at[2] + middle[2]) as f32,
                    ]
                };
                assert!(
                    lift.hears(at, ear(0.0), false) && !lift.hears(at, ear(half[0] + 40.0), false)
                );
            }
        }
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

    /// What is in hand is heard for as long as it goes on, and fades then.
    #[test]
    fn a_thing_in_hand_is_heard_as_long_as_it_goes_on() {
        let root = fio_sim::assets::default_project_root();
        let mut a = GameAudio::new(&root, false);
        let mut step = |on: Option<&str>, begins: &[(&str, f64)]| {
            a.in_hand(on, begins);
            std::mem::take(&mut a.own)
        };
        assert_eq!(step(None, &[]), []);
        let first = step(Some("a.ogg"), &[]);
        assert!(matches!(&first[..], [Request::Play(p)] if p.looping && p.owner == Some(IN_HAND)));
        assert_eq!(step(Some("a.ogg"), &[]), []);
        let ends = step(None, &[("b.ogg", 0.5)]);
        let [Request::Fade { owner: IN_HAND }, Request::Play(p)] = &ends[..] else {
            panic!("{ends:?}");
        };
        assert!(!p.looping && p.owner.is_none() && p.volume == 0.5);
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
                    Request::Stop { owner } | Request::Fade { owner } => ('-', owner & 0xFF, 0.0),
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
