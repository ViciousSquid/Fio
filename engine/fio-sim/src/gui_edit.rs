//! What the GUI Editor does to a layout, and `.fiogui` files: the parts of
//! `engine/gui_surface.py` only the editor uses (`new_layout`,
//! `new_element`, `unique_name`, `canvas_for`, `shape_mismatch`,
//! `fitted_box`, `animation_offset`, `gui_file_text`,
//! `layout_from_gui_file` ...) and the edits of
//! `editor/gui_editor.py::GuiEditorWindow` as functions of the layout alone
//! (add, duplicate, delete, order, pages, dragging a rectangle), so they
//! are tested without a window. Keys are written in Python's order and with
//! Python's number types: a layout made here saves as the same text.

use crate::gui::{self, canvas_size, element_rect, elements, elements_mut, kind_of, py_round};
use fio_geometry::brush::Solver;
use fio_geometry::py::py_str;
use fio_json::{Map, Value};

/// `ELEMENT_TYPES`.
pub const ELEMENT_TYPES: [&str; 6] = ["text", "button", "image", "list", "flapboard", gui::BAR];
/// The ways a bar fills.
pub const BAR_WAYS: [&str; 4] = ["right", "left", "up", "down"];
/// `ANIMATIONS`.
pub const ANIMATIONS: [&str; 6] = [
    "none",
    "scroll_up",
    "scroll_down",
    "scroll_left",
    "scroll_right",
    "blink",
];
/// `SYMBOLS`.
pub const SYMBOLS: [&str; 13] = [
    "@arrow_up",
    "@arrow_down",
    "@arrow_left",
    "@arrow_right",
    "@chevron_up",
    "@chevron_down",
    "@chevron_left",
    "@chevron_right",
    "@dot",
    "@block",
    // Rust only: to close with.
    "@cross",
    // Rust only: dice, as they fall.
    gui::DICE,
    // Rust only: the times of the last frames.
    gui::GRAPH,
];
/// `PHOSPHORS`' names.
pub const PHOSPHORS: [&str; 2] = ["green", "amber"];
/// `BUTTON_ACTIONS` but the empty one.
pub const BUTTON_ACTIONS: [&str; 3] = ["type", "clear", "enter"];
/// `SHAPE_TOLERANCE`.
pub const SHAPE_TOLERANCE: f64 = 0.02;
/// `GUI_FOLDER`, `GUI_FILE_EXTENSION`.
pub const GUI_FOLDER: &str = "assets/gui";
pub const GUI_FILE_EXTENSION: &str = ".fiogui";
/// `splitflap.DRUM` as the Board text field's tooltip lists it.
pub fn drum() -> &'static str {
    crate::splitflap::DRUM.trim()
}

fn s(v: &str) -> Value {
    Value::Str(v.into())
}

/// A colour as Python writes one: three ints.
pub fn rgb(c: [u8; 3]) -> Value {
    Value::Array(c.iter().map(|&v| Value::Int(i64::from(v))).collect())
}

fn text_of(e: &Map, key: &str) -> String {
    match e.get(key) {
        Some(v) if v.truthy() => py_str(v),
        _ => String::new(),
    }
}

/// `canvas_for(width, height, longest)`.
pub fn canvas_for(width: f64, height: f64, longest: i64) -> [i64; 2] {
    let (w, h) = (width.max(1e-3), height.max(1e-3));
    let l = longest as f64;
    if w >= h {
        [longest, (py_round(l * h / w) as i64).max(16)]
    } else {
        [(py_round(l * w / h) as i64).max(16), longest]
    }
}

/// `new_layout(size)`.
pub fn new_layout(size: Option<[i64; 2]>) -> Map {
    let [w, h] = size.unwrap_or([gui::DEFAULT_CANVAS; 2]);
    let mut m = Map::new();
    for (k, v) in [
        ("size", Value::Array(vec![Value::Int(w), Value::Int(h)])),
        ("background", s("")),
        ("background_colour", rgb([22, 26, 32])),
        ("border", rgb([90, 160, 210])),
        ("border_width", Value::Int(0)),
        ("rotation", Value::Int(0)),
        ("cursor", Value::Bool(true)),
        ("enabled", Value::Bool(true)),
        ("params", Value::Object(Map::new())),
        ("style", s("modern")),
        ("phosphor", s("green")),
        ("columns", Value::Int(gui::DEFAULT_COLUMNS as i64)),
        ("bezel", Value::Bool(true)),
        ("bezel_colour", rgb([40, 38, 35])),
        ("pages", Value::Array(Vec::new())),
        ("page", s("")),
        ("elements", Value::Array(Vec::new())),
    ] {
        m.insert(k, v);
    }
    m
}

