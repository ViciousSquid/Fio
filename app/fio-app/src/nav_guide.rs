//! The Navigation tab's guidance: "Start here" while the map has no links
//! (and at the "?" in its title at any time), and the line over the
//! suggestions that says what is most useful next. All of it is judged from
//! the map and its navigation as they are now; nothing is kept.

use std::cmp::Ordering;

use egui::{pos2, vec2, Align2, Color32, FontId, Rect, Sense, Stroke, Ui};
use fio_editor::paths::PathKind;
use fio_nav::suggest::Kind;
use fio_nav::{Suggestion, Tone};

use crate::nav_bar::{Button, BUTTON, DIM, ON};
use crate::nav_ui::{count, On, Record, Tool};
use crate::{qt, App};

const TICK: Color32 = Color32::from_rgb(0x43, 0xA0, 0x47);

/// What there is, as the guidance looks at it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Has {
    pub monsters: usize,
    pub patrols: usize,
    pub movers: usize,
    pub links: usize,
    /// Places that could be linked.
    pub gaps: usize,
    /// Links something is in the way of.
    pub broken: usize,
    /// Gravity volumes, and those of them that a wire can turn.
    pub volumes: usize,
    pub turning: usize,
    /// Nodes that are not on the floor any more; volumes that turn, with
    /// nodes for one way only.
    pub turned: usize,
    pub unturned: usize,
    /// Places where monsters got stuck in the last Play.
    pub stuck: usize,
    /// Floors the last scout did not get to.
    pub missed: usize,
    /// A route is being shown.
    pub tried: bool,
}

/// The steps, by number, and all of them done.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Step {
    Walk = 1,
    Gaps,
    Try,
    Done,
}

impl Has {
    fn count(&mut self, advice: &[Suggestion]) {
        for s in advice {
            match s.kind {
                Kind::Link | Kind::Portal | Kind::Mover => self.gaps += 1,
                Kind::Broken => self.broken += s.links.len().max(1),
                Kind::Stuck => self.stuck += 1,
                Kind::Missed if s.tone == Tone::Trouble => self.missed += 1,
                Kind::Turned => self.turned += s.nodes.len(),
                Kind::Unturned => self.unturned += 1,
                _ => {}
            }
        }
    }

    /// The step to do next.
    pub fn next(&self) -> Step {
        match self {
            Has { links: 0, .. } => Step::Walk,
            Has { gaps: 1.., .. } => Step::Gaps,
            Has { tried: false, .. } => Step::Try,
            _ => Step::Done,
        }
    }

    /// What matters on this map.
    pub fn facts(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.monsters > 0 && self.links == 0 {
            let they = if self.monsters == 1 { "it" } else { "they" };
            out.push(format!("{} and no mesh: {they} cannot get round walls.", count(self.monsters, "monster")));
        }
        let paths: Vec<String> = [(self.patrols, "patrol"), (self.movers, "mover path")].into_iter().filter(|p| p.0 > 0).map(|(n, w)| count(n, w)).collect();
        if !paths.is_empty() {
            let is = if self.patrols + self.movers == 1 { "is" } else { "are" };
            out.push(format!("{} {is} already here.", paths.join(" and ")));
        }
        if self.volumes > 0 {
            let its = if self.volumes == 1 { "its arrow points to the floor in it" } else { "their arrows point to the floor in them" };
            out.push(format!("{}: {its}, be that a wall or the ceiling.", count(self.volumes, "gravity volume")));
        }
        if self.turning > 0 {
            let who = if self.turning == self.volumes && self.turning == 1 { "it: it needs" } else { "some: those need" };
            out.push(format!("A wire can turn {who} nodes for each way. Scout makes them."));
        }
        out
    }

