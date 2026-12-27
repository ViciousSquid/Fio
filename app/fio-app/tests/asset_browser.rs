//! The Asset Browser: what the tabs list, the grid's packing, the small
//! rules, audio lengths and the shaded model thumbnails.

use fio_app::asset_browser::{self as ab, Filters, FolderNode, Spec, TabKind};
use fio_app::asset_index::AssetIndex;
use fio_app::asset_thumbs;
use std::path::PathBuf;

fn root() -> PathBuf {
    fio_sim::assets::default_project_root()
}

#[test]
fn tiles_are_packed_without_overlap() {
    let spans = [
        (1, 1),
        (2, 1),
        (1, 2),
        (1, 1),
        (2, 1),
        (1, 1),
        (1, 2),
        (2, 1),
        (1, 1),
    ];
    for columns in 1..7 {
        let (places, rows) = ab::pack_tiles(&spans, columns);
        assert_eq!(places.len(), spans.len());
        let mut taken = std::collections::HashSet::new();
        let mut last = 0;
        for (&(a, b), &(w, h)) in places.iter().zip(&spans) {
            // (A wide tile has no more than there is.)
            let (w, h) = ((w as usize).min(columns), h as usize);
            assert!(a + w <= columns, "{columns} columns: {places:?}");
            for (i, j) in (0..w).flat_map(|i| (0..h).map(move |j| (i, j))) {
                assert!(
                    taken.insert((a + i, b + j)),
                    "{columns} columns: {places:?}"
                );
            }
            last = last.max(b + h);
        }
        assert_eq!(rows, last);
    }
}

#[test]
fn small_rules() {
    for (w, h, want) in [
        (0, 0, (1, 1)),
        (128, 64, (2, 1)),
        (127, 85, (1, 1)),
        (300, 200, (2, 1)),
        (299, 200, (1, 1)),
        (64, 128, (1, 2)),
        (85, 127, (1, 1)),
    ] {
        assert_eq!(ab::spans(w, h), want, "{w} x {h}");
    }
    let mut names = [
        "b.png",
        "A.png",
        "blood_1.png",
        "Blood_2.png",
        "a.PNG",
        "c",
        "10.png",
        "9.png",
        "_x.png",
        "Zeta.jpg",
    ];
    names.sort_by_cached_key(|n| ab::browser_order(n));
    // Small and capital letters alike; the blood last.
    assert_eq!(
        names,
        [
            "10.png",
            "9.png",
            "_x.png",
            "A.png",
            "a.PNG",
            "b.png",
            "c",
            "Zeta.jpg",
            "blood_1.png",
            "Blood_2.png"
        ]
    );
    assert_eq!(
        ab::texture_name("/x/ASSETS/Textures/Dev/c.jpg"),
        "Dev/c.jpg"
    );
    assert_eq!(ab::texture_name("/y/other/d.png"), "d.png");
    for (s, want) in [
        (None, ""),
        (Some(0.05), "0.1s"),
        (Some(0.96), "1.0s"),
        (Some(1.0), "0:01"),
        (Some(59.5), "1:00"),
        (Some(3599.6), "60:00"),
    ] {
        assert_eq!(ab::format_length(s), want, "{s:?}");
    }
    for (given, want) in [
        ("x.wav", Some("assets/sounds/x.wav")),
        ("music/a.ogg", Some("assets/music/a.ogg")),
        ("sounds\\c.WAV", Some("assets/sounds/c.WAV")),
        ("assets/sounds/sub/b.mp3", Some("assets/sounds/sub/b.mp3")),
        ("assets/textures/a.wav", None),
        ("../x.wav", None),
        ("/abs.wav", None),
        ("C:/x.wav", None),
        ("a.txt", None),
        ("", None),
    ] {
        assert_eq!(ab::speaker_sound_path(given).as_deref(), want, "{given}");
    }
    for (path, never) in [
        ("assets/textures/Effects/orb/x.png", true),
        ("assets/textures/tools/gravity.jpg", true),
        ("assets/textures/tools/clip.jpg", false),
        ("assets/models/x.obj", false),
    ] {
        assert_eq!(ab::never_listed(path), never, "{path}");
    }
    let index = AssetIndex::scan(&root());
    let sounds = index.list_dir("assets/sounds");
    let sounds: Vec<String> = sounds.iter().map(|n| n.to_lowercase()).collect();
    for f in ab::GAMEPLAY_SOUNDS {
        let name = f.strip_prefix("assets/sounds/").unwrap();
        assert!(sounds.iter().any(|n| n == name), "{f}");
    }
}

fn folders(tree: &[FolderNode], out: &mut Vec<(String, Option<String>)>) {
    for n in tree {
        out.push((n.path.clone(), n.pack.clone()));
        folders(&n.children, out);
    }
}

