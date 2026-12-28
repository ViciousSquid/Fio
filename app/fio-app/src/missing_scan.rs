//! Every file a map and the engine name, looked for once when a map is
//! loaded and when Play starts (`engine/missing_scan.py`), so that one
//! asked for only later -- the weapon-switch sound, a monster's dead frame,
//! a level changer's map -- is told missing at once, with who wants it.
//!
//! [`wants`] reads the World (names only, each once); [`Wants::look`]
//! touches the disk and may run on another thread. Files are looked for as
//! their loaders look: the loose file before the archives, an audio archive
//! alone for its folder.
//!
//! A played game package's assets are in the index; its maps and cutscenes
//! count too, and so do the maps a level change finds outside the project.
//! A plugin's sprite is looked for in the plugin's folder; Python looks for it under
//! `assets/`, where it never is.

use std::collections::{HashMap, HashSet};

use fio_format::audio_paths::{is_music, speaker_sound_path};
use fio_format::package_session::PackageSession;
use fio_json::{Map, Value};
use fio_logic::pystr::py_str;
use fio_sim::entity_rows::{
    class_of, isa, model_recipe, monster_sprite_candidates, sprite_candidates, MonsterState,
    SpriteRecipe,
};
use fio_world::World;

use crate::asset_index::AssetIndex;
use crate::missing::MAX_REQUESTERS;
use crate::model_obj::{
    join_confined, parse_texture_map, project_path, resolve_texture, under_assets,
};
use crate::sprites::sprite_path;

/// `PRELOADED_SPRITES`' keys: a recipe reaching one draws that picture.
const PRELOADED: [&str; 6] = [
    "Light",
    "Monster",
    "Prop",
    "Speaker",
    "LevelChanger",
    "LogicCommand",
];
/// The engine's own files: `(who, names)`. The sprites the 3D view loads
/// first, the water's and the explosions' textures, the HUD's fonts.
const ENGINE_IMAGES: [(&str, &str, &[&str]); 4] = [
    (
        "engine QtGameView start-up sprites",
        "sprite",
        &[
            "assets/sprites/light.png",
            "assets/sprites/monster.png",
            "assets/sprites/pickup.png",
            "assets/sprites/speaker.png",
            "assets/sprites/levelchanger.png",
            "assets/sprites/logic_command.png",
            "assets/sprites/bluekey.png",
            "assets/sprites/redkey.png",
            "assets/sprites/yellowkey.png",
            "assets/sprites/greenkey.png",
            "assets/sprites/projectile.png",
            "assets/sprites/rocket.png",
            "assets/sprites/blob_shadow.png",
        ],
    ),
    (
        "engine renderer water",
        "texture",
        &["assets/textures/water_normal.png"],
    ),
    (
        "engine renderer explosions",
        "texture",
        &["assets/textures/effects/explosion.png"],
    ),
    (
        "engine HUD fonts",
        "font",
        &[
            "assets/fonts/Rushfordclean-rgz89.otf",
            "assets/fonts/O.K.Retro.otf",
            "assets/fonts/HornetDisplay-Regular.ttf",
            "assets/fonts/LCDAT&TPhoneTimeDate.ttf",
        ],
    ),
];

/// `engine_sound_constants()`: the sounds the engine plays by itself.
fn engine_sounds() -> Vec<(&'static str, &'static str)> {
    use fio_sim::explosions::{EXPLOSION_SOUND, FIRE_LOOP_SOUND};
    use fio_sim::sounds as s;
    let mut out = vec![
        ("DEATH_SOUND", s::DEATH_SOUND),
        ("DOOR_SLIDE_SOUND", s::DOOR_SLIDE_SOUND),
        ("DOOR_SWING_SOUND", s::DOOR_SWING_SOUND),
        ("ENTER_WATER_SOUND", s::ENTER_WATER_SOUND),
        ("EXIT_WATER_SOUND", s::EXIT_WATER_SOUND),
        ("GUI_BEEP_SOUND", s::GUI_BEEP_SOUND),
        ("HIT_SOUND", s::HIT_SOUND),
        ("WATER_WALK_SOUND", s::WATER_WALK_SOUND),
        ("WEAPON_SWITCH_SOUND", s::WEAPON_SWITCH_SOUND),
        ("EXPLOSION_SOUND", EXPLOSION_SOUND),
        ("FIRE_LOOP_SOUND", FIRE_LOOP_SOUND),
    ];
    out.extend(s::PAIN_SOUNDS.map(|n| ("PAIN_SOUNDS", n)));
    out.extend(["human", "flying"].map(|k| {
        (
            "MONSTER_SHOOT_SOUNDS",
            fio_ai::constants::monster_shoot_sound(k),
        )
    }));
    out
}

