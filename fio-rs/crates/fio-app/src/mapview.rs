//! Load a shipped map through the full fio-world pipeline and turn the
//! world's brushes into a triangle mesh (positions, normals, colours).
//!
//! Vertices retain their authored brush centre and row slot. The render
//! pipeline uses those to apply the frame's mover/door transform without
//! rebuilding or rewriting the static mesh.

use fio_entities::{EntityContext, EntityEnv, Registry};
use fio_format::ids::OsUuids;
use fio_geometry::{brush, faces, kinds, placement::authored_box};
use fio_world::store::brush_flags as bf;
use fio_world::World;

#[derive(Clone, Copy, Debug)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub colour: [f32; 3],
    /// Authored bounds centre: the local pivot used by mover and door spins.
    pub anchor: [f32; 3],
    /// BrushStore row, which is also TransformTable's render slot.
    pub slot: u32,
}

pub struct Mesh {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    pub brushes_total: usize,
    pub brushes_drawn: usize,
    pub bounds: ([f64; 3], [f64; 3]),
}

pub fn load_world(path: &str) -> Result<World, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    let doc = fio_json::parse_bytes(&bytes).map_err(|e| format!("{path}: {e:?}"))?;
    load_doc(&doc)
}

/// Load a map document (already parsed) through the full pipeline.
pub fn load_doc(doc: &fio_json::Value) -> Result<World, String> {
    let mut reg = Registry::core(EntityEnv::default());
    fio_entities::plugins::register_shipped_plugins(&mut reg).map_err(|e| format!("{e:?}"))?;
    let mut cx = EntityContext::deterministic();
    let mut ids = OsUuids;
    let (world, report) = fio_world::load::load_map(doc, &reg, &mut cx, &mut ids, || {
        "1970-01-01T00:00:00".into()
    })
    .map_err(|e| format!("load_map: {e:?}"))?;
    for w in report.warnings.iter().take(5) {
        eprintln!("map warning: {w}");
    }
    Ok(world)
}

/// First PlayerStart position, if any.
pub fn player_start(world: &World) -> Option<[f64; 3]> {
    let i = world
        .things
        .kind
        .iter()
        .position(|k| &**k == "playerstart")?;
    let p = world.things.pos[i];
    Some([p.x, p.y, p.z])
}

fn colour_for(tex: &str) -> [f32; 3] {
    let stem = faces::texture_stem(tex);
    if stem.is_empty() {
        return [0.6, 0.6, 0.62];
    }
    let mut h: u32 = 2166136261;
    for b in stem.bytes() {
        h = (h ^ b as u32).wrapping_mul(16777619);
    }
    let hue = (h % 360) as f32 / 60.0;
    let (s, v) = (0.45, 0.85);
    let c = v * s;
    let x = c * (1.0 - (hue % 2.0 - 1.0).abs());
    let (r, g, b) = match hue as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    [r + m, g + m, b + m]
}

/// CPU reference for the vertex shader's centre + axis-angle transform.
///
/// Python's mover/render contract stores the current brush centre and an
/// optional axis-angle spin. Geometry is authored around `anchor`; for a
/// swing door the changing centre accounts for the hinge arc while the spin
/// rotates the leaf around that same authored centre.
pub fn transform_vertex(
    position: [f32; 3],
    normal: [f32; 3],
    anchor: [f32; 3],
    centre: [f32; 3],
    rotation: [f32; 4],
) -> ([f32; 3], [f32; 3]) {
    let offset = [
        position[0] - anchor[0],
        position[1] - anchor[1],
        position[2] - anchor[2],
    ];
    let moved = [
        position[0] + centre[0] - anchor[0],
        position[1] + centre[1] - anchor[1],
        position[2] + centre[2] - anchor[2],
    ];
    let axis_len_sq =
        rotation[0] * rotation[0] + rotation[1] * rotation[1] + rotation[2] * rotation[2];
    // Match Python brush_placement.rotation_matrix: zero angle or an axis
    // no longer than MIN_AXIS (0.001) leaves the geometry unturned.
    if rotation[3] == 0.0 || axis_len_sq <= 1.0e-6 {
        return (moved, normal);
    }

    let inv_len = axis_len_sq.sqrt().recip();
    let axis = [
        rotation[0] * inv_len,
        rotation[1] * inv_len,
        rotation[2] * inv_len,
    ];
    let angle = rotation[3].to_radians();
    let (sin, cos) = angle.sin_cos();
    let rotate = |v: [f32; 3]| {
        let dot = axis[0] * v[0] + axis[1] * v[1] + axis[2] * v[2];
        let cross = [
            axis[1] * v[2] - axis[2] * v[1],
            axis[2] * v[0] - axis[0] * v[2],
            axis[0] * v[1] - axis[1] * v[0],
        ];
        [
            v[0] * cos + cross[0] * sin + axis[0] * dot * (1.0 - cos),
            v[1] * cos + cross[1] * sin + axis[1] * dot * (1.0 - cos),
            v[2] * cos + cross[2] * sin + axis[2] * dot * (1.0 - cos),
        ]
    };
    let spun = rotate(offset);
    (
        [
            centre[0] + spun[0],
            centre[1] + spun[1],
            centre[2] + spun[2],
        ],
        rotate(normal),
    )
}

