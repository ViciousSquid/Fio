//! What may go wrong with a `.fiopak` between two Fios: one of another
//! version, cut short, damaged on the way or made to do harm; and an export
//! that fails, which must leave the package that was there.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use fio_format::asset_archive;
use fio_format::package_export::{export, Exported, Hooks, Progress};
use fio_format::package_session::PackageSession;
use fio_format::zip::{ZipArchive, ZipWriter, STORED};
use fio_json::{Map, Value};
use fio_sim::assets::Assets;

const MAP: &str = r#"{"version": 5, "brushes": [{"id": "b", "name": "floor", "pos": [0, 0, 0], "size": [64, 64, 64], "textures": {"top": "only.png"}}], "things": []}"#;

fn project(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("fio-package-edges-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for (name, data) in [
        ("maps/world.json", MAP.as_bytes().to_vec()),
        (
            "assets/textures/only.png",
            (0..5000u32).map(|i| (i * 7 % 251) as u8).collect(),
        ),
    ] {
        let full = dir.join(name);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(full, data).unwrap();
    }
    dir
}

fn pack(root: &Path, progress: &Progress) -> Result<Exported, String> {
    let hooks = Hooks {
        own_maps: &[],
        font_file: &|_| String::new(),
    };
    export(
        root,
        &root.join("world.fiopak"),
        &Map::new(),
        &root.join("maps/world.json"),
        &hooks,
        progress,
    )
}

/// A package of `files` with that comment.
fn zipped(files: &[(&str, &[u8])], comment: &str) -> Vec<u8> {
    let mut z = ZipWriter::new(Vec::new());
    z.comment = comment.into();
    files.iter().for_each(|(n, d)| z.add(n, d, STORED).unwrap());
    z.finish().unwrap()
}

