//! The navigation seen in Play started from the editor: N shows or hides it,
//! `[` and `]` step through the meshes, the patrols, the mover paths and all
//! of them, and the console's `nav_show` does the same. What is chosen lasts
//! while Fio runs; the editor's own eyes are not touched. While it is hidden
//! nothing is drawn or worked out.

use std::collections::HashSet;
use std::time::Instant;

use egui::{pos2, vec2, Color32, Rect, Stroke, Ui};
use fio_editor::paths::PathKind;
use fio_nav::{Navigation, P3};
use winit::keyboard::KeyCode;

use crate::nav_bar::NOTE_GROUND;
use crate::nav_draw::{draw_shown, Space};
use crate::nav_ui::{mesh_net, path_net, rgb, Net, On, Shape, MOVER, PATROL};
use crate::{qt, App};

/// How long the screen says what is shown, in seconds.
const SAID: f32 = 2.0;
/// How many nodes each eye looks for walls before in a frame.
const LOOKS: usize = 12;

/// What is shown. A mesh is known by its UUID.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Choice {
    Mesh(String),
    Patrols,
    Movers,
    All,
}

/// A step, as the screen names it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Step {
    pub choice: Choice,
    pub name: String,
    /// All has none.
    pub mark: Option<(Color32, Shape)>,
}

#[derive(Default)]
pub(crate) struct Show {
    pub on: bool,
    pub choice: Option<Choice>,
    /// To be said, and since when it has been on the screen.
    said: Option<Option<Instant>>,
    /// What there is in this Play, once it was asked for.
    here: Option<Here>,
}

struct Here {
    steps: Vec<Step>,
    nets: Vec<Net>,
    /// The openings that meshes' links go through, by mesh.
    portals: Vec<(String, [P3; 4])>,
    /// Nodes behind something, from each player's eye.
    hidden: [HashSet<String>; 2],
    turn: usize,
}

impl Show {
    /// What lasts when another map is opened.
    pub fn kept(self) -> Show {
        Show { on: self.on, choice: self.choice, ..Default::default() }
    }

    /// Play began: what there is may be another.
    pub fn begin(&mut self) {
        self.here = None;
        self.said = None;
    }

    /// A mesh came while the play goes on.
    pub fn more(&mut self) {
        self.here = None;
    }

    /// The place among `steps` of what was shown last, else the first.
    fn at(&self, steps: &[Step]) -> usize {
        steps.iter().position(|s| Some(&s.choice) == self.choice.as_ref()).unwrap_or(0)
    }
}

/// What it goes round, in order: every mesh that has nodes, then the kinds
/// of path there are, then all of them, if that is more than one.
pub(crate) fn steps(doc: &Navigation, patrols: bool, movers: bool) -> Vec<Step> {
    let mesh = |m: &fio_nav::Mesh| Step { choice: Choice::Mesh(m.id.clone()), name: m.name.clone(), mark: Some((rgb(m.colour), Shape::Round)) };
    let mut out: Vec<Step> = doc.meshes.iter().filter(|m| !m.nodes.is_empty()).map(mesh).collect();
    if patrols {
        out.push(Step { choice: Choice::Patrols, name: "Patrols".into(), mark: Some((PATROL, Shape::Diamond)) });
    }
    if movers {
        out.push(Step { choice: Choice::Movers, name: "Mover paths".into(), mark: Some((MOVER, Shape::Square)) });
    }
    if out.len() > 1 {
        out.push(Step { choice: Choice::All, name: "All".into(), mark: None });
    }
    out
}

/// What a press or a command asks for.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Ask {
    On,
    Off,
    Toggle,
    By(isize),
    This(Choice),
}

impl Show {
    /// Do as asked among so many `steps` (there are some).
    fn go(&mut self, ask: Ask, steps: &[Step]) {
        let at = self.at(steps);
        let to = match ask {
            Ask::Off => return self.on = false,
            Ask::Toggle if self.on => return self.on = false,
            // (Hidden, a step only shows what was shown last.)
            Ask::By(by) if self.on => (at as isize + by).rem_euclid(steps.len() as isize) as usize,
            Ask::This(c) => steps.iter().position(|s| s.choice == c).unwrap_or(at),
            _ => at,
        };
        (self.on, self.choice) = (true, Some(steps[to].choice.clone()));
    }
}

