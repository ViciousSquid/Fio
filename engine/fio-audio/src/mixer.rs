//! The mixer: what plays, summed into the output, in the audio callback.
//!
//! Python's is SDL_mixer (pygame's), 8 channels: a sound asked for while all
//! eight play is not played. This one has [`MAX_VOICES`] voices (the same
//! rule, more room: a fire fight no longer drops its own shots).
//!
//! The control side ([`MixerHandle`], the UI thread) and the callback
//! ([`Mixer::render`], the device's thread) share nothing but two bounded
//! queues: commands one way, finished sounds the other, so the callback
//! never locks, waits or frees a decoded sound (the control side drops it),
//! and allocates nothing after start-up. A voice's gains change by a ramp
//! over one buffer, not a step (no click when a looping speaker's volume
//! follows the camera).

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TrySendError};
use std::sync::Arc;

use crate::decode::{Pcm, MIX_RATE};

/// Voices playing at once, at most.
pub const MAX_VOICES: usize = 32;
/// Commands queued between two callbacks, at most (a frame's requests).
const COMMANDS: usize = 1024;

pub type VoiceId = u64;

/// What the control side asks of the mixer.
pub enum Command {
    /// Start `pcm` now (`Sound.play(loops)`), at `gains` (left, right),
    /// `from` that many of its frames.
    Play {
        id: VoiceId,
        pcm: Arc<Pcm>,
        from: f64,
        looping: bool,
        gains: [f32; 2],
    },
    /// A playing voice's new volumes (`Channel.set_volume`).
    Gains { id: VoiceId, gains: [f32; 2] },
    /// `Channel.stop()`.
    Stop { id: VoiceId },
    /// A loop comes to its end: what its sound has after the part that
    /// repeats is played, then it is over. One without such an end stops.
    Finish { id: VoiceId },
    /// A voice dies away quickly, over [`FADE`] seconds.
    Fade { id: VoiceId },
    /// `pygame.mixer.stop()`.
    StopAll,
}

struct Voice {
    id: VoiceId,
    pcm: Arc<Pcm>,
    /// Position in source frames.
    pos: f64,
    looping: bool,
    gains: [f32; 2],
    target: [f32; 2],
    /// Where the loop was as it came to its end, and how many frames of it
    /// are still to be heard, dying away under the end.
    under: (f64, u32),
    /// Dying away: how much of it there still is.
    fade: Option<f32>,
}

/// How long a voice takes to die away, in seconds.
const FADE: f32 = 0.3;

/// So many frames a loop dies away under its end.
const UNDER: u32 = 900;

impl Voice {
    /// The frames that repeat.
    fn around(&self) -> [f64; 2] {
        let [from, to] = self.pcm.loops.unwrap_or([0, self.pcm.frames()]);
        [from as f64, to as f64]
    }

    /// The sound at `p` of its frames, between two of them.
    fn at(&self, p: f64) -> (f32, f32) {
        let src = &self.pcm.samples;
        let (k, last) = (p as usize, src.len() / 2 - 1);
        let k = k.min(last);
        let frac = (p - k as f64) as f32;
        if frac == 0.0 {
            return (src[2 * k], src[2 * k + 1]);
        }
        let n = match self.around() {
            [from, to] if self.looping && k + 1 >= to as usize => from as usize,
            _ => (k + 1).min(last),
        };
        let mix = |ear: usize| src[2 * k + ear] + (src[2 * n + ear] - src[2 * k + ear]) * frac;
        (mix(0), mix(1))
    }
}

/// The callback's side.
pub struct Mixer {
    rate: u32,
    /// Source frames per output frame (1 at the mix rate).
    step: f64,
    voices: Vec<Voice>,
    commands: Receiver<Command>,
    retired: SyncSender<(VoiceId, Arc<Pcm>)>,
    playing: Arc<AtomicUsize>,
    /// How many frames at [`MIX_RATE`] have been rendered (`f64` bits).
    clock: Arc<AtomicU64>,
    /// Plays refused for want of a free voice.
    pub refused: u64,
}

