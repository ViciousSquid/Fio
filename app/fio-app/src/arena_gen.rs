//! Arenas for Multiplayer, made of areas: rooms, corridors, ramps. The
//! generator's Multiplayer tab rolls one ([`roll`]), shows its picture, and
//! only then builds it ([`build`]) as ordinary brushes and entities.
//!
//! An area is so many of the world's own cells ([`BLOCK`] by [`BLOCK`], a
//! [`STOREY`] high), and is drawn in quarters of them ([`CELL`]). Its ways out
//! are at the middle of a block's side, so that any two of them meet. A wall stands between two areas once, and only where
//! they are not joined; walls, floors and ceilings that line up are one
//! brush, whichever areas they belong to.

use fio_ai::rng::PyRandom;
use fio_json::Value;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

use crate::procedural::{clearest_angle, list, object, thing};

/// Quarters of a block's side. A tight corridor is two wide, an open one
/// four.
pub const CELL: i32 = 128;
/// The SpatialGrid's cell: what areas are made of, and move by.
pub const BLOCK: i32 = fio_world::spatial::CELL_SIZE as i32;
/// Cells in a block's side.
pub const QUARTERS: i32 = BLOCK / CELL;
/// From one floor to the next.
pub const STOREY: i32 = 256;
/// The thickness of walls, and of the floor between two storeys.
const THICK: i32 = 16;
/// A doorway: never less than 200 wide.
pub const DOOR: (i32, i32) = (208, 192);
/// Cells a ramp takes for a whole storey: a block.
const RUN: i32 = QUARTERS;

/// The colours of the first pair of portals and of the ones after it.
pub const PORTALS: [[i64; 3]; 3] = [[240, 128, 0], [80, 200, 90], [70, 150, 255]];

type At = (i32, i32, i32);
/// The middle of a block's side, and which side.
type Way = ([At; 2], usize);

pub const DIRS: [(i32, i32); 4] = [(1, 0), (0, 1), (-1, 0), (0, -1)];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cell {
    /// A floor this much above its storey's.
    Floor(i32),
    /// A floor with a pillar on it.
    Pillar,
    /// Open to the floor below.
    Air,
    /// Goes up toward this direction, from a height to a height.
    Ramp(usize, i32, i32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Deathmatch,
    CaptureTheFlag,
}

/// How areas are joined where they meet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Joins {
    Doorways,
    /// The whole wall between them is gone.
    Open,
    Both,
}

/// How many blocks a map is each way. (Even: a Capture the Flag map's middle
/// is where four of them meet.)
pub const SIZES: [(&str, i32); 4] = [("Tiny", 4), ("Small", 6), ("Medium", 8), ("Large", 10)];
pub const MODES: [&str; 2] = ["Free for All", "Capture the Flag"];
pub const JOINS: [&str; 3] = ["Doorways", "Open ends", "Both"];

#[derive(Clone, Debug, PartialEq)]
pub struct Params {
    pub mode: Mode,
    /// Of [`SIZES`].
    pub size: usize,
    pub floors: i64,
    /// 0: big open spaces; 100: tight corridors.
    pub tight: i64,
    pub joins: Joins,
    /// Pairs of linked portals, at most.
    pub portals: i64,
    /// Of [`LOOKS`].
    pub look: usize,
}

impl Default for Params {
    fn default() -> Self {
        Params {
            mode: Mode::Deathmatch,
            size: 1,
            floors: 2,
            tight: 50,
            joins: Joins::Both,
            portals: 1,
            look: 0,
        }
    }
}

// ----------------------------------------------------------------- prefabs

/// What an area is for, which is also how it is painted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Atrium,
    Hall,
    Vault,
    Corridor,
    Stairs,
}

/// A prefab: its variants are drawings, a picture for each storey.
///
/// `.` floor, `a` floor 64 higher, `P` pillar, `o` open to the floor below,
/// `> < ^ v` a ramp up that way (its height is that of what it leads to).
pub struct Prefab {
    pub name: &'static str,
    pub kind: Kind,
    pub variants: &'static [Variant],
}

