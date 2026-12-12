//! Temporary collision-brush proxies for model Things carried by mover groups.
//!
//! Python oracle: engine.logic_collision::build_model_collision_brushes and
//! engine.logic_groups::CarriedModels.  The native player collision pipeline
//! consumes convex brush planes, not arbitrary triangle soups.  Therefore
//! mesh-mode OBJ proxies use a bounded convex hull of the model vertices;
//! this preserves a useful model-shaped collider for convex props such as
//! barrels while deliberately not claiming exact concave triangle parity.

use std::fs;
use std::path::{Path, PathBuf};

use fio_geometry::convex::ConvexGeometry;
use fio_geometry::planes::convex_hull_planes;
use fio_json::{Map, Value};
use fio_math::DVec3;

const HULL_POINTS: usize = 40;
const HULL_EPS: f64 = 1.0e-6;

#[derive(Clone, Debug)]
pub struct ModelProxyGeometry {
    pub record: Map,
    /// Centre returned by authored_box(proxy), in world coordinates.
    pub centre: [f64; 3],
    pub mode: &'static str,
}

#[derive(Clone, Copy)]
struct Bounds {
    low: [f64; 3],
    high: [f64; 3],
}

impl Bounds {
    fn from_points(points: &[DVec3]) -> Option<Self> {
        let first = *points.first()?;
        let mut low = [first.x, first.y, first.z];
        let mut high = low;
        for p in &points[1..] {
            for axis in 0..3 {
                low[axis] = low[axis].min(p[axis]);
                high[axis] = high[axis].max(p[axis]);
            }
        }
        Some(Self { low, high })
    }

    fn centre_half(self) -> ([f64; 3], [f64; 3]) {
        let mut centre = [0.0; 3];
        let mut half = [0.0; 3];
        for axis in 0..3 {
            centre[axis] = (self.low[axis] + self.high[axis]) * 0.5;
            half[axis] = (self.high[axis] - self.low[axis]) * 0.5;
        }
        (centre, half)
    }
}

fn number(value: Option<&Value>, default: f64) -> f64 {
    value
        .and_then(fio_geometry::py::py_float)
        .unwrap_or(default)
}

fn truthy(props: &Map, key: &str) -> bool {
    props.get(key).is_some_and(Value::truthy)
}

fn scale_of(props: &Map) -> Option<[f64; 3]> {
    let Some(value) = props.get("scale") else {
        return Some([1.0; 3]);
    };
    if let Some(scalar) = fio_geometry::py::py_float(value) {
        return scalar.is_finite().then_some([scalar; 3]);
    }
    let array = value.as_array()?;
    if array.len() < 3 {
        return None;
    }
    let out = [
        fio_geometry::py::py_float(&array[0])?,
        fio_geometry::py::py_float(&array[1])?,
        fio_geometry::py::py_float(&array[2])?,
    ];
    out.iter().all(|v| v.is_finite()).then_some(out)
}

fn rotation_of(props: &Map) -> [f64; 3] {
    let Some(values) = props.get("rotation").and_then(Value::as_array) else {
        return [0.0; 3];
    };
    [
        number(values.first(), 0.0),
        number(values.get(1), 0.0),
        number(values.get(2), 0.0),
    ]
}

/// Python model_basis: Ry(yaw) @ Rx(pitch) @ Rz(roll) @ diag(scale).
fn model_basis(rotation: [f64; 3], scale: [f64; 3]) -> [[f64; 3]; 3] {
    let (pitch, yaw, roll) = (
        rotation[0].to_radians(),
        rotation[1].to_radians(),
        rotation[2].to_radians(),
    );
    let (sy, cy) = yaw.sin_cos();
    let (sp, cp) = pitch.sin_cos();
    let (sr, cr) = roll.sin_cos();

    // Rz @ S
    let rz_s = [
        [cr * scale[0], -sr * scale[1], 0.0],
        [sr * scale[0], cr * scale[1], 0.0],
        [0.0, 0.0, scale[2]],
    ];
    // Rx @ (Rz @ S)
    let rx_rz_s = [
        rz_s[0],
        [
            cp * rz_s[1][0] - sp * rz_s[2][0],
            cp * rz_s[1][1] - sp * rz_s[2][1],
            cp * rz_s[1][2] - sp * rz_s[2][2],
        ],
        [
            sp * rz_s[1][0] + cp * rz_s[2][0],
            sp * rz_s[1][1] + cp * rz_s[2][1],
            sp * rz_s[1][2] + cp * rz_s[2][2],
        ],
    ];
    // Ry @ (Rx @ Rz @ S)
    [
        [
            cy * rx_rz_s[0][0] + sy * rx_rz_s[2][0],
            cy * rx_rz_s[0][1] + sy * rx_rz_s[2][1],
            cy * rx_rz_s[0][2] + sy * rx_rz_s[2][2],
        ],
        rx_rz_s[1],
        [
            -sy * rx_rz_s[0][0] + cy * rx_rz_s[2][0],
            -sy * rx_rz_s[0][1] + cy * rx_rz_s[2][1],
            -sy * rx_rz_s[0][2] + cy * rx_rz_s[2][2],
        ],
    ]
}

