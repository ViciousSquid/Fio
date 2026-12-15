//! The simulation thread: Play's ticks run beside the frame, not inside it.
//!
//! Ownership moves, nothing is shared: the frame hands the World and the
//! PlaySession to the thread with the time to advance ([`SimThread::send`]),
//! builds its UI and submits the GPU frame meanwhile, and takes them back
//! at the start of the next frame ([`SimThread::collect`]) to read the
//! journals and publish. No lock is taken on either side; the only waits
//! are the two channel hand-offs, and the collect normally finds the work
//! already done.
//!
//! The ticks are the same calls the frame made before (`advance`), on the
//! same inputs, so the simulation's result does not depend on which thread
//! runs it. A panic inside a tick is caught: the World and the session come
//! back with the message, so the app can end Play instead of losing the map.

use crate::session::{Held, PlaySession};
use fio_world::World;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::thread::JoinHandle;
use std::time::Instant;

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

pub struct SimThread {
    jobs: Option<Sender<Job>>,
    done: Receiver<Done>,
    thread: Option<JoinHandle<()>>,
    away: bool,
}

impl SimThread {
    /// Start the thread (idle until a job arrives).
    pub fn new() -> Self {
        let (jobs, rx) = channel::<Job>();
        let (tx, done) = channel::<Done>();
        let thread = std::thread::Builder::new()
            .name("fio-sim".into())
            .spawn(move || {
                for job in rx {
                    if tx.send(run(job)).is_err() {
                        break;
                    }
                }
            })
            .expect("spawn the simulation thread");
        Self {
            jobs: Some(jobs),
            done,
            thread: Some(thread),
            away: false,
        }
    }

    /// Whether the World and session are on the thread now.
    pub fn away(&self) -> bool {
        self.away
    }

    /// Hand the World and session over to advance by `elapsed`. Panics if a
    /// job is already out (collect it first).
    pub fn send(&mut self, job: Job) {
        assert!(!self.away, "a simulation job is already running");
        let jobs = self.jobs.as_ref().expect("simulation thread running");
        // The thread only ends when this handle drops, so the send succeeds.
        jobs.send(job).ok().expect("simulation thread alive");
        self.away = true;
    }

    /// Take the World and session back, waiting for the ticks if they are
    /// still running; `None` when nothing was out.
    pub fn collect(&mut self) -> Option<Done> {
        if !self.away {
            return None;
        }
        self.away = false;
        // `run` catches panics, so the thread always answers.
        Some(self.done.recv().expect("simulation thread answers"))
    }
}

impl Default for SimThread {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for SimThread {
    fn drop(&mut self) {
        self.jobs = None; // ends the thread's loop
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn run(job: Job) -> Done {
    let Job {
        mut world,
        mut session,
        elapsed,
        held,
    } = job;
    let t0 = Instant::now();
    let result = catch_unwind(AssertUnwindSafe(|| session.advance(&mut world, elapsed, held)));
    let seconds = t0.elapsed().as_secs_f64();
    let (ticks, panic) = match result {
        Ok(n) => (n, None),
        Err(e) => {
            let msg = e
                .downcast_ref::<&str>()
                .map(|s| s.to_string())
                .or_else(|| e.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "simulation tick panicked".into());
            (0, Some(msg))
        }
    };
    Done {
        world,
        session,
        ticks,
        seconds,
        panic,
    }
}

// The hand-off needs both to move between threads.
const _: () = {
    const fn send<T: Send>() {}
    send::<World>();
    send::<PlaySession>();
};