/// Where a wanted file is looked for.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Look {
    /// This project path, loose or archived, of this kind.
    File(String, &'static str),
    Sound(String),
    Model(String),
    /// A model's manual texture.
    ModelTexture(String),
    /// An image in the decals' folder, any case.
    Decal(String),
    Panorama(String),
    /// Loose only.
    Map(String),
    Cutscene(String),
}

/// What a World wants, each file once with its first requesters.
#[derive(Debug, Default)]
pub struct Wants {
    order: Vec<(Look, Vec<String>)>,
    at: HashMap<Look, usize>,
}

/// One missing file: path, kind, who wants it.
pub type Found = (String, &'static str, Vec<String>);

impl Wants {
    fn add(&mut self, look: Look, who: &dyn Fn() -> String) {
        let i = match self.at.get(&look) {
            Some(&i) => i,
            None => {
                self.at.insert(look.clone(), self.order.len());
                self.order.push((look, Vec::new()));
                self.order.len() - 1
            }
        };
        let by = &mut self.order[i].1;
        if by.len() < MAX_REQUESTERS {
            let who = who();
            if !by.contains(&who) {
                by.push(who);
            }
        }
    }

    /// `_Scan.texture(name, subfolder)`.
    fn texture(&mut self, name: &str, subfolder: &str, who: &dyn Fn() -> String) {
        if matches!(name, "" | "default.png" | "caulk") || name.starts_with("data:") {
            return;
        }
        let Some(path) =
            sprite_path(name, subfolder).and_then(|p| match p.strip_prefix("assets/") {
                Some(p) => under_assets(&[p]),
                None => join_confined(&[&p]),
            })
        else {
            return;
        };
        let kind = if subfolder
            .split(['/', '\\'])
            .next()
            .is_some_and(|f| f.eq_ignore_ascii_case("sprites"))
        {
            "sprite"
        } else {
            "texture"
        };
        self.add(Look::File(path, kind), who);
    }

    /// `_Scan.sprite_recipe`.
    fn sprite(&mut self, recipe: &SpriteRecipe, who: &dyn Fn() -> String) {
        for (key, file, folder, _) in recipe {
            if PRELOADED.contains(&key.as_str()) {
                return;
            }
            if !file.is_empty() {
                // A picture made of two (`monster_looks`) is there when the
                // body's is.
                let path = format!("assets/{folder}/{file}");
                if crate::monster_looks::is_made(&path) {
                    return self.image(&crate::monster_looks::parts(&path).body, "sprite", who);
                }
                return self.texture(file, folder, who);
            }
        }
    }

    fn image(&mut self, path: &str, kind: &'static str, who: &dyn Fn() -> String) {
        if !path.is_empty() {
            self.add(Look::File(path.to_string(), kind), who);
        }
    }

    fn sound(&mut self, name: &str, who: &dyn Fn() -> String) {
        if !name.is_empty() {
            self.add(Look::Sound(name.to_string()), who);
        }
    }
}

/// `_who(thing, props)`: `monster 'imp'`, or its type alone.
pub fn who_of(w: &World, r: usize) -> String {
    let p = &w.things.props[r];
    let kind = p
        .get("type")
        .filter(|v| v.truthy())
        .map(py_str)
        .unwrap_or_else(|| w.things.kind[r].to_string());
    match p.get("name").filter(|v| v.truthy()) {
        Some(n) => format!("{kind} '{}'", py_str(n)),
        None => kind,
    }
}

/// `_brush_label(brush, index)`: its name, or its id's first part.
pub fn brush_label(w: &World, r: usize) -> String {
    match w.brushes.records[r].get("name").filter(|v| v.truthy()) {
        Some(n) => format!("brush {}", py_str(n)),
        None => {
            let id = w.brushes.ids[r].to_string();
            let short = if id.len() == 36 {
                id.split('-').next().unwrap_or(&id)
            } else {
                &id
            };
            format!(
                "brush {}",
                if id.is_empty() {
                    r.to_string()
                } else {
                    short.to_string()
                }
            )
        }
    }
}

fn str_of<'a>(p: &'a Map, key: &str) -> &'a str {
    p.get(key).and_then(Value::as_str).unwrap_or("")
}

