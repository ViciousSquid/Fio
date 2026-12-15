//! The sprite pass's data, from the entity table (`engine/renderer/forward/
//! passes.py::draw_sprites_instanced`, `core/tables.py::_sprite_gl_ids`,
//! `engine/monster_facing.py`).
//!
//! The renderer reads the [`EntityTable`]'s columns and nothing else: which
//! rows the sprite pass draws (`classify_slots`, the truth table of
//! [`render_kind`]), each row's centre, size, facing and opacity, and its
//! recipe's texture. Each step is redone only when what it is made from
//! changes:
//!
//! * the split into passes, when the table's version or Edit/Play does;
//! * a recipe's texture, once, the first time the recipe is seen
//!   (`_resolve_sprite_recipe`: the first candidate that loads);
//! * the instances, when the table, the split or the eye moves: a live
//!   monster's view depends on where the eye is, and the pass is blended
//!   with depth writes off, so it is drawn back to front by XZ distance, as
//!   Python's.
//!
//! An idle frame (nothing edited, the camera still) touches none of it.

use fio_sim::entity_rows::{render_kind, KIND_MODEL, KIND_SPRITE};
use fio_sim::entity_table::EntityTable;

/// One billboard: what `sprite.vert` reads per instance.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct SpriteInstance {
    pub pos: [f32; 3],
    pub size: [f32; 2],
    /// `sprite_fixed_yaw`: radians, or below -9999 to face the camera.
    pub fixed_yaw: f32,
    pub alpha: f32,
    /// The texture (bucket and layer, as a brush face's).
    pub tex: u32,
}

/// Preloaded sprite keys (`play_passes.THING_SPRITES`, `KEY_SPRITES`): a
/// candidate naming only its key finds its image here.
const KEYED: [(&str, &str); 10] = [
    ("Light", "light.png"),
    ("Monster", "monster.png"),
    ("Prop", "pickup.png"),
    ("Speaker", "speaker.png"),
    ("LevelChanger", "levelchanger.png"),
    ("LogicCommand", "logic_command.png"),
    ("key_blue_key", "bluekey.png"),
    ("key_red_key", "redkey.png"),
    ("key_yellow_key", "yellowkey.png"),
    ("key_green_key", "greenkey.png"),
];

/// The project-relative path `load_texture(name, subfolder)` reads:
/// `assets/<subfolder>/<name>`, or a plugin's own folder as it is.
pub fn sprite_path(name: &str, subfolder: &str) -> Option<String> {
    if name.is_empty() {
        return None;
    }
    let folder = subfolder.replace('\\', "/");
    let folder = folder.trim_matches('/');
    Some(if folder.starts_with("plugins/") {
        format!("{folder}/{name}")
    } else if folder.is_empty() {
        format!("assets/{name}")
    } else {
        format!("assets/{folder}/{name}")
    })
}

/// `view_rotations` for one row: the zero-based view of a monster facing
/// `angle` (degrees, 0 = +Z, 90 = +X) seen from `eye`; front when the eye
/// is straight above or on it.
pub fn view_rotation(pos: [f64; 3], angle: f64, eye: [f64; 3]) -> usize {
    let (dx, dz) = (eye[0] - pos[0], eye[2] - pos[2]);
    if dx * dx + dz * dz < 1e-12 {
        return 0;
    }
    let relative = dx.atan2(dz).to_degrees() - angle;
    ((relative + 22.5) / 45.0).floor().rem_euclid(8.0) as usize
}

#[derive(Default)]
pub struct Sprites {
    /// (table version, play) the split was made for.
    split_for: Option<(u64, bool)>,
    /// Rows of the sprite pass, and of the model pass.
    pub sprite_rows: Vec<u32>,
    pub model_rows: Vec<u32>,
    /// Texture per sprite recipe (None: nothing loads, the row is not drawn).
    tex_by_recipe: Vec<Option<u32>>,
    /// (table version, play, eye) the instances were built for.
    built_for: Option<(u64, bool, [u64; 3])>,
    pub instances: Vec<SpriteInstance>,
    /// Bumped when `instances` change (the GPU copy follows it).
    pub version: u64,
}

