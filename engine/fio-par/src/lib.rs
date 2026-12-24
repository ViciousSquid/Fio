//! Deterministic data parallelism for Fio's stages (geometry, physics, AI,
//! loading), on one persistent worker pool.
//!
//! The rule (ARCHITECTURE, "Target engine"): a stage's result is
//! bit-identical whatever the number of cores. So this crate offers only
//! operations whose output is fixed by their input order:
//!
//! * [`map`]: `out[i] = f(&items[i])`, collected in index order;
//! * [`for_each_mut`]: `f(i, &mut items[i])`, each row touched by exactly
//!   one call, nothing shared between rows.
//!
//! No reductions: a floating-point sum split across threads depends on the
//! split. A stage that needs one maps in parallel and then folds the
//! results here, in row order.
//!
//! Below `min_parallel` items a stage runs inline on the caller (no
//! hand-off at all), so tick-rate stages pay nothing until there is enough
//! work. [`with_threads`] runs a closure with a pool of a given size, which
//! is how tests hold a stage's 1-thread and N-thread results equal.

use rayon::prelude::*;

mod team;
pub use team::{team, team_size};

/// The name a worker's spans go under: the scope open where the work was
/// handed out (fio_prof), so a timeline reads as the stages.
#[inline]
fn stage() -> &'static str {
    match fio_prof::innermost() {
        "" => "fio_par",
        name => name,
    }
}

/// Whether a stage has only this thread: a one-thread pool, or inside a
/// job of a [`team`].
fn alone() -> bool {
    rayon::current_num_threads() == 1 || team::in_job()
}

/// `f` over `items`, `out[i] = f(&items[i])`. Inline below `min_parallel`
/// items (or on a one-thread pool).
pub fn map<T: Sync, R: Send>(items: &[T], min_parallel: usize, f: impl Fn(&T) -> R + Sync + Send) -> Vec<R> {
    if items.len() < min_parallel.max(2) || alone() {
        return items.iter().map(f).collect();
    }
    let stage = stage();
    items
        .par_iter()
        .map(|t| {
            fio_prof::scope!(stage);
            f(t)
        })
        .collect()
}

/// `f` over owned `items`, in input order.
pub fn map_owned<T: Send, R: Send>(items: Vec<T>, min_parallel: usize, f: impl Fn(T) -> R + Sync + Send) -> Vec<R> {
    if items.len() < min_parallel.max(2) || alone() {
        return items.into_iter().map(f).collect();
    }
    let stage = stage();
    items
        .into_par_iter()
        .map(|t| {
            fio_prof::scope!(stage);
            f(t)
        })
        .collect()
}

/// `f(i, &mut items[i])` for every row; each row is touched by one call.
pub fn for_each_mut<T: Send>(items: &mut [T], min_parallel: usize, f: impl Fn(usize, &mut T) + Sync + Send) {
    if items.len() < min_parallel.max(2) || alone() {
        items.iter_mut().enumerate().for_each(|(i, t)| f(i, t));
        return;
    }
    let stage = stage();
    // On an open team: a few runs of rows a thread, claimed as they come.
    let n = items.len();
    let jobs = n.min(4 * team_size()).min(team::MOST_JOBS);
    struct Rows<T>(*mut T);
    // SAFETY: only used to reach rows no other job reaches (below).
    unsafe impl<T: Send> Sync for Rows<T> {}
    impl<T> Rows<T> {
        fn at(&self, i: usize) -> *mut T {
            // SAFETY: `i` is within the slice this was made from.
            unsafe { self.0.add(i) }
        }
    }
    let rows = Rows(items.as_mut_ptr());
    if team::on_team(jobs, &|k| {
        fio_prof::scope!(stage);
        for i in n * k / jobs..n * (k + 1) / jobs {
            // SAFETY: the jobs' runs are disjoint and within `items`, each
            // job runs once, and `items` is ours until all are done.
            f(i, unsafe { &mut *rows.at(i) });
        }
    }) {
        return;
    }
    items.par_iter_mut().enumerate().for_each(|(i, t)| {
        fio_prof::scope!(stage);
        f(i, t)
    });
}

/// `f(i)` for `0..n`, collected in index order.
pub fn map_range<R: Send>(n: usize, min_parallel: usize, f: impl Fn(usize) -> R + Sync + Send) -> Vec<R> {
    if n < min_parallel.max(2) || alone() {
        return (0..n).map(f).collect();
    }
    let stage = stage();
    (0..n)
        .into_par_iter()
        .map(|i| {
            fio_prof::scope!(stage);
            f(i)
        })
        .collect()
}

/// Run `f` on the background pool: a second pool, separate from the one
/// stages use, for work nobody waits on (textures decoding while the editor
/// runs). Stages called inside `f` run on it too. Foreground stages never
/// queue behind background work; the OS shares the cores between the two.
pub fn background<R: Send>(f: impl FnOnce() -> R + Send) -> R {
    static POOL: std::sync::OnceLock<rayon::ThreadPool> = std::sync::OnceLock::new();
    POOL.get_or_init(|| {
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
        rayon::ThreadPoolBuilder::new()
            .num_threads(cores.saturating_sub(1).max(1))
            .thread_name(|i| format!("fio-bg-{i}"))
            .build()
            .expect("build the background pool")
    })
    .install(f)
}

