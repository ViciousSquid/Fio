//! Navigation's tools in the 2D and 3D views, while its bar is up: nodes,
//! stops and links chosen, dragged, bent, joined and deleted, all as undo
//! steps. What is not theirs (a click on nothing) still selects in the map.

use egui::{Color32, Pos2};
use fio_editor::paths::{PathEdit, PathKind};
use fio_editor::{navigation as edits, Command, ViewKind};
use fio_format::ids::OsUuids;
use fio_math::DVec3;
use fio_nav::{turn, Foot, Link, LinkKind, Mesh, Scene, P3};

use crate::nav_draw::{middle_under, under, Space};
use crate::nav_ui::{Drag, Hold, Join, Menu, On, Pick, Tool, STOP_UP};
use crate::App;

/// A press moved this far is a drag.
const DRAG_PX: f32 = 4.0;
/// A flyer's node is put this far over the floor pointed at.
const FLY_UP: f64 = 96.0;
/// The nearest a link let go over a portal's front node takes that node.
const PORTAL_REACH: f64 = 96.0;

impl App {
    /// Whether navigation's tools have the views.
    pub(crate) fn nav_on(&self) -> bool {
        self.ui.nav.open && !self.playing()
    }

    /// The left and right buttons in one view. Whether navigation has the
    /// left one (always, while its tools have the views).
    pub(crate) fn nav_input(&mut self, ui: &egui::Ui, space: Space, resp: &egui::Response) -> bool {
        if !self.nav_on() {
            return false;
        }
        let view = self.nav_view_of(&space);
        let (at, pressed, down, m) =
            ui.input(|i| (i.pointer.latest_pos(), i.pointer.primary_pressed(), i.pointer.primary_down(), i.modifiers));
        let cover = self.ui.nav.covered.clone();
        let covered = |p: Pos2| cover.iter().any(|r| r.contains(p));
        let over = resp.contains_pointer() && at.is_some_and(|p| space.rect().contains(p) && !covered(p)) && !self.looking();
        if let Some(p) = at {
            if resp.secondary_clicked() && over {
                self.nav_right_click(&space, p);
            }
            // (Where it went down: a slow frame may have it elsewhere by now.)
            let from = ui.input(|i| i.pointer.press_origin()).unwrap_or(p);
            let ours = space.rect().contains(from) && !covered(from) && ui.ctx().layer_id_at(from) == Some(resp.layer_id) && !self.looking();
            if ours && pressed && self.ui.nav.hold.is_none() && self.ui.nav.menu.is_none() {
                self.nav_press(&space, view, from, m.shift || m.command || m.ctrl);
            }
            if self.ui.nav.hold.as_ref().is_some_and(|h| h.view == view) {
                if down {
                    self.nav_drag(&space, p, ui.ctx());
                } else {
                    self.nav_release(&space, p);
                }
            }
            if over && self.ui.nav.hold.is_none() {
                let hit = self.nav_under(&space, p);
                let icon = match (&hit, self.ui.nav.tool) {
                    (Some(_), Tool::Select | Tool::AddLink) => egui::CursorIcon::PointingHand,
                    (_, Tool::Select) => egui::CursorIcon::Default,
                    _ => egui::CursorIcon::Crosshair,
                };
                ui.ctx().set_cursor_icon(icon);
            }
        } else if !down && self.ui.nav.hold.as_ref().is_some_and(|h| h.view == view) {
            self.ui.nav.hold = None;
        }
        true
    }

    /// What is under the pointer: of what is edited first, then of the rest
    /// shown.
    fn nav_under(&self, space: &Space, p: Pos2) -> Option<(On, Pick)> {
        let nav = &self.ui.nav;
        let edited = nav.net();
        let rest = nav.nets.iter().filter(|n| n.visible && edited.is_none_or(|e| e.on != n.on));
        edited.into_iter().chain(rest).find_map(|n| Some((n.on.clone(), under(n, space, p)?)))
    }

