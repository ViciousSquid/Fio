//! LogicState's live values (Rust only): keys that are worked out when
//! `GetValue` or `Compare` asks, and never stored. A key of that name that
//! *is* stored is the store's own. Each is about whoever began the chain:
//!
//! | key | value |
//! |---|---|
//! | `sees:<who>` | nothing solid is between their eyes |
//! | `distance:<who>` | how far, in world units |
//! | `ground` | the height of what is under it, terrain or solid |
//! | `fits:<who>` | its body has room where that is |
//! | `nearest:<kind>` | the UUID of the nearest one of that kind |
//! | `light` | how light it is where it is, 0 dark to 1 ([`crate::how_light`]) |
//! | `heat` | how busy the navigation is where it stands, 0 to 1 |
//! | `heat:<n>` | the same at the `n`th busiest place |
//! | `busiest:<n>` | the `n`th busiest place of the navigation, `x y z` |
//! | `prop:<key>` | a property of its own, but for the engine's (`_...`) |
//!
//! `heat` and `busiest` are there where a navigation mesh keeps a heat map
//! ([`fio_nav::heat`]); without one there is no such key.
//!
//! `<who>` is `player` (or `!player`, `!player2`), a name or a UUID.

use fio_json::Value;
use fio_logic::values::{load_json_value, StateValue};
use fio_logic::{player_word, PLAYER_TOKEN};
use fio_math::{DVec3, Vec3};
use fio_world::store::ThingStore;
use fio_world::{Kind, ObjectRef, World};

use fio_ai::constants::{monster_eye_rise, monster_sprite_height, MONSTER_WALL_MARGIN};
use fio_geometry::kinds::PASS_MONSTERS;
use fio_nav::turn;

use crate::io_host::Host;

/// Something that can be asked about: where its middle, its eyes and its
/// feet are.
#[derive(Clone, Copy, Debug)]
struct Body {
    at: DVec3,
    eyes: f64,
    half_height: f64,
    /// Whether it flies or walks, if it does either.
    flies: Option<bool>,
    /// Which way up it is (`fio_nav::turn::UPS`): not always the world's,
    /// under a gravity volume.
    up: u8,
}

impl Body {
    /// (A flyer of a mesh is upright wherever it is.)
    fn feet(&self) -> [f64; 3] {
        let up = if self.flies == Some(true) { 0 } else { self.up };
        turn::above(up, self.at.to_array(), -self.half_height)
    }

    fn eye(&self) -> Vec3 {
        let [x, y, z] = turn::above(self.up, self.at.to_array(), self.eyes);
        Vec3::new(x as f32, y as f32, z as f32)
    }
}

pub(crate) fn kind_word(kind: &str) -> String {
    kind.chars()
        .filter(|c| *c != '_')
        .flat_map(char::to_lowercase)
        .collect()
}

/// How far an object's eyes are above its middle.
pub(crate) fn eyes_of(world: &World, o: ObjectRef) -> f64 {
    let ObjectRef::Thing(h) = o else { return 0.0 };
    match world.things.row(h) {
        Some(row) if world.things.kinds[row] == Kind::Monster => {
            monster_eye_rise(&world.things.props[row])
        }
        _ => 0.0,
    }
}

/// Whether the thing of a row is of the kind [`kind_word`] made `word` of:
/// by number, and by its text only when the engine has no name for it.
pub(crate) fn kind_test<'a>(t: &'a ThingStore, word: &'a str) -> impl Fn(usize) -> bool + 'a {
    let kind = Kind::of(word);
    let same = |text: &str| {
        let letters = text.chars().filter(|c| *c != '_');
        letters.flat_map(char::to_lowercase).eq(word.chars())
    };
    move |r| t.kinds[r] == kind && (kind != Kind::Other || same(&t.kind[r]))
}

fn gone(world: &World, r: usize) -> bool {
    world.things.is_off(r) || world.things.props[r].get("dead").is_some_and(Value::truthy)
}

