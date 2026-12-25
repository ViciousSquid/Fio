//! What an entity shows in the views, as the hit tests and the drawing both
//! go by it: its icon (`get_icon_pixmap`), its model's shape, its portal's
//! aperture, and which of them a click is on (`View2D.get_object_at`). The
//! app hands in the sizes and shapes it has decoded; until it has, an icon
//! is the plain square and a model is not hit by its shape.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;

use fio_json::{Map, Value};
use fio_math::{det, DVec3};
use fio_world::World;

use crate::gizmo::Camera;
use crate::grid::ViewKind;
use crate::pynum::float;

/// The spawn sign's model (`PlayerStart.editor_model_path`) and its bounds
/// before scaling: half the player's hull.
pub const SPAWN_SIGN: &str = "assets/editor/playerstart.obj";
const SIGN_HALF: [f64; 3] = [32.0, 64.0, 32.0];
/// An icon's largest side on screen (`_sprite_rect`), pixels.
pub const ICON_PX: f64 = 32.0;
/// How near a click must be to a portal's centre, and to its aperture.
const PORTAL_HANDLE_PX: f64 = 12.0;
const PORTAL_PICK_PX: f64 = 10.0;
/// How near a click in the 3D view must be to a light volume's source.
const SOURCE_PICK_3D_PX: f64 = 9.0;

/// A model's distinct corners.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ModelShape {
    pub points: Vec<[f32; 3]>,
}

impl ModelShape {
    /// The corners' box.
    pub fn bounds(&self) -> Option<([f64; 3], [f64; 3])> {
        let at = |f: fn(f32, f32) -> f32, i: usize| {
            f64::from(self.points.iter().map(|p| p[i]).reduce(f).unwrap_or(0.0))
        };
        (!self.points.is_empty()).then(|| {
            (
                std::array::from_fn(|i| at(f32::min, i)),
                std::array::from_fn(|i| at(f32::max, i)),
            )
        })
    }
}

/// What the app has decoded: models by path (None: missing), icons' sizes.
#[derive(Default)]
pub struct Shapes {
    pub models: HashMap<Box<str>, Option<Arc<ModelShape>>>,
    pub icons: HashMap<Box<str>, [f64; 2]>,
    /// Moves when either is another.
    pub version: u64,
}

fn text<'a>(p: &'a Map, k: &str) -> &'a str {
    p.get(k).and_then(Value::as_str).unwrap_or("")
}

fn num(p: &Map, k: &str, d: f64) -> f64 {
    p.get(k)
        .and_then(float)
        .filter(|v| v.is_finite())
        .unwrap_or(d)
}

/// The image of an entity's icon in the 2D views; none for what draws as a
/// model, a portal's gizmo, a path node's square or a light volume's box.
pub fn icon_path<'a>(kind: &str, props: &'a Map) -> Option<Cow<'a, str>> {
    let path = match kind {
        "light" => "assets/sprites/light.png",
        "speaker" => "assets/sprites/speaker.png",
        "levelchanger" => "assets/sprites/levelchanger.png",
        "shake" => "assets/sprites/shake.png",
        "reflectionprobe" => "assets/sprites/reflection_probe.png",
        "decal" => "assets/decal_button.png",
        "monster" | "deathmatchbot" => "assets/sprites/monster.png",
        "logicrelay" => "assets/sprites/logic_relay.png",
        "logictimer" | "deathmatchsettings" => "assets/sprites/logic_timer.png",
        "logiccommand" => "assets/sprites/logic_command.png",
        "logicstate" => "assets/sprites/logic_state.png",
        "logiccamera" => "assets/sprites/logic_camera.png",
        "logicspawner" => "assets/sprites/logic_spawner.png",
        "logicgate" => match text(props, "logic_type").trim().to_lowercase().as_str() {
            "or" => "assets/sprites/logic_or.png",
            "xor" => "assets/sprites/logic_xor.png",
            "nand" => "assets/sprites/logic_nand.png",
            "nor" => "assets/sprites/logic_nor.png",
            _ => "assets/sprites/logic_and.png",
        },
        "effect" => "assets/sprites/fire.png",
        "deathmatchspawn" => "assets/sprites/player.png",
        "deathmatchnode" => "plugins/deathmatch/sprites/navigation_node.png",
        "bigworldsettings" => "plugins/bigworld/assets/bigworldsettings.png",
        "tidyreceptacle" => "plugins/tidy/assets/tidyreceptacle.png",
        "tidygoal" => "plugins/tidy/assets/tidygoal.png",
        "playerstart" | "portal" | "pathnode" | "lightvolume" => return None,
        _ => {
            let own = text(props, "sprite_path");
            return match own {
                "" => None,
                _ if own.contains('\\') => Some(own.replace('\\', "/").into()),
                _ => Some(own.into()),
            };
        }
    };
    Some(path.into())
}

