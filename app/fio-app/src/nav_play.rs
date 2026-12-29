//! Recording navigation in Play: the bar over the game, the nodes left
//! behind on the floor, the small map, the keys and the console command, and
//! what comes back to the map when Play stops.

use std::sync::Arc;
use std::time::Instant;

use egui::{pos2, vec2, Color32, Rect, Sense, Stroke, Ui};
use fio_editor::paths::{PathEdit, PathKind};
use fio_nav::{Navigation, P3};
use fio_sim::PlaySession;
use winit::keyboard::KeyCode;

use crate::nav_bar::{Along, Button, Icon, BUTTON, DIM, EDGE, NOTE_GROUND, ON, RED};
use crate::nav_draw::Space;
use crate::nav_ui::{count, mesh_net, rgb, Line, Net, On, Record, Shape, OFFER, PATROL};
use crate::{qt, App};

/// How long the last thing told stays up, in seconds.
const TOLD: f32 = 4.0;
/// Nodes farther than this are only on the small map.
const NEAR: f64 = 1600.0;
/// The small map: its size on screen, and the units it shows across.
const MAP: f32 = 300.0;
const MAP_UNITS: f64 = 1500.0;

/// The recording as the last frame's hand-off left it: Play's World and
/// session may be on their own thread while this is drawn.
pub(crate) struct Shown {
    nav: Arc<Navigation>,
    mesh: String,
    pub patrol: bool,
    pub paused: bool,
    told: Option<(fio_nav::record::Told, Instant)>,
    /// What stands on the map, as it was when recording began.
    solids: Vec<(P3, P3)>,
    /// Nodes behind something, from where the player is.
    hidden: std::collections::HashSet<String>,
    feet: P3,
    heading: f64,
}

impl Shown {
    /// The mesh that is recorded, if one is.
    pub fn recorded_mesh(&self) -> Option<&str> {
        (!self.patrol).then_some(&*self.mesh)
    }

    fn net(&self) -> Option<Net> {
        let mut net = mesh_net(self.nav.mesh(&self.mesh)?);
        if self.patrol {
            (net.shape, net.colour, net.on) = (Shape::Diamond, PATROL, On::Path(PathKind::Patrol, String::new()));
            net.lines = (1..net.dots.len()).map(|b| Line { id: net.dots[b - 1].id.clone(), a: b - 1, b, one_way: true, kind: fio_nav::LinkKind::Walk, on: true, heat: None }).collect();
        }
        Some(net)
    }
}

impl App {
    /// Record: into Play if it is not on, and recording there.
    pub(crate) fn nav_record(&mut self, what: Record) {
        if let Some(why) = &self.ui.nav.broken {
            self.ui.status = format!("Navigation is not changed: {why}");
            return;
        }
        self.ui.nav.record_next = Some(what);
        if self.playing() {
            self.nav_begin();
        } else if self.nothing_open() {
            self.play_or_open();
        } else {
            // (The way is recorded in this map, not in a match's.)
            self.play_alone();
        }
    }

    /// Play has begun: the map's navigation goes with it.
    pub(crate) fn nav_to_play(&mut self) {
        self.ui.nav.play = None;
        self.ui.nav.show.begin();
        let mut nav = self.nav_scouted_before(self.ed.navigation.clone());
        // (Been here before since Fio started: it goes on with that heat.)
        if let Some((nav, had)) = nav.as_mut().zip(self.nav_map_key().and_then(|p| self.ui.nav.heat.get(&p))) {
            Arc::make_mut(nav).take_heat(had);
        }
        if let Some(s) = self.session.as_mut() {
            s.set_navigation(&self.ed.world, nav);
        }
        self.nav_begin();
        self.nav_itself_see();
    }

    fn nav_begin(&mut self) {
        let Some(what) = self.ui.nav.record_next.take() else { return };
        self.sim_home();
        let Some(s) = self.session.as_mut() else { return };
        let went = match &what {
            Record::Mesh(id) => s.nav_record(Some(id)),
            Record::Patrol => {
                s.nav_record_patrol();
                Ok(())
            }
        };
        if let Err(e) = went {
            self.ui.console.toast(fio_app::console::ToastLevel::Error, e.as_str(), None);
        }
        // (Its keys are its own from this moment.)
        self.nav_see();
    }