fn key_of(k: KeyCode) -> Option<Ask> {
    match k {
        KeyCode::KeyN => Some(Ask::Toggle),
        KeyCode::BracketLeft => Some(Ask::By(-1)),
        KeyCode::BracketRight => Some(Ask::By(1)),
        _ => None,
    }
}

impl App {
    /// N, `[` and `]` in Play: true when it was one of them, and for this.
    /// (The game's own keys went before; the user's `bind` and shortcuts
    /// keep theirs.)
    pub(crate) fn nav_show_key(&mut self, k: KeyCode, repeat: bool) -> bool {
        let Some(ask) = key_of(k).filter(|_| self.mods.is_empty()) else { return false };
        if self.package.is_some() || self.world_paused() || self.gui_play.holds || self.play_hud.state.level_complete.is_some() {
            return false;
        }
        if !self.grabbed && self.egui_ctx.egui_wants_keyboard_input() {
            return false;
        }
        let names = self.press_names(k);
        if self.is_setting_key(k) || self.tools.binds.iter().any(|(k, _)| names.contains(k)) {
            return false;
        }
        if !repeat {
            self.nav_show(ask);
        }
        true
    }

    fn nav_show(&mut self, ask: Ask) {
        self.sim_home();
        self.nav_here();
        let show = &mut self.ui.nav.show;
        let steps = show.here.as_ref().map(|h| h.steps.clone()).unwrap_or_default();
        if steps.is_empty() {
            show.on = false;
            self.play_toast("This map has no navigation to show".into());
            return;
        }
        show.go(ask, &steps);
        show.said = Some(None);
        self.request_redraw();
    }

    /// Read what this Play's map has, once.
    fn nav_here(&mut self) {
        if self.ui.nav.show.here.is_some() {
            return;
        }
        let doc = self.nav_doc();
        let mut paths = fio_editor::paths::paths(&self.ed.world);
        for p in &mut paths {
            if p.users.is_empty() && p.stops.iter().any(|s| self.ui.nav.for_movers.contains(&s.id)) {
                p.kind = PathKind::Mover;
            }
        }
        let has = |kind| paths.iter().any(|p| p.kind == kind);
        let steps = steps(&doc, has(PathKind::Patrol), has(PathKind::Mover));
        let known = fio_nav::scene::portals_of(&self.ed.world);
        let mut portals = Vec::new();
        for m in &doc.meshes {
            for l in m.links.iter().filter_map(|l| fio_nav::scene::portal_link(&known, l)) {
                let both = known.iter().filter(|p| p.id == l.from.0 || p.id == l.to.0);
                portals.extend(both.map(|p| (m.id.clone(), crate::nav_draw::portal_corners(p))));
            }
        }
        let nets = doc.meshes.iter().map(mesh_net).chain(paths.iter().map(path_net)).collect();
        self.ui.nav.show.here = Some(Here { steps, nets, portals, hidden: Default::default(), turn: 0 });
    }

    /// While the World is here: which nodes are behind something.
    pub(crate) fn nav_show_see(&mut self) {
        if !self.ui.nav.show.on || self.package.is_some() {
            return;
        }
        self.nav_here();
        let Some(mut here) = self.ui.nav.show.here.take() else { return };
        // Which ways are busy, as it stands: twice a second or so.
        if here.turn % 30 == 0 {
            if let Some(heat) = self.session.as_ref().and_then(|s| s.nav_heat()) {
                for (mesh, links) in heat.links() {
                    here.nets.get_mut(mesh).into_iter().for_each(|n| n.warm(links));
                }
            }
        }
        let choice = self.ui.nav.show.choice.clone();
        let dots: Vec<(&str, P3)> = shown(&here.nets, choice.as_ref(), None).flat_map(|n| &n.dots).map(|d| (&*d.id, d.pos)).collect();
        let eyes = [Some(self.play_cam.unwrap_or(self.cam)), self.split.shown.as_ref().map(|two| two.cam)];
        for (eye, hidden) in eyes.iter().zip(&mut here.hidden) {
            let Some(cam) = eye else { continue };
            for i in 0..dots.len().min(LOOKS) {
                let (id, p) = dots[(here.turn * LOOKS + i) % dots.len()];
                if self.nav_behind_wall(cam.pos, p) {
                    hidden.insert(id.to_string());
                } else {
                    hidden.remove(id);
                }
            }
        }
        here.turn = here.turn.wrapping_add(1);
        self.ui.nav.show.here = Some(here);
    }

