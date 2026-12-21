//! glTF models drawn as Python's renderer draws them: every shipped `.glb`
//! through `fio_app::model_glb` against `diff/fixtures/glb/models.json`
//! (emitted by `diff/python/emit_glb_render_fixtures.py` from the real
//! `GLB._build_gl_buffers` and both renderers' draw-group resolvers).
//!
//! Per draw group, in draw order: the corners drawn (position, normal,
//! texcoord as `float32`, by SHA-256), exactly; and the material values the
//! shaders read (`float32`, as the uniforms take them).

use fio_app::model_glb;
use fio_json::Value;
use fio_sim::sha256::sha256_hex;

fn f32s(v: &Value) -> Vec<f32> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_f64().unwrap() as f32)
        .collect()
}

#[test]
fn shipped_glbs_draw_as_python() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let doc = fio_json::parse(
        &std::fs::read_to_string(root.join("fio-rs/diff/fixtures/glb/models.json"))
            .expect("the GLB fixture"),
    )
    .unwrap();
    let mut assets = fio_sim::assets::Assets::new(&root);
    let models = doc.get("models").unwrap().as_array().unwrap();
    assert!(models.len() >= 5, "the shipped GLBs");
    let mut bad = Vec::new();
    for want in models {
        let path = want.get("path").unwrap().as_str().unwrap();
        let mesh = model_glb::load_glb(&mut assets, path).unwrap_or_else(|| panic!("{path} loads"));
        let groups = want.get("groups").unwrap().as_array().unwrap();
        // Python keeps a group that draws nothing; Rust drops it.
        let groups: Vec<&Value> = groups
            .iter()
            .filter(|g| g.get("count").unwrap().as_i64() != Some(0))
            .collect();
        if groups.len() != mesh.groups.len() {
            bad.push(format!(
                "{path}: {} groups, Python {}",
                mesh.groups.len(),
                groups.len()
            ));
            continue;
        }
        for (k, (g, w)) in mesh.groups.iter().zip(groups).enumerate() {
            let at = format!("{path} group {k}");
            let corners = &mesh.vertices[g.start as usize..(g.start + g.count) as usize];
            if corners.iter().any(|v| v.group != k as u32) {
                bad.push(format!("{at}: vertices of another group"));
            }
            let bytes: Vec<u8> = corners
                .iter()
                .flat_map(|v| {
                    v.pos
                        .iter()
                        .chain(&v.normal)
                        .chain(&v.uv)
                        .flat_map(|c| c.to_le_bytes())
                })
                .collect();
            if g.count as i64 != w.get("count").unwrap().as_i64().unwrap() {
                bad.push(format!(
                    "{at}: {} corners, Python {}",
                    g.count,
                    w.get("count").unwrap()
                ));
            } else if sha256_hex(&bytes) != w.get("corners").unwrap().as_str().unwrap() {
                bad.push(format!("{at}: corners differ"));
            }
            let alpha = w.get("alpha").unwrap().as_f64().unwrap() as f32;
            let surface = w.get("surface").filter(|s| !s.is_null()).map(|s| f32s(s));
            let same = g.alpha == alpha
                && g.colour.to_vec() == f32s(w.get("colour").unwrap())
                && g.emissive.to_vec() == f32s(w.get("emissive").unwrap())
                && g.hd_emissive.to_vec() == f32s(w.get("hd_emissive").unwrap())
                && g.surface.map(|s| s.to_vec()) == surface
                && g.texture.is_some() == w.get("textured").unwrap().as_bool().unwrap();
            if !same {
                bad.push(format!(
                    "{at}: material {g:?} vs Python {}",
                    fio_json::dumps_compact(w)
                ));
            }
        }
    }
    assert!(
        bad.is_empty(),
        "{} differences:\n{}",
        bad.len(),
        bad.join("\n")
    );
}

/// The Asset Browser's shaded thumbnails of the shipped GLBs against
/// Python's (`model_thumbnails.render`), with the OBJ thumbnails' bound
/// (`asset_browser.rs`): the same rasteriser, so nearly every pixel
/// matches; a few edge pixels where two faces tie in depth may go either way.
#[test]
fn shipped_glb_thumbnails_as_python() {
    use fio_app::{asset_browser as ab, asset_index::AssetIndex, asset_thumbs};
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let dir = root.join("fio-rs/diff/fixtures/glb");
    let doc = fio_json::parse(&std::fs::read_to_string(dir.join("models.json")).unwrap()).unwrap();
    let index = AssetIndex::scan(&root);
    let mut shares = Vec::new();
    for m in doc.get("models").unwrap().as_array().unwrap() {
        let path = m.get("path").unwrap().as_str().unwrap();
        let Some(png) = m.get("thumb").and_then(Value::as_str) else {
            continue;
        };
        let want = image::open(dir.join("thumbs").join(png))
            .unwrap()
            .to_rgba8();
        let got = asset_thumbs::render_model(&index, path, ab::THUMBNAIL_EDGE)
            .unwrap_or_else(|| panic!("{path}: not drawn"));
        assert_eq!((got.w, got.h), want.dimensions(), "{path}");
        let off = got
            .rgba
            .chunks_exact(4)
            .zip(want.as_raw().chunks_exact(4))
            .filter(|(a, b)| a.iter().zip(*b).any(|(x, y)| x.abs_diff(*y) > 1))
            .count();
        let share = off as f64 / (got.w * got.h) as f64;
        eprintln!("{path}: {share:.4} of pixels off by more than 1");
        shares.push(share);
    }
    assert_eq!(shares.len(), 5, "the shipped GLBs' thumbnails");
    assert!(
        shares.iter().all(|s| *s < 0.01),
        "too many pixels differ: {shares:?}"
    );
    let mean = shares.iter().sum::<f64>() / shares.len() as f64;
    assert!(mean < 0.002, "{mean:.4} of pixels differ on average");
}
