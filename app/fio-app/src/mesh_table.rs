//! What the 3D view draws of the brushes and the entity markers, as three
//! tables the vertex shader reads one through the other:
//!
//! * a [`Corner`] for every corner of every triangle: where it is as
//!   authored, its UV, and the row of its face;
//! * a [`FaceRow`] for every face (every point of a curve): its normal, its
//!   texture, its axes, and the row of its object;
//! * a [`ObjectRow`] for every object: its colour, tinted while it is
//!   selected, whether it is shown, and where the four rows of its runtime
//!   transform are while Play has moved it.
//!
//! So selecting, filtering, hiding or moving an object writes its rows and
//! none of its corners. Row 0 of the faces and of the objects is nothing's:
//! a corner of a retired span is all zeros and is drawn nowhere.
//! GPU-free: [`WGSL`] is what the shader reads the tables with, and
//! [`Tables::corner`] is the same on the CPU.

use crate::mapview::{Vertex, FACE_MIRROR, FACE_NODRAW, MIRROR_GLASS, V_AXES, V_BITS, V_LAYER};
use crate::scene::SELECTED;
use std::ops::Range;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Corner {
    pub pos: [f32; 3],
    pub uv: [f32; 2],
    /// Its row of the faces; 0 for a corner of nothing.
    pub face: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct FaceRow {
    pub normal: [f32; 3],
    /// The face bits (`mapview::FACE_*`), whose colour it is drawn in
    /// ([`OWN`]...) from bit 3 and the texture layer from bit 8.
    pub kind: u32,
    /// The axes of u and v (`hd_material::pack_axes`), bit for bit.
    pub axes: [u32; 3],
    /// Its row of the objects.
    pub object: u32,
}

/// A row of four words: an object's colour (three floats' bits) and its
/// state, or a row of a runtime transform ([`pose_rows`]).
pub type ObjectRow = [u32; 4];

/// A face's colour: its object's, white (a nodraw face of a textured
/// brush), or a mirror's glass.
const OWN: u32 = 0;
const WHITE: u32 = 1;
const GLASS: u32 = 2;

/// An object's state: drawn; tinted as the selection is. From bit
/// [`POSE_SHIFT`], the first row of its runtime transform (0: none).
pub const SHOWN: u32 = 1;
pub const LIT: u32 = 2;
pub const POSE_SHIFT: u32 = 2;

/// Rows a runtime transform takes.
pub const POSE_ROWS: usize = 4;

/// `colour` as a selected object shows it.
pub fn tinted(colour: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|k| colour[k] * 0.35 + SELECTED[k] * 0.65)
}

/// An object's row.
pub fn object_row(colour: [f32; 3], shown: bool, lit: bool, pose: u32) -> ObjectRow {
    let [r, g, b] = if lit { tinted(colour) } else { colour }.map(f32::to_bits);
    let state = u32::from(shown) * SHOWN | u32::from(lit) * LIT | pose << POSE_SHIFT;
    [r, g, b, state]
}

/// The rows of a runtime transform: `centre + r (p - home)`. Three of its
/// turn, with `home` beside them, then `centre` and 1. One that turns
/// nothing is only how far it carries, and 0: added in one step, so a brush
/// carried nowhere is drawn exactly where it was authored.
pub fn pose_rows(
    home: [f64; 3],
    centre: [f64; 3],
    r: Option<fio_geometry::placement::Rot3>,
) -> [ObjectRow; POSE_ROWS] {
    let bits = |v: f64| (v as f32).to_bits();
    let still = |m: &fio_geometry::placement::Rot3| {
        (0..3).all(|i| (0..3).all(|j| m[i][j] == f64::from(u8::from(i == j))))
    };
    let mut out = [[0; 4]; POSE_ROWS];
    match r.filter(|m| !still(m)) {
        Some(m) => {
            for i in 0..3 {
                out[i] = [bits(m[i][0]), bits(m[i][1]), bits(m[i][2]), bits(home[i])];
                out[3][i] = bits(centre[i]);
            }
            out[3][3] = 1;
        }
        None => {
            for i in 0..3 {
                out[3][i] = bits(centre[i] - home[i]);
            }
        }
    }
    out
}

/// An object's mesh as it is derived: its faces counted from 0, its corners'
/// `face` among them, and the colour of the object's row.
#[derive(Clone, Debug, Default)]
pub struct Mesh {
    pub corners: Vec<Corner>,
    pub faces: Vec<FaceRow>,
    pub colour: [f32; 3],
}

