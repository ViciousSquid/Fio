//! What the operating system asks of Fio, and how it names keys.
//!
//! macOS: the application menu is winit's (About, Services, Hide, Quit).
//! Its Quit, the Dock's and a log-out all end the program at once unless
//! the application's delegate says otherwise, and a file opened from Finder
//! (or dropped on the Dock icon) goes to the delegate too; winit's answers
//! neither. [`listen`] adds the two answers to it: what was asked waits in
//! a queue ([`asked`]) for the editor's next frame, which asks about
//! unsaved changes first.
//!
//! As Qt has it, Ctrl in a shortcut is the Command key there.

use std::borrow::Cow;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

/// One thing asked of the program from outside its window.
#[derive(Clone, Debug, PartialEq)]
pub enum Asked {
    Quit,
    Open(PathBuf),
}

/// A shortcut as this system writes it: `Ctrl+Shift+S` is ⇧⌘S on a Mac.
pub fn shown_keys(keys: &str) -> Cow<'_, str> {
    if cfg!(target_os = "macos") {
        Cow::Owned(mac_keys(keys))
    } else {
        Cow::Borrowed(keys)
    }
}

/// [`shown_keys`] for a Mac, in Qt's order (`NativeText`), but in words:
/// Fio's fonts have no ⌃ and ⌥.
fn mac_keys(keys: &str) -> String {
    let mut rest = keys;
    let mut held = [false; 4];
    'mods: loop {
        for (k, name) in ["Meta+", "Alt+", "Shift+", "Ctrl+"].into_iter().enumerate() {
            if let Some(r) = rest.strip_prefix(name).filter(|r| !r.is_empty()) {
                (held[k], rest) = (true, r);
                continue 'mods;
            }
        }
        break;
    }
    let mods = ["Control+", "Option+", "Shift+", "Cmd+"].iter().zip(held).filter(|(_, h)| *h).map(|(s, _)| *s);
    mods.chain([rest]).collect()
}

/// Open a file with the program the system has for it.
pub fn open_file(path: &std::path::Path) {
    #[cfg(target_os = "macos")]
    let run = std::process::Command::new("open").arg(path).spawn();
    #[cfg(windows)]
    let run = std::process::Command::new("explorer").arg(path).spawn();
    #[cfg(not(any(target_os = "macos", windows)))]
    let run = std::process::Command::new("xdg-open").arg(path).spawn();
    wait_for(run);
}

/// Show a file in the system's window of its folder.
pub fn show_in_folder(path: &std::path::Path) {
    #[cfg(target_os = "macos")]
    let run = std::process::Command::new("open").arg("-R").arg(path).spawn();
    #[cfg(windows)]
    let run = {
        use std::os::windows::process::CommandExt;
        // (Explorer takes the quotes round the path alone.)
        let select = format!("/select,\"{}\"", path.display());
        std::process::Command::new("explorer").raw_arg(select).spawn()
    };
    #[cfg(not(any(target_os = "macos", windows)))]
    let run = std::process::Command::new("xdg-open").arg(path.parent().unwrap_or(path)).spawn();
    wait_for(run);
}

fn wait_for(run: std::io::Result<std::process::Child>) {
    match run {
        Ok(mut child) => drop(std::thread::spawn(move || child.wait())),
        Err(e) => eprintln!("fio-app: could not open it: {e}"),
    }
}

/// Whether Fio may be ended at once: nothing unsaved, no game running.
static MAY_QUIT: AtomicBool = AtomicBool::new(false);
/// The system is ending Fio, as [`may_quit`] let it.
static QUITTING: AtomicBool = AtomicBool::new(false);

pub fn quitting() -> bool {
    QUITTING.load(Ordering::Relaxed)
}

/// Said once a frame: a Quit from the system then ends Fio at once (so a
/// log-out goes on) or is refused and [`asked`] of the editor.
pub fn may_quit(yes: bool) {
    MAY_QUIT.store(yes, Ordering::Relaxed);
}

