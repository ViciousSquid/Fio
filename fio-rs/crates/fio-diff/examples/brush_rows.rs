//! Debug aid for the brush render table: print the rows `fio-sim` publishes
//! for a map, one per line (`row id bounds rot hidden`), optionally after
//! starting Play and stepping N idle ticks.
//!
//! ```text
//! cargo run -q -p fio-diff --example brush_rows -- maps/Office_Floor.json [TICKS]
//! ```
//!
//! Compare with the oracle's `--dump bounds,rot,hidden` output
//! (`diff/python/emit_trace_fixtures.py`).

use fio_diff::{load_world, workspace_root};
use fio_sim::input::TickInput;
use fio_sim::publish::Frame;
use fio_sim::PlaySession;

fn main() {
    let mut args = std::env::args().skip(1);
    let map = args.next().expect("usage: brush_rows MAP [TICKS]");
    let ticks: u64 = args.next().map(|t| t.parse().expect("TICKS")).unwrap_or(0);
    let mut world = load_world(&workspace_root().join("..").join(&map)).expect("load");
    let mut session = None;
    if ticks > 0 {
        let mut s = PlaySession::start(&mut world).expect("play");
        for _ in 0..ticks {
            s.step(&mut world, &TickInput::default());
        }
        session = Some(s);
    }
    let mut frame = Frame::default();
    PlaySession::publish(&world, session.as_ref(), &mut frame);
    let bounds = frame.get("brush_bounds").unwrap_or(&[]);
    let rot = frame.get("brush_rot").unwrap_or(&[]);
    let hidden = frame.get("brush_hidden").unwrap_or(&[]);
    for i in 0..frame.brush_count {
        let b: Vec<f64> = bounds[i * 48..(i + 1) * 48]
            .chunks(8)
            .map(|c| f64::from_le_bytes(c.try_into().unwrap()))
            .collect();
        let r: Vec<f32> = rot[i * 16..(i + 1) * 16]
            .chunks(4)
            .map(|c| f32::from_le_bytes(c.try_into().unwrap()))
            .collect();
        println!(
            "{i} {} {b:?} {r:?} {}",
            world.brushes.ids[i],
            hidden[i] != 0
        );
    }
}
