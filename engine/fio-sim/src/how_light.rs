//! How light it is at a place, 0 (dark) to 1 (Rust only): the lamps that
//! reach it past what is in the way, the fires, the sun and the ambient
//! light. It is what a monster that is fooled by darkness goes by
//! (`fio_ai::mindful`), and the live value `light` ([`crate::live_values`]).
//!
//! It is worked out from what the map says and not from what is drawn, so it
//! is the same on every machine and with every renderer. It is no picture:
//! light that comes round corners, and a panorama's, is not in it.
//!
//! The lamps are kept in a table of numbers. Each look compares their
//! revisions and reads only the records that changed. No answer is kept: one
//! from a moment ago would make it matter who asked first, and a world put
//! back from a save, or a second player's, would play on otherwise.

use std::sync::Mutex;

use fio_json::{Map, Value};
use fio_math::{det, Vec3};
use fio_physics::SpatialGrid;
use fio_world::{Handle, Kind, World};

use crate::effect_render::EffectLook;
use crate::explosions::effects::FAMILY_EXPLOSION;
use crate::hd_sky::{HdSky, SKY_NONE};

/// So little is dark, and so much is as light as it matters (the light of a
/// shot, `muzzle_lights` in the application, goes by the same two).
const DARK: f64 = 0.12;
const LIT: f64 = 0.55;
/// The sun this strong lights whatever it shines on; a weaker one is a moon.
const FULL_SUN: f64 = 1.2;
/// How far the sun is looked for.
const SKYWARD: f64 = 6000.0;
/// What each place about that the sun shines on brings into a shadow, and how
/// far off they are.
const SHARE: f64 = 0.12;
const ABOUT: f64 = 240.0;

type P3 = [f64; 3];

/// A lamp, or something else that lights (dark: a strength of 0).
#[derive(Clone, Copy, Debug)]
struct Lamp {
    thing: Handle,
    revision: u32,
    /// Its record is away (streaming): read once that is back.
    away: bool,
    /// From the thing to where its light comes from.
    off: P3,
    reach: f64,
    /// Its intensity times the most of its colour.
    strength: f64,
    /// The way a spotlight shines, and the cosine of its edge.
    cone: Option<(P3, f64)>,
}

/// The sun and the light that is everywhere.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Sky {
    /// Toward the sun, and how light it makes what it shines on.
    sun: Option<(P3, f64)>,
    ambient: f64,
    /// A picture made darker (`hd_brightness` below 1).
    gain: f64,
}

#[derive(Debug, Default)]
struct Table {
    lamps: Vec<Lamp>,
    /// The Player Starts' revisions, which the map's sky is on.
    starts: Vec<(Handle, u32)>,
    sky: Sky,
}

#[derive(Debug, Default)]
pub struct HowLight {
    table: Mutex<Table>,
    /// The sky of this moment, on a map with a sky cycle.
    cycle: Option<Sky>,
    version: u64,
}

fn number(p: &Map, key: &str, or: f64) -> f64 {
    let v = match p.get(key) {
        Some(Value::Str(s)) => s.trim().parse().ok(),
        Some(v) => v.as_f64(),
        None => None,
    };
    v.filter(|v| v.is_finite()).unwrap_or(or)
}

fn on(p: &Map) -> bool {
    match p.get("state") {
        None => true,
        Some(Value::Str(s)) => matches!(
            s.trim().to_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        ),
        Some(v) => v.truthy(),
    }
}

fn three(p: &Map, key: &str, or: P3) -> P3 {
    let Some(a) = p.get(key).and_then(Value::as_array) else {
        return or;
    };
    let at = |i: usize| a.get(i).and_then(Value::as_f64).filter(|v| v.is_finite());
    match (at(0), at(1), at(2)) {
        (Some(x), Some(y), Some(z)) => [x, y, z],
        _ => or,
    }
}

fn cone(p: &Map) -> Option<(P3, f64)> {
    if !p.get("spot_enabled").is_some_and(Value::truthy) {
        return None;
    }
    let turn = |key, or| det::sin_cos(number(p, key, or).to_radians());
    let ((ys, yc), (ps, pc)) = (turn("spot_yaw", 0.0), turn("spot_pitch", -90.0));
    let edge = number(p, "spot_angle", 45.0).clamp(2.0, 170.0) / 2.0;
    Some(([pc * yc, ps, -pc * ys], det::cos(edge.to_radians())))
}

