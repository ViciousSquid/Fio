//! Navigation's Scout: a person or a flyer goes over the map by itself, and
//! what it finds becomes nodes and links of a mesh, to be edited like any
//! others (`fio_nav::scout`). It thinks on a thread of its own; the views
//! show it going, faster the longer it takes.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::Arc;

use egui::Color32;
use fio_nav::scout::{starts_of, Left};
use fio_nav::{Foot, Mesh, Scout};

use crate::nav_ui::{count, rgb, On, Tool};
use crate::{qt, App};

/// So many spots are told of at once.
const AT_ONCE: usize = 128;
/// How far back its trail is drawn, in spots.
const TRAIL: usize = 60;
/// The spots a second it is seen to go at first, and how much faster each
/// second. (It has thought of them long before.)
const PACE: f64 = 40.0;
const FASTER: f64 = 1.9;
/// All is known: what is still to be seen of it takes no more than this.
const REST: f64 = 1.0;

enum Heard {
    Been(Vec<Foot>),
    Made(Box<Mesh>, Left),
}

/// A scout on its way.
pub(crate) struct Walk {
    /// The mesh it is for, by its UUID.
    mesh: String,
    pub colour: Color32,
    hear: Receiver<Heard>,
    stop: Arc<AtomicBool>,
    been: Vec<Foot>,
    /// How many of those have been seen.
    shown: f64,
    began: Option<f64>,
    last: f64,
    made: Option<(Box<Mesh>, Left, f64)>,
}

impl Drop for Walk {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Walk {
    pub fn seen(&self) -> &[Foot] {
        &self.been[..(self.shown as usize).min(self.been.len())]
    }

    pub fn trail(&self) -> &[Foot] {
        let all = self.seen();
        &all[all.len().saturating_sub(TRAIL)..]
    }
}

impl App {
    /// What the Scout button does: a menu of who is to go, or Stop.
    pub(crate) fn nav_scout_button(&mut self, resp: egui::Response) {
        #[cfg(test)]
        self.ui.nav.places.insert("scout".into(), resp.rect);
        if self.ui.nav.scout.is_some() {
            if resp.on_hover_text("Stop here, and make nodes and links of what it has found").clicked() {
                self.nav_scout_stop();
            }
            return;
        }
        let mut flies = None;
        egui::Popup::menu(&resp).show(|ui| {
            qt::menu(ui);
            ui.set_width(130.0);
            for (text, kind, say) in [
                ("Human", false, "It walks: round walls, through doors, up steps and lifts, down ledges, by portals, and on walls and ceilings where a gravity volume makes them the floor"),
                ("Flying", true, "It flies, over and round what is in the way"),
            ] {
                let row = ui.button(text).on_hover_text(say);
                #[cfg(test)]
                self.ui.nav.places.insert(format!("scout {text}"), row.rect);
                if row.clicked() {
                    flies = Some(kind);
                }
            }
            qt::menu_strip(ui, qt::MENU_STRIP);
        });
        let say = "Send somebody over the map by themselves: they start where the player does, go everywhere they can get to, and leave nodes and links for you to edit\nFor example: a map of rooms and doors gets a node in each room and a link through each door";
        resp.on_hover_text(say);
        if let Some(flies) = flies {
            self.nav_scout(flies);
        }
    }

    /// Send one over the map, for the mesh edited if that is for its kind,
    /// else for the first that is.
    pub(crate) fn nav_scout(&mut self, flies: bool) {
        if let Some(why) = &self.ui.nav.broken {
            self.ui.status = format!("Navigation is not changed: {why}");
            return;
        }
        let doc = self.nav_doc();
        let edited = match &self.ui.nav.on {
            Some(On::Mesh(id)) => doc.mesh(id).filter(|m| m.flies() == flies),
            _ => None,
        };
        let Some(mesh) = edited.or_else(|| doc.meshes.iter().find(|m| m.flies() == flies)).cloned() else {
            let kind = if flies { "flying monsters" } else { "humans" };
            self.ui.status = format!("Scout: make a mesh for {kind} first (New mesh)");
            return;
        };
        let scene = self.nav_scene();
        let mut starts = starts_of(&self.ed.world, &scene, flies);
        if starts.is_empty() {
            // Where one is looking from.
            let at = self.cam.pos.map(f64::from);
            let up = if flies { 0 } else { scene.pull_at(at) };
            let foot = Foot { at, up };
            starts.extend(if flies { Some(foot) } else { scene.floor_of(foot, 0.0) });
        }
        self.nav_edit_on(On::Mesh(mesh.id.clone()));
        let (say, hear) = std::sync::mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        self.ui.nav.scout = Some(Walk {
            mesh: mesh.id.clone(),
            colour: rgb(mesh.colour),
            hear,
            stop: stop.clone(),
            been: Vec::new(),
            shown: 0.0,
            began: None,
            last: 0.0,
            made: None,
        });
        let nav = &mut self.ui.nav;
        (nav.tool, nav.route, nav.guide, nav.quiet) = (Tool::Select, None, false, true);
        nav.ends.clear();
        nav.picked.clear();
        self.ui.status = format!("Scouting the map for {}", mesh.name);
        std::thread::spawn(move || {
            let mut scout = Scout::new(&scene, &mesh, starts);
            let mut been = Vec::with_capacity(AT_ONCE);
            while !stop.load(Ordering::Relaxed) {
                let next = scout.step();
                been.extend(next.map(|s| s.foot));
                if (next.is_none() || been.len() >= AT_ONCE) && say.send(Heard::Been(std::mem::take(&mut been))).is_err() {
                    return; // nobody listens any more
                }
                if next.is_none() {
                    break;
                }
            }
            let mut mesh = Box::new(mesh);
            let left = scout.leave(&mut mesh, &mut fio_format::ids::OsUuids);
            let _ = say.send(Heard::Made(mesh, left));
        });
    }

