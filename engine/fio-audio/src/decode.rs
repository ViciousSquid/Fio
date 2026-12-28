//! Decoding a sound file into the mixer's format: stereo, `f32`, at
//! [`MIX_RATE`] -- what `pygame.mixer.Sound` does at load (SDL_mixer
//! converts every chunk to the mixer's 44.1 kHz 16-bit stereo).
//!
//! WAV is read here (PCM 8/16/24/32-bit, IEEE float 32/64, extensible);
//! MP3 through `nanomp3` (minimp3, as SDL_mixer); Ogg Vorbis in [`crate::ogg`].

use crate::resample::resample_stereo;

/// The mixer's sample rate (`pygame.mixer.init(frequency=44100)`).
pub const MIX_RATE: u32 = 44_100;

/// The longest sound, in seconds, and the quickest its samples may come: a
/// file of a few KB can say that it goes on for days. (An hour is 1.3 GB.)
pub const LONGEST: u64 = 3600;
pub const FASTEST: u32 = 768_000;

/// Refuse what is longer than [`LONGEST`] in `parts` of (frames, rate), or
/// has an impossible rate, before anything is made of it.
pub(crate) fn sensible(parts: impl Iterator<Item = (u64, u32)>) -> Result<f64, String> {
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
    } else if bytes.starts_with(b"OggS") {
        crate::ogg::lengths(bytes).and_then(|all| sensible(all.into_iter()))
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
    /// What of it repeats when it is looped (frames, up to the second): what
    /// is before that is its beginning, and what is after its end, played as
    /// it stops. None: all of it.
    pub loops: Option<[usize; 2]>,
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
    let scale = f64::from(MIX_RATE) / f64::from(rate.max(1));
    let frames = samples.len() / 2;
    let loops = crate::wav::loop_points(bytes)
        .map(|l| l.map(|at| ((at as f64 * scale).round() as usize).min(frames)))
        .filter(|[from, to]| from < to);
    Ok(Pcm { rate: MIX_RATE, samples, loops })
}

/// The files heard once before music and once as it stops, where it has them.
pub type Ends = [Option<Vec<u8>>; 2];

/// Music and its [`Ends`] as one sound, of which the music repeats.
pub fn decode_with(ends: &Ends, bytes: &[u8]) -> Result<Pcm, String> {
    let mut pcm = decode(bytes)?;
    let end = |i: usize| ends[i].as_ref().and_then(|b| decode(b).ok());
    let (intro, ending) = (end(0), end(1));
    if intro.is_none() && ending.is_none() {
        return Ok(pcm);
    }
    let first = intro.as_ref().map_or(0, Pcm::frames);
    let [from, to] = pcm.loops.unwrap_or([0, pcm.frames()]);
    pcm.loops = Some([first + from, first + to]).filter(|[from, to]| from < to);
    if let Some(intro) = intro {
        pcm.samples.splice(0..0, intro.samples);
    }
    if let Some(ending) = ending {
        // (An end of its own after what repeats gives way to it.)
        pcm.samples.truncate(2 * (first + to));
        pcm.samples.extend(ending.samples);
    }
    Ok(pcm)
}

/// `bytes` decoded at their own rate, as stereo.
pub fn decode_native(bytes: &[u8]) -> Result<(u32, Vec<f32>), String> {
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WAVE" {
        let w = crate::wav::read(bytes)?;
        sensible(std::iter::once(((w.samples.len() / w.channels) as u64, w.rate)))?;
        return Ok((w.rate, to_stereo(&w.samples, w.channels)));
    }
    if bytes.starts_with(b"OggS") {
        return crate::ogg::read(bytes);
    }
    if bytes.starts_with(b"fLaC") {
        return Err("FLAC is not supported".into());
    }
    sensible(nanomp3::frames(bytes).map(|f| (f.samples as u64, f.sample_rate)))?;
    let d = nanomp3::decode_all::<f32>(bytes);
    let channels = match d.channels {
        Some(c) => c.num() as usize,
        None => return Err("not a WAV, MP3 or Ogg Vorbis file, or no audio in it".into()),
    };
    if d.sample_rate == 0 || d.samples.is_empty() {
        return Err("no audio in the MP3".into());
    }
    Ok((d.sample_rate, to_stereo(&d.samples, channels)))
}

/// What SDL gives the left and right ears of each channel, for 3 channels
/// and up, in its order: front left and right, centre, bass, back (centre,
/// or left and right), sides. (Three have no centre; four, only the back.)
const EARS: [&[[f32; 2]]; 6] = [
    &[[0.8, 0.0], [0.0, 0.8], [0.2, 0.2]],
    &[[0.421, 0.0], [0.0, 0.421], [0.359, 0.22], [0.22, 0.359]],
    &[[0.374, 0.0], [0.0, 0.374], [0.111, 0.111], [0.319, 0.196], [0.196, 0.319]],
    &[[0.295, 0.0], [0.0, 0.295], [0.208, 0.208], [0.091, 0.091], [0.252, 0.154], [0.154, 0.252]],
    &[[0.247, 0.0], [0.0, 0.247], [0.174, 0.174], [0.077, 0.077], [0.173, 0.173], [0.226, 0.101], [0.101, 0.226]],
    &[[0.212, 0.0], [0.0, 0.212], [0.15, 0.15], [0.067, 0.067], [0.181, 0.111], [0.111, 0.181], [0.194, 0.086], [0.086, 0.194]],
];

/// Interleaved `channels`-channel samples as stereo, as SDL converts them:
/// mono doubled, three to eight channels mixed down. (More, which SDL has
/// not, are cut to the first two.)
pub fn to_stereo(samples: &[f32], channels: usize) -> Vec<f32> {
    match channels {
        0 => Vec::new(),
        1 => samples.iter().flat_map(|&s| [s, s]).collect(),
        2 => samples.to_vec(),
        n @ 3..=8 => {
            let mix = |f: &[f32], ear: usize| f.iter().zip(EARS[n - 3]).map(|(s, to)| s * to[ear]).sum();
            samples.chunks_exact(n).flat_map(|f| [mix(f, 0), mix(f, 1)]).collect()
        }
        n => samples.chunks_exact(n).flat_map(|f| [f[0], f[1]]).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mono_is_doubled_and_wide_is_mixed_down() {
        assert_eq!(to_stereo(&[0.5, -0.5], 1), vec![0.5, 0.5, -0.5, -0.5]);
        assert_eq!(to_stereo(&[0.5, -0.5, 0.0, 0.0, 0.0, 1.0], 3), vec![0.4, -0.4, 0.2, 0.2]);
        for n in 3..=8 {
            let all = to_stereo(&vec![1.0; n], n);
            assert!((all[0] - 1.0).abs() < 3e-3 && (all[1] - 1.0).abs() < 3e-3, "{n}: {all:?}");
        }
        assert_eq!(to_stereo(&[1.0; 9], 9), [1.0; 2]);
    }

    #[test]
    fn unknown_bytes_are_refused() {
        assert!(decode(b"hello world, not audio").is_err());
        assert!(decode(b"OggS\0\0\0\0").unwrap_err().contains("Ogg"));
    }
}