/// `scan.brushes`: the face textures.
fn brushes(w: &World, out: &mut Wants) {
    for r in 0..w.brushes.len() {
        let rec = &w.brushes.records[r];
        let mut faces: Vec<(&str, Vec<&str>)> = Vec::new();
        if let Some(t) = rec.get("textures").and_then(Value::as_object) {
            for (face, name) in t.iter() {
                note(&mut faces, name, face);
            }
        }
        let planes = rec
            .get("geometry")
            .and_then(|g| g.get("planes"))
            .and_then(Value::as_array);
        for plane in planes.into_iter().flatten() {
            if let Some(name) = plane.get("texture") {
                note(&mut faces, name, "plane");
            }
        }
        for (name, on) in faces {
            out.texture(name, "textures", &|| {
                format!("{} ({})", brush_label(w, r), on.join(", "))
            });
        }
        if let Some(wires) = rec.get("io_connections").and_then(Value::as_array) {
            told_sounds(None, wires, out, &|| brush_label(w, r));
        }
    }
}

fn note<'a>(faces: &mut Vec<(&'a str, Vec<&'a str>)>, name: &'a Value, face: &'a str) {
    let Some(name) = name.as_str().filter(|n| !n.is_empty() && *n != "caulk.jpg") else {
        return;
    };
    match faces.iter_mut().find(|f| f.0 == name) {
        Some(f) if f.1.contains(&face) => {}
        Some(f) => f.1.push(face),
        None => faces.push((name, vec![face])),
    }
}

/// The sounds an object's console commands play (`sound hit.mp3`; Rust only).
fn told_sounds(command: Option<&Value>, wires: &[Value], out: &mut Wants, who: &dyn Fn() -> String) {
    for name in fio_format::package::object_sounds(command.and_then(Value::as_str), wires) {
        out.sound(&name, who);
    }
}

/// `scan.things`.
fn things(w: &World, out: &mut Wants) {
    let registry = fio_editor::default_registry(None);
    // Monsters alike in what their pictures come from are looked at once
    // each: 19 recipes, for the thousands a map may hold.
    let mut monsters: HashMap<String, Vec<SpriteRecipe>> = HashMap::new();
    for r in 0..w.things.len() {
        let props = &w.things.props[r];
        let kind = &*w.things.kind[r];
        let class = class_of(&registry, kind, props);
        let who = &|| who_of(w, r);
        if class.is(isa::MONSTER) {
            let words = [
                "custom_idle",
                "custom_shoot",
                "custom_dead",
                "monster_type",
                "variant",
                "helmet",
            ];
            let key = words
                .map(|k| props.get(k).map_or("-".into(), fio_logic::pystr::py_repr))
                .join("\n");
            let recipes = monsters.entry(key).or_insert_with(|| {
                let mut idle = props.clone();
                idle.insert("dead", Value::Bool(false));
                idle.insert("is_shooting", Value::Bool(false));
                let turns = || std::iter::once(None).chain((1..=8).map(Some));
                let mut all: Vec<SpriteRecipe> = Vec::with_capacity(19);
                for state in [MonsterState::Live, MonsterState::Shooting] {
                    all.extend(turns().map(|t| monster_sprite_candidates(&idle, state, t)));
                }
                all.push(monster_sprite_candidates(&idle, MonsterState::Dead, None));
                all
            });
            for recipe in recipes.iter() {
                out.sprite(recipe, who);
            }
        } else if let Some(recipe) = sprite_candidates(&class, props) {
            out.sprite(&recipe, who);
        }
        if let Some(recipe) = model_recipe(&class, props).filter(|m| !m.editor) {
            out.add(Look::Model(recipe.path), who);
            if let Some(texture) = recipe.texture {
                out.add(Look::ModelTexture(texture), who);
            }
        }
        for key in ["sound_file", "transit_sound"] {
            if let Some(name) = props.get(key).filter(|v| v.truthy()) {
                out.sound(&py_str(name), who);
            }
        }
        if str_of(props, "type") == "decal" || kind == "decal" {
            decal(props, out, who);
        }
        if props.contains_key("effect_type") {
            effect(props, out, who);
        }
        if let Some((path, _)) = crate::scene::cookie_of(props) {
            let image = [".png", ".jpg", ".jpeg", ".bmp", ".tga"]
                .iter()
                .any(|e| path.to_lowercase().ends_with(e));
            if let Some(path) = project_path(&path).filter(|_| image) {
                out.image(&path, "light cookie", who);
            }
        }
        told_sounds(props.get("command"), &w.things.io[r], out, who);
        out.texture(str_of(props, "colour_from_texture").trim(), "textures", who);
        let sky = str_of(props, "sky_image").trim();
        if !sky.is_empty() {
            out.add(Look::Panorama(sky.to_string()), who);
        }
        if let Some(cycle) =
            fio_sim::sky_cycle::parse(props.get("sky_cycle").filter(|v| v.truthy()))
        {
            for k in cycle.keyframes.iter().filter(|k| !k.sky_image.is_empty()) {
                out.add(Look::Panorama(k.sky_image.clone()), who);
            }
        }
        if class.is(isa::LEVEL_CHANGER) {
            if let Some(path) = fio_sim::io_host::map_path(str_of(props, "target_map")) {
                out.add(Look::Map(path), who);
            }
        }
        if let Some(file) = props.get("cutscene_file").filter(|v| v.truthy()) {
            out.add(Look::Cutscene(py_str(file).trim().replace('\\', "/")), who);
        }
    }
}

