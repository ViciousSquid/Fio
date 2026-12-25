//! The 2D views' brush descriptions (`View2D.draw_brushes`): the type label
//! drawn inside a door, mover, trigger, physics, gravity, clip or nodraw
//! brush (TRIGGER / MOVER / DOOR / PHYSICS / GRAVITY DOWN / CLIP ...) and a
//! section with its name,
//! running along the brush's long side and turned with it, kept upright,
//! with a tiny arrow beside a mover's or door's label for the way it
//! travels; and the mover door's fill, half mover blue and half door orange
//! split on a diagonal through its centre. Pure arithmetic over screen
//! points, so it is tested without a window; the scene derives the text,
//! the motion and the halves with the brush, the view only places them.

use fio_editor::ViewKind;
use fio_geometry::py::py_float;
use fio_json::{Map, Value};

/// The label's largest and smallest point sizes (`TYPE_LABEL_POINTS`);
/// below the smallest it is left off.
pub const LABEL_POINTS: (u32, u32) = (10, 6);
/// The movement arrow's screen size and its gap from the label, in pixels
/// (`MOTION_ARROW`, `MOTION_GAP`).
pub const MOTION_ARROW: f64 = 9.0;
pub const MOTION_GAP: f64 = 6.0;
/// The mover door's halves (`_BRUSH_STYLE_COLOURS` mover and door fills,
/// the orange as strong as the blue).
pub const MOVER_DOOR_BLUE: [u8; 4] = [0, 120, 255, 50];
pub const MOVER_DOOR_ORANGE: [u8; 4] = [240, 128, 0, 50];

fn flag(rec: &Map, k: &str) -> bool {
    rec.get(k).is_some_and(Value::truthy)
}

pub use fio_geometry::gravity::parse_direction;

/// `view_2d.gravity_label`: GRAVITY and the way it pulls (ZERO-G below
/// `gravity_volumes.ZERO_G`), " (OFF)" while disabled.
pub fn gravity_label(rec: &Map) -> String {
    let down = match rec.get("gravity_direction") {
        None => Some([0.0, -1.0, 0.0]),
        v => parse_direction(v),
    }
    .unwrap_or([0.0, -1.0, 0.0]);
    let strength = match rec.get("gravity_strength") {
        None => 1.0,
        Some(v) => py_float(v).filter(|s| s.is_finite()).unwrap_or(1.0),
    };
    let name = fio_geometry::gravity::direction_name(down);
    let text = format!(
        "GRAVITY {}",
        if strength < 1e-3 {
            "ZERO-G".to_string()
        } else {
            name.to_uppercase()
        }
    );
    let enabled = match rec.get("gravity_enabled") {
        None => true,
        Some(Value::Str(s)) => !matches!(
            s.trim().to_lowercase().as_str(),
            "false" | "0" | "no" | "off" | ""
        ),
        Some(v) => v.truthy(),
    };
    if enabled {
        text
    } else {
        text + " (OFF)"
    }
}

/// SECTION and its name, " (OFF)" when Play starts with it off.
pub fn section_label(rec: &Map) -> String {
    let name = rec
        .get("name")
        .filter(|v| v.truthy())
        .map(fio_logic::pystr::py_str)
        .unwrap_or_default();
    let off = rec.get("section_on").is_some_and(|v| !v.truthy());
    format!("SECTION {name}").trim_end().to_string() + if off { " (OFF)" } else { "" }
}

/// The brush's type label, as `View2D.draw_brushes` joins it
/// (" / " between the kinds it is), or None for a plain brush.
pub fn label_text(rec: &Map) -> Option<String> {
    let mut parts: Vec<String> = Vec::new();
    if flag(rec, "is_gravity_volume") {
        parts.push(gravity_label(rec));
    }
    if flag(rec, "is_section") {
        parts.push(section_label(rec));
    }
    if flag(rec, "is_trigger") {
        parts.push("TRIGGER".into());
    }
    if flag(rec, "is_mover") {
        parts.push("MOVER".into());
    }
    if flag(rec, "is_door") {
        parts.push("DOOR".into());
    }
    if flag(rec, "is_physics") {
        parts.push("PHYSICS".into());
    }
    if let Some(tool) = fio_geometry::faces::solid_tool_kind(rec) {
        parts.push(if flag(rec, "collision_of") {
            "COLLISION".into()
        } else {
            tool.to_uppercase()
        });
    }
    (!parts.is_empty()).then(|| parts.join(" / "))
}

/// A direction as a view shows it (`_view_mark`): an arrow, the way it
/// points on screen (y down); out of the screen a dot, into it a cross.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SeenAs {
    Arrow(f64, f64),
    Dot,
    Cross,
}