    fn nav_press(&mut self, space: &Space, view: usize, p: Pos2, add: bool) {
        self.ui.nav.join = None;
        let tool = self.ui.nav.tool;
        let mut hit = self.nav_under(space, p);
        if tool != Tool::Select {
            // The others work on what is edited.
            hit = hit.filter(|(on, _)| self.ui.nav.on.as_ref() == Some(on));
        }
        let run = self.nav_run();
        let hold = |app: &mut App, drag| app.ui.nav.hold = Some(Hold { view, from: p, run, drag });
        match tool {
            Tool::Select => {
                let nav = &self.ui.nav;
                if let (Some(net), [Pick::Line(l)]) = (nav.net(), &nav.picked[..]) {
                    if middle_under(net, l, space, p) {
                        let line = l.clone();
                        return hold(self, Drag::Middle { line });
                    }
                }
                let Some((on, pick)) = hit else {
                    return hold(self, Drag::Box { from: p, add });
                };
                self.nav_edit_on(on);
                if self.ui.nav.net().is_none() {
                    self.read_nets();
                }
                let picked = &mut self.ui.nav.picked;
                if add {
                    if let Some(i) = picked.iter().position(|x| *x == pick) {
                        picked.remove(i);
                        return;
                    }
                    picked.push(pick.clone());
                } else if !picked.contains(&pick) {
                    *picked = vec![pick.clone()];
                }
                if let Pick::Dot(id) = pick {
                    let nav = &self.ui.nav;
                    let mut ids = nav.dots();
                    ids.sort_by_key(|x| *x != id);
                    let was = nav.net().map(|n| ids.iter().filter_map(|i| Some((i.clone(), n.dot(i)?.pos))).collect());
                    hold(self, Drag::Dots { was: was.unwrap_or_default(), moved: false });
                }
            }
            Tool::AddNode => match hit {
                Some((_, Pick::Line(l))) => {
                    if let Some(at) = self.nav_place(space, p, None) {
                        self.nav_split(&l, at, run);
                    }
                }
                Some((_, pick)) => self.ui.nav.picked = vec![pick],
                None => {
                    if let Some(at) = self.nav_place(space, p, None) {
                        self.nav_add_dot(at);
                    }
                }
            },
            Tool::AddLink => {
                if let Some((_, Pick::Dot(from))) = hit {
                    if let Some(to) = self.ui.nav.net().and_then(|n| n.dot(&from)).map(|d| d.pos) {
                        hold(self, Drag::Link { from, to, over: None });
                    }
                }
            }
            Tool::TestRoute => {
                if let Some(at) = self.nav_place(space, p, None) {
                    let nav = &mut self.ui.nav;
                    if nav.ends.len() > 1 {
                        nav.ends.clear();
                    }
                    let foot = self.nav_stand(at);
                    let nav = &mut self.ui.nav;
                    nav.ends.push(foot);
                    nav.route = None;
                    self.nav_test();
                }
            }
        }
    }

    fn nav_drag(&mut self, space: &Space, p: Pos2, ctx: &egui::Context) {
        let Some(mut h) = self.ui.nav.hold.take() else { return };
        let far = (p - h.from).length() > DRAG_PX;
        match &mut h.drag {
            Drag::Dots { was, moved } if *moved || far => {
                let first = was.first().cloned();
                if let Some((to, (_, from))) = self.nav_place(space, p, first.as_ref().map(|f| f.1)).zip(first) {
                    *moved = true;
                    let by: P3 = std::array::from_fn(|k| to[k] - from[k]);
                    let all: Vec<(String, P3)> =
                        was.iter().map(|(id, at)| (id.clone(), std::array::from_fn(|k| at[k] + by[k]))).collect();
                    self.nav_move(&all, h.run);
                }
            }
            Drag::Middle { line } if far => {
                if let Some(at) = self.nav_place(space, p, None) {
                    if let Some(id) = self.nav_split(line, at, h.run) {
                        h.drag = Drag::Dots { was: vec![(id, at)], moved: true };
                    }
                }
            }
            Drag::Link { from, to, over } => {
                *over = match self.nav_under(space, p) {
                    Some((on, Pick::Dot(id))) if self.ui.nav.on.as_ref() == Some(&on) && id != *from => Some(id),
                    _ => None,
                };
                let dot = over.as_ref().and_then(|id| self.ui.nav.net()?.dot(id).map(|d| d.pos));
                if let Some(at) = dot.or_else(|| self.nav_place(space, p, Some(*to))) {
                    *to = at;
                }
            }
            _ => {}
        }
        self.ui.nav.hold = Some(h);
        ctx.request_repaint();
    }

    fn nav_release(&mut self, space: &Space, p: Pos2) {
        let Some(h) = self.ui.nav.hold.take() else { return };
        let far = (p - h.from).length() > DRAG_PX;
        match h.drag {
            Drag::Dots { was, moved: true } => {
                // Its links may go through something else now.
                let ids: Vec<String> = was.into_iter().map(|w| w.0).collect();
                let scene = self.nav_scene_shown();
                self.mesh_edit("Move node", h.run, |m| read_links(m, &scene, &ids).then_some(()));
            }
            Drag::Link { from, to, over } if far => self.nav_join_to(&from, over, to, space, p),
            Drag::Box { from, add } => {
                let picked = &mut self.ui.nav.picked;
                if !add {
                    picked.clear();
                }
                if !far {
                    self.nav_click_through(space, p, add);
                    return;
                }
                let r = egui::Rect::from_two_pos(from, p);
                let nav = &mut self.ui.nav;
                let Some(net) = nav.net() else { return };
                let inside = |at: P3| space.at(at).is_some_and(|q| r.contains(q));
                let mut found: Vec<Pick> = net.dots.iter().filter(|d| inside(d.pos)).map(|d| Pick::Dot(d.id.clone())).collect();
                found.retain(|p| !nav.picked.contains(p));
                nav.picked.extend(found);
            }
            _ => {}
        }
    }

