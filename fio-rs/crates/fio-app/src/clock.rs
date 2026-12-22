//! The render clocks (the Effects' animations, the water's waves,
//! drifting fog volumes, Advanced's film grain) in a scripted run
//! (`--frames`): the frame count, one tick each, so a capture is the same
//! picture every run. Interactive runs use the wall clock.

use std::sync::atomic::{AtomicU64, Ordering};

/// The scripted time's bits, or `u64::MAX` while the clock is the wall's.
static SCRIPTED: AtomicU64 = AtomicU64::new(u64::MAX);

/// Set the scripted time (seconds) for the frame about to be made.
pub fn set_scripted(seconds: f64) {
    SCRIPTED.store(seconds.to_bits(), Ordering::Relaxed);
}

/// Seconds since `start`: the scripted time when one is set.
pub fn since(start: std::time::Instant) -> f64 {
    match SCRIPTED.load(Ordering::Relaxed) {
        u64::MAX => start.elapsed().as_secs_f64(),
        bits => f64::from_bits(bits),
    }
}

/// Whether this is a scripted run.
pub fn scripted() -> bool {
    SCRIPTED.load(Ordering::Relaxed) != u64::MAX
}
