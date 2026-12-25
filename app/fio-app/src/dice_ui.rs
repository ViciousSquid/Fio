//! The program's dice (Rust only): the boxes they fall in over the Play view
//! or the editor's 3D view, the floating Dice window (Debug > Dice), those
//! among the console's lines, and the console's `dice`, `random` and `seed`.
//! [`fio_app::dice_draw`] draws them, wherever it is.

use std::collections::BTreeMap;
use std::sync::Arc;

use egui::{pos2, vec2, Color32, Painter, Rect, Stroke};
use fio_app::dice_draw::{title_of, Layout, Pen, Throw};
use fio_dice::{
    fresh_seed, seed_of, Ask, History, Order, Random, Rolled, Seeding, Source, Where, SAYS, SOLIDS,
};
use fio_sim::gui;

use crate::App;

/// No more boxes than this at once.
const BOXES: usize = 4;
const FAIL: Color32 = Color32::from_rgb(235, 110, 100);
/// The usage of `dice`, a line each.
const HELP: [&str; 10] = [
    "dice 2d6+3: any dice and numbers, added or taken away. A second number is the target, and advantage or disadvantage rolls twice: dice 1d20 14 advantage",
    "Where it is seen: silent (this console only says that they were rolled), text (its result here), console (the dice fall here), window (the Dice window), window view (over the game), window NAME (a GUI with dice, or those of the LogicDice NAME)",
    "scale 2, size 400x200: how large the dice and their box are",
    "speed 0.5, hold 10: how fast they fall, and how many seconds the box stays",
    "times 3: so many rolls. for \"the lock\": what it is for",
    "seed 7: from this seed, for this roll alone",
    "dice odds 2d6+3 10: how likely that is",
    "dice results: the last rolls. dice clear: forget them",
    "dice help: this. dice: the Dice window",
    "random 1 100: a random number. seed: what they come from",
];

/// Dice among the console's lines, by their line's number.
pub(crate) type Rows = BTreeMap<u64, Throw>;

/// The dice of the program: what was rolled, and what is shown of it.
#[derive(Default)]
pub(crate) struct DiceTable {
    /// Where the next Play's random numbers begin.
    pub(crate) seeding: Seeding,
    /// What the user's own rolls come from.
    random: Option<Random>,
    /// The rolls, the map's and the user's, for the window.
    rolls: History,
    /// How many of the running map's rolls have been taken.
    taken: u64,
    /// The boxes over the view.
    throws: Vec<Throw>,
    pub(crate) window: bool,
    /// The one in the window.
    in_window: Option<Throw>,
    line: String,
    wrong: String,
    /// Those among the console's lines.
    pub(crate) rows: Rows,
    pub(crate) pen: Pen,
}

impl DiceTable {
    pub(crate) fn new(seeding: Seeding) -> DiceTable {
        DiceTable {
            seeding,
            ..Default::default()
        }
    }

    pub(crate) fn play_starts(&mut self) {
        self.taken = 0;
        self.throws.clear();
    }

    fn own(&mut self) -> &mut Random {
        let begin = match self.seeding {
            Seeding::Fixed(seed) => seed,
            Seeding::Fresh => fresh_seed(),
            Seeding::Same => fio_dice::DEFAULT_SEED,
        };
        self.random
            .get_or_insert_with(|| Random::stream(begin, "console"))
    }

    /// Keep a roll, and let it fall over the view and in the window if it is
    /// to.
    fn keep(&mut self, rolled: Rolled, now: f64) -> Arc<Rolled> {
        let rolled = self.rolls.keep(rolled).clone();
        if self.window {
            self.in_window = Some(Throw::new(rolled.clone(), now));
        }
        if rolled.to == Where::View {
            if self.throws.len() == BOXES {
                self.throws.remove(0);
            }
            self.throws.push(Throw::new(rolled.clone(), now));
        }
        rolled
    }

    /// Whether dice still fall in the console.
    pub(crate) fn falls_in_console(&self, now: f64) -> bool {
        self.rows
            .values()
            .next_back()
            .is_some_and(|t| !t.rests(now))
    }
}

/// The box dice fall in, the same wherever it is.
pub(crate) fn paint_box(
    pen: &mut Pen,
    painter: &Painter,
    root: &std::path::Path,
    t: &Throw,
    room: Rect,
    now: f64,
) {
    painter.rect(
        room,
        7.0,
        Color32::from_rgba_unmultiplied(12, 12, 16, 215),
        Stroke::new(1.5, Color32::from_rgb(230, 190, 90)),
        egui::StrokeKind::Inside,
    );
    let painter = painter.with_clip_rect(room.intersect(painter.clip_rect()));
    pen.draw(&painter, root, t, room, &Layout::of(t), now);
}

