//! Helpers: more instances of a game's module, each with a memory of its
//! own, that think on other cores between one tick and the next.
//!
//! What is done here and no more: they are started, given the jobs of a tick
//! when it is over, and waited for when the next begins. When an answer comes
//! does not depend on how fast they were, nor on how many threads there are,
//! and neither does the work each may do, so neither does the play.

use super::limits::{self, cost};
use super::{calls, guarded, reason, Machine};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use wasmi::{Error, Module};

/// A job for a helper, or an answer of one: bytes that mean nothing here.
#[derive(Debug, PartialEq)]
pub struct Message {
    pub helper: u32,
    pub bytes: Vec<u8>,
}

/// One helper's jobs of a tick.
struct Work {
    helper: usize,
    machine: Machine,
    jobs: Vec<Vec<u8>>,
    fuel: u64,
}

struct Done {
    helper: usize,
    /// The helper again and its answers, or why it failed.
    result: Result<(Machine, Vec<Vec<u8>>), String>,
}

/// Why the game has to stop: in what, and why.
pub type Failure = (String, String);

pub struct Helpers {
    /// By number; `None` while at work.
    idle: Vec<Option<Machine>>,
    /// What has been answered and not yet given to the game, by helper.
    answers: Vec<Vec<Vec<u8>>>,
    /// How many are at work on the threads.
    out: usize,
    /// Work for which there is no thread: done when it is waited for.
    in_turn: Vec<Work>,
    threads: Option<Threads>,
}

/// Threads of their own, and not the ones Fio shares out its own work to: a
/// tick waits for the helpers, and must not wait for a thread that in its
/// turn waits for the tick.
struct Threads {
    work: Option<Sender<Work>>,
    done: Receiver<Done>,
    stop: Arc<AtomicBool>,
    handles: Vec<JoinHandle<()>>,
}

impl Threads {
    /// Up to `count`; `None` when the system gives none.
    fn start(count: usize) -> Option<Self> {
        let (work, jobs) = channel::<Work>();
        let (answer, done) = channel();
        let jobs = Arc::new(Mutex::new(jobs));
        let stop = Arc::new(AtomicBool::new(false));
        let handles: Vec<_> = (0..count)
            .map_while(|_| {
                let (jobs, answer, stop) = (jobs.clone(), answer.clone(), stop.clone());
                let run = move || loop {
                    // Held while waiting for work, never while doing it.
                    let next = jobs.lock().unwrap_or_else(PoisonError::into_inner).recv();
                    let Ok(work) = next else { return };
                    if answer.send(think(work, &stop)).is_err() {
                        return;
                    }
                };
                std::thread::Builder::new()
                    .name("fio-game-helper".to_owned())
                    .spawn(run)
                    .ok()
            })
            .collect();
        (!handles.is_empty()).then_some(Self {
            work: Some(work),
            done,
            stop,
            handles,
        })
    }
}

/// None is left behind. The wait is for the job each is in the middle of,
/// which its fuel bounds; those not begun are not begun.
impl Drop for Threads {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.work = None;
        for handle in self.handles.drain(..) {
            let _ = handle.join();
        }
    }
}

/// Do one helper's jobs, in order.
fn think(work: Work, stop: &AtomicBool) -> Done {
    let Work {
        helper,
        mut machine,
        jobs,
        fuel,
    } = work;
    let result = catch_unwind(AssertUnwindSafe(|| {
        let answers = machine.help(&jobs, fuel, stop);
        answers.map(|a| (machine, a)).map_err(|e| reason(&e))
    }));
    Done {
        helper,
        result: result.unwrap_or_else(|_| Err("it broke the interpreter".to_owned())),
    }
}

impl Machine {
    fn help(
        &mut self,
        jobs: &[Vec<u8>],
        fuel: u64,
        stop: &AtomicBool,
    ) -> Result<Vec<Vec<u8>>, Error> {
        let state = self.store.data_mut();
        state.begin(false, limits::LONGEST);
        state.new_tick();
        self.store.set_fuel(fuel)?;
        let mut answers = Vec::with_capacity(jobs.len());
        let mut total = 0;
        for job in jobs {
            if stop.load(Ordering::Relaxed) {
                return Err(Error::new("the game has ended"));
            }
            let Some(help) = self.exports.help else {
                return Err(Error::new("it has no `fio_help`"));
            };
            let at = self.put(&[job])?;
            let packed = help.call(&mut self.store, (at, job.len() as i32))?;
            let answer = self.packed(packed)?;
            total += answer.len();
            if total > limits::HELPER_BYTES {
                return Err(too_much());
            }
            answers.push(answer.to_vec());
        }
        Ok(answers)
    }
}