fn lamp_of(world: &World, row: usize) -> Lamp {
    let t = &world.things;
    let p = &t.props[row];
    let mut lamp = Lamp {
        thing: t.handle(row),
        revision: t.revision[row],
        away: t.is_away(row),
        off: [0.0; 3],
        reach: 0.0,
        strength: 0.0,
        cone: None,
    };
    if lamp.away {
        return lamp;
    }
    if t.kinds[row] == Kind::Effect {
        let look = EffectLook::of(p);
        if look.authored_family != FAMILY_EXPLOSION && look.light_enabled {
            let most = look.light_colour.into_iter().fold(0.0, f32::max);
            lamp.reach = f64::from(look.params[3]);
            lamp.strength = f64::from(look.params[2] * most);
        }
        return lamp;
    }
    if !on(p) {
        return lamp;
    }
    let colour = three(p, "colour", [255.0; 3]);
    let most = colour.into_iter().fold(0.0, f64::max).min(255.0) / 255.0;
    lamp.strength = number(p, "intensity", 1.0).max(0.0) * most;
    if t.kinds[row] == Kind::LightVolume {
        lamp.off = three(p, "source_offset", [0.0; 3]);
        let size = three(p, "volume_size", [256.0; 3]);
        let far = |k: usize| det::powi(size[k].abs().max(8.0) / 2.0 + lamp.off[k].abs(), 2);
        lamp.reach = (far(0) + far(1) + far(2)).sqrt() + 1.0;
    } else {
        lamp.reach = number(p, "radius", 512.0).abs();
        lamp.cone = cone(p);
    }
    lamp
}

fn sky_of(hd: &HdSky) -> Sky {
    let strength = (hd.sun_intensity / FULL_SUN).clamp(0.0, 1.0);
    let shines = hd.sun && hd.sky != SKY_NONE && strength > 0.0 && hd.sun_elevation > 0.0;
    let (s, c) = det::sin_cos(hd.sun_elevation.clamp(1.0, 89.5).to_radians());
    let (east, north) = det::sin_cos(hd.sun_azimuth.to_radians());
    Sky {
        sun: shines.then_some(([east * c, s, north * c], strength)),
        ambient: hd.ambient_light().into_iter().fold(0.0, f64::max),
        gain: hd.brightness.clamp(0.0, 1.0),
    }
}

impl Table {
    /// Take in what changed.
    fn look(&mut self, world: &World) {
        let t = &world.things;
        let kinds = [Kind::Light, Kind::LightVolume, Kind::Effect];
        let mut n = 0;
        for row in kinds.into_iter().flat_map(|k| t.of_kind(k)) {
            let is = (t.handle(row), t.revision[row], t.is_away(row));
            match self.lamps.get_mut(n) {
                Some(l) if (l.thing, l.revision, l.away) == is => {}
                Some(l) => *l = lamp_of(world, row),
                None => self.lamps.push(lamp_of(world, row)),
            }
            n += 1;
        }
        self.lamps.truncate(n);
        let starts = || {
            let rows = t.of_kind(Kind::PlayerStart);
            rows.map(|r| (t.handle(r), t.revision[r]))
        };
        if self.sky == Sky::default() || !starts().eq(self.starts.iter().copied()) {
            self.starts = starts().collect();
            self.sky = sky_of(&crate::hd_sky::map_sky(world));
        }
    }

    /// The light at `p`, up to what is enough.
    fn at(&self, world: &World, sky: &Sky, p: P3, clear: impl Fn(P3, P3) -> bool) -> f64 {
        let mut light = sky.ambient;
        let enough = LIT / sky.gain.max(0.05);
        let t = &world.things;
        for l in &self.lamps {
            let Some(row) = t.row(l.thing).filter(|_| l.strength > 0.0) else {
                continue;
            };
            let from = t.pos[row].to_array();
            let from = [0, 1, 2].map(|k| from[k] + l.off[k]);
            let d = [0, 1, 2].map(|k| p[k] - from[k]);
            let far = d.iter().map(|v| v * v).sum::<f64>();
            if far >= l.reach * l.reach || t.is_off(row) || t.hidden(row) {
                continue;
            }
            let far = far.sqrt();
            let more = det::powi(1.0 - far / l.reach, 2) * l.strength;
            let outside = |(way, edge): (P3, f64)| {
                let along: f64 = (0..3).map(|k| d[k] * way[k]).sum();
                along < edge * far
            };
            if more > 0.01 && !l.cone.is_some_and(outside) && clear(p, from) {
                light += more;
                if light >= enough {
                    return light;
                }
            }
        }
        let Some((way, strength)) = sky.sun else {
            return light;
        };
        let shines = |at: P3| clear(at, [0, 1, 2].map(|k| at[k] + way[k] * SKYWARD));
        if shines(p) {
            return light + strength;
        }
        for (x, z) in [(ABOUT, 0.0), (0.0, ABOUT), (-ABOUT, 0.0), (0.0, -ABOUT)] {
            let at = [p[0] + x, p[1], p[2] + z];
            if clear(p, at) && shines(at) {
                light += SHARE * strength;
            }
        }
        light
    }
}

/// What is lit past: light comes in through a pane.
fn lets_light_through(world: &World, brush: Handle) -> bool {
    let b = &world.brushes;
    b.row(brush).is_some_and(|row| {
        let shader = b.records[row].get("shader").and_then(Value::as_str);
        matches!(shader, Some("Glass" | "Glow" | "Fog" | "Water"))
    })
}

impl HowLight {
    /// The sky cycle's moment, once a tick.
    pub fn follow(&mut self, cycle: &crate::sky_cycle::SkyCycleRuntime) {
        if self.version != cycle.look_version() {
            self.version = cycle.look_version();
            let sky = cycle.frame().and_then(|f| f.hd_sky.as_ref());
            self.cycle = sky.map(sky_of);
        }
    }

