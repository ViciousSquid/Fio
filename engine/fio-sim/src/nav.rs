//! The map's navigation in Play (Rust only): given to the monsters, switched
//! by wires, and recorded into by whoever plays (`nav_record`).
//!
//! A session has none until [`PlaySession::set_navigation`] gives it one:
//! without, it plays as it always did. What wires switch lasts for the
//! session (and is in its saves); the document itself is never written.

use fio_ai::nav::Switch;
use fio_format::ids::{OsUuids, UuidSource};
use fio_json::Value;
use fio_nav::scouted::{self, Order, Places};
use fio_nav::turn;
use fio_nav::{Foot, Heat, Kinds, LinkKind, Mesh, Navigation, Recorder, Scene, Step, StuckSpot, Users, P3};
use fio_physics::player::Ground;
use fio_world::{Handle, World};
use std::collections::{BTreeMap, HashMap, HashSet};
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
    /// Of the meshes that learn; none, if none does.
    pub(crate) heat: Option<Heat>,
}

/// Whoever warms a mesh by walking over it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Walker {
    Player(usize),
    Monster(Handle),
}

/// The monsters' ticks between two looks at where everyone is, and between
/// two at which those who strayed from the mesh are looked for on it.
const HEAT_EVERY: u64 = 4;
const HEAT_ANEW: u64 = 32;
/// A save's word for a player, with their place.
const PLAYER: &str = "!player";

impl Wires {
    fn of(nav: &Navigation) -> Wires {
        let nodes = nav.meshes.iter().flat_map(|m| &m.nodes);
        let named = nodes.clone().filter(|n| !n.name.is_empty()).map(|n| n.name.clone());
        let ids = nodes.map(|n| n.id.clone()).chain(nav.meshes.iter().flat_map(|m| &m.links).map(|l| l.id.clone()));
        Wires { names: ids.chain(named).collect(), asked: Vec::new(), heat: Heat::of(nav) }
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
    /// Who there is to record for, when it has none.
    kinds: Kinds,
    /// What its movers do, as Play began.
    services: Arc<BTreeMap<String, Arc<fio_nav::movers::Service>>>,
    recorder: Option<Recorder>,
    /// How many nodes and links there were when recording began.
    began: (usize, usize),
    /// The map for the recorder, read when it first needs it.
    scene: Option<Arc<Scene>>,
    /// The portal the player stepped into this tick.
    portal: String,
    recorded: Option<Arc<Navigation>>,
    patrol: Option<Vec<P3>>,
    /// The mesh and the node everyone was last at, for the heat.
    last_at: HashMap<Walker, (usize, u32)>,
    turn: u64,
    /// The meshes it got while it went on: a save has them.
    given: Vec<Mesh>,
    /// The kinds of monster a mesh was looked for, for this play; when that
    /// was, and what was in the world then.
    asked: Option<Kinds>,
    looked: Option<(u64, u64)>,
}

/// The ticks between two looks whether monsters have come of a kind that has
/// no mesh.
const LACK_EVERY: u64 = 60;

/// What a session leaves the editor when it ends.
#[derive(Clone, Debug, Default)]
pub struct NavResult {
    /// The map's navigation with what was recorded; `None`: nothing was.
    pub recorded: Option<Arc<Navigation>>,
    /// The stops of the patrol that was walked, its feet on the floor.
    pub patrol: Option<Vec<P3>>,
    /// Where monsters got stuck.
    pub stuck: Vec<StuckSpot>,
    /// The navigation as it was given with the heat it has now; `None`: no
    /// mesh learns, or none was walked on.
    pub heat: Option<Arc<Navigation>>,
}

fn size(nav: &Navigation, mesh: &str) -> (usize, usize) {
    nav.mesh(mesh).map_or((0, 0), |m| (m.nodes.len(), m.links.len()))
}

/// Where a player's feet are, and which way up they are.
pub(crate) fn foot_of(body: &fio_physics::player::Player) -> Foot {
    let up = body.gravity_frame.as_ref().map_or(0, |f| turn::up_of(f.down));
    Foot { at: turn::above(up, body.pos.to_array().map(f64::from), -f64::from(body.half.y)), up }
}

impl PlaySession {
    /// Give this session the map's navigation, before its first tick (and
    /// before a save is restored over it). It need not be saved.
    pub fn set_navigation(&mut self, world: &World, nav: Option<Arc<Navigation>>) {
        self.gameplay.state.nav = nav.as_deref().filter(|n| !n.is_empty()).map(|n| Box::new(Wires::of(n)));
        let lifts = nav.iter().flat_map(|n| &n.meshes).any(|m| m.links.iter().any(|l| l.kind == LinkKind::Mover));
        self.nav.services = Arc::new(if lifts { fio_nav::movers::services(world) } else { Default::default() });
        self.monsters.ai.set_navigation(nav.clone(), self.nav.services.clone());
        self.nav.doc = nav;
        self.nav.kinds = Kinds::of(world);
        self.nav.last_at.clear();
        self.nav.turn = 0;
    }