/// The way a gravity volume pulls or a dolly zoom's walk runs, in each view.
#[derive(Clone, Debug, PartialEq)]
pub struct DirectionMark {
    pub colour: [u8; 4],
    pub seen: [SeenAs; 3],
}

/// `_view_mark(vector, view_type)`.
pub fn seen_as(v: [f64; 3], kind: ViewKind) -> SeenAs {
    let (a1, a2) = kind.axes();
    let (x, y) = (v[a1], v[a2] * screen_sign(kind));
    if x.abs() + y.abs() > 0.5 {
        let l = x.hypot(y);
        return SeenAs::Arrow(x / l, y / l);
    }
    // Out of the screen is right x up: from above +Y, from the front +Z,
    // and from the side -X.
    let towards = match kind {
        ViewKind::Top => v[1],
        ViewKind::Front => v[2],
        ViewKind::Side => -v[0],
    };
    if towards > 0.0 {
        SeenAs::Dot
    } else {
        SeenAs::Cross
    }
}

/// `gravity_view_mark` and `dolly_view_mark`: the marks on a brush.
pub fn direction_marks(rec: &Map) -> Vec<DirectionMark> {
    use fio_geometry::gravity;
    let mut out = Vec::new();
    let mut push = |v: [f64; 3], colour: [u8; 4]| {
        out.push(DirectionMark {
            colour,
            seen: ViewKind::ALL.map(|k| seen_as(v, k)),
        })
    };
    if flag(rec, "is_gravity_volume") {
        let strength = rec
            .get("gravity_strength")
            .map_or(Some(1.0), py_float)
            .filter(|s| s.is_finite())
            .unwrap_or(1.0);
        if strength >= 1e-3 {
            let down = rec
                .get("gravity_direction")
                .and_then(|v| parse_direction(Some(v)))
                .unwrap_or([0.0, -1.0, 0.0]);
            let alpha = if gravity::flag(rec.get("gravity_enabled"), true) {
                210
            } else {
                90
            };
            push(down, [200, 160, 255, alpha]);
        }
    }
    if flag(rec, "is_trigger") && flag(rec, "dolly_zoom") {
        let word = rec
            .get("dolly_direction")
            .map(fio_logic::pystr::py_str)
            .unwrap_or_default()
            .trim()
            .to_lowercase();
        let walk = match word.as_str() {
            "east" => Some([1.0, 0.0, 0.0]),
            "west" => Some([-1.0, 0.0, 0.0]),
            "north" => Some([0.0, 0.0, 1.0]),
            "south" => Some([0.0, 0.0, -1.0]),
            _ => None,
        };
        if let Some(v) = walk {
            push(v, [240, 128, 0, 220]);
        }
    }
    out
}

/// Whether the brush is drawn as a mover door (half blue, half orange):
/// a mover and a door with none of the looks that come first.
pub fn is_mover_door(rec: &Map) -> bool {
    flag(rec, "is_mover")
        && flag(rec, "is_door")
        && !flag(rec, "lock")
        && !flag(rec, "is_gravity_volume")
        && !flag(rec, "is_section")
        && !flag(rec, "is_trigger")
        && fio_geometry::faces::solid_tool_kind(rec).is_none()
        && rec.get("operation").and_then(Value::as_str) != Some("subtract")
        && !flag(rec, "is_fog")
}

/// Whether the outline is dashed while unselected (a trigger, fog,
/// gravity volume or section).
pub fn dashed(rec: &Map) -> bool {
    flag(rec, "is_trigger")
        || flag(rec, "is_fog")
        || flag(rec, "is_gravity_volume")
        || flag(rec, "is_section")
}

/// -1 where the view's screen y runs against its second world axis
/// (Front and Side: up the screen), else 1: world (view axes) to screen
/// orientation, scale apart.
pub fn screen_sign(kind: ViewKind) -> f64 {
    if kind.y_up() {
        -1.0
    } else {
        1.0
    }
}

/// `View2D.motion_on_screen`: which way a mover or door travels in this
/// view, as a screen angle in degrees (clockwise from the right), or None:
/// also when it moves along the view's depth. A mover door moves as its
/// mover does.
pub fn motion_on_screen(rec: &Map, kind: ViewKind) -> Option<f64> {
    let d: [f64; 3] = if flag(rec, "is_mover") {
        match rec.get("direction") {
            None => [0.0, 1.0, 0.0],
            Some(Value::Array(a)) if a.len() >= 3 => {
                [py_float(&a[0])?, py_float(&a[1])?, py_float(&a[2])?]
            }
            Some(_) => return None,
        }
    } else {
        fio_physics::travel::door_way(rec)
    };
    let norm = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    if norm == 0.0 || !norm.is_finite() {
        return None;
    }
    let (a1, a2) = kind.axes();
    let (sx, sy) = (d[a1] / norm, screen_sign(kind) * d[a2] / norm);
    (sx.hypot(sy) > 0.35).then(|| sy.atan2(sx).to_degrees())
}

