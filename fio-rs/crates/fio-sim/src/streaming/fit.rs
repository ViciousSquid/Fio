//! Seen from overhead: what is live round a player, how far they see and
//! what is simulated in full are fitted to the ground their screen shows
//! (`BigWorldSession._fitted_view`, `LogicCamera.overhead_ground_footprint`).
//!
//! The screen's shape is an input to the session, as mouse and keys are
//! (`PlaySession::set_gui_view`), so the same input gives the same Play.
//! Each player has a fit of their own (Python has one camera).

use fio_math::det;

/// Fitted, what is live is worked out again whenever the player has moved
/// this far, and the activation radius carries as much past the screen's
/// farthest corner.
pub const FIT_REFRESH: f64 = 256.0;
/// Tiers are worked out again every this far, and the near box carries as
/// much, and [`FIT_NEAR_MARGIN`], past the screen's edges.
pub const FIT_RETIER: f64 = 128.0;
pub const FIT_NEAR_MARGIN: f64 = 96.0;
/// Fitted radii are rounded up to this: a window a little larger changes
/// nothing.
pub const FIT_QUANTUM: f64 = 64.0;

fn up(v: f64) -> f64 {
    (v / FIT_QUANTUM).ceil() * FIT_QUANTUM
}

/// The ground an overhead camera shows, from the player under it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Footprint {
    /// To the screen's edges, along x and z.
    pub half: [f64; 2],
    /// To its farthest corner.
    pub reach: f64,
    /// How high the camera floats (`effective_overhead_height`).
    pub height: f64,
}

impl Footprint {
    /// `overhead_ground_footprint()` of a camera `height` up that looks
    /// straight down, north up, on a view `aspect` wide for its height and
    /// `fov` degrees high.
    pub fn below(height: f64, aspect: f64, fov: f64) -> Footprint {
        let z = height * det::tan(fov.to_radians() / 2.0);
        let x = z * aspect.max(0.1);
        Footprint {
            half: [x, z],
            reach: det::hypot(x, z),
            height,
        }
    }
}

/// How far the world is live round one player, and how far they see.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Residency {
    pub activation: f64,
    pub deactivation: f64,
    pub limit: f64,
}

/// `_fitted_view()`: what `seen` asks of a map whose own radii are
/// `activation` and `deactivation`, never more than those; and the box
/// round the player that is simulated in full.
pub fn fitted(activation: f64, deactivation: f64, seen: &Footprint) -> Option<(Residency, [f64; 2])> {
    let [hx, hz] = seen.half;
    if !(hx.is_finite() && hz.is_finite() && seen.reach.is_finite()) {
        return None;
    }
    let margin = FIT_RETIER + FIT_NEAR_MARGIN;
    let near = [up(hx + margin), up(hz + margin)];
    let wanted = up(seen.reach + FIT_REFRESH);
    let residency = if wanted >= activation {
        // The screen reaches past what the map keeps live: that stays, and
        // the camera sees down to its edge on the player's ground.
        Residency {
            activation,
            deactivation,
            limit: up(det::hypot(activation, seen.height)),
        }
    } else {
        let band = FIT_QUANTUM.max(deactivation - activation);
        // With room for ground lower than the player.
        Residency {
            activation: wanted,
            deactivation: wanted + band,
            limit: up(det::hypot(wanted + band, seen.height + 400.0)),
        }
    };
    Some((residency, near))
}

/// One player's fit, and where they stood when it was last acted on.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Fit {
    /// `None`: the map's own radii (`_fit`).
    pub residency: Option<Residency>,
    /// `near_rect`.
    pub near: Option<[f64; 2]>,
    /// `_fit_pos` and `_tier_pos`.
    pub refreshed: Option<[f64; 3]>,
    pub tiered: Option<[f64; 3]>,
}

/// `_fit_moved(pos, last, step)`.
pub(super) fn moved(at: &[f64; 3], last: Option<[f64; 3]>, step: f64) -> bool {
    last.is_none_or(|l| det::hypot(at[0] - l[0], at[2] - l[2]) >= step)
}

#[cfg(test)]
mod tests {
    //! The numbers of `plugins/bigworld/tests/test_bigworld_overhead_fit.py`
    //! and `tests/engine/test_overhead_fit.py`.
    use super::*;

