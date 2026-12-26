//! The Scene Hierarchy's model (`editor/scene_hierarchy.py`): its sections
//! (Terrain, Brushes, Curves, Things), what each object is called, the three
//! orders, the members of a group kept together, and the search. Drawn by
//! `ui.rs`; held to Python's own lists by `tests/editor_windows.rs`.

use std::collections::{HashMap, HashSet};

use fio_json::{Map, Value};
use fio_world::{ObjectRef, World};

use crate::brush_groups::{GROUP_KEY, PALETTE};

/// The Sort button's orders (`SORT_MODE_NAMES`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sort {
    #[default]
    Default,
    Alphabetical,
    ByType,
}

impl Sort {
    pub const ALL: [Sort; 3] = [Sort::Default, Sort::Alphabetical, Sort::ByType];

    pub fn name(self) -> &'static str {
        ["Default", "A-Z", "By Type"][self as usize]
    }

    pub fn next(self) -> Sort {
        Sort::ALL[(self as usize + 1) % 3]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Terrain,
    Brushes,
    Curves,
    Things,
}

impl Section {
    pub const ALL: [Section; 4] = [
        Section::Terrain,
        Section::Brushes,
        Section::Curves,
        Section::Things,
    ];

    pub fn title(self) -> &'static str {
        ["Terrain", "Brushes", "Curves", "Things"][self as usize]
    }
}

/// One object's row.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub object: ObjectRef,
    pub label: String,
    /// Its group's colour, for the tint and the box round the group.
    pub group: Option<[u8; 3]>,
    /// The first and the last row of its group: the box's top and bottom.
    pub first: bool,
    pub last: bool,
}

/// The sections' rows, as drawn when all of them are open.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rows {
    pub brushes: Vec<Row>,
    pub curves: Vec<Row>,
    pub things: Vec<Row>,
}

impl Rows {
    pub fn of(&self, s: Section) -> &[Row] {
        match s {
            Section::Terrain => &[],
            Section::Brushes => &self.brushes,
            Section::Curves => &self.curves,
            Section::Things => &self.things,
        }
    }

    /// Every row in the order drawn.
    pub fn iter(&self) -> impl Iterator<Item = &Row> {
        self.brushes.iter().chain(&self.curves).chain(&self.things)
    }
}

fn on(p: &Map, key: &str) -> bool {
    p.get(key).is_some_and(Value::truthy)
}

fn name_in(p: &Map) -> Option<String> {
    p.get("name")
        .filter(|v| v.truthy())
        .map(fio_logic::pystr::py_str)
}

/// `_get_brush_display_name`: a brush's name, else what it is and its place.
pub fn brush_label(p: &Map, row: usize) -> String {
    name_in(p).unwrap_or_else(|| format!("{} {}", brush_word(p), row + 1))
}

/// What a brush with no name is called, before its number.
fn brush_word(p: &Map) -> &'static str {
    if on(p, "is_trigger") {
        "Trigger"
    } else if on(p, "is_gravity_volume") {
        "Gravity Volume"
    } else if on(p, "is_section") {
        "Section"
    } else if fio_geometry::brush::is_curve(p) {
        "Curve"
    } else {
        "Brush"
    }
}

/// `_get_thing_display_name`.
pub fn thing_label(w: &World, row: usize) -> String {
    match &*w.things.names[row] {
        "" => format!("Thing {}", row + 1),
        n => n.to_string(),
    }
}

pub fn label(w: &World, o: ObjectRef) -> Option<String> {
    match o {
        ObjectRef::Brush(h) => w
            .brushes
            .row(h)
            .map(|r| brush_label(&w.brushes.records[r], r)),
        ObjectRef::Thing(h) => w.things.row(h).map(|r| thing_label(w, r)),
    }
}

fn group_name(p: &Map) -> String {
    p.get(GROUP_KEY)
        .filter(|v| v.truthy())
        .map(|v| fio_logic::pystr::py_str(v).trim().to_string())
        .unwrap_or_default()
}

