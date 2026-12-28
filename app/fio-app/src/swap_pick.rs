//! Picking a LogicSwap's targets in the views. While it is on, a click on a
//! thing makes it a target, and a click on a target takes it off again; the
//! LogicSwap stays selected. "Pick targets" in the 3D view's toolbar and on
//! its page start it; they, Esc and a right click end it.

use egui::{pos2, vec2, Color32, Pos2, Rect, Stroke};
use fio_editor::Command;
use fio_json::Value;
use fio_world::{Handle, Kind, ObjectRef};

use crate::App;

const TARGET: Color32 = Color32::from_rgb(0x64, 0xdc, 0x78);
const OTHER: Color32 = Color32::from_rgb(0xf0, 0x80, 0x00);
/// So many targets are marked in a view, at most.
const MARKED: usize = 400;

impl App {
    /// The LogicSwap that is selected, alone.
    pub(crate) fn swap_selected(&self) -> Option<Handle> {
        let [ObjectRef::Thing(h)] = self.ed.selection[..] else {
            return None;
        };
        let things = &self.ed.world.things;
        let row = things.row(h).filter(|_| !self.playing())?;
        (things.kinds[row] == Kind::LogicSwap).then_some(h)
    }

    /// The one whose targets are being picked. It ends with its selection.
    pub(crate) fn swap_picking(&self) -> Option<Handle> {
        self.ui
            .swap
            .picks
            .filter(|h| self.swap_selected() == Some(*h))
    }

    pub(crate) fn swap_pick(&mut self, on: bool) {
        self.ui.swap.picks = self.swap_selected().filter(|_| on);
        if self.ui.swap.picks.is_some() {
            self.ui.status =
                "Click things in a view to add them or take them off. Esc ends.".into();
        }
    }

    /// Its targets as they are listed.
    fn swap_targets(&self, h: Handle) -> Vec<String> {
        let things = &self.ed.world.things;
        let own = things.row(h).map(|r| &things.props[r]);
        own.map_or(Vec::new(), |p| fio_logic::swap::Swap::of(p).targets)
    }

    /// A target it is no longer, or is now.
    pub(crate) fn swap_pick_at(&mut self, h: Handle, o: ObjectRef) {
        let mut ids = self.swap_targets(h);
        let id = self.uuid_of(o);
        match ids.iter().position(|t| *t == id) {
            Some(at) => {
                ids.remove(at);
                self.edit(Command::SetThingProperty {
                    thing: h,
                    key: "targets".into(),
                    value: Value::Array(ids.into_iter().map(Value::Str).collect()),
                });
            }
            None => self.edit(Command::SwapThese(vec![o, ObjectRef::Thing(h)])),
        }
    }

    /// The picker over one view: `at` is where an object is on the screen,
    /// `under` what is under a point. Whether the left button is its own.
    pub(crate) fn swap_pick_over(
        &mut self,
        ui: &egui::Ui,
        rect: Rect,
        resp: &egui::Response,
        at: impl Fn(&App, ObjectRef) -> Option<Pos2>,
        under: impl Fn(&mut App, Pos2) -> Option<ObjectRef>,
    ) -> bool {
        let Some(h) = self.swap_picking() else {
            self.ui.swap.picks = None;
            return false;
        };
        // (Dragged, the right button looks about or pans.)
        if resp.secondary_clicked() {
            self.ui.swap.picks = None;
            self.ui.menu_skip = true;
            return true;
        }
        let ids = self.swap_targets(h);
        let p = ui.painter_at(rect);
        let mark = |c: Pos2, ink: Color32| {
            p.circle(
                c,
                7.0,
                Color32::from_black_alpha(150),
                Stroke::new(2.0, ink),
            );
        };
        for id in ids.iter().take(MARKED) {
            let o = self.ed.world.lookup_id(id);
            if let Some(c) = o.and_then(|o| at(self, o)).filter(|c| rect.contains(*c)) {
                mark(c, TARGET);
                let pen = Stroke::new(2.0, TARGET);
                p.line_segment([c + vec2(-3.0, 0.0), c + vec2(-1.0, 3.0)], pen);
                p.line_segment([c + vec2(-1.0, 3.0), c + vec2(3.5, -3.0)], pen);
            }
        }
        let point = ui.input(|i| i.pointer.latest_pos());
        let Some(point) = point.filter(|_| resp.contains_pointer()) else {
            return true;
        };
        ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
        let found = under(self, point).filter(|o| *o != ObjectRef::Thing(h));
        let can = found.is_some_and(|o| !self.ed.swappable(&[o]).is_empty());
        let Some(o) = found else { return true };
        let is = ids.contains(&self.uuid_of(o));
        let name = crate::swap_ui::name_of(&self.ed.world, o);
        let (words, ink) = match (can, is) {
            (false, _) => (format!("{name}: it cannot be swapped"), crate::nav_bar::DIM),
            (_, true) => (format!("{name}: click to take it off"), TARGET),
            _ => (format!("{name}: click to add it"), OTHER),
        };
        if let Some(c) = at(self, o).filter(|c| can && rect.contains(*c)) {
            p.circle_stroke(c, 11.0, Stroke::new(2.0, ink));
        }
        let g = p.layout_no_wrap(words, crate::qt::font(ui), ink);
        let to = point + vec2(16.0, 14.0);
        let to = pos2(to.x.min(rect.right() - g.size().x - 6.0), to.y);
        p.rect_filled(
            Rect::from_min_size(to, g.size()).expand(4.0),
            2.0,
            crate::nav_bar::NOTE_GROUND,
        );
        p.galley(to, g, ink);
        if can && resp.clicked() {
            self.swap_pick_at(h, o);
        }
        true
    }
}
