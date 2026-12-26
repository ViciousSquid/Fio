//! The Asset Browser against Python's (`tests/diff/fixtures/asset_browser`,
//! made by `diff/python/emit_asset_browser_fixtures.py`): what each tab
//! lists, in what order and shape, the folder panel, the grid's packing,
//! the small rules, audio lengths, image thumbnail sizes, and the shaded
//! model thumbnails pixel for pixel.

use fio_app::asset_browser::{self as ab, Filters, FolderNode, Item, Spec, TabKind};
use fio_app::asset_index::AssetIndex;
use fio_app::asset_thumbs;
use fio_json::Value;
use std::path::PathBuf;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

fn fixture() -> Value {
    let p = root().join("tests/diff/fixtures/asset_browser/asset_browser.json");
    fio_json::parse_bytes(&std::fs::read(p).unwrap()).unwrap()
}

fn arr(v: &Value) -> &Vec<Value> {
    v.as_array().unwrap()
}
fn s(v: &Value) -> &str {
    v.as_str().unwrap()
}
/// What came to the assets after the recording.
fn newer(path: &str) -> bool {
    let folders = [
        "assets/textures/1970s",
        "assets/textures/books",
        "assets/models/1970s",
    ];
    let files = [
        "assets/models/book.obj",
        "assets/models/tidy_object.obj",
        "assets/textures/astroturf.png",
    ];
    files.contains(&path)
        || folders
            .iter()
            .any(|f| path == *f || path.starts_with(&format!("{f}/")))
}
fn arr_has(want: &[Value], path: &str) -> bool {
    want.iter()
        .any(|w| w.get("path").and_then(Value::as_str) == Some(path))
}
fn u(v: &Value) -> u32 {
    v.as_i64().unwrap() as u32
}

#[test]
fn pack_tiles_as_python() {
    let f = fixture();
    let cases = arr(f.get("pack_tiles").unwrap());
    assert!(cases.len() > 30);
    for c in cases {
        let spans: Vec<(u32, u32)> = arr(c.get("spans").unwrap())
            .iter()
            .map(|p| (u(&arr(p)[0]), u(&arr(p)[1])))
            .collect();
        let columns = c.get("columns").unwrap().as_i64().unwrap() as usize;
        let (places, rows) = ab::pack_tiles(&spans, columns);
        let want: Vec<(usize, usize)> = arr(c.get("places").unwrap())
            .iter()
            .map(|p| (u(&arr(p)[0]) as usize, u(&arr(p)[1]) as usize))
            .collect();
        assert_eq!(places, want, "{} tiles over {columns}", spans.len());
        assert_eq!(rows as i64, c.get("rows").unwrap().as_i64().unwrap());
    }
}

#[test]
fn small_rules_as_python() {
    let f = fixture();
    for c in arr(f.get("spans").unwrap()) {
        let c = arr(c);
        let want = arr(&c[2]);
        assert_eq!(
            ab::spans(c[0].as_i64().unwrap(), c[1].as_i64().unwrap()),
            (u(&want[0]), u(&want[1])),
            "{c:?}"
        );
    }
    let order = f.get("browser_order").unwrap();
    let mut names: Vec<String> = arr(order.get("input").unwrap())
        .iter()
        .map(|v| s(v).to_string())
        .collect();
    names.sort_by_cached_key(|n| ab::browser_order(n));
    let want: Vec<String> = arr(order.get("sorted").unwrap())
        .iter()
        .map(|v| s(v).to_string())
        .collect();
    assert_eq!(names, want);
    for c in arr(f.get("texture_name").unwrap()) {
        let c = arr(c);
        assert_eq!(ab::texture_name(s(&c[0])), s(&c[1]));
    }
    for c in arr(f.get("format_length").unwrap()) {
        let c = arr(c);
        assert_eq!(ab::format_length(c[0].as_f64()), s(&c[1]), "{:?}", c[0]);
    }
    for c in arr(f.get("speaker_sound_path").unwrap()) {
        let c = arr(c);
        assert_eq!(
            ab::speaker_sound_path(s(&c[0])).as_deref(),
            c[1].as_str(),
            "{:?}",
            c[0]
        );
    }
    let gameplay: Vec<&str> = arr(f.get("gameplay_sounds").unwrap())
        .iter()
        .map(s)
        .collect();
    assert_eq!(gameplay, ab::GAMEPLAY_SOUNDS.to_vec());
    for c in arr(f.get("never_listed").unwrap()) {
        let c = arr(c);
        assert_eq!(
            ab::never_listed(s(&c[0])),
            c[1] == Value::Bool(true),
            "{}",
            s(&c[0])
        );
    }
}

