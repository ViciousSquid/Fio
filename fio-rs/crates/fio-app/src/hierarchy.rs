//! The Scene Hierarchy's model (`editor/scene_hierarchy.py`): its sections
//! (Terrain, Brushes, Curves, Things), what each object is called, the three
//! orders, the members of a group kept together, and the search. Drawn by
//! `ui.rs`; held to Python's own lists by `tests/editor_windows.rs`.

use std::collections::{HashMap, HashSet};

use fio_json::{Map, Value};
use fio_world::{ObjectRef, World};

use crate::brush_groups::{self, GROUP_KEY, PALETTE};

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
    name_in(p).unwrap_or_else(|| {
        let what = if on(p, "is_trigger") {
            "Trigger"
        } else if on(p, "is_gravity_volume") {
            "Gravity Volume"
        } else if fio_geometry::brush::is_curve(p) {
            "Curve"
        } else {
            "Brush"
        };
        format!("{what} {}", row + 1)
    })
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
fn grouped(order: Vec<usize>, group: &[String]) -> Vec<usize> {
    if group.iter().all(String::is_empty) {
        return order;
    }
    let mut members: HashMap<&str, Vec<usize>> = HashMap::new();
    for &r in order.iter().filter(|&&r| !group[r].is_empty()) {
        members.entry(&group[r]).or_default().push(r);
    }
    let mut out = Vec::with_capacity(order.len());
    for r in order {
        match group[r].as_str() {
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
    group: &[String],
    colours: &HashMap<String, [u8; 3]>,
    object: impl Fn(usize) -> ObjectRef,
) -> Vec<Row> {
    let same = |i: usize, j: Option<&usize>| j.is_some_and(|&j| group[order[i]] == group[j]);
    (0..order.len())
        .map(|i| {
            let r = order[i];
            Row {
                object: object(r),
                label: std::mem::take(&mut labels[r]),
                group: colours.get(&group[r]).copied(),
                first: !same(i, i.checked_sub(1).map(|p| &order[p])),
                last: !same(i, order.get(i + 1)),
            }
        })
        .collect()
}

/// `_rebuild_items`: every row in the order of `sort`.
pub fn build(w: &World, sort: Sort) -> Rows {
    let colours: HashMap<String, [u8; 3]> = brush_groups::groups(w)
        .into_iter()
        .enumerate()
        .map(|(i, (n, _))| (n, PALETTE[i % PALETTE.len()]))
        .collect();

    let brush = |r: usize| &w.brushes.records[r];
    let mut labels: Vec<String> = w
        .brushes
        .records
        .iter()
        .enumerate()
        .map(|(r, p)| brush_label(p, r))
        .collect();
    let group: Vec<String> = w.brushes.records.iter().map(group_name).collect();
    let order = sorted(sort, &labels, |r| match brush(r) {
        p if p.contains_key("color") => 3u8,
        p if on(p, "hidden") => 2,
        p if on(p, "is_trigger") => 1,
        _ => 0,
    });
    let (curves, plain): (Vec<usize>, Vec<usize>) = grouped(order, &group)
        .into_iter()
        .partition(|&r| fio_geometry::brush::is_curve(brush(r)));
    let object = |r| ObjectRef::Brush(w.brushes.handle(r));
    let brushes = rows(&plain, &mut labels, &group, &colours, object);
    let curves = rows(&curves, &mut labels, &group, &colours, object);

    let mut labels: Vec<String> = (0..w.things.len()).map(|r| thing_label(w, r)).collect();
    let group: Vec<String> = w.things.props.iter().map(group_name).collect();
    let order = sorted(sort, &labels, |r| {
        let p = &w.things.props[r];
        let place =
            if p.contains_key("color") || p.contains_key(crate::hierarchy_menu::THING_TAG_KEY) {
                2u8
            } else {
                u8::from(on(p, "hidden"))
            };
        (w.things.kind[r].to_lowercase(), place)
    });
    let order = grouped(order, &group);
    let things = rows(&order, &mut labels, &group, &colours, |r| {
        ObjectRef::Thing(w.things.handle(r))
    });
    Rows {
        brushes,
        curves,
        things,
    }
}

/// `_searchable_text`: what a search finds an object by: its name and what
/// it is, so "monster" finds every monster and "door" every door brush.
fn searchable(w: &World, o: ObjectRef) -> String {
    let mut text = String::new();
    let mut add = |s: &str| {
        text.push_str(s);
        text.push(' ');
    };
    match o {
        ObjectRef::Brush(h) => {
            let Some(r) = w.brushes.row(h) else {
                return text;
            };
            let p = &w.brushes.records[r];
            add(&brush_label(p, r));
            let mut plain = true;
            for (flag, words) in [
                ("is_trigger", "trigger"),
                ("is_door", "door"),
                ("is_mover", "mover"),
                ("is_water", "water"),
                ("is_fog", "fog"),
                ("is_physics", "prop_physics physics"),
                ("is_gravity_volume", "gravity volume gravity_volume"),
            ] {
                if on(p, flag) {
                    add(words);
                    plain &= flag == "is_physics";
                }
            }
            if plain {
                add("brush");
            }
        }
        ObjectRef::Thing(h) => {
            let Some(r) = w.things.row(h) else {
                return text;
            };
            let p = &w.things.props[r];
            add(&name_in(p).unwrap_or_default());
            add(p.get("type").and_then(Value::as_str).unwrap_or_default());
            add(&w.things.kind[r]);
            add(crate::props::shown_kind(&w.things.kind[r]));
        }
    }
    text.to_lowercase()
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

/// `find_matches`: every object whose name or type has `text` in it.
pub fn find(w: &World, text: &str, whole_word: bool) -> Vec<ObjectRef> {
    let needle = text.trim().to_lowercase();
    if needle.is_empty() {
        return Vec::new();
    }
    let brushes = (0..w.brushes.len()).map(|r| ObjectRef::Brush(w.brushes.handle(r)));
    brushes
        .chain((0..w.things.len()).map(|r| ObjectRef::Thing(w.things.handle(r))))
        .filter(|&o| {
            let text = searchable(w, o);
            if whole_word {
                has_word(&text, &needle)
            } else {
                text.contains(&needle)
            }
        })
        .collect()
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