impl App {
    /// The rolls the running map made since: for the window, and those that
    /// want it in a box on the screen.
    pub(crate) fn take_rolls(&mut self) {
        let Some(s) = self.session.as_ref() else {
            return;
        };
        let rolls = &s.gameplay.io.rolls;
        // (A loaded save counts from none again.)
        let taken = std::mem::replace(&mut self.dice.taken, rolls.made());
        let taken = if taken > rolls.made() { 0 } else { taken };
        if taken == rolls.made() {
            return;
        }
        let new: Vec<_> = rolls
            .rolls()
            .filter(|r| r.number > taken)
            .cloned()
            .collect();
        for r in new {
            self.show_roll(Rolled::clone(&r), false);
        }
    }

    /// Keep a roll and let it be seen where it is to; its result as a line of
    /// the console too, if it is still to be `said` (a map's says its own).
    fn show_roll(&mut self, rolled: Rolled, said: bool) {
        let now = self.play_hud.now();
        if rolled.to == Where::Window && !self.dice.window {
            self.toggle_dice_window();
        }
        let rolled = self.dice.keep(rolled, now);
        let falls = rolled.to == Where::Console;
        if !falls && (!said || rolled.to == Where::Silent) {
            return;
        }
        let line = self.ui.console.mark();
        self.log(SAYS, rolled.roll.result());
        if falls && self.ui.console.mark() > line {
            let first = self.ui.console.ids().next().unwrap_or(0);
            self.dice.rows.retain(|id, _| *id >= first);
            self.dice.rows.insert(line, Throw::new(rolled, now));
        }
    }

    /// The boxes in the middle of `rect`, side by side.
    pub(crate) fn dice_boxes(&mut self, painter: &Painter, rect: Rect) {
        let now = self.play_hud.now();
        self.dice.throws.retain(|t| t.left(now) > 0.0);
        if self.dice.throws.is_empty() {
            return;
        }
        painter.ctx().request_repaint();
        let throws = std::mem::take(&mut self.dice.throws);
        let sizes: Vec<_> = throws.iter().map(|t| Layout::of(t).size).collect();
        let wide = sizes.iter().map(|s| s.x + 10.0).sum::<f32>() - 10.0;
        let high = sizes.iter().map(|s| s.y).fold(0.0, f32::max);
        // Smaller where the view is.
        let scale = ((rect.width() - 16.0) / wide)
            .min((rect.height() - 16.0) / high)
            .min(1.0);
        let middle = pos2(rect.center().x, rect.top() + rect.height() * 0.3);
        let mut x = -wide / 2.0;
        for (t, size) in throws.iter().zip(sizes) {
            let room = Rect::from_min_size(pos2(x, -size.y / 2.0), size);
            x += size.x + 10.0;
            if scale < 0.4 {
                break;
            }
            let mut p = painter.with_clip_rect(rect);
            p.multiply_opacity(t.left(now) as f32);
            // (Boxes that do not fit are drawn over one another, not tiny.)
            let room = Rect::from_center_size(middle + room.center().to_vec2() * scale, size);
            paint_box(&mut self.dice.pen, &p, &self.root, t, room, now);
        }
        self.dice.throws = throws;
    }

    pub(crate) fn toggle_dice_window(&mut self) {
        self.dice.window = !self.dice.window;
        self.request_redraw();
    }