/// `new_element(kind, name, rect)`.
pub fn new_element(kind: &str, name: &str, rect: [f64; 4]) -> Map {
    let kind = if ELEMENT_TYPES.contains(&kind) {
        kind
    } else {
        "text"
    };
    let (text, fill, border) = ([235, 240, 245], [52, 86, 120], [150, 200, 240]);
    let mut m = Map::new();
    let mut put = |fields: Vec<(&str, Value)>| {
        for (k, v) in fields {
            m.insert(k, v);
        }
    };
    let (yes, no) = (Value::Bool(true), Value::Bool(false));
    put(vec![
        ("type", s(kind)),
        ("name", s(name)),
        ("visible", yes.clone()),
        (
            "rect",
            Value::Array(rect.iter().map(|&v| Value::Float(v)).collect()),
        ),
        ("visible_if", s("")),
        ("animation", s("none")),
        ("anim_speed", Value::Float(60.0)),
        ("page", s("")),
    ]);
    put(match kind {
        "text" => vec![
            ("text", s("Text")),
            ("font", s("Fio UI")),
            ("size", Value::Int(28)),
            ("colour", rgb(text)),
            ("align", s("center")),
            ("frame", no.clone()),
            ("inverse", no.clone()),
            ("large", no),
        ],
        "button" => vec![
            ("text", s(name)),
            ("font", s("Fio UI Bold")),
            ("size", Value::Int(26)),
            ("colour", rgb(text)),
            ("fill", rgb(fill)),
            ("border", rgb(border)),
            ("enabled", yes),
            ("enabled_if", s("")),
            ("goto", s("")),
            ("align", s("center")),
        ],
        "image" => vec![
            ("image", s("")),
            ("tint", rgb([255; 3])),
            ("count", Value::Int(1)),
        ],
        "list" => vec![
            (
                "items",
                Value::Array(vec![s("Item 1"), s("Item 2"), s("Item 3")]),
            ),
            ("selected", Value::Int(-1)),
            ("font", s("Fio UI")),
            ("size", Value::Int(22)),
            ("colour", rgb(text)),
            ("fill", rgb([30, 36, 44])),
            ("border", rgb(border)),
            ("highlight", rgb([70, 130, 190])),
            ("enabled", yes),
            ("enabled_if", s("")),
            ("frame", no.clone()),
            ("row_outputs", no),
        ],
        gui::BAR => vec![
            ("text", s("{player.health}")),
            ("full", s("100")),
            ("way", s("right")),
            ("parts", Value::Int(0)),
            ("colour", rgb([90, 200, 90])),
            ("fill", rgb([30, 36, 44])),
            ("border", rgb(border)),
            ("low", Value::Int(25)),
            ("low_colour", rgb([220, 60, 50])),
            (gui::DRAGGED, no),
        ],
        _ => vec![
            ("text", s("FIO|SPLIT FLAP")),
            ("rows", Value::Int(6)),
            ("cols", Value::Int(24)),
            ("align", s("left")),
            ("flap_colour", rgb([26, 26, 28])),
            ("ink", rgb([238, 238, 232])),
            ("housing", rgb([10, 10, 11])),
            ("flip_rate", Value::Float(10.0)),
            ("sound", yes),
        ],
    });
    m
}

/// `unique_name(layout, base)`: `base`, or it with the lowest free number.
pub fn unique_name(layout: &Map, base: &str) -> String {
    let taken: Vec<String> = elements(layout)
        .iter()
        .filter_map(Value::as_object)
        .map(|e| e.get("name").map(py_str).unwrap_or_default().to_lowercase())
        .collect();
    let mut base: String = base
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect();
    if base.is_empty() {
        base = "Element".into();
    }
    if !taken.contains(&base.to_lowercase()) {
        return base;
    }
    let stem = base.trim_end_matches(|c: char| c.is_ascii_digit());
    let stem = if stem.is_empty() { &base } else { stem };
    (1..)
        .map(|n| format!("{stem}{n}"))
        .find(|n| !taken.contains(&n.to_lowercase()))
        .expect("a free number")
}

