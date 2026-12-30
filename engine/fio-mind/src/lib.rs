//! What any mind in a game goes by, as plain sums: the monsters of the
//! engine (`fio_ai::mindful`) and the bots of a game's own code (the
//! Multiplayer example) think with the same ones.
//!
//! Time is in ticks, 60 a second, of whatever clock its owner keeps. Nothing
//! here draws a random number or looks at a clock: whoever asks says so, and
//! the answers are the same on every machine.

pub type P3 = [f64; 3];

/// Ticks for which somebody seen a moment ago is not lost from view.
pub const KEEPS: u32 = 60;
/// After so many it no longer matters where somebody was.
pub const FADES: u32 = 600;
/// So long it takes to get to a place at the most; after that it is let be.
pub const PATIENCE: u32 = 20 * KEEPS;

/// Somebody was there then.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Last {
    pub at: P3,
    pub tick: u32,
}

impl Last {
    /// Whether it is no longer than `ago` ticks back.
    pub fn within(&self, tick: u32, ago: u32) -> bool {
        tick.saturating_sub(self.tick) <= ago
    }

    /// How much it still means, 1 now to 0 once it has faded.
    pub fn means(&self, tick: u32) -> f32 {
        1.0 - (tick.saturating_sub(self.tick) as f32 / FADES as f32).min(1.0)
    }

    /// Whether who looks for them there, and is there, may take it that they
    /// are gone: they would have been seen by now.
    pub fn is_over(&self, tick: u32) -> bool {
        self.tick + KEEPS < tick
    }
}

/// 0 up to `from`, 1 from `to` on, and evenly between.
pub fn rises(v: f32, from: f32, to: f32) -> f32 {
    ((v - from) / (to - from)).clamp(0.0, 1.0)
}

/// 1 up to `from`, 0 from `to` on.
pub fn falls(v: f32, from: f32, to: f32) -> f32 {
    1.0 - rises(v, from, to)
}

/// Whether a shot fired now meets: who has had somebody in view for `since`
/// ticks and takes `reacts` to react, whose luck is `luck` (0 to 1), and who
/// meets with the share `aim` of its shots.
pub fn meets(since: u32, reacts: u32, luck: f32, aim: f32) -> bool {
    since >= reacts && luck < aim
}

/// How well somebody can be seen where it is so light (0 dark to 1): the
/// share of the usual distance. Whoever stands right there is seen anyway.
pub fn seen_in(light: f64) -> f64 {
    const DARK: f64 = 0.2;
    DARK + (1.0 - DARK) * light.clamp(0.0, 1.0)
}

/// Where to look round next, of the places `been` has a tick for (0: not
/// yet), and since when it is off to one (`goes`): one it was not at lately.
/// `near` says whether it is there now. Of those that will do, `chance` (0 up
/// to 1) picks; with 0 it is the first.
pub fn explore(
    been: &mut [u32],
    goes: &mut Option<(usize, u32)>,
    tick: u32,
    near: impl Fn(usize) -> bool,
    chance: f64,
) -> Option<usize> {
    if let Some((spot, since)) = *goes {
        if !near(spot) && tick < since + PATIENCE {
            return Some(spot);
        }
        been[spot] = tick.max(1);
    }
    let mut all: Vec<usize> = (0..been.len()).filter(|&s| !near(s)).collect();
    all.sort_by_key(|&s| (been[s], s));
    let new = all.iter().filter(|&&s| been[s] == 0).count();
    let some = new.max(all.len().div_ceil(3));
    let spot = *all.get((chance * some as f64) as usize)?;
    *goes = Some((spot, tick));
    Some(spot)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_seen_fades() {
        let last = Last {
            at: [0.0; 3],
            tick: 100,
        };
        assert!(last.within(160, KEEPS) && !last.within(161, KEEPS));
        assert_eq!((last.means(100), last.means(400)), (1.0, 0.5));
        assert_eq!(last.means(100 + 2 * FADES), 0.0);
        assert!(!last.is_over(160) && last.is_over(161));
    }

    #[test]
    fn the_dark_hides_but_never_wholly() {
        assert_eq!((seen_in(0.0), seen_in(1.0), seen_in(7.0)), (0.2, 1.0, 1.0));
        assert!(seen_in(0.3) < seen_in(0.6));
    }

    #[test]
    fn all_places_get_their_turn_and_one_out_of_reach_is_let_be() {
        let (mut been, mut goes) = ([0; 4], None);
        let mut at = usize::MAX;
        let mut went = Vec::new();
        for tick in 1..=4 {
            at = explore(&mut been, &mut goes, tick, |s| s == at, 0.0).unwrap();
            went.push(at);
        }
        assert_eq!(went, [0, 1, 2, 3]);
        let stays = explore(&mut been, &mut goes, 4 + PATIENCE - 1, |_| false, 0.0);
        assert_eq!(stays, Some(3));
        let next = explore(&mut been, &mut goes, 4 + PATIENCE, |_| false, 0.0);
        assert_eq!(next, Some(0));
        assert_eq!(explore(&mut [], &mut None, 1, |_| false, 0.5), None);
    }
}
