//! Recording navigation in Play: the bar over the game, the nodes left
//! behind on the floor, the small map, and what comes back to the map when
//! Play stops.

use crate::nav_ui::Record;
use crate::App;

pub(crate) struct Shown;

impl App {
    pub(crate) fn nav_record(&mut self, what: Record) {
        self.ui.nav.record_next = Some(what);
    }

    pub(crate) fn nav_play_view(&mut self, _ui: &mut egui::Ui, _view: egui::Rect) {}
}