    /// The floating Dice window: any dice rolled by hand, and the last rolls,
    /// the map's among them.
    pub(crate) fn dice_window(&mut self, ctx: &egui::Context) {
        if !self.dice.window {
            return;
        }
        let now = self.play_hud.now();
        let seed = match (&self.session, self.dice.seeding) {
            (Some(s), _) => format!("This Play's seed: {}", s.seed),
            (None, Seeding::Fixed(seed)) => format!("Seed of every Play: {seed}"),
            _ => "A new seed each Play".to_string(),
        };
        let (mut open, mut roll, mut clear) = (true, false, false);
        egui::Window::new("Dice")
            .open(&mut open)
            .resizable(false)
            .default_width(300.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let hint = egui::TextEdit::singleline(&mut self.dice.line)
                        .hint_text("2d6+3, or 1d20 14")
                        .desired_width(200.0);
                    let edit = ui.add(hint);
                    roll = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    roll |= ui.button("Roll").clicked();
                });
                ui.horizontal(|ui| {
                    for sides in SOLIDS {
                        if ui.button(format!("d{sides}")).clicked() {
                            self.dice.line = format!("1d{sides}");
                            roll = true;
                        }
                    }
                });
                if !self.dice.wrong.is_empty() {
                    ui.colored_label(FAIL, &self.dice.wrong);
                }
                if let Some(t) = self.dice.in_window.take() {
                    let size = Layout::of(&t).size;
                    let (all, _) = ui.allocate_exact_size(
                        vec2(size.x.max(ui.available_width()), size.y),
                        egui::Sense::hover(),
                    );
                    let room = Rect::from_center_size(all.center(), size);
                    paint_box(&mut self.dice.pen, ui.painter(), &self.root, &t, room, now);
                    if !t.rests(now) {
                        ctx.request_repaint();
                    }
                    self.dice.in_window = Some(t);
                }
                ui.separator();
                egui::ScrollArea::vertical()
                    .max_height(160.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        for r in self.dice.rolls.rolls().rev() {
                            let who = title_of(r);
                            let who = if who == r.roll.dice {
                                String::new()
                            } else {
                                format!("{who}: ")
                            };
                            ui.label(format!("{who}{} = {}", r.roll.sum(), r.roll));
                        }
                    });
                ui.horizontal(|ui| {
                    clear = ui.button("Clear").clicked();
                    ui.weak(seed);
                });
            });
        self.dice.window = open;
        if clear {
            self.dice.rolls.clear();
            self.dice.in_window = None;
        }
        if roll {
            self.dice.wrong.clear();
            let rolled = self
                .dice
                .line
                .parse()
                .and_then(|o: Order| self.roll_by_hand(&o, Where::Window, false));
            if let Err(why) = rolled {
                self.dice.wrong = why;
            }
            ctx.request_repaint();
        }
    }

    /// Whose rolls the GUIs of the running map's `name` show: a LogicDice's of
    /// that name, or those that the dice on the screens of `name` are.
    fn dice_on(&self, name: &str) -> Result<String, String> {
        let Some(s) = &self.session else {
            return Err("a GUI shows dice in Play".into());
        };
        let w = &self.ed.world;
        let index = s.entity_index();
        let props = match index.find_by_name(name).and_then(|e| index.object(e)) {
            Some(fio_world::ObjectRef::Thing(h)) => w.things.row(h).map(|r| &w.things.props[r]),
            Some(fio_world::ObjectRef::Brush(h)) => w.brushes.row(h).map(|r| &w.brushes.records[r]),
            None => None,
        };
        let Some(props) = props else {
            return Err(format!("there is nothing called '{name}'"));
        };
        if props
            .get("type")
            .and_then(fio_json::Value::as_str)
            .is_some_and(|t| t.eq_ignore_ascii_case("logic_dice"))
        {
            return Ok(name.to_string());
        }
        let layouts = gui::layouts(props)
            .into_iter()
            .flat_map(|l| l.values())
            .filter_map(fio_json::Value::as_object);
        let mut elements = layouts
            .flat_map(gui::elements)
            .filter_map(fio_json::Value::as_object);
        let dice = elements
            .find(|e| gui::is_dice(e))
            .ok_or_else(|| format!("'{name}' has no GUI with dice on it"))?;
        Ok(dice
            .get("of")
            .and_then(fio_json::Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string())
    }

    /// Roll what `o` says, and show it where it says, or in `to`. A map's own
    /// command draws from the map's seed.
    fn roll_by_hand(&mut self, o: &Order, to: Where, from_map: bool) -> Result<(), String> {
        let to = match o.to.clone().unwrap_or(to) {
            Where::Gui(name) => Where::Gui(self.dice_on(&name)?),
            to => to,
        };
        self.take_rolls();
        let mut seeded = o.seed.map(|s| Random::stream(s, "console"));
        for _ in 0..o.times {
            self.log(SAYS, o.ask.announced(&o.label));
            let roll = match (seeded.as_mut(), self.session.as_mut().filter(|_| from_map)) {
                (Some(from), _) => o.ask.roll(from),
                (_, Some(s)) => o.ask.roll(&mut s.gameplay.io.random),
                _ => o.ask.roll(self.dice.own()),
            };
            let rolled = Rolled {
                label: o.label.clone(),
                to: to.clone(),
                look: o.look,
                ..roll.into()
            };
            if let (Where::Gui(_), Some(s)) = (&to, self.session.as_mut()) {
                // (The GUIs look for theirs among the map's.)
                s.gameplay.io.rolls.keep(rolled.clone());
                self.dice.taken += 1;
            }
            self.show_roll(rolled, true);
        }
        self.request_redraw();
        Ok(())
    }

    /// `dice`: [`HELP`] says it all; alone, it is the Dice window.
    pub(crate) fn cmd_dice(&mut self, a: &str, from_map: bool) {
        let (word, of) = a
            .trim()
            .split_once(char::is_whitespace)
            .unwrap_or((a.trim(), ""));
        match word.to_ascii_lowercase().as_str() {
            "" => self.toggle_dice_window(),
            "help" | "?" => HELP.into_iter().for_each(|l| self.log("Info", l)),
            "clear" => {
                self.dice.rolls.clear();
                self.dice.in_window = None;
                self.log("Info", "The rolls so far are forgotten.");
            }
            "results" => {
                let of = |r: &Arc<Rolled>| format!("{} = {}", r.roll.sum(), r.roll);
                let lines: Vec<String> = self.dice.rolls.rolls().map(of).collect();
                if lines.is_empty() {
                    self.log("Info", "Nothing has been rolled yet.");
                }
                lines.into_iter().for_each(|l| self.log("Info", l));
            }
            "odds" => match odds_of(of) {
                Ok(line) => self.log("Info", line),
                Err(why) => self.log("Error", format!("Dice: {why}")),
            },
            _ => {
                let rolled = a
                    .parse()
                    .and_then(|o: Order| self.roll_by_hand(&o, Where::Text, from_map));
                if let Err(why) = rolled {
                    self.log("Error", format!("Dice: {why}. (dice help)"));
                }
            }
        }
    }

    /// `random [low high]`.
    pub(crate) fn cmd_random(&mut self, a: &str, from_map: bool) {
        let (low, high) = match ends_of(a) {
            Ok(ends) => ends,
            Err(why) => return self.log("Error", why),
        };
        self.log(SAYS, fio_dice::drawing(low, high));
        let drawn = match self.session.as_mut().filter(|_| from_map) {
            Some(s) => random_of(low, high, &mut s.gameplay.io.random),
            None => random_of(low, high, self.dice.own()),
        };
        self.log(SAYS, format!("Result {drawn}"));
    }

    /// `seed [number or word|new]`. A map's own command changes the running
    /// Play alone.
    pub(crate) fn cmd_seed(&mut self, a: &str, from_map: bool) {
        let a = a.trim();
        if a.is_empty() {
            let mut said = match self.dice.seeding {
                Seeding::Fixed(seed) => format!("Every Play begins at the seed {seed}."),
                Seeding::Same => {
                    format!("Every Play begins at the seed {}.", fio_dice::DEFAULT_SEED)
                }
                Seeding::Fresh => {
                    "Every Play begins at a new seed, unless its map has one of its own.".into()
                }
            };
            if let Some(s) = &self.session {
                said = format!("The seed of this Play is {}. {said}", s.seed);
            }
            self.log("Info", said);
            return;
        }
        let new = ["new", "off", "random"]
            .iter()
            .any(|w| a.eq_ignore_ascii_case(w));
        let Some(seed) = (if new { Some(fresh_seed()) } else { seed_of(a) }) else {
            return;
        };
        if let Some(s) = self.session.as_mut() {
            s.reseed(seed);
        }
        if from_map {
            return;
        }
        self.dice.seeding = if new {
            Seeding::Fresh
        } else {
            Seeding::Fixed(seed)
        };
        self.dice.random = Some(Random::stream(seed, "console"));
        self.log("Info", match new {
            true => "Every Play begins at a new seed, unless its map has one of its own.".to_string(),
            false => format!("Random numbers begin at the seed {seed}, now and at every Play. seed new: a new one each time."),
        });
    }
}

