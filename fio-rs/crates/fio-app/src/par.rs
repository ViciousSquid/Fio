//! Bulk work on every core, with the results in input order.
//!
//! For the one-off loads (a map's textures, brush meshes, sprite images),
//! never for per-frame work: a call spawns scoped threads (tens of
//! microseconds), which only pays off over milliseconds of work. Workers
//! take the next item from a shared counter, so a slow item does not hold
//! up a fixed chunk; the results are put back in input order, so the output
//! is the same whatever the number of cores or the scheduling.

use std::sync::atomic::{AtomicUsize, Ordering};

/// `f` over `items` on every core; `out[i] == f(&items[i])`. Fewer than
/// `serial_below` items run on this thread.
pub fn map<T: Sync, R: Send>(items: &[T], serial_below: usize, f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    if items.len() < serial_below.max(2) || cores == 1 {
        return items.iter().map(f).collect();
    }
    let workers = cores.min(items.len());
    let next = AtomicUsize::new(0);
    let parts: Vec<Vec<(usize, R)>> = std::thread::scope(|s| {
        let handles: Vec<_> = (0..workers)
            .map(|_| {
                s.spawn(|| {
                    let mut got = Vec::new();
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        let Some(item) = items.get(i) else { break };
                        got.push((i, f(item)));
                    }
                    got
                })
            })
            .collect();
        // A worker's panic is the caller's (as `f` on this thread would be).
        handles
            .into_iter()
            .map(|h| h.join().unwrap_or_else(|e| std::panic::resume_unwind(e)))
            .collect()
    });
    let mut slots: Vec<Option<R>> = (0..items.len()).map(|_| None).collect();
    for (i, r) in parts.into_iter().flatten() {
        slots[i] = Some(r);
    }
    slots.into_iter().map(|r| r.expect("every item mapped")).collect()
}

/// `f` over owned `items` on every core, in input order (each item is moved
/// to the worker that takes it).
pub fn map_owned<T: Send, R: Send>(items: Vec<T>, serial_below: usize, f: impl Fn(T) -> R + Sync) -> Vec<R> {
    let cells: Vec<std::sync::Mutex<Option<T>>> = items.into_iter().map(|t| std::sync::Mutex::new(Some(t))).collect();
    map(&cells, serial_below, |c| {
        let t = c.lock().unwrap_or_else(|e| e.into_inner()).take().expect("taken once");
        f(t)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn results_keep_input_order() {
        let items: Vec<u64> = (0..10_000).collect();
        let out = map(&items, 1, |&x| x * x);
        assert!(out.iter().enumerate().all(|(i, &y)| y == (i as u64) * (i as u64)));
        let owned = map_owned(items.iter().map(|x| x.to_string()).collect(), 1, |s| s.len());
        assert_eq!(owned.len(), 10_000);
        assert_eq!(owned[9999], 4);
    }

    #[test]
    fn small_inputs_run_here() {
        let id = std::thread::current().id();
        let out = map(&[1, 2, 3], 64, |_| std::thread::current().id() == id);
        assert_eq!(out, vec![true; 3]);
    }

    #[test]
    #[should_panic(expected = "boom")]
    fn a_worker_panic_reaches_the_caller() {
        let items: Vec<u32> = (0..100).collect();
        map(&items, 1, |&x| if x == 57 { panic!("boom") } else { x });
    }
}
