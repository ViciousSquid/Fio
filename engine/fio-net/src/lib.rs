#![doc = include_str!("../README.md")]

pub mod code;
pub mod party;
mod stun;
mod udp;
mod upnp;

pub use party::{CodeIs, Do, Event, Found, Machine, Mine, Played, Same, Shown, Stage, Thing, MOST};
/// Whom this program asks for its address on the Internet from now on, in
/// place of the public server: for tests, which ask nobody out there.
pub use stun::ask as ask_for_addresses;

use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// How long a message may lie here before it is looked at.
const REST: Duration = Duration::from_millis(1);
const REST_ALONE: Duration = Duration::from_millis(10);

/// The party on a thread of its own: it is kept up while a map loads, and
/// no frame waits for it. The thread does nothing until it is told to.
pub struct Net {
    tell: Option<Sender<Do>>,
    events: Receiver<Event>,
    shown: Arc<Mutex<Shown>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Net {
    /// `version`: this Fio's. Only the same one is let in.
    pub fn new(version: &str) -> Net {
        let (tell, told) = channel();
        let (out, events) = channel();
        let shown = Arc::<Mutex<Shown>>::default();
        let (show, mut party) = (shown.clone(), party::Party::new(version));
        let run = move || {
            let clock = Instant::now();
            loop {
                let rest = match party.shown().stage {
                    _ if !party.on() => Duration::from_secs(3600),
                    Stage::Host | Stage::Joined => REST,
                    _ => REST_ALONE,
                };
                let mut next = told.recv_timeout(rest);
                loop {
                    match next {
                        Ok(what) => party.act(what, clock.elapsed().as_secs_f64()),
                        Err(RecvTimeoutError::Timeout) => break,
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                    next = told.recv_timeout(Duration::ZERO);
                }
                let events = party.poll(clock.elapsed().as_secs_f64());
                let mut s = show.lock().unwrap_or_else(PoisonError::into_inner);
                if *s != *party.shown() {
                    s.clone_from(party.shown());
                }
                drop(s);
                events.into_iter().for_each(|e| drop(out.send(e)));
            }
        };
        let thread = std::thread::Builder::new()
            .name("fio-net".into())
            .spawn(run)
            .ok();
        Net {
            tell: Some(tell),
            events,
            shown,
            thread,
        }
    }

    pub fn act(&self, what: Do) {
        if let Some(t) = &self.tell {
            let _ = t.send(what);
        }
    }

    pub fn shown(&self) -> Shown {
        self.shown
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub fn events(&self) -> impl Iterator<Item = Event> + '_ {
        self.events.try_iter()
    }
}

impl Drop for Net {
    /// The others are told, and the router's port is closed.
    fn drop(&mut self) {
        self.tell = None;
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn until(what: &str, mut done: impl FnMut() -> bool) {
        let end = Instant::now() + Duration::from_secs(10);
        while !done() {
            assert!(Instant::now() < end, "{what}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// Two machines of one network, on their threads: no code is needed, a
    /// large message comes over, and who goes is told of.
    #[test]
    fn two_machines_of_one_network() {
        let (host, guest) = (Net::new("4"), Net::new("4"));
        host.act(Do::Host {
            internet: false,
            router: false,
            port: None,
        });
        until("it hosts", || host.shown().stage == Stage::Host);
        assert_eq!(
            (host.shown().code, host.shown().code_is),
            (None, CodeIs::None)
        );
        let at = format!("127.0.0.1:{}", host.shown().port);
        guest.act(Do::Join(code::read(&at).unwrap()));
        until("it joins", || guest.shown().stage == Stage::Joined);
        until("it came", || host.events().any(|e| e == Event::Came(1)));
        let world: Vec<u8> = (0..3_000_000u32).map(|i| (i * 7 >> 3) as u8).collect();
        let began = Instant::now();
        host.act(Do::Send(Some(1), world.clone()));
        until("the world comes", || {
            guest
                .events()
                .any(|e| e == Event::Message(0, world.clone()))
        });
        println!("3 MB in {:?}", began.elapsed());
        drop(guest);
        until("it is told", || host.events().any(|e| e == Event::Went(1)));
    }
}
