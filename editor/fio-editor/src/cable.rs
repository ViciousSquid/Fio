//! A cable between two PathNodes while one of them is moved: it stays as long
//! as it was (`fio_geometry::cable`), so it hangs deeper as its ends come
//! together and pulls tight as they part; the other end stays where it is.

use fio_geometry::cable;
use fio_json::{Map, Value};
use fio_math::DVec3;
use fio_world::{Handle, Kind, ObjectRef};

use crate::Editor;

/// A cable with one end in hand, as it was when that was taken.
#[derive(Clone, Debug)]
pub struct Slack {
    /// The node that has it, the one it goes to, and where they were.
    from: Handle,
    to: Handle,
    was: [DVec3; 2],
    long: f64,
    /// Its tension and length as they were written.
    said: [Option<Value>; 2],
}

const SAID: [&str; 2] = [cable::TENSION, cable::LENGTH];

impl Editor {
    /// The cables that have one end among `going`, the objects that are about
    /// to be moved, and the other not. (Every entity is looked at, once.)
    pub(crate) fn cables_of(&self, going: &[ObjectRef]) -> Vec<Slack> {
        let t = &self.world.things;
        let is_node = |r: usize| t.kinds[r] == Kind::PathNode;
        let goes = |r: usize| going.contains(&ObjectRef::Thing(t.handle(r)));
        let mine =
            |o: &ObjectRef| matches!(o, ObjectRef::Thing(h) if t.row(*h).is_some_and(is_node));
        if !going.iter().any(mine) {
            return Vec::new();
        }
        let nodes = (0..t.len()).filter(|&r| is_node(r));
        let one = |a: usize| {
            let next = cable::to(&t.props[a])?;
            // (The last of a name is the one found, as the view finds it.)
            let mut named = t.named(next).into_iter().rev();
            let b = named.find(|&r| is_node(r) && r != a)?;
            let was = [t.pos[a], t.pos[b]];
            (goes(a) != goes(b)).then(|| Slack {
                from: t.handle(a),
                to: t.handle(b),
                was,
                long: cable::long(&t.props[a], was[0], was[1]),
                said: SAID.map(|k| t.props[a].get(k).cloned()),
            })
        };
        nodes.filter_map(one).collect()
    }

    /// They are as long as they were, where their ends are now.
    pub(crate) fn keep_cables(&mut self, cables: &[Slack]) {
        for c in cables {
            let t = &self.world.things;
            let (Some(a), Some(b)) = (t.row(c.from), t.row(c.to)) else {
                continue;
            };
            let now = [t.pos[a], t.pos[b]];
            let mut p: Map = t.props[a].clone();
            if now == c.was {
                for (k, v) in SAID.iter().zip(&c.said) {
                    match v {
                        Some(v) => drop(p.insert(*k, v.clone())),
                        None => drop(p.remove(k)),
                    }
                }
            } else {
                cable::keep(&mut p, now[0], now[1], c.long);
            }
            if p != t.props[a] {
                self.edit_thing(c.from, |r| {
                    r.insert("properties", Value::Object(p));
                });
            }
        }
    }
}
