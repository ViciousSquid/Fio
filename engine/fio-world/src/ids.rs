//! Every brush and entity of a map is known by a UUID (`id`) of its own,
//! given as it is made and never changed, which connections go by (owner).
//! No two objects ever share one: the World takes in none whose id another
//! has, but gives it one of its own (`World::own_id`), and holds an id for good
//! (`store::hold_id`: whatever writes to an object). [`mend`] puts right a map
//! as it opens (one written by hand, or by a script, may break the rule), and
//! [`own`] a record that joins one in the editor. Rust only.

use fio_format::ids::{is_official, official};
use fio_json::{Map, Value};
use std::collections::{HashMap, HashSet};

/// A UUID (version 8) made from `text`, the same every time: a map opened
/// again, and a game saved on it, agree. `n` tells apart objects that had
/// the same text.
fn uuid_of(text: &str, n: u32) -> String {
    let hash = |seed: u64| {
        let bytes = text.bytes().chain(n.to_le_bytes());
        let h = bytes.fold(seed, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
        });
        let h = (h ^ (h >> 33)).wrapping_mul(0xff51_afd7_ed55_8ccd);
        h ^ (h >> 33)
    };
    let (a, b) = (hash(0xcbf2_9ce4_8422_2325), hash(0x9e37_79b9_7f4a_7c15));
    let (c, d) = (
        a & 0xfff,
        (b & 0x3fff_ffff_ffff_ffff) | 0x8000_0000_0000_0000,
    );
    format!(
        "{:08x}-{:04x}-8{c:03x}-{:04x}-{:012x}",
        a >> 32,
        (a >> 16) & 0xffff,
        d >> 48,
        d & 0xffff_ffff_ffff
    )
}

/// A UUID made from `text`, the first from the `n`th on that nobody has.
pub(crate) fn free(text: &str, n: u32, taken: impl Fn(&str) -> bool) -> String {
    let mut n = n;
    loop {
        let id = uuid_of(text, n);
        if !taken(&id) {
            return id;
        }
        n = n.wrapping_add(1);
    }
}

/// What [`mend`] changed.
#[derive(Clone, Debug, Default)]
pub struct Mended {
    /// Every `(as it was, as it is)`.
    pub changed: Vec<(String, String)>,
    /// How many of them were no UUID, or an earlier object's.
    pub wrong: usize,
}

/// Give every object of `level` a UUID of its own: one whose `id` is other
/// text (the connections to it follow), one whose UUID an earlier object has
/// (the connections stay the earlier one's), and one that has none.
pub fn mend(level: &mut Map) -> Mended {
    let mut spelled = Vec::new();
    spell(level, &mut spelled);
    // How many objects had each text so far; every change (old, new).
    let mut changed: Vec<(String, String)> = Vec::new();
    let mut seen: HashMap<String, u32> = HashMap::new();
    let mut new: HashMap<String, String> = HashMap::new();
    let mut count = 0;
    // The UUIDs the file's objects carry, and those given here by place: an
    // object with none is never given one of them (it may be the one an
    // object now further down was given, when it stood at this place).
    let mut taken = carried(level);
    for key in ["brushes", "things"] {
        let rows = level
            .get_mut(key)
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
            .enumerate();
        for (row, o) in rows {
            let Some(mut o) = o.as_object_mut() else {
                continue;
            };
            if key == "things" {
                if o.get("properties").is_none() {
                    o.insert("properties", Value::Object(Map::new()));
                }
                let Some(p) = o.get_mut("properties").and_then(Value::as_object_mut) else {
                    continue;
                };
                o = p;
            }
            let Some(old) = o
                .get("id")
                .filter(|v| v.truthy())
                .map(fio_entities::pyval::py_str)
            else {
                // (By its place: the same until the map is saved with it.)
                let place = format!("{key} {row}");
                let id = free(&place, 0, |id| taken.contains(id));
                taken.insert(id.clone());
                o.insert("id", Value::Str(id));
                continue;
            };
            let n = seen.entry(old.clone()).or_default();
            *n += 1;
            let real = is_official(&old);
            if real && *n == 1 {
                continue;
            }
            // (The file may carry the UUID made from this text already: the map
            // was saved with it, and the object copied into it again since.)
            let id = free(&old, *n, |id| taken.contains(id));
            taken.insert(id.clone());
            count += 1;
            o.insert("id", Value::Str(id.clone()));
            changed.push((old.clone(), id.clone()));
            if !real {
                // (Connections find the first of several.)
                new.entry(old).or_insert(id);
            }
        }
    }
    count += grounds(level, &mut taken);
    follow(level, &changed);
    spelled.append(&mut changed);
    let mended = Mended {
        changed: spelled,
        wrong: count,
    };
    if new.is_empty() {
        return mended;
    }
    for key in ["brushes", "things"] {
        for o in level
            .get_mut(key)
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
            .filter_map(Value::as_object_mut)
        {
            for c in o
                .get_mut("io_connections")
                .and_then(Value::as_array_mut)
                .into_iter()
                .flatten()
            {
                let Some(c) = c.as_object_mut() else { continue };
                let to = c
                    .get("target_id")
                    .and_then(|v| new.get(&fio_entities::pyval::py_str(v)));
                if let Some(id) = to.cloned() {
                    c.insert("target_id", Value::Str(id));
                }
            }
        }
    }
    mended
}

