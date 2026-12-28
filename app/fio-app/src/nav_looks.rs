//! What a scout is drawn as: the monster it scouts for. One who walks is the
//! man in the hazmat suit, one who flies the charcoal flying monster, seen
//! from the side one looks from, or from above in the Top view.

use egui::{
    pos2, vec2, Color32, Context, Id, Mesh, Painter, Rect, Shape, TextureHandle, TextureOptions,
};
use fio_app::monster_looks::Look;
use fio_app::sprites::view_rotation;
use fio_editor::ViewKind;
use fio_nav::replay::Now;
use fio_nav::{turn, P3};

use crate::nav_draw::Space;

/// How tall and wide their pictures are drawn: he is 110 tall in his (owner).
const WALKER: [f64; 2] = [110.0 * 384.0 / 368.0, 110.0 * 256.0 / 368.0];
/// (As much smaller than its 160 as he is than a human monster.)
const FLYER: [f64; 2] = [96.0, 96.0];
/// The walk's four pictures go by in this many seconds.
const CYCLE: f64 = 0.8;
/// Farther than any map is wide: where one looks from in a 2D view.
const FAR: f64 = 1e6;
/// They are told from what is really in the map.
const SEEN: Color32 = Color32::from_rgba_premultiplied(225, 225, 225, 225);

/// Which picture is seen from `eye` (`None`: from above), `time` seconds on.
pub(crate) fn picture(flies: bool, now: Now, eye: Option<P3>, time: f64) -> String {
    let Now { foot, faces } = now;
    let own = turn::local(foot.up, foot.at);
    let ahead = turn::local(foot.up, [0, 1, 2].map(|k| foot.at[k] + faces[k]));
    let angle = (ahead[0] - own[0]).atan2(ahead[2] - own[2]).to_degrees();
    let does = match flies {
        true => "idle".to_string(),
        false => format!("walk_{}", (time / CYCLE * 4.0).rem_euclid(4.0) as u8 + 1),
    };
    match eye {
        None => format!("top_{does}"),
        Some(eye) => format!(
            "{does}_{}",
            view_rotation(own, angle, turn::local(foot.up, eye)) + 1
        ),
    }
}

/// The picture as a texture, read once.
fn texture(
    ctx: &Context,
    root: &std::path::Path,
    flies: bool,
    name: &str,
) -> Option<TextureHandle> {
    let id = Id::unique(("scout looks", flies, name));
    if let Some(t) = ctx.data(|d| d.get_temp::<Option<TextureHandle>>(id)) {
        return t;
    }
    let look = Look::named(if flies { "Flyer" } else { "Hazmat" });
    let t = look.image(root, name).map(|img| {
        let size = [img.width() as usize, img.height() as usize];
        let img = egui::ColorImage::from_rgba_unmultiplied(size, &img);
        ctx.load_texture(format!("scout:{name}"), img, TextureOptions::LINEAR)
    });
    ctx.data_mut(|d| d.insert_temp(id, t.clone()));
    t
}

/// Draw it where it is `now`. Whether its picture was there to draw.
pub(crate) fn draw(
    p: &Painter,
    space: &Space,
    root: &std::path::Path,
    flies: bool,
    now: Now,
) -> bool {
    let foot = now.foot;
    let from_above = matches!(
        space,
        Space::Flat {
            kind: ViewKind::Top,
            ..
        }
    );
    let eye = match space {
        Space::Flat {
            kind: ViewKind::Top,
            ..
        } => None,
        Space::Flat { kind, .. } => {
            let mut eye = foot.at;
            // (What is right and up on the screen say where it is seen from.)
            match kind.axes().0 {
                0 => eye[2] += FAR,
                _ => eye[0] -= FAR,
            }
            Some(eye)
        }
        Space::Deep { cam, .. } => Some(cam.pos.to_array()),
    };
    let name = picture(flies, now, eye, p.ctx().input(|i| i.time));
    let Some(t) = texture(p.ctx(), root, flies, &name) else {
        return false;
    };
    let [tall, wide] = if flies { FLYER } else { WALKER };
    // Its middle, and half its picture's height and width on the screen.
    let quad = if from_above {
        let at = |by: f64| space.at([0, 1, 2].map(|k| foot.at[k] + now.faces[k] * by));
        let (Some(c), Some(q)) = (at(0.0), at(64.0)) else {
            return true;
        };
        // (One that stands still looks up the screen.)
        let still = vec2(0.0, -(space.scale(foot.at) * 64.0) as f32);
        let up = if (q - c).length() < 0.01 {
            still
        } else {
            q - c
        };
        (c, up, up.rot90())
    } else {
        let low = if flies { -tall * 0.5 } else { 0.0 };
        let above = |by: f64| space.at(turn::above(foot.up, foot.at, low + by));
        let (Some(a), Some(b)) = (above(0.0), above(tall)) else {
            return true;
        };
        let up = (b - a) * 0.5;
        (a + up, up, up.rot90() * (wide / tall) as f32)
    };
    let (c, up, side) = quad;
    // (`rot90` turns up into right.)
    let side = if up.y * side.x > 0.0 || up.x * side.y < 0.0 {
        -side
    } else {
        side
    };
    let around = Rect::from_two_pos(c - up - side, c + up + side)
        .union(Rect::from_two_pos(c - up + side, c + up - side));
    if !space.rect().intersects(around) {
        return true;
    }
    let mut m = Mesh::with_texture(t.id());
    for (at, uv) in [
        (c + up - side, pos2(0.0, 0.0)),
        (c + up + side, pos2(1.0, 0.0)),
        (c - up + side, pos2(1.0, 1.0)),
        (c - up - side, pos2(0.0, 1.0)),
    ] {
        m.vertices.push(egui::epaint::Vertex {
            pos: at,
            uv,
            color: SEEN,
        });
    }
    m.add_triangle(0, 1, 2);
    m.add_triangle(0, 2, 3);
    p.with_clip_rect(space.rect().intersect(p.clip_rect()))
        .add(Shape::mesh(m));
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use fio_nav::Foot;

    #[test]
    fn it_is_seen_from_where_one_looks() {
        // It goes along +z; one looks at it from ahead, from behind, from its
        // sides and from above.
        let now = Now {
            foot: Foot {
                at: [0.0; 3],
                up: 0,
            },
            faces: [0.0, 0.0, 1.0],
        };
        let from = |x: f64, z: f64| picture(false, now, Some([x, 50.0, z]), 0.0);
        assert_eq!(from(0.0, 900.0), "walk_1_1");
        assert_eq!(from(0.0, -900.0), "walk_1_5");
        assert_eq!(
            (from(900.0, 0.0), from(-900.0, 0.0)),
            ("walk_1_3".into(), "walk_1_7".into())
        );
        assert_eq!(picture(false, now, None, 0.25), "top_walk_2");
        assert_eq!(picture(true, now, Some([0.0, 0.0, 900.0]), 0.25), "idle_1");
        assert_eq!(picture(true, now, None, 0.25), "top_idle");
        // Every picture there may be is there.
        let root = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
        for flies in [false, true] {
            let look = Look::named(if flies { "Flyer" } else { "Hazmat" });
            for tick in 0..8 {
                let time = f64::from(tick) * CYCLE / 8.0;
                for eye in [None, Some([900.0, 0.0, 0.0]), Some([-600.0, 0.0, -600.0])] {
                    let name = picture(flies, now, eye, time);
                    assert!(look.image(root, &name).is_some(), "{name}");
                }
            }
        }
    }
}
