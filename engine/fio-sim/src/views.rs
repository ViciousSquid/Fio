//! A LogicCamera that stands still and only shows its view: just after the
//! map has loaded, to who watches, and when it is over.
//!
//! Its own ticks say which ([`AT_START`], [`TO_SPECTATORS`], [`AT_END`]), for
//! how long too ([`SECONDS`]), and `ShowView` / `EndView` show it at any time.
//! Of several one is chosen. A camera that plays a cutscene or follows a path
//! is none of them, whatever it ticks. A map that ticks nothing plays as ever.
//!
//! * **Before play starts** the world waits (one player: with more it goes on)
//!   until the time is over or a key is pressed: nothing falls, shoots or runs
//!   out meanwhile.
//! * **When it ends** (the level-complete screen) it is seen behind the
//!   words. A game's own code shows it with `ShowView`.
//! * A view shown by wire takes nothing but the view: the world goes on.

use fio_json::{Map, Value};
use fio_logic::pystr::py_float_of;
use fio_math::{det, DVec3};
use fio_world::{Handle, World};

use crate::session::Eye;

pub const AT_START: &str = "view_at_start";
pub const TO_SPECTATORS: &str = "view_for_spectators";
pub const AT_END: &str = "view_at_end";
/// How long the first is shown, in seconds; 0: until a key.
pub const SECONDS: &str = "view_seconds";
pub const SECONDS_DEFAULT: f64 = 3.0;
/// `[pitch, yaw, roll]` in degrees: up is positive, 0 looks to +X and 90 to
/// +Z (as a Player Start's angle), clockwise is positive.
pub const ROTATION: &str = "rotation";

#[derive(Clone, Copy, Debug, PartialEq)]
struct Shown {
    camera: Handle,
    /// Seconds yet; `None`: until told, or a key where the world waits.
    left: Option<f64>,
    /// Before play starts: the world waits.
    waits: bool,
}

/// The view of a LogicCamera that is shown, if any.
#[derive(Clone, Debug, Default)]
pub struct Views {
    /// The first tick has asked for a view to begin with.
    begun: bool,
    shown: Option<Shown>,
    /// The one of the level-complete screen, while that is there.
    end: Option<Option<Handle>>,
    /// Where the camera shown was in the latest tick: the world is live there.
    pub at: Option<[f64; 3]>,
}

/// The rotation in `props`, whatever a file has there.
pub fn rotation(props: &Map) -> [f64; 3] {
    let list = props.get(ROTATION).and_then(Value::as_array);
    std::array::from_fn(|i| {
        let v = list.and_then(|l| l.get(i)).and_then(py_float_of);
        v.filter(|v| v.is_finite()).unwrap_or(0.0)
    })
}

/// The rotation that looks along `to` (any length), with this roll; to a
/// tenth of a degree. `None`: nowhere.
pub fn towards(to: DVec3, roll: f64) -> Option<[f64; 3]> {
    if !(to.is_finite() && to.length() > 1e-6) {
        return None;
    }
    let flat = (to.x * to.x + to.z * to.z).sqrt();
    let tenth = |v: f64| (v * 10.0).round() / 10.0 + 0.0;
    let yaw = if flat > 1e-9 {
        det::atan2(to.z, to.x).to_degrees()
    } else {
        0.0
    };
    Some([
        tenth(det::atan2(to.y, flat).to_degrees()),
        tenth(yaw),
        roll,
    ])
}

/// What a camera at `pos` with these properties sees from.
pub fn eye(pos: [f64; 3], props: &Map) -> Eye {
    let [pitch, yaw, roll] = rotation(props).map(f64::to_radians);
    let limit = 89.9_f64.to_radians();
    let mut eye = Eye {
        pos,
        angle: std::f64::consts::FRAC_PI_2 - yaw,
        pitch: pitch.clamp(-limit, limit),
        basis: None,
    };
    if roll != 0.0 {
        let ahead = DVec3::from(eye.dir());
        let right = ahead.cross(DVec3::Y).normalize_or_zero();
        let up = right.cross(ahead);
        let turned = up * det::cos(roll) + right * det::sin(roll);
        eye.basis = Some([ahead.to_array(), turned.to_array()]);
    }
    eye
}