/// A model as the 2D views draw it: its path, scale and rotation. A Prop
/// shown as a billboard draws none, whatever model it still names.
pub fn drawn_model<'a>(kind: &str, props: &'a Map) -> Option<(&'a str, [f64; 3], [f64; 3])> {
    if kind == "playerstart" {
        // `entity_models.model_rotation`, `model_scale`: the sign keeps the
        // hull's footprint at every heading.
        let yaw = 90.0 + num(props, "angle", 0.0);
        let (s, c) = det::sin_cos(yaw.to_radians());
        let fit = 1.0 / (c.abs() + s.abs());
        return Some((SPAWN_SIGN, [fit, 1.0, fit], [0.0, yaw, 0.0]));
    }
    let path = text(props, "model_path");
    let mode = props
        .get("render_mode")
        .and_then(Value::as_str)
        .unwrap_or("model");
    if path.is_empty() || !mode.eq_ignore_ascii_case("model") {
        return None;
    }
    let three = |k: &str, d: f64| match props.get(k) {
        None => Some([d; 3]),
        Some(Value::Array(a)) if a.len() >= 3 => {
            let v: [f64; 3] = std::array::from_fn(|i| float(&a[i]).unwrap_or(f64::NAN));
            v.iter().all(|v| v.is_finite()).then_some(v)
        }
        Some(v) => float(v).filter(|v| v.is_finite()).map(|v| [v; 3]),
    };
    Some((path, three("scale", 1.0)?, three("rotation", 0.0)?))
}

/// The rectangle a model's corners cover in a view, about its origin.
pub fn model_rect(
    shape: &ModelShape,
    scale: [f64; 3],
    rotation: [f64; 3],
    (u, v): (usize, usize),
) -> Option<([f64; 2], [f64; 2])> {
    let m = crate::gizmo::model_matrix(rotation);
    let row = |k: usize| [m[k][0] * scale[0], m[k][1] * scale[1], m[k][2] * scale[2]];
    let (a, b) = (row(u), row(v));
    let mut lo = [f64::INFINITY; 2];
    let mut hi = [f64::NEG_INFINITY; 2];
    for p in &shape.points {
        let p = p.map(f64::from);
        for (k, r) in [a, b].iter().enumerate() {
            let x = r[0] * p[0] + r[1] * p[1] + r[2] * p[2];
            lo[k] = lo[k].min(x);
            hi[k] = hi[k].max(x);
        }
    }
    (lo[0] <= hi[0]).then_some((lo, hi))
}

/// `Portal.get_yaw_radians()`, width and height.
pub fn portal_size(props: &Map) -> (f64, f64, f64) {
    // A portal's rotation is [yaw, pitch, roll].
    let yaw = props
        .get("rotation")
        .and_then(Value::as_array)
        .and_then(|a| float(a.first()?))
        .unwrap_or(0.0);
    (
        yaw.to_radians(),
        num(props, "width", 128.0).max(16.0),
        num(props, "height", 256.0).max(16.0),
    )
}