    /// A click on nothing of navigation's is the map's: it selects there, so
    /// that a monster or a mover can be given a path.
    fn nav_click_through(&mut self, space: &Space, p: Pos2, add: bool) {
        match space {
            Space::Flat { view, kind, rect } => {
                let c = rect.center();
                let at = view.to_world([f64::from(c.x), f64::from(c.y)], [f64::from(p.x), f64::from(p.y)]);
                let hit = self.ed.hit_2d(*kind, at, view.zoom);
                self.nav_select(hit, add);
            }
            Space::Deep { cam, rect } => {
                let q = [f64::from(p.x - rect.min.x), f64::from(p.y - rect.min.y)];
                let hit = self.ed.nearest_3d(cam, q).map(|h| h.0);
                self.nav_select(hit, add);
            }
        }
    }

    fn nav_select(&mut self, hit: Option<fio_world::ObjectRef>, add: bool) {
        let mut all = if add { self.ed.selection.clone() } else { Vec::new() };
        if let Some(o) = hit {
            if let Some(i) = all.iter().position(|x| *x == o) {
                all.remove(i);
            } else {
                all.push(o);
            }
        }
        self.edit(Command::Select(all));
    }

    /// The place in the world the pointer is at, for a node or stop: on the
    /// floor there, a stop as far above it as stops are, a mover's stop
    /// where the pointer is. `from`: where the one in hand was.
    fn nav_place(&mut self, space: &Space, p: Pos2, from: Option<P3>) -> Option<P3> {
        let nav = &self.ui.nav;
        let mover = matches!(nav.on, Some(On::Path(PathKind::Mover, _)));
        let stop = matches!(nav.on, Some(On::Path(..)));
        let flies = !stop && nav.net().is_some_and(|n| n.flies);
        // As high as the one in hand, chosen or nearest is.
        let chosen = nav.picked.iter().find_map(|k| if let Pick::Dot(id) = k { nav.net()?.dot(id).map(|d| d.pos) } else { None });
        let level = from.or(chosen);
        match space {
            Space::Deep { cam, rect } => {
                let q = [f64::from(p.x - rect.min.x), f64::from(p.y - rect.min.y)];
                let (o, d) = cam.ray(q);
                if let Some(y) = level.filter(|_| mover || flies).map(|l| l[1]) {
                    // Along its own height, where that is in view.
                    let t = (y - o.y) / d.y;
                    if d.y.abs() > 0.02 && t > 0.0 && t < 8192.0 {
                        let at = o + d * t;
                        return Some(self.nav_snap([at.x, y, at.z]));
                    }
                }
                let (at, n) = self.surface_at(o, d)?;
                // A wall or a ceiling that gravity makes the floor.
                let there = self.nav_stand(at.to_array());
                if !stop && !flies && there.up != 0 && DVec3::from_array(turn::UPS[usize::from(there.up)]).dot(n) > 0.6 {
                    let own = self.nav_snap(turn::local(there.up, there.at));
                    return Some(turn::world(there.up, own));
                }
                let mut at = if n.y > 0.6 { at } else { at + n * 32.0 };
                if n.y <= 0.6 {
                    at = self.surface_at(at, -DVec3::Y)?.0;
                }
                let up = if flies { FLY_UP } else if stop { STOP_UP } else { 0.0 };
                let at = self.nav_snap([at.x, at.y, at.z]);
                Some([at[0], at[1] + up, at[2]])
            }
            Space::Flat { view, kind, rect } => {
                let c = rect.center();
                let w = view.to_world([f64::from(c.x), f64::from(c.y)], [f64::from(p.x), f64::from(p.y)]);
                let w = self.ed.grid.snap2(w);
                let (a, b) = kind.axes();
                let near = level.or_else(|| {
                    let far = |d: &P3| (d[a] - w[0]).powi(2) + (d[b] - w[1]).powi(2);
                    self.ui.nav.net()?.dots.iter().map(|d| d.pos).min_by(|x, y| far(x).total_cmp(&far(y)))
                });
                let mut at = near.unwrap_or([0.0, if stop { STOP_UP } else { 0.0 }, 0.0]);
                (at[a], at[b]) = (w[0], w[1]);
                if mover || flies {
                    return Some(at);
                }
                let up = if stop { STOP_UP } else { 0.0 };
                let scene = self.nav_scene_shown();
                // The floor it is on: a step or a storey's height away at the
                // most from above; else whatever is under.
                let feet = at[1] - up;
                let was = near.filter(|_| !stop).map_or(0, |n| self.nav_stand(n).up);
                if was != 0 {
                    return Some(scene.floor_of(Foot { at, up: was }, 48.0).map_or(at, |f| f.at));
                }
                let look = if *kind == ViewKind::Top && near.is_none() { 4096.0 } else { 48.0 };
                if let Some(y) = scene.floor([at[0], feet, at[2]], look) {
                    at[1] = y + up;
                }
                Some(at)
            }
        }
    }

