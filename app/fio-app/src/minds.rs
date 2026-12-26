//! What a game's characters know, as its code has Fio remember it: JSON of
//! this form, of which any part may be missing.
//!
//! ```json
//! {
//!   "about": {"experience": "Minutes played", "knows": "Pickups it has found"},
//!   "minds": {
//!     "Rook": {
//!       "experience": 61,
//!       "aggro": {"Vex": 3},
//!       "maps": {"courtyard": {"visited": 4, "knows": {"Health West": 2}}}
//!     }
//!   }
//! }
//! ```
//!
//! A number by itself is a fact; an object of numbers is a list of them, by
//! what each is about. What is told of a map is under its file's name, and
//! what bears the name of a thing on it is shown there. Two lists called
//! `won …` and `lost …` are shown as one, against each other.

use std::collections::BTreeMap;

use fio_json::{Map, Value};

pub type List = Vec<(String, i64)>;

/// Facts and lists of them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Page {
    pub facts: List,
    pub lists: Vec<(String, List)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mind {
    pub name: String,
    pub page: Page,
    /// By map.
    pub maps: Vec<(String, Page)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Minds {
    pub about: BTreeMap<String, String>,
    pub minds: Vec<Mind>,
}

fn objects(of: Option<&Value>) -> impl Iterator<Item = (&str, &Value)> {
    let of = of
        .and_then(Value::as_object)
        .into_iter()
        .flat_map(Map::iter);
    of.map(|(k, v)| (k.as_str(), v))
}

fn list(of: &Value) -> List {
    let whole = |(k, v): (&str, &Value)| Some((k.to_string(), v.as_i64()?));
    objects(Some(of)).filter_map(whole).collect()
}

impl Page {
    fn read(of: &Value) -> Page {
        let lists = objects(Some(of)).filter(|(k, v)| *k != "maps" && v.as_object().is_some());
        Page {
            facts: list(of),
            lists: lists.map(|(k, v)| (k.to_string(), list(v))).collect(),
        }
    }

    pub fn list(&self, name: &str) -> &[(String, i64)] {
        let of = self.lists.iter().find(|l| l.0 == name);
        of.map_or(&[], |l| &l.1)
    }

    /// The lists by their names: `(won …, lost …)` for what goes together,
    /// though one of the two may not be there yet; `(name, None)` for others.
    pub fn pairs(&self) -> Vec<(String, Option<String>)> {
        let mut all = Vec::new();
        for (name, _) in &self.lists {
            let fights = ["won ", "lost "].iter().find_map(|k| name.strip_prefix(k));
            let pair = match fights {
                Some(of) => (format!("won {of}"), Some(format!("lost {of}"))),
                None => (name.clone(), None),
            };
            if !all.contains(&pair) {
                all.push(pair);
            }
        }
        all
    }

    /// The lists of both, summed; no facts, which make no sum.
    fn add(&mut self, other: &Page) {
        for (name, from) in &other.lists {
            let i = self
                .lists
                .iter()
                .position(|l| l.0 == *name)
                .unwrap_or_else(|| {
                    self.lists.push((name.clone(), List::new()));
                    self.lists.len() - 1
                });
            let to = &mut self.lists[i].1;
            for (what, n) in from {
                match to.iter_mut().find(|t| t.0 == *what) {
                    Some(t) => t.1 = t.1.saturating_add(*n),
                    None => to.push((what.clone(), *n)),
                }
            }
        }
    }
}

impl Minds {
    /// `None`: a game remembers something else, or nothing.
    pub fn read(all: &Value) -> Option<Minds> {
        let minds = all.get("minds").filter(|m| m.as_object().is_some());
        let mind = |(name, of): (&str, &Value)| Mind {
            name: name.into(),
            page: Page::read(of),
            maps: objects(of.get("maps"))
                .map(|(m, v)| (m.into(), Page::read(v)))
                .collect(),
        };
        let about = objects(all.get("about"));
        Some(Minds {
            about: about
                .filter_map(|(k, v)| Some((k.into(), v.as_str()?.into())))
                .collect(),
            minds: objects(Some(minds?)).map(mind).collect(),
        })
    }

    /// The maps any of them knows of, by name.
    pub fn maps(&self) -> Vec<&str> {
        let mut all: Vec<&str> = self
            .minds
            .iter()
            .flat_map(|m| &m.maps)
            .map(|m| m.0.as_str())
            .collect();
        all.sort_unstable();
        all.dedup();
        all
    }

    /// What all of them know of `map` together.
    pub fn together(&self, map: &str) -> Page {
        let mut all = Page::default();
        for m in &self.minds {
            all.add(&m.on(map));
        }
        all
    }

    /// The facts any of them has, by name, with each one's: of a map's, or
    /// with `None` of those that are of none.
    pub fn compared(&self, map: Option<&str>) -> Vec<(String, List)> {
        let mut all: Vec<(String, List)> = Vec::new();
        for m in &self.minds {
            let of = map.map_or_else(|| m.page.clone(), |map| m.on(map));
            for (fact, n) in of.facts {
                let row = (m.name.clone(), n);
                match all.iter_mut().find(|a| a.0 == fact) {
                    Some(a) => a.1.push(row),
                    None => all.push((fact, vec![row])),
                }
            }
        }
        all
    }
}

impl Mind {
    pub fn on(&self, map: &str) -> Page {
        self.maps
            .iter()
            .find(|m| m.0 == map)
            .map(|m| m.1.clone())
            .unwrap_or_default()
    }
}

/// A map from above: x to the right, z down.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    /// Left, top, right and bottom, and how high it stands, 0 to 1: the
    /// lowest first.
    pub blocks: Vec<([f32; 4], f32)>,
    /// Where each thing with a name is: the first of those with the same.
    pub places: BTreeMap<String, [f32; 2]>,
}

