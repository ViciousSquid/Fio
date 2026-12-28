//! What a shot and an aim ask of every monster, in rows.
//!
//! A shot tests its rays against each monster of the map, and a third-person
//! camera asks each frame what the player looks at. A row holds what that
//! takes of a monster's record, and is read again only when the record's
//! revision has moved; a hidden monster's is not read at all. Where it
//! stands is a column of the World and is asked there.

use fio_json::{Map, Value};
use fio_world::fasthash::FastMap;
use fio_world::{Handle, Kind, World};

/// The size of `hit_sphere`'s sphere, which player shots and melee test for
/// a monster.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Sphere {
    sprite_height: f64,
    radius: f64,
}

impl Sphere {
    pub fn of(props: &Map) -> Sphere {
        let get = |key: &str, default: f64| match props.get(key) {
            None => default,
            Some(v) => fio_ai::props::py_float(v).unwrap_or(default),
        };
        let sprite_width = get("sprite_width", 64.0);
        let sprite_height = get("sprite_height", 128.0);
        Sphere {
            sprite_height,
            radius: (sprite_width * 0.75).max(sprite_height * 0.4).max(48.0),
        }
    }

    /// A flying monster's of the size a player who is a flyer has.
    pub const FLYER: Sphere = Sphere {
        sprite_height: crate::play_camera::FLYER,
        radius: crate::play_camera::FLYER * 0.75,
    };

    /// Centre and radius for a monster at `pos`.
    pub fn at(&self, pos: [f64; 3]) -> ([f64; 3], f64) {
        let feet_y = pos[1] - self.sprite_height * 0.5;
        let centre = [pos[0], feet_y + self.sprite_height * 0.45, pos[2]];
        (centre, self.radius)
    }
}

#[derive(Clone, Copy, Debug)]
struct Row {
    monster: Handle,
    /// Its row of the things.
    at: usize,
    /// `ThingStore::revision` of what was read; none was yet.
    read: Option<u32>,
    dead: bool,
    /// Not one of the player's allies.
    hostile: bool,
    sphere: Sphere,
}

impl Row {
    /// One not read yet.
    fn new(monster: Handle, at: usize) -> Row {
        Row {
            monster,
            at,
            read: None,
            dead: false,
            hostile: false,
            sphere: Sphere::of(&Map::new()),
        }
    }

    fn read(&mut self, world: &World) {
        let p = &world.things.props[self.at];
        self.read = Some(world.things.revision[self.at]);
        self.dead = p.get("dead").is_some_and(Value::truthy);
        self.hostile = fio_ai::props::hunts_player(p);
        self.sphere = Sphere::of(p);
    }
}

/// A living monster in sight of everyone, and the sphere to hit.
pub(crate) struct Target {
    pub monster: Handle,
    pub hostile: bool,
    pub centre: [f64; 3],
    pub radius: f64,
}

/// The monsters, in things order.
#[derive(Debug, Default)]
pub(crate) struct Targets {
    rows: Vec<Row>,
    /// The World's counts of what came, went and changed kind, as the list
    /// was made.
    listed: Option<(u64, u64)>,
    /// Records read (a work count).
    pub reads: u64,
}

impl Targets {
    /// The rows as the World is now.
    pub fn refresh(&mut self, world: &World) {
        let t = &world.things;
        let now = Some((world.thing_epoch, t.rekinded));
        let was = std::mem::replace(&mut self.listed, now);
        // Those that came or went, where they are few and no thing has been
        // made another kind.
        let passed = was
            .filter(|was| *was != (world.thing_epoch, t.rekinded) && was.1 == t.rekinded)
            .and_then(|was| world.things_since(was.0));
        if let Some(passed) = passed {
            if passed.iter().any(|p| !p.1) {
                // (Those after one that went have moved up.)
                self.rows.retain_mut(|row| {
                    let at = t.row(row.monster);
                    row.at = at.unwrap_or(row.at);
                    at.is_some()
                });
            }
            for (h, came) in passed {
                let at = t.row(h).filter(|_| came);
                self.rows.extend(
                    at.filter(|&at| t.kinds[at] == Kind::Monster)
                        .map(|at| Row::new(h, at)),
                );
            }
        } else if was != now {
            let known: FastMap<Handle, Row> = self.rows.drain(..).map(|r| (r.monster, r)).collect();
            self.rows.extend(t.of_kind(Kind::Monster).map(|at| {
                let monster = t.handle(at);
                let known = known.get(&monster);
                known.map_or_else(|| Row::new(monster, at), |k| Row { at, ..*k })
            }));
        }
        for row in &mut self.rows {
            if !t.hidden(row.at) && row.read != Some(t.revision[row.at]) {
                row.read(world);
                self.reads += 1;
            }
        }
        #[cfg(debug_assertions)]
        assert!(
            (self.rows.iter().map(|r| r.at)).eq(t.of_kind(Kind::Monster)),
            "the monsters listed for a shot"
        );
        #[cfg(debug_assertions)]
        for row in self.rows.iter().filter(|r| !t.hidden(r.at)) {
            let mut now = *row;
            now.read(world);
            let of = |r: &Row| (r.dead, r.hostile, r.sphere);
            debug_assert_eq!(of(row), of(&now), "{:?} changed untold", row.monster);
        }
    }