    /// Over the game: what is shown, in each player's view, and for a moment
    /// what that is.
    pub(crate) fn nav_show_view(&mut self, ui: &Ui, one: Rect, two: Option<Rect>) {
        let show = &self.ui.nav.show;
        let Some(here) = show.here.as_ref().filter(|_| self.package.is_none()) else { return };
        if show.on {
            // (What is being recorded is drawn as it grows, over this.)
            let recorded = self.ui.nav.play.as_ref().and_then(|p| p.recorded_mesh());
            let eyes = [self.play_cam.map(|c| (c, one)), two.and_then(|r| Some((self.split.shown.as_ref()?.cam, r)))];
            for ((cam, view), hidden) in eyes.into_iter().zip(&here.hidden).filter_map(|(e, h)| Some((e?, h))) {
                let space = Space::Deep { cam: crate::view3d_tools::camera(&cam, view), rect: view };
                let p = ui.painter_at(view);
                let nets: Vec<&Net> = shown(&here.nets, show.choice.as_ref(), recorded).collect();
                let portals = here.portals.iter().filter(|(m, _)| nets.iter().any(|n| matches!(&n.on, On::Mesh(id) if id == m))).map(|(_, c)| c);
                draw_shown(&p, space, &nets, hidden, portals);
            }
        }
        if let Some(since @ None) = &mut self.ui.nav.show.said {
            *since = Some(Instant::now());
        }
        let show = &self.ui.nav.show;
        let Some(here) = &show.here else { return };
        let Some(left) = show.said.flatten().map(|t| SAID - t.elapsed().as_secs_f32()).filter(|t| *t > 0.0) else { return };
        ui.ctx().request_repaint_after_secs(left);
        let at = show.at(&here.steps);
        let step = &here.steps[at];
        let (name, of) = if show.on { (&*step.name, format!("{} of {}", at + 1, here.steps.len())) } else { ("Navigation is off", String::new()) };
        let p = ui.painter_at(one);
        let name = p.layout_no_wrap(name.into(), qt::bold(ui), Color32::WHITE);
        let of = p.layout_no_wrap(of, qt::font(ui), crate::nav_bar::DIM);
        let mark = step.mark.filter(|_| show.on);
        let lead = if mark.is_some() { 24.0 } else { 0.0 };
        let size = vec2(24.0 + lead + name.size().x + if show.on { 12.0 + of.size().x } else { 0.0 }, 34.0);
        // (Under the recorder's bar.)
        let r = Rect::from_min_size(pos2(one.center().x - size.x * 0.5, one.min.y + 66.0), size);
        p.rect(r, 4.0, NOTE_GROUND, Stroke::new(1.5, mark.map_or(crate::nav_bar::EDGE, |m| m.0)), egui::StrokeKind::Inside);
        let mut x = r.min.x + 12.0;
        if let Some((c, shape)) = mark {
            crate::nav_panel::sign(&p, pos2(x + 7.0, r.center().y), shape, c);
        }
        x += lead;
        let wide = name.size().x;
        p.galley(pos2(x, r.center().y - name.size().y * 0.5), name, Color32::WHITE);
        p.galley(pos2(x + wide + 12.0, r.center().y - of.size().y * 0.5), of, Color32::WHITE);
    }