    /// Enough: what it found is kept.
    pub(crate) fn nav_scout_stop(&mut self) {
        if let Some(w) = &mut self.ui.nav.scout {
            w.stop.store(true, Ordering::Relaxed);
            w.shown = f64::INFINITY;
        }
    }

    /// The scout goes on, as the views show it; once it is there, its nodes
    /// and links are put into the mesh, as one undo step.
    pub(crate) fn nav_scout_on(&mut self, now: f64, ctx: &egui::Context) {
        let Some(mut w) = self.ui.nav.scout.take() else { return };
        let mut lost = false;
        while w.made.is_none() && !lost {
            match w.hear.try_recv() {
                Ok(Heard::Been(all)) => w.been.extend(all),
                Ok(Heard::Made(mesh, left)) => {
                    let to_see = (w.been.len() as f64 - w.shown).max(0.0);
                    w.made = Some((mesh, left, to_see / REST));
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => lost = true,
            }
        }
        if lost {
            self.ui.status = "Scout: it could not go over this map".into();
            return;
        }
        let began = *w.began.get_or_insert(now);
        let since = if w.last > 0.0 { (now - w.last).clamp(0.0, 0.25) } else { 0.0 };
        let pace = PACE * FASTER.powf((now - began).min(30.0));
        let least = w.made.as_ref().map_or(0.0, |m| m.2);
        w.shown += pace.max(least) * since;
        w.last = now;
        if w.shown < w.been.len() as f64 || w.made.is_none() {
            if w.shown.is_finite() {
                w.shown = w.shown.min(w.been.len() as f64);
            }
            let name = self.nav_doc().mesh(&w.mesh).map_or(String::new(), |m| m.name.clone());
            self.ui.status = format!("Scouting the map for {name}: {}", count(w.seen().len(), "place"));
            self.ui.nav.scout = Some(w);
            ctx.request_repaint();
            return;
        }
        if let Some((mesh, left, _)) = w.made.take() {
            self.nav_scout_made(&mesh, left);
        }
    }

    fn nav_scout_made(&mut self, found: &Mesh, left: Left) {
        // (It may have been edited while the scout was out.)
        let mut added = false;
        self.nav_edit("Scout the map", 0, |nav| {
            let Some(m) = nav.mesh_mut(&found.id) else { return false };
            let had = m.nodes.len() + m.links.len();
            let new = found.nodes.iter().skip(found.nodes.len() - left.nodes);
            m.nodes.extend(new.cloned());
            for l in found.links.iter().skip(found.links.len() - left.links) {
                if m.node(&l.a).is_some() && m.node(&l.b).is_some() && m.link_between(&l.a, &l.b).is_none() {
                    m.links.push(l.clone());
                }
            }
            added = m.nodes.len() + m.links.len() > had;
            // What was made is to be seen.
            m.visible |= added;
            added
        });
        self.read_nets();
        let end = if left.full { ". The map is bigger than a scout can keep in mind: the rest is for Record, or for you" } else { "" };
        self.ui.status = if added {
            let (nodes, links) = (count(left.nodes, "node"), count(left.links, "link"));
            format!("Scout: {nodes} and {links} for {}{end}", found.name)
        } else if found.nodes.is_empty() {
            "Scout: found nowhere to start. Put a Player Start on the floor, or look from over it".into()
        } else {
            format!("Scout: {} has everything it could find already{end}", found.name)
        };
    }
}