    /// The most useful next thing, once there are links.
    pub fn advice(&self) -> String {
        if self.links == 0 && self.gaps == 0 {
            "Press Record and walk about, send a Scout, or add nodes. ? shows the guide.".into()
        } else if self.gaps > 0 {
            format!("{} could be linked, so that monsters can go that way.", count(self.gaps, "place"))
        } else if self.broken > 0 {
            format!("{} {} through something: Repair leads the way round.", count(self.broken, "link"), if self.broken == 1 { "goes" } else { "go" })
        } else if self.missed > 0 {
            format!("{} not reached by the last scout: press one to see where, and why.", if self.missed == 1 { "1 floor was".into() } else { format!("{} floors were", self.missed) })
        } else if self.turned > 0 {
            let (is, it) = if self.turned == 1 { ("is", "it") } else { ("are", "them") };
            format!("{} {is} not on the floor any more, as gravity pulls now: Turn over puts {it} there.", count(self.turned, "node"))
        } else if self.unturned > 0 {
            format!("{} can turn, and only one way has nodes: send a Scout, or choose the other under Gravity and add them.", count(self.unturned, "gravity volume"))
        } else if self.stuck > 0 {
            format!("Monsters got stuck in {} in the last Play: see what is in the way.", count(self.stuck, "place"))
        } else {
            "Nothing to mend in what there is. Test a route to try it.".into()
        }
    }
}

pub(crate) fn small(ui: &Ui) -> FontId {
    let f = qt::font(ui);
    FontId::new(f.size - 1.0, f.family)
}

/// A step of a guide.
pub(crate) struct StepRow<'a> {
    pub number: u8,
    /// Whether it is done (less), is the next, or comes later.
    pub state: Ordering,
    pub title: &'a str,
    /// What its button says; empty: it has none.
    pub word: &'a str,
    pub about: &'a str,
}

/// A step, with its button if it is the next, and `more` under that one.
/// Whether the button is clicked, and where it is.
pub(crate) fn guide_step(ui: &mut Ui, salt: &str, row: StepRow<'_>, more: impl FnOnce(&mut Ui)) -> (bool, Option<Rect>) {
    let StepRow { number, state, title, word, about } = row;
    let (f, text) = (small(ui), qt::p().text);
    let mine = state == Ordering::Equal;
    let top = ui.cursor().min;
    let back = ui.painter().add(egui::Shape::Noop);
    ui.add_space(2.0);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
    let c = pos2(r.min.x + 18.0, r.center().y);
    let p = ui.painter();
    if state == Ordering::Less {
        p.circle_filled(c, 9.0, TICK);
        let pen = Stroke::new(2.0, Color32::WHITE);
        p.line_segment([c + vec2(-4.0, 0.0), c + vec2(-1.0, 3.5)], pen);
        p.line_segment([c + vec2(-1.0, 3.5), c + vec2(4.5, -3.5)], pen);
    } else {
        p.circle_filled(c, 9.0, if mine { ON } else { BUTTON });
        p.text(c, Align2::CENTER_CENTER, number.to_string(), f.clone(), if mine { Color32::WHITE } else { DIM });
    }
    let end = p.text(pos2(r.min.x + 34.0, c.y), Align2::LEFT_CENTER, title, qt::bold(ui), if mine { text } else { DIM }).right();
    let (mut wide, mut clicked, mut at) = (0.0, false, None);
    if mine && !word.is_empty() {
        let b = Button { text: word, high: 24.0, fill: ON, ink: Color32::WHITE, ..Default::default() };
        wide = b.wide(ui);
        let r = Rect::from_min_size(pos2(r.max.x - 8.0 - wide, r.min.y), vec2(wide, 24.0));
        clicked = b.show(ui, r, ui.scope_id().with((salt, word))).clicked();
        at = Some(r);
    }
    // (One that is not next is a single line, where that has room.)
    let g = ui.painter().layout_no_wrap(about.into(), f.clone(), DIM);
    if !mine && end + 10.0 + g.size().x <= r.max.x - 8.0 {
        ui.painter().galley(pos2(end + 10.0, c.y - g.size().y * 0.5), g, DIM);
        ui.add_space(3.0);
        return (clicked, at);
    }
    // (Its words go under the button where they are short of room.)
    let beside = ui.available_width() > 380.0;
    if wide > 0.0 && !beside {
        ui.add_space(5.0);
    }
    say(ui, 34.0, if beside && wide > 0.0 { wide + 16.0 } else { 8.0 }, about, f, DIM);
    if mine {
        more(ui);
    }
    ui.add_space(3.0);
    if mine {
        let r = Rect::from_min_max(top, pos2(top.x + ui.available_width(), ui.cursor().min.y));
        ui.painter().set(back, egui::Shape::rect_filled(r, 2.0, Color32::from_rgb(0x26, 0x26, 0x26)));
        ui.painter().rect_filled(Rect::from_min_size(r.min, vec2(3.0, r.height())), 0.0, ON);
    }
    (clicked, at)
}