    /// The console's `nav_show`.
    pub(crate) fn cmd_nav_show(&mut self, words: &str) {
        if !self.playing() || self.package.is_some() {
            self.ui.console.log("Error", "nav_show: only in Play started from the editor".to_string());
            return;
        }
        self.sim_home();
        self.nav_here();
        let words = words.trim().to_lowercase();
        let steps = self.ui.nav.show.here.as_ref().map(|h| h.steps.clone()).unwrap_or_default();
        let ask = match &*words {
            "" | "toggle" => Some(Ask::Toggle),
            "on" | "1" => Some(Ask::On),
            "off" | "0" => Some(Ask::Off),
            "next" => Some(Ask::By(1)),
            "prev" | "previous" => Some(Ask::By(-1)),
            // (A map with one kind has no All: what there is, is all.)
            "all" if steps.len() == 1 => Some(Ask::This(steps[0].choice.clone())),
            "movers" => steps.iter().find(|s| s.choice == Choice::Movers).map(|s| Ask::This(s.choice.clone())),
            name => steps.iter().find(|s| s.name.to_lowercase() == name || matches!(&s.choice, Choice::Mesh(id) if id == name)).map(|s| Ask::This(s.choice.clone())),
        };
        let Some(ask) = ask else {
            let names: Vec<&str> = steps.iter().map(|s| &*s.name).collect();
            let there = if names.is_empty() { "This map has no navigation to show".into() } else { format!("There are: {}", names.join(", ")) };
            self.ui.console.log("Error", format!("nav_show: nothing here is called '{words}'. {there}"));
            return;
        };
        self.nav_show(ask);
        let show = &self.ui.nav.show;
        if let Some(step) = steps.get(show.at(&steps)) {
            let line = if show.on { format!("Showing {}", step.name) } else { "Navigation is hidden".into() };
            self.ui.console.log("Navigation", line);
        }
    }
}

/// The nets of a choice, but for the mesh `not`.
fn shown<'a>(nets: &'a [Net], choice: Option<&'a Choice>, not: Option<&'a str>) -> impl Iterator<Item = &'a Net> {
    nets.iter().filter(move |n| match (&n.on, choice) {
        (On::Mesh(id), _) if Some(&**id) == not => false,
        (_, Some(Choice::All)) => true,
        (On::Mesh(id), Some(Choice::Mesh(this))) => id == this,
        (On::Path(PathKind::Patrol, _), Some(Choice::Patrols)) | (On::Path(PathKind::Mover, _), Some(Choice::Movers)) => true,
        _ => false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The two meshes there are to start with, the first `with` of them
    /// with a node.
    fn doc(with: usize) -> Navigation {
        let mut doc = Navigation::default();
        for m in doc.meshes.iter_mut().take(with) {
            m.add_node([0.0; 3], &mut fio_format::ids::OsUuids);
        }
        doc
    }

    fn names(steps: &[Step]) -> Vec<&str> {
        steps.iter().map(|s| &*s.name).collect()
    }

    #[test]
    fn it_goes_round_what_there_is() {
        let all = steps(&doc(2), true, true);
        assert_eq!(names(&all), ["Walkers", "Flyers", "Patrols", "Mover paths", "All"]);
        assert_eq!(names(&steps(&doc(1), false, true)), ["Walkers", "Mover paths", "All"]);
        assert_eq!(names(&steps(&doc(0), true, false)), ["Patrols"], "one thing is all there is");
        assert!(steps(&doc(0), false, false).is_empty());

        let mut show = Show::default();
        let mut seen = Vec::new();
        for _ in 0..6 {
            show.go(Ask::By(1), &all);
            seen.push(show.at(&all));
        }
        assert_eq!(seen, [0, 1, 2, 3, 4, 0], "the first press only shows");
        show.go(Ask::By(-1), &all);
        assert_eq!(show.choice, Some(Choice::All), "and back round");
    }

    #[test]
    fn hidden_and_shown_it_is_the_same_one() {
        let all = steps(&doc(2), true, false);
        let mut show = Show::default();
        show.go(Ask::Toggle, &all);
        show.go(Ask::By(1), &all);
        let was = show.choice.clone();
        show.go(Ask::Toggle, &all);
        assert!(!show.on);
        show.go(Ask::By(1), &all);
        assert!(show.on && show.choice == was, "a step while hidden shows it, without stepping");
        // On another map without that mesh: the first it has.
        let mut show = show.kept();
        assert!(show.on);
        let other = steps(&doc(1), false, false);
        show.go(Ask::On, &other);
        assert_eq!(show.at(&other), 0);
    }
}
