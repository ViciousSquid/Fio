//! Sound files made to do harm: small ones that ask for a great deal, and
//! ones that are damaged anywhere.

use fio_audio::decode::{decode, MIX_RATE};
use fio_audio::wav::write_stereo16;
use std::time::Instant;

/// The most memory this program has held, in MB.
fn peak() -> usize {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let line = status.lines().find_map(|l| l.strip_prefix("VmHWM:"));
    line.and_then(|l| l.trim().trim_end_matches("kB").trim().parse::<usize>().ok()).unwrap_or(0) / 1024
}

fn wav(rate: u32, frames: usize) -> Vec<u8> {
    let mut b = write_stereo16(44_100, &vec![0.25; frames * 2]);
    b[24..28].copy_from_slice(&rate.to_le_bytes());
    b
}

#[test]
fn a_small_file_does_not_take_all_there_is() {
    let began = Instant::now();
    // (At 1 a second, 3 hours and 78 GB for these 400 KB.)
    assert!(decode(&wav(1, 100_000)).is_err());
    for rate in [2, 7, u32::MAX, 44_100 * 97_391, 12 * 357_913_941, 1_000_003] {
        let _ = decode(&wav(rate, 50_000));
    }
    let odd = decode(&wav(767_999, 400_000)).unwrap();
    assert_eq!(odd.samples.len() / 2, 400_000 * MIX_RATE as usize / 767_999);
    assert!(peak() < 1500, "{} MB", peak());
    assert!(began.elapsed().as_secs() < 60, "{:?}", began.elapsed());
}

/// The smallest frames of an MP3 say a great deal: 8 kbit/s, silent.
#[test]
fn a_song_of_days_is_refused_before_it_is_decoded() {
    // MPEG 2.5 layer III, 8 kbit/s at 8 kHz, one channel: 72 bytes for 72 ms.
    let mut frame = vec![0u8; 72];
    frame[..4].copy_from_slice(&[0xFF, 0xE3, 0x18, 0xC0]);
    let hour = frame.repeat(3600 * 1000 / 72);
    let began = Instant::now();
    let said = decode(&hour.repeat(30)).unwrap_err();
    assert!(said.contains("too long"), "{said}");
    assert!(began.elapsed().as_secs() < 20, "{:?}", began.elapsed());
    assert!(decode(&frame.repeat(100)).unwrap().seconds() > 5.0);
}

#[test]
fn damaged_sounds_do_no_harm() {
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut any = move |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n.max(1) as u64) as usize
    };
    let sounds = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../assets/sounds");
    let mut whole = vec![wav(22_050, 3000)];
    for e in std::fs::read_dir(sounds).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().to_lowercase();
        if (name.ends_with(".mp3") || name.ends_with(".wav")) && whole.len() < 8 {
            let mut b = std::fs::read(e.path()).unwrap();
            b.truncate(30_000);
            whole.push(b);
        }
    }
    assert!(whole.len() > 2);
    let began = Instant::now();
    let mut n = 0;
    while began.elapsed().as_secs() < 20 && n < 3000 {
        let mut b = whole[n % whole.len()].clone();
        for _ in 0..1 + any(8) {
            // Its head as often as all the rest.
            let at = if any(2) == 0 { any(64.min(b.len())) } else { any(b.len()) };
            b[at] = [0, 1, 0x7F, 0x80, 0xFF, any(256) as u8][any(6)];
        }
        if any(3) == 0 {
            b.truncate(any(b.len()));
        }
        let _ = decode(&b);
        n += 1;
    }
    assert!(peak() < 1500, "{} MB after {n}", peak());
}
