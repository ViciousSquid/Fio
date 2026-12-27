//! Tools > Custom Items... (`editor/item_editor.py`): what the map's two
//! custom item slots are called, look like and do. Both pages are checked
//! before either is applied, and the change is one undo step
//! (`fio_app::custom_items`).

use super::App;
use crate::qt::{self, ShowDialog};
use crate::ui::surface_inspector_ui::{spin, Spin};
use crate::windows_ui::{button, note, sid};
use egui::{vec2, Color32, Sense, Ui};
use fio_app::custom_items as ci;
use fio_json::{Map, Value};
use fio_sim::items::{self, ITEM_IDS};
use std::collections::HashMap;

const W: f32 = 560.0;
const LABEL_W: f32 = 210.0;
const PREVIEW: f32 = 60.0;

const KINDS: [(&str, &str); 2] = [("Weapon", "weapon"), ("Pickup", "pickup")];
const MODES: [(&str, &str); 4] = [
    ("None (held, never fires)", "none"),
    ("Hitscan", "hitscan"),
    ("Projectile", "projectile"),
    ("Melee", "melee"),
];
const ALIGNS: [(&str, &str); 3] = [
    ("Right hand", "right"),
    ("Centre", "center"),
    ("Left hand", "left"),
];
/// What a weapon of one's own shoots.
const AMMO_TYPES: [(&str, &str); 2] = [("Shotgun ammo", "ammo"), ("Rocket ammo", "rockets")];
const ACTIVATIONS: [(&str, &str); 2] = [("Walk over", "walk_over"), ("Use", "use")];
const EFFECTS: [(&str, &str); 6] = [
    ("Health", "health"),
    ("Shotgun ammo", "ammo"),
    ("Rocket ammo", "rockets"),
    ("Armor", "armor"),
    ("Weapon", "weapon"),
    ("Key", "key"),
];

const IMAGES: &[&str] = &["png", "jpg", "jpeg", "bmp", "tga"];
const SOUNDS: &[&str] = &["wav", "ogg", "mp3"];

/// Which section of the definition a setting is in.
#[derive(Clone, Copy, PartialEq)]
enum In {
    Item,
    Weapon,
    Pickup,
}

struct Page {
    d: Map,
    /// The definition the page started from: only a changed one is written.
    /// `None` when the map's own was invalid, so applying replaces it.
    shown: Option<Map>,
    error: Option<String>,
}

impl Page {
    fn map(&mut self, at: In) -> &mut Map {
        let key = match at {
            In::Item => return &mut self.d,
            In::Weapon => "weapon",
            In::Pickup => "pickup",
        };
        self.d
            .get_mut(key)
            .and_then(Value::as_object_mut)
            .expect("a whole definition")
    }

    fn text(&mut self, at: In, key: &str) -> String {
        self.map(at)
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    }
}

/// A file being chosen for a setting.
struct Picker {
    at: In,
    key: &'static str,
    files: Vec<String>,
    filter: String,
}

pub(crate) struct ItemsWin {
    pages: [Page; 2],
    tab: usize,
    names: Vec<String>,
    /// Why the last Apply was refused.
    refused: Option<String>,
    picker: Option<Picker>,
    /// Each sprite's picture (`None`: no such picture), by path.
    pictures: HashMap<String, Option<egui::TextureHandle>>,
}

/// One row of the form: the label, then `f` in a field `h` tall.
fn field<R>(ui: &mut Ui, label: &str, h: f32, f: impl FnOnce(&mut Ui, egui::Rect) -> R) -> R {
    let (r, _) = ui.allocate_exact_size(vec2(W, h), Sense::hover());
    let c = qt::columns(r, &[Some(LABEL_W), None], 8.0);
    qt::label(
        ui,
        c[0],
        label,
        if ui.is_enabled() {
            qt::p().text
        } else {
            qt::p().note
        },
    );
    f(ui, c[1])
}

fn choice(
    ui: &mut Ui,
    p: &mut Page,
    at: In,
    label: &str,
    key: &'static str,
    options: &[(&str, &str)],
) {
    let now = p.text(at, key);
    let mut i = options.iter().position(|o| o.1 == now).unwrap_or(0);
    let labels: Vec<&str> = options.iter().map(|o| o.0).collect();
    if field(ui, label, 28.0, |ui, r| {
        qt::combo(ui, r, sid((label, "combo")), &mut i, &labels)
    }) {
        p.map(at).insert(key, Value::Str(options[i].1.into()));
    }
}

