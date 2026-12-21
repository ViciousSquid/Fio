//! Sculpt saved as tiles (`sculpt_tiles`): `Terrain._decode_sculpt_tile`.
//!
//! A record is `{'tile': [tx, tz], 'data': base64(zlib(...))}`: the tile's
//! cells' `uint16` indices (`lx << SHIFT | lz`), then their `float64`
//! offsets byte plane by byte plane, little-endian.

use fio_json::Value;

/// `Terrain.SCULPT_TILE_SHIFT`.
pub const SHIFT: u32 = 5;
/// `Terrain.MAX_SCULPT_CELL`.
pub const MAX_SCULPT_CELL: i64 = 1 << 46;

/// `_decode_sculpt_tile(entry)`: the cells `(gx, gz, offset)` of a saved
/// tile, or `None` when it is damaged. (Non-finite offsets are the caller's
/// to drop.)
///
/// Python inflates with `decompressobj`, which hands back what a truncated
/// stream held so far; here a truncated stream is damaged.
pub fn decode_tile(entry: &Value) -> Option<Vec<(i64, i64, f64)>> {
    let entry = entry.as_object()?;
    let limit = MAX_SCULPT_CELL >> SHIFT;
    let tile = entry.get("tile")?.as_array()?;
    if tile.len() != 2 {
        return None;
    }
    // `isinstance(t, int) and not isinstance(t, bool)`; a JSON integer too
    // large for i64 is past the limit anyway.
    let mut t = [0i64; 2];
    for (k, v) in tile.iter().enumerate() {
        match v {
            Value::Int(i) if i.abs() < limit => t[k] = *i,
            _ => return None,
        }
    }
    let payload = match entry.get("data") {
        Some(Value::Str(s)) if !s.is_empty() => s,
        _ => return None,
    };
    if !payload.is_ascii() {
        return None;
    }
    let cells = 1usize << (2 * SHIFT);
    let packed = fio_format::gltf::base64_decode(payload).ok()?;
    let raw =
        miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(&packed, 10 * cells + 1).ok()?;
    let n = raw.len() / 10;
    if raw.len() != 10 * n || n > cells {
        return None;
    }
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let local = u16::from_le_bytes([raw[2 * i], raw[2 * i + 1]]) as i64;
        if local as usize >= cells {
            return None;
        }
        let mut b = [0u8; 8];
        for (j, byte) in b.iter_mut().enumerate() {
            *byte = raw[2 * n + j * n + i];
        }
        let gx = (t[0] << SHIFT) + (local >> SHIFT);
        let gz = (t[1] << SHIFT) + (local & ((1 << SHIFT) - 1));
        out.push((gx, gz, f64::from_le_bytes(b)));
    }
    Some(out)
}