/// `View2D.type_label_angle`: degrees to turn a label so it runs along the
/// longest edge of `outline` (screen points), kept upright: in [-90, 90).
pub fn label_angle(outline: &[[f64; 2]]) -> f64 {
    let (mut best, mut angle) = (-1.0, 0.0);
    for (i, a) in outline.iter().enumerate() {
        let b = outline[(i + 1) % outline.len()];
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let length = dx * dx + dy * dy;
        if length > best + 1e-6 {
            best = length;
            angle = dy.atan2(dx).to_degrees();
        }
    }
    while angle >= 90.0 {
        angle -= 180.0;
    }
    while angle < -90.0 {
        angle += 180.0;
    }
    angle
}

/// `View2D.brush_frame`: (centre, upright angle of the long side, extent
/// along it, extent across it) of a brush outline in screen points.
pub fn brush_frame(outline: &[[f64; 2]]) -> ([f64; 2], f64, f64, f64) {
    let angle = label_angle(outline);
    let n = outline.len() as f64;
    let c = [
        outline.iter().map(|p| p[0]).sum::<f64>() / n,
        outline.iter().map(|p| p[1]).sum::<f64>() / n,
    ];
    let (ux, uy) = (angle.to_radians().cos(), angle.to_radians().sin());
    let along = outline
        .iter()
        .map(|p| (p[0] - c[0]) * ux + (p[1] - c[1]) * uy);
    let across = outline
        .iter()
        .map(|p| -(p[0] - c[0]) * uy + (p[1] - c[1]) * ux);
    let span = |it: &mut dyn Iterator<Item = f64>| {
        let (lo, hi) = it.fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
            (lo.min(v), hi.max(v))
        });
        hi - lo
    };
    (
        c,
        angle,
        span(&mut along.into_iter()),
        span(&mut across.into_iter()),
    )
}

/// `_draw_mover_door_half`: a convex outline (screen-oriented points; any
/// uniform scale) cut on the line through its centre at 45 degrees to its
/// long side, rising left to right: (the blue half, the orange half below
/// and to the right of it). Both empty for a degenerate outline.
pub fn mover_door_halves(outline: &[[f64; 2]]) -> (Vec<[f64; 2]>, Vec<[f64; 2]>) {
    if outline.len() < 3 {
        return (Vec::new(), Vec::new());
    }
    let (c, angle, length, thickness) = brush_frame(outline);
    if length <= 0.0 || thickness <= 0.0 {
        return (Vec::new(), Vec::new());
    }
    // The separator (1, -1) in the brush's frame; its normal (1, 1) points
    // into the orange half; both turned by the frame's angle.
    let (cs, sn) = (angle.to_radians().cos(), angle.to_radians().sin());
    let k = std::f64::consts::FRAC_1_SQRT_2;
    let n = [(cs - sn) * k, (sn + cs) * k];
    let side = |p: [f64; 2]| (p[0] - c[0]) * n[0] + (p[1] - c[1]) * n[1];
    (clip(outline, |p| -side(p)), clip(outline, side))
}

/// The part of a convex polygon where `f >= 0` (Sutherland-Hodgman, one
/// plane).
fn clip(poly: &[[f64; 2]], f: impl Fn([f64; 2]) -> f64) -> Vec<[f64; 2]> {
    let mut out = Vec::new();
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
        let (fa, fb) = (f(a), f(b));
        if fa >= 0.0 {
            out.push(a);
        }
        if (fa >= 0.0) != (fb >= 0.0) {
            let t = fa / (fa - fb);
            out.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
        }
    }
    if out.len() < 3 {
        out.clear();
    }
    out
}

