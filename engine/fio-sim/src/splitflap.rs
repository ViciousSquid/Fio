//! Split-flap boards in motion: when each cell sets off, how fast it turns
//! and what it shows meanwhile, and the clatter it makes.
//!
//! Python reference: `engine/splitflap.py` (`board_cells`, `schedule`,
//! `cell_at`, `falling`, `BoardMotion`) and the sounds of
//! `engine/logic_gui.py::LogicGui._tick_boards`. Python paces both by the
//! wall clock; here the session clock does, so a replay clatters the same.

use crate::gui;
use fio_json::{Map, Value};

/// `DRUM`: the characters on every drum, in the order a cell turns through
/// them.
pub const DRUM: &str = " ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789.,-:/'!?+&";
/// `FLIP_RATE`, `RATE_JITTER`, `START_SPREAD`.
pub const FLIP_RATE: f64 = 10.0;
const RATE_JITTER: f64 = 0.08;
const START_SPREAD: f64 = 0.5;
/// `LogicGui.BOARD_SOUND_STEP`: seconds between the clatter's bursts.
pub const SOUND_STEP: f64 = 0.22;
/// How far the clatter is heard.
pub const SOUND_RADIUS: f64 = 1400.0;

/// A cell's place on the drum (`0`, the blank, for a character not on it).
fn place(c: char) -> u8 {
    DRUM.bytes().position(|d| char::from(d) == c).unwrap_or(0) as u8
}

/// `element_values(element)`'s rows, columns, align and flip rate.
pub fn board_shape(e: &Map) -> (usize, usize, String, f64) {
    let int = |key: &str, default: i64, high: i64| {
        let v = e.get(key).and_then(gui::float_of);
        v.filter(|v| v.is_finite())
            .map_or(default, |v| v as i64)
            .clamp(1, high) as usize
    };
    let align = match e.get("align") {
        Some(v) if v.truthy() => fio_geometry::py::py_str(v).to_lowercase(),
        _ => String::new(),
    };
    let rate = e
        .get("flip_rate")
        .and_then(gui::float_of)
        .unwrap_or(FLIP_RATE);
    (
        int("rows", 6, 32),
        int("cols", 24, 96),
        align,
        rate.clamp(2.0, 60.0),
    )
}

/// `board_cells(text, rows, cols, align)`: drum places, row by row.
pub fn board_cells(text: &str, rows: usize, cols: usize, align: &str) -> Vec<u8> {
    let text = text.replace('\r', "").replace('|', "\n");
    let lines: Vec<&str> = text.split('\n').collect();
    let mut out = Vec::with_capacity(rows * cols);
    for row in 0..rows {
        // `char.upper() if in DRUM`: a character whose capital is several
        // ("ß") is a blank.
        let line: Vec<u8> = lines
            .get(row)
            .unwrap_or(&"")
            .chars()
            .take(cols)
            .map(|c| {
                let mut up = c.to_uppercase();
                match (up.next(), up.next()) {
                    (Some(u), None) => place(u),
                    _ => 0,
                }
            })
            .collect();
        let pad = match align {
            "center" => (cols - line.len()) / 2,
            "right" => cols - line.len(),
            _ => 0,
        };
        let end = out.len() + cols;
        out.resize(out.len() + pad, 0);
        out.extend(line);
        out.resize(end, 0);
    }
    out
}

/// Cells as the text of a board `cols` wide: its rows split by `|`.
pub fn cells_text(cells: &[u8], cols: usize) -> String {
    let drum = DRUM.as_bytes();
    let rows: Vec<String> = cells
        .chunks(cols.max(1))
        .map(|r| r.iter().map(|&c| char::from(drum[c as usize])).collect())
        .collect();
    rows.join("|")
}

fn cells_str(cells: &[u8]) -> String {
    let drum = DRUM.as_bytes();
    cells
        .iter()
        .map(|&c| char::from(drum[c as usize]))
        .collect()
}

/// `(delay, rate, flips)` of a cell.
type Turn = (f64, f64, u32);

