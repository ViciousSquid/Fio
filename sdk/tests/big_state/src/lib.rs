//! A game that keeps all a saved game may, for Fio's own tests: ready in its
//! memory, or (after the key `S`) written from its parts as it is asked for.

use fio_game_sdk::{game, Fio, Game, Object};
use std::borrow::Cow;

const BYTES: usize = 16 << 20;

#[derive(Default)]
struct Big {
    ready: Vec<u8>,
    parts: Vec<(u32, f32)>,
    from_parts: bool,
    ticks: usize,
}

impl Game for Big {
    fn start(&mut self, _fio: &Fio) {
        let part = |i: usize| (i as u32, i as f32 * 0.5);
        if self.from_parts {
            self.parts = (0..BYTES / 8).map(part).collect();
        } else {
            self.ready = Vec::with_capacity(BYTES);
            for i in 0..BYTES / 8 {
                let (n, x) = part(i);
                self.ready.extend_from_slice(&n.to_le_bytes());
                self.ready.extend_from_slice(&x.to_le_bytes());
            }
        }
    }

    /// A thousand parts change each tick.
    fn tick(&mut self, _fio: &Fio, _dt: f64) {
        for i in (0..1_000).map(|i| (self.ticks * 1_000 + i * 7) % (BYTES / 8)) {
            let n = (self.ticks + i) as u32;
            if self.from_parts {
                self.parts[i].0 = n;
            } else {
                self.ready[i * 8..i * 8 + 4].copy_from_slice(&n.to_le_bytes());
            }
        }
        self.ticks += 1;
    }

    fn key(&mut self, _fio: &Fio, _player: Object, key: &str, _down: bool) {
        self.from_parts = key == "S";
    }

    fn save(&mut self) -> Cow<'_, [u8]> {
        if !self.from_parts {
            return Cow::Borrowed(&self.ready);
        }
        let mut state = Vec::with_capacity(BYTES);
        for (n, x) in &self.parts {
            state.extend_from_slice(&n.to_le_bytes());
            state.extend_from_slice(&x.to_le_bytes());
        }
        Cow::Owned(state)
    }

    fn load(&mut self, _fio: &Fio, state: &[u8]) {
        if self.from_parts {
            let four = |b: &[u8]| [b[0], b[1], b[2], b[3]];
            self.parts = state
                .chunks_exact(8)
                .map(|b| {
                    (
                        u32::from_le_bytes(four(b)),
                        f32::from_le_bytes(four(&b[4..])),
                    )
                })
                .collect();
        } else {
            self.ready = state.to_vec();
        }
    }
}

game!(Big);