    /// A place, as somebody of the mesh edited stands there.
    fn nav_stand(&mut self, at: P3) -> Foot {
        let Some(On::Mesh(id)) = self.ui.nav.on.clone() else { return at.into() };
        let scene = self.nav_scene_shown();
        self.nav_doc().mesh(&id).map_or(at.into(), |m| stand(m, &scene, at))
    }

    /// To the grid across the floor, when it is on.
    fn nav_snap(&self, at: P3) -> P3 {
        let s = self.ed.grid.snap2([at[0], at[2]]);
        [s[0], at[1], s[1]]
    }

    fn nav_move(&mut self, all: &[(String, P3)], run: u64) {
        if matches!(self.ui.nav.on, Some(On::Path(..))) {
            self.path_edit(PathEdit::Move { stops: all.to_vec(), run });
        } else {
            let scene = self.nav_scene_shown();
            self.mesh_edit("Move node", run, |m| {
                let body = Mesh { nodes: Vec::new(), links: Vec::new(), ..m.clone() };
                let mut any = false;
                for (id, to) in all {
                    let Some(n) = m.node_mut(id) else { continue };
                    // As gravity has it there; else as it was, where that holds.
                    let mut foot = stand(&body, &scene, *to);
                    let as_was = Foot { at: *to, up: n.up };
                    if foot.up == 0 && n.up != 0 && scene.holds(&body, &fio_nav::Node { pos: *to, ..n.clone() }) {
                        foot = as_was;
                    }
                    if !body.flies() {
                        foot = scene.floor_of(foot, 48.0).unwrap_or(foot);
                    }
                    any |= n.foot() != foot;
                    (n.pos, n.up) = (foot.at, foot.up);
                }
                any.then_some(())
            });
        }
        self.read_nets();
    }

    /// A node, or the path's next stop, at a place.
    fn nav_add_dot(&mut self, at: P3) {
        let foot = self.nav_stand(at);
        let made = match self.ui.nav.on.clone() {
            Some(On::Mesh(_)) => self.mesh_edit("Add node", 0, |m| Some(m.add_node(foot, &mut OsUuids))),
            Some(On::Path(kind, id)) if id.is_empty() => {
                let users = self.nav_takers(kind);
                let id = self.path_edit(PathEdit::New { stops: vec![at], back: false, users }).pop();
                if let Some(id) = &id {
                    if kind == PathKind::Mover {
                        self.ui.nav.for_movers.insert(id.clone());
                    }
                    self.ui.nav.on = Some(On::Path(kind, id.clone()));
                }
                id
            }
            Some(On::Path(kind, _)) => {
                let nav = &self.ui.nav;
                let after = nav.dots().pop().or_else(|| nav.path().and_then(|p| p.stops.last()).map(|s| s.id.clone()));
                let id = after.and_then(|after| self.path_edit(PathEdit::Add { after, at: vec![at] }).pop());
                if let Some(id) = id.iter().find(|_| kind == PathKind::Mover) {
                    self.ui.nav.for_movers.insert(id.clone());
                }
                id
            }
            None => None,
        };
        self.nav_pick_made(made);
    }

    fn nav_pick_made(&mut self, made: Option<String>) {
        if let Some(id) = made {
            self.ui.nav.stale();
            self.read_nets();
            self.ui.nav.picked = vec![Pick::Dot(id)];
        }
    }

    /// A node into a link, or a stop into a leg: its UUID, chosen.
    pub(crate) fn nav_split(&mut self, line: &str, at: P3, run: u64) -> Option<String> {
        let made = if matches!(self.ui.nav.on, Some(On::Path(..))) {
            self.path_edit(PathEdit::Add { after: line.into(), at: vec![at] }).pop()
        } else {
            let foot = self.nav_stand(at);
            self.mesh_edit("Bend link", run, |m| edits::split_link(m, line, foot, &mut OsUuids))
        };
        self.nav_pick_made(made.clone());
        made
    }