/// What the command line's and the console's `odds` say of `2d6+3 10`.
pub(crate) fn odds_of(text: &str) -> Result<String, String> {
    let ask: Ask = text.parse().map_err(|e: fio_dice::NotDice| e.to_string())?;
    let odds = ask.dice.odds().ok_or("too many dice to work out")?;
    let (low, high) = ask.dice.range();
    let mut line = format!(
        "{}: {low} to {high}, {:.2} on average",
        ask.dice,
        odds.mean()
    );
    if let Some(target) = ask.target {
        let once = odds.at_least(target);
        let chance = match ask.twice {
            None => once,
            Some(fio_dice::Best::Advantage) => fio_dice::probability::any_of(&[once; 2]),
            Some(fio_dice::Best::Disadvantage) => fio_dice::probability::all_of(&[once; 2]),
        };
        line += &format!("; {target} or more: {:.1}%", chance * 100.0);
    }
    Ok(line)
}

/// The two numbers of `low high`; 1 and 100 if there are none.
fn ends_of(text: &str) -> Result<(&str, &str), String> {
    let mut words = text.split([' ', ',']).filter(|w| !w.is_empty());
    let (low, high) = match (words.next(), words.next(), words.next()) {
        (None, ..) => ("1", "100"),
        (Some(low), Some(high), None) => (low, high),
        _ => return Err("Usage: random [low high]".into()),
    };
    let number = |w: &str| w.parse::<f64>().is_ok_and(f64::is_finite);
    match number(low) && number(high) {
        true => Ok((low, high)),
        false => Err(format!("'{text}' is not two numbers")),
    }
}

