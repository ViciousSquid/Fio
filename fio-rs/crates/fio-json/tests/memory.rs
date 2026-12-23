//! What a document of 64 MB, the most a package may have, takes in memory.
//! (A test of its own: it counts all the program asks for.)

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

struct Counted;
static NOW: AtomicUsize = AtomicUsize::new(0);
static MOST: AtomicUsize = AtomicUsize::new(0);

// SAFETY: the system's, counted.
unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        // (With what an allocator adds to a small one.)
        MOST.fetch_max(NOW.fetch_add(l.size() + 8, Relaxed) + l.size() + 8, Relaxed);
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        NOW.fetch_sub(l.size() + 8, Relaxed);
        unsafe { System.dealloc(p, l) }
    }
}

#[global_allocator]
static ALL: Counted = Counted;

/// Whether it is read, and how many MB that took besides the text.
fn read(text: &str) -> (bool, usize) {
    let had = NOW.load(Relaxed);
    MOST.store(had, Relaxed);
    let read = fio_json::parse(text);
    if let Err(e) = &read {
        assert!(e.msg.contains("too many values"), "{e}");
    }
    (read.is_ok(), (MOST.load(Relaxed) - had) >> 20)
}

#[test]
fn no_document_takes_all_there_is() {
    let largest = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../maps/Office_1970s.json");
    if let Ok(one) = fio_format::pack_maps::read(&largest) {
        let one = String::from_utf8(one).unwrap();
        let (ok, mb) = read(&one);
        println!("the largest map: {mb} MB");
        assert!(ok);
        // As much of it as may be in a file.
        let (ok, mb) = read(&format!("[{}]", vec![one.as_str(); (64 << 20) / one.len()].join(",")));
        println!("64 MB of it: {mb} MB");
        assert!(ok);
    }
    let own = format!("{{\"{}\":\"b\"}},", "k".repeat(60));
    for one in ["{\"a\":0},", "[],", "[0],", "0,", "\"\",", "\"a\",", "{\"a\":[{}]},", "[[[[0]]]],", "{\"a\":0,\"b\":0,\"c\":0,\"d\":0,\"e\":0},", &own] {
        let (ok, mb) = read(&format!("[{}0]", one.repeat((64 << 20) / one.len())));
        println!("{one} {ok}, {mb} MB");
        assert!(mb < 600, "{one}: {mb} MB");
    }
    // One object of a great many keys.
    let keys: String = (0..3_000_000).map(|i| format!("\"{i}\":0,")).collect();
    let (ok, mb) = read(&format!("{{{keys}\"a\":0}}"));
    println!("keys: {ok}, {mb} MB");
    assert!(mb < 600, "{mb} MB");
}