    /// A link let go: on a node, a portal, or empty floor (a new node).
    fn nav_join_to(&mut self, from: &str, over: Option<String>, to: P3, space: &Space, p: Pos2) {
        if matches!(self.ui.nav.on, Some(On::Path(..))) {
            match over {
                Some(to) => {
                    self.path_edit(PathEdit::Lead { from: from.into(), to: Some(to) });
                }
                None => {
                    let made = self.path_edit(PathEdit::Add { after: from.into(), at: vec![to] }).pop();
                    self.nav_pick_made(made);
                }
            }
            return;
        }
        let scene = self.nav_scene_shown();
        if over.is_none() {
            if let Some(portal) = self.nav_portal_under(&scene, space, p) {
                self.nav_link_portal(from, &portal, &scene);
                return;
            }
        }
        let made = self.mesh_edit("Add link", 0, |m| {
            let node = over.unwrap_or_else(|| m.add_node(stand(m, &scene, to), &mut OsUuids));
            let had = m.link_between(from, &node).is_some();
            let id = m.add_link(from, &node, &mut OsUuids).filter(|_| !had)?;
            read_link(m, &scene, &id);
            Some((id, node))
        });
        if let Some((id, _)) = made {
            self.read_nets();
            self.ui.nav.picked = vec![Pick::Line(id)];
        }
    }

    /// The portal whose opening is under the pointer.
    fn nav_portal_under(&self, scene: &Scene, space: &Space, at: Pos2) -> Option<String> {
        let near = |p: &fio_nav::scene::Portal| -> bool {
            let corners = crate::nav_draw::portal_corners(p).map(|c| space.at(c));
            let [Some(a), Some(b), Some(c), Some(d)] = corners else { return false };
            let r = egui::Rect::from_points(&[a, b, c, d]);
            r.expand(if space.is_3d() { 0.0 } else { 8.0 }).contains(at)
        };
        scene.portals.iter().filter(|p| p.to.is_some()).find(|p| near(p)).map(|p| p.id.clone())
    }

    /// Link `from` through a portal: to a node on the floor in front of its
    /// partner, there already or new.
    fn nav_link_portal(&mut self, from: &str, portal: &str, scene: &Scene) {
        let Some(there) = scene.portal(portal).and_then(|p| scene.portal(p.to.as_deref()?)) else { return };
        let out = scene.portal_front(there);
        let made = self.mesh_edit("Link through portal", 0, |m| {
            let near = m.nearest(out).filter(|(n, d)| *d <= PORTAL_REACH && n.id != from).map(|(n, _)| n.id.clone());
            let to = near.unwrap_or_else(|| m.add_node(out, &mut OsUuids));
            let id = m.add_link(from, &to, &mut OsUuids)?;
            let l = m.link_mut(&id)?;
            (l.a, l.b) = (from.to_string(), to);
            (l.kind, l.object, l.one_way) = (LinkKind::Portal, portal.to_string(), false);
            Some(id)
        });
        if let Some(id) = made {
            self.read_nets();
            self.ui.nav.picked = vec![Pick::Line(id)];
        }
    }

    /// Delete what is chosen. A node between two others is asked about: are
    /// they to be joined?
    pub(crate) fn nav_delete(&mut self) -> bool {
        let nav = &self.ui.nav;
        let (dots, lines) = (nav.dots(), nav.lines());
        if dots.is_empty() && lines.is_empty() {
            return false;
        }
        if matches!(nav.on, Some(On::Path(..))) {
            // A path goes on past a stop taken out: that is what makes it one.
            if !dots.is_empty() {
                self.path_edit(PathEdit::Remove { stops: dots, join: true });
            } else if let Some(from) = lines.into_iter().next() {
                self.path_edit(PathEdit::Lead { from, to: None });
            }
            self.read_nets();
            return true;
        }
        let doc = self.nav_doc();
        let mesh = match &nav.on {
            Some(On::Mesh(id)) => doc.mesh(id),
            _ => None,
        };
        let join = mesh.filter(|_| dots.len() == 1 && lines.is_empty()).and_then(|m| match &edits::neighbours(m, &dots[0])[..] {
            [a, b] if m.link_between(a, b).is_none() => {
                Some(Join { mesh: m.id.clone(), a: a.clone(), b: b.clone(), at: m.node(&dots[0])?.pos })
            }
            _ => None,
        });
        let what = if dots.is_empty() { "Delete link" } else { "Delete node" };
        self.mesh_edit(what, 0, |m| {
            let mut any = false;
            for id in &lines {
                any |= m.remove_link(id);
            }
            for id in &dots {
                any |= m.remove_node(id);
            }
            any.then_some(())
        });
        self.read_nets();
        self.ui.nav.join = join;
        true
    }

