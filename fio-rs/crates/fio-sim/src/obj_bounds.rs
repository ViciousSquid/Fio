//! A model file's bounds, for collision boxes and physics bodies.
//!
//! Python reference: `engine/obj_loader.py` (`obj_vertices`,
//! `_line_vertices`, `_vertices_of`, `_oriented`, `up_axis_tag`,
//! `scale_tag`, `detect_up_axis`) and `engine/logic_collision.py`
//! (`_read_model_bounds`, `compute_model_bounds`, `body_local_box`,
//! `model_file_path`).
//!
//! Precision as Python's: coordinates parse to `f64`, the up-axis and scale
//! tags apply in `f64`, the vertices are then narrowed to `float32`, the
//! import-origin offset is found and subtracted in `float32`, and the
//! bounds are those `float32` values widened.
//!
//! One pass over the file's bytes: only the running minimum and maximum are
//! kept (narrowing, the Z-up swap and a positive scale are all monotonic,
//! so the bounds of the transformed vertices are the transformed bounds;
//! a negative scale cannot occur -- `scale_tag` admits `0 < s < 1e6`).
//! Bounds are cached per model path for the session.
//!
//! A `.glb` model's bounds are its positions' (`crate::model_bounds::
//! glb_bounds`). Not ported: an OBJ whose `v` record has a coordinate
//! that does not parse (Python's full loader substitutes zeros).

use std::collections::HashMap;

use crate::assets::Assets;

/// `(min, max)` of a model's vertices.
pub type Bounds = ([f64; 3], [f64; 3]);

/// `up_axis_tag(comment)`.
pub(crate) fn up_axis_tag(comment: &str) -> Option<char> {
    let text: String = comment
        .trim_start_matches('#')
        .trim()
        .to_lowercase()
        .replace(' ', "");
    let value = text.strip_prefix("fio:up=")?.chars().next()?;
    matches!(value, 'y' | 'z').then_some(value)
}

/// `scale_tag(comment)`: `[0-9]*\.?[0-9]+(?:[eE][-+]?[0-9]+)?` at the start.
pub(crate) fn scale_tag(comment: &str) -> Option<f64> {
    let text: String = comment
        .trim_start_matches('#')
        .trim()
        .to_lowercase()
        .replace(' ', "");
    let rest = text.strip_prefix("fio:scale=")?.as_bytes();
    let digits = |from: usize| {
        rest[from..]
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .count()
    };
    let int = digits(0);
    let mut end = int;
    if rest.get(int) == Some(&b'.') && digits(int + 1) > 0 {
        end = int + 1 + digits(int + 1);
    } else if int == 0 {
        return None;
    }
    if matches!(rest.get(end), Some(b'e' | b'E')) {
        let sign = usize::from(matches!(rest.get(end + 1), Some(b'+' | b'-')));
        let exp = digits(end + 1 + sign);
        if exp > 0 {
            end += 1 + sign + exp;
        }
    }
    let value: f64 = std::str::from_utf8(&rest[..end]).ok()?.parse().ok()?;
    (0.0 < value && value < 1e6 && value.is_finite()).then_some(value)
}

/// `obj_vertices(path)` reduced to its bounds, tags applied (`f64`).
pub fn obj_vertex_bounds(text: &str) -> Option<Bounds> {
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    let (mut up_tag, mut scale) = (None, None);
    let mut any = false;
    for line in text.split(['\n', '\r']) {
        let body = line.trim_start_matches([' ', '\t']);
        if body.starts_with('#') {
            let comment = body.trim();
            up_tag = up_axis_tag(comment).or(up_tag);
            scale = scale_tag(comment).or(scale);
            continue;
        }
        let Some(rest) = body.strip_prefix('v') else {
            continue;
        };
        if !rest.starts_with([' ', '\t']) {
            continue;
        }
        let mut it = rest.split([' ', '\t']).filter(|t| !t.is_empty());
        let (Some(x), Some(y), Some(z)) = (it.next(), it.next(), it.next()) else {
            continue;
        };
        let v = [
            x.parse::<f64>().ok()?,
            y.parse::<f64>().ok()?,
            z.parse::<f64>().ok()?,
        ]
        .map(|c| if (c as f32).is_finite() { c } else { 0.0 });
        any = true;
        for k in 0..3 {
            lo[k] = lo[k].min(v[k]);
            hi[k] = hi[k].max(v[k]);
        }
    }
    if !any {
        return None;
    }
    // `detect_up_axis`.
    let z_up = match up_tag {
        Some(tag) => tag == 'z',
        None => {
            let (y_min, y_size) = (lo[1], hi[1] - lo[1]);
            let (z_min, z_size) = (lo[2], hi[2] - lo[2]);
            z_size > 0.0
                && y_size > 0.0
                && z_min.abs() <= 0.01 * z_size
                && !(y_min.abs() <= 0.01 * y_size)
                && y_min < -0.01 * y_size
                && z_size >= 0.5 * y_size
        }
    };
    if z_up {
        // (x, z, -y)
        (lo, hi) = ([lo[0], lo[2], -hi[1]], [hi[0], hi[2], -lo[1]]);
    }
    if let Some(s) = scale.filter(|s| *s != 1.0) {
        lo = lo.map(|v| v * s);
        hi = hi.map(|v| v * s);
    }
    Some((lo, hi))
}

