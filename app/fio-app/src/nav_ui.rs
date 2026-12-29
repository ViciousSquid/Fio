//! Navigation in the editor: what its bar over the 3D view (`nav_bar.rs`),
//! its tab beside Properties and Console (`nav_panel.rs`), and its drawing
//! and tools in the views (`nav_draw.rs`, `nav_edit.rs`) share.
//!
//! A map's meshes are its navigation file's (`fio_nav`), held by the editor
//! and saved with the map. Patrols and mover paths are the map's own
//! PathNodes (`fio_editor::paths`), shown and edited the same way: for the
//! views, a mesh, a patrol and a mover path are each one [`Net`] of dots and
//! lines.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::Arc;

use egui::Color32;
use fio_editor::paths::{Path, PathEdit, PathKind};
use fio_editor::{Command, Outcome, ViewKind};
use fio_format::ids::OsUuids;
use fio_nav::{Foot, Fix, Kinds, LinkKind, Navigation, Scene, StuckSpot, Suggestion, P3};
use fio_sim::assets::Assets;
use fio_sim::model_collision::furniture;
use fio_world::journal::{Cursor, Drained, ALL, VISIBILITY};
use fio_world::{Kind, ObjectRef};

use crate::App;

/// Each kind has a colour of its own; a mesh has its own.
pub(crate) const PATROL: Color32 = Color32::from_rgb(0xFF, 0xB0, 0x20);
pub(crate) const MOVER: Color32 = Color32::from_rgb(0x26, 0xC6, 0xB0);
/// Gravity volumes.
pub(crate) const GRAVITY: Color32 = Color32::from_rgb(0x4D, 0xD0, 0xE1);
pub(crate) const PORTAL: Color32 = Color32::from_rgb(0xC5, 0x8B, 0xFF);
pub(crate) const OFFER: Color32 = Color32::from_rgb(0xFF, 0xD2, 0x3A);
pub(crate) const TROUBLE: Color32 = Color32::from_rgb(0xFF, 0x4B, 0x3A);
pub(crate) const NOTE: Color32 = Color32::from_rgb(0x8D, 0x95, 0xA3);
/// What a new mesh is given, in turn: none of the colours above.
const NEW_MESH: [[u8; 3]; 6] = [
    [92, 124, 250],
    [120, 220, 255],
    [240, 240, 240],
    [255, 150, 170],
    [60, 180, 75],
    [185, 150, 120],
];

/// How long the map is left alone before it is looked over again (seconds).
const SETTLE: f64 = 0.4;
/// How far above the floor a patrol's stop is put.
pub(crate) const STOP_UP: f64 = 40.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Tool {
    #[default]
    Select,
    AddNode,
    AddLink,
    TestRoute,
}

/// What is being edited.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum On {
    /// A mesh, by UUID.
    Mesh(String),
    /// A patrol or a mover path, by the UUID of one of its stops; empty: one
    /// that has none yet.
    Path(PathKind, String),
}

/// A node or stop, or a link; a leg goes by the stop it leaves.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Pick {
    Dot(String),
    Line(String),
}

/// Of a map with gravity volumes: the nodes of one way up at a time, or all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Facing {
    All,
    One(u8),
}

impl Default for Facing {
    fn default() -> Facing {
        Facing::One(0)
    }
}

impl Facing {
    /// Whether what stands `up` is in front.
    pub fn has(self, up: u8) -> bool {
        self == Facing::All || self == Facing::One(up)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Dot {
    pub id: String,
    pub pos: P3,
    /// Which way up one stands there ([`fio_nav::turn::UPS`]).
    pub up: u8,
    /// Gravity holds somebody there, as the views show it.
    pub held: bool,
    pub on: bool,
    /// A portal link starts or ends here.
    pub portal: bool,
    /// How far the open air goes round it, and the middle of that.
    pub air: Option<(f64, P3)>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Line {
    pub id: String,
    /// Its ends, by their place in [`Net::dots`].
    pub a: usize,
    pub b: usize,
    /// It has an arrow: only from `a` to `b`.
    pub one_way: bool,
    pub kind: LinkKind,
    pub on: bool,
    /// How busy it is in Play, 0 to 1, of a mesh that keeps count.
    pub heat: Option<f32>,
}

/// How a net's dots are drawn: told apart without their colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Shape {
    Round,
    Diamond,
    Square,
}

/// A mesh, a patrol or a mover path as the views show it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Net {
    pub on: On,
    pub name: String,
    pub colour: Color32,
    pub shape: Shape,
    pub visible: bool,
    /// Its links are ways through the air.
    pub flies: bool,
    pub dots: Vec<Dot>,
    pub lines: Vec<Line>,
}

impl Dot {
    pub fn foot(&self) -> Foot {
        Foot {
            at: self.pos,
            up: self.up,
        }
    }
}

impl Net {
    /// A place, as the dot there stands.
    pub fn foot_at(&self, at: P3) -> Foot {
        let there = self.dots.iter().find(|d| d.pos == at);
        there.map_or(at.into(), Dot::foot)
    }

    pub fn dot(&self, id: &str) -> Option<&Dot> {
        self.dots.iter().find(|d| d.id == id)
    }

    pub fn line(&self, id: &str) -> Option<&Line> {
        self.lines.iter().find(|l| l.id == id)
    }

    pub fn ends(&self, l: &Line) -> (P3, P3) {
        (self.dots[l.a].pos, self.dots[l.b].pos)
    }
}

/// What the views are drawn from: the navigation held, and how often the
/// map's brushes and things were seen to change.
pub(crate) type Seen = (Option<usize>, u64);

/// The left button is down on it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Drag {
    /// Dots by their UUIDs and where they were; the one in hand first.
    Dots { was: Vec<(String, P3)>, moved: bool },
    /// A link's middle, not pulled yet.
    Middle { line: String },
    /// A new link from a dot to where the pointer is, or the dot it is over.
    Link {
        from: String,
        to: P3,
        over: Option<String>,
    },
    /// A box over what is to be selected.
    Box { from: egui::Pos2, add: bool },
}

