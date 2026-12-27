//! Where a map is inside, and where it is void.
//!
//! [`cells`] cuts the air between the walls into convex cells, exactly, with
//! the openings between them; [`ball`] says what is outside for certain; and
//! [`flood`] lets the inside spread from the players and the void from out
//! there, the widest opening first, so that they meet where it is narrowest.
//! No map has to be closed.
//!
//! Autocaulk (`fio_editor::autocaulk`) asks which faces look at the void;
//! fio-nav asks [`Inside`] which floors nobody can miss.

pub mod ball;
pub mod cells;

use ball::Ball;
use cells::{Body, Leaf, Plane, Space, Whose};
use fio_math::DVec3;

/// By an opening narrower than this the void is not said to come in: a gap
/// between two brushes of a careless builder.
pub const GAP: f64 = 2.0;
/// A room nobody is in, in a map with nobody in it, is a room if a player
/// can stand in it.
pub const ROOM: [f64; 3] = [50.0, 100.0, 50.0];
/// A player's eyes over the floor.
pub const EYES: f64 = 84.0;
/// How far apart places on foot are tried.
const STRIDE: f64 = 32.0;
/// The most floors whose air is told from the rest, in an open map.
const FLOORS: usize = 160;

/// Somebody or something of the map.
#[derive(Clone, Debug)]
pub struct Who {
    /// It is inside, whatever is around it: a Player Start, a portal's end, a
    /// camera, a navigation node. Other things may lie about in the void.
    pub must: bool,
    pub at: DVec3,
}

/// [`Who`], in the space.
pub struct Seed {
    pub must: bool,
    /// The cells it is in, or, stood in a wall, those beside it.
    pub cells: Vec<u32>,
    pub places: Vec<DVec3>,
    /// It is out in the void.
    pub gone: bool,
}

/// (`opened` empty: none is.)
fn is_open(leaf: &Leaf, opened: &[bool]) -> bool {
    let looked_into = |w: &u32| opened.get(*w as usize) == Some(&true);
    !leaf.solid && leaf.windows.iter().all(looked_into)
}

fn seeds(who: &[Who], space: &Space, ball: &Ball) -> Vec<Seed> {
    let solid = |p: DVec3| space.leaves[space.at(p) as usize].solid;
    let seed = |w: &Who| {
        const WAYS: [f64; 3] = [4.0, 16.0, 48.0];
        let to = |k: usize, far: f64| {
            let mut q = w.at;
            q[k] += far;
            q
        };
        // (The ball is not told close to a wall: what is open to where it gets
        // is where it gets.)
        let out = |k: usize, s: f64, from: f64| {
            let clear = |far: f64| {
                (0..=8).all(|i| !solid(to(k, s * (from + (far - from) * i as f64 / 8.0))))
            };
            let far = |f: &&f64| **f >= from && ball.reached(to(k, s * **f));
            WAYS.iter().filter(far).any(|f| clear(*f))
        };
        let sides = || (0..3).flat_map(|k| [(k, 1.0), (k, -1.0)]);
        let mut places = Vec::new();
        if solid(w.at) {
            for (k, s) in sides() {
                let free = WAYS.iter().filter(|f| !solid(to(k, s * **f)));
                places.extend(free.map(|f| (to(k, s * f), out(k, s, *f))));
            }
        } else {
            let on_a_wall = !w.must && sides().any(|(k, s)| solid(to(k, s * 4.0)));
            let gone = ball.reached(w.at) || (on_a_wall && sides().any(|(k, s)| out(k, s, 0.0)));
            places.push((w.at, gone));
        }
        // (Behind the wall a lamp or a decal is stuck to is the void.)
        if places.iter().any(|p| !p.1) {
            places.retain(|p| !p.1);
        }
        let gone = places.iter().all(|p| p.1);
        let places: Vec<DVec3> = places.into_iter().map(|p| p.0).collect();
        let mut cells: Vec<u32> = places.iter().map(|p| space.at(*p)).collect();
        cells.sort_unstable();
        cells.dedup();
        Seed {
            must: w.must,
            cells,
            places,
            gone,
        }
    };
    who.iter().map(seed).collect()
}

