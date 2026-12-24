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
    #[cfg(any(all(target_os = "linux", target_env = "gnu"), target_os = "macos", windows))]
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

/// The same on Windows: an exception nothing handled (an access violation, a
/// stack overflow, a driver's own) leaves its name, its address and the stack
/// it was raised on, as places in the modules. Nothing here allocates, and it
/// is sparing of stack: after an overflow there are some 20 KB left.
#[cfg(windows)]
mod fault {
    use std::ffi::c_void;
    use std::fmt::Write;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use std::ptr::{null, null_mut};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::OnceLock;

    use windows_sys::Win32::Foundation::{
        CloseHandle, EXCEPTION_ACCESS_VIOLATION, EXCEPTION_ILLEGAL_INSTRUCTION, EXCEPTION_INT_DIVIDE_BY_ZERO, EXCEPTION_IN_PAGE_ERROR,
        EXCEPTION_STACK_OVERFLOW, HANDLE, INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::Storage::FileSystem::{CreateFileW, WriteFile, FILE_APPEND_DATA, FILE_SHARE_READ, OPEN_ALWAYS};
    use windows_sys::Win32::System::Diagnostics::Debug::{
        RtlCaptureStackBackTrace, SetUnhandledExceptionFilter, EXCEPTION_CONTINUE_SEARCH, EXCEPTION_POINTERS, LPTOP_LEVEL_EXCEPTION_FILTER,
    };
    use windows_sys::Win32::System::LibraryLoader::{
        GetModuleFileNameW, GetModuleHandleExW, GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
    };

    /// Opened by the handler: a run without a fault leaves no file.
    static LOG: OnceLock<Vec<u16>> = OnceLock::new();
    static BEFORE: OnceLock<LPTOP_LEVEL_EXCEPTION_FILTER> = OnceLock::new();
    /// One fault is written: not one the writing of it makes.
    static WRITTEN: AtomicBool = AtomicBool::new(false);

    pub fn install(path: &Path) {
        super::rotate(path);
        if LOG.set(path.as_os_str().encode_wide().chain([0]).collect()).is_err() {
            return;
        }
        // SAFETY: `on_fault` has the type of a filter and lives as long as
        // the process.
        let _ = BEFORE.set(unsafe { SetUnhandledExceptionFilter(Some(on_fault)) });
    }

    /// Text straight into a file, by way of a buffer on the stack.
    struct Out {
        file: HANDLE,
        text: [u8; 256],
        len: usize,
    }

    impl Out {
        fn flush(&mut self) {
            let mut written = 0;
            // SAFETY: the buffer and the count are live locals, and the
            // handle is open for as long as this is.
            unsafe { WriteFile(self.file, self.text.as_ptr(), self.len as u32, &mut written, null_mut()) };
            self.len = 0;
        }
    }

    impl Write for Out {
        fn write_str(&mut self, s: &str) -> std::fmt::Result {
            for &b in s.as_bytes() {
                if self.len == self.text.len() {
                    self.flush();
                }
                self.text[self.len] = b;
                self.len += 1;
            }
            Ok(())
        }
    }

    fn name(code: i32) -> &'static str {
        match code {
            EXCEPTION_ACCESS_VIOLATION => "Access violation",
            EXCEPTION_STACK_OVERFLOW => "Stack overflow",
            EXCEPTION_ILLEGAL_INSTRUCTION => "Illegal instruction",
            EXCEPTION_INT_DIVIDE_BY_ZERO => "Integer division by zero",
            EXCEPTION_IN_PAGE_ERROR => "In-page error",
            _ => "Exception",
        }
    }

    /// `at` as a place in its module: `C:\...\driver.dll+0x1a2b`.
    fn place(out: &mut Out, at: *const c_void) -> std::fmt::Result {
        let flags = GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
        let mut module = null_mut();
        let mut path = [0u16; 260];
        // SAFETY: with this flag the name is any address, which is not read;
        // the rest are live locals.
        let len = unsafe {
            match GetModuleHandleExW(flags, at.cast(), &mut module) {
                0 => 0,
                _ => GetModuleFileNameW(module, path.as_mut_ptr(), path.len() as u32),
            }
        };
        if len == 0 {
            return writeln!(out, "{at:p}");
        }
        for c in char::decode_utf16(path[..(len as usize).min(path.len())].iter().copied()) {
            out.write_char(c.unwrap_or('?'))?;
        }
        writeln!(out, "+{:#x}", at as usize - module as usize)
    }