/// Worker threads stages use from here (the global pool, or the one
/// [`with_threads`] installed).
pub fn threads() -> usize {
    rayon::current_num_threads()
}

/// Run `f` with stages on a pool of `n` threads (1: everything inline).
/// Tests use it to compare a stage's serial and parallel results.
pub fn with_threads<R: Send>(n: usize, f: impl FnOnce() -> R + Send) -> R {
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(n.max(1))
        .thread_name(|i| format!("fio-par-{i}"))
        .build()
        .expect("build a worker pool");
    pool.install(f)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A float-heavy row function whose bits would show any reordering.
    fn row(i: &u32) -> f64 {
        let mut x = *i as f64 * 0.1;
        for k in 0..50 {
            x = (x * 1.000_001 + (k as f64).sin()).fract() + x.sqrt();
        }
        x
    }

    #[test]
    fn serial_and_parallel_give_the_same_bits() {
        let items: Vec<u32> = (0..20_000).collect();
        let one = with_threads(1, || map(&items, 1, row));
        let four = with_threads(4, || map(&items, 1, row));
        let bits = |v: &[f64]| v.iter().map(|f| f.to_bits()).collect::<Vec<_>>();
        assert_eq!(bits(&one), bits(&four));
        let mut a = vec![0.0f64; 5000];
        let mut b = a.clone();
        with_threads(1, || for_each_mut(&mut a, 1, |i, x| *x = row(&(i as u32))));
        with_threads(4, || for_each_mut(&mut b, 1, |i, x| *x = row(&(i as u32))));
        assert_eq!(bits(&a), bits(&b));
        assert_eq!(
            with_threads(3, || map_range(1000, 1, |i| i * 2)),
            (0..1000).map(|i| i * 2).collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_team_runs_every_row_once_stage_after_stage() {
        for threads in [1, 2, 4, 9] {
            let got = with_threads(threads, || {
                team(8, || {
                    assert_eq!(team_size(), threads);
                    let mut v = vec![0u64; 37];
                    for round in 0..3_000u64 {
                        for_each_mut(&mut v, 1, |i, x| *x = x.wrapping_mul(31) + round + i as u64);
                    }
                    v
                })
            });
            let mut want = vec![0u64; 37];
            for round in 0..3_000u64 {
                for (i, x) in want.iter_mut().enumerate() {
                    *x = x.wrapping_mul(31) + round + i as u64;
                }
            }
            assert_eq!(got, want, "{threads} threads");
        }
    }

    /// Opened from outside the pool, by several threads at once, more than
    /// it has workers; stages inside jobs; and a team in a team.
    #[test]
    fn teams_do_not_wait_for_each_other() {
        std::thread::scope(|s| {
            for _ in 0..12 {
                s.spawn(|| {
                    for _ in 0..20 {
                        let mut v = vec![0usize; 16];
                        team(3, || {
                            for_each_mut(&mut v, 1, |_, x| {
                                let mut inner = vec![1usize; 8];
                                for_each_mut(&mut inner, 1, |i, y| *y += i);
                                *x += inner.iter().sum::<usize>();
                            });
                            team(3, || for_each_mut(&mut v, 1, |i, x| *x += i));
                        });
                        assert!(v.iter().enumerate().all(|(i, &x)| x == 36 + i));
                    }
                });
            }
        });
    }

    #[test]
    fn a_panic_on_a_team_reaches_the_caller_and_the_team_goes_on() {
        with_threads(4, || {
            team(3, || {
                let mut v = vec![0; 64];
                let bad = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    for_each_mut(&mut v, 1, |i, _| assert!(i != 40, "boom"));
                }));
                assert!(bad.is_err());
                for_each_mut(&mut v, 1, |i, x| *x = i);
                assert!(v.iter().enumerate().all(|(i, &x)| x == i));
            })
        });
    }

    #[test]
    fn small_stages_stay_on_the_caller() {
        let me = std::thread::current().id();
        let on_caller = with_threads(4, || map(&[1, 2, 3], 64, |_| std::thread::current().id() == me));
        // `install` runs the closure on a pool thread; inline means that one.
        assert!(on_caller.iter().all(|&same| same == on_caller[0]));
    }

    #[test]
    fn background_work_does_not_hold_up_stages() {
        // A long background job is running; a stage still finishes at once.
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let rx = std::sync::Mutex::new(rx);
        let job = std::thread::spawn(move || {
            background(|| {
                map_range(64, 1, |_| {
                    let _ = rx.lock().unwrap().recv_timeout(std::time::Duration::from_millis(50));
                })
            })
        });
        let t = std::time::Instant::now();
        let out = map_range(10_000, 1, |i| i + 1);
        assert_eq!(out[9_999], 10_000);
        assert!(t.elapsed() < std::time::Duration::from_secs(2));
        drop(tx);
        job.join().unwrap();
    }

    #[test]
    #[should_panic(expected = "boom")]
    fn a_row_panic_reaches_the_caller() {
        let items: Vec<u32> = (0..1000).collect();
        with_threads(4, || map(&items, 1, |&x| if x == 777 { panic!("boom") } else { x }));
    }
}