/// Right up from a flat thing with these corners, to `top`.
fn column(floor: &[DVec3], from: f64, top: f64) -> Body {
    let flat = |y: f64| {
        floor
            .iter()
            .map(|p| DVec3::new(p.x, y, p.z))
            .collect::<Vec<_>>()
    };
    let (low, high) = (flat(from), flat(top));
    let up = DVec3::new(0.0, 1.0, 0.0);
    let mid = cells::middle(&low);
    let mut sides = vec![
        (Plane { n: -up, d: -from }, low.clone()),
        (Plane { n: up, d: top }, high.clone()),
    ];
    for i in 0..low.len() {
        let k = (i + 1) % low.len();
        let n = (low[k] - low[i]).cross(up).normalize_or_zero();
        if n.length_squared() < 0.5 {
            continue;
        }
        let n = if n.dot(mid - low[i]) > 0.0 { -n } else { n };
        sides.push((
            Plane {
                n,
                d: n.dot(low[i]),
            },
            vec![low[i], low[k], high[k], high[i]],
        ));
    }
    let (mut lo, mut hi) = (low[0], high[0]);
    for p in &low {
        lo = lo.min(*p);
        hi = hi.max(DVec3::new(p.x, top, p.z));
    }
    Body {
        sides,
        lo,
        hi,
        window: true,
    }
}

/// The floor a brush has: its side that looks up, if anybody can stand there.
fn floor(b: &Body) -> Option<&(Plane, Vec<DVec3>)> {
    let f = b.sides.iter().max_by(|a, b| a.0.n.y.total_cmp(&b.0.n.y))?;
    (f.0.n.y > 0.7 && cells::width(&f.1) >= STRIDE).then_some(f)
}

/// The floors `feet` are on, the largest first.
fn stood_on<'a>(bodies: &'a [Body], feet: &[DVec3]) -> Vec<&'a [DVec3]> {
    let on = fio_par::map_range(bodies.len(), 8, |i| {
        let i: &'a Body = &bodies[i];
        let f = floor(i)?;
        let (lo, hi) = (i.lo, i.hi);
        let over = |p: &DVec3| {
            p.x > lo.x
                && p.x < hi.x
                && p.z > lo.z
                && p.z < hi.z
                && (0.0..EYES + 8.0).contains(&f.0.off(*p))
                && i.sides
                    .iter()
                    .all(|s| s.0.n.y.abs() > 0.1 || s.0.off(*p) < 0.0)
        };
        let size = (hi.x - lo.x) * (hi.z - lo.z);
        feet.iter().any(over).then_some((size, f.1.as_slice()))
    });
    let mut on: Vec<(f64, &[DVec3])> = on.into_iter().flatten().collect();
    on.sort_by(|a, b| b.0.total_cmp(&a.0));
    on.into_iter().take(FLOORS).map(|f| f.1).collect()
}

/// The cells that are the void's for certain: those the ball got to, most of
/// them, and those flat against a wall that open wide onto one.
fn sky(space: &Space, ball: &Ball) -> Vec<bool> {
    // How much of a cell is so: its corners, not to the very end, and twice
    // its middle.
    let most = |l: usize, so: &dyn Fn(DVec3) -> bool| {
        let corners = space.corners(l as u32);
        let mid = cells::middle(corners);
        let many = corners.iter().filter(|p| so(mid.lerp(**p, 0.7))).count();
        2 * (many + 2 * usize::from(so(mid))) > corners.len() + 2
    };
    let all = space.leaves.len();
    let mut sky = fio_par::map_range(all, 256, |l| {
        !space.leaves[l].solid && most(l, &|p| ball.reached(p))
    });
    let flat = fio_par::map_range(all, 256, |l| {
        !space.leaves[l].solid && !sky[l] && most(l, &|p| ball.unsure(p))
    });
    for _ in 0..3 {
        let more = fio_par::map_range(all, 256, |l| {
            let thick = space.thick(l as u32).max(GAP);
            let mut links = space.links(l as u32).iter();
            flat[l] && !sky[l] && links.any(|k| sky[k.to as usize] && k.width > thick)
        });
        sky.iter_mut().zip(more).for_each(|(s, m)| *s |= m);
    }
    sky
}

