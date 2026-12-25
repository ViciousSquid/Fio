//! Worlds nobody has seen, made up here with textures, models, sounds, fonts
//! and cutscenes of their own, packed in Fio A and played in Fio B: B lacks
//! those files, or has others under the same names. What B then has must be A's
//! to the last bit: the world, every picture, sound and model the game asks
//! for, and the game played, tick for tick.
//!
//! `FIO_TRANSFER_WORLDS=300` makes more of them; `FIO_TRANSFER_SEED=7` one.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};

use fio_app::asset_index::AssetIndex;
use fio_app::model_obj::ModelVertex;
use fio_editor::Editor;
use fio_entities::EntityContext;
use fio_format::package_export::{export, Hooks, Progress};
use fio_format::package_session::PackageSession;
use fio_format::{asset_archive, package_assets, user_files};
use fio_json::{Map, Value};
use fio_sim::assets::Assets;
use fio_sim::input::TickInput;
use fio_sim::session::PlaySession;
use fio_sim::terrain::{edit, sculpt, stamps};

const TICKS: u64 = 150;

// -- chance ---------------------------------------------------------------------

#[derive(Clone)]
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
    fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }
    fn real(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
    fn pick<'a, T>(&mut self, of: &'a [T]) -> &'a T {
        &of[self.below(of.len())]
    }
    fn uuid(&mut self) -> String {
        let (a, b) = (self.next(), self.next());
        format!(
            "{:08x}-{:04x}-4{:03x}-a{:03x}-{:012x}",
            a >> 32,
            a >> 16 & 0xffff,
            a & 0xfff,
            b >> 48 & 0xfff,
            b & 0xffff_ffff_ffff
        )
    }
}

// -- files of its own -----------------------------------------------------------

const STEMS: [&str; 14] = [
    "brick wall",
    "Wände",
    "café (old)",
    "100% wool",
    "a&b",
    "壁紙",
    "UPPER.Case",
    "dot.ted.name",
    "it's",
    "#1 floor",
    "semi;colon",
    "plus+plus",
    "_lead",
    "ñandú [x]",
];
const FOLDERS: [&str; 5] = ["", "walls/", "deep/er/est/", "Ünï cödé/", "With Space/"];

/// A picture nobody else has, as `ext` keeps it.
fn picture(ext: &str, seed: u64) -> Vec<u8> {
    let mut r = Rng(seed);
    let (w, h) = (4 + r.below(3) as u32 * 4, 4 + r.below(3) as u32 * 4);
    let mut frame = || {
        image::RgbaImage::from_fn(w, h, |_, _| {
            image::Rgba([r.next() as u8, r.next() as u8, r.next() as u8, 255])
        })
    };
    let mut out = std::io::Cursor::new(Vec::new());
    if ext == "gif" {
        let mut g = image::codecs::gif::GifEncoder::new(&mut out);
        for _ in 0..3 {
            g.encode_frame(image::Frame::from_parts(
                frame(),
                0,
                0,
                image::Delay::from_numer_denom_ms(100, 1),
            ))
            .unwrap();
        }
        drop(g);
        return out.into_inner();
    }
    let img = frame();
    if ext == "ppm" {
        let mut raw = format!("P6\n{w} {h}\n255\n").into_bytes();
        raw.extend(img.pixels().flat_map(|p| [p[0], p[1], p[2]]));
        return raw;
    }
    let rgb = image::DynamicImage::ImageRgba8(img).to_rgb8();
    rgb.write_to(&mut out, image::ImageFormat::from_extension(ext).unwrap())
        .unwrap();
    out.into_inner()
}

fn sound(seed: u64) -> Vec<u8> {
    let mut r = Rng(seed);
    let samples: Vec<u8> = (0..200 + r.below(400))
        .flat_map(|_| (r.next() as i16).to_le_bytes())
        .collect();
    let mut w = b"RIFF".to_vec();
    w.extend((36 + samples.len() as u32).to_le_bytes());
    w.extend(b"WAVEfmt ");
    w.extend(16u32.to_le_bytes());
    w.extend([1, 0, 1, 0]);
    w.extend(22050u32.to_le_bytes());
    w.extend(44100u32.to_le_bytes());
    w.extend([2, 0, 16, 0]);
    w.extend(b"data");
    w.extend((samples.len() as u32).to_le_bytes());
    w.extend(samples);
    w
}

/// A pyramid with a material and picture of its own; files by path.
fn obj(dir: &str, stem: &str, seed: u64) -> Vec<(String, Vec<u8>)> {
    let mut r = Rng(seed);
    let mut v = |s: f64| r.real(s * 0.5, s);
    let (a, h) = (v(20.0), v(40.0));
    let text = format!(
        "mtllib {stem}.mtl\nv -{a} 0 -{a}\nv {a} 0 -{a}\nv {a} 0 {a}\nv -{a} 0 {a}\nv 0 {h} 0\nvt 0 0\nvt 1 0\nvt 0.5 1\nusemtl skin\nf 1/1 2/2 5/3\nf 2/1 3/2 5/3\nf 3/1 4/2 5/3\nf 4/1 1/2 5/3\nf 1/1 3/2 2/3\n"
    );
    let mtl = format!(
        "newmtl skin\nKd 0.8 0.7 {}\nmap_Kd -s 1 1 1 maps/{stem} skin.png\n",
        v(1.0)
    );
    vec![
        (format!("{dir}{stem}.obj"), text.into_bytes()),
        (format!("{dir}{stem}.mtl"), mtl.into_bytes()),
        (
            format!("{dir}maps/{stem} skin.png"),
            picture("png", seed ^ 5),
        ),
        (
            format!("{dir}maps/{stem} skin_n.png"),
            picture("png", seed ^ 6),
        ),
    ]
}

