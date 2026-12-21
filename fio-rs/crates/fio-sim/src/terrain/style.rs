//! The terrain's shape options, as collision sees them
//! (`engine/terrain_style.py`: `TerrainAppearance`'s Shape fields and their
//! `sanitize`, `terrace_heights`, `block_cell_centres`).

use fio_format::pycompat::py_float;
use fio_json::Value;

/// `TERRACE_MODES`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerraceMode {
    None,
    Smooth,
    Sharp,
    Blocks,
}

/// The Shape part of `TerrainAppearance` (sanitized): what changes the
/// terrain's geometry, and so its collision.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub mode: TerraceMode,
    /// Terrain-space height of one step (1..200).
    pub step: f64,
    /// Share of each step spent on the riser (0.05..1).
    pub ramp: f64,
    /// Terrain-space footprint of a block (2..128).
    pub block_size: f64,
}

impl Default for Shape {
    fn default() -> Self {
        Shape {
            mode: TerraceMode::None,
            step: 12.0,
            ramp: 0.35,
            block_size: 16.0,
        }
    }
}

/// `_num(v, default)`: `float(v)`, or `default` when that raises or is NaN.
fn num(v: Option<&Value>, default: f64) -> f64 {
    match v.map(py_float) {
        Some(Ok(f)) if !f.is_nan() => f,
        _ => default,
    }
}

/// `float(np.clip(v, lo, hi))` of a value that is not NaN.
fn clip(v: f64, lo: f64, hi: f64) -> f64 {
    v.max(lo).min(hi)
}

impl Shape {
    /// `TerrainAppearance.from_dict(data)` (then `sanitize`), the Shape
    /// fields: anything but an object is the defaults.
    pub fn from_appearance(data: Option<&Value>) -> Shape {
        let d = Shape::default();
        let Some(data) = data.and_then(Value::as_object) else {
            return d;
        };
        let mode = match data.get("terrace_mode") {
            None => d.mode,
            Some(Value::Str(s)) => match s.as_str() {
                "smooth" => TerraceMode::Smooth,
                "sharp" => TerraceMode::Sharp,
                "blocks" => TerraceMode::Blocks,
                _ => TerraceMode::None,
            },
            Some(_) => TerraceMode::None,
        };
        // A field absent keeps the dataclass default, which sanitize leaves.
        let field = |key: &str, default: f64, lo: f64, hi: f64| match data.get(key) {
            None => default,
            Some(v) => clip(num(Some(v), default), lo, hi),
        };
        Shape {
            mode,
            step: field("terrace_step", d.step, 1.0, 200.0),
            ramp: field("terrace_ramp", d.ramp, 0.05, 1.0),
            block_size: field("block_size", d.block_size, 2.0, 128.0),
        }
    }
}

/// `terrace_heights(h, step, ramp, mode)` on a `float64`: the scalar query's
/// (and, cast back to `float32`, the batch's, which works in `float64`).
pub fn terrace(h: f64, step: f64, ramp: f64, mode: TerraceMode) -> f64 {
    if mode == TerraceMode::None || step <= 0.0 {
        return h;
    }
    let q = h / step;
    let k = q.floor();
    if mode == TerraceMode::Blocks {
        return k * step;
    }
    let f = q - k;
    let ramp = np_clip(ramp, 1e-3, 1.0);
    let mut t = np_clip((f - (1.0 - ramp)) / ramp, 0.0, 1.0);
    if mode == TerraceMode::Smooth {
        t = t * t * (3.0 - 2.0 * t);
    }
    (k + t) * step
}

/// `np.clip` on a `float64`: a NaN stays NaN.
pub(crate) fn np_clip(v: f64, lo: f64, hi: f64) -> f64 {
    if v.is_nan() {
        return v;
    }
    let v = if v < lo { lo } else { v };
    if v > hi {
        hi
    } else {
        v
    }
}

/// `block_cell_centres` / `Terrain._block_centre`: the centre of the block
/// (edge `cell`, grid from the origin) that holds a point.
pub fn block_centre(x: f64, z: f64, cell: f64, origin_x: f64, origin_z: f64) -> (f64, f64) {
    (
        origin_x + (((x - origin_x) / cell).floor() + 0.5) * cell,
        origin_z + (((z - origin_z) / cell).floor() + 0.5) * cell,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use fio_json::Map;

    fn look(pairs: &[(&str, Value)]) -> Shape {
        let m: Map = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect();
        Shape::from_appearance(Some(&Value::Object(m)))
    }

    #[test]
    fn sanitize_clamps_and_reads_as_python_does() {
        assert_eq!(Shape::from_appearance(None), Shape::default());
        assert_eq!(
            Shape::from_appearance(Some(&Value::Int(3))),
            Shape::default()
        );
        let s = look(&[
            ("terrace_mode", "stairs".into()),
            ("terrace_step", 1000.0.into()),
            ("terrace_ramp", Value::Int(0)),
            ("block_size", Value::Str(" 64 ".into())),
        ]);
        assert_eq!(s.mode, TerraceMode::None);
        assert_eq!((s.step, s.ramp, s.block_size), (200.0, 0.05, 64.0));
        let s = look(&[
            ("terrace_mode", "blocks".into()),
            ("terrace_step", Value::Str("nan".into())),
            ("terrace_ramp", Value::Null),
            ("block_size", Value::Bool(true)),
        ]);
        assert_eq!(s.mode, TerraceMode::Blocks);
        assert_eq!((s.step, s.ramp, s.block_size), (12.0, 0.35, 2.0));
    }

    #[test]
    fn terraces_are_flat_then_climb() {
        // Step 10, ramp 0.5: flat over the first half of each step.
        assert_eq!(terrace(12.0, 10.0, 0.5, TerraceMode::Sharp), 10.0);
        assert_eq!(terrace(17.5, 10.0, 0.5, TerraceMode::Sharp), 15.0);
        assert_eq!(terrace(17.5, 10.0, 0.5, TerraceMode::Smooth), 15.0);
        assert_eq!(terrace(19.0, 10.0, 0.5, TerraceMode::Blocks), 10.0);
        assert_eq!(terrace(-1.0, 10.0, 0.5, TerraceMode::Blocks), -10.0);
        assert_eq!(terrace(7.0, 10.0, 0.5, TerraceMode::None), 7.0);
        assert_eq!(block_centre(17.0, -1.0, 16.0, 0.0, 0.0), (24.0, -8.0));
    }
}
