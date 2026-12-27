//! Meshes a map gets by itself: a scout goes over it, and what it leaves is
//! used at once, for somebody to edit later.
//!
//! Such a mesh is marked ([`Mesh::scouted`]) and has the map's stamp
//! ([`stamp`]): when what is solid in the map has changed since, it is made
//! anew. One that somebody made, edited or promoted is never touched.
//!
//! The same map gives the same mesh, its UUIDs too, on every machine. Only
//! when it is there depends on the machine: so whoever has the session says
//! at which tick it gets it, as with a key that is pressed (`PlaySession::
//! give_meshes` in fio-sim), and a save has the meshes in it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use fio_format::ids::{format_uuid4, UuidSource};
use fio_world::World;

use crate::doc::{Mesh, Navigation};
use crate::missed::{missed, things_of, Missed};
use crate::scout::{starts_of, Left, MOST_SPOTS};
use crate::turn::Foot;
use crate::{Kinds, Scene, Scout, P3};

/// So many places are looked at for a mesh nobody asked for: a map that is
/// larger than that is for a scout somebody sends.
pub const MOST_BY_ITSELF: usize = MOST_SPOTS / 2;

/// A map of more brushes and things than that gets none by itself: only to
/// read it would hold Play up.
pub const MOST_OBJECTS: usize = 60_000;

/// FNV-1a over whatever is told.
#[derive(Clone, Copy)]
struct Sum(u64);

impl Sum {
    fn new() -> Sum {
        Sum(0xcbf2_9ce4_8422_2325)
    }

    fn bytes(&mut self, all: &[u8]) {
        for b in all {
            self.0 = (self.0 ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3);
        }
    }

    fn text(&mut self, s: &str) {
        self.bytes(s.as_bytes());
        self.bytes(&[0xff]);
    }

    fn places(&mut self, all: &[P3]) {
        for p in all {
            // (To a 64th of a unit: what is said to be 0 is 0.)
            p.iter().for_each(|v| self.bytes(&((v * 64.0).round() as i64).to_le_bytes()));
        }
    }
}

/// What a mesh of the map depends on, in short: what is solid and where,
/// doors, movers and what sends them, portals, and gravity. Colours, lights,
/// names and things that lie about make no difference.
pub fn stamp(scene: &Scene) -> String {
    // (Whatever order they are in.)
    let mut total = 0u64;
    let mut add = |s: Sum| total = total.wrapping_add(s.0 ^ (s.0 >> 29));
    for s in scene.solids() {
        let mut sum = Sum::new();
        sum.places(&[s.lo, s.hi]);
        sum.bytes(&[u8::from(s.is_door), u8::from(s.is_mover), u8::from(s.slopes())]);
        sum.places(&s.line.stops);
        if let Some(lift) = &s.service {
            sum.places(&lift.stops);
            lift.calls.iter().for_each(|c| sum.places(&[c.press.at]));
        }
        add(sum);
    }
    for p in &scene.portals {
        let mut sum = Sum::new();
        sum.places(&[p.pos, p.normal, [p.width, p.height, 0.0]]);
        sum.text(p.to.as_deref().unwrap_or(""));
        add(sum);
    }
    for (t, (lo, hi)) in scene.turnings().iter().zip(scene.volume_boxes()) {
        let mut sum = Sum::new();
        sum.text(&t.id);
        sum.bytes(&t.ups);
        sum.places(&[lo, hi]);
        add(sum);
    }
    // Of a terrain a net of heights, over where there is something.
    if let Some(ground) = scene.terrain() {
        let (mut lo, mut hi) = ([-4096.0; 2], [4096.0; 2]);
        for s in scene.solids() {
            for (k, axis) in [0, 2].into_iter().enumerate() {
                (lo[k], hi[k]) = (s.lo[axis].clamp(-FAR, lo[k]), s.hi[axis].clamp(hi[k], FAR));
            }
        }
        let mut sum = Sum::new();
        for i in 0..NET * NET {
            let at = |k: usize, n: usize| lo[k] + (hi[k] - lo[k]) * n as f64 / (NET - 1) as f64;
            let y = ground.height_in_batch(at(0, i % NET), at(1, i / NET));
            sum.places(&[[if y.is_finite() { y } else { -FAR }, 0.0, 0.0]]);
        }
        add(sum);
    }
    format!("{total:016x}")
}

const NET: usize = 96;
const FAR: f64 = 65536.0;

/// UUIDs that come from a map's stamp: the same each time.
pub struct Named(u64);

impl Named {
    /// For what a scout leaves in that mesh.
    pub fn of(mesh: &str, stamp: &str) -> Named {
        let mut sum = Sum::new();
        sum.text(mesh);
        sum.text(stamp);
        Named(sum.0)
    }
}

impl UuidSource for Named {
    fn uuid4(&mut self) -> String {
        let mut b = [0u8; 16];
        for half in b.chunks_exact_mut(8) {
            self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            half.copy_from_slice(&(z ^ (z >> 31)).to_be_bytes());
        }
        format_uuid4(b)
    }
}

/// Of the `kinds` of monster there are, those that have no mesh to go by, or
/// only one that was scouted when the map was another (`stamp`; `None`: not
/// known yet, whatever there is will do).
pub fn lacking(nav: Option<&Navigation>, kinds: Kinds, stamp: Option<&str>) -> Kinds {
    let has = |flies: bool| {
        let mine = nav.into_iter().flat_map(|n| &n.meshes).filter(|m| m.used_by.takes(flies) && !m.nodes.is_empty());
        mine.clone().any(|m| !m.scouted || stamp.is_none_or(|s| m.stamp == s))
    };
    Kinds { walkers: kinds.walkers && !has(false), flyers: kinds.flyers && !has(true) }
}