/// `gui_models.for_model_screen(layout)`: no terminal bezel of its own on a
/// model's screen.
pub fn for_model_screen(layout: &mut Map) {
    layout.insert("bezel", Value::Bool(false));
}

/// `set_layout(brush, key, layout)` as the new value of `gui_faces`.
pub fn with_layout(record: &Map, face: &str, layout: Map) -> Value {
    let mut held = gui::layouts(record).cloned().unwrap_or_default();
    held.insert(face, Value::Object(layout));
    Value::Object(held)
}

// ---------------------------------------------------------------------------
// The face's shape
// ---------------------------------------------------------------------------

/// Whether a face `width` x `height` is another shape than its canvas
/// (`shape_mismatch`).
pub fn shape_mismatch(width: f64, height: f64, layout: &Map) -> bool {
    if width <= 0.0 || height <= 0.0 {
        return false;
    }
    let (cw, ch) = canvas_size(layout);
    let wanted = cw as f64 / ch as f64;
    (width / height - wanted).abs() / wanted > SHAPE_TOLERANCE
}

/// `fitted_box(brush, key, layout)`: the `(pos, size)` that give a box
/// brush's face its GUI's proportions, and the size axis that changed.
pub fn fitted_box(
    brush: &Map,
    face: &str,
    layout: &Map,
    solver: &dyn Solver,
) -> Option<([f64; 3], [f64; 3], usize)> {
    if brush.get("geometry").is_some_and(Value::truthy) {
        return None;
    }
    let frame = gui::brush_face_frame(brush, face, Some(layout), solver, None)?;
    if !shape_mismatch(frame.width, frame.height, layout) {
        return None;
    }
    let three = |k: &str| brush.get(k).and_then(Value::as_vec3);
    let (mut pos, mut size) = (three("pos")?, three("size")?);
    let down = frame.down.map(f64::abs);
    let axis = (0..3).fold(0, |m, i| if down[i] > down[m] { i } else { m });
    let norm = (down[0] * down[0] + down[1] * down[1] + down[2] * down[2]).sqrt();
    if down[axis] < 0.999 * norm {
        return None;
    }
    let (cw, ch) = canvas_size(layout);
    let height = fio_geometry::py::py_round(frame.width * ch as f64 / cw as f64, 3);
    if axis == 1 {
        pos[1] = pos[1] - size[1] / 2.0 + height / 2.0;
    }
    size[axis] = height;
    Some((pos, size, axis))
}

// ---------------------------------------------------------------------------
// Animation
// ---------------------------------------------------------------------------

/// `animation_of(element)`.
pub fn animation_of(element: &Map) -> &'static str {
    let v = text_of(element, "animation").to_lowercase();
    ANIMATIONS
        .iter()
        .find(|a| **a == v)
        .copied()
        .unwrap_or("none")
}

pub fn is_animated(element: &Map) -> bool {
    animation_of(element) != "none"
}

/// `animation_offset(element, seconds)`: `(du, dv, alpha)`.
pub fn animation_offset(element: &Map, seconds: f64) -> (f64, f64, f64) {
    let animation = animation_of(element);
    let speed = gui::number(element.get("anim_speed"), 60.0, Some(0.0), Some(10000.0));
    let (_, _, w, h) = element_rect(element);
    let step = |side: f64| (seconds * speed / side.max(1.0)).rem_euclid(1.0);
    match animation {
        "blink" => {
            let on = speed <= 0.0 || (seconds * speed).rem_euclid(1.0) < 0.5;
            (0.0, 0.0, if on { 1.0 } else { 0.0 })
        }
        "scroll_up" => (0.0, step(h), 1.0),
        "scroll_down" => (0.0, -step(h), 1.0),
        "scroll_left" => (step(w), 0.0, 1.0),
        "scroll_right" => (-step(w), 0.0, 1.0),
        _ => (0.0, 0.0, 1.0),
    }
}

// ---------------------------------------------------------------------------
// Pages looked at
// ---------------------------------------------------------------------------