/// Its name, its storeys, and its open sides (`n`orth is up in the drawing,
/// `e`, `s`, `w`): where one of those meets another area there is no wall.
pub type Variant = (
    &'static str,
    &'static [&'static [&'static str]],
    &'static str,
);

pub const PREFABS: &[Prefab] = &[
    Prefab {
        name: "Atrium",
        kind: Kind::Atrium,
        variants: &[
            (
                "Bridge",
                &[
                    &[
                        " ...........",
                        "............",
                        "..P.......P.",
                        ".>>>>.......",
                        ".>>>>.......",
                        "..P......P..",
                        "............",
                        "  ..........",
                    ],
                    &[
                        " oooo..ooooo",
                        "ooooo..ooooo",
                        "ooooo..ooooo",
                        "ooooo..ooooo",
                        "ooooo..ooooo",
                        "ooooo..ooooo",
                        "ooooo..ooooo",
                        "  ooo..ooooo",
                    ],
                ],
                "n",
            ),
            (
                "Gallery",
                &[
                    &[
                        "............",
                        "............",
                        "..P......   ",
                        ".....P......",
                        "............",
                        "..<<<<......",
                        "..<<<<......",
                        " .........  ",
                    ],
                    &[
                        "............",
                        "............",
                        "..ooooooo   ",
                        "..oooooooooo",
                        "..oooooooooo",
                        "..oooooooooo",
                        "..oooooooooo",
                        " .oooooooo  ",
                    ],
                ],
                "e",
            ),
            (
                "Two bridges",
                &[
                    &[
                        "  ..........",
                        "............",
                        ".P....P.....",
                        ".....>>>>...",
                        ".....>>>>...",
                        "............",
                        ".P.....P....",
                        "..........  ",
                    ],
                    &[
                        "  ooooooo..o",
                        "ooooooooo..o",
                        "ooooooooo..o",
                        "ooooooooo..o",
                        "ooooooooo..o",
                        "............",
                        "............",
                        "oooooooooo  ",
                    ],
                ],
                "s",
            ),
        ],
    },
    Prefab {
        name: "Hall",
        kind: Kind::Hall,
        variants: &[
            (
                "Pillars",
                &[&[
                    " .......", "..P..P..", "........", "........", ".....P..", "........",
                    "..P.....", "....... ",
                ]],
                "w",
            ),
            (
                "Raised end",
                &[&[
                    "...>aaaa", "...>aaaa", ".P..aaaa", "....aaaa", "....aaaa", ".P..aaaa",
                    "....aaa ", "........",
                ]],
                "ws",
            ),
            (
                "Island",
                &[&[
                    "  ......", "........", "...aa<..", "...aa<..", "..PaaP..", "........",
                    "........", "......  ",
                ]],
                "e",
            ),
            (
                "Corner",
                &[&[
                    "....    ", "....    ", "..P.    ", "....    ", "........", ".....P..",
                    "........", "........",
                ]],
                "ne",
            ),
            (
                "Colonnade",
                &[&["........", "........", "........", "P..P...P"]],
                "s",
            ),
        ],
    },
    Prefab {
        name: "Vault",
        kind: Kind::Vault,
        variants: &[
            ("Plain", &[&["....", "....", "....", "...."]], ""),
            ("Column", &[&["....", ".P..", "....", "...."]], ""),
            (
                "Nook",
                &[&["........", "........", "........", "....    "]],
                "",
            ),
        ],
    },
    // Three walls, or two.
    Prefab {
        name: "Bay",
        kind: Kind::Vault,
        variants: &[
            ("One side open", &[&["....", "....", "....", "...."]], "s"),
            ("Two sides open", &[&["....", "....", "....", "...."]], "se"),
            (
                "Shallow",
                &[&["........", "........", "........", "........"]],
                "s",
            ),
            (
                "Raised",
                &[&["aaaaaaaa", "aaaaaaaa", "..^^....", "........"]],
                "s",
            ),
        ],
    },
    // Open all round: big places are middles, bays and corners.
    Prefab {
        name: "Middle",
        kind: Kind::Hall,
        variants: &[
            ("Plain", &[&["....", "....", "....", "...."]], "nesw"),
            ("Pillar", &[&["....", ".P..", "....", "...."]], "nesw"),
            (
                "Island",
                &[&[
                    "........", "........", "...aa<..", "...aa<..", "........", ".P......",
                    "........", "........",
                ]],
                "nesw",
            ),
            (
                "Bridge over",
                &[
                    &[
                        "........", "........", "........", ".P...^^.", ".....^^.", ".....^^.",
                        ".P...^^.", "........",
                    ],
                    &[
                        "oooooooo", "........", "........", "oooooooo", "oooooooo", "oooooooo",
                        "oooooooo", "oooooooo",
                    ],
                ],
                "nesw",
            ),
        ],
    },
    Prefab {
        name: "Corner",
        kind: Kind::Corridor,
        variants: &[
            ("Tight", &[&["    ", " ...", " ...", " .. "]], "es"),
            (
                "Wide",
                &[&[
                    "........", "........", "........", "........", "....    ", "....    ",
                    "....    ", "....    ",
                ]],
                "es",
            ),
            (
                "Round a pillar",
                &[&[
                    "........", "........", "..P.....", "........", "....    ", "....    ",
                    "....    ", "....    ",
                ]],
                "es",
            ),
        ],
    },
    Prefab {
        name: "Stairs",
        kind: Kind::Stairs,
        variants: &[
            (
                "Straight",
                &[
                    &[
                        "            ",
                        "....>>>>    ",
                        "....>>>>    ",
                        "            ",
                    ],
                    &[
                        "            ",
                        "    oooo....",
                        "    oooo....",
                        "            ",
                    ],
                ],
                "we",
            ),
            (
                "Wide",
                &[
                    &[
                        "....>>>>    ",
                        "....>>>>    ",
                        "....>>>>    ",
                        "....>>>>    ",
                    ],
                    &[
                        "    oooo....",
                        "    oooo....",
                        "    oooo....",
                        "    oooo....",
                    ],
                ],
                "we",
            ),
            (
                "With a turn",
                &[
                    &[
                        "        ", "....... ", "....... ", "     .. ", "     vv ", "     vv ",
                        "     vv ", "     vv ", "        ", "        ", "        ", "        ",
                    ],
                    &[
                        "        ", "        ", "        ", "        ", "     oo ", "     oo ",
                        "     oo ", "     oo ", "     .. ", "     ...", "     ...", "     .. ",
                    ],
                ],
                "wes",
            ),
        ],
    },
    Prefab {
        name: "Corridor",
        kind: Kind::Corridor,
        variants: &[
            ("Straight", &[&["    ", "....", "....", "    "]], "we"),
            (
                "Long",
                &[&["        ", "........", "........", "        "]],
                "we",
            ),
            (
                "Wide",
                &[&["........", "........", "........", "........"]],
                "we",
            ),
            (
                "Pillared",
                &[&["........", "..P..P..", "........", "........"]],
                "we",
            ),
            (
                "Zigzag",
                &[&[
                    "        ", "....... ", "....... ", "     .. ", "     .. ", "     ...",
                    "     ...", "        ",
                ]],
                "we",
            ),
            ("Fork", &[&["    ", "....", "....", " .. "]], "wes"),
            ("Crossing", &[&[" .. ", "....", "....", " .. "]], "nesw"),
        ],
    },
];

/// Halls the same after half a turn, for the middle of a Capture the Flag
/// map.
const EVEN: &[&[&[&str]]] = &[
    &[
        &[
            "  ..............",
            "................",
            "......P.........",
            ".>>>>......<<<<.",
            ".>>>>......<<<<.",
            ".........P......",
            "................",
            "..............  ",
        ],
        &[
            "  ooooooo..ooooo",
            "ooooooooo..ooooo",
            "ooooooooo..ooooo",
            "ooooo......ooooo",
            "ooooo......ooooo",
            "ooooo..ooooooooo",
            "ooooo..ooooooooo",
            "ooooo..ooooooo  ",
        ],
    ],
    &[&[
        "........", "..P.....", "........", ".>aaaa<.", ".>aaaa<.", "........", ".....P..",
        "........",
    ]],
];

/// A prefab's cells, turned.
#[derive(Clone)]
pub struct Shape {
    pub cells: Vec<(At, Cell)>,
    /// Its open sides, as [`DIRS`].
    pub open: [bool; 4],
    /// Its box, in cells: always whole blocks.
    pub size: At,
}

fn drawn(storeys: &[&[&str]]) -> BTreeMap<At, u8> {
    let mut at = BTreeMap::new();
    for (s, rows) in storeys.iter().enumerate() {
        for (z, row) in rows.iter().enumerate() {
            for (x, c) in row.bytes().enumerate().filter(|c| c.1 != b' ') {
                at.insert((x as i32, s as i32, z as i32), c);
            }
        }
    }
    at
}

impl Shape {
    pub fn of(storeys: &[&[&str]], open: &str, turns: usize) -> Shape {
        let at = drawn(storeys);
        let level = |c: u8| if c == b'a' { 64 } else { 0 };
        let mut cells: Vec<(At, Cell)> = Vec::new();
        for (&(x, s, z), &c) in &at {
            let cell = match c {
                b'.' | b'a' => Cell::Floor(level(c)),
                b'P' => Cell::Pillar,
                b'o' => Cell::Air,
                _ => {
                    let dir = match c {
                        b'>' => 0,
                        b'v' => 1,
                        b'<' => 2,
                        _ => 3,
                    };
                    let (dx, dz) = DIRS[dir];
                    let go = |sign: i32| {
                        let mut n = 1;
                        while at.get(&(x + dx * sign * n, s, z + dz * sign * n)) == Some(&c) {
                            n += 1;
                        }
                        (n, (x + dx * sign * n, z + dz * sign * n))
                    };
                    let ((before, foot), (after, head)) = (go(-1), go(1));
                    let from = at.get(&(foot.0, s, foot.1)).map_or(0, |c| level(*c));
                    let to = match at.get(&(head.0, s + 1, head.1)) {
                        Some(b'.') => STOREY,
                        _ => at.get(&(head.0, s, head.1)).map_or(0, |c| level(*c)),
                    };
                    let long = before + after - 1;
                    let up = |n: i32| from + (to - from) * n / long;
                    Cell::Ramp(dir, up(before - 1), up(before))
                }
            };
            cells.push(((x, s, z), cell));
        }
        let size = (
            storeys[0][0].len() as i32,
            storeys.len() as i32,
            storeys[0].len() as i32,
        );
        let mut shape = Shape {
            cells,
            size,
            open: ['e', 's', 'w', 'n'].map(|c| open.contains(c)),
        };
        for _ in 0..turns % 4 {
            shape.turn();
        }
        shape
    }

    /// A quarter turn: x to z.
    fn turn(&mut self) {
        self.open.rotate_right(1);
        let deep = self.size.2;
        for ((x, _, z), c) in &mut self.cells {
            (*x, *z) = (deep - 1 - *z, *x);
            if let Cell::Ramp(d, ..) = c {
                *d = (*d + 1) % 4;
            }
        }
        self.size = (self.size.2, self.size.1, self.size.0);
    }
}

// --------------------------------------------------------------- the arena

#[derive(Clone, Debug)]
pub struct Area {
    pub name: String,
    pub kind: Kind,
    /// Of [`LOOKS`], a row of its paints.
    pub paint: usize,
    /// Its open sides, as [`DIRS`]: no wall where they meet another area.
    pub open: [bool; 4],
}

/// Two areas joined between the cells at one side and those `dir` of them.
#[derive(Clone, Debug)]
pub struct Join {
    pub cells: Vec<At>,
    pub dir: usize,
    pub open: bool,
    pub areas: (usize, usize),
}

/// A portal: on the wall `dir` of these two cells, looking back at them.
#[derive(Clone, Copy, Debug)]
pub struct Gate {
    pub cells: [At; 2],
    pub dir: usize,
    pub area: usize,
}

#[derive(Clone, Debug, Default)]
pub struct Arena {
    pub cells: BTreeMap<At, (usize, Cell)>,
    pub areas: Vec<Area>,
    pub joins: Vec<Join>,
    pub gates: Vec<[Gate; 2]>,
    /// Cells of the ground plan each way.
    pub side: i32,
    pub even: bool,
    pub seed: i64,
    /// Blocks that are some area's.
    taken: BTreeSet<At>,
    /// Each area's own.
    own: Vec<Vec<At>>,
    /// Each area's openings, met or not (and whether the whole wall is
    /// gone there), so that one that is moved can be joined again.
    ways: Vec<BTreeMap<Way, bool>>,
    /// Which join is on a cell's side, both ways.
    joined: BTreeMap<(At, usize), usize>,
}

fn block_of((x, s, z): At) -> At {
    (x.div_euclid(QUARTERS), s, z.div_euclid(QUARTERS))
}

/// The two middle cells of a block's side.
fn mouth(b: At, dir: usize) -> [At; 2] {
    let (x, z) = (b.0 * QUARTERS, b.2 * QUARTERS);
    let far = QUARTERS - 1;
    match dir {
        0 => [(x + far, b.1, z + 1), (x + far, b.1, z + 2)],
        1 => [(x + 1, b.1, z + far), (x + 2, b.1, z + far)],
        2 => [(x, b.1, z + 1), (x, b.1, z + 2)],
        _ => [(x + 1, b.1, z), (x + 2, b.1, z)],
    }
}

fn step((x, s, z): At, dir: usize) -> At {
    (x + DIRS[dir].0, s, z + DIRS[dir].1)
}

impl Arena {
    /// Half a turn about the middle.
    fn image(&self, (x, s, z): At) -> At {
        (self.side - 1 - x, s, self.side - 1 - z)
    }

    fn within(&self, (x, s, z): At, floors: i32) -> bool {
        (0..self.side).contains(&x) && (0..self.side).contains(&z) && (0..floors).contains(&s)
    }

    /// Where one stands there; none: a pillar, or nothing to stand on.
    fn ground(&self, at: At) -> Option<i32> {
        match self.cells.get(&at)?.1 {
            Cell::Floor(h) => Some(at.1 * STOREY + h),
            _ => None,
        }
    }

    fn joined(&self, a: At, dir: usize) -> Option<&Join> {
        self.joined.get(&(a, dir)).map(|i| &self.joins[*i])
    }

    /// After areas or joins were taken away.
    fn index(&mut self) {
        self.taken = self.cells.keys().map(|c| block_of(*c)).collect();
        self.joined.clear();
        for i in 0..self.joins.len() {
            self.note(i);
        }
    }

    fn note(&mut self, i: usize) {
        let j = &self.joins[i];
        for a in &j.cells {
            self.joined.insert((*a, j.dir), i);
            self.joined.insert((step(*a, j.dir), (j.dir + 2) % 4), i);
        }
    }

    /// The cells one can walk to from `a` and back.
    pub fn beside(&self, a: At) -> Vec<At> {
        let mut out = Vec::new();
        let Some(&(area, cell)) = self.cells.get(&a) else {
            return out;
        };
        let edge = |at: At, dir: usize| match self.cells.get(&at).map(|c| c.1) {
            Some(Cell::Floor(h)) => Some(at.1 * STOREY + h),
            Some(Cell::Ramp(d, lo, _)) if d == dir => Some(at.1 * STOREY + lo),
            Some(Cell::Ramp(d, _, hi)) if d == (dir + 2) % 4 => Some(at.1 * STOREY + hi),
            _ => None,
        };
        if matches!(cell, Cell::Pillar | Cell::Air) {
            return out;
        }
        for dir in 0..4 {
            let Some(mine) = edge(a, (dir + 2) % 4) else {
                continue;
            };
            let flat = step(a, dir);
            for b in [
                flat,
                (flat.0, flat.1 + 1, flat.2),
                (flat.0, flat.1 - 1, flat.2),
            ] {
                let Some(to) = self.cells.get(&b) else {
                    continue;
                };
                if edge(b, dir) != Some(mine) {
                    continue;
                }
                if to.0 == area || (b.1 == a.1 && self.joined(a, dir).is_some()) {
                    out.push(b);
                }
            }
        }
        for pair in &self.gates {
            for (g, h) in [(&pair[0], &pair[1]), (&pair[1], &pair[0])] {
                if g.cells.contains(&a) {
                    out.extend(h.cells);
                }
            }
        }
        out
    }

    /// Steps from `from` to everywhere that can be walked to.
    pub fn walk(&self, from: &[At]) -> BTreeMap<At, i32> {
        let mut far: BTreeMap<At, i32> = from.iter().map(|a| (*a, 0)).collect();
        let mut next: VecDeque<At> = from.iter().copied().collect();
        while let Some(a) = next.pop_front() {
            let d = far[&a] + 1;
            for b in self.beside(a) {
                far.entry(b).or_insert_with(|| {
                    next.push_back(b);
                    d
                });
            }
        }
        far
    }

    fn links(&self, area: usize) -> usize {
        let gates = self
            .gates
            .iter()
            .flatten()
            .filter(|g| g.area == area)
            .count();
        gates
            + self
                .joins
                .iter()
                .filter(|j| j.areas.0 == area || j.areas.1 == area)
                .count()
    }

    /// Areas with one way in, which is the only way out.
    pub fn dead_ends(&self) -> usize {
        let all: BTreeSet<usize> = self.cells.values().map(|c| c.0).collect();
        all.into_iter().filter(|i| self.links(*i) < 2).count()
    }

    /// How many joins it is from `a` to every area.
    fn hops(&self, a: usize) -> Vec<usize> {
        let mut far = vec![usize::MAX; self.areas.len()];
        far[a] = 0;
        let mut next = VecDeque::from([a]);
        while let Some(i) = next.pop_front() {
            let joins = self.joins.iter().map(|j| j.areas);
            for (p, q) in joins.chain(self.gates.iter().map(|g| (g[0].area, g[1].area))) {
                for (p, q) in [(p, q), (q, p)] {
                    if p == i && far[q] == usize::MAX {
                        far[q] = far[i] + 1;
                        next.push_back(q);
                    }
                }
            }
        }
        far
    }

    /// Columns where two areas lie over each other.
    pub fn crossings(&self) -> usize {
        self.cells
            .iter()
            .filter(|((x, s, z), (a, _))| {
                self.cells.get(&(*x, s + 1, *z)).is_some_and(|b| b.0 != *a)
            })
            .count()
    }

    /// The most of it that lies on itself when it is turned or mirrored: 1
    /// is symmetrical.
    pub fn symmetry(&self) -> f64 {
        let ground: BTreeSet<At> = self.cells.keys().copied().collect();
        if ground.is_empty() {
            return 1.0;
        }
        let ends = |f: fn(&At) -> i32| {
            (
                ground.iter().map(f).min().unwrap_or(0),
                ground.iter().map(f).max().unwrap_or(0),
            )
        };
        let ((x0, x1), (z0, z1)) = (ends(|a| a.0), ends(|a| a.2));
        let turns: [fn(i32, i32, i32, i32) -> (i32, i32); 7] = [
            |x, z, w, _| (w - x, z),
            |x, z, _, d| (x, d - z),
            |x, z, w, d| (w - x, d - z),
            |x, z, _, _| (z, x),
            |x, z, w, _| (z, w - x),
            |x, z, _, d| (d - z, x),
            |x, z, w, d| (d - z, w - x),
        ];
        let same = |f: &fn(i32, i32, i32, i32) -> (i32, i32)| {
            let on = ground.iter().filter(|(x, s, z)| {
                let (p, q) = f(x - x0, z - z0, x1 - x0, z1 - z0);
                ground.contains(&(p + x0, *s, q + z0))
            });
            on.count() as f64 / ground.len() as f64
        };
        turns.iter().map(same).fold(0.0, f64::max)
    }

    // -------------------------------------------------------- putting areas

    /// Whole blocks are an area's: none of these may be another's.
    fn free(&self, cells: &[(At, Cell)], floors: i32) -> bool {
        cells
            .iter()
            .all(|(at, _)| self.within(*at, floors) && !self.taken.contains(&block_of(*at)))
    }

    fn put(&mut self, area: Area, cells: &[(At, Cell)]) -> usize {
        self.areas.push(area);
        let i = self.areas.len() - 1;
        let own: BTreeSet<At> = cells.iter().map(|c| block_of(c.0)).collect();
        self.taken.extend(&own);
        self.own.push(own.into_iter().collect());
        self.ways.push(BTreeMap::new());
        self.cells
            .extend(cells.iter().map(|(at, c)| (*at, (i, *c))));
        i
    }

    fn turned(&self, cells: &[(At, Cell)]) -> Vec<(At, Cell)> {
        let c = |c: &Cell| match c {
            Cell::Ramp(d, lo, hi) => Cell::Ramp((d + 2) % 4, *lo, *hi),
            c => *c,
        };
        cells
            .iter()
            .map(|(at, k)| (self.image(*at), c(k)))
            .collect()
    }

    /// Put an area there, and in an even map its image too, if both fit.
    fn put_all(&mut self, area: Area, cells: &[(At, Cell)], floors: i32) -> Option<usize> {
        if !self.free(cells, floors) {
            return None;
        }
        if self.even {
            let other = self.turned(cells);
            let mine: BTreeSet<At> = cells.iter().map(|c| block_of(c.0)).collect();
            if !self.free(&other, floors) || other.iter().any(|c| mine.contains(&block_of(c.0))) {
                return None;
            }
            let i = self.put(area.clone(), cells);
            let [a, b, c, d] = area.open;
            self.put(
                Area {
                    open: [c, d, a, b],
                    ..area
                },
                &other,
            );
            return Some(i);
        }
        Some(self.put(area, cells))
    }

    /// Of an even map: the area half a turn from this one.
    fn twin(&self, area: usize) -> usize {
        let at = self
            .cells
            .iter()
            .find(|c| c.1 .0 == area)
            .map(|c| self.image(*c.0));
        at.and_then(|at| self.cells.get(&at)).map_or(area, |c| c.0)
    }

    /// The ways out there could be: the two middle cells of a block's side,
    /// with a floor of the storey's own height.
    fn edges(&self, area: Option<usize>) -> Vec<([At; 2], usize)> {
        let flat = |at: At| {
            self.cells
                .get(&at)
                .filter(|c| c.1 == Cell::Floor(0))
                .map(|c| c.0)
        };
        let mut out = Vec::new();
        let all = 0..self.own.len();
        for b in area.map_or(all, |i| i..i + 1).flat_map(|i| &self.own[i]) {
            for dir in 0..4 {
                let pair = mouth(*b, dir);
                let Some(i) = flat(pair[0]).filter(|i| area.is_none_or(|k| k == *i)) else {
                    continue;
                };
                let out_of = |at: At| self.cells.get(&step(at, dir)).is_none_or(|c| c.0 != i);
                if flat(pair[1]) == Some(i) && out_of(pair[0]) && out_of(pair[1]) {
                    out.push((pair, dir));
                }
            }
        }
        out
    }

    /// Where an area meets another, with floors as high as each other.
    fn contacts(&self, area: usize) -> Vec<([At; 2], usize, usize)> {
        let flat = |at: At| {
            self.cells
                .get(&at)
                .filter(|c| c.1 == Cell::Floor(0))
                .map(|c| c.0)
        };
        let meets = |(pair, dir): ([At; 2], usize)| {
            let other = flat(step(pair[0], dir))?;
            (flat(step(pair[1], dir)) == Some(other)
                && !self.busy(pair[0], dir)
                && !self.busy(pair[1], dir))
            .then_some((pair, dir, other))
        };
        self.edges(Some(area))
            .into_iter()
            .filter_map(meets)
            .collect()
    }

    fn busy(&self, at: At, dir: usize) -> bool {
        let gate = |g: &Gate| g.dir == dir && g.cells.contains(&at);
        self.joined(at, dir).is_some() || self.gates.iter().flatten().any(gate)
    }

    /// Join two areas where they meet: a doorway, or all of the wall gone.
    fn join(&mut self, pair: [At; 2], dir: usize, areas: (usize, usize), open: bool) {
        let mut cells = pair.to_vec();
        if open {
            // As far as they meet, along and up.
            let meets = |at: At, c: Cell| {
                let is = |at: At, i| {
                    self.cells.get(&at).is_some_and(|k| {
                        k.0 == i && (k.1 == c || (k.1 == Cell::Pillar && c != Cell::Air))
                    })
                };
                is(at, areas.0) && is(step(at, dir), areas.1) && !self.busy(at, dir)
            };
            let along = 1 - dir % 2;
            for (from, way) in [(pair[0], along + 2), (pair[1], along)] {
                let mut at = step(from, way);
                while meets(at, Cell::Floor(0)) {
                    cells.push(at);
                    at = step(at, way);
                }
            }
            for (x, s, z) in cells.clone() {
                let mut up = (x, s + 1, z);
                while meets(up, Cell::Air) {
                    cells.push(up);
                    up.1 += 1;
                }
            }
        }
        let twin = self.even.then(|| {
            let other = cells.iter().map(|a| self.image(*a)).collect::<Vec<_>>();
            Join {
                cells: other,
                dir: (dir + 2) % 4,
                open,
                areas: (self.twin(areas.0), self.twin(areas.1)),
            }
        });
        self.joins.push(Join {
            cells,
            dir,
            open,
            areas,
        });
        self.note(self.joins.len() - 1);
        if let Some(t) = twin {
            if !t.cells.iter().any(|a| self.joined(*a, t.dir).is_some()) {
                self.joins.push(t);
                self.note(self.joins.len() - 1);
            }
        }
    }

    // ------------------------------------------------------------- passages

    /// A passage from a way out to the area `to`: corridors and ramps, over
    /// and under whatever is there. `turning`: what a bend costs.
    fn passage(
        &mut self,
        from: ([At; 2], usize),
        to: usize,
        floors: i32,
        turning: i32,
        wide: bool,
        paint: usize,
    ) -> Option<([At; 2], usize)> {
        let taken = &self.taken;
        let blocks = self.side / QUARTERS;
        let ok = |b: At| {
            (0..blocks).contains(&b.0)
                && (0..blocks).contains(&b.2)
                && (0..floors).contains(&b.1)
                && !taken.contains(&b)
        };
        let first = step(block_of(from.0[0]), from.1);
        if !ok(first) {
            return None;
        }
        // A block, and the way it was come into.
        type Place = (At, usize);
        let start: Place = (first, from.1);
        let mut cost = BTreeMap::from([(start, 0)]);
        // Whence, and whether by a ramp.
        let mut came: BTreeMap<Place, (Place, bool)> = BTreeMap::new();
        let mut open = BTreeSet::from([(0, start)]);
        let mut end = None;
        while let Some((d, here)) = open.pop_first() {
            if cost[&here] < d {
                continue;
            }
            let (at, face) = here;
            let goal = (0..4).find(|dir| {
                let there = |a: At| {
                    self.cells.get(&step(a, *dir)) == Some(&(to, Cell::Floor(0)))
                        && !self.busy(step(a, *dir), (dir + 2) % 4)
                };
                mouth(at, *dir).into_iter().all(there)
            });
            if let Some(dir) = goal {
                end = Some((here, dir));
                break;
            }
            if d > 40 {
                break;
            }
            for dir in (0..4).filter(|d| *d != (face + 2) % 4) {
                let bend = if dir == face { 0 } else { turning };
                let on = step(at, dir);
                let mut go = vec![(on, 2, false)];
                for up in [1, -1] {
                    let (over, land) = ((on.0, on.1 + up, on.2), step(on, dir));
                    if ok(on) && ok(over) {
                        go.push(((land.0, land.1 + up, land.2), 5, true));
                    }
                }
                for (to, c, ramp) in go {
                    let (next, d) = ((to, dir), d + c + bend);
                    if ok(to) && cost.get(&next).is_none_or(|old| d < *old) {
                        cost.insert(next, d);
                        came.insert(next, (here, ramp));
                        open.insert((d, next));
                    }
                }
            }
        }
        let (mut here, out) = end?;
        let mut arms: BTreeMap<At, [bool; 4]> = BTreeMap::new();
        let mut cells: BTreeMap<At, Cell> = BTreeMap::new();
        let mut used: BTreeSet<At> = BTreeSet::new();
        let mut leaves = out;
        let mut stairs = false;
        loop {
            let (b, face) = here;
            if !used.insert(b) {
                return None;
            }
            let a = arms.entry(b).or_default();
            (a[leaves], a[(face + 2) % 4]) = (true, true);
            let Some((before, ramp)) = came.get(&here) else {
                break;
            };
            if *ramp {
                stairs = true;
                let on = step(before.0, face);
                let up = b.1 > on.1;
                let low = if up { on } else { (on.0, b.1, on.2) };
                if !used.insert(low) || !used.insert((low.0, low.1 + 1, low.2)) {
                    return None;
                }
                let d = if up { face } else { (face + 2) % 4 };
                for i in 0..QUARTERS {
                    for j in if wide { 0..QUARTERS } else { 1..3 } {
                        let n = if d < 2 { i } else { QUARTERS - 1 - i };
                        let (x, z) = if d % 2 == 0 { (i, j) } else { (j, i) };
                        let (x, z) = (low.0 * QUARTERS + x, low.2 * QUARTERS + z);
                        let lo = n * STOREY / RUN;
                        cells.insert((x, low.1, z), Cell::Ramp(d, lo, lo + STOREY / RUN));
                        cells.insert((x, low.1 + 1, z), Cell::Air);
                    }
                }
            }
            (here, leaves) = (*before, face);
        }
        for (b, a) in arms {
            for i in 0..QUARTERS {
                for j in 0..QUARTERS {
                    let (x, z) = ((1..3).contains(&i), (1..3).contains(&j));
                    let arm = (z && ((i == 0 && a[2]) || (i == 3 && a[0])))
                        || (x && ((j == 0 && a[3]) || (j == 3 && a[1])));
                    if wide || (x && z) || arm {
                        cells.insert(
                            (b.0 * QUARTERS + i, b.1, b.2 * QUARTERS + j),
                            Cell::Floor(0),
                        );
                    }
                }
            }
        }
        let cells: Vec<(At, Cell)> = cells.into_iter().collect();
        let (name, kind) = if stairs {
            ("Ramp", Kind::Stairs)
        } else {
            ("Corridor", Kind::Corridor)
        };
        let last = mouth(end?.0 .0, out);
        self.put_all(
            Area {
                name: name.into(),
                kind,
                paint,
                open: [false; 4],
            },
            &cells,
            floors,
        )?;
        Some((last, out))
    }
}

// -------------------------------------------------------------- the rolling

/// An arena for these settings: the best of many tries. The same settings
/// and seed always give the same one.
pub fn roll(p: &Params, seed: i64) -> Arena {
    const TRIES: i128 = 56;
    let hands = std::thread::available_parallelism()
        .map_or(4, |n| n.get())
        .clamp(1, 8) as i128;
    let try_one = |i: i128| {
        let a = attempt(p, &mut PyRandom::new(i128::from(seed) * 1000 + i))?;
        Some((score(p, &a), i, a))
    };
    // (Of equals the first, whoever made it.)
    let better = |a: (f64, i128, Arena), b: (f64, i128, Arena)| {
        if (b.0, -b.1) > (a.0, -a.1) {
            b
        } else {
            a
        }
    };
    let best = std::thread::scope(|s| {
        let all: Vec<_> = (0..hands)
            .map(|h| {
                s.spawn(move || {
                    (h..TRIES)
                        .step_by(hands as usize)
                        .filter_map(try_one)
                        .reduce(better)
                })
            })
            .collect();
        all.into_iter()
            .filter_map(|h| h.join().ok()?)
            .reduce(better)
    });
    // (A hall alone always fits.)
    let mut a = best.map(|b| b.2).unwrap_or_else(|| plain(p));
    a.seed = seed;
    a.sections().into_iter().for_each(|i| a.learn(i));
    a
}

fn side(p: &Params) -> i32 {
    // (Two teams' halves need room round the middle.)
    let more = if p.mode == Mode::CaptureTheFlag { 2 } else { 0 };
    (SIZES[p.size.min(SIZES.len() - 1)].1 + more) * QUARTERS
}

fn plain(p: &Params) -> Arena {
    let mut a = Arena {
        side: side(p),
        even: false,
        ..Default::default()
    };
    let t = &PREFABS[1];
    let cells = moved(
        &Shape::of(t.variants[0].1, t.variants[0].2, 0),
        (QUARTERS, 0, QUARTERS),
    );
    a.put(
        Area {
            name: t.name.into(),
            kind: t.kind,
            paint: 0,
            open: [false; 4],
        },
        &cells,
    );
    a
}

fn moved(shape: &Shape, by: At) -> Vec<(At, Cell)> {
    shape
        .cells
        .iter()
        .map(|((x, s, z), c)| ((x + by.0, s + by.1, z + by.2), *c))
        .collect()
}

fn weighed<'a, T>(rng: &mut PyRandom, of: &'a [(f64, T)]) -> &'a T {
    let mut at = rng.random() * of.iter().map(|w| w.0).sum::<f64>();
    for (w, t) in of {
        at -= w;
        if at < 0.0 {
            return t;
        }
    }
    &of[of.len() - 1].1
}

