//! A Prop that fades by where the viewer stands: each player has their own,
//! as each computer works it out from the eye it draws with. The entity
//! table puts it into the row's opacity (`EntityTable::fade_by_sight`), which
//! models and sprites are drawn with; nothing of the game reads it.
//!
//! Properties (all but the first have a default):
//!
//! * `sight_fade`: on;
//! * `sight_near`, `sight_far`: there within the one, gone past the other,
//!   in units from the eye to the Prop. The other way round it comes as you
//!   walk away. A `sight_far` of 0: from any distance;
//! * `sight_side`: `"all"`, `"below"`, `"above"` or `"front"` (where its Yaw
//!   points), and `sight_angle`: how far off that way it can be seen from,
//!   in degrees; it is full within 0.6 of it;
//! * `sight_time`: the seconds it takes to come or go;
//! * `sight_opacity`: how solid it is at most, 0 to 1.

use fio_json::{Map, Value};
use fio_math::det;

/// How a Prop fades by where the viewer stands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SightFade {
    near: f64,
    far: f64,
    /// The way it can be seen from and the cosines it is gone and full at.
    side: Option<([f64; 3], f64, f64)>,
    time: f64,
    most: f64,
}

fn smooth(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl SightFade {
    /// `props`' own; `None` where it does not fade.
    pub fn of(props: &Map) -> Option<SightFade> {
        if !props.get("sight_fade").is_some_and(Value::truthy) {
            return None;
        }
        let number = |key: &str, default: f64| {
            let v = props.get(key).and_then(Value::as_f64);
            v.filter(|v| v.is_finite()).unwrap_or(default)
        };
        let way = match props.get("sight_side").and_then(Value::as_str) {
            Some("below") => Some([0.0, -1.0, 0.0]),
            Some("above") => Some([0.0, 1.0, 0.0]),
            Some("front") => {
                let yaw = match props.get("rotation") {
                    Some(Value::Array(a)) => a.get(1).and_then(Value::as_f64),
                    _ => None,
                };
                let yaw = yaw.unwrap_or(0.0).to_radians();
                Some([det::sin(yaw), 0.0, det::cos(yaw)])
            }
            _ => None,
        };
        let angle = number("sight_angle", 45.0).clamp(1.0, 180.0).to_radians();
        Some(SightFade {
            near: number("sight_near", 256.0).max(0.0),
            far: number("sight_far", 0.0).max(0.0),
            side: way.map(|way| (way, det::cos(angle), det::cos(angle * 0.6))),
            time: number("sight_time", 0.3).max(0.0),
            most: number("sight_opacity", 1.0).clamp(0.0, 1.0),
        })
    }

    /// How solid it is at most.
    pub fn most(&self) -> f64 {
        self.most
    }

    /// How solid it is at `pos` for an eye at `eye`, once it has come.
    pub fn at(&self, pos: [f64; 3], eye: [f64; 3]) -> f64 {
        let to = [eye[0] - pos[0], eye[1] - pos[1], eye[2] - pos[2]];
        let away = (to[0] * to[0] + to[1] * to[1] + to[2] * to[2]).sqrt();
        let mut there: f64 = 1.0;
        if self.far > 0.0 {
            there = match self.far == self.near {
                true => f64::from(u8::from(away <= self.near)),
                false => smooth((self.far - away) / (self.far - self.near)),
            };
        }
        if let Some((way, gone, full)) = self.side {
            let cos = match away > 1e-6 {
                true => (to[0] * way[0] + to[1] * way[1] + to[2] * way[2]) / away,
                false => 1.0,
            };
            there *= smooth((cos - gone) / (full - gone).max(1e-9));
        }
        there * self.most
    }

    /// From `now` towards `to`, `dt` seconds on.
    pub fn step(&self, now: f64, to: f64, dt: f64) -> f64 {
        if self.time <= 0.0 {
            return to;
        }
        let most = dt.max(0.0) / self.time * self.most.max(1e-6);
        now + (to - now).clamp(-most, most)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(rows: &[(&str, Value)]) -> SightFade {
        let mut m = Map::new();
        m.insert("sight_fade", Value::Bool(true));
        for (k, v) in rows {
            m.insert(*k, v.clone());
        }
        SightFade::of(&m).expect("it fades")
    }

    #[test]
    fn a_prop_that_was_not_asked_to_does_not_fade() {
        assert!(SightFade::of(&Map::new()).is_none());
    }

    #[test]
    fn it_comes_as_you_near_it_or_as_you_leave() {
        let f = of(&[
            ("sight_near", Value::Float(100.0)),
            ("sight_far", Value::Float(300.0)),
        ]);
        let at = |f: &SightFade, d: f64| f.at([0.0; 3], [d, 0.0, 0.0]);
        assert_eq!(
            (at(&f, 50.0), at(&f, 200.0), at(&f, 400.0)),
            (1.0, 0.5, 0.0)
        );
        let f = of(&[
            ("sight_near", Value::Float(300.0)),
            ("sight_far", Value::Float(100.0)),
        ]);
        assert_eq!(
            (at(&f, 50.0), at(&f, 200.0), at(&f, 400.0)),
            (0.0, 0.5, 1.0)
        );
    }

    #[test]
    fn from_below_only_and_never_more_solid_than_it_may_be() {
        let f = of(&[
            ("sight_side", Value::Str("below".into())),
            ("sight_angle", Value::Float(40.0)),
            ("sight_opacity", Value::Float(0.6)),
        ]);
        let p = [10.0, 270.0, -5.0];
        assert_eq!(f.at(p, [10.0, 0.0, -5.0]), 0.6);
        assert_eq!(f.at(p, [10.0, 400.0, -5.0]), 0.0);
        assert_eq!(f.at(p, [400.0, 0.0, -5.0]), 0.0);
        let half = f.at(p, [160.0, 0.0, -5.0]);
        assert!(half > 0.0 && half < 0.6, "{half}");
    }

    #[test]
    fn it_takes_its_time() {
        let f = of(&[("sight_time", Value::Float(0.5))]);
        assert_eq!(f.step(0.0, 1.0, 0.25), 0.5);
        assert_eq!(f.step(0.9, 1.0, 0.25), 1.0);
        assert_eq!(f.step(1.0, 0.0, 0.25), 0.5);
    }
}