/// `current_view_page()`: the page `view` names, else the current one.
pub fn view_page(layout: &Map, view: Option<&str>) -> String {
    let pages = gui::pages_of(layout);
    if pages.is_empty() {
        return String::new();
    }
    view.filter(|v| !v.is_empty())
        .and_then(|v| {
            pages
                .iter()
                .find(|p| p.to_lowercase() == v.to_lowercase())
                .cloned()
        })
        .unwrap_or_else(|| gui::current_page(layout))
}

/// `on_view_page(element)` for the page looked at.
pub fn on_page(element: &Map, page: &str) -> bool {
    let own = text_of(element, "page");
    own.is_empty() || own.to_lowercase() == page.to_lowercase()
}

/// `view_layout()`: the layout with the page looked at as its page.
pub fn shown_on(layout: &Map, view: Option<&str>) -> Map {
    let page = view_page(layout, view);
    let mut shown = layout.clone();
    if !page.is_empty() && page != gui::current_page(layout) {
        shown.insert("page", Value::Str(page));
    }
    to_work_on(shown)
}

/// `layout` as the editor shows it: one that comes up on the player's screen
/// only when it is told to is there to be worked on.
pub fn to_work_on(mut layout: Map) -> Map {
    if crate::gui_on_screen::is_on_screen(&layout) {
        layout.insert("enabled", Value::Bool(true));
    }
    layout
}

// ---------------------------------------------------------------------------
// Element operations
// ---------------------------------------------------------------------------

fn push_element(layout: &mut Map, e: Map) -> usize {
    if !matches!(layout.get("elements"), Some(Value::Array(_))) {
        layout.insert("elements", Value::Array(Vec::new()));
    }
    let v = elements_mut(layout).expect("a list of elements");
    v.push(Value::Object(e));
    v.len() - 1
}

/// `add_element(kind)` on page `page`: the new element's index.
pub fn add_element(layout: &mut Map, kind: &str, page: &str) -> usize {
    let (cw, ch) = canvas_size(layout);
    let (cw, ch) = (cw as f64, ch as f64);
    // (Dice are an image, and a character is a button.)
    let who = kind == gui::CHARACTER;
    let (kind, dice) = match kind {
        gui::DICE => ("image", true),
        gui::CHARACTER => ("button", false),
        _ => (kind, false),
    };
    let (w, h, base) = match kind {
        _ if who => (cw * 0.2, cw * 0.27, "Character"),
        _ if dice => (cw * 0.6, ch * 0.4, "Dice"),
        "text" => (cw * 0.6, ch * 0.12, "Text"),
        "button" => (cw * 0.35, ch * 0.12, "Button"),
        "image" => (cw * 0.25, cw * 0.25, "Image"),
        "list" => (cw * 0.6, ch * 0.3, "List"),
        gui::BAR => (cw * 0.6, ch * 0.08, "Bar"),
        _ => (cw * 0.9, ch * 0.6, "Board"),
    };
    let name = unique_name(layout, &format!("{base}1"));
    let rect = [
        py_round((cw - w) / 2.0),
        py_round((ch - h) / 2.0),
        py_round(w),
        py_round(h),
    ];
    let mut e = new_element(kind, &name, rect);
    e.insert("page", s(page));
    if who {
        e.insert(gui::CHARACTER, s(crate::character::CHARACTERS[0].0));
        e.insert("text", s(crate::character::CHARACTERS[0].0));
    }
    if kind == "image" {
        e.insert("image", s(if dice { gui::DICE } else { "@arrow_up" }));
    }
    push_element(layout, e)
}

/// In the editor, a bar whose value is known only in Play is drawn part full,
/// so that its colours can be seen.
pub fn fill_unknown_bars(layout: &Map, views: &mut [gui::ElementView], lookup: &dyn gui::Lookup) {
    for (e, v) in elements(layout).iter().zip(views) {
        let Some(e) = e.as_object().filter(|e| gui::kind_of(e) == gui::BAR) else { continue };
        let known = gui::bindings(&text_of(e, "text")).iter().all(|(store, key)| store == "param" || lookup.get(store, key).is_some());
        if v.level == 0 && !known {
            v.level = gui::BAR_STEPS * 7 / 10;
        }
    }
}