fn too_much() -> Error {
    Error::new(format!(
        "it answered more than {} bytes in a tick",
        limits::HELPER_BYTES
    ))
}

impl Helpers {
    /// `count` instances of `module`, for a machine of `cores`: Fio's own
    /// work keeps one, and with no other they work in turn.
    pub fn start(module: &Module, count: u32, cores: usize) -> Result<Self, Failure> {
        let idle = (0..count)
            .map(|i| {
                let made = guarded(|| Machine::new(module, limits::HELPER_MEMORY));
                let mut machine = made.map_err(|why| (format!("helper {i}"), why))?;
                machine.store.data_mut().helper = true;
                Ok(Some(machine))
            })
            .collect::<Result<Vec<_>, Failure>>()?;
        let threads = cores.saturating_sub(1).min(idle.len());
        Ok(Self {
            answers: idle.iter().map(|_| Vec::new()).collect(),
            idle,
            out: 0,
            in_turn: Vec::new(),
            threads: Threads::start(threads),
        })
    }

    /// What each thread holds until it has ended, and its owner.
    #[cfg(test)]
    pub fn threads(&self) -> std::sync::Weak<AtomicBool> {
        Arc::downgrade(&self.threads.as_ref().expect("threads").stop)
    }

    pub fn count(&self) -> usize {
        self.idle.len()
    }

    /// Set them to work on the jobs of a tick. The fuel is shared out by how
    /// many helpers there are, not by which of them have work.
    pub fn send(&mut self, jobs: Vec<Message>) {
        let mut each: Vec<Vec<Vec<u8>>> = self.idle.iter().map(|_| Vec::new()).collect();
        for job in jobs {
            if let Some(jobs) = each.get_mut(job.helper as usize) {
                jobs.push(job.bytes);
            }
        }
        let fuel = limits::FUEL_HELPERS / self.count().max(1) as u64;
        for (helper, jobs) in each.into_iter().enumerate() {
            if jobs.is_empty() {
                continue;
            }
            // All are idle: those at work were waited for as the tick began.
            let Some(machine) = self.idle[helper].take() else {
                continue;
            };
            let work = Work {
                helper,
                machine,
                jobs,
                fuel,
            };
            let sender = self.threads.as_ref().and_then(|t| t.work.as_ref());
            let left = match sender {
                Some(sender) => sender.send(work).map_err(|e| e.0).err(),
                None => Some(work),
            };
            match left {
                None => self.out += 1,
                Some(work) => self.in_turn.push(work),
            }
        }
    }

    /// Wait for all that are at work.
    pub fn wait(&mut self) -> Result<(), Failure> {
        let mut done: Vec<Done> = std::mem::take(&mut self.in_turn)
            .into_iter()
            .map(|work| think(work, &AtomicBool::new(false)))
            .collect();
        while self.out > 0 {
            self.out -= 1;
            let next = self.threads.as_ref().and_then(|t| t.done.recv().ok());
            done.push(next.ok_or(("helpers".to_owned(), "their threads ended".to_owned()))?);
        }
        // By number, so that of two that failed it is always the same one.
        done.sort_by_key(|d| d.helper);
        let mut total = 0;
        for Done { helper, result } in done {
            let (machine, answers) = result.map_err(|why| (format!("helper {helper}"), why))?;
            self.idle[helper] = Some(machine);
            total += answers.iter().map(Vec::len).sum::<usize>();
            if total > limits::HELPER_BYTES {
                let why = reason(&too_much()).replace("it answered", "together they answered");
                return Err(("helpers".to_owned(), why));
            }
            self.answers[helper].extend(answers);
        }
        Ok(())
    }

    /// The answers there are, which stay.
    pub fn answers(&self) -> Vec<Message> {
        let each = self.answers.iter().enumerate();
        each.flat_map(|(helper, answers)| {
            answers.iter().map(move |bytes| Message {
                helper: helper as u32,
                bytes: bytes.clone(),
            })
        })
        .collect()
    }

    /// The answers there are, by helper and then by job, which are gone.
    pub fn take_answers(&mut self) -> Vec<Message> {
        let each = self.answers.iter_mut().map(std::mem::take).enumerate();
        each.flat_map(|(helper, answers)| {
            answers.into_iter().map(move |bytes| Message {
                helper: helper as u32,
                bytes,
            })
        })
        .collect()
    }

