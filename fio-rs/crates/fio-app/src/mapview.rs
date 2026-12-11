//! Load a shipped map through the full fio-world pipeline and turn the
//! world's brushes into a triangle mesh (positions, normals, colours).

use fio_entities::{EntityContext, EntityEnv, Registry};
use fio_format::ids::OsUuids;
use fio_geometry::{brush, faces, kinds};
use fio_world::store::brush_flags as bf;
use fio_world::World;

pub struct Mesh {
    /// pos(3) normal(3) colour(3) per vertex.
    pub vertices: Vec<[f32; 9]>,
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
    let (world, report) = fio_world::load::load_map(doc, &reg, &mut cx, &mut ids, || "1970-01-01T00:00:00".into())
        .map_err(|e| format!("load_map: {e:?}"))?;
    for w in report.warnings.iter().take(5) {
        eprintln!("map warning: {w}");
    }
    Ok(world)
}

/// First PlayerStart position, if any.
pub fn player_start(world: &World) -> Option<[f64; 3]> {
    let i = world.things.kind.iter().position(|k| &**k == "playerstart")?;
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
        let Some(shape) = brush::get_shape(rec, &solver) else { continue };
        if !shape.is_valid() {
            continue;
        }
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
            let n = [face.normal.x as f32, face.normal.y as f32, face.normal.z as f32];
            let base = m.vertices.len() as u32;
            for &i in face.indices {
                let p = shape.mesh.verts[i as usize];
                for (k, v) in [p.x, p.y, p.z].into_iter().enumerate() {
                    m.bounds.0[k] = m.bounds.0[k].min(v);
                    m.bounds.1[k] = m.bounds.1[k].max(v);
                }
                m.vertices.push([p.x as f32, p.y as f32, p.z as f32, n[0], n[1], n[2], col[0], col[1], col[2]]);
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