/// `duplicate_element()`: two grid steps down and right of the original.
pub fn duplicate_element(layout: &mut Map, index: usize, grid: i64) -> Option<usize> {
    let e = elements(layout).get(index)?.as_object()?.clone();
    let mut copy = e.clone();
    let name = e
        .get("name")
        .map(py_str)
        .unwrap_or_else(|| "Element".into());
    copy.insert("name", Value::Str(unique_name(layout, &name)));
    let (x, y, w, h) = element_rect(&e);
    let off = (grid * 2) as f64;
    copy.insert(
        "rect",
        Value::Array(
            [x + off, y + off, w, h]
                .iter()
                .map(|&v| Value::Float(v))
                .collect(),
        ),
    );
    Some(push_element(layout, copy))
}

/// `delete_element()`.
pub fn delete_element(layout: &mut Map, index: usize) -> bool {
    match elements_mut(layout) {
        Some(v) if index < v.len() => {
            v.remove(index);
            true
        }
        _ => false,
    }
}

/// `move_element(step)`: swapped with its neighbour; its new index.
pub fn move_element(layout: &mut Map, index: usize, step: i64) -> Option<usize> {
    let other = usize::try_from(index as i64 + step).ok()?;
    let v = elements_mut(layout)?;
    if index >= v.len() || other >= v.len() {
        return None;
    }
    v.swap(index, other);
    Some(other)
}

/// Write `field` of element `index` (`None`: of the screen) unless it holds
/// that value already (Python's `==`: 1 == 1.0). Whether it changed.
pub fn set_field(layout: &mut Map, index: Option<usize>, field: &str, value: Value) -> bool {
    let target = match index {
        None => layout,
        Some(i) => match elements_mut(layout)
            .and_then(|v| v.get_mut(i))
            .and_then(Value::as_object_mut)
        {
            Some(e) => e,
            None => return false,
        },
    };
    let same = match target.get(field) {
        Some(held) => fio_entities::pyval::py_eq(held, &value),
        None => value.is_null(),
    };
    if !same {
        target.insert(field, value);
    }
    !same
}

/// `set_rect(rect)`.
pub fn set_rect(layout: &mut Map, index: usize, r: [f64; 4]) -> bool {
    set_field(
        layout,
        Some(index),
        "rect",
        Value::Array(r.iter().map(|&v| Value::Float(v)).collect()),
    )
}

// ---------------------------------------------------------------------------
// Dragging
// ---------------------------------------------------------------------------

/// Python's `float(round(x))`: never -0.0, `round` giving an int.
fn whole(x: f64) -> f64 {
    py_round(x) + 0.0
}

/// `GuiCanvas._snap(value)`.
pub fn snap(value: f64, grid: i64, on: bool) -> f64 {
    if !on || grid <= 1 {
        return whole(value);
    }
    whole(value / grid as f64) * grid as f64
}

/// `mouseMoveEvent`: the rectangle `start` dragged by `d` canvas pixels
/// holding `handle` (`"move"`, or `"nw"`, `"n"` ... for a handle).
pub fn dragged(
    handle: &str,
    start: (f64, f64, f64, f64),
    d: (f64, f64),
    grid: i64,
    on: bool,
) -> [f64; 4] {
    let (x, y, w, h) = start;
    let (dx, dy) = d;
    let sn = |v: f64| snap(v, grid, on);
    if handle == "move" {
        return [sn(x + dx), sn(y + dy), w, h];
    }
    let (mut l, mut t, mut r, mut b) = (x, y, x + w, y + h);
    if handle.contains('w') {
        l = sn(x + dx).min(r - 4.0);
    }
    if handle.contains('e') {
        r = sn(x + w + dx).max(l + 4.0);
    }
    if handle.contains('n') {
        t = sn(y + dy).min(b - 4.0);
    }
    if handle.contains('s') {
        b = sn(y + h + dy).max(t + 4.0);
    }
    [l, t, r - l, b - t]
}

/// Where Align puts an element on the canvas (this port's own; Python
/// aligns by dragging): an edge, or a middle, of the canvas (inside a
/// terminal's bezel).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlignTo {
    Left,
    Centre,
    Right,
    Top,
    Middle,
    Bottom,
}

