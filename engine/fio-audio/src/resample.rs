//! Sample-rate conversion, once at load: a windowed-sinc (Blackman, 16
//! zero crossings a side) band-limited to the lower of the two Nyquist
//! frequencies. SDL (pygame's mixer) converts with a band-limited sinc too;
//! the shipped sounds are 11.025, 22.05, 24, 32, 44.1 and 48 kHz.

const HALF_TAPS: i64 = 16;

fn sinc(x: f64) -> f64 {
    if x.abs() < 1e-12 {
        1.0
    } else {
        let px = std::f64::consts::PI * x;
        px.sin() / px
    }
}

/// Blackman window over [-1, 1].
fn window(t: f64) -> f64 {
    if t.abs() >= 1.0 {
        return 0.0;
    }
    let a = std::f64::consts::PI * (t + 1.0);
    0.42 - 0.5 * a.cos() + 0.08 * (2.0 * a).cos()
}

fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 {
        a
    } else {
        gcd(b, a % b)
    }
}

/// The kernel's weights for an output sample `frac` past an input sample,
/// over input offsets `-half+1 ..= half`, normalised to sum to one (so a
/// constant keeps its level despite the truncated kernel).
fn weights(frac: f64, half: i64, cutoff: f64, out: &mut Vec<f64>) {
    out.clear();
    let mut norm = 0.0;
    for k in (-half + 1)..=half {
        let d = frac - k as f64;
        let w = cutoff * sinc(cutoff * d) * window(d / half as f64);
        norm += w;
        out.push(w);
    }
    if norm.abs() > 1e-9 {
        for w in out.iter_mut() {
            *w /= norm;
        }
    }
}

/// Interleaved stereo `input` at `from` Hz as `to` Hz (a copy when equal).
/// The rates' ratio is rational, so the kernel's phases repeat: they are
/// computed once (at most a few hundred for the common rates), but for a
/// short sound of an odd rate, which has fewer samples than phases.
pub fn resample_stereo(input: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || input.is_empty() || from == 0 || to == 0 {
        return input.to_vec();
    }
    let frames = (input.len() / 2) as i64;
    let out_frames = ((frames as u128 * to as u128) / from as u128) as usize;
    let g = gcd(from as u64, to as u64);
    let (m, l) = (from as u64 / g, to as u64 / g);
    // Band limit: the lower Nyquist, as a fraction of the input's.
    let cutoff = (to as f64 / from as f64).min(1.0);
    let half = (HALF_TAPS as f64 / cutoff).ceil() as i64;
    let taps = (2 * half) as usize;
    let table: Option<Vec<f64>> = (l <= 4096 || l <= out_frames as u64).then(|| {
        let mut all = Vec::with_capacity(l as usize * taps);
        let mut w = Vec::with_capacity(taps);
        for p in 0..l {
            weights(p as f64 / l as f64, half, cutoff, &mut w);
            all.extend_from_slice(&w);
        }
        all
    });
    let mut scratch = Vec::with_capacity(taps);
    let mut out = Vec::with_capacity(out_frames * 2);
    for i in 0..out_frames as u64 {
        let pos = i * m;
        let centre = (pos / l) as i64;
        let phase = pos % l;
        let w: &[f64] = match &table {
            Some(t) => &t[phase as usize * taps..(phase as usize + 1) * taps],
            None => {
                weights(phase as f64 / l as f64, half, cutoff, &mut scratch);
                &scratch
            }
        };
        let (mut left, mut right) = (0.0f64, 0.0f64);
        let first = centre - half + 1;
        for (n, &wk) in w.iter().enumerate() {
            let k = first + n as i64;
            if k < 0 || k >= frames {
                continue;
            }
            let j = (k * 2) as usize;
            left += input[j] as f64 * wk;
            right += input[j + 1] as f64 * wk;
        }
        out.push(left as f32);
        out.push(right as f32);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(rate: u32, hz: f64, seconds: f64) -> Vec<f32> {
        let n = (rate as f64 * seconds) as usize;
        (0..n)
            .flat_map(|i| {
                let s = (2.0 * std::f64::consts::PI * hz * i as f64 / rate as f64).sin() as f32 * 0.5;
                [s, -s]
            })
            .collect()
    }

    /// A 440 Hz tone at 22.05 kHz comes out a 440 Hz tone at 44.1 kHz of
    /// the same level (the inner part, away from the edges).
    #[test]
    fn a_tone_keeps_its_pitch_and_level() {
        for from in [11_025, 22_050, 24_000, 32_000, 48_000] {
            let out = resample_stereo(&tone(from, 440.0, 0.5), from, 44_100);
            let want = tone(44_100, 440.0, 0.5);
            assert!((out.len() as i64 - want.len() as i64).abs() <= 8, "{from}"); // samples: the tone rounds to whole frames
            let inner = 2000..out.len().min(want.len()) - 2000;
            let worst = inner.map(|i| (out[i] - want[i]).abs()).fold(0.0f32, f32::max);
            assert!(worst < 2e-3, "{from} Hz: {worst}");
        }
    }

    #[test]
    fn equal_rates_copy() {
        let t = tone(44_100, 100.0, 0.01);
        assert_eq!(resample_stereo(&t, 44_100, 44_100), t);
    }
}
