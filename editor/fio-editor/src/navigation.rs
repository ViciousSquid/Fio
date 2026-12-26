//! The map's navigation (`fio_nav`) in the editor: its document is held
//! beside the World and changed in undo steps like the World's own. It is
//! small, so a step keeps the whole of it before and after, shared.
//!
//! The edits themselves (`App` asks for them as [`crate::Command::Navigation`],
//! the document as it should be) are functions here on a mesh, by UUID.

use std::sync::Arc;

use fio_format::ids::UuidSource;
use fio_nav::{Foot, LinkKind, Mesh, Navigation};

use crate::editor::Editor;
use crate::history::Change;

/// The document at one time; `None`: the map has none.
pub type Held = Option<Arc<Navigation>>;

impl Editor {
    /// Make `to` the map's navigation, as an undo step. Edits of one `run`
    /// (a drag; 0: none) are one step while no other comes between.
    /// Whether it changed anything.
    pub fn set_navigation(&mut self, label: &str, to: Held, run: u64) -> bool {
        if self.navigation == to {
            return false;
        }
        let before = std::mem::replace(&mut self.navigation, to.clone());
        let joins = run != 0 && !self.in_operation() && !self.history.can_redo();
        if let Some(top) = self.history.undo.back_mut().filter(|s| joins && s.run == run) {
            if let [Change::Navigation { after, .. }] = &mut top.changes[..] {
                *after = to;
                self.revision += 1;
                self.history.renumber_top();
                return true;
            }
        }
        self.begin(label);
        self.log(Change::Navigation { before, after: to });
        self.commit();
        if let Some(top) = self.history.undo.back_mut().filter(|_| run != 0) {
            top.run = run;
        }
        true
    }
}

/// `id`'s neighbours in `m`, by its links.
pub fn neighbours(m: &Mesh, id: &str) -> Vec<String> {
    let mut out = Vec::new();
    for l in &m.links {
        let other = if l.a == id { &l.b } else if l.b == id { &l.a } else { continue };
        if !out.contains(other) {
            out.push(other.clone());
        }
    }
    out
}

/// Bend or split a link: a new node at `at` between its ends. What the link
/// was (one way, its door, its key) the half it was made at keeps: `a`'s,
/// which has its UUID still; the other is a plain walk the same way.
pub fn split_link(m: &mut Mesh, link: &str, at: impl Into<Foot>, ids: &mut dyn UuidSource) -> Option<String> {
    let l = m.link(link)?.clone();
    if l.kind == LinkKind::Portal {
        return None;
    }
    let node = m.add_node(at, ids);
    m.link_mut(link)?.b = node.clone();
    let rest = m.add_link(&node, &l.b, ids)?;
    let r = m.link_mut(&rest)?;
    (r.one_way, r.on) = (l.one_way, l.on);
    Some(node)
}

/// Put one end of a link on another node: refused where that would join a
/// node to itself or two nodes twice.
pub fn move_end(m: &mut Mesh, link: &str, start: bool, to: &str) -> bool {
    let Some(l) = m.link(link) else { return false };
    let keeps = if start { l.b.clone() } else { l.a.clone() };
    if keeps == to || m.node(to).is_none() || m.link_between(&keeps, to).is_some_and(|o| o.id != link) {
        return false;
    }
    let Some(l) = m.link_mut(link) else { return false };
    let end = if start { &mut l.a } else { &mut l.b };
    if end == to {
        return false;
    }
    *end = to.into();
    true
}

/// Turn a link round.
pub fn swap_ends(m: &mut Mesh, link: &str) -> bool {
    let Some(l) = m.link_mut(link) else { return false };
    std::mem::swap(&mut l.a, &mut l.b);
    true
}

