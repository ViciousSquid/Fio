//! The game's sound requests, played: `engine/view_audio.py`'s
//! `_process_sound_queue`, `stop_all_sounds`, `begin_level` and volumes,
//! plus the Asset Browser's preview (`editor/audio_list.py`'s
//! `SoundPreview`).
//!
//! Each render frame the queued requests are played in order:
//!
//! * `Stop(owner)` stops the owner's tracked looping sound.
//! * `Play` looks its file up (a miss is reported and skipped), stops the
//!   owner's tracked looping sound if it has an owner, starts the sound and
//!   sets its volumes from the listener: positional sounds by distance and
//!   pan, global ones and those with no position at their plain volume.
//!   Looping owned sounds are tracked; one-shots keep the mix they started
//!   with.
//!
//! Then every tracked loop is mixed again for where the listener is now.
//! Better than Python: a loop's new volumes go to the mixer only when they
//! changed (Python set them on every channel every frame), and they ramp
//! over one buffer. A loop out of earshot has no voice, so a map may have any
//! number of them: they are filed by the cells they are heard in, the
//! listeners' cells alone are looked at, and one that comes into earshot is
//! where it would be had it played all along. While nothing moves, nothing is
//! looked at.
//!
//! Like Python, pausing play does not stop sounds; leaving Play does
//! ([`AudioView::stop_all`]).

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use fio_format::audio_paths::is_music;

use crate::decode::{decode, Pcm, MIX_RATE};
use crate::library::Library;
use crate::mixer::{mixer, Mixer, MixerHandle, VoiceId};
use crate::output::Output;
use crate::spatial::{channel_volume, nearest, Listener};

/// `_spatial_sound_mix`'s default radius (a request without one).
pub const DEFAULT_RADIUS: f64 = 512.0;