fn decal(props: &Map, out: &mut Wants, who: &dyn Fn() -> String) {
    let image = crate::placed_decals::image_name(props);
    if !image.is_empty() {
        out.add(Look::Decal(image), who);
    }
    if !str_of(props, "text").trim().is_empty() {
        // (A font of the project's own is there: it was read to be named.)
        let fonts = &fio_sim::decal_text::FONTS;
        let name = str_of(props, "font").trim().to_lowercase();
        let font = fonts
            .iter()
            .find(|f| f.0.to_lowercase() == name)
            .unwrap_or(&fonts[0]);
        out.image(&format!("assets/fonts/{}", font.1), "font", who);
    }
}

fn effect(props: &Map, out: &mut Wants, who: &dyn Fn() -> String) {
    use fio_sim::effect_render::{FIRE_TEXTURES, ORB_TEXTURES};
    let mut one_of = |key: &str, options: &[&str; 5]| {
        let value = props
            .get(key)
            .map(py_str)
            .unwrap_or_default()
            .replace('\\', "/");
        let path = options.iter().find(|o| **o == value).unwrap_or(&options[0]);
        out.image(path, "effect texture", who);
    };
    match props.get("effect_type").map(py_str).as_deref() {
        Some("FIRE") => one_of("fire_texture", &FIRE_TEXTURES),
        Some("ORB") => one_of("orb_texture", &ORB_TEXTURES),
        Some("CUSTOM") => {
            if let Some(path) = project_path(str_of(props, "custom_gif")) {
                out.image(&path, "effect texture", who);
            }
        }
        _ => {}
    }
}

/// What a LogicSwap's looks bring, whichever is picked (Rust only).
fn swaps(w: &World, out: &mut Wants) {
    use fio_sim::swaps::File;
    for (h, files) in fio_sim::swaps::files(w) {
        let Some(r) = w.things.row(h) else { continue };
        let who = &|| who_of(w, r);
        for file in files {
            match file {
                File::Model(path) => out.add(Look::Model(path), who),
                File::Skin(name) => out.add(Look::ModelTexture(name), who),
                File::Texture(name) => out.texture(&name, "textures", who),
                File::Decal(name) => {
                    let name = name.replace('\\', "/");
                    let name = name.rsplit('/').next().unwrap_or_default();
                    out.add(Look::Decal(name.to_string()), who);
                }
            }
        }
    }
}