/// More is not drawn: of so many each is too small to tell anything.
const MOST_BLOCKS: usize = 6000;

impl Plan {
    /// Of a map's file.
    pub fn read(map: &Map) -> Plan {
        let all = |key| map.get(key).and_then(Value::as_array).into_iter().flatten();
        let mut plan = Plan::default();
        let mut top = f64::MIN;
        for t in all("things") {
            let name = t.get("properties").and_then(|p| p.get("name")?.as_str());
            let at = t.get("pos").and_then(Value::as_vec3);
            let Some((name, [x, y, z])) = name.zip(at).filter(|n| !n.0.is_empty()) else {
                continue;
            };
            plan.places
                .entry(name.into())
                .or_insert([x as f32, z as f32]);
            top = top.max(y);
        }
        let mut blocks: Vec<([f32; 4], f64)> = Vec::new();
        for b in all("brushes").take(MOST_BLOCKS) {
            let hidden = b.get("hidden").and_then(Value::as_bool) == Some(true);
            let at = b
                .get("pos")
                .and_then(Value::as_vec3)
                .zip(b.get("size").and_then(Value::as_vec3));
            let Some(([x, y, z], [w, h, d])) = at.filter(|_| !hidden) else {
                continue;
            };
            // (What is over everything is a roof, and would hide it.)
            if y - h / 2.0 >= top.max(-1e9) + 64.0 && top > f64::MIN {
                continue;
            }
            let [x0, z0, x1, z1] = [x - w / 2.0, z - d / 2.0, x + w / 2.0, z + d / 2.0];
            blocks.push(([x0, z0, x1, z1].map(|n| n as f32), y + h / 2.0));
        }
        blocks.sort_by(|a, b| a.1.total_cmp(&b.1));
        let low = blocks.first().map_or(0.0, |b| b.1);
        let high = blocks.last().map_or(0.0, |b| b.1).max(low + 1.0);
        plan.blocks = blocks
            .into_iter()
            .map(|(b, y)| (b, ((y - low) / (high - low)) as f32))
            .collect();
        plan
    }