    /// How light it is at `p`, 0 to 1.
    pub fn at(&self, world: &World, grid: &SpatialGrid, p: P3) -> f64 {
        fio_prof::scope!("how light");
        let mut table = self.table.lock().unwrap_or_else(|e| e.into_inner());
        table.look(world);
        let v = |p: P3| Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32);
        let clear = |a, b| grid.sight_past(v(a), v(b), true, |h| lets_light_through(world, h));
        let sky = self.cycle.unwrap_or(table.sky);
        let t = (table.at(world, &sky, p, clear) * sky.gain - DARK) / (LIT - DARK);
        let t = t.clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    }
}

#[cfg(test)]
mod tests {
    use crate::input::TickInput;
    use crate::session::PlaySession;
    use fio_json::Value;
    use fio_world::World;

    /// A floor under a roof, a lamp over the middle, a wall beside it.
    fn room(start: &str, lamp: &str) -> World {
        let text = format!(
            r#"{{"version":5,"brushes":[
              {{"id":"floor","pos":[0,-8,0],"size":[4096,16,4096]}},
              {{"id":"roof","pos":[-1024,520,0],"size":[2048,16,4096]}},
              {{"id":"wall","pos":[-300,256,0],"size":[16,512,2048]}}],
             "things":[{{"type":"playerstart","pos":[-100,40,0],"properties":{{"type":"playerstart","name":"start","primary":true{start}}}}},
              {{"type":"light","pos":[-100,300,0],"properties":{{"type":"light","name":"lamp","id":"lamp","radius":700,"intensity":2{lamp}}}}}]}}"#
        );
        World::from_level(&fio_json::parse(&text).unwrap()).unwrap()
    }

    fn at(s: &mut PlaySession, w: &World, x: f64) -> f64 {
        s.gameplay.state.how_light.follow(&s.sky_cycle);
        let light = s.gameplay.state.how_light.at(w, &s.grid, [x, 60.0, 0.0]);
        assert!((0.0..=1.0).contains(&light));
        light
    }

    #[test]
    fn it_is_light_by_a_lamp_and_dark_behind_a_wall_and_once_it_is_off() {
        let mut w = room("", "");
        let mut s = PlaySession::start(&mut w).unwrap();
        s.step(&mut w, &TickInput::default());
        assert!(at(&mut s, &w, -100.0) > 0.9);
        assert!(at(&mut s, &w, -340.0) < 0.05, "behind the wall");
        assert!(at(&mut s, &w, 1500.0) < 0.05, "out of its reach");
        let lamp = w.things.handle(1);
        w.set_thing_property(lamp, "state", Value::Bool(false));
        assert!(at(&mut s, &w, -100.0) < 0.05, "off");
        w.set_thing_property(lamp, "state", Value::Bool(true));
        w.set_thing_pos(lamp, fio_math::DVec3::new(1500.0, 300.0, 0.0));
        assert!(
            at(&mut s, &w, 1500.0) > 0.9 && at(&mut s, &w, -100.0) < 0.05,
            "moved"
        );
        // Asked before or not, in the same tick: the same answer.
        let here = [-100.0, 60.0, 0.0];
        let dark = s.gameplay.state.how_light.at(&w, &s.grid, here);
        w.set_thing_pos(lamp, fio_math::DVec3::new(-100.0, 300.0, 0.0));
        assert!(dark < 0.05 && s.gameplay.state.how_light.at(&w, &s.grid, here) > 0.9);
        s.stop(&mut w);
    }

    #[test]
    fn a_spotlight_lights_what_it_shines_on() {
        let mut w = room("", r#","spot_enabled":true,"spot_angle":30"#);
        let mut s = PlaySession::start(&mut w).unwrap();
        assert!(at(&mut s, &w, -100.0) > 0.9 && at(&mut s, &w, 100.0) < 0.05);
        s.stop(&mut w);
    }

    #[test]
    fn the_sun_lights_the_open_and_a_moon_does_not() {
        let sky = r#","hd_sky":"procedural","hd_sun_elevation":80,"hd_sun_intensity":"#;
        for (sun, open) in [("3.4", 0.95..=1.0), ("0.05", 0.0..=0.2)] {
            let mut w = room(&format!("{sky}{sun}"), r#","state":false"#);
            let mut s = PlaySession::start(&mut w).unwrap();
            assert!(open.contains(&at(&mut s, &w, 1500.0)), "{sun}");
            assert!(at(&mut s, &w, -1500.0) < 0.2, "under the roof");
            s.stop(&mut w);
        }
    }

    #[test]
    fn a_wire_can_ask_how_light_it_is() {
        let mut w = room("", "");
        let mut s = PlaySession::start(&mut w).unwrap();
        s.step(&mut w, &TickInput::default());
        let (host, _) = s.logic(&mut w);
        let said = host.live("!player", "light");
        assert!(matches!(said, Some(fio_logic::values::StateValue::Float(v)) if v > 0.9));
        s.stop(&mut w);
    }
}