fn attempt(p: &Params, rng: &mut PyRandom) -> Option<Arena> {
    let floors = p.floors.clamp(1, 4) as i32;
    let tight = p.tight.clamp(0, 100) as f64 / 100.0;
    let even = p.mode == Mode::CaptureTheFlag;
    let side = side(p);
    let mut a = Arena {
        side,
        even,
        ..Default::default()
    };
    let paint = |rng: &mut PyRandom| rng.randbelow(8) as usize;

    // The heart of it.
    if even {
        let tall = floors > 1 && rng.random() < 0.8;
        let shape = Shape::of(EVEN[usize::from(!tall)], "", 0);
        let (w, _, d) = shape.size;
        let cells = moved(&shape, ((side - w) / 2, 0, (side - d) / 2));
        a.put(
            Area {
                name: "Atrium".into(),
                kind: Kind::Atrium,
                paint: paint(rng),
                open: [false; 4],
            },
            &cells,
        );
    } else {
        let t = &PREFABS[usize::from(floors == 1)];
        // A small, tight map has a small heart.
        let v = rng.randbelow(t.variants.len() as u64) as usize;
        let shape = Shape::of(t.variants[v].1, t.variants[v].2, rng.randbelow(4) as usize);
        let (w, _, d) = shape.size;
        // Never in the middle.
        let off = |rng: &mut PyRandom, w: i32| {
            let room = side - w;
            // (Of places there are, one off the middle.)
            let of: Vec<i32> = (0..=room / QUARTERS)
                .map(|b| b * QUARTERS)
                .filter(|b| 2 * b != room)
                .collect();
            if of.is_empty() {
                0
            } else {
                *rng.choice(&of)
            }
        };
        let at = (
            off(rng, w),
            rng.randbelow((floors - 1).max(1) as u64) as i32,
            off(rng, d),
        );
        a.put(
            Area {
                name: t.variants[v].0.into(),
                kind: Kind::Atrium,
                paint: paint(rng),
                open: shape.open,
            },
            &moved(&shape, at),
        );
    }

    // The places round it, nobody's twice in the same way.
    let ground = f64::from(side * side) * (1.0 + 0.4 * f64::from(floors - 1));
    let wanted = ground * (0.40 - 0.16 * tight);
    let mut had: BTreeSet<(usize, usize)> = BTreeSet::new();
    let kinds = [
        (2.2 * (1.0 - tight) + 0.15, 1usize),
        (0.2 + 0.4 * tight, 2),
        (0.7, 3),
        (0.9 * (1.0 - tight) + 0.1, 4),
        (0.2 + 0.7 * tight, 5),
        (0.15 + 0.35 * tight, 6),
        (0.1 + 0.9 * tight, 7),
    ];
    let mut edges = Vec::new();
    let filled = |a: &Arena| a.cells.values().filter(|c| c.1 != Cell::Air).count() as f64;
    for _ in 0..160 {
        if filled(&a) > wanted {
            break;
        }
        let k = *weighed(rng, &kinds);
        let t = &PREFABS[k];
        let v = rng.randbelow(t.variants.len() as u64) as usize;
        if had.contains(&(k, v)) && rng.random() < 0.7 {
            continue;
        }
        let shape = Shape::of(t.variants[v].1, t.variants[v].2, rng.randbelow(4) as usize);
        let area = Area {
            name: format!("{} {}", t.name, t.variants[v].0.to_lowercase()),
            kind: t.kind,
            paint: paint(rng),
            open: shape.open,
        };
        // Against what is there, or, the tighter the oftener, off on its own
        // for passages to lead to.
        if rng.random() < 0.75 - 0.45 * tight {
            if edges.is_empty() {
                edges = a.edges(None);
            }
            let (pair, dir) = *rng.choice(&edges);
            let mut lone = Arena {
                side: 99,
                ..Default::default()
            };
            lone.put(area.clone(), &shape.cells);
            let mine: Vec<_> = lone
                .edges(None)
                .into_iter()
                .filter(|e| e.1 == (dir + 2) % 4)
                .collect();
            let shut = shape.open.contains(&true) && !shape.open[(dir + 2) % 4];
            if mine.is_empty() || (shut && rng.random() < 0.8) {
                continue;
            }
            // By an open side, if it has one there.
            let (q, _) = *rng.choice(&mine);
            let to = step(pair[0], dir);
            let cells = moved(&shape, (to.0 - q[0].0, to.1 - q[0].1, to.2 - q[0].2));
            let host = a.cells[&pair[0]].0;
            if let Some(i) = a.put_all(area, &cells, floors) {
                had.insert((k, v));
                edges.clear();
                let open = opens(p, rng, &a, (host, i), dir);
                a.join(pair, dir, (host, i), open);
            }
        } else {
            let (w, h, d) = shape.size;
            if w > side || d > side || h > floors {
                continue;
            }
            let any = |rng: &mut PyRandom, n: i32| rng.randbelow((n + 1) as u64) as i32;
            let at = (
                any(rng, (side - w) / QUARTERS) * QUARTERS,
                any(rng, floors - h),
                any(rng, (side - d) / QUARTERS) * QUARTERS,
            );
            // Room to walk up to it.
            let cells = moved(&shape, at);
            let near = cells
                .iter()
                .any(|(c, _)| (0..4).any(|d| a.cells.contains_key(&step(*c, d))));
            if !near && a.put_all(area, &cells, floors).is_some() {
                edges.clear();
                had.insert((k, v));
            }
        }
    }

    // Two ways out of everywhere: where two areas meet, by a passage, or by
    // portals.
    let turning = if tight > 0.5 { 0 } else { 1 };
    let mut order: Vec<usize> = (0..a.areas.len()).collect();
    rng.shuffle(&mut order);
    for round in 0..3 {
        for &i in &order {
            if a.links(i) > round.min(1) {
                continue;
            }
            // Where it meets one that is a long way round.
            let far = a.hops(i);
            let mut meets = a.contacts(i);
            meets.retain(|c| far[c.2] > 2);
            if !meets.is_empty() {
                let (pair, dir, y) = *rng.choice(&meets);
                let open = opens(p, rng, &a, (i, y), dir);
                a.join(pair, dir, (i, y), open);
                continue;
            }
            for _ in 0..10 {
                let mut to: Vec<usize> = (0..a.areas.len())
                    .filter(|j| *j != i && far[*j] > 1)
                    .collect();
                if to.is_empty() {
                    break;
                }
                // The tighter, the longer round.
                to.sort_by_key(|j| std::cmp::Reverse(far[*j]));
                let to = to[(rng.random() * rng.random() * to.len() as f64) as usize];
                let edges: Vec<_> = a
                    .edges(Some(i))
                    .into_iter()
                    .filter(|e| !a.busy(e.0[0], e.1) && !a.busy(e.0[1], e.1))
                    .collect();
                if edges.is_empty() {
                    break;
                }
                let from = *rng.choice(&edges);
                let before = a.areas.len();
                let (paint, wide) = (paint(rng), rng.random() > 0.35 + 0.65 * tight);
                if let Some((pair, dir)) = a.passage(from, to, floors, turning, wide, paint) {
                    a.join(from.0, from.1, (i, before), p.joins != Joins::Doorways);
                    let open = opens(p, rng, &a, (before, to), dir);
                    a.join(pair, dir, (before, to), open);
                    break;
                }
            }
        }
    }

    // Round again where areas meet and it is a long way otherwise.
    for x in order {
        let mut meets = a.contacts(x);
        rng.shuffle(&mut meets);
        for (pair, dir, y) in meets {
            let far = a.hops(x)[y];
            if far > 3 && far != usize::MAX && !a.busy(pair[0], dir) && !a.busy(pair[1], dir) {
                let open = opens(p, rng, &a, (x, y), dir);
                a.join(pair, dir, (x, y), open);
            }
        }
    }
    gates(p, &mut a, rng);

    // What nothing leads to is not there.
    let start = a.edges(Some(0)).first()?.0[0];
    let reached = a.walk(&[start]);
    let kept: BTreeSet<usize> = reached.keys().map(|at| a.cells[at].0).collect();
    a.cells.retain(|_, c| kept.contains(&c.0));
    a.joins
        .retain(|j| kept.contains(&j.areas.0) && kept.contains(&j.areas.1));
    a.gates.retain(|g| g.iter().all(|g| kept.contains(&g.area)));
    a.index();
    let standing = a
        .cells
        .iter()
        .filter(|c| matches!(c.1 .1, Cell::Floor(_) | Cell::Ramp(..)));
    standing
        .clone()
        .all(|c| reached.contains_key(c.0))
        .then_some(())?;
    Some(a)
}