/// `brush_groups.ordered`: each group's members made adjacent, where its
/// first member sorts.
fn grouped(order: Vec<usize>, entries: &[&Entry]) -> Vec<usize> {
    if entries.iter().all(|e| e.group.is_empty()) {
        return order;
    }
    let mut members: HashMap<&str, Vec<usize>> = HashMap::new();
    for &r in order.iter().filter(|&&r| !entries[r].group.is_empty()) {
        members.entry(&entries[r].group).or_default().push(r);
    }
    let mut out = Vec::with_capacity(order.len());
    for r in order {
        match &*entries[r].group {
            "" => out.push(r),
            g => out.extend(members.remove(g).unwrap_or_default()),
        }
    }
    out
}

/// `_sorted_brushes` / `_sorted_things`: the rows `0..labels.len()` in
/// `sort`'s order; `kind` is By Type's key before the name.
fn sorted<K: Ord>(sort: Sort, labels: &[String], kind: impl Fn(usize) -> K) -> Vec<usize> {
    let mut order: Vec<usize> = (0..labels.len()).collect();
    match sort {
        Sort::Default => {}
        Sort::Alphabetical => order.sort_by_cached_key(|&r| labels[r].to_lowercase()),
        Sort::ByType => order.sort_by_cached_key(|&r| (kind(r), labels[r].to_lowercase())),
    }
    order
}

fn rows(
    order: &[usize],
    labels: &mut [String],
    entries: &[&Entry],
    colours: &HashMap<&str, [u8; 3]>,
) -> Vec<Row> {
    let same = |i: usize, j: Option<&usize>| {
        j.is_some_and(|&j| entries[order[i]].group == entries[j].group)
    };
    (0..order.len())
        .map(|i| {
            let r = order[i];
            Row {
                object: entries[r].object,
                label: std::mem::take(&mut labels[r]),
                group: colours.get(&*entries[r].group).copied(),
                first: !same(i, i.checked_sub(1).map(|p| &order[p])),
                last: !same(i, order.get(i + 1)),
            }
        })
        .collect()
}

/// All the lists read of one object, but for the row it is at.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub object: ObjectRef,
    /// Its own name; without one it is called what it is, and its number.
    name: Option<Box<str>>,
    what: &'static str,
    pub group: Box<str>,
    /// By Type's order.
    place: u8,
    /// What a search finds it by, in lower case; of a brush with no name,
    /// what follows its label.
    text: Box<str>,
    pub is: Is,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Is {
    /// Its kind's place among the hierarchy's folders, if it has one.
    Brush { folder: Option<usize>, curve: bool },
    /// Its type, and that as its record spells it.
    Thing { kind: Box<str>, raw: Box<str> },
}

impl Entry {
    fn of_brush(w: &World, r: usize) -> Entry {
        let p = &w.brushes.records[r];
        let name = name_in(p);
        let mut text = name.as_ref().map(|n| format!("{n} ")).unwrap_or_default();
        let mut add = |s: &str| {
            text.push_str(s);
            text.push(' ');
        };
        let mut plain = true;
        for (flag, words) in [
            ("is_trigger", "trigger"),
            ("is_door", "door"),
            ("is_mover", "mover"),
            ("is_water", "water"),
            ("is_fog", "fog"),
            ("is_physics", "prop_physics physics"),
            ("is_gravity_volume", "gravity volume gravity_volume"),
            ("is_section", "section"),
        ] {
            if on(p, flag) {
                add(words);
                plain &= flag == "is_physics";
            }
        }
        if plain {
            add("brush");
        }
        let place = match p {
            p if p.contains_key("color") => 3,
            p if on(p, "hidden") => 2,
            p if on(p, "is_trigger") => 1,
            _ => 0,
        };
        Entry {
            object: ObjectRef::Brush(w.brushes.handle(r)),
            what: brush_word(p),
            name: name.map(Into::into),
            group: group_name(p).into(),
            place,
            text: text.to_lowercase().into(),
            is: Is::Brush {
                folder: crate::hierarchy_tree::folder_of(p),
                curve: fio_geometry::brush::is_curve(p),
            },
        }
    }