/// The control side.
pub struct MixerHandle {
    commands: SyncSender<Command>,
    retired: Receiver<(VoiceId, Arc<Pcm>)>,
    playing: Arc<AtomicUsize>,
    clock: Arc<AtomicU64>,
    next: VoiceId,
    /// Voices that ended (by themselves, stopped or refused) since the
    /// last [`MixerHandle::take_ended`].
    ended: Vec<VoiceId>,
    /// What had no room in the queue and must not be lost: a voice's end, and
    /// its last volume.
    owed: Vec<Command>,
}

/// A mixer whose output runs at `rate` Hz, and the handle that drives it.
pub fn mixer(rate: u32) -> (MixerHandle, Mixer) {
    let (ctx, crx) = sync_channel(COMMANDS);
    // Room for every voice and every refused play between two drains, so
    // the callback never has to drop a sound itself.
    let (rtx, rrx) = sync_channel(MAX_VOICES + COMMANDS);
    let playing = Arc::new(AtomicUsize::new(0));
    let clock = Arc::new(AtomicU64::new(0));
    let mut m = Mixer {
        rate: MIX_RATE,
        step: 1.0,
        voices: Vec::with_capacity(MAX_VOICES),
        commands: crx,
        retired: rtx,
        playing: playing.clone(),
        clock: clock.clone(),
        refused: 0,
    };
    m.set_rate(rate);
    (
        MixerHandle {
            commands: ctx,
            retired: rrx,
            playing,
            clock,
            next: 1,
            ended: Vec::new(),
            owed: Vec::new(),
        },
        m,
    )
}

impl MixerHandle {
    /// Start `pcm`; the voice's id, for later gains and stops. `None` when
    /// the queue is full (the request is dropped, as pygame drops a sound
    /// with no free channel).
    pub fn play(&mut self, pcm: Arc<Pcm>, looping: bool, gains: [f32; 2]) -> Option<VoiceId> {
        self.play_from(pcm, 0.0, looping, gains)
    }

    /// How far the mix has come, in frames at [`MIX_RATE`].
    pub fn clock(&self) -> f64 {
        f64::from_bits(self.clock.load(Ordering::Relaxed))
    }

    /// [`MixerHandle::play`], `from` that many frames into the sound.
    pub fn play_from(
        &mut self,
        pcm: Arc<Pcm>,
        from: f64,
        looping: bool,
        gains: [f32; 2],
    ) -> Option<VoiceId> {
        let id = self.next;
        self.next += 1;
        self.send(Command::Play {
            id,
            pcm,
            from,
            looping,
            gains,
        })
        .then_some(id)
    }

    pub fn set_gains(&mut self, id: VoiceId, gains: [f32; 2]) {
        self.send(Command::Gains { id, gains });
    }

    pub fn stop(&mut self, id: VoiceId) {
        self.send(Command::Stop { id });
    }

    /// Bring a loop to its end ([`Command::Finish`]).
    pub fn finish(&mut self, id: VoiceId) {
        self.send(Command::Finish { id });
    }

    /// A voice dies away quickly ([`Command::Fade`]).
    pub fn fade(&mut self, id: VoiceId) {
        self.send(Command::Fade { id });
    }

    pub fn stop_all(&mut self) {
        self.send(Command::StopAll);
    }

    /// Voices playing as of the last callback.
    pub fn playing(&self) -> usize {
        self.playing.load(Ordering::Relaxed)
    }

    /// Let go of the sounds the mixer has finished with (here, not in the
    /// callback).
    pub fn collect(&mut self) {
        while let Ok((id, _pcm)) = self.retired.try_recv() {
            if self.ended.len() >= 4 * COMMANDS {
                self.ended.clear();
            }
            self.ended.push(id);
        }
    }

    /// The voices that ended since the last call.
    pub fn take_ended(&mut self) -> Vec<VoiceId> {
        self.collect();
        std::mem::take(&mut self.ended)
    }

