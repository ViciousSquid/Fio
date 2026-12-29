//! LogicSwap: which things of a map are swapped for which others (Rust
//! only). It owns the whole list, made in the editor: its targets, and looks
//! for them, each with rows of "this for that". Here is what the list says,
//! how a look is picked and what a look makes of an object;
//! `fio_sim::swaps` does it.

use fio_dice::Random;
use fio_json::{Map, Value};

use crate::pystr::py_str;
use crate::values::{compare, parse, split_comparison, StateValue};

/// The type its connections go by.
pub const SWAP: &str = "logic_swap";
/// The look all its targets have now, from 0; not there: as made.
pub const LOOK: &str = "_look";
/// Where each target has a look of its own: each one's, -1 as made.
pub const LOOKS: &str = "_looks";
/// The looks they are to have once nobody sees them change.
pub const WAITS: &str = "_waits";
/// Looks past these have no output of their own.
const MOST_OUTPUTS: usize = 50;

/// How its looks go round among its targets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Pick {
    /// One look for all.
    #[default]
    One,
    /// Each target draws for itself.
    Each,
    /// The looks are dealt like cards: as many of each as its chance says.
    Deal,
}

/// What a row is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    Model,
    Texture,
    /// How a cable looks: [`CABLES`], and its colour.
    Cable,
    /// This visgroup is there, the others that rows name are not.
    Show,
}

impl What {
    pub const ALL: [(What, &'static str); 4] = [
        (What::Model, "model"),
        (What::Texture, "texture"),
        (What::Cable, "cable"),
        (What::Show, "show"),
    ];

    pub fn word(self) -> &'static str {
        Self::ALL
            .iter()
            .find(|(w, _)| *w == self)
            .map_or("", |w| w.1)
    }

    fn of(word: &str) -> Option<What> {
        let found = Self::ALL.iter().find(|(_, w)| *w == word);
        found.map(|(w, _)| *w)
    }
}

/// A cable's looks: the word, and its `cable_look` and `cable_bunting`, or
/// for a festoon its `cable_festoon`.
pub const CABLES: [(&str, &str, &str); 6] = [
    ("cable", "cable", ""),
    ("orange_green", "bunting", "orange_green"),
    ("vintage", "bunting", "vintage"),
    ("festoon_warm", "festoon", "warm"),
    ("festoon_coloured", "festoon", "coloured"),
    ("festoon_one", "festoon", "one"),
];

/// "Replace this with that."
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub what: What,
    /// Empty: whatever it is.
    pub from: String,
    pub to: String,
    /// A cable's.
    pub colour: Option<Value>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Look {
    pub name: String,
    /// How often it is picked, against the others.
    pub chance: f64,
    /// Only while this is so: `Story.visits >= 1`.
    pub when: String,
    pub rows: Vec<Row>,
}

/// What a LogicSwap says.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Swap {
    pub targets: Vec<String>,
    pub looks: Vec<Look>,
    pub pick: Pick,
    pub no_repeat: bool,
    /// In play it changes only what nobody sees.
    pub unseen: bool,
}

fn text(m: &Map, key: &str) -> String {
    let v = m.get(key).filter(|v| !v.is_null());
    v.map(py_str).unwrap_or_default().trim().to_string()
}

fn list<'a>(m: &'a Map, key: &str) -> &'a [Value] {
    let v = m.get(key).and_then(Value::as_array);
    v.map_or(&[], Vec::as_slice)
}

/// A file's name as two are compared: a picture's from `assets/textures`, a
/// model's from `assets/models`.
fn plain(name: &str) -> String {
    let name = name.trim().replace('\\', "/");
    let short = ["assets/textures/", "assets/models/"]
        .iter()
        .find_map(|dir| name.strip_prefix(dir));
    short.unwrap_or(&name).to_lowercase()
}

impl Row {
    fn of(m: &Map) -> Option<Row> {
        Some(Row {
            what: What::of(&text(m, "what"))?,
            from: text(m, "from"),
            to: text(m, "to"),
            colour: m.get("colour").filter(|c| c.as_array().is_some()).cloned(),
        })
    }

    /// Whether it says what to put there.
    pub fn is_whole(&self) -> bool {
        match self.what {
            What::Texture => !self.to.is_empty() && !is_tool(&self.to),
            What::Cable => !self.to.is_empty() || self.colour.is_some(),
            _ => !self.to.is_empty(),
        }
    }
}

/// The pictures that say how a face is, and are never swapped.
fn is_tool(name: &str) -> bool {
    plain(name).starts_with("tools/")
}

