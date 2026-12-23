//! A crowd that thinks on four cores: each monster looks at the others round
//! it and turns to where there is room. The thinking is one function, done by
//! four helpers for a quarter each; hold `H` to have the game do it all by
//! itself, and see what that costs. A big crowd is thought about over several
//! ticks, and walks on as it last decided until its turn comes again.

use fio_game_sdk::{game, Fio, Game, Object};
use std::collections::BTreeMap;

const HELPERS: u32 = 4;
/// Pairs looked at in a tick, by all helpers: 50 steps each at the most, so
/// this leaves room in the 5 million they have.
const PAIRS: usize = 60_000;
const SPEED: f64 = 60.0;
/// How far one minds another.
const ROOM: f32 = 200.0;

#[derive(Default)]
struct Crowd {
    alone: bool,
    monsters: Vec<Object>,
    places: Vec<Option<[f64; 3]>>,
    job: Vec<u8>,
    /// Whose turn it was in the last tick: the answers are about them.
    asked: Vec<Object>,
    /// Whose turn is next.
    next: usize,
    ways: BTreeMap<Object, [f32; 2]>,
}

/// Which of `count` are for `helper`: every fourth.
fn share(helper: u32, count: usize) -> impl Iterator<Item = usize> {
    (helper as usize..count).step_by(HELPERS as usize)
}

/// The way each of a helper's share of `turn` wants to go, away from those
/// of the crowd that are near it.
fn think(helper: u32, turn: &[[f32; 2]], crowd: &[[f32; 2]]) -> Vec<[f32; 2]> {
    let one = |i: usize| {
        let [x, z] = turn[i];
        let mut way = [0.0; 2];
        for [ox, oz] in crowd {
            let (dx, dz) = (x - ox, z - oz);
            let square = dx * dx + dz * dz;
            if square < ROOM * ROOM {
                let push = 1.0 / (square + 1.0);
                way[0] += dx * push;
                way[1] += dz * push;
            }
        }
        way
    };
    share(helper, turn.len()).map(one).collect()
}

fn write(pairs: &[[f32; 2]], bytes: &mut Vec<u8>) {
    for n in pairs.iter().flatten() {
        bytes.extend_from_slice(&n.to_le_bytes());
    }
}

fn read(bytes: &[u8]) -> Vec<[f32; 2]> {
    let four = |b: &[u8]| f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    bytes
        .chunks_exact(8)
        .map(|b| [four(b), four(&b[4..])])
        .collect()
}

impl Crowd {
    fn decided(&mut self, helper: u32, ways: &[[f32; 2]]) {
        for (i, way) in share(helper, self.asked.len()).zip(ways) {
            self.ways.insert(self.asked[i], *way);
        }
    }
}

impl Game for Crowd {
    fn start(&mut self, fio: &Fio) {
        fio.helpers(HELPERS);
    }

    fn load(&mut self, fio: &Fio, _state: &[u8]) {
        fio.helpers(HELPERS);
    }

    fn key(&mut self, _fio: &Fio, _player: Object, key: &str, down: bool) {
        if key == "H" {
            self.alone = down;
        }
    }

    fn tick(&mut self, fio: &Fio, _dt: f64) {
        fio.find_into("monster", &mut self.monsters);
        for who in &self.monsters {
            if let Some([x, z]) = self.ways.get(who) {
                fio.walk(*who, f64::from(*x), f64::from(*z), SPEED);
            }
        }
        fio.positions(&self.monsters, &mut self.places);
        let places: Vec<[f32; 2]> = self
            .places
            .iter()
            .map(|p| p.map_or([f32::MAX; 2], |[x, _, z]| [x as f32, z as f32]))
            .collect();
        if self.next >= places.len() {
            self.next = 0;
        }
        let end = places.len().min(self.next + PAIRS / places.len().max(1));
        let turn = self.next..end;
        self.next = end;
        self.asked.clear();
        self.asked.extend(&self.monsters[turn.clone()]);
        if self.alone {
            for helper in 0..HELPERS {
                self.decided(helper, &think(helper, &places[turn.clone()], &places));
            }
            return;
        }
        // Which helper, how many have their turn, their places, and all.
        self.job.clear();
        self.job.push(0);
        self.job.extend((turn.len() as u32).to_le_bytes());
        write(&places[turn], &mut self.job);
        write(&places, &mut self.job);
        for helper in 0..HELPERS {
            self.job[0] = helper as u8;
            fio.give(helper, &self.job);
        }
    }

    fn help(&mut self, job: &[u8]) -> Vec<u8> {
        let (helper, rest) = (u32::from(job[0]), &job[5..]);
        let turn = u32::from_le_bytes([job[1], job[2], job[3], job[4]]) as usize;
        let (turn, crowd) = rest.split_at(turn * 8);
        let mut answer = Vec::new();
        write(&think(helper, &read(turn), &read(crowd)), &mut answer);
        answer
    }

    fn helped(&mut self, _fio: &Fio, helper: u32, answer: &[u8]) {
        self.decided(helper, &read(answer));
    }
}

game!(Crowd);
