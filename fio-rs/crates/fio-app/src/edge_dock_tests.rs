//! Edge cases of floating panels. Each fails until its fault is mended, so
//! all are ignored.

use super::fit_float;
use egui::{pos2, vec2, Rect};

#[test]
#[ignore = "edge case: the window made lower than a panel's title bar while a panel floats: crash"]
fn a_floating_panel_survives_a_very_low_window() {
    let panel = Rect::from_min_size(pos2(200.0, 100.0), vec2(300.0, 400.0));
    fit_float(
        panel,
        Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 29.0)),
    );
}

#[test]
#[ignore = "edge case: the window made very narrow while a panel floats: crash"]
fn a_floating_panel_survives_a_very_narrow_window() {
    let panel = Rect::from_min_size(pos2(200.0, 100.0), vec2(300.0, 400.0));
    fit_float(
        panel,
        Rect::from_min_size(pos2(0.0, 0.0), vec2(79.0, 800.0)),
    );
}