impl Swap {
    pub fn of(props: &Map) -> Swap {
        let look = |m: &Map| Look {
            name: text(m, "name"),
            chance: match m.get("chance") {
                Some(v) => v.as_f64().filter(|n| n.is_finite()).unwrap_or(1.0).max(0.0),
                None => 1.0,
            },
            when: text(m, "when"),
            rows: (list(m, "rows").iter())
                .filter_map(|r| Row::of(r.as_object()?))
                .collect(),
        };
        Swap {
            targets: list(props, "targets").iter().map(py_str).collect(),
            looks: (list(props, "looks").iter())
                .filter_map(Value::as_object)
                .map(look)
                .collect(),
            pick: match text(props, "pick").as_str() {
                "each" => Pick::Each,
                "deal" => Pick::Deal,
                _ => Pick::One,
            },
            no_repeat: props.get("no_repeat").is_some_and(Value::truthy),
            unseen: props.get("unseen").is_some_and(Value::truthy),
        }
    }

    /// The visgroups its rows name, each once.
    pub fn groups(&self) -> Vec<&str> {
        let mut out: Vec<&str> = Vec::new();
        for row in self.looks.iter().flat_map(|l| &l.rows) {
            if row.what == What::Show && row.is_whole() && !out.contains(&row.to.as_str()) {
                out.push(&row.to);
            }
        }
        out
    }

    /// The look that `asked` names, or its number, from 1.
    pub fn named(&self, asked: &str) -> Option<usize> {
        let asked = asked.trim();
        let same = |l: &Look| !asked.is_empty() && l.name.eq_ignore_ascii_case(asked);
        let number = || {
            let n = asked.parse::<f64>().ok().filter(|n| n.fract() == 0.0)?;
            (n >= 1.0 && n <= self.looks.len() as f64).then(|| n as usize - 1)
        };
        self.looks.iter().position(same).or_else(number)
    }

    /// How often each look is picked now: those whose condition is so before
    /// any without one, those whose condition is not never. `stored`: the
    /// value of a key of a LogicState.
    pub fn chances(&self, mut stored: impl FnMut(&str, &str) -> Option<StateValue>) -> Vec<f64> {
        let so: Vec<Option<bool>> = (self.looks.iter())
            .map(|l| (!l.when.is_empty()).then(|| holds(&l.when, &mut stored)))
            .collect();
        let of = |want: Option<bool>| -> Vec<f64> {
            let each = self.looks.iter().zip(&so);
            each.map(|(l, so)| if *so == want { l.chance } else { 0.0 })
                .collect()
        };
        let first = of(Some(true));
        match first.iter().any(|c| *c > 0.0) {
            true => first,
            false => of(None),
        }
    }

    /// A look for each of `count` targets, which have the looks `now`.
    pub fn draw(
        &self,
        count: usize,
        now: &[Option<usize>],
        chances: &[f64],
        from: &mut Random,
    ) -> Vec<Option<usize>> {
        let mut one = |now: Option<usize>| {
            let mut left = chances.to_vec();
            if let Some(c) = now.filter(|_| self.no_repeat).and_then(|i| left.get_mut(i)) {
                *c = 0.0;
            }
            from.weighted(&left).or_else(|| from.weighted(chances))
        };
        match self.pick {
            Pick::One => vec![one(now.first().copied().flatten()); count],
            Pick::Each => (0..count)
                .map(|i| one(now.get(i).copied().flatten()))
                .collect(),
            Pick::Deal => {
                let mut hand = hand(count, chances);
                from.shuffle(&mut hand);
                hand
            }
        }
    }

    /// The look after `now` that can be picked.
    pub fn after(&self, now: Option<usize>, chances: &[f64]) -> Option<usize> {
        let n = chances.len();
        let first = now.map_or(0, |i| i + 1);
        (0..n).map(|k| (first + k) % n).find(|i| chances[*i] > 0.0)
    }

    /// The row of look `look` for what is `was` there as made. `None`: no
    /// look has one, so this is not the swap's to change.
    fn row(&self, look: Option<usize>, what: What, was: &str) -> Option<Option<&Row>> {
        let was = plain(was);
        let of = |l: &Look, any: bool| {
            l.rows.iter().position(|r| {
                r.what == what && r.is_whole() && r.from.is_empty() == any && {
                    any || plain(&r.from) == was
                }
            })
        };
        let of = |l: &Look| of(l, false).or_else(|| of(l, true));
        let ours = self.looks.iter().any(|l| of(l).is_some());
        let look = look.and_then(|i| self.looks.get(i));
        ours.then(|| look.and_then(|l| Some(&l.rows[of(l)?])))
    }