fn number(ui: &mut Ui, p: &mut Page, at: In, label: &str, key: &'static str, s: Spin) {
    let was = p.map(at).get(key).and_then(Value::as_f64).unwrap_or(0.0);
    let mut v = was;
    if field(ui, label, 28.0, |ui, r| {
        spin(ui, r, sid((label, "spin")), &mut v, &s, "")
    }) {
        let v = if s.decimals == 0 {
            Value::Int(v as i64)
        } else {
            Value::Float(v)
        };
        p.map(at).insert(key, v);
    }
}

fn line(ui: &mut Ui, p: &mut Page, at: In, label: &str, key: &'static str, hint: &str) {
    let mut t = p.text(at, key);
    let w = |ui: &mut Ui, r: egui::Rect| {
        ui.put(
            r,
            egui::TextEdit::singleline(&mut t)
                .id(sid((label, "text")))
                .hint_text(hint)
                .margin(vec2(8.0, 5.0))
                .desired_width(r.width()),
        )
    };
    if field(ui, label, 28.0, w).changed() {
        p.map(at).insert(key, Value::Str(t));
    }
}

impl ItemsWin {
    /// They were another renderer's.
    pub(crate) fn forget_pictures(&mut self) {
        self.pictures.clear();
    }

    /// A path with a Choose... button and, for a sprite, its picture.
    #[allow(clippy::too_many_arguments)]
    fn file(
        &mut self,
        ui: &mut Ui,
        root: &std::path::Path,
        at: In,
        label: &str,
        key: &'static str,
        hint: &str,
        preview: bool,
    ) {
        let p = &mut self.pages[self.tab];
        let mut t = p.text(at, key);
        let h = if preview { PREVIEW } else { 28.0 };
        let (changed, choose) = field(ui, label, h, |ui, r| {
            let c = qt::columns(
                r,
                &[None, Some(88.0), Some(if preview { PREVIEW } else { 0.0 })],
                6.0,
            );
            let mid =
                |r: egui::Rect| egui::Rect::from_center_size(r.center(), vec2(r.width(), 28.0));
            let edit = egui::TextEdit::singleline(&mut t)
                .id(sid((label, "path")))
                .hint_text(hint)
                .margin(vec2(8.0, 5.0))
                .desired_width(c[0].width());
            let changed = ui.put(mid(c[0]), edit).changed();
            let choose =
                qt::button(ui, mid(c[1]), sid((label, "choose")), "Choose…", false).clicked();
            if preview {
                ui.painter().rect_filled(c[2], 0.0, qt::p().field_down);
                let held = self
                    .pictures
                    .entry(t.trim().to_string())
                    .or_insert_with_key(|rel| {
                        let bytes = fio_sim::assets::Assets::new(root)
                            .bytes(rel)
                            .filter(|_| !rel.is_empty())?;
                        let pic = fio_app::asset_thumbs::shrink(
                            fio_app::asset_thumbs::decode_rgba(&bytes)?,
                            2 * PREVIEW as u32,
                        );
                        let img = egui::ColorImage::from_rgba_unmultiplied(
                            [pic.w as usize, pic.h as usize],
                            &pic.rgba,
                        );
                        Some(ui.ctx().load_texture(
                            format!("item:{rel}"),
                            img,
                            egui::TextureOptions::LINEAR,
                        ))
                    });
                if let Some(tex) = held {
                    let s = tex.resolution_vec2();
                    let s = s * (PREVIEW / s.x.max(s.y));
                    let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
                    ui.painter().image(
                        tex.id(),
                        egui::Rect::from_center_size(c[2].center(), s),
                        uv,
                        Color32::WHITE,
                    );
                }
            }
            (changed, choose)
        });
        if changed {
            p.map(at).insert(key, Value::Str(t));
        }
        if choose {
            let files = if key == "sound" {
                // Stored by name inside `assets/sounds`.
                let all = fio_app::forms::project_assets(root, "assets/sounds", SOUNDS);
                all.into_iter()
                    .map(|f| f.trim_start_matches("assets/sounds/").to_string())
                    .collect()
            } else {
                fio_app::forms::project_assets(root, "assets/sprites", IMAGES)
            };
            self.picker = Some(Picker {
                at,
                key,
                files,
                filter: String::new(),
            });
        }
    }

