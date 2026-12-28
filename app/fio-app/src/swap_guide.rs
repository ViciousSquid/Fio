//! The guidance on a LogicSwap's page, as Navigation has it (`nav_guide`):
//! "Start here" until it has something to swap (and at its "?" at any time),
//! then a line that says what is most useful next. All of it is judged from
//! the LogicSwap and the map as they are now; nothing is kept.

use std::cmp::Ordering;

use egui::{pos2, vec2, Rect, Sense, Ui};
use fio_editor::swap_edit::{new_look, new_row, Uses};
use fio_json::{Map, Value};
use fio_logic::swap::{wrong_condition, Swap, What};

use crate::forms_ui::FormState;
use crate::nav_bar::{Button, DIM};
use crate::nav_guide::{guide_step, help_at, say, small, StepRow};
use crate::nav_ui::{count, OFFER};
use crate::qt;
use crate::swap_ui::{becomes, cable_name, stem, Action, SwapPage};
use fio_app::filters::Visgroup;

/// The steps, by number, and all of them done.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Step {
    Targets = 1,
    Looks,
    When,
    Try,
    Done,
}

/// What there is, as the guidance looks at it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Has {
    pub targets: usize,
    /// Targets that are no longer in the map.
    pub gone: usize,
    pub looks: usize,
    /// Rows that say what to put there.
    pub rows: usize,
    /// The first look with a row that does not say yet.
    pub open: Option<String>,
    /// The first look with a condition that cannot be read, or that goes by a
    /// LogicState that is not there.
    pub wrong: Option<String>,
    pub lost: Option<(String, String)>,
    /// The first look that replaces what no target has, and that.
    pub idle: Option<(String, String)>,
    pub no_chance: bool,
    pub on_play: bool,
    pub disabled: bool,
    /// Something in the map is wired to it.
    pub wired: bool,
    /// A look is seen in the 3D view.
    pub shown: bool,
    /// What the targets have, of which the look in the making says nothing.
    pub unsaid: usize,
    /// The guide is told that there is no more to say.
    pub told: bool,
    /// Looks that show a group.
    pub sets: usize,
}

impl Has {
    pub fn of(b: &Map, page: &SwapPage) -> Has {
        let swap = Swap::of(b);
        let on = |key: &str, or: bool| b.get(key).map_or(or, Value::truthy);
        let named = |i: usize| match swap.looks[i].name.as_str() {
            "" => format!("Look {}", i + 1),
            name => format!("\u{201c}{name}\u{201d}"),
        };
        let mut has = Has {
            targets: page.targets.iter().filter(|t| t.1.is_some()).count(),
            gone: page.targets.iter().filter(|t| t.1.is_none()).count(),
            looks: swap.looks.len(),
            no_chance: !swap.looks.is_empty() && swap.looks.iter().all(|l| l.chance <= 0.0),
            on_play: on("on_play", true),
            disabled: on("disabled", false),
            wired: page.wired,
            shown: page.preview.is_some(),
            unsaid: asked(b, &page.uses)
                .iter()
                .filter(|q| q.to.is_empty())
                .count(),
            told: page.told,
            sets: (swap.looks.iter())
                .filter(|l| l.rows.iter().any(|r| r.what == What::Show))
                .count(),
            ..Default::default()
        };
        for (i, look) in swap.looks.iter().enumerate() {
            for row in &look.rows {
                if !row.is_whole() {
                    has.open.get_or_insert_with(|| named(i));
                    continue;
                }
                has.rows += 1;
                let used = match row.what {
                    What::Model => &page.uses.models,
                    What::Texture => &page.uses.textures,
                    What::Cable => &page.uses.cables,
                    What::Show => continue,
                };
                let same = |u: &String| stem(u).eq_ignore_ascii_case(stem(&row.from));
                if !row.from.is_empty() && has.targets > 0 && !used.iter().any(same) {
                    let what = stem(&row.from).to_string();
                    has.idle.get_or_insert_with(|| (named(i), what));
                }
            }
            if wrong_condition(&look.when).is_some() {
                has.wrong.get_or_insert_with(|| named(i));
            } else if let Some((store, _)) = look.when.split_once('.') {
                let store = store.trim();
                if !page.stores.iter().any(|s| s == store) {
                    has.lost
                        .get_or_insert_with(|| (named(i), store.to_string()));
                }
            }
        }
        has
    }

