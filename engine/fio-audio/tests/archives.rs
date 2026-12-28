//! Sounds inside `.fiopak` archives: `assets/sounds.fiopak` at start-up and
//! by name, `assets/music.fiopak` by its path, and a user's own pack.

use fio_audio::library::Library;
use fio_format::zip::ZipWriter;

/// 16-bit mono PCM of `n` samples.
fn wav(n: u32) -> Vec<u8> {
    let bytes = 2 * n;
    let mut w = b"RIFF".to_vec();
    w.extend((36 + bytes).to_le_bytes());
    w.extend(b"WAVEfmt ");
    w.extend(16u32.to_le_bytes());
    w.extend([1, 0, 1, 0]);
    w.extend(22050u32.to_le_bytes());
    w.extend(44100u32.to_le_bytes());
    w.extend([2, 0, 16, 0]);
    w.extend(b"data");
    w.extend(bytes.to_le_bytes());
    w.resize(w.len() + bytes as usize, 0);
    w
}

fn pack(members: &[(&str, u32, u16)]) -> Vec<u8> {
    let mut z = ZipWriter::new(Vec::new());
    for (name, n, method) in members {
        z.add(name, &wav(*n), *method).unwrap();
    }
    z.finish().unwrap()
}

/// Music with an intro and an ending beside it is one sound: the intro once,
/// the music over and over, and the ending as it stops.
#[test]
fn music_has_its_intro_and_its_ending() {
    let root = std::env::temp_dir().join(format!("fio_audio_ends_{}", std::process::id()));
    std::fs::create_dir_all(root.join("assets/music")).unwrap();
    for (name, n) in [("a Intro", 100), ("a", 300), ("a Ending", 50), ("b", 300)] {
        std::fs::write(root.join(format!("assets/music/{name}.wav")), wav(n)).unwrap();
    }
    let mut lib = Library::new(&root);
    // (Loaded aside, as the game goes on.)
    while !lib.fetch("assets/music/a.wav") {
        std::thread::yield_now();
    }
    // The mixer runs twice as fast as these files.
    let whole = |pcm: std::sync::Arc<fio_audio::decode::Pcm>| (pcm.frames(), pcm.loops);
    assert_eq!(whole(lib.get("assets/music/a.wav").unwrap()), (900, Some([200, 800])));
    lib.forget("assets/music/a.wav");
    assert_eq!(whole(lib.get("assets/music/a.wav").unwrap()), (900, Some([200, 800])));
    assert_eq!(whole(lib.get("assets/music/b.wav").unwrap()), (600, None));
    assert!(lib.fetch("assets/music/none.wav"), "nothing to wait for");
    assert!(lib.get("assets/music/none.wav").is_none());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn sounds_in_archives_are_found() {
    let root = std::env::temp_dir().join(format!("fio_audio_archives_{}", std::process::id()));
    std::fs::create_dir_all(root.join("assets")).unwrap();
    let put = |name: &str, d: Vec<u8>| std::fs::write(root.join("assets").join(name), d).unwrap();
    put("sounds.fiopak", pack(&[("assets/sounds/bang.wav", 100, 8), ("assets/sounds/deep/hum.wav", 200, 0)]));
    put("music.fiopak", pack(&[("assets/music/song.wav", 300, 8)]));
    let mut lib = Library::new(&root);
    lib.start_preload();
    lib.finish_preload();
    let seconds = lib.get("bang.wav").expect("a top-level sound by its bare name").seconds();
    assert!((seconds - 100.0 / 22050.0).abs() < 1e-6);
    assert!(lib.get("assets/sounds/deep/hum.wav").is_some());
    assert!(lib.get("assets/music/song.wav").is_some());
    assert!(lib.get("assets/sounds/away/user.wav").is_none());
    lib.forget_missing();
    lib.set_user_packs(Box::new(|rel| (rel == "assets/sounds/away/user.wav").then(|| wav(50))));
    assert!(lib.get("assets/sounds/away/user.wav").is_some());
    std::fs::remove_dir_all(&root).unwrap();
}
