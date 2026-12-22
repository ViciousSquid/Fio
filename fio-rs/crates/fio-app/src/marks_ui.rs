//! What the 2D views write and draw over their pictures: the entities'
//! names and radii (`View2D._draw_entity_label` and the others' labels),
//! and the arrows that travel along the I/O links.

use egui::{pos2, vec2, Align2, Color32, FontId, Rect};
use fio_app::view2d::View2D;
use fio_app::view_links::Kind;
use fio_app::view_marks::{look, ViewMarks};

/// Qt's 8 point text at 96 dpi.
const SMALL: f32 = 8.0 * 4.0 / 3.0;

fn colour(c: [u8; 4]) -> Color32 {
    Color32::from_rgba_unmultiplied(c[0], c[1], c[2], c[3])
}

/// The names under the entities, beside the path nodes and portals, and the
/// radii at the circles' edges, where they are in `rect`.
pub(crate) fn labels(painter: &egui::Painter, marks: &ViewMarks, view: usize, v: &View2D, c: [f64; 2], rect: Rect, family: &egui::FontFamily) {
    let (a1, a2) = v.kind.axes();
    let font = FontId::new(SMALL, family.clone());
    // No text reaches further left of its start than this into the view.
    let near = Rect::from_min_max(rect.min - vec2(400.0, 20.0), rect.max + vec2(0.0, 20.0));
    for l in marks.labels() {
        if l.views & fio_app::view_marks::VIEWS[view] == 0 {
            continue;
        }
        let s = v.to_screen(c, [l.at[a1], l.at[a2]]);
        let z = v.zoom as f32;
        let at = pos2(s[0] as f32 + l.side[0] * l.half[a1] * z + l.px[0], s[1] as f32 + l.side[1] * l.half[a2] * z + l.px[1]);
        if !near.contains(at) {
            continue;
        }
        // Qt places text by its baseline.
        let at = at + vec2(0.0, SMALL * 0.25);
        painter.text(at, Align2::LEFT_BOTTOM, &*l.text, font.clone(), colour(l.colour));
        if l.bold {
            painter.text(at + vec2(0.4, 0.0), Align2::LEFT_BOTTOM, &*l.text, font.clone(), colour(l.colour));
        }
    }
}
