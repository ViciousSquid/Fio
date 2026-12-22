//! The Browse buttons' list of the project's assets, loose and packed
//! (`editor/asset_dialog.py`): a filter, the files, and the picture of the
//! one under the pointer (a model drawn, an image decoded small, on a
//! worker). Only the rows in view are laid out. "Other File..." takes one
//! from anywhere on the disk and brings it into the project.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use egui::{vec2, Align2, Id, Response, Sense, Ui};
use fio_app::asset_index::AssetIndex;
use fio_app::asset_thumbs::{cache_dir, decode_image, model_thumbnail, Picture};

use crate::file_dialog::{Answer, FileDialog, FileKind};
use crate::qt::ShowDialog;

/// The picture's pane, and the edge an image is decoded to.
const PANE: f32 = 192.0;
const EDGE: u32 = 384;
const LIST: egui::Vec2 = vec2(360.0, 380.0);

enum Slot {
    Drawing,
    /// `None`: it cannot be drawn.
    Ready(Option<egui::TextureHandle>),
}

#[derive(Default)]
struct Pick {
    filter: String,
    /// The file last pointed at.
    seen: String,
    index: Option<Arc<AssetIndex>>,
    slots: HashMap<String, Slot>,
    /// One picture is drawn at a time: a sweep over the list asks for the
    /// one it ends on.
    busy: bool,
    /// "Other File..." of the list with this id, and why the last one was
    /// not taken.
    other: Option<(Id, FileDialog)>,
    refused: Option<(Id, String)>,
}

/// What "Other File..." may choose, and where a copy of it goes.
#[derive(Clone, Copy)]
pub(crate) struct Other<'a> {
    pub kind: FileKind,
    pub into: &'a str,
    /// Where such a file may be: one there already is used in place.
    pub inside: &'a [&'a str],
}

impl<'a> Other<'a> {
    pub fn new(label: &'static str, extensions: &'static [&'static str], into: &'a str) -> Other<'a> {
        Other { kind: FileKind { label, extensions }, into, inside: &["assets/"] }
    }
}

type Shared = Arc<Mutex<Pick>>;

/// `preview_kind`: whether `rel` is a model, an image, or neither.
fn is_model(rel: &str) -> Option<bool> {
    match rel.rsplit_once('.')?.1.to_lowercase().as_str() {
        "obj" | "glb" => Some(true),
        "png" | "jpg" | "jpeg" | "bmp" | "gif" | "webp" | "tga" => Some(false),
        _ => None,
    }
}

fn draw(index: &AssetIndex, rel: &str) -> Option<Picture> {
    if is_model(rel)? {
        model_thumbnail(index, rel, &index.stamp(rel)?, &cache_dir())
    } else {
        decode_image(index, rel, EDGE)
    }
}

/// The list as a popup of `button`; the file chosen. `strip` is left off
/// the names shown.
pub(crate) fn popup(button: &Response, id: Id, root: &std::path::Path, files: &[String], current: &str, strip: &str, empty: &str, other: Other) -> Option<String> {
    let ctx = button.ctx.clone();
    let shared = shared(&ctx);
    if button.clicked() {
        // Read again: a file may have changed since it was last open.
        let mut p = shared.lock().unwrap();
        *p = Pick { seen: current.to_string(), ..Pick::default() };
    }
    let mut chosen = None;
    egui::Popup::menu(button).id(id).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        if files.is_empty() {
            ui.label(empty);
        } else {
            let pictures = files.iter().any(|f| is_model(f).is_some());
            ui.horizontal_top(|ui| {
                chosen = list(ui, &shared, files, current, strip, button.clicked());
                if pictures {
                    ui.add_space(6.0);
                    pane(ui, &shared, root);
                }
            });
        }
        let elsewhere = ui.button("Other File...").on_hover_text(OTHER_TIP).clicked();
        if elsewhere {
            choose_elsewhere(&ctx, id, root, other);
        }
        if chosen.is_some() || elsewhere {
            ui.close();
        }
    });
    chosen.or_else(|| from_disk(&ctx, id, root, other))
}

pub(crate) const OTHER_TIP: &str = "Take a file from anywhere: it is copied into the project's assets";

fn shared(ctx: &egui::Context) -> Shared {
    ctx.data_mut(|d| d.get_temp_mut_or_default::<Shared>(Id::unique("asset-pick")).clone())
}

/// "Other File..." of the list `id`: [`from_disk`] has what comes of it.
pub(crate) fn choose_elsewhere(ctx: &egui::Context, id: Id, root: &std::path::Path, other: Other) {
    let dir = root.join(other.into);
    let start = if dir.is_dir() { dir } else { root.join("assets") };
    shared(ctx).lock().unwrap().other = Some((id, FileDialog::open("Choose a File", &start, &[other.kind], Vec::new())));
}

/// Whether the list `id` waits for its dialog.
pub(crate) fn choosing_elsewhere(ctx: &egui::Context, id: Id) -> bool {
    let shared = shared(ctx);
    let p = shared.lock().unwrap();
    p.other.as_ref().is_some_and(|o| o.0 == id) || p.refused.as_ref().is_some_and(|r| r.0 == id)
}