/// One queued sound request (`game_state.queue_sound(dict)`), with the
/// owner (`entity_id`) as a number the caller chooses.
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    Play(Play),
    Stop {
        owner: u64,
    },
    /// The owner's loop, or the end of it that is still heard, dies away
    /// quickly.
    Fade {
        owner: u64,
    },
    /// The owner's loop is heard from here now (nothing for one not playing).
    Move {
        owner: u64,
        position: [f64; 3],
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Play {
    pub file: String,
    pub volume: f64,
    pub looping: bool,
    pub owner: Option<u64>,
    /// Who asked, for the missing-file list (`"entity N"`, or empty).
    pub wanted_by: String,
    pub position: Option<[f64; 3]>,
    /// `None`: the request had none ([`DEFAULT_RADIUS`]).
    pub radius: Option<f64>,
    pub global: bool,
}

/// How a tracked loop is mixed (`_speaker_mix[entity_id]`).
#[derive(Clone, Debug)]
struct Meta {
    position: Option<[f64; 3]>,
    radius: f64,
    global: bool,
    volume: f64,
    music: bool,
    /// How much of it comes through, 0 to 1.
    through: f64,
}

impl Meta {
    /// `volumes`: of sounds, and of music.
    fn gains(&self, listeners: &[Listener], volumes: [f64; 2]) -> [f32; 2] {
        let l = nearest(listeners, self.position);
        channel_volume(
            l,
            self.position,
            self.radius,
            self.global,
            self.volume * self.through,
            volumes[usize::from(self.music)],
        )
        .gains()
    }
}

struct Tracked {
    /// `None`: out of earshot.
    voice: Option<VoiceId>,
    pcm: Arc<Pcm>,
    /// [`MixerHandle::clock`] when it was asked for.
    began: f64,
    meta: Meta,
    gains: [f32; 2],
}

/// The cells the loops are filed in, in world units.
const CELL: f64 = 512.0;
/// One heard in more cells than this is filed as heard everywhere.
const WIDE: i64 = 256;

type Cell = (i64, i64);

fn cell_of(x: f64, z: f64) -> Cell {
    ((x / CELL).floor() as i64, (z / CELL).floor() as i64)
}

/// The loops, by where they are heard.
#[derive(Default)]
struct Places {
    cells: HashMap<Cell, Vec<u64>>,
    everywhere: Vec<u64>,
}

impl Places {
    /// The first and the last cell; `None`: everywhere.
    fn span(meta: &Meta) -> Option<(Cell, Cell)> {
        let [x, _, z] = meta.position.filter(|_| !meta.global)?;
        // (A unit more: distances are measured in `f32`.)
        let r = meta.radius.max(0.0) * 1.001 + 1.0;
        let (a, b) = (cell_of(x - r, z - r), cell_of(x + r, z + r));
        let many = |a: i64, b: i64| b.saturating_sub(a).saturating_add(1);
        let n = many(a.0, b.0).saturating_mul(many(a.1, b.1));
        (x.is_finite() && z.is_finite() && n <= WIDE).then_some((a, b))
    }

    fn each(&mut self, meta: &Meta, mut f: impl FnMut(&mut Vec<u64>)) {
        match Self::span(meta) {
            None => f(&mut self.everywhere),
            Some((a, b)) => {
                for cell in (a.0..=b.0).flat_map(|x| (a.1..=b.1).map(move |z| (x, z))) {
                    f(self.cells.entry(cell).or_default());
                }
            }
        }
    }

    fn add(&mut self, owner: u64, meta: &Meta) {
        self.each(meta, |list| list.push(owner));
    }

    fn remove(&mut self, owner: u64, meta: &Meta) {
        self.each(meta, |list| list.retain(|o| *o != owner));
        self.cells.retain(|_, list| !list.is_empty());
    }

    /// Those that may be heard by one of `listeners`.
    fn near(&self, listeners: &[Listener], out: &mut Vec<u64>) {
        out.extend(&self.everywhere);
        for l in listeners {
            let here = self.cells.get(&cell_of(l.pos[0].into(), l.pos[2].into()));
            out.extend(here.into_iter().flatten());
        }
    }
}

pub struct AudioView {
    pub library: Library,
    output: Output,
    mixer: MixerHandle,
    /// `[Audio] sound_volume`, 0..1: every sound but music.
    pub sound_volume: f64,
    /// `[Audio] music_volume`, 0..1: files from `assets/music`.
    pub music_volume: f64,
    tracked: HashMap<u64, Tracked>,
    places: Places,
    /// The owners of the loops with a voice.
    heard: Vec<u64>,
    /// What the loops were last mixed for: the listeners and the two volumes.
    /// `None`: a loop has come since.
    mixed: Option<(Vec<Listener>, [f64; 2])>,
    /// How many loops have been looked at.
    pub looked: u64,
    /// One-shots (and untracked loops) still playing, for a
    /// [`AudioView::stop_all`] that spares the preview.
    one_shots: Vec<VoiceId>,
    /// Whose loop is coming to its end, and its voice.
    endings: Vec<(u64, VoiceId)>,
    /// How much of an owner's loop comes through ([`AudioView::set_through`]).
    through: HashMap<u64, f64>,
    preview: Option<(VoiceId, String)>,
    /// Plays skipped because no output is open.
    pub skipped_offline: u64,
}

impl AudioView {
    /// Sounds of the project at `root`, played on the default device
    /// (opened on a thread of its own, retried while there is none).
    pub fn with_device(root: &Path) -> AudioView {
        let (handle, m) = mixer(MIX_RATE);
        AudioView::new(root, Output::device(m), handle)
    }

    /// Sounds mixed by the caller: the returned [`Mixer`] renders them
    /// ([`Mixer::render`]) at `rate`. Tests and offline renders.
    pub fn offline(root: &Path, rate: u32) -> (AudioView, Mixer) {
        let (handle, m) = mixer(rate);
        (AudioView::new(root, Output::offline(), handle), m)
    }

    /// No sound at all.
    pub fn silent(root: &Path) -> AudioView {
        let (handle, _m) = mixer(MIX_RATE);
        AudioView::new(root, Output::none(), handle)
    }

    fn new(root: &Path, output: Output, mixer: MixerHandle) -> AudioView {
        AudioView {
            library: Library::new(root),
            output,
            mixer,
            sound_volume: 1.0,
            music_volume: 1.0,
            tracked: HashMap::new(),
            places: Places::default(),
            heard: Vec::new(),
            mixed: None,
            looked: 0,
            one_shots: Vec::new(),
            endings: Vec::new(),
            through: HashMap::new(),
            preview: None,
            skipped_offline: 0,
        }
    }

    /// Whether sounds play (an output is open).
    pub fn is_open(&self) -> bool {
        self.output.is_open()
    }

    /// The output device's rate, 0 while none is open.
    pub fn device_rate(&self) -> u32 {
        self.output.rate()
    }

    /// Voices playing as of the mixer's last buffer.
    pub fn playing(&self) -> usize {
        self.mixer.playing()
    }

    /// Owners with a tracked looping sound.
    pub fn tracked(&self) -> usize {
        self.tracked.len()
    }

    /// Whether the owner's loop goes on.
    pub fn plays(&self, owner: u64) -> bool {
        self.tracked.contains_key(&owner)
    }

    /// The owner's loop is this loud now.
    pub fn set_volume(&mut self, owner: u64, volume: f64) {
        if let Some(t) = self.tracked.get_mut(&owner) {
            t.meta.volume = volume;
            self.mixed = None;
        }
    }

    /// So much of the owner's loop comes through, 0 to 1 (walls, doors).
    pub fn set_through(&mut self, owner: u64, through: f64) {
        self.through.insert(owner, through);
        if let Some(t) = self.tracked.get_mut(&owner) {
            if t.meta.through != through {
                t.meta.through = through;
                self.mixed = None;
            }
        }
    }

    /// `begin_level(things)`: the level's speaker files, loaded now.
    pub fn begin_level<'a>(&mut self, sound_files: impl IntoIterator<Item = &'a str>) -> usize {
        self.library.begin_level(sound_files)
    }

    /// `stop_all_sounds()`: every game sound stops, nothing stays tracked.
    /// (The caller also drops the requests still queued.) A preview is not
    /// a game sound and plays on, as `pygame.mixer.music` did.
    pub fn stop_all(&mut self) {
        if self.preview.is_none() {
            self.mixer.stop_all();
        } else {
            for voice in self
                .tracked
                .values()
                .filter_map(|t| t.voice)
                .chain(self.one_shots.iter().copied())
            {
                self.mixer.stop(voice);
            }
        }
        self.tracked.clear();
        self.places = Places::default();
        self.heard.clear();
        self.one_shots.clear();
        self.endings.clear();
        self.through.clear();
    }

    /// `_process_sound_queue()`, once a render frame, with the listener
    /// (the Play camera) where it is this frame.
    pub fn frame(&mut self, requests: impl IntoIterator<Item = Request>, listener: &Listener) {
        self.frame_at(requests, std::slice::from_ref(listener));
    }

    /// [`Self::frame`] with several listeners (split screen's players): each
    /// sound is heard by the one it is nearest to. There is at least one.
    pub fn frame_at(
        &mut self,
        requests: impl IntoIterator<Item = Request>,
        listeners: &[Listener],
    ) {
        self.library.poll();
        for request in requests {
            match request {
                Request::Stop { owner } => {
                    if let Some(voice) = self.untrack(owner) {
                        self.mixer.finish(voice);
                        self.one_shots.push(voice);
                        self.endings.retain(|e| e.0 != owner);
                        self.endings.push((owner, voice));
                    }
                }
                Request::Fade { owner } => {
                    let loops = self.untrack(owner);
                    self.one_shots.extend(loops);
                    let ends = self.endings.iter().filter(|e| e.0 == owner).map(|e| e.1);
                    for voice in loops.into_iter().chain(ends) {
                        self.mixer.fade(voice);
                    }
                    self.endings.retain(|e| e.0 != owner);
                }
                Request::Play(p) => self.play(p, listeners),
                Request::Move { owner, position } => self.shift(owner, position),
            }
        }
        self.mix_loops(listeners);
        self.poll_preview();
    }

    /// The owner's loop goes on from another place.
    fn shift(&mut self, owner: u64, position: [f64; 3]) {
        let Some(t) = self.tracked.get_mut(&owner) else {
            return;
        };
        if t.meta.position.is_none_or(|p| p == position) {
            return;
        }
        let before = Places::span(&t.meta);
        let old = t.meta.clone();
        t.meta.position = Some(position);
        if Places::span(&t.meta) != before {
            self.places.remove(owner, &old);
            self.places.add(owner, &t.meta);
        }
        self.mixed = None;
    }

    /// The owner's loop is forgotten; its voice, if it is heard, is to stop.
    #[must_use]
    fn untrack(&mut self, owner: u64) -> Option<VoiceId> {
        let t = self.tracked.remove(&owner)?;
        self.places.remove(owner, &t.meta);
        self.heard.retain(|o| *o != owner);
        t.voice
    }

    fn mix_loops(&mut self, listeners: &[Listener]) {
        let volumes = [self.sound_volume, self.music_volume];
        if self
            .mixed
            .as_ref()
            .is_some_and(|(l, v)| l == listeners && *v == volumes)
        {
            return;
        }
        self.mixed = Some((listeners.to_vec(), volumes));
        let mut near = std::mem::take(&mut self.heard);
        self.places.near(listeners, &mut near);
        near.sort_unstable();
        near.dedup();
        self.looked += near.len() as u64;
        near.retain(|owner| {
            let Some(t) = self.tracked.get_mut(owner) else {
                return false;
            };
            let gains = t.meta.gains(listeners, volumes);
            if gains == [0.0; 2] {
                if let Some(voice) = t.voice.take() {
                    self.mixer.stop(voice);
                }
                t.gains = gains;
                return false;
            }
            match t.voice {
                None => {
                    t.voice = self.mixer.play_from(
                        t.pcm.clone(),
                        self.mixer.clock() - t.began,
                        true,
                        gains,
                    )
                }
                Some(voice) if gains != t.gains => self.mixer.set_gains(voice, gains),
                _ => {}
            }
            t.gains = gains;
            t.voice.is_some()
        });
        self.heard = near;
    }

    fn play(&mut self, p: Play, listeners: &[Listener]) {
        if p.file.is_empty() {
            return;
        }
        // Python: no mixer, no lookup, nothing remembered.
        if !self.output.is_open() {
            self.skipped_offline += 1;
            return;
        }
        self.library.wanted_by = p.wanted_by.clone();
        let Some(pcm) = self.library.get(&p.file) else {
            return;
        };
        if let Some(voice) = p.owner.and_then(|owner| self.untrack(owner)) {
            self.mixer.stop(voice);
        }
        let meta = Meta {
            position: p.position,
            radius: p.radius.unwrap_or(DEFAULT_RADIUS),
            global: p.global,
            volume: p.volume,
            music: is_music(&p.file),
            through: p
                .owner
                .and_then(|o| self.through.get(&o))
                .map_or(1.0, |t| *t),
        };
        match p.owner {
            Some(owner) if p.looping => {
                // Its voice is given where the loops are mixed, below.
                self.places.add(owner, &meta);
                let began = self.mixer.clock();
                self.tracked.insert(
                    owner,
                    Tracked {
                        voice: None,
                        pcm,
                        began,
                        meta,
                        gains: [0.0; 2],
                    },
                );
                self.mixed = None;
            }
            _ => {
                let gains = meta.gains(listeners, [self.sound_volume, self.music_volume]);
                self.one_shots
                    .extend(self.mixer.play(pcm, p.looping, gains));
            }
        }
    }

    /// The Asset Browser's preview: one sound at a time, at full volume,
    /// apart from the game's sounds (`SoundPreview.play`). `name` is for
    /// [`AudioView::previewing`] (the asset's path). Err when there is no
    /// output or the bytes are no sound this can decode.
    pub fn preview_bytes(&mut self, name: &str, bytes: &[u8]) -> Result<(), String> {
        self.preview_bytes_at(name, bytes, 1.0)
    }

    /// [`AudioView::preview_bytes`] at `volume` (0 to 1).
    pub fn preview_bytes_at(
        &mut self,
        name: &str,
        bytes: &[u8],
        volume: f32,
    ) -> Result<(), String> {
        self.stop_preview();
        if !self.output.is_open() {
            return Err("no audio device".into());
        }
        let pcm = Arc::new(decode(bytes)?);
        self.preview_pcm(name, pcm, volume)
    }

    /// [`AudioView::preview_bytes`] of a file on disk.
    pub fn preview_file(&mut self, path: &Path) -> Result<(), String> {
        let bytes =
            std::fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        self.preview_bytes(&path.to_string_lossy(), &bytes)
    }

    fn preview_pcm(&mut self, name: &str, pcm: Arc<Pcm>, volume: f32) -> Result<(), String> {
        let voice = self
            .mixer
            .play(pcm, false, [volume; 2])
            .ok_or("the mixer is busy")?;
        self.preview = Some((voice, name.to_string()));
        Ok(())
    }

    /// `SoundPreview.stop()`.
    pub fn stop_preview(&mut self) {
        if let Some((voice, _)) = self.preview.take() {
            self.mixer.stop(voice);
        }
    }

    /// The previewing sound's name, until it ends or is stopped (checked
    /// each [`AudioView::frame`], or by [`AudioView::poll_preview`]).
    pub fn previewing(&self) -> Option<&str> {
        self.preview.as_ref().map(|p| p.1.as_str())
    }

    /// Notice a preview that ended by itself without a game frame (the
    /// editor, out of Play): `SoundPreview._poll`.
    pub fn poll_preview(&mut self) {
        for id in self.mixer.take_ended() {
            if self.preview.as_ref().is_some_and(|p| p.0 == id) {
                self.preview = None;
            }
            self.one_shots.retain(|&v| v != id);
            self.endings.retain(|e| e.1 != id);
            // A loop the mixer had no voice for (pygame: no channel) is
            // not tracked.
            let lost = |o: &&u64| self.tracked.get(*o).is_some_and(|t| t.voice == Some(id));
            if let Some(owner) = self.heard.iter().find(lost).copied() {
                let _ = self.untrack(owner);
            }
        }
    }
}