    /// Those that can be hit, as of the last [`Targets::refresh`].
    pub fn living<'a>(&'a self, world: &'a World) -> impl Iterator<Item = Target> + 'a {
        let t = &world.things;
        let seen = self.rows.iter().filter(|r| !r.dead && !t.hidden(r.at));
        seen.map(|r| {
            let (centre, radius) = r.sphere.at(t.pos[r.at].to_array());
            Target {
                monster: r.monster,
                hostile: r.hostile,
                centre,
                radius,
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the rows say, and what the records do.
    fn both(world: &World, targets: &mut Targets) -> [Vec<(Handle, bool, [f64; 3], f64)>; 2] {
        targets.refresh(world);
        let rows = targets.living(world);
        let rows = rows.map(|t| (t.monster, t.hostile, t.centre, t.radius));
        let t = &world.things;
        let records = (0..t.len()).filter(|&r| &*t.kind[r] == "monster" && !t.hidden(r));
        let records = records.filter(|&r| !t.props[r].get("dead").is_some_and(Value::truthy));
        let records = records.map(|r| {
            let p = &t.props[r];
            let (centre, radius) = crate::combat::hit_sphere(t.pos[r].to_array(), p);
            (t.handle(r), fio_ai::props::hunts_player(p), centre, radius)
        });
        [rows.collect(), records.collect()]
    }

    #[test]
    fn a_record_is_read_again_only_when_it_changed() {
        let map = r#"{"brushes": [], "things": [
            {"type": "monster", "pos": [0,0,0], "properties": {"name": "a"}},
            {"type": "light", "pos": [0,0,0], "properties": {"name": "l"}},
            {"type": "monster", "pos": [9,0,0], "properties": {"name": "b", "sprite_height": 300}},
            {"type": "monster", "pos": [5,0,0], "properties": {"name": "c", "hidden": true}}]}"#;
        let mut w = World::from_level(&fio_json::parse(map).unwrap()).unwrap();
        let [a, light, b, c] = [0, 1, 2, 3].map(|r| w.things.handle(r));
        let mut targets = Targets::default();
        let mut check = |w: &World, living: usize, reads: u64| {
            let [rows, records] = both(w, &mut targets);
            assert_eq!(rows, records);
            assert_eq!((rows.len(), targets.reads), (living, reads));
        };
        check(&w, 2, 2);
        check(&w, 2, 2);
        // A place is no part of a row.
        w.set_thing_pos(a, fio_math::DVec3::new(1.0, 2.0, 3.0));
        check(&w, 2, 2);
        w.set_thing_property(b, "sprite_width", Value::Int(900));
        check(&w, 2, 3);
        w.set_thing_property(c, "hidden", Value::Bool(false));
        check(&w, 3, 4);
        w.set_thing_property(a, "dead", Value::Bool(true));
        check(&w, 2, 5);
        // One gone before them, and one come: the rest are known still.
        let rec = w.thing_record(3);
        w.remove_thing(light);
        check(&w, 2, 5);
        w.add_thing_record(&rec);
        check(&w, 3, 6);
        // Made another kind where it stands.
        let mut lamp = w.thing_record(1);
        lamp.insert("type", Value::Str("light".into()));
        w.replace_thing_record(b, &lamp);
        check(&w, 2, 6);
    }

    /// What it costs: `cargo test --release -p fio-sim --lib target_cost --
    /// --ignored --nocapture`.
    #[test]
    #[ignore]
    fn target_cost() {
        let mut things = Vec::new();
        for i in 0..10_000 {
            let kind = if i % 12 == 0 { "monster" } else { "prop" };
            things.push(format!(
                r#"{{"type": "{kind}", "pos": [{i},0,0], "properties": {{"id": "t{i}", "name": "{i}", "health": 100, "sprite_width": 64, "sprite_height": 128, "team": "", "patrol_target": "", "speed": 2.0}}}}"#
            ));
        }
        let map = format!(r#"{{"brushes": [], "things": [{}]}}"#, things.join(","));
        let w = World::from_level(&fio_json::parse(&map).unwrap()).unwrap();
        let mut targets = Targets::default();
        targets.refresh(&w);
        let t = &w.things;
        let time = |what: &str, pass: &mut dyn FnMut() -> f64| {
            let mut us: Vec<f64> = (0..500)
                .map(|_| {
                    let at = std::time::Instant::now();
                    std::hint::black_box(pass());
                    at.elapsed().as_secs_f64() * 1e6
                })
                .collect();
            us.sort_by(f64::total_cmp);
            println!("{what}: median {:.1} us, p90 {:.1}", us[250], us[450]);
        };
        time("records", &mut || {
            let of = (0..t.len()).filter(|&r| &*t.kind[r] == "monster");
            let of = of.filter(|&r| !t.props[r].get("dead").is_some_and(Value::truthy));
            let of = of.filter(|&r| !t.hidden(r) && fio_ai::props::hunts_player(&t.props[r]));
            of.map(|r| crate::combat::hit_sphere(t.pos[r].to_array(), &t.props[r]).1)
                .sum()
        });
        time("rows", &mut || {
            targets.refresh(&w);
            let of = targets.living(&w).filter(|t| t.hostile);
            of.map(|t| t.radius).sum()
        });
    }
}