    /// Join the neighbours of a node just deleted.
    pub(crate) fn nav_join(&mut self) {
        let Some(j) = self.ui.nav.join.take() else { return };
        let scene = self.nav_scene_shown();
        let made = self.mesh_edit("Join nodes", 0, |m| {
            let id = m.add_link(&j.a, &j.b, &mut OsUuids)?;
            read_link(m, &scene, &id);
            Some(id)
        });
        self.read_nets();
        self.ui.nav.picked = made.into_iter().map(Pick::Line).collect();
    }

    /// Test route: the way between the two places, or that there is none.
    pub(crate) fn nav_test(&mut self) {
        let (Some(On::Mesh(mesh)), [from, to]) = (self.ui.nav.on.clone(), &self.ui.nav.ends[..]) else { return };
        let (from, to) = (*from, *to);
        let scene = self.nav_scene_shown();
        let found = fio_nav::route(&self.nav_doc(), &mesh, from, to, &scene);
        self.ui.status = match &found {
            None => "Test route: there is no way there".into(),
            Some(r) => {
                let needs = if r.needs.is_empty() { String::new() } else { format!(", needs {}", r.needs.join(", ")) };
                format!("Test route: {:.0} units, {}{needs}", r.length, crate::nav_ui::count(r.links.len(), "link"))
            }
        };
        self.ui.nav.route = Some(found);
    }

    fn nav_right_click(&mut self, space: &Space, p: Pos2) {
        self.ui.nav.menu = None;
        let Some((on, pick)) = self.nav_under(space, p) else { return };
        self.nav_edit_on(on);
        self.read_nets();
        if !self.ui.nav.picked.contains(&pick) {
            self.ui.nav.picked = vec![pick.clone()];
        }
        let Some(place) = self.nav_middle(&pick) else { return };
        self.ui.nav.menu = Some(Menu { at: p, pick, place, fresh: true });
    }

    /// The middle of a link or leg; where a dot is.
    pub(crate) fn nav_middle(&self, pick: &Pick) -> Option<P3> {
        let net = self.ui.nav.net()?;
        match pick {
            Pick::Dot(id) => net.dot(id).map(|d| d.pos),
            Pick::Line(id) => {
                let (a, b) = net.ends(net.line(id)?);
                Some(std::array::from_fn(|k| (a[k] + b[k]) * 0.5))
            }
        }
    }

    /// The menu of the node or link right-clicked.
    pub(crate) fn nav_menu(&mut self, ctx: &egui::Context) {
        let Some(menu) = self.ui.nav.menu.clone() else { return };
        let (mut open, mut hit) = (true, false);
        egui::Popup::new(egui::Id::NULL.with("nav-menu"), ctx.clone(), menu.at, egui::LayerId::background())
            .kind(egui::PopupKind::Menu)
            .layout(egui::Layout::top_down_justified(egui::Align::Min))
            .open_bool(&mut open)
            .show(|ui| {
                crate::qt::menu(ui);
                ui.set_width(190.0);
                hit = self.nav_menu_rows(ui, &menu);
                crate::qt::menu_strip(ui, crate::qt::MENU_STRIP);
            });
        let nav = &mut self.ui.nav;
        if hit || (!open && !menu.fresh) {
            nav.menu = None;
        } else if let Some(m) = &mut nav.menu {
            m.fresh = false;
        }
    }

