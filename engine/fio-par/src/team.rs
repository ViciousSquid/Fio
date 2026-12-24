//! Helpers that stay awake: for work that hands out many short stages one
//! after another (a physics step's contacts and its twenty solver passes).
//!
//! Waking a sleeping worker takes tens of microseconds, about as long as
//! such a stage lasts, so handed out one by one through the pool they gain
//! nothing. [`team`] calls its helpers once; until its closure ends they
//! watch for the next stage instead of sleeping (Gustafsson,
//! "Parallelizing the physics solver", BSC 2025, does the same for the
//! length of a solve).
//!
//! The thread that opened the team never waits for a helper to turn up: a
//! stage's jobs are claimed one at a time by whoever is there, it among
//! them, and it only waits for jobs a helper has already begun. So a team
//! on a busy machine, or while others have the helpers, is just the one
//! thread doing the work itself.
//!
//! The helpers are threads of their own, not the pool's: a pool worker
//! waiting for a stage takes up whatever else is queued, and if that were a
//! helper's watch over a team that is waiting for this very worker, neither
//! would end. For the same reason a stage started from inside a team's job
//! runs inline. There are never more than one team needs, asleep between
//! teams, and shared by however many are open.

use std::any::Any;
use std::cell::{Cell, UnsafeCell};
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

/// Looks at the state before a helper lets others have its core in between.
const SPINS: u32 = 2_000;
/// `state`'s lowest 16 bits: the next job; the 16 above, how many there
/// are; the 32 above, the stage's number.
const FIELD: u64 = 0xFFFF;
/// `state` once the team has ended (no stage has this many jobs to go).
const CLOSED: u64 = u64::MAX;
/// Jobs a stage can have.
pub(crate) const MOST_JOBS: usize = 0xFFF0;

type Job<'a> = dyn Fn(usize) + Sync + 'a;

pub(crate) struct Team {
    state: AtomicU64,
    /// Jobs of the stage finished.
    done: AtomicUsize,
    /// The stage's work. Written only by the opener, while no job is
    /// claimed; read only by a thread holding a claim.
    job: UnsafeCell<Option<*const Job<'static>>>,
    panic: Mutex<Option<Box<dyn Any + Send>>>,
    /// The opener and its helpers.
    size: usize,
}

// SAFETY: `job` is handed over by `state` (see `claim` and `run`): the
// opener writes it before the release store that makes claims possible, and
// not again until every claimed job has said it is done. What it points at
// is `Sync`.
unsafe impl Send for Team {}
unsafe impl Sync for Team {}

thread_local! {
    /// The team open on this thread.
    static OPEN: Cell<Option<*const Team>> = const { Cell::new(None) };
    /// Whether this thread is in a team's job.
    static IN_JOB: Cell<bool> = const { Cell::new(false) };
}

/// Whether this thread is in a team's job, where stages run inline.
pub(crate) fn in_job() -> bool {
    IN_JOB.get()
}

/// The helpers and what they are called to.
struct Helpers {
    /// A team once for each helper it can still use.
    calls: Vec<Arc<Team>>,
    threads: usize,
    idle: usize,
}

static HELPERS: Mutex<Helpers> = Mutex::new(Helpers { calls: Vec::new(), threads: 0, idle: 0 });
static CALLED: Condvar = Condvar::new();

fn helpers() -> MutexGuard<'static, Helpers> {
    HELPERS.lock().unwrap_or_else(|p| p.into_inner())
}

/// Call `wanted` helpers to `team`, starting the threads not there yet.
fn call(team: &Arc<Team>, wanted: usize) {
    let mut h = helpers();
    h.calls.retain(|t| !t.closed());
    h.calls.extend(std::iter::repeat_n(team.clone(), wanted));
    while h.threads < wanted && h.idle < h.calls.len() {
        // Without the thread the opener does more of the work.
        let name = format!("fio-team-{}", h.threads);
        if std::thread::Builder::new().name(name).spawn(helper).is_err() {
            break;
        }
        h.threads += 1;
        h.idle += 1;
    }
    drop(h);
    CALLED.notify_all();
}

/// A helper thread's life (it counts as idle from before it starts).
fn helper() {
    let mut h = helpers();
    loop {
        match h.calls.pop() {
            Some(team) => {
                h.idle -= 1;
                drop(h);
                team.help();
                h = helpers();
                h.idle += 1;
            }
            None => h = CALLED.wait(h).unwrap_or_else(|p| p.into_inner()),
        }
    }
}

impl Team {
    fn closed(&self) -> bool {
        self.state.load(Ordering::Acquire) == CLOSED
    }

