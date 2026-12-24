//! Every shipped sound decoded as pygame decodes it:
//! `tests/diff/fixtures/audio/decode.json` (`diff/python/emit_audio_fixtures.py`)
//! summarises each file of `assets/sounds` as pygame decodes it at the
//! file's own rate (`native`: the decoder alone) and at the game's 44.1 kHz
//! (`mixed`: decoder and SDL's resampler).
//!
//! * Native: the same samples (lengths exact; peaks, RMS and every tenth
//!   of a second's RMS to within 16-bit rounding).
//! * Mixed: the resamplers differ. Ours gives exactly `frames * 44100 /
//!   rate` frames; SDL_mixer's MP3 path at rates other than 44.1 kHz drops
//!   up to 2048 frames at the end and runs a little fast (`explode.mp3`:
//!   110990 frames for 111132), so lengths, peaks and RMS are compared
//!   loosely, and the envelope only where SDL's length is exact.

use std::path::PathBuf;

use fio_audio::decode::{decode, decode_native, MIX_RATE};
use fio_json::Value;

fn floats(v: Option<&Value>) -> Vec<f64> {
    v.and_then(Value::as_array).unwrap().iter().map(|x| x.as_f64().unwrap()).collect()
}

fn rms(s: &[f32], ch: usize) -> f64 {
    let n = s.len() / 2;
    (s.iter().skip(ch).step_by(2).map(|&x| (x as f64) * (x as f64)).sum::<f64>() / n.max(1) as f64).sqrt()
}

fn peak(s: &[f32], ch: usize) -> f64 {
    s.iter().skip(ch).step_by(2).fold(0.0f64, |m, &x| m.max(x.abs() as f64))
}

/// `samples` against a summary (peaks, RMS); the tenths of a second whose
/// RMS is off, when `envelope`.
fn compare(name: &str, samples: &[f32], want: &Value, block: usize, close: f64, envelope: bool) -> usize {
    let peaks = floats(want.get("peak"));
    let total = floats(want.get("rms"));
    for ch in 0..2 {
        let p = peak(samples, ch);
        let rel = if close > 1e-2 { 0.05 } else { 0.0 };
        assert!((p - peaks[ch]).abs() <= close + rel * peaks[ch], "{name} ch {ch}: peak {p}, pygame {}", peaks[ch]);
        let r = rms(samples, ch);
        let rel = if close > 1e-2 { 0.03 } else { 1e-3 };
        assert!((r - total[ch]).abs() <= close / 10.0 + rel * total[ch], "{name} ch {ch}: rms {r}, pygame {}", total[ch]);
    }
    if !envelope {
        return 0;
    }
    let blocks = want.get("block_rms").and_then(Value::as_array).unwrap();
    let mut off = 0;
    for (i, b) in blocks.iter().enumerate() {
        let b = floats(Some(b));
        let Some(s) = samples.get(i * block * 2..(i + 1) * block * 2) else {
            off += 1;
            continue;
        };
        let rel = if close > 1e-2 { 0.05 } else { 1e-3 };
        if (0..2).any(|ch| (rms(s, ch) - b[ch]).abs() > close / 10.0 + rel * b[ch]) {
            off += 1;
        }
    }
    off
}

#[test]
fn shipped_sounds_decode_as_pygame_decodes_them() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let fx = fio_json::parse_bytes(&std::fs::read(root.join("tests/diff/fixtures/audio/decode.json")).unwrap()).unwrap();
    let Some(Value::Object(sounds)) = fx.get("sounds") else { panic!() };
    let (mut checked, mut enveloped) = (0, 0);
    for (name, want) in sounds.iter() {
        let name = name.as_str();
        let bytes = std::fs::read(root.join("assets/sounds").join(name)).unwrap();
        let rate = want.get("rate").and_then(Value::as_f64).unwrap() as u32;

        // The decoder: pygame's samples.
        let (got_rate, mut native) = decode_native(&bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(got_rate, rate, "{name}");
        native.iter_mut().for_each(|s| *s = s.clamp(-1.0, 1.0));
        let n = want.get("native").unwrap();
        assert_eq!(native.len() / 2, n.get("frames").and_then(Value::as_f64).unwrap() as usize, "{name}: native length");
        let off = compare(name, &native, n, rate as usize / 10, 1e-3, true);
        assert_eq!(off, 0, "{name}: {off} tenths of a second differ from pygame's decode");

        // Decoded and resampled for the mixer.
        let pcm = decode(&bytes).unwrap();
        assert_eq!(pcm.rate, MIX_RATE);
        let ideal = (native.len() / 2) as u64 * MIX_RATE as u64 / rate as u64;
        assert_eq!(pcm.frames() as u64, ideal, "{name}: resampled length");
        let m = want.get("mixed").unwrap();
        let sdl = m.get("frames").and_then(Value::as_f64).unwrap() as i64;
        let got = pcm.frames() as i64;
        assert!(got >= sdl - 8 && got <= sdl + 2100, "{name}: {got} frames, pygame {sdl}");
        let exact = (got - sdl).abs() <= 8;
        let off = compare(name, &pcm.samples, m, 4410, 0.03, exact);
        assert!(off * 50 <= pcm.frames() / 4410 + 1, "{name}: {off} tenths of a second differ from pygame's");
        enveloped += exact as usize;
        checked += 1;
    }
    assert!(checked >= 36, "{checked}");
    println!("{checked} sounds: decodes identical to pygame's; {enveloped} resampled envelopes compared");
}