fn transform(matrix: [[f64; 3]; 3], p: [f64; 3]) -> DVec3 {
    DVec3::new(
        matrix[0][0] * p[0] + matrix[0][1] * p[1] + matrix[0][2] * p[2],
        matrix[1][0] * p[0] + matrix[1][1] * p[1] + matrix[1][2] * p[2],
        matrix[2][0] * p[0] + matrix[2][1] * p[1] + matrix[2][2] * p[2],
    )
}

fn candidate_paths(model_path: &str) -> Vec<PathBuf> {
    let portable = model_path.replace('\\', "/");
    let mut paths = Vec::new();
    let direct = PathBuf::from(&portable);
    paths.push(direct.clone());

    if portable.starts_with("assets/") {
        paths.push(Path::new("..").join(&portable));
        paths.push(Path::new("../../..").join(&portable));
        paths.push(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../../")
                .join(&portable),
        );
    } else {
        paths.push(Path::new("assets/models").join(&portable));
        paths.push(Path::new("../assets/models").join(&portable));
        paths.push(Path::new("../../../assets/models").join(&portable));
        paths.push(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../../assets/models")
                .join(&portable),
        );
    }

    // Cargo runs crate tests from the package directory (fio-rs/crates/fio-sim),
    // whereas the Python editor resolves assets from the repository root.
    // Include the manifest-relative repository asset path as well as cwd paths.
    paths.dedup();
    paths
}

/// Read the OBJ CPU positions and confirm at least one usable face exists.
/// Coordinates and origin repair follow LogicCollision._read_model_file_mesh.
fn read_obj_vertices(model_path: &str) -> Option<Vec<DVec3>> {
    if !model_path.to_ascii_lowercase().ends_with(".obj") {
        return None;
    }
    let source = candidate_paths(model_path)
        .into_iter()
        .find_map(|path| fs::read_to_string(path).ok())?;

    let mut raw = Vec::<[f32; 3]>::new();
    let mut has_face = false;
    for line in source.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("v ") {
            let mut fields = rest.split_whitespace();
            let (Some(x), Some(y), Some(z)) = (fields.next(), fields.next(), fields.next()) else {
                continue;
            };
            let parsed = (x.parse::<f32>(), y.parse::<f32>(), z.parse::<f32>());
            if let (Ok(x), Ok(y), Ok(z)) = parsed {
                if x.is_finite() && y.is_finite() && z.is_finite() {
                    raw.push([x, y, z]);
                }
            }
        } else if let Some(rest) = line.strip_prefix("f ") {
            let count = rest
                .split_whitespace()
                .filter(|part| {
                    let index = part.split('/').next().unwrap_or("");
                    index.parse::<i64>().is_ok()
                })
                .count();
            if count >= 3 {
                has_face = true;
            }
        }
    }
    if raw.len() < 4 || !has_face {
        return None;
    }

    let mut low = raw[0];
    let mut high = raw[0];
    for p in &raw[1..] {
        for axis in 0..3 {
            low[axis] = low[axis].min(p[axis]);
            high[axis] = high[axis].max(p[axis]);
        }
    }
    // Match Python's float32 source centre and its max(half_extent * 4, 2)
    // threshold before converting the repaired vertices to float64.
    let mut centre = [0.0f32; 3];
    let mut threshold = [0.0f32; 3];
    for axis in 0..3 {
        centre[axis] = (low[axis] + high[axis]) * 0.5;
        threshold[axis] = ((high[axis] - low[axis]) * 2.0).max(2.0);
    }
    let offset = [
        if centre[0].abs() > threshold[0] {
            centre[0]
        } else {
            0.0
        },
        if centre[1].abs() > threshold[1] {
            centre[1]
        } else {
            0.0
        },
        if centre[2].abs() > threshold[2] {
            centre[2]
        } else {
            0.0
        },
    ];
    Some(
        raw.into_iter()
            .map(|p| {
                DVec3::new(
                    (p[0] - offset[0]) as f64,
                    (p[1] - offset[1]) as f64,
                    (p[2] - offset[2]) as f64,
                )
            })
            .collect(),
    )
}

