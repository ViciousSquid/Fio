//! `AudioView` offline on the shipped sounds: `_process_sound_queue`'s
//! rules (tracking, re-mix, stop, a re-trigger replacing its owner's loop,
//! missing sounds), the preview, and the mix itself: one voice renders as
//! its decoded samples times the gains pygame would set.
//!
//! `FIO_AUDIO_RENDER=<dir>` also writes the scene as `<dir>/scene.wav`.

use std::path::PathBuf;

use fio_audio::decode::MIX_RATE;
use fio_audio::spatial::{channel_volume, front_from_yaw_pitch};
use fio_audio::{AudioView, Listener, Play, Request};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn play(file: &str, owner: Option<u64>, position: Option<[f64; 3]>, looping: bool) -> Request {
    Request::Play(Play {
        file: file.into(),
        volume: 1.0,
        looping,
        owner,
        wanted_by: owner.map_or(String::new(), |o| format!("entity {o}")),
        position,
        radius: Some(512.0),
        global: false,
    })
}

#[test]
fn a_frame_plays_as_python_does() {
    let (mut view, mut mixer) = AudioView::offline(&root(), MIX_RATE);
    view.library.start_preload();
    view.library.finish_preload();
    assert!(view.library.len() >= 36, "{}", view.library.len());

    // Facing -Z (yaw -90): +X is to the right.
    let listener = Listener {
        pos: [0.0; 3],
        front: front_from_yaw_pitch(-90.0, 0.0),
    };
    let source = [200.0, 0.0, -200.0];
    view.frame([play("shoot2.wav", None, Some(source), false)], &listener);
    let mut out = vec![0.0f32; 1024];
    mixer.render(&mut out);
    let pcm = view.library.get("shoot2.wav").unwrap();
    let gains = channel_volume(&listener, Some(source), 512.0, false, 1.0, 1.0).gains();
    assert!(gains[1] > gains[0] && gains[0] > 0.0, "{gains:?}");
    for f in 0..512 {
        assert_eq!(out[2 * f], (pcm.samples[2 * f] * gains[0]).clamp(-1.0, 1.0));
        assert_eq!(
            out[2 * f + 1],
            (pcm.samples[2 * f + 1] * gains[1]).clamp(-1.0, 1.0)
        );
    }

    // Let the shot end.
    for _ in 0..60 {
        mixer.render(&mut out);
    }
    view.frame([], &listener);
    assert_eq!(view.playing(), 0);

    // A looping speaker is tracked and follows the listener.
    view.frame(
        [play(
            "Drone_Loop01.wav",
            Some(7),
            Some([0.0, 0.0, -100.0]),
            true,
        )],
        &listener,
    );
    assert_eq!(view.tracked(), 1);
    let mut loudness = |mixer: &mut fio_audio::mixer::Mixer| -> f32 {
        let mut sum = 0.0;
        for _ in 0..40 {
            mixer.render(&mut out);
            sum += out.iter().map(|s| s.abs()).sum::<f32>();
        }
        sum
    };
    let near = loudness(&mut mixer);
    let far = Listener {
        pos: [0.0, 0.0, 380.0],
        ..listener
    };
    view.frame([], &far);
    let quiet = loudness(&mut mixer);
    assert!(quiet < near * 0.5, "near {near}, far {quiet}");
    // A re-trigger replaces the loop, a Stop ends it.
    view.frame(
        [play(
            "Drone_Loop02.wav",
            Some(7),
            Some([0.0, 0.0, -100.0]),
            true,
        )],
        &listener,
    );
    assert_eq!(view.tracked(), 1);
    view.frame([Request::Stop { owner: 7 }], &listener);
    assert_eq!(view.tracked(), 0);
    for _ in 0..80 {
        mixer.render(&mut out);
    }
    view.frame([], &listener);
    assert_eq!(view.playing(), 0, "the one-shot ended, the loops stopped");

    // A missing sound: reported once with who asked, toasted once.
    view.frame(
        [
            play("nope.wav", Some(3), None, false),
            play("nope.wav", Some(3), None, false),
        ],
        &listener,
    );
    assert_eq!(
        view.library.toasts,
        vec!["Sound skipped: nope.wav (file not found)".to_string()]
    );
    assert_eq!(view.library.reports.len(), 1);
    assert_eq!(view.library.reports[0].path, "assets/sounds/nope.wav");
    assert_eq!(view.library.reports[0].wanted_by, "entity 3");
    // Forgotten when the next level starts.
    view.begin_level([]);
    view.frame([play("nope.wav", None, None, false)], &listener);
    assert_eq!(view.library.toasts.len(), 2);

    // Leaving Play stops the game's sounds, not the preview.
    let wav = root().join("assets/sounds/Ambient_Loop01.wav");
    view.preview_file(&wav).unwrap();
    view.frame(
        [play("fireloop.mp3", Some(9), Some([0.0; 3]), true)],
        &listener,
    );
    mixer.render(&mut out);
    assert_eq!(view.playing(), 2);
    view.stop_all();
    mixer.render(&mut out);
    assert_eq!(view.playing(), 1);
    assert!(view.previewing().is_some());
    view.stop_preview();
    mixer.render(&mut out);
    assert_eq!(view.playing(), 0);
}

