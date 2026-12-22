//! Which editing tool is in hand (`set_tool_mode`, `set_component_mode`,
//! `cycle_component_mode`, `toggle_clip_mode`), its keys, and what Escape
//! backs out of (`handle_escape`).

use egui::{Key, Modifiers};
use fio_editor::component::ComponentMode;
use fio_editor::gesture::Tool;
use fio_editor::handles::Held;
use fio_editor::Command;

use crate::App;

impl App {
    /// The Select or Brush tool, leaving whatever tool had the views.
    pub(crate) fn set_tool(&mut self, tool: Tool) {
        self.ui.tool = tool;
        if self.ed.manip.clip.is_some() {
            self.edit_now(Command::SetClipMode(false));
        }
        if self.ed.rotate_mode {
            self.edit_now(Command::SetRotateMode(false));
        }
        if self.ed.manip.mode != ComponentMode::Object {
            self.edit_now(Command::SetComponentMode(ComponentMode::Object));
        }
        self.ui.status = match tool {
            Tool::Select => "Select tool — drag a box to select, click empty to deselect",
            _ => "Brush tool — drag in a 2D view to create geometry; Shift+click selects a brush",
        }
        .into();
    }

    /// Vertices, edges or faces of the selected brushes, or whole objects.
    pub(crate) fn set_component_mode(&mut self, mode: ComponentMode) {
        if mode != ComponentMode::Object {
            self.set_sculpting(false);
        }
        self.edit(Command::SetComponentMode(mode));
    }

    /// Q: Select, Brush, Vertex, Edge, Face, and round.
    pub(crate) fn cycle_tool(&mut self) {
        match (self.ed.manip.mode, self.ui.tool) {
            (ComponentMode::Object, Tool::Select) => self.set_tool(Tool::Brush),
            (ComponentMode::Object, _) => self.set_component_mode(ComponentMode::Vertex),
            (ComponentMode::Vertex, _) => self.set_component_mode(ComponentMode::Edge),
            (ComponentMode::Edge, _) => self.set_component_mode(ComponentMode::Face),
            (ComponentMode::Face, _) => self.set_tool(Tool::Select),
        }
    }

    pub(crate) fn toggle_clip(&mut self) {
        let on = self.ed.manip.clip.is_none();
        self.set_sculpting(false);
        self.edit(Command::SetClipMode(on));
    }

    /// `set_connection_links_enabled`: kept in the settings.
    pub(crate) fn toggle_connections(&mut self) {
        let on = !self.ui.settings.show_connections;
        self.ui.settings.show_connections = on;
        let said = self.ui.settings.save_key("Display", "show_connections", if on { "True" } else { "False" });
        self.ui.status = match said {
            Ok(_) => format!("Connection Links: {}", if on { "ON" } else { "OFF" }),
            Err(e) => format!("Connection Links: could not save settings.ini: {e}"),
        };
    }

    /// The tools' keys while editing. What Escape was for, if anything, is
    /// done here; Face Mode's and the rotate tool's own follow.
    pub(crate) fn tool_keys(&mut self, ui: &mut egui::Ui) {
        let k = |m: Modifiers, key: Key| ui.input_mut(|i| i.consume_key(m, key));
        for (key, mode) in [(Key::Num3, ComponentMode::Vertex), (Key::Num4, ComponentMode::Edge), (Key::Num5, ComponentMode::Face)] {
            if k(Modifiers::NONE, key) {
                self.set_component_mode(mode);
            }
        }
        if (k(Modifiers::SHIFT, Key::A)) || k(Modifiers::NONE, Key::Num1) {
            self.set_tool(Tool::Select);
        }
        if (k(Modifiers::SHIFT, Key::B)) || k(Modifiers::NONE, Key::Num2) {
            self.set_tool(Tool::Brush);
        }
        if k(Modifiers::NONE, Key::X) {
            self.toggle_clip();
        }
        if k(Modifiers::COMMAND, Key::K) {
            self.begin_link();
        }
        if self.ed.manip.clip.is_some() {
            for (m, split) in [(Modifiers::SHIFT, true), (Modifiers::NONE, false)] {
                if k(m, Key::Enter) {
                    self.edit(Command::ApplyClip { split });
                }
            }
        }
        let esc = ui.input(|i| i.key_pressed(Key::Escape));
        if !esc || self.looking() {
            return;
        }
        let used = if self.ui.link.take().is_some() || self.drop_terrain_pull() {
            true
        } else if self.ed.held().is_some() {
            self.edit(Command::CancelHeld);
            self.ui.press3 = None;
            self.ui.pressing = None;
            true
        } else if self.ed.rotate_mode {
            false
        } else if let Some(c) = &self.ed.manip.clip {
            let begun = c.a.is_some();
            self.edit(if begun { Command::ClearClip } else { Command::SetClipMode(false) });
            true
        } else if self.ed.manip.mode != ComponentMode::Object {
            self.set_component_mode(ComponentMode::Object);
            true
        } else if self.ui.assets.face_mode || self.ed.selection.is_empty() {
            false
        } else {
            self.edit(Command::Select(Vec::new()));
            true
        };
        if used {
            ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        }
    }

    /// Whether copies follow the cursor.
    pub(crate) fn carrying(&self) -> bool {
        matches!(self.ed.held(), Some(Held::Carry { .. }))
    }
}
