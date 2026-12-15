//! The World's owner thread: work on the World runs beside the frame, not
//! inside it.
//!
//! Ownership moves, nothing is shared: the frame hands the state (the World
//! and whatever owns it) to the thread with the work to do
//! ([`Owner::send`]), builds its UI and submits the GPU frame meanwhile,
//! and takes the state back ([`Owner::collect`]) to read the journals and
//! publish. No lock is taken on either side; the only waits are the two
//! channel hand-offs, and the collect normally finds the work already done.
//!
//! The work is the same call the frame would make inline, on the same
//! inputs, so its result does not depend on which thread runs it. A panic
//! inside it is caught: the state comes back with the message, so the app
//! can recover instead of losing the map.
//!
//! [`SimThread`] is Play's use: the World and the PlaySession, advanced by
//! a frame's time. The app's editor uses [`Owner`] with the editor itself
//! (which owns the World) and the frame's commands.

use crate::session::{Held, PlaySession};
use fio_world::World;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::thread::JoinHandle;
use std::time::Instant;

/// The state back from the owner thread, with what the work reported.
pub struct Back<S, R> {
    pub state: S,
    /// What the work returned; `None` when it panicked.
    pub report: Option<R>,
    /// Wall time the work took on the thread.
    pub seconds: f64,
    /// The work panicked: its message (the state may be mid-change).
    pub panic: Option<String>,
}

/// A thread that owns `S` while it does work `W` on it, reporting `R`.
pub struct Owner<S: Send + 'static, W: Send + 'static, R: Send + 'static> {
    jobs: Option<Sender<(S, W)>>,
    done: Receiver<Back<S, R>>,
    thread: Option<JoinHandle<()>>,
    away: bool,
}

impl<S: Send + 'static, W: Send + 'static, R: Send + 'static> Owner<S, W, R> {
    /// Start the thread `name` (idle until work arrives); `run` does the
    /// work.
    pub fn new(name: &str, run: fn(&mut S, W) -> R) -> Self {
        let (jobs, rx) = channel::<(S, W)>();
        let (tx, done) = channel::<Back<S, R>>();
        let thread = std::thread::Builder::new()
            .name(name.into())
            .spawn(move || {
                for (state, work) in rx {
                    if tx.send(work_on(state, work, run)).is_err() {
                        break;
                    }
                }
            })
            .expect("spawn the owner thread");
        Self {
            jobs: Some(jobs),
            done,
            thread: Some(thread),
            away: false,
        }
    }

    /// Whether the state is on the thread now.
    pub fn away(&self) -> bool {
        self.away
    }

    /// Hand `state` over to do `work` on. Panics if work is already out
    /// (collect it first).
    pub fn send(&mut self, state: S, work: W) {
        assert!(!self.away, "the owner thread already has the state");
        let jobs = self.jobs.as_ref().expect("owner thread running");
        // The thread only ends when this handle drops, so the send succeeds.
        jobs.send((state, work)).ok().expect("owner thread alive");
        self.away = true;
    }

    /// Take the state back, waiting for the work if it is still running;
    /// `None` when nothing was out.
    pub fn collect(&mut self) -> Option<Back<S, R>> {
        if !self.away {
            return None;
        }
        self.away = false;
        // `work_on` catches panics, so the thread always answers.
        Some(self.done.recv().expect("owner thread answers"))
    }
}

impl<S: Send + 'static, W: Send + 'static, R: Send + 'static> Drop for Owner<S, W, R> {
    fn drop(&mut self) {
        self.jobs = None; // ends the thread's loop
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Do `work` on `state` as the thread does (panics caught): also what an
/// app calls to do the same work inline.
pub fn work_on<S, W, R>(mut state: S, work: W, run: fn(&mut S, W) -> R) -> Back<S, R> {
    fio_prof::scope!("owner work");
    let t0 = Instant::now();
    let result = catch_unwind(AssertUnwindSafe(|| run(&mut state, work)));
    let seconds = t0.elapsed().as_secs_f64();
    let (report, panic) = match result {
        Ok(r) => (Some(r), None),
        Err(e) => {
            let msg = e
                .downcast_ref::<&str>()
                .map(|s| s.to_string())
                .or_else(|| e.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "the owner thread's work panicked".into());
            (None, Some(msg))
        }
    };
    Back { state, report, seconds, panic }
}

/// Ticks to run: what the frame hands over.
pub struct Job {
    pub world: World,
    pub session: PlaySession,
    /// Real seconds to advance (`PlaySession::advance`).
    pub elapsed: f64,
    pub held: Held,
}

/// The work done: the World and session back, with what happened.
pub struct Done {
    pub world: World,
    pub session: PlaySession,
    /// Ticks the advance ran.
    pub ticks: u32,
    /// Wall time the ticks took on the simulation thread.
    pub seconds: f64,
    /// A tick panicked: its message (the World may be mid-tick).
    pub panic: Option<String>,
}

/// Play's ticks on their own thread: an [`Owner`] of the World and the
/// session.
pub struct SimThread(Owner<(World, PlaySession), (f64, Held), u32>);

fn advance(state: &mut (World, PlaySession), (elapsed, held): (f64, Held)) -> u32 {
    let (world, session) = state;
    session.advance(world, elapsed, held)
}

impl SimThread {
    /// Start the thread (idle until a job arrives).
    pub fn new() -> Self {
        SimThread(Owner::new("fio-sim", advance))
    }

    /// Whether the World and session are on the thread now.
    pub fn away(&self) -> bool {
        self.0.away()
    }

    /// Hand the World and session over to advance by `elapsed`. Panics if a
    /// job is already out (collect it first).
    pub fn send(&mut self, job: Job) {
        self.0.send((job.world, job.session), (job.elapsed, job.held));
    }

    /// Take the World and session back, waiting for the ticks if they are
    /// still running; `None` when nothing was out.
    pub fn collect(&mut self) -> Option<Done> {
        let back = self.0.collect()?;
        let (world, session) = back.state;
        Some(Done {
            world,
            session,
            ticks: back.report.unwrap_or(0),
            seconds: back.seconds,
            panic: back.panic,
        })
    }
}

impl Default for SimThread {
    fn default() -> Self {
        Self::new()
    }
}

// The hand-off needs both to move between threads.
const _: () = {
    const fn send<T: Send>() {}
    send::<World>();
    send::<PlaySession>();
};
