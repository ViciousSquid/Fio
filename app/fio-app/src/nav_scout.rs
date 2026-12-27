//! Navigation's Scout: one who walks or one who flies goes over the map by itself, and
//! what it finds becomes nodes and links of a mesh, to be edited like any
//! others (`fio_nav::scout`). It thinks on a thread of its own; the views
//! show how far it is, faster the longer it takes, and its whole way once it
//! is back (`nav_watch`).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::Arc;

use egui::Color32;
use fio_nav::scout::{starts_of, Left};
use fio_nav::missed::{missed, things_of, Missed};
use fio_format::ids::{OsUuids, UuidSource};
use fio_nav::{scouted, Foot, Kinds, Mesh, Replay, Scout};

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

enum Heard {
    Been(Vec<Foot>),
    Made(Box<Made>),
}

struct Made {
    mesh: Mesh,
    left: Left,
    not: Vec<Missed>,
    /// Its way, to be watched.
    way: Replay,
}

/// A scout on its way.
pub(crate) struct Walk {
    /// The name of the mesh it is for.
    name: String,
    pub colour: Color32,
    pub flies: bool,
    hear: Receiver<Heard>,
    stop: Arc<AtomicBool>,
    been: Vec<Foot>,
    /// How many of those have been seen.
    shown: f64,
    began: Option<f64>,
    last: f64,
    /// One for the flyers goes after it.
    then: bool,
    /// Its way is not to be shown: somebody stopped that of the one before.
    pub unseen: bool,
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
        if self.ui.nav.watch.on() {
            if resp.on_hover_text("Stop showing the way it went. The nodes and links it found stay, and lifts are back where they were").clicked() {
                self.nav_watch_stop();
            }
            return;
        }
        let has = Kinds::of(&self.ed.world);
        let mut who = None;
        egui::Popup::menu(&resp).show(|ui| {
            qt::menu(ui);
            ui.set_width(170.0);
            if has == Kinds::BOTH {
                let row = ui.button("Walkers and Flyers").on_hover_text("One of each, one after the other: this map has monsters of both kinds");
                #[cfg(test)]
                self.ui.nav.places.insert("scout both".into(), row.rect);
                if row.clicked() {
                    who = Some(has);
                }
            }
            for (text, flies, say) in [
                ("Walkers", false, "It walks: round walls and furniture, through doors, up steps, on lifts, down ledges, by portals, and on walls and ceilings where a gravity volume makes them the floor"),
                ("Flyers", true, "It flies, over and round what is in the way"),
            ] {
                let none = !has.has(flies);
                let name = if none { format!("{text} (none here)") } else { text.into() };
                let say = if none { format!("{say}\nThis map has no monsters of this kind: a mesh is made for them all the same, for example for those that you add later") } else { say.into() };
                let row = ui.button(name).on_hover_text(say);
                #[cfg(test)]
                self.ui.nav.places.insert(format!("scout {text}"), row.rect);
                if row.clicked() {
                    who = Some(Kinds { walkers: !flies, flyers: flies });
                }
            }
            ui.separator();
            let mut itself = self.ui.settings.prefs.scout_in_play;
            let row = ui.checkbox(&mut itself, "Scout maps in Play").on_hover_text("Play on a map that has monsters but no mesh for them: a scout goes over it while you play, and the monsters use what it finds as soon as it is done. The mesh stays with the map as a scouted one, to edit later\nFor example: open any old map and press Play. A few seconds later its monsters find their way round the walls");
            #[cfg(test)]
            self.ui.nav.places.insert("scout in play".into(), row.rect);
            if row.changed() {
                if let Err(e) = self.ui.settings.save_scout_in_play(itself) {
                    self.ui.status = format!("The setting is not saved: {e}");
                }
            }
            qt::menu_strip(ui, qt::MENU_STRIP);
        });
        let say = "Send somebody over the map by themselves: they start where the player does, go everywhere they can get to, and leave nodes and links for you to edit\nFor example: a map of rooms and doors gets a node in each room and a link through each door";
        resp.on_hover_text(say);
        if let Some(who) = who {
            self.nav_scout(!who.walkers);
            if let (Kinds::BOTH, Some(w)) = (who, &mut self.ui.nav.scout) {
                w.then = true;
            }
        }
    }

    /// Send one over the map, for the mesh edited if that is for its kind,
    /// else for the first that is, else for a new one.
    pub(crate) fn nav_scout(&mut self, flies: bool) {
        let doc = self.nav_doc();
        let edited = match &self.ui.nav.on {
            Some(On::Mesh(id)) => doc.mesh(id).filter(|m| m.flies() == flies),
            _ => None,
        };
        let first = || doc.meshes.iter().find(|m| m.flies() == flies);
        let mesh = edited.or_else(first).cloned().unwrap_or_else(|| Mesh::for_kind(flies));
        self.nav_watch_stop();
        self.nav_scout_for(mesh);
    }

    /// Send one for a mesh beside those that are somebody's own.
    pub(crate) fn nav_scout_beside(&mut self, flies: bool) {
        let doc = self.nav_doc();
        self.nav_watch_stop();
        self.nav_scout_for(scouted::meant(Some(&doc), flies));
    }

    fn nav_scout_for(&mut self, mut mesh: Mesh) {
        if let Some(why) = &self.ui.nav.broken {
            self.ui.status = format!("Navigation is not changed: {why}");
            return;
        }
        let doc = self.nav_doc();
        let flies = mesh.flies();
        // Only a scout has made what is in it: it is made anew.
        let anew = mesh.scouted || mesh.nodes.is_empty();
        if anew {
            mesh.nodes.clear();
            mesh.links.clear();
            mesh.scouted = true;
        }
        let scene = self.nav_scene();
        let mut starts = starts_of(&self.ed.world, &scene, flies);
        if starts.is_empty() {
            // Where one is looking from.
            let at = self.cam.pos.map(f64::from);
            let up = if flies { 0 } else { scene.pull_at(at) };
            let foot = Foot { at, up };
            starts.extend(if flies { Some(foot) } else { scene.floor_of(foot, 0.0) });
        }
        if doc.mesh(&mesh.id).is_some() {
            self.nav_edit_on(On::Mesh(mesh.id.clone()));
        }
        let (say, hear) = std::sync::mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        self.ui.nav.scout = Some(Walk {
            name: mesh.name.clone(),
            colour: rgb(mesh.colour),
            flies,
            hear,
            stop: stop.clone(),
            been: Vec::new(),
            shown: 0.0,
            began: None,
            last: 0.0,
            then: false,
            unseen: false,
        });
        let nav = &mut self.ui.nav;
        (nav.tool, nav.route, nav.guide, nav.quiet) = (Tool::Select, None, false, true);
        nav.ends.clear();
        nav.picked.clear();
        self.ui.status = format!("Scouting the map for {}", mesh.name);
        let things = things_of(&self.ed.world);
        std::thread::spawn(move || {
            let mut all = Vec::new();
            let start = starts.first().copied();
            let mut scout = Scout::new(&scene, &mesh, starts);
            let mut been = Vec::with_capacity(AT_ONCE);
            while !stop.load(Ordering::Relaxed) {
                let next = scout.step();
                been.extend(next.map(|s| s.foot));
                all.extend(next.map(|s| s.foot));
                if (next.is_none() || been.len() >= AT_ONCE) && say.send(Heard::Been(std::mem::take(&mut been))).is_err() {
                    return; // nobody listens any more
                }
                if next.is_none() {
                    break;
                }
            }
            let mut mesh = mesh;
            let mut ids: Box<dyn UuidSource> = Box::new(OsUuids);
            if anew {
                mesh.stamp = scouted::stamp(&scene);
                ids = Box::new(scouted::Named::of(&mesh.id, &mesh.stamp));
            }
            let left = scout.leave(&mut mesh, &mut *ids);
            // (One that was called back says nothing of what it missed.)
            let whole = !stop.load(Ordering::Relaxed) && !left.full;
            let not = if whole { missed(&things, &scene, &mesh, &all) } else { Vec::new() };
            let seen = !stop.load(Ordering::Relaxed);
            let way = if seen { Replay::of(&scene, &mesh, start) } else { Replay::default() };
            let _ = say.send(Heard::Made(Box::new(Made { mesh, left, not, way })));
        });
    }

    /// Enough: what it found is kept.
    pub(crate) fn nav_scout_stop(&mut self) {
        if let Some(w) = &mut self.ui.nav.scout {
            w.stop.store(true, Ordering::Relaxed);
            (w.then, w.unseen) = (false, true);
        }
        self.nav_watch_stop();
    }

    /// The scout goes on, as the views show it; as soon as it is back, its
    /// nodes and links are put into the mesh, as one undo step.
    pub(crate) fn nav_scout_on(&mut self, now: f64, ctx: &egui::Context) {
        let Some(mut w) = self.ui.nav.scout.take() else { return };
        let made = loop {
            match w.hear.try_recv() {
                Ok(Heard::Been(all)) => w.been.extend(all),
                Ok(Heard::Made(made)) => break made,
                Err(TryRecvError::Empty) => return self.nav_scout_seen(w, now, ctx),
                Err(TryRecvError::Disconnected) => {
                    self.ui.status = "Scout: it could not go over this map".into();
                    return;
                }
            }
        };
        let Made { mesh, left, not, way } = *made;
        self.nav_scout_made(&mesh, left);
        let matter = not.iter().filter(|m| m.matters).count();
        if matter > 0 && !mesh.nodes.is_empty() {
            self.ui.status += &format!(". {} not reached: see Suggestions", if matter == 1 { "1 floor was".into() } else { format!("{matter} floors were") });
        }
        self.nav_missed(&mesh.id, not);
        self.nav_watch(w.colour, w.flies, if w.unseen { Replay::default() } else { way });
        if w.then {
            let said = std::mem::take(&mut self.ui.status);
            let watch = std::mem::take(&mut self.ui.nav.watch);
            self.nav_scout(true);
            self.ui.nav.watch = watch;
            if let Some(next) = &mut self.ui.nav.scout {
                next.unseen = w.unseen;
            }
            self.ui.console.log("Navigation", said);
        }
    }

    /// It is not back yet: how far it is, as the views show it.
    fn nav_scout_seen(&mut self, mut w: Walk, now: f64, ctx: &egui::Context) {
        let began = *w.began.get_or_insert(now);
        let since = if w.last > 0.0 { (now - w.last).clamp(0.0, 0.25) } else { 0.0 };
        let pace = PACE * FASTER.powf((now - began).min(30.0));
        w.shown = (w.shown + pace * since).min(w.been.len() as f64);
        w.last = now;
        self.ui.status = format!("Scouting the map for {}: {}", w.name, count(w.seen().len(), "place"));
        self.ui.nav.scout = Some(w);
        ctx.request_repaint();
    }

    /// What a scout for that mesh did not get to, until the next one is out.
    pub(crate) fn nav_missed(&mut self, mesh: &str, not: Vec<Missed>) {
        let nav = &mut self.ui.nav;
        nav.missed.retain(|m| m.0 != mesh);
        nav.missed.push((mesh.into(), Arc::new(not)));
        nav.advise_anew();
    }

    fn nav_scout_made(&mut self, found: &Mesh, left: Left) {
        // (It may have been edited while the scout was out.)
        let mut added = false;
        self.nav_edit_by("Scout the map", 0, false, |nav| {
            if found.scouted && left.nodes > 0 {
                let same = nav.mesh(&found.id).is_some_and(|m| m.nodes == found.nodes && m.links.len() == found.links.len());
                if same || scouted::put(nav, found.clone()) {
                    added = !same;
                    if let Some(m) = nav.mesh_mut(&found.id) {
                        m.visible |= added;
                    }
                    return added;
                }
            }
            // (One for a kind that had none is new with what it found.)
            if nav.mesh(&found.id).is_none() && left.nodes > 0 {
                nav.meshes.push(Mesh { nodes: Vec::new(), links: Vec::new(), ..found.clone() });
            }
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
        if added {
            self.nav_edit_on(On::Mesh(found.id.clone()));
        }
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
