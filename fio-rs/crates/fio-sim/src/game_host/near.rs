//! [`Host::near`](fio_game::Host::near): who is near, and who can see whom,
//! for many at once.
//!
//! Those looked for are sorted by cells as wide as the radius, so each asker
//! measures only the nine cells round it; lines of sight are drawn nearest
//! first and stop once enough are found. The askers are shared out over the
//! cores and gathered in their order: the answer and what it cost are the
//! same on every machine.
//!
//! An object streaming has paged out is where it is, its record left on the
//! disk: its place is a column of the World, and what a monster's eyes are
//! measured by is in its stand-in.

use fio_game::{Near, NearAnswer};
use fio_logic::player_word;
use fio_math::{DVec3, Vec3};
use fio_physics::SpatialGrid;
use fio_world::{ObjectRef, World};

use super::ground::{Ground, Reader};
use crate::session::PlaySession;

/// The narrowest cell: a small radius makes no more of them.
const LEAST_CELL: f64 = 64.0;
/// The widest: what is over it is one cell everywhere, and numbers stay sane.
const MOST_CELL: f64 = 1e9;
/// Askers in one piece of work, and how many pieces are worth sharing out.
const PIECE: usize = 16;
const PIECES_WORTH_IT: usize = 3;
/// A line longer than this counts as two, and so on: it costs as much.
const LONG_LINE: f64 = 1024.0;
/// Eyes are no further above or below a middle: a line is paid for by how far
/// apart the two middles are, and a monster may be given any height.
const TALLEST: f64 = 2.0 * LONG_LINE;

#[derive(Clone, Copy, PartialEq)]
enum Who {
    Player(u32),
    Object(ObjectRef),
}

#[derive(Clone, Copy)]
pub(super) struct Place {
    who: Who,
    at: DVec3,
    eye: Vec3,
}

/// One of `to`, filed by its cell, then by its place in the list.
struct Filed {
    cell: (i64, i64),
    index: u32,
    place: Place,
}

fn cell_of(at: DVec3, wide: f64) -> (i64, i64) {
    // (Never at the end of the whole numbers, whatever a map's numbers are.)
    let cell = |v: f64| (v / wide).floor().clamp(-1e15, 1e15) as i64;
    (cell(at.x), cell(at.z))
}

/// Whether nothing is between two eyes: no solid (as `sees:`), and no hill.
fn clear(grid: &SpatialGrid, ground: &mut Option<Reader<'_>>, a: Vec3, b: Vec3) -> bool {
    grid.has_line_of_sight(a, b, true) && !ground.as_mut().is_some_and(|g| g.between(a.as_dvec3(), b.as_dvec3()))
}

fn place_of(s: &PlaySession, world: &World, name: &str) -> Option<Place> {
    let (who, at, eyes) = if let Some(id) = player_word(name) {
        let p = s.players.named(id)?;
        (Who::Player(p.id), p.pos(), p.body.view_height())
    } else {
        let o = world.lookup_id(name)?;
        (Who::Object(o), s.position_now(world, o)?, crate::live_values::eyes_of(world, o))
    };
    let at = DVec3::from_array(at);
    let eyes = if eyes.is_finite() { eyes.clamp(-TALLEST, TALLEST) } else { eyes };
    let eye = Vec3::new(at.x as f32, (at.y + eyes) as f32, at.z as f32);
    (at.is_finite() && eye.is_finite()).then_some(Place { who, at, eye })
}

/// Those of `names` that are there, each with its place in the list.
pub(super) fn places(s: &PlaySession, world: &World, names: &[String]) -> Vec<(u32, Place)> {
    let place = |(i, name): (usize, &String)| Some((i as u32, place_of(s, world, name)?));
    names.iter().enumerate().filter_map(place).collect()
}

/// (What one of `from` finds and costs does not hang on the others.)
pub(super) fn answer(
    grid: &SpatialGrid,
    ground: &Ground,
    from: &[(u32, Place)],
    to: &[(u32, Place)],
    radius: f64,
    most: u32,
    sight: bool,
) -> NearAnswer {
    let mut answer = NearAnswer::default();
    if !(radius.is_finite() && radius >= 0.0) || most == 0 || from.is_empty() || to.is_empty() {
        return answer;
    }
    let wide = radius.clamp(LEAST_CELL, MOST_CELL);
    let mut filed: Vec<Filed> =
        to.iter().map(|&(index, place)| Filed { cell: cell_of(place.at, wide), index, place }).collect();
    filed.sort_unstable_by_key(|f| (f.cell, f.index));
    let pieces: Vec<&[(u32, Place)]> = from.chunks(PIECE).collect();
    let done = fio_par::map(&pieces, PIECES_WORTH_IT, |askers| {
        let mut piece = NearAnswer::default();
        let mut close = Vec::new();
        let mut look = sight.then(|| ground.reader());
        for &(index, me) in *askers {
            around(&filed, me, wide, radius, &mut close, &mut piece.measured);
            nearest(grid, index, me, &filed, &mut close, most as usize, look.as_mut(), &mut piece);
        }
        piece
    });
    answer.found.reserve_exact(done.iter().map(|p| p.found.len()).sum());
    for piece in done {
        answer.found.extend(piece.found);
        answer.measured += piece.measured;
        answer.lines += piece.lines;
    }
    answer
}

/// Those within `radius` of `me`: how far (squared), their place in `to`,
/// and in `filed`.
fn around(filed: &[Filed], me: Place, wide: f64, radius: f64, close: &mut Vec<(f64, u32, u32)>, measured: &mut u64) {
    close.clear();
    let (x, z) = cell_of(me.at, wide);
    for x in x - 1..=x + 1 {
        // Cells next to each other along z are next to each other here.
        let start = filed.partition_point(|f| f.cell < (x, z - 1));
        let run = &filed[start..];
        let run = &run[..run.partition_point(|f| f.cell <= (x, z + 1))];
        *measured += run.len() as u64;
        for (i, f) in run.iter().enumerate() {
            let far = (f.place.at - me.at).length_squared();
            if far <= radius * radius && f.place.who != me.who {
                close.push((far, f.index, (start + i) as u32));
            }
        }
    }
}

/// The nearest `most` of `close` (that can be seen), told in order. Only as
/// many are sorted as it takes.
#[allow(clippy::too_many_arguments)]
fn nearest(
    grid: &SpatialGrid,
    from: u32,
    me: Place,
    filed: &[Filed],
    close: &mut [(f64, u32, u32)],
    most: usize,
    mut look: Option<&mut Option<Reader<'_>>>,
    out: &mut NearAnswer,
) {
    let order = |a: &(f64, u32, u32), b: &(f64, u32, u32)| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1));
    let enough = out.found.len().saturating_add(most);
    let (mut rest, mut take) = (close, most);
    while !rest.is_empty() && out.found.len() < enough {
        let n = take.min(rest.len());
        if n < rest.len() {
            rest.select_nth_unstable_by(n - 1, order);
        }
        let (next, after) = rest.split_at_mut(n);
        next.sort_unstable_by(order);
        for &(far, to, at) in &*next {
            if let Some(ground) = look.as_deref_mut() {
                out.lines += 1 + (far.sqrt() / LONG_LINE) as u64;
                if !clear(grid, ground, me.eye, filed[at as usize].place.eye) {
                    continue;
                }
            }
            out.found.push(Near { from, to, distance: far.sqrt() as f32 });
            if out.found.len() == enough {
                return;
            }
        }
        (rest, take) = (after, take.saturating_mul(2));
    }
}

#[cfg(test)]
#[path = "near_tests.rs"]
mod tests;