pub fn build_mesh(world: &World) -> Mesh {
    let mut m = Mesh {
        vertices: vec![],
        indices: vec![],
        brushes_total: world.brushes.len(),
        brushes_drawn: 0,
        bounds: ([f64::MAX; 3], [f64::MIN; 3]),
    };
    let solver = brush::Solve;
    for (row, rec) in world.brushes.records.iter().enumerate() {
        let f = world.brushes.flags[row];
        if f & (bf::HIDDEN | bf::DISABLED | bf::TRIGGER | bf::WATER) != 0
            || kinds::is_water_or_fog(rec)
            || kinds::is_gravity_volume(rec)
            || faces::is_clip(rec)
            || faces::solid_tool_kind(rec).is_some()
            || brush::is_curve(rec)
        {
            continue;
        }
        let Some(shape) = brush::get_shape(rec, &solver) else {
            continue;
        };
        if !shape.is_valid() {
            continue;
        }
        let authored = authored_box(rec, &solver);
        let anchor = [authored[0] as f32, authored[1] as f32, authored[2] as f32];
        let mut drawn = false;
        for face in shape.faces() {
            let tex = face.texture_str().unwrap_or("");
            if !tex.is_empty() && faces::is_tool_texture(tex) {
                continue;
            }
            if face.indices.len() < 3 {
                continue;
            }
            let col = colour_for(tex);
            let n = [
                face.normal.x as f32,
                face.normal.y as f32,
                face.normal.z as f32,
            ];
            let base = m.vertices.len() as u32;
            for &i in face.indices {
                let p = shape.mesh.verts[i as usize];
                for (k, v) in [p.x, p.y, p.z].into_iter().enumerate() {
                    m.bounds.0[k] = m.bounds.0[k].min(v);
                    m.bounds.1[k] = m.bounds.1[k].max(v);
                }
                m.vertices.push(Vertex {
                    position: [p.x as f32, p.y as f32, p.z as f32],
                    normal: n,
                    colour: col,
                    anchor,
                    slot: row as u32,
                });
            }
            for t in 1..face.indices.len() as u32 - 1 {
                m.indices.extend([base, base + t, base + t + 1]);
            }
            drawn = true;
        }
        if drawn {
            m.brushes_drawn += 1;
        }
    }
    m
}

#[cfg(test)]
mod tests {
    use super::transform_vertex;

    fn close(actual: [f32; 3], expected: [f32; 3]) {
        for axis in 0..3 {
            assert!(
                (actual[axis] - expected[axis]).abs() < 1.0e-5,
                "axis {axis}: expected {:?}, got {:?}",
                expected,
                actual
            );
        }
    }

    #[test]
    fn mover_translation_offsets_position_without_changing_normal() {
        let (position, normal) = transform_vertex(
            [12.0, 4.0, -3.0],
            [0.0, 1.0, 0.0],
            [10.0, 0.0, 0.0],
            [30.0, 5.0, -2.0],
            [0.0; 4],
        );
        close(position, [32.0, 9.0, -5.0]);
        close(normal, [0.0, 1.0, 0.0]);
    }

    #[test]
    fn degenerate_spin_axis_matches_python_min_axis_guard() {
        let (position, normal) = transform_vertex(
            [2.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0; 3],
            [5.0, 0.0, 0.0],
            [0.0005, 0.0, 0.0, 90.0],
        );
        close(position, [7.0, 0.0, 0.0]);
        close(normal, [1.0, 0.0, 0.0]);
    }

    #[test]
    fn nonzero_tiny_angle_is_not_discarded() {
        let (position, _) = transform_vertex(
            [100_000_000.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0; 3],
            [0.0; 3],
            [0.0, 1.0, 0.0, 1.0e-7],
        );
        assert!((position[2] + 0.17453292).abs() < 1.0e-5);
    }

    #[test]
    fn swing_spin_rotates_geometry_and_normal_about_authored_centre() {
        let (position, normal) = transform_vertex(
            [1.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0; 3],
            [10.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 90.0],
        );
        close(position, [10.0, 0.0, -1.0]);
        close(normal, [0.0, 0.0, -1.0]);
    }
}