/// Everything `w` and the engine name.
pub fn wants(w: &World) -> Wants {
    let mut out = Wants::default();
    brushes(w, &mut out);
    things(w, &mut out);
    swaps(w, &mut out);
    let items = fio_sim::items::ItemRegistry::from_level(w.level_value("items"));
    for slot in 0..fio_sim::items::ITEM_IDS.len() {
        let Some(item) = items.by_slot(slot) else {
            continue;
        };
        let who = format!("item {} ({})", item.id(), item.name);
        out.image(&item.world_sprite, "sprite", &|| who.clone());
        out.image(&item.hud_sprite, "HUD sprite", &|| who.clone());
        if let Some(weapon) = &item.weapon {
            out.image(&weapon.muzzle_flash, "HUD sprite", &|| {
                format!("{who} muzzle flash")
            });
            out.sound(&weapon.sound, &|| format!("{who} weapon sound"));
        }
    }
    let ground = ["terrain_data", "terrains"];
    if ground.iter().any(|k| w.level_value(k).is_some_and(Value::truthy)) {
        for name in ["sand.jpg", "grass.jpg", "rock.jpg", "snow.jpg"] {
            out.texture(name, "textures/terrain", &|| "terrain".into());
        }
    }
    for (name, sound) in engine_sounds() {
        out.sound(sound, &|| format!("engine sound {name}"));
    }
    for (who, kind, files) in ENGINE_IMAGES {
        for file in files {
            out.image(file, kind, &|| who.to_string());
        }
    }
    out
}

impl Wants {
    /// The maps wanted, for whoever knows where a level change looks.
    pub fn maps(&self) -> impl Iterator<Item = &str> {
        self.order.iter().filter_map(|(look, _)| match look {
            Look::Map(path) => Some(path.as_str()),
            _ => None,
        })
    }

    /// The ones that are not there; `maps` are, wherever they are.
    pub fn look(
        &self,
        index: &AssetIndex,
        package: Option<&PackageSession>,
        maps: &HashSet<String>,
    ) -> Vec<Found> {
        let mut out: Vec<Found> = Vec::new();
        let mut models = HashSet::new();
        for (look, by) in &self.order {
            let mut miss = |path: &str, kind| out.push((path.to_string(), kind, by.clone()));
            match look {
                Look::File(path, kind) => {
                    if !index.exists(path) {
                        miss(path, kind);
                    }
                }
                Look::Sound(name) => {
                    let path = if name.contains(['/', '\\']) {
                        speaker_sound_path(name)
                    } else {
                        Some(format!("assets/sounds/{name}"))
                    };
                    let Some(path) = path else { continue };
                    if !index.has_sound(&path) {
                        miss(&path, if is_music(&path) { "music" } else { "sound" });
                    }
                }
                Look::Model(name) => match model_path(name, index) {
                    (Some(path), true) => {
                        if models.insert(path.clone()) {
                            companions(&path, index, &mut out);
                        }
                    }
                    (Some(path), false) => miss(&path, "model"),
                    _ => {}
                },
                Look::ModelTexture(name) => {
                    let found = resolve_texture(&mut { index }, "", name).direct;
                    // (`manual`: one under assets/ is looked for again as a
                    // face's texture.)
                    if !found.is_some_and(|p| !p.starts_with("assets")) {
                        texture_of(name, index, &mut miss);
                    }
                }
                Look::Decal(name) => {
                    let folded = crate::asset_browser::casefold(name);
                    let is = |f: &String| {
                        let f = crate::asset_browser::casefold(f);
                        f == folded && [".png", ".jpg", ".jpeg"].iter().any(|e| f.ends_with(e))
                    };
                    if !index.list_dir("assets/textures/decals").iter().any(is) {
                        miss(&format!("assets/textures/decals/{name}"), "decal image");
                    }
                }
                Look::Panorama(path) => {
                    let normal = path.replace('\\', "/");
                    if normal.starts_with("//") || normal.contains("://") {
                        continue;
                    }
                    if !index.exists(&normal) {
                        miss(&normal, "sky image");
                    }
                }
                Look::Map(path) => {
                    if !maps.contains(path) && !index.is_loose_file(path) && !fio_format::pack_maps::is_file(&index.root().join(path)) {
                        miss(path, "map");
                    }
                }
                Look::Cutscene(path) => {
                    let packed = package.and_then(|p| p.member(path));
                    if !packed.is_some_and(|m| m.starts_with("cutscenes/")) {
                        cutscene(path, by, index, &mut out);
                    }
                }
            }
        }
        out
    }
}