/// A press being held: in which view (0: 3D, else 1 + the 2D view).
#[derive(Clone, Debug)]
pub(crate) struct Hold {
    pub view: usize,
    pub from: egui::Pos2,
    /// The steps of one drag are one undo step.
    pub run: u64,
    pub drag: Drag,
}

/// Deleting a node in the middle of a way asks whether to join its
/// neighbours.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Join {
    pub mesh: String,
    pub a: String,
    pub b: String,
    pub at: P3,
}

/// A right click's menu.
#[derive(Clone, Debug)]
pub(crate) struct Menu {
    pub at: egui::Pos2,
    pub pick: Pick,
    pub place: P3,
    pub fresh: bool,
}

/// What Play records, and what it is to be written into.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Record {
    Mesh(String),
    Patrol,
}

#[derive(Default)]
pub(crate) struct NavUi {
    /// The bar is up, and the views show navigation.
    pub open: bool,
    /// The Properties dock shows the Navigation tab.
    pub tab: bool,
    pub tool: Tool,
    pub on: Option<On>,
    pub picked: Vec<Pick>,
    pub nets: Vec<Net>,
    pub paths: Vec<Path>,
    seen: Option<Seen>,
    /// Hears of changed brushes and things while the bar is up.
    cursors: Option<(Cursor, Cursor)>,
    map_changes: u64,
    /// Patrols and paths not shown, by their [`Path::id`].
    pub hidden: HashSet<String>,
    /// Stops of new mover paths that no mover takes yet: nothing in the map
    /// says that they are for one.
    pub for_movers: HashSet<String>,
    pub hold: Option<Hold>,
    /// The map has gravity volumes that pull monsters.
    pub volumes: bool,
    pub runs: u64,
    pub menu: Option<Menu>,
    pub join: Option<Join>,
    /// Test route: its ends, and the way found once both are set.
    pub ends: Vec<Foot>,
    pub route: Option<Option<fio_nav::Route>>,
    /// The name or number being typed in the tab, and whose.
    pub typing: Option<(String, String)>,
    /// The map's walls and portals, as of the brushes and things they were
    /// read from.
    scene: Option<(u64, Arc<Scene>)>,
    /// The gravity volumes shown as they are once turned, by UUID and which
    /// way up they have everybody then; and the scene with them so.
    pub gravity: Vec<(String, u8)>,
    /// Which gravity the views have in front: nodes for another are faint.
    pub facing: Facing,
    /// What was chosen when that was looked at last.
    faced: Option<Pick>,
    turned: Option<(Arc<Scene>, Vec<(String, u8)>, Arc<Scene>)>,
    /// That scene's stamp (`fio_nav::scouted`).
    stamp: Option<(Arc<Scene>, String)>,
    /// What could be better, and the one pointed at.
    pub advice: Vec<Suggestion>,
    pub at: usize,
    /// The note is put away until the next one is asked for.
    pub quiet: bool,
    /// "Start here" was asked for.
    pub guide: bool,
    /// Delete was pressed with nothing chosen.
    pub ask_delete: bool,
    /// A scout is on its way over the map.
    pub scout: Option<crate::nav_scout::Walk>,
    /// Those that are back, and are seen to go their way.
    pub watch: crate::nav_watch::Watch,
    work: Option<Receiver<Vec<Suggestion>>>,
    /// What `advice` was worked out from, and since when that has changed.
    advised: Option<Seen>,
    changed: Option<(Seen, f64)>,
    /// Where monsters got stuck in the last Play.
    pub stuck: Vec<StuckSpot>,
    /// The same of every map that was played since Fio started: a game goes
    /// from one to the next, and each is told of when it is opened here.
    pub stuck_in: HashMap<PathBuf, Vec<StuckSpot>>,
    /// What the last scout for a mesh, by its UUID, did not get to.
    pub missed: Vec<(String, Arc<Vec<fio_nav::Missed>>)>,
    /// The heat of the maps that were played since Fio started, for a play
    /// that comes back to one ([`App::nav_place`]).
    pub heat: HashMap<PathBuf, Arc<Navigation>>,
    /// The bar and note in the 3D view, as last drawn: presses on them are
    /// not the view's.
    pub covered: Vec<egui::Rect>,
    /// The file that would not be read, which is not to be written over.
    pub broken: Option<String>,
    /// The navigation as the map's file has it.
    pub filed: Option<Arc<Navigation>>,
    /// Of maps that are played without navigation.
    pub itself: crate::nav_itself::Itself,
    /// Record as soon as Play starts.
    pub record_next: Option<Record>,
    /// What Play is recording, as it is shown there.
    pub play: Option<crate::nav_play::Shown>,
    /// What of navigation is seen in Play.
    pub show: crate::nav_show::Show,
    /// Dots of the 3D view behind something, and the eye they were looked at
    /// from.
    pub unseen: HashMap<String, (bool, [f32; 3])>,
    /// Where things are, as last drawn, for the tests.
    #[cfg(test)]
    pub places: HashMap<String, egui::Rect>,
}

pub(crate) fn rgb(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

pub(crate) fn path_colour(kind: PathKind) -> Color32 {
    match kind {
        PathKind::Patrol => PATROL,
        PathKind::Mover => MOVER,
    }
}

/// "1 node", "27 nodes".
pub(crate) fn count(n: usize, one: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {one}s")
    }
}

/// Lines of the links with these heats: each beside the hottest. (The root,
/// or all but the few busiest look as if nobody went there.)
fn warm(lines: &mut [Line], heats: &[u32]) {
    let most = heats.iter().copied().max().unwrap_or(0).max(12);
    for (l, &h) in lines.iter_mut().zip(heats) {
        l.heat = Some((h as f32 / most as f32).sqrt());
    }
}

impl Net {
    /// As its mesh is now in Play: `heats` are those of all its links, which
    /// all have a line.
    pub fn warm(&mut self, heats: &[u32]) {
        if heats.len() == self.lines.len() {
            warm(&mut self.lines, heats);
        }
    }
}