/// Its field of view, if it has its own.
pub fn own_fov(props: &Map) -> Option<f64> {
    let v = props.get("fov_override").and_then(py_float_of)?;
    (v > 0.0).then_some(v)
}

/// It stands still: it has no cutscene and no path.
pub fn still(props: &Map) -> bool {
    let empty = |k: &str| {
        let v = props.get(k).and_then(Value::as_str);
        v.is_none_or(|s| s.trim().is_empty())
    };
    empty("cutscene_file") && empty("path_target")
}

/// The still cameras with this tick, in the map's order.
fn all(world: &World, tick: &str) -> Vec<Handle> {
    let things = &world.things;
    let on = |&r: &usize| {
        let p = &things.props[r];
        things.kinds[r] == fio_world::kind::Kind::LogicCamera && p.get(tick).is_some_and(Value::truthy) && still(p)
    };
    (0..things.len())
        .filter(on)
        .map(|r| things.handle(r))
        .collect()
}

/// One of them, by a number that is another in every Play.
fn one(of: &[Handle], number: u64) -> Option<Handle> {
    let n = of.len() as u64;
    (n > 0).then(|| of[(number % n) as usize])
}

impl Views {
    /// Show what `camera` sees, for so many seconds or until told.
    pub fn show(&mut self, camera: Handle, seconds: Option<f64>) {
        let left = seconds.filter(|s| s.is_finite() && *s > 0.0);
        self.shown = Some(Shown {
            camera,
            left,
            waits: false,
        });
    }

    /// Back to the players' own eyes.
    pub fn hide(&mut self) {
        self.shown = None;
    }

    /// A game goes on that was kept: nothing begins.
    pub fn go_on(&mut self) {
        *self = Views {
            begun: true,
            ..Views::default()
        };
    }

    /// The camera whose view is shown.
    pub fn camera(&self) -> Option<Handle> {
        self.end.flatten().or(self.shown.map(|s| s.camera))
    }

    /// One tick of `dt`: whether the world waits in it. `alone`: one player;
    /// `key`: they press something; `over`: the level-complete screen is
    /// there; `number`: a number of this Play's.
    pub fn tick(
        &mut self,
        world: &World,
        dt: f64,
        alone: bool,
        key: bool,
        over: bool,
        number: impl Fn() -> u64,
    ) -> bool {
        if !std::mem::replace(&mut self.begun, true) && self.shown.is_none() {
            let first = one(&all(world, AT_START), number());
            self.shown = first.map(|camera| {
                let props = world.things.row(camera).map(|r| &world.things.props[r]);
                let own = props.and_then(|p| p.get(SECONDS)).and_then(py_float_of);
                let left = own.filter(|s| s.is_finite()).unwrap_or(SECONDS_DEFAULT);
                Shown {
                    camera,
                    left: (left > 0.0).then_some(left),
                    waits: true,
                }
            });
        }
        match (over, self.end) {
            (true, None) => self.end = Some(one(&all(world, AT_END), number())),
            (false, Some(_)) => self.end = None,
            _ => {}
        }
        let Some(s) = &mut self.shown else {
            return false;
        };
        let gone = world.things.row(s.camera).is_none();
        if gone || s.waits && (key || !alone) || s.left.is_some_and(|l| l <= 1e-9) {
            self.shown = None;
            return false;
        }
        if let Some(l) = &mut s.left {
            *l -= dt;
        }
        s.waits
    }

    /// What is seen, and how wide.
    pub fn seen(&self, world: &World) -> Option<(Eye, Option<f64>)> {
        let row = world.things.row(self.camera()?)?;
        let props = &world.things.props[row];
        let at = world.things.pos[row].to_array();
        Some((eye(at, props), own_fov(props)))
    }
}

