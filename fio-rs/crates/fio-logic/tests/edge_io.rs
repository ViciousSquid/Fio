//! Edge cases that break the I/O system. Each fails until its fault is
//! mended, so all are ignored.

mod common;

use common::MockHost;
use fio_logic::{IoManager, OutputConnection};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::time::Duration;

/// Two relays wired to each other with `delay`, one of them triggered; one
/// tick in a thread of its own. Whether the tick ended.
fn a_tick_of_a_loop_ends(delay: f64) -> bool {
    let (done, wait) = channel();
    std::thread::spawn(move || {
        let mut io = IoManager::new();
        fio_logic::register_all_input_handlers(&mut io);
        let mut host = MockHost::new();
        let a = host.relay("a", &[]);
        let b = host.relay("b", &[]);
        host.add_conn(
            a,
            OutputConnection::new("OnTrigger", "b", "Trigger").with_delay(delay),
        );
        host.add_conn(
            b,
            OutputConnection::new("OnTrigger", "a", "Trigger").with_delay(delay),
        );
        io.update(&mut host, 1.0 / 60.0);
        io.fire_output(&mut host, a, "OnTrigger", None, None);
        io.update(&mut host, 1.0 / 60.0);
        let _ = done.send(());
    });
    wait.recv_timeout(Duration::from_secs(3)) != Err(RecvTimeoutError::Timeout)
}

#[test]
#[ignore = "edge case: a loop of wires with a delay too small for the clock never ends: Play freezes"]
fn a_loop_with_a_tiny_delay_does_not_freeze_play() {
    assert!(a_tick_of_a_loop_ends(0.001), "an ordinary short delay");
    assert!(a_tick_of_a_loop_ends(0.0), "no delay: the loop guard");
    assert!(
        a_tick_of_a_loop_ends(1e-20),
        "neither the guard nor the clock stops it"
    );
}
