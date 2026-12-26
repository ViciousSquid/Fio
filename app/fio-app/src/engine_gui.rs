//! The engine's own GUIs: Sysmon and Position. They are `.fiogui` files of
//! `assets/gui`, made and changed in the GUI Editor like any other, and drawn
//! over the 3D view as a GUI of the map on the player's screen is
//! (`gui_over.rs`), in the editor and in Play.
//!
//! What they have beyond a GUI of the map:
//! * they are as large as their canvas, a point to a unit, and lie where
//!   they were last moved to;
//! * an element's `does`: `move` (dragged, it moves the GUI), `fold`, or
//!   `close`; its `tip`: what is said while the mouse is held over it;
//! * the fill or border `header` is the colour of the interface's headers;
//! * their `{engine.key}` and `{camera.key}` are the caller's to give.
//!
//! Nothing here reaches the simulation, and a hidden one costs nothing.

use std::path::Path;
use std::sync::Arc;

use egui::{vec2, CursorIcon, Rect, Sense};
use fio_json::{Map, Value};
use fio_logic::StateValue;
use fio_sim::gui::{self, ElementView, Lookup};
use fio_sim::gui_edit;
use fio_sim::gui_on_screen::ScreenGui;

use crate::gui_over::GuiOver;

/// How far from the view's edges it keeps, in points.
const EDGE: f32 = 5.0;
/// The files as they came with Fio, for a project that has none.
const FILES: [(&str, &str); 3] = [
    ("sysmon", include_str!("../../../assets/gui/sysmon.fiogui")),
    (
        "sysmon_folded",
        include_str!("../../../assets/gui/sysmon_folded.fiogui"),
    ),
    ("pos", include_str!("../../../assets/gui/pos.fiogui")),
];

/// What the mouse asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asked {
    Fold,
    Close,
}

/// `{store.key}` by a function.
pub struct Values<'a>(pub &'a dyn Fn(&str, &str) -> Option<String>);

impl Lookup for Values<'_> {
    fn get(&self, store: &str, key: &str) -> Option<StateValue> {
        (self.0)(store, key).map(StateValue::Str)
    }
}

/// How it is to be shown.
pub struct Place<'a> {
    /// The view it is over.
    pub view: Rect,
    /// The mouse is free to use it.
    pub free: bool,
    /// The colour called `header`.
    pub header: [u8; 3],
    pub root: &'a Path,
}

/// One of them.
#[derive(Default)]
pub struct EngineGui {
    /// Which file it is read from; empty: none yet.
    name: &'static str,
    file: Map,
    header: Option<[u8; 3]>,
    layout: Arc<Map>,
    views: Arc<Vec<ElementView>>,
    /// Its place in the view, once it was moved.
    pub at: Option<[f32; 2]>,
}

fn read(name: &str, root: &Path) -> Map {
    let own = root
        .join(gui_edit::GUI_FOLDER)
        .join(format!("{name}{}", gui_edit::GUI_FILE_EXTENSION));
    let own = std::fs::read(own).ok();
    let own = own.and_then(|d| gui_edit::layout_from_gui_file(&d).ok());
    own.unwrap_or_else(|| {
        let built_in = FILES.iter().find(|f| f.0 == name).map_or("", |f| f.1);
        gui_edit::layout_from_gui_file(built_in.as_bytes()).unwrap_or_default()
    })
}

fn word<'a>(e: &'a Map, key: &str) -> &'a str {
    e.get(key).and_then(Value::as_str).unwrap_or_default()
}

impl EngineGui {
    /// Its file is read again when it is next shown.
    pub fn anew(&mut self, over: &mut GuiOver) {
        if !self.name.is_empty() {
            over.forget_alone(self.name);
        }
        (self.name, self.header) = ("", None);
    }

    fn be(&mut self, name: &'static str, header: [u8; 3], root: &Path, over: &mut GuiOver) {
        if self.name != name {
            self.anew(over);
            (self.name, self.file) = (name, read(name, root));
        }
        if self.header != Some(header) {
            self.header = Some(header);
            let mut layout = self.file.clone();
            for e in gui::elements_mut(&mut layout).into_iter().flatten() {
                let Value::Object(e) = e else { continue };
                for key in ["fill", "border"] {
                    if word(e, key) == "header" {
                        e.insert(key, gui_edit::rgb(header));
                    }
                }
            }
            self.layout = Arc::new(layout);
        }
    }

