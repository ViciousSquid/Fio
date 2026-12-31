//! A body among walls: whether it stands somewhere, and what it meets going
//! straight from one place to another. The same for the editor's map
//! ([`crate::Scene`]) and for Play's, as it is at that moment ([`Live`]).

use crate::doc::Mesh;
use crate::turn::{self, Foot, Pull, Turned};
use crate::{distance, mix, P3};
use fio_geometry::kinds::PASS_MONSTERS;
use fio_physics::gravity_volumes::{GravityVolumes, Volume, AFFECTS_MONSTERS, ZERO_G};
use fio_physics::grid::{kind, SpatialGrid};
use fio_world::{Handle, World};

/// How far apart the places looked at along a way are.
pub(crate) const STRIDE: f64 = 8.0;
/// A body may touch what it passes.
pub(crate) const TOUCH: f64 = 1.0;
/// By how much a side has to clear a body's box to be left out of what
/// [`Block::climbs`] asks.
const SPARE: f64 = 1.0;
/// The widest a way is measured.
const WIDEST: f64 = 256.0;
/// The furthest fall a link goes down.
pub const DEEPEST_DROP: f64 = 512.0;

/// Something solid.
pub struct Block<'a> {
    pub lo: P3,
    pub hi: P3,
    /// Its sides when it is not that box: inside where `n . p <= d`.
    pub planes: &'a [[f64; 4]],
    pub is_door: bool,
    /// Something that carries: a mover that is no door.
    pub is_mover: bool,
    /// Its UUID, or empty for a model or a curve.
    pub id: &'a str,
    /// Its row in the grid, of [`Live`].
    pub row: u32,
}

impl Block<'_> {
    pub fn meets(&self, lo: P3, hi: P3) -> bool {
        (0..3).all(|k| self.lo[k] < hi[k] && self.hi[k] > lo[k])
            && self.planes.iter().all(|p| {
                // The box's corner furthest inside this side.
                let c = |k: usize| if p[k] > 0.0 { lo[k] } else { hi[k] };
                p[0] * c(0) + p[1] * c(1) + p[2] * c(2) < p[3]
            })
    }

    /// Whether it is something the body that fills `lo..hi` climbs as it goes
    /// on: a stair or a slope before it, up to 45 degrees. Its feet are where
    /// its middle is, so what it reaches with its sides may be higher than a
    /// step by as much as it is away. (`lo` is a step above its feet.)
    pub fn climbs(&self, lo: P3, hi: P3) -> bool {
        let half = (hi[0] - lo[0]) * 0.5;
        let at = [lo[0] + half, lo[2] + half];
        if self.planes.is_empty() {
            let out = |k: usize, at: f64| (self.lo[k] - at).max(at - self.hi[k]);
            return self.hi[1] <= lo[1] + out(0, at[0]).max(out(2, at[1])).max(0.0);
        }
        // Nothing of it is in what is left of the body with its lower edges
        // cut off. (The body's own sides first: they end most of the lines
        // `furthest` looks along at once.)
        let mut sides: Vec<[f64; 4]> = Vec::with_capacity(10 + self.planes.len());
        for k in 0..3 {
            let mut n = [0.0; 4];
            (n[k], n[3]) = (1.0, hi[k] - TOUCH);
            sides.push(n);
            (n[k], n[3]) = (-1.0, -lo[k] - TOUCH);
            sides.push(n);
        }
        for (k, at) in [(0, at[0]), (2, at[1])] {
            for sign in [1.0, -1.0] {
                let mut n = [0.0, -1.0, 0.0, sign * at - lo[1]];
                n[k] = sign;
                sides.push(n);
            }
        }
        // Of its own sides only those that cut the body's box: a rock of
        // forty sides has two or three of them near a body, and `furthest`
        // costs as their number cubed. One that has all of the box outside
        // it leaves nothing; one that has all of it inside cuts nothing.
        // Both by a unit to spare, far more than `furthest` is ever out by,
        // so that the answer is the one all the sides would give.
        for p in self.planes {
            let (mut least, mut most, mut long) = (0.0, 0.0, 0.0);
            for k in 0..3 {
                let (a, b) = (p[k] * (lo[k] + TOUCH), p[k] * (hi[k] - TOUCH));
                least += a.min(b);
                most += a.max(b);
                long += p[k].abs();
            }
            if least > p[3] + long * SPARE {
                return true;
            }
            if most > p[3] - long * SPARE {
                sides.push(*p);
            }
        }
        fio_physics::grid::furthest(&sides, [0.0, 1.0, 0.0]).is_none()
    }

    /// Its top over `(x, z)`.
    pub fn top(&self, x: f64, z: f64) -> Option<f64> {
        if x < self.lo[0] || x > self.hi[0] || z < self.lo[2] || z > self.hi[2] {
            return None;
        }
        if self.planes.is_empty() {
            return Some(self.hi[1]);
        }
        let (_, top) = fio_physics::grid::column_of(self.planes, x, z);
        (!top.is_nan()).then_some(top)
    }

    /// It stays where it is.
    fn is_wall(&self) -> bool {
        !self.is_door && !self.is_mover
    }
}