/// A random number from `low` to `high`: whole if both are.
fn random_of(low: &str, high: &str, from: &mut Random) -> String {
    match (low.parse(), high.parse()) {
        (Ok(low), Ok(high)) => from.whole(low, high).to_string(),
        _ => {
            let number = |w: &str| w.parse::<f64>().unwrap_or(0.0);
            from.between(number(low), number(high)).to_string()
        }
    }
}

/// `--roll`, `--odds` and `--random` of the command line: the answers, and
/// no window. `None` if there are none of them.
pub(crate) fn headless(args: &[String]) -> Option<Result<Vec<String>, String>> {
    let after = |i: usize| args.get(i + 1).cloned().unwrap_or_default();
    let of = |name: &str| args.iter().position(|a| a == name).map(after);
    if !["--roll", "--odds", "--random"]
        .iter()
        .any(|n| args.iter().any(|a| a == n))
    {
        return None;
    }
    let seed = of("--seed")
        .and_then(|t| seed_of(&t))
        .unwrap_or_else(fresh_seed);
    let times = match of("--times").map(|t| t.parse::<u32>()) {
        Some(Err(_)) => return Some(Err("--times needs a whole number".into())),
        t => t.and_then(Result::ok).unwrap_or(1),
    };
    let mut random = Random::stream(seed, "console");
    let mut lines = vec![format!("seed {seed}")];
    for (i, a) in args.iter().enumerate() {
        let said: Result<Vec<String>, String> = match a.as_str() {
            "--odds" => odds_of(&after(i)).map(|l| vec![l]),
            "--random" => ends_of(&after(i)).map(|(low, high)| {
                (0..times)
                    .map(|_| random_of(low, high, &mut random))
                    .collect()
            }),
            "--roll" => after(i).parse::<Order>().map(|o| {
                let mut own = o.seed.map(|s| Random::stream(s, "console"));
                let rolls =
                    (0..times * o.times).map(|_| o.ask.roll(own.as_mut().unwrap_or(&mut random)));
                rolls
                    .map(|r| match o.to {
                        // (Not even here is one rolled without a word.)
                        Some(Where::Silent) => o.ask.announced(&o.label),
                        _ => format!("{} = {r}", r.sum()),
                    })
                    .collect()
            }),
            _ => continue,
        };
        match said {
            Ok(said) => lines.extend(said),
            Err(why) => return Some(Err(format!("{a} {}: {why}", after(i)))),
        }
    }
    Some(Ok(lines))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dice_without_a_window() {
        let ask = |line: &str| {
            let args: Vec<String> = line.split('|').map(String::from).collect();
            headless(&args)
        };
        assert_eq!(ask("--play"), None);
        let a = ask("--roll|2d6+3 10|--seed|1234|--times|3")
            .unwrap()
            .unwrap();
        assert_eq!((a.len(), a[0].as_str()), (4, "seed 1234"));
        assert_eq!(
            ask("--seed|1234|--times|3|--roll|2d6+3 10")
                .unwrap()
                .unwrap(),
            a
        );
        assert_eq!(
            ask("--odds|1d20 14|--seed|1").unwrap().unwrap()[1],
            "1d20: 1 to 20, 10.50 on average; 14 or more: 35.0%"
        );
        assert_eq!(
            odds_of("1d20 11 advantage").unwrap().split("more: ").nth(1),
            Some("75.0%")
        );
        let n: i64 = ask("--random|5 9").unwrap().unwrap()[1].parse().unwrap();
        assert!((5..=9).contains(&n));
        // The seed and the times may be in the text itself.
        assert_eq!(
            ask("--roll|2d6+3 10 seed 1234 times 3").unwrap().unwrap()[1..],
            a[1..]
        );
        assert!(ask("--roll|sheep").unwrap().is_err() && ask("--roll").unwrap().is_err());
    }
}
