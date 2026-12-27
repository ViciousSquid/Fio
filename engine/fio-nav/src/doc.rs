//! The navigation file as the editor holds it.

use crate::kinds::Kinds;
use crate::turn::{self, Foot};
use crate::P3;
use fio_format::ids::UuidSource;
use fio_json::{Map, Value};

/// The file's version.
pub const VERSION: i64 = 1;

/// The largest body a mesh is for; one said to be larger is this large.
pub const LARGEST: f64 = 2048.0;
/// No node is further out than the world is.
pub const FURTHEST: f64 = fio_format::validation::WORLD_COORDINATE_LIMIT;
/// The most nodes and links of a file: one of more is not used, for looking
/// for a way over it would hold the game up.
pub const MOST_NODES: usize = 50_000;
pub const MOST_LINKS: usize = 100_000;
/// The most links that ride movers: what is past them is left out.
pub const MOST_RIDES: usize = 1_000;

/// Which monsters a mesh is for (Automatic asks; a monster that names the
/// mesh uses it whatever it is).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Users {
    /// Those who walk. (A file says `human`.)
    #[default]
    Walking,
    Flying,
    Anyone,
}

impl Users {
    pub const ALL: [Users; 3] = [Users::Walking, Users::Flying, Users::Anyone];

    pub fn key(self) -> &'static str {
        match self {
            Users::Walking => "human",
            Users::Flying => "flying",
            Users::Anyone => "anyone",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Users::Walking => "walkers",
            Users::Flying => "flyers",
            Users::Anyone => "any monster",
        }
    }

    pub fn from_key(key: &str) -> Option<Users> {
        Users::ALL.into_iter().find(|u| u.key() == key)
    }

    pub fn takes(self, flying: bool) -> bool {
        self == Users::Anyone || (self == Users::Flying) == flying
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LinkKind {
    #[default]
    Walk,
    /// Down a ledge: only from `a` to `b`.
    Drop,
    /// Through the door `object`.
    Door,
    /// Carried by the mover `object` (a lift, a platform, a train on its
    /// path), between nodes beside its stops.
    Mover,
    /// Into the portal `object` and out of its partner. Its direction and
    /// whether it is open are the portals' ([`crate::Scene::portal_link`]).
    Portal,
}

impl LinkKind {
    pub const ALL: [LinkKind; 5] = [LinkKind::Walk, LinkKind::Drop, LinkKind::Door, LinkKind::Mover, LinkKind::Portal];

    pub fn key(self) -> &'static str {
        match self {
            LinkKind::Walk => "walk",
            LinkKind::Drop => "drop",
            LinkKind::Door => "door",
            LinkKind::Mover => "mover",
            LinkKind::Portal => "portal",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            LinkKind::Walk => "Walk",
            LinkKind::Drop => "Drop",
            LinkKind::Door => "Door",
            LinkKind::Mover => "Mover",
            LinkKind::Portal => "Portal",
        }
    }

    pub fn from_key(key: &str) -> Option<LinkKind> {
        LinkKind::ALL.into_iter().find(|k| k.key() == key)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub id: String,
    /// Optional; wires can name a node by it as well as by its UUID.
    pub name: String,
    pub pos: P3,
    /// Off: no route goes by it (until a wire turns it on).
    pub on: bool,
    /// Which way up they are who stand there, by its number
    /// ([`turn::UPS`]): 0 as everywhere; another on what is the floor under
    /// some gravity volume. It serves while gravity holds them there.
    pub up: u8,
    /// The UUID of the gravity volume it was put in; empty: none.
    pub volume: String,
    /// Of those that fly: how far one may be from it any way, and still be in
    /// the open air ([`crate::Scene::note_air`]).
    pub air: f64,
}

impl Node {
    pub fn foot(&self) -> Foot {
        Foot { at: self.pos, up: self.up }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    pub id: String,
    /// The nodes it joins, by UUID.
    pub a: String,
    pub b: String,
    /// Only from `a` to `b`. Not asked of a portal link.
    pub one_way: bool,
    pub kind: LinkKind,
    pub on: bool,
    /// The key only whose holders can pass, or empty.
    pub needs: String,
    /// The door, mover or portal it goes through (at `a`'s end), or empty.
    pub object: String,
    /// How often it was gone along in Play ([`crate::heat`]).
    pub heat: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Mesh {
    pub id: String,
    pub name: String,
    pub colour: [u8; 3],
    /// Drawn while another mesh is being edited.
    pub visible: bool,
    pub used_by: Users,
    /// The body it is for, in world units.
    pub wide: f64,
    pub tall: f64,
    pub step_up: f64,
    /// Play keeps count of the ways gone over it ([`crate::heat`]).
    pub learns: bool,
    /// A scout made it, and nobody has touched it: it is made anew when the
    /// map has changed ([`crate::scouted`]).
    pub scouted: bool,
    /// The map's [`crate::scouted::stamp`] when a scout made it, or empty.
    pub stamp: String,
    pub nodes: Vec<Node>,
    pub links: Vec<Link>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Navigation {
    pub meshes: Vec<Mesh>,
    /// The suggestions the user ignored, by [`crate::Suggestion::key`].
    pub ignored: Vec<String>,
}

/// The meshes a new file has, and what the first was called before.
const WALKERS: &str = "7c1e0a52-93bd-4f6e-a1d0-52b8c3f4e917";
const FLYERS: &str = "b85e3c70-41d2-4a9f-8e67-d90f2b6a5c13";
const WALKERS_ONCE: [&str; 2] = ["People", "Humans"];
/// One for small creatures, which a new file had once: it is as good as any
/// other where it is used.
const SMALL: &str = "2f9b6d14-0c7a-4e85-9b3e-6a1d7f0c2e48";

/// One for those who walk and one for those who fly.
impl Default for Navigation {
    fn default() -> Self {
        Navigation::of(Kinds::BOTH)
    }
}

impl Navigation {
    /// What a map with these `kinds` of monster starts with: a mesh for each.
    pub fn of(kinds: Kinds) -> Navigation {
        let meshes = [false, true].into_iter().filter(|flies| kinds.has(*flies)).map(Mesh::for_kind);
        Navigation { meshes: meshes.collect(), ignored: Vec::new() }
    }

    /// The same without the meshes a new file once had for everybody, where
    /// they are empty and nobody of their kind is there to use them.
    pub fn without_unused(mut self, kinds: Kinds) -> Navigation {
        let has = |id: &str| match id {
            WALKERS => kinds.walkers,
            FLYERS => kinds.flyers,
            _ => id != SMALL,
        };
        self.meshes.retain(|m| !m.nodes.is_empty() || has(&m.id));
        self
    }

    /// No mesh has a node.
    pub fn is_empty(&self) -> bool {
        self.meshes.iter().all(|m| m.nodes.is_empty())
    }

    pub fn mesh(&self, id: &str) -> Option<&Mesh> {
        self.meshes.iter().find(|m| m.id == id)
    }

    pub fn mesh_mut(&mut self, id: &str) -> Option<&mut Mesh> {
        self.meshes.iter_mut().find(|m| m.id == id)
    }

    /// The mesh for a body of this size, when a monster's row says
    /// Automatic: of those for its kind, the smallest it fits in (what a
    /// mesh's body gets through, a smaller one does); else the biggest.
    /// Meshes without a node are not looked at.
    pub fn mesh_for(&self, flying: bool, wide: f64, tall: f64) -> Option<&Mesh> {
        let size = |m: &Mesh| m.wide * m.wide * m.tall;
        let mine = || self.meshes.iter().filter(|m| m.used_by.takes(flying) && !m.nodes.is_empty());
        let fits = mine().filter(|m| wide <= m.wide && tall <= m.tall).min_by(|a, b| size(a).total_cmp(&size(b)));
        fits.or_else(|| mine().max_by(|a, b| size(a).total_cmp(&size(b))))
    }

    /// The mesh of a monster whose [`crate::MONSTER_KEY`] is `row`.
    pub fn mesh_of(&self, row: &str, flying: bool, body: (f64, f64)) -> Option<&Mesh> {
        match row.trim() {
            crate::NO_MESH => None,
            "" => self.mesh_for(flying, body.0, body.1),
            id => self.mesh(id),
        }
    }
}

impl Mesh {
    /// The mesh a new file has for those who walk, or for those who fly. Its
    /// UUID is always the same, so that a map's two copies of a new file are
    /// the same file.
    pub fn for_kind(flies: bool) -> Mesh {
        match flies {
            false => Mesh::new(WALKERS.into(), "Walkers", [46, 163, 255], 64.0, 96.0, 18.0),
            true => Mesh { used_by: Users::Flying, ..Mesh::new(FLYERS.into(), "Flyers", [155, 230, 60], 80.0, 80.0, 0.0) },
        }
    }

    pub fn new(id: String, name: &str, colour: [u8; 3], wide: f64, tall: f64, step_up: f64) -> Mesh {
        Mesh { id, name: name.into(), colour, visible: true, used_by: Users::Walking, wide, tall, step_up, learns: false, scouted: false, stamp: String::new(), nodes: Vec::new(), links: Vec::new() }
    }

    /// Its body flies: its links are straight lines in the air.
    pub fn flies(&self) -> bool {
        self.used_by == Users::Flying
    }

    pub fn node(&self, id: &str) -> Option<&Node> {
        self.nodes.iter().find(|n| n.id == id)
    }

    pub fn node_mut(&mut self, id: &str) -> Option<&mut Node> {
        self.nodes.iter_mut().find(|n| n.id == id)
    }

    pub fn link(&self, id: &str) -> Option<&Link> {
        self.links.iter().find(|l| l.id == id)
    }

    pub fn link_mut(&mut self, id: &str) -> Option<&mut Link> {
        self.links.iter_mut().find(|l| l.id == id)
    }

    pub fn link_between(&self, a: &str, b: &str) -> Option<&Link> {
        self.links.iter().find(|l| (l.a == a && l.b == b) || (l.a == b && l.b == a))
    }

    /// Where a link's ends are.
    pub fn ends(&self, link: &Link) -> Option<(P3, P3)> {
        Some((self.node(&link.a)?.pos, self.node(&link.b)?.pos))
    }

    /// The same, and which way up they are who stand there.
    pub fn feet(&self, link: &Link) -> Option<(Foot, Foot)> {
        Some((self.node(&link.a)?.foot(), self.node(&link.b)?.foot()))
    }

    /// The nearest node to `at`, and how far it is.
    pub fn nearest(&self, at: P3) -> Option<(&Node, f64)> {
        self.nodes.iter().map(|n| (n, crate::distance(n.pos, at))).min_by(|a, b| a.1.total_cmp(&b.1))
    }

    pub fn add_node(&mut self, foot: impl Into<Foot>, ids: &mut dyn UuidSource) -> String {
        let id = ids.uuid4();
        let Foot { at: pos, up } = foot.into();
        self.nodes.push(Node { id: id.clone(), name: String::new(), pos, on: true, up, volume: String::new(), air: 0.0 });
        id
    }

    /// Join two nodes, both ways: the link's UUID, that of the one already
    /// there, or `None` for a node with itself or one that is not there.
    pub fn add_link(&mut self, a: &str, b: &str, ids: &mut dyn UuidSource) -> Option<String> {
        if a == b || self.node(a).is_none() || self.node(b).is_none() {
            return None;
        }
        if let Some(l) = self.link_between(a, b) {
            return Some(l.id.clone());
        }
        let id = ids.uuid4();
        self.links.push(Link {
            id: id.clone(),
            a: a.into(),
            b: b.into(),
            one_way: false,
            kind: LinkKind::Walk,
            on: true,
            needs: String::new(),
            object: String::new(),
            heat: 0,
        });
        Some(id)
    }

    /// Take a node out, and its links.
    pub fn remove_node(&mut self, id: &str) -> bool {
        let had = self.nodes.len();
        self.nodes.retain(|n| n.id != id);
        self.links.retain(|l| l.a != id && l.b != id);
        self.nodes.len() != had
    }

    /// Put a node into a link: the link goes to it, and a new one of the
    /// same sort on from it (a door, mover or portal stays with the first).
    /// The new node's UUID.
    pub fn bend(&mut self, link: &str, foot: impl Into<Foot>, ids: &mut dyn UuidSource) -> Option<String> {
        let old = self.link(link)?.clone();
        let node = self.add_node(foot, ids);
        let walk = !matches!(old.kind, LinkKind::Walk | LinkKind::Drop);
        self.link_mut(link)?.b.clone_from(&node);
        let rest = Link { id: ids.uuid4(), a: node.clone(), kind: if walk { LinkKind::Walk } else { old.kind }, object: String::new(), needs: String::new(), ..old };
        self.links.push(rest);
        Some(node)
    }

    /// Give `gone`'s links to `keep`, and take it out.
    pub fn merge(&mut self, keep: &str, gone: &str) -> bool {
        if keep == gone || self.node(keep).is_none() || self.node(gone).is_none() {
            return false;
        }
        let (mine, theirs): (Vec<Link>, Vec<Link>) = std::mem::take(&mut self.links).into_iter().partition(|l| l.a != gone && l.b != gone);
        self.links = mine;
        for mut l in theirs {
            for end in [&mut l.a, &mut l.b] {
                if end == gone {
                    *end = keep.into();
                }
            }
            if l.a != l.b && self.link_between(&l.a, &l.b).is_none() {
                self.links.push(l);
            }
        }
        self.remove_node(gone)
    }

    pub fn remove_link(&mut self, id: &str) -> bool {
        let had = self.links.len();
        self.links.retain(|l| l.id != id);
        self.links.len() != had
    }
}

// ---- the file ----

fn put(m: &mut Map, key: &str, v: impl Into<Value>) {
    m.insert(key, v.into());
}

fn put_text(m: &mut Map, key: &str, v: &str) {
    if !v.is_empty() {
        m.insert(key, Value::from(v));
    }
}

/// `off` only when it is, `one_way` only when it is: what is usual is not
/// written.
fn put_flag(m: &mut Map, key: &str, v: bool) {
    if v {
        m.insert(key, Value::Bool(true));
    }
}

impl Navigation {
    pub fn to_value(&self) -> Value {
        let mut doc = Map::new();
        put(&mut doc, "version", VERSION);
        let meshes = self.meshes.iter().map(|mesh| {
            let mut m = Map::new();
            put(&mut m, "id", mesh.id.as_str());
            put(&mut m, "name", mesh.name.as_str());
            put(&mut m, "colour", mesh.colour.iter().map(|&c| Value::Int(c.into())).collect::<Vec<_>>());
            put(&mut m, "visible", mesh.visible);
            put(&mut m, "used_by", mesh.used_by.key());
            put(&mut m, "wide", mesh.wide);
            put(&mut m, "tall", mesh.tall);
            put(&mut m, "step_up", mesh.step_up);
            put_flag(&mut m, "learns", mesh.learns);
            put_flag(&mut m, "scouted", mesh.scouted);
            put_text(&mut m, "stamp", &mesh.stamp);
            let nodes = mesh.nodes.iter().map(|n| {
                let mut o = Map::new();
                put(&mut o, "id", n.id.as_str());
                put_text(&mut o, "name", &n.name);
                put(&mut o, "pos", Value::vec3(n.pos));
                put_flag(&mut o, "off", !n.on);
                if n.up != 0 || !n.volume.is_empty() {
                    put(&mut o, "gravity", turn::gravity_name(n.up));
                }
                put_text(&mut o, "volume", &n.volume);
                if n.air > 0.0 {
                    put(&mut o, "air", n.air);
                }
                Value::Object(o)
            });
            put(&mut m, "nodes", nodes.collect::<Vec<_>>());
            let links = mesh.links.iter().map(|l| {
                let mut o = Map::new();
                put(&mut o, "id", l.id.as_str());
                put(&mut o, "a", l.a.as_str());
                put(&mut o, "b", l.b.as_str());
                put(&mut o, "kind", l.kind.key());
                put_flag(&mut o, "one_way", l.one_way);
                put_flag(&mut o, "off", !l.on);
                put_text(&mut o, "needs", &l.needs);
                put_text(&mut o, "object", &l.object);
                if l.heat > 0 {
                    put(&mut o, "heat", i64::from(l.heat));
                }
                Value::Object(o)
            });
            put(&mut m, "links", links.collect::<Vec<_>>());
            Value::Object(m)
        });
        put(&mut doc, "meshes", meshes.collect::<Vec<_>>());
        if !self.ignored.is_empty() {
            put(&mut doc, "ignored", self.ignored.iter().map(|s| Value::from(s.as_str())).collect::<Vec<_>>());
        }
        Value::Object(doc)
    }

    /// Read a file's document. What is wrong with it as a whole is an error;
    /// a node or link that means nothing (no UUID, one used twice, no place,
    /// an end that is not there) is left out, and `left_out` counted.
    pub fn from_value(doc: &Value, left_out: &mut usize) -> Result<Navigation, String> {
        let rows = doc.get("meshes").and_then(Value::as_array).ok_or("it has no list of meshes")?;
        let version = doc.get("version").and_then(Value::as_i64).unwrap_or(VERSION);
        if version > VERSION {
            return Err(format!("it was made by a newer Fio (version {version})"));
        }
        let text = |v: &Value, key: &str| v.get(key).and_then(Value::as_str).unwrap_or("").to_string();
        let flag = |v: &Value, key: &str| v.get(key).is_some_and(Value::truthy);
        let number = |v: &Value, key: &str, or: f64, lo: f64| v.get(key).and_then(Value::as_f64).filter(|f| f.is_finite() && *f >= lo).unwrap_or(or).min(LARGEST);
        let count = |key: &str| rows.iter().filter_map(|m| m.get(key)?.as_array()).map(Vec::len).sum::<usize>();
        for (key, most) in [("nodes", MOST_NODES), ("links", MOST_LINKS)] {
            if count(key) > most {
                return Err(format!("it has more than {most} {key}"));
            }
        }
        let mut rides = 0;
        let mut used = std::collections::HashSet::new();
        // Its UUID, in the official form, if nothing before it has it.
        let mut id_of = |v: &Value| fio_format::ids::official(&text(v, "id")).filter(|id| used.insert(id.clone()));
        let list = |v: &Value, key: &str| v.get(key).and_then(Value::as_array).cloned().unwrap_or_default();
        let mut meshes = Vec::new();
        for row in rows {
            let Some(id) = id_of(row) else {
                *left_out += 1;
                continue;
            };
            let colour = row.get("colour").and_then(Value::as_vec3).map_or([46, 163, 255], |c| c.map(|v| v.clamp(0.0, 255.0) as u8));
            let mut name = text(row, "name");
            if id == WALKERS && WALKERS_ONCE.contains(&name.as_str()) {
                name = "Walkers".into();
            }
            let mut mesh = Mesh::new(id, &name, colour, number(row, "wide", 64.0, 1.0), number(row, "tall", 96.0, 1.0), number(row, "step_up", 18.0, 0.0));
            mesh.visible = row.get("visible").is_none_or(Value::truthy);
            mesh.used_by = Users::from_key(&text(row, "used_by")).unwrap_or_default();
            mesh.learns = flag(row, "learns");
            mesh.scouted = flag(row, "scouted");
            mesh.stamp = text(row, "stamp").chars().filter(char::is_ascii_hexdigit).take(16).collect();
            for n in list(row, "nodes") {
                let pos = n.get("pos").and_then(Value::as_vec3).filter(|p| p.iter().all(|v| v.abs() <= FURTHEST));
                match pos.and_then(|pos| Some((pos, id_of(&n)?))) {
                    Some((pos, id)) => mesh.nodes.push(Node { id, name: text(&n, "name"), pos, on: !flag(&n, "off"), up: turn::up_named(&text(&n, "gravity")).unwrap_or(0), volume: fio_format::ids::official(&text(&n, "volume")).unwrap_or_default(), air: n.get("air").and_then(Value::as_f64).filter(|v| v.is_finite()).unwrap_or(0.0).clamp(0.0, crate::scene::MOST_AIR) }),
                    None => *left_out += 1,
                }
            }
            let ends: std::collections::HashSet<String> = mesh.nodes.iter().map(|n| n.id.clone()).collect();
            let end = |l: &Value, key: &str| fio_format::ids::official(&text(l, key)).filter(|id| ends.contains(id));
            for l in list(row, "links") {
                match (end(&l, "a"), end(&l, "b")) {
                    (Some(a), Some(b)) if a != b => {
                        let kind = LinkKind::from_key(&text(&l, "kind")).unwrap_or_default();
                        rides += usize::from(kind == LinkKind::Mover);
                        if kind == LinkKind::Mover && rides > MOST_RIDES {
                            *left_out += 1;
                            continue;
                        }
                        let Some(id) = id_of(&l) else {
                            *left_out += 1;
                            continue;
                        };
                        mesh.links.push(Link {
                            id,
                            a,
                            b,
                            one_way: flag(&l, "one_way"),
                            kind,
                            on: !flag(&l, "off"),
                            needs: text(&l, "needs"),
                            object: text(&l, "object"),
                            heat: l.get("heat").and_then(Value::as_i64).and_then(|h| u32::try_from(h).ok()).unwrap_or(0),
                        });
                    }
                    _ => *left_out += 1,
                }
            }
            meshes.push(mesh);
        }
        let ignored = list(doc, "ignored").iter().filter_map(|v| v.as_str().map(String::from)).collect();
        Ok(Navigation { meshes, ignored })
    }
}