    fn form(&mut self, ui: &mut Ui, root: &std::path::Path) {
        let tab = self.tab;
        if let Some(why) = &self.pages[tab].error {
            let text = format!(
                "The map's definition of this item is invalid ({why}), so it does nothing in play. Showing the default; apply to replace it."
            );
            ui.add(
                egui::Label::new(
                    egui::RichText::new(text).color(Color32::from_rgb(0xE5, 0x73, 0x73)),
                )
                .wrap(),
            );
        }
        let s = |min, max, step, decimals, suffix| Spin {
            suffix,
            ..Spin::new(min, max, step, decimals)
        };
        line(ui, &mut self.pages[tab], In::Item, "Name:", "name", "");
        choice(ui, &mut self.pages[tab], In::Item, "Type:", "kind", &KINDS);
        self.file(
            ui,
            root,
            In::Item,
            "World sprite:",
            "world_sprite",
            "60×60 world / pickup sprite",
            true,
        );
        self.file(
            ui,
            root,
            In::Item,
            "HUD sprite:",
            "hud_sprite",
            "sprite held in the player's view",
            true,
        );
        choice(
            ui,
            &mut self.pages[tab],
            In::Item,
            "HUD position:",
            "hud_align",
            &ALIGNS,
        );
        number(
            ui,
            &mut self.pages[tab],
            In::Item,
            "HUD height:",
            "hud_height",
            s(1.0, 600.0, 10.0, 1, " px"),
        );
        ui.add_space(4.0);
        let accent = qt::p().accent;
        let title = |ui: &mut Ui, t: &str| {
            ui.label(egui::RichText::new(t).font(qt::bold(ui)).color(accent))
        };
        if self.pages[tab].text(In::Item, "kind") == "weapon" {
            title(ui, "Weapon");
            let p = &mut self.pages[tab];
            choice(ui, p, In::Weapon, "Mode:", "mode", &MODES);
            let mode = p.text(In::Weapon, "mode");
            let fires = mode != "none";
            enabled_rows(ui, fires, |ui| {
                number(
                    ui,
                    p,
                    In::Weapon,
                    "Damage:",
                    "damage",
                    s(0.0, 100000.0, 1.0, 0, ""),
                );
                number(
                    ui,
                    p,
                    In::Weapon,
                    "Range:",
                    "range",
                    s(1.0, 100000.0, 100.0, 1, " units"),
                );
                number(
                    ui,
                    p,
                    In::Weapon,
                    "Cooldown:",
                    "cooldown",
                    s(0.0, 60.0, 0.05, 2, " s"),
                );
                number(
                    ui,
                    p,
                    In::Weapon,
                    "Pellets:",
                    "pellets",
                    s(1.0, 64.0, 1.0, 0, ""),
                );
                number(
                    ui,
                    p,
                    In::Weapon,
                    "Spread:",
                    "spread",
                    s(0.0, 45.0, 0.5, 1, "°"),
                );
            });
            choice(ui, p, In::Weapon, "Uses:", "ammo_type", &AMMO_TYPES);
            number(
                ui,
                p,
                In::Weapon,
                "Ammo on first pickup:",
                "ammo",
                s(0.0, 100000.0, 1.0, 0, ""),
            );
            enabled_rows(ui, fires, |ui| {
                number(
                    ui,
                    &mut self.pages[tab],
                    In::Weapon,
                    "Ammo per shot (0 = infinite):",
                    "ammo_per_shot",
                    s(0.0, 1000.0, 1.0, 0, ""),
                );
                self.file(ui, root, In::Weapon, "Sound:", "sound", "(silent)", false);
                number(
                    ui,
                    &mut self.pages[tab],
                    In::Weapon,
                    "Noise (monster hearing):",
                    "noise",
                    s(0.0, 10.0, 0.1, 2, ""),
                );
                self.file(
                    ui,
                    root,
                    In::Weapon,
                    "Muzzle flash:",
                    "muzzle_flash",
                    "(no flash)",
                    false,
                );
            });
            enabled_rows(ui, mode == "projectile", |ui| {
                number(
                    ui,
                    &mut self.pages[tab],
                    In::Weapon,
                    "Projectile speed:",
                    "projectile_speed",
                    s(1.0, 100000.0, 50.0, 1, " units/s"),
                );
            });
            return;
        }
        title(ui, "Pickup");
        let p = &mut self.pages[tab];
        choice(ui, p, In::Pickup, "Collect on:", "activation", &ACTIVATIONS);
        choice(ui, p, In::Pickup, "Effect:", "effect", &EFFECTS);
        match p.text(In::Pickup, "effect").as_str() {
            "weapon" => {
                let options: Vec<(&str, &str)> = self
                    .names
                    .iter()
                    .map(String::as_str)
                    .zip(ITEM_IDS)
                    .collect();
                choice(ui, p, In::Pickup, "Gives weapon:", "item_id", &options);
            }
            "key" => {
                let mut t = p.text(In::Pickup, "key_name");
                let keys: Vec<String> = fio_app::forms::KEY_LABELS
                    .iter()
                    .map(|k| k.0.to_string())
                    .collect();
                let was = t.clone();
                field(ui, "Key:", 28.0, |ui, r| {
                    let mut at = ui.new_child(egui::UiBuilder::new().max_rect(r));
                    crate::io_ui::editable_combo(
                        &mut at,
                        sid("item-key"),
                        &mut t,
                        &keys,
                        r.width(),
                        false,
                    );
                });
                if t != was {
                    p.map(In::Pickup).insert("key_name", Value::Str(t));
                }
            }
            _ => number(
                ui,
                p,
                In::Pickup,
                "Amount:",
                "amount",
                s(0.0, 100000.0, 1.0, 0, ""),
            ),
        }
        let mut on = p.map(In::Pickup).get("respawns").is_some_and(Value::truthy);
        field(ui, "", 26.0, |ui, r| {
            qt::check(ui, r, sid("item-respawns"), &mut on, "Respawns")
        });
        p.map(In::Pickup).insert("respawns", Value::Bool(on));
        number(
            ui,
            p,
            In::Pickup,
            "Respawn after:",
            "respawn_time",
            s(0.0, 3600.0, 1.0, 1, " s"),
        );
    }