/// The "?" of a guide, its right edge at `at`.
pub(crate) fn help_at(ui: &Ui, at: egui::Pos2, on: bool, id: egui::Id, tip: &str) -> (bool, Rect) {
    let r = Rect::from_min_size(pos2(at.x - 22.0, at.y - 11.0), vec2(22.0, 22.0));
    let resp = ui.interact(r, id, Sense::click());
    ui.painter().rect_filled(r, 2.0, if on { ON } else { BUTTON });
    let ink = if on || resp.hovered() { Color32::WHITE } else { DIM };
    ui.painter().text(r.center(), Align2::CENTER_CENTER, "?", qt::bold(ui), ink);
    (resp.on_hover_text(tip).clicked(), r)
}

/// A paragraph `x` in from the left, `right` short of the right edge.
pub(crate) fn say(ui: &mut Ui, x: f32, right: f32, text: &str, f: FontId, c: Color32) {
    let w = ui.available_width();
    let g = ui.painter().layout(text.into(), f, c, (w - x - right).max(60.0));
    let (r, _) = ui.allocate_exact_size(vec2(w, g.size().y), Sense::hover());
    ui.painter().galley(pos2(r.min.x + x, r.min.y), g, c);
}

impl App {
    pub(crate) fn nav_has(&self) -> Has {
        use fio_app::props::{class_of, Class};
        let nav = &self.ui.nav;
        let things = &self.ed.world.things;
        let turnings = nav.scene_now().filter(|_| nav.volumes).map_or(&[][..], |s| s.turnings());
        let kind = |k| nav.paths.iter().filter(|p| p.kind == k).count();
        let mut has = Has {
            monsters: things.kind.iter().filter(|k| class_of(k) == Class::Monster).count(),
            patrols: kind(PathKind::Patrol),
            movers: kind(PathKind::Mover),
            links: self.nav_doc().meshes.iter().map(|m| m.links.len()).sum(),
            volumes: turnings.len(),
            turning: turnings.iter().filter(|t| t.ups.len() > 1).count(),
            tried: matches!(nav.route, Some(Some(_))),
            ..Default::default()
        };
        has.count(&nav.advice);
        has
    }

    /// Whether the suggestions' place is "Start here"'s: by itself (unless
    /// it is not to be shown again) while there are no links, or asked for.
    pub(crate) fn nav_guiding(&self) -> bool {
        let itself = self.ui.settings.prefs.navigation_guide;
        self.ui.nav.guide || itself && self.nav_doc().meshes.iter().all(|m| m.links.is_empty())
    }

    /// The "?" in the title bar, its right edge at `at`: whether it is
    /// clicked, and its left edge.
    pub(crate) fn nav_help_button(&mut self, ui: &Ui, at: egui::Pos2) -> (bool, f32) {
        let tip = "Start here: how navigation is made";
        let (clicked, r) = help_at(ui, at, self.ui.nav.guide, ui.scope_id().with("nav-help"), tip);
        #[cfg(test)]
        self.ui.nav.places.insert("help".into(), r);
        (clicked, r.min.x)
    }