/// Deterministic farthest-point reduction to fio-geometry's 40-point hull cap.
/// The six axis extrema are seeded first, so broad extents are retained.
fn reduce_hull_points(points: &[DVec3]) -> Vec<DVec3> {
    if points.len() <= HULL_POINTS {
        return points.to_vec();
    }
    let mut selected = Vec::<usize>::new();
    for axis in 0..3 {
        let mut low = 0usize;
        let mut high = 0usize;
        for i in 1..points.len() {
            if points[i][axis] < points[low][axis] {
                low = i;
            }
            if points[i][axis] > points[high][axis] {
                high = i;
            }
        }
        for i in [low, high] {
            if !selected.contains(&i) {
                selected.push(i);
            }
        }
    }
    while selected.len() < HULL_POINTS {
        let mut best = None;
        let mut best_distance = f64::NEG_INFINITY;
        for (i, point) in points.iter().enumerate() {
            if selected.contains(&i) {
                continue;
            }
            let mut nearest = f64::INFINITY;
            for &chosen in &selected {
                let dx = point.x - points[chosen].x;
                let dy = point.y - points[chosen].y;
                let dz = point.z - points[chosen].z;
                nearest = nearest.min(dx * dx + dy * dy + dz * dz);
            }
            if nearest > best_distance {
                best_distance = nearest;
                best = Some(i);
            }
        }
        let Some(i) = best else { break };
        selected.push(i);
    }
    selected.into_iter().map(|i| points[i]).collect()
}

fn set_box_record(record: &mut Map, centre: [f64; 3], size: [f64; 3]) {
    record.insert("pos", Value::vec3(centre));
    record.insert("size", Value::vec3(size));
}

fn model_bounds(points: &[DVec3]) -> Bounds {
    Bounds::from_points(points).unwrap_or(Bounds {
        low: [-32.0; 3],
        high: [32.0; 3],
    })
}