    /// Answers kept by a saved game: they come before any since.
    pub fn give_back(&mut self, answers: Vec<Message>) {
        let since = self.take_answers();
        for Message { helper, bytes } in answers.into_iter().chain(since) {
            if let Some(answers) = self.answers.get_mut(helper as usize) {
                answers.push(bytes);
            }
        }
    }
}

/// What a saved game keeps of the helpers, after the game's own bytes: the
/// answers it has not been given and the jobs they have not.
///
/// Each is 0 for an answer or 1 for a job, the helper, a length in 4 bytes,
/// and that many bytes; then come how many helpers there were, the length of
/// all that in 4 bytes, and [`MARK`]. Nothing of it is there when nothing is
/// waiting, unless the game's own bytes end in the mark: an empty one is then
/// put after them, so that theirs is not taken for it.
#[derive(Debug, Default, PartialEq)]
pub struct Pending {
    pub count: u8,
    pub answers: Vec<Message>,
    pub jobs: Vec<Message>,
}

const MARK: &[u8; 16] = b"\0fio helpers 1\0\0";
const FOOT: usize = 1 + 4 + MARK.len();
const HEAD: usize = 1 + 1 + 4;
/// The most it can be.
pub const PENDING_BYTES: usize = 2 * (limits::HELPER_BYTES + limits::MESSAGES * HEAD) + FOOT;

impl Pending {
    pub fn write(count: usize, answers: &[Message], jobs: &[Message], state: &mut Vec<u8>) {
        if answers.is_empty() && jobs.is_empty() && !state.ends_with(MARK) {
            return;
        }
        let begun = state.len();
        let bytes: usize = answers
            .iter()
            .chain(jobs)
            .map(|m| HEAD + m.bytes.len())
            .sum();
        state.reserve_exact(bytes + FOOT);
        for (kind, messages) in [(0, answers), (1, jobs)] {
            for Message { helper, bytes } in messages {
                state.extend([kind, *helper as u8]);
                state.extend((bytes.len() as u32).to_le_bytes());
                state.extend(bytes);
            }
        }
        let len = (state.len() - begun) as u32;
        state.push(count as u8);
        state.extend(len.to_le_bytes());
        state.extend(MARK);
    }

    /// The game's own bytes, and what was waiting. Saved games can be edited
    /// by hand: no length in them is believed before it is checked.
    pub fn read(state: &[u8]) -> Result<(&[u8], Self), String> {
        let Some(rest) = state.strip_suffix(MARK) else {
            return Ok((state, Self::default()));
        };
        Self::parse(rest).ok_or_else(|| "what was kept of its helpers is damaged".to_owned())
    }

    fn parse(rest: &[u8]) -> Option<(&[u8], Self)> {
        let (rest, len) = rest.split_last_chunk::<4>()?;
        let (count, rest) = rest.split_last()?;
        let len = usize::try_from(u32::from_le_bytes(*len)).ok()?;
        if len > PENDING_BYTES - FOOT || u32::from(*count) > limits::HELPERS {
            return None;
        }
        let (own, mut rest) = rest.split_at_checked(rest.len().checked_sub(len)?)?;
        let mut read = Self {
            count: *count,
            ..Self::default()
        };
        while !rest.is_empty() {
            let ([kind, helper, a, b, c, d], after) = rest.split_first_chunk::<HEAD>()?;
            let len = usize::try_from(u32::from_le_bytes([*a, *b, *c, *d])).ok()?;
            let (bytes, after) = after.split_at_checked(len)?;
            let list = match kind {
                0 => &mut read.answers,
                1 => &mut read.jobs,
                _ => return None,
            };
            let before: usize = list.iter().map(|m: &Message| m.bytes.len()).sum();
            if helper >= count
                || list.len() >= limits::MESSAGES
                || before + len > limits::HELPER_BYTES
            {
                return None;
            }
            list.push(Message {
                helper: u32::from(*helper),
                bytes: bytes.to_vec(),
            });
            rest = after;
        }
        Some((own, read))
    }
}

/// What starting `count` helpers takes, when one takes `setup` to set up.
pub fn fuel_to_start(count: u32, setup: u64) -> u64 {
    u64::from(count) * (setup + cost::HELPER)
}

/// How many cores there are; the game is never told.
pub fn cores() -> usize {
    std::thread::available_parallelism().map_or(1, usize::from)
}

/// Whether a job may be added to those of the tick.
pub fn has_room(state: &calls::State, len: usize) -> bool {
    let bytes: usize = state.jobs.iter().map(|j| j.bytes.len()).sum();
    state.jobs.len() < limits::MESSAGES && bytes + len <= limits::HELPER_BYTES
}