/// Give a terrain whose UUID is `taken` one of its own. How many.
///
/// Its paint is no object: a stamp may have the terrain's id, and the file of
/// paint beside the map goes by it (`fio_format::terrain_stamp`; laid on the
/// terrain before this, and written anew with the map). A stamp that has the
/// terrain's keeps it. So may a cutscene's list of actors have the ids of the
/// things that play them: it is by these that each finds the other.
fn grounds(level: &mut Map, taken: &mut HashSet<String>) -> usize {
    let mut count = 0;
    for key in ["terrain_data", "additional_terrains"] {
        let all = match level.get_mut(key) {
            Some(Value::Array(a)) => a.iter_mut().collect(),
            Some(one) => vec![one],
            None => Vec::new(),
        };
        for t in all.into_iter().filter_map(Value::as_object_mut) {
            let id = t
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if id.is_empty() || taken.insert(id.clone()) {
                continue;
            }
            let new = Value::Str(free(&id, 1, |id| taken.contains(id)));
            taken.extend(new.as_str().map(String::from));
            let stamps = t.get_mut("paint_stamps").and_then(Value::as_array_mut);
            for s in stamps
                .into_iter()
                .flatten()
                .filter_map(Value::as_object_mut)
            {
                if s.get("id").and_then(Value::as_str) == Some(&id) {
                    s.insert("id", new.clone());
                }
            }
            t.insert("id", new);
            count += 1;
        }
    }
    count
}

/// Every id an object of `level` carries, as text.
fn carried(level: &Map) -> HashSet<String> {
    let mut ids = HashSet::new();
    for key in ["brushes", "things"] {
        for o in level
            .get(key)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_object)
        {
            let o = match o.get("properties") {
                Some(Value::Object(p)) if key == "things" => p,
                _ if key == "things" => continue,
                _ => o,
            };
            if let Some(id) = o.get("id").filter(|v| v.truthy()) {
                ids.insert(fio_entities::pyval::py_str(id));
            }
        }
    }
    ids
}

