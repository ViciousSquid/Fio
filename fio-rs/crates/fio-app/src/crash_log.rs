//! A crash log on disk (`editor/crash_log.py`), for builds with no console
//! to print to: every panic, on any thread, is appended to `fio_crash.log`
//! beside settings.ini; and what no panic hook sees (a crash inside a GPU
//! driver) leaves its stack in `fio_fault.log`.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const LOG_NAME: &str = "fio_crash.log";
pub const FAULT_LOG_NAME: &str = "fio_fault.log";
/// Past this size the log is moved to `fio_crash.log.1` and begun again.
const MAX_BYTES: u64 = 512 * 1024;

struct Log {
    path: PathBuf,
    /// The last panic written, and how many the same followed it.
    last: String,
    repeats: usize,
}

impl Log {
    /// `record`: one crash, `what` naming it (a repeat of the last is only
    /// counted) and `stack` where it was.
    fn record(&mut self, what: &str, stack: &str, stamp: &str) -> std::io::Result<()> {
        if what == self.last {
            self.repeats += 1;
            return Ok(());
        }
        let repeats = std::mem::take(&mut self.repeats);
        self.last = what.into();
        rotate(&self.path);
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut text = String::new();
        if repeats > 0 {
            text = format!("(the crash above repeated {repeats} more time(s))\n\n");
        }
        text += &format!("--- {stamp} ---\n{what}\n{stack}\n");
        appended(&self.path)?.write_all(text.as_bytes())
    }
}

fn appended(path: &Path) -> std::io::Result<std::fs::File> {
    std::fs::OpenOptions::new().create(true).append(true).open(path)
}

fn rotate(path: &Path) {
    if std::fs::metadata(path).is_ok_and(|m| m.len() > MAX_BYTES) {
        let mut old = path.as_os_str().to_owned();
        old.push(".1");
        let _ = std::fs::rename(path, old);
    }
}

/// Log every panic under `dir`, then pass it on to the hook there was.
pub fn install(dir: &Path) {
    let log = Mutex::new(Log { path: dir.join(LOG_NAME), last: String::new(), repeats: 0 });
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        let what = format!("thread '{}' {info}", thread.name().unwrap_or("?"));
        let stack = std::backtrace::Backtrace::force_capture().to_string();
        let t = crate::local_time::local(std::time::SystemTime::now());
        let (y, mo, d, h, mi, s) = (t.year, t.month, t.day, t.hour, t.minute, t.second);
        let stamp = format!("{y}-{mo:02}-{d:02}T{h:02}:{mi:02}:{s:02}");
        if let Ok(mut log) = log.try_lock() {
            let _ = log.record(&what, &stack, &stamp);
        }
        before(info);
    }));
    #[cfg(any(all(target_os = "linux", target_env = "gnu"), target_os = "macos"))]
    fault::install(&dir.join(FAULT_LOG_NAME));
}

/// `faulthandler`: a fatal signal's stack, with nothing but calls that may
/// be made in a signal handler, then on to whatever handled it before.
#[cfg(any(all(target_os = "linux", target_env = "gnu"), target_os = "macos"))]
mod fault {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;
    use std::sync::OnceLock;

    const SIGNALS: [(i32, &str); 4] = [
        (libc::SIGSEGV, "Segmentation fault\n"),
        (libc::SIGBUS, "Bus error\n"),
        (libc::SIGILL, "Illegal instruction\n"),
        (libc::SIGFPE, "Floating point exception\n"),
    ];
    /// Opened by the handler: a run without a fault leaves no file.
    static LOG: OnceLock<CString> = OnceLock::new();
    static BEFORE: OnceLock<[libc::sigaction; 4]> = OnceLock::new();

    pub fn install(path: &Path) {
        super::rotate(path);
        let Ok(name) = CString::new(path.as_os_str().as_bytes()) else { return };
        let _ = LOG.set(name);
        // SAFETY: `on_fault` has the type a handler with SA_SIGINFO has; the
        // structures are zeroed, which is valid, and live locals. The first
        // `backtrace` loads what it needs, so that the handler loads nothing.
        unsafe {
            let mut frame = [std::ptr::null_mut(); 1];
            libc::backtrace(frame.as_mut_ptr(), 1);
            let mut before: [libc::sigaction; 4] = std::mem::zeroed();
            for ((signal, _), old) in SIGNALS.iter().zip(&mut before) {
                libc::sigaction(*signal, std::ptr::null(), old);
            }
            let _ = BEFORE.set(before);
            let mut ours: libc::sigaction = std::mem::zeroed();
            ours.sa_sigaction = on_fault as *const () as usize;
            ours.sa_flags = libc::SA_SIGINFO | libc::SA_ONSTACK;
            for (signal, _) in SIGNALS {
                libc::sigaction(signal, &ours, std::ptr::null_mut());
            }
        }
    }

    extern "C" fn on_fault(signal: i32, _: *mut libc::siginfo_t, _: *mut libc::c_void) {
        // SAFETY: the name and the buffers are live, and none of these calls
        // allocates or locks.
        unsafe {
            let flags = libc::O_WRONLY | libc::O_CREAT | libc::O_APPEND | libc::O_CLOEXEC;
            let fd = LOG.get().map_or(-1, |p| libc::open(p.as_ptr(), flags, 0o644));
            for (i, (s, name)) in SIGNALS.iter().enumerate() {
                if *s != signal {
                    continue;
                }
                for text in ["Fatal error: ", name] {
                    libc::write(fd, text.as_ptr().cast(), text.len());
                }
                let mut frames = [std::ptr::null_mut(); 64];
                let n = libc::backtrace(frames.as_mut_ptr(), 64);
                libc::backtrace_symbols_fd(frames.as_ptr(), n, fd);
                libc::write(fd, c"\n".as_ptr().cast(), 1);
                // Back in the faulting code, it faults again: to the
                // handler there was (Rust's own, or the default).
                match BEFORE.get() {
                    Some(b) => libc::sigaction(signal, &b[i], std::ptr::null_mut()),
                    None => libc::_exit(128 + signal),
                };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_crash_is_written_once_and_a_full_log_set_aside() {
        let dir = std::env::temp_dir().join(format!("fio-crash-log-{}", std::process::id()));
        let path = dir.join(LOG_NAME);
        let mut log = Log { path: path.clone(), last: String::new(), repeats: 0 };
        for what in ["a", "a", "a", "b"] {
            log.record(what, "  at x", "2026-01-02T03:04:05").unwrap();
        }
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(
            text,
            "--- 2026-01-02T03:04:05 ---\na\n  at x\n(the crash above repeated 2 more time(s))\n\n--- 2026-01-02T03:04:05 ---\nb\n  at x\n"
        );
        std::fs::write(&path, vec![b'x'; MAX_BYTES as usize + 1]).unwrap();
        log.record("c", "", "t").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "--- t ---\nc\n\n");
        assert!(dir.join("fio_crash.log.1").is_file());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