    /// What this map lacks a mesh for, now that there are monsters of that
    /// kind: for somebody to have made ([`Order::run`], on a thread of its
    /// own) and to give to [`PlaySession::give_meshes`]. Each kind once in a
    /// play. (A map without monsters is not looked at.)
    pub fn nav_order(&mut self, world: &World) -> Option<Order> {
        let now = (self.ticks, world.thing_epoch);
        if self.nav.looked.is_some_and(|(tick, had)| had == now.1 || now.0 < tick + LACK_EVERY) {
            return None;
        }
        self.nav.looked = Some(now);
        let asked = self.nav.asked.unwrap_or(Kinds::NONE);
        if asked == Kinds::BOTH || world.brushes.len() + world.things.len() > scouted::MOST_OBJECTS {
            return None;
        }
        let here = Kinds::of_monsters(world);
        let kinds = Kinds { walkers: here.walkers && !asked.walkers, flyers: here.flyers && !asked.flyers };
        self.nav.asked = Some(Kinds { walkers: here.walkers || asked.walkers, flyers: here.flyers || asked.flyers });
        let nav = self.nav.doc.clone();
        // (One that was scouted may be of the map as it was.)
        let old = |flies: bool| nav.iter().flat_map(|n| &n.meshes).any(|m| m.scouted && m.flies() == flies);
        let lacks = scouted::lacking(nav.as_deref(), kinds, None);
        let kinds = Kinds { walkers: lacks.walkers || kinds.walkers && old(false), flyers: lacks.flyers || kinds.flyers && old(true) };
        if !kinds.any() {
            return None;
        }
        let scene = self.nav_scene(world);
        Some(Order { places: Places::of(world, &scene), scene, nav, kinds })
    }

    /// The map as navigation sees it, read once.
    fn nav_scene(&mut self, world: &World) -> Arc<Scene> {
        let terrain = self.terrain.clone().map(|t| t as Arc<dyn fio_physics::inputs::Terrain>);
        let root = &self.root;
        let scene = self.nav.scene.get_or_insert_with(|| {
            let mut scene = Scene::of(world, terrain);
            scene.furnish(crate::model_collision::furniture(world, &mut crate::assets::Assets::new(root)));
            Arc::new(scene)
        });
        scene.clone()
    }