/// A triangle whose buffer and picture lie beside it, named as a URI is.
fn gltf(dir: &str, stem: &str, seed: u64) -> Vec<(String, Vec<u8>)> {
    let mut r = Rng(seed);
    let quote = |s: &str| {
        s.bytes()
            .map(|b| {
                if b.is_ascii_alphanumeric() || b == b'.' {
                    (b as char).to_string()
                } else {
                    format!("%{b:02X}")
                }
            })
            .collect::<String>()
    };
    let mut bin = Vec::new();
    for p in [
        [0.0, 0.0, 0.0],
        [r.real(5.0, 30.0), 0.0, 0.0],
        [0.0, r.real(5.0, 30.0), 0.0],
    ] {
        p.iter()
            .for_each(|c: &f64| bin.extend((*c as f32).to_le_bytes()));
    }
    for p in [[0.0f32, 0.0], [1.0, 0.0], [0.0, 1.0]] {
        p.iter().for_each(|c| bin.extend(c.to_le_bytes()));
    }
    let (b, p) = (format!("{stem} data.bin"), format!("{stem} coat.png"));
    let text = format!(
        r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0]}}],"nodes":[{{"mesh":0}}],"meshes":[{{"primitives":[{{"attributes":{{"POSITION":0,"TEXCOORD_0":1}},"material":0}}]}}],