    fn send(&mut self, c: Command) -> bool {
        self.collect();
        while !self.owed.is_empty() {
            match self.commands.try_send(self.owed.remove(0)) {
                Ok(()) => {}
                Err(TrySendError::Full(c)) => {
                    self.owed.insert(0, c);
                    break;
                }
                Err(TrySendError::Disconnected(_)) => self.owed.clear(),
            }
        }
        // (In turn: nothing goes before what is owed.)
        let c = match self.owed.is_empty() {
            true => match self.commands.try_send(c) {
                Ok(()) => return true,
                Err(TrySendError::Disconnected(_)) => return false,
                Err(TrySendError::Full(c)) => c,
            },
            false => c,
        };
        match &c {
            Command::Play { .. } => {}
            Command::Gains { id, .. } => {
                let same = |o: &Command| matches!(o, Command::Gains { id: i, .. } if i == id);
                self.owed.retain(|o| !same(o));
                self.owed.push(c);
            }
            Command::StopAll => {
                self.owed.clear();
                self.owed.push(c);
            }
            _ => self.owed.push(c),
        }
        false
    }
}

impl Mixer {
    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// The output's rate (the device's): voices step through their sounds
    /// (at [`MIX_RATE`]) by the ratio, interpolating.
    pub fn set_rate(&mut self, rate: u32) {
        self.rate = rate.max(1);
        self.step = MIX_RATE as f64 / self.rate as f64;
    }

    fn retire(&self, v: Voice) {
        // Full: dropped here after all (rare; the handle drains it).
        let _ = self.retired.try_send((v.id, v.pcm));
    }

    fn apply(&mut self, c: Command) {
        match c {
            Command::Play {
                id,
                pcm,
                from,
                looping,
                gains,
            } => {
                // (A loop is not lost to a fire fight: the first sound that
                // ends by itself makes room for it.)
                if looping && self.voices.len() >= MAX_VOICES {
                    if let Some(i) = self.voices.iter().position(|v| !v.looping) {
                        let v = self.voices.remove(i);
                        self.retire(v);
                    }
                }
                if self.voices.len() >= MAX_VOICES || pcm.frames() == 0 {
                    self.refused += 1;
                    let _ = self.retired.try_send((id, pcm));
                    return;
                }
                // (Within the sound, whatever was asked; a loop goes round
                // in the part that repeats.)
                let around = pcm.loops.filter(|_| looping).unwrap_or([0, pcm.frames()]);
                let [first, end] = around.map(|v| v as f64);
                let pos = match from {
                    p if p >= end => first + (p - first) % (end - first),
                    p => p,
                };
                let pos = Some(pos).filter(|p| *p >= 0.0).unwrap_or(0.0);
                self.voices.push(Voice {
                    id,
                    pcm,
                    pos,
                    looping,
                    gains,
                    target: gains,
                    under: (0.0, 0),
                    fade: None,
                });
            }
            Command::Gains { id, gains } => {
                if let Some(v) = self.voices.iter_mut().find(|v| v.id == id) {
                    v.target = gains;
                }
            }
            Command::Stop { id } => {
                if let Some(i) = self.voices.iter().position(|v| v.id == id) {
                    let v = self.voices.swap_remove(i);
                    self.retire(v);
                }
            }
            Command::Finish { id } => {
                let Some(i) = self.voices.iter().position(|v| v.id == id) else {
                    return;
                };
                let v = &mut self.voices[i];
                match v.pcm.loops {
                    Some([_, end]) if v.looping && end < v.pcm.frames() => {
                        v.under = (v.pos, UNDER);
                        (v.pos, v.looping) = (end as f64, false);
                    }
                    _ => {
                        let v = self.voices.swap_remove(i);
                        self.retire(v);
                    }
                }
            }
            Command::Fade { id } => {
                if let Some(v) = self.voices.iter_mut().find(|v| v.id == id) {
                    v.fade.get_or_insert(1.0);
                }
            }
            Command::StopAll => {
                while let Some(v) = self.voices.pop() {
                    self.retire(v);
                }
            }
        }
    }