/// `schedule(start, target, seed, rate)`; `seed` is its repr.
pub fn schedule(start: &[u8], target: &[u8], seed: &str, rate: f64) -> Vec<Turn> {
    let unit = |index: usize, what: &str| {
        let key = format!("({seed}, {index}, '{what}')");
        f64::from(fio_format::crc32::crc32(key.as_bytes()) & 0xff_ffff) / f64::from(0x100_0000)
    };
    let size = DRUM.len() as u32;
    start
        .iter()
        .zip(target)
        .enumerate()
        .map(|(i, (&a, &b))| {
            let flips = (u32::from(b) + size - u32::from(a)) % size;
            let delay = START_SPREAD * unit(i, "delay");
            let rate = rate * (1.0 + RATE_JITTER * (2.0 * unit(i, "rate") - 1.0));
            (delay, rate, flips)
        })
        .collect()
}

/// One board's motion (`BoardMotion`): the cells it is going to, those it
/// set off from, and when.
#[derive(Clone, Debug, PartialEq)]
pub struct BoardMotion {
    pub target: Vec<u8>,
    start: Vec<u8>,
    plan: Vec<Turn>,
    since: f64,
}

impl BoardMotion {
    pub fn new(cells: Vec<u8>, now: f64) -> BoardMotion {
        BoardMotion {
            plan: vec![(0.0, FLIP_RATE, 0); cells.len()],
            start: cells.clone(),
            target: cells,
            since: now,
        }
    }

    /// `update(cells, now, rate, seed)`: the board is now to show `cells`;
    /// it sets off from what it shows.
    pub fn update(&mut self, cells: Vec<u8>, now: f64, rate: f64, seed: &str) {
        if cells == self.target {
            return;
        }
        if cells.len() != self.target.len() {
            *self = BoardMotion::new(cells, now);
            return;
        }
        let start = self.shown(now);
        // `repr((seed, cells))`.
        let repr = fio_logic::pystr::py_repr_str;
        let seed = format!("({}, {})", repr(seed), repr(&cells_str(&cells)));
        self.plan = schedule(&start, &cells, &seed, rate);
        self.start = start;
        self.target = cells;
        self.since = now;
    }

    /// `shown_now(...)`: each cell's character, a falling flap counted as
    /// not yet fallen.
    pub fn shown(&self, now: f64) -> Vec<u8> {
        let elapsed = now - self.since;
        let size = DRUM.len() as u32;
        self.start
            .iter()
            .zip(&self.plan)
            .map(|(&s, &(delay, rate, flips))| {
                if flips == 0 || elapsed <= delay {
                    return s;
                }
                let turned = ((elapsed - delay) * rate).min(f64::from(flips)) as u32;
                ((u32::from(s) + turned) % size) as u8
            })
            .collect()
    }

    /// `cells(now)`: what each cell shows, the character coming, and how far
    /// its falling flap is through its time (`None` with no flap falling);
    /// `cell_at`.
    pub fn cells(&self, now: f64) -> impl Iterator<Item = (u8, u8, Option<f64>)> + '_ {
        let elapsed = now - self.since;
        let size = DRUM.len() as u32;
        self.start
            .iter()
            .zip(&self.plan)
            .map(move |(&s, &(delay, rate, flips))| {
                if flips == 0 || elapsed <= delay {
                    return (s, s, None);
                }
                let at = |n: u32| ((u32::from(s) + n) % size) as u8;
                let turned = (elapsed - delay) * rate;
                if turned >= f64::from(flips) {
                    return (at(flips), at(flips), None);
                }
                let done = turned as u32;
                (at(done), at(done + 1), Some(turned - f64::from(done)))
            })
    }

    /// When the board set off for what it is going to.
    pub fn since(&self) -> f64 {
        self.since
    }

    /// Whether a cell has still to land at `now`.
    pub fn turning(&self, now: f64) -> bool {
        let e = now - self.since;
        self.plan
            .iter()
            .any(|&(d, r, f)| f > 0 && e < d + f64::from(f) / r)
    }

    /// `falling(now)`: how many cells have a flap falling.
    pub fn falling(&self, now: f64) -> usize {
        let e = now - self.since;
        self.plan
            .iter()
            .filter(|&&(d, r, f)| f > 0 && d < e && e < d + f64::from(f) / r)
            .count()
    }
}