impl Sprites {
    /// Bring the instances up to date for `table` seen from `eye`; true
    /// when they changed. `load` maps a project-relative image path to its
    /// texture, or None when it does not load.
    pub fn update(
        &mut self,
        table: &EntityTable,
        play: bool,
        eye: [f64; 3],
        mut load: impl FnMut(&str) -> Option<u32>,
    ) -> bool {
        let version = table.version();
        if self.split_for != Some((version, play)) {
            self.split_for = Some((version, play));
            self.split(table, play);
        }
        let key = (version, play, eye.map(f64::to_bits));
        if self.built_for == Some(key) {
            return false;
        }
        self.built_for = Some(key);
        // Recipes seen for the first time (an append-only table).
        let recipes = table.sprite_recipes();
        while self.tex_by_recipe.len() < recipes.len() {
            let recipe = &recipes[self.tex_by_recipe.len()];
            let tex = recipe.iter().find_map(|(key, name, folder, _)| {
                let keyed = KEYED.iter().find(|(k, _)| k == key).map(|(_, f)| *f);
                keyed
                    .and_then(|f| load(&format!("assets/sprites/{f}")))
                    .or_else(|| sprite_path(name, folder).and_then(|p| load(&p)))
            });
            self.tex_by_recipe.push(tex);
        }
        let mut rows: Vec<(f64, SpriteInstance)> = Vec::with_capacity(self.sprite_rows.len());
        for &slot in &self.sprite_rows {
            let slot = slot as usize;
            let pos = table.pos(slot);
            let mut key = table.sprite_key(slot);
            if let Some(views) = table.sprite_directions(slot) {
                key = views[view_rotation(pos, table.monster_angle(slot), eye)];
            }
            let Some(Some(tex)) = usize::try_from(key).ok().and_then(|k| self.tex_by_recipe.get(k)).copied() else {
                continue;
            };
            let d = (pos[0] - eye[0]).powi(2) + (pos[2] - eye[2]).powi(2);
            rows.push((
                -d,
                SpriteInstance {
                    pos: pos.map(|v| v as f32),
                    size: table.sprite_size(slot),
                    fixed_yaw: table.sprite_fixed_yaw(slot),
                    alpha: table.render_alpha(slot),
                    tex,
                },
            ));
        }
        // Back to front by XZ distance; a stable sort keeps table order
        // among equals, as Python's.
        rows.sort_by(|a, b| a.0.total_cmp(&b.0));
        let instances: Vec<SpriteInstance> = rows.into_iter().map(|(_, i)| i).collect();
        if instances != self.instances {
            self.instances = instances;
            self.version += 1;
            return true;
        }
        false
    }

    /// The image each recipe not resolved yet tries first: decoded together
    /// (`Textures::preload_paths`, every core) before `update` resolves
    /// them, which then finds them loaded. Empty once all are resolved.
    pub fn pending_images(&self, table: &EntityTable) -> Vec<String> {
        let recipes = table.sprite_recipes();
        recipes
            .get(self.tex_by_recipe.len()..)
            .unwrap_or(&[])
            .iter()
            .filter_map(|recipe| {
                let (key, name, folder, _) = recipe.first()?;
                KEYED
                    .iter()
                    .find(|(k, _)| k == key)
                    .map(|(_, f)| format!("assets/sprites/{f}"))
                    .or_else(|| sprite_path(name, folder))
            })
            .collect()
    }