/// Whether the wall between two areas goes altogether.
fn opens(p: &Params, rng: &mut PyRandom, a: &Arena, (x, y): (usize, usize), dir: usize) -> bool {
    if a.areas[x].open[dir] || a.areas[y].open[(dir + 2) % 4] {
        return true;
    }
    match p.joins {
        Joins::Doorways => false,
        Joins::Open => true,
        Joins::Both => {
            let way = |i: usize| matches!(a.areas[i].kind, Kind::Corridor | Kind::Stairs);
            rng.random() < if way(x) || way(y) { 0.9 } else { 0.75 }
        }
    }
}

/// Portals: first out of the dead ends, then between places a long walk
/// apart. Each on a wall that has nothing behind it.
fn gates(p: &Params, a: &mut Arena, rng: &mut PyRandom) {
    let wall = |a: &Arena, i: usize| -> Vec<Gate> {
        let e = a.edges(Some(i)).into_iter();
        let bare = e.filter(|(q, d)| {
            q.iter()
                .all(|c| !a.cells.contains_key(&step(*c, *d)) && !a.busy(*c, *d))
        });
        bare.map(|(cells, dir)| Gate {
            cells,
            dir,
            area: i,
        })
        .collect()
    };
    let mut left = p.portals.clamp(0, 3);
    while left > 0 {
        left -= 1;
        let ends: Vec<usize> = (1..a.areas.len())
            .filter(|i| a.links(*i) == 1 && !wall(a, *i).is_empty())
            .collect();
        let some: Vec<usize> = (1..a.areas.len())
            .filter(|i| {
                a.links(*i) > 0 && a.areas[*i].kind != Kind::Atrium && !wall(a, *i).is_empty()
            })
            .collect();
        if some.is_empty() {
            return;
        }
        let x = *rng.choice(if ends.is_empty() { &some } else { &ends });
        let y = if a.even {
            a.twin(x)
        } else {
            let far = a.hops(x);
            let of = if ends.len() > 1 { &ends } else { &some };
            let Some(y) = of
                .iter()
                .copied()
                .filter(|y| far[*y] != usize::MAX && far[*y] > 2)
                .max_by_key(|y| far[*y])
            else {
                continue;
            };
            y
        };
        if x == y || a.gates.iter().flatten().any(|g| g.area == x || g.area == y) {
            continue;
        }
        let g = *rng.choice(&wall(a, x));
        let h = if a.even {
            Gate {
                cells: g.cells.map(|c| a.image(c)),
                dir: (g.dir + 2) % 4,
                area: y,
            }
        } else {
            *rng.choice(&wall(a, y))
        };
        a.gates.push([g, h]);
    }
}

fn score(p: &Params, a: &Arena) -> f64 {
    let n = a.areas.len();
    let kept: BTreeSet<usize> = a.cells.values().map(|c| c.0).collect();
    let ends = a.dead_ends() as f64;
    let floors = a.cells.keys().map(|c| c.1).collect::<BTreeSet<_>>().len() as f64;
    let walked = a
        .cells
        .values()
        .filter(|c| matches!(c.1, Cell::Floor(_) | Cell::Ramp(..)))
        .count() as f64;
    let whole = f64::from(a.side * a.side);
    let round = (a.joins.len() + a.gates.len()) as f64 - kept.len() as f64 + 1.0;
    let halls = kept
        .iter()
        .filter(|i| matches!(a.areas[**i].kind, Kind::Atrium | Kind::Hall | Kind::Vault))
        .count() as f64;
    let mut s = 30.0 * (walked / whole).min(0.6) + 2.0 * round.min(8.0)
        - 9.0 * ends
        - 0.5 * (n - kept.len()) as f64;
    // A few places at the very least.
    s -= 14.0 * (5.0 - kept.len() as f64).max(0.0);
    s += 4.0 * (floors - p.floors as f64) + 12.0 * (a.crossings() as f64 / whole).min(0.35);
    s += (1.0 - 0.6 * p.tight as f64 / 100.0) * halls.min(8.0);
    if !a.even {
        s -= 60.0 * (a.symmetry() - 0.72).max(0.0);
    }
    s
}

// ------------------------------------------------------------- the building

/// How the areas are painted: floor, wall, ceiling and light, for rooms and
/// for the ways between them.
pub struct Look {
    pub name: &'static str,
    rooms: &'static [Paint],
    ways: &'static [Paint],
}