/// The closed rooms of a map with nobody in it, by a place in each: where the
/// void has only holes to, if any.
fn rooms(space: &Space, sky: &[bool]) -> Vec<Seed> {
    let open = |l: u32| is_open(&space.leaves[l as usize], &[]) && !sky[l as usize];
    let mut done = vec![false; space.leaves.len()];
    let mut out = Vec::new();
    for l in 0..space.leaves.len() as u32 {
        if done[l as usize] || !open(l) {
            continue;
        }
        let part = space.room(l, &open);
        let (mut lo, mut hi) = (DVec3::splat(f64::MAX), DVec3::splat(f64::MIN));
        let mut largest = (0.0, l);
        for &i in &part {
            done[i as usize] = true;
            let (mut a, mut b) = (DVec3::splat(f64::MAX), DVec3::splat(f64::MIN));
            for p in space.corners(i) {
                (a, b) = (a.min(*p), b.max(*p));
            }
            let s = b - a;
            if s.x * s.y * s.z > largest.0 {
                largest = (s.x * s.y * s.z, i);
            }
            (lo, hi) = (lo.min(a), hi.max(b));
        }
        if (0..3).all(|k| hi[k] - lo[k] >= ROOM[k]) {
            out.push(Seed {
                must: false,
                gone: false,
                cells: vec![largest.1],
                places: vec![cells::middle(space.corners(largest.1))],
            });
        }
    }
    out
}

/// What [`flood`] found.
pub struct Flooded {
    pub space: Space,
    /// Of each cell, whose it is, and how wide the void's way to it is.
    pub whose: Vec<Whose>,
    pub void: Vec<f64>,
    /// Who the inside began with.
    pub seeds: Vec<Seed>,
    /// The eyes of who stands somewhere on foot.
    pub feet: Vec<DVec3>,
    /// How wide the void's way to them is; and whether the map has no roof.
    pub leak: f64,
    pub open: bool,
    /// There is nobody in the map and no room.
    pub no_room: bool,
    /// Those of the brushes that are looked into (and what was added).
    pub opened: Vec<bool>,
}