/// What a body can meet.
pub trait Walls {
    /// What touches a box (and perhaps more), until `f` says it is enough:
    /// whether it did. The same one may come more than once.
    fn each(&self, lo: P3, hi: P3, f: &mut dyn FnMut(&Block) -> bool) -> bool;
    /// The terrain's height.
    fn ground(&self, x: f64, z: f64) -> Option<f64>;
    fn top(&self, block: &Block, x: f64, z: f64) -> Option<f64> {
        block.top(x, z)
    }
    /// Whether gravity is not the same everywhere.
    fn turns(&self) -> bool {
        false
    }
    /// What gravity does to a monster whose middle is at `at`.
    fn pull(&self, _at: P3) -> Pull {
        Pull::default()
    }
    /// The volume a place is in, on or off: only of volumes that pull as the
    /// map starts with them, and may pull otherwise in Play. A way is one as
    /// gravity holds up both who stand at its ends.
    fn volume_at(&self, _at: P3) -> Option<usize> {
        None
    }
}

/// The map in Play, as monsters meet it now: furniture and curves too.
pub struct Live<'a> {
    pub grid: &'a SpatialGrid,
    pub world: &'a World,
    /// Those that pull monsters, if any do.
    pub volumes: Option<&'a GravityVolumes>,
}

impl Live<'_> {
    pub fn handle(&self, block: &Block) -> Handle {
        self.grid.handle(block.row)
    }
}

impl Walls for Live<'_> {
    fn each(&self, lo: P3, hi: P3, f: &mut dyn FnMut(&Block) -> bool) -> bool {
        let g = self.grid;
        let cell = |v: f64| (v / g.cell_size).floor() as i64;
        let mut ask = |row: u32| {
            let b = g.row_bounds(row);
            if (0..3).any(|k| b[k] > hi[k] || b[k + 3] < lo[k])
                || g.row_passes(row) & PASS_MONSTERS != 0
            {
                return false;
            }
            // (Of a curve what touches is its surface, not all of its box:
            // one may fly about in a shell.)
            let curve = g.curve_slabs(row, lo, hi, &mut |lo, hi, planes| {
                f(&Block {
                    lo,
                    hi,
                    planes,
                    is_door: false,
                    is_mover: false,
                    id: "",
                    row,
                })
            });
            if let Some(enough) = curve {
                return enough;
            }
            let kinds = g.row_kind(row);
            let of_brush = kinds & kind::PROXY == 0;
            // (Its sides are kept with its shape: nothing is worked out or
            // set aside for a solid that was asked about before.)
            let planes: &[[f64; 4]] = match g.row_shape(row) {
                Some(s) if of_brush => s.in_world(),
                _ => &[],
            };
            let id = match of_brush {
                true => self
                    .world
                    .brushes
                    .row(g.handle(row))
                    .map_or("", |r| &*self.world.brushes.ids[r]),
                false => "",
            };
            let is_door = kinds & kind::DOOR != 0;
            f(&Block {
                lo: [b[0], b[1], b[2]],
                hi: [b[3], b[4], b[5]],
                planes,
                is_door,
                is_mover: !is_door && kinds & kind::MOVER != 0,
                id,
                row,
            })
        };
        for x in cell(lo[0])..=cell(hi[0]) {
            for z in cell(lo[2])..=cell(hi[2]) {
                if g.cells()
                    .get(&(x, z))
                    .is_some_and(|rows| rows.iter().any(|&r| ask(r)))
                {
                    return true;
                }
            }
        }
        g.off_range().iter().any(|&r| ask(r))
    }

    fn ground(&self, x: f64, z: f64) -> Option<f64> {
        self.grid
            .monster_terrain()?
            .height_at(x, z)
            .filter(|h| h.is_finite())
    }

    fn top(&self, block: &Block, x: f64, z: f64) -> Option<f64> {
        // (A curve comes in pieces, each with its own.)
        if self.grid.row_curve(block.row) {
            return block.top(x, z);
        }
        // (A model's is its triangles'.)
        match self.grid.column(block.row, x, z).1 {
            top if top.is_nan() => None,
            top => Some(top),
        }
    }

    fn turns(&self) -> bool {
        self.volumes.is_some()
    }

    fn pull(&self, at: P3) -> Pull {
        // (What a volume that turns is about to do.)
        let volume = self.volumes.and_then(|v| {
            let state = v.gravity_at(self.grid, at[0], at[1], at[2], AFFECTS_MONSTERS);
            state.volume.and_then(|h| v.place_of(h))
        });
        let Some((volumes, i)) = self.volumes.zip(volume) else {
            return Pull::default();
        };
        pull_of(&volumes.volumes[i], i)
    }
}

