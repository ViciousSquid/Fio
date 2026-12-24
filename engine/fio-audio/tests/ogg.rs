//! Ogg Vorbis as pygame plays it: `tests/diff/fixtures/audio/ogg.json`
//! (`diff/python/emit_audio_fixtures.py`, `ogg`) summarises the tones of
//! `ogg/` as pygame decodes them, whole, in a chain, and damaged; and such
//! files made to do harm.

use std::path::PathBuf;

use fio_audio::decode::{decode, decode_native, size};
use fio_audio::ogg::checksum;
use fio_json::Value;

fn folder() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/diff/fixtures/audio")
}

fn tone(name: &str) -> Vec<u8> {
    std::fs::read(folder().join(format!("ogg/{name}.ogg"))).unwrap()
}

fn floats(v: Option<&Value>) -> Vec<f64> {
    v.and_then(Value::as_array)
        .unwrap()
        .iter()
        .map(|x| x.as_f64().unwrap())
        .collect()
}

fn rms(s: &[f32], ch: usize) -> f64 {
    (s.iter()
        .skip(ch)
        .step_by(2)
        .map(|&x| f64::from(x).powi(2))
        .sum::<f64>()
        / (s.len() / 2) as f64)
        .sqrt()
}

#[test]
fn ogg_sounds_are_pygames() {
    let fx = fio_json::parse_bytes(&std::fs::read(folder().join("ogg.json")).unwrap()).unwrap();
    let Some(Value::Object(sounds)) = fx.get("sounds") else {
        panic!()
    };
    assert_eq!(sounds.iter().count(), 9);
    for (name, want) in sounds.iter() {
        let name = name.as_str();
        let bytes = match name {
            "mono+stereo" => [tone("mono"), tone("stereo")].concat(),
            "mono+slow" => [tone("mono"), tone("slow")].concat(),
            "mono+mono" => [tone("mono"), tone("mono")].concat(),
            "stereo cut" | "stereo damaged" => {
                let mut b = tone("stereo");
                let at = b.len() * 3 / 4;
                b[at] ^= 0xFF;
                if name == "stereo cut" {
                    b.truncate(at);
                }
                b
            }
            _ => tone(name),
        };
        let pcm = decode(&bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(
            pcm.frames() as f64,
            want.get("frames").unwrap().as_f64().unwrap(),
            "{name}"
        );
        assert_eq!(size(&bytes), pcm.frames() as u64 * 8, "{name}");
        // (The resamplers differ a little.)
        let close = if name.contains("slow") { 0.01 } else { 1e-3 };
        for (i, b) in want
            .get("block_rms")
            .and_then(Value::as_array)
            .unwrap()
            .iter()
            .enumerate()
        {
            let (b, ours) = (floats(Some(b)), &pcm.samples[i * 8820..(i + 1) * 8820]);
            for ch in 0..2 {
                assert!(
                    (rms(ours, ch) - b[ch]).abs() < close,
                    "{name}, tenth {i}, ear {ch}: {} for {}",
                    rms(ours, ch),
                    b[ch]
                );
            }
        }
    }
    assert_eq!(decode_native(&tone("slow")).unwrap().0, 22_050);
}

/// The page checksums of `b` made right again.
fn sealed(b: &mut [u8]) {
    let mut at = 0;
    while at + 27 <= b.len() {
        let body = at + 27 + b[at + 26] as usize;
        let Some(end) = b
            .get(at + 27..body)
            .map(|l| body + l.iter().map(|&n| n as usize).sum::<usize>())
        else {
            return;
        };
        let Some(page) = b.get(at..end) else { return };
        let sum = checksum(page);
        b[at + 22..at + 26].copy_from_slice(&sum.to_le_bytes());
        at = end;
    }
}

#[test]
fn what_is_no_vorbis_is_said_to_be_none() {
    let whole = tone("mono");
    for n in [4, 27, 40, 58, 100, 2000] {
        assert!(decode(&whole[..n]).is_err(), "{n}");
        assert_eq!(size(&whole[..n]), 0, "{n}");
    }
    let mut opus = whole.clone();
    opus[28..36].copy_from_slice(b"OpusHead");
    sealed(&mut opus);
    assert!(decode(&opus).unwrap_err().contains("Opus"));
}

/// Every header byte wrong in turn, and all kinds of damage with checksums
/// that are right: no panic (not even one caught), little memory, no wait.
#[test]
fn damaged_ogg_files_do_no_harm() {
    let panics = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let (count, before) = (panics.clone(), std::panic::take_hook());
    std::panic::set_hook(Box::new(move |i| {
        count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        before(i);
    }));
    let whole = [
        tone("mono"),
        tone("stereo"),
        tone("six"),
        [tone("mono"), tone("slow")].concat(),
    ];
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut any = move |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n.max(1) as u64) as usize
    };
    let began = std::time::Instant::now();
    for n in 0..2500 {
        let mut b = whole[n % whole.len()].clone();
        for _ in 0..1 + any(4) {
            // The headers as often as the sound. (Not the rate: a slow sound
            // is a long one, and takes its time.)
            let at = if any(2) == 0 {
                44 + any(4000)
            } else {
                any(b.len())
            }
            .min(b.len() - 1);
            if !(40..44).contains(&at) {
                b[at] ^= 1 << any(8);
            }
        }
        if any(4) == 0 {
            b.truncate(any(b.len()));
        }
        sealed(&mut b);
        let _ = decode(&b);
    }
    assert_eq!(panics.load(std::sync::atomic::Ordering::Relaxed), 0);
    assert!(began.elapsed().as_secs() < 100, "{:?}", began.elapsed());
}