#[test]
fn version_4_and_later_are_read() {
    let dir = project("version");
    pack(&dir, &Progress::default()).unwrap();
    let made = dir.join("world.fiopak");
    let mut zip = ZipArchive::from_bytes(std::fs::read(&made).unwrap()).unwrap();
    assert_eq!(zip.comment, b"fiopak 4");
    let entry = zip.entry("metadata.json").unwrap().clone();
    let manifest = fio_json::parse_bytes(&zip.read_entry(&entry).unwrap()).unwrap();
    assert_eq!(
        manifest.get("fiopak_version").and_then(Value::as_i64),
        Some(4)
    );
    assert_eq!(
        manifest.get("exporter").and_then(Value::as_str),
        Some("Fio Package Exporter 4.0")
    );

    let file = dir.join("other.fiopak");
    let open = |meta: &str, comment: &str| {
        std::fs::write(
            &file,
            zipped(
                &[
                    ("metadata.json", meta.as_bytes()),
                    ("maps/world.json", MAP.as_bytes()),
                ],
                comment,
            ),
        )
        .unwrap();
        PackageSession::open(&file).map(|s| s.start_map)
    };
    let world = Ok("maps/world.json".to_string());
    assert_eq!(open("{}", "fiopak 4"), world);
    assert_eq!(open(r#"{"fiopak_version": 4}"#, ""), world);
    for (meta, comment) in [
        ("{}", ""),
        ("{}", "made by hand"),
        ("{}", "fiopak 3"),
        (r#"{"fiopak_version": 3}"#, ""),
        (r#"{"fiopak_version": "x"}"#, ""),
    ] {
        assert!(
            open(meta, comment).unwrap_err().contains("older Fio"),
            "{meta} {comment}"
        );
    }
    for (meta, comment) in [("{}", "fiopak 5"), (r#"{"fiopak_version": 5}"#, "")] {
        assert_eq!(open(meta, comment), world, "{meta} {comment}");
        assert_eq!(PackageSession::open(&file).unwrap().version, 5);
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn an_asset_pack_of_an_older_version_is_not_used() {
    let dir = project("packs");
    let get = |name: &str| Assets::new(&dir).bytes(&format!("assets/textures/{name}.png"));
    for (name, comment) in [("old", ""), ("new", "fiopak 5"), ("now", "fiopak 4")] {
        std::fs::write(
            dir.join(format!("assets/{name}.fiopak")),
            zipped(&[(&format!("assets/textures/{name}.png"), b"x")], comment),
        )
        .unwrap();
    }
    asset_archive::changed();
    // One zipped by hand says so in a file, beside `assets` or in its folder.
    let by_hand = [
        ("Mine/metadata.json", &br#"{"fiopak_version": 4}"#[..]),
        ("Mine/textures/hand.png", b"y"),
    ];
    std::fs::write(dir.join("assets/hand.fiopak"), zipped(&by_hand, "")).unwrap();
    asset_archive::changed();
    assert_eq!(get("hand"), Some(b"y".to_vec()));
    assert_eq!(
        (get("old"), get("new"), get("now")),
        (None, Some(b"x".to_vec()), Some(b"x".to_vec()))
    );
    let index = fio_app::asset_index::AssetIndex::scan(&dir);
    assert_eq!(index.refused.len(), 1, "{:?}", index.refused);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn every_pack_fio_ships_is_of_its_version() {
    let folder = |name| std::fs::read_dir(repo().join(name)).unwrap().flatten();
    // The extensions, played from there, and the packs of assets.
    let extensions: Vec<_> = folder("packages").map(|e| e.file_name()).collect();
    assert!(
        extensions.contains(&"Multiplayer.fiopak".into()),
        "{extensions:?}"
    );
    let mut n = 0;
    // (5: with code of its own, or it is a 4 as an asset pack is.)
    for (dir, version) in [("assets", 4), ("packages", 5)] {
        let packs = folder(dir).filter(|e| e.path().extension().is_some_and(|x| x == "fiopak"));
        for e in packs {
            let file = std::fs::File::open(e.path()).unwrap();
            let mut zip = ZipArchive::new(std::io::BufReader::new(file)).unwrap();
            assert_eq!(
                asset_archive::readable(&mut zip),
                Ok(version),
                "{:?}",
                e.path()
            );
            n += 1;
        }
    }
    assert!(n >= 10);
}

#[test]
fn a_damaged_package_is_refused_or_reads_as_it_was() {
    let dir = project("damage");
    pack(&dir, &Progress::default()).unwrap();
    let whole = std::fs::read(dir.join("world.fiopak")).unwrap();
    let all = |file: &Path| -> Result<Vec<(String, Vec<u8>)>, String> {
        PackageSession::verify(file)?;
        let s = PackageSession::open(file)?;
        s.load_map(&s.start_map)?;
        s.names
            .iter()
            .map(|n| Ok((n.clone(), s.read(n)?)))
            .collect()
    };
    let file = dir.join("hurt.fiopak");
    std::fs::write(&file, &whole).unwrap();
    let mut good = all(&file).unwrap();
    good.sort();

    // Cut short anywhere, it is no package (but for the comment at the very
    // end, which the manifest repeats).
    for cut in (0..whole.len() - 8)
        .step_by(whole.len() / 150 + 1)
        .chain(whole.len() - 40..whole.len() - 8)
    {
        std::fs::write(&file, &whole[..cut]).unwrap();
        assert!(all(&file).is_err(), "cut at {cut}");
    }
    // One byte wrong: refused, or it did not matter.
    let mut state = 1u64;
    let mut refused = 0;
    for _ in 0..1500 {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let (at, bit) = ((state >> 33) as usize % whole.len(), 1 << (state >> 29 & 7));
        let mut hurt = whole.clone();
        hurt[at] ^= bit;
        std::fs::write(&file, hurt).unwrap();
        match all(&file) {
            Err(_) => refused += 1,
            Ok(mut read) => {
                read.sort();
                for (name, data) in &read {
                    let was = good.iter().find(|(n, _)| n == name);
                    assert!(
                        was.is_none_or(|(_, d)| d == data),
                        "{name} was altered by byte {at} and nobody noticed"
                    );
                }
            }
        }
    }
    assert!(refused > 700, "{refused}");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_package_cannot_reach_outside_itself() {
    let dir = project("hostile");
    let file = dir.join("bad.fiopak");
    for name in [
        "../evil.png",
        "/etc/evil.png",
        "assets/../../evil.png",
        "C:/evil.png",
        "assets\\..\\evil.png",
    ] {
        std::fs::write(
            &file,
            zipped(
                &[
                    ("metadata.json", b"{}"),
                    ("maps/world.json", MAP.as_bytes()),
                    (name, b"x"),
                ],
                "fiopak 4",
            ),
        )
        .unwrap();
        // Refused whole, or that file is not in it as far as Fio goes.
        if let Ok(s) = PackageSession::open(&file) {
            asset_archive::set_package(&dir, Some(&file));
            assert!(
                s.member(name).is_none_or(|m| !m.contains(".."))
                    && Assets::new(&dir).bytes(name).is_none(),
                "{name}"
            );
            asset_archive::set_package(&dir, None);
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_failed_export_leaves_the_package_that_was_there() {
    let dir = project("failed");
    let file = dir.join("world.fiopak");
    pack(&dir, &Progress::default()).unwrap();
    let before = std::fs::read(&file).unwrap();
    let kept = |why: &str| {
        assert!(std::fs::read(&file).unwrap() == before, "{why}");
        let left = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(|e| e.path().is_file())
            .count();
        assert_eq!(left, 1, "{why}: a half-written file was left");
    };
    std::fs::write(dir.join("assets/textures/only.png"), b"changed").unwrap();

    let stop = Progress::default();
    stop.cancel.store(true, Ordering::Relaxed);
    assert!(pack(&dir, &stop).is_err());
    kept("cancelled");

    // A file no package may hold: more than 128 MB (sparse, so quick).
    std::fs::File::create(dir.join("assets/textures/only.png"))
        .unwrap()
        .set_len((128 << 20) + 1)
        .unwrap();
    assert!(pack(&dir, &Progress::default()).is_err());
    kept("too big");
    std::fs::write(dir.join("assets/textures/only.png"), b"changed").unwrap();

    std::fs::write(dir.join("maps/world.json"), "{ not a map").unwrap();
    assert!(pack(&dir, &Progress::default()).is_err());
    kept("not a map");

    // And one that works takes its place.
    std::fs::write(dir.join("maps/world.json"), MAP).unwrap();
    pack(&dir, &Progress::default()).unwrap();
    assert_eq!(
        PackageSession::open(&file)
            .unwrap()
            .read("assets/textures/only.png")
            .unwrap(),
        b"changed"
    );
    std::fs::remove_dir_all(dir).unwrap();
}

/// 1024 MB is the most a package holds, and nearly that goes through.
#[test]
fn up_to_1024_mb() {
    let dir = project("large");
    // (Nothing but noughts on the disk, so quick.)
    let mut walls = Vec::new();
    for i in 0..9 {
        let name = format!("large{i}.png");
        std::fs::File::create(dir.join("assets/textures").join(&name))
            .unwrap()
            .set_len(120 << 20)
            .unwrap();
        walls.push(format!(r#"{{"id": "b{i}", "name": "w{i}", "pos": [0, 0, 0], "size": [8, 8, 8], "textures": {{"top": "{name}"}}}}"#));
    }
    let map = |n: usize| {
        format!(
            r#"{{"version": 5, "brushes": [{}], "things": []}}"#,
            walls[..n].join(",")
        )
    };
    std::fs::write(dir.join("maps/world.json"), map(8)).unwrap();
    let done = pack(&dir, &Progress::default()).unwrap();
    assert_eq!((done.assets, done.warnings), (8, vec![]));
    let file = dir.join("world.fiopak");
    let s = PackageSession::open(&file).unwrap();
    asset_archive::set_package(&dir, Some(&file));
    assert!(asset_archive::is_own(&dir, "assets/textures/large7.png"));
    asset_archive::set_package(&dir, None);
    assert_eq!(
        s.read("assets/textures/large7.png").unwrap().len(),
        120 << 20
    );
    std::fs::write(dir.join("maps/world.json"), map(9)).unwrap();
    assert!(pack(&dir, &Progress::default())
        .unwrap_err()
        .contains("1024 MB is the most"));
    std::fs::remove_dir_all(dir).unwrap();
}

/// A generated world's way out makes another one when it is reached: nothing
/// for the exporter to follow, and what it is to be made of comes along.
#[test]
fn a_generated_worlds_next_is_made_not_looked_for() {
    use fio_app::procedural::{create_map, Params, Rules};
    let dir = project("generated");
    let p = Params {
        wall_tex: "only.png".into(),
        floor_tex: "only.png".into(),
        ..Default::default()
    };
    let map = create_map(&p, 7, Rules::Fixed, |_| true);
    let mut m = map.as_object().unwrap().clone();
    // The way out alone still names the texture.
    m.insert("brushes", Value::Array(Vec::new()));
    let way_out = |m: &Map| {
        let things = m.get("things").unwrap().as_array().unwrap().iter();
        things
            .filter_map(|t| t.get("properties"))
            .find(|p| p.get("generate_level").is_some_and(Value::truthy))
            .map(fio_json::dumps_compact)
    };
    assert!(way_out(&m).unwrap().contains("only.png"));
    std::fs::write(
        dir.join("maps/world.json"),
        fio_json::dumps_compact(&Value::Object(m.clone())),
    )
    .unwrap();
    let done = pack(&dir, &Progress::default()).unwrap();
    // (This project has none of Fio's own sprites.)
    let odd: Vec<_> = done
        .warnings
        .iter()
        .filter(|w| !w.contains("assets/sprites/"))
        .collect();
    assert_eq!((done.maps, odd.len()), (1, 0), "{odd:?}");
    let s = PackageSession::open(&dir.join("world.fiopak")).unwrap();
    assert_eq!(way_out(&s.load_map(&s.start_map).unwrap().0), way_out(&m));
    assert!(s.names.contains("assets/textures/only.png"));
    std::fs::remove_dir_all(dir).unwrap();
}

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Every Fio has the files it ships with: a package holds none of them, but
/// for one changed since, or one a map calls by another case.
#[test]
fn fios_own_files_stay_out() {
    let dir = project("stock");
    let stock = [
        "assets/textures/floor.jpg",
        "assets/textures/brick.jpg",
        "assets/textures/grass.jpg",
        "assets/sprites/health.png",
        "assets/sprites/gun1.png",
    ];
    let stock: Vec<&str> = stock
        .into_iter()
        .chain(["assets/sounds/pickup.wav"])
        .filter(|n| repo().join(n).is_file())
        .collect();
    let textures: Vec<&str> = fio_format::shipped::all()
        .keys()
        .copied()
        .filter(|n| {
            n.starts_with("assets/textures/") && n.matches('/').count() == 2 && n.ends_with(".jpg")
        })
        .collect();
    let mut textures: Vec<&str> = textures
        .into_iter()
        .filter(|n| repo().join(n).is_file())
        .collect();
    textures.sort();
    let [plain, changed, cased] = textures[..3] else {
        panic!()
    };
    for name in stock.iter().chain(&[plain, changed, cased]) {
        std::fs::create_dir_all(dir.join(name).parent().unwrap()).unwrap();
        std::fs::copy(repo().join(name), dir.join(name)).unwrap();
    }
    std::fs::write(dir.join(changed), b"mine now").unwrap();
    std::fs::write(dir.join("assets/sprites/gun1.png"), b"my gun").unwrap();
    std::fs::write(dir.join("assets/sprites/of another game.png"), b"private").unwrap();
    let file = |n: &str| n.rsplit('/').next().unwrap().to_string();
    let map = format!(
        r#"{{"version": 5, "brushes": [{{"id": "b", "name": "wall", "pos": [0, 0, 0], "size": [64, 64, 64], "textures": {{"top": "only.png", "north": "{}", "south": "{}", "east": "{}"}}}}],
            "things": [{{"type": "playerstart", "pos": [0, 40, 0], "properties": {{"name": "s", "id": "s"}}}}]}}"#,
        file(plain),
        file(changed),
        file(cased).to_uppercase()
    );
    std::fs::write(dir.join("maps/world.json"), map).unwrap();
    let done = pack(&dir, &Progress::default()).unwrap();
    let s = PackageSession::open(&dir.join("world.fiopak")).unwrap();
    let mut held: Vec<&str> = s
        .names
        .iter()
        .map(String::as_str)
        .filter(|n| n.starts_with("assets/"))
        .collect();
    held.sort();
    let mut want = vec![
        "assets/sprites/gun1.png",
        "assets/textures/only.png",
        changed,
        cased,
    ];
    want.sort();
    assert_eq!(held, want, "{:?}", done.warnings);
    assert!(done.shipped >= 2);
    // It says which of Fio's the world names, and knows when one is not here.
    let of_fio: Vec<&str> = s.shipped.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(of_fio, [plain]);
    let read = |n: &str| std::fs::read(repo().join(n)).ok();
    assert_eq!(s.unlike(read), []);
    assert_eq!(s.unlike(|_| None), [(plain.to_string(), true)]);
    assert_eq!(
        s.unlike(|_| Some(b"other".to_vec())),
        [(plain.to_string(), true)]
    );
    let mut later = s.clone();
    later.shipped = vec![("assets/textures/of_fio_9.jpg".into(), 7)];
    assert_eq!(
        later.unlike(read),
        [("assets/textures/of_fio_9.jpg".to_string(), false)]
    );
    std::fs::remove_dir_all(dir).unwrap();
}

/// Every shipped map, exported from a real Fio: nothing of Fio's in it, and
/// nothing said to be missing that was there.
#[test]
fn a_shipped_maps_package_is_only_its_worlds() {
    let root = repo().canonicalize().unwrap();
    let dir = std::env::temp_dir().join(format!("fio-stock-maps-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let maps = fio_format::pack_maps::files(&root.join("maps"));
    assert!(maps.len() > 30);
    let fonts = fio_sim::decal_text::other_fonts(&root);
    let hooks = Hooks {
        own_maps: &[],
        font_file: &|n| fio_sim::decal_text::font_file(n, &fonts),
    };
    for map in maps {
        let file = dir.join("map.fiopak");
        export(
            &root,
            &file,
            &Map::new(),
            &map,
            &hooks,
            &Progress::default(),
        )
        .unwrap();
        let s = PackageSession::open(&file).unwrap();
        let held: Vec<&String> = s
            .names
            .iter()
            .filter(|n| fio_format::shipped::all().contains_key(n.as_str()))
            .collect();
        assert!(held.is_empty(), "{map:?}: {held:?}");
        assert_eq!(s.unlike(|n| Assets::new(&root).bytes(n)), [], "{map:?}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

/// The font a GUI is drawn in goes with it, as a decal's does; one that is
/// not there is not spoken of.
#[test]
fn a_guis_own_font_is_packed() {
    let dir = project("gui-font");
    std::fs::create_dir_all(dir.join("assets/fonts")).unwrap();
    for f in ["terminal.ttf", "button.ttf", "unused.ttf"] {
        std::fs::write(dir.join("assets/fonts").join(f), f).unwrap();
    }
    let map = r#"{"version": 5, "brushes": [], "things": [{"type": "playerstart", "pos": [0, 40, 0], "properties": {"name": "s", "id": "s"}},
        {"type": "guiscreen", "pos": [0, 0, 0], "properties": {"name": "g", "id": "g", "font": "unused", "gui_layout": {"size": [64, 64],
            "terminal_font": "terminal", "elements": [{"type": "button", "name": "b", "font": "button"}, {"type": "text", "name": "t", "font": "gone"}]}}}]}"#;
    std::fs::write(dir.join("maps/world.json"), map).unwrap();
    let hooks = Hooks {
        own_maps: &[],
        font_file: &|n| format!("{}.ttf", n.and_then(Value::as_str).unwrap()),
    };
    let file = dir.join("world.fiopak");
    let done = export(
        &dir,
        &file,
        &Map::new(),
        &dir.join("maps/world.json"),
        &hooks,
        &Progress::default(),
    )
    .unwrap();
    assert!(
        !done.warnings.iter().any(|w| w.contains("fonts")),
        "{:?}",
        done.warnings
    );
    let s = PackageSession::open(&file).unwrap();
    let fonts: Vec<&String> = s
        .names
        .iter()
        .filter(|n| n.starts_with("assets/fonts/"))
        .collect();
    assert_eq!(
        fonts,
        ["assets/fonts/button.ttf", "assets/fonts/terminal.ttf"]
    );
    std::fs::remove_dir_all(dir).unwrap();
}

/// Nothing in a package says where on whose computer it was made.
#[test]
fn a_package_says_nothing_of_its_makers_folders() {
    let dir = project("ana lucia secret");
    let full =
        |n: &str| fio_json::dumps_compact(&Value::Str(dir.join(n).to_string_lossy().into_owned()));
    let away = std::env::temp_dir().join("secret pictures/me.png");
    let away = fio_json::dumps_compact(&Value::Str(away.to_string_lossy().into_owned()));
    std::fs::create_dir_all(dir.join("assets/models")).unwrap();
    std::fs::create_dir_all(dir.join("assets/sprites")).unwrap();
    std::fs::create_dir_all(dir.join("cutscenes")).unwrap();
    std::fs::write(dir.join("assets/sprites/mine.png"), b"mine").unwrap();
    std::fs::write(
        dir.join("assets/models/hut.obj"),
        b"mtllib hut.mtl\nv 0 0 0\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("assets/models/hut.mtl"),
        format!(
            "newmtl a\nmap_Kd {}\n",
            dir.join("assets/models/w.png").display()
        ),
    )
    .unwrap();
    std::fs::write(
        dir.join("cutscenes/c.json"),
        format!(
            r#"{{"version": 1, "actors": [], "events": [{{"type": "image", "image": {}}}]}}"#,
            full("assets/textures/only.png")
        ),
    )
    .unwrap();
    let map = format!(
        r#"{{"version": 5, "brushes": [{{"id": "b", "name": "wall", "pos": [0, 0, 0], "size": [64, 64, 64], "textures": {{"top": {}, "north": {away}}}}}],
            "things": [{{"type": "playerstart", "pos": [0, 40, 0], "properties": {{"name": "s", "id": "s"}}}},
                {{"type": "logiccamera", "pos": [0, 40, 0], "properties": {{"name": "c", "id": "c", "cutscene_file": "cutscenes/c.json"}}}},
                {{"type": "prop", "pos": [0, 0, 0], "properties": {{"name": "h", "id": "h", "model_path": "assets/models/hut.obj"}}}},
                {{"type": "prop", "pos": [0, 0, 0], "properties": {{"name": "p", "id": "p", "render_mode": "billboard", "sprite_path": {}}}}}]}}"#,
        full("assets/textures/only.png"),
        full("assets/sprites/mine.png"),
    );
    std::fs::write(dir.join("maps/world.json"), map).unwrap();
    pack(&dir, &Progress::default()).unwrap();
    let s = PackageSession::open(&dir.join("world.fiopak")).unwrap();
    for name in [
        "assets/sprites/mine.png",
        "assets/textures/only.png",
        "assets/models/hut.mtl",
        "cutscenes/c.json",
    ] {
        assert!(s.names.contains(name), "{name}: {:?}", s.names);
    }
    for name in &s.names {
        let data = s.read(name).unwrap();
        let text = String::from_utf8_lossy(&data);
        assert!(!text.contains("secret"), "{name}: {text}");
    }
    let map = String::from_utf8(s.read("maps/world.json").unwrap()).unwrap();
    for path in [
        "assets/textures/only.png",
        "me.png",
        "assets/sprites/mine.png",
    ] {
        assert!(map.contains(&format!("\"{path}\"")), "{path}: {map}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}