    /// Meshes for a play that goes on, between two ticks: from the next one on
    /// monsters go by them; for all else it goes on as it would have. It is
    /// one of the things the play is told, as a key that is pressed: to have
    /// the same play elsewhere, give them at the same tick, or load a save,
    /// which has them. The UUIDs of those that were taken: not one that is
    /// somebody's own, or that is being recorded.
    pub fn give_meshes(&mut self, world: &World, meshes: &[Mesh]) -> Vec<String> {
        let recorded = self.nav.recorder.as_ref().filter(|r| !r.patrol).map(|r| r.mesh.clone());
        let mut nav = self.nav.doc.as_deref().cloned().unwrap_or_else(|| Navigation::of(Kinds::NONE));
        let mut taken = Vec::new();
        let mut new = false;
        for m in meshes.iter().filter(|m| !m.nodes.is_empty() && recorded.as_ref() != Some(&m.id)) {
            if nav.mesh(&m.id) != Some(m) {
                if !scouted::put(&mut nav, m.clone()) {
                    continue;
                }
                new = true;
                self.nav.given.retain(|g| g.id != m.id);
                self.nav.given.extend(nav.mesh(&m.id).cloned());
            }
            taken.push(m.id.clone());
        }
        if !new {
            return taken;
        }
        // What is recorded goes on in the same document.
        let recorders = self.nav.recorder.iter_mut().filter(|r| !r.patrol).map(|r| &mut r.nav);
        for doc in recorders.chain(&mut self.nav.recorded) {
            let doc = Arc::make_mut(doc);
            for m in taken.iter().filter_map(|id| nav.mesh(id)) {
                scouted::put(doc, m.clone());
            }
        }
        // As a save and a load would have it.
        let saved = self.capture_navigation(world);
        let had = self.monsters.ai.nav.as_mut().map(|n| (std::mem::take(&mut n.stuck), std::mem::take(&mut n.told)));
        self.set_navigation(world, Some(Arc::new(nav)));
        self.restore_navigation(world, Some(&saved));
        if let Some((n, (stuck, told))) = self.monsters.ai.nav.as_mut().zip(had) {
            (n.stuck, n.told) = (stuck, told);
        }
        taken
    }

    /// Record the first player's walk into the mesh with that UUID or name;
    /// `None`: the first one for monsters that walk. Going on into another
    /// mesh keeps what was recorded.
    pub fn nav_record(&mut self, mesh: Option<&str>) -> Result<(), String> {
        let mut nav = match (&self.nav.recorder, &self.nav.recorded, &self.nav.doc) {
            (Some(r), ..) if !r.patrol => r.nav.clone(),
            (_, Some(n), _) | (_, None, Some(n)) => n.clone(),
            _ => Arc::new(Navigation::of(self.nav.kinds)),
        };
        // (A player walks.)
        if nav.meshes.iter().all(Mesh::flies) {
            Arc::make_mut(&mut nav).meshes.push(Mesh::for_kind(false));
        }
        let found = match mesh.map(str::trim).filter(|m| !m.is_empty()) {
            None => nav.meshes.iter().find(|m| m.used_by == Users::Walking).or(nav.meshes.first()).ok_or("There is no mesh to record into")?,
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
        let like = nav.meshes.iter().find(|m| m.used_by == Users::Walking).unwrap_or(&nav.meshes[0]);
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
            heat: self.nav_with_heat(),
            recorded: self.nav.recorded.take(),
            patrol: self.nav.patrol.take(),
            stuck: self.monsters.ai.nav.as_mut().map_or_else(Vec::new, |n| std::mem::take(&mut n.stuck)),
        }
    }

    /// The heat of this play so far, if a mesh learns.
    pub fn nav_heat(&self) -> Option<&Heat> {
        self.gameplay.state.nav.as_ref()?.heat.as_ref()
    }

    /// The navigation it goes by now, with its heat.
    pub fn navigation_now(&self) -> Option<Arc<Navigation>> {
        self.nav_with_heat().or_else(|| self.nav.doc.clone())
    }

    /// The navigation as it was given, with the heat it has now. `None`: it
    /// is the same.
    fn nav_with_heat(&self) -> Option<Arc<Navigation>> {
        let mut nav = (**self.nav.doc.as_ref()?).clone();
        self.nav_heat()?.write(&mut nav).then(|| Arc::new(nav))
    }