    /// Before the session goes to its own thread: what recording shows.
    pub(crate) fn nav_see(&mut self) {
        let Some(r) = self.session.as_ref().and_then(PlaySession::nav_recorder) else {
            self.ui.nav.play = None;
            return;
        };
        let old = self.ui.nav.play.take();
        let told = match (&r.told, old.as_ref().and_then(|o| o.told.clone())) {
            (Some(t), Some((was, since))) if was.serial == t.serial => Some((t.clone(), since)),
            (Some(t), _) => Some((t.clone(), Instant::now())),
            (None, _) => None,
        };
        let w = &self.ed.world;
        let (solids, mut hidden) = old.map_or_else(
            || {
                let scene = fio_nav::Scene::of(w, None);
                let all = (0..w.brushes.len()).filter_map(|r| scene.solid(&w.brushes.ids[r]).map(|s| (s.lo, s.hi)));
                (all.collect(), Default::default())
            },
            |o| (o.solids, o.hidden),
        );
        let (nav, mesh, patrol, paused) = (r.nav.clone(), r.mesh.clone(), r.patrol, r.paused);
        let body = &self.session.as_ref().unwrap().players.body;
        let feet = [body.pos.x, body.pos.y - body.half.y, body.pos.z].map(f64::from);
        let cam = self.play_cam.unwrap_or(self.cam);
        // A few of the nodes near by each frame: which are behind a wall.
        let near: Vec<(String, P3)> = nav.mesh(&mesh).into_iter().flat_map(|m| &m.nodes).filter(|n| fio_nav::distance(n.pos, feet) < NEAR).map(|n| (n.id.clone(), n.pos)).collect();
        let turn = self.session.as_ref().unwrap().ticks as usize;
        for i in 0..near.len().min(12) {
            let (id, p) = &near[(turn * 12 + i) % near.len()];
            if self.nav_behind_wall(cam.pos, *p) {
                hidden.insert(id.clone());
            } else {
                hidden.remove(id);
            }
        }
        let f = cam.forward();
        let heading = f64::from(f[2]).atan2(f64::from(f[0]));
        self.ui.nav.play = Some(Shown { nav, mesh, patrol, paused, told, solids, hidden, feet, heading });
    }

    /// Whether a node at `p` is behind something from `eye`.
    pub(crate) fn nav_behind_wall(&mut self, eye: [f32; 3], p: P3) -> bool {
        let eye = fio_math::DVec3::from_array(eye.map(f64::from));
        let to = fio_math::DVec3::new(p[0], p[1] + 4.0, p[2]) - eye;
        let far = to.length().max(1e-6);
        self.surface_at(eye, to / far).is_some_and(|(p, _)| (p - eye).length() < far - 10.0)
    }

    /// F9, F10 and F11 while recording: whether it was one of them.
    pub(crate) fn nav_play_key(&mut self, k: KeyCode, repeat: bool) -> bool {
        let does = match k {
            KeyCode::F9 => Does::Pause,
            KeyCode::F10 => Does::Undo,
            KeyCode::F11 => Does::Drop,
            _ => return false,
        };
        if self.ui.nav.play.is_none() {
            return false;
        }
        if !repeat {
            self.nav_play_do(does);
        }
        true
    }

    fn nav_play_do(&mut self, does: Does) {
        self.sim_home();
        let Some(s) = self.session.as_mut() else { return };
        let paused = s.nav_recorder().is_some_and(|r| r.paused);
        match does {
            Does::Pause => s.nav_pause(!paused),
            Does::Undo => {
                s.nav_undo();
            }
            Does::Drop => {
                s.nav_drop();
            }
            Does::Finish => s.nav_finish(),
        }
        self.nav_see();
        self.request_redraw();
    }

    /// The console's `nav_record`.
    pub(crate) fn cmd_nav_record(&mut self, words: &str) {
        self.sim_home();
        if let Some(s) = self.session.as_mut() {
            for line in s.nav_console(words) {
                self.ui.console.log("Navigation", line);
            }
            self.nav_see();
            return;
        }
        let words = words.trim().to_lowercase();
        let doc = self.nav_doc();
        let what = match &*words {
            "patrol" => Some(Record::Patrol),
            "" => doc.meshes.first().map(|m| Record::Mesh(m.id.clone())),
            name => doc.meshes.iter().find(|m| m.name.to_lowercase() == name || m.id == name).map(|m| Record::Mesh(m.id.clone())),
        };
        match what {
            Some(what) => self.nav_record(what),
            None => {
                let names: Vec<&str> = doc.meshes.iter().map(|m| &*m.name).collect();
                self.ui.console.log("Error", format!("There is no mesh '{words}'. There are: {}", names.join(", ")));
            }
        }
    }