    /// Whether something ever has it swap.
    fn begins(&self) -> bool {
        self.wired || self.on_play && !self.disabled
    }

    /// One group alone has nothing to take turns with.
    fn alone(&self) -> bool {
        self.sets == 1 && self.looks == 1
    }

    /// The step to do next. (A look that shows a group needs no targets.)
    pub fn next(&self) -> Step {
        if self.targets == 0 && (self.rows == 0 || self.alone()) {
            Step::Targets
        } else if self.rows == 0 || self.targets > 0 && self.unsaid > 0 && !self.told {
            Step::Looks
        } else if !self.begins() {
            Step::When
        } else if !self.shown {
            Step::Try
        } else {
            Step::Done
        }
    }

    /// The most useful next thing.
    pub fn advice(&self) -> String {
        let they = |n: usize, one: &str, more: &str| {
            if n == 1 {
                one.to_string()
            } else {
                more.to_string()
            }
        };
        if self.targets == 0 && self.rows == 0 {
            "Nothing to swap yet: press Pick targets and click things in a view. ? shows the guide."
                .into()
        } else if self.gone > 0 {
            let (is, it) = (they(self.gone, "is", "are"), they(self.gone, "it", "them"));
            format!(
                "{} {is} no longer in the map: \u{d7} takes {it} off the list.",
                count(self.gone, "target")
            )
        } else if let Some(look) = &self.open {
            format!("{look} does not say yet what to put there: press Choose... in it.")
        } else if self.rows == 0 {
            "No look replaces anything yet: press Model, Texture or Cable in one.".into()
        } else if let Some(look) = &self.wrong {
            format!("The condition of {look} cannot be read, so it is never picked.")
        } else if let Some((look, store)) = &self.lost {
            format!("{look} goes by the LogicState {store}, which is not in this map: it is never picked.")
        } else if let Some((look, what)) = &self.idle {
            format!("{look} replaces {what}, which no target has.")
        } else if self.no_chance {
            "Every look has chance 0: only SwapTo, with a look's name, picks one.".into()
        } else if !self.begins() {
            match self.disabled {
                true => "It is disabled, and nothing in the map is wired to enable it.".into(),
                false => "Nothing sets it off: tick Swap as Play starts, or wire something to its input Swap.".into(),
            }
        } else if self.looks == 1 {
            "There is one look, so it is always picked. Add one without rows to have the map as you made it at times.".into()
        } else {
            "Nothing to mend. Roll shows what a Play may begin with.".into()
        }
    }

    /// It opens by itself until something is swapped.
    fn guided(&self, page: &SwapPage) -> bool {
        page.guide || page.guide_itself && (self.rows == 0 || self.alone())
    }

    /// Whether [`Has::advice`] is of something that is wrong.
    pub fn trouble(&self) -> bool {
        self.gone > 0
            || self.open.is_some()
            || self.wrong.is_some()
            || self.lost.is_some()
            || self.idle.is_some()
            || self.rows > 0 && !self.begins()
    }
}

/// What the targets have, for the guide.
fn facts(uses: &Uses, targets: usize) -> Option<String> {
    let lists = [
        (&uses.models, "model"),
        (&uses.textures, "texture"),
        (&uses.cables, "sort of cable"),
    ];
    let words = |(list, word): &(&Vec<String>, &str)| match list.len() {
        0 => None,
        1 if *word != "sort of cable" => Some(format!("the {word} {}", stem(&list[0]))),
        1 => Some("one sort of cable".into()),
        2.. if *word == "sort of cable" => Some(format!("{} sorts of cable", list.len())),
        n => Some(count(n, word)),
    };
    let all: Vec<String> = lists.iter().filter_map(words).collect();
    let has = if targets == 1 { "has" } else { "have" };
    (targets > 0 && !all.is_empty())
        .then(|| format!("{} {has} {}.", count(targets, "target"), all.join(", ")))
}

/// A question of the guide: what a thing that the targets have becomes.
#[derive(Clone, Debug, PartialEq)]
struct Asked {
    what: What,
    from: String,
    /// The answer that the look in the making has; empty: none.
    to: String,
}

/// So many things are asked about; the looks below have room for the rest.
const MOST_ASKED: usize = 8;