/// Part a map into inside and void. `cut`: its walls. `who`: what is in it.
/// `ground`: where terrains lie, from corner to corner. `stand`: where one
/// gets to on foot from the seeds, asked for only if the map is not closed:
/// of each place first the eyes, then 24 over the floor. `tell` hears of the
/// cells as they are found (`true`: void). `fine`: [`ball::MOST`], or less.
pub fn flood(
    cut: &[Body],
    who: &[Who],
    ground: &[[[f64; 2]; 2]],
    stand: &mut dyn FnMut(&[Seed], &Space) -> Vec<DVec3>,
    tell: &mut dyn FnMut(&Space, &[u32], bool),
    fine: f64,
) -> Flooded {
    let mut space = Space::of(cut);
    // (Only brushes are in the way until here.)
    let mut opened: Vec<bool> = cut.iter().map(|b| b.window).collect();
    let solids: Vec<ball::Solid> = cut
        .iter()
        .map(|b| ball::Solid {
            sides: b.sides.iter().map(|s| &s.0).collect(),
            lo: b.lo,
            hi: b.hi,
        })
        .collect();
    let ball = Ball::roll(
        &solids,
        space.lo + DVec3::splat(cells::RIM),
        space.hi - DVec3::splat(cells::RIM),
        fine,
    );
    let mut sky = sky(&space, &ball);
    let mut void = space.void(&|l| is_open(&space.leaves[l as usize], &opened));
    let out = |s: &Seed| s.gone || s.places.iter().all(|p| ball.reached(*p));

    // Who the inside begins with.
    let mut seeds = seeds(who, &space, &ball);
    seeds.retain(|s| !s.cells.is_empty());
    if seeds.iter().any(|s| s.must || !out(s)) {
        seeds.retain(|s| s.must || !out(s));
    } else {
        let rooms = rooms(&space, &sky);
        if !rooms.is_empty() {
            seeds = rooms;
        }
    }
    let widest = |seeds: &[Seed], void: &[f64]| {
        let all = seeds.iter().flat_map(|s| s.cells.iter());
        all.map(|&l| void[l as usize]).fold(0.0, f64::max)
    };
    let mut leak = widest(&seeds, &void);
    let mut on_foot = Vec::new();
    if leak >= GAP {
        on_foot = stand(&seeds, &space);
    }
    let under_the_sky = !ground.is_empty() || seeds.iter().any(out);
    if under_the_sky {
        // The air over the floors is told from the air beside them.
        let (low, high) = (
            space.lo.y + cells::RIM,
            space.hi.y - cells::RIM + 2.0 * EYES,
        );
        let floors = stood_on(cut, &on_foot);
        let mut columns: Vec<Body> = Vec::new();
        for [a, b] in ground {
            let at = |x: usize, z: usize| DVec3::new([a, b][x][0], 0.0, [a, b][z][1]);
            columns.push(column(
                &[at(0, 0), at(1, 0), at(1, 1), at(0, 1)],
                low - EYES,
                high,
            ));
        }
        columns.extend(floors.iter().map(|f| {
            let from = f.iter().map(|p| p.y).fold(f64::MAX, f64::min);
            column(f, from, high)
        }));
        opened.resize(cut.len() + columns.len(), true);
        space = Space::of(&cut.iter().cloned().chain(columns).collect::<Vec<_>>());
        for s in &mut seeds {
            s.cells = s.places.iter().map(|p| space.at(*p)).collect();
        }
        sky = crate::sky(&space, &ball);
        void = space.void(&|l| is_open(&space.leaves[l as usize], &opened));
        // Over a terrain everywhere is where players are; over a floor
        // they are where they get to, and what is as low as they are is
        // not the sky.
        let first = cut.len() + ground.len();
        let mut on_ground = Seed {
            must: true,
            gone: false,
            cells: Vec::new(),
            places: Vec::new(),
        };
        for l in 0..space.leaves.len() as u32 {
            let over = space.leaves[l as usize].windows.iter().map(|w| *w as usize);
            let terrain = over.clone().any(|w| w >= cut.len() && w < first);
            if terrain && sky[l as usize] {
                on_ground.cells.push(l);
                on_ground.places.push(cells::middle(space.corners(l)));
            }
            let tops = over.filter(|w| *w >= first).map(|w| {
                let pts = floors[w - first].iter();
                pts.map(|p| p.y).fold(f64::MIN, f64::max)
            });
            let low = space
                .corners(l)
                .iter()
                .map(|p| p.y)
                .fold(f64::MAX, f64::min);
            sky[l as usize] &= low >= tops.fold(f64::MIN, f64::max) + EYES;
        }
        seeds.push(on_ground);
    }
    // (There are two places for each: at the eyes, and low.)
    let feet: Vec<DVec3> = (on_foot.windows(2))
        .filter(|w| {
            w[0].x == w[1].x && w[0].z == w[1].z && (w[0].y - w[1].y - EYES + 24.0).abs() < 0.01
        })
        .map(|w| w[0])
        .collect();
    if !on_foot.is_empty() {
        seeds.push(Seed {
            must: true,
            gone: false,
            cells: on_foot.iter().map(|p| space.at(*p)).collect(),
            places: on_foot,
        });
    }
    if under_the_sky {
        leak = leak.max(widest(&seeds, &void));
    }
    let no_room = seeds.iter().all(|s| s.cells.is_empty());

    // The inside and the void.
    let mut from: Vec<u32> = seeds.iter().flat_map(|s| s.cells.iter().copied()).collect();
    if no_room {
        from = (0..space.leaves.len() as u32)
            .filter(|l| is_open(&space.leaves[*l as usize], &opened))
            .collect();
    }
    let whose = {
        let open = |l: u32| is_open(&space.leaves[l as usize], &opened);
        let mut whose = space.part(&from, GAP, &sky, &open, &mut |cells, void| {
            tell(&space, cells, void)
        });
        if !no_room {
            space.trim(&mut whose, &from);
        }
        whose
    };
    Flooded {
        space,
        whose,
        void,
        seeds,
        feet,
        leak,
        open: under_the_sky,
        no_room,
        opened,
    }
}

/// Whether a place is inside a map: for whoever wants no more than that.
pub struct Inside {
    space: Space,
    whose: Vec<Whose>,
}

impl Inside {
    /// Of a map with these `walls`, where somebody was `at` these places (and
    /// 24 units over a floor is one), and `things` are that would be in rooms
    /// too, if they are not out in the void. None: the map has no roof, so
    /// nothing in it can be called outside, or it is no map at all.
    pub fn of(walls: &[Body], at: &[DVec3], things: &[DVec3]) -> Option<Inside> {
        let who = |must: bool| move |p: &DVec3| Who { must, at: *p };
        let who: Vec<Who> = at
            .iter()
            .map(who(true))
            .chain(things.iter().map(who(false)))
            .collect();
        let f = flood(
            walls,
            &who,
            &[],
            &mut |_, _| Vec::new(),
            &mut |_, _, _| {},
            ball::QUICK,
        );
        (!f.open && !f.no_room).then_some(Inside {
            space: f.space,
            whose: f.whose,
        })
    }