/// Every UUID of `level`, and every mention of one, in the official form
/// ([`official`]): the same UUID, however it was written. A terrain and
/// its stamps have no other text for one either.
fn spell(level: &mut Map, changed: &mut Vec<(String, String)>) {
    fn respell(o: &mut Map, key: &str) -> Option<(String, String)> {
        let new = o
            .get(key)
            .and_then(Value::as_str)
            .filter(|v| !is_official(v))
            .and_then(official);
        let new = new?;
        match o.insert(key, Value::Str(new.clone())) {
            Some(Value::Str(old)) => Some((old, new)),
            _ => None,
        }
    }
    fn force(o: &mut Map, what: &str) {
        respell(o, "id");
        let bad = o
            .get("id")
            .filter(|v| v.truthy())
            .map(fio_entities::pyval::py_str)
            .filter(|v| !is_official(v));
        if let Some(old) = bad {
            o.insert("id", Value::Str(uuid_of(&format!("{what} {old}"), 0)));
        }
    }
    for key in ["brushes", "things"] {
        for o in level
            .get_mut(key)
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
            .filter_map(Value::as_object_mut)
        {
            changed.extend(
                match o.get_mut("properties").and_then(Value::as_object_mut) {
                    Some(p) if key == "things" => respell(p, "id"),
                    _ => respell(o, "id"),
                },
            );
            for c in o
                .get_mut("io_connections")
                .and_then(Value::as_array_mut)
                .into_iter()
                .flatten()
            {
                if let Some(c) = c.as_object_mut() {
                    respell(c, "target_id");
                }
            }
        }
    }
    for g in level
        .get_mut("visgroups")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
        .filter_map(Value::as_object_mut)
    {
        respell(g, "id");
        for i in g
            .get_mut("ids")
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
        {
            if let Some(new) = i.as_str().filter(|v| !is_official(v)).and_then(official) {
                *i = Value::Str(new);
            }
        }
    }
    in_swaps(level, &mut |id| {
        let new = Some(&*id)
            .filter(|v| !is_official(v))
            .and_then(|v| official(v));
        if let Some(new) = new {
            *id = new;
        }
    });
    let places = level
        .get_mut("logic_graph")
        .and_then(Value::as_object_mut)
        .and_then(|g| g.get_mut("node_positions"));
    if let Some(places) = places.and_then(Value::as_object_mut) {
        let other: Vec<String> = places
            .iter()
            .map(|(k, _)| k.to_string())
            .filter(|k| !is_official(k) && official(k).is_some())
            .collect();
        for k in other {
            if let (Some(at), Some(new)) = (places.remove(&k), official(&k)) {
                places.insert(new, at);
            }
        }
    }
    let ground = |t: &mut Value| {
        let Some(t) = t.as_object_mut() else { return };
        force(t, "terrain");
        for s in t
            .get_mut("paint_stamps")
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
            .filter_map(Value::as_object_mut)
        {
            force(s, "stamp");
        }
    };
    level.get_mut("terrain_data").into_iter().for_each(ground);
    level
        .get_mut("additional_terrains")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
        .for_each(ground);
}

/// `f` is given every id the LogicSwaps of `level` name: their targets, and
/// the visgroups their looks show.
fn in_swaps(level: &mut Map, f: &mut dyn FnMut(&mut String)) {
    let things = level.get_mut("things").and_then(Value::as_array_mut);
    let props = things
        .into_iter()
        .flatten()
        .filter_map(|t| t.as_object_mut()?.get_mut("properties")?.as_object_mut());
    for p in props {
        in_swap(p, f);
    }
}

/// [`in_swaps`] of the entity whose properties are `p`; none if it is
/// another.
pub fn in_swap(p: &mut Map, f: &mut dyn FnMut(&mut String)) {
    if p.get("type").and_then(Value::as_str) != Some("logic_swap") {
        return;
    }
    let targets = p.get_mut("targets").and_then(Value::as_array_mut);
    for id in targets.into_iter().flatten() {
        if let Value::Str(id) = id {
            f(id);
        }
    }
    let looks = p.get_mut("looks").and_then(Value::as_array_mut);
    let rows = looks
        .into_iter()
        .flatten()
        .filter_map(|l| l.as_object_mut()?.get_mut("rows")?.as_array_mut());
    for row in rows.flatten().filter_map(Value::as_object_mut) {
        if row.get("what").and_then(Value::as_str) == Some("show") {
            if let Some(Value::Str(id)) = row.get_mut("to") {
                f(id);
            }
        }
    }
}

/// What else goes by an object's id: the visgroups it is in, the LogicSwaps
/// it is a target of, and its place in the Logic Graph.
fn follow(level: &mut Map, changed: &[(String, String)]) {
    if changed.is_empty() {
        return;
    }
    for g in level
        .get_mut("visgroups")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
    {
        let Some(ids) = g
            .as_object_mut()
            .and_then(|g| g.get_mut("ids"))
            .and_then(Value::as_array_mut)
        else {
            continue;
        };
        for (old, new) in changed {
            if ids.iter().any(|i| i.as_str() == Some(old)) {
                ids.push(Value::Str(new.clone()));
            }
        }
        // (A UUID shared by several is still the first one's.)
        ids.retain(|i| i.as_str().is_none_or(is_official));
    }
    in_swaps(level, &mut |id| {
        // (A UUID shared by several is still the first one's.)
        let new = changed
            .iter()
            .find(|(old, _)| old == id && !is_official(old));
        if let Some((_, new)) = new {
            id.clone_from(new);
        }
    });
    let places = level
        .get_mut("logic_graph")
        .and_then(Value::as_object_mut)
        .and_then(|g| g.get_mut("node_positions"));
    if let Some(places) = places.and_then(Value::as_object_mut) {
        for (old, new) in changed {
            if let Some(at) = places.get(old).cloned() {
                places.insert(new.clone(), at);
            }
        }
        for (old, _) in changed.iter().filter(|c| !is_official(&c.0)) {
            places.remove(old);
        }
    }
}