    /// Play is over and the map is as authored: what was recorded goes into
    /// it, as an edit.
    pub(crate) fn nav_from_play(&mut self, had: fio_sim::nav::NavResult) {
        self.ui.nav.play = None;
        let moved = !had.stuck.is_empty();
        if moved || !self.ui.nav.stuck.is_empty() {
            self.nav_stuck_in(had.stuck.clone());
            self.ui.nav.stuck = had.stuck;
            self.ui.nav.advise_anew();
        }
        if let Some(nav) = had.recorded {
            let before = self.nav_doc();
            let nodes = |n: &Navigation| n.meshes.iter().map(|m| m.nodes.len()).sum::<usize>();
            let more = nodes(&nav).saturating_sub(nodes(&before));
            if self.nav_edit("Record navigation", 0, |to| {
                *to = (*nav).clone();
                true
            }) {
                self.ui.status = format!("Recorded {}", count(more, "node"));
            }
        }
        if let Some(heat) = had.heat {
            // Not an undo step: nobody made it. It is saved with the map.
            let mut nav = (*self.nav_doc()).clone();
            if self.package.is_none() && self.ui.nav.broken.is_none() && nav.take_heat(&heat) {
                self.ed.navigation = Some(Arc::new(nav));
            }
            self.nav_warmed(heat);
        }
        if let Some(walk) = had.patrol {
            let stops: Vec<P3> = walk.iter().map(|p| [p[0], p[1] + crate::nav_ui::STOP_UP, p[2]]).collect();
            // Back where it began, it goes round.
            let back = stops.len() > 3 && fio_nav::distance(stops[0], stops[stops.len() - 1]) < 160.0;
            let users = self.nav_takers(PathKind::Patrol);
            let n = stops.len();
            if let Some(first) = self.path_edit(PathEdit::New { stops, back, users }).first() {
                self.nav_edit_on(On::Path(PathKind::Patrol, first.clone()));
                self.ui.status = format!("Recorded a patrol of {}", count(n, "stop"));
            }
        }
    }

    /// Where monsters got stuck in the open map, for when it is edited.
    pub(crate) fn nav_stuck_in(&mut self, stuck: Vec<fio_nav::StuckSpot>) {
        if let Some(place) = self.nav_map_key() {
            let all = &mut self.ui.nav.stuck_in;
            match stuck.is_empty() {
                true => drop(all.remove(&place)),
                false => drop(all.insert(place, stuck)),
            }
        }
    }

    /// How warm the open map's ways are after a play, for the next.
    pub(crate) fn nav_warmed(&mut self, heat: Arc<Navigation>) {
        if let Some(place) = self.nav_map_key() {
            let heat = crate::persistence::warmer(self.ui.nav.heat.get(&place), heat);
            self.ui.nav.heat.insert(place, heat);
        }
    }

    /// The recording over the game.
    pub(crate) fn nav_play_view(&mut self, ui: &mut Ui, view: Rect) {
        let Some(shown) = self.ui.nav.play.take() else { return };
        ui.ctx().request_repaint();
        if let (Some(net), Some(cam)) = (shown.net(), self.play_cam) {
            let space = Space::Deep { cam: crate::view3d_tools::camera(&cam, view), rect: view };
            let mut near = net.clone();
            near.lines.retain(|l| [l.a, l.b].iter().any(|&i| fio_nav::distance(net.dots[i].pos, shown.feet) < NEAR));
            let told = shown.told.as_ref().filter(|t| t.1.elapsed().as_secs_f32() < TOLD).map(|t| &t.0);
            crate::nav_draw::draw_recorded(&ui.painter_at(view), space, &near, &shown.hidden, told);
            if let Some(t) = told {
                nav_said(ui, view, space, &net, t);
            }
            small_map(ui, view, &shown, &net);
        }
        let does = self.nav_play_bar(ui, view, &shown);
        self.ui.nav.play = Some(shown);
        if let Some(does) = does {
            self.nav_play_do(does);
        }
    }

