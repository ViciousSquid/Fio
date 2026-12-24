//! Ways for a table's rows to come and go, timed before one was chosen for
//! the entity table (DATA_LAYOUT.md, "Rows that keep their place"): what one
//! coming and one going cost, and what the loops that read the table cost
//! once many have.
//!
//! `cargo test --release -p fio-sim --test row_ways -- --ignored --nocapture`

use std::hint::black_box;
use std::time::Instant;

/// The columns of the entity table, by who reads them.
#[derive(Clone, Default)]
struct Columns {
    bits: Vec<u16>,
    hidden: Vec<bool>,
    recipe: Vec<i32>,
    pos: Vec<[f64; 3]>,
    alpha: Vec<f32>,
    matrix: Vec<[f32; 16]>,
    sprite: Vec<[u64; 6]>,
    state: Vec<[u64; 8]>,
    source: Vec<[u64; 5]>,
}

/// `f!(column)` for each.
macro_rules! each {
    ($c:expr, $f:ident) => {
        $f!($c.bits);
        $f!($c.hidden);
        $f!($c.recipe);
        $f!($c.pos);
        $f!($c.alpha);
        $f!($c.matrix);
        $f!($c.sprite);
        $f!($c.state);
        $f!($c.source);
    };
}

const SPRITE: u16 = 1;
const MODEL: u16 = 2;

impl Columns {
    /// The row of thing `id`: half are sprites, half models of 20 recipes.
    fn write(&mut self, row: usize, id: u64) {
        self.bits[row] = if id % 2 == 0 { SPRITE } else { MODEL };
        self.hidden[row] = false;
        self.recipe[row] = (id / 2 % 20) as i32;
        let at = id.wrapping_mul(0x9e37_79b9_7f4a_7c15);
        self.pos[row] = [(at >> 40) as f64, 40.0, (at >> 20 & 0xfffff) as f64];
        self.alpha[row] = 1.0;
        self.matrix[row] = [id as f32; 16];
        self.sprite[row] = [id; 6];
        self.state[row] = [id; 8];
        self.source[row] = [id; 5];
    }
    fn push(&mut self, id: u64) {
        macro_rules! grow {
            ($v:expr) => {
                $v.push(Default::default())
            };
        }
        each!(self, grow);
        self.write(self.bits.len() - 1, id);
    }
    fn blank(&mut self, row: usize) {
        (self.bits[row], self.hidden[row], self.recipe[row]) = (0, true, -1);
    }
}

/// How the rows are kept. `place`: the row of each thing by its slot in the
/// World; `order`: what the rows sort by where they are not in order.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Way {
    /// As it was: the rows close up behind one that goes.
    CloseUp,
    /// A gap is left, what comes is put last, and the gaps are squeezed out
    /// when they are a quarter of the rows.
    Gaps,
    /// A gap is left, and what comes next takes it.
    FreeList,
    /// The last row is put in the gap.
    SwapRemove,
}

const NONE: u64 = u64::MAX;

#[derive(Clone)]
struct Table {
    way: Way,
    c: Columns,
    /// By row: whose it is.
    id: Vec<u64>,
    /// By row: when it came. (In the World: the map's order.)
    order: Vec<u64>,
    place: Vec<u32>,
    free: Vec<u32>,
    gaps: usize,
    next: u64,
    /// The sprites' rows in the map's order, as the sprite pass keeps them.
    sprites: Vec<u32>,
    squeezed: usize,
}

impl Table {
    fn new(way: Way, n: usize) -> Table {
        let mut t = Table {
            way,
            c: Columns::default(),
            id: Vec::new(),
            order: Vec::new(),
            place: Vec::new(),
            free: Vec::new(),
            gaps: 0,
            next: 0,
            sprites: Vec::new(),
            squeezed: 0,
        };
        for id in 0..n as u64 {
            t.come(id);
        }
        t
    }

    fn key(&self, row: u32) -> u64 {
        match self.way {
            Way::CloseUp | Way::Gaps => u64::from(row),
            _ => self.order[row as usize],
        }
    }