"materials":[{{"pbrMetallicRoughness":{{"baseColorTexture":{{"index":0}}}}}}],"textures":[{{"source":0}}],"images":[{{"uri":"{}"}}],"buffers":[{{"uri":"{}","byteLength":60}}],
"bufferViews":[{{"buffer":0,"byteOffset":0,"byteLength":36}},{{"buffer":0,"byteOffset":36,"byteLength":24}}],
"accessors":[{{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"}},{{"bufferView":1,"componentType":5126,"count":3,"type":"VEC2"}}]}}"#,
        quote(&p),
        quote(&b)
    );
    vec![
        (format!("{dir}{stem}.gltf"), text.into_bytes()),
        (format!("{dir}{b}"), bin),
        (format!("{dir}{p}"), picture("png", seed ^ 9)),
    ]
}

/// What a world may use, by project path.
#[derive(Default)]
struct Library {
    files: BTreeMap<String, Vec<u8>>,
    textures: Vec<String>,
    decals: Vec<String>,
    sprites: Vec<String>,
    models: Vec<String>,
    sounds: Vec<String>,
    skies: Vec<String>,
}

fn library(r: &mut Rng, seed: u64, other: u64) -> Library {
    let mut l = Library::default();
    // `other`: the same names with other things in them.
    let salt = |n: usize| (seed * 1000 + n as u64) ^ (other << 40);
    let mut k = 0;
    let mut name = |r: &mut Rng| {
        k += 1;
        format!("{} {seed}-{k}", r.pick(&STEMS))
    };
    for i in 0..12 {
        let ext = ["png", "jpg", "bmp", "tga", "webp", "gif", "ppm", "PNG"][i % 8];
        let (stem, dir) = (name(r), r.pick(&FOLDERS).to_string());
        let path = format!("assets/textures/{dir}{stem}.{ext}");
        l.files
            .insert(path.clone(), picture(&ext.to_lowercase(), salt(i)));
        if i % 3 == 0 {
            l.files.insert(
                format!("assets/textures/{dir}{stem}_n.png"),
                picture("png", salt(100 + i)),
            );
            l.files.insert(
                format!("assets/textures/{dir}{stem}_m.webp"),
                picture("webp", salt(200 + i)),
            );
            l.files.insert(
                format!("assets/textures/{dir}{stem}.mat.json"),
                format!("{{\"roughness\": 0.{}}}", 1 + salt(i) % 8).into_bytes(),
            );
        }
        l.textures.push(path);
    }
    for i in 0..3 {
        let path = format!("assets/textures/decals/{}.png", name(r));
        l.files.insert(path.clone(), picture("png", salt(300 + i)));
        l.decals.push(path);
        let path = format!("assets/sprites/{}{}.png", r.pick(&FOLDERS), name(r));
        l.files.insert(path.clone(), picture("png", salt(320 + i)));
        l.sprites.push(path);
        let path = format!("assets/backgrounds/{}.jpg", name(r));
        l.files.insert(path.clone(), picture("jpg", salt(340 + i)));
        l.skies.push(path);
        let path = format!("assets/sounds/{}.wav", name(r));
        l.files.insert(path.clone(), sound(salt(360 + i)));
        l.sounds.push(path);
        let dir = format!("assets/models/{}", r.pick(&FOLDERS));
        let stem = name(r);
        let made = if i == 1 {
            gltf(&dir, &stem, salt(380 + i))
        } else {
            obj(&dir, &stem, salt(380 + i))
        };
        l.models.push(made[0].0.clone());
        l.files.extend(made);
    }
    l
}

// -- a world of them --------------------------------------------------------------

/// Every file `v` names becomes one of the library's, written the same way.
fn refile(v: &mut Value, key: &str, r: &mut Rng, l: &Library) {
    match v {
        Value::Object(m) => {
            let decal = m.get("type").and_then(Value::as_str) == Some("decal") || key == "decal";
            let keys: Vec<String> = m.keys().map(|k| k.to_string()).collect();
            for k in keys {
                let mut held = m.get(&k).unwrap().clone();
                let to = if k == "properties" && decal {
                    "decal"
                } else {
                    &k
                };
                if key == "decal" && k == "texture" {
                    held = Value::Str(r.pick(&l.decals).rsplit('/').next().unwrap().into());
                } else {
                    refile(&mut held, to, r, l);
                }
                m.insert(k, held);
            }
        }
        Value::Array(a) => a.iter_mut().for_each(|v| refile(v, key, r, l)),
        Value::Str(s) => {
            let suffix = asset_archive::suffix(s);
            let below = |p: &str, folder: &str| p.strip_prefix(folder).unwrap().to_string();
            let new = match suffix.as_str() {
                ".obj" | ".glb" | ".gltf" => r.pick(&l.models).clone(),
                ".wav" | ".mp3" | ".ogg" => {
                    let p = r.pick(&l.sounds);
                    if s.starts_with("assets/") {
                        p.clone()
                    } else {
                        below(p, "assets/sounds/")
                    }
                }
                ".png" | ".jpg" | ".jpeg" | ".webp" | ".gif" | ".bmp" | ".tga" => match key {
                    "sky_image" => r.pick(&l.skies).clone(),
                    _ if s.contains("sprites/") => r.pick(&l.sprites).clone(),
                    _ if s.contains("tools/") => return,
                    _ => below(r.pick(&l.textures), "assets/textures/"),
                },
                _ => return,
            };
            *s = new.as_str().into();
        }
        _ => {}
    }
}

/// Other numbers and switches than the class's own.
fn shake(m: &mut Map, r: &mut Rng) {
    let keys: Vec<String> = m.keys().map(|k| k.to_string()).collect();
    for k in keys
        .iter()
        .filter(|k| !matches!(k.as_str(), "id" | "name" | "type" | "pos" | "tint"))
    {
        match m.get_mut(k) {
            Some(Value::Bool(b)) if r.chance(30) => *b = !*b,
            Some(Value::Float(f)) if r.chance(50) => *f *= r.real(0.5, 1.5),
            Some(Value::Int(i)) if r.chance(30) => *i += r.below(3) as i64,
            _ => {}
        }
    }
}

fn id_of(rec: &Map) -> Option<String> {
    let held = |m: &Map| m.get("id").and_then(Value::as_str).map(str::to_string);
    held(rec).or_else(|| {
        rec.get("properties")
            .and_then(Value::as_object)
            .and_then(held)
    })
}

fn kind_of(rec: &Map) -> String {
    let props = rec.get("properties").and_then(Value::as_object);
    let t = rec
        .get("type")
        .or_else(|| props.and_then(|p| p.get("type")))
        .and_then(Value::as_str);
    t.unwrap_or(if rec.contains_key("size") {
        "brush"
    } else {
        ""
    })
    .to_string()
}

/// Records of the shipped maps, of every kind, to take apart.
struct Parts {
    brushes: Vec<Map>,
    things: Vec<Map>,
}

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn parts() -> Parts {
    let mut p = Parts {
        brushes: Vec::new(),
        things: Vec::new(),
    };
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    let names = fio_format::pack_maps::files(&repo().join("maps"));
    for path in names {
        let ed = Editor::open(
            path.to_str().unwrap(),
            fio_editor::default_registry(None),
            EntityContext::deterministic(),
        )
        .unwrap();
        let level = ed.level_data();
        for (key, out) in [("brushes", &mut p.brushes), ("things", &mut p.things)] {
            for rec in level
                .get(key)
                .unwrap()
                .as_array()
                .unwrap()
                .iter()
                .filter_map(Value::as_object)
            {
                // As many of each shape of record, not of plain walls.
                let shape = format!("{} {:?}", kind_of(rec), rec.keys().collect::<BTreeSet<_>>());
                let n = seen.entry(shape).or_default();
                *n += 1;
                if *n <= 4 {
                    out.push(rec.clone());
                }
            }
        }
    }
    p
}

fn terrain(r: &mut Rng, l: &Library) -> Map {
    let mut rec = edit::new_terrain(&r.uuid());
    let looks = &edit::presets().looks;
    edit::apply_look(&mut rec, &r.pick(looks).key.clone());
    edit::set_mesh_scale(&mut rec, r.real(0.5, 2.0));
    rec.insert("seed", Value::Int(r.below(100_000) as i64));
    rec.insert("offset_y", Value::Float(r.real(-300.0, -100.0)));
    let mut cells = sculpt::Cells::new();
    for _ in 0..4 {
        let tool = [
            sculpt::Tool::Raise,
            sculpt::Tool::Lower,
            sculpt::Tool::Smooth,
            sculpt::Tool::Flatten,
        ][r.below(4)];
        let at = [r.real(-200.0, 200.0), r.real(-200.0, 200.0)];
        let reached = sculpt::dab(
            &mut cells,
            4.0,
            tool,
            at,
            r.real(30.0, 120.0),
            r.real(1.0, 25.0),
        );
        sculpt::write(&mut rec, &cells, 4.0, &sculpt::tiles_of(reached).collect());
    }
    let t = fio_sim::terrain::Terrain::from_dict(&rec).unwrap();
    let mut images = stamps::Images::default();
    for _ in 0..2 {
        let path = r.pick(&l.textures);
        let texture = path.strip_prefix("assets/textures/").unwrap();
        let img = image::load_from_memory(&l.files[path])
            .unwrap_or_else(|_| image::DynamicImage::new_rgba8(4, 4))
            .to_rgba8();
        images.insert(
            texture.to_string(),
            Some(std::sync::Arc::new(stamps::Image {
                w: img.width() as usize,
                h: img.height() as usize,
                rgba: img.into_raw(),
            })),
        );
        let s = stamps::Stamp::new(
            r.uuid(),
            texture,
            [r.real(-150.0, 150.0), r.real(-150.0, 150.0)],
            r.real(20.0, 90.0),
            0.3,
            0.8,
        )
        .unwrap();
        let mut p = stamps::PaintEdit::open(&rec, &t, None, &mut || unreachable!());
        p.add(&rec, s, &images);
        p.write(&mut rec);
    }
    rec
}

/// One world: `maps` are the names of those it may lead to.
fn world(r: &mut Rng, l: &Library, parts: &Parts, maps: &[String], ed: &mut Editor) -> Value {
    let (mut brushes, mut things): (Vec<Map>, Vec<Map>) = (Vec::new(), Vec::new());
    let mut seen = HashSet::new();
    let mut take = |mut rec: Map, r: &mut Rng| -> Option<Map> {
        let mut v = Value::Object(std::mem::take(&mut rec));
        refile(&mut v, "", r, l);
        let Value::Object(rec) = v else { return None };
        id_of(&rec).is_none_or(|i| seen.insert(i)).then_some(rec)
    };
    let floor = fio_json::parse(&format!(
        r#"{{"id": "{}", "name": "floor", "pos": [0.0, -16.0, 0.0], "size": [2048.0, 32.0, 2048.0], "textures": {{"top": "x.png"}}}}"#,
        r.uuid()
    ));
    brushes.extend(take(floor.unwrap().as_object().unwrap().clone(), r));
    for _ in 0..40 {
        let mut rec = r.pick(&parts.brushes).clone();
        shake(&mut rec, r);
        brushes.extend(take(rec, r));
    }
    // One of everything there is, and pieces of other maps.
    for class in ed.registry.entity_types().to_vec() {
        let at = Value::Array(
            (0..3)
                .map(|k| {
                    Value::Float(if k == 1 {
                        r.real(20.0, 200.0)
                    } else {
                        r.real(-900.0, 900.0)
                    })
                })
                .collect(),
        );
        let Ok(mut rec) = ed.new_thing_record(&class, &at) else {
            continue;
        };
        if class.eq_ignore_ascii_case("bigworldsettings") && !r.chance(20) {
            continue;
        }
        let id = r.uuid();
        if let Some(p) = rec.get_mut("properties").and_then(Value::as_object_mut) {
            shake(p, r);
            p.insert("id", Value::Str(id));
            p.insert("name", Value::Str(format!("{class} {}", r.below(1000))));
            if p.contains_key("model_path") {
                p.insert("model_path", Value::Str(r.pick(&l.models).clone()));
            }
            if p.contains_key("sound_file") {
                p.insert(
                    "sound_file",
                    Value::Str(r.pick(&l.sounds).rsplit('/').next().unwrap().into()),
                );
            }
            if p.contains_key("target_map") {
                p.insert("target_map", Value::Str(r.pick(maps).clone()));
            }
            if class.eq_ignore_ascii_case("logiccommand") {
                p.insert(
                    "command",
                    Value::Str(format!(
                        "god; map {}",
                        r.pick(maps).trim_end_matches(".json")
                    )),
                );
            }
            if class.eq_ignore_ascii_case("logiccamera") {
                p.insert(
                    "cutscene_file",
                    Value::Str("cutscenes/film one.json".into()),
                );
            }
            if class.eq_ignore_ascii_case("decal") {
                p.insert("text", Value::Str("Grüße\n12".into()));
                p.insert("font", Value::Str("VT323".into()));
                p.insert("texture", Value::Str("x.png".into()));
            }
        }
        things.extend(take(rec, r));
    }
    for _ in 0..25 {
        let mut rec = r.pick(&parts.things).clone();
        if matches!(
            kind_of(&rec).as_str(),
            "bigworldsettings" | "levelchanger" | "logic_camera" | "logic_command"
        ) {
            continue;
        }
        if let Some(p) = rec.get_mut("properties").and_then(Value::as_object_mut) {
            shake(p, r);
        }
        things.extend(take(rec, r));
    }
    // Wires between any of them.
    let io = fio_logic::registry::IoRegistry::with_defaults();
    let ends: Vec<(String, String, String)> = brushes
        .iter()
        .chain(&things)
        .filter_map(|m| {
            let p = m.get("properties").and_then(Value::as_object).unwrap_or(m);
            Some((
                id_of(m)?,
                p.get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                kind_of(m),
            ))
        })
        .collect();
    let wires = |kind: &str, r: &mut Rng| {
        let outs = io.get_output_names(&fio_logic::registry::io_type(kind));
        let mut list: Vec<Value> = Vec::new();
        for _ in 0..r.below(4) {
            let (id, name, to) = r.pick(&ends);
            let ins = io.get_input_names(&fio_logic::registry::io_type(to));
            if outs.is_empty() || ins.is_empty() {
                continue;
            }
            let (mut input, mut value) = (r.pick(&ins).clone(), String::new());
            if r.chance(25) {
                let texture = r
                    .pick(&l.textures)
                    .strip_prefix("assets/textures/")
                    .unwrap();
                let map = r.pick(maps).trim_end_matches(".json").to_string();
                (input, value) = r
                    .pick(&[
                        ("ShowGuiImage".to_string(), texture.to_string()),
                        ("ChangeLevel".into(), map),
                    ])
                    .clone();
            }
            let wire = format!(
                r#"{{"id": "{}", "output": "{}", "target": "", "target_id": "{id}", "input": "{input}", "parameter": "", "delay": {:.3}}}"#,
                r.uuid(),
                r.pick(&outs),
                r.real(0.0, 2.0)
            );
            let mut wire = fio_json::parse(&wire).unwrap();
            let m = wire.as_object_mut().unwrap();
            m.insert("target", Value::Str(name.clone()));
            m.insert("parameter", Value::Str(value));
            list.push(wire);
        }
        Value::Array(list)
    };
    for m in brushes.iter_mut().chain(&mut things) {
        let kind = kind_of(m);
        if r.chance(60) {
            m.insert("io_connections", wires(&kind, r));
        }
    }
    let mut level = Map::new();
    level.insert("version", Value::Int(fio_format::level::MAP_VERSION));
    level.insert("created", Value::Str("2026-01-01T00:00:00".into()));
    level.insert(
        "brushes",
        Value::Array(brushes.into_iter().map(Value::Object).collect()),
    );
    level.insert(
        "things",
        Value::Array(things.into_iter().map(Value::Object).collect()),
    );
    if r.chance(60) {
        level.insert("terrain_data", Value::Object(terrain(r, l)));
    }
    // What this Fio knows nothing of comes along too.
    level.insert(
        "someone_elses",
        fio_json::parse(r#"{"π": [1.5, null, "é"], "n": 1e-7}"#).unwrap(),
    );
    Value::Object(level)
}

// -- the comparison -----------------------------------------------------------------

fn write(root: &Path, files: &BTreeMap<String, Vec<u8>>) {
    for (name, data) in files {
        let full = root.join(name);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(full, data).unwrap();
    }
}

/// Where two documents first differ.
fn differ(a: &Value, b: &Value, at: &str) -> Option<String> {
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            let odd = x
                .keys()
                .chain(y.keys())
                .find(|k| x.contains_key(k) != y.contains_key(k));
            odd.map(|k| format!("{at}.{k} is in one only")).or_else(|| {
                x.iter()
                    .find_map(|(k, v)| differ(v, y.get(k)?, &format!("{at}.{k}")))
            })
        }
        (Value::Array(x), Value::Array(y)) if x.len() == y.len() => x
            .iter()
            .zip(y)
            .enumerate()
            .find_map(|(i, (v, w))| differ(v, w, &format!("{at}[{i}]"))),
        _ => {
            let (a, b) = (fio_json::dumps_compact(a), fio_json::dumps_compact(b));
            (a != b).then(|| format!("{at}: {a:.160} became {b:.160}"))
        }
    }
}