/// `_portal_gizmo_hit_test`: on the centre handle or the aperture; `px` is
/// a pixel in world units.
fn portal_hit(q: DVec3, props: &Map, view: ViewKind, p: [f64; 2], px: f64) -> bool {
    let (i1, i2) = view.axes();
    let d = [p[0] - q[i1], p[1] - q[i2]];
    if d[0] * d[0] + d[1] * d[1] <= det::powi(PORTAL_HANDLE_PX * px, 2) {
        return true;
    }
    let (yaw, w, h) = portal_size(props);
    let (sin, cos) = det::sin_cos(yaw);
    if view == ViewKind::Top {
        let r = [cos * w / 2.0, -sin * w / 2.0];
        return crate::component::point_segment_2d(d, [-r[0], -r[1]], r) <= PORTAL_PICK_PX * px;
    }
    let half = (w / 2.0 * if i1 == 0 { cos } else { sin }.abs()).max(4.0);
    d[0].abs() <= half + PORTAL_PICK_PX * px && d[1].abs() <= h / 2.0 + PORTAL_PICK_PX * px
}

/// Half an icon's rectangle on screen, pixels (`_sprite_rect`); the plain
/// square of 12 for an entity without one.
pub fn icon_half(shapes: &Shapes, icon: Option<&str>) -> [f64; 2] {
    match icon.and_then(|i| shapes.icons.get(i)) {
        Some(&[w, h]) => {
            let s = (ICON_PX / w.max(h).max(1.0)).min(1.0);
            [w * s / 2.0, h * s / 2.0]
        }
        None => [12.0; 2],
    }
}

/// The most pixels an entity is hit beyond its [`reach`]: half an icon, and
/// the margins of a portal's and a light volume's shapes.
pub(crate) const REACH_PX: f64 = ICON_PX / 2.0;

/// How far from its place an entity's shape goes, along any axis and in any
/// view: beyond that and [`REACH_PX`] pixels no click is on it.
pub(crate) fn reach(kind: &str, props: &Map, shapes: &Shapes) -> f64 {
    let far = |v: [f64; 3]| v.into_iter().fold(0.0, |a: f64, b| a.max(b.abs()));
    match kind {
        "portal" => {
            let (_, w, h) = portal_size(props);
            w.max(h) / 2.0
        }
        "lightvolume" => {
            let (lo, hi) = crate::pick::light_volume_bounds([0.0; 3], props);
            let source = crate::pick::light_volume_source([0.0; 3], props);
            far(lo).max(far(hi)).max(far(source))
        }
        _ => {
            let Some((path, scale, rotation)) = drawn_model(kind, props) else {
                return 0.0;
            };
            let Some(Some(shape)) = shapes.models.get(path) else {
                return 0.0;
            };
            let rects = ViewKind::ALL.map(|v| model_rect(shape, scale, rotation, v.axes()));
            let ends = rects
                .into_iter()
                .flatten()
                .flat_map(|(lo, hi)| [lo, hi])
                .flatten();
            ends.fold(0.0, |a: f64, b| a.max(b.abs()))
        }
    }
}

/// Whether a click at `p` in `view` is on entity row `r` (not a light
/// volume); `px` is a pixel in world units.
pub(crate) fn hit_2d(
    world: &World,
    shapes: &Shapes,
    r: usize,
    view: ViewKind,
    p: [f64; 2],
    px: f64,
) -> bool {
    let q = world.things.pos[r];
    let kind = &*world.things.kind[r];
    let props = &world.things.props[r];
    let (i1, i2) = view.axes();
    let d = [p[0] - q[i1], p[1] - q[i2]];
    if kind == "portal" && portal_hit(q, props, view, p, px) {
        return true;
    }
    if let Some((path, scale, rotation)) = drawn_model(kind, props) {
        if let Some(Some(shape)) = shapes.models.get(path) {
            if let Some((lo, hi)) = model_rect(shape, scale, rotation, (i1, i2)) {
                if (0..2).all(|k| lo[k] <= d[k] && d[k] <= hi[k]) {
                    return true;
                }
            }
        }
    }
    let half = if kind == "pathnode" {
        [10.0; 2]
    } else {
        icon_half(shapes, icon_path(kind, props).as_deref())
    };
    d[0].abs() <= half[0] * px && d[1].abs() <= half[1] * px
}