    fn of_thing(w: &World, r: usize) -> Entry {
        let (p, kind) = (&w.things.props[r], &w.things.kind[r]);
        // Its name and what it is, so "monster" finds every monster.
        let ty = p.get("type").and_then(Value::as_str).unwrap_or_default();
        let text = format!(
            "{} {ty} {kind} {} ",
            name_in(p).unwrap_or_default(),
            crate::props::shown_kind(kind)
        );
        let tagged =
            p.contains_key("color") || p.contains_key(crate::hierarchy_menu::THING_TAG_KEY);
        Entry {
            object: ObjectRef::Thing(w.things.handle(r)),
            what: "Thing",
            name: Some(w.things.names[r].clone()).filter(|n| !n.is_empty()),
            group: group_name(p).into(),
            place: if tagged { 2 } else { u8::from(on(p, "hidden")) },
            text: text.to_lowercase().into(),
            is: Is::Thing {
                kind: kind.clone(),
                raw: w.things.shape[r]
                    .get("type")
                    .and_then(Value::as_str)
                    .unwrap_or(kind)
                    .into(),
            },
        }
    }

    /// What it is called at row `r`.
    pub fn label(&self, r: usize) -> String {
        self.name
            .as_ref()
            .map_or_else(|| format!("{} {}", self.what, r + 1), |n| n.to_string())
    }

    /// `_searchable_text`: what a search finds it by at row `r`: its name and
    /// what it is, so "door" finds every door brush.
    fn holds(&self, r: usize, needle: &str, whole_word: bool) -> bool {
        let numbered;
        let text = if self.name.is_none() && matches!(self.is, Is::Brush { .. }) {
            numbered = format!("{} {}", self.label(r).to_lowercase(), self.text);
            &*numbered
        } else {
            &*self.text
        };
        contains(text, needle, whole_word)
    }
}

/// Both in lower case.
fn contains(text: &str, needle: &str, whole_word: bool) -> bool {
    if whole_word {
        has_word(text, needle)
    } else {
        text.contains(needle)
    }
}

/// Whether a search for `text` finds what is only a name.
pub fn matches(name: &str, text: &str, whole_word: bool) -> bool {
    contains(&name.to_lowercase(), &text.to_lowercase(), whole_word)
}

/// What [`Objects::follow`] found changed.
#[derive(Clone, Debug, PartialEq)]
pub enum Changed {
    /// Nothing the lists show.
    Nothing,
    /// What these are called, and so what finds them, or where a list by
    /// name has them.
    Names(Vec<ObjectRef>),
    /// Anything else.
    More,
}

/// What the lists read of every object, by its slot: kept from one edit to
/// the next, so that only what the World's journals name is read again.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Objects {
    brushes: Vec<Option<Entry>>,
    things: Vec<Option<Entry>>,
}

impl Objects {
    pub fn read(w: &World) -> Objects {
        fn by_slot(all: Vec<Entry>) -> Vec<Option<Entry>> {
            let slot = |e: &Entry| match e.object {
                ObjectRef::Brush(h) | ObjectRef::Thing(h) => h.slot as usize,
            };
            let mut out = vec![None; all.iter().map(|e| slot(e) + 1).max().unwrap_or(0)];
            for e in all {
                let s = slot(&e);
                out[s] = Some(e);
            }
            out
        }
        Objects {
            brushes: by_slot(fio_par::map_range(w.brushes.len(), 512, |r| {
                Entry::of_brush(w, r)
            })),
            things: by_slot(fio_par::map_range(w.things.len(), 512, |r| {
                Entry::of_thing(w, r)
            })),
        }
    }