/// `_read_model_bounds` for an OBJ's text: `float32` vertices, the
/// import-origin offset removed.
pub fn obj_model_bounds(text: &str) -> Option<Bounds> {
    let (lo, hi) = obj_vertex_bounds(text)?;
    let (mut min, mut max) = ([0.0f64; 3], [0.0f64; 3]);
    for k in 0..3 {
        let (lo32, hi32) = (lo[k] as f32, hi[k] as f32);
        let centre = (lo32 + hi32) * 0.5f32;
        let half = (hi32 - lo32) * 0.5f32;
        let threshold = (half * 4.0f32).max(2.0f32);
        let offset = if centre.abs() > threshold {
            centre
        } else {
            0.0f32
        };
        min[k] = (lo32 - offset) as f64;
        max[k] = (hi32 - offset) as f64;
    }
    (min.iter().chain(max.iter()).all(|v| v.is_finite())).then_some((min, max))
}

/// `model_file_path(model_path)`.
pub fn model_file_path(model_path: &str) -> String {
    model_path.replace('\\', "/")
}

/// `body_local_box(bounds, scale)`: `(centre, half)` of a body's own box.
pub fn body_local_box(bounds: Option<&Bounds>, scale: [f64; 3]) -> ([f64; 3], [f64; 3]) {
    let (low, high) = bounds.copied().unwrap_or(([-32.0; 3], [32.0; 3]));
    let mut centre = [0.0; 3];
    let mut half = [0.0; 3];
    for k in 0..3 {
        centre[k] = (low[k] + high[k]) * 0.5 * scale[k];
        half[k] = ((high[k] - low[k]) * 0.5 * scale[k]).abs();
    }
    (centre, half)
}

/// `LogicCollision.compute_model_bounds`, cached per path for the session.
#[derive(Default)]
pub struct ModelBounds {
    cache: HashMap<String, Option<Bounds>>,
    /// Collecting ([`ModelBounds::collecting`]): the paths asked for, none
    /// read (every `get` answers None).
    asked: Option<Vec<String>>,
}

impl ModelBounds {
    pub fn get(&mut self, assets: &mut Assets, model_path: &str) -> Option<Bounds> {
        let path = model_file_path(model_path);
        if path.is_empty() {
            return None;
        }
        if let Some(found) = self.cache.get(&path) {
            return *found;
        }
        if let Some(asked) = self.asked.as_mut() {
            asked.push(path);
            return None;
        }
        let found = crate::model_cache::bounds(assets, &path);
        self.cache.insert(path, found);
        found
    }

    /// [`ModelBounds::get`] of a model asked for already (`None` for one that
    /// was not): only looks, so many threads can.
    pub fn known(&self, model_path: &str) -> Option<Bounds> {
        self.cache
            .get(&model_file_path(model_path))
            .copied()
            .flatten()
    }

    /// A cache that only notes the models asked for: a first pass over the
    /// props finds every model, [`ModelBounds::read_asked`] reads them all at
    /// once.
    pub fn collecting() -> Self {
        Self {
            cache: HashMap::new(),
            asked: Some(Vec::new()),
        }
    }

    /// Collect again on top of what is cached: models not cached yet are
    /// noted, read by the next [`ModelBounds::read_asked`].
    pub fn collect(&mut self) {
        if self.asked.is_none() {
            self.asked = Some(Vec::new());
        }
    }

    /// Read every model asked for while collecting -- the files in turn,
    /// then inflating and parsing them on every core -- and answer from
    /// them from now on. Each model's bounds depend only on its bytes, so
    /// the cache holds what reading them one by one gives.
    pub fn read_asked(&mut self, assets: &mut Assets) {
        let Some(mut asked) = self.asked.take() else {
            return;
        };
        asked.sort();
        asked.dedup();
        asked.retain(|p| !self.cache.contains_key(p));
        // Read into the process's model cache on every core (what is read
        // already, by the editor or an earlier session, is not read again),
        // then answered from it.
        let wants: Vec<crate::model_cache::Want> = asked
            .iter()
            .map(|p| crate::model_cache::Want {
                path: p.clone(),
                shape: crate::model_collision::Shape::Aabb,
                body: true,
            })
            .collect();
        crate::model_cache::prefetch(assets, &wants);
        for p in asked {
            let found = crate::model_cache::bounds(assets, &p);
            self.cache.insert(p, found);
        }
    }

    /// Where `path` is read from (None: neither an OBJ nor a GLB).
    pub(crate) fn locate(assets: &mut Assets, path: &str) -> Option<String> {
        let lower = path.to_lowercase();
        if !lower.ends_with(".obj") && !lower.ends_with(".glb") {
            return None;
        }
        let nested = format!("assets/models/{path}");
        Some(if assets.exists(&nested) {
            nested
        } else {
            path.to_string()
        })
    }