/// Where who watches the game begins: a camera's place and look
/// (`respawn !player !spectator`).
pub fn for_spectators(world: &World, number: u64) -> Option<Handle> {
    one(&all(world, TO_SPECTATORS), number)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(cameras: &[&str]) -> World {
        let one = |(i, p): (usize, &&str)| {
            let own = r#""type":"logic_camera","name":"c""#;
            format!(r#"{{"type":"LogicCamera","pos":[{i},64,0],"properties":{{{own}{p}}}}}"#)
        };
        let things: Vec<String> = cameras.iter().enumerate().map(one).collect();
        let things = things.join(",");
        let text = format!(r#"{{"version":5,"brushes":[],"things":[{things}]}}"#);
        World::from_level(&fio_json::parse(&text).unwrap()).unwrap()
    }

    fn props(rotation: [f64; 3]) -> Map {
        let mut p = Map::new();
        p.insert(ROTATION, Value::Array(rotation.map(Value::Float).to_vec()));
        p
    }

    const DT: f64 = 0.1;

    #[test]
    fn a_map_that_ticks_nothing_shows_nothing() {
        let w = map(&["", r#","view_at_start":true,"path_target":"node""#]);
        let mut v = Views::default();
        assert!(!v.tick(&w, DT, true, false, true, || 7));
        assert_eq!(v.camera(), None);
        assert_eq!(for_spectators(&w, 0), None);
    }

    #[test]
    fn the_first_view_holds_the_world_for_its_time_or_until_a_key() {
        let w = map(&[r#","view_at_start":true,"view_seconds":0.3"#]);
        let run = |key: usize, alone: bool| {
            let mut v = Views::default();
            let waits = |&i: &usize| v.tick(&w, DT, alone, i == key, false, || 0);
            (0..100).take_while(waits).count()
        };
        assert_eq!((run(999, true), run(1, true), run(999, false)), (3, 1, 0));
        // 0: only a key.
        let w = map(&[r#","view_at_start":true,"view_seconds":0"#]);
        let mut v = Views::default();
        assert!((0..1000).all(|_| v.tick(&w, DT, true, false, false, || 0)));
        assert!(!v.tick(&w, DT, true, true, false, || 0));
        assert!(!v.tick(&w, DT, true, false, false, || 0), "only once");
        // A kept game goes on where it was.
        let mut v = Views::default();
        v.go_on();
        assert!(!v.tick(&w, DT, true, false, false, || 0));
    }

    #[test]
    fn every_one_of_several_has_its_turn_at_the_end() {
        let w = map(&[r#","view_at_end":true"#; 3]);
        let mut seen = Vec::new();
        for n in 0..3 {
            let mut v = Views::default();
            assert!(!v.tick(&w, DT, true, false, true, || n), "it holds nothing");
            seen.push(v.seen(&w).unwrap().0.pos[0]);
            v.tick(&w, DT, true, false, false, || n);
            assert_eq!(v.camera(), None, "the screen is gone, and the view");
        }
        assert_eq!(seen, [0.0, 1.0, 2.0]);
    }

    #[test]
    fn a_view_shown_by_wire_leaves_the_world_alone() {
        let w = map(&[""]);
        let camera = w.things.handle(0);
        let mut v = Views::default();
        v.show(camera, Some(0.2));
        let mut shown = 0;
        for _ in 0..9 {
            assert!(!v.tick(&w, DT, true, true, false, || 0));
            shown += usize::from(v.camera().is_some());
        }
        assert_eq!(shown, 2);
        v.show(camera, None);
        assert!((0..99).all(|_| !v.tick(&w, DT, true, true, false, || 0)));
        assert_eq!(v.camera(), Some(camera));
        v.hide();
        assert_eq!(v.camera(), None);
    }

    #[test]
    fn it_looks_where_it_is_aimed() {
        for to in [
            [1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0],
            [-3.0, 2.0, 1.0],
            [0.5, -4.0, -2.0],
        ] {
            let to = DVec3::from(to);
            let aimed = props(towards(to, 0.0).unwrap());
            let got = DVec3::from(eye([0.0; 3], &aimed).dir());
            assert!(got.dot(to.normalize_or_zero()) > 0.99999, "{to:?}: {got:?}");
        }
        assert_eq!(towards(DVec3::ZERO, 0.0), None);
    }

    #[test]
    fn a_roll_turns_the_head_clockwise() {
        // It looks to +X, so its right is +Z: the top of the head goes there.
        let e = eye([0.0; 3], &props([0.0, 0.0, 90.0]));
        let up = DVec3::from(e.basis.unwrap()[1]);
        assert!(up.distance(DVec3::Z) < 1e-6, "{up:?}");
    }
}