/// An object's `id` stays as it was, whatever else an edit of it changes.
pub fn keep(before: &Map, after: &mut Map) {
    if let Some(id) = before.get("id").filter(|v| v.truthy()) {
        if after.get("id") != Some(id) {
            after.insert("id", id.clone());
        }
    }
}

/// `rec`, a record about to join the map, has an `id` no object there has.
pub fn own(world: &crate::World, rec: &mut Map, new_id: impl FnOnce() -> String) {
    let id = rec.get("id").and_then(Value::as_str).unwrap_or("");
    if id.is_empty() || world.lookup_id(id).is_some() {
        rec.insert("id", Value::Str(new_id()));
    }
}

impl Mended {
    /// What is said of it, if anything was wrong.
    pub fn note(&self) -> Option<String> {
        match self.wrong {
            0 => None,
            1 => Some("1 object's ID was not a UUID of its own: it has been given one".into()),
            n => Some(format!(
                "{n} objects' IDs were not UUIDs of their own: they have been given one each"
            )),
        }
    }

    /// A saved game of the map from before it was mended goes by its old ids:
    /// `save` is made to go by the new ones. `level`: the map as it is now.
    pub fn follow_save(&self, save: &mut Map, level: Option<&Value>, map: &str) {
        if self.changed.is_empty() {
            return;
        }
        // (The second of two that shared a UUID was never told apart.)
        let mut new: HashMap<&str, &str> = HashMap::new();
        for (old, now) in &self.changed {
            if !is_official(old) {
                new.entry(old).or_insert(now);
            }
        }
        for (key, v) in save.iter_mut() {
            let ids = AsRef::<str>::as_ref(key) == "runtime";
            translate(v, "", &new, ids);
        }
        // Its map is still this one.
        let Some(level) = level else { return };
        let was: HashMap<&str, &str> = self
            .changed
            .iter()
            .map(|(old, now)| (now.as_str(), old.as_str()))
            .collect();
        let ids = |key: &str| -> Vec<&str> {
            let rows = level
                .get(key)
                .and_then(Value::as_array)
                .into_iter()
                .flatten();
            let id = rows.filter_map(|o| {
                if key == "things" {
                    o.get("properties")?.get("id")
                } else {
                    o.get("id")
                }
            });
            id.filter_map(Value::as_str)
                .map(|i| was.get(i).copied().unwrap_or(i))
                .collect()
        };
        let old = fio_format::savegame::identity_of_ids(ids("things"), ids("brushes"), map);
        let base = save.get_mut("base_map").and_then(Value::as_object_mut);
        if let Some(base) = base.filter(|b| b.get("fingerprint") == old.get("fingerprint")) {
            let now = fio_format::savegame::base_map_identity(level, map);
            base.insert(
                "fingerprint",
                now.get("fingerprint").cloned().unwrap_or(Value::Null),
            );
        }
    }
}