/// The fixture's view entries against a listing; image sizes, slots,
/// tooltips and thumbnail sizes too.
fn check_view(index: &AssetIndex, label: &str, items: &[Item], want: &Value) {
    let want = arr(want);
    let got: Vec<(&str, &str)> = items
        .iter()
        .filter(|i| !newer(&i.path) || arr_has(want, &i.path))
        .map(|i| (i.name.as_str(), i.path.as_str()))
        .collect();
    let exp: Vec<(&str, &str)> = want
        .iter()
        .map(|w| (s(w.get("name").unwrap()), s(w.get("path").unwrap())))
        .collect();
    assert_eq!(got, exp, "{label}");
    for w in want {
        let Some(size) = w.get("size") else { continue };
        let path = s(w.get("path").unwrap());
        let (sw, sh) = (u(&arr(size)[0]), u(&arr(size)[1]));
        assert_eq!(asset_thumbs::read_size(index, path), (sw, sh), "{path}");
        let span = arr(w.get("span").unwrap());
        assert_eq!(ab::spans(sw as i64, sh as i64), (u(&span[0]), u(&span[1])));
        let bytes = index.bytes(path).unwrap();
        let animated =
            path.to_lowercase().ends_with(".gif") && asset_thumbs::is_animated_gif(&bytes);
        assert_eq!(
            animated,
            w.get("animated") == Some(&Value::Bool(true)),
            "{path}"
        );
        assert_eq!(
            ab::texture_info(path, Some((sw, sh)), animated),
            s(w.get("info").unwrap()),
            "{path}"
        );
        let thumb = arr(w.get("thumb").unwrap());
        let pic = asset_thumbs::decode_image(index, path, ab::THUMBNAIL_EDGE).unwrap();
        assert_eq!(
            (pic.w, pic.h),
            (u(&thumb[0]), u(&thumb[1])),
            "{path} thumbnail"
        );
    }
}

fn check_tree(got: &[FolderNode], want: &Value, label: &str) {
    let want = arr(want);
    let got: Vec<&FolderNode> = got
        .iter()
        .filter(|n| n.pack.is_some() || !newer(&n.path))
        .collect();
    let names: Vec<(&str, &str, Option<&str>)> = got
        .iter()
        .map(|n| (n.name.as_str(), n.path.as_str(), n.pack.as_deref()))
        .collect();
    let exp: Vec<(&str, &str, Option<&str>)> = want
        .iter()
        .map(|w| {
            (
                s(w.get("name").unwrap()),
                s(w.get("path").unwrap()),
                w.get("pack").and_then(Value::as_str),
            )
        })
        .collect();
    assert_eq!(names, exp, "{label}");
    for (g, w) in got.iter().zip(want) {
        check_tree(
            &g.children,
            w.get("children").unwrap(),
            &format!("{label}/{}", g.name),
        );
    }
}

#[test]
fn tabs_list_as_python() {
    let f = fixture();
    let index = AssetIndex::scan(&root());
    let tabs = f.get("tabs").unwrap();
    let mut views = 0;
    for (name, kind) in [("textures", TabKind::Textures), ("models", TabKind::Models)] {
        let spec = Spec::new(kind);
        let t = tabs.get("default").unwrap().get(name).unwrap();
        let packs: Vec<String> = ab::packs(&index, &spec.root, kind.extensions())
            .into_iter()
            .map(|(n, _)| n)
            .collect();
        let want: Vec<&str> = arr(t.get("packs").unwrap()).iter().map(s).collect();
        assert_eq!(packs, want, "{name} packs");
        check_tree(
            &ab::folder_tree(&index, &spec.root, kind.extensions(), true),
            t.get("tree").unwrap(),
            name,
        );
        for (key, want) in t.get("views").unwrap().as_object().unwrap().iter() {
            let items = if key == "home" {
                ab::list(&index, &spec, &spec.root, None, false, Filters::default())
            } else {
                let (pack, path) = key.split_once('|').unwrap();
                let pack = (!pack.is_empty()).then_some(pack);
                ab::list(
                    &index,
                    &spec,
                    path,
                    pack,
                    pack.is_none(),
                    Filters::default(),
                )
            };
            check_view(&index, &format!("{name} {key}"), &items, want);
            views += 1;
        }
        // Packs shown in the home view.
        let shown = tabs
            .get("show_packs")
            .unwrap()
            .get(name)
            .unwrap()
            .get("views")
            .unwrap()
            .get("home")
            .unwrap();
        let filters = Filters {
            hide_pack_textures: false,
            hide_pack_models: false,
        };
        check_view(
            &index,
            &format!("{name} home with packs"),
            &ab::list(&index, &spec, &spec.root, None, false, filters),
            shown,
        );
    }
    let decals = tabs
        .get("default")
        .unwrap()
        .get("textures")
        .unwrap()
        .get("decals")
        .unwrap();
    let spec = Spec::new(TabKind::Textures);
    check_view(
        &index,
        "decals",
        &ab::list(
            &index,
            &spec,
            "assets/textures/decals",
            None,
            false,
            Filters::default(),
        ),
        decals,
    );
    assert!(views > 10, "{views} views");
}