/// As the app reads a map (`loading::read_map`).
fn open(mut level: Map, root: &Path) -> Editor {
    let ids = fio_editor::ids::mend(&mut level);
    let mut ed = Editor::load_doc_owned(
        Value::Object(level),
        fio_editor::default_registry(Some(root)),
        EntityContext::deterministic(),
        || "now".into(),
    )
    .unwrap();
    ed.take_mended(Some(ids));
    ed
}

/// `placed`: the ids the map gave out. What appears in play (a dropped
/// weapon, a spawned monster) is given a new one, in any Fio.
fn state(ed: &Editor, s: &PlaySession, placed: &HashSet<String>) -> Value {
    let mut level = ed.world.to_level();
    let things = level
        .as_object_mut()
        .and_then(|l| l.get_mut("things"))
        .and_then(Value::as_array_mut);
    for p in things
        .into_iter()
        .flatten()
        .filter_map(|t| t.as_object_mut()?.get_mut("properties")?.as_object_mut())
    {
        if p.get("id")
            .and_then(Value::as_str)
            .is_some_and(|i| !placed.contains(i))
        {
            p.insert("id", Value::Str("made in play".into()));
        }
    }
    let p = &s.players.body;
    let mut all = Map::new();
    all.insert(
        "player",
        Value::Array(
            [
                p.pos.x as f64,
                p.pos.y as f64,
                p.pos.z as f64,
                p.angle,
                s.player_health(),
            ]
            .map(Value::Float)
            .to_vec(),
        ),
    );
    all.insert(
        "places",
        Value::Array(
            ed.world
                .things
                .pos
                .iter()
                .flat_map(|p| [p.x, p.y, p.z])
                .map(Value::Float)
                .collect(),
        ),
    );
    all.insert("level", level);
    Value::Object(all)
}