    /// It is out in the void. (Nor is it in a wall, or in a pocket neither
    /// the inside nor the void has a way to.)
    pub fn is_out(&self, p: DVec3) -> bool {
        self.whose[self.space.at(p) as usize].void()
    }

    /// It is inside.
    pub fn holds(&self, p: DVec3) -> bool {
        self.whose[self.space.at(p) as usize].inside()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(a: [f64; 3], b: [f64; 3]) -> Body {
        Body::of(&[], DVec3::from_array(a), DVec3::from_array(b)).unwrap()
    }

    /// Six slabs round a room 512 wide and 256 high.
    fn room() -> Vec<Body> {
        let (a, b) = (-16.0, 528.0);
        vec![
            block([a, -16.0, a], [b, 0.0, b]),
            block([a, 256.0, a], [b, 272.0, b]),
            block([a, 0.0, a], [0.0, 256.0, b]),
            block([512.0, 0.0, a], [b, 256.0, b]),
            block([0.0, 0.0, a], [512.0, 256.0, 0.0]),
            block([0.0, 0.0, 512.0], [512.0, 256.0, b]),
        ]
    }

    const START: DVec3 = DVec3::new(100.0, 24.0, 100.0);

    #[test]
    fn a_room_is_inside_and_its_roof_is_not() {
        let i = Inside::of(&room(), &[START], &[]).expect("closed");
        assert!(i.holds(DVec3::new(400.0, 50.0, 400.0)) && !i.is_out(START));
        assert!(
            i.is_out(DVec3::new(256.0, 322.0, 256.0)) && i.is_out(DVec3::new(900.0, 50.0, 256.0))
        );
        // In a wall it is neither.
        assert!(!i.is_out(DVec3::new(-8.0, 50.0, 50.0)) && !i.holds(DVec3::new(-8.0, 50.0, 50.0)));
    }

    #[test]
    fn a_hole_in_the_wall_makes_no_difference() {
        let mut walls = room();
        walls[2] = block([-16.0, 60.0, -16.0], [0.0, 256.0, 528.0]);
        let i = Inside::of(&walls, &[START], &[]).expect("closed enough");
        assert!(
            i.holds(DVec3::new(400.0, 50.0, 400.0)) && i.is_out(DVec3::new(256.0, 322.0, 256.0))
        );
    }

    /// A room of its own with a hole in it is inside if something is there.
    #[test]
    fn a_room_nobody_gets_to_counts_by_what_is_in_it() {
        let mut walls = room();
        for w in room() {
            let by = DVec3::new(2000.0, 0.0, 0.0);
            let mut w = Body::of(&[], w.lo + by, w.hi + by).unwrap();
            if w.lo.x > 2500.0 {
                w = block([2512.0, 80.0, -16.0], [2528.0, 256.0, 528.0]);
            }
            walls.push(w);
        }
        let there = DVec3::new(2256.0, 30.0, 256.0);
        assert!(!Inside::of(&walls, &[START], &[]).unwrap().holds(there));
        let i = Inside::of(&walls, &[START], &[there, DVec3::new(1200.0, 900.0, 0.0)]).unwrap();
        assert!(i.holds(there) && i.is_out(DVec3::new(1200.0, 100.0, 256.0)));
    }

    #[test]
    fn without_a_roof_nothing_is_said() {
        let mut walls = room();
        walls.remove(1);
        assert!(Inside::of(&walls, &[START], &[]).is_none());
        // With nobody there, a closed room is inside, as Autocaulk has it.
        assert!(Inside::of(&room(), &[], &[]).unwrap().holds(START));
    }

    #[test]
    fn a_body_of_planes_has_its_corners() {
        let r = std::f64::consts::FRAC_1_SQRT_2;
        // A wedge: a box 10 wide cut across.
        let planes = [
            [-1.0, 0.0, 0.0, 0.0],
            [0.0, -1.0, 0.0, 0.0],
            [r, r, 0.0, 10.0 * r],
            [0.0, 0.0, 1.0, 10.0],
            [0.0, 0.0, -1.0, 0.0],
        ];
        let b = Body::of(&planes, DVec3::ZERO, DVec3::splat(10.0)).unwrap();
        let mut many: Vec<usize> = b.sides.iter().map(|s| s.1.len()).collect();
        many.sort_unstable();
        assert_eq!(many, [3, 3, 4, 4, 4]);
    }
}