#[test]
fn audio_and_maps_as_python() {
    let f = fixture();
    let index = AssetIndex::scan(&root());
    for mode in ["sounds", "music"] {
        let a = f.get("audio").unwrap().get(mode).unwrap();
        let spec = Spec::audio(mode);
        let items = ab::list(&index, &spec, &spec.root, None, false, Filters::default());
        let want = arr(a.get("items").unwrap());
        let got: Vec<&str> = items.iter().map(|i| i.path.as_str()).collect();
        let exp: Vec<&str> = want.iter().map(|w| s(w.get("path").unwrap())).collect();
        assert_eq!(got, exp, "{mode}");
        for (it, w) in items.iter().zip(want) {
            assert_eq!(it.name, s(w.get("name").unwrap()));
            assert_eq!(
                ab::audio_shown_path(&it.path, &it.name),
                s(w.get("shown").unwrap())
            );
            let len = ab::audio_length(&it.path, &index.bytes(&it.path).unwrap());
            match w.get("length").and_then(Value::as_f64) {
                Some(l) => assert!((len.unwrap() - l).abs() < 1e-6, "{} {len:?} {l}", it.path),
                None => assert_eq!(len, None, "{}", it.path),
            }
            assert_eq!(
                ab::format_length(len),
                s(w.get("text").unwrap()),
                "{}",
                it.path
            );
        }
        let shown = a.get("tree_enabled") == Some(&Value::Bool(true));
        assert_eq!(
            shown,
            spec.audio_archive(&index).is_none()
                || !ab::packs(&index, &spec.root, &ab::AUDIO_EXTENSIONS).is_empty(),
            "{mode} panel"
        );
        let packs: Vec<String> = ab::packs(&index, &spec.root, &ab::AUDIO_EXTENSIONS)
            .into_iter()
            .map(|(n, _)| n)
            .collect();
        let want: Vec<&str> = arr(a.get("packs").unwrap()).iter().map(s).collect();
        assert_eq!(packs, want, "{mode} packs");
    }
    let maps: Vec<&str> = arr(f.get("maps").unwrap()).iter().map(s).collect();
    let mut got = ab::maps_list(&root().join("maps"));
    // Python takes no notice of the maps in packs.
    let all = got.len();
    got.retain(|m| fio_format::pack_maps::pack_of(&root().join("maps").join(m)).is_none());
    assert_eq!(all - got.len(), 6, "the 1970s pack's");
    // (It lay with the Tidy plugin's files, and is listed now.)
    got.retain(|m| m != "Receptacle_Test.json");
    assert_eq!(all - got.len(), 7);
    if got.is_empty() {
        got.push("No maps found".into());
    }
    assert_eq!(got, maps);
    let packages: Vec<&str> = arr(f.get("packages").unwrap()).iter().map(s).collect();
    let mut got = ab::packages_list(&root().join("packages"));
    // (Rust only: Python's had none.)
    assert_eq!(got, ["Multiplayer.fiopak"]);
    got.retain(|p| p != "Multiplayer.fiopak");
    if got.is_empty() {
        got.push("No packages found".into());
    }
    assert_eq!(got, packages);
}

/// The shaded model thumbnails against Python's, channel by channel: the
/// same rasteriser, so nearly every pixel matches exactly.
#[test]
fn model_thumbnails_as_python() {
    let f = fixture();
    let index = AssetIndex::scan(&root());
    let dir = root().join("tests/diff/fixtures/asset_browser/models");
    let mut report = Vec::new();
    let mut compared = 0;
    let mut shares = Vec::new();
    for m in arr(f.get("models").unwrap()) {
        let path = s(m.get("path").unwrap());
        let got = asset_thumbs::render_model(&index, path, ab::THUMBNAIL_EDGE);
        let Some(png) = m.get("png").and_then(Value::as_str) else {
            assert!(got.is_none(), "{path}: Python drew nothing");
            continue;
        };
        let want = image::open(dir.join(png)).unwrap().to_rgba8();
        let got = got.unwrap_or_else(|| panic!("{path}: not drawn"));
        assert_eq!((got.w, got.h), want.dimensions());
        let (mut off, mut worst) = (0usize, 0u8);
        for (a, b) in got.rgba.chunks_exact(4).zip(want.as_raw().chunks_exact(4)) {
            let d = a.iter().zip(b).map(|(x, y)| x.abs_diff(*y)).max().unwrap();
            if d > 1 {
                off += 1;
            }
            worst = worst.max(d);
        }
        let share = off as f64 / (got.w * got.h) as f64;
        report.push(format!(
            "{path}: {share:.4} of pixels off by more than 1 (worst {worst})"
        ));
        shares.push(share);
        compared += 1;
    }
    eprintln!("{}", report.join("\n"));
    // A few edge pixels where two faces tie in depth may go either way
    // (the corners are transformed in another order than NumPy's).
    assert!(shares.iter().all(|s| *s < 0.01), "too many pixels differ");
    let mean = shares.iter().sum::<f64>() / shares.len().max(1) as f64;
    assert!(mean < 0.002, "{mean:.4} of pixels differ on average");
    assert!(compared >= 10, "{compared} models compared");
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
