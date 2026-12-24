//! GPU frustum culling of the 3D view's triangle table, by chunk.
//!
//! The triangle pool (`scene::Pools::tris`) is cut into fixed chunks of
//! `CHUNK_VERTS` vertices; each has a box (`ChunkBounds`), kept up to date
//! from the pool's own dirty ranges: an edit re-derives the chunks it
//! touched, nothing else, and a frame with no edit re-derives nothing. So do
//! the objects that move, show or hide without their corners being written.
//! When the 3D view is redrawn a compute pass tests every chunk's box
//! against the view's six frustum planes and its view distance (the far
//! plane is flat; past the distance itself nothing is drawn), and writes each chunk's indirect
//! draw (its vertices, one instance or none); one `multi_draw_indirect`
//! then draws the chunks in pool order. The CPU does no per-chunk work in a
//! frame. A chunk wholly outside the frustum puts no fragment on screen,
//! and the order is the pool's, so the pixels are those of drawing it all.

use crate::mesh_table::Tables;
use std::ops::Range;

/// Vertices a chunk holds (64 triangles).
pub const CHUNK_VERTS: usize = 192;

/// Per chunk: `[min x, min y, min z, vertex count, max x, max y, max z,
/// first vertex]` (the compute shader's two `vec4`s): the vertices from the
/// first that is drawn to the last. A chunk of retired and hidden vertices
/// only has count 0 and is never drawn.
#[derive(Default)]
pub struct ChunkBounds {
    pub rows: Vec<[f32; 8]>,
}

impl ChunkBounds {
    /// Re-derive the chunks `changed` (vertex ranges) touch, for `tables`,
    /// each once; returns the chunks to upload, in order.
    pub fn update(&mut self, tables: Tables<'_>, changed: &[Range<usize>]) -> Vec<Range<usize>> {
        let len = tables.corners.len();
        let n = len.div_ceil(CHUNK_VERTS);
        let old = self.rows.len();
        self.rows.resize(n, [0.0; 8]);
        // A pool that grew or shrank: the chunks past the old end, and the
        // old last chunk (it may have filled up), are new.
        let mut spans: Vec<Range<usize>> = changed
            .iter()
            .filter(|r| !r.is_empty())
            .map(|r| r.start / CHUNK_VERTS..(r.end - 1) / CHUNK_VERTS + 1)
            .collect();
        if n != old {
            spans.push(old.saturating_sub(1).min(n)..n);
        }
        spans.sort_unstable_by_key(|s| s.start);
        let mut out: Vec<Range<usize>> = Vec::new();
        for s in spans {
            let done = out.last().map_or(0, |l| l.end);
            let s = s.start.max(done).min(n)..s.end.min(n);
            for c in s.clone() {
                self.rows[c] =
                    Self::derive(tables, c * CHUNK_VERTS..((c + 1) * CHUNK_VERTS).min(len));
            }
            match out.last_mut() {
                _ if s.is_empty() => {}
                Some(l) if l.end == s.start => l.end = s.end,
                _ => out.push(s),
            }
        }
        out
    }

    fn derive(tables: Tables<'_>, chunk: Range<usize>) -> [f32; 8] {
        let start = chunk.start;
        let Some((live, lo, hi)) = tables.bounds(chunk) else {
            return [0.0; 8];
        };
        // Whole triangles, from the first with a corner to draw.
        let first = (live.start - start) / 3 * 3;
        let count = (live.end - start).div_ceil(3) * 3 - first;
        [
            lo[0],
            lo[1],
            lo[2],
            count as f32,
            hi[0],
            hi[1],
            hi[2],
            first as f32,
        ]
    }
}

/// Which brushes the chunks are of, kept as the pool is written: for each
/// chunk how many brushes begin in it, and whether one goes on into it from
/// the chunk before (one at most: a brush's triangles lie together). With
/// what the culling kept, a walk over the chunks alone says how many brushes
/// were drawn ([`BrushChunks::drawn`]).
#[derive(Clone, Default)]
pub struct BrushChunks {
    rows: Vec<[u16; 2]>,
}

impl BrushChunks {
    pub fn clear(&mut self) {
        self.rows.clear();
    }

    /// The brush whose `n` vertices begin at `start` came...
    pub fn add(&mut self, start: u32, n: u32) {
        self.note(start, n, |v| *v += 1);
    }