    /// What a target is in the look `look` (none: as made): the keys of its
    /// record that are the swap's, and what they are. `was`: a value of the
    /// record as made; `now`: the record; `kind`: `brush`, or the thing's type
    /// as the World has it (`propphysics`). Whether it is there is not among
    /// them ([`Swap::shows`]).
    pub fn changes(
        &self,
        look: Option<usize>,
        kind: &str,
        was: impl Fn(&str) -> Option<Value>,
        now: &Map,
    ) -> Vec<(&'static str, Option<Value>)> {
        let mut out = Vec::new();
        let mut put = |key: &'static str, to: Option<Value>| {
            if now.get(key) != to.as_ref() {
                out.push((key, to));
            }
        };
        if kind == "brush" {
            for key in ["textures", "geometry"] {
                if let Some(to) = self.faces(look, key, was(key).as_ref(), now.get(key)) {
                    put(key, Some(to));
                }
            }
            return out;
        }
        let said = |v: &Option<Value>| match v {
            Some(Value::Str(s)) => s.trim().to_string(),
            _ => String::new(),
        };
        let picture = match kind {
            "prop" | "propphysics" => {
                let model = was("model_path");
                if let Some(row) = self.row(look, What::Model, &said(&model)) {
                    let to = row.map(|r| Value::Str(r.to.clone()));
                    put("model_path", to.or(model));
                }
                "texture"
            }
            // (One that is words has no picture.)
            "decal" if !said(&was("texture")).is_empty() => "texture",
            "pathnode" => "cable_texture",
            _ => return out,
        };
        let made = was(picture);
        if let Some(row) = self.row(look, What::Texture, &said(&made)) {
            put(picture, row.map(|r| Value::Str(r.to.clone())).or(made));
        }
        if kind == "pathnode" {
            let is = |v: Option<Value>, word: &str| said(&v).eq_ignore_ascii_case(word);
            let lit = is(was("cable_look"), "festoon");
            let style = match is(was("cable_look"), "bunting") {
                true => CABLES[1 + usize::from(is(was("cable_bunting"), "vintage"))],
                false if lit && is(was("cable_festoon"), "one") => CABLES[5],
                false if lit => CABLES[3 + usize::from(is(was("cable_festoon"), "coloured"))],
                false => CABLES[0],
            };
            if let Some(row) = self.row(look, What::Cable, style.0) {
                let to = row.and_then(|r| CABLES.iter().find(|c| c.0 == r.to));
                let word = |w: &str| Some(Value::Str(w.into()));
                put(
                    "cable_look",
                    to.map_or_else(|| was("cable_look"), |c| word(c.1)),
                );
                for (key, look) in [("cable_bunting", "bunting"), ("cable_festoon", "festoon")] {
                    let style = to.filter(|c| c.1 == look);
                    put(key, style.map_or_else(|| was(key), |c| word(c.2)));
                }
                let colour = row.and_then(|r| r.colour.clone());
                put("cable_colour", colour.or_else(|| was("cable_colour")));
            }
        }
        out
    }

    /// The textures of a brush's faces (`textures`, or the `planes` of its
    /// `geometry`) in the look `look`; none if none is the swap's.
    fn faces(
        &self,
        look: Option<usize>,
        key: &str,
        was: Option<&Value>,
        now: Option<&Value>,
    ) -> Option<Value> {
        let to = |made: Option<&Value>| {
            let made = made?.as_str().filter(|t| !t.is_empty() && !is_tool(t))?;
            let row = self.row(look, What::Texture, made)?;
            Some(Value::Str(
                row.map_or_else(|| made.to_string(), |r| r.to.clone()),
            ))
        };
        let mut out = now?.clone();
        let mut ours = false;
        if key == "textures" {
            for (tag, made) in was?.as_object()?.iter() {
                if let Some(to) = to(Some(made)) {
                    out.as_object_mut()?.insert(tag.clone(), to);
                    ours = true;
                }
            }
        } else {
            let made = was?.get("planes")?.as_array()?;
            let planes = out.as_object_mut()?.get_mut("planes")?.as_array_mut()?;
            if made.len() != planes.len() {
                return None;
            }
            for (made, plane) in made.iter().zip(planes) {
                if let Some(to) = to(made.get("texture")) {
                    plane.as_object_mut()?.insert("texture", to);
                    ours = true;
                }
            }
        }
        ours.then_some(out)
    }

    /// Whether the visgroup `group` is there in the look `look`. `None`: as
    /// made.
    pub fn shows(&self, look: Option<usize>, group: &str) -> Option<bool> {
        let look = self.looks.get(look?)?;
        let shows = |r: &Row| r.what == What::Show && r.to == group;
        Some(look.rows.iter().any(shows))
    }

    /// Every file a look may ask for: the models, then the pictures.
    pub fn files(&self) -> (Vec<&str>, Vec<&str>) {
        let of = |what: What| {
            let rows = self.looks.iter().flat_map(|l| &l.rows);
            let rows = rows.filter(move |r| r.what == what && r.is_whole());
            rows.map(|r| r.to.as_str()).collect()
        };
        (of(What::Model), of(What::Texture))
    }

    /// The looks of its `count` targets, as `props` has them written.
    pub fn now(&self, props: &Map, count: usize) -> Vec<Option<usize>> {
        match self.pick {
            Pick::One => vec![props.get(LOOK).and_then(|v| self.look(v)); count],
            _ => self.each(list(props, LOOKS), count),
        }
    }

    fn look(&self, v: &Value) -> Option<usize> {
        let i = usize::try_from(v.as_i64()?).ok()?;
        (i < self.looks.len()).then_some(i)
    }

    fn each(&self, all: &[Value], count: usize) -> Vec<Option<usize>> {
        (0..count).map(|i| self.look(all.get(i)?)).collect()
    }

    /// The looks its targets wait for, if they do ([`WAITS`]).
    pub fn waits(&self, props: &Map, count: usize) -> Option<Vec<Option<usize>>> {
        let all = props.get(WAITS)?.as_array()?;
        Some(self.each(all, count))
    }

    /// The key that has the looks `now` of its targets, and how.
    pub fn written(&self, now: &[Option<usize>]) -> (&'static str, Option<Value>) {
        let made = now.iter().all(Option::is_none);
        match self.pick {
            Pick::One => (LOOK, now.first().filter(|_| !made).map(number)),
            _ => (LOOKS, (!made).then(|| numbers(now))),
        }
    }
}