/// What a volume does to whoever is in it, once it has turned.
pub fn pull_of(v: &Volume, place: usize) -> Pull {
    Pull {
        up: turn::up_of(v.target_down()),
        volume: Some(place),
        adrift: v.strength < ZERO_G,
    }
}

/// What a body meets between two places.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Way {
    /// It gets there (through any door, which may be shut).
    pub clear: bool,
    /// It gets as far, but on whatever floor there is (then
    /// [`Way::stopped_at`] says where).
    pub over: bool,
    /// Where it is stopped, and the UUID of the wall that stops it (empty:
    /// there is no floor, or the step is too high).
    pub stopped_at: P3,
    pub stopped_by: String,
    /// The doors it goes through, by UUID.
    pub doors: Vec<String>,
    /// The furthest it falls at once, when that is more than its step: it
    /// cannot come back.
    pub drop: f64,
    /// Where the way is narrowest, and how wide it is there (no more than
    /// 256 is looked for; 0 when nobody asked).
    pub narrow_at: P3,
    pub width: f64,
}

/// The first wall in a box, movers and doors left out: its UUID.
fn wall_in(walls: &impl Walls, lo: P3, hi: P3) -> Option<String> {
    let mut found = None;
    walls.each(lo, hi, &mut |b| {
        if b.is_wall() && b.meets(lo, hi) {
            found = Some(b.id.to_string());
        }
        found.is_some()
    });
    found
}

/// The height of the floor under `at`: the highest one no more than `up`
/// above it. A mover is no floor: it may be elsewhere.
pub fn floor(walls: &impl Walls, at: P3, up: f64) -> Option<f64> {
    let most = at[1] + up + 1e-6;
    let mut best = walls.ground(at[0], at[2]).filter(|y| *y <= most);
    walls.each(
        [at[0], f64::NEG_INFINITY, at[2]],
        [at[0], most, at[2]],
        &mut |b| {
            if b.is_wall() {
                if let Some(y) = walls.top(b, at[0], at[2]).filter(|y| *y <= most) {
                    best = Some(best.map_or(y, |b| b.max(y)));
                }
            }
            false
        },
    );
    best
}

/// The box of a body that stands at `feet`. The lowest `step_up` of it steps
/// over things.
pub fn box_of(feet: P3, wide: f64, tall: f64, step_up: f64) -> (P3, P3) {
    let half = (wide * 0.5 - TOUCH).max(1.0);
    let low = feet[1] + step_up.min(tall * 0.5) + TOUCH;
    (
        [feet[0] - half, low, feet[2] - half],
        [feet[0] + half, feet[1] + tall - TOUCH, feet[2] + half],
    )
}