/// What there is to ask: each model, texture and sort of cable of the
/// targets, with what the last look says of it.
fn asked(b: &Map, uses: &Uses) -> Vec<Asked> {
    let swap = Swap::of(b);
    let last = swap.looks.last().filter(|_| swap.looks.len() > 1);
    let rows = last.map_or(&[][..], |l| &l.rows);
    let of = [
        (What::Model, &uses.models),
        (What::Texture, &uses.textures),
        (What::Cable, &uses.cables),
    ];
    let all = (of.iter()).flat_map(|(what, list)| list.iter().map(|from| (*what, from.clone())));
    all.take(MOST_ASKED)
        .map(|(what, from)| {
            let row = rows.iter().find(|r| r.what == what && r.from == from);
            let to = row.map_or(String::new(), |r| r.to.clone());
            Asked { what, from, to }
        })
        .collect()
}

/// The answer to one of them goes into the look in the making. The first
/// one is made beside a look that is the map as it was made.
fn answer(b: &mut Map, q: &Asked, to: String) {
    let looks = b.get("looks").and_then(Value::as_array);
    let mut looks = looks.cloned().unwrap_or_default();
    if looks.is_empty() {
        looks.push(new_look("As made", Vec::new()));
    }
    if looks.len() < 2 {
        looks.push(new_look("Look 2", Vec::new()));
    }
    let Some(look) = looks.last_mut().and_then(Value::as_object_mut) else {
        return;
    };
    let rows = look.get("rows").and_then(Value::as_array);
    let mut rows = rows.cloned().unwrap_or_default();
    let is =
        |r: &Value, key: &str, word: &str| r.get(key).and_then(Value::as_str).unwrap_or("") == word;
    let mine = |r: &&mut Value| is(r, "what", q.what.word()) && is(r, "from", &q.from);
    match rows.iter_mut().find(mine).and_then(Value::as_object_mut) {
        Some(row) => {
            row.insert("to", Value::Str(to));
        }
        None => {
            let mut row = new_row(q.what, &q.from);
            if let Some(row) = row.as_object_mut() {
                row.insert("to", Value::Str(to));
            }
            rows.push(row);
        }
    }
    look.insert("rows", Value::Array(rows));
    b.insert("looks", Value::Array(looks));
}

/// A look with no rows yet, to be asked about next.
fn another(b: &mut Map, name: &str) {
    let looks = b.get("looks").and_then(Value::as_array);
    let mut looks = looks.cloned().unwrap_or_default();
    let name = match name {
        "" => format!("Look {}", looks.len() + 1),
        name => name.to_string(),
    };
    looks.push(new_look(&name, Vec::new()));
    b.insert("looks", Value::Array(looks));
}

/// The targets that are objects become a group, which a look of its own
/// shows: one group is there at a time. `None`: there are none.
fn as_group(b: &mut Map, page: &SwapPage) -> Option<Visgroup> {
    let groups = |id: &String| page.groups.iter().any(|g| g.0 == *id);
    let (rest, ids): (Vec<_>, Vec<_>) = Swap::of(b).targets.into_iter().partition(groups);
    if ids.is_empty() {
        return None;
    }
    let name = b.get("name").and_then(Value::as_str).unwrap_or("Swap");
    let called = |n: &usize| format!("{name} set {n}");
    let taken = |n: &usize| page.groups.iter().any(|g| g.1 == called(n));
    let n = (1..).find(|n| !taken(n)).unwrap_or(1);
    let group = Visgroup::new(&called(&n), ids, true, None);
    let mut row = new_row(What::Show, "");
    if let Some(row) = row.as_object_mut() {
        row.insert("to", Value::Str(group.id.clone()));
    }
    let looks = b.get("looks").and_then(Value::as_array);
    let mut looks = looks.cloned().unwrap_or_default();
    looks.push(new_look(&format!("Set {n}"), vec![row]));
    b.insert("looks", Value::Array(looks));
    let rest = rest.into_iter().map(Value::Str).collect();
    b.insert("targets", Value::Array(rest));
    Some(group)
}

