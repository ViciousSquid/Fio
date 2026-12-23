//! The map's navigation in Play (Rust only): given to the monsters, switched
//! by wires, and recorded into by whoever plays (`nav_record`).
//!
//! A session has none until [`PlaySession::set_navigation`] gives it one:
//! without, it plays as it always did. What wires switch lasts for the
//! session (and is in its saves); the document itself is never written.

use fio_ai::nav::Switch;
use fio_format::ids::{OsUuids, UuidSource};
use fio_json::Value;
use fio_nav::{Navigation, Recorder, Scene, Step, StuckSpot, Users, P3};
use fio_physics::player::Ground;
use fio_world::{Handle, World};
use std::collections::HashSet;
use std::sync::Arc;

use crate::session::PlaySession;

/// The console's category for its lines.
const CATEGORY: &str = "Navigation";

/// The nodes and links wires can name, and what they asked for since the
/// monsters last looked.
#[derive(Debug, Default)]
pub struct Wires {
    /// UUIDs, and the names of the nodes that have one.
    names: HashSet<String>,
    asked: Vec<(String, Switch)>,
}

impl Wires {
    fn of(nav: &Navigation) -> Wires {
        let nodes = nav.meshes.iter().flat_map(|m| &m.nodes);
        let named = nodes.clone().filter(|n| !n.name.is_empty()).map(|n| n.name.clone());
        let ids = nodes.map(|n| n.id.clone()).chain(nav.meshes.iter().flat_map(|m| &m.links).map(|l| l.id.clone()));
        Wires { names: ids.chain(named).collect(), asked: Vec::new() }
    }

    /// An input for a node or link, by its UUID or name. `None`: it is for
    /// neither; false: neither has that input.
    pub(crate) fn input(&mut self, name: &str, id: &str, input: &str) -> Option<bool> {
        let which = [id, name].into_iter().find(|n| self.names.contains(*n))?;
        let how = Switch::of_input(input);
        self.asked.extend(how.map(|h| (which.to_string(), h)));
        Some(how.is_some())
    }
}

/// The session's navigation besides what the monsters hold.
#[derive(Debug, Default)]
pub(crate) struct NavPlay {
    /// As the map has it.
    doc: Option<Arc<Navigation>>,
    recorder: Option<Recorder>,
    /// How many nodes and links there were when recording began.
    began: (usize, usize),
    /// The map for the recorder, read when it first needs it.
    scene: Option<Box<Scene>>,
    /// The portal the player stepped into this tick.
    portal: String,
    recorded: Option<Arc<Navigation>>,
    patrol: Option<Vec<P3>>,
}

/// What a session leaves the editor when it ends.
#[derive(Clone, Debug, Default)]
pub struct NavResult {
    /// The map's navigation with what was recorded; `None`: nothing was.
    pub recorded: Option<Arc<Navigation>>,
    /// The stops of the patrol that was walked, its feet on the floor.
    pub patrol: Option<Vec<P3>>,
    /// Where monsters got stuck.
    pub stuck: Vec<StuckSpot>,
}

fn size(nav: &Navigation, mesh: &str) -> (usize, usize) {
    nav.mesh(mesh).map_or((0, 0), |m| (m.nodes.len(), m.links.len()))
}

impl PlaySession {
    /// Give this session the map's navigation, before its first tick (and
    /// before a save is restored over it). It need not be saved.
    pub fn set_navigation(&mut self, _world: &World, nav: Option<Arc<Navigation>>) {
        self.gameplay.state.nav = nav.as_deref().filter(|n| !n.is_empty()).map(|n| Box::new(Wires::of(n)));
        self.monsters.ai.set_navigation(nav.clone());
        self.nav.doc = nav;
    }

    /// Record the first player's walk into the mesh with that UUID or name;
    /// `None`: the first one for monsters that walk. Going on into another
    /// mesh keeps what was recorded.
    pub fn nav_record(&mut self, mesh: Option<&str>) -> Result<(), String> {
        let nav = match (&self.nav.recorder, &self.nav.recorded, &self.nav.doc) {
            (Some(r), ..) if !r.patrol => r.nav.clone(),
            (_, Some(n), _) | (_, None, Some(n)) => n.clone(),
            _ => Arc::new(Navigation::default()),
        };
        let found = match mesh.map(str::trim).filter(|m| !m.is_empty()) {
            None => nav.meshes.iter().find(|m| m.used_by == Users::Human).or(nav.meshes.first()).ok_or("There is no mesh to record into")?,
            Some(name) => {
                let named = || nav.meshes.iter().find(|m| m.name.to_lowercase() == name.to_lowercase());
                nav.mesh(name).or_else(named).ok_or_else(|| {
                    let names: Vec<&str> = nav.meshes.iter().map(|m| m.name.as_str()).collect();
                    format!("There is no mesh '{name}'. There are: {}", names.join(", "))
                })?
            }
        };
        let id = found.id.clone();
        self.finish_recording();
        self.nav.began = size(&nav, &id);
        self.nav.recorder = Recorder::new(nav, &id);
        Ok(())
    }