    /// ... or went.
    pub fn remove(&mut self, start: u32, n: u32) {
        self.note(start, n, |v| *v -= 1);
    }

    fn note(&mut self, start: u32, n: u32, by: impl Fn(&mut u16)) {
        let chunk = |v: u32| v as usize / CHUNK_VERTS;
        let (first, last) = (chunk(start), chunk(start + n - 1));
        if self.rows.len() <= last {
            self.rows.resize(last + 1, [0; 2]);
        }
        by(&mut self.rows[first][0]);
        for row in &mut self.rows[first + 1..=last] {
            by(&mut row[1]);
        }
    }

    /// How many brushes have a triangle in a chunk that was drawn, by the
    /// draws the culling wrote (`[vertices, instances, first, 0]` a chunk).
    pub fn drawn(&self, args: &[[u32; 4]]) -> u32 {
        // Whether the brush that goes on into the chunk is counted already.
        let (mut n, mut counted) = (0, false);
        for (&[begin, goes_on], args) in self.rows.iter().zip(args) {
            let (shown, goes_on) = (args[1] > 0, goes_on > 0);
            if shown {
                n += u32::from(begin) + u32::from(goes_on && !counted);
            }
            // The one that goes on from here: the last that begins here, or,
            // when none does, the one that came in.
            counted = shown || (begin == 0 && goes_on && counted);
        }
        n
    }
}

/// The triangles of the chunks that were drawn, by the same draws.
pub fn triangles_drawn(args: &[[u32; 4]]) -> u64 {
    args.iter()
        .map(|a| u64::from(a[0] / 3) * u64::from(a[1]))
        .sum()
}

/// The six frustum planes `(n, d)` of a column-major view-projection with
/// depth 0..1 (`dot(n, p) + d >= 0` inside): left, right, bottom, top,
/// near, far. Not normalised (the sign is all the test uses).
pub fn planes_of(vp: &[f32; 16]) -> [[f32; 4]; 6] {
    let row = |r: usize| [vp[r], vp[4 + r], vp[8 + r], vp[12 + r]];
    let (r0, r1, r2, r3) = (row(0), row(1), row(2), row(3));
    let add = |a: [f32; 4], b: [f32; 4]| [a[0] + b[0], a[1] + b[1], a[2] + b[2], a[3] + b[3]];
    let sub = |a: [f32; 4], b: [f32; 4]| [a[0] - b[0], a[1] - b[1], a[2] - b[2], a[3] - b[3]];
    [
        add(r3, r0),
        sub(r3, r0),
        add(r3, r1),
        sub(r3, r1),
        r2,
        sub(r3, r2),
    ]
}

/// The compute shader's test, on the CPU (tests): a chunk is drawn unless
/// its box lies wholly outside one plane, with a little slack, or wholly
/// past the view distance (`eye`: the camera, then the distance).
pub fn visible(row: &[f32; 8], planes: &[[f32; 4]; 6], eye: [f32; 4]) -> bool {
    if row[3] <= 0.0 || beyond([row[0], row[1], row[2]], [row[4], row[5], row[6]], eye) {
        return false;
    }
    planes.iter().all(|p| {
        let v = [0, 1, 2].map(|k| if p[k] >= 0.0 { row[4 + k] } else { row[k] });
        let len = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
        p[0] * v[0] + p[1] * v[1] + p[2] * v[2] + p[3] >= -1e-3 * len.max(1e-6) - 1e-4 * p[3].abs()
    })
}

/// Whether the box `lo..hi` lies wholly past the view distance `eye[3]`
/// from the camera.
pub fn beyond(lo: [f32; 3], hi: [f32; 3], eye: [f32; 4]) -> bool {
    let d2: f32 = (0..3)
        .map(|k| (lo[k] - eye[k]).max(eye[k] - hi[k]).max(0.0).powi(2))
        .sum();
    d2 > eye[3] * eye[3]
}

/// The culling compute shader (`fio_app::cull`'s test, per chunk), for
/// `CHUNK_VERTS`.
pub fn cull_shader() -> String {
    CULL_SHADER.replace("CHUNK_U", &format!("{CHUNK_VERTS}u"))
}