pub(crate) fn mesh_net(m: &fio_nav::Mesh) -> Net {
    let row: HashMap<&str, usize> = m
        .nodes
        .iter()
        .enumerate()
        .map(|(i, n)| (&*n.id, i))
        .collect();
    let mut dots: Vec<Dot> = m
        .nodes
        .iter()
        .map(|n| Dot {
            id: n.id.clone(),
            pos: n.pos,
            up: n.up,
            held: true,
            on: n.on,
            portal: false,
            air: (m.flies() && n.air > 0.0).then(|| {
                let [x, y, z] = n.pos;
                (n.air + m.wide * 0.5, [x, y + m.tall * 0.5, z])
            }),
        })
        .collect();
    let mut lines = Vec::with_capacity(m.links.len());
    for l in &m.links {
        let (Some(&a), Some(&b)) = (row.get(&*l.a), row.get(&*l.b)) else {
            continue;
        };
        if l.kind == LinkKind::Portal {
            (dots[a].portal, dots[b].portal) = (true, true);
        }
        lines.push(Line {
            id: l.id.clone(),
            a,
            b,
            one_way: l.one_way,
            kind: l.kind,
            on: l.on,
            heat: None,
        });
    }
    if m.learns {
        warm(
            &mut lines,
            &m.links
                .iter()
                .filter(|l| row.contains_key(&*l.a) && row.contains_key(&*l.b))
                .map(|l| l.heat)
                .collect::<Vec<_>>(),
        );
    }
    Net {
        on: On::Mesh(m.id.clone()),
        name: m.name.clone(),
        colour: rgb(m.colour),
        shape: Shape::Round,
        visible: m.visible,
        flies: m.flies(),
        dots,
        lines,
    }
}

/// (Its name is not in it: that takes the World, [`App::path_name`].)
pub(crate) fn path_net(p: &Path) -> Net {
    let dots = p
        .stops
        .iter()
        .map(|s| Dot {
            id: s.id.clone(),
            pos: s.pos,
            up: 0,
            held: true,
            on: true,
            portal: false,
            air: None,
        })
        .collect();
    let line = |(a, b): (usize, usize)| Line {
        id: p.stops[a].id.clone(),
        a,
        b,
        one_way: true,
        kind: LinkKind::Walk,
        on: true,
        heat: None,
    };
    Net {
        on: On::Path(p.kind, p.id().into()),
        name: String::new(),
        colour: path_colour(p.kind),
        shape: if p.kind == PathKind::Patrol {
            Shape::Diamond
        } else {
            Shape::Square
        },
        visible: true,
        flies: true,
        dots,
        lines: p.legs().map(line).collect(),
    }
}

impl App {
    /// The map's navigation; if it has none, a mesh to start with for each
    /// kind of monster there is in it.
    pub(crate) fn nav_doc(&self) -> Arc<Navigation> {
        let new = || Arc::new(Navigation::of(Kinds::of(&self.ed.world)));
        self.ed.navigation.clone().unwrap_or_else(new)
    }

    /// Change it as `f` says, as one undo step (edits of one `run` are one).
    /// Whether anything changed.
    /// (A scouted mesh that is changed so is somebody's own.)
    pub(crate) fn nav_edit(
        &mut self,
        label: &str,
        run: u64,
        f: impl FnOnce(&mut Navigation) -> bool,
    ) -> bool {
        self.nav_edit_by(label, run, true, f)
    }

    /// The same, `by_hand` or by a scout.
    pub(crate) fn nav_edit_by(
        &mut self,
        label: &str,
        run: u64,
        by_hand: bool,
        f: impl FnOnce(&mut Navigation) -> bool,
    ) -> bool {
        if let Some(why) = &self.ui.nav.broken {
            // What cannot be read is not to be written over.
            self.ui.status = format!("Navigation is not changed: {why}");
            return false;
        }
        let was = self.nav_doc();
        let mut doc = (*was).clone();
        if !f(&mut doc) {
            return false;
        }
        let own = if by_hand { fio_nav::scouted::own(&was, &mut doc) } else { Vec::new() };
        if !own.is_empty() {
            let line = format!("{} is an ordinary mesh from now on: it was changed by hand, and is not scouted anew any more", own.join(" and "));
            self.ui.console.log("Navigation", line.as_str());
            self.ui.status = line;
        }
        // (While Play has the map it is not there to be asked.)
        if !self.owner.away() && (self.ui.nav.volumes || doc.meshes.iter().any(|m| m.flies())) {
            self.nav_scene().note_volumes(&was, &mut doc);
        }
        let c = Command::Navigation {
            label: label.into(),
            to: Some(Arc::new(doc)),
            run,
        };
        matches!(self.edit_now(c), Outcome::Changed(Some(_)))
    }

    /// The same of the mesh being edited.
    pub(crate) fn mesh_edit<T>(
        &mut self,
        label: &str,
        run: u64,
        f: impl FnOnce(&mut fio_nav::Mesh) -> Option<T>,
    ) -> Option<T> {
        let Some(On::Mesh(id)) = self.ui.nav.on.clone() else {
            return None;
        };
        let mut out = None;
        self.nav_edit(label, run, |nav| {
            out = nav.mesh_mut(&id).and_then(f);
            out.is_some()
        });
        out
    }

    /// Change a patrol or a mover path: the stops made.
    pub(crate) fn path_edit(&mut self, e: PathEdit) -> Vec<String> {
        let Outcome::Made(made) = self.edit_now(Command::Path(e)) else {
            return Vec::new();
        };
        let t = &self.ed.world.things;
        made.iter()
            .filter_map(|o| {
                if let ObjectRef::Thing(h) = o {
                    t.row(*h).map(|r| t.ids[r].to_string())
                } else {
                    None
                }
            })
            .collect()
    }

    pub(crate) fn nav_run(&mut self) -> u64 {
        self.ui.nav.runs += 1;
        // (Not 0, nor a run of another's: they count from 1.)
        0x4e41_0000_0000 + self.ui.nav.runs
    }

    /// Tools > Navigation: the bar and the tab.
    pub(crate) fn toggle_navigation(&mut self) {
        let open = !self.ui.nav.open;
        self.open_navigation(open);
    }