impl Mesh {
    /// The triangles `indices` of `verts`, as `mapview::brush_mesh` and
    /// `curve_mesh::emit` make them.
    pub fn new(verts: &[Vertex], indices: &[u32]) -> Mesh {
        let of = |v: &Vertex| [v[6], v[7], v[8]];
        let apart = |c: &[f32; 3]| *c != [1.0; 3] && *c != MIRROR_GLASS;
        let colour = verts.iter().map(of).find(apart).unwrap_or([1.0; 3]);
        let mut faces: Vec<FaceRow> = Vec::new();
        // The corners of a face follow each other.
        let face_of: Vec<u32> = verts
            .iter()
            .map(|v| {
                let own = of(v);
                let whose = match own {
                    c if c == colour => OWN,
                    c if c == [1.0; 3] => WHITE,
                    _ => GLASS,
                };
                debug_assert!(
                    whose != GLASS || own == MIRROR_GLASS,
                    "one colour an object"
                );
                let row = FaceRow {
                    normal: [v[3], v[4], v[5]],
                    kind: v[V_BITS] as u32 | whose << 3 | (v[V_LAYER] as u32) << 8,
                    axes: std::array::from_fn(|k| v[V_AXES + k].to_bits()),
                    object: 0,
                };
                if faces.last() != Some(&row) {
                    faces.push(row);
                }
                faces.len() as u32 - 1
            })
            .collect();
        faces.shrink_to_fit();
        let corner = |&i: &u32| {
            let v = &verts[i as usize];
            Corner {
                pos: [v[0], v[1], v[2]],
                uv: [v[10], v[11]],
                face: face_of[i as usize],
            }
        };
        Mesh {
            corners: indices.iter().map(corner).collect(),
            faces,
            colour,
        }
    }

    /// Its corners as `mapview` makes them: where it was authored, in its
    /// own colours.
    pub fn authored(&self) -> Vec<Vertex> {
        let own = self.colour.map(f32::to_bits);
        let of = |c: &Corner| {
            let f = &self.faces[c.face as usize];
            let colour = f.colour([own[0], own[1], own[2], 0]);
            f.vertex(c, c.pos, f.normal, colour)
        };
        self.corners.iter().map(of).collect()
    }
}

impl FaceRow {
    /// Its texture's id.
    pub fn texture(&self) -> u32 {
        self.kind >> 8
    }

    pub fn is_nodraw(&self) -> bool {
        self.kind & 7 == FACE_NODRAW as u32
    }

    /// Its colour, of an object whose row is `ob`.
    fn colour(&self, ob: ObjectRow) -> [f32; 3] {
        let fixed = |colour| match ob[3] & LIT {
            0 => colour,
            _ => tinted(colour),
        };
        match self.kind >> 3 & 3 {
            OWN => [ob[0], ob[1], ob[2]].map(f32::from_bits),
            WHITE => fixed([1.0; 3]),
            _ => fixed(MIRROR_GLASS),
        }
    }

    fn vertex(&self, c: &Corner, p: [f32; 3], n: [f32; 3], colour: [f32; 3]) -> Vertex {
        let mut v = [0.0; 16];
        v[..3].copy_from_slice(&p);
        v[3..6].copy_from_slice(&n);
        v[6..9].copy_from_slice(&colour);
        v[V_BITS] = (self.kind & 7) as f32;
        v[10..12].copy_from_slice(&c.uv);
        v[V_LAYER] = (self.kind >> 8) as f32;
        v[V_AXES..].copy_from_slice(&self.axes.map(f32::from_bits));
        v
    }
}

/// The tables as they stand, read as the shader reads them.
#[derive(Clone, Copy)]
pub struct Tables<'a> {
    pub corners: &'a [Corner],
    pub faces: &'a [FaceRow],
    pub objects: &'a [ObjectRow],
}

/// Where an object is drawn: its runtime transform as the shader has it.
#[derive(Clone, Copy)]
enum Pose {
    Authored,
    Carried([f32; 3]),
    Turned([[f32; 4]; 3], [f32; 3]),
}

impl Pose {
    fn turn(m: &[[f32; 4]; 3], v: [f32; 3]) -> [f32; 3] {
        std::array::from_fn(|i| m[i][0] * v[0] + m[i][1] * v[1] + m[i][2] * v[2])
    }

    fn point(&self, p: [f32; 3]) -> [f32; 3] {
        match self {
            Pose::Authored => p,
            Pose::Carried(by) => std::array::from_fn(|i| p[i] + by[i]),
            Pose::Turned(m, centre) => {
                let d = Self::turn(m, std::array::from_fn(|i| p[i] - m[i][3]));
                std::array::from_fn(|i| centre[i] + d[i])
            }
        }
    }

    fn normal(&self, n: [f32; 3]) -> [f32; 3] {
        match self {
            Pose::Turned(m, _) => Self::turn(m, n),
            _ => n,
        }
    }
}

