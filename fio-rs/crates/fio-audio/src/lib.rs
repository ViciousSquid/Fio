//! Sound for Fio: decoding, the sound library, positional mixing and the
//! output device. Python reference: `engine/view_audio.py`,
//! `engine/speaker_audio.py`, `engine/audio_archives.py`, and the Asset
//! Browser's preview in `editor/audio_list.py`.
//!
//! The simulation (`fio-sim`) only queues requests; this crate plays them.
//! [`view::AudioView`] is the one object an app holds: each render frame
//! it is given the frame's requests and the listener (the Play camera).
//!
//! * [`decode`]: WAV (own reader), MP3 (`nanomp3`) and Ogg Vorbis ([`ogg`],
//!   `lewton`) to stereo `f32` at
//!   [`decode::MIX_RATE`] (pygame's 44.1 kHz), resampled ([`resample`])
//!   once at load.
//! * [`library`]: the sounds by name, found as Python finds them, preloaded
//!   in the background.
//! * [`spatial`]: Python's distance falloff and pan, to the gains pygame
//!   sets.
//! * [`mixer`]: the voices, summed in the audio callback without locks or
//!   allocation.
//! * [`output`]: the device (cpal, feature `device`), reopened every 10 s
//!   while there is none, or an offline sink.
//! * [`render`]: mix a span of time into a buffer or a WAV file, offline.

pub mod decode;
pub mod library;
pub mod mixer;
pub mod ogg;
pub mod output;
pub mod resample;
pub mod spatial;
pub mod view;
pub mod wav;

pub use spatial::Listener;
pub use view::{AudioView, Play, Request};

/// Offline rendering.
pub mod render {
    use crate::mixer::Mixer;

    /// Mix `seconds` of `mixer` (stereo, interleaved) in buffers of
    /// `block` frames, as a device would ask for them.
    pub fn seconds(mixer: &mut Mixer, seconds: f64, block: usize) -> Vec<f32> {
        let frames = (seconds * mixer.rate() as f64).round() as usize;
        let mut out = vec![0.0; frames * 2];
        for chunk in out.chunks_mut(block.max(1) * 2) {
            mixer.render(chunk);
        }
        out
    }

    /// [`seconds`] written as a 16-bit stereo WAV file.
    pub fn wav(mixer: &mut Mixer, seconds_: f64, block: usize) -> Vec<u8> {
        let rate = mixer.rate();
        crate::wav::write_stereo16(rate, &seconds(mixer, seconds_, block))
    }
}