    fn nav_play_bar(&mut self, ui: &Ui, view: Rect, shown: &Shown) -> Option<Does> {
        let Some(m) = shown.nav.mesh(&shown.mesh) else { return Some(Does::Finish) };
        let (c, name, one) = if shown.patrol { (PATROL, "Patrol", "stop") } else { (rgb(m.colour), &*m.name, "node") };
        let has = count(m.nodes.len(), one);
        let plain = |text| Button { text, ..Default::default() };
        let rec = Button { icon: Some(Icon::Record), fill: if shown.paused { BUTTON } else { RED }, ink: Color32::WHITE, ..plain(if shown.paused { "Paused" } else { "Recording" }) };
        let into = Button { swatch: Some(c), shape: if shown.patrol { Shape::Diamond } else { Shape::Round }, key: &has, fill: Color32::TRANSPARENT, ..plain(name) };
        let small = view.width() < 720.0;
        let word = |t: &'static str, s: &'static str| if small { s } else { t };
        let does = [
            (Does::Pause, Button { key: "F9", ..plain(if shown.paused { "Resume" } else { "Pause" }) }),
            (Does::Undo, Button { key: "F10", ..plain(word("Undo stretch", "Undo")) }),
            (Does::Drop, Button { key: "F11", ..plain(if shown.patrol { word("Drop stop", "Drop") } else { word("Drop node", "Drop") }) }),
        ];
        let done = Button { fill: ON, ink: Color32::WHITE, ..plain("Finish") };
        let words: f32 = [&rec, &into, &done].into_iter().chain(does.iter().map(|d| &d.1)).map(|b| b.wide(ui) + 6.0).sum::<f32>() + 24.0;
        let w = words.max(700.0).min((view.width() - 16.0).max(words.min(view.width())));
        let r = Rect::from_min_size(pos2(view.center().x - w * 0.5, view.min.y + 13.0), vec2(w, 44.0));
        ui.interact(r, ui.scope_id().with("nav-recording"), Sense::click_and_drag());
        ui.painter().rect(r, 4.0, NOTE_GROUND, Stroke::new(1.0, EDGE), egui::StrokeKind::Inside);
        let id = |what: &str| ui.scope_id().with(("nav-recording", what));
        let mut row = Along { x: r.min.x + 8.0, y: r.center().y };
        row.put(ui, rec, id("rec"));
        row.x -= 6.0;
        row.put(ui, into, id("into"));
        row.x -= 4.0;
        row.line(ui);
        let mut hit = None;
        for (d, b) in does {
            if row.put(ui, b, id(&format!("{d:?}"))).clicked() {
                hit = Some(d);
            }
        }
        let wide = done.wide(ui);
        let at = Rect::from_min_size(pos2(r.max.x - 8.0 - wide, r.center().y - 14.0), vec2(wide, 28.0));
        if done.show(ui, at, id("finish")).clicked() {
            hit = Some(Does::Finish);
        }
        hit
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Does {
    Pause,
    Undo,
    Drop,
    Finish,
}

/// The last thing told, by what it is about.
fn nav_said(ui: &Ui, view: Rect, space: Space, net: &Net, told: &fio_nav::record::Told) {
    let at = told.nodes.iter().rev().filter_map(|id| space.at(net.dot(id)?.pos)).find(|p| view.shrink(40.0).contains(*p));
    let at = at.unwrap_or(pos2(view.center().x, view.max.y - 130.0));
    let p = ui.painter();
    let g = p.layout_no_wrap(told.text.clone(), qt::font(ui), qt::p().text);
    let size = g.size() + vec2(22.0, 17.0);
    let min = pos2((at.x - size.x * 0.5).clamp(view.min.x + 8.0, (view.max.x - size.x - 8.0).max(view.min.x + 8.0)), (at.y + 28.0).min(view.max.y - size.y - 8.0));
    p.rect(Rect::from_min_size(min, size), 4.0, NOTE_GROUND, Stroke::new(1.5, OFFER), egui::StrokeKind::Inside);
    p.galley(min + vec2(11.0, 8.5), g, Color32::WHITE);
}

/// The floor about the player from above, with what is recorded.
fn small_map(ui: &Ui, view: Rect, shown: &Shown, net: &Net) {
    let side = MAP.min(view.width() * 0.3).min(view.height() * 0.4);
    let r = Rect::from_min_size(view.max - vec2(side + 20.0, side + 16.0), vec2(side, side));
    let p = ui.painter_at(r);
    p.rect_filled(r, 0.0, Color32::from_rgba_unmultiplied(0x1A, 0x1F, 0x29, 235));
    let k = f64::from(side) / MAP_UNITS;
    let at = |q: P3| r.center() + vec2(((q[0] - shown.feet[0]) * k) as f32, ((q[2] - shown.feet[2]) * k) as f32);
    // What stands where the player does: walls and furniture, not floors.
    for (lo, hi) in shown.solids.iter().filter(|(lo, hi)| lo[1] < shown.feet[1] + 60.0 && hi[1] > shown.feet[1] + 20.0) {
        let b = Rect::from_two_pos(at(*lo), at(*hi));
        if r.intersects(b) {
            p.rect(b, 0.0, Color32::from_rgb(0x2C, 0x34, 0x43), Stroke::new(1.0, Color32::from_rgb(0xB0, 0x50, 0x4C)), egui::StrokeKind::Middle);
        }
    }
    for l in &net.lines {
        p.line_segment([at(net.dots[l.a].pos), at(net.dots[l.b].pos)], Stroke::new(2.0, net.colour));
    }
    for d in &net.dots {
        p.circle(at(d.pos), 4.0, net.colour, Stroke::new(1.5, Color32::from_rgb(0x0B, 0x0E, 0x13)));
    }
    // The player, pointing where they look.
    let d = vec2(shown.heading.cos() as f32, shown.heading.sin() as f32);
    let c = r.center();
    p.add(egui::Shape::convex_polygon(vec![c + d * 9.0, c - d * 6.0 + d.rot90() * 6.0, c - d * 6.0 - d.rot90() * 6.0], Color32::WHITE, Stroke::new(1.0, DIM)));
    p.rect_stroke(r, 0.0, Stroke::new(1.0, EDGE), egui::StrokeKind::Inside);
}