#[test]
fn a_scene_renders_offline() {
    let (mut view, mut mixer) = AudioView::offline(&root(), 48_000);
    let listener = Listener {
        pos: [0.0; 3],
        front: front_from_yaw_pitch(-90.0, 0.0),
    };
    view.frame(
        [
            play("fireloop.mp3", Some(1), Some([-150.0, 0.0, 0.0]), true),
            play("explode.mp3", None, Some([300.0, 0.0, -50.0]), false),
        ],
        &listener,
    );
    let out = fio_audio::render::seconds(&mut mixer, 2.0, 512);
    assert_eq!(out.len(), 2 * 96_000);
    let (l, r): (f64, f64) = out.chunks(2).fold((0.0, 0.0), |(l, r), s| {
        (l + s[0].abs() as f64, r + s[1].abs() as f64)
    });
    assert!(l > 0.0 && r > 0.0);
    if let Some(dir) = std::env::var_os("FIO_AUDIO_RENDER") {
        let wav = fio_audio::wav::write_stereo16(48_000, &out);
        std::fs::write(PathBuf::from(dir).join("scene.wav"), wav).unwrap();
    }
}

#[test]
fn a_loop_out_of_earshot_has_no_voice_and_comes_in_where_it_would_be() {
    let (mut view, mut mixer) = AudioView::offline(&root(), MIX_RATE);
    let at = |x: f32| Listener {
        pos: [x, 0.0, 0.0],
        front: front_from_yaw_pitch(-90.0, 0.0),
    };
    // Five hundred speakers along the X axis, a thousand units apart: more
    // than there are voices.
    let place = |i: u64| Some([i as f64 * 1000.0, 0.0, -50.0]);
    let all: Vec<Request> = (0..500)
        .map(|i| play("Drone_Loop01.wav", Some(i), place(i), true))
        .collect();
    let mut out = vec![0.0f32; 1024];
    view.frame(all, &at(0.0));
    mixer.render(&mut out);
    assert_eq!((view.tracked(), view.playing()), (500, 1));
    // Standing still, nothing is looked at; walking, those near alone.
    let looked = view.looked;
    for _ in 0..10 {
        view.frame([], &at(0.0));
    }
    assert_eq!(view.looked, looked);
    view.frame([], &at(200_000.0));
    assert!(view.looked - looked <= 3, "{}", view.looked - looked);
    // The one there has played 512 frames that nobody heard.
    mixer.render(&mut out);
    assert_eq!(view.playing(), 1);
    let pcm = view.library.get("Drone_Loop01.wav").unwrap();
    let l = at(200_000.0);
    let gains = channel_volume(&l, place(200), 512.0, false, 1.0, 1.0).gains();
    for f in 0..512 {
        assert_eq!(
            out[2 * f],
            (pcm.samples[2 * (512 + f)] * gains[0]).clamp(-1.0, 1.0)
        );
    }
    view.frame([Request::Stop { owner: 200 }], &l);
    mixer.render(&mut out);
    assert_eq!((view.tracked(), view.playing()), (499, 0));
}
