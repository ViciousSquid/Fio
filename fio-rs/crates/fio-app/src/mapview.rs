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

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BrushRange {
    pub vertex_start: usize,
    pub vertex_count: usize,
    pub index_start: usize,
    pub index_count: usize,
    /// Bounds contributed by this brush, used to update the mesh bounds
    /// without walking all vertices after a row-local refresh.
    pub bounds: Option<([f64; 3], [f64; 3])>,
}

pub struct Mesh {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    /// One contiguous vertex/index range for each BrushStore row.
    pub brush_ranges: Vec<BrushRange>,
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

#[derive(Default)]
struct BrushMesh {
    vertices: Vec<Vertex>,
    /// Indices relative to this brush's first vertex.
    indices: Vec<u32>,
    bounds: Option<([f64; 3], [f64; 3])>,
}

fn build_brush_mesh(rec: &fio_json::Map, flags: u16, row: usize) -> BrushMesh {
    let mut mesh = BrushMesh::default();
    if flags & (bf::HIDDEN | bf::DISABLED | bf::TRIGGER | bf::WATER) != 0
        || rec
            .get("_group_model_proxy")
            .is_some_and(fio_json::Value::truthy)
        || kinds::is_water_or_fog(rec)
        || kinds::is_gravity_volume(rec)
        || faces::is_clip(rec)
        || faces::solid_tool_kind(rec).is_some()
        || brush::is_curve(rec)
    {
        return mesh;
    }

    let solver = brush::Solve;
    let Some(shape) = brush::get_shape(rec, &solver) else {
        return mesh;
    };
    if !shape.is_valid() {
        return mesh;
    }
    let authored = authored_box(rec, &solver);
    let anchor = [authored[0] as f32, authored[1] as f32, authored[2] as f32];

    let mut lo = [f64::MAX; 3];
    let mut hi = [f64::MIN; 3];
    let mut has_bounds = false;
    for face in shape.faces() {
        let tex = face.texture_str().unwrap_or("");
        if !tex.is_empty() && faces::is_tool_texture(tex) {
            continue;
        }
        if face.indices.len() < 3 {
            continue;
        }
        let col = colour_for(tex);
        let normal = [
            face.normal.x as f32,
            face.normal.y as f32,
            face.normal.z as f32,
        ];
        let base = mesh.vertices.len() as u32;
        for &i in face.indices {
            let p = shape.mesh.verts[i as usize];
            let point = [p.x, p.y, p.z];
            for axis in 0..3 {
                lo[axis] = lo[axis].min(point[axis]);
                hi[axis] = hi[axis].max(point[axis]);
            }
            has_bounds = true;
            mesh.vertices.push(Vertex {
                position: [p.x as f32, p.y as f32, p.z as f32],
                normal,
                colour: col,
                anchor,
                slot: row as u32,
            });
        }
        for triangle in 1..face.indices.len() as u32 - 1 {
            mesh.indices
                .extend([base, base + triangle, base + triangle + 1]);
        }
    }
    if has_bounds {
        mesh.bounds = Some((lo, hi));
    }
    mesh
}

/// Replace the geometry for selected rows when their vertex and index counts
/// are unchanged. A topology/visibility change returns false without
/// modifying the mesh, allowing the caller to fall back to a full rebuild.
///
/// This is the Rust equivalent of Python RenderTable's row-local refresh
/// discipline: unchanged rows keep their existing ranges; only named rows
/// are re-resolved. Structural row changes are handled by the caller.
pub fn refresh_brush_rows(mesh: &mut Mesh, world: &World, rows: &[usize]) -> bool {
    if mesh.brush_ranges.len() != world.brushes.len() {
        return false;
    }

    let mut rows = rows.to_vec();
    rows.sort_unstable();
    rows.dedup();

    // Prepare every replacement first. A failed count check must not leave a
    // partially updated mesh behind.
    let mut replacements = Vec::with_capacity(rows.len());
    for row in rows {
        let Some(record) = world.brushes.records.get(row) else {
            return false;
        };
        let Some(&flags) = world.brushes.flags.get(row) else {
            return false;
        };
        let replacement = build_brush_mesh(record, flags, row);
        let range = mesh.brush_ranges[row];
        if replacement.vertices.len() != range.vertex_count
            || replacement.indices.len() != range.index_count
        {
            return false;
        }
        replacements.push((row, replacement));
    }

    for (row, replacement) in replacements {
        let range = mesh.brush_ranges[row];
        let vertex_end = range.vertex_start + range.vertex_count;
        mesh.vertices[range.vertex_start..vertex_end].copy_from_slice(&replacement.vertices);

        let index_end = range.index_start + range.index_count;
        for (destination, local) in mesh.indices[range.index_start..index_end]
            .iter_mut()
            .zip(replacement.indices)
        {
            *destination = range.vertex_start as u32 + local;
        }
        mesh.brush_ranges[row].bounds = replacement.bounds;
    }

    mesh.brushes_drawn = mesh
        .brush_ranges
        .iter()
        .filter(|range| range.vertex_count != 0)
        .count();

    // One compact pass over brush rows, not all mesh vertices.
    let mut lo = [f64::MAX; 3];
    let mut hi = [f64::MIN; 3];
    for (row_lo, row_hi) in mesh.brush_ranges.iter().filter_map(|r| r.bounds) {
        for axis in 0..3 {
            lo[axis] = lo[axis].min(row_lo[axis]);
            hi[axis] = hi[axis].max(row_hi[axis]);
        }
    }
    mesh.bounds = (lo, hi);
    true
}

/// Build the static brush mesh in BrushStore order. Each row owns a
/// contiguous range, so same-topology edits can patch just that range.
pub fn build_mesh(world: &World) -> Mesh {
    let mut mesh = Mesh {
        vertices: vec![],
        indices: vec![],
        brush_ranges: Vec::with_capacity(world.brushes.len()),
        brushes_total: world.brushes.len(),
        brushes_drawn: 0,
        bounds: ([f64::MAX; 3], [f64::MIN; 3]),
    };

    for (row, record) in world.brushes.records.iter().enumerate() {
        let part = build_brush_mesh(record, world.brushes.flags[row], row);
        let vertex_start = mesh.vertices.len();
        let index_start = mesh.indices.len();
        for local in part.indices {
            mesh.indices.push(vertex_start as u32 + local);
        }
        let vertex_count = part.vertices.len();
        let index_count = mesh.indices.len() - index_start;
        if let Some((lo, hi)) = part.bounds {
            for axis in 0..3 {
                mesh.bounds.0[axis] = mesh.bounds.0[axis].min(lo[axis]);
                mesh.bounds.1[axis] = mesh.bounds.1[axis].max(hi[axis]);
            }
        }
        if vertex_count != 0 {
            mesh.brushes_drawn += 1;
        }
        mesh.brush_ranges.push(BrushRange {
            vertex_start,
            vertex_count,
            index_start,
            index_count,
            bounds: part.bounds,
        });
        mesh.vertices.extend(part.vertices);
    }
    mesh
}

#[cfg(test)]
mod tests {
    use super::{build_mesh, transform_vertex};
    use fio_json::parse;
    use fio_render::TransformTable;
    use fio_sim::movers::MoverSystem;
    use fio_world::World;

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
    fn temporary_group_model_collision_brush_is_not_rendered() {
        let doc = parse(
            r#"{"version":5,"brushes":[
                {"id":"proxy","pos":[0,0,0],"size":[32,32,32],
                 "_model_collision":true,"_group_model_proxy":true}
            ],"things":[]}"#,
        )
        .unwrap();
        let world = World::from_level(&doc).unwrap();
        let mesh = build_mesh(&world);
        assert_eq!(mesh.brushes_total, 1);
        assert_eq!(mesh.brushes_drawn, 0);
        assert!(mesh.vertices.is_empty());
        assert!(mesh.indices.is_empty());
    }

    #[test]
    fn same_topology_brush_edit_refreshes_only_its_mesh_range() {
        use fio_json::Value;

        let doc = parse(
            r#"{"brushes":[
                {"id":"a","pos":[0,0,0],"size":[8,8,8]},
                {"id":"b","pos":[32,0,0],"size":[8,8,8]}
            ],"things":[]}"#,
        )
        .unwrap();
        let mut world = World::from_level(&doc).unwrap();
        let mut mesh = build_mesh(&world);
        assert_eq!(mesh.brush_ranges.len(), 2);
        let first = mesh.brush_ranges[0];
        let second = mesh.brush_ranges[1];
        let first_position = mesh.vertices[first.vertex_start].position;
        let old_second = mesh.vertices[second.vertex_start].position;

        let b = world.brushes.handle(1);
        assert!(world.set_brush_field(b, "pos", Value::vec3([64.0, 0.0, 0.0])));
        assert!(super::refresh_brush_rows(&mut mesh, &world, &[1, 1]));

        assert_eq!(mesh.vertices[first.vertex_start].position, first_position);
        assert_ne!(mesh.vertices[second.vertex_start].position, old_second);
        assert_eq!(mesh.brush_ranges[1].vertex_count, second.vertex_count);
        assert_eq!(mesh.brushes_drawn, 2);
    }

    #[test]
    fn row_refresh_falls_back_atomically_when_topology_changes() {
        use fio_json::Value;

        let doc = parse(
            r#"{"brushes":[
                {"id":"a","pos":[0,0,0],"size":[8,8,8]},
                {"id":"b","pos":[32,0,0],"size":[8,8,8]}
            ],"things":[]}"#,
        )
        .unwrap();
        let mut world = World::from_level(&doc).unwrap();
        let mut mesh = build_mesh(&world);
        let before = mesh.vertices[mesh.brush_ranges[1].vertex_start].position;

        let b = world.brushes.handle(1);
        assert!(world.set_brush_field(b, "hidden", Value::Bool(true)));
        assert!(!super::refresh_brush_rows(&mut mesh, &world, &[1]));

        // The unsuccessful patch did not partially apply the visibility edit.
        assert_eq!(
            mesh.vertices[mesh.brush_ranges[1].vertex_start].position,
            before
        );
        assert_eq!(mesh.brushes_drawn, 2);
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

    /// End-to-end CPU proof of the live mover render path.
    ///
    /// Oracle contracts:
    /// - Python LinearMovers._one: eased lift position at t=60.
    /// - Python Doors._swing_pose / MoverTable.publish: swing-door centre and
    ///   Y-axis rotation after opening.
    /// - Python brush_placement.rotation_matrix: rotate mesh vertices and
    ///   normals around the authored centre, then place at the published
    ///   runtime centre.
    #[test]
    fn live_lift_and_swing_door_transforms_reach_every_mesh_vertex() {
        let doc = parse(
            r#"{"version":5,"brushes":[
                {
                    "id":"lift","name":"lift",
                    "pos":[300,16,0],"size":[128,32,128],
                    "is_mover":true,"start_on":true,
                    "speed":96.0,"distance":256.0,"direction":[0,1,0]
                },
                {
                    "id":"swing","name":"swing",
                    "pos":[-64,88,208],"size":[128,176,8],
                    "is_door":true,"door_mode":"swing",
                    "door_hinge":"min","door_swing_side":"negative",
                    "door_swing_angle":90.0,"door_speed":200.0,"open_time":3.0
                }
            ],"things":[]}"#,
        )
        .unwrap();
        let world = World::from_level(&doc).unwrap();
        let lift = world.brushes.handle(0);
        let swing = world.brushes.handle(1);

        // Keep the mesh static: only the dense transform columns may move it.
        let mesh = build_mesh(&world);
        assert!(!mesh.vertices.is_empty());
        let mut movers = MoverSystem::new(&world);
        let mut table = TransformTable::from_world(&world);

        // Python's ease-in-out at progress 0.375 is 0.2109375, so
        // 256 * ease(0.375) = 54 units above the authored lift centre.
        for _ in 0..60 {
            movers.advance_mover(lift, &world, 1.0 / 60.0);
        }

        // A fixed negative hinge side removes player-position ambiguity.
        assert_eq!(
            movers.door_input_at(swing, "open", &world, Some([-64.0, 100.0, 300.0])),
            Some("OnOpen")
        );
        for _ in 0..120 {
            movers.advance_door(swing, &world, 1.0 / 60.0);
        }

        assert_eq!(movers.publish_render_table(&world, &mut table), 2);
        let lift_slot = table.slot_of(lift).unwrap();
        let swing_slot = table.slot_of(swing).unwrap();

        let lift_centre = [
            table.bounds[lift_slot * 6] as f32,
            table.bounds[lift_slot * 6 + 1] as f32,
            table.bounds[lift_slot * 6 + 2] as f32,
        ];
        close(lift_centre, [300.0, 70.0, 0.0]);
        assert_eq!(&table.rot[lift_slot * 4..lift_slot * 4 + 4], &[0.0; 4]);

        let swing_centre = [
            table.bounds[swing_slot * 6] as f32,
            table.bounds[swing_slot * 6 + 1] as f32,
            table.bounds[swing_slot * 6 + 2] as f32,
        ];
        close(swing_centre, [-124.0, 88.0, 140.0]);
        assert_eq!(
            &table.rot[swing_slot * 4..swing_slot * 4 + 4],
            &[0.0, 1.0, 0.0, 90.0]
        );

        let mut lift_vertices = 0;
        let mut swing_vertices = 0;
        for vertex in &mesh.vertices {
            if vertex.slot as usize == lift_slot {
                let (position, normal) = transform_vertex(
                    vertex.position,
                    vertex.normal,
                    vertex.anchor,
                    lift_centre,
                    [0.0; 4],
                );
                close(
                    position,
                    [
                        vertex.position[0],
                        vertex.position[1] + 54.0,
                        vertex.position[2],
                    ],
                );
                close(normal, vertex.normal);
                lift_vertices += 1;
            } else if vertex.slot as usize == swing_slot {
                let (position, normal) = transform_vertex(
                    vertex.position,
                    vertex.normal,
                    vertex.anchor,
                    swing_centre,
                    [0.0, 1.0, 0.0, 90.0],
                );
                let offset = [
                    vertex.position[0] - vertex.anchor[0],
                    vertex.position[1] - vertex.anchor[1],
                    vertex.position[2] - vertex.anchor[2],
                ];
                // Exact +90 degree Y rotation, independently expressed in
                // the same row/column convention as Python's rotation_matrix.
                close(
                    position,
                    [
                        swing_centre[0] + offset[2],
                        swing_centre[1] + offset[1],
                        swing_centre[2] - offset[0],
                    ],
                );
                close(
                    normal,
                    [vertex.normal[2], vertex.normal[1], -vertex.normal[0]],
                );
                swing_vertices += 1;
            }
        }
        assert!(lift_vertices >= 8, "only {lift_vertices} lift vertices");
        assert!(swing_vertices >= 8, "only {swing_vertices} swing vertices");

        // Rendering is a projection only; authored placements remain intact.
        assert_eq!(
            world
                .brushes
                .record(lift)
                .unwrap()
                .get("pos")
                .unwrap()
                .as_vec3(),
            Some([300.0, 16.0, 0.0])
        );
        assert_eq!(
            world
                .brushes
                .record(swing)
                .unwrap()
                .get("pos")
                .unwrap()
                .as_vec3(),
            Some([-64.0, 88.0, 208.0])
        );
    }
}
