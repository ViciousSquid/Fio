//! The simulation thread changes where the ticks run, not what they do:
//! the same frames of time and input, advanced inline and through
//! `SimThread`, leave the World, the player and every thing identical.
//! MonsterTest has monsters (AI every other tick), pickups and movers.

use fio_diff::{load_world, workspace_root};
use fio_sim::runner::{Job, SimThread};
use fio_sim::session::Held;
use fio_sim::PlaySession;

/// Uneven frame times (catch-up ticks, frames with no tick) and changing
/// keys and mouse, so the hand-off is exercised every way the app uses it.
fn frames() -> Vec<(f64, Held, (f64, f64))> {
    (0..240)
        .map(|i| {
            let dt = [1.0 / 60.0, 1.0 / 144.0, 1.0 / 30.0, 0.05][i % 4];
            let held = Held {
                forward: i % 50 < 35,
                left: i % 70 > 50,
                sprint: i % 90 < 20,
                jump: i % 64 == 0,
                ..Default::default()
            };
            let mouse = (((i * 7) % 13) as f64 - 6.0, ((i * 3) % 5) as f64 - 2.0);
            (dt, held, mouse)
        })
        .collect()
}

fn things(world: &fio_world::World) -> Vec<String> {
    (0..world.things.len())
        .map(|r| format!("{:?}", world.thing_record(r)))
        .collect()
}

#[test]
fn ticks_on_the_simulation_thread_equal_ticks_inline() {
    let map = workspace_root().join("../maps/MonsterTest.json");
    let mut wa = load_world(&map).unwrap();
    let mut wb = load_world(&map).unwrap();
    let mut a = PlaySession::start(&mut wa).unwrap();
    let mut b = Some(PlaySession::start(&mut wb).unwrap());
    let mut wb = Some(wb);
    let mut sim = SimThread::new();
    let mut ticks = 0;
    for (dt, held, (dx, dy)) in frames() {
        a.add_mouse(dx, dy);
        a.advance(&mut wa, dt, held);

        // As the app: collect the last job, add this frame's input, send.
        if let Some(done) = sim.collect() {
            assert!(done.panic.is_none());
            ticks += done.ticks;
            wb = Some(done.world);
            b = Some(done.session);
        }
        let mut s = b.take().unwrap();
        s.add_mouse(dx, dy);
        sim.send(Job {
            world: wb.take().unwrap(),
            session: s,
            elapsed: dt,
            held,
        });
    }
    let done = sim.collect().unwrap();
    ticks += done.ticks;
    let (wb, b) = (done.world, done.session);
    assert!(ticks > 200, "the frames ran ticks ({ticks})");
    assert_eq!(a.ticks, b.ticks);
    assert_eq!(a.ticks, ticks as u64);
    let (ea, eb) = (a.eye_now(), b.eye_now());
    assert_eq!(ea.pos, eb.pos);
    assert_eq!((ea.angle, ea.pitch), (eb.angle, eb.pitch));
    assert_eq!(a.player_health(), b.player_health());
    assert_eq!(things(&wa), things(&wb));
    // Play ends the same way: the authored world comes back.
    a.stop(&mut wa);
    b.stop(&mut { wb });
}

#[test]
fn collect_answers_once_per_send() {
    let map = workspace_root().join("../maps/MonsterTest.json");
    let mut w = load_world(&map).unwrap();
    let s = PlaySession::start(&mut w).unwrap();
    let mut sim = SimThread::new();
    assert!(sim.collect().is_none());
    sim.send(Job { world: w, session: s, elapsed: 0.0, held: Held::default() });
    assert!(sim.away());
    let done = sim.collect().unwrap();
    assert!(!sim.away());
    assert_eq!(done.ticks, 0);
    assert!(done.panic.is_none());
}