/// Build the collision brush body for one grouped model Thing.  Unsupported
/// formats and unreadable models follow Python's 64-unit fallback box.
pub fn build_model_proxy(props: &Map, thing_pos: [f64; 3]) -> Option<ModelProxyGeometry> {
    if truthy(props, "no_collision") {
        return None;
    }
    let model_path = props.get("model_path").and_then(Value::as_str)?.trim();
    if model_path.is_empty() {
        return None;
    }
    let scale = scale_of(props)?;
    let rotation = rotation_of(props);
    let basis = model_basis(rotation, scale);

    let collision_size = props.get("collision_size").and_then(Value::as_array);
    let custom_aabb =
        collision_size.filter(|a| a.len() == 3 && a.iter().any(|v| number(Some(v), 0.0) != 0.0));
    if let Some(size) = custom_aabb {
        let dimensions = [
            number(size.first(), 0.0),
            number(size.get(1), 0.0),
            number(size.get(2), 0.0),
        ];
        let mut record = Map::new();
        set_box_record(&mut record, thing_pos, dimensions);
        return Some(ModelProxyGeometry {
            record,
            centre: thing_pos,
            mode: "aabb",
        });
    }

    // Explicit collision_size is entity-authored and remains valid for
    // billboard Props. A billboard without that override has no model shape.
    if props
        .get("render_mode")
        .and_then(Value::as_str)
        .unwrap_or("model")
        .eq_ignore_ascii_case("billboard")
    {
        return None;
    }

    let vertices = read_obj_vertices(model_path);
    let has_model_mesh = vertices.is_some();
    let vertices = vertices.unwrap_or_else(|| {
        vec![
            DVec3::new(-32.0, -32.0, -32.0),
            DVec3::new(-32.0, -32.0, 32.0),
            DVec3::new(-32.0, 32.0, -32.0),
            DVec3::new(-32.0, 32.0, 32.0),
            DVec3::new(32.0, -32.0, -32.0),
            DVec3::new(32.0, -32.0, 32.0),
            DVec3::new(32.0, 32.0, -32.0),
            DVec3::new(32.0, 32.0, 32.0),
        ]
    });
    let source_bounds = model_bounds(&vertices);
    let local_points: Vec<DVec3> = vertices
        .iter()
        .map(|v| transform(basis, v.to_array()))
        .collect();
    let transformed_bounds = model_bounds(&local_points);
    let (local_centre, _local_half) = transformed_bounds.centre_half();
    let world_centre = [
        thing_pos[0] + local_centre[0],
        thing_pos[1] + local_centre[1],
        thing_pos[2] + local_centre[2],
    ];

    let collision_shape = props
        .get("collision_shape")
        .and_then(Value::as_str)
        .unwrap_or("aabb");
    if has_model_mesh
        && (collision_shape.eq_ignore_ascii_case("mesh")
            || collision_shape.eq_ignore_ascii_case("simple"))
    {
        let selected = reduce_hull_points(&local_points);
        let planes = convex_hull_planes(&selected, HULL_EPS);
        let hull = ConvexGeometry::from_planes(&planes);
        if hull.is_valid() {
            let shape = hull.shape_box();
            let mut record = Map::new();
            record.insert("pos", Value::vec3(thing_pos));
            record.insert(
                "size",
                Value::vec3([shape[3] * 2.0, shape[4] * 2.0, shape[5] * 2.0]),
            );
            let mut geometry = Map::new();
            geometry.insert(
                "planes",
                Value::Array(planes.into_iter().map(Value::Object).collect()),
            );
            record.insert("geometry", Value::Object(geometry));
            return Some(ModelProxyGeometry {
                record,
                centre: [
                    thing_pos[0] + shape[0],
                    thing_pos[1] + shape[1],
                    thing_pos[2] + shape[2],
                ],
                mode: "mesh",
            });
        }
        // No usable hull: Python falls back to model_world_box below.
    }

    // model_world_box: centre/half of the transformed source AABB.  The
    // source bounds are unrotated; applying basis a second time to the
    // transformed bounds would double-rotate and overstate the size.
    let (source_centre, source_half) = source_bounds.centre_half();
    let offset = transform(basis, source_centre);
    let world_centre = [
        thing_pos[0] + offset.x,
        thing_pos[1] + offset.y,
        thing_pos[2] + offset.z,
    ];
    let world_half = [
        basis[0][0].abs() * source_half[0]
            + basis[0][1].abs() * source_half[1]
            + basis[0][2].abs() * source_half[2],
        basis[1][0].abs() * source_half[0]
            + basis[1][1].abs() * source_half[1]
            + basis[1][2].abs() * source_half[2],
        basis[2][0].abs() * source_half[0]
            + basis[2][1].abs() * source_half[1]
            + basis[2][2].abs() * source_half[2],
    ];
    let size = [
        world_half[0] * 2.0,
        world_half[1] * 2.0,
        world_half[2] * 2.0,
    ];
    let mut record = Map::new();
    set_box_record(&mut record, world_centre, size);
    Some(ModelProxyGeometry {
        record,
        centre: world_centre,
        mode: "aabb",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn props(mode: &str) -> Map {
        let mut p = Map::new();
        p.insert(
            "model_path",
            Value::Str("assets/models/Oil_Drum.obj".into()),
        );
        p.insert("collision_shape", Value::Str(mode.into()));
        p.insert("no_collision", Value::Bool(false));
        p.insert("render_mode", Value::Str("model".into()));
        p
    }

    #[test]
    fn obj_aabb_proxy_uses_model_bounds_and_offset_from_entity_origin() {
        let built = build_model_proxy(&props("aabb"), [10.0, 100.0, 20.0]).unwrap();
        assert_eq!(built.mode, "aabb");
        assert!((built.centre[0] - 10.0).abs() < 1.0e-4);
        // Python obj_vertices(float32) -> model_bounds -> model_world_box:
        // raw Y bounds are -0.000003..65.181944, so the centre is 132.59097.
        assert!((built.centre[1] - 132.591).abs() < 0.2);
        assert!((built.centre[2] - 20.0).abs() < 1.0e-4);
        let size = built.record.get("size").and_then(Value::as_vec3).unwrap();
        assert!((size[1] - 65.18195).abs() < 0.2);
    }

    #[test]
    fn custom_collision_size_overrides_billboard_model_rendering() {
        let mut p = props("mesh");
        p.insert("render_mode", Value::Str("billboard".into()));
        p.insert("collision_size", Value::vec3([24.0, 48.0, 16.0]));
        let built = build_model_proxy(&p, [10.0, 20.0, 30.0]).unwrap();
        assert_eq!(built.mode, "aabb");
        assert_eq!(built.centre, [10.0, 20.0, 30.0]);
        assert_eq!(
            built.record.get("size").and_then(Value::as_vec3),
            Some([24.0, 48.0, 16.0])
        );
    }

    #[test]
    fn obj_mesh_proxy_has_a_convex_geometry_and_same_bounds() {
        let built = build_model_proxy(&props("mesh"), [0.0, 108.0, 0.0]).unwrap();
        assert_eq!(built.mode, "mesh");
        assert!(fio_geometry::brush::brush_has_geometry(&built.record));
        let shape =
            fio_geometry::brush::local_convex(&built.record, &fio_geometry::brush::Solve).unwrap();
        assert!(shape.is_valid());
        let (_, hi) = shape.bounds();
        assert!((hi.y - 64.3).abs() < 1.0);
    }
}