/// The dialog of "Other File...", and its file brought into the project.
pub(crate) fn from_disk(ctx: &egui::Context, id: Id, root: &std::path::Path, other: Other) -> Option<String> {
    let shared = shared(ctx);
    let taken = shared.lock().unwrap().other.take_if(|(of, _)| *of == id);
    if let Some((_, mut dialog)) = taken {
        match dialog.show(ctx) {
            None => shared.lock().unwrap().other = Some((id, dialog)),
            Some(Answer::Cancelled) => {}
            Some(Answer::Chosen(path, _)) => match fio_app::asset_import::bring(root, &path, other.into, other.inside) {
                Ok(rel) => return Some(rel),
                Err(why) => shared.lock().unwrap().refused = Some((id, why)),
            },
        }
    }
    let why = shared.lock().unwrap().refused.clone().filter(|(of, _)| *of == id)?.1;
    let mut open = true;
    let mut ok = false;
    egui::Window::new("Choose a File").id(Id::unique("asset-refused")).open(&mut open).collapsible(false).resizable(false).show_dialog(ctx, |ui| {
        ui.label(why);
        ok = ui.button("OK").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape));
    });
    if ok || !open {
        shared.lock().unwrap().refused = None;
    }
    None
}

fn list(ui: &mut Ui, shared: &Shared, files: &[String], current: &str, strip: &str, opened: bool) -> Option<String> {
    let mut p = shared.lock().unwrap();
    let mut chosen = None;
    ui.vertical(|ui| {
        ui.set_width(LIST.x);
        let box_ = ui.add(egui::TextEdit::singleline(&mut p.filter).hint_text("Filter by name").desired_width(LIST.x));
        if opened {
            box_.request_focus();
        }
        let filter = p.filter.to_lowercase();
        let shown: Vec<&String> = files.iter().filter(|f| filter.is_empty() || f.to_lowercase().contains(&filter)).collect();
        if shown.is_empty() {
            ui.label("No file of that name.");
        }
        // A list opened on a file shows it.
        let at = opened.then(|| shown.iter().position(|f| *f == current)).flatten();
        let row = ui.spacing().interact_size.y;
        let mut area = egui::ScrollArea::vertical().max_height(LIST.y).auto_shrink([false, true]);
        if let Some(i) = at {
            area = area.vertical_scroll_offset((i as f32 - 5.0).max(0.0) * (row + ui.spacing().item_spacing.y));
        }
        area.show_rows(ui, row, shown.len(), |ui, rows| {
            let left = egui::Layout::top_down_justified(egui::Align::Min);
            ui.with_layout(left, |ui| for f in &shown[rows] {
                let name = f.strip_prefix(strip).unwrap_or(f);
                let on = *f == current || name == current;
                let r = ui.add(egui::Button::selectable(on, name).truncate().min_size(vec2(0.0, row)));
                if r.hovered() && p.seen != **f {
                    p.seen = f.to_string();
                }
                if r.clicked() {
                    chosen = Some(f.to_string());
                }
            });
        });
    });
    chosen
}

/// The picture of the file last pointed at (`_show_preview`).
fn pane(ui: &mut Ui, shared: &Shared, root: &std::path::Path) {
    let q = crate::qt::p();
    let (r, _) = ui.allocate_exact_size(vec2(PANE, PANE + 24.0), Sense::hover());
    let pic = egui::Rect::from_min_size(r.min, vec2(PANE, PANE));
    ui.painter().rect_filled(pic, 0.0, q.field_down);
    let mut p = shared.lock().unwrap();
    let rel = p.seen.clone();
    let say = |text: &str| {
        ui.painter().text(pic.center(), Align2::CENTER_CENTER, text, crate::qt::font(ui), q.dim);
    };
    if rel.is_empty() || is_model(&rel).is_none() {
        return say(if rel.is_empty() { "" } else { "No preview" });
    }
    let name = rel.rsplit('/').next().unwrap_or("").to_string();
    let named = pic.translate(vec2(0.0, PANE)).with_max_y(r.max.y);
    let f = crate::qt::font(ui);
    ui.painter_at(r).text(named.left_center() + vec2(0.0, 2.0), Align2::LEFT_CENTER, name, f, q.dim);
    match p.slots.get(&rel) {
        Some(Slot::Ready(Some(tex))) => {
            let s = tex.resolution_vec2();
            let s = s * (PANE / s.x.max(s.y)).min(4.0);
            let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
            ui.painter().image(tex.id(), egui::Rect::from_center_size(pic.center(), s), uv, egui::Color32::WHITE);
        }
        Some(Slot::Ready(None)) => say("Cannot draw this file"),
        Some(Slot::Drawing) => say("Drawing\u{2026}"),
        None => {
            say("Drawing\u{2026}");
            if !p.busy {
                p.busy = true;
                p.slots.insert(rel.clone(), Slot::Drawing);
                let index = p.index.clone();
                let (shared, ctx, root) = (shared.clone(), ui.ctx().clone(), root.to_path_buf());
                std::thread::spawn(move || {
                    let index = index.unwrap_or_else(|| Arc::new(AssetIndex::scan(&root)));
                    let made = draw(&index, &rel).map(|pic| {
                        let img = egui::ColorImage::from_rgba_unmultiplied([pic.w as usize, pic.h as usize], &pic.rgba);
                        ctx.load_texture(format!("pick:{rel}"), img, egui::TextureOptions::LINEAR)
                    });
                    let mut p = shared.lock().unwrap();
                    p.busy = false;
                    p.index = Some(index);
                    p.slots.insert(rel, Slot::Ready(made));
                    ctx.request_repaint();
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_kinds_and_pictures() {
        assert_eq!(is_model("assets/models/a.GLB"), Some(true));
        assert_eq!(is_model("assets/textures/a.gif"), Some(false));
        assert_eq!(is_model("assets/sounds/a.wav"), None);
        let index = AssetIndex::scan(&fio_diff::workspace_root().join(".."));
        // Loose or in a pack alike.
        let pic = draw(&index, "assets/textures/default.png").unwrap();
        assert!(pic.w <= EDGE && pic.w > 0);
        assert!(draw(&index, "assets/textures/not_there.png").is_none());
    }
}