/// What a scout that nobody sent made.
#[derive(Clone, Debug)]
pub struct Made {
    pub mesh: Mesh,
    pub left: Left,
    /// How many places it was at.
    pub places: usize,
    /// What it did not get to.
    pub missed: Vec<Missed>,
}

/// The meshes a map lacks, to be made: all that takes, so that it can be done
/// on a thread of its own.
#[derive(Clone, Debug)]
pub struct Order {
    pub scene: Arc<Scene>,
    pub places: Places,
    /// What the map has, and the kinds of monster it is looked through for.
    pub nav: Option<Arc<Navigation>>,
    pub kinds: Kinds,
}

impl Order {
    /// Make them: `said` gets each as soon as it is there. (None, if those
    /// that were scouted are of this very map.)
    pub fn run(&self, stop: &AtomicBool, mut said: impl FnMut(Made)) {
        let stamp = stamp(&self.scene);
        let nav = self.nav.as_deref();
        let lacks = lacking(nav, self.kinds, Some(&stamp));
        for flies in [false, true].into_iter().filter(|f| lacks.has(*f)) {
            if let Some(made) = make(&self.scene, &self.places, &meant(nav, flies), &stamp, stop) {
                said(made);
            }
        }
    }
}

/// What of a map is needed besides its [`Scene`]: where scouts start, and
/// the things somebody would want to get to.
#[derive(Clone, Debug, Default)]
pub struct Places {
    /// For those who walk, and for those who fly.
    pub starts: [Vec<Foot>; 2],
    pub things: Vec<P3>,
}

impl Places {
    pub fn of(world: &World, scene: &Scene) -> Places {
        Places { starts: [false, true].map(|flies| starts_of(world, scene, flies)), things: things_of(world) }
    }
}

/// Go over the map and make a mesh for those who walk, or those who fly:
/// marked as scouted. `None`: `stop` was set. `mesh`: the one it is to be
/// (its name, colour and body stay).
pub fn make(scene: &Scene, places: &Places, mesh: &Mesh, stamp: &str, stop: &AtomicBool) -> Option<Made> {
    let mut mesh = Mesh { nodes: Vec::new(), links: Vec::new(), scouted: true, stamp: stamp.into(), ..mesh.clone() };
    let mut scout = Scout::new(scene, &mesh, places.starts[usize::from(mesh.flies())].clone());
    let mut been = Vec::new();
    while been.len() < MOST_BY_ITSELF {
        if stop.load(Ordering::Relaxed) {
            return None;
        }
        let Some(seen) = scout.step() else { break };
        been.push(seen.foot);
    }
    let mut ids = Named::of(&mesh.id, stamp);
    let mut left = scout.leave(&mut mesh, &mut ids);
    drop(scout);
    left.full |= been.len() >= MOST_BY_ITSELF;
    let missed = if left.full { Vec::new() } else { missed(&places.things, scene, &mesh, &been) };
    // (Its nodes say which volume they are in, as those of an edit do.)
    let mut nav = Navigation { meshes: vec![mesh], ignored: Vec::new() };
    scene.note_volumes(&Navigation::of(Kinds::NONE), &mut nav);
    let mesh = nav.meshes.remove(0);
    Some(Made { mesh, left, places: been.len(), missed })
}

/// The mesh that `make` is to make for a kind: the scouted one there is, or
/// one that is empty, else a new one.
pub fn meant(nav: Option<&Navigation>, flies: bool) -> Mesh {
    let mine = || nav.into_iter().flat_map(|n| &n.meshes).filter(|m| m.flies() == flies);
    let own = mine().find(|m| m.scouted).or_else(|| mine().find(|m| m.nodes.is_empty()));
    own.cloned().unwrap_or_else(|| {
        let mut mesh = Mesh::for_kind(flies);
        // (Of a kind that has one already: one beside it.)
        if nav.is_some_and(|n| n.mesh(&mesh.id).is_some()) {
            let mut ids = Named::of(&mesh.id, "");
            while nav.is_some_and(|n| n.mesh(&mesh.id).is_some()) {
                mesh.id = ids.uuid4();
            }
            mesh.name += " (scouted)";
        }
        mesh
    })
}

/// Put it into a map's navigation: in place of the scouted one it was made
/// for, or of an empty one, else beside what there is. False: a mesh of that
/// UUID is somebody's own by now.
pub fn put(nav: &mut Navigation, mesh: Mesh) -> bool {
    match nav.mesh_mut(&mesh.id) {
        Some(had) if !had.scouted && !had.nodes.is_empty() => return false,
        Some(had) => *had = Mesh { visible: had.visible, name: had.name.clone(), colour: had.colour, learns: had.learns, ..mesh },
        None => nav.meshes.push(mesh),
    }
    true
}

/// Make those of `now` somebody's own that were edited since `was`: what a
/// person has changed stays. The names of those.
pub fn own(was: &Navigation, now: &mut Navigation) -> Vec<String> {
    let mut names = Vec::new();
    for m in now.meshes.iter_mut().filter(|m| m.scouted) {
        let same = |o: &Mesh| {
            let body = |m: &Mesh| (m.wide, m.tall, m.step_up, m.used_by);
            let links = || o.links.iter().zip(&m.links).all(|(a, b)| crate::Link { heat: b.heat, ..a.clone() } == *b);
            body(o) == body(m) && o.nodes == m.nodes && o.links.len() == m.links.len() && links()
        };
        if was.mesh(&m.id).is_some_and(|o| o.scouted && o.stamp == m.stamp && !same(o)) {
            m.scouted = false;
            names.push(m.name.clone());
        }
    }
    names
}