type Paint = (&'static str, &'static str, &'static str, [i64; 3]);

const WARM: [i64; 3] = [255, 236, 205];
const COOL: [i64; 3] = [232, 242, 255];

pub const LOOKS: [Look; 3] = [
    Look {
        name: "Blockout",
        rooms: &[("Dev/256.jpg", "Dev/128.jpg", "Dev/512.jpg", [255, 250, 240])],
        ways: &[("Dev/512.jpg", "Dev/128.jpg", "Dev/512.jpg", [255, 226, 190])],
    },
    Look {
        name: "1970s office",
        rooms: &[
            (
                "1970s/carpet_mustard.png",
                "1970s/plaster_cream.png",
                "1970s/ceiling_linear.png",
                WARM,
            ),
            (
                "1970s/terrazzo_polished.png",
                "1970s/hessian_wall.png",
                "1970s/soffit_dark.png",
                WARM,
            ),
            (
                "1970s/carpet_orange.png",
                "1970s/walnut_panel.png",
                "1970s/ceiling_perforated.png",
                WARM,
            ),
            (
                "1970s/carpet_avocado.png",
                "1970s/plaster_cream.png",
                "1970s/ceiling_suspended.png",
                WARM,
            ),
            (
                "1970s/carpet_maroon.png",
                "1970s/wallpaper_ovals.png",
                "1970s/ceiling_suspended.png",
                WARM,
            ),
            (
                "1970s/carpet_rust.png",
                "1970s/cork_tiles.png",
                "1970s/ceiling_suspended.png",
                WARM,
            ),
            (
                "1970s/vinyl_tiles.png",
                "1970s/plaster_cream.png",
                "1970s/ceiling_linear.png",
                COOL,
            ),
        ],
        ways: &[
            (
                "1970s/lino_greygreen.png",
                "1970s/plaster_sage.png",
                "1970s/ceiling_suspended.png",
                COOL,
            ),
            (
                "1970s/vinyl_tiles.png",
                "1970s/paint_orange.png",
                "1970s/ceiling_suspended.png",
                WARM,
            ),
            (
                "1970s/carpet_orange.png",
                "1970s/hessian_wall.png",
                "1970s/ceiling_perforated.png",
                WARM,
            ),
            (
                "1970s/quarry_tiles.png",
                "1970s/paint_teal.png",
                "1970s/concrete_board.png",
                COOL,
            ),
        ],
    },
    Look {
        name: "Basement",
        rooms: &[
            (
                "1970s/concrete_board.png",
                "1970s/concrete_board.png",
                "1970s/soffit_dark.png",
                COOL,
            ),
            (
                "1970s/quarry_tiles.png",
                "1970s/paint_teal.png",
                "1970s/concrete_board.png",
                COOL,
            ),
            (
                "1970s/concrete_board.png",
                "1970s/brick_brown.png",
                "1970s/concrete_board.png",
                WARM,
            ),
        ],
        ways: &[
            (
                "1970s/quarry_tiles.png",
                "1970s/paint_orange.png",
                "1970s/concrete_board.png",
                WARM,
            ),
            (
                "1970s/concrete_board.png",
                "1970s/paint_grey_dark.png",
                "1970s/concrete_board.png",
                [255, 190, 130],
            ),
        ],
    },
];

const NODRAW: &str = "tools/nodraw.jpg";

fn paint(look: usize, a: &Area) -> Paint {
    let l = &LOOKS[look.min(LOOKS.len() - 1)];
    let of = if matches!(a.kind, Kind::Corridor | Kind::Stairs) {
        l.ways
    } else {
        l.rooms
    };
    of[a.paint % of.len()]
}

fn nums<const N: usize>(v: [f64; N]) -> Value {
    list(v.map(Value::from))
}

/// Rectangles that together are exactly these cells, each of one kind: as
/// few as growing them one way or the other gives.
fn melt<K: Clone + PartialEq>(cells: &BTreeMap<(i32, i32), K>) -> Vec<([i32; 4], K)> {
    let go = |first: usize| {
        let mut left = cells.clone();
        let mut out = Vec::new();
        while let Some((&(x, y), k)) = left.iter().next() {
            let k = k.clone();
            let (mut w, mut h) = (1, 1);
            for way in [first, 1 - first] {
                loop {
                    let more = if way == 0 {
                        (0..h).all(|j| left.get(&(x + w, y + j)) == Some(&k))
                    } else {
                        (0..w).all(|i| left.get(&(x + i, y + h)) == Some(&k))
                    };
                    if !more {
                        break;
                    }
                    if way == 0 {
                        w += 1;
                    } else {
                        h += 1;
                    }
                }
            }
            for i in 0..w {
                for j in 0..h {
                    left.remove(&(x + i, y + j));
                }
            }
            out.push(([x, y, x + w, y + h], k));
        }
        out
    };
    let (a, b) = (go(0), go(1));
    if b.len() < a.len() {
        b
    } else {
        a
    }
}

/// A box between two corners; its faces are north (+z), south, east (+x),
/// west, top and down.
fn block(name: &str, lo: [i32; 3], hi: [i32; 3], faces: [&str; 6]) -> Value {
    let pos = [0, 1, 2].map(|i| f64::from(lo[i] + hi[i]) / 2.0);
    let size = [0, 1, 2].map(|i| f64::from(hi[i] - lo[i]));
    let names = ["north", "south", "east", "west", "top", "down"];
    let mut i = 0;
    let textures = object(names.map(|n| {
        i += 1;
        (n, Value::from(faces[i - 1]))
    }));
    object([
        ("name", name.into()),
        ("pos", nums(pos)),
        ("size", nums(size)),
        ("operation", "add".into()),
        ("textures", textures),
        ("lock", true.into()),
        ("id", format!("{name} {lo:?} {hi:?}").into()),
    ])
}

/// A solid of planes within a box: (normal, distance from its middle,
/// texture).
fn solid(name: &str, lo: [i32; 3], hi: [i32; 3], planes: &[([f64; 3], f64, &str)]) -> Value {
    let planes = planes.iter().map(|(n, d, t)| {
        object([
            ("n", nums(*n)),
            ("d", (*d).into()),
            ("texture", (*t).into()),
        ])
    });
    let pos = [0, 1, 2].map(|i| f64::from(lo[i] + hi[i]) / 2.0);
    let size = [0, 1, 2].map(|i| f64::from(hi[i] - lo[i]));
    object([
        ("name", name.into()),
        ("pos", nums(pos)),
        ("size", nums(size)),
        ("operation", "add".into()),
        ("geometry", object([("planes", list(planes))])),
        ("lock", true.into()),
        ("id", format!("{name} {lo:?} {hi:?}").into()),
    ])
}

impl Arena {
    /// The height of the ceiling over a cell, through the air above it.
    fn ceiling(&self, (x, s, z): At) -> i32 {
        let mut t = s + 1;
        while self.cells.get(&(x, t, z)).is_some_and(|c| c.1 == Cell::Air) {
            t += 1;
        }
        t * STOREY - THICK
    }

    /// Whether a wall stands on this side of the cell, whole.
    pub fn walled(&self, at: At, dir: usize) -> bool {
        let Some(c) = self.cells.get(&at) else {
            return false;
        };
        self.cells.get(&step(at, dir)).is_none_or(|n| n.0 != c.0) && !self.busy(at, dir)
    }

    /// Its brushes: as few as there can be.
    pub fn brushes(&self, look: usize) -> Vec<Value> {
        let mut out = Vec::new();
        let paints: Vec<Paint> = self.areas.iter().map(|a| paint(look, a)).collect();
        // Walls: on every plane between cells, whole where two areas (or an
        // area and nothing) meet, but for the openings.
        type Side = (Option<&'static str>, Option<&'static str>);
        let mut planes: BTreeMap<(usize, i32), BTreeMap<(i32, i32), Side>> = BTreeMap::new();
        // Along: three pieces a cell (a doorway's jamb is a piece); up: two
        // pieces a storey (to the doorway's top, and over it).
        for (&at, &(area, _)) in &self.cells {
            for dir in 0..4 {
                let on = step(at, dir);
                let other = self.cells.get(&on).map(|c| c.0);
                if other == Some(area) || (dir > 1 && other.is_some()) {
                    continue;
                }
                let join = self.joined(at, dir);
                if join.is_some_and(|j| j.open) {
                    continue;
                }
                let (mine, theirs) = (Some(paints[area].1), other.map(|o| paints[o].1));
                let side = if dir < 2 {
                    (mine, theirs)
                } else {
                    (theirs, mine)
                };
                let axis = dir % 2;
                let (plane, along) = if axis == 0 {
                    (at.0.max(on.0), at.2)
                } else {
                    (at.2.max(on.2), at.0)
                };
                let wall = planes.entry((axis, plane)).or_default();
                for piece in 0..3 {
                    for up in 0..2 {
                        // The doorway's first cell has its jamb first, its
                        // second one last.
                        let hole = join.is_some_and(|j| {
                            let along_of = |a: &At| if axis == 0 { a.2 } else { a.0 };
                            let first = j.cells.iter().map(along_of).min() == Some(along);
                            up == 0 && if first { piece > 0 } else { piece < 2 }
                        });
                        if !hole {
                            wall.insert((along * 3 + piece, at.1 * 2 + up), side);
                        }
                    }
                }
            }
        }
        let jamb = (2 * CELL - DOOR.0) / 2;
        let along =
            |k: i32| k.div_euclid(3) * CELL + [0, jamb, CELL - jamb][k.rem_euclid(3) as usize];
        let high = |k: i32| k.div_euclid(2) * STOREY - THICK + (k.rem_euclid(2)) * (DOOR.1 + THICK);
        let at_node = |axis: usize, plane: i32, k: i32, y: (i32, i32)| -> Option<Side> {
            let wall = planes.get(&(axis, plane))?;
            (y.0..y.1).find_map(|y| wall.get(&(k, y)).copied())
        };
        for (&(axis, plane), wall) in &planes {
            for ([a0, y0, a1, y1], (low, over)) in melt(wall) {
                let p = plane * CELL;
                let (mut lo, mut hi) = (along(a0), along(a1));
                let (low, over) = (low.unwrap_or(NODRAW), over.unwrap_or(NODRAW));
                // The jambs of a doorway are seen; an end against a wall is
                // in it. The walls along x fill the corners.
                let own = if low == NODRAW { over } else { low };
                let (mut start, mut end) = (own, own);
                if a0 % 3 == 0 || a1 % 3 == 0 {
                    for (k, first) in [(a0, true), (a1, false)] {
                        if k.rem_euclid(3) != 0
                            || wall.get(&(if first { k - 1 } else { k }, y0)).is_some()
                        {
                            continue;
                        }
                        let node = k.div_euclid(3);
                        let y = (y0, y1);
                        let one = at_node(1 - axis, node, plane * 3 - 1, y);
                        let two = at_node(1 - axis, node, plane * 3, y);
                        let face = if first { &mut start } else { &mut end };
                        match (one, two) {
                            (Some(_), Some(_)) => *face = NODRAW,
                            (Some(s), None) | (None, Some(s)) if axis == 1 => {
                                *face = if first { s.0 } else { s.1 }.unwrap_or(NODRAW);
                                *(if first { &mut lo } else { &mut hi }) +=
                                    if first { -THICK / 2 } else { THICK / 2 };
                            }
                            (None, None) => {}
                            _ => *face = NODRAW,
                        }
                    }
                }
                let (y0, y1) = (high(y0), high(y1));
                let t = THICK / 2;
                // Over a doorway its underside is seen.
                let under = if (y0 + THICK).rem_euclid(STOREY) != 0 {
                    own
                } else {
                    NODRAW
                };
                out.push(if axis == 0 {
                    block(
                        "Wall",
                        [p - t, y0, lo],
                        [p + t, y1, hi],
                        [end, start, over, low, NODRAW, under],
                    )
                } else {
                    block(
                        "Wall",
                        [lo, y0, p - t],
                        [hi, y1, p + t],
                        [over, low, end, start, NODRAW, under],
                    )
                });
            }
        }

        // Floors and ceilings.
        type Slab = (i32, &'static str, &'static str);
        let mut slabs: BTreeMap<i32, BTreeMap<(i32, i32), Slab>> = BTreeMap::new();
        for (&(x, s, z), &(area, cell)) in &self.cells {
            let below = self
                .cells
                .get(&(x, s - 1, z))
                .map_or(NODRAW, |c| paints[c.0].2);
            let floor = paints[area].0;
            let slab = match cell {
                Cell::Air => None,
                Cell::Floor(h) => Some((h, floor, below)),
                Cell::Pillar => Some((0, floor, below)),
                Cell::Ramp(..) => Some((0, NODRAW, below)),
            };
            if let Some(slab) = slab {
                slabs.entry(s).or_default().insert((x, z), slab);
            }
            if !self.cells.contains_key(&(x, s + 1, z)) {
                slabs
                    .entry(s + 1)
                    .or_default()
                    .insert((x, z), (0, NODRAW, paints[area].2));
            }
        }
        for (s, cells) in &slabs {
            for ([x0, z0, x1, z1], (h, top, down)) in melt(cells) {
                // A side is seen where there is air or a lower floor.
                let side = |cells: Vec<(i32, i32)>| {
                    let open = cells.into_iter().any(|(x, z)| {
                        match self.cells.get(&(x, *s, z)).map(|c| c.1) {
                            Some(Cell::Air) => true,
                            Some(Cell::Floor(l)) => l < h,
                            Some(Cell::Pillar | Cell::Ramp(..)) => h > 0,
                            None => false,
                        }
                    });
                    if open && top != NODRAW {
                        top
                    } else {
                        NODRAW
                    }
                };
                let faces = [
                    side((x0..x1).map(|x| (x, z1)).collect()),
                    side((x0..x1).map(|x| (x, z0 - 1)).collect()),
                    side((z0..z1).map(|z| (x1, z)).collect()),
                    side((z0..z1).map(|z| (x0 - 1, z)).collect()),
                    top,
                    down,
                ];
                let y = s * STOREY;
                let name = if top == NODRAW && down != NODRAW {
                    "Ceiling"
                } else {
                    "Floor"
                };
                out.push(block(
                    name,
                    [x0 * CELL, y - THICK, z0 * CELL],
                    [x1 * CELL, y + h, z1 * CELL],
                    faces,
                ));
            }
        }

        // Ramps: whole runs of them, as wide as they are.
        let mut runs: BTreeMap<(i32, usize, i32, i32, i32, i32, &str, &str), BTreeSet<i32>> =
            BTreeMap::new();
        for (&at, &(area, cell)) in &self.cells {
            let Cell::Ramp(d, lo, _) = cell else { continue };
            let on = |at: At, sign: i32| {
                let q = (at.0 + DIRS[d].0 * sign, at.1, at.2 + DIRS[d].1 * sign);
                match self.cells.get(&q) {
                    Some(&(_, Cell::Ramp(e, lo, hi))) if e == d => Some((q, lo, hi)),
                    _ => None,
                }
            };
            if on(at, -1).is_some_and(|b| b.2 == lo) {
                continue;
            }
            let Cell::Ramp(_, _, mut hi) = cell else {
                continue;
            };
            let (mut q, mut long) = (at, 1);
            while let Some((n, l, h)) = on(q, 1) {
                if l != hi {
                    break;
                }
                (q, hi, long) = (n, h, long + 1);
            }
            let (from, across) = if d % 2 == 0 {
                (at.0, at.2)
            } else {
                (at.2, at.0)
            };
            runs.entry((at.1, d, from, long, lo, hi, paints[area].0, paints[area].1))
                .or_default()
                .insert(across);
        }
        for ((s, d, from, long, lo, hi, top, side), across) in runs {
            let rows: BTreeMap<(i32, i32), ()> = across.into_iter().map(|a| ((a, 0), ())).collect();
            for ([a, _, b, _], ()) in melt(&rows) {
                let (near, far) = if d < 2 {
                    (from, from + long)
                } else {
                    (from - long + 1, from + 1)
                };
                let (y0, y1) = (s * STOREY, s * STOREY + hi);
                let (p, q) = if d % 2 == 0 {
                    ([near * CELL, y0, a * CELL], [far * CELL, y1, b * CELL])
                } else {
                    ([a * CELL, y0, near * CELL], [b * CELL, y1, far * CELL])
                };
                let half = [0, 1, 2].map(|i| f64::from(q[i] - p[i]) / 2.0);
                let (run, rise) = (f64::from(long * CELL), f64::from(hi - lo));
                let len = (run * run + rise * rise).sqrt();
                let way = if d < 2 { 1.0 } else { -1.0 };
                let axis = if d % 2 == 0 { 0 } else { 2 };
                let mut up = [0.0, run / len, 0.0];
                up[axis] = -way * rise / len;
                // Through its foot, at the bottom.
                let foot = -way * half[axis];
                let dist = up[axis] * foot + up[1] * (f64::from(lo) - half[1]);
                let mut planes = vec![(up, dist, top)];
                for i in 0..3 {
                    for sign in [-1.0, 1.0] {
                        let mut n = [0.0; 3];
                        n[i] = sign;
                        // The slope is its top and, from nothing, its foot.
                        if (i == 1 && sign > 0.0) || (i == axis && sign == -way && lo == 0) {
                            continue;
                        }
                        planes.push((n, half[i], if i == 1 { NODRAW } else { side }));
                    }
                }
                out.push(solid("Ramp", p, q, &planes));
            }
        }

        for (&at, &(area, cell)) in &self.cells {
            let room = matches!(
                self.areas[area].kind,
                Kind::Atrium | Kind::Hall | Kind::Vault
            );
            let (x, y, z) = (at.0 * CELL, at.1 * STOREY, at.2 * CELL);
            let wall = paints[area].1;
            let top = self.ceiling(at);
            if cell == Cell::Pillar {
                let (lo, hi) = (CELL / 2 - 32, CELL / 2 + 32);
                let faces = [wall, wall, wall, wall, NODRAW, NODRAW];
                out.push(block(
                    "Pillar",
                    [x + lo, y, z + lo],
                    [x + hi, top, z + hi],
                    faces,
                ));
            }
            // Corners are cut, as high as the walls that make them.
            let Cell::Floor(h) = cell else { continue };
            for d in (0..4).filter(|_| room) {
                let e = (d + 1) % 4;
                let storeys = at.1..=(top + THICK) / STOREY - 1;
                if !storeys
                    .clone()
                    .all(|s| self.walled((at.0, s, at.2), d) && self.walled((at.0, s, at.2), e))
                {
                    continue;
                }
                let (dx, dz) = (DIRS[d].0 + DIRS[e].0, DIRS[d].1 + DIRS[e].1);
                const LEG: i32 = 80;
                let span = |o: i32, d: i32| {
                    if d > 0 {
                        (o + CELL - LEG, o + CELL)
                    } else {
                        (o, o + LEG)
                    }
                };
                let ((x0, x1), (z0, z1)) = (span(x, dx), span(z, dz));
                let (half, tall) = (f64::from(LEG) / 2.0, f64::from(top - y - h) / 2.0);
                let r = std::f64::consts::FRAC_1_SQRT_2;
                let planes = [
                    ([-f64::from(dx) * r, 0.0, -f64::from(dz) * r], 0.0, wall),
                    ([f64::from(dx), 0.0, 0.0], half, NODRAW),
                    ([0.0, 0.0, f64::from(dz)], half, NODRAW),
                    ([0.0, 1.0, 0.0], tall, NODRAW),
                    ([0.0, -1.0, 0.0], tall, NODRAW),
                ];
                out.push(solid("Corner", [x0, y + h, z0], [x1, top, z1], &planes));
            }
        }
        out
    }
}

// ----------------------------------------------------------------- by hand

/// What one would have where a section is let go.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fit {
    /// Blocks from where it was.
    pub by: At,
    /// Nothing is in its place.
    pub clear: bool,
    /// Openings of its own that meet another's.
    pub mates: usize,
}