/// Whether a body stands at `feet` without touching a wall.
pub fn stands(walls: &impl Walls, feet: P3, wide: f64, tall: f64, step_up: f64) -> bool {
    let (lo, hi) = box_of(feet, wide, tall, step_up);
    !walls.each(lo, hi, &mut |b| {
        b.is_wall() && b.meets(lo, hi) && (step_up <= 0.0 || !b.climbs(lo, hi))
    })
}

/// What a body of `mesh`'s size meets going straight from `a` to `b`. It may
/// keep to one side by up to half its own width. `measure`: find out how
/// wide the way is, too. A walker that comes into other gravity on its way
/// falls, and goes on from where that puts it.
pub fn way(
    walls: &impl Walls,
    mesh: &Mesh,
    a: impl Into<Foot>,
    b: impl Into<Foot>,
    measure: bool,
) -> Way {
    let (a, b) = (a.into(), b.into());
    if mesh.flies() || (a.up == 0 && b.up == 0 && !walls.turns()) {
        return stretch(walls, mesh, a.at, b.at, measure, &|_| true).0;
    }
    over(walls, mesh, a, b.at, Some(b), None, measure).0
}

/// Going from `a` as [`way`] does until it is over (or under) `to`, whatever
/// floor it is on then: where it stands there, if it gets there. `turned`:
/// a volume, and which way up it has everybody by then.
pub fn go(
    walls: &impl Walls,
    mesh: &Mesh,
    a: Foot,
    to: P3,
    turned: Option<(usize, u8)>,
) -> (Way, Option<Foot>) {
    if mesh.flies() {
        let way = stretch(walls, mesh, a.at, to, false, &|_| true).0;
        let there = way.clear.then_some(Foot { at: to, up: 0 });
        return (way, there);
    }
    if a.up == 0 && !walls.turns() {
        let way = stretch(walls, mesh, a.at, to, false, &|_| true).0;
        let there = way.over.then_some(Foot::from(way.stopped_at));
        return (way, there);
    }
    let (way, up) = over(walls, mesh, a, to, None, turned, false);
    let at = way.stopped_at;
    let there = way.over.then_some(Foot { at, up });
    (way, there)
}

/// The widest gap in the floor that a walker does not fall into.
const WIDEST_SLIT: f64 = 20.0;

/// How often gravity may change on one way.
const TURNS: usize = 4;

/// [`way`] where gravity is not the same everywhere, to `to`, where one
/// stands as `b` says; and which way up it is at the end.
fn over(
    walls: &impl Walls,
    mesh: &Mesh,
    a: Foot,
    to: P3,
    b: Option<Foot>,
    turned: Option<(usize, u8)>,
    measure: bool,
) -> (Way, u8) {
    let middle = mesh.tall * 0.5;
    // The volumes its ends are in, and how they pull when somebody stands
    // there.
    let ends = [Some(a), b].map(|f| {
        let f = f?;
        Some((walls.volume_at(f.middle(mesh.tall))?, f.up))
    });
    let ends = [ends[0], ends[1], turned];
    let pull = |at: P3| {
        let p = walls.pull(at);
        let volume = ends.iter().flatten().next().and_then(|_| walls.volume_at(at));
        match ends.iter().flatten().find(|e| Some(e.0) == volume) {
            Some(&(_, up)) if !p.holds(up) => Pull { up, adrift: false, volume },
            _ => p,
        }
    };
    let mut way = Way {
        narrow_at: a.at,
        width: if measure { WIDEST } else { 0.0 },
        ..Default::default()
    };
    let mut foot = a;
    for times in 0..=TURNS {
        let up = foot.up;
        let held = |at: P3| pull(turn::world(up, at)).holds(up);
        let (from, to) = (turn::local(up, foot.at), turn::local(up, to));
        // (In a volume every wall is its box.)
        let boxes = up != 0 || pull(foot.middle(mesh.tall)).volume.is_some();
        let (part, left) = if boxes {
            stretch(&Turned { walls, up }, mesh, from, to, measure, &held)
        } else {
            stretch(walls, mesh, from, to, measure, &held)
        };
        way.drop = way.drop.max(part.drop);
        for d in part.doors {
            if !way.doors.contains(&d) {
                way.doors.push(d);
            }
        }
        if part.width < way.width {
            (way.width, way.narrow_at) = (part.width, turn::world(up, part.narrow_at));
        }
        way.stopped_at = turn::world(up, part.stopped_at);
        way.stopped_by = part.stopped_by;
        let Some(left) = left.filter(|_| times < TURNS) else {
            way.over = part.over && left.is_none();
            way.clear = part.clear && way.over && b.is_some_and(|b| b.up == up);
            return (way, up);
        };
        // It falls: along what holds it now, until something else does.
        let body = turn::world(up, [left[0], left[1] + middle, left[2]]);
        way.stopped_at = body;
        let on = turn::world(up, [to[0] - from[0], 0.0, to[2] - from[2]]);
        let Some(landed) = falls(walls, mesh, body, on, &pull) else {
            return (way, up);
        };
        way.drop = way.drop.max(landed.1);
        foot = landed.0;
    }
    (way, foot.up)
}