    fn list(&mut self, row: u32) {
        let key = self.key(row);
        let at = self.sprites.partition_point(|&r| self.key(r) < key);
        self.sprites.insert(at, row);
    }

    fn unlist(&mut self, row: u32) {
        let key = self.key(row);
        let at = self.sprites.partition_point(|&r| self.key(r) < key);
        assert_eq!(self.sprites.remove(at), row);
    }

    fn come(&mut self, id: u64) {
        if self.place.len() <= id as usize {
            self.place.resize(id as usize + 1, u32::MAX);
        }
        let row = match self.free.pop() {
            Some(row) => {
                self.c.write(row as usize, id);
                (self.id[row as usize], self.order[row as usize]) = (id, self.next);
                row
            }
            None => {
                self.c.push(id);
                self.id.push(id);
                self.order.push(self.next);
                self.id.len() as u32 - 1
            }
        };
        self.next += 1;
        self.place[id as usize] = row;
        if self.c.bits[row as usize] == SPRITE {
            self.list(row);
        }
    }

    fn go(&mut self, id: u64) {
        let row = std::mem::replace(&mut self.place[id as usize], u32::MAX);
        let at = row as usize;
        match self.way {
            Way::CloseUp => {
                // What the table and its readers did: every row carried to
                // its new place, every list made again.
                self.id.remove(at);
                self.order.remove(at);
                self.carry(|row| (row != at).then_some(row));
            }
            Way::Gaps => {
                if self.c.bits[at] == SPRITE {
                    self.unlist(row);
                }
                self.c.blank(at);
                self.id[at] = NONE;
                self.gaps += 1;
                if self.gaps > 64.max(self.id.len() / 4) {
                    let keep: Vec<bool> = self.id.iter().map(|&id| id != NONE).collect();
                    let mut keep_id = keep.iter();
                    self.id.retain(|_| *keep_id.next().unwrap());
                    let mut keep_order = keep.iter();
                    self.order.retain(|_| *keep_order.next().unwrap());
                    self.carry(|row| keep[row].then_some(row));
                    self.gaps = 0;
                    self.squeezed += 1;
                }
            }
            Way::FreeList => {
                if self.c.bits[at] == SPRITE {
                    self.unlist(row);
                }
                self.c.blank(at);
                self.id[at] = NONE;
                self.free.push(row);
            }
            Way::SwapRemove => {
                let last = self.id.len() as u32 - 1;
                if self.c.bits[at] == SPRITE {
                    self.unlist(row);
                }
                if last != row && self.c.bits[last as usize] == SPRITE {
                    self.unlist(last);
                }
                macro_rules! swap {
                    ($v:expr) => {
                        $v.swap_remove(at)
                    };
                }
                each!(self.c, swap);
                self.id.swap_remove(at);
                self.order.swap_remove(at);
                if last != row {
                    self.place[self.id[at] as usize] = row;
                    if self.c.bits[at] == SPRITE {
                        self.list(row);
                    }
                }
            }
        }
    }

    /// Every column made again of the rows `keep` names, and the lists.
    fn carry(&mut self, keep: impl Fn(usize) -> Option<usize>) {
        let from: Vec<usize> = (0..self.c.bits.len()).filter_map(keep).collect();
        macro_rules! take {
            ($v:expr) => {
                $v = from.iter().map(|&row| $v[row]).collect()
            };
        }
        each!(self.c, take);
        for (row, &id) in self.id.iter().enumerate() {
            self.place[id as usize] = row as u32;
        }
        self.sprites.clear();
        for row in 0..self.id.len() {
            if self.c.bits[row] == SPRITE {
                self.sprites.push(row as u32);
            }
        }
    }

    /// The models planned: every row classed, in runs by recipe, in the
    /// map's order.
    fn plan(&self) -> Vec<(i32, u32)> {
        let mut rows: Vec<(i32, u64, u32)> = Vec::new();
        for row in 0..self.c.bits.len() {
            if self.c.bits[row] & MODEL != 0 && !self.c.hidden[row] && self.c.recipe[row] >= 0 {
                rows.push((self.c.recipe[row], self.key(row as u32), row as u32));
            }
        }
        if matches!(self.way, Way::CloseUp | Way::Gaps) {
            rows.sort_by_key(|r| r.0);
        } else {
            rows.sort_unstable();
        }
        rows.iter().map(|r| (r.0, r.2)).collect()
    }