/// `rect` aligned in the area `(x, y, w, h)`.
pub fn aligned(rect: (f64, f64, f64, f64), area: (f64, f64, f64, f64), to: AlignTo) -> [f64; 4] {
    let (mut x, mut y, w, h) = rect;
    let (ax, ay, aw, ah) = area;
    match to {
        AlignTo::Left => x = ax,
        AlignTo::Centre => x = ax + (aw - w) / 2.0,
        AlignTo::Right => x = ax + aw - w,
        AlignTo::Top => y = ay,
        AlignTo::Middle => y = ay + (ah - h) / 2.0,
        AlignTo::Bottom => y = ay + ah - h,
    }
    [whole(x), whole(y), w, h]
}

// ---------------------------------------------------------------------------
// Pages
// ---------------------------------------------------------------------------

fn strs(v: &[String]) -> Value {
    Value::Array(v.iter().map(|p| Value::Str(p.clone())).collect())
}

/// `_ask_page_name`'s clean-up of what was typed ('' for nothing).
pub fn page_name(typed: &str) -> String {
    let t = typed.trim();
    if t.is_empty() {
        String::new()
    } else {
        unique_name(&Map::new(), t)
    }
}

/// The name Add page... offers.
pub fn next_page_name(layout: &Map) -> String {
    let n = gui::pages_of(layout).len();
    format!("Page{}", if n > 0 { n + 1 } else { 2 })
}

/// `add_page()` once named; false for a name already there.
pub fn add_page(layout: &mut Map, name: &str) -> bool {
    let mut pages = gui::pages_of(layout);
    if name.is_empty()
        || pages
            .iter()
            .any(|p| p.to_lowercase() == name.to_lowercase())
    {
        return false;
    }
    if pages.is_empty() {
        pages = vec!["Main".into()];
        layout.insert("page", s("Main"));
    }
    pages.push(name.into());
    layout.insert("pages", strs(&pages));
    true
}

/// `rename_page()` once named.
pub fn rename_page(layout: &mut Map, old: &str, name: &str) -> bool {
    if old.is_empty() || name.is_empty() || name == old {
        return false;
    }
    let low = old.to_lowercase();
    let pages: Vec<String> = gui::pages_of(layout)
        .into_iter()
        .map(|p| if p == old { name.to_string() } else { p })
        .collect();
    layout.insert("pages", strs(&pages));
    if text_of(layout, "page").to_lowercase() == low {
        layout.insert("page", s(name));
    }
    for e in elements_mut(layout)
        .into_iter()
        .flatten()
        .filter_map(Value::as_object_mut)
    {
        for k in ["page", "goto"] {
            if text_of(e, k).to_lowercase() == low {
                e.insert(k, s(name));
            }
        }
        if kind_of(e) == "list" {
            let items = match e.get("items") {
                Some(Value::Array(v)) => v.clone(),
                _ => Vec::new(),
            };
            let items = items
                .into_iter()
                .map(|i| {
                    let t = py_str(&i);
                    if gui::row_page(&t).to_lowercase() == low {
                        Value::Str(format!("{} => {name}", gui::row_text(&t)))
                    } else {
                        i
                    }
                })
                .collect();
            e.insert("items", Value::Array(items));
        }
    }
    true
}

/// How many elements are only on `page`.
pub fn only_on(layout: &Map, page: &str) -> usize {
    let low = page.to_lowercase();
    elements(layout)
        .iter()
        .filter_map(Value::as_object)
        .filter(|e| text_of(e, "page").to_lowercase() == low)
        .count()
}

/// `delete_page()` once confirmed.
pub fn delete_page(layout: &mut Map, page: &str) {
    let low = page.to_lowercase();
    let pages: Vec<String> = gui::pages_of(layout)
        .into_iter()
        .filter(|p| p != page)
        .collect();
    let many = pages.len() > 1;
    if let Some(v) = elements_mut(layout) {
        v.retain(|e| {
            e.as_object()
                .map_or(true, |e| text_of(e, "page").to_lowercase() != low)
        });
        if !many {
            for e in v.iter_mut().filter_map(Value::as_object_mut) {
                e.insert("page", s(""));
            }
        }
    }
    layout.insert(
        "pages",
        if many {
            strs(&pages)
        } else {
            Value::Array(Vec::new())
        },
    );
    layout.insert("page", s(if many { &pages[0] } else { "" }));
}