/// How far along a ray entity row `r` is hit in the 3D view: a light volume
/// by its source's marker, the spawn sign by its bounds, the rest by a
/// sphere. `eye` is the view and the pixel clicked.
pub(crate) fn hit_3d(
    world: &World,
    r: usize,
    o: DVec3,
    d: DVec3,
    eye: Option<(&Camera, [f64; 2])>,
) -> Option<f64> {
    let q = world.things.pos[r];
    let props = &world.things.props[r];
    match (&*world.things.kind[r], eye) {
        ("lightvolume", Some((cam, at))) => {
            let s = DVec3::from_array(crate::pick::light_volume_source(q.into(), props));
            let p = cam.project(s)?;
            let on = (p[0] - at[0]).abs() <= SOURCE_PICK_3D_PX
                && (p[1] - at[1]).abs() <= SOURCE_PICK_3D_PX;
            on.then(|| ((s - o).dot(d) / d.dot(d)).max(0.0))
        }
        ("playerstart", _) => {
            let (_, scale, rot) = drawn_model("playerstart", props)?;
            let (s, c) = det::sin_cos(rot[1].to_radians());
            let turn = |v: DVec3| {
                [
                    (c * v.x - s * v.z) / scale[0],
                    v.y / scale[1],
                    (s * v.x + c * v.z) / scale[2],
                ]
            };
            let (o, d) = (turn(o - q), turn(d));
            let (mut near, mut far) = (0.0f64, f64::INFINITY);
            for k in 0..3 {
                if d[k].abs() < 1e-8 {
                    if o[k].abs() > SIGN_HALF[k] {
                        return None;
                    }
                    continue;
                }
                let (a, b) = ((-SIGN_HALF[k] - o[k]) / d[k], (SIGN_HALF[k] - o[k]) / d[k]);
                near = near.max(a.min(b));
                far = far.min(a.max(b));
                if near > far {
                    return None;
                }
            }
            Some(near)
        }
        _ => crate::pick::ray_sphere(o, d, q, crate::pick::THING_PICK_RADIUS),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_models_rect_turns_with_it() {
        let s = ModelShape {
            points: vec![
                [0.0, 0.0, 0.0],
                [4.0, 0.0, 0.0],
                [4.0, 2.0, 0.0],
                [0.0, 2.0, 0.0],
            ],
        };
        let (lo, hi) = model_rect(&s, [2.0, 1.0, 1.0], [0.0; 3], (0, 1)).unwrap();
        assert_eq!((lo, hi), ([0.0, 0.0], [8.0, 2.0]));
        // Turned a quarter about Y, its length lies along Z.
        let (lo, hi) = model_rect(&s, [2.0, 1.0, 1.0], [0.0, 90.0, 0.0], (0, 2)).unwrap();
        assert!(
            (hi[0] - lo[0]).abs() < 1e-9 && (hi[1] - lo[1] - 8.0).abs() < 1e-9,
            "{lo:?} {hi:?}"
        );
    }

    #[test]
    fn icons_are_at_most_32_pixels_and_keep_their_shape() {
        let mut s = Shapes::default();
        s.icons.insert("a".into(), [60.0, 30.0]);
        s.icons.insert("b".into(), [10.0, 20.0]);
        assert_eq!(icon_half(&s, Some("a")), [16.0, 8.0]);
        assert_eq!(icon_half(&s, Some("b")), [5.0, 10.0]);
        assert_eq!(icon_half(&s, None), [12.0, 12.0]);
    }
}