    /// Record the first player's walk as a patrol's stops.
    pub fn nav_record_patrol(&mut self) {
        let default;
        let nav = match &self.nav.doc {
            Some(n) if !n.meshes.is_empty() => n.as_ref(),
            _ => {
                default = Navigation::default();
                &default
            }
        };
        let like = nav.meshes.iter().find(|m| m.used_by == Users::Human).unwrap_or(&nav.meshes[0]);
        let recorder = Recorder::of_patrol(like);
        self.finish_recording();
        self.nav.began = (0, 0);
        self.nav.recorder = Some(recorder);
    }

    pub fn nav_pause(&mut self, paused: bool) {
        if let Some(r) = &mut self.nav.recorder {
            r.pause(paused);
        }
    }

    /// Take the last stretch back; false: there is none.
    pub fn nav_undo(&mut self) -> bool {
        self.nav.recorder.as_mut().is_some_and(Recorder::undo_stretch)
    }

    /// Leave a node where the player stands; false: there is one, or they
    /// are in the air.
    pub fn nav_drop(&mut self) -> bool {
        self.nav.recorder.as_mut().is_some_and(|r| r.drop_node(&mut OsUuids))
    }

    /// Stop recording, and keep what was recorded for
    /// [`PlaySession::take_nav`].
    pub fn nav_finish(&mut self) {
        self.finish_recording();
    }

    pub fn nav_recorder(&self) -> Option<&Recorder> {
        self.nav.recorder.as_ref()
    }

    /// The nodes and links recorded since this recording began.
    pub fn nav_recorded_now(&self) -> (usize, usize) {
        let Some(r) = &self.nav.recorder else { return (0, 0) };
        let now = size(&r.nav, &r.mesh);
        (now.0.saturating_sub(self.nav.began.0), now.1.saturating_sub(self.nav.began.1))
    }

    /// What was recorded and seen, for the editor, as the session ends: a
    /// recording still going on is finished. A second call has nothing.
    pub fn take_nav(&mut self) -> NavResult {
        self.finish_recording();
        NavResult {
            recorded: self.nav.recorded.take(),
            patrol: self.nav.patrol.take(),
            stuck: self.monsters.ai.nav.as_mut().map_or_else(Vec::new, |n| std::mem::take(&mut n.stuck)),
        }
    }

    fn finish_recording(&mut self) {
        let Some(mut r) = self.nav.recorder.take() else { return };
        if r.patrol {
            r.leave_last(&mut OsUuids);
            let trail = r.trail();
            if trail.len() > 1 {
                self.nav.patrol = Some(trail);
            }
            return;
        }
        r.leave_last(&mut OsUuids);
        let before = self.nav.recorded.as_ref().or(self.nav.doc.as_ref());
        let same = match before {
            Some(b) => **b == *r.nav,
            None => r.nav.is_empty(),
        };
        if !same {
            self.nav.recorded = Some(r.nav);
        }
    }

    /// The console's `nav_record`: with no word it begins, or ends what is
    /// going on; `patrol`, `pause`, `resume`, `undo`, `node` and `stop` say
    /// what they do; anything else names the mesh to record into. The lines
    /// to show.
    pub fn nav_console(&mut self, words: &str) -> Vec<String> {
        let words = words.trim();
        let going = self.nav.recorder.is_some();
        let line = match words.to_lowercase().as_str() {
            "help" | "?" => "nav_record [<mesh> | patrol | pause | resume | undo | node | stop]".into(),
            "pause" | "resume" | "undo" | "node" | "stop" if !going => "Nothing is being recorded: nav_record begins".into(),
            "pause" => {
                self.nav_pause(true);
                "Recording is paused: nav_record resume goes on".into()
            }
            "resume" => {
                self.nav_pause(false);
                "Recording goes on from here".into()
            }
            "undo" => if self.nav_undo() { "The last stretch is taken back" } else { "There is nothing to take back" }.into(),
            "node" => if self.nav_drop() { "A node is left here" } else { "No node: there is one here, or you are in the air" }.into(),
            "patrol" => {
                self.nav_record_patrol();
                "Recording a patrol: your walk becomes its stops. nav_record stop ends it".into()
            }
            "" | "stop" if going => {
                let (nodes, links) = self.nav_recorded_now();
                let patrol = self.nav.recorder.as_ref().is_some_and(|r| r.patrol);
                self.nav_finish();
                if patrol {
                    format!("Recording is finished: {nodes} stops")
                } else {
                    format!("Recording is finished: {nodes} nodes and {links} links. The editor has them when Play ends")
                }
            }
            _ => match self.nav_record(Some(words)) {
                Ok(()) => {
                    let name = self.nav.recorder.as_ref().map_or(String::new(), |r| r.recorded().name.clone());
                    format!("Recording into {name}: walk, and nodes are left behind you. nav_record stop ends it")
                }
                Err(e) => e,
            },
        };
        vec![line]
    }