/// Where the label goes in a brush outline (screen pixels) and how big:
/// the centre, angle (degrees), the point size and whether the motion
/// arrow fits beside it; None when even the smallest size does not fit.
/// `measure(points)` gives the text's (width, height) in pixels at a size.
pub fn fit_label(
    outline: &[[f64; 2]],
    with_arrow: bool,
    measure: impl Fn(u32) -> (f64, f64),
) -> Option<LabelFit> {
    if outline.len() < 3 {
        return None;
    }
    let (c, angle, length, thickness) = brush_frame(outline);
    let mark = if with_arrow {
        MOTION_ARROW + MOTION_GAP
    } else {
        0.0
    };
    let rooms: &[f64] = if with_arrow { &[mark, 0.0] } else { &[0.0] };
    for &room in rooms {
        for points in (LABEL_POINTS.1..=LABEL_POINTS.0).rev() {
            let (w, h) = measure(points);
            if w + room <= length - 6.0 && h <= thickness {
                return Some(LabelFit {
                    centre: c,
                    angle,
                    points,
                    width: w,
                    arrow: room > 0.0,
                });
            }
        }
    }
    None
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LabelFit {
    pub centre: [f64; 2],
    pub angle: f64,
    pub points: u32,
    /// The text's width at `points`, in pixels.
    pub width: f64,
    pub arrow: bool,
}

impl LabelFit {
    /// The text's centre: shifted back by half the arrow's room so the
    /// text and arrow are centred as one.
    pub fn text_centre(&self) -> [f64; 2] {
        let shift = if self.arrow {
            -(MOTION_ARROW + MOTION_GAP) / 2.0
        } else {
            0.0
        };
        let r = self.angle.to_radians();
        [
            self.centre[0] + r.cos() * shift,
            self.centre[1] + r.sin() * shift,
        ]
    }

    /// The arrow's centre, just past the text's end.
    pub fn arrow_centre(&self) -> [f64; 2] {
        let shift = -(MOTION_ARROW + MOTION_GAP) / 2.0;
        let along = shift + self.width / 2.0 + MOTION_GAP + MOTION_ARROW / 2.0;
        let r = self.angle.to_radians();
        [
            self.centre[0] + r.cos() * along,
            self.centre[1] + r.sin() * along,
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(cx: f64, cy: f64, length: f64, thickness: f64, degrees: f64) -> Vec<[f64; 2]> {
        let a = degrees.to_radians();
        let (ux, uy) = (a.cos() * length / 2.0, a.sin() * length / 2.0);
        let (vx, vy) = (-a.sin() * thickness / 2.0, a.cos() * thickness / 2.0);
        vec![
            [cx - ux - vx, cy - uy - vy],
            [cx + ux - vx, cy + uy - vy],
            [cx + ux + vx, cy + uy + vy],
            [cx - ux + vx, cy - uy + vy],
        ]
    }

    fn rec(json: &str) -> Map {
        match fio_json::parse(json).unwrap() {
            Value::Object(m) => m,
            _ => unreachable!(),
        }
    }

    #[test]
    fn the_label_runs_along_the_long_side_kept_upright() {
        // test_view2d_type_labels.py's table.
        for (deg, want) in [
            (0.0, 0.0),
            (45.0, 45.0),
            (-45.0, -45.0),
            (90.0, -90.0),
            (180.0, 0.0),
            (135.0, -45.0),
            (225.0, 45.0),
        ] {
            let a = label_angle(&rect(100.0, 100.0, 220.0, 40.0, deg));
            assert!((a - want).abs() < 1e-6, "{deg}: {a}");
            assert!((-90.0..90.0).contains(&a));
        }
        assert!((label_angle(&rect(0.0, 0.0, 300.0, 30.0, 90.0)) + 90.0).abs() < 1e-6);
    }

    #[test]
    fn a_brush_too_thin_gets_no_label_and_the_arrow_goes_first() {
        // "DOOR" in a UI font: about 0.65 em a letter, Qt points at 96 dpi.
        let m = |p: u32| (p as f64 * 3.5, p as f64 * 4.0 / 3.0 * 1.2);
        assert!(fit_label(&rect(0.0, 0.0, 220.0, 3.0, 0.0), false, m).is_none());
        let roomy = fit_label(&rect(0.0, 0.0, 300.0, 40.0, 0.0), true, m).unwrap();
        assert!(roomy.arrow && roomy.points == 10);
        let tight = fit_label(&rect(0.0, 0.0, 36.0, 40.0, 0.0), true, m).unwrap();
        assert!(!tight.arrow, "the label stays, the arrow goes");
    }

    #[test]
    fn the_movement_mark_shows_the_way_the_brush_travels() {
        use ViewKind::{Front, Side, Top};
        let cases = [
            (
                Top,
                r#"{"is_door": true, "door_direction": "east"}"#,
                Some(0.0),
            ),
            (
                Top,
                r#"{"is_door": true, "door_direction": "north"}"#,
                Some(90.0),
            ),
            (
                Top,
                r#"{"is_door": true, "door_direction": "west"}"#,
                Some(180.0),
            ),
            (
                Top,
                r#"{"is_door": true, "door_direction": [2, 0, 2]}"#,
                Some(45.0),
            ),
            (Top, r#"{"is_door": true, "door_direction": "up"}"#, None),
            (Top, r#"{"is_door": true, "door_direction": "down"}"#, None),
            (Top, r#"{"is_door": true}"#, None),
            (
                Front,
                r#"{"is_mover": true, "direction": [0, 1, 0]}"#,
                Some(-90.0),
            ),
            (Front, r#"{"is_mover": true, "direction": [0, 0, 1]}"#, None),
            (
                Side,
                r#"{"is_mover": true, "direction": [0, 0, 1]}"#,
                Some(0.0),
            ),
            (Side, r#"{"is_mover": true, "direction": [1, 0, 0]}"#, None),
            (
                Top,
                r#"{"is_mover": true, "is_door": true, "direction": [-1, 0, 0], "door_direction": "east"}"#,
                Some(180.0),
            ),
            (Top, r#"{"is_mover": true, "direction": [0, 0, 0]}"#, None),
            (Top, r#"{"is_mover": true, "direction": "up"}"#, None),
        ];
        for (kind, json, want) in cases {
            let got = motion_on_screen(&rec(json), kind);
            match (got, want) {
                (None, None) => {}
                (Some(g), Some(w)) => assert!((g - w).abs() < 1e-6, "{json}: {g}"),
                _ => panic!("{json}: {got:?} != {want:?}"),
            }
        }
    }

    #[test]
    fn labels_join_the_kinds_a_brush_is() {
        assert_eq!(
            label_text(&rec(r#"{"is_door": true}"#)).as_deref(),
            Some("DOOR")
        );
        assert_eq!(
            label_text(&rec(r#"{"is_mover": true, "is_door": true}"#)).as_deref(),
            Some("MOVER / DOOR")
        );
        assert_eq!(
            label_text(&rec(r#"{"is_trigger": true, "is_physics": true}"#)).as_deref(),
            Some("TRIGGER / PHYSICS")
        );
        assert_eq!(label_text(&rec(r#"{"name": "wall"}"#)), None);
        assert_eq!(
            gravity_label(&rec(r#"{"is_gravity_volume": true}"#)),
            "GRAVITY DOWN"
        );
        assert_eq!(
            gravity_label(&rec(r#"{"gravity_direction": "+x"}"#)),
            "GRAVITY EAST"
        );
        assert_eq!(
            gravity_label(&rec(r#"{"gravity_direction": "0 0 -3"}"#)),
            "GRAVITY SOUTH"
        );
        assert_eq!(
            gravity_label(&rec(r#"{"gravity_strength": 0}"#)),
            "GRAVITY ZERO-G"
        );
        assert_eq!(
            gravity_label(&rec(
                r#"{"gravity_enabled": "off", "gravity_direction": "up"}"#
            )),
            "GRAVITY UP (OFF)"
        );
        assert_eq!(
            gravity_label(&rec(r#"{"gravity_direction": "sideways"}"#)),
            "GRAVITY DOWN"
        );
        assert_eq!(
            label_text(&rec(r#"{"is_section": true, "name": "Basement"}"#)).as_deref(),
            Some("SECTION Basement")
        );
        assert_eq!(
            section_label(&rec(r#"{"section_on": false}"#)),
            "SECTION (OFF)"
        );
    }

    #[test]
    fn a_mover_door_is_half_blue_half_orange_split_through_its_centre() {
        // Python's 224 x 40 mover door at 0 and 90 degrees: along the long
        // side, one end is blue and the other orange (screen points).
        for (deg, ends) in [
            (0.0, [[-80.0, 0.0], [80.0, 0.0]]),
            (90.0, [[0.0, 80.0], [0.0, -80.0]]),
        ] {
            let (blue, orange) = mover_door_halves(&rect(0.0, 0.0, 224.0, 40.0, deg));
            let inside = |poly: &[[f64; 2]], p: [f64; 2]| {
                (0..poly.len()).all(|i| {
                    let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
                    (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]) >= 0.0
                }) || (0..poly.len()).all(|i| {
                    let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
                    (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]) <= 0.0
                })
            };
            assert!(
                inside(&blue, ends[0]) && !inside(&orange, ends[0]),
                "{deg}: blue end"
            );
            assert!(
                inside(&orange, ends[1]) && !inside(&blue, ends[1]),
                "{deg}: orange end"
            );
        }
    }
}