    /// Whether one was clicked.
    fn nav_menu_rows(&mut self, ui: &mut egui::Ui, menu: &Menu) -> bool {
        let done = std::cell::Cell::new(false);
        let row = |ui: &mut egui::Ui, text: &str| {
            let button = egui::Button::new(text);
            let hit = ui.add(if text.starts_with("Delete") { button.shortcut_text("Del") } else { button }).clicked();
            done.set(done.get() || hit);
            hit
        };
        let path = matches!(self.ui.nav.on, Some(On::Path(..)));
        let doc = self.nav_doc();
        let mesh = match &self.ui.nav.on {
            Some(On::Mesh(id)) => doc.mesh(id),
            _ => None,
        };
        match &menu.pick {
            Pick::Line(id) if path => {
                if row(ui, "Add stop in the middle") {
                    self.nav_split(id, menu.place, 0);
                }
                if row(ui, "Turn the path round") {
                    self.nav_reverse();
                }
                ui.separator();
                if row(ui, "End the path here") {
                    self.path_edit(PathEdit::Lead { from: id.clone(), to: None });
                }
            }
            Pick::Dot(id) if path => {
                if row(ui, "Lead on to...") {
                    self.nav_start_link();
                }
                if row(ui, "Turn the path round") {
                    self.nav_reverse();
                }
                if row(ui, "Show in Properties") {
                    self.nav_show_stop(id);
                }
                ui.separator();
                if row(ui, "Delete stop") {
                    self.nav_delete();
                }
            }
            Pick::Line(id) => {
                let Some(l) = mesh.and_then(|m| m.link(id)).cloned() else { return true };
                if l.kind != LinkKind::Portal {
                    if row(ui, "Add node in the middle") {
                        self.nav_split(id, menu.place, 0);
                    }
                    let mut to = l.clone();
                    ui.menu_button("One way", |ui| done.set(one_way_rows(ui, &mut to) || done.get()));
                    ui.menu_button(format!("Kind: {}", l.kind.label().to_lowercase()), |ui| done.set(kind_rows(ui, &mut to) || done.get()));
                    ui.menu_button("Needs a key", |ui| done.set(key_rows(ui, &mut to, &self.nav_keys()) || done.get()));
                    self.nav_put_link(to);
                }
                if row(ui, if l.on { "Turn off" } else { "Turn on" }) {
                    self.nav_put_link(Link { on: !l.on, ..l });
                }
                ui.separator();
                if row(ui, "Delete link") {
                    self.nav_delete();
                }
            }
            Pick::Dot(id) => {
                let Some(m) = mesh else { return true };
                let links: Vec<&Link> = m.links.iter().filter(|l| l.a == *id || l.b == *id).collect();
                if row(ui, "Link to...") {
                    self.nav_start_link();
                }
                ui.add_enabled_ui(links.len() == 2, |ui| {
                    if row(ui, "Take out, join its neighbours") && self.nav_delete() {
                        self.nav_join();
                    }
                });
                let on = m.node(id).is_none_or(|n| n.on);
                if row(ui, if on { "Turn off" } else { "Turn on" }) {
                    self.mesh_edit("Turn node on or off", 0, |m| m.node_mut(id).map(|n| n.on = !on));
                }
                ui.separator();
                let others: Vec<(String, String)> = doc.meshes.iter().filter(|o| o.id != m.id).map(|o| (o.id.clone(), o.name.clone())).collect();
                ui.menu_button("Copy to mesh", |ui| {
                    for (to, name) in others {
                        if row(ui, &name) {
                            self.nav_copy(&to);
                        }
                    }
                });
                ui.separator();
                if row(ui, "Delete node") {
                    self.nav_delete();
                }
            }
        }
        done.get()
    }

    /// Add link in hand, for a drag from the node chosen.
    fn nav_start_link(&mut self) {
        self.ui.nav.tool = Tool::AddLink;
    }

    pub(crate) fn nav_reverse(&mut self) {
        let Some(stops) = self.ui.nav.path().map(|p| p.stops.iter().map(|s| s.id.clone()).collect()) else { return };
        self.path_edit(PathEdit::Reverse { stops });
    }

    /// A stop is the map's own PathNode: its Properties.
    pub(crate) fn nav_show_stop(&mut self, id: &str) {
        let t = &self.ed.world.things;
        if let Some(r) = (0..t.len()).find(|&r| &*t.ids[r] == id) {
            let o = fio_world::ObjectRef::Thing(t.handle(r));
            self.edit(Command::Select(vec![o]));
            (self.ui.nav.tab, self.ui.console_tab) = (false, false);
        }
    }

    pub(crate) fn nav_put_link(&mut self, to: Link) {
        let same = self.nav_doc().meshes.iter().any(|m| m.links.contains(&to));
        if !same {
            self.mesh_edit("Change link", 0, |m| m.link_mut(&to.id.clone()).map(|l| *l = to));
        }
    }

    /// The nodes chosen, and the links between them, into another mesh.
    pub(crate) fn nav_copy(&mut self, to: &str) {
        let Some(On::Mesh(from)) = self.ui.nav.on.clone() else { return };
        let ids = self.ui.nav.dots();
        let mut made = Vec::new();
        self.nav_edit("Copy to mesh", 0, |nav| {
            made = edits::copy_nodes(nav, &from, &ids, to, &mut OsUuids);
            !made.is_empty()
        });
        if !made.is_empty() {
            self.nav_edit_on(On::Mesh(to.into()));
            self.read_nets();
            self.ui.nav.picked = made.into_iter().map(Pick::Dot).collect();
        }
    }

    /// The keys the map's doors ask for.
    pub(crate) fn nav_keys(&self) -> Vec<String> {
        let mut keys: Vec<String> = (self.ed.world.brushes.records.iter())
            .filter(|r| r.get("door_needs_key").is_some_and(fio_json::Value::truthy))
            .filter_map(|r| r.get("door_key_name")?.as_str().map(str::to_string))
            .collect();
        keys.sort();
        keys.dedup();
        keys.retain(|k| !k.is_empty());
        keys
    }