/// A copy of `nodes` and of the links between them in another mesh, with
/// UUIDs of their own.
pub fn copy_nodes(nav: &mut Navigation, from: &str, nodes: &[String], to: &str, ids: &mut dyn UuidSource) -> Vec<String> {
    let Some(source) = nav.mesh(from).cloned().filter(|_| from != to) else { return Vec::new() };
    let Some(m) = nav.mesh_mut(to) else { return Vec::new() };
    let mut made: Vec<(&str, String)> = Vec::new();
    for id in nodes {
        if let Some(n) = source.node(id) {
            let new = m.add_node(n.pos, ids);
            if let Some(c) = m.node_mut(&new) {
                (c.name, c.on) = (n.name.clone(), n.on);
            }
            made.push((id, new));
        }
    }
    let copy = |id: &str| made.iter().find(|p| p.0 == id).map(|p| p.1.clone());
    for l in &source.links {
        if let (Some(a), Some(b)) = (copy(&l.a), copy(&l.b)) {
            if let Some(new) = m.add_link(&a, &b, ids).and_then(|id| m.link_mut(&id)) {
                let id = std::mem::take(&mut new.id);
                *new = fio_nav::Link { id, a, b, heat: 0, ..l.clone() };
            }
        }
    }
    made.into_iter().map(|p| p.1).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Command;

    #[derive(Default)]
    struct Ids(u32);
    impl UuidSource for Ids {
        fn uuid4(&mut self) -> String {
            self.0 += 1;
            format!("{:08x}-0000-4000-8000-000000000000", self.0)
        }
    }

    /// Three nodes in a row, `a` to `b` one way through a door.
    fn row() -> (Mesh, [String; 3], [String; 2], Ids) {
        let mut ids = Ids::default();
        let mut m = Navigation::default().meshes.remove(0);
        let [a, b, c] = [0.0, 100.0, 200.0].map(|x| m.add_node([x, 0.0, 0.0], &mut ids));
        let ab = m.add_link(&a, &b, &mut ids).unwrap();
        let bc = m.add_link(&b, &c, &mut ids).unwrap();
        let l = m.link_mut(&ab).unwrap();
        (l.one_way, l.kind, l.object) = (true, LinkKind::Door, "door".into());
        (m, [a, b, c], [ab, bc], ids)
    }

    #[test]
    fn a_bent_link_keeps_its_uuid_its_door_and_its_way() {
        let (mut m, [a, b, _], [ab, _], mut ids) = row();
        let mid = split_link(&mut m, &ab, [50.0, 0.0, 30.0], &mut ids).unwrap();
        let first = m.link(&ab).unwrap();
        assert_eq!((&first.a, &first.b, first.kind), (&a, &mid, LinkKind::Door));
        let second = m.link_between(&mid, &b).unwrap();
        assert_eq!((second.one_way, second.kind, &*second.object), (true, LinkKind::Walk, ""));
        assert_eq!((&second.a, &second.b), (&mid, &b));
        assert_eq!(neighbours(&m, &mid), [a, b]);
    }

    #[test]
    fn an_end_moves_only_where_it_makes_a_new_way() {
        let (mut m, [a, b, c], [ab, bc], _) = row();
        assert!(!move_end(&mut m, &ab, true, &b), "a node with itself");
        assert!(!move_end(&mut m, &ab, true, &c), "b and c are joined");
        assert!(move_end(&mut m, &ab, false, &c));
        assert_eq!((&m.link(&ab).unwrap().a, &m.link(&ab).unwrap().b), (&a, &c));
        assert!(swap_ends(&mut m, &bc));
        assert_eq!(m.link(&bc).unwrap().a, c);
    }

    #[test]
    fn a_copy_has_uuids_of_its_own() {
        let (m, [a, b, _], [ab, _], mut ids) = row();
        let mut nav = Navigation::default();
        nav.meshes[0] = m;
        let (from, to) = (nav.meshes[0].id.clone(), nav.meshes[1].id.clone());
        let made = copy_nodes(&mut nav, &from, &[a.clone(), b], &to, &mut ids);
        let small = &nav.meshes[1];
        assert_eq!((small.nodes.len(), small.links.len(), made.len()), (2, 1, 2));
        assert!(!made.contains(&a) && small.links[0].id != ab);
        assert_eq!((small.links[0].kind, small.links[0].one_way), (LinkKind::Door, true));
        assert!(copy_nodes(&mut nav, &from, &[a], &from, &mut ids).is_empty());
    }

    /// Steps in the editor's own history: a drag is one, undo and redo go
    /// through it with the World's, and the map is unsaved.
    #[test]
    fn edits_are_the_editor_s_undo_steps() {
        let cx = fio_entities::EntityContext::deterministic();
        let mut ed = Editor::new_map(crate::default_registry(None), cx).unwrap();
        ed.saved_serial = ed.history.top_serial();
        let steps = ed.history.undo_len();
        let mut ids = Ids::default();
        let mut nav = Navigation::default();
        let id = nav.meshes[0].add_node([0.0; 3], &mut ids);
        let first = Some(Arc::new(nav.clone()));
        let set = |label: &str, to: &Held, run| Command::Navigation { label: label.into(), to: to.clone(), run };
        ed.apply(&set("Add node", &first, 0));
        assert_eq!((ed.history.undo_len(), ed.history.undo_label()), (steps + 1, Some("Add node")));
        for x in 1..=20 {
            nav.meshes[0].node_mut(&id).unwrap().pos[0] = f64::from(x);
            ed.apply(&set("Move node", &Some(Arc::new(nav.clone())), 7));
        }
        let last = ed.navigation.clone();
        assert_eq!(ed.history.undo_len(), steps + 2, "a drag is one step");
        ed.apply(&set("Move node", &last, 7));
        assert_eq!(ed.history.undo_len(), steps + 2, "nothing changed: no step");
        ed.apply(&Command::Undo);
        assert_eq!(ed.navigation, first);
        ed.apply(&Command::Undo);
        assert_eq!(ed.navigation, None);
        ed.apply(&Command::Redo);
        ed.apply(&Command::Redo);
        assert_eq!(ed.navigation, last);
    }
}