/// The world played by hands of chance `r`: how it stands every so often.
fn run(ed: &mut Editor, root: &Path, mut r: Rng) -> Result<Vec<Value>, String> {
    let mut s = PlaySession::start_in(&mut ed.world, root).ok_or("Play did not start")?;
    let io = fio_logic::registry::IoRegistry::with_defaults();
    let things = &ed.world.things;
    let name = |i: usize| {
        things.props[i]
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    let names: Vec<(String, String)> = (0..things.len())
        .map(|i| (things.kind[i].to_string(), name(i)))
        .collect();
    let start = ed.world.to_level();
    let placed = start
        .get("things")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|t| id_of(t.as_object()?))
        .collect();
    let mut out = Vec::new();
    for t in 1..=TICKS {
        let mut input = TickInput::trace_play(t);
        input.shoot |= t % 7 == 0;
        input.use_key |= t % 11 == 0;
        if t % 5 == 0 {
            let (kind, name) = r.pick(&names).clone();
            let ins = io.get_input_names(&fio_logic::registry::io_type(&kind));
            if !ins.is_empty() {
                s.fire_input(&mut ed.world, &name, r.pick(&ins), "");
            }
        }
        s.step(&mut ed.world, &input);
        s.step_monster_ai(&mut ed.world);
        if t % 15 == 0 {
            out.push(state(ed, &s, &placed));
        }
    }
    Ok(out)
}