impl Arena {
    /// The areas there are.
    pub fn sections(&self) -> Vec<usize> {
        (0..self.own.len())
            .filter(|i| self.cells.values().any(|c| c.0 == *i))
            .collect()
    }

    /// The box round what an area holds, in the world.
    pub fn bounds(&self, area: usize) -> Option<([f64; 3], [f64; 3])> {
        let mut out: Option<([f64; 3], [f64; 3])> = None;
        for ((x, s, z), _) in self.cells.iter().filter(|c| c.1 .0 == area) {
            let lo = [x * CELL, s * STOREY - THICK, z * CELL].map(f64::from);
            let hi = [(x + 1) * CELL, (s + 1) * STOREY, (z + 1) * CELL].map(f64::from);
            let (a, b) = out.get_or_insert((lo, hi));
            for i in 0..3 {
                (a[i], b[i]) = (a[i].min(lo[i]), b[i].max(hi[i]));
            }
        }
        out
    }

    /// The area that has this place, and everything that stands in it.
    pub fn area_at(&self, p: [f64; 3]) -> Option<usize> {
        let cell = |v: f64, by: i32| (v / f64::from(by)).floor() as i32;
        Some(
            self.cells
                .get(&(cell(p[0], CELL), cell(p[1] + 1.0, STOREY), cell(p[2], CELL)))?
                .0,
        )
    }

    /// Note the openings an area and its neighbours have in each other.
    fn learn(&mut self, area: usize) {
        for j in self
            .joins
            .iter()
            .filter(|j| j.areas.0 == area || j.areas.1 == area)
        {
            for c in &j.cells {
                let pair = mouth(block_of(*c), j.dir);
                if pair[0] == *c && j.cells.contains(&pair[1]) {
                    self.ways[j.areas.0].insert((pair, j.dir), j.open);
                    self.ways[j.areas.1]
                        .insert((pair.map(|c| step(c, j.dir)), (j.dir + 2) % 4), j.open);
                }
            }
        }
    }

    /// Whether an area has an opening there; and if the whole wall is gone.
    fn way(&self, area: usize, at: Way) -> Option<bool> {
        self.ways[area]
            .get(&at)
            .copied()
            .or(self.areas[area].open[at.1].then_some(true))
    }

    /// Every opening of an area that has a floor before it.
    fn openings(&self, area: usize) -> Vec<Way> {
        self.edges(Some(area))
            .into_iter()
            .filter(|w| self.way(area, *w).is_some())
            .collect()
    }

    /// Put an area's cells elsewhere, turned so many quarters: free of all
    /// it was joined to.
    fn put_by(&mut self, area: usize, to: impl Fn(At) -> At, turns: usize) {
        self.learn(area);
        self.joins
            .retain(|j| j.areas.0 != area && j.areas.1 != area);
        let turn = |d: usize| (d + turns) % 4;
        let mine: Vec<At> = self
            .cells
            .iter()
            .filter(|c| c.1 .0 == area)
            .map(|c| *c.0)
            .collect();
        let cells: Vec<(At, Cell)> = mine
            .iter()
            .filter_map(|at| self.cells.remove(at).map(|c| (*at, c.1)))
            .collect();
        for (at, c) in cells {
            let c = if let Cell::Ramp(d, lo, hi) = c {
                Cell::Ramp(turn(d), lo, hi)
            } else {
                c
            };
            self.cells.insert(to(at), (area, c));
        }
        let way = |(pair, dir): Way| (mouth(block_of(to(pair[0])), turn(dir)), turn(dir));
        self.ways[area] = self.ways[area]
            .iter()
            .map(|(w, open)| (way(*w), *open))
            .collect();
        for g in self.gates.iter_mut().flatten().filter(|g| g.area == area) {
            (g.cells, g.dir) = way((g.cells, g.dir));
        }
        self.areas[area].open.rotate_right(turns % 4);
        let own: BTreeSet<At> = self
            .cells
            .iter()
            .filter(|c| c.1 .0 == area)
            .map(|c| block_of(*c.0))
            .collect();
        self.own[area] = own.into_iter().collect();
        self.index();
    }

    /// Join an area to those it meets, where one of the two has an opening.
    fn meet(&mut self, area: usize) -> usize {
        let mut n = 0;
        for (pair, dir, other) in self.contacts(area) {
            if self.busy(pair[0], dir) || self.busy(pair[1], dir) {
                continue;
            }
            let there = (pair.map(|c| step(c, dir)), (dir + 2) % 4);
            let (mine, theirs) = (self.way(area, (pair, dir)), self.way(other, there));
            if mine.is_some() || theirs.is_some() {
                self.join(
                    pair,
                    dir,
                    (area, other),
                    mine == Some(true) || theirs == Some(true),
                );
                n += 1;
            }
        }
        self.learn(area);
        n
    }

    /// Which of an even arena's areas goes along when this one is moved.
    pub fn goes_along(&self, area: usize) -> Option<usize> {
        Some(self.twin(area)).filter(|t| self.even && *t != area)
    }

    /// An area moved by whole blocks, and joined where it now is.
    pub fn moved(&self, area: usize, by: At) -> Option<Arena> {
        if !self.fit(area, by).clear {
            return None;
        }
        let mut a = self.clone();
        let twin = self.goes_along(area);
        a.even = twin.is_some();
        let shift = |b: At| move |(x, s, z): At| (x + b.0 * QUARTERS, s + b.1, z + b.2 * QUARTERS);
        a.put_by(area, shift(by), 0);
        if let Some(t) = twin {
            a.put_by(t, shift((-by.0, by.1, -by.2)), 0);
        }
        a.meet(area);
        twin.map(|t| a.meet(t));
        Some(a)
    }