#[cfg(not(target_os = "macos"))]
pub fn listen() {}
#[cfg(not(target_os = "macos"))]
pub fn wake_with(_: impl Fn() + Send + Sync + 'static) {}
#[cfg(not(target_os = "macos"))]
pub fn asked() -> Vec<Asked> {
    Vec::new()
}

#[cfg(target_os = "macos")]
pub use mac::{asked, listen, wake_with};

#[cfg(target_os = "macos")]
mod mac {
    use super::Asked;
    use objc2::ffi::class_addMethod;
    use objc2::runtime::{AnyObject, Imp, Sel};
    use objc2::{class, msg_send, sel};
    use std::path::PathBuf;
    use std::sync::{Mutex, OnceLock};

    static QUEUE: Mutex<Vec<Asked>> = Mutex::new(Vec::new());
    static WAKE: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();

    fn ask(what: Asked) {
        QUEUE.lock().unwrap_or_else(|e| e.into_inner()).push(what);
        if let Some(wake) = WAKE.get() {
            wake();
        }
    }

    /// What was asked since the last call.
    pub fn asked() -> Vec<Asked> {
        std::mem::take(&mut *QUEUE.lock().unwrap_or_else(|e| e.into_inner()))
    }

    /// Call `wake` when something is asked (the window's redraw).
    pub fn wake_with(wake: impl Fn() + Send + Sync + 'static) {
        let _ = WAKE.set(Box::new(wake));
    }

    /// `applicationShouldTerminate:`: `NSTerminateNow`, or
    /// `NSTerminateCancel` and the editor closes as its own Exit does.
    extern "C-unwind" fn should_terminate(_: *mut AnyObject, _: Sel, _: *mut AnyObject) -> usize {
        if super::MAY_QUIT.load(std::sync::atomic::Ordering::Relaxed) {
            super::QUITTING.store(true, std::sync::atomic::Ordering::Relaxed);
            return 1;
        }
        ask(Asked::Quit);
        0
    }

    /// `application:openURLs:`.
    extern "C-unwind" fn open_urls(_: *mut AnyObject, _: Sel, _: *mut AnyObject, urls: *mut AnyObject) {
        if urls.is_null() {
            return;
        }
        // SAFETY: AppKit passes an NSArray<NSURL *>; `path` is an NSString
        // or nil, and its UTF8String lives as long as it does (this event's
        // autorelease pool).
        unsafe {
            let n: usize = msg_send![urls, count];
            for i in 0..n {
                let url: *mut AnyObject = msg_send![urls, objectAtIndex: i];
                let is_file: bool = msg_send![url, isFileURL];
                let path: *mut AnyObject = msg_send![url, path];
                if !is_file || path.is_null() {
                    continue;
                }
                let text: *const std::ffi::c_char = msg_send![path, UTF8String];
                if !text.is_null() {
                    let text = std::ffi::CStr::from_ptr(text).to_string_lossy();
                    ask(Asked::Open(PathBuf::from(text.as_ref())));
                }
            }
        }
    }

    /// Answer for winit's application delegate. Once, on the main thread,
    /// after the event loop is made and before it runs.
    pub fn listen() {
        // SAFETY: the methods have the types their selectors are declared
        // with (`NSApplicationDelegate`), given as Objective-C encodings;
        // the delegate is set again so AppKit looks at what it answers.
        unsafe {
            let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
            let delegate: *mut AnyObject = msg_send![app, delegate];
            if delegate.is_null() {
                return;
            }
            let class = objc2::ffi::object_getClass(delegate).cast_mut();
            let terminate: extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject) -> usize = should_terminate;
            let open: extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject, *mut AnyObject) = open_urls;
            let terminate: Imp = std::mem::transmute(terminate);
            let open: Imp = std::mem::transmute(open);
            class_addMethod(class, sel!(applicationShouldTerminate:), terminate, c"Q@:@".as_ptr());
            class_addMethod(class, sel!(application:openURLs:), open, c"v@:@@".as_ptr());
            // The application does not keep its delegate; winit does.
            let _: () = msg_send![app, setDelegate: delegate];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcuts_as_a_mac_writes_them() {
        for (keys, mac) in [
            ("Ctrl+S", "Cmd+S"),
            ("Ctrl+Shift+S", "Shift+Cmd+S"),
            ("Ctrl+Alt+Del", "Option+Cmd+Del"),
            ("Meta+Ctrl+Alt+Shift+X", "Control+Option+Shift+Cmd+X"),
            ("Ctrl++", "Cmd++"),
            ("Shift+6", "Shift+6"),
            ("F5", "F5"),
            ("", ""),
        ] {
            assert_eq!(mac_keys(keys), mac);
        }
    }
}