/// Bits put after one another, the lowest first.
#[derive(Default)]
struct Bits(Vec<bool>);

impl Bits {
    fn put(&mut self, v: u32, n: u32) -> &mut Bits {
        self.0.extend((0..n).map(|k| v >> k & 1 == 1));
        self
    }

    fn bytes(&self) -> Vec<u8> {
        self.0
            .chunks(8)
            .map(|c| c.iter().enumerate().map(|(k, &b)| u8::from(b) << k).sum())
            .collect()
    }
}

fn page(kind: u8, serial: u32, packets: &[&[u8]]) -> Vec<u8> {
    let mut b = [
        &b"OggS\0"[..],
        &[kind],
        &[0xFF; 8],
        &serial.to_le_bytes(),
        &[0; 8],
    ]
    .concat();
    let mut lacing = Vec::new();
    for p in packets {
        lacing.extend(std::iter::repeat_n(255, p.len() / 255));
        lacing.push((p.len() % 255) as u8);
    }
    b.push(lacing.len() as u8);
    b.extend(lacing);
    packets.iter().for_each(|p| b.extend_from_slice(p));
    sealed(&mut b);
    b
}

/// The most memory this program has held, in MB (0 where nobody says).
fn peak() -> usize {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let line = status.lines().find_map(|l| l.strip_prefix("VmHWM:"));
    line.and_then(|l| l.trim().trim_end_matches("kB").trim().parse::<usize>().ok())
        .unwrap_or(0)
        / 1024
}

/// A file whose one codebook says it has `entries` of `dimensions` numbers.
fn asking(entries: u32, dimensions: u32) -> Vec<u8> {
    let ident = tone("mono")[28..58].to_vec();
    let mut setup = Bits::default();
    b"\x05vorbis".iter().for_each(|&c| {
        setup.put(u32::from(c), 8);
    });
    let bits = 32 - entries.leading_zeros();
    setup
        .put(0, 8)
        .put(0x56_4342, 24)
        .put(dimensions, 16)
        .put(entries, 24)
        .put(1, 1);
    // All of one length, then values by a table of one.
    setup
        .put(bits.max(2) - 2, 5)
        .put(entries, bits)
        .put(1, 4)
        .put(0, 32)
        .put(0, 32)
        .put(0, 4)
        .put(0, 1)
        .put(0, 32);
    let comment = b"\x03vorbis\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF";
    [
        page(2, 1, &[&ident]),
        page(0, 1, &[comment, &setup.bytes()]),
        page(4, 1, &[&[0; 8]]),
    ]
    .concat()
}

#[test]
fn a_small_ogg_does_not_take_all_there_is() {
    let began = std::time::Instant::now();
    for (entries, dimensions) in [
        (1 << 23, 1),
        (1 << 23, 65_535),
        (1 << 16, 65_535),
        (0, 9),
        (64, 0),
    ] {
        assert!(decode(&asking(entries.max(1), dimensions)).is_err());
    }
    assert!(peak() < 600, "{} MB", peak());
    // Hours of near nothing: packets of a byte or two, 255 to a page.
    let whole = tone("mono");
    let heads = whole
        .windows(4)
        .enumerate()
        .filter(|(_, w)| w == b"OggS")
        .nth(2)
        .unwrap()
        .0;
    let serial = u32::from_le_bytes(whole[14..18].try_into().unwrap());
    let quiet = page(0, serial, &[&[0u8, 0][..]; 255]);
    let mut long = whole[..heads].to_vec();
    assert!(decode(&[&long[..], &quiet].concat()).unwrap().seconds() > 0.5);
    for _ in 0..20_000 {
        long.extend_from_slice(&quiet);
    }
    let said = decode(&long).unwrap_err();
    assert!(said.contains("too long"), "{said}");
    assert_eq!(size(&long), 0);
    // A chain without end.
    let links: Vec<u8> = (0..600)
        .flat_map(|n| {
            let mut b = whole.clone();
            let mut at = 0;
            while let Some(k) = b[at..].windows(4).position(|w| w == b"OggS") {
                b[at + k + 14..at + k + 18].copy_from_slice(&(n as u32).to_le_bytes());
                at += k + 4;
            }
            sealed(&mut b);
            b
        })
        .collect();
    assert!(decode(&links).unwrap_err().contains("too many"));
    assert!(began.elapsed().as_secs() < 60, "{:?}", began.elapsed());
}