impl Tables<'_> {
    /// Whether the object of face `face` is drawn, and where.
    fn pose(&self, face: u32) -> Option<Pose> {
        let state = self.objects[self.faces[face as usize].object as usize][3];
        if state & SHOWN == 0 {
            return None;
        }
        let at = (state >> POSE_SHIFT) as usize;
        if at == 0 {
            return Some(Pose::Authored);
        }
        let rows = &self.objects[at..at + POSE_ROWS];
        let centre: [f32; 3] = std::array::from_fn(|i| f32::from_bits(rows[3][i]));
        Some(match rows[3][3] {
            0 => Pose::Carried(centre),
            _ => Pose::Turned(std::array::from_fn(|i| rows[i].map(f32::from_bits)), centre),
        })
    }

    /// Whether corner `at` is drawn.
    pub fn shown(&self, at: usize) -> bool {
        let face = self.corners[at].face;
        face != 0 && self.objects[self.faces[face as usize].object as usize][3] & SHOWN != 0
    }

    /// Corner `at` as the shader has it, moved and tinted; `None` where
    /// nothing is drawn.
    pub fn corner(&self, at: usize) -> Option<Vertex> {
        let c = &self.corners[at];
        let pose = self.pose(c.face).filter(|_| c.face != 0)?;
        let f = &self.faces[c.face as usize];
        let ob = &self.objects[f.object as usize];
        Some(f.vertex(c, pose.point(c.pos), pose.normal(f.normal), f.colour(*ob)))
    }

    /// Whether corner `at` is a mirror's.
    pub fn is_mirror(&self, at: usize) -> bool {
        self.faces[self.corners[at].face as usize].kind & 7 == FACE_MIRROR as u32
    }

    /// The corners of `range` that are drawn, from the first to the last,
    /// and the box round where they are.
    pub fn bounds(&self, range: Range<usize>) -> Option<(Range<usize>, [f32; 3], [f32; 3])> {
        let (mut lo, mut hi) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
        let mut live: Option<Range<usize>> = None;
        // Corners of a face, and of an object, follow each other.
        let mut last = (0, None);
        for i in range {
            let c = &self.corners[i];
            if c.face == 0 {
                continue;
            }
            if c.face != last.0 {
                last = (c.face, self.pose(c.face));
            }
            let Some(pose) = &last.1 else { continue };
            live = Some(live.map_or(i, |l| l.start)..i + 1);
            let p = pose.point(c.pos);
            for k in 0..3 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
        live.map(|l| (l, lo, hi))
    }
}

/// The tables in the vertex shader, and a corner read through them.
pub const WGSL: &str = r#"
// The 3D view's tables (mesh_table.rs): a row a face, and four words a row
// of the objects (floats bit for bit).
struct Face { n: vec3<f32>, kind: u32, axes: vec3<u32>, object: u32 };
@group(0) @binding(1) var<storage, read> faces: array<Face>;
@group(0) @binding(2) var<storage, read> objects: array<vec4<u32>>;
// A corner where it is drawn now.
struct Placed { p: vec3<f32>, n: vec3<f32>, c: vec3<f32>, bits: u32, layer: u32, axes: vec3<u32>, shown: bool };
fn placed(p: vec3<f32>, face: u32) -> Placed {
    let f = faces[face];
    let ob = objects[f.object];
    var o = Placed(p, f.n, bitcast<vec3<f32>>(ob.xyz), f.kind & 7u, f.kind >> 8u, f.axes, (ob.w & 1u) != 0u);
    // A face with a colour of its own: a nodraw one's white, a mirror's glass.
    let whose = (f.kind >> 3u) & 3u;
    if (whose != 0u) {
        let c = select(vec3<f32>(GLASS_COLOUR), vec3<f32>(1.0), whose == 1u);
        o.c = select(c, c * 0.35 + vec3<f32>(SELECTED_COLOUR) * 0.65, (ob.w & 2u) != 0u);
    }
    // Where Play has moved it (`pose_rows`).
    let pose = ob.w >> 2u;
    if (pose != 0u) {
        let at = objects[pose + 3u];
        let to = bitcast<vec3<f32>>(at.xyz);
        if (at.w == 0u) {
            o.p = p + to;
        } else {
            let x = bitcast<vec4<f32>>(objects[pose]);
            let y = bitcast<vec4<f32>>(objects[pose + 1u]);
            let z = bitcast<vec4<f32>>(objects[pose + 2u]);
            let d = p - vec3<f32>(x.w, y.w, z.w);
            o.p = to + vec3<f32>(dot(x.xyz, d), dot(y.xyz, d), dot(z.xyz, d));
            o.n = vec3<f32>(dot(x.xyz, f.n), dot(y.xyz, f.n), dot(z.xyz, f.n));
        }
    }
    return o;
}
"#;

/// [`WGSL`] with its colours.
pub fn wgsl() -> String {
    let list = |c: [f32; 3]| format!("{:?}, {:?}, {:?}", c[0], c[1], c[2]);
    WGSL.replace("GLASS_COLOUR", &list(MIRROR_GLASS))
        .replace("SELECTED_COLOUR", &list(SELECTED))
}