fn number(look: &Option<usize>) -> Value {
    Value::Int(look.map_or(-1, |i| i as i64))
}

/// Looks as they are written: from 0, and -1 for as made.
pub fn numbers(looks: &[Option<usize>]) -> Value {
    Value::Array(looks.iter().map(number).collect())
}

/// Whether `when` is so. A key that is not there makes nothing so, and
/// neither does what is no comparison.
fn holds(when: &str, stored: &mut impl FnMut(&str, &str) -> Option<StateValue>) -> bool {
    let mut so = || {
        let (what, op, value) = split_comparison(when)?;
        let (store, key) = what.split_once('.')?;
        let now = stored(store.trim(), key.trim())?;
        Some(compare(&now, &parse(&StateValue::Str(value)), op))
    };
    so().unwrap_or(false)
}

/// What is wrong with a condition, if anything is.
pub fn wrong_condition(when: &str) -> Option<&'static str> {
    let when = when.trim();
    if when.is_empty() {
        return None;
    }
    match split_comparison(when) {
        None => Some("It needs a comparison: Story.visits >= 1"),
        Some((what, _, value)) => match what.split_once('.') {
            Some((store, key)) if !store.trim().is_empty() && !key.trim().is_empty() => value
                .is_empty()
                .then_some("There is nothing to compare it with: Story.visits >= 1"),
            _ => Some("It begins with a LogicState's name, a dot and a key: Story.visits >= 1"),
        },
    }
}

/// `count` cards of the looks, as many of each as its chance says. What does
/// not come out even goes to those nearest to one more.
fn hand(count: usize, chances: &[f64]) -> Vec<Option<usize>> {
    let all: f64 = chances.iter().sum();
    if all <= 0.0 {
        return vec![None; count];
    }
    let due: Vec<f64> = chances.iter().map(|c| c * count as f64 / all).collect();
    let mut many: Vec<usize> = due.iter().map(|d| d.floor() as usize).collect();
    let mut order: Vec<usize> = (0..due.len()).filter(|i| chances[*i] > 0.0).collect();
    order.sort_by(|a, b| due[*b].fract().total_cmp(&due[*a].fract()));
    let short = count.saturating_sub(many.iter().sum());
    for i in order.iter().cycle().take(short) {
        many[*i] += 1;
    }
    let cards = many.iter().enumerate();
    let cards = cards.flat_map(|(i, n)| std::iter::repeat_n(Some(i), *n));
    cards.take(count).collect()
}

pub fn output_of(look: usize) -> String {
    format!("OnSwapped_{}", look + 1)
}

/// The outputs of a LogicSwap beyond its type's: one for each look, where
/// all its targets have the same.
pub fn outputs_of(props: &Map) -> Vec<String> {
    let kind = props.get("type").and_then(Value::as_str);
    let own = matches!(text(props, "pick").as_str(), "each" | "deal");
    if own || !kind.is_some_and(|t| t.eq_ignore_ascii_case(SWAP)) {
        return Vec::new();
    }
    let looks = list(props, "looks").len().min(MOST_OUTPUTS);
    (0..looks).map(output_of).collect()
}