    pub(crate) fn open_navigation(&mut self, open: bool) {
        let nav = &mut self.ui.nav;
        (nav.open, nav.tab) = (open, open);
        nav.watch = Default::default();
        nav.tool = Tool::Select;
        nav.quiet = false;
        (nav.hold, nav.menu, nav.join, nav.route) = (None, None, None, None);
        nav.ends.clear();
        self.ui.curves.tab &= !open;
        if open {
            self.ui
                .docks
                .set_visible(fio_app::docks::DockId::Properties, true);
            self.ui.docks.select(fio_app::docks::DockId::Properties);
        }
    }

    /// Another tab is wanted (`by`): Navigation's, or Curves', makes way.
    pub(crate) fn nav_put_by(&mut self, by: bool) {
        self.ui.curves.tab &= !by;
        if by && self.ui.nav.tab {
            self.ui.nav.tab = false;
        }
    }

    /// Navigation in one view, over what the view shows.
    pub(crate) fn nav_view(&mut self, ui: &egui::Ui, space: crate::nav_draw::Space) {
        let now = ui.input(|i| i.time);
        self.nav_refresh(now, ui.ctx());
        self.nav_look(&space, ui.ctx());
        self.nav_draw(&ui.painter_at(space.rect()), space);
    }

    /// What the open map's navigation goes by: its file, or its name in a
    /// package.
    pub(crate) fn nav_map_key(&self) -> Option<PathBuf> {
        if let Some(g) = &self.saves.guest {
            return Some(g.map.clone());
        }
        let member = self
            .package
            .as_ref()
            .and(self.saves.world.as_ref())
            .map(PathBuf::from);
        self.ed.path.clone().or(member)
    }

    /// Another map is open: read its navigation.
    pub(crate) fn nav_map_changed(&mut self) {
        let old = std::mem::take(&mut self.ui.nav);
        self.ui.nav = NavUi {
            open: old.open,
            tab: old.tab,
            runs: old.runs,
            show: old.show.kept(),
            heat: old.heat,
            itself: old.itself.elsewhere(),
            stuck_in: old.stuck_in,
            ..Default::default()
        };
        let Some(path) = self.nav_map_key() else {
            return;
        };
        self.ui.nav.stuck = self.ui.nav.stuck_in.get(&path).cloned().unwrap_or_default();
        if let Some(nav) = self.editors_navigation() {
            self.ui.nav.filed = nav.clone();
            self.ed.navigation = nav;
            return;
        }
        let read = match self.saves.guest {
            Some(ref g) if g.of_the_editor() => fio_nav::load(&self.root, &path),
            Some(_) => fio_nav::load_of_project(&self.root, &path),
            None => fio_nav::load(&self.root, &path),
        };
        match read {
            Ok(nav) => {
                // (An old file had a mesh for everybody, whoever there was.)
                let kinds = Kinds::of(&self.ed.world);
                let nav = nav.map(|n| Arc::new(n.without_unused(kinds)));
                self.ui.nav.filed = nav.clone();
                self.ed.navigation = nav;
            }
            Err(e) => {
                self.ui
                    .console
                    .toast(fio_app::console::ToastLevel::Error, e.as_str(), None);
                self.ui.nav.broken = Some(e);
            }
        }
    }

