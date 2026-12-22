//! Big World's debug overlay in Play (`plugins/bigworld/plugin.py`
//! `_paint_debug`, `_paint_minimap`): the counts of what is live and a map
//! of the cells round the player, when the map's Big World Settings ask for
//! it ("Show debug overlay").
//!
//! Python's "Visual Horizon" and "Terrain Chunks" rows are not here: the
//! radius does not follow the view distance, and the terrain is not made of
//! streamed chunks. "On Disk" is this port's (`fio_sim::streaming::paging`).

use egui::{pos2, vec2, Align2, Color32, FontId, Painter, Rect, Stroke, StrokeKind};

use crate::App;

/// Cells each way round the player, and a cell's side in points.
const SPAN: i64 = 8;
const CELL: f32 = 12.0;
const PAD: f32 = 10.0;
const ROW: f32 = 16.0;

/// `f"{n:,}"`.
fn thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

impl App {
    /// Drawn over the Play view at `rect`.
    pub(crate) fn draw_big_world(&self, painter: &Painter, rect: Rect) {
        let Some(session) = &self.session else { return };
        let Some(streaming) = session.streaming.as_ref().filter(|s| s.config.show_cell_debug) else { return };
        let cells = &streaming.cells;
        let stats = cells.stats();
        let of = |(live, all): (usize, usize)| [thousands(live), thousands(all)];
        let ([brushes, all_brushes], [entities, all_entities], [lights, all_lights]) = (of(stats.brushes), of(stats.entities), of(stats.lights));
        let mut lines = vec![
            ("Player Cell", stats.player_cell.map_or_else(|| "-".to_string(), |c| format!("{}, {}", c.0, c.1))),
            ("Active Cells", cells.active_cells().len().to_string()),
            ("Loaded Cells", stats.loaded_cells.to_string()),
            ("Configured Radius", format!("{:.0}", streaming.config.activation_radius)),
            ("Effective Radius", format!("{:.0}", cells.activation_radius)),
            ("Active Brushes", brushes),
            ("Total Brushes", all_brushes),
            ("Active Entities", entities),
            ("Total Entities", all_entities),
            ("Active Lights", format!("{lights} / {all_lights}")),
        ];
        if let Some(disk) = session.paging(&self.ed.world) {
            lines.push(("On Disk", thousands(disk.away)));
        }

        let back = Color32::from_rgba_unmultiplied(10, 12, 20, 200);
        let edge = Stroke::new(1.0, Color32::from_rgb(120, 90, 200));
        // Below the top-left texts.
        let panel = Rect::from_min_size(rect.min + vec2(12.0, 90.0), vec2(230.0, PAD * 2.0 + ROW * (lines.len() + 1) as f32));
        painter.rect(panel, 0.0, back, edge, StrokeKind::Inside);
        let mut at = panel.min + vec2(PAD, PAD);
        let text = |at, text: &str, size, colour| {
            painter.text(at, Align2::LEFT_TOP, text, FontId::monospace(size), colour);
        };
        text(at, "BIG WORLD", 12.0, Color32::from_rgb(180, 150, 240));
        for (label, value) in &lines {
            at.y += ROW;
            text(at, label, 11.0, Color32::from_rgb(150, 150, 170));
            text(at + vec2(130.0, 0.0), value, 11.0, Color32::from_rgb(230, 230, 245));
        }

        // Top-down: the loaded cells, the active ones green, the player's ringed.
        let map = Rect::from_min_size(pos2(panel.min.x, panel.max.y + 8.0), egui::Vec2::splat((2 * SPAN + 1) as f32 * CELL));
        painter.rect(map, 0.0, back, edge, StrokeKind::Inside);
        let (px, pz) = stats.player_cell.unwrap_or((0, 0));
        let square = |x: i64, z: i64| {
            Rect::from_min_size(map.min + vec2(x as f32, z as f32) * CELL + vec2(1.0, 1.0), egui::Vec2::splat(CELL - 2.0))
        };
        for x in 0..=2 * SPAN {
            for z in 0..=2 * SPAN {
                let cell = (px - SPAN + x, pz - SPAN + z);
                if cells.has_cell(cell) {
                    let colour = if cells.active_cells().contains(&cell) {
                        Color32::from_rgba_unmultiplied(110, 200, 130, 230)
                    } else {
                        Color32::from_rgba_unmultiplied(60, 60, 80, 200)
                    };
                    painter.rect_filled(square(x, z), 0.0, colour);
                }
            }
        }
        painter.rect_stroke(square(SPAN, SPAN), 0.0, Stroke::new(1.0, Color32::from_rgb(255, 220, 120)), StrokeKind::Inside);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn numbers_have_commas() {
        assert_eq!([0, 999, 1000, 1234567].map(super::thousands), ["0", "999", "1,000", "1,234,567"]);
    }
}