/// The two worlds played by the same hands: where they first differ.
fn play(here: &mut Editor, there: &mut Editor, roots: [&Path; 2], r: &mut Rng) -> Option<String> {
    let hands = Rng(r.next());
    let (p, q) = match (
        run(here, roots[0], hands.clone()),
        run(there, roots[1], hands),
    ) {
        (Ok(p), Ok(q)) => (p, q),
        (p, q) => return p.err().or(q.err()),
    };
    p.iter()
        .zip(&q)
        .enumerate()
        .find_map(|(i, (a, b))| Some(format!("tick {}: {}", (i + 1) * 15, differ(a, b, "")?)))
}

/// All a package is where it is played: its files as they are read, its
/// models, its worlds and how they play.
fn record(file: &Path, root: &Path) -> Result<Value, String> {
    let session = PackageSession::open(file)?;
    asset_archive::set_package(root, Some(&session.path));
    let result = (|| {
        let mut out = Map::new();
        let mut assets = Assets::new(root);
        let sum = |data: &[u8]| Value::Int(fio_format::crc32::crc32(data) as i64);
        for n in session.names.iter().collect::<BTreeSet<_>>() {
            if n.starts_with("assets/") {
                out.insert(
                    n.as_str(),
                    sum(&assets.bytes(n).ok_or_else(|| format!("{n} is not found"))?),
                );
            }
            if [".obj", ".gltf"].contains(&asset_archive::suffix(n).as_str()) {
                let model = fio_app::models::load_now(&mut assets, root, n)
                    .ok_or_else(|| format!("{n} does not load"))?;
                out.insert(
                    format!("model {n}"),
                    sum(format!("{:?} {:?}", model.vertices, model.groups).as_bytes()),
                );
            }
            if n.starts_with("maps/") && n.ends_with(".json") {
                let mut ed = open(session.load_map(n)?.0, root);
                out.insert(format!("world {n}"), ed.world.to_level());
                out.insert(
                    format!("played {n}"),
                    Value::Array(run(&mut ed, root, Rng(77))?),
                );
            }
        }
        Ok(Value::Object(out))
    })();
    asset_archive::set_package(root, None);
    result
}

type Seen = (
    Vec<Option<Vec<u8>>>,
    Vec<Option<(Vec<ModelVertex>, String)>>,
    Vec<Option<std::sync::Arc<fio_audio::decode::Pcm>>>,
    Vec<String>,
);

/// What the game gets for each of the world's files, decoded.
fn see(root: &Path, l: &Library) -> Seen {
    let mut assets = Assets::new(root);
    let bytes = l.files.keys().map(|f| assets.bytes(f)).collect();
    let models = l
        .models
        .iter()
        .map(|m| {
            fio_app::models::load_now(&mut assets, root, m)
                .map(|m| (m.vertices, format!("{:?}", m.groups)))
        })
        .collect();
    let mut sounds = fio_audio::library::Library::new(root);
    let mut packs = Assets::new(root);
    sounds.set_user_packs(Box::new(move |rel| packs.bytes(rel)));
    let heard = l
        .sounds
        .iter()
        .map(|s| sounds.get(s.rsplit('/').next().unwrap()))
        .collect();
    let mut fonts = fio_sim::decal_text::font_names_cached(root);
    fonts.retain(|f| f == "VT323");
    (bytes, models, heard, fonts)
}

fn missing(
    ed: &Editor,
    root: &Path,
    package: Option<&PackageSession>,
    maps: &HashSet<String>,
) -> Vec<String> {
    let found =
        fio_app::missing_scan::wants(&ed.world).look(&AssetIndex::scan(root), package, maps);
    let mut out: Vec<String> = found
        .into_iter()
        .map(|(path, kind, _)| format!("{kind} {path}"))
        .collect();
    out.sort();
    out
}

