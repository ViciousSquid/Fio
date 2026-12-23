//! Faults found by the 4.0 review (REVIEW.md), each shown by a test that
//! failed before it was mended.

use fio_audio::decode::Pcm;
use fio_audio::mixer::mixer;
use std::sync::Arc;

/// A looping sound of a frame or two, on a device slower than the sounds
/// (a headset on a call runs at 8 or 16 kHz): the mixer goes round it as
/// often as it must, and never reads past its end.
#[test]
fn a_very_short_loop_plays_on_a_slow_device() {
    for rate in [8_000, 16_000, 22_050] {
        for frames in 1..=6usize {
            let (mut handle, mut mixer) = mixer(rate);
            let pcm = Arc::new(Pcm { rate: 44_100, samples: vec![0.25; frames * 2] });
            handle.play(pcm, true, [1.0, 1.0]).expect("a free voice");
            let mut out = vec![0.0f32; 2 * 256];
            mixer.render(&mut out);
            assert!(out.iter().all(|s| (s - 0.25).abs() < 1e-6), "{rate} Hz, {frames} frames: a constant sound stays constant");
        }
    }
}
