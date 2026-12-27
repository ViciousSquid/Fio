//! Who goes about in a map: those who walk and those who fly. A map has
//! navigation for whom it has, and no other.

use fio_json::Value;
use fio_world::{Kind, World};

/// Whether anybody in a map walks, and whether anybody flies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Kinds {
    pub walkers: bool,
    pub flyers: bool,
}

/// Those who walk: the player does.
impl Default for Kinds {
    fn default() -> Self {
        Kinds { walkers: true, flyers: false }
    }
}

impl Kinds {
    pub const BOTH: Kinds = Kinds { walkers: true, flyers: true };

    pub const NONE: Kinds = Kinds { walkers: false, flyers: false };

    /// By its monsters, and what its spawners make; a map without any is the
    /// player's, who walks.
    pub fn of(world: &World) -> Kinds {
        let mut found = Kinds::of_monsters(world);
        found.walkers |= !found.flyers;
        found
    }

    /// The same of its monsters alone: a map without any has none.
    pub fn of_monsters(world: &World) -> Kinds {
        let t = &world.things;
        let flies = |p: &fio_json::Map| p.get("monster_type").and_then(Value::as_str) == Some("flying");
        let mut found = Kinds { walkers: false, flyers: false };
        for r in 0..t.len() {
            let p = &t.props[r];
            let flying = match t.kinds[r] {
                Kind::Monster => flies(p),
                Kind::LogicSpawner if p.get("spawn_type").and_then(Value::as_str).is_some_and(|s| s.eq_ignore_ascii_case("monster")) => {
                    p.get("spawn_properties").and_then(Value::as_object).is_some_and(flies)
                }
                _ => continue,
            };
            found.walkers |= !flying;
            found.flyers |= flying;
        }
        found
    }

    pub fn any(self) -> bool {
        self.walkers || self.flyers
    }

    pub fn has(self, flying: bool) -> bool {
        if flying { self.flyers } else { self.walkers }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_map_has_the_kinds_its_monsters_are_of() {
        let kinds = |things: &str| {
            let text = format!(r#"{{"version":5,"brushes":[],"things":[{things}]}}"#);
            let k = Kinds::of(&World::from_level(&fio_json::parse(&text).unwrap()).unwrap());
            (k.walkers, k.flyers)
        };
        let monster = |kind: &str| format!(r#"{{"type":"monster","pos":[0,0,0],"properties":{{"id":"{kind}","name":"{kind}","monster_type":"{kind}"}}}}"#);
        assert_eq!(kinds(""), (true, false), "the player walks");
        assert_eq!(kinds(&monster("human")), (true, false));
        assert_eq!(kinds(&monster("flying")), (false, true));
        assert_eq!(kinds(&[monster("human"), monster("flying")].join(",")), (true, true));
        let spawner = r#"{"type":"logic_spawner","pos":[0,0,0],"properties":{"id":"s","name":"s","spawn_type":"Monster","spawn_properties":{"monster_type":"flying"}}}"#;
        assert_eq!(kinds(spawner), (false, true), "what it will make");
    }
}