fn transfer(seed: u64, parts: &Parts, dir: &Path) -> Result<usize, String> {
    let r = &mut Rng(seed ^ 0xF10);
    let (a, user, b) = (dir.join("a"), dir.join("a-user"), dir.join("b"));
    let l = library(&mut Rng(seed), seed, 0);
    // What Fio B has under those names is not the same; some it has not.
    let theirs = library(&mut Rng(seed), seed, 1);
    assert!(l.files.keys().eq(theirs.files.keys()));
    // Half of A's own files were imported by a built Fio, into the user's folder.
    let (mut inside, mut outside, mut at_b) = (BTreeMap::new(), BTreeMap::new(), BTreeMap::new());
    for (name, data) in &l.files {
        let folder = name.rsplit_once('/').unwrap().0.len() % 2 == 0;
        if folder { &mut outside } else { &mut inside }.insert(name.clone(), data.clone());
        match r.below(3) {
            0 => {}
            1 => drop(at_b.insert(name.clone(), theirs.files[name].clone())),
            _ => drop(at_b.insert(
                name.to_uppercase().replacen("ASSETS/", "assets/", 1),
                theirs.files[name].clone(),
            )),
        }
    }
    let font = std::fs::read(repo().join("assets/fonts/VT323-Regular.ttf")).unwrap();
    inside.insert("assets/fonts/Meine Schrift/té.ttf".into(), font);
    let film = format!(
        r#"{{"camera": [], "actors": [{{"definition": {{"type": "prop", "model_path": {}}}}}], "events": [{{"type": "image", "image": {}, "time": 0}}]}}"#,
        fio_json::dumps_compact(&Value::Str(l.models[0].clone())),
        fio_json::dumps_compact(&Value::Str(l.textures[1].clone()))
    );
    outside.insert("cutscenes/film one.json".into(), film.clone().into_bytes());
    at_b.insert(
        "cutscenes/film one.json".into(),
        br#"{"camera": [], "events": []}"#.to_vec(),
    );
    let maps: Vec<String> = ["Der Anfang.json", "höhle (2).json", "the end.json"]
        .map(String::from)
        .to_vec();
    let mut maker = Editor::new_map(
        fio_editor::default_registry(None),
        EntityContext::deterministic(),
    )
    .unwrap();
    for m in &maps {
        let level = if *m == maps[2] && r.chance(50) {
            // One the level generator made, of A's own textures.
            let mut texture = || {
                r.pick(&l.textures)
                    .strip_prefix("assets/textures/")
                    .unwrap()
                    .to_string()
            };
            let p = fio_app::procedural::Params {
                wall_tex: texture(),
                floor_tex: texture(),
                ..Default::default()
            };
            fio_app::procedural::create_map(
                &p,
                seed as i64,
                fio_app::procedural::Rules::Fixed,
                |_| true,
            )
        } else {
            world(r, &l, parts, &maps, &mut maker)
        };
        let ed = open(level.as_object().unwrap().clone(), &a);
        let (text, paint) = ed.map_text(r.chance(50)).unwrap();
        let file = a.join("maps").join(m);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        fio_format::fileio::commit_map_texts(&file, &text, paint.as_ref()).unwrap();
        at_b.insert(
            format!("maps/{m}"),
            br#"{"version": 5, "brushes": [], "things": []}"#.to_vec(),
        );
    }
    write(&a, &inside);
    write(&user, &outside);
    write(&b, &at_b);
    user_files::set(&a, Some(user.clone()));

    let fonts = fio_sim::decal_text::other_fonts(&a);
    let hooks = Hooks {
        own_maps: &[],
        font_file: &|n| fio_sim::decal_text::font_file(n, &fonts),
    };
    let file = dir.join("The world — Ω.fiopak");
    let done = export(
        &a,
        &file,
        &Map::new(),
        &a.join("maps").join(&maps[0]),
        &hooks,
        &Progress::default(),
    )?;
    if seed % 3 == 0 {
        // As from a Mac whose disk keeps each accent as a character of its own.
        use unicode_normalization::UnicodeNormalization;
        let mut zip =
            fio_format::zip::ZipArchive::from_bytes(std::fs::read(&file).unwrap()).unwrap();
        let mut out = fio_format::zip::ZipWriter::new(Vec::new());
        for e in zip.entries().to_vec() {
            out.add(
                &e.name.nfd().collect::<String>(),
                &zip.read_entry(&e).unwrap(),
                fio_format::zip::STORED,
            )
            .unwrap();
        }
        std::fs::write(&file, out.finish().unwrap()).unwrap();
    }
    let session = PackageSession::open(&file)?;
    let has = |name: &str| session.member(name).is_some();

    let know: HashSet<String> = maps.iter().map(|m| format!("maps/{m}")).collect();
    let mut here: Vec<Editor> = Vec::new();
    for m in &maps {
        let path = a.join("maps").join(m);
        here.push(
            Editor::open(
                path.to_str().unwrap(),
                fio_editor::default_registry(Some(&a)),
                EntityContext::deterministic(),
            )
            .unwrap(),
        );
    }
    let wanted: Vec<Vec<String>> = here.iter().map(|ed| missing(ed, &a, None, &know)).collect();
    let films = fio_sim::cutscene::load_cutscene_file(&a, "cutscenes/film one.json")
        .map(|c| format!("{c:?}"));
    // The exporter may only complain of what A has not either.
    for w in &done.warnings {
        let name = w.rsplit(": ").next().unwrap();
        if l.files.keys().any(|f| f.ends_with(name))
            || maps.iter().any(|m| name.contains(m.as_str()))
        {
            return Err(format!("it warned: {w}"));
        }
    }
    let ours = see(&a, &l);
    if ours.0.iter().any(Option::is_none)
        || ours.1.iter().any(Option::is_none)
        || ours.2.iter().any(Option::is_none)
        || ours.3.is_empty()
    {
        return Err("Fio A cannot read its own files".into());
    }

    asset_archive::set_package(&b, Some(&session.path));
    let result = (|| {
        let theirs = see(&b, &l);
        // A file no map names stays behind: the world is no worse for it.
        for (i, name) in l.files.keys().enumerate() {
            if has(name) && theirs.0[i] != ours.0[i] {
                return Err(format!("{name} is another file"));
            }
        }
        for (i, m) in l.models.iter().enumerate() {
            if has(m) && theirs.1[i] != ours.1[i] {
                return Err(format!("{m} is another model"));
            }
        }
        for (i, s) in l.sounds.iter().enumerate() {
            if has(s) && theirs.2[i] != ours.2[i] {
                return Err(format!("{s} is another sound"));
            }
        }
        if theirs.3 != ours.3 {
            return Err("the font did not come".into());
        }
        if fio_sim::cutscene::load_cutscene_file(&b, "cutscenes/film one.json")
            .map(|c| format!("{c:?}"))
            != films
            || films.is_none()
        {
            return Err("the cutscene is another".into());
        }
        for (m, (mut ed, wanted)) in maps.iter().zip(here.into_iter().zip(wanted)) {
            if !has(&format!("maps/{m}")) {
                // Only when no map that did come leads to it.
                let stem = m.trim_end_matches(".json");
                let leads = |n: &String| {
                    fio_json::dumps_compact(&Value::Object(session.load_map(n).unwrap().0))
                        .contains(
                            &fio_json::dumps_compact(&Value::Str(stem.into())).trim_matches('"'),
                        )
                };
                if session
                    .names
                    .iter()
                    .filter(|n| n.starts_with("maps/"))
                    .any(leads)
                {
                    return Err(format!("{m} was left behind"));
                }
                continue;
            }
            let (level, note) = session
                .load_map(&format!("maps/{m}"))
                .map_err(|e| format!("{m}: {e}"))?;
            if let Some(n) = note {
                return Err(format!("{m}: {n}"));
            }
            // Every name in it leads to a file of the package.
            let named = package_assets::map_assets(&Value::Object(level.clone()), hooks.font_file);
            for n in named
                .iter()
                .filter(|n| l.files.keys().any(|f| f.ends_with(n.as_str())))
            {
                if !session
                    .names
                    .iter()
                    .any(|f| asset_archive::casefold(f).ends_with(&asset_archive::casefold(n)))
                {
                    return Err(format!("{m}: {n} was left behind"));
                }
            }
            // Nor does it take the packer's word: whatever file's name is
            // anywhere in the map as it was saved.
            let raw = std::fs::read_to_string(a.join("maps").join(m)).unwrap();
            let mut text = fio_json::dumps_compact(&fio_json::parse(&raw).unwrap());
            if let Some(paint) = level.get("terrain_data") {
                text += &fio_json::dumps_compact(paint);
            }
            for f in l.files.keys() {
                let name =
                    fio_json::dumps_compact(&Value::Str(f.rsplit('/').next().unwrap().into()));
                if text.contains(name.trim_matches('"')) && !has(f) {
                    return Err(format!("{m}: {f}, which it names, was left behind"));
                }
            }
            let mut other = open(level, &b);
            if let Some(d) = differ(&ed.world.to_level(), &other.world.to_level(), "") {
                return Err(format!("{m}: {d}"));
            }
            let lacks = missing(&other, &b, Some(&session), &know);
            if lacks != wanted {
                let odd: Vec<_> = lacks
                    .iter()
                    .filter(|x| !wanted.contains(x))
                    .chain(wanted.iter().filter(|x| !lacks.contains(x)))
                    .take(4)
                    .collect();
                return Err(format!("{m}: missing in one only: {odd:?}"));
            }
            if let Some(d) = play(&mut ed, &mut other, [&a, &b], r) {
                return Err(format!("{m}: {d}"));
            }
        }
        Ok(done.assets)
    })();
    asset_archive::set_package(&b, None);
    // For another system to play (`a_world_from_another_system`).
    if let (Ok(_), Some(out)) = (&result, std::env::var_os("FIO_CROSS_OUT")) {
        let out = PathBuf::from(out);
        std::fs::create_dir_all(&out).unwrap();
        std::fs::copy(&file, out.join(format!("{seed}.fiopak"))).unwrap();
        std::fs::write(
            out.join(format!("{seed}.json")),
            fio_json::dumps_compact(&record(&file, &dir.join("empty"))?),
        )
        .unwrap();
    }
    result
}