    /// Everyone who walks or flies warms the ways they go along.
    fn warm(&mut self, world: &World) {
        let Some(heat) = self.gameplay.state.nav.as_mut().and_then(|w| w.heat.as_mut()) else { return };
        // (Its own count, for a load to go on with.)
        self.nav.turn = (self.nav.turn + 1) % HEAT_ANEW;
        let ticks = self.nav.turn;
        if ticks % HEAT_EVERY != 0 {
            return;
        }
        let anew = ticks == 0;
        let last = &mut self.nav.last_at;
        let mut walked = |who: Walker, mesh: usize, feet: P3| {
            let was = last.get(&who).filter(|w| w.0 == mesh).map(|w| w.1);
            match heat.step(mesh, was, feet, anew || was.is_none()) {
                Some(node) => last.insert(who, (mesh, node)),
                None => last.remove(&who),
            };
        };
        // (Whose turn it is makes no difference: they only add up.)
        for (h, mesh, feet) in self.monsters.ai.nav_walkers(world) {
            if learns(self.nav.doc.as_deref(), mesh) {
                walked(Walker::Monster(h), mesh, feet);
            }
        }
        for (i, p) in self.players.iter().enumerate() {
            let b = &p.body;
            if p.vitals.dead || !(b.on_ground || b.flies) || !b.physics_enabled || b.swimming {
                continue;
            }
            let (wide, tall) = (2.0 * f64::from(b.half.x), 2.0 * f64::from(b.half.y));
            let mesh = self.nav.doc.as_deref().and_then(|nav| {
                let id = &nav.mesh_for(b.flies, wide, tall)?.id;
                nav.meshes.iter().position(|m| m.id == *id)
            });
            if let Some(mesh) = mesh.filter(|&m| learns(self.nav.doc.as_deref(), m)) {
                walked(Walker::Player(i), mesh, foot_of(b).at);
            }
        }
        if anew {
            last.retain(|who, _| !matches!(who, Walker::Monster(h) if world.things.row(*h).is_none()));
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
        let stands = foot_of(body);
        let step = Step {
            feet: stands.at,
            up: stands.up,
            // (Flying about with physics off, or swimming, leaves nothing.)
            on_ground: body.on_ground && body.physics_enabled && !body.swimming,
            portal,
            mover: mover.unwrap_or_default(),
        };
        let scene = self.nav_scene(world);
        if let Some(recorder) = &mut self.nav.recorder {
            recorder.step(&step, Some(&scene), ids);
        }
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
    pub(crate) fn nav_after_monsters(&mut self, world: &World) {
        self.warm(world);
        let Some(nav) = self.monsters.ai.nav.as_mut().filter(|n| !n.told.is_empty()) else { return };
        let told = std::mem::take(&mut nav.told);
        if let Some(log) = self.gameplay.state.log.as_mut() {
            log.extend(told.into_iter().map(|line| (CATEGORY.to_string(), line)));
        }
    }

    /// What a save keeps of it; empty: nothing changed, and nobody goes by it.
    pub(crate) fn capture_navigation(&self, world: &World) -> fio_json::Map {
        let mut out = self.monsters.ai.save_navigation(world, self.nav.doc.as_deref());
        if !self.nav.given.is_empty() {
            let given = Navigation { meshes: self.nav.given.clone(), ignored: Vec::new() };
            out.insert("given", given.to_value());
        }
        let ways = self.monsters.ai.save_ways(world);
        if !ways.is_empty() {
            out.insert("following", Value::Object(ways));
        }
        if let (Some(heat), Some(doc)) = (self.nav_heat(), self.nav.doc.as_deref()) {
            out.insert("heat", Value::Object(self.save_heat(world, heat, doc)));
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
        self.give_back(world, saved.and_then(|s| s.get("given")));
        self.monsters.ai.set_navigation(self.nav.doc.clone(), self.nav.services.clone());
        if let Some(w) = self.gameplay.state.nav.as_mut() {
            w.asked.clear();
        }
        let saved = saved.unwrap_or(&none);
        self.monsters.ai.restore_navigation(world, saved);
        if let Some(ways) = saved.get("following").and_then(Value::as_object) {
            self.monsters.ai.restore_ways(world, ways);
        }
        self.restore_heat(world, saved.get("heat").and_then(Value::as_object));
        for asked in saved.get("asked").and_then(Value::as_array).into_iter().flatten() {
            let Some([Value::Str(who), Value::Str(how)]) = asked.as_array().map(|a| &a[..]) else { continue };
            if let Some(w) = self.gameplay.state.nav.as_mut() {
                w.input(who, who, how);
            }
        }
    }

    /// The meshes the play of a save got while it went on.
    fn give_back(&mut self, world: &World, given: Option<&Value>) {
        let Some(Ok(given)) = given.map(|g| Navigation::from_value(g, &mut 0)) else { return };
        let mut nav = self.nav.doc.as_deref().cloned().unwrap_or_else(|| Navigation::of(Kinds::NONE));
        let mut new = false;
        for m in given.meshes {
            if nav.mesh(&m.id) == Some(&m) || !scouted::put(&mut nav, m.clone()) {
                continue;
            }
            new = true;
            self.nav.given.retain(|g| g.id != m.id);
            self.nav.given.push(m);
        }
        if new {
            self.set_navigation(world, Some(Arc::new(nav)));
        }
    }

    /// By UUIDs: what each link has that has any, and the node everyone was
    /// last at.
    fn save_heat(&self, world: &World, heat: &Heat, doc: &Navigation) -> fio_json::Map {
        let mut links = fio_json::Map::new();
        for (m, all) in heat.links() {
            for (l, &n) in doc.meshes[m].links.iter().zip(all).filter(|(_, n)| **n > 0) {
                links.insert(l.id.as_str(), Value::Int(n.into()));
            }
        }
        // (In one order, whatever the table's.)
        let mut at = BTreeMap::new();
        for (who, &(mesh, node)) in &self.nav.last_at {
            let name = match who {
                Walker::Player(i) => format!("{PLAYER}{i}"),
                Walker::Monster(h) => world.things.row(*h).map(|r| world.things.ids[r].to_string()).unwrap_or_default(),
            };
            if !name.is_empty() {
                at.insert(name, doc.meshes[mesh].nodes[node as usize].id.clone());
            }
        }
        let mut last = fio_json::Map::new();
        for (who, node) in at {
            last.insert(who, Value::from(node));
        }
        let mut out = fio_json::Map::new();
        out.insert("links", Value::Object(links));
        out.insert("at", Value::Object(last));
        out.insert("turn", Value::Int(self.nav.turn as i64));
        out
    }

    /// Without one (a save made before a mesh learned) it begins with what
    /// the map has.
    fn restore_heat(&mut self, world: &World, saved: Option<&fio_json::Map>) {
        self.nav.last_at.clear();
        let (Some(wires), Some(doc)) = (self.gameplay.state.nav.as_mut(), self.nav.doc.as_deref()) else { return };
        let Some(saved) = saved.filter(|_| wires.heat.is_some()) else {
            wires.heat = Heat::of(doc);
            return;
        };
        let object = |key: &str| saved.get(key).and_then(Value::as_object);
        let mut warm = doc.clone();
        for l in warm.meshes.iter_mut().flat_map(|m| &mut m.links) {
            let had = object("links").and_then(|all| all.get(l.id.as_str())?.as_i64());
            l.heat = had.and_then(|n| u32::try_from(n).ok()).unwrap_or(0);
        }
        wires.heat = Heat::of(&warm);
        self.nav.turn = saved.get("turn").and_then(Value::as_i64).unwrap_or(0).rem_euclid(HEAT_ANEW as i64) as u64;
        let last = object("at");
        if last.is_none_or(|l| l.is_empty()) {
            return;
        }
        let mut places = HashMap::new();
        for (m, mesh) in doc.meshes.iter().enumerate().filter(|(_, m)| m.learns) {
            places.extend(mesh.nodes.iter().enumerate().map(|(i, n)| (n.id.as_str(), (m, i as u32))));
        }
        for (who, node) in last.into_iter().flat_map(|l| l.iter()) {
            let Some(&place) = node.as_str().and_then(|n| places.get(n)) else { continue };
            let player = who.strip_prefix(PLAYER).and_then(|n| n.parse().ok()).map(Walker::Player);
            let monster = || match world.lookup_id(who)? {
                fio_world::ObjectRef::Thing(h) => Some(Walker::Monster(h)),
                fio_world::ObjectRef::Brush(_) => None,
            };
            if let Some(who) = player.or_else(monster) {
                self.nav.last_at.insert(who, place);
            }
        }
    }
}

fn learns(nav: Option<&Navigation>, mesh: usize) -> bool {
    nav.is_some_and(|n| n.meshes[mesh].learns)
}