    /// The keys while the bar is up: Delete and Esc.
    pub(crate) fn nav_keys_pressed(&mut self, ui: &egui::Ui) {
        if !self.nav_on() {
            return;
        }
        let nav = &self.ui.nav;
        // A scout that is watched: enough of it.
        if nav.watch.on() && nav.hold.is_none() && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            if let Some(next) = &mut self.ui.nav.scout {
                next.unseen = true;
            }
            return self.nav_watch_stop();
        }
        let busy = nav.hold.is_some() || !nav.picked.is_empty() || nav.tool != Tool::Select || nav.join.is_some() || !nav.ends.is_empty();
        if busy && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            let nav = &mut self.ui.nav;
            // The last thing taken up is put down first.
            if nav.hold.take().is_some() || nav.join.take().is_some() || nav.menu.take().is_some() {
            } else if !nav.ends.is_empty() {
                nav.ends.clear();
                nav.route = None;
            } else if nav.tool != Tool::Select {
                nav.tool = Tool::Select;
            } else {
                nav.picked.clear();
            }
        }
        if !self.ui.nav.picked.is_empty() {
            let del = |k| ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, k));
            if del(egui::Key::Delete) || del(egui::Key::Backspace) {
                self.nav_delete();
            }
        }
    }

    /// Its own menu is up in place of the view's.
    pub(crate) fn nav_has_menu(&self) -> bool {
        self.nav_on() && self.ui.nav.menu.is_some()
    }
}

/// Which way gravity pulls whoever stands so, for a button.
pub(crate) fn pull_word(up: u8) -> String {
    let word = turn::gravity_name(up);
    word[..1].to_uppercase() + &word[1..]
}

pub(crate) fn gravity_rows(ui: &mut egui::Ui, up: &mut u8) -> bool {
    for k in 0..turn::UPS.len() as u8 {
        if choice(ui, *up == k, &pull_word(k)) {
            *up = k;
            return true;
        }
    }
    false
}

/// Somebody of the mesh at a place: which way up gravity has them there.
fn stand(m: &Mesh, scene: &Scene, at: P3) -> Foot {
    if m.flies() {
        return at.into();
    }
    scene.foot(at, m.tall)
}

/// What the link goes through now, unless it is told to be a portal.
fn read_link(m: &mut fio_nav::Mesh, scene: &Scene, id: &str) -> bool {
    let Some(l) = m.link(id).cloned() else { return false };
    let now = scene.read_link(m, &l);
    let changed = now != l;
    if let Some(at) = m.link_mut(id) {
        *at = now;
    }
    changed
}

/// The same of every link of these nodes.
fn read_links(m: &mut fio_nav::Mesh, scene: &Scene, nodes: &[String]) -> bool {
    let ids: Vec<String> = m.links.iter().filter(|l| nodes.contains(&l.a) || nodes.contains(&l.b)).map(|l| l.id.clone()).collect();
    ids.iter().fold(false, |any, id| read_link(m, scene, id) || any)
}

fn choice(ui: &mut egui::Ui, on: bool, text: &str) -> bool {
    let hit = ui.selectable_label(on, text).clicked();
    if hit {
        ui.close();
    }
    hit
}

/// Both ways, or one of the two.
pub(crate) fn one_way_rows(ui: &mut egui::Ui, l: &mut Link) -> bool {
    if choice(ui, !l.one_way, "Both ways") {
        l.one_way = false;
        return true;
    }
    if choice(ui, l.one_way, "One way") {
        l.one_way = true;
        return true;
    }
    if choice(ui, false, "One way, the other way round") {
        l.one_way = true;
        std::mem::swap(&mut l.a, &mut l.b);
        return true;
    }
    false
}

pub(crate) fn kind_rows(ui: &mut egui::Ui, l: &mut Link) -> bool {
    // A portal link is made by going through the portal.
    for k in LinkKind::ALL.into_iter().filter(|k| *k != LinkKind::Portal) {
        if choice(ui, l.kind == k, k.label()) {
            l.kind = k;
            l.one_way |= k == LinkKind::Drop;
            return true;
        }
    }
    false
}

pub(crate) fn key_rows(ui: &mut egui::Ui, l: &mut Link, keys: &[String]) -> bool {
    if choice(ui, l.needs.is_empty(), "Nothing") {
        l.needs.clear();
        return true;
    }
    for k in keys.iter().filter(|k| **k != l.needs).chain(Some(&l.needs.clone()).filter(|k| !k.is_empty())) {
        if choice(ui, l.needs == *k, k) {
            l.needs.clone_from(k);
            return true;
        }
    }
    if keys.is_empty() {
        ui.label(egui::RichText::new("No door of this map asks for a key").color(Color32::GRAY));
    }
    false
}
