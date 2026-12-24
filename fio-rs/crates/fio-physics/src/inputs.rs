//! What the simulation supplies: where movers and doors are now, and the
//! terrain. Python reaches both through process-wide registries
//! (`brush_placement`'s runtime sources, the session's terrain object);
//! here they are explicit inputs, implemented by the simulation crate.

use fio_world::fasthash::FastMap as HashMap;

use fio_geometry::placement::Runtime;
use fio_world::Handle;

/// Where each dynamic brush (mover, door, carried model) is *now*.
///
/// The authored record says where it was built; the mover table moves it
/// by a runtime transform (`(centre, axis, angle)`) without writing the
/// record. `generation` must change whenever any transform changes: the
/// grid re-derives its mover rows only then (Python's
/// `runtime_generation` stamp).
pub trait MoverRuntime {
    /// The brush's transform now, or `None` when it stands where authored.
    fn runtime(&self, brush: Handle) -> Option<Runtime>;
    /// Bumped by every change of any transform.
    fn generation(&self) -> u64;
    /// The brushes whose transforms have changed since `generation` was
    /// this, some more than once. `None`: any may have.
    fn moved_since(&self, _generation: u64) -> Option<Vec<Handle>> {
        None
    }
}

/// Which brushes may stand elsewhere than they did at a reader's last look.
#[derive(Clone, Debug, PartialEq)]
pub enum Moved {
    /// These, some perhaps more than once.
    These(Vec<Handle>),
    /// Any: there is another runtime, or none any more, or the list of what
    /// moved does not go back that far.
    Any,
}

/// How far a reader has followed a runtime ([`MoverRuntime::moved_since`]).
#[derive(Clone, Copy, Debug, Default)]
pub struct Following(Option<u64>);

impl Following {
    /// What moved since the last call. `None`: every brush stands as authored.
    pub fn look(&mut self, runtime: Option<&dyn MoverRuntime>) -> Moved {
        let now = runtime.map(MoverRuntime::generation);
        let was = std::mem::replace(&mut self.0, now);
        match (was, runtime) {
            _ if was == now => Moved::These(Vec::new()),
            (Some(was), Some(r)) => r.moved_since(was).map_or(Moved::Any, Moved::These),
            _ => Moved::Any,
        }
    }
}

/// No mover has moved: every dynamic brush stands where it was authored.
#[derive(Clone, Copy, Debug, Default)]
pub struct Still;

impl MoverRuntime for Still {
    fn runtime(&self, _brush: Handle) -> Option<Runtime> {
        None
    }
    fn generation(&self) -> u64 {
        0
    }
}

/// A plain table of transforms, for tests and simple hosts.
#[derive(Clone, Debug, Default)]
pub struct RuntimeTable {
    pub entries: HashMap<Handle, Runtime>,
    pub generation: u64,
}

impl RuntimeTable {
    pub fn set(&mut self, h: Handle, r: Runtime) {
        self.entries.insert(h, r);
        self.generation += 1;
    }
    pub fn clear(&mut self, h: Handle) {
        self.entries.remove(&h);
        self.generation += 1;
    }
}

impl MoverRuntime for RuntimeTable {
    fn runtime(&self, brush: Handle) -> Option<Runtime> {
        self.entries.get(&brush).copied()
    }
    fn generation(&self) -> u64 {
        self.generation
    }
}

/// Out of a wall: which way along the ground, and how far.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WallPush {
    pub way: [f64; 2],
    pub depth: f64,
}

/// The map's terrain as collision sees it (`engine.terrain.Terrain`'s
/// `is_solid` / `get_height_at_safe` / `get_heights_at_safe`). The terrain
/// crate implements it.
pub trait Terrain: Send + Sync {
    /// Enabled and solid: something can stand on it.
    fn is_solid(&self) -> bool;
    /// The built surface's height at `(x, z)` (`get_height_at_safe`), `None`
    /// outside the terrain.
    fn height_at(&self, x: f64, z: f64) -> Option<f64>;
    /// One point of the batch query `get_heights_at_safe` (what
    /// `SpatialGrid.terrain_heights` answers physics with), NaN outside.
    /// Python evaluates it in NumPy, not as the scalar query: by default
    /// the scalar answer; a terrain whose batch rounds otherwise says so.
    fn height_in_batch(&self, x: f64, z: f64) -> f64 {
        self.height_at(x, z).unwrap_or(f64::NAN)
    }
    /// Heights at many points, NaN outside (`get_heights_at_safe`).
    fn heights(&self, x: &[f64], z: &[f64]) -> Vec<f64> {
        x.iter()
            .zip(z)
            .map(|(&x, &z)| self.height_in_batch(x, z))
            .collect()
    }
    /// Whether it has solid walls round it (Rust-only: the strata at a
    /// terrain's edge, a terrain on top of another).
    fn has_sides(&self) -> bool {
        false
    }
    /// What puts a body `radius` wide and `tall` high, its feet at `foot`,
    /// out of such a wall.
    fn side_at(&self, _x: f64, _foot: f64, _z: f64, _radius: f64, _tall: f64) -> Option<WallPush> {
        None
    }
    /// Where the unit ray meets one from outside, within `reach`.
    fn side_met(&self, _o: [f64; 3], _d: [f64; 3], _reach: f64) -> Option<f64> {
        None
    }
}

/// A flat solid terrain at one height everywhere, for tests.
#[derive(Clone, Copy, Debug)]
pub struct FlatTerrain {
    pub height: f64,
    pub solid: bool,
}

impl Terrain for FlatTerrain {
    fn is_solid(&self) -> bool {
        self.solid
    }
    fn height_at(&self, _x: f64, _z: f64) -> Option<f64> {
        Some(self.height)
    }
}