    /// Show the GUI `name` with its `values`. `start`: where it is at first,
    /// for its size.
    pub fn show(
        &mut self,
        name: &'static str,
        ui: &mut egui::Ui,
        over: &mut GuiOver,
        place: &Place<'_>,
        values: &dyn Lookup,
        start: impl Fn(egui::Vec2) -> [f32; 2],
    ) -> (Rect, Option<Asked>) {
        self.be(name, place.header, place.root, over);
        let views = gui::resolve(&self.layout, values);
        if *self.views != views {
            self.views = Arc::new(views);
        }
        let (view, (w, h)) = (place.view, gui::canvas_size(&self.layout));
        let size = vec2(w as f32, h as f32);
        // Within the view, which may have shrunk since.
        let clamp = |[x, y]: [f32; 2]| {
            [
                x.min(view.width() - size.x - EDGE).max(EDGE),
                y.min(view.height() - size.y - EDGE).max(EDGE),
            ]
        };
        let [x, y] = clamp(self.at.unwrap_or_else(|| start(size)));
        let panel = Rect::from_min_size(view.min + vec2(x, y), size);
        let (mut asked, mut lit) = (None, None);
        if place.free {
            let id = ui.scope_id().with(("engine gui", name));
            // Clicks land on it, not on the view under it.
            ui.interact(panel, id, Sense::click_and_drag());
            for (i, e) in gui::elements(&self.layout).iter().enumerate() {
                let Some(e) = e.as_object().filter(|_| self.views[i].shown) else {
                    continue;
                };
                let (does, tip) = (word(e, "does"), word(e, "tip"));
                if does.is_empty() && tip.is_empty() {
                    continue;
                }
                let (x, y, w, h) = gui::element_rect(e);
                let r = Rect::from_min_size(
                    panel.min + vec2(x as f32, y as f32),
                    vec2(w as f32, h as f32),
                );
                let sense = match does {
                    "move" => Sense::drag(),
                    "" => Sense::hover(),
                    _ => Sense::click(),
                };
                let mut on = ui.interact(r, id.with(i), sense);
                if !tip.is_empty() {
                    on = on.on_hover_text(gui::format_text(tip, Some(values)));
                }
                match does {
                    "move" if on.dragged() => {
                        let d = on.drag_delta();
                        self.at = Some(clamp([panel.min.x - view.min.x + d.x, panel.min.y - view.min.y + d.y]));
                    }
                    "fold" | "close" => {
                        if on.hovered() {
                            lit = Some((0.0, 0.0, i));
                        }
                        if on.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                            asked = Some(if does == "fold" { Asked::Fold } else { Asked::Close });
                        }
                    }
                    _ => {}
                }
            }
        }
        let g = ScreenGui::alone(name, self.layout.clone(), self.views.clone(), lit);
        over.draw_alone(&ui.painter_at(view), panel, &g, place.root);
        (panel, asked)
    }

    /// All that it says now, element by element.
    pub fn said(&self) -> Vec<String> {
        let shown = self.views.iter().filter(|v| v.shown && !v.text.is_empty());
        shown.map(|v| v.text.clone()).collect()
    }

    /// Where the element `name` is on it.
    pub fn place_of(&self, name: &str) -> Option<Rect> {
        let i = gui::find_element(&self.layout, name)?;
        let (x, y, w, h) = gui::element_rect(gui::elements(&self.layout)[i].as_object()?);
        Some(Rect::from_min_size(egui::pos2(x as f32, y as f32), vec2(w as f32, h as f32)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each file is there, is a GUI, and says only what there is to say.
    #[test]
    fn the_files_are_guis() {
        for (name, text) in FILES {
            let layout = gui_edit::layout_from_gui_file(text.as_bytes()).unwrap();
            let does: Vec<&str> = gui::elements(&layout)
                .iter()
                .map(|e| word(e.as_object().unwrap(), "does"))
                .filter(|d| !d.is_empty())
                .collect();
            assert_eq!(does.first(), Some(&"move"), "{name}");
            assert_eq!(does.last(), Some(&"close"), "{name}");
            for (store, key) in gui::layout_bindings(&layout) {
                assert!(matches!(&*store, "engine" | "camera"), "{name}: {store}.{key}");
            }
        }
    }
    /// Every figure of Sysmon is on it, and it is small (owner: "too large,
    /// not compact enough").
    #[test]
    fn sysmon_shows_every_figure_and_is_small() {
        let read = |name: &str| read(name, Path::new("/nowhere"));
        let layout = read("sysmon");
        let said = gui::layout_bindings(&layout);
        for l in crate::sysmon::lines(None, Default::default()) {
            for key in [l.key.to_string(), format!("{}_name", l.key)] {
                assert!(said.iter().any(|b| b.1 == key), "{key}");
            }
        }
        assert!(["ms", "fps", "tps"].iter().all(|k| said.iter().any(|b| b.1 == **k)));
        let (w, h) = gui::canvas_size(&layout);
        assert!(w <= 180 && h < 180);
        assert!(gui::canvas_size(&read("sysmon_folded")).1 < 50);
    }
}