    /// A player went into a portal.
    pub(crate) fn nav_transit(&mut self, world: &World, from: Handle) {
        if self.nav.recorder.is_some() && self.players.acting() == 0 {
            if let Some(r) = world.things.row(from) {
                self.nav.portal = world.things.ids[r].to_string();
            }
        }
    }

    /// The tick of the recording, after the player has moved.
    pub(crate) fn nav_record_tick(&mut self, world: &World) {
        self.nav_record_step(world, &mut OsUuids);
    }

    pub(crate) fn nav_record_step(&mut self, world: &World, ids: &mut dyn UuidSource) {
        let Some(recorder) = &mut self.nav.recorder else { return };
        let portal = std::mem::take(&mut self.nav.portal);
        let Some(p) = self.players.get(0).filter(|p| !p.vitals.dead) else {
            recorder.stop_here();
            return;
        };
        let body = &p.body;
        let mover = match (body.on_ground, body.ground_object) {
            (true, Some(Ground::Brush(h))) => {
                let running = self.gameplay.state.movers.mover_view(h).is_some_and(|m| m.running);
                world.brushes.row(h).filter(|&r| running && !world.brushes.records[r].get("is_door").is_some_and(Value::truthy)).map(|r| world.brushes.ids[r].to_string())
            }
            _ => None,
        };
        let step = Step {
            feet: [body.pos.x as f64, body.pos.y as f64 - body.half.y as f64, body.pos.z as f64],
            // (Flying about with physics off, or swimming, leaves nothing.)
            on_ground: body.on_ground && body.physics_enabled && !body.swimming,
            portal,
            mover: mover.unwrap_or_default(),
        };
        let terrain = self.terrain.clone().map(|t| t as Arc<dyn fio_physics::inputs::Terrain>);
        let scene = self.nav.scene.get_or_insert_with(|| Box::new(Scene::of(world, terrain)));
        recorder.step(&step, Some(scene), ids);
    }

    /// Before the monsters' tick: what wires asked of nodes and links.
    pub(crate) fn nav_before_monsters(&mut self) {
        let Some(wires) = self.gameplay.state.nav.as_mut().filter(|w| !w.asked.is_empty()) else { return };
        let asked = std::mem::take(&mut wires.asked);
        if let Some(nav) = self.monsters.ai.nav.as_mut() {
            nav.switch(&asked);
        }
    }

    /// After it: what it has to say goes to the console.
    pub(crate) fn nav_after_monsters(&mut self) {
        let Some(nav) = self.monsters.ai.nav.as_mut().filter(|n| !n.told.is_empty()) else { return };
        let told = std::mem::take(&mut nav.told);
        if let Some(log) = self.gameplay.state.log.as_mut() {
            log.extend(told.into_iter().map(|line| (CATEGORY.to_string(), line)));
        }
    }

    /// What a save keeps of it; empty: nothing changed, and nobody goes by it.
    pub(crate) fn capture_navigation(&self, world: &World) -> fio_json::Map {
        let mut out = self.monsters.ai.save_navigation(world, self.nav.doc.as_deref());
        let ways = self.monsters.ai.save_ways(world);
        if !ways.is_empty() {
            out.insert("following", Value::Object(ways));
        }
        // What wires asked since the monsters' tick.
        if let Some(wires) = self.gameplay.state.nav.as_ref().filter(|w| !w.asked.is_empty()) {
            let asked = wires.asked.iter().map(|(who, how)| Value::Array(vec![Value::from(who.as_str()), Value::from(how.input())]));
            out.insert("asked", Value::Array(asked.collect()));
        }
        out
    }

    /// Put a save's back. (One made before there was any has none.)
    pub(crate) fn restore_navigation(&mut self, world: &World, saved: Option<&fio_json::Map>) {
        let none = fio_json::Map::new();
        self.monsters.ai.set_navigation(self.nav.doc.clone());
        if let Some(w) = self.gameplay.state.nav.as_mut() {
            w.asked.clear();
        }
        let saved = saved.unwrap_or(&none);
        self.monsters.ai.restore_navigation(world, saved);
        if let Some(ways) = saved.get("following").and_then(Value::as_object) {
            self.monsters.ai.restore_ways(world, ways);
        }
        for asked in saved.get("asked").and_then(Value::as_array).into_iter().flatten() {
            let Some([Value::Str(who), Value::Str(how)]) = asked.as_array().map(|a| &a[..]) else { continue };
            if let Some(w) = self.gameplay.state.nav.as_mut() {
                w.input(who, who, how);
            }
        }
    }
}