    fn seen(x: f64, z: f64, reach: f64) -> Footprint {
        Footprint { half: [x, z], reach, height: 800.0 }
    }

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() <= b * 1e-4
    }

    #[test]
    fn a_straight_down_camera_shows_height_by_aspect() {
        let f = Footprint::below(800.0, 16.0 / 9.0, 90.0);
        assert!(near(f.half[1], 800.0) && near(f.half[0], 800.0 * 16.0 / 9.0));
        assert!(near(f.reach, f64::hypot(f.half[0], f.half[1])));
        let low = Footprint::below(400.0, 16.0 / 9.0, 90.0);
        let high = Footprint::below(1200.0, 16.0 / 9.0, 90.0);
        assert!(near(high.half[0], 3.0 * low.half[0]));
        let wide = Footprint::below(800.0, 16.0 / 9.0, 110.0);
        assert!(near(wide.half[1], 800.0 * det::tan(55f64.to_radians())) && wide.reach > f.reach);
    }

    #[test]
    fn residency_is_sized_from_the_screen_not_the_authored_radius() {
        let corner = f64::hypot(900.0, 500.0);
        let (r, rect) = fitted(2048.0, 2304.0, &seen(900.0, 500.0, corner)).unwrap();
        assert!(corner + FIT_REFRESH <= r.activation && r.activation < corner + FIT_REFRESH + FIT_QUANTUM);
        // What Python makes of it.
        assert_eq!((r.activation, r.deactivation, r.limit), (1344.0, 1600.0, 2048.0));
        assert_eq!(rect, [1152.0, 768.0]);
        // At least a quantum between coming in and going out.
        let (r, _) = fitted(2048.0, 2048.0, &seen(900.0, 500.0, corner)).unwrap();
        assert_eq!(r.deactivation, r.activation + FIT_QUANTUM);
    }

    #[test]
    fn a_screen_past_the_authored_radius_keeps_the_authored_residency() {
        let (r, rect) = fitted(2048.0, 2304.0, &seen(57000.0, 45000.0, 72600.0)).unwrap();
        assert_eq!((r.activation, r.deactivation), (2048.0, 2304.0));
        assert_eq!(r.limit, 64.0 * (f64::hypot(2048.0, 800.0) / 64.0).ceil());
        assert!(rect[0] > 57000.0);
        // At the ceiling the camera still sees the player.
        let high = Footprint { height: 2048.0, ..seen(4100.0, 2048.0, 4600.0) };
        assert!(fitted(2048.0, 2304.0, &high).unwrap().0.limit > 2048.0 * 1.4);
        assert_eq!(fitted(2048.0, 2304.0, &seen(f64::NAN, 1.0, 1.0)), None);
    }

    /// `_overhead_camera` and `_fitted_view` run in Python: aspect, authored
    /// radius (the height is held to it), then what is live and the box.
    #[test]
    fn whole_screens_are_fitted_as_in_python() {
        let wide = 16.0 / 9.0;
        for (aspect, own, want, near) in [
            (16.0 / 9.0, 4096.0f64, [1920.0, 2176.0, 2496.0], [1664.0, 1024.0]),
            (wide, 2048.0, [1920.0, 2176.0, 2496.0], [1664.0, 1024.0]),
            (wide, 1024.0, [1024.0, 1280.0, 1344.0], [1664.0, 1024.0]),
            (wide, 600.0, [600.0, 856.0, 896.0], [1344.0, 832.0]),
            (wide / 2.0, 2048.0, [1344.0, 1600.0, 2048.0], [960.0, 1024.0]),
            (21.0 / 9.0, 2048.0, [2048.0, 2304.0, 2240.0], [2112.0, 1024.0]),
        ] {
            let seen = Footprint::below(own.min(800.0), aspect, 90.0);
            let (r, rect) = fitted(own, own + 256.0, &seen).unwrap();
            assert_eq!(([r.activation, r.deactivation, r.limit], rect), (want, near), "{aspect} {own}");
        }
    }

    #[test]
    fn a_turned_screen_changes_the_box_alone() {
        let (a, wide) = fitted(2048.0, 2304.0, &seen(900.0, 500.0, 1030.0)).unwrap();
        let (b, tall) = fitted(2048.0, 2304.0, &seen(700.0, 800.0, 1030.0)).unwrap();
        assert_eq!(a, b);
        assert!(wide[0] > wide[1] && tall[1] > tall[0]);
    }
}