    /// Read again the brushes and things in these journal slots.
    pub fn follow(&mut self, w: &World, brushes: &[(u32, u8)], things: &[(u32, u8)]) -> Changed {
        let (mut names, mut more) = (Vec::new(), false);
        let mut put = |table: &mut Vec<Option<Entry>>, slot: u32, now: Option<Entry>| {
            let s = slot as usize;
            if table.len() <= s {
                table.resize(s + 1, None);
            }
            let old = std::mem::replace(&mut table[s], now);
            match (old, &table[s]) {
                (None, None) => {}
                (Some(mut old), Some(now)) => {
                    let other = (&old.name, &old.text) != (&now.name, &now.text);
                    (old.name, old.text) = (now.name.clone(), now.text.clone());
                    more |= old != *now;
                    names.extend(other.then_some(now.object));
                }
                _ => more = true,
            }
        };
        for &(slot, _) in brushes {
            put(
                &mut self.brushes,
                slot,
                w.brushes.slot_row(slot).map(|r| Entry::of_brush(w, r)),
            );
        }
        for &(slot, _) in things {
            put(
                &mut self.things,
                slot,
                w.things.slot_row(slot).map(|r| Entry::of_thing(w, r)),
            );
        }
        match more {
            true => Changed::More,
            false if names.is_empty() => Changed::Nothing,
            false => Changed::Names(names),
        }
    }

    pub fn get(&self, o: ObjectRef) -> Option<&Entry> {
        let (table, h) = match o {
            ObjectRef::Brush(h) => (&self.brushes, h),
            ObjectRef::Thing(h) => (&self.things, h),
        };
        table
            .get(h.slot as usize)?
            .as_ref()
            .filter(|e| e.object == o)
    }

    /// The brushes, and the things, in the World's order.
    fn in_order(&self, w: &World) -> [Vec<&Entry>; 2] {
        let brushes = (0..w.brushes.len()).map(|r| ObjectRef::Brush(w.brushes.handle(r)));
        let things = (0..w.things.len()).map(|r| ObjectRef::Thing(w.things.handle(r)));
        let held = |o| {
            self.get(o)
                .expect("the journals name every object that comes")
        };
        [brushes.map(held).collect(), things.map(held).collect()]
    }

    /// `_rebuild_items`: every row in the order of `sort`.
    pub fn rows(&self, w: &World, sort: Sort) -> Rows {
        let [brushes, things] = self.in_order(w);
        // Each group's colour, by the order they first appear in.
        let mut colours: HashMap<&str, [u8; 3]> = HashMap::new();
        for e in brushes
            .iter()
            .chain(&things)
            .filter(|e| !e.group.is_empty())
        {
            let next = PALETTE[colours.len() % PALETTE.len()];
            colours.entry(&e.group).or_insert(next);
        }
        let labels = |all: &[&Entry]| -> Vec<String> {
            all.iter().enumerate().map(|(r, e)| e.label(r)).collect()
        };

        let mut names = labels(&brushes);
        let order = sorted(sort, &names, |r| brushes[r].place);
        let curve = |&r: &usize| matches!(brushes[r].is, Is::Brush { curve: true, .. });
        let (curves, plain): (Vec<usize>, Vec<usize>) =
            grouped(order, &brushes).into_iter().partition(curve);
        let plain = rows(&plain, &mut names, &brushes, &colours);
        let curves = rows(&curves, &mut names, &brushes, &colours);

        let mut names = labels(&things);
        let order = sorted(sort, &names, |r| match &things[r].is {
            Is::Thing { kind, .. } => (kind.to_lowercase(), things[r].place),
            Is::Brush { .. } => Default::default(),
        });
        let things = rows(&grouped(order, &things), &mut names, &things, &colours);
        Rows {
            brushes: plain,
            curves,
            things,
        }
    }

    /// `find_matches`: every object whose name or type has `text` in it.
    pub fn find(&self, w: &World, text: &str, whole_word: bool) -> Vec<ObjectRef> {
        let needle = text.trim().to_lowercase();
        if needle.is_empty() {
            return Vec::new();
        }
        let every = self.in_order(w);
        let found = every
            .iter()
            .flat_map(|all| all.iter().enumerate())
            .filter(|(r, e)| e.holds(*r, &needle, whole_word));
        found.map(|(_, e)| e.object).collect()
    }
}