    /// "Start here", in the suggestions' place.
    pub(crate) fn nav_guide_page(&mut self, ui: &mut Ui) {
        let has = self.nav_has();
        let next = has.next();
        let f = small(ui);
        let text = qt::p().text;
        crate::nav_panel::heading(ui, "Start here");
        say(ui, 8.0, 8.0, "Monsters walk straight when they can. A mesh shows them the way round walls, through doors and up in lifts.", f.clone(), text);
        for fact in has.facts() {
            say(ui, 8.0, 8.0, &fact, f.clone(), crate::nav_ui::OFFER);
        }
        ui.add_space(4.0);
        let steps = [
            (Step::Walk, "Walk the map", "Record", "Play the map and walk where monsters should go. Fio draws the mesh behind you."),
            (Step::Gaps, "Fill the gaps", "Show suggestions", "Fio points out doors and gaps you could link."),
            (Step::Try, "Try it", "Test route", "Click two places to see the way a monster would take."),
        ];
        for (step, title, word, about) in steps {
            let row = StepRow { number: step as u8, state: step.cmp(&next), title, word, about };
            let shown = guide_step(ui, "nav-step", row, |ui| {
                if step != Step::Walk {
                    return;
                }
                ui.add_space(3.0);
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::hover());
                let end = ui.painter().text(pos2(r.min.x + 34.0, r.center().y), Align2::LEFT_CENTER, "Or:", f.clone(), DIM).right();
                let busy = self.ui.nav.scout.is_some() || self.ui.nav.watch.on();
                let b = Button { icon: Some(crate::nav_bar::Icon::Feet), text: if busy { "Stop scout" } else { "Scout" }, high: 22.0, ..Default::default() };
                let at = Rect::from_min_size(pos2(end + 8.0, r.min.y), vec2(b.wide(ui), 22.0));
                let resp = b.show(ui, at, ui.scope_id().with("nav-guide-scout"));
                self.nav_scout_button(resp);
                let b = Button { text: "Add node", high: 22.0, ..Default::default() };
                let at = Rect::from_min_size(pos2(at.max.x + 6.0, r.min.y), vec2(b.wide(ui), 22.0));
                if b.show(ui, at, ui.scope_id().with("nav-draw")).clicked() {
                    self.nav_guided_mesh();
                    self.ui.nav.tool = Tool::AddNode;
                }
            });
            #[cfg(test)]
            self.ui.nav.places.extend(shown.1.map(|r| (format!("step {word}"), r)));
            if shown.0 {
                self.nav_do_step(step);
            }
        }
        ui.add_space(3.0);
        // (Short where there is something to say of this map; not at all on
        // one that has them.)
        if has.patrols + has.movers == 0 {
            let line = if has.facts().is_empty() {
                "For a monster on its rounds, or a lift or platform that moves, use + New patrol or + New mover path."
            } else {
                "For rounds and lifts: + New patrol, + New mover path."
            };
            say(ui, 8.0, 8.0, line, f, DIM);
        }
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
        let r = Rect::from_min_size(r.min + vec2(8.0, 0.0), vec2(200.0_f32.min(r.width() - 16.0), 20.0));
        #[cfg(test)]
        self.ui.nav.places.insert("never".into(), r);
        let mut never = !self.ui.settings.prefs.navigation_guide;
        if qt::check(ui, r, ui.scope_id().with("nav-never"), &mut never, "Don't show this again").clicked() {
            self.nav_guide_never(never);
        }
        ui.add_space(4.0);
    }

    /// Start here is not to open by itself again; or is.
    pub(crate) fn nav_guide_never(&mut self, never: bool) {
        // (It goes at once when it is ticked; unticked it stays.)
        self.ui.nav.guide = !never;
        if let Err(e) = self.ui.settings.save_navigation_guide(!never) {
            self.ui.status = format!("Settings not saved: {e}");
        }
    }

    /// The tools are for a mesh: the one edited, else the first.
    fn nav_guided_mesh(&mut self) -> Option<String> {
        if let Some(On::Mesh(id)) = &self.ui.nav.on {
            return Some(id.clone());
        }
        let id = self.nav_doc().meshes.first()?.id.clone();
        self.nav_edit_on(On::Mesh(id.clone()));
        Some(id)
    }

    fn nav_do_step(&mut self, step: Step) {
        match step {
            Step::Walk => {
                if let Some(id) = self.nav_guided_mesh() {
                    self.nav_record(Record::Mesh(id));
                }
            }
            Step::Gaps => {
                self.ui.nav.guide = false;
                let gap = |s: &Suggestion| matches!(s.kind, Kind::Link | Kind::Portal | Kind::Mover);
                if let Some(i) = self.ui.nav.advice.iter().position(gap) {
                    self.nav_tell(i);
                }
            }
            Step::Try => {
                self.nav_guided_mesh();
                let nav = &mut self.ui.nav;
                (nav.tool, nav.route, nav.guide) = (Tool::TestRoute, None, false);
                nav.ends.clear();
            }
            Step::Done => {}
        }
    }

    /// The line over the suggestions.
    pub(crate) fn nav_next_line(&mut self, ui: &mut Ui) {
        let line = self.nav_has().advice();
        let f = small(ui);
        say(ui, 8.0, 8.0, &line, f, DIM);
        ui.add_space(5.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_next_step_is_judged_from_what_there_is() {
        // Nothing, or nodes with no links between them.
        let none = Has { monsters: 4, ..Default::default() };
        assert_eq!(none.next(), Step::Walk);
        assert_eq!(none.facts(), ["4 monsters and no mesh: they cannot get round walls."]);
        assert_eq!(none.advice(), "Press Record and walk about, send a Scout, or add nodes. ? shows the guide.");
        // Part done: doors are left to link.
        let part = Has { links: 3, gaps: 2, ..none };
        assert_eq!(part.next(), Step::Gaps);
        assert!(part.facts().is_empty());
        assert_eq!(part.advice(), "2 places could be linked, so that monsters can go that way.");
        // Finished: try it; and tried.
        let whole = Has { gaps: 0, ..part };
        assert_eq!(whole.next(), Step::Try);
        assert_eq!(whole.advice(), "Nothing to mend in what there is. Test a route to try it.");
        assert_eq!(Has { missed: 2, ..whole }.advice(), "2 floors were not reached by the last scout: press one to see where, and why.");
        assert_eq!(Has { tried: true, ..whole }.next(), Step::Done);
    }

    #[test]
    fn the_line_says_one_thing_at_a_time() {
        let has = Has { links: 9, broken: 1, stuck: 2, ..Default::default() };
        assert!(Has { gaps: 1, ..has }.advice().starts_with("1 place could be linked"));
        assert_eq!(has.advice(), "1 link goes through something: Repair leads the way round.");
        assert_eq!(Has { broken: 0, ..has }.advice(), "Monsters got stuck in 2 places in the last Play: see what is in the way.");
    }

    #[test]
    fn patrols_and_mover_paths_that_are_here_are_said() {
        let has = Has { patrols: 2, movers: 1, ..Default::default() };
        assert_eq!(has.facts(), ["2 patrols and 1 mover path are already here."]);
        assert_eq!(Has { patrols: 0, ..has }.facts(), ["1 mover path is already here."]);
    }

    #[test]
    fn gravity_volumes_are_explained_where_there_are_any() {
        let one = Has { volumes: 1, ..Default::default() };
        assert_eq!(one.facts(), ["1 gravity volume: its arrow points to the floor in it, be that a wall or the ceiling."]);
        let turns = Has { turning: 1, ..one }.facts();
        assert_eq!(turns[1], "A wire can turn it: it needs nodes for each way. Scout makes them.");
        assert!(Has { volumes: 3, turning: 1, ..one }.facts()[1].starts_with("A wire can turn some: those need"));
        let has = Has { links: 4, turned: 3, unturned: 1, ..one };
        assert_eq!(has.advice(), "3 nodes are not on the floor any more, as gravity pulls now: Turn over puts them there.");
        assert!(Has { turned: 0, ..has }.advice().starts_with("1 gravity volume can turn, and only one way has nodes"));
    }
}
