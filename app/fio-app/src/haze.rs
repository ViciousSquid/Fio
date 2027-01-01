//! Smoke in the air as it is drawn: fog as any other
//! (`passes/fog_volumes.rs`), lit by the lamps. Where it is, and how thick,
//! the match says (`fio_sim::smoke`), so that everybody has the same.

use crate::see_through::{Pane, Vertex};
use fio_physics::smoke::{Smoke, SEES};
use fio_world::Handle;

const COLOUR: [f32; 3] = [0.4, 0.41, 0.44];
/// What is drawn changes by steps this small.
const STEP: f64 = 1.0 / 256.0;

/// What to draw of `smoke`, if that is not what was drawn last.
pub fn changed(shown: &mut Vec<Smoke>, smoke: &[Smoke]) -> Option<Vec<Pane>> {
    let step = |s: &Smoke| Smoke {
        thick: (s.thick / STEP).round() * STEP,
        spread: (s.spread / STEP).round() * STEP,
        ..*s
    };
    if shown.iter().copied().eq(smoke.iter().map(step)) {
        return None;
    }
    *shown = smoke.iter().map(step).collect();
    Some(shown.iter().filter(|s| s.thick > 0.0).map(pane).collect())
}

/// A cloud as a fog volume: the box it may fill. What is in that is round,
/// and has no edge (`passes/fog_volumes.rs`, `smoke_at`).
fn pane(s: &Smoke) -> Pane {
    let &Smoke {
        at,
        reach,
        spread,
        thick,
    } = s;
    let mut tris: Vec<Vertex> = Vec::with_capacity(36);
    for k in 0..3 {
        for side in 0..2 {
            let corner = |i: usize| -> [f32; 3] {
                let mut on = [side; 3];
                (on[(k + 1) % 3], on[(k + 2) % 3]) = (i & 1, i >> 1);
                std::array::from_fn(|k| (at[k] + reach[k][on[k]] * [-1.0, 1.0][on[k]]) as f32)
            };
            let mut n = [0.0; 3];
            n[k] = [-1.0, 1.0][side];
            let order = [[0, 2, 1, 1, 2, 3], [0, 1, 2, 2, 1, 3]][side];
            tris.extend(
                order
                    .map(corner)
                    .map(|p| [p[0], p[1], p[2], n[0], n[1], n[2]]),
            );
        }
    }
    let mut params = [0.0; 7];
    params[1] = (SEES / thick.max(STEP)) as f32;
    // (`fog_volume::table`: how far it has spread, and where its middle is.)
    params[3] = spread as f32;
    (params[4], params[5], params[6]) =
        (reach[0][0] as f32, reach[1][0] as f32, reach[2][0] as f32);
    Pane {
        handle: Handle {
            slot: u32::MAX,
            gen: u32::MAX,
        },
        tris,
        centre: std::array::from_fn(|k| at[k] + (reach[k][1] - reach[k][0]) * 0.5),
        size: reach.map(|r| r[0] + r[1]),
        convex: true,
        colour: COLOUR,
        params,
        water: Default::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cloud(thick: f64) -> Smoke {
        Smoke {
            at: [100.0, 50.0, -20.0],
            reach: [[420.0, 90.0], [60.0, 240.0], [420.0, 420.0]],
            spread: 1.0,
            thick,
        }
    }

    /// Its sides face outward, wound counter-clockwise, and hold all of it.
    #[test]
    fn a_cloud_is_whole() {
        let p = pane(&cloud(1.0));
        let cut = crate::fog_volume::planes(&p);
        assert_eq!((cut.len(), p.size), (6, [510.0, 300.0, 840.0]));
        for q in &cut {
            let far = |p: [f64; 3]| q[3] - (0..3).map(|k| q[k] * p[k] as f32).sum::<f32>();
            assert!(far([100.0, 50.0, -20.0]) > 40.0, "{q:?}");
            for v in &p.tris {
                assert!(far([v[0], v[1], v[2]].map(f64::from)) > -0.5, "{q:?}");
            }
        }
        for t in p.tris.chunks_exact(3) {
            let [a, b, c] = [t[0], t[1], t[2]]
                .map(|v| fio_math::DVec3::from_array([v[0], v[1], v[2]].map(f64::from)));
            let n = fio_math::DVec3::from_array([t[0][3], t[0][4], t[0][5]].map(f64::from));
            assert!((b - a).cross(c - a).dot(n) > 0.0);
        }
    }

    #[test]
    fn the_shader_has_the_same_cloud() {
        let [x, y, z] = fio_physics::smoke::HALF.map(|v| format!("{v:.1}"));
        let shader = include_str!("passes/fog_volumes.rs");
        assert!(shader.contains(&format!("vec3<f32>({x}, {y}, {z})")));
    }

    #[test]
    fn nothing_is_drawn_anew_for_no_change() {
        let mut shown = Vec::new();
        assert!(changed(&mut shown, &[]).is_none());
        let some = changed(&mut shown, &[cloud(0.5)]).unwrap();
        assert_eq!(some[0].params[1], (SEES * 2.0) as f32);
        assert!(changed(&mut shown, &[cloud(0.5 + STEP * 0.3)]).is_none());
        assert!(changed(&mut shown, &[cloud(0.5 + STEP)]).is_some());
        assert_eq!(changed(&mut shown, &[]).map(|p| p.len()), Some(0));
    }
}