/// "Or:" and small buttons under the step to do; the one that is pressed.
fn or(ui: &mut Ui, words: &[&str]) -> Option<usize> {
    ui.add_space(3.0);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::hover());
    let at = pos2(r.min.x + 34.0, r.center().y);
    let left = egui::Align2::LEFT_CENTER;
    let mut x = ui.painter().text(at, left, "Or:", small(ui), DIM).right() + 8.0;
    let mut pressed = None;
    for (i, text) in words.iter().enumerate() {
        let b = Button {
            text,
            high: 22.0,
            ..Default::default()
        };
        let at = Rect::from_min_size(pos2(x, r.min.y), vec2(b.wide(ui), 22.0));
        x = at.max.x + 6.0;
        if b.show(ui, at, ui.scope_id().with(("swap-or", *text)))
            .clicked()
        {
            pressed = Some(i);
        }
    }
    ui.add_space(2.0);
    pressed
}

/// "What does each become?": a line for each thing, with its answer.
fn questions(ui: &mut Ui, enabled: bool, b: &mut Map, st: &mut FormState) {
    ui.add_space(3.0);
    for (i, q) in asked(b, &st.swap.uses).into_iter().enumerate() {
        let (word, from) = match q.what {
            What::Model => ("model", stem(&q.from)),
            What::Texture => ("texture", stem(&q.from)),
            _ => ("cable", cable_name(&q.from)),
        };
        ui.horizontal(|ui| {
            ui.add_space(34.0);
            let w = ((ui.available_width() - 24.0) / 2.0).max(80.0);
            let words = egui::RichText::new(format!("{from} ({word}) becomes"));
            let (r, _) = ui.allocate_exact_size(vec2(w, 26.0), Sense::hover());
            let left = ui.layout().with_cross_align(egui::Align::Center);
            ui.scope_builder(egui::UiBuilder::new().max_rect(r).layout(left), |ui| {
                ui.add(egui::Label::new(words).truncate())
                    .on_hover_text(&q.from)
            });
            if let Some(to) = becomes(ui, enabled, ("swap-asked", i), q.what, &q.to, w, st) {
                answer(b, &q, to);
                st.swap.action = Some(Action::Told(false));
            }
        });
    }
}

/// Whether the guide is open on the page, rather than a line of advice.
pub(crate) fn guiding(b: &Map, page: &SwapPage) -> bool {
    Has::of(b, page).guided(page)
}

