//! Split-flap boards against Python (`diff/python/emit_splitflap_fixtures.py`):
//! their cells, what they show while they turn, and the clatter
//! `LogicGui._tick_boards` asks for, tick by tick.

use fio_json::{parse, Map, Value};
use fio_sim::{gui, splitflap};

fn doc() -> Value {
    let p = fio_diff::workspace_root().join("tests/diff/fixtures/splitflap.json");
    parse(&std::fs::read_to_string(p).unwrap()).unwrap()
}

fn list<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    v.get(key).unwrap().as_array().unwrap()
}

/// The cells as one string, as Python holds them.
fn joined(cells: &[u8]) -> String {
    splitflap::cells_text(cells, cells.len())
}

#[test]
fn a_texts_cells_are_pythons() {
    for c in list(&doc(), "cells") {
        let c = c.as_array().unwrap();
        let n = |i: usize| c[i].as_i64().unwrap() as usize;
        let s = |i: usize| c[i].as_str().unwrap();
        let got = splitflap::board_cells(s(0), n(1), n(2), s(3));
        assert_eq!(joined(&got), s(4), "{c:?}");
    }
}

#[test]
fn boards_turn_and_clatter_as_python() {
    let solver = fio_geometry::brush::GeoCache::default();
    let mut sounds = 0;
    for run in list(&doc(), "runs") {
        let brush = run.get("brush").unwrap().as_object().unwrap();
        let id = brush.get("id").unwrap().as_str().unwrap();
        let layout = gui::layout_for(brush, "north").unwrap();
        let mut e: Map = gui::elements(layout)[1].as_object().unwrap().clone();
        let mut texts = list(run, "texts").iter().map(|t| t.as_array().unwrap());
        let mut next = texts.next();
        let mut seen = list(run, "ticks").iter().peekable();
        let mut board: Option<splitflap::Board> = None;
        for tick in 0..600i64 {
            let now = 3.0 + tick as f64 / 60.0;
            if let Some(t) = next.filter(|t| t[0].as_i64() == Some(tick)) {
                e.insert("text", t[1].clone());
                next = texts.next();
            }
            let (rows, cols, align, rate) = splitflap::board_shape(&e);
            let text = e.get("text").unwrap().as_str().unwrap();
            let cells = splitflap::board_cells(text, rows, cols, &align);
            let key = splitflap::board_key(id, "north", 1);
            let burst = match &mut board {
                Some(b) => b.tick(&e, cells, rate, &key, now),
                None => {
                    board = Some(splitflap::Board::new(cells, now));
                    None
                }
            };
            let b = board.as_ref().unwrap();
            let Some(want) = seen.next_if(|w| w.get("tick").unwrap().as_i64() == Some(tick)) else {
                assert_eq!(burst, None, "{id} tick {tick}");
                continue;
            };
            assert_eq!(
                joined(&b.motion.shown(now)),
                want.get("shown").unwrap().as_str().unwrap(),
                "{id} tick {tick}"
            );
            assert_eq!(
                b.motion.falling(now) as i64,
                want.get("falling").unwrap().as_i64().unwrap()
            );
            let asked = list(want, "sounds");
            assert_eq!(burst.is_some() as usize, asked.len(), "{id} tick {tick}");
            let Some((file, volume)) = burst else {
                continue;
            };
            sounds += 1;
            let w = &asked[0];
            assert_eq!(
                file,
                w.get("file").unwrap().as_str().unwrap(),
                "{id} tick {tick}"
            );
            assert_eq!(volume, w.get("volume").unwrap().as_f64().unwrap());
            assert_eq!(
                splitflap::SOUND_RADIUS,
                w.get("radius").unwrap().as_f64().unwrap()
            );
            let frame = gui::brush_face_frame(brush, "north", Some(layout), &solver, None).unwrap();
            let (u, v) = splitflap::centre(layout, &e);
            for (a, b) in frame.point(u, v).iter().zip(list(w, "position")) {
                assert!((a - b.as_f64().unwrap()).abs() < 1e-9, "{id}: {a} {b:?}");
            }
        }
        assert!(seen.next().is_none());
    }
    assert!(sounds > 40, "{sounds}");
}
