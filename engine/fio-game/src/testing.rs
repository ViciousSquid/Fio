//! A [`Host`] for tests: a list of objects, and a note of all that was asked.

use crate::{Files, Host, Near, NearAnswer, RayHit};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MockObject {
    pub id: String,
    pub kind: String,
    pub position: [f64; 3],
    pub properties: BTreeMap<String, String>,
}

/// Answers from `objects`; every call that changes something is a line of
/// `calls` (`set <who> <key> <value>`), in the order it was made.
#[derive(Clone, Debug, PartialEq)]
pub struct MockHost {
    pub objects: Vec<MockObject>,
    pub calls: Vec<String>,
    pub log: Vec<String>,
    /// What `ray` answers.
    pub ray: Option<RayHit>,
    /// A wall across the world at this `x`, for `near` with sight.
    pub wall: Option<f64>,
    pub time: f64,
    pub seed: u32,
    pub memory: String,
}

impl Default for MockHost {
    fn default() -> Self {
        Self {
            objects: Vec::new(),
            calls: Vec::new(),
            log: Vec::new(),
            ray: None,
            wall: None,
            time: 0.0,
            seed: 1,
            memory: String::new(),
        }
    }
}

impl MockHost {
    /// `count` monsters in a row, 10 units apart, with a health of 100.
    pub fn with_monsters(count: usize) -> Self {
        let objects = (0..count)
            .map(|i| MockObject {
                id: format!("00000000-0000-4000-8000-{i:012x}"),
                kind: "monster".into(),
                position: [i as f64 * 10.0, 0.0, 0.0],
                properties: [("health".to_owned(), "100".to_owned())].into(),
            })
            .collect();
        Self {
            objects,
            ..Self::default()
        }
    }

    fn object(&mut self, who: &str) -> Option<&mut MockObject> {
        self.objects.iter_mut().find(|o| o.id == who)
    }

    fn note(&mut self, who: &str, line: String) -> bool {
        let there = self.object(who).is_some();
        if there {
            self.calls.push(line);
        }
        there
    }
}

impl Host for MockHost {
    fn find(&mut self, kind: &str) -> Vec<String> {
        self.objects
            .iter()
            .filter(|o| kind.is_empty() || o.kind == kind)
            .map(|o| o.id.clone())
            .collect()
    }

    fn count(&mut self, kind: &str) -> usize {
        self.find(kind).len()
    }

    fn position(&mut self, who: &str) -> Option<[f64; 3]> {
        self.object(who).map(|o| o.position)
    }

    fn property(&mut self, who: &str, key: &str) -> Option<String> {
        self.object(who)?.properties.get(key).cloned()
    }

    fn set_property(&mut self, who: &str, key: &str, value: &str) -> bool {
        if let Some(object) = self.object(who) {
            object.properties.insert(key.into(), value.into());
        }
        self.note(who, format!("set {who} {key} {value}"))
    }

    fn value(&mut self, who: &str, key: &str) -> Option<String> {
        self.object(who).map(|_| format!("value of {key}"))
    }

    fn input(&mut self, who: &str, input: &str, parameter: &str) -> bool {
        self.note(who, format!("input {who} {input} {parameter}"))
    }

    fn command(&mut self, line: &str) -> bool {
        self.calls.push(format!("command {line}"));
        true
    }

    fn walk(&mut self, who: &str, x: f64, z: f64, speed: f64) -> bool {
        self.note(who, format!("walk {who} {x} {z} {speed}"))
    }

    fn ray(&mut self, from: [f64; 3], to: [f64; 3], ignore: &str) -> Option<RayHit> {
        self.calls.push(format!("ray {from:?} {to:?} {ignore}"));
        self.ray.clone()
    }

    /// Everyone with everyone, which is slow and plain.
    fn near(
        &mut self,
        from: &[String],
        to: &[String],
        radius: f64,
        most: u32,
        sight: bool,
    ) -> NearAnswer {
        let mut answer = NearAnswer::default();
        let to_places: Vec<_> = to.iter().map(|who| self.position(who)).collect();
        for (i, who) in from.iter().enumerate() {
            let Some(at) = self.position(who) else {
                continue;
            };
            let mut near = Vec::new();
            for (j, (other, place)) in to.iter().zip(&to_places).enumerate() {
                let Some(place) = place.filter(|_| other != who) else {
                    continue;
                };
                answer.measured += 1;
                let [x, y, z] = [0, 1, 2].map(|i| place[i] - at[i]);
                let distance = (x * x + y * y + z * z).sqrt();
                if distance <= radius {
                    near.push((distance, j as u32, place[0]));
                }
            }
            near.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            let mut found = 0;
            for (distance, to, x) in near {
                if found == most {
                    break;
                }
                if sight {
                    answer.lines += 1 + (distance / 1024.0) as u64;
                }
                if sight && self.wall.is_some_and(|w| (at[0] < w) != (x < w)) {
                    continue;
                }
                found += 1;
                answer.found.push(Near {
                    from: i as u32,
                    to,
                    distance: distance as f32,
                });
            }
        }
        answer
    }

    fn listen(&mut self, who: &str, output: &str) {
        self.calls.push(format!("listen {who} {output}"));
    }

    fn log(&mut self, line: &str) {
        self.log.push(line.into());
    }

    fn random(&mut self) -> f64 {
        self.seed = self
            .seed
            .wrapping_mul(1_664_525)
            .wrapping_add(1_013_904_223);
        f64::from(self.seed) / 4_294_967_296.0
    }

    fn time(&mut self) -> f64 {
        self.time
    }

    fn remembered(&mut self) -> String {
        self.memory.clone()
    }

    fn remember(&mut self, text: &str) {
        self.memory = text.into();
    }
}

/// Data files for tests, and a note of each name that was read.
#[derive(Debug, Default)]
pub struct MockFiles {
    names: Vec<String>,
    files: BTreeMap<String, Arc<[u8]>>,
    read: Mutex<Vec<String>>,
}

impl MockFiles {
    pub fn new<'a>(files: impl IntoIterator<Item = (&'a str, Vec<u8>)>) -> Self {
        let files: BTreeMap<String, Arc<[u8]>> = files
            .into_iter()
            .map(|(name, bytes)| (name.to_owned(), bytes.into()))
            .collect();
        Self {
            names: files.keys().cloned().collect(),
            files,
            read: Mutex::default(),
        }
    }

    /// The names read so far, in order.
    pub fn read_so_far(&self) -> Vec<String> {
        self.read.lock().unwrap().clone()
    }
}

impl Files for MockFiles {
    fn names(&self) -> &[String] {
        &self.names
    }

    fn read(&self, name: &str) -> Option<Arc<[u8]>> {
        self.read.lock().unwrap().push(name.to_owned());
        self.files.get(name).cloned()
    }
}