    /// Left, top, right and bottom of all of it.
    pub fn bounds(&self) -> Option<[f32; 4]> {
        let points = self.places.values().map(|p| [p[0], p[1], p[0], p[1]]);
        let all = self.blocks.iter().map(|b| b.0).chain(points);
        all.filter(|b| b.iter().all(|n| n.is_finite()))
            .reduce(|a, b| {
                [
                    a[0].min(b[0]),
                    a[1].min(b[1]),
                    a[2].max(b[2]),
                    a[3].max(b[3]),
                ]
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = r#"{"about": {"aggro": "What they have coming", "x": 1}, "minds": {
        "Rook": {"experience": 61, "aggro": {"Vex": 3, "bad": "x"},
            "maps": {"yard": {"visited": 4, "knows": {"Ammo": 2}, "won near": {"Ammo": 1}, "lost near": {"Gate": 5}}}},
        "Vex": {"experience": 2, "maps": {"yard": {"knows": {"Ammo": 1, "Gun": 1}}, "hall": {}}},
        "Odd": 7}}"#;

    fn minds() -> Minds {
        Minds::read(&fio_json::parse(TEXT).unwrap()).unwrap()
    }

    fn of(list: &[(&str, i64)]) -> List {
        list.iter().map(|(k, n)| (k.to_string(), *n)).collect()
    }

    #[test]
    fn minds_are_read_and_what_is_none_is_not() {
        let m = minds();
        assert_eq!(m.maps(), ["hall", "yard"]);
        assert_eq!(m.about.len(), 1);
        let rook = &m.minds[0];
        assert_eq!(
            (rook.name.as_str(), &rook.page.facts),
            ("Rook", &of(&[("experience", 61)]))
        );
        assert_eq!(rook.page.list("aggro"), of(&[("Vex", 3)]));
        let yard = rook.on("yard");
        assert_eq!(yard.facts, of(&[("visited", 4)]));
        let fights = ("won near".to_string(), Some("lost near".to_string()));
        assert_eq!(yard.pairs(), [("knows".to_string(), None), fights.clone()]);
        // Though it has lost only.
        let only = Page {
            lists: vec![("lost near".into(), of(&[("Gate", 1)]))],
            ..Page::default()
        };
        assert_eq!(
            (only.pairs(), only.list("won near")),
            (vec![fights], &[][..])
        );
        assert_eq!(rook.on("nowhere"), Page::default());
        for none in ["[]", "{}", "4", r#"{"minds": []}"#] {
            assert_eq!(Minds::read(&fio_json::parse(none).unwrap()), None);
        }
    }

    #[test]
    fn together_they_know_the_sum_and_facts_are_compared() {
        let m = minds();
        let all = m.together("yard");
        assert_eq!(all.list("knows"), of(&[("Ammo", 3), ("Gun", 1)]));
        assert!(all.facts.is_empty());
        assert_eq!(
            m.compared(None),
            [("experience".to_string(), of(&[("Rook", 61), ("Vex", 2)]))]
        );
        assert_eq!(
            m.compared(Some("yard")),
            [("visited".to_string(), of(&[("Rook", 4)]))]
        );
    }

    #[test]
    fn a_plan_has_the_walls_and_the_named_and_no_roof() {
        let map = r#"{"things": [
            {"pos": [10, 40, -20], "properties": {"name": "Ammo"}},
            {"pos": [99, 40, 99], "properties": {"name": "Ammo"}},
            {"pos": [1, 2, 3], "properties": {"name": ""}}, {"properties": {}}, 3],
          "brushes": [
            {"pos": [0, 64, 0], "size": [32, 128, 32]},
            {"pos": [0, -16, 0], "size": [512, 32, 256]},
            {"pos": [0, 300, 0], "size": [512, 32, 256]},
            {"pos": [0, 0, 0], "size": [9000, 9, 9000], "hidden": true},
            {"pos": "x"}]}"#;
        let plan = Plan::read(fio_json::parse(map).unwrap().as_object().unwrap());
        assert_eq!(
            plan.places,
            BTreeMap::from([("Ammo".to_string(), [10.0, -20.0])])
        );
        let blocks: Vec<_> = plan.blocks.iter().map(|b| (b.0[2], b.1)).collect();
        assert_eq!(blocks, [(256.0, 0.0), (16.0, 1.0)]);
        assert_eq!(plan.bounds(), Some([-256.0, -128.0, 256.0, 128.0]));
        assert_eq!(Plan::default().bounds(), None);
    }
}