    /// One job of the stage on now, if any is left to begin.
    fn claim(&self) -> Option<usize> {
        let mut now = self.state.load(Ordering::Acquire);
        loop {
            let (next, jobs) = (now & FIELD, (now >> 16) & FIELD);
            if now == CLOSED || next >= jobs {
                return None;
            }
            // The stage's number is part of what is compared: a claim
            // cannot land in a later stage.
            match self.state.compare_exchange_weak(now, now + 1, Ordering::AcqRel, Ordering::Acquire) {
                Ok(_) => return Some(next as usize),
                Err(seen) => now = seen,
            }
        }
    }

    /// Do jobs until none is left to begin.
    fn work(&self) {
        while let Some(k) = self.claim() {
            // SAFETY: a job is claimed and not done, so `run` has not
            // returned: `job` is set, and what it points at is alive.
            let job = unsafe { &*(*self.job.get()).unwrap() };
            IN_JOB.set(true);
            let ended = catch_unwind(AssertUnwindSafe(|| job(k)));
            IN_JOB.set(false);
            if let Err(e) = ended {
                self.panic.lock().unwrap_or_else(|p| p.into_inner()).get_or_insert(e);
            }
            self.done.fetch_add(1, Ordering::Release);
        }
    }

    /// A helper's whole time in the team.
    fn help(&self) {
        let mut spins = 0;
        while !self.closed() {
            let before = self.state.load(Ordering::Relaxed);
            self.work();
            if self.state.load(Ordering::Relaxed) != before {
                spins = 0;
            }
            wait(&mut spins);
        }
    }

    /// `job(k)` for `0..jobs`, on whoever is there; back when all are done.
    fn run(&self, jobs: usize, job: &Job<'_>) {
        assert!(jobs <= MOST_JOBS);
        if jobs == 0 {
            return;
        }
        let stage = (self.state.load(Ordering::Relaxed) >> 32).wrapping_add(1) & 0x7FFF_FFFF;
        self.done.store(0, Ordering::Relaxed);
        // SAFETY: every job of the last stage is done, so nobody reads
        // `job`; this one outlives its claims, as `run` waits for them all
        // (jobs' panics are caught, so nothing leaves before that).
        unsafe {
            *self.job.get() = Some(std::mem::transmute::<*const Job<'_>, *const Job<'static>>(job));
        }
        self.state.store(stage << 32 | (jobs as u64) << 16, Ordering::Release);
        self.work();
        let mut spins = 0;
        while self.done.load(Ordering::Acquire) < jobs {
            wait(&mut spins);
        }
        if let Some(e) = self.panic.lock().unwrap_or_else(|p| p.into_inner()).take() {
            resume_unwind(e);
        }
    }
}

#[inline]
fn wait(spins: &mut u32) {
    if *spins < SPINS {
        *spins += 1;
        std::hint::spin_loop();
    } else {
        std::thread::yield_now();
    }
}

/// Run `f` here, on this thread, with up to `helpers` helpers (no more than
/// the pool has other workers) kept awake for it: [`for_each_mut`](crate::for_each_mut) inside `f` hands its items
/// to them at next to no cost. The helpers' cores are busy until `f` ends,
/// so only for work of a few milliseconds that needs them throughout. On a
/// one-thread pool, or inside another team, just `f()`.
///
/// Only `for_each_mut` uses the team; the other stages go to the pool.
pub fn team<R>(helpers: usize, f: impl FnOnce() -> R) -> R {
    let helpers = helpers.min(rayon::current_num_threads() - 1);
    if helpers == 0 || OPEN.get().is_some() || in_job() {
        return f();
    }
    let team = Arc::new(Team {
        state: AtomicU64::new(0),
        done: AtomicUsize::new(0),
        job: UnsafeCell::new(None),
        size: helpers + 1,
        panic: Mutex::new(None),
    });
    call(&team, helpers);
    /// Closes the team however `f` ends.
    struct Close(Arc<Team>);
    impl Drop for Close {
        fn drop(&mut self) {
            OPEN.set(None);
            self.0.state.store(CLOSED, Ordering::Release);
        }
    }
    OPEN.set(Some(Arc::as_ptr(&team)));
    let _close = Close(team);
    f()
}

/// Threads a stage started here shares its work between, if only an open
/// [`team`] is to be used for it: 1 with none, or inside one of its jobs.
pub fn team_size() -> usize {
    match OPEN.get() {
        // SAFETY: as in `on_team`.
        Some(team) if !in_job() => unsafe { (*team).size },
        _ => 1,
    }
}

/// `job(k)` for `0..jobs` on the team open on this thread; `false`, and
/// nothing done, if none is.
pub(crate) fn on_team(jobs: usize, job: &Job<'_>) -> bool {
    let Some(team) = OPEN.get() else {
        return false;
    };
    // SAFETY: `team` holds it (in `Close`) for as long as it is in `OPEN`,
    // and `f`, which we are inside of, has not returned.
    unsafe { &*team }.run(jobs, job);
    true
}