    unsafe extern "system" fn on_fault(info: *const EXCEPTION_POINTERS) -> i32 {
        if !WRITTEN.swap(true, Ordering::SeqCst) {
            // SAFETY: Windows gives a filter a whole record.
            let (code, at) = unsafe {
                let record = (*info).ExceptionRecord;
                ((*record).ExceptionCode, (*record).ExceptionAddress)
            };
            // SAFETY: the name ends in a zero and lives as long as the
            // process; the frames are a live local.
            unsafe {
                let file = LOG.get().map_or(INVALID_HANDLE_VALUE, |p| {
                    CreateFileW(p.as_ptr(), FILE_APPEND_DATA, FILE_SHARE_READ, null(), OPEN_ALWAYS, 0, null_mut())
                });
                if file != INVALID_HANDLE_VALUE {
                    let mut out = Out { file, text: [0; 256], len: 0 };
                    let _ = writeln!(out, "Fatal error: {} ({code:#010x}) at {at:p}", name(code));
                    // On disk before the rest is tried.
                    out.flush();
                    let _ = place(&mut out, at);
                    let mut frames = [null_mut(); 62];
                    let n = RtlCaptureStackBackTrace(0, frames.len() as u32, frames.as_mut_ptr(), null_mut());
                    for at in &frames[..usize::from(n)] {
                        let _ = write!(out, "  ").and_then(|_| place(&mut out, *at));
                    }
                    let _ = out.write_str("\n");
                    out.flush();
                    CloseHandle(file);
                }
            }
        }
        // On to whatever handled it before, or to Windows' own report.
        match BEFORE.get() {
            // SAFETY: it was the process's filter, called as Windows would.
            Some(Some(before)) => unsafe { before(info) },
            _ => EXCEPTION_CONTINUE_SEARCH,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// This test, run again by itself, dies of a bad pointer or of a stack
    /// that never ends; the file says of what.
    #[cfg(any(all(target_os = "linux", target_env = "gnu"), target_os = "macos", windows))]
    #[test]
    fn a_fault_leaves_its_stack() {
        const DIR: &str = "FIO_TEST_FAULT_DIR";
        #[allow(unconditional_recursion)]
        fn deeper(n: u64) -> u64 {
            let here = std::hint::black_box([n; 64]);
            deeper(here[1] + 1) + here[2]
        }
        if let Some(dir) = std::env::var_os(DIR) {
            install(Path::new(&dir));
            if std::env::var_os("FIO_TEST_FAULT_DEEP").is_some() {
                std::process::exit(deeper(1) as i32);
            }
            // SAFETY: it is not; that is what is tested.
            unsafe { std::ptr::without_provenance_mut::<u64>(8).write_volatile(1) };
            std::process::exit(0);
        }
        let dir = std::env::temp_dir().join(format!("fio-fault-log-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (bad, deep) = if cfg!(windows) { ("Access violation", "Stack overflow") } else { ("Segmentation fault", "Segmentation fault") };
        for (kind, says) in [("FIO_TEST_FAULT_BAD", bad), ("FIO_TEST_FAULT_DEEP", deep)] {
            let run = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "crash_log::tests::a_fault_leaves_its_stack", "--test-threads=1"])
                .env(DIR, &dir)
                .env(kind, "1")
                .output()
                .unwrap();
            assert!(!run.status.success());
            let log = dir.join(FAULT_LOG_NAME);
            let text = std::fs::read_to_string(&log).unwrap_or_default();
            // (macOS says a bus error of some.)
            let named = text.starts_with(&format!("Fatal error: {says}")) || (cfg!(target_os = "macos") && text.starts_with("Fatal error: "));
            assert!(named, "{kind}: {text}");
            assert!(text.lines().count() > 3, "{kind}: {text}");
            std::fs::remove_file(&log).unwrap();
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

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