/// One test at a time: which package is open is the program's, not a test's.
static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The packages in the folders of `FIO_CROSS_IN`, exported and played by Fio
/// on Windows, a Mac or Linux (`FIO_CROSS_OUT`), are here what they were there.
#[test]
fn a_world_from_another_system() {
    let Some(from) = std::env::var_os("FIO_CROSS_IN") else {
        return;
    };
    let _turn = TURN.lock();
    let (mut n, mut bad) = (0, Vec::new());
    let root = std::env::temp_dir().join(format!("fio-cross-{}", std::process::id()));
    for dir in std::fs::read_dir(from).unwrap().flatten().map(|e| e.path()) {
        for file in std::fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "fiopak"))
        {
            let there = fio_json::parse_bytes(&std::fs::read(file.with_extension("json")).unwrap())
                .unwrap();
            match record(&file, &root) {
                Ok(here) => bad
                    .extend(differ(&there, &here, "").map(|d| format!("{}: {d}", file.display()))),
                Err(e) => bad.push(format!("{}: {e}", file.display())),
            }
            n += 1;
        }
    }
    println!("{n} packages from other systems");
    assert!(
        n > 0 && bad.is_empty(),
        "{} of {n}:\n{}",
        bad.len(),
        bad.join("\n")
    );
}

#[test]
fn a_world_never_seen_plays_the_same_in_another_fio() {
    let _turn = TURN.lock();
    let var = |n: &str| std::env::var(n).ok().and_then(|v| v.parse::<u64>().ok());
    let seeds: Vec<u64> = match var("FIO_TRANSFER_SEED") {
        Some(s) => vec![s],
        None => (1..=var("FIO_TRANSFER_WORLDS").unwrap_or(4)).collect(),
    };
    let parts = parts();
    let mut bad = Vec::new();
    for seed in &seeds {
        let dir =
            std::env::temp_dir().join(format!("fio-transfer-worlds-{}-{seed}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        match transfer(*seed, &parts, &dir) {
            Ok(n) => println!("world {seed}: {n} files, the same"),
            Err(e) => bad.push(format!("world {seed}: {e}")),
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
    assert!(
        bad.is_empty(),
        "{} of {}:\n{}",
        bad.len(),
        seeds.len(),
        bad.join("\n")
    );
}