    /// An area a quarter turn about its least corner.
    pub fn quarter(&self, area: usize) -> Option<Arena> {
        let mine = self.cells.iter().filter(|c| c.1 .0 == area).map(|c| c.0);
        let least = mine
            .clone()
            .map(|c| block_of(*c))
            .fold((i32::MAX, i32::MAX), |m, b| (m.0.min(b.0), m.1.min(b.2)));
        let deep = (mine.map(|c| block_of(*c).2).max()? - least.1 + 1) * QUARTERS;
        let (x0, z0) = (least.0 * QUARTERS, least.1 * QUARTERS);
        let mut a = self.clone();
        a.even = false;
        a.put_by(
            area,
            |(x, s, z)| (x0 + deep - 1 - (z - z0), s, z0 + x - x0),
            1,
        );
        // (Two areas in a block: cells were lost, or the block is shared.)
        let others: BTreeSet<At> = self
            .cells
            .iter()
            .filter(|c| c.1 .0 != area)
            .map(|c| block_of(*c.0))
            .collect();
        if a.own[area].iter().any(|b| others.contains(b)) {
            return None;
        }
        a.meet(area);
        Some(a)
    }

    pub fn without(&self, area: usize) -> Arena {
        let mut a = self.clone();
        a.learn(area);
        a.even = false;
        a.cells.retain(|_, c| c.0 != area);
        a.joins.retain(|j| j.areas.0 != area && j.areas.1 != area);
        a.gates.retain(|g| g.iter().all(|g| g.area != area));
        a.own[area].clear();
        a.index();
        a
    }

    /// How an area would fit so many blocks from where it is.
    pub fn fit(&self, area: usize, by: At) -> Fit {
        let twin = self.goes_along(area);
        let there: BTreeSet<At> = self.own[area]
            .iter()
            .map(|b| (b.0 + by.0, b.1 + by.1, b.2 + by.2))
            .collect();
        let mut clear = true;
        for (i, own) in self.own.iter().enumerate().filter(|o| o.0 != area) {
            let back = |b: &At| {
                if Some(i) == twin {
                    (b.0 - by.0, b.1 + by.1, b.2 - by.2)
                } else {
                    *b
                }
            };
            clear &= !own.iter().any(|b| there.contains(&back(b)));
        }
        let mates = self
            .openings(area)
            .into_iter()
            .chain(self.ways[area].keys().copied())
            .collect::<BTreeSet<Way>>();
        let mates = mates.into_iter().filter(|(pair, dir)| {
            let at = pair
                .map(|(x, s, z)| step((x + by.0 * QUARTERS, s + by.1, z + by.2 * QUARTERS), *dir));
            let Some(&(other, Cell::Floor(0))) = self.cells.get(&at[0]) else {
                return false;
            };
            let back = (dir + 2) % 4;
            // (Its neighbours' openings to it are there once it is gone.)
            let joined = || {
                self.joined(at[0], back)
                    .is_some_and(|j| j.areas.0 == area || j.areas.1 == area)
            };
            other != area
                && self.cells.get(&at[1]) == Some(&(other, Cell::Floor(0)))
                && (self.way(other, (at, back)).is_some() || joined())
        });
        Fit {
            by,
            clear,
            mates: mates.count(),
        }
    }

    /// Where a section goes that is dragged so many blocks: to the nearest
    /// place on the grid, but to one beside it where openings meet.
    pub fn snap(&self, area: usize, raw: [f64; 3]) -> Fit {
        let near = raw.map(|v| v.round() as i32);
        let plain = self.fit(area, (near[0], near[1], near[2]));
        let mut best = (
            if plain.mates > 0 && plain.clear {
                0.0
            } else {
                f64::INFINITY
            },
            plain,
        );
        for (dx, dz) in (-1..=1).flat_map(|x| (-1..=1).map(move |z| (x, z))) {
            let by = (near[0] + dx, near[1], near[2] + dz);
            let far = (f64::from(by.0) - raw[0]).hypot(f64::from(by.2) - raw[2]);
            if far > 1.1 || far >= best.0 {
                continue;
            }
            let fit = self.fit(area, by);
            if fit.clear && fit.mates > 0 {
                best = (far, fit);
            }
        }
        best.1
    }

    /// Put a prefab down where its openings meet one that is free, beside
    /// `near` if it can be; the first anywhere.
    pub fn add(
        &self,
        prefab: usize,
        variant: usize,
        near: Option<usize>,
    ) -> Option<(Arena, usize)> {
        let kind = PREFABS.get(prefab)?;
        let v = kind.variants.get(variant)?;
        let mut a = self.clone();
        a.even = false;
        let paint = self.areas.len();
        let area = |open| Area {
            name: format!("{} {}", kind.name, v.0.to_lowercase()),
            kind: kind.kind,
            paint,
            open,
        };
        let mut hosts = self.sections();
        if hosts.is_empty() {
            let shape = Shape::of(v.1, v.2, 0);
            let i = a.put(area(shape.open), &shape.cells);
            return Some((a, i));
        }
        hosts.sort_by_key(|h| Some(*h) != near);
        // First where both have an opening, then where there is only a wall.
        for strict in [true, false] {
            for h in &hosts {
                for (pair, dir) in self.edges(Some(*h)) {
                    if self.busy(pair[0], dir) || (strict && self.way(*h, (pair, dir)).is_none()) {
                        continue;
                    }
                    for turns in 0..4 {
                        let shape = Shape::of(v.1, v.2, turns);
                        let mut lone = Arena::default();
                        lone.put(area(shape.open), &shape.cells);
                        let back = (dir + 2) % 4;
                        for (q, d) in lone.edges(None) {
                            if d != back || (!shape.open[back] && shape.open.contains(&true)) {
                                continue;
                            }
                            let to = step(pair[0], dir);
                            let cells =
                                moved(&shape, (to.0 - q[0].0, to.1 - q[0].1, to.2 - q[0].2));
                            if cells.iter().any(|c| self.taken.contains(&block_of(c.0))) {
                                continue;
                            }
                            let i = a.put(area(shape.open), &cells);
                            a.ways[*h].entry((pair, dir)).or_insert(true);
                            a.meet(i);
                            return Some((a, i));
                        }
                    }
                }
            }
        }
        None
    }

    /// A prefab alone.
    pub fn of(shape: &Shape, kind: Kind) -> Arena {
        let mut a = Arena::default();
        a.put(
            Area {
                name: String::new(),
                kind,
                paint: 0,
                open: shape.open,
            },
            &shape.cells,
        );
        a
    }

    /// Whether a side of an area with nothing before it is an open one.
    pub fn open_side(&self, at: At, dir: usize) -> bool {
        self.cells
            .get(&at)
            .is_some_and(|c| self.areas[c.0].open[dir])
    }

    /// The boxes of the openings where an area is joined to others.
    pub fn met(&self, area: usize) -> Vec<([f64; 3], [f64; 3])> {
        let of = |j: &Join| {
            let mut out: Option<([f64; 3], [f64; 3])> = None;
            for c in j
                .cells
                .iter()
                .filter(|c| j.cells.iter().all(|d| d.1 >= c.1))
            {
                let on = step(*c, j.dir);
                let (lo, hi) = if j.dir % 2 == 0 {
                    (
                        [c.0.max(on.0) * CELL - THICK, c.1 * STOREY, c.2 * CELL],
                        [
                            c.0.max(on.0) * CELL + THICK,
                            c.1 * STOREY + DOOR.1,
                            (c.2 + 1) * CELL,
                        ],
                    )
                } else {
                    (
                        [c.0 * CELL, c.1 * STOREY, c.2.max(on.2) * CELL - THICK],
                        [
                            (c.0 + 1) * CELL,
                            c.1 * STOREY + DOOR.1,
                            c.2.max(on.2) * CELL + THICK,
                        ],
                    )
                };
                let (lo, hi) = (lo.map(f64::from), hi.map(f64::from));
                let (a, b) = out.get_or_insert((lo, hi));
                for i in 0..3 {
                    (a[i], b[i]) = (a[i].min(lo[i]), b[i].max(hi[i]));
                }
            }
            out
        };
        self.joins
            .iter()
            .filter(|j| j.areas.0 == area || j.areas.1 == area)
            .filter_map(of)
            .collect()
    }

    /// Where a place in an area is after [`Arena::quarter`].
    pub fn quartered(&self, area: usize, p: [f64; 3]) -> [f64; 3] {
        let own = &self.own[area];
        let least = own
            .iter()
            .fold((i32::MAX, i32::MAX), |m, b| (m.0.min(b.0), m.1.min(b.2)));
        let deep = own.iter().map(|b| b.2).max().unwrap_or(0) - least.1 + 1;
        let (x0, z0, deep) = (
            f64::from(least.0 * BLOCK),
            f64::from(least.1 * BLOCK),
            f64::from(deep * BLOCK),
        );
        [x0 + deep - (p[2] - z0), p[1], z0 + p[0] - x0]
    }

    /// The lights of one area.
    pub fn lights_of(&self, area: usize, look: usize) -> Vec<Value> {
        let mut a = Arena {
            cells: self.cells.clone(),
            areas: self.areas.clone(),
            ..Default::default()
        };
        a.cells.retain(|_, c| c.0 == area);
        a.lights(look)
    }
}

// ------------------------------------------------------------- what is in it

/// Something that lies in the arena, for its picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Start,
    Team(bool),
    Flag(bool),
    Haste,
    Launcher,
    Shotgun,
    Rockets,
    Ammo,
    Health,
    Barrel,
}

fn mid((x, _, z): At) -> (f64, f64) {
    (
        f64::from(x * CELL + CELL / 2),
        f64::from(z * CELL + CELL / 2),
    )
}

fn thing_at(kind: &str, name: String, pos: [f64; 3], more: Vec<(&str, Value)>) -> Value {
    let mut p = object([
        ("type", kind.into()),
        ("name", name.clone().into()),
        ("id", name.into()),
    ]);
    if let Some(m) = p.as_object_mut() {
        for (k, v) in more {
            m.insert(k, v);
        }
    }
    thing(kind, pos.map(Value::from), p)
}

impl Arena {
    /// What lies where: weapons and the rest far from each other by foot,
    /// Haste where one is seen from most sides.
    pub fn marks(&self, p: &Params) -> Vec<(Mark, At)> {
        let mut rng = PyRandom::new(i128::from(self.seed) * 1000 + 999);
        let mut out: Vec<(Mark, At)> = Vec::new();
        let level = |at: &At| matches!(self.cells.get(at), Some((_, Cell::Floor(_))));
        // Not in a doorway, nor before a portal.
        let doors = |at: &At| (0..4).any(|d| self.busy(*at, d));
        let mut free: Vec<At> = self
            .cells
            .keys()
            .copied()
            .filter(|a| level(a) && !doors(a))
            .collect();
        if free.is_empty() {
            free = self.cells.keys().copied().filter(level).collect();
        }
        if free.is_empty() {
            return out;
        }
        rng.shuffle(&mut free);
        let sky = |&(x, s, z): &At| {
            let near = (-2..=2).flat_map(|i| (-2..=2).map(move |j| (x + i, s, z + j)));
            near.filter(|a| matches!(self.cells.get(a), Some((_, Cell::Air))))
                .count()
        };
        let heart: Vec<At> = free
            .iter()
            .copied()
            .filter(|a| self.areas[self.cells[a].0].kind == Kind::Atrium)
            .collect();
        let haste = if self.even {
            let at = (self.side / 2, 0, self.side / 2);
            let up = (at.0, 1, at.2);
            if level(&up) {
                up
            } else {
                at
            }
        } else {
            *heart.iter().max_by_key(|a| sky(a)).unwrap_or(&free[0])
        };
        out.push((Mark::Haste, haste));

        // The farthest there is from all of these.
        let farthest = |from: &[At], of: &[At]| {
            let far = self.walk(from);
            of.iter()
                .copied()
                .max_by_key(|a| far.get(a).copied().unwrap_or(-1))
        };
        let big = p.size.min(3);
        let halves = if self.even { 2 } else { 1 };
        let mut all = vec![(Mark::Launcher, if self.even || big > 1 { 2 } else { 1 })];
        all.push((Mark::Rockets, if self.even || big > 1 { 2 } else { 1 }));
        all.push((Mark::Shotgun, [2, 2, 3, 4][big]));
        all.push((Mark::Health, [2, 3, 4, 6][big]));
        all.push((Mark::Ammo, [2, 2, 4, 5][big]));
        let mut taken = vec![haste];
        if self.even {
            // The bases: as far from each other as there is, by foot.
            let base = free
                .iter()
                .copied()
                .take(40)
                .max_by_key(|a| self.walk(&[*a]).get(&self.image(*a)).copied().unwrap_or(-1));
            let base = base.unwrap_or(free[0]);
            for (blue, at) in [(false, base), (true, self.image(base))] {
                out.push((Mark::Flag(blue), at));
                taken.push(at);
            }
            let near = self.walk(&[base]);
            let mut round: Vec<At> = free
                .iter()
                .copied()
                .filter(|a| near.get(a).is_some_and(|d| (2..=7).contains(d)))
                .collect();
            round.retain(|a| *a != self.image(*a));
            let mut starts = vec![base];
            for _ in 0..4 {
                let far = |a: &At| {
                    starts
                        .iter()
                        .map(|b| (a.0 - b.0).abs() + (a.2 - b.2).abs() + 4 * (a.1 - b.1).abs())
                        .min()
                        .unwrap_or(0)
                };
                if let Some(at) = round.iter().copied().max_by_key(far) {
                    starts.push(at);
                    out.push((Mark::Team(false), at));
                    out.push((Mark::Team(true), self.image(at)));
                    taken.extend([at, self.image(at)]);
                }
            }
        }
        for (what, n) in all {
            for _ in 0..(n + halves - 1) / halves {
                let Some(at) = farthest(&taken, &free) else {
                    continue;
                };
                if taken.contains(&at) {
                    continue;
                }
                out.push((what, at));
                taken.push(at);
                if self.even {
                    out.push((what, self.image(at)));
                    taken.push(self.image(at));
                }
            }
        }
        // By a wall, out of the way.
        let walls: Vec<At> = free
            .iter()
            .copied()
            .filter(|a| self.cells[a].1 == Cell::Floor(0) && self.shoved(*a).is_some())
            .collect();
        for _ in 0..[2, 3, 4, 6][big] / halves {
            if let Some(at) = farthest(&taken, &walls).filter(|a| !taken.contains(a)) {
                out.push((Mark::Barrel, at));
                taken.push(at);
                if self.even {
                    out.push((Mark::Barrel, self.image(at)));
                    taken.push(self.image(at));
                }
            }
        }
        if !self.even {
            let mut starts: Vec<At> = Vec::new();
            free.retain(|a| !taken.contains(a));
            for _ in 0..8 {
                let from = if starts.is_empty() {
                    vec![haste]
                } else {
                    starts.clone()
                };
                if let Some(at) = farthest(&from, &free).filter(|a| !starts.contains(a)) {
                    starts.push(at);
                    out.push((Mark::Start, at));
                }
            }
        }
        out
    }