    /// Mix the next `out.len() / 2` frames into `out` (interleaved stereo,
    /// overwritten), taking the commands queued since the last call first.
    pub fn render(&mut self, out: &mut [f32]) {
        while let Ok(c) = self.commands.try_recv() {
            self.apply(c);
        }
        out.fill(0.0);
        let frames = out.len() / 2;
        let step = self.step;
        let mut i = 0;
        while i < self.voices.len() {
            let v = &mut self.voices[i];
            let total = v.pcm.frames();
            let [first, end] = match v.looping {
                true => v.around(),
                false => [0.0, total as f64],
            };
            let [g0, g1] = v.gains;
            let [t0, t1] = v.target;
            let ramp = (g0, g1) != (t0, t1) && frames > 0;
            let inv = if frames > 0 { 1.0 / frames as f32 } else { 0.0 };
            let mut ended = false;
            let less = 1.0 / (FADE * self.rate as f32);
            for f in 0..frames {
                let (gl, gr) = if ramp {
                    let a = (f + 1) as f32 * inv;
                    (g0 + (t0 - g0) * a, g1 + (t1 - g1) * a)
                } else {
                    (t0, t1)
                };
                let (mut l, mut r) = v.at(v.pos);
                if let Some(left) = &mut v.fade {
                    (l, r) = (l * *left, r * *left);
                    *left -= less;
                    if *left <= 0.0 {
                        ended = true;
                        break;
                    }
                }
                if v.under.1 > 0 {
                    // (The loop's last, which the end comes in over.)
                    let (was, left) = v.under;
                    let w = left as f32 / UNDER as f32;
                    let (a, b) = v.at(was);
                    (l, r) = (l * (1.0 - w) + a * w, r * (1.0 - w) + b * w);
                    let [first, end] = v.around();
                    let next = was + step;
                    v.under = (if next < end { next } else { first }, left - 1);
                }
                out[2 * f] += l * gl;
                out[2 * f + 1] += r * gr;
                v.pos += step;
                if v.pos >= end {
                    if v.looping {
                        // (As often as it takes: a loop of a frame or two
                        // is shorter than one step on a slow device.)
                        v.pos = first + (v.pos - first) % (end - first);
                    } else {
                        ended = true;
                        break;
                    }
                }
            }
            v.gains = v.target;
            if ended {
                let v = self.voices.swap_remove(i);
                self.retire(v);
            } else {
                i += 1;
            }
        }
        for s in out.iter_mut() {
            *s = s.clamp(-1.0, 1.0);
        }
        self.playing.store(self.voices.len(), Ordering::Relaxed);
        let clock = f64::from_bits(self.clock.load(Ordering::Relaxed)) + frames as f64 * step;
        self.clock.store(clock.to_bits(), Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pcm(frames: usize, value: f32) -> Arc<Pcm> {
        Arc::new(Pcm {
            rate: MIX_RATE,
            loops: None,
            samples: vec![value; frames * 2],
        })
    }

    #[test]
    fn a_voice_dies_away_and_a_loop_finds_room() {
        let (mut h, mut m) = mixer(MIX_RATE);
        let id = h.play(pcm(100, 0.5), true, [1.0; 2]).unwrap();
        let mut out = vec![0.0; 2 * (MIX_RATE as usize / 10)];
        h.fade(id);
        m.render(&mut out);
        let (first, last) = (out[0], out[out.len() - 1]);
        assert!(first > 0.49 && (0.3..0.4).contains(&last), "{first} {last}");
        // Told so again it goes on, not anew.
        h.fade(id);
        for _ in 0..3 {
            m.render(&mut out);
        }
        assert_eq!((h.playing(), out[out.len() - 1]), (0, 0.0));
        // All voices taken by shots: a loop still has one, another shot none.
        for _ in 0..MAX_VOICES {
            h.play(pcm(100_000, 0.0), false, [1.0; 2]).unwrap();
        }
        let song = h.play(pcm(100, 0.25), true, [1.0; 2]).unwrap();
        h.play(pcm(100_000, 0.5), false, [1.0; 2]).unwrap();
        m.render(&mut out);
        assert_eq!((h.playing(), out[0], m.refused), (MAX_VOICES, 0.25, 1));
        // Its end is not lost while the queue has no room.
        while h.play(pcm(1, 0.0), false, [0.0; 2]).is_some() {}
        h.stop(song);
        m.render(&mut out);
        h.collect();
        h.set_gains(0, [0.0; 2]);
        m.render(&mut out);
        assert_eq!(out[0], 0.0);
    }

    #[test]
    fn a_sound_plays_once_and_ends() {
        let (mut h, mut m) = mixer(MIX_RATE);
        h.play(pcm(100, 0.5), false, [1.0, 0.5]).unwrap();
        let mut out = vec![0.0; 256];
        m.render(&mut out);
        assert_eq!(&out[..4], &[0.5, 0.25, 0.5, 0.25]);
        assert_eq!(out[198..202], [0.5, 0.25, 0.0, 0.0]);
        assert_eq!(h.playing(), 0);
    }

    /// Beginning once, middle for as long as it lasts, then the end.
    #[test]
    fn a_loop_with_its_own_points_ends_with_its_end() {
        let part = |n: usize, v: f32| vec![v; n * 2];
        let samples = [part(100, 0.1), part(50, 0.5), part(2000, 0.9)].concat();
        let pcm = Arc::new(Pcm {
            rate: MIX_RATE,
            samples,
            loops: Some([100, 150]),
        });
        let (mut h, mut m) = mixer(MIX_RATE);
        let id = h.play(pcm, true, [1.0, 1.0]).unwrap();
        let mut out = vec![0.0; 2 * 1000];
        m.render(&mut out);
        assert!(out[..200].iter().all(|&s| s == 0.1));
        assert!(out[200..].iter().all(|&s| s == 0.5));
        h.finish(id);
        let mut out = vec![0.0; 2 * 2100];
        m.render(&mut out);
        // (No step, so no click: it comes in over the loop.)
        let steps = out[..3800].windows(3).map(|w| (w[2] - w[0]).abs());
        assert!(steps.fold(0.0, f32::max) < 0.01);
        assert!((out[2 * 950] - 0.9).abs() < 1e-3);
        assert_eq!(out[2 * 2050], 0.0);
        assert_eq!(h.playing(), 0);
    }

    #[test]
    fn a_loop_plays_until_stopped() {
        let (mut h, mut m) = mixer(MIX_RATE);
        let id = h.play(pcm(10, 0.25), true, [1.0, 1.0]).unwrap();
        let mut out = vec![0.0; 200];
        m.render(&mut out);
        assert!(out.iter().all(|&s| s == 0.25));
        h.stop(id);
        m.render(&mut out);
        assert!(out.iter().all(|&s| s == 0.0));
    }

    #[test]
    fn voices_sum_and_clip() {
        let (mut h, mut m) = mixer(MIX_RATE);
        h.play(pcm(50, 0.75), false, [1.0, 1.0]);
        h.play(pcm(50, 0.75), false, [1.0, 0.0]);
        let mut out = vec![0.0; 20];
        m.render(&mut out);
        assert_eq!(&out[..2], &[1.0, 0.75]);
    }

    #[test]
    fn gains_ramp_over_a_buffer() {
        let (mut h, mut m) = mixer(MIX_RATE);
        let id = h.play(pcm(1000, 1.0), true, [0.0, 0.0]).unwrap();
        let mut out = vec![0.0; 8];
        m.render(&mut out);
        h.set_gains(id, [1.0, 1.0]);
        m.render(&mut out);
        assert_eq!(out, vec![0.25, 0.25, 0.5, 0.5, 0.75, 0.75, 1.0, 1.0]);
        m.render(&mut out);
        assert!(out.iter().all(|&s| s == 1.0));
    }

    #[test]
    fn past_the_voices_a_sound_is_refused() {
        let (mut h, mut m) = mixer(MIX_RATE);
        for _ in 0..MAX_VOICES + 3 {
            h.play(pcm(1000, 0.0), true, [1.0, 1.0]);
        }
        m.render(&mut [0.0; 4]);
        assert_eq!(h.playing(), MAX_VOICES);
        assert_eq!(m.refused, 3);
        h.stop_all();
        m.render(&mut [0.0; 4]);
        assert_eq!(h.playing(), 0);
    }

    #[test]
    fn another_rate_steps_through_the_sound() {
        let (mut h, mut m) = mixer(MIX_RATE / 2);
        h.play(
            Arc::new(Pcm {
                rate: MIX_RATE,
                loops: None,
                samples: (0..20).map(|i| (i / 2) as f32 / 10.0).collect(),
            }),
            false,
            [1.0, 1.0],
        );
        let mut out = vec![0.0; 12];
        m.render(&mut out);
        // Every other source frame: 0, 0.2, 0.4, 0.6, 0.8, then the end.
        assert_eq!(
            &out[..10],
            &[0.0, 0.0, 0.2, 0.2, 0.4, 0.4, 0.6, 0.6, 0.8, 0.8]
        );
        assert_eq!(&out[10..], &[0.0, 0.0]);
    }
}
