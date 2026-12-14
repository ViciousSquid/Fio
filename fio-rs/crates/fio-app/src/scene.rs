//! The editor's view caches over the one World: per-brush triangles and
//! derived bounds, rebuilt only for rows whose `(handle, revision)` changed,
//! then assembled into one mesh for the 3D view. GPU-free, so it is tested
//! headless (`tests/scene.rs`).
//!
//! Nothing here is authored data: the caches are keyed by the World's own
//! generational handles and per-row revision counters, so the same cache
//! follows edits, undo/redo and Play's runtime writes without a bake step.

use crate::mapview::{brush_mesh, Mesh};
use fio_editor::pick::brush_bounds;
use fio_world::{Handle, ObjectRef, World};

/// One brush's cached derived data.
struct BrushEntry {
    gen: u32,
    rev: u32,
    verts: Vec<[f32; 9]>,
    indices: Vec<u32>,
    lo: [f64; 3],
    hi: [f64; 3],
}

/// Highlight colour for selected objects (Classic editor orange).
pub const SELECTED: [f32; 3] = [1.0, 0.55, 0.1];

#[derive(Default)]
pub struct Scene {
    /// Indexed by handle slot.
    brushes: Vec<Option<BrushEntry>>,
    /// Last assembled `(slot, gen, rev)` per brush row and per thing row.
    brush_key: Vec<(u32, u32, u32)>,
    thing_key: Vec<(u32, u32, u32)>,
    sel_key: Vec<ObjectRef>,
    pub mesh: Option<Mesh>,
    /// Brushes whose geometry was recomputed by the last `sync`.
    pub rebuilt_last: usize,
    /// Total brush geometry rebuilds since creation.
    pub rebuilt_total: usize,
}

fn key(h: Handle, rev: u32) -> (u32, u32, u32) {
    (h.slot, h.gen, rev)
}

impl Scene {
    pub fn new() -> Scene {
        Scene::default()
    }

    /// Refresh the caches from `world`; returns whether the assembled mesh
    /// changed (the GPU buffers need an upload).
    pub fn sync(&mut self, world: &World, selection: &[ObjectRef]) -> bool {
        let b = &world.brushes;
        self.rebuilt_last = 0;
        let mut brush_key = Vec::with_capacity(b.len());
        for row in 0..b.len() {
            let h = b.handle(row);
            let rev = b.revision[row];
            brush_key.push(key(h, rev));
            let slot = h.slot as usize;
            if self.brushes.len() <= slot {
                self.brushes.resize_with(slot + 1, || None);
            }
            let fresh = matches!(&self.brushes[slot], Some(e) if e.gen == h.gen && e.rev == rev);
            if !fresh {
                let rec = &b.records[row];
                let (mut verts, mut indices) = (Vec::new(), Vec::new());
                brush_mesh(rec, b.flags[row], &mut verts, &mut indices);
                let (lo, hi) = brush_bounds(rec);
                self.brushes[slot] = Some(BrushEntry { gen: h.gen, rev, verts, indices, lo, hi });
                self.rebuilt_last += 1;
            }
        }
        self.rebuilt_total += self.rebuilt_last;
        let t = &world.things;
        let thing_key: Vec<_> = (0..t.len()).map(|r| key(t.handle(r), t.revision[r])).collect();
        let changed = self.mesh.is_none()
            || brush_key != self.brush_key
            || thing_key != self.thing_key
            || selection != self.sel_key.as_slice();
        if changed {
            self.brush_key = brush_key;
            self.thing_key = thing_key;
            self.sel_key = selection.to_vec();
            self.mesh = Some(self.assemble(world, selection));
        }
        changed
    }

    /// Cached world bounds of a brush row's handle (after `sync`).
    pub fn brush_bounds(&self, h: Handle) -> Option<([f64; 3], [f64; 3])> {
        match self.brushes.get(h.slot as usize)? {
            Some(e) if e.gen == h.gen => Some((e.lo, e.hi)),
            _ => None,
        }
    }

    fn assemble(&self, world: &World, selection: &[ObjectRef]) -> Mesh {
        let mut m = Mesh::empty();
        m.brushes_total = world.brushes.len();
        let selected = |o: ObjectRef| selection.contains(&o);
        for row in 0..world.brushes.len() {
            let h = world.brushes.handle(row);
            let Some(Some(e)) = self.brushes.get(h.slot as usize) else { continue };
            if e.verts.is_empty() {
                continue;
            }
            m.brushes_drawn += 1;
            let base = m.vertices.len() as u32;
            let sel = selected(ObjectRef::Brush(h));
            m.vertices.extend(e.verts.iter().map(|v| {
                let mut v = *v;
                if sel {
                    for k in 0..3 {
                        v[6 + k] = v[6 + k] * 0.35 + SELECTED[k] * 0.65;
                    }
                }
                v
            }));
            m.indices.extend(e.indices.iter().map(|i| i + base));
        }
        m.grow_bounds_from_vertices();
        for row in 0..world.things.len() {
            let h = world.things.handle(row);
            let kind = &*world.things.kind[row];
            let p = world.things.pos[row];
            let half = thing_half(kind);
            let col = if selected(ObjectRef::Thing(h)) { SELECTED } else { thing_colour(kind) };
            push_box(&mut m, [p.x, p.y, p.z], half, col);
        }
        m
    }
}

/// Marker half extents for an entity in the 3D view (the monster hull; a
/// small cube otherwise, starts included, so a camera at a start's eye is
/// outside its marker).
pub fn thing_half(kind: &str) -> [f64; 3] {
    match kind {
        "monster" => [25.0, 50.0, 25.0],
        _ => [8.0, 8.0, 8.0],
    }
}

/// A stable, light colour per entity type.
pub fn thing_colour(kind: &str) -> [f32; 3] {
    match kind {
        "playerstart" => [0.2, 0.9, 0.3],
        "monster" => [0.9, 0.25, 0.25],
        "light" | "dlight" | "spotlight" => [1.0, 0.95, 0.5],
        _ => {
            let mut h: u32 = 2166136261;
            for b in kind.bytes() {
                h = (h ^ b as u32).wrapping_mul(16777619);
            }
            let f = |s: u32| 0.45 + ((h >> s) & 0xff) as f32 / 255.0 * 0.5;
            [f(0), f(8), f(16)]
        }
    }
}

fn push_box(m: &mut Mesh, c: [f64; 3], h: [f64; 3], col: [f32; 3]) {
    // (normal axis, sign): six faces, four corners each.
    for axis in 0..3 {
        for sign in [-1.0f64, 1.0] {
            let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
            let mut n = [0.0f32; 3];
            n[axis] = sign as f32;
            let base = m.vertices.len() as u32;
            for (su, sv) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                let mut p = c;
                p[axis] += sign * h[axis];
                p[u] += su * h[u];
                p[v] += sv * h[v];
                m.vertices.push([p[0] as f32, p[1] as f32, p[2] as f32, n[0], n[1], n[2], col[0], col[1], col[2]]);
            }
            m.indices.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
        }
    }
}