    /// The sprites placed and sorted for an eye that moved: by distance, at
    /// one distance in the map's order.
    fn sorted(&self, eye: [f64; 3]) -> Vec<(f64, u64, u32, [f32; 4])> {
        let mut out: Vec<_> = self
            .sprites
            .iter()
            .map(|&row| {
                let p = self.c.pos[row as usize];
                let d = -((p[0] - eye[0]).powi(2) + (p[2] - eye[2]).powi(2));
                let i = self.c.alpha[row as usize] + self.c.sprite[row as usize][2] as f32;
                let i = [p[0] as f32, p[1] as f32, p[2] as f32, i];
                (d, self.key(row), row, i)
            })
            .collect();
        out.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        out
    }
}

fn middle(mut took: Vec<f64>) -> (f64, f64, f64) {
    let mean = took.iter().sum::<f64>() / took.len() as f64;
    took.sort_by(f64::total_cmp);
    (took[took.len() / 2], mean, took[took.len() - 1])
}

#[test]
#[ignore]
fn ways_for_rows_to_come_and_go() {
    for n in [100usize, 800, 8192] {
        println!("{n} things: us, the middle (mean, worst)");
        for way in [Way::CloseUp, Way::Gaps, Way::FreeList, Way::SwapRemove] {
            let mut t = Table::new(way, n);
            let mut living: Vec<u64> = (0..n as u64).collect();
            let mut seed = 7u64;
            let mut roll = |n: usize| {
                seed = seed
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                (seed >> 33) as usize % n
            };
            // As many come and go as there are, any of them.
            let mut took = Vec::new();
            for k in 0..n.max(1000) as u64 {
                let gone = living.swap_remove(roll(living.len()));
                let from = Instant::now();
                t.go(gone);
                t.come(n as u64 + k);
                took.push(from.elapsed().as_secs_f64() * 1e6);
                living.push(n as u64 + k);
            }
            let one = middle(took);
            let time = |f: &dyn Fn(usize)| {
                let took = (0..400).map(|i| {
                    let from = Instant::now();
                    f(i);
                    from.elapsed().as_secs_f64() * 1e6
                });
                middle(took.collect()).0
            };
            let plan = time(&|_| _ = black_box(t.plan()));
            let sort = time(&|i| _ = black_box(t.sorted([i as f64 * 900.0, 0.0, 5e5])));
            let read = time(&|_| {
                let hit = (0..t.c.bits.len())
                    .filter(|&r| t.c.bits[r] & MODEL != 0 && !t.c.hidden[r])
                    .count();
                black_box(hit);
            });
            println!(
                "  {:<11} goes and comes {:8.2} ({:8.2}, {:8.2}); models planned {plan:7.2}; sprites sorted {sort:7.2}; rows filtered {read:5.2}; {} rows, squeezed {} times",
                format!("{way:?}"), one.0, one.1, one.2, t.id.len(), t.squeezed
            );
        }
    }
}

/// The four hold the same things, in the same order.
#[test]
fn the_ways_agree() {
    let ways = [Way::CloseUp, Way::Gaps, Way::FreeList, Way::SwapRemove];
    let mut tables = ways.map(|way| Table::new(way, 100));
    let mut living: Vec<u64> = (0..100).collect();
    for k in 0..600u64 {
        let gone = living.swap_remove((k * 37 % 100) as usize);
        living.push(100 + k);
        let seen = tables.each_mut().map(|t| {
            t.go(gone);
            t.come(100 + k);
            let ids = |rows: Vec<u32>| rows.iter().map(|&r| t.id[r as usize]).collect::<Vec<_>>();
            let models = t.plan().iter().map(|r| r.1).collect();
            let sprites = t.sorted([0.0; 3]).iter().map(|r| r.2).collect();
            (ids(models), ids(sprites), ids(t.sprites.clone()))
        });
        assert!(seen.iter().all(|s| *s == seen[0]), "after {k}");
    }
}