/// `FALL`: of each flap's time, the part it falls for.
const FALL: f64 = 0.82;

/// `flap_angle(phase)`: how far over a falling flap is, in degrees (0 up,
/// 180 down): faster and faster, with a bounce off the flap below.
pub fn flap_angle(phase: f64) -> f64 {
    if phase < FALL {
        return 180.0 * fio_math::det::powf(phase / FALL, 1.7);
    }
    let t = (phase - FALL) / (1.0 - FALL);
    180.0 - 14.0 * fio_math::det::sin(std::f64::consts::PI * t) * (1.0 - t)
}

/// `CELL_GAP`: the gap round a cell's flaps, of its width and height.
pub const CELL_GAP: (f64, f64) = (0.07, 0.06);

/// `_tick_boards`' request for `count` flaps falling: the file and how loud.
pub fn clatter(count: usize, now: f64) -> (String, f64) {
    let density = match count {
        0..=4 => "few",
        5..=18 => "some",
        _ => "many",
    };
    let take = 1 + (now * 37.0) as i64 % 3;
    let volume = (0.35 + 0.65 * (count as f64 / 60.0).min(1.0)).min(1.0);
    (format!("splitflap_{density}_{take}.wav"), volume)
}

/// Where on the face an element's middle is (0..1 each way).
pub fn centre(layout: &Map, e: &Map) -> (f64, f64) {
    let (x, y, w, h) = gui::element_rect(e);
    let (cw, ch) = gui::canvas_size(layout);
    ((x + w / 2.0) / cw as f64, (y + h / 2.0) / ch as f64)
}

/// `str((_key(carrier, face), index))`: what a board's cells vary by.
pub fn board_key(id: &str, face: &str, index: usize) -> String {
    let repr = fio_logic::pystr::py_repr_str;
    format!("(({}, {}), {index})", repr(id), repr(face))
}

/// A board and when it next clatters.
#[derive(Clone, Debug)]
pub struct Board {
    pub motion: BoardMotion,
    next: f64,
}

impl Board {
    pub fn new(cells: Vec<u8>, now: f64) -> Board {
        Board {
            motion: BoardMotion::new(cells, now),
            next: 0.0,
        }
    }

    /// One tick of `_tick_boards` for a board that is to show `cells`: the
    /// clatter's burst, when one is due.
    pub fn tick(
        &mut self,
        e: &Map,
        cells: Vec<u8>,
        rate: f64,
        key: &str,
        now: f64,
    ) -> Option<(String, f64)> {
        if self.motion.target.len() != cells.len() {
            *self = Board::new(cells, now);
            return None;
        }
        self.motion.update(cells, now, rate, key);
        if now < self.next || !e.get("sound").map_or(true, Value::truthy) {
            return None;
        }
        let count = self.motion.falling(now);
        if count == 0 {
            return None;
        }
        self.next = now + SOUND_STEP;
        Some(clatter(count, now))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_is_laid_out_in_cells() {
        let cells = |text: &str, rows, cols, align: &str| {
            cells_text(&board_cells(text, rows, cols, align), cols)
        };
        assert_eq!(
            cells("Oslo 9:05|on\r\ntime", 3, 6, "left"),
            "OSLO 9|ON    |TIME  "
        );
        assert_eq!(cells("ab", 2, 5, "center"), " AB  |     ");
        assert_eq!(cells("ab\ncde", 2, 5, "right"), "   AB|  CDE");
        // What is not on the drum is a blank.
        assert_eq!(cells("a;é\u{df}b", 1, 5, "left"), "A   B");
    }
}
