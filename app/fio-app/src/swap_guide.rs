//! The guidance on a LogicSwap's page, as Navigation has it (`nav_guide`):
//! "Start here" until it has something to swap (and at its "?" at any time),
//! then a line that says what is most useful next. All of it is judged from
//! the LogicSwap and the map as they are now; nothing is kept.

use std::cmp::Ordering;

use egui::{pos2, vec2, Rect, Sense, Ui};
use fio_editor::swap_edit::{new_look, new_row, Uses};
use fio_json::{Map, Value};
use fio_logic::swap::{wrong_condition, Swap, What};

use crate::nav_bar::DIM;
use crate::nav_guide::{guide_step, help_at, say, small, StepRow};
use crate::nav_ui::{count, OFFER};
use crate::qt;
use crate::swap_ui::{stem, Action, SwapPage};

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

    /// The step to do next. (A look that shows a group needs no targets.)
    pub fn next(&self) -> Step {
        match self {
            Has {
                rows: 0,
                targets: 0,
                ..
            } => Step::Targets,
            Has { rows: 0, .. } => Step::Looks,
            h if !h.begins() => Step::When,
            Has { shown: false, .. } => Step::Try,
            _ => Step::Done,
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

/// Over the page: "Start here", or what is most useful next.
pub(crate) fn draw(ui: &mut Ui, enabled: bool, b: &mut Map, page: &mut SwapPage) {
    let has = Has::of(b, page);
    let next = has.next();
    let guiding = page.guide || page.guide_itself && next <= Step::Looks;
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
    let title = if guiding { "Start here" } else { "What next" };
    let at = pos2(r.min.x + 8.0, r.center().y);
    ui.painter().text(
        at,
        egui::Align2::LEFT_CENTER,
        title,
        qt::bold(ui),
        qt::p().text,
    );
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
    let add = match page.others {
        0 => "Pick targets".to_string(),
        n => format!("Add selected ({n})"),
    };
    let (first, open) = (has.looks == 0 || has.open.is_none(), has.open.clone());
    let replace = match &open {
        Some(look) => format!("In {look}, under Looks, press Choose... and take what it becomes."),
        None => {
            "A look is a list of this for that. One without any is the map as you made it.".into()
        }
    };
    let steps = [
        (Step::Targets, "Choose what can change", add.as_str(), "Press it, and click Props, brushes, decals or cable nodes in the 3D view or a 2D view. Esc ends it."),
        (Step::Looks, "Say what it becomes", if first { "Add a look" } else { "" }, replace.as_str()),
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
        let (clicked, _) = guide_step(ui, "swap-step", row, |_| ());
        if !clicked || state != Ordering::Equal {
            continue;
        }
        match step {
            Step::Targets if page.others > 0 => page.action = Some(Action::AddSelected),
            Step::Targets => page.action = Some(Action::Pick(true)),
            Step::Looks => first_look(b, &page.uses),
            Step::When => {
                b.insert("on_play", Value::Bool(true));
                b.insert("disabled", Value::Bool(false));
            }
            Step::Try => page.action = Some(Action::Next),
            Step::Done => {}
        }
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
    if qt::check(
        ui,
        r,
        ui.scope_id().with("swap-never"),
        &mut never,
        "Don't show this again",
    )
    .clicked()
    {
        page.action = Some(Action::Never(never));
    }
}

/// A look with a row for what the targets have most of; the map as it was
/// made beside it, if there was none.
fn first_look(b: &mut Map, uses: &Uses) {
    let looks = b.get("looks").and_then(Value::as_array);
    let mut looks = looks.cloned().unwrap_or_default();
    let of = [
        (What::Model, &uses.models),
        (What::Texture, &uses.textures),
        (What::Cable, &uses.cables),
    ];
    let row = of
        .iter()
        .find_map(|(what, list)| Some(new_row(*what, list.first()?)));
    let row = row.unwrap_or_else(|| new_row(What::Texture, ""));
    if looks.is_empty() {
        looks.push(new_look("As made", Vec::new()));
    }
    // (One without rows is there already, and may be meant so.)
    looks.push(new_look(&format!("Look {}", looks.len() + 1), vec![row]));
    b.insert("looks", Value::Array(looks));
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
        // Its button makes a look with a row of what they have.
        let mut b = Map::new();
        first_look(&mut b, &p.uses);
        let made = Has::of(&b, &p);
        assert_eq!(
            (made.looks, made.open.as_deref(), made.next()),
            (2, Some("\u{201c}Look 2\u{201d}"), Step::Looks)
        );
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
}