    /// A page's definition as it is written: the text trimmed, and a weapon
    /// named only by a pickup that gives one.
    fn written(&self, page: usize) -> Map {
        let mut d = self.pages[page].d.clone();
        let trim = |m: &mut Map, keys: &[&str]| {
            for k in keys {
                if let Some(t) = m
                    .get(k)
                    .and_then(Value::as_str)
                    .map(|t| t.trim().to_string())
                {
                    m.insert(*k, Value::Str(t));
                }
            }
        };
        trim(&mut d, &["name", "world_sprite", "hud_sprite"]);
        if let Some(w) = d.get_mut("weapon").and_then(Value::as_object_mut) {
            trim(w, &["sound", "muzzle_flash"]);
        }
        if let Some(p) = d.get_mut("pickup").and_then(Value::as_object_mut) {
            trim(p, &["key_name"]);
            let gives = p.get("effect").and_then(Value::as_str) == Some("weapon");
            let id = p.get("item_id").and_then(Value::as_str).unwrap_or_default();
            let id = match (gives, id) {
                (false, _) => "",
                (true, "") => ITEM_IDS[0],
                (true, id) => id,
            };
            let id = id.to_string();
            p.insert("item_id", Value::Str(id));
        }
        d
    }
}

/// `f`'s rows greyed out unless `on`.
fn enabled_rows(ui: &mut Ui, on: bool, f: impl FnOnce(&mut Ui)) {
    ui.add_enabled_ui(on, f);
}

impl App {
    pub(crate) fn open_custom_items(&mut self) {
        if self.ui.items.is_some() {
            return;
        }
        self.sim_home();
        let w = &self.ed.world;
        let page = |i| {
            let (d, error) = ci::definition(w, i);
            Page {
                shown: error.is_none().then(|| d.clone()),
                d,
                error,
            }
        };
        let pages = [page(0), page(1)];
        let reg = items::ItemRegistry::from_level(w.level_value("items"));
        let names = ITEM_IDS
            .iter()
            .map(|id| {
                reg.resolve(id)
                    .map_or_else(|| id.to_string(), |i| i.name.clone())
            })
            .collect();
        self.ui.items = Some(ItemsWin {
            pages,
            tab: 0,
            names,
            refused: None,
            picker: None,
            pictures: HashMap::new(),
        });
    }