const CULL_SHADER: &str = r#"
struct Planes { p: array<vec4<f32>, 6>, n: vec4<u32>, eye: vec4<f32> };
@group(0) @binding(0) var<uniform> pl: Planes;
@group(0) @binding(1) var<storage, read> bounds: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read_write> args: array<vec4<u32>>;
const CHUNK: u32 = CHUNK_U;
@compute @workgroup_size(64) fn cull(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if (i >= pl.n.x) { return; }
    let lo = bounds[2u * i];
    let hi = bounds[2u * i + 1u];
    let away = max(max(lo.xyz - pl.eye.xyz, pl.eye.xyz - hi.xyz), vec3<f32>(0.0));
    var vis = lo.w > 0.0 && dot(away, away) <= pl.eye.w * pl.eye.w;
    for (var k = 0; k < 6; k++) {
        let p = pl.p[k];
        let v = select(lo.xyz, hi.xyz, p.xyz >= vec3<f32>(0.0));
        if (dot(p.xyz, v) + p.w < -1e-3 * max(length(p.xyz), 1e-6) - 1e-4 * abs(p.w)) { vis = false; }
    }
    args[i] = vec4<u32>(u32(lo.w), select(0u, 1u, vis), i * CHUNK + u32(hi.w), 0u);
}
"#;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh_table::{object_row, pose_rows, Corner, FaceRow};

    /// A corner of the one face, of the one object.
    fn vert(pos: [f32; 3]) -> Corner {
        Corner {
            pos,
            uv: [0.0; 2],
            face: 1,
        }
    }

    #[test]
    fn chunks_follow_dirty_ranges() {
        let mut data: Vec<Corner> = (0..CHUNK_VERTS * 3 - 9)
            .map(|i| vert([i as f32, 0.0, 0.0]))
            .collect();
        let faces = [
            FaceRow::default(),
            FaceRow {
                object: 1,
                ..Default::default()
            },
        ];
        let shown = [[0; 4], object_row([1.0; 3], true, false, 0)];
        fn of<'a>(
            corners: &'a [Corner],
            faces: &'a [FaceRow],
            objects: &'a [[u32; 4]],
        ) -> Tables<'a> {
            Tables {
                corners,
                faces,
                objects,
            }
        }
        let mut b = ChunkBounds::default();
        assert_eq!(
            b.update(of(&data, &faces, &shown), &[0..data.len()]),
            [0..3]
        );
        assert_eq!(b.rows[1][0], CHUNK_VERTS as f32);
        assert_eq!(b.rows[2][3], (CHUNK_VERTS - 9) as f32);
        // An edit inside chunk 1 re-derives chunk 1 only.
        data[CHUNK_VERTS + 5] = vert([-50.0, 0.0, 0.0]);
        assert_eq!(
            b.update(
                of(&data, &faces, &shown),
                &[CHUNK_VERTS + 5..CHUNK_VERTS + 6]
            ),
            [1..2]
        );
        assert_eq!(b.rows[1][0], -50.0);
        // Retired vertices at a chunk's ends are not drawn with it; a chunk
        // of nothing but is empty.
        data[..7].fill(Corner::default());
        data[CHUNK_VERTS - 4..CHUNK_VERTS].fill(Corner::default());
        assert_eq!(
            b.update(of(&data, &faces, &shown), &[0..CHUNK_VERTS]),
            [0..1]
        );
        assert_eq!(
            (b.rows[0][7], b.rows[0][3]),
            (6.0, (CHUNK_VERTS - 9) as f32)
        );
        data[..CHUNK_VERTS].fill(Corner::default());
        assert_eq!(
            b.update(of(&data, &faces, &shown), &[0..CHUNK_VERTS]),
            [0..1]
        );
        assert_eq!(b.rows[0], [0.0; 8]);
        // Growth adds the new chunks and the old last one.
        data.extend((0..21).map(|_| vert([1.0, 2.0, 3.0])));
        assert_eq!(b.update(of(&data, &faces, &shown), &[]), [2..4]);
        assert_eq!(b.rows.len(), 4);
        assert!(b.update(of(&data, &faces, &shown), &[]).is_empty());
        // An object moved takes its chunks' boxes along; one hidden is out
        // of them.
        let mut moved = shown.to_vec();
        moved.extend(pose_rows([0.0; 3], [0.0, 64.0, 0.0], None));
        moved[1] = object_row([1.0; 3], true, false, 2);
        assert_eq!(
            b.update(of(&data, &faces, &moved), &[0..data.len()]),
            [0..4]
        );
        assert_eq!((b.rows[3][1], b.rows[3][5]), (66.0, 66.0));
        moved[1] = object_row([1.0; 3], false, false, 2);
        b.update(of(&data, &faces, &moved), &[0..data.len()]);
        assert!(b.rows.iter().all(|r| *r == [0.0; 8]));
    }

    /// Against a count that looks at every brush: spans of all lengths, some
    /// gone, some come again, under every kind of answer of the culling.
    #[test]
    fn the_brushes_drawn_are_those_with_a_triangle_in_a_chunk_drawn() {
        let mut seed = 7u32;
        let mut roll = |n: u32| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) % n
        };
        for round in 0..300 {
            let (mut held, mut spans, mut end) = (BrushChunks::default(), Vec::new(), 0u32);
            for _ in 0..roll(60) {
                let n = 3 * (1 + if roll(5) == 0 { roll(400) } else { roll(20) });
                held.add(end, n);
                spans.push((end, n));
                end += n + 3 * roll(3) * roll(40);
            }
            for _ in 0..roll(20) {
                if spans.is_empty() {
                    break;
                }
                let (at, n) = spans.swap_remove(roll(spans.len() as u32) as usize);
                held.remove(at, n);
                if roll(2) == 0 {
                    // Another in its place, a little shorter.
                    let n = (n - 3 * roll(4).min(n / 3 - 1)).max(3);
                    held.add(at, n);
                    spans.push((at, n));
                }
            }
            let chunks = (end as usize).div_ceil(CHUNK_VERTS);
            let args: Vec<[u32; 4]> = (0..chunks)
                .map(|_| [CHUNK_VERTS as u32, u32::from(roll(4) < round % 5), 0, 0])
                .collect();
            let by_hand = spans.iter().filter(|(at, n)| {
                let of = *at as usize / CHUNK_VERTS..=(at + n - 1) as usize / CHUNK_VERTS;
                args[of].iter().any(|a| a[1] == 1)
            });
            assert_eq!(held.drawn(&args) as usize, by_hand.count(), "round {round}");
            let shown = args.iter().filter(|a| a[1] == 1).count() as u64;
            assert_eq!(triangles_drawn(&args), 64 * shown);
        }
    }

    #[test]
    fn frustum_keeps_what_is_in_view() {
        // At the origin looking down -Z, 90 degrees, near 0.1, far 4096.
        let (near, far) = (0.1f32, 4096.0f32);
        let vp = [
            1.0,
            0.0,
            0.0,
            0.0, //
            0.0,
            1.0,
            0.0,
            0.0, //
            0.0,
            0.0,
            far / (near - far),
            -1.0, //
            0.0,
            0.0,
            near * far / (near - far),
            0.0,
        ];
        let pl = planes_of(&vp);
        const EYE: [f32; 4] = [0.0, 0.0, 0.0, 4096.0];
        let boxed =
            |lo: [f32; 3], hi: [f32; 3]| [lo[0], lo[1], lo[2], 3.0, hi[0], hi[1], hi[2], 0.0];
        assert!(visible(
            &boxed([-1.0, -1.0, -11.0], [1.0, 1.0, -9.0]),
            &pl,
            EYE
        ));
        assert!(!visible(
            &boxed([-1.0, -1.0, 9.0], [1.0, 1.0, 11.0]),
            &pl,
            EYE
        )); // behind
        assert!(!visible(
            &boxed([50.0, -1.0, -11.0], [60.0, 1.0, -9.0]),
            &pl,
            EYE
        )); // off to the right
        assert!(!visible(
            &boxed([-1.0, -1.0, -6000.0], [1.0, 1.0, -5000.0]),
            &pl,
            EYE
        )); // past far
        assert!(visible(
            &boxed([-100.0, -100.0, -100.0], [100.0, 100.0, 100.0]),
            &pl,
            EYE
        )); // around the eye
            // Inside the far plane, but farther than the view distance: gone
            // from the first corner past it, kept while any of it is nearer.
        let edge = |x: f32| boxed([x, -1.0, -4000.0], [x + 100.0, 1.0, -3990.0]);
        assert!(
            !visible(&edge(3900.0), &pl, EYE)
                && visible(&edge(3900.0), &pl, [0.0, 0.0, 0.0, 9000.0])
        );
        assert!(visible(&edge(800.0), &pl, EYE));
        assert!(!visible(&[0.0; 8], &pl, EYE)); // empty
    }
}