    /// Toward the one wall this cell has, where a barrel stands.
    fn shoved(&self, at: At) -> Option<(f64, f64)> {
        let walls: Vec<usize> = (0..4).filter(|d| self.walled(at, *d)).collect();
        match walls[..] {
            [d] => Some((f64::from(DIRS[d].0) * 32.0, f64::from(DIRS[d].1) * 32.0)),
            _ => None,
        }
    }

    fn lights(&self, look: usize) -> Vec<Value> {
        let mut out = Vec::new();
        // Under each ceiling, so many that no floor is far from one.
        let mut under: BTreeMap<(usize, i32), BTreeSet<(i32, i32)>> = BTreeMap::new();
        for (&at, &(area, cell)) in &self.cells {
            if !matches!(cell, Cell::Air) {
                under
                    .entry((area, self.ceiling(at)))
                    .or_default()
                    .insert((at.0, at.2));
            }
        }
        for ((area, top), mut dark) in under {
            let tall = f64::from(top) > 0.0
                && self.cells.iter().any(|(at, c)| {
                    c.0 == area && self.ceiling(*at) == top && top - at.1 * STOREY > STOREY
                });
            let reach = if tall { 5 } else { 4 };
            let all = dark.clone();
            while !dark.is_empty() {
                let near = |a: &(i32, i32), b: &(i32, i32)| {
                    (a.0 - b.0).abs().max((a.1 - b.1).abs()) <= reach
                };
                // (Of equals, the one nearest the middle of what it lights.)
                let gain = |a: &(i32, i32)| {
                    let lit: Vec<_> = dark.iter().filter(|b| near(a, b)).collect();
                    let off: i32 = lit
                        .iter()
                        .map(|b| (a.0 - b.0).abs() + (a.1 - b.1).abs())
                        .sum();
                    (lit.len(), -off)
                };
                let Some(at) = all.iter().copied().max_by_key(gain) else {
                    break;
                };
                dark.retain(|b| !near(&at, b));
                let (x, z) = mid((at.0, 0, at.1));
                let n = out.len() + 1;
                let radius = if tall { 1000.0 } else { 720.0 };
                out.push(thing_at(
                    "light",
                    format!("Light {n}"),
                    [x, f64::from(top) - 36.0, z],
                    vec![
                        (
                            "colour",
                            list(paint(look, &self.areas[area]).3.map(Value::from)),
                        ),
                        ("intensity", 1.1.into()),
                        ("radius", radius.into()),
                        ("state", "on".into()),
                        ("casts_shadows", false.into()),
                    ],
                ));
            }
        }
        out
    }

    fn portals(&self) -> Vec<Value> {
        let mut out = Vec::new();
        for (i, pair) in self.gates.iter().enumerate() {
            for (k, g) in pair.iter().enumerate() {
                let name = |k: usize| format!("Portal {} {}", i + 1, ["A", "B"][k]);
                let ((x0, z0), (x1, z1)) = (mid(g.cells[0]), mid(g.cells[1]));
                let (dx, dz) = (f64::from(DIRS[g.dir].0), f64::from(DIRS[g.dir].1));
                // On the wall's face, looking into the area.
                let off = f64::from(CELL / 2 - THICK / 2);
                let yaw = [270.0, 180.0, 90.0, 0.0][g.dir];
                let floor = f64::from(g.cells[0].1 * STOREY);
                let pos = [
                    (x0 + x1) / 2.0 + dx * off,
                    floor + f64::from(DOOR.1) / 2.0,
                    (z0 + z1) / 2.0 + dz * off,
                ];
                out.push(thing_at(
                    "portal",
                    name(k),
                    pos,
                    vec![
                        ("portal_target", name(1 - k).into()),
                        ("width", f64::from(DOOR.0).into()),
                        ("height", f64::from(DOOR.1).into()),
                        ("rotation", nums([yaw, 0.0, 0.0])),
                        ("angle", yaw.into()),
                        ("active", true.into()),
                        ("color", list(PORTALS[i % 3].map(Value::from))),
                        ("portal_direction", "both".into()),
                        ("show_rim", true.into()),
                        ("shimmer", "off".into()),
                        ("fade_distance", 3000.0.into()),
                    ],
                ));
            }
        }
        out
    }

    fn things(&self, p: &Params, brushes: &[Value]) -> Vec<Value> {
        let mut out = Vec::new();
        let mut counts: BTreeMap<String, usize> = BTreeMap::new();
        let mut turned: BTreeMap<At, f64> = BTreeMap::new();
        for (what, at) in self.marks(p) {
            let mut name = |of: &str| {
                let n = counts.entry(of.into()).or_default();
                *n += 1;
                format!("{of} {n}")
            };
            let (mut x, mut z) = mid(at);
            let y = f64::from(self.ground(at).unwrap_or(at.1 * STOREY));
            if what == Mark::Haste && self.even {
                (x, z) = (f64::from(at.0 * CELL), f64::from(at.2 * CELL));
            }
            let lying = |sprite: &str, more: Vec<(&'static str, Value)>| {
                let mut all: Vec<(&str, Value)> = vec![
                    ("render_mode", "billboard".into()),
                    ("model_path", "".into()),
                    ("sprite_path", sprite.into()),
                    ("sprite_size", nums([40.0, 40.0])),
                    ("physics_enabled", true.into()),
                    ("no_collision", true.into()),
                    ("gravity", false.into()),
                    ("carry_enabled", false.into()),
                    ("collect_enabled", true.into()),
                    ("collect_activation", "walk_over".into()),
                    ("collect_respawns", true.into()),
                ];
                all.extend(more);
                all
            };
            let kind = |kind: &str, value: i64, after: i64| {
                vec![
                    ("collect_type", Value::from(kind)),
                    ("collect_value", value.into()),
                    ("collect_respawn_time", after.into()),
                ]
            };
            let item = |gun: &str, value: i64| {
                let mut k = kind("item", value, 8);
                k.push(("collect_item", gun.into()));
                k
            };
            let up = [x, y + 50.0, z];
            let thing = match what {
                Mark::Start | Mark::Team(_) => {
                    let blue = what == Mark::Team(true);
                    let angle = match turned.get(&self.image(at)).filter(|_| blue) {
                        Some(a) => (a + 180.0) % 360.0,
                        None => clearest_angle(brushes, [x, y + 80.0, z]),
                    };
                    turned.insert(at, angle);
                    let named = name(match what {
                        Mark::Start => "Start",
                        _ if blue => "Avocado",
                        _ => "Orange",
                    });
                    let first = !out.iter().any(|t: &Value| {
                        t.get("type").and_then(Value::as_str) == Some("playerstart")
                    });
                    let mut more = vec![
                        ("angle", angle.into()),
                        ("primary", first.into()),
                        ("creation_index", (out.len() as i64).into()),
                        ("starting_weapon", "gun1".into()),
                    ];
                    if what != Mark::Start {
                        more.push(("team", if blue { "blue" } else { "red" }.into()));
                    }
                    thing_at("playerstart", named, [x, y + 100.0, z], more)
                }
                Mark::Flag(blue) => {
                    let (of, file) = if blue {
                        ("Avocado flag", "blue")
                    } else {
                        ("Orange flag", "red")
                    };
                    let sprite = |s: &str| {
                        Value::from(format!("assets/sprites/multiplayer/{file}_flag{s}.webp"))
                    };
                    let more = vec![
                        ("render_mode", "model".into()),
                        ("model_path", "assets/models/menu_stand.obj".into()),
                        ("texture", sprite("_stand")),
                        ("sprite_path", sprite("")),
                        ("color", nums([1.0, 1.0, 1.0])),
                        ("rotation", nums([0.0, if blue { 180.0 } else { 0.0 }, 0.0])),
                        ("scale", nums([1.0, 1.0, 1.0])),
                        ("physics_enabled", true.into()),
                        ("no_collision", true.into()),
                        ("gravity", false.into()),
                        ("carry_enabled", false.into()),
                        ("collect_enabled", false.into()),
                        ("hidden", true.into()),
                    ];
                    thing_at("prop_physics", of.into(), up, more)
                }
                Mark::Haste => {
                    let mut more = kind("event", 25, 60);
                    more.push(("coin", list([245, 232, 197].map(Value::from))));
                    thing_at(
                        "prop_physics",
                        "Haste".into(),
                        up,
                        lying("assets/sprites/multiplayer/haste.webp", more),
                    )
                }
                Mark::Launcher => thing_at(
                    "prop_physics",
                    name("Rocket Launcher"),
                    up,
                    lying("assets/sprites/gun3.png", item("gun3", 8)),
                ),
                Mark::Shotgun => thing_at(
                    "prop_physics",
                    name("Shotgun"),
                    up,
                    lying("assets/sprites/gun2.png", item("gun2", 25)),
                ),
                Mark::Rockets => thing_at(
                    "prop_physics",
                    name("Rockets"),
                    up,
                    lying("assets/sprites/rockets.png", kind("rockets", 3, 20)),
                ),
                Mark::Ammo => thing_at(
                    "prop_physics",
                    name("Ammo"),
                    up,
                    lying("assets/sprites/ammo.png", kind("ammo", 8, 20)),
                ),
                Mark::Health => thing_at(
                    "prop_physics",
                    name("Health"),
                    up,
                    lying("assets/sprites/health.png", kind("health", 50, 20)),
                ),
                Mark::Barrel => {
                    let (dx, dz) = self.shoved(at).unwrap_or_default();
                    let more = vec![
                        ("model_path", "assets/models/Oil_Drum_Red.obj".into()),
                        ("render_mode", "model".into()),
                        ("explosive", true.into()),
                        ("explosive_health", 20.into()),
                        ("explosion_damage", 70.into()),
                        ("explosion_radius", 300.0.into()),
                        ("explosive_respawn", 30.0.into()),
                        ("physics_enabled", true.into()),
                        ("gravity", true.into()),
                        ("no_collision", false.into()),
                        ("carry_enabled", false.into()),
                        ("collect_enabled", false.into()),
                        ("mass", 190.0.into()),
                    ];
                    thing_at("prop_physics", name("Barrel"), [x + dx, y, z + dz], more)
                }
            };
            out.push(thing);
        }
        out
    }

    /// The level: ordinary brushes and entities.
    pub fn build(&self, p: &Params) -> Value {
        let brushes = self.brushes(p.look);
        let mut things = self.things(p, &brushes);
        things.extend(self.lights(p.look));
        things.extend(self.portals());
        object([
            ("version", 5.into()),
            ("mass_unit", "kg".into()),
            ("brushes", list(brushes)),
            ("things", list(things)),
        ])
    }
}