/// The ids in `v` (the value of `key`) as they are now. In a session's own
/// state (`state`) they are also keys, and stand in lists by themselves.
fn translate(v: &mut Value, key: &str, new: &HashMap<&str, &str>, state: bool) {
    match v {
        Value::Str(s) => {
            let id = matches!(key, "id" | "target_id" | "source_id" | "activator_id")
                || (state && key.is_empty());
            if let Some(now) = new.get(s.as_str()).filter(|_| id) {
                *s = now.to_string();
            }
        }
        Value::Array(a) => a.iter_mut().for_each(|v| translate(v, "", new, state)),
        Value::Object(o) => {
            if state && o.iter().any(|(k, _)| new.contains_key(k.as_ref() as &str)) {
                *o = std::mem::take(o)
                    .into_iter()
                    .map(|(k, v)| {
                        (
                            new.get(k.as_ref() as &str)
                                .map_or(k.to_string(), |n| n.to_string()),
                            v,
                        )
                    })
                    .collect();
            }
            for (k, v) in o.iter_mut() {
                translate(v, k.as_ref(), new, state);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_uuid_is_an_id() {
        const REAL: &str = "a1b2c3d4-0000-4000-8000-000000000001";
        let text = format!(
            r#"{{"brushes": [{{"id": "box", "name": "box", "io_connections": [{{"target_id": "lamp", "target": "box"}}, {{"target_id": "{REAL}"}}]}},
                {{"id": "box"}}, {{"id": "{REAL}"}}],
                "things": [{{"type": "light", "properties": {{"id": "lamp"}}, "io_connections": [{{"target_id": "box"}}]}}],
                "visgroups": [{{"id": "{REAL}", "ids": ["lamp", "{REAL}"]}}],
                "logic_graph": {{"node_positions": {{"lamp": {{"x": 1, "y": 2}}}}}}}}"#
        );
        let read = || {
            fio_json::parse_bytes(text.as_bytes())
                .unwrap()
                .as_object()
                .unwrap()
                .clone()
        };
        let mut m = read();
        assert_eq!(mend(&mut m).wrong, 3);
        let brush = |i: usize| {
            m.get("brushes").unwrap().as_array().unwrap()[i]
                .as_object()
                .unwrap()
        };
        let id = |o: &Map| o.get("id").unwrap().as_str().unwrap().to_string();
        let to = |o: &Map, i: usize| {
            let c = o.get("io_connections").unwrap().as_array().unwrap()[i]
                .as_object()
                .unwrap();
            c.get("target_id").unwrap().as_str().unwrap().to_string()
        };
        let lamp = m.get("things").unwrap().as_array().unwrap()[0]
            .as_object()
            .unwrap();
        let lamp_id = id(lamp.get("properties").unwrap().as_object().unwrap());
        for i in [&id(brush(0)), &id(brush(1)), &lamp_id] {
            assert!(is_official(i), "{i}");
        }
        assert_ne!(id(brush(0)), id(brush(1)));
        assert_eq!((id(brush(2)), to(brush(0), 1)), (REAL.into(), REAL.into()));
        assert_eq!(
            (to(brush(0), 0), to(lamp, 0)),
            (lamp_id.clone(), id(brush(0)))
        );
        assert_eq!(
            brush(0).get("name").unwrap().as_str(),
            Some("box"),
            "a name is not an ID"
        );
        let group = m.get("visgroups").unwrap().as_array().unwrap()[0]
            .as_object()
            .unwrap()
            .get("ids")
            .unwrap();
        let held: Vec<_> = group
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i.as_str().unwrap())
            .collect();
        assert_eq!(held, [REAL, &lamp_id]);
        let places = m
            .get("logic_graph")
            .unwrap()
            .as_object()
            .unwrap()
            .get("node_positions")
            .unwrap()
            .as_object()
            .unwrap();
        assert!(places.get(&lamp_id).is_some() && places.get("lamp").is_none());
        // The same every time, and nothing to do the next.
        let mut again = read();
        mend(&mut again);
        assert_eq!(
            fio_json::Value::Object(again),
            fio_json::Value::Object(m.clone())
        );
        assert_eq!(mend(&mut m).wrong, 0);
    }

    #[test]
    fn no_two_share_a_uuid_and_none_is_without() {
        const REAL: &str = "a1b2c3d4-0000-4000-8000-000000000001";
        let text = format!(
            r#"{{"brushes": [{{"id": "{REAL}"}}, {{"id": "{REAL}"}}, {{}}, {{"id": ""}}],
                "things": [{{"type": "light", "properties": {{"id": "{REAL}"}}, "io_connections": [{{"target_id": "{REAL}"}}]}}, {{"type": "light"}}]}}"#
        );
        let mut m = fio_json::parse_bytes(text.as_bytes())
            .unwrap()
            .as_object()
            .unwrap()
            .clone();
        assert_eq!(mend(&mut m).wrong, 2);
        let rows = |k: &str| {
            m.get(k)
                .unwrap()
                .as_array()
                .unwrap()
                .iter()
                .map(|o| o.as_object().unwrap())
        };
        let brushes: Vec<&str> = rows("brushes")
            .map(|b| b.get("id").unwrap().as_str().unwrap())
            .collect();
        let things = rows("things").map(|t| {
            t.get("properties")
                .unwrap()
                .as_object()
                .unwrap()
                .get("id")
                .unwrap()
                .as_str()
                .unwrap()
        });
        let all: Vec<&str> = brushes.iter().copied().chain(things).collect();
        assert_eq!(all[0], REAL, "the first keeps it");
        assert!(all.iter().all(|i| is_official(i)));
        assert_eq!(
            all.iter().collect::<std::collections::HashSet<_>>().len(),
            6
        );
        let text = fio_json::Value::Object(rows("things").next().unwrap().clone())
            .get("io_connections")
            .unwrap()
            .as_array()
            .unwrap()[0]
            .clone();
        assert_eq!(text.get("target_id").unwrap().as_str(), Some(REAL));
    }

    /// One form, with dashes: another way of writing a UUID is the same one.
    #[test]
    fn a_uuid_is_written_one_way() {
        const A: &str = "a1b2c3d4-0000-4000-8000-00000000000a";
        let a = A.replace('-', "");
        let text = format!(
            r#"{{"brushes": [{{"id": "{a}"}}],
                "things": [{{"type": "light", "properties": {{"id": "A1B2C3D4-0000-4000-8000-00000000000B"}}, "io_connections": [{{"target_id": "{a}"}}]}}],
                "visgroups": [{{"id": "{a}", "ids": ["{a}"]}}], "logic_graph": {{"node_positions": {{"{a}": {{"x": 1, "y": 2}}}}}},
                "terrain_data": {{"id": "{a}", "paint_stamps": [{{"id": "{a}"}}, {{"id": "s1"}}]}},
                "additional_terrains": [{{"id": "hill"}}]}}"#
        );
        let mut m = fio_json::parse_bytes(text.as_bytes())
            .unwrap()
            .as_object()
            .unwrap()
            .clone();
        // (The terrain had the brush's id: it has its own, and the stamp that
        // had the terrain's goes with it.)
        assert_eq!(mend(&mut m).wrong, 1);
        let now = fio_json::dumps_compact(&Value::Object(m.clone()));
        assert!(
            !now.contains(&a)
                && !now.contains("B2C3")
                && !now.contains("\"s1\"")
                && !now.contains("\"hill\""),
            "{now}"
        );
        assert_eq!(now.matches(A).count(), 5, "{now}");
        let was = m.clone();
        mend(&mut m);
        assert_eq!(was, m);
    }

    #[test]
    fn an_old_save_follows() {
        let mut level = fio_json::parse(
            r#"{"brushes": [{"id": "door"}], "things": [{"type": "light", "properties": {"id": "lamp"}}]}"#,
        )
        .unwrap();
        let was = fio_format::savegame::base_map_identity(&level, "a.json");
        let mended = mend(level.as_object_mut().unwrap());
        let (door, lamp) = (mended.changed[0].1.clone(), mended.changed[1].1.clone());
        let mut save = fio_json::parse(
            r#"{"delta": {"level": {"things": [{"properties": {"id": "lamp", "name": "lamp"}}]}},
                "runtime": {"timer_states": {"lamp": {"left": 1}}, "fired": ["door"], "pending_io_events": [{"target_id": "door", "target_name": "door"}]}}"#,
        )
        .unwrap();
        let save = save.as_object_mut().unwrap();
        save.insert("base_map", Value::Object(was));
        mended.follow_save(save, Some(&level), "a.json");
        let text = fio_json::dumps_compact(&Value::Object(save.clone()));
        assert_eq!(
            (text.matches(&door).count(), text.matches(&lamp).count()),
            (2, 2),
            "{text}"
        );
        assert_eq!(
            (
                text.matches("\"door\"").count(),
                text.matches("\"lamp\"").count()
            ),
            (1, 1),
            "names stay: {text}"
        );
        let now = fio_format::savegame::base_map_identity(&level, "a.json");
        assert_eq!(save.get("base_map"), Some(&Value::Object(now)));
    }
}
