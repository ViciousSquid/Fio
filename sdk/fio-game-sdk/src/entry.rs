//! What [`crate::game!`]'s exported functions do. Not for use by hand.

use crate::{calls, Fio, Game, Hit, HitKind, Object};
use std::borrow::Cow;
use std::cell::RefCell;

thread_local! {
    /// Where Fio writes what it gives: an event's text, a saved state.
    static INBOX: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    /// What `fio_save` gave, held until the next call.
    static OUTBOX: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

pub fn begin() -> i32 {
    // A panic stops the game: have the console say which.
    std::panic::set_hook(Box::new(|info| {
        let words = info.to_string().replace('\n', " ");
        calls::log(&words.chars().take(1_000).collect::<String>());
    }));
    crate::API_VERSION
}

pub fn alloc(len: i32) -> i32 {
    INBOX.with(|inbox| {
        let mut inbox = inbox.borrow_mut();
        inbox.clear();
        inbox.resize(usize::try_from(len).unwrap_or(0), 0);
        inbox.as_mut_ptr() as usize as i32
    })
}

/// Room larger than this (a loaded state) is given back after use.
const HELD: usize = 1 << 16;

/// The first `len` bytes of what Fio wrote. They are taken out for as long
/// as the game looks at them, then put back to be used again.
fn with_inbox<R>(len: usize, f: impl FnOnce(&[u8]) -> R) -> R {
    let bytes = INBOX.with(|inbox| std::mem::take(&mut *inbox.borrow_mut()));
    let answer = f(bytes.get(..len).unwrap_or(&[]));
    if bytes.capacity() <= HELD {
        INBOX.with(|inbox| *inbox.borrow_mut() = bytes);
    }
    answer
}

fn size(len: i32) -> usize {
    usize::try_from(len).unwrap_or(0)
}

pub struct Entry<G>(RefCell<Option<G>>);

impl<G> Default for Entry<G> {
    fn default() -> Self {
        Self(RefCell::new(None))
    }
}

impl<G: Game> Entry<G> {
    fn with<R>(&self, f: impl FnOnce(&mut G) -> R) -> R {
        f(self.0.borrow_mut().get_or_insert_with(G::default))
    }

    pub fn start(&self) {
        self.with(|game| game.start(&Fio(())));
    }

    pub fn tick(&self, dt: f64) {
        // Fio has taken what was saved.
        OUTBOX.with(|outbox| drop(outbox.take()));
        self.with(|game| game.tick(&Fio(()), dt));
    }

    pub fn event(&self, [kind, who, by, name, value]: [i32; 5]) {
        let (name, value) = (size(name), size(value));
        with_inbox(name + value, |text| {
            let text = |range| {
                text.get(range)
                    .and_then(|t| std::str::from_utf8(t).ok())
                    .unwrap_or("")
            };
            let (name, value) = (text(0..name), text(name..name + value));
            self.with(|game| match kind {
                1 => game.output(&Fio(()), Object(who), name, value, Object(by)),
                2 | 3 => game.key(&Fio(()), Object(who), name, kind == 2),
                _ => {}
            });
        });
    }

    pub fn before_hit(
        &self,
        [victim, attacker, kind, len]: [i32; 4],
        [damage, health, x, y, z]: [f64; 5],
    ) -> f64 {
        with_inbox(size(len), |weapon| {
            let hit = Hit {
                victim: Object(victim),
                attacker: Object(attacker),
                kind: match kind {
                    1 => HitKind::Bullet,
                    2 => HitKind::Melee,
                    3 => HitKind::Projectile,
                    4 => HitKind::Explosion,
                    5 => HitKind::Impact,
                    6 => HitKind::Fall,
                    7 => HitKind::Crush,
                    8 => HitKind::Trigger,
                    9 => HitKind::Fluid,
                    10 => HitKind::Command,
                    _ => HitKind::Other,
                },
                weapon: std::str::from_utf8(weapon).unwrap_or(""),
                damage,
                health,
                from: [x, y, z],
            };
            self.with(|game| game.before_hit(&hit))
        })
    }

    pub fn save(&self) -> i64 {
        let packed = |state: &[u8]| (state.as_ptr() as usize as i64) << 32 | state.len() as i64;
        // The last one's room first.
        OUTBOX.with(|outbox| drop(outbox.take()));
        self.with(|game| match game.save() {
            // Still the game's when this returns, which is when Fio copies
            // it, before anything else is called.
            Cow::Borrowed(state) => packed(state),
            Cow::Owned(state) => OUTBOX.with(|outbox| {
                let mut outbox = outbox.borrow_mut();
                *outbox = state;
                packed(&outbox)
            }),
        })
    }

    pub fn help(&self, len: i32) -> i64 {
        let answer = with_inbox(size(len), |job| self.with(|game| game.help(job)));
        OUTBOX.with(|outbox| {
            let mut outbox = outbox.borrow_mut();
            *outbox = answer;
            (outbox.as_ptr() as usize as i64) << 32 | outbox.len() as i64
        })
    }

    pub fn helped(&self, helper: i32, len: i32) {
        with_inbox(size(len), |answer| {
            self.with(|game| game.helped(&Fio(()), helper as u32, answer));
        });
    }

    pub fn load(&self, len: i32) {
        with_inbox(size(len), |state| {
            // (Fio loads into a game that is on as well.)
            self.with(|game| {
                *game = G::default();
                game.load(&Fio(()), state);
            })
        });
    }
}

#[cfg(test)]
pub fn fill(bytes: &[u8]) {
    alloc(bytes.len() as i32);
    INBOX.with(|inbox| inbox.borrow_mut().copy_from_slice(bytes));
}
