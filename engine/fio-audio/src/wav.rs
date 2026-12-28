//! A RIFF/WAVE reader (std only): integer PCM of 8 (unsigned), 16, 24 and
//! 32 bits, IEEE float of 32 and 64 bits, plain or `WAVE_FORMAT_EXTENSIBLE`,
//! any channel count. Samples come out as `f32` in [-1, 1].

/// A decoded WAV: interleaved samples, `channels` per frame.
pub struct Wav {
    pub rate: u32,
    pub channels: usize,
    pub samples: Vec<f32>,
}

const PCM: u16 = 1;
const FLOAT: u16 = 3;
const EXTENSIBLE: u16 = 0xFFFE;

fn u16_at(b: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([b[i], b[i + 1]])
}

fn u32_at(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}

/// Read a whole `.wav` from memory.
pub fn read(bytes: &[u8]) -> Result<Wav, String> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("not a RIFF/WAVE file".into());
    }
    let mut fmt: Option<(u16, usize, u32, u16)> = None;
    let mut data: Option<&[u8]> = None;
    let mut i = 12;
    while i + 8 <= bytes.len() {
        let id = &bytes[i..i + 4];
        let size = u32_at(bytes, i + 4) as usize;
        let body = &bytes[i + 8..(i + 8).saturating_add(size).min(bytes.len())];
        match id {
            b"fmt " if body.len() >= 16 => {
                let mut tag = u16_at(body, 0);
                let channels = u16_at(body, 2) as usize;
                let rate = u32_at(body, 4);
                let bits = u16_at(body, 14);
                if tag == EXTENSIBLE && body.len() >= 26 {
                    // The sub-format GUID's first two bytes are the tag.
                    tag = u16_at(body, 24);
                }
                fmt = Some((tag, channels, rate, bits));
            }
            b"data" => data = Some(body),
            _ => {}
        }
        // Chunks are padded to an even size.
        i = i + 8 + size + (size & 1);
    }
    let (tag, channels, rate, bits) = fmt.ok_or("WAV has no fmt chunk")?;
    let data = data.ok_or("WAV has no data chunk")?;
    if channels == 0 || rate == 0 {
        return Err("WAV has no channels or no rate".into());
    }
    let samples: Vec<f32> = match (tag, bits) {
        (PCM, 8) => data.iter().map(|&b| (b as f32 - 128.0) / 128.0).collect(),
        (PCM, 16) => data
            .chunks_exact(2)
            .map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0)
            .collect(),
        (PCM, 24) => data
            .chunks_exact(3)
            .map(|c| (i32::from_le_bytes([0, c[0], c[1], c[2]]) >> 8) as f32 / 8_388_608.0)
            .collect(),
        (PCM, 32) => data
            .chunks_exact(4)
            .map(|c| (i32::from_le_bytes([c[0], c[1], c[2], c[3]]) as f64 / 2_147_483_648.0) as f32)
            .collect(),
        (FLOAT, 32) => data
            .chunks_exact(4)
            .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect(),
        (FLOAT, 64) => data
            .chunks_exact(8)
            .map(|c| f64::from_le_bytes(c.try_into().unwrap()) as f32)
            .collect(),
        _ => return Err(format!("WAV format {tag} with {bits} bits is not supported")),
    };
    // A partial last frame is dropped.
    let whole = samples.len() / channels * channels;
    let mut samples = samples;
    samples.truncate(whole);
    Ok(Wav { rate, channels, samples })
}

/// The part of a `.wav` that repeats, in its frames, from the first up to the
/// one it goes back at: the first loop of its `smpl` chunk, as sound editors
/// write it.
pub fn loop_points(bytes: &[u8]) -> Option<[usize; 2]> {
    if bytes.len() < 12 || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return None;
    }
    let mut i = 12;
    while i + 8 <= bytes.len() {
        let size = u32_at(bytes, i + 4) as usize;
        let body = &bytes[i + 8..(i + 8).saturating_add(size).min(bytes.len())];
        if &bytes[i..i + 4] == b"smpl" {
            if body.len() < 60 || u32_at(body, 28) == 0 {
                return None;
            }
            let [from, last] = [44, 48].map(|at| u32_at(body, at) as usize);
            return (from < last).then_some([from, last + 1]);
        }
        i = i.saturating_add(8 + size + (size & 1));
    }
    None
}

/// A 16-bit stereo `.wav` of `samples` (interleaved, clipped to [-1, 1]):
/// the offline render's output.
pub fn write_stereo16(rate: u32, samples: &[f32]) -> Vec<u8> {
    let data_len = samples.len() * 2;
    let mut out = Vec::with_capacity(44 + data_len);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&((36 + data_len) as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&PCM.to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 4).to_le_bytes());
    out.extend_from_slice(&4u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data_len as u32).to_le_bytes());
    for &s in samples {
        let v = (s.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_16_bit() {
        let samples = [0.0, 0.5, -0.5, 1.0, -1.0, 0.25];
        let bytes = write_stereo16(22_050, &samples);
        let w = read(&bytes).unwrap();
        assert_eq!((w.rate, w.channels, w.samples.len()), (22_050, 2, 6));
        for (a, b) in w.samples.iter().zip(samples) {
            assert!((a - b).abs() < 1.0 / 16384.0, "{a} {b}");
        }
    }

    #[test]
    fn eight_bit_is_unsigned() {
        let mut bytes = write_stereo16(11_025, &[]);
        // Rewrite as 8-bit mono with three samples.
        bytes[22] = 1;
        bytes[34] = 8;
        bytes.truncate(40);
        bytes.extend_from_slice(&3u32.to_le_bytes());
        bytes.extend_from_slice(&[0, 128, 255, 0]);
        let w = read(&bytes).unwrap();
        assert_eq!(w.channels, 1);
        assert_eq!(w.samples, vec![-1.0, 0.0, 127.0 / 128.0]);
    }
}
