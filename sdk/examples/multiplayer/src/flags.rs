//! The two flags of Capture the Flag: where each is, and what happens when
//! somebody touches one. It knows no world: fighters are places in a list.

pub type P3 = [f64; 3];

/// How near is touching: across the floor, and up or down.
const REACH: f64 = 72.0;
const HEIGHT: f64 = 110.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum At {
    #[default]
    Home,
    /// Carried by this fighter.
    With(usize),
    /// On the floor, and home by itself in so many ticks.
    Down(P3, u32),
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Flag {
    pub home: P3,
    pub at: At,
}

/// Somebody who may touch a flag.
#[derive(Clone, Copy, Debug)]
pub struct Toucher {
    pub who: usize,
    pub team: usize,
    pub at: P3,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    Taken {
        flag: usize,
        by: usize,
        /// From its own place, not from the floor where somebody dropped it.
        home: bool,
    },
    /// Brought back by a friend, or by nobody.
    Returned {
        flag: usize,
        by: Option<usize>,
    },
    Captured {
        flag: usize,
        by: usize,
    },
}

impl Flag {
    /// Where it can be touched: nowhere while it is carried.
    pub fn place(&self) -> Option<P3> {
        match self.at {
            At::Home => Some(self.home),
            At::Down(at, _) => Some(at),
            At::With(_) => None,
        }
    }

    pub fn carrier(&self) -> Option<usize> {
        match self.at {
            At::With(who) => Some(who),
            _ => None,
        }
    }

    fn touched(&self, by: P3) -> bool {
        self.place().is_some_and(|at| {
            (at[0] - by[0]).hypot(at[2] - by[2]) <= REACH && (at[1] - by[1]).abs() <= HEIGHT
        })
    }
}

/// One tick. In this order, so that two who touch at once are no matter of
/// luck: flags come home, then they are captured, then they are taken.
pub fn tick(flags: &mut [Flag; 2], all: &[Toucher], events: &mut Vec<Event>) {
    for (flag, f) in flags.iter_mut().enumerate() {
        let At::Down(at, left) = f.at else { continue };
        let friend = all.iter().find(|t| t.team == flag && f.touched(t.at));
        if friend.is_some() || left == 0 {
            f.at = At::Home;
            events.push(Event::Returned {
                flag,
                by: friend.map(|t| t.who),
            });
        } else {
            f.at = At::Down(at, left - 1);
        }
    }
    for t in all {
        let theirs = 1 - t.team;
        let own = flags[t.team];
        if flags[theirs].at == At::With(t.who) && own.at == At::Home && own.touched(t.at) {
            flags[theirs].at = At::Home;
            events.push(Event::Captured {
                flag: theirs,
                by: t.who,
            });
        }
    }
    for t in all {
        let theirs = 1 - t.team;
        if flags[theirs].touched(t.at) {
            let home = flags[theirs].at == At::Home;
            flags[theirs].at = At::With(t.who);
            events.push(Event::Taken {
                flag: theirs,
                by: t.who,
                home,
            });
        }
    }
}

/// `who` is out of it: what they carried lies `at` for so many ticks. Which
/// flag it was.
pub fn drop(flags: &mut [Flag; 2], who: usize, at: P3, ticks: u32) -> Option<usize> {
    let flag = flags.iter().position(|f| f.at == At::With(who))?;
    flags[flag].at = At::Down(at, ticks);
    Some(flag)
}

/// The lowest and the highest corner of a trigger that deletes what falls in.
pub type Pit = (P3, P3);

/// Whether what falls straight down from `from`, and would lie at `floor`,
/// falls into one of `pits` first.
pub fn swallowed(pits: &[Pit], from: P3, floor: P3) -> bool {
    pits.iter().any(|(lo, hi)| {
        [0, 2].iter().all(|&k| lo[k] <= from[k] && from[k] <= hi[k])
            && lo[1] <= from[1]
            && floor[1] <= hi[1]
    })
}

/// The flag `flag` is home at once, whoever dropped it.
pub fn send_home(flags: &mut [Flag; 2], flag: usize) {
    flags[flag].at = At::Home;
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: P3 = [-900.0, 64.0, 0.0];
    const BLUE: P3 = [900.0, 64.0, 0.0];

    fn flags() -> [Flag; 2] {
        [RED, BLUE].map(|home| Flag { home, at: At::Home })
    }

    fn went(flags: &mut [Flag; 2], all: &[(usize, usize, P3)]) -> Vec<Event> {
        let all: Vec<Toucher> = all
            .iter()
            .map(|&(who, team, at)| Toucher { who, team, at })
            .collect();
        let mut events = Vec::new();
        tick(flags, &all, &mut events);
        events
    }

    #[test]
    fn a_flag_is_taken_carried_home_and_captured() {
        let mut f = flags();
        assert_eq!(
            went(&mut f, &[(3, 0, RED), (4, 1, BLUE)]),
            [],
            "one's own is left alone"
        );
        assert_eq!(
            went(&mut f, &[(3, 0, BLUE)]),
            [Event::Taken {
                flag: 1,
                by: 3,
                home: true
            }]
        );
        assert_eq!(
            went(&mut f, &[(3, 0, [0.0; 3]), (5, 0, BLUE)]),
            [],
            "there is none left to take"
        );
        assert_eq!(
            went(&mut f, &[(5, 0, RED)]),
            [],
            "only its carrier captures"
        );
        assert_eq!(
            went(&mut f, &[(3, 0, RED)]),
            [Event::Captured { flag: 1, by: 3 }]
        );
        assert_eq!(f, flags());
    }

    #[test]
    fn there_is_no_capture_while_ones_own_flag_is_away() {
        let mut f = flags();
        went(&mut f, &[(3, 0, BLUE), (4, 1, RED)]);
        assert_eq!((f[0].carrier(), f[1].carrier()), (Some(4), Some(3)));
        assert_eq!(went(&mut f, &[(3, 0, RED), (4, 1, BLUE)]), []);
        // It is dropped at red's feet: brought back and captured in one tick.
        assert_eq!(drop(&mut f, 4, RED, 60), Some(0));
        assert_eq!(
            went(&mut f, &[(3, 0, RED)]),
            [
                Event::Returned {
                    flag: 0,
                    by: Some(3)
                },
                Event::Captured { flag: 1, by: 3 }
            ]
        );
    }

    #[test]
    fn a_dropped_flag_is_taken_again_or_goes_home_by_itself() {
        let mut f = flags();
        assert_eq!(drop(&mut f, 3, [0.0; 3], 2), None);
        went(&mut f, &[(3, 0, BLUE)]);
        assert_eq!(drop(&mut f, 3, [0.0; 3], 2), Some(1));
        assert_eq!(
            went(&mut f, &[(5, 0, [40.0, 200.0, 0.0])]),
            [],
            "that is another floor"
        );
        assert_eq!(
            went(&mut f, &[(5, 0, [40.0, 60.0, 0.0])]),
            [Event::Taken {
                flag: 1,
                by: 5,
                home: false
            }]
        );
        drop(&mut f, 5, [0.0; 3], 2);
        assert_eq!((went(&mut f, &[]), went(&mut f, &[])), (vec![], vec![]));
        assert_eq!(went(&mut f, &[]), [Event::Returned { flag: 1, by: None }]);
    }

    #[test]
    fn a_flag_that_falls_out_of_the_world_is_home_at_once() {
        let pits = [([-3000.0, -1700.0, -1500.0], [3000.0, -1100.0, 1500.0])];
        // Over nothing at all, and on the ring above the same trigger.
        assert!(swallowed(&pits, [0.0, 300.0, 0.0], [0.0, -1150.0, 0.0]));
        assert!(!swallowed(&pits, [0.0, 300.0, 0.0], [0.0, 0.0, 0.0]));
        assert!(!swallowed(
            &pits,
            [4000.0, 300.0, 0.0],
            [4000.0, -1150.0, 0.0]
        ));
        assert!(!swallowed(&[], [0.0, 300.0, 0.0], [0.0, -1150.0, 0.0]));
        let mut flags = flags();
        flags[0].at = At::With(3);
        let flag = drop(&mut flags, 3, [0.0, -1150.0, 0.0], 900).unwrap();
        send_home(&mut flags, flag);
        assert_eq!(flags[flag].at, At::Home);
    }
}