    /// `_read_model_bounds` on the file's bytes: an OBJ's recentred
    /// `float32` bounds, a GLB's positions' (`crate::model_bounds`).
    pub(crate) fn parse(path: &str, bytes: &[u8]) -> Option<Bounds> {
        if path.to_lowercase().ends_with(".glb") {
            crate::model_bounds::glb_bounds(bytes)
        } else {
            obj_model_bounds(std::str::from_utf8(bytes).ok()?)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// tests/engine/test_obj_loader.py: the tags settle the axis and the
    /// size; untagged, a model standing on z = 0 and hanging below y = 0 is
    /// Z-up.
    #[test]
    fn tags_and_up_axis() {
        assert_eq!(up_axis_tag("# fio:up=z"), Some('z'));
        assert_eq!(up_axis_tag("#  FIO: UP = Y"), Some('y'));
        assert_eq!(up_axis_tag("# fio:up=x"), None);
        assert_eq!(scale_tag("# fio:scale=0.5556"), Some(0.5556));
        assert_eq!(scale_tag("# fio:scale=.5e1x"), Some(5.0));
        assert_eq!(scale_tag("# fio:scale=0"), None);
        assert_eq!(scale_tag("# fio:scale=abc"), None);
        let y_up = "v 0 0 0\nv 1 2 1\n";
        assert_eq!(obj_vertex_bounds(y_up), Some(([0.0; 3], [1.0, 2.0, 1.0])));
        let z_up = "v 0 -1 0\nv 1 1 2\n";
        assert_eq!(
            obj_vertex_bounds(z_up),
            Some(([0.0, 0.0, -1.0], [1.0, 2.0, 1.0]))
        );
        let tagged = "# fio:up=y\n# fio:scale=2\nv 0 -1 0\nv 1 1 2 0.5\n";
        assert_eq!(
            obj_vertex_bounds(tagged),
            Some(([0.0, -2.0, 0.0], [2.0, 2.0, 4.0]))
        );
        assert_eq!(obj_vertex_bounds("vn 0 1 0\nf 1 2 3\n"), None);
    }

    /// A model modelled far from its origin is brought back to it on the
    /// axes where its centre is clearly off (`import_origin_offset`).
    #[test]
    fn far_off_models_are_recentred() {
        let b = obj_model_bounds("v 100 0 -1\nv 102 4 1\n").unwrap();
        assert_eq!(b, ([-1.0, 0.0, -1.0], [1.0, 4.0, 1.0]));
    }

    /// The oil drum's body, as `debug_soma.py` printed it for _SHOWCASE
    /// (`half`, `off` before the cylinder's radius is averaged).
    #[test]
    fn oil_drum_box_matches_python() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let mut assets = Assets::new(&root);
        let mut cache = ModelBounds::default();
        let Some(bounds) = cache.get(&mut assets, "assets/models/Oil_Drum.obj") else {
            return;
        };
        let (centre, half) = body_local_box(Some(&bounds), [1.0; 3]);
        assert_eq!(centre[1], 32.59097140039057);
        assert_eq!(half[1], 32.59097440039068);
        assert_eq!(0.5 * (half[0] + half[2]), 22.82135581970215);
    }

    /// Reading every model at once on the pool gives the bounds reading
    /// them one at a time does, on 1 thread or 4.
    #[test]
    fn models_read_together_match_one_at_a_time() {
        let paths = [
            "assets/models/1970s/Task_Chair_70s.obj",
            "assets/models/1970s/props/Mug_On_Saucer.obj",
            "assets/models/1970s/props/Ashtray_Spinner.obj",
            "assets/models/1970s/Exec_Chair_70s.obj",
            "assets/models/1970s/Task_Chair_70s.obj",
            "assets/models/no/such/model.obj",
            "assets/models/1970s/not_an_obj.glb",
        ];
        let root = crate::assets::default_project_root();
        let mut one = ModelBounds::default();
        let mut assets = Assets::new(&root);
        let serial: Vec<_> = paths.iter().map(|p| one.get(&mut assets, p)).collect();
        assert!(
            serial[0].is_some() && serial[1].is_some(),
            "the 1970s models are shipped"
        );
        for threads in [1, 4] {
            let mut assets = Assets::new(&root);
            let mut all = ModelBounds::collecting();
            for p in paths {
                assert_eq!(all.get(&mut assets, p), None, "collecting reads nothing");
            }
            fio_par::with_threads(threads, || all.read_asked(&mut assets));
            let together: Vec<_> = paths.iter().map(|p| all.get(&mut assets, p)).collect();
            let bits = |v: &[Option<Bounds>]| -> Vec<Option<[u64; 6]>> {
                v.iter()
                    .map(|b| {
                        b.map(|(lo, hi)| {
                            [lo[0], lo[1], lo[2], hi[0], hi[1], hi[2]].map(f64::to_bits)
                        })
                    })
                    .collect()
            };
            assert_eq!(bits(&together), bits(&serial), "{threads} threads");
        }
    }
}
