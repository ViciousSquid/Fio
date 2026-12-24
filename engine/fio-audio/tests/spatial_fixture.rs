//! The positional mix against Python's: `tests/diff/fixtures/audio/spatial.json`
//! (`diff/python/emit_audio_fixtures.py`) drives `engine/view_audio.py`'s
//! real `_process_sound_queue` with a recording channel; here the same
//! cases go through `spatial_mix` / `channel_volume`, and a tracked loop
//! through `AudioView`'s remix after the camera moved.

use std::path::PathBuf;

use fio_audio::spatial::{channel_volume, front_from_yaw_pitch, spatial_mix, ChannelVolume, Listener};
use fio_json::Value;

fn fixture() -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/diff/fixtures/audio/spatial.json");
    fio_json::parse_bytes(&std::fs::read(&path).expect("run diff/python/emit_audio_fixtures.py")).unwrap()
}

fn f(v: &Value, k: &str) -> f64 {
    v.get(k).and_then(Value::as_f64).unwrap()
}

fn vec3(v: Option<&Value>) -> Option<[f64; 3]> {
    let a = v?.as_array()?;
    Some([a[0].as_f64()?, a[1].as_f64()?, a[2].as_f64()?])
}

fn listener(v: &Value) -> Listener {
    let p = vec3(v.get("listener")).unwrap();
    Listener { pos: p.map(|x| x as f32), front: front_from_yaw_pitch(f(v, "yaw"), f(v, "pitch")) }
}

fn set_volume(v: &Value) -> Vec<f64> {
    v.get("set_volume").and_then(Value::as_array).unwrap().iter().map(|x| x.as_f64().unwrap()).collect()
}

fn args(c: ChannelVolume) -> Vec<f64> {
    match c {
        ChannelVolume::Mono(v) => vec![v],
        ChannelVolume::Stereo(l, r) => vec![l, r],
    }
}

/// Float32 positions, a float64 tail: agree to well under a pygame step
/// (1/255), and almost always exactly.
const TOLERANCE: f64 = 1e-6;

#[test]
fn the_mix_is_pythons() {
    let fx = fixture();
    let cases = fx.get("cases").and_then(Value::as_array).unwrap();
    assert!(cases.len() >= 300);
    let (mut exact, mut audible, mut remixed) = (0, 0, 0);
    let mut worst = 0.0f64;
    for (i, c) in cases.iter().enumerate() {
        let position = vec3(c.get("position"));
        let radius = c.get("radius").and_then(Value::as_f64).unwrap_or(512.0);
        let global = c.get("global").and_then(Value::as_bool).unwrap();
        let music = c.get("file").and_then(Value::as_str).unwrap().starts_with("assets/music/");
        let kind = if music { f(c, "music_volume") } else { f(c, "sound_volume") };
        let l = listener(c);

        let mix = spatial_mix(&l, position, radius, global);
        let want: Vec<f64> = c.get("mix").and_then(Value::as_array).unwrap().iter().map(|x| x.as_f64().unwrap()).collect();
        let got = [mix.0, mix.1, mix.2];
        for k in 0..3 {
            worst = worst.max((got[k] - want[k]).abs());
            assert!((got[k] - want[k]).abs() <= TOLERANCE, "case {i} mix: rust {got:?} python {want:?}");
        }
        exact += (got.to_vec() == want) as usize;

        let got = args(channel_volume(&l, position, radius, global, f(c, "volume"), kind));
        let want = set_volume(c);
        assert_eq!(got.len(), want.len(), "case {i}: rust {got:?} python {want:?}");
        for (g, w) in got.iter().zip(&want) {
            assert!((g - w).abs() <= TOLERANCE, "case {i} set_volume: rust {got:?} python {want:?}");
        }
        audible += want.iter().any(|&v| v > 0.0) as usize;

        if let Some(m) = c.get("moved") {
            let got = args(channel_volume(&listener(m), position, radius, global, f(c, "volume"), kind));
            let want = set_volume(m);
            assert_eq!(got.len(), want.len(), "case {i} moved");
            for (g, w) in got.iter().zip(&want) {
                assert!((g - w).abs() <= TOLERANCE, "case {i} moved: rust {got:?} python {want:?}");
            }
            remixed += 1;
        }
    }
    assert!(audible >= 100, "{audible}");
    assert!(remixed >= 100, "{remixed}");
    println!("{} cases, {exact} mixes bit-identical (worst {worst:e}), {audible} audible, {remixed} remixed", cases.len());
}