fn texture_of(name: &str, index: &AssetIndex, miss: &mut dyn FnMut(&str, &'static str)) {
    if matches!(name, "default.png" | "caulk") || name.starts_with("data:") {
        return;
    }
    if let Some(path) = under_assets(&["textures", name]) {
        if !index.exists(&path) {
            miss(&path, "texture");
        }
    }
}

/// `_resolve_model(text)`: the file and whether it is there.
fn model_path(name: &str, index: &AssetIndex) -> (Option<String>, bool) {
    let bare = under_assets(&["models", name]);
    if let Some(bare) = bare.as_ref().filter(|b| index.exists(b)) {
        return (Some(bare.clone()), true);
    }
    match project_path(name) {
        Some(full) => {
            let there = index.exists(&full);
            (Some(full), there)
        }
        None => (bare, false),
    }
}

/// `model_companions(path)`: an OBJ's material library and its textures, a
/// glTF's buffers and images.
fn companions(path: &str, index: &AssetIndex, out: &mut Vec<Found>) {
    let lower = path.to_lowercase();
    let folder = path.rsplit_once('/').map_or("", |f| f.0);
    let by = || vec![format!("model {path}")];
    if lower.ends_with(".gltf") {
        let Some(doc) = index
            .bytes(path)
            .and_then(|b| fio_json::parse_bytes(&b).ok())
        else {
            return;
        };
        for group in ["buffers", "images"] {
            for item in doc
                .get(group)
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let Some(uri) = item.get("uri").and_then(Value::as_str) else {
                    continue;
                };
                if uri.is_empty() || uri.starts_with("data:") {
                    continue;
                }
                let Some(file) = join_confined(&[folder, uri]) else {
                    continue;
                };
                if !index.exists(&file) {
                    out.push((file, "model buffer", by()));
                }
            }
        }
        return;
    }
    if !lower.ends_with(".obj") {
        return;
    }
    let Some(data) = index.bytes(path) else {
        return;
    };
    for line in lines_with(&data, b"mtllib") {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.first() != Some(&"mtllib") || parts.len() < 2 {
            continue;
        }
        let Some(mtl) = join_confined(&[folder, &parts[1..].join(" ")]) else {
            continue;
        };
        let Some(text) = index.exists(&mtl).then(|| index.bytes(&mtl)).flatten() else {
            if !index.exists(&mtl) {
                out.push((mtl, "material library", by()));
            }
            continue;
        };
        let mtl_folder = mtl.rsplit_once('/').map_or("", |f| f.0);
        for line in lines_with(&text, b"map_K") {
            let parts: Vec<&str> = line.split_whitespace().collect();
            if parts.len() < 2 || !matches!(parts[0], "map_Kd" | "map_Ka") {
                continue;
            }
            let Some(name) = parse_texture_map(&parts[1..]).filter(|n| !n.is_empty()) else {
                continue;
            };
            if resolve_texture(&mut { index }, mtl_folder, &name)
                .direct
                .is_none()
            {
                texture_of(&name, index, &mut |p, kind| {
                    out.push((p.to_string(), kind, by()))
                });
            }
        }
    }
}

/// The lines of `data` that begin with `word`, trimmed: a model's file is
/// mostly numbers, and only its few such lines are made text.
fn lines_with(data: &[u8], word: &[u8]) -> Vec<String> {
    let data = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data);
    data.split(|b| matches!(b, b'\n' | b'\r'))
        .map(<[u8]>::trim_ascii)
        .filter(|l| l.starts_with(word))
        .map(|l| String::from_utf8_lossy(l).into_owned())
        .collect()
}

/// `scan.cutscene(filename)`: the file, then its images.
fn cutscene(file: &str, by: &[String], index: &AssetIndex, out: &mut Vec<Found>) {
    let Some(path) = join_confined(&[file]).filter(|p| p.starts_with("cutscenes/")) else {
        return;
    };
    if !index.is_loose_file(&path) {
        out.push((file.to_string(), "cutscene", by.to_vec()));
        return;
    }
    let Some(doc) = std::fs::read(fio_format::user_files::find(index.root(), &path))
        .ok()
        .and_then(|b| fio_json::parse_bytes(&b).ok())
    else {
        return;
    };
    for event in doc
        .get("events")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        if event.get("type").and_then(Value::as_str) != Some("image") {
            continue;
        }
        let image = event
            .get("image")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .replace('\\', "/");
        if image.starts_with("assets/") && !index.exists(&image) {
            out.push((image, "cutscene image", vec![format!("cutscene {file}")]));
        }
    }
}