    /// Its file does not hold it as it is: edited, or the file could not be
    /// written when the map was saved.
    /// (Not a mesh that was only scouted: it can be made again.)
    pub(crate) fn nav_unsaved(&self) -> bool {
        let own = |n: &Navigation| -> Vec<fio_nav::Mesh> { n.meshes.iter().filter(|m| !m.scouted && !m.nodes.is_empty()).cloned().collect() };
        let same = match (&self.ed.navigation, &self.ui.nav.filed) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b) || a == b || a.meshes.iter().any(|m| m.scouted) && own(a) == own(b),
            (Some(a), None) => a.meshes.iter().any(|m| m.scouted) && own(a).is_empty(),
            (a, b) => a.is_none() && b.is_none(),
        };
        !same && self.ui.nav.broken.is_none()
    }

    /// The map was saved as `path`: its navigation beside it. What went
    /// wrong.
    pub(crate) fn nav_save(&mut self, path: &std::path::Path, copied: bool) -> Option<String> {
        if self.ui.nav.broken.is_some() && !copied {
            return None;
        }
        let now = self.ed.navigation.clone();
        if now == self.ui.nav.filed && !(copied && now.is_some()) {
            return None;
        }
        // Undone to before it had any, the file says that there is none.
        let doc = now.clone().unwrap_or_default();
        match fio_nav::save(&self.root, path, &doc) {
            Ok(_) => {
                self.ui.nav.filed = now;
                self.ui.nav.broken = None;
                None
            }
            Err(e) => {
                self.ui
                    .console
                    .toast(fio_app::console::ToastLevel::Error, e.as_str(), None);
                Some(e)
            }
        }
    }

    /// The navigation file's project path, as the tab's title shows it.
    pub(crate) fn nav_file(&self) -> String {
        let named = self
            .ed
            .path
            .as_ref()
            .and_then(|p: &PathBuf| fio_nav::path_for(p));
        named.unwrap_or_else(|| "saved with the map".into())
    }

    fn nav_seen(&mut self) -> Seen {
        let nav = &mut self.ui.nav;
        if !self.owner.away() {
            let w = &mut self.ed.world;
            let (b, t) = *nav.cursors.get_or_insert_with(|| {
                (
                    w.subscribe_brushes(ALL & !VISIBILITY),
                    w.subscribe_things(ALL & !VISIBILITY),
                )
            });
            let still = |d: &Drained| matches!(d, Drained::Rows(r) if r.is_empty());
            let (b, t) = (w.drain_brushes(b), w.drain_things(t));
            nav.map_changes += u64::from(!still(&b) || !still(&t));
        }
        (
            self.ed.navigation.as_ref().map(|n| Arc::as_ptr(n) as usize),
            nav.map_changes,
        )
    }

    /// The nets as the map has them now, and the suggestions for it once it
    /// has been left alone for a moment.
    pub(crate) fn nav_refresh(&mut self, now: f64, ctx: &egui::Context) {
        if self.owner.away() {
            return;
        }
        let seen = self.nav_seen();
        if self.ui.nav.seen != Some(seen) {
            if self.ui.nav.seen.is_none_or(|s| s.1 != seen.1) {
                self.nav_gravity_read();
            }
            self.read_nets();
            self.ui.nav.seen = Some(seen);
        }
        self.nav_face_picked();
        self.nav_watch_on(seen, now, ctx);
        self.nav_scout_on(now, ctx);
        self.advise(seen, now, ctx);
    }

    pub(crate) fn read_nets(&mut self) {
        let doc = self.nav_doc();
        let mut nets: Vec<Net> = doc.meshes.iter().map(mesh_net).collect();
        if self.ui.nav.volumes && !self.owner.away() {
            let scene = self.nav_scene_shown();
            for (m, net) in doc.meshes.iter().zip(&mut nets) {
                for (n, d) in m.nodes.iter().zip(&mut net.dots) {
                    d.held = scene.holds(m, n);
                }
            }
        }
        let mut paths = fio_editor::paths::paths(&self.ed.world);
        // One of a single stop with nobody on it is a path while it is made.
        if let Some(On::Path(kind, id)) = &self.ui.nav.on {
            if !id.is_empty() && !paths.iter().any(|p| p.stop(id).is_some()) {
                paths.extend(self.lone_stop(*kind, id));
            }
        }
        let nav = &mut self.ui.nav;
        for p in &mut paths {
            if p.users.is_empty() && p.stops.iter().any(|s| nav.for_movers.contains(&s.id)) {
                p.kind = PathKind::Mover;
            }
        }
        paths.sort_by_key(|p| p.kind == PathKind::Mover);
        for p in &paths {
            nets.push(Net {
                visible: !nav.hidden.contains(p.id()),
                ..path_net(p)
            });
        }
        nav.paths = paths;
        for net in &mut nets {
            if let On::Path(_, id) = &net.on {
                let p = self.ui.nav.paths.iter().find(|p| p.id() == id);
                net.name = p.map_or(String::new(), |p| self.path_name(p));
            }
        }
        let nav = &mut self.ui.nav;
        // What is edited, by whatever stop it was known, goes on being it.
        nav.on = match nav.on.take() {
            Some(On::Mesh(id)) if doc.mesh(&id).is_some() => Some(On::Mesh(id)),
            Some(On::Path(k, id)) if id.is_empty() => Some(On::Path(k, id)),
            Some(On::Path(_, id)) => nav
                .paths
                .iter()
                .find(|p| p.stop(&id).is_some())
                .map(|p| On::Path(p.kind, p.id().into())),
            _ => None,
        };
        if nav.on.is_none() {
            nav.on = doc.meshes.first().map(|m| On::Mesh(m.id.clone()));
        }
        nav.nets = nets;
        let known: HashSet<Pick> = (nav.net().into_iter())
            .flat_map(|n| {
                n.dots
                    .iter()
                    .map(|d| Pick::Dot(d.id.clone()))
                    .chain(n.lines.iter().map(|l| Pick::Line(l.id.clone())))
            })
            .collect();
        nav.picked.retain(|p| known.contains(p));
    }

    fn lone_stop(&self, kind: PathKind, id: &str) -> Option<Path> {
        let t = &self.ed.world.things;
        let r = t
            .of_kind(Kind::PathNode)
            .into_iter()
            .find(|&r| &*t.ids[r] == id)?;
        let name = t.names[r].to_string();
        let stop = fio_editor::paths::Stop {
            id: id.into(),
            name,
            thing: t.handle(r),
            pos: t.pos[r].to_array(),
        };
        Some(Path {
            kind,
            stops: vec![stop],
            back_to: None,
            users: Vec::new(),
        })
    }

    /// Who takes a path; else its first stop.
    pub(crate) fn path_name(&self, p: &Path) -> String {
        let name = |o: &ObjectRef| {
            let n = fio_editor::link::fields(&self.ed.world, *o)
                .and_then(|p| p.get("name")?.as_str().map(str::to_string));
            n.filter(|n| !n.is_empty())
                .unwrap_or_else(|| "Unnamed".into())
        };
        match &p.users[..] {
            [] => p.stops.first().map_or(String::new(), |s| s.name.clone()),
            [one] => name(one),
            [one, rest @ ..] => format!("{} and {} more", name(one), rest.len()),
        }
    }

    /// A chosen node comes to the front with all that stand as it does.
    fn nav_face_picked(&mut self) {
        let nav = &mut self.ui.nav;
        if nav.faced.as_ref() == nav.picked.first() {
            return;
        }
        nav.faced = nav.picked.first().cloned();
        if let (Some(Pick::Dot(id)), Facing::One(_)) = (&nav.faced, nav.facing) {
            if let Some(up) = nav.net().and_then(|n| n.dot(id)).map(|d| d.up) {
                nav.facing = Facing::One(up);
            }
        }
    }

    /// Whether there are gravity volumes, and which of those shown turned
    /// still can be.
    fn nav_gravity_read(&mut self) {
        let is = |r: &fio_json::Map| r.get("is_gravity_volume").is_some_and(fio_json::Value::truthy);
        let any = self.ed.world.brushes.records.iter().any(is);
        self.ui.nav.volumes = any && !self.nav_scene().turnings().is_empty();
        if !self.ui.nav.gravity.is_empty() {
            let scene = self.nav_scene();
            let can = |id: &str, up: u8| scene.turnings().iter().any(|t| t.id == id && t.ups[1..].contains(&up));
            self.ui.nav.gravity.retain(|g| can(&g.0, g.1));
        }
    }

    /// Show a gravity volume as it is once it has everybody `up`.
    pub(crate) fn nav_gravity(&mut self, volume: &str, up: u8) {
        let first = self.nav_scene().turnings().iter().find(|t| t.id == volume).map(fio_nav::scene::Turning::up);
        let nav = &mut self.ui.nav;
        nav.gravity.retain(|g| g.0 != volume);
        if first != Some(up) {
            nav.gravity.push((volume.into(), up));
        }
        if nav.facing != Facing::All {
            nav.facing = Facing::One(up);
        }
        (nav.route, nav.seen) = (None, None);
        nav.ends.clear();
        self.read_nets();
    }

    /// [`App::nav_scene`] with gravity as the views show it.
    /// The map is not what it was when that mesh was scouted.
    pub(crate) fn nav_map_since(&mut self, m: &fio_nav::Mesh) -> bool {
        if m.stamp.is_empty() || self.owner.away() || self.playing() {
            return false;
        }
        let scene = self.nav_scene();
        let nav = &mut self.ui.nav;
        if !matches!(&nav.stamp, Some((of, _)) if Arc::ptr_eq(of, &scene)) {
            let stamp = fio_nav::scouted::stamp(&scene);
            nav.stamp = Some((scene, stamp));
        }
        nav.stamp.as_ref().is_some_and(|(_, now)| *now != m.stamp)
    }

    pub(crate) fn nav_scene_shown(&mut self) -> Arc<Scene> {
        let scene = self.nav_scene();
        let nav = &mut self.ui.nav;
        if nav.gravity.is_empty() {
            return scene;
        }
        match &nav.turned {
            Some((of, as_, s)) if Arc::ptr_eq(of, &scene) && *as_ == nav.gravity => s.clone(),
            _ => {
                let s = Arc::new(scene.once_turned(&nav.gravity));
                nav.turned = Some((scene, nav.gravity.clone(), s.clone()));
                s
            }
        }
    }

    /// The map's walls, doors and portals, read again when it changed.
    pub(crate) fn nav_scene(&mut self) -> Arc<Scene> {
        let seen = self.nav_seen();
        // (Not when only the navigation did.)
        let key = seen.1;
        if let Some((k, s)) = &self.ui.nav.scene {
            if *k == key || self.owner.away() {
                return s.clone();
            }
        }
        let ground = self
            .scene
            .terrain
            .ground
            .source()
            .filter(|_| !self.scene.terrain.hidden);
        let terrain = ground.map(|s| s.set.clone() as Arc<dyn fio_physics::Terrain>);
        let mut s = Scene::of(&self.ed.world, terrain);
        s.furnish(furniture(&self.ed.world, &mut Assets::new(&self.root)));
        let s = Arc::new(s);
        self.ui.nav.scene = Some((key, s.clone()));
        s
    }

    fn advise(&mut self, seen: Seen, now: f64, ctx: &egui::Context) {
        let nav = &mut self.ui.nav;
        if let Some(work) = &nav.work {
            match work.try_recv() {
                Ok(found) => {
                    let old = nav.advice.get(nav.at).map(|s| s.key.clone());
                    nav.at = old
                        .and_then(|k| found.iter().position(|s| s.key == k))
                        .unwrap_or(nav.at.min(found.len().saturating_sub(1)));
                    nav.advice = found;
                    nav.work = None;
                }
                Err(TryRecvError::Empty) => ctx.request_repaint_after_secs(0.05),
                Err(TryRecvError::Disconnected) => nav.work = None,
            }
        }
        if nav.advised == Some(seen) || nav.hold.is_some() {
            return;
        }
        let first = nav.advised.is_none();
        match nav.changed {
            Some((was, since))
                if was == seen && (now - since >= SETTLE || first) && nav.work.is_none() =>
            {
                (nav.advised, nav.changed) = (Some(seen), None);
                let doc = self.nav_doc();
                let scene = self.nav_scene();
                let chains = fio_nav::patrols(&self.ed.world);
                let stuck = self.ui.nav.stuck.clone();
                let missed = self.ui.nav.missed.clone();
                let (say, hear) = std::sync::mpsc::channel();
                let ctx = ctx.clone();
                std::thread::spawn(move || {
                    // The floors nobody got to come first.
                    let mut all: Vec<Suggestion> = missed.iter().flat_map(|(mesh, not)| fio_nav::missed::told(&doc, mesh, not)).collect();
                    let roofs = all.iter().filter(|s| s.tone == fio_nav::Tone::Note).cloned().collect::<Vec<_>>();
                    all.retain(|s| s.tone != fio_nav::Tone::Note);
                    all.extend(fio_nav::suggest(&doc, &scene, &chains, &stuck));
                    all.extend(roofs);
                    let _ = say.send(all);
                    ctx.request_repaint();
                });
                self.ui.nav.work = Some(hear);
            }
            Some((was, _)) if was == seen => {}
            _ => nav.changed = Some((seen, now)),
        }
        ctx.request_repaint_after_secs(SETTLE as f32 / 4.0);
    }

    /// The suggestion pointed at.
    pub(crate) fn nav_told(&self) -> Option<&Suggestion> {
        let nav = &self.ui.nav;
        nav.advice.get(nav.at).filter(|_| {
            nav.open
                && !nav.quiet
                && nav.picked.is_empty()
                && nav.tool == Tool::Select
                && nav.join.is_none()
        })
    }

    /// Point at a suggestion, and show the place in every view.
    pub(crate) fn nav_tell(&mut self, i: usize) {
        let Some(s) = self.ui.nav.advice.get(i).cloned() else {
            return;
        };
        let on = if s.chain.is_empty() {
            On::Mesh(s.mesh.clone())
        } else {
            On::Path(PathKind::Patrol, s.chain.clone())
        };
        self.nav_edit_on(on);
        let nav = &mut self.ui.nav;
        (nav.at, nav.quiet, nav.tool) = (i, false, Tool::Select);
        self.nav_frame(&[s.at], 420.0);
    }

    pub(crate) fn nav_step(&mut self, by: isize) {
        let n = self.ui.nav.advice.len();
        if n > 0 {
            let from = if self.nav_told().is_some() {
                self.ui.nav.at as isize + by
            } else {
                self.ui.nav.at as isize
            };
            self.nav_tell(from.rem_euclid(n as isize) as usize);
        }
    }

    /// Have `on` be what is edited.
    pub(crate) fn nav_edit_on(&mut self, on: On) {
        let nav = &mut self.ui.nav;
        if nav.on.as_ref() != Some(&on) {
            nav.picked.clear();
            nav.on = Some(on);
            nav.seen = None;
            (nav.route, nav.join) = (None, None);
        }
    }

    /// The mesh `id` in the Navigation tab, chosen, and all of it in view:
    /// from the Scene Hierarchy.
    pub(crate) fn nav_open_mesh(&mut self, id: &str) {
        if !(self.ui.nav.open && self.ui.nav.tab) {
            self.open_navigation(true);
        }
        self.nav_edit_on(On::Mesh(id.into()));
        self.ui.nav.picked.clear();
        let nav = self.nav_doc();
        let nodes = nav.mesh(id).into_iter().flat_map(|m| &m.nodes);
        let places: Vec<P3> = nodes.map(|n| n.pos).collect();
        self.nav_frame(&places, 420.0);
    }

    /// Carry out the suggestion pointed at.
    pub(crate) fn nav_take(&mut self, i: usize) {
        let Some(s) = self.ui.nav.advice.get(i).cloned() else {
            return;
        };
        let done = match &s.fix {
            Fix::MoveStop { stop, to } => {
                self.path_edit(PathEdit::Move {
                    stops: vec![(stop.clone(), *to)],
                    run: 0,
                });
                true
            }
            Fix::AddStops { after, at } => {
                self.path_edit(PathEdit::Add {
                    after: after.clone(),
                    at: at.clone(),
                });
                true
            }
            _ => self.nav_edit(s.button, 0, |nav| fio_nav::apply(nav, &s, &mut OsUuids)),
        };
        if done {
            self.ui.status = format!("Navigation: {}", s.title);
            self.nav_forget(i);
        }
    }

    /// Not to be told again, for this map.
    pub(crate) fn nav_ignore(&mut self, i: usize) {
        let Some(key) = self.ui.nav.advice.get(i).map(|s| s.key.clone()) else {
            return;
        };
        let done = self.nav_edit("Ignore suggestion", 0, |nav| {
            nav.ignored.push(key);
            true
        });
        if done {
            self.nav_forget(i);
        }
    }

    /// Gone from the list at once; the map is looked over again after.
    fn nav_forget(&mut self, i: usize) {
        let nav = &mut self.ui.nav;
        nav.advice.remove(i);
        nav.at = nav.at.min(nav.advice.len().saturating_sub(1));
    }

    /// Bring places into the middle of every view; the 3D view looks at them
    /// from where nothing is in the way, if there is such a place.
    pub(crate) fn nav_frame(&mut self, places: &[P3], back: f64) {
        let Some(first) = places.first() else { return };
        let (mut lo, mut hi) = (*first, *first);
        for p in places {
            for k in 0..3 {
                (lo[k], hi[k]) = (lo[k].min(p[k]), hi[k].max(p[k]));
            }
        }
        let mid: P3 = std::array::from_fn(|k| (lo[k] + hi[k]) * 0.5);
        for (i, kind) in ViewKind::ALL.iter().enumerate() {
            let (a1, a2) = kind.axes();
            let least = f64::from(self.ui.view2d_least[i]);
            let v = &mut self.ui.views[i];
            v.center = [mid[a1], mid[a2]];
            let wide = (hi[a1] - lo[a1]).max(hi[a2] - lo[a2]).max(1.0);
            if least > 0.0 {
                // As near as it is, unless that is too near or too far off.
                v.zoom = v.zoom.clamp(
                    0.25f64.min(least * 0.8 / wide),
                    least * 0.8 / wide.max(80.0),
                );
            }
            self.ui.framed[i] = true;
        }
        // One place, or several: then along the longest leg, from behind it,
        // as whoever walks it sees it. (From far enough off to see them all
        // there is mostly only a roof.)
        let long = places
            .windows(2)
            .max_by(|a, b| fio_nav::distance(a[0], a[1]).total_cmp(&fio_nav::distance(b[0], b[1])));
        let (eye, mid) = match long
            .map(|w| (w[0], w[1]))
            .filter(|(a, b)| (b[0] - a[0]).hypot(b[2] - a[2]) > 16.0)
        {
            Some((a, b)) => (
                self.nav_behind(a, b),
                std::array::from_fn(|k| a[k] + (b[k] - a[k]) * 0.5),
            ),
            None => (
                self.nav_before(mid)
                    .unwrap_or_else(|| self.nav_eye(mid, back)),
                mid,
            ),
        };
        let to = fio_math::DVec3::from_array(mid) - eye;
        self.cam.pos = [eye.x as f32, eye.y as f32, eye.z as f32];
        self.cam.yaw = to.z.atan2(to.x) as f32;
        self.cam.pitch = to.y.atan2((to.x * to.x + to.z * to.z).sqrt()) as f32;
        self.request_redraw();
    }

    /// Over and behind `a`, for a look towards `b`.
    fn nav_behind(&mut self, a: P3, b: P3) -> fio_math::DVec3 {
        let from = fio_math::DVec3::new(a[0], a[1] + 50.0, a[2]);
        let d = fio_math::DVec3::new(a[0] - b[0], 0.0, a[2] - b[2]).normalize_or_zero();
        let d = (d + fio_math::DVec3::Y * 0.2).normalize_or_zero();
        let clear = self.surface_at(from, d).map_or(150.0, |(p, _)| {
            ((p - from).length() - 12.0).clamp(0.0, 150.0)
        });
        from + d * clear
    }

    /// Look at the portal of these two that is further off: `portal`, and the
    /// one it leads to; at the link's end itself where they are gone.
    pub(crate) fn nav_other_side(&mut self, portal: &str, ends: (P3, P3)) {
        let known = fio_nav::scene::portals_of(&self.ed.world);
        let at = |id: &str| known.iter().find(|p| p.id == id);
        let pair = at(portal).and_then(|p| Some((p.pos, at(p.to.as_deref()?)?.pos)));
        let (a, b) = pair.unwrap_or(ends);
        let near = |p: P3| fio_nav::distance(p, self.cam.pos.map(f64::from));
        let to = if near(a) < near(b) { b } else { a };
        self.nav_frame(&[to], 420.0);
    }

    /// In front of the portal that is at `mid`, a little to one side, if one
    /// is and there is room.
    fn nav_before(&mut self, mid: P3) -> Option<fio_math::DVec3> {
        let known = fio_nav::scene::portals_of(&self.ed.world);
        let n = known
            .iter()
            .find(|p| fio_nav::distance(p.pos, mid) < 1.0)?
            .normal;
        let from = fio_math::DVec3::from_array(mid);
        let n = fio_math::DVec3::from_array(n);
        let side = fio_math::DVec3::new(-n.z, 0.3, n.x);
        let room = [0.4, -0.4, 0.0].map(|by| {
            let d = (n + side * by).normalize_or_zero();
            let clear = self.surface_at(from + n * 4.0, d).map_or(300.0, |(p, _)| {
                ((p - from).length() - 12.0).clamp(0.0, 300.0)
            });
            (clear, from + d * clear)
        });
        room.into_iter()
            .reduce(|a, b| if b.0 > a.0 + 20.0 { b } else { a })
            .filter(|r| r.0 > 90.0)
            .map(|r| r.1)
    }

    /// Where to look at `mid` from, `far` away: of eight ways round and a
    /// little up, the clearest, the one nearest to how the view is turned
    /// before the rest.
    fn nav_eye(&mut self, mid: P3, far: f64) -> fio_math::DVec3 {
        let f = self.cam.forward();
        let now = f64::from(f[2]).atan2(f64::from(f[0])) + std::f64::consts::PI;
        let from = fio_math::DVec3::new(mid[0], mid[1] + 24.0, mid[2]);
        let mut best = (0.0, from);
        // (Under a low ceiling the way up is short: level, then.)
        for (up, i) in [0.42, 0.04]
            .into_iter()
            .flat_map(|up| (0..8).map(move |i| (up, i)))
        {
            if up < 0.1 && i == 0 && best.0 > 150.0 {
                break;
            }
            let turn = f64::from([0, 1, -1, 2, -2, 3, -3, 4][i]) * std::f64::consts::FRAC_PI_4;
            let a = now + turn;
            let d = fio_math::DVec3::new(a.cos(), up, a.sin()).normalize_or_zero();
            let clear = self
                .surface_at(from, d)
                .map_or(far, |(p, _)| ((p - from).length() - 12.0).clamp(0.0, far));
            if clear > best.0 + 40.0 {
                best = (clear, from + d * clear);
            }
        }
        best.1
    }

    /// A new mesh, in a colour not used yet.
    pub(crate) fn nav_new_mesh(&mut self) {
        let doc = self.nav_doc();
        let colour = NEW_MESH
            .into_iter()
            .find(|c| doc.meshes.iter().all(|m| m.colour != *c))
            .unwrap_or(NEW_MESH[doc.meshes.len() % NEW_MESH.len()]);
        let name = (1..).map(|n| {
            if n == 1 {
                "New mesh".to_string()
            } else {
                format!("New mesh {n}")
            }
        });
        let name = name
            .into_iter()
            .find(|n| doc.meshes.iter().all(|m| m.name != *n))
            .unwrap_or_default();
        let id = fio_format::ids::UuidSource::uuid4(&mut OsUuids);
        let made = self.nav_edit("New mesh", 0, |nav| {
            nav.meshes.push(fio_nav::Mesh::new(
                id.clone(),
                &name,
                colour,
                64.0,
                96.0,
                18.0,
            ));
            true
        });
        if made {
            self.nav_edit_on(On::Mesh(id));
        }
    }

    /// A new patrol or mover path: the next presses add its stops.
    pub(crate) fn nav_new_path(&mut self, kind: PathKind) {
        self.nav_edit_on(On::Path(kind, String::new()));
        self.ui.nav.tool = Tool::AddNode;
        let to = self.nav_takers(kind).len();
        self.ui.status = match (kind, to) {
            (PathKind::Patrol, 0) => "New patrol: press where its stops go (select a monster first to give it the patrol)".into(),
            (PathKind::Mover, 0) => "New mover path: press where its stops go (select a mover first to give it the path)".into(),
            _ => "Press where its stops go: what is selected takes it".into(),
        };
    }

    /// What is selected in the map that could take a path of `kind`.
    pub(crate) fn nav_takers(&self, kind: PathKind) -> Vec<ObjectRef> {
        let takes = |o: &ObjectRef| {
            fio_editor::paths::start_key(&self.ed.world, *o).is_some_and(|(k, _)| k == kind)
        };
        self.ed.selection.iter().copied().filter(takes).collect()
    }
}

impl NavUi {
    pub fn net(&self) -> Option<&Net> {
        let on = self.on.as_ref()?;
        self.nets.iter().find(|n| n.on == *on)
    }

    /// The patrol or mover path being edited.
    pub fn path(&self) -> Option<&Path> {
        match &self.on {
            Some(On::Path(_, id)) => self.paths.iter().find(|p| p.id() == id),
            _ => None,
        }
    }

    pub fn dots(&self) -> Vec<String> {
        self.picked
            .iter()
            .filter_map(|p| {
                if let Pick::Dot(id) = p {
                    Some(id.clone())
                } else {
                    None
                }
            })
            .collect()
    }

    pub fn lines(&self) -> Vec<String> {
        self.picked
            .iter()
            .filter_map(|p| {
                if let Pick::Line(id) = p {
                    Some(id.clone())
                } else {
                    None
                }
            })
            .collect()
    }

    /// The map as it was last read, if it was.
    pub fn scene_now(&self) -> Option<&Scene> {
        self.scene.as_ref().map(|s| &*s.1)
    }

    /// Something else that suggestions come from has changed.
    pub fn advise_anew(&mut self) {
        self.advised = None;
    }

    pub fn stale(&mut self) {
        self.seen = None;
    }
}