    /// `classify_slots` over the visible rows.
    fn split(&mut self, table: &EntityTable, play: bool) {
        self.sprite_rows.clear();
        self.model_rows.clear();
        let show_ordinary = !play;
        for slot in table.visible_slots() {
            let kind = render_kind(table.class_bits(slot), table.hidden(slot), show_ordinary);
            if kind & KIND_MODEL != 0 {
                self.model_rows.push(slot as u32);
            }
            if kind & KIND_SPRITE != 0 {
                self.sprite_rows.push(slot as u32);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_as_load_texture() {
        assert_eq!(sprite_path("light.png", "sprites").unwrap(), "assets/sprites/light.png");
        assert_eq!(
            sprite_path("idle_3.png", "sprites/monsters/human").unwrap(),
            "assets/sprites/monsters/human/idle_3.png"
        );
        assert_eq!(sprite_path("flag.png", "plugins/deathmatch/sprites").unwrap(), "plugins/deathmatch/sprites/flag.png");
        assert!(sprite_path("", "sprites").is_none());
    }

    #[test]
    fn views_as_monster_facing() {
        // Facing +Z (angle 0), seen from in front (+Z): view 0 (front).
        assert_eq!(view_rotation([0.0; 3], 0.0, [0.0, 0.0, 100.0]), 0);
        // From +X: bearing 90 -> view 2 (left).
        assert_eq!(view_rotation([0.0; 3], 0.0, [100.0, 0.0, 0.0]), 2);
        // From behind: view 4 (back).
        assert_eq!(view_rotation([0.0; 3], 0.0, [0.0, 0.0, -100.0]), 4);
        // Turned to face +X, seen from +X: front again.
        assert_eq!(view_rotation([0.0; 3], 90.0, [100.0, 0.0, 0.0]), 0);
        // Straight above: front.
        assert_eq!(view_rotation([0.0; 3], 45.0, [0.0, 500.0, 0.0]), 0);
    }

    fn table(things: &str, play: bool) -> EntityTable {
        let doc = fio_json::parse(&format!(r#"{{"version":5,"brushes":[],"things":[{things}]}}"#)).unwrap();
        let world = fio_world::World::from_level(&doc).unwrap();
        let mut t = EntityTable::default();
        let _ = play;
        t.begin_frame(&world, None);
        t
    }

    #[test]
    fn sprites_are_back_to_front_and_kept_while_nothing_moves() {
        let t = table(
            r#"{"type":"light","pos":[0,0,10],"properties":{"name":"A","id":"a"}},
               {"type":"light","pos":[0,0,100],"properties":{"name":"B","id":"b"}},
               {"type":"speaker","pos":[0,0,50],"properties":{"name":"C","id":"c"}}"#,
            false,
        );
        let mut s = Sprites::default();
        let mut loads = Vec::new();
        assert!(s.update(&t, false, [0.0, 0.0, 0.0], |p| {
            loads.push(p.to_string());
            Some(loads.len() as u32)
        }));
        let z: Vec<f32> = s.instances.iter().map(|i| i.pos[2]).collect();
        assert_eq!(z, [100.0, 50.0, 10.0], "far first");
        assert!(loads.iter().all(|p| p.starts_with("assets/sprites/")), "{loads:?}");
        let n = loads.len();
        // Nothing changed: nothing is redone (no loads, no rebuild).
        assert!(!s.update(&t, false, [0.0, 0.0, 0.0], |_| panic!("no load")));
        // The eye moves to the far end: the order turns round.
        assert!(s.update(&t, false, [0.0, 0.0, 200.0], |_| panic!("loaded once")));
        let z: Vec<f32> = s.instances.iter().map(|i| i.pos[2]).collect();
        assert_eq!(z, [10.0, 50.0, 100.0]);
        assert_eq!(n, loads.len());
    }

    #[test]
    fn a_sprite_that_does_not_load_is_not_drawn() {
        let t = table(r#"{"type":"light","pos":[0,0,10],"properties":{"name":"A","id":"a"}}"#, false);
        let mut s = Sprites::default();
        s.update(&t, false, [0.0; 3], |_| None);
        assert!(s.instances.is_empty());
        assert_eq!(s.sprite_rows.len(), 1);
    }
}