/// [`Objects::rows`] of a world as it is.
pub fn build(w: &World, sort: Sort) -> Rows {
    Objects::read(w).rows(w, sort)
}

/// Whether `needle` stands in `text` as a word of its own (`\b...\b`).
fn has_word(text: &str, needle: &str) -> bool {
    let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    // `\b` lies between a word character and one that is not.
    let (head, tail) = (
        word(needle.chars().next()),
        word(needle.chars().next_back()),
    );
    text.match_indices(needle).any(|(i, m)| {
        word(text[..i].chars().next_back()) != head
            && word(text[i + m.len()..].chars().next()) != tail
    })
}

/// [`Objects::find`] in a world as it is.
pub fn find(w: &World, text: &str, whole_word: bool) -> Vec<ObjectRef> {
    Objects::read(w).find(w, text, whole_word)
}

/// `focus_on`: where to look to see all of `objects`, and how far round it
/// must be seen: `(centre, radius)`.
pub fn focus_target(w: &World, objects: &[ObjectRef]) -> Option<([f64; 3], f64)> {
    let one = |o: &ObjectRef| -> Option<([f64; 3], f64)> {
        let vec = |v: Option<&Value>, d: f64| {
            let a = v.and_then(Value::as_array).filter(|a| a.len() >= 3);
            std::array::from_fn(|i| a.and_then(|a| a[i].as_f64()).unwrap_or(d))
        };
        let (pos, radius) = match *o {
            ObjectRef::Brush(h) => {
                let p = &w.brushes.records[w.brushes.row(h)?];
                let size: [f64; 3] = vec(p.get("size"), 64.0);
                (
                    vec(p.get("pos"), 0.0),
                    size.into_iter().fold(f64::MIN, f64::max) * 0.5,
                )
            }
            ObjectRef::Thing(h) => {
                let r = w.things.row(h)?;
                let p = &w.things.props[r];
                // The kinds with a radius of their own (`get_radius`).
                let own = match &*crate::props::token(&w.things.kind[r]) {
                    "light" | "speaker" | "reflectionprobe" => 512.0,
                    "pathnode" | "blackholeentity" | "blackhole" => 256.0,
                    _ => 0.0,
                };
                let own = if own > 0.0 {
                    p.get("radius")
                        .and_then(fio_geometry::py::py_float)
                        .unwrap_or(own)
                } else {
                    0.0
                };
                (w.things.pos[r].to_array(), own.max(48.0))
            }
        };
        Some((pos, radius.max(16.0)))
    };
    let found: Vec<_> = objects.iter().filter_map(one).collect();
    let mut found_it = found.iter();
    let &(first, r) = found_it.next()?;
    let (mut lo, mut hi, mut sum, mut radius) = (first, first, first, r);
    for (c, r) in found_it {
        for i in 0..3 {
            lo[i] = lo[i].min(c[i]);
            hi[i] = hi[i].max(c[i]);
            sum[i] += c[i];
        }
        radius = radius.max(*r);
    }
    let spread = (0..3).map(|i| hi[i] - lo[i]).fold(0.0, f64::max);
    Some((
        sum.map(|s| s / found.len() as f64),
        radius.max(spread * 0.5),
    ))
}

/// The hierarchy's own state between frames.
#[derive(Default)]
pub struct View {
    pub sort: Sort,
    /// Sections the user closed.
    pub closed: [bool; 4],
    /// The search box, its Match Whole Word button, and what it found.
    pub search: String,
    pub whole_word: bool,
    pub matches: HashSet<ObjectRef>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_stands_alone() {
        assert!(has_word("door main brush", "door"));
        assert!(!has_word("door_main brush", "door"));
        assert!(!has_word("trapdoor", "door"));
        assert!(has_word("x (door)", "door"));
        assert!(!has_word("a - b", "-"));
    }
}
