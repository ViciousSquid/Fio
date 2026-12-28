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
            let pcm = Arc::new(Pcm {
                rate: 44_100,
                loops: None,
                samples: vec![0.25; frames * 2],
            });
            handle.play(pcm, true, [1.0, 1.0]).expect("a free voice");
            let mut out = vec![0.0f32; 2 * 256];
            mixer.render(&mut out);
            assert!(
                out.iter().all(|s| (s - 0.25).abs() < 1e-6),
                "{rate} Hz, {frames} frames: a constant sound stays constant"
            );
        }
    }
}

/// A level's sound that is there but cannot be read as sound (cut short by a
/// full disk, say) is told of once, as what it is: never as a file that was
/// not found, and it is not read and decoded a second time to say so.
#[test]
fn a_damaged_sound_is_told_of_once_and_not_as_missing() {
    use fio_audio::library::Library;
    let root = std::env::temp_dir().join(format!("fio-audio-review-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("assets/sounds")).unwrap();
    std::fs::write(
        root.join("assets/sounds/cut.wav"),
        b"RIFF\x10\x00\x00\x00WAVEfmt ",
    )
    .unwrap();
    let mut lib = Library::new(&root);
    assert_eq!(lib.begin_level(["cut.wav"]), 0);
    assert_eq!(lib.errors.len(), 1, "told of once: {:?}", lib.errors);
    assert!(
        !lib.toasts.iter().any(|t| t.contains("file not found")),
        "it is there: {:?}",
        lib.toasts
    );
    std::fs::remove_dir_all(&root).unwrap();
}

/// Every sound the game brings decodes, at the mixer's rate, to its whole
/// length, and is neither silent nor out of range.
#[test]
fn every_shipped_sound_decodes() {
    use fio_audio::decode::{decode, decode_native, MIX_RATE};
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/sounds");
    let mut heard = 0;
    for e in std::fs::read_dir(folder).unwrap().flatten() {
        let name = e.file_name().to_string_lossy().to_lowercase();
        if ![".wav", ".mp3", ".ogg"].iter().any(|x| name.ends_with(x)) {
            continue;
        }
        let bytes = std::fs::read(e.path()).unwrap();
        let (rate, native) = decode_native(&bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
        let pcm = decode(&bytes).unwrap();
        assert_eq!(pcm.rate, MIX_RATE);
        let whole = (native.len() / 2) as u64 * u64::from(MIX_RATE) / u64::from(rate);
        assert_eq!(pcm.frames() as u64, whole, "{name}");
        let peak = pcm.samples.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        assert!(peak > 0.01 && peak < 1.5, "{name}: {peak}");
        heard += 1;
    }
    assert!(heard >= 30, "{heard}");
}