    pub(crate) fn items_window(&mut self, ctx: &egui::Context) {
        if self.playing() {
            return;
        }
        let Some(mut win) = self.ui.items.take() else {
            return;
        };
        let mut open = true;
        let (mut ok, mut apply, mut cancel) = (false, false, false);
        let at = self.beside_3d(ctx, vec2(W, 700.0));
        egui::Window::new("Custom Items").open(&mut open).collapsible(false).resizable(false).default_pos(at).show_dialog(ctx, |ui| {
            ui.set_width(W);
            note(
                ui,
                "Custom 1 and Custom 2 are item slots this world can redefine. Props that give one (Collect as: Item) \
                 show and give what it is here.",
            );
            let titles = [0, 1].map(|i| ci::slot_title(i, &win.pages[i].text(In::Item, "name")));
            let h = qt::tab_bar(ui, ui.cursor().min, sid("item-tabs"), &[&titles[0], &titles[1]], &mut win.tab);
            ui.allocate_exact_size(vec2(W, h + 4.0), Sense::hover());
            let tall = (ctx.content_rect().height() - 260.0).max(240.0);
            egui::ScrollArea::vertical().max_height(tall).show(ui, |ui| win.form(ui, &self.root));
            if let Some(why) = &win.refused {
                ui.add(egui::Label::new(egui::RichText::new(why).color(Color32::from_rgb(0xE5, 0x73, 0x73))).wrap());
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ok = button(ui, "OK", true).clicked();
                apply = button(ui, "Apply", false).clicked();
                cancel = button(ui, "Cancel", false).clicked();
                if button(ui, "Reset to Default", false).clicked() {
                    win.pages[win.tab].d = items::default_definition(ci::slot(win.tab));
                }
            });
        });
        if let Some(p) = &mut win.picker {
            use crate::asset_pick::Other;
            let sound = p.key == "sound";
            let other = match sound {
                true => Other {
                    inside: &["assets/sounds/"],
                    ..Other::new("Sound Files", SOUNDS, "assets/sounds")
                },
                false => Other::new("Images", IMAGES, "assets/sprites"),
            };
            match crate::cutscene_wizard_ui::pick_file(
                ctx,
                "Choose file",
                &p.files,
                &mut p.filter,
                Some((&self.root, other)),
            ) {
                Some(Some(file)) => {
                    let file = if sound {
                        file.trim_start_matches("assets/sounds/").to_string()
                    } else {
                        file
                    };
                    let (at, key) = (p.at, p.key);
                    win.pages[win.tab].map(at).insert(key, Value::Str(file));
                    win.picker = None;
                }
                Some(None) => win.picker = None,
                None => {}
            }
        } else {
            cancel |= ctx.input(|i| i.key_pressed(egui::Key::Escape));
        }
        if ok || apply {
            // Both are checked before either is written.
            let written = [win.written(0), win.written(1)];
            let bad = (0..2).find_map(|i| {
                items::compile_definition(ci::slot(i), &written[i])
                    .err()
                    .map(|e| (i, e))
            });
            win.refused = None;
            if let Some((i, why)) = bad {
                let name = win.pages[i].text(In::Item, "name");
                win.refused = Some(format!(
                    "{}: {why}",
                    ci::slot_title(i, if name.trim().is_empty() { "?" } else { &name })
                ));
                win.tab = i;
                ok = false;
            } else {
                let changed: Vec<(usize, Map)> = written
                    .iter()
                    .enumerate()
                    .filter(|(i, d)| win.pages[*i].shown.as_ref() != Some(*d))
                    .map(|(i, d)| (i, d.clone()))
                    .collect();
                if let Some(c) = ci::command(&self.ed.world, &changed) {
                    self.edit(c);
                }
                for (i, d) in changed {
                    win.names[ci::slot(i)] = d
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();
                    win.pages[i].shown = Some(d);
                    win.pages[i].error = None;
                }
            }
        }
        if open && !ok && !cancel {
            self.ui.items = Some(win);
        }
    }
}
