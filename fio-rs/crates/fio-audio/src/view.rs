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
//! over one buffer.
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
    Stop { owner: u64 },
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
}

struct Tracked {
    voice: VoiceId,
    meta: Meta,
    gains: [f32; 2],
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
    /// One-shots (and untracked loops) still playing, for a
    /// [`AudioView::stop_all`] that spares the preview.
    one_shots: Vec<VoiceId>,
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
            one_shots: Vec::new(),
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
                .map(|t| t.voice)
                .chain(self.one_shots.iter().copied())
            {
                self.mixer.stop(voice);
            }
        }
        self.tracked.clear();
        self.one_shots.clear();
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
                    if let Some(t) = self.tracked.remove(&owner) {
                        self.mixer.stop(t.voice);
                    }
                }
                Request::Play(p) => self.play(p, listeners),
            }
        }
        let (sound, music) = (self.sound_volume, self.music_volume);
        for t in self.tracked.values_mut() {
            let m = &t.meta;
            let kind = if m.music { music } else { sound };
            let gains = channel_volume(
                nearest(listeners, m.position),
                m.position,
                m.radius,
                m.global,
                m.volume,
                kind,
            )
            .gains();
            if gains != t.gains {
                t.gains = gains;
                self.mixer.set_gains(t.voice, gains);
            }
        }
        self.poll_preview();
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
        if let Some(owner) = p.owner {
            if let Some(t) = self.tracked.remove(&owner) {
                self.mixer.stop(t.voice);
            }
        }
        let meta = Meta {
            position: p.position,
            radius: p.radius.unwrap_or(DEFAULT_RADIUS),
            global: p.global,
            volume: p.volume,
            music: is_music(&p.file),
        };
        let kind = if meta.music {
            self.music_volume
        } else {
            self.sound_volume
        };
        let gains = channel_volume(
            nearest(listeners, meta.position),
            meta.position,
            meta.radius,
            meta.global,
            meta.volume,
            kind,
        )
        .gains();
        let Some(voice) = self.mixer.play(pcm, p.looping, gains) else {
            return;
        };
        match p.owner {
            Some(owner) if p.looping => {
                self.tracked.insert(owner, Tracked { voice, meta, gains });
            }
            _ => self.one_shots.push(voice),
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
            // A loop the mixer had no voice for (pygame: no channel) is
            // not tracked.
            self.tracked.retain(|_, t| t.voice != id);
        }
    }
}
