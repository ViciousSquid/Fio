//! A timeline profiler: what each thread did, when, for how long.
//!
//! Why its own (ARCHITECTURE, "Soma on cores"; Gustafsson, "Parallelizing
//! the physics solver", BSC 2025): parallel work is tuned by looking at a
//! timeline of every thread, where the gaps between jobs show. Off, a
//! [`scope!`] costs one relaxed atomic load. On, each thread records its
//! spans into its own buffer: only that thread writes it, so the lock on
//! it is never contended, except for the moment a viewer takes the spans.
//!
//! ```
//! fio_prof::set_enabled(true);
//! {
//!     fio_prof::scope!("tick");
//!     fio_prof::scope!("monsters");
//! }
//! let threads = fio_prof::take();
//! assert!(threads.iter().any(|t| t.spans.iter().any(|s| s.name == "monsters" && s.depth == 1)));
//! ```
//!
//! Work handed to other threads (`fio_par`) is named after the scope open
//! on the thread that handed it out ([`innermost`]), so a worker's spans
//! read as the stage they belong to.

pub mod count;

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

static ENABLED: AtomicBool = AtomicBool::new(false);
static NEXT_THREAD: AtomicU32 = AtomicU32::new(0);

/// Spans one thread keeps before the oldest are dropped, when nobody
/// takes them (the profiler on, its window closed).
pub const KEEP: usize = 1 << 16;

/// One finished span.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span {
    pub name: &'static str,
    /// Nanoseconds since the profiler's epoch ([`now_ns`]).
    pub start_ns: u64,
    pub end_ns: u64,
    /// Scopes open around it on its thread.
    pub depth: u8,
}

/// The spans one thread finished since they were last taken.
#[derive(Clone, Debug)]
pub struct ThreadSpans {
    /// The thread's name (`fio-par-3`, `main`, ...), or `thread N`.
    pub thread: String,
    /// The order threads first recorded in, for a steady row order.
    pub order: u32,
    pub spans: Vec<Span>,
}

struct ThreadBuf {
    thread: String,
    order: u32,
    spans: Mutex<Vec<Span>>,
}

struct Local {
    buf: Arc<ThreadBuf>,
    open: Vec<&'static str>,
}

thread_local! {
    static LOCAL: RefCell<Option<Local>> = const { RefCell::new(None) };
}

fn registry() -> &'static Mutex<Vec<Arc<ThreadBuf>>> {
    static REG: OnceLock<Mutex<Vec<Arc<ThreadBuf>>>> = OnceLock::new();
    REG.get_or_init(|| Mutex::new(Vec::new()))
}

fn epoch() -> Instant {
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    *EPOCH.get_or_init(Instant::now)
}

/// Nanoseconds since the profiler's epoch (its first use).
pub fn now_ns() -> u64 {
    epoch().elapsed().as_nanos() as u64
}

/// Turn recording on or off. Scopes already open when it turns on are not
/// recorded.
pub fn set_enabled(on: bool) {
    epoch();
    ENABLED.store(on, Ordering::Relaxed);
}

#[inline]
pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

fn with_local<R>(f: impl FnOnce(&mut Local) -> R) -> R {
    LOCAL.with(|cell| {
        let mut slot = cell.borrow_mut();
        let local = slot.get_or_insert_with(|| {
            let order = NEXT_THREAD.fetch_add(1, Ordering::Relaxed);
            let current = std::thread::current();
            let thread = current
                .name()
                .map(str::to_string)
                .unwrap_or_else(|| format!("thread {order}"));
            let buf = Arc::new(ThreadBuf {
                thread,
                order,
                spans: Mutex::new(Vec::new()),
            });
            registry()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(buf.clone());
            Local {
                buf,
                open: Vec::new(),
            }
        });
        f(local)
    })
}

/// The innermost scope open on this thread (`""`: none, or off).
pub fn innermost() -> &'static str {
    if !enabled() {
        return "";
    }
    with_local(|l| l.open.last().copied().unwrap_or(""))
}

/// A span from its creation to its drop. Made by [`scope!`].
#[must_use = "a scope measures until it is dropped"]
pub struct Scope {
    name: &'static str,
    start_ns: u64,
    live: bool,
    /// What is looked at in it is its own ([`count`]; debug builds).
    _counts: count::Stage,
}

impl Scope {
    #[inline]
    pub fn new(name: &'static str) -> Scope {
        let _counts = count::stage(name);
        if !enabled() {
            return Scope {
                name,
                start_ns: 0,
                live: false,
                _counts,
            };
        }
        with_local(|l| l.open.push(name));
        Scope {
            name,
            start_ns: now_ns(),
            live: true,
            _counts,
        }
    }
}

impl Drop for Scope {
    #[inline]
    fn drop(&mut self) {
        if !self.live {
            return;
        }
        let end_ns = now_ns();
        with_local(|l| {
            l.open.pop();
            let span = Span {
                name: self.name,
                start_ns: self.start_ns,
                end_ns,
                depth: l.open.len().min(255) as u8,
            };
            let mut spans = l.buf.spans.lock().unwrap_or_else(|e| e.into_inner());
            if spans.len() >= KEEP {
                spans.drain(..KEEP / 2);
            }
            spans.push(span);
        });
    }
}

/// Measure from here to the end of the enclosing block, as `name`.
#[macro_export]
macro_rules! scope {
    ($name:expr) => {
        let _fio_prof_scope = $crate::Scope::new($name);
    };
}

/// Every thread's spans finished since the last take, in the order the
/// threads first recorded; each thread's in the order they finished.
pub fn take() -> Vec<ThreadSpans> {
    let bufs: Vec<Arc<ThreadBuf>> = registry().lock().unwrap_or_else(|e| e.into_inner()).clone();
    bufs.iter()
        .map(|b| ThreadSpans {
            thread: b.thread.clone(),
            order: b.order,
            spans: std::mem::take(&mut *b.spans.lock().unwrap_or_else(|e| e.into_inner())),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // One test: the switch is global, so tests that flip it would race.
    #[test]
    fn spans_nest_cross_threads_and_cost_nothing_off() {
        set_enabled(false);
        {
            scope!("off");
        }
        set_enabled(true);
        {
            scope!("outer");
            assert_eq!(innermost(), "outer");
            {
                scope!("inner");
                assert_eq!(innermost(), "inner");
            }
            std::thread::Builder::new()
                .name("prof-test-worker".into())
                .spawn(|| {
                    scope!("away");
                })
                .unwrap()
                .join()
                .unwrap();
        }
        let all = take();
        let spans: Vec<Span> = all.iter().flat_map(|t| t.spans.iter().copied()).collect();
        assert!(!spans.iter().any(|s| s.name == "off"));
        let outer = spans.iter().find(|s| s.name == "outer").unwrap();
        let inner = spans.iter().find(|s| s.name == "inner").unwrap();
        assert_eq!((outer.depth, inner.depth), (0, 1));
        assert!(outer.start_ns <= inner.start_ns && inner.end_ns <= outer.end_ns);
        let worker = all.iter().find(|t| t.thread == "prof-test-worker").unwrap();
        assert_eq!(worker.spans[0].name, "away");
        // Taken once: gone.
        assert!(take()
            .iter()
            .all(|t| !t.spans.iter().any(|s| s.name == "outer")));
        set_enabled(false);
    }
}
