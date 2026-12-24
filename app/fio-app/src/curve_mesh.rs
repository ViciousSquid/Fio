//! Curves as the views draw them: the 3D triangles of the tessellated
//! surface (`engine/renderer/core/geometry.py::tessellate_patch`; one-sided,
//! as Quake III draws a patch, and carrying the curve's one material), its
//! shadow caster, its wire in the 2D views (`View2D._draw_curve_wire`), and
//! the seams of the curves that touch each other (`RenderTable._update_seams`).

use crate::mapview::{face_uv, normalize_color, TextureOf, Vertex, FACE_NODRAW, UNLOADED_SIZE};
use fio_geometry::patch::KEY;
use fio_geometry::patch_mesh::{tessellate, PatchMesh, Seam};
use fio_geometry::patch_seams::{find_seams, SeamCurve};
use fio_geometry::{brush, faces, py};
use fio_json::Map;
use fio_world::World;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// The tessellation of `rec`, if it is a curve.
pub fn mesh(rec: &Map, seam: Option<&Seam>) -> Option<PatchMesh> {
    if !brush::is_curve(rec) {
        return None;
    }
    tessellate(rec.get(KEY)?.as_object()?, seam)
}

/// Append curve `rec`'s surface to `verts` / `indices`; whether it draws.
/// The caller has asked `mapview::brush_drawn`.
pub fn emit(
    rec: &Map,
    m: &PatchMesh,
    verts: &mut Vec<Vertex>,
    indices: &mut Vec<u32>,
    tex: Option<TextureOf>,
) -> bool {
    let mat = faces::face_material(rec, fio_geometry::patch::FACE_KEY);
    let name = mat.texture.as_str();
    let nodraw = faces::is_nodraw_texture(name);
    // Caulk, and a tool texture other than nodraw, draw nothing. A mirror
    // texture is an ordinary picture on a curve: only a plane reflects.
    if faces::texture_stem(name) == "caulk"
        || (!nodraw && faces::is_tool_texture(name) && !faces::is_mirror_texture(name))
    {
        return false;
    }
    let textured = faces::is_textured(rec);
    let col = if textured && nodraw {
        [1.0; 3]
    } else if textured {
        crate::mapview::texture_tint(rec)
    } else {
        normalize_color(rec.get("tint").filter(|v| v.truthy()).or(rec.get("colour")))
    };
    let bits = if nodraw { FACE_NODRAW } else { 0.0 };
    let (layer, px) = match tex {
        Some(f) if textured => f(name),
        _ => (0, UNLOADED_SIZE),
    };
    let scale = if mat.natural {
        let px = (px.0.max(1) as f64, px.1.max(1) as f64);
        (m.extent.0 / px.0, m.extent.1 / px.1)
    } else {
        mat.uv_scale.unwrap_or((1.0, 1.0))
    };
    let angle = mat.uv_angle.to_radians();
    let (s, c) = angle.sin_cos();
    let at = py::pos_of(rec);
    let first = verts.len() as u32;
    verts.reserve(m.positions.len());
    for (i, p) in m.positions.iter().enumerate() {
        let (p, n) = (*p + at, m.normals[i]);
        let uv = face_uv(m.uvs[i][0], m.uvs[i][1], angle, scale, mat.uv_shift);
        // How the surface runs along the texture as it is drawn (turned,
        // scaled, and v flipped by `face_uv`), for normal and height maps.
        let axes = m
            .axes(i)
            .filter(|_| textured && scale.0 != 0.0 && scale.1 != 0.0)
            .map(|(u, v)| {
                let pu = (u * c - v * s) / scale.0;
                let pv = (u * s + v * c) / -scale.1;
                (pu.to_array(), pv.to_array())
            });
        let axes = crate::hd_material::pack_axes(axes);
        verts.push([
            p.x as f32, p.y as f32, p.z as f32, n.x as f32, n.y as f32, n.z as f32, col[0], col[1],
            col[2], bits, uv[0] as f32, uv[1] as f32, layer as f32, axes[0], axes[1], axes[2],
        ]);
    }
    indices.reserve(3 * m.triangle_count());
    indices.extend(m.triangles().flatten().map(|i| first + i));
    true
}

/// The surface's triangles in the world, for the shadow maps (they draw
/// both sides).
pub fn shadow_triangles(rec: &Map, m: &PatchMesh) -> Vec<[f32; 3]> {
    let at = py::pos_of(rec);
    let p: Vec<[f32; 3]> = m
        .positions
        .iter()
        .map(|p| [(p.x + at.x) as f32, (p.y + at.y) as f32, (p.z + at.z) as f32])
        .collect();
    m.triangles().flatten().map(|i| p[i as usize]).collect()
}

/// The lines of the 2D wire seen along the axes `a1`, `a2`: every row and
/// column of `wire_grid`, the ones seen end on left out.
pub fn wire(
    (rows, cols, p): &(usize, usize, Vec<fio_math::DVec3>),
    a1: usize,
    a2: usize,
    mut line: impl FnMut([f32; 2], [f32; 2]),
) {
    let at = |r: usize, c: usize| {
        let q = p[r * cols + c];
        [q[a1] as f32, q[a2] as f32]
    };
    let mut seg = |a: [f32; 2], b: [f32; 2]| {
        if a != b {
            line(a, b);
        }
    };
    for r in 0..*rows {
        for c in 0..*cols {
            if c + 1 < *cols {
                seg(at(r, c), at(r, c + 1));
            }
            if r + 1 < *rows {
                seg(at(r, c), at(r + 1, c));
            }
        }
    }
}

/// The map's curves and the seams of those that touch, by brush slot. Found
/// again only when a curve's own shape, place or subdivisions changed.
#[derive(Default)]
pub struct Seams {
    curves: BTreeMap<u32, SeamCurve>,
    seams: HashMap<u32, Seam>,
}

impl Seams {
    pub fn get(&self, slot: u32) -> Option<&Seam> {
        self.seams.get(&slot)
    }

    /// Curves known (for tests and Debug Tables).
    pub fn len(&self) -> usize {
        self.curves.len()
    }

    pub fn is_empty(&self) -> bool {
        self.curves.is_empty()
    }

    /// The brushes at `slots` changed, came or went: the slots of the
    /// curves whose seam is another now.
    pub fn update(&mut self, world: &World, slots: impl Iterator<Item = u32>) -> BTreeSet<u32> {
        let mut stale = false;
        for slot in slots {
            let rec = world.brushes.slot_row(slot).map(|r| &world.brushes.records[r]);
            match rec.filter(|r| brush::is_curve(r)) {
                Some(r) if self.curves.get(&slot).is_some_and(|c| c.is(r)) => {}
                Some(r) => {
                    match SeamCurve::new(r) {
                        Some(c) => self.curves.insert(slot, c),
                        None => self.curves.remove(&slot),
                    };
                    stale = true;
                }
                None => stale |= self.curves.remove(&slot).is_some(),
            }
        }
        if !stale {
            return BTreeSet::new();
        }
        let slots: Vec<u32> = self.curves.keys().copied().collect();
        let mut refs: Vec<&mut SeamCurve> = self.curves.values_mut().collect();
        let found: HashMap<u32, Seam> = slots
            .iter()
            .copied()
            .zip(find_seams(&mut refs))
            .filter_map(|(slot, s)| Some((slot, s?)))
            .collect();
        let changed = slots
            .into_iter()
            .filter(|s| found.get(s) != self.seams.get(s))
            .collect();
        self.seams = found;
        changed
    }

    pub fn clear(&mut self) {
        self.curves.clear();
        self.seams.clear();
    }
}