/// Where a body lands whose middle is at `from`, going on along `on` as it
/// falls (as what it comes past may have it), and how far it falls at once.
/// `None`: nowhere near, or it does not fit there.
fn falls(
    walls: &impl Walls,
    mesh: &Mesh,
    mut from: P3,
    on: P3,
    pull: &dyn Fn(P3) -> Pull,
) -> Option<(Foot, f64)> {
    let half = mesh.tall * 0.5;
    let mut far = 0.0_f64;
    'turned: for _ in 0..=TURNS {
        let now = pull(from);
        if now.adrift {
            return None;
        }
        let up = now.up;
        let turned = Turned { walls, up };
        let at = turn::local(up, from);
        // (Its middle may be nearer the floor than it stands high.)
        let ground = floor(&turned, at, 0.0).filter(|y| at[1] - y <= DEEPEST_DROP)?;
        let deep = (at[1] - half - ground).max(0.0);
        // What else pulls it on its way down has it then.
        for i in 1..=(deep / STRIDE) as usize {
            let there = turn::world(up, [at[0], at[1] - i as f64 * STRIDE, at[2]]);
            if !pull(there).holds(up) {
                far = far.max(i as f64 * STRIDE);
                from = there;
                continue 'turned;
            }
        }
        let [dx, _, dz] = turn::local(up, on);
        let flat = (dx * dx + dz * dz).sqrt().max(1e-6);
        let lands = |by: f64| {
            let feet = [at[0] + dx / flat * by, ground, at[2] + dz / flat * by];
            let level = by == 0.0
                || floor(&turned, feet, 1.0).is_some_and(|y| (y - ground).abs() <= 1.0);
            (level && stands(&turned, feet, mesh.wide, mesh.tall, mesh.step_up)).then_some(feet)
        };
        let most = if flat > 1.0 { mesh.wide * 0.75 / STRIDE } else { 0.0 };
        let feet = (0..=most as usize).find_map(|i| lands(i as f64 * STRIDE))?;
        let at = turn::world(up, feet);
        return Some((Foot { at, up }, far.max(deep).max(1.0)));
    }
    None
}