/// Over the page: "Start here", or what is most useful next.
pub(crate) fn draw(ui: &mut Ui, enabled: bool, b: &mut Map, st: &mut FormState) {
    let page = &mut st.swap;
    let has = Has::of(b, page);
    let next = has.next();
    let guiding = has.guided(page);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
    let title = if guiding { "Start here" } else { "What next" };
    let at = pos2(r.min.x + 8.0, r.center().y);
    let left = egui::Align2::LEFT_CENTER;
    ui.painter()
        .text(at, left, title, qt::bold(ui), qt::p().text);
    let tip = "Start here: how a LogicSwap is made";
    let id = ui.scope_id().with("swap-help");
    if help_at(ui, pos2(r.max.x - 4.0, r.center().y), page.guide, id, tip).0 {
        page.action = Some(Action::Guide(!page.guide));
    }
    let f = small(ui);
    if !guiding {
        let ink = if has.trouble() { OFFER } else { DIM };
        say(ui, 8.0, 8.0, &has.advice(), f, ink);
        return;
    }
    let text = qt::p().text;
    say(ui, 8.0, 8.0, "It swaps things of your map for others: models, textures, cables or whole groups. It picks one of its looks as Play starts, and whenever something is wired to it.", f.clone(), text);
    if let Some(fact) = facts(&page.uses, has.targets) {
        say(ui, 8.0, 8.0, &fact, f.clone(), OFFER);
    }
    ui.add_space(4.0);
    let (groups, picking) = (has.sets > 0, page.picking);
    let add = match page.others {
        0 if picking => "Stop picking".to_string(),
        0 => "Pick targets".to_string(),
        n => format!("Add selected ({n})"),
    };
    let choose = match (picking, groups) {
        (true, _) => "Now click the things in the 3D view or a 2D view: Props, brushes, decals or cable nodes. A green tick is on each. Go on below when you have them all.",
        (_, true) => "One set is a group now. Pick the things of the next one, which takes turns with it.",
        _ => "Press Pick targets, and click Props, brushes, decals or cable nodes in the 3D view or a 2D view. They can be of several kinds.",
    };
    let said = has.rows > 0;
    let look = Swap::of(b).looks;
    let look = look.last().filter(|_| look.len() > 1);
    let look = look.map_or("Look 2", |l| l.name.as_str()).to_string();
    let becoming = match groups {
        true => "These are there together, while the other groups are not.".to_string(),
        false => format!("What should each of them become in the look \u{201c}{look}\u{201d}? Leave out what should stay. \u{201c}As made\u{201d} is the map as it is."),
    };
    let steps = [
        (Step::Targets, "Choose what can change", add.as_str(), choose),
        (Step::Looks, if groups { "Make the next group" } else { "Say what it becomes" }, match (groups, said) { (true, _) => "Make it a group", (_, true) => "That's all", _ => "" }, becoming.as_str()),
        (Step::When, "Say when", "Swap as Play starts", "Or wire a button, a trigger or any output to its input Swap: then it changes during Play."),
        (Step::Try, "See it", "Show a look", "The 3D view shows it, and your map stays as it is. Roll picks one by chance, as Play does."),
    ];
    for (step, title, word, about) in steps {
        let state = step.cmp(&next);
        let row = StepRow {
            number: step as u8,
            state,
            title,
            word: if enabled { word } else { "" },
            about,
        };
        let from = ui.cursor().min;
        let (clicked, _) = guide_step(ui, "swap-step", row, |ui| match step {
            Step::Targets if groups && enabled => {
                if or(ui, &["The other time, nothing is there"]).is_some() {
                    another(b, "Nothing");
                }
            }
            Step::Looks => {
                if groups {
                    if enabled && or(ui, &["Pick more"]).is_some() {
                        st.swap.action = Some(Action::Pick(true));
                    }
                    return;
                }
                questions(ui, enabled, b, st);
                let words = ["Make it a group", "Pick more"];
                match or(ui, if enabled { &words } else { &[] }) {
                    Some(0) => st.swap.action = as_group(b, &st.swap).map(Action::Group),
                    Some(_) => st.swap.action = Some(Action::Pick(true)),
                    None => {}
                }
                let why = "A group is for things that come and go together: a set of flags in one Play, another in the next.";
                say(ui, 34.0, 8.0, why, f.clone(), DIM);
            }
            Step::When | Step::Try if !groups && enabled => {
                if or(ui, &["Another look"]).is_some() {
                    another(b, "");
                    st.swap.action = Some(Action::Told(false));
                }
            }
            _ => {}
        });
        if state != Ordering::Equal {
            continue;
        }
        // Another step than before: it comes into view.
        let was = st.swap.at_step.replace(step).unwrap_or(Step::Targets);
        if was != step {
            let to = pos2(ui.max_rect().max.x, ui.cursor().min.y);
            ui.scroll_to_rect(Rect::from_min_max(from, to), None);
        }
        if !clicked {
            continue;
        }
        let page = &mut st.swap;
        match step {
            Step::Targets if page.others > 0 => page.action = Some(Action::AddSelected),
            Step::Targets => page.action = Some(Action::Pick(!picking)),
            Step::Looks if groups => page.action = as_group(b, page).map(Action::Group),
            Step::Looks => page.action = Some(Action::Told(true)),
            Step::When => {
                b.insert("on_play", Value::Bool(true));
                b.insert("disabled", Value::Bool(false));
            }
            Step::Try => page.action = Some(Action::Next),
            Step::Done => {}
        }
    }
    let page = &mut st.swap;
    if next == Step::Done {
        ui.add_space(3.0);
        say(
            ui,
            8.0,
            8.0,
            &has.advice(),
            f.clone(),
            if has.trouble() { OFFER } else { DIM },
        );
    }
    ui.add_space(3.0);
    say(
        ui,
        8.0,
        8.0,
        "Quicker: select the things in a view, right click, and choose Swap these...",
        f,
        DIM,
    );
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
    let r = Rect::from_min_size(
        r.min + vec2(8.0, 0.0),
        vec2(200.0_f32.min(r.width() - 16.0), 20.0),
    );
    let mut never = !page.guide_itself;
    let id = ui.scope_id().with("swap-never");
    if qt::check(ui, r, id, &mut never, "Don't show this again").clicked() {
        page.action = Some(Action::Never(never));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(targets: usize, model: &str) -> SwapPage {
        let mut p = SwapPage::default();
        p.targets = (0..targets)
            .map(|i| (i.to_string(), Some("t".into())))
            .collect();
        p.uses.models = vec![model.into()];
        p.stores = vec!["Story".into()];
        p
    }

    fn has(text: &str, page: &SwapPage) -> Has {
        Has::of(fio_json::parse(text).unwrap().as_object().unwrap(), page)
    }

    #[test]
    fn each_step_leads_to_the_next() {
        let mut p = page(0, "assets/models/a.obj");
        assert_eq!(has("{}", &p).next(), Step::Targets);
        p = page(2, "assets/models/a.obj");
        assert_eq!(has("{}", &p).next(), Step::Looks);
        // The answer to its question makes the look, and it asks on until
        // each has one, or there is no more to say.
        p.uses.textures = vec!["floor.png".into()];
        let mut b = Map::new();
        let q = asked(&b, &p.uses);
        assert_eq!(q.len(), 2);
        answer(&mut b, &q[0], "assets/models/b.obj".into());
        answer(&mut b, &q[0], "assets/models/c.obj".into());
        let made = Has::of(&b, &p);
        assert_eq!((made.looks, made.rows, made.unsaid), (2, 1, 1));
        assert_eq!(made.next(), Step::Looks);
        assert_eq!(asked(&b, &p.uses)[0].to, "assets/models/c.obj");
        p.told = true;
        assert_eq!(Has::of(&b, &p).next(), Step::Try);
        // Another look, and it is asked again.
        another(&mut b, "");
        assert_eq!(Has::of(&b, &p).unsaid, 2);
        (p.told, p.uses.textures) = (false, Vec::new());
        let row = r#""looks":[{"name":"As made"},{"name":"B","when":"WHEN","rows":[{"what":"model","from":"assets/models/a.obj","to":"assets/models/b.obj"}]}]"#;
        let whole = |more: &str, when: &str| format!("{{{}{more}}}", row.replace("WHEN", when));
        assert_eq!(
            has(&whole(r#","on_play":false"#, ""), &p).next(),
            Step::When
        );
        assert_eq!(has(&whole("", ""), &p).next(), Step::Try);
        p.wired = true;
        assert_eq!(has(&whole(r#","on_play":false"#, ""), &p).next(), Step::Try);
        p.preview = Some(fio_sim::swaps::Preview::Look(0));
        let done = has(&whole("", "Story.visits >= 1"), &p);
        assert!(done.next() == Step::Done && !done.trouble());
        // What is wrong is said, the first of it.
        assert!(has(&whole("", "Story"), &p)
            .advice()
            .contains("cannot be read"));
        assert!(has(&whole("", "Tale.visits >= 1"), &p)
            .advice()
            .contains("LogicState Tale"));
        p.uses.models = vec!["assets/models/c.obj".into()];
        assert!(has(&whole("", ""), &p)
            .advice()
            .contains("replaces a, which no target has"));
        p.targets.push(("x".into(), None));
        let gone = has(&whole("", ""), &p);
        assert!(gone.trouble() && gone.advice().starts_with("1 target is no longer"));
    }

    #[test]
    fn sets_of_things_become_groups_that_take_turns() {
        let mut p = page(2, "assets/models/a.obj");
        let mut b = fio_json::parse(r#"{"name":"Flags","targets":["0","1"]}"#).unwrap();
        let b = b.as_object_mut().unwrap();
        let first = as_group(b, &p).unwrap();
        assert_eq!((first.name.as_str(), first.ids.len()), ("Flags set 1", 2));
        // The next set is asked for: one alone has nothing to take turns with.
        p.targets.clear();
        p.groups.push((first.id.clone(), first.name.clone()));
        assert_eq!(Has::of(b, &p).next(), Step::Targets);
        assert_eq!(as_group(b, &p), None);
        b.insert("targets", Value::Array(vec![Value::Str("2".into())]));
        let second = as_group(b, &p).unwrap();
        assert_eq!(second.name, "Flags set 2");
        let has = Has::of(b, &p);
        assert_eq!((has.sets, has.looks, has.next()), (2, 2, Step::Try));
        let swap = Swap::of(b);
        assert_eq!(swap.shows(Some(0), &first.id), Some(true));
        assert_eq!(swap.shows(Some(0), &second.id), Some(false));
    }
}
