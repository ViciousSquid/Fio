//! Navigation: how a monster gets to where it was told to go.
//!
//! A map may have one navigation file, `navigation/<map name>.json`, holding
//! named, coloured meshes. A mesh is for one size of body: nodes on the
//! floor, and links a body of that size can take between them. Meshes, nodes
//! and links have UUIDs, and a link names the door, mover or portal it goes
//! through by UUID. A map without the file has no navigation at all, and
//! plays as it always did.
//!
//! * [`doc`]: the file, as the editor holds and changes it;
//! * [`file`]: finding, reading and writing it;
//! * [`kinds`]: who there is in a map to have navigation for;
//! * [`scene`]: the map's walls, doors, movers and portals;
//! * [`body`]: what a body meets among them, and so what fits;
//! * [`scout`]: a body that walks a map by itself, and leaves a mesh;
//! * [`replay`]: that body's way as it is watched, and the lifts it rides;
//! * [`turn`]: which way is up, under gravity volumes;
//! * [`scouted`]: the meshes a map gets by itself;
//! * [`missed`]: the floors a scout did not get to, and why;
//! * [`movers`]: what calls a lift and where it goes;
//! * [`paths`]: patrols and mover paths, read from the map, where they stay;
//! * [`ride`]: a mover's stops and times;
//! * [`route`]: the way from one place to another;
//! * [`suggest`]: what the editor points at, and what its buttons do;
//! * [`record`]: nodes left behind by walking.

pub mod apart;
pub mod body;
pub mod doc;
pub mod file;
pub mod heat;
pub mod kinds;
pub mod missed;
pub mod scouted;
pub mod movers;
pub mod paths;
pub mod record;
pub mod replay;
pub mod ride;
pub mod route;
pub mod scene;
pub mod scout;
pub mod suggest;
pub mod turn;

pub use doc::{Link, LinkKind, Mesh, Navigation, Node, Users};
pub use file::{load, load_file, load_of_project, path_for, save, FOLDER};
pub use heat::Heat;
pub use kinds::Kinds;
pub use missed::{missed, Missed};
pub use paths::{mover_paths, patrols, Chain, ChainKind, Stop, User};
pub use record::{Recorder, Step, Told};
pub use replay::Replay;
pub use route::{route, Gate, Graph, Keys, Route, Ways};
pub use body::Way;
pub use scene::{body_of, Furniture, PortalLink, Scene};
pub use scout::Scout;
pub use turn::Foot;
pub use suggest::{apply, suggest, Fix, Kind, StuckSpot, Suggestion, Tone};

/// A place in the world. A node's is on the floor, where feet stand; a
/// flyer's is the underside of its body.
pub type P3 = [f64; 3];

/// A monster's property naming its mesh: empty for Automatic (the one its
/// body fits), [`NO_MESH`], or a mesh's UUID.
pub const MONSTER_KEY: &str = "navigation";
/// The [`MONSTER_KEY`] of a monster that uses no mesh.
pub const NO_MESH: &str = "none";

pub(crate) fn sub(a: P3, b: P3) -> P3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub(crate) fn length(v: P3) -> f64 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

pub fn distance(a: P3, b: P3) -> f64 {
    length(sub(a, b))
}

pub(crate) fn mix(a: P3, b: P3, t: f64) -> P3 {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}