/// [`way`] of one who stays the same way up, `a` and `b` in their frame; and
/// where they were when gravity (`held`: whether it holds them still, their
/// middle there) took them elsewhere, their feet.
fn stretch(
    walls: &impl Walls,
    mesh: &Mesh,
    a: P3,
    b: P3,
    measure: bool,
    held: &dyn Fn(P3) -> bool,
) -> (Way, Option<P3>) {
    let flies = mesh.flies();
    let rise = mesh.step_up + TOUCH;
    let mut way = Way {
        narrow_at: a,
        width: if measure { WIDEST } else { 0.0 },
        ..Default::default()
    };
    let (dx, dz) = (b[0] - a[0], b[2] - a[2]);
    let flat = (dx * dx + dz * dz).sqrt();
    let far = if flies { distance(a, b) } else { flat };
    let steps = (far / STRIDE).ceil().clamp(1.0, 4096.0) as usize;
    let side = if flat > 1e-6 {
        [-(b[2] - a[2]) / flat, (b[0] - a[0]) / flat]
    } else {
        [1.0, 0.0]
    };
    let shifts = (mesh.wide * 0.5 / STRIDE).floor() as i64;
    let step = if flies { 0.0 } else { mesh.step_up };
    let mut y = a[1];
    // How far it has gone over an edge, part of it still on the floor above.
    let mut over = 0.0;
    for i in 0..=steps {
        let mut at = mix(a, b, i as f64 / steps as f64);
        if !flies {
            at[1] = y;
            let holds = |y: f64| held([at[0], y + mesh.tall * 0.5, at[2]]);
            if !holds(y) {
                return (way, Some(at));
            }
            let Some(ground) = floor(walls, at, rise).filter(|g| y - g <= DEEPEST_DROP) else {
                way.stopped_at = at;
                return (way, None);
            };
            if y - ground > rise {
                let off = [at[0], ground, at[2]];
                if over <= mesh.wide * 0.75
                    && i < steps
                    && !stands(walls, off, mesh.wide, mesh.tall, step)
                    && stands(walls, at, mesh.wide, mesh.tall, step)
                {
                    over += far / steps as f64;
                    continue;
                }
                way.drop = way.drop.max(y - ground);
            }
            // Up again on the other side of a gap this wide: its middle does
            // not get across, it falls in.
            if over > WIDEST_SLIT && ground > y - rise && i < steps {
                way.stopped_at = at;
                return (way, None);
            }
            over = 0.0;
            let falls = !holds(ground);
            y = ground;
            at[1] = y;
            if falls {
                return (way, Some(at));
            }
        }
        let shifted = |s: i64| {
            let d = s as f64 * STRIDE;
            [at[0] + side[0] * d, at[1], at[2] + side[1] * d]
        };
        // A monster squeezes through any door.
        let around = mesh.wide * 0.5 + STRIDE;
        let (lo, hi) = (
            [at[0] - around, at[1] + step, at[2] - around],
            [at[0] + around, at[1] + mesh.tall, at[2] + around],
        );
        // (Of the door it is in: those its middle goes through.)
        let (inner_lo, inner_hi) = (
            [at[0] - STRIDE * 0.5, at[1] + step, at[2] - STRIDE * 0.5],
            [
                at[0] + STRIDE * 0.5,
                at[1] + mesh.tall,
                at[2] + STRIDE * 0.5,
            ],
        );
        let mut wide = mesh.wide;
        walls.each(lo, hi, &mut |b| {
            if b.is_door && b.meets(lo, hi) {
                wide = wide.min((b.hi[0] - b.lo[0]).max(b.hi[2] - b.lo[2]));
                if b.meets(inner_lo, inner_hi) && !way.doors.iter().any(|d| d == b.id) {
                    way.doors.push(b.id.to_string());
                }
            }
            false
        });
        let free = (0..=shifts)
            .flat_map(|s| [s, -s])
            .map(shifted)
            .find(|p| stands(walls, *p, wide, mesh.tall, step));
        let Some(free) = free else {
            let (lo, hi) = box_of(at, wide, mesh.tall, step);
            way.stopped_at = at;
            way.stopped_by = wall_in(walls, lo, hi).unwrap_or_default();
            return (way, None);
        };
        if measure {
            let room = room(walls, free, side, mesh.tall, step, way.width);
            if room < way.width {
                way.width = room;
                way.narrow_at = at;
            }
        }
    }
    // It comes out on the floor `b` is on.
    way.over = true;
    way.stopped_at = [b[0], y, b[2]];
    if !flies && (y - b[1]).abs() > rise.max(16.0) {
        return (way, None);
    }
    way.clear = true;
    (way, None)
}

/// How wide the way is at `at`, across it: up to `most`.
fn room(walls: &impl Walls, at: P3, side: [f64; 2], tall: f64, step: f64, most: f64) -> f64 {
    let reach = |sign: f64, most: f64| {
        let mut d = 0.0;
        while d < most {
            let far = sign * (d + 2.0);
            if !stands(
                walls,
                [at[0] + side[0] * far, at[1], at[2] + side[1] * far],
                4.0,
                tall,
                step,
            ) {
                break;
            }
            d += 4.0;
        }
        d
    };
    let one = reach(1.0, most);
    (one + reach(-1.0, most - one)).min(most)
}