// ---------------------------------------------------------------------------
// Parameters
// ---------------------------------------------------------------------------

/// The Parameters box's text: one `name=value` a line.
pub fn params_text(layout: &Map) -> String {
    gui::params_of(layout)
        .map(|p| {
            p.iter()
                .map(|(k, v)| format!("{}={}", k.as_str(), py_str(v)))
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default()
}

/// `set_params()`: the text read back.
pub fn params_from(text: &str) -> Value {
    let mut m = Map::new();
    for line in text.lines() {
        if let Some((k, v)) = line.split_once('=') {
            if !k.trim().is_empty() {
                m.insert(k.trim(), s(v.trim()));
            }
        }
    }
    Value::Object(m)
}

// ---------------------------------------------------------------------------
// .fiogui files
// ---------------------------------------------------------------------------

/// `gui_file_text(layout)`.
pub fn gui_file_text(layout: &Map) -> Result<String, String> {
    let mut m = Map::new();
    m.insert("format", s("fiogui"));
    m.insert("version", Value::Int(1));
    m.insert("layout", Value::Object(layout.clone()));
    let opts = fio_json::DumpOptions {
        indent: Some(2),
        allow_nan: false,
        ..Default::default()
    };
    fio_json::try_dumps(&Value::Object(m), &opts).map(|t| t + "\n")
}

/// `layout_from_gui_file(text)`: the layout, or why it is not one.
pub fn layout_from_gui_file(data: &[u8]) -> Result<Map, String> {
    let data = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data);
    let doc = fio_json::parse_bytes(data).map_err(|e| format!("not a GUI file: {e:?}"))?;
    let mut held = Some(&doc);
    if doc.get("format").and_then(Value::as_str) == Some("fiogui") {
        let version = doc
            .get("version")
            .filter(|v| v.truthy())
            .and_then(gui::float_of)
            .unwrap_or(1.0);
        if version as i64 > 1 {
            return Err("made by a newer Fio".into());
        }
        held = doc.get("layout");
    }
    match held.and_then(Value::as_object) {
        Some(m)
            if m.contains_key("size")
                && m.get("elements").map_or(true, |e| e.as_array().is_some()) =>
        {
            Ok(m.clone())
        }
        _ => Err("not a GUI file: no GUI layout in it".into()),
    }
}

/// `save_gui_file(layout, path)`: written whole or not at all, its folder
/// made if need be.
pub fn save_gui_file(layout: &Map, path: &std::path::Path) -> Result<(), String> {
    let text = gui_file_text(layout)?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = std::path::PathBuf::from(tmp);
    std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

/// The file name Save GUI As... offers: the carrier's name, made safe.
pub fn gui_file_name(carrier: &str) -> String {
    let carrier = if carrier.is_empty() { "gui" } else { carrier };
    let t: String = carrier
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let t = t.trim_matches('_');
    format!(
        "{}{GUI_FILE_EXTENSION}",
        if t.is_empty() { "gui" } else { t }
    )
}

/// `for_carrier`'s blank layout: a canvas of the face's shape.
pub fn blank_layout(face: Option<(f64, f64)>, model: bool) -> Map {
    let mut m = new_layout(face.map(|(w, h)| canvas_for(w, h, gui::DEFAULT_CANVAS)));
    if model {
        for_model_screen(&mut m);
    }
    m
}

// ---------------------------------------------------------------------------
// One face being edited
// ---------------------------------------------------------------------------

/// `GuiEditorWindow`'s state that is not a widget: the layout, what is
/// selected, the page looked at and the grid. Each edit returns whether it
/// changed the layout.
#[derive(Clone, Debug)]
pub struct Design {
    pub layout: Map,
    pub selected: Option<usize>,
    /// The page looked at (`None`: the start page).
    pub view: Option<String>,
    pub grid: i64,
    pub snap: bool,
}

impl Design {
    pub fn new(layout: Map) -> Design {
        Design {
            layout,
            selected: None,
            view: None,
            grid: 8,
            snap: true,
        }
    }

    pub fn element(&self) -> Option<&Map> {
        elements(&self.layout).get(self.selected?)?.as_object()
    }

    pub fn page(&self) -> String {
        view_page(&self.layout, self.view.as_deref())
    }

    /// `select(index)`: an element of another page turns to it.
    pub fn select(&mut self, index: Option<usize>) {
        self.selected = index.filter(|&i| i < elements(&self.layout).len());
        if let Some(e) = self.element() {
            if !on_page(e, &self.page()) {
                self.view = Some(text_of(e, "page"));
            }
        }
    }

    /// The layout as the map holds it now (an undo, another window): the
    /// selection stays while its element is there.
    pub fn adopt(&mut self, layout: Map) {
        self.layout = layout;
        let i = self.selected;
        self.select(i);
    }

    /// The layout replaced (`new_gui`, `paste_gui`, `load_gui`).
    pub fn replace(&mut self, layout: Map) {
        self.layout = layout;
        self.selected = None;
        self.view = None;
    }

    pub fn add(&mut self, kind: &str) {
        let page = self.page();
        let i = add_element(&mut self.layout, kind, &page);
        self.select(Some(i));
    }

    pub fn duplicate(&mut self) -> bool {
        let Some(i) = self
            .selected
            .and_then(|i| duplicate_element(&mut self.layout, i, self.grid))
        else {
            return false;
        };
        self.select(Some(i));
        true
    }

    pub fn delete(&mut self) -> bool {
        let gone = self
            .selected
            .is_some_and(|i| delete_element(&mut self.layout, i));
        if gone {
            self.select(None);
        }
        gone
    }

    pub fn order(&mut self, step: i64) -> bool {
        let Some(i) = self
            .selected
            .and_then(|i| move_element(&mut self.layout, i, step))
        else {
            return false;
        };
        self.select(Some(i));
        true
    }

    /// Set a field of the selected element.
    pub fn set(&mut self, field: &str, value: Value) -> bool {
        self.element().is_some() && set_field(&mut self.layout, self.selected, field, value)
    }

    /// Set a field of the screen.
    pub fn set_screen(&mut self, field: &str, value: Value) -> bool {
        set_field(&mut self.layout, None, field, value)
    }

    pub fn set_rect(&mut self, r: [f64; 4]) -> bool {
        self.selected
            .is_some_and(|i| set_rect(&mut self.layout, i, r))
    }

    /// Drag the selected element from the rectangle `start` by `d`.
    pub fn drag(&mut self, handle: &str, start: (f64, f64, f64, f64), d: (f64, f64)) -> bool {
        self.set_rect(dragged(handle, start, d, self.grid, self.snap))
    }

    /// `_page_picked(page)`.
    pub fn look_at(&mut self, page: &str) {
        self.view = Some(page.into());
        if self.element().is_some_and(|e| !on_page(e, page)) {
            self.selected = None;
        }
    }

    pub fn add_page(&mut self, name: &str) -> bool {
        let ok = add_page(&mut self.layout, name);
        if ok {
            self.view = Some(name.into());
            self.selected = None;
        }
        ok
    }

    pub fn rename_page(&mut self, name: &str) -> bool {
        let old = self.page();
        let ok = rename_page(&mut self.layout, &old, name);
        if ok {
            self.view = Some(name.into());
        }
        ok
    }

    pub fn delete_page(&mut self) -> bool {
        let page = self.page();
        if page.is_empty() {
            return false;
        }
        delete_page(&mut self.layout, &page);
        self.view = None;
        self.selected = None;
        true
    }

    /// `_match_face()`: the canvas gets the shape of a face `w` x `h`, its
    /// longest side kept.
    pub fn match_face(&mut self, w: f64, h: f64) -> bool {
        let (cw, ch) = canvas_size(&self.layout);
        let size = canvas_for(w, h, cw.max(ch));
        self.set_screen(
            "size",
            Value::Array(size.iter().map(|&v| Value::Int(v)).collect()),
        )
    }

    /// `_element_under(point)`: the topmost element of the page looked at.
    pub fn under(&self, x: f64, y: f64) -> Option<usize> {
        let page = self.page();
        elements(&self.layout)
            .iter()
            .enumerate()
            .rev()
            .find_map(|(i, e)| {
                let e = e.as_object()?;
                let (ex, ey, w, h) = element_rect(e);
                (on_page(e, &page) && ex <= x && x <= ex + w && ey <= y && y <= ey + h).then_some(i)
            })
    }
}