impl Host<'_> {
    /// A property as it is in the running world.
    fn live_property(&self, e: fio_logic::EntityRef, key: &str) -> Option<&Value> {
        let w = &*self.world;
        match self.index.object(e)? {
            ObjectRef::Brush(h) => w.brushes.live_value(w.brushes.row(h)?, key),
            ObjectRef::Thing(h) => w.things.live_value(w.things.row(h)?, key),
        }
    }

    /// The middle of what a word names, a brush's as triggers measure it.
    pub(crate) fn whereabouts(&self, word: &str) -> Option<DVec3> {
        self.body(word).map(|b| b.at)
    }

    fn body(&self, word: &str) -> Option<Body> {
        if let Some(id) = player_word(word) {
            let b = &self.players.named(id)?.body;
            let at = DVec3::new(b.pos.x as f64, b.pos.y as f64, b.pos.z as f64);
            return Some(Body {
                at,
                eyes: b.view_height(),
                half_height: b.height as f64 / 2.0,
                flies: Some(b.flies),
                up: crate::nav::foot_of(b).up,
            });
        }
        let e = self
            .index
            .find_by_name(word)
            .or_else(|| self.index.find_by_id(self.world, word))?;
        match self.index.object(e)? {
            ObjectRef::Brush(_) => {
                let at = fio_logic::triggers::TriggerHost::use_centre(self, e);
                Some(Body {
                    at: DVec3::from_array(at),
                    eyes: 0.0,
                    half_height: 0.0,
                    flies: None,
                    up: 0,
                })
            }
            ObjectRef::Thing(h) => {
                let row = self.world.things.row(h)?;
                let p = &self.world.things.props[row];
                let (half_height, flies) = match self.world.things.kinds[row] {
                    Kind::Monster => {
                        let kind = p.get("monster_type").and_then(Value::as_str);
                        (monster_sprite_height(p) / 2.0, Some(kind == Some("flying")))
                    }
                    _ => (0.0, None),
                };
                Some(Body {
                    at: self.world.things.pos[row],
                    eyes: eyes_of(self.world, ObjectRef::Thing(h)),
                    half_height,
                    flies,
                    up: p.get("_sprite_up").and_then(Value::as_i64).map_or(0, |i| i.clamp(0, 5) as u8),
                })
            }
        }
    }

    pub(crate) fn live(&self, who: &str, key: &str) -> Option<StateValue> {
        let (what, of) = key.split_once(':').unwrap_or((key, ""));
        let me = |h: &Self| h.body(who);
        let other = || self.body(if of == "player" { PLAYER_TOKEN } else { of });
        match what {
            "distance" => Some(StateValue::Float((other()?.at - me(self)?.at).length())),
            "sees" => Some(StateValue::Bool(self.grid.has_line_of_sight(
                me(self)?.eye(),
                other()?.eye(),
                true,
            ))),
            // (The way it is pulled, as a gravity volume has it.)
            "gravity" if of.is_empty() => {
                Some(StateValue::Str(turn::gravity_name(me(self)?.up).into()))
            }
            "ground" if of.is_empty() => {
                let Body { at, .. } = me(self)?;
                let solid = self.grid.raycast_down(at.x, at.z, at.y, 0);
                let terrain = self
                    .grid
                    .terrain()
                    .and_then(|t| t.height_at(at.x, at.z))
                    .filter(|h| *h <= at.y);
                solid
                    .into_iter()
                    .chain(terrain)
                    .reduce(f64::max)
                    .map(StateValue::Float)
            }
            "fits" => {
                // Its middle put there, as `setpos` would.
                let at = other()?.at;
                let feet = at.y - me(self)?.half_height + 1.0;
                let wall =
                    self.grid
                        .overlaps_wall(at.x, feet, at.z, MONSTER_WALL_MARGIN, PASS_MONSTERS);
                Some(StateValue::Bool(!wall))
            }
            "nearest" if !of.is_empty() => {
                let (at, kind) = (me(self)?.at, kind_word(of));
                let t = &self.world.things;
                let is = kind_test(t, &kind);
                let mut near: Option<(f64, usize)> = None;
                for r in 0..t.len() {
                    let far = (t.pos[r] - at).length_squared();
                    // (The place first: few are nearer than all before.)
                    let nearer = near.is_none_or(|(least, _)| far.total_cmp(&least).is_lt());
                    if nearer && is(r) && *t.ids[r] != *who && !gone(self.world, r) {
                        near = Some((far, r));
                    }
                }
                near.map(|(_, r)| StateValue::Str(t.ids[r].to_string()))
            }
            "light" if of.is_empty() => {
                let at = me(self)?.at.to_array();
                let light = self.state.how_light.at(self.world, self.grid, at);
                Some(StateValue::Float(light))
            }
            "heat" if of.is_empty() => {
                let heat = self.state.nav.as_ref()?.heat.as_ref()?;
                let me = me(self)?;
                Some(StateValue::Float(heat.at(me.feet(), me.flies)))
            }
            "heat" => {
                let heat = self.state.nav.as_ref()?.heat.as_ref()?;
                let me = me(self)?;
                let at = heat.busiest(me.feet(), of.trim().parse().ok()?, me.flies)?;
                Some(StateValue::Float(heat.at(at, me.flies)))
            }
            "busiest" => {
                let heat = self.state.nav.as_ref()?.heat.as_ref()?;
                let nth = if of.is_empty() {
                    1
                } else {
                    of.trim().parse().ok()?
                };
                let me = me(self)?;
                let [x, y, z] = heat.busiest(me.feet(), nth, me.flies)?;
                Some(StateValue::Str(format!("{x} {y} {z}")))
            }
            // (What the engine keeps for itself is nobody's to ask.)
            "prop" if of.starts_with('_') => None,
            "prop" => match player_word(who) {
                Some(id) => {
                    let p = self.players.named(id)?;
                    let v = &p.vitals;
                    match of {
                        "name" if !p.name.is_empty() => Some(StateValue::Str(p.name.clone())),
                        "health" => Some(StateValue::Float(v.health)),
                        "armor" | "armour" => Some(StateValue::Float(v.armor)),
                        _ => None,
                    }
                }
                None => match self.live_property(self.index.find_by_id(self.world, who)?, of)? {
                    Value::Array(_) | Value::Object(_) => None,
                    v => Some(load_json_value(v)),
                },
            },
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::input::TickInput;
    use crate::session::PlaySession;
    use fio_json::Value;
    use fio_world::World;

    /// A floor, a wall between `far` and the rest, and wires from each asker
    /// to the LogicState `ask`, whose answers go to `yes`, `no` and `said`.
    fn world(more: &str) -> World {
        let io = |o: &str, t: &str, i: &str, p: &str| {
            format!(
                r#"{{"output":"{o}","target":"{t}","input":"{i}","parameter":"{p}","delay":0.0,"fire_once":false}}"#
            )
        };
        let answers = [
            io("OnTrue", "notes", "SetValue", "last=pass"),
            io("OnFalse", "notes", "SetValue", "last=fail"),
            io("OnKeyNotFound", "notes", "SetValue", "last=missing"),
            io("OnValueRead", "notes", "SetValue", "last={value}"),
        ];
        let text = format!(
            r#"{{"version":5,"brushes":[
              {{"name":"floor","pos":[0,-8,0],"size":[4096,16,4096]}},
              {{"name":"wall","pos":[500,128,0],"size":[16,256,2048]}}
            ],"things":[
              {{"type":"playerstart","pos":[0,40,0],"properties":{{"type":"playerstart","name":"start","primary":true,"angle":0}}}},
              {{"type":"monster","pos":[300,96,0],"properties":{{"name":"near","id":"m-near","health":70,"triggered":true}}}},
              {{"type":"monster","pos":[800,96,0],"properties":{{"name":"far","id":"m-far","triggered":true}}}},
              {{"type":"path_node","pos":[500,96,0],"properties":{{"name":"in_wall","id":"n-wall"}}}},
              {{"type":"path_node","pos":[0,96,600],"properties":{{"name":"open","id":"n-open"}}}},
              {{"type":"logic_state","pos":[0,0,0],"properties":{{"type":"logic_state","name":"ask","id":"s-ask","store_name":"live_ask","initial_data":{{"distance:near":5}}}},"io_connections":[{}]}},
              {{"type":"logic_state","pos":[0,0,0],"properties":{{"type":"logic_state","name":"notes","id":"s-notes","store_name":"live_notes"}}}}
              {more}
            ]}}"#,
            answers.join(",")
        );
        World::from_level(&fio_json::parse(&text).unwrap()).unwrap()
    }

    fn asked(who: &str, input: &str, question: &str) -> String {
        asked_over(None, who, input, question)
    }

    /// [`asked`], with level terrain this high.
    fn asked_over(height: Option<f64>, who: &str, input: &str, question: &str) -> String {
        let mut w = world("");
        let mut s = PlaySession::start(&mut w).unwrap();
        let hill = height.map(|height| {
            std::sync::Arc::new(fio_physics::FlatTerrain {
                height,
                solid: true,
            }) as _
        });
        s.grid.set_terrain(hill);
        s.step(&mut w, &TickInput::default());
        let of = |w: &World, n: &str| {
            (0..w.things.len())
                .find(|&r| &*w.things.names[r] == n)
                .map(|r| w.things.handle(r))
                .unwrap()
        };
        let from = of(&w, who);
        let c = fio_json::parse(&format!(
            r#"[{{"output":"OnHurt","target":"ask","input":"{input}","parameter":"{question}","delay":0.0,"fire_once":false}}]"#
        ));
        let Value::Array(c) = c.unwrap() else {
            panic!()
        };
        s.rewire(&mut w, fio_world::ObjectRef::Thing(from), c);
        s.fire_thing_output(&mut w, from, "OnHurt");
        let e = s.index.find_by_name("notes").unwrap();
        let v = s
            .index
            .logic_data(e)
            .and_then(|d| d.get("last").map(fio_logic::values::format_value));
        s.stop(&mut w);
        v.unwrap_or_default()
    }

    #[test]
    fn a_logic_state_answers_about_the_world() {
        let compare = |who: &str, q: &str| asked(who, "Compare", q);
        let read = |who: &str, q: &str| asked(who, "GetValue", q);
        assert_eq!(compare("near", "sees:player == true"), "pass");
        assert_eq!(
            compare("far", "sees:player == true"),
            "fail",
            "a wall between"
        );
        assert_eq!(compare("near", "sees:far == true"), "fail");
        assert_eq!(compare("near", "distance:player < 310"), "pass");
        assert_eq!(compare("near", "distance:m-far == 500"), "pass", "by UUID");
        assert_eq!(read("near", "ground"), "0.0");
        assert_eq!(compare("near", "fits:open == true"), "pass");
        assert_eq!(compare("near", "fits:in_wall == true"), "fail");
        assert_eq!(read("near", "nearest:monster"), "m-far", "never itself");
        assert_eq!(
            read("start", "nearest:monster"),
            "m-near",
            "the player asks"
        );
        assert_eq!(read("near", "prop:health"), "70");
        assert_eq!(read("start", "prop:health"), "100.0");
        // No such thing, no such key: as for any key that is not there.
        assert_eq!(compare("near", "sees:nobody == true"), "missing");
        assert_eq!(read("near", "score"), "missing");
        // A key the map keeps under such a name is the map's.
        assert_eq!(read("far", "distance:near"), "5");
    }

    #[test]
    fn the_ground_is_the_higher_of_the_terrain_and_the_floor() {
        assert_eq!(asked_over(Some(20.0), "near", "GetValue", "ground"), "20.0");
        assert_eq!(asked_over(Some(-50.0), "near", "GetValue", "ground"), "0.0");
    }

    #[test]
    fn a_spawner_spawns_at_anything_and_tells_who() {
        let mut w = world(
            r#",{"type":"logic_spawner","pos":[-100,300,0],"properties":{"type":"logic_spawner","name":"drop","id":"s-drop","spawn_type":"Light","target_node":"!activator"},
                "io_connections":[
                  {"output":"OnSpawn","target":"notes","input":"SetValue","parameter":"last={value}","delay":0.0,"fire_once":false},
                  {"output":"OnSpawn","target":"cmd","input":"RunCommand","parameter":"","delay":0.0,"fire_once":false},
                  {"output":"OnSpawn","target":"cmd","input":"RunCommand","parameter":"setprop {value} team 2","delay":0.0,"fire_once":false}]},
               {"type":"logic_command","pos":[0,0,0],"properties":{"type":"logic_command","name":"cmd","id":"s-cmd","command":"fps"}}"#,
        );
        let before = w.to_level();
        let mut s = PlaySession::start(&mut w).unwrap();
        s.step(&mut w, &TickInput::default());
        let of = |w: &World, n: &str| {
            (0..w.things.len())
                .find(|&r| &*w.things.names[r] == n)
                .map(|r| w.things.handle(r))
                .unwrap()
        };
        let far = of(&w, "far");
        let c = fio_json::parse(
            r#"[{"output":"OnDeath","target":"drop","input":"Spawn","parameter":"","delay":0.0,"fire_once":false}]"#,
        );
        let Value::Array(c) = c.unwrap() else {
            panic!()
        };
        s.rewire(&mut w, fio_world::ObjectRef::Thing(far), c);
        let made = |w: &World| {
            let r = w.things.len() - 1;
            (w.things.pos[r].to_array(), w.things.ids[r].to_string())
        };
        s.fire_thing_output(&mut w, far, "OnDeath");
        let (at, id) = made(&w);
        assert_eq!((at[0], at[2]), (800.0, 0.0), "where it died");
        let e = s.index.find_by_name("notes").unwrap();
        let last = s
            .index
            .logic_data(e)
            .and_then(|d| d.get("last").map(fio_logic::values::format_value));
        assert_eq!(last.as_deref(), Some(&*id));
        // A blank wire still runs the command's own line.
        assert_eq!(
            s.gameplay.state.console_commands,
            ["fps".to_string(), format!("setprop {id} team 2")]
        );
        for (target, x) in [
            ("m-near", 300.0),
            ("wall", 500.0),
            ("open", 0.0),
            ("!player", 0.0),
            ("nowhere", -100.0),
        ] {
            s.fire_input(&mut w, "drop", "SetTargetNode", target);
            s.fire_input(&mut w, "drop", "Spawn", "");
            assert_eq!(made(&w).0[0], x, "{target}");
        }
        s.stop(&mut w);
        assert_eq!(w.to_level(), before);
    }
}