/// Every folder of the tree lists what lies in it: files that are there, each
/// once, none that is never listed; the packs' stay out of the home view.
#[test]
fn the_tabs_list_what_there_is() {
    let index = AssetIndex::scan(&root());
    for kind in [TabKind::Textures, TabKind::Models] {
        let spec = Spec::new(kind);
        let list = |folder: &str, pack: Option<&str>, loose, filters| {
            ab::list(&index, &spec, folder, pack, loose, filters)
        };
        let mut nodes = Vec::new();
        folders(
            &ab::folder_tree(&index, &spec.root, kind.extensions(), true),
            &mut nodes,
        );
        assert!(nodes.len() >= 3, "{nodes:?}");
        for (path, pack) in &nodes {
            let items = list(path, pack.as_deref(), pack.is_none(), Filters::default());
            let mut paths: Vec<&str> = items.iter().map(|i| i.path.as_str()).collect();
            assert!(
                paths
                    .iter()
                    .all(|p| index.exists(p) && !ab::never_listed(p)),
                "{path}"
            );
            if pack.is_none() {
                assert!(paths.iter().all(|p| p.starts_with(path.as_str())), "{path}");
            }
            let n = paths.len();
            paths.sort_unstable();
            paths.dedup();
            assert_eq!(paths.len(), n, "{path}: one listed twice");
        }
        let home = list(&spec.root, None, false, Filters::default());
        let packs = ab::packs(&index, &spec.root, kind.extensions());
        let shown = list(
            &spec.root,
            None,
            false,
            Filters {
                hide_pack_textures: false,
                hide_pack_models: false,
            },
        );
        assert!(home.len() > 20 && !packs.is_empty() && shown.len() > home.len());
    }
}

#[test]
fn sounds_have_their_lengths_and_the_maps_tab_its_maps() {
    let index = AssetIndex::scan(&root());
    for mode in ["sounds", "music"] {
        let spec = Spec::audio(mode);
        let items = ab::list(&index, &spec, &spec.root, None, false, Filters::default());
        // (Fio comes with no music.)
        assert!(mode == "music" || !items.is_empty());
        for i in &items {
            let len = ab::audio_length(&i.path, &index.bytes(&i.path).unwrap());
            assert!(
                len.is_some_and(|l| l > 0.0 && l < 3600.0),
                "{}: {len:?}",
                i.path
            );
        }
    }
    let length = |p: &str| ab::audio_length(p, &index.bytes(p).unwrap()).unwrap();
    assert!((length("assets/sounds/Ambient_Loop01.wav") - 6.4).abs() < 1e-6);
    assert_eq!(
        ab::audio_shown_path("assets/sounds/a.wav", "a.wav"),
        "sounds/a.wav"
    );
    let maps = ab::maps_list(&root().join("maps"));
    assert!(
        maps.iter().any(|m| m == "Simple_Map_Test.json")
            && maps.iter().all(|m| m.ends_with(".json")),
        "{maps:?}"
    );
}

/// Every model is drawn whole: something in the middle, nothing cut off at
/// the edge.
#[test]
fn models_have_thumbnails() {
    let index = AssetIndex::scan(&root());
    let mut drawn = [0; 2];
    let models = ab::files_under(&index, "assets/models", TabKind::Models.extensions(), true);
    for path in models
        .iter()
        .filter(|p| p.ends_with(".glb"))
        .chain(models.iter().filter(|p| p.ends_with(".obj")).step_by(8))
    {
        let path = &format!("assets/models/{path}");
        let pic = asset_thumbs::render_model(&index, path, ab::THUMBNAIL_EDGE)
            .unwrap_or_else(|| panic!("{path}: not drawn"));
        let clear = |p: &[u8]| p[3] == 0;
        let px: Vec<&[u8]> = pic.rgba.chunks_exact(4).collect();
        let solid = px.iter().filter(|p| !clear(p)).count();
        assert!(
            solid * 100 > px.len() && solid < px.len(),
            "{path}: {solid} of {} pixels",
            px.len()
        );
        let (w, h) = (pic.w as usize, pic.h as usize);
        assert!(
            (0..w).all(|x| clear(px[x]) && clear(px[(h - 1) * w + x])),
            "{path}: cut off"
        );
        drawn[usize::from(path.ends_with(".glb"))] += 1;
    }
    assert!(drawn[0] >= 5 && drawn[1] >= 5, "{drawn:?}");
}

/// The flags of a cable's Bunting are chosen in the cable's form, and are not
/// among the textures for brushes.
#[test]
fn the_flags_of_a_bunting_are_not_listed() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/textures");
    for f in ab::BUNTING_TEXTURES {
        assert!(folder.join(f).is_file(), "{f}");
        assert!(ab::never_listed(&format!("assets/textures/{f}")), "{f}");
    }
    assert!(!ab::never_listed("assets/textures/astroturf.png"));
}
