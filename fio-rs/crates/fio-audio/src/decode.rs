//! Decoding a sound file into the mixer's format: stereo, `f32`, at
//! [`MIX_RATE`] -- what `pygame.mixer.Sound` does at load (SDL_mixer
//! converts every chunk to the mixer's 44.1 kHz 16-bit stereo).
//!
//! WAV is read here (PCM 8/16/24/32-bit, IEEE float 32/64, extensible);
//! MP3 through `nanomp3` (minimp3, as SDL_mixer). Ogg Vorbis, which Python
//! also accepts by name, is refused with a message: no shipped sound is
//! one.

use crate::resample::resample_stereo;

/// The mixer's sample rate (`pygame.mixer.init(frequency=44100)`).
pub const MIX_RATE: u32 = 44_100;

/// The longest sound, in seconds, and the quickest its samples may come: a
/// file of a few KB can say that it goes on for days. (An hour is 1.3 GB.)
pub const LONGEST: u64 = 3600;
pub const FASTEST: u32 = 768_000;

/// Refuse what is longer than [`LONGEST`] in `parts` of (frames, rate), or
/// has an impossible rate, before anything is made of it.
fn sensible(parts: impl Iterator<Item = (u64, u32)>) -> Result<f64, String> {
    let mut seconds = 0.0;
    for (frames, rate) in parts {
        if rate == 0 || rate > FASTEST {
            return Err(format!("no sound has {rate} samples a second"));
        }
        seconds += frames as f64 / f64::from(rate);
        if seconds > LONGEST as f64 {
            return Err(format!("it is too long: {} minutes is the most", LONGEST / 60));
        }
    }
    Ok(seconds)
}

/// What the sound in `bytes` takes once it is decoded, in bytes, from what
/// the file says of itself; 0: nobody can tell, and it will not decode.
pub fn size(bytes: &[u8]) -> u64 {
    let wav = bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WAVE";
    let seconds = if wav {
        crate::wav::read(bytes).and_then(|w| sensible(std::iter::once(((w.samples.len() / w.channels) as u64, w.rate))))
    } else {
        sensible(nanomp3::frames(bytes).map(|f| (f.samples as u64, f.sample_rate)))
    };
    (seconds.unwrap_or(0.0) * f64::from(MIX_RATE) * 8.0) as u64
}

/// A decoded sound: interleaved stereo `f32` frames at `rate`.
#[derive(Clone, Debug, PartialEq)]
pub struct Pcm {
    pub rate: u32,
    /// `[l0, r0, l1, r1, ...]`.
    pub samples: Vec<f32>,
}

impl Pcm {
    pub fn frames(&self) -> usize {
        self.samples.len() / 2
    }

    pub fn seconds(&self) -> f64 {
        self.frames() as f64 / self.rate.max(1) as f64
    }
}

/// `bytes` decoded and converted to the mixer's format. Samples are held
/// to full scale, as pygame's 16-bit sounds are (an MP3 decodes past it
/// where its encoder clipped).
pub fn decode(bytes: &[u8]) -> Result<Pcm, String> {
    let (rate, stereo) = decode_native(bytes)?;
    let mut samples = resample_stereo(&stereo, rate, MIX_RATE);
    for s in &mut samples {
        *s = s.clamp(-1.0, 1.0);
    }
    Ok(Pcm { rate: MIX_RATE, samples })
}

/// `bytes` decoded at their own rate, as stereo.
pub fn decode_native(bytes: &[u8]) -> Result<(u32, Vec<f32>), String> {
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WAVE" {
        let w = crate::wav::read(bytes)?;
        sensible(std::iter::once(((w.samples.len() / w.channels) as u64, w.rate)))?;
        return Ok((w.rate, to_stereo(&w.samples, w.channels)));
    }
    if bytes.starts_with(b"OggS") {
        return Err("Ogg Vorbis is not supported".into());
    }
    if bytes.starts_with(b"fLaC") {
        return Err("FLAC is not supported".into());
    }
    sensible(nanomp3::frames(bytes).map(|f| (f.samples as u64, f.sample_rate)))?;
    let d = nanomp3::decode_all::<f32>(bytes);
    let channels = match d.channels {
        Some(c) => c.num() as usize,
        None => return Err("not a WAV or MP3 file, or no audio in it".into()),
    };
    if d.sample_rate == 0 || d.samples.is_empty() {
        return Err("no audio in the MP3".into());
    }
    Ok((d.sample_rate, to_stereo(&d.samples, channels)))
}

/// Interleaved `channels`-channel samples as stereo: mono doubled, more
/// than two channels cut to the first two (SDL's conversion for 5.1 mixes
/// down; no shipped sound has more than two).
pub fn to_stereo(samples: &[f32], channels: usize) -> Vec<f32> {
    match channels {
        0 => Vec::new(),
        1 => samples.iter().flat_map(|&s| [s, s]).collect(),
        2 => samples.to_vec(),
        n => samples.chunks_exact(n).flat_map(|f| [f[0], f[1]]).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mono_is_doubled_and_wide_is_cut() {
        assert_eq!(to_stereo(&[0.5, -0.5], 1), vec![0.5, 0.5, -0.5, -0.5]);
        assert_eq!(to_stereo(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0], 3), vec![1.0, 2.0, 4.0, 5.0]);
    }

    #[test]
    fn unknown_bytes_are_refused() {
        assert!(decode(b"hello world, not audio").is_err());
        assert!(decode(b"OggS\0\0\0\0").unwrap_err().contains("Ogg"));
    }
}
