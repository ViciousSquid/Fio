//! GUI surfaces: a brush face (or a Prop's model screen) that is an
//! interactive screen -- the layout model, its values, hit testing, presses,
//! the GUI inputs and where a face lies in the world.
//!
//! Python reference: `engine/gui_surface.py` (the module this ports, function
//! by function; each item names its Python original) and
//! `engine/gui_bindings.py` (what `{store.key}` reads). Drawing a layout is
//! the renderer's (`fio-app/src/gui_bake.rs`); aiming and pressing in Play
//! is `crate::gui_runtime`; model screens are `crate::gui_models`.
//!
//! Where a GUI lives (unchanged from Python, so maps stay compatible): on a
//! brush under `gui_faces` (`{face key: layout}`), on a Prop under
//! `properties.gui_faces` (`{material: layout}`). A layout is plain JSON.
//! **One addition:** a layout's `zoom` (bool, missing = off): with it on, the
//! screen is used Fallout-style (`crate::gui_runtime`); Python has no such
//! key and ignores it.
//!
//! No GPU and no window: the session, the editor and the renderer use it.

use fio_dice::Rolled;
use fio_geometry::placement::{self, CentreHalf, Runtime};
use fio_geometry::py::py_str;
use fio_geometry::Solver;
use fio_json::{Map, Value};
use fio_logic::values::{
    compare, format_value, load_json_value, parse_str, split_comparison, to_number, Num,
};
use fio_logic::StateValue;
use fio_world::Kind;
use std::sync::Arc;

/// `GUI_TEXTURE` (`tool_textures.GUI`).
pub const GUI_TEXTURE: &str = fio_geometry::tool_textures::GUI;
/// `LAYOUTS_KEY`.
pub const LAYOUTS_KEY: &str = "gui_faces";
/// The layout key of the Zoom setting (new in the port; absent = off).
pub const ZOOM_KEY: &str = "zoom";
/// The layout keys of the lock screen (new in the port; absent = no lock):
/// whether a key item opens it, and which.
pub const NEEDS_KEY: &str = "needs_key";
pub const KEY_NAME: &str = "key_name";
/// What a face that needs a key fires.
pub const LOCK_OUTPUTS: [(&str, &str); 2] = [
    (
        "OnUnlocked",
        "Fired when the player opens the lock screen with its key",
    ),
    (
        "OnLockedUse",
        "Fired when the player uses the lock screen without its key",
    ),
];
/// `DEFAULT_CANVAS`.
pub const DEFAULT_CANVAS: i64 = 512;
/// `MAX_BAKE_SIDE`.
pub const MAX_BAKE_SIDE: f64 = 2048.0;
/// `USE_REACH`: how far from the eye a GUI can be used.
pub const USE_REACH: f64 = 128.0;
/// `CUT_CORNERS`.
pub const CUT_CORNERS: [&str; 5] = [
    "none",
    "top_left",
    "top_right",
    "bottom_left",
    "bottom_right",
];
/// `CUT_CORNER_FRACTION`.
pub const CUT_CORNER_FRACTION: f64 = 0.28;
/// `KEYPAD_MAX_LENGTH`, `CODE_*`.
pub const KEYPAD_MAX_LENGTH: usize = 12;
pub const CODE_CORRECT_OUTPUT: &str = "OnCodeCorrect";
pub const CODE_WRONG_OUTPUT: &str = "OnCodeWrong";
pub const CODE_CORRECT_MESSAGE: &str = "ACCESS GRANTED";
pub const CODE_WRONG_MESSAGE: &str = "WRONG CODE";
/// `LIST_ITEM_SEPARATOR`.
pub const LIST_ITEM_SEPARATOR: char = '|';
/// `DEFAULT_COLUMNS`, `_TERMINAL_ADVANCE`, `_TERMINAL_LINE`.
pub const DEFAULT_COLUMNS: f64 = 48.0;
pub const TERMINAL_ADVANCE: f64 = 0.4;
pub const TERMINAL_LINE: f64 = 1.0;
/// `STYLES`.
pub const STYLES: [&str; 2] = ["modern", "terminal"];

/// `GUI_INPUTS`: `(name, description, takes a parameter)`.
pub const GUI_INPUTS: [(&str, &str, bool); 24] = [
    ("SetGuiText", "Set an element's text (param: \"element,text\"; \\n: new line); of an image: the picture it shows", true),
    ("ShowElement", "Show an element (param: element name)", true),
    ("HideElement", "Hide an element (param: element name)", true),
    ("EnableElement", "Let a button or list be used (param: element name)", true),
    ("DisableElement", "Grey out a button or list (param: element name)", true),
    ("SetGuiBackground", "Show this image behind the GUI (param: a texture; empty for none)", true),
    ("ShowGuiImage", "Fill the whole GUI with an image or a GIF, which plays from its start (param: a texture; empty: the GUI again)", true),
    ("HideGuiImage", "Show the GUI again in place of ShowGuiImage's image", false),
    ("SelectListItem", "Select a list row (param: \"list,row\"; row from 0, or the item's text)", true),
    ("SetGuiParam", "Set a parameter its text shows as {param.name} (param: \"name=value\")", true),
    ("SetGuiPage", "Show another page of the GUI (param: the page's name)", true),
    ("GuiOn", "Show the GUI", false),
    ("GuiOff", "Blank the GUI: drawn dark and not usable", false),
    ("ToggleGui", "Blank the GUI if it is on, show it if it is blanked", false),
    ("GuiFor", "Keep a GUI on the screen to these players: the others neither see it nor open it with Escape (param: \"!player !player2\"; empty: everyone)", true),
    ("ToggleElement", "Show an element if it is hidden, hide it if it is shown (param: element name)", true),
    ("PressElement", "Press a button, or choose a list row, or set a slider, as the player would: its outputs fire (param: \"element\", \"list,row\", or \"slider,value\")", true),
    ("SetListItems", "Replace a list's rows (param: \"list,row|row|row\"; a row may end \"=> Page\")", true),
    ("AddListItem", "Add a row to the end of a list (param: \"list,text\")", true),
    ("ClearList", "Remove every row of a list (param: list name)", true),
    ("SetGuiCharacter", "Have a button show a character (param: \"button,character\", such as \"Left,Marine, #c62828\"; none: a plain button)", true),
    ("ChooseCharacter", "Mark a button as the chosen one of its group, or a button's character as that of its page (param: button name; with a minus before it, none of them is chosen)", true),
    ("MoveElement", "Put an element elsewhere on the GUI, and make it another size (param: \"element,x,y\" or \"element,x,y,width,height\")", true),
    ("HighlightElement", "Show an element's text in another colour, which fades back when 2 seconds go by without another (param: \"element,#rrggbb\")", true),
];

/// `GUI_COMMON_OUTPUTS`.
pub const GUI_COMMON_OUTPUTS: [(&str, &str); 5] = [
    ("OnGuiFocus", "Fired when the player starts aiming at the GUI"),
    ("OnGuiBlur", "Fired when the player stops aiming at the GUI"),
    ("OnGuiPage", "Fired when the GUI shows another page (value: its name)"),
    ("OnGuiPress", "Fired when any button is pressed or list row chosen, by the player or PressElement (value: the element's name)"),
    ("OnGuiScroll", "Fired when the mouse wheel is turned over a GUI on the screen that takes the pointer (value: how many notches down, less than 0 for up)"),
];

/// An element hit: `(index, row)`, row -1 for a button or a list's frame.
pub type Hit = (usize, i64);

/// What [`press_element`] fires: `(output, value)`.
pub type Fired = Vec<(String, Option<String>)>;

// ---------------------------------------------------------------------------
// Numbers (`_number`, `_colour`, Python's `round`)
// ---------------------------------------------------------------------------

/// `float(value)` as Python takes it from JSON: numbers, bools, numeric text.
pub fn float_of(v: &Value) -> Option<f64> {
    match v {
        Value::Bool(b) => Some(f64::from(u8::from(*b))),
        Value::Int(i) => Some(*i as f64),
        Value::Float(f) => Some(*f),
        Value::Str(s) => fio_geometry::py::py_float_str(s),
        _ => None,
    }
}

/// `_number(value, default, low, high)`.
pub fn number(v: Option<&Value>, default: f64, low: Option<f64>, high: Option<f64>) -> f64 {
    let Some(n) = v.and_then(float_of) else {
        return default;
    };
    if !n.is_finite() {
        return default;
    }
    let mut n = n;
    if let Some(l) = low {
        n = n.max(l);
    }
    if let Some(h) = high {
        n = n.min(h);
    }
    n
}

/// Python's `round(x)`: half to even.
pub fn py_round(x: f64) -> f64 {
    let r = x.round();
    if (x - x.trunc()).abs() == 0.5 {
        2.0 * (x / 2.0).round()
    } else {
        r
    }
}

/// `_colour(value, default)`: three 0..255 channels.
pub fn colour(v: Option<&Value>, default: [u8; 3]) -> [u8; 3] {
    let Some(items) = v.and_then(Value::as_array) else {
        return default;
    };
    if items.len() < 3 {
        return default;
    }
    let mut out = [0u8; 3];
    for k in 0..3 {
        let Some(f) = float_of(&items[k]) else {
            return default;
        };
        if !f.is_finite() {
            return default;
        }
        out[k] = py_round(f).clamp(0.0, 255.0) as u8;
    }
    out
}

/// Python truthiness of `layout.get(key, default)`.
pub fn flag(m: &Map, key: &str, default: bool) -> bool {
    m.get(key).map_or(default, Value::truthy)
}

/// `str(value or '')`.
fn text_of(v: Option<&Value>) -> String {
    match v {
        Some(v) if v.truthy() => py_str(v),
        _ => String::new(),
    }
}

// ---------------------------------------------------------------------------
// The texture
// ---------------------------------------------------------------------------

/// `is_gui_texture(name)`: `tools/gui` with any case, slash or extension.
pub fn is_gui_texture(name: &str) -> bool {
    if name.is_empty() {
        return false;
    }
    let path = name.replace('\\', "/").to_lowercase();
    let file = path.rsplit('/').next().unwrap_or("");
    let stem = match file.rfind('.') {
        Some(i) => &file[..i],
        None => file,
    };
    stem == "gui" && (path.starts_with("tools/") || path.contains("/tools/"))
}

/// `face_texture(brush, key)` for a brush: the texture face `key` is drawn
/// with ('' for none).
pub fn brush_face_texture(brush: &Map, key: &str) -> String {
    fio_geometry::faces::face_material(brush, key).texture
}

// ---------------------------------------------------------------------------
// Layouts
// ---------------------------------------------------------------------------

/// `layouts(carrier)`: `{face key: layout}` a brush record or a Prop's
/// properties hold (`None` for none).
pub fn layouts(record: &Map) -> Option<&Map> {
    record.get(LAYOUTS_KEY).and_then(Value::as_object)
}

/// `carries_layouts(carrier)`.
pub fn carries_layouts(record: &Map) -> bool {
    record.contains_key(LAYOUTS_KEY)
}

/// `layout_for(brush, key)`.
pub fn layout_for<'a>(record: &'a Map, key: &str) -> Option<&'a Map> {
    layouts(record)?.get(key).and_then(Value::as_object)
}

/// `layout_for`, mutable.
pub fn layout_for_mut<'a>(record: &'a mut Map, key: &str) -> Option<&'a mut Map> {
    record
        .get_mut(LAYOUTS_KEY)?
        .as_object_mut()?
        .get_mut(key)?
        .as_object_mut()
}

/// `gui_faces(brush)`: the keys of the faces of a brush that show a GUI
/// (painted with the GUI texture, with a layout), in stored order.
pub fn brush_gui_faces(brush: &Map) -> Vec<String> {
    let Some(held) = layouts(brush) else {
        return Vec::new();
    };
    held.iter()
        .filter(|(k, l)| l.as_object().is_some() && is_gui_texture(&brush_face_texture(brush, k)))
        .map(|(k, _)| k.to_string())
        .collect()
}

/// `has_gui(brush)`.
pub fn brush_has_gui(brush: &Map) -> bool {
    layouts(brush).is_some_and(|l| !l.is_empty()) && !brush_gui_faces(brush).is_empty()
}

/// Whether a layout uses the Zoom interaction (the port's `zoom` key).
pub fn zoom_of(layout: &Map) -> bool {
    flag(layout, ZOOM_KEY, false)
}

/// The key a locked layout needs; `None` when it is not locked.
pub fn key_needed(layout: &Map) -> Option<String> {
    flag(layout, NEEDS_KEY, false).then(|| {
        let name = py_str_or_empty(layout.get(KEY_NAME));
        if name.is_empty() {
            fio_entities::prop::DEFAULT_KEY_NAME.to_string()
        } else {
            name
        }
    })
}

/// What a locked `layout` shows in Play: the picture of the key, and that
/// it is needed, on the screen's own glass or background.
pub fn lock_screen(layout: &Map, key_name: &str) -> Map {
    let (w, h) = canvas_size(layout);
    let (w, h) = (w as f64, h as f64);
    let side = (h * 0.5).min(w * 0.27);
    let (x, y) = ((w - side * 2.8) / 2.0, (h - side) / 2.0);
    let rect =
        |x: f64, y: f64, w: f64, h: f64| Value::Array([x, y, w, h].map(Value::Float).to_vec());
    let mut key = Map::new();
    key.insert("type", Value::Str("image".into()));
    key.insert("rect", rect(x, y, side, side));
    key.insert(
        "image",
        Value::Str(fio_entities::prop::key_sprite_path(key_name).into()),
    );
    key.insert(OWN_COLOURS, Value::Bool(true));
    let mut text = Map::new();
    text.insert("type", Value::Str("text".into()));
    text.insert("rect", rect(x + side * 1.12, y, side * 1.8, side));
    text.insert("text", Value::Str("needed".into()));
    text.insert("size", Value::Float(side * 0.46));
    text.insert("align", Value::Str("left".into()));
    let mut out = layout.clone();
    for (k, v) in [
        (
            "elements",
            Value::Array(vec![Value::Object(key), Value::Object(text)]),
        ),
        ("pages", Value::Array(Vec::new())),
        ("page", Value::Str("".into())),
        ("background", Value::Str("".into())),
        // (A terminal's text is sized by its columns.)
        ("columns", Value::Float(w / (side * 0.4) / TERMINAL_ADVANCE)),
    ] {
        out.insert(k, v);
    }
    out
}

/// The image `ShowGuiImage` filled the GUI with, and how many times one has
/// been shown (each time a GIF starts again). Only Play sets them.
pub const FULL_IMAGE: &str = "full_image";
pub const FULL_IMAGE_SERIAL: &str = "full_image_serial";

/// The image over the whole of `layout`, if one is shown.
pub fn full_image(layout: &Map) -> Option<&str> {
    layout
        .get(FULL_IMAGE)
        .and_then(Value::as_str)
        .filter(|n| !n.is_empty())
}

/// What `layout` shows while `image` fills it: the image from edge to edge,
/// in its own colours whatever the style.
pub fn full_image_screen(layout: &Map, image: &str) -> Map {
    let mut out = layout.clone();
    for (k, v) in [
        ("style", Value::Str("modern".into())),
        ("elements", Value::Array(Vec::new())),
        ("pages", Value::Array(Vec::new())),
        ("page", Value::Str("".into())),
        ("background", Value::Str(image.into())),
        ("background_colour", Value::Array(vec![Value::Int(0); 3])),
        ("border_width", Value::Int(0)),
        ("cursor", Value::Bool(false)),
    ] {
        out.insert(k, v);
    }
    out
}

/// On an image a terminal must not tint (a key is told by its colour).
pub const OWN_COLOURS: &str = "own_colours";

/// `elements(layout)`.
pub fn elements(layout: &Map) -> &[Value] {
    layout
        .get("elements")
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

/// The elements, mutable (`None` for a broken layout).
pub fn elements_mut(layout: &mut Map) -> Option<&mut Vec<Value>> {
    layout.get_mut("elements").and_then(Value::as_array_mut)
}

fn el(v: &Value) -> &Map {
    static EMPTY: std::sync::OnceLock<Map> = std::sync::OnceLock::new();
    v.as_object().unwrap_or_else(|| EMPTY.get_or_init(Map::new))
}

/// An element's `type` ('' for none).
pub fn kind_of(element: &Map) -> &str {
    element.get("type").and_then(Value::as_str).unwrap_or("")
}

/// An element's `name` as text.
pub fn name_of(element: &Map) -> String {
    text_of(element.get("name"))
}

/// `find_element(layout, name)`: the index of the element called `name`
/// (any case).
pub fn find_element(layout: &Map, name: &str) -> Option<usize> {
    let wanted = name.trim().to_lowercase();
    elements(layout)
        .iter()
        .position(|e| py_str_or_empty(el(e).get("name")).to_lowercase() == wanted)
}

/// `str(element.get('name', ''))`.
fn py_str_or_empty(v: Option<&Value>) -> String {
    v.map(py_str).unwrap_or_default()
}

/// `canvas_size(layout)`: `(w, h)`, never below 1.
pub fn canvas_size(layout: &Map) -> (i64, i64) {
    let int = |v: &Value| -> Option<i64> {
        match v {
            Value::Int(i) => Some(*i),
            Value::Float(f) if f.is_finite() => Some(f.trunc() as i64),
            Value::Bool(b) => Some(i64::from(*b)),
            Value::Str(s) => fio_geometry::py::py_int_str(s),
            _ => None,
        }
    };
    let size = layout.get("size").and_then(Value::as_array);
    let (w, h) = match size {
        Some(s) if s.len() >= 2 => match (int(&s[0]), int(&s[1])) {
            (Some(w), Some(h)) => (w, h),
            _ => (DEFAULT_CANVAS, DEFAULT_CANVAS),
        },
        _ => (DEFAULT_CANVAS, DEFAULT_CANVAS),
    };
    (w.max(1), h.max(1))
}

/// `element_rect(element)`: `(x, y, w, h)`, sizes never negative.
pub fn element_rect(element: &Map) -> (f64, f64, f64, f64) {
    let Some(r) = element.get("rect").and_then(Value::as_array) else {
        return (0.0, 0.0, 0.0, 0.0);
    };
    if r.len() < 4 {
        return (0.0, 0.0, 0.0, 0.0);
    }
    let mut v = [0.0; 4];
    for k in 0..4 {
        match float_of(&r[k]) {
            Some(f) => v[k] = f,
            None => return (0.0, 0.0, 0.0, 0.0),
        }
    }
    (v[0], v[1], v[2].max(0.0), v[3].max(0.0))
}

// ---------------------------------------------------------------------------
// Pages and styles
// ---------------------------------------------------------------------------

/// `pages_of(layout)`.
pub fn pages_of(layout: &Map) -> Vec<String> {
    match layout.get("pages").and_then(Value::as_array) {
        Some(items) => items.iter().map(py_str).filter(|p| !p.is_empty()).collect(),
        None => Vec::new(),
    }
}

/// `current_page(layout)`.
pub fn current_page(layout: &Map) -> String {
    let pages = pages_of(layout);
    if pages.is_empty() {
        return String::new();
    }
    let wanted = text_of(layout.get("page")).to_lowercase();
    pages
        .iter()
        .find(|p| p.to_lowercase() == wanted)
        .unwrap_or(&pages[0])
        .clone()
}

/// `set_page(layout, page)`: whether the shown page changed.
pub fn set_page(layout: &mut Map, page: &str) -> bool {
    let wanted = page.trim().to_lowercase();
    for name in pages_of(layout) {
        if name.to_lowercase() == wanted {
            if current_page(layout) == name
                && layout.get("page").and_then(Value::as_str) == Some(&name)
            {
                return false;
            }
            layout.insert("page", Value::Str(name));
            return true;
        }
    }
    false
}

/// `_ROW_PAGE.split(item, 1)`: `\s*=>\s*`.
fn split_row(item: &str) -> (String, Option<String>) {
    match item.find("=>") {
        None => (item.to_string(), None),
        Some(i) => (
            item[..i].trim_end().to_string(),
            Some(item[i + 2..].trim_start().to_string()),
        ),
    }
}

/// `row_text(item)`.
pub fn row_text(item: &str) -> String {
    split_row(item).0
}

/// `row_page(item)`.
pub fn row_page(item: &str) -> String {
    split_row(item)
        .1
        .map(|p| p.trim().to_string())
        .unwrap_or_default()
}

/// An element's `items`, as text.
pub fn items_of(element: &Map) -> Vec<String> {
    element
        .get("items")
        .and_then(Value::as_array)
        .map_or_else(Vec::new, |v| v.iter().map(py_str).collect())
}

/// `style_of(layout)`.
pub fn style_of(layout: &Map) -> &'static str {
    let v = text_of(layout.get("style")).to_lowercase();
    if v == "terminal" {
        "terminal"
    } else {
        "modern"
    }
}

/// `is_terminal(layout)`.
pub fn is_terminal(layout: &Map) -> bool {
    style_of(layout) == "terminal"
}

/// `terminal_size(layout)`.
pub fn terminal_size(layout: &Map) -> f64 {
    let columns = number(
        layout.get("columns"),
        DEFAULT_COLUMNS,
        Some(8.0),
        Some(200.0),
    );
    canvas_size(layout).0 as f64 / columns / TERMINAL_ADVANCE
}

/// `text_size(layout, element)`.
pub fn text_size(layout: &Map, element: &Map) -> f64 {
    if is_terminal(layout) {
        return terminal_size(layout)
            * if flag(element, "large", false) {
                2.0
            } else {
                1.0
            };
    }
    number(element.get("size"), 24.0, Some(4.0), Some(512.0))
}

/// `list_row_height(element, layout)`.
pub fn list_row_height(element: &Map, layout: Option<&Map>) -> f64 {
    if let Some(l) = layout.filter(|l| is_terminal(l)) {
        return (text_size(l, element) * TERMINAL_LINE * 1.15).max(6.0);
    }
    (number(element.get("size"), 22.0, Some(4.0), None) * 1.45).max(8.0)
}

/// `_list_top(element, layout)`.
pub fn list_top(element: &Map, layout: Option<&Map>) -> f64 {
    if layout.is_some_and(is_terminal) {
        return if flag(element, "frame", false) {
            4.0
        } else {
            0.0
        };
    }
    3.0
}

// ---------------------------------------------------------------------------
// Values: `{store.key}` (gui_surface's bindings, gui_bindings' sources)
// ---------------------------------------------------------------------------

/// `lookup(store, key)`: a value, or `None` for `MISSING`.
pub trait Lookup {
    fn get(&self, store: &str, key: &str) -> Option<StateValue>;
    /// What [`DICE`] shows of the dice called `by`.
    fn roll(&self, _by: &str) -> Shown {
        Shown::Sample
    }
}

/// What there is to see of some dice.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Shown {
    /// Out of Play: any dice, so that their place can be seen.
    Sample,
    /// Not rolled yet.
    Nothing,
    Roll(Arc<Rolled>),
}

/// The picture of an image that is dice (Rust only): the last roll of the
/// LogicDice its `of` names, or of any, drawn as it falls.
pub const DICE: &str = "@dice";

pub fn is_dice(e: &Map) -> bool {
    let picture = e.get("image").and_then(Value::as_str);
    kind_of(e) == "image" && picture.is_some_and(|p| p.trim() == DICE)
}

/// The picture of an image that is the times of the last frames (Rust only):
/// drawn over the GUI on a player's screen; a dark box anywhere else.
pub const GRAPH: &str = "@graph";

pub fn is_graph(e: &Map) -> bool {
    let picture = e.get("image").and_then(Value::as_str);
    kind_of(e) == "image" && picture.is_some_and(|p| p.trim() == GRAPH)
}

/// Whom a button shows, if a character: a picture to choose by (Rust only),
/// as those in Settings > Appearance are.
pub fn character_of(e: &Map) -> Option<&str> {
    let who = e.get(CHARACTER).and_then(Value::as_str).map(str::trim);
    who.filter(|w| kind_of(e) == "button" && !w.is_empty())
}

pub use crate::character::CHARACTER;
/// On the one of a page's characters, or of a [`GROUP`], that is chosen.
pub const CHOSEN: &str = "chosen";
/// On a button: of those with the same word one is chosen, the one pressed
/// last, and looks it (Rust only).
pub const GROUP: &str = "group";

/// Whether `e` is the chosen button of a [`GROUP`].
pub fn is_chosen_of_group(e: &Map) -> bool {
    kind_of(e) == "button" && !text_of(e.get(GROUP)).trim().is_empty() && flag(e, CHOSEN, false)
}

/// On a [`BAR`]: the player sets it, by a press on it or by dragging along
/// it, in steps of its [`STEP`] (Rust only).
pub const DRAGGED: &str = "dragged";
pub const STEP: &str = "step";

pub fn is_slider(e: &Map) -> bool {
    kind_of(e) == BAR && flag(e, DRAGGED, false)
}

/// Half the length of a slider's handle, whose middle stops that far from
/// the slider's ends, as part of how thick the slider is.
pub const HANDLE: f64 = 0.28;

/// The value of the slider `e`, full at `full`, whose handle is at canvas
/// point (`x`, `y`).
pub fn slider_value(e: &Map, full: f64, x: f64, y: f64) -> f64 {
    let (ex, ey, ew, eh) = element_rect(e);
    let way = text_of(e.get("way"));
    let (along, long, thick) = match way.as_str() {
        "left" => (ex + ew - x, ew, eh),
        "up" => (ey + eh - y, eh, ew),
        "down" => (y - ey, eh, ew),
        _ => (x - ex, ew, eh),
    };
    let edge = thick * HANDLE;
    let share = (along - edge) / (long - 2.0 * edge).max(1.0);
    stepped(e, full, share.clamp(0.0, 1.0) * full)
}

/// `value` on the nearest step of the slider `e`; its ends are steps too.
fn stepped(e: &Map, full: f64, value: f64) -> f64 {
    let step = number(e.get(STEP), 1.0, Some(0.0), None);
    let near = match step > 0.0 {
        true => (value / step).round() * step,
        false => value,
    };
    if value >= full {
        full
    } else {
        near.clamp(0.0, full)
    }
}

/// What the slider at `index` is full at, and its value now.
pub fn slider_now(layout: &Map, index: usize, lookup: &dyn Lookup) -> Option<(f64, f64)> {
    let e = elements(layout)
        .get(index)?
        .as_object()
        .filter(|e| is_slider(e))?;
    let lk = LayoutLookup {
        layout,
        inner: lookup,
    };
    let of = |key: &str| {
        let text = format_text(&py_str_or_empty(e.get(key)), Some(&lk));
        number_in(&text)
    };
    Some((
        of("full").filter(|n| *n > 0.0).unwrap_or(100.0),
        of("text").unwrap_or(0.0),
    ))
}

/// The slider at `index` is set to `value`: its output, unless it is there
/// already. One that shows a value of something else (`{store.key}`) is not
/// written: what it is wired to changes that.
pub fn set_slider(layout: &mut Map, index: usize, value: f64, lookup: &dyn Lookup) -> Fired {
    let Some((full, now)) = slider_now(layout, index, lookup) else {
        return Vec::new();
    };
    let usable = {
        let lk = LayoutLookup {
            layout,
            inner: lookup,
        };
        element_enabled(el(&elements(layout)[index]), Some(&lk))
    };
    let Some(Value::Object(e)) = elements_mut(layout).and_then(|v| v.get_mut(index)) else {
        return Vec::new();
    };
    let value = stepped(e, full, value);
    if !usable || value == now {
        return Vec::new();
    }
    let text = format!("{}", (value * 1e6).round() / 1e6);
    if bindings(&text_of(e.get("text"))).is_empty() {
        e.insert("text", Value::Str(text.clone()));
    }
    vec![(slider_output(&text_of(e.get("name"))), Some(text))]
}

/// On a button: the setting of the player's own that it changes, and which
/// way (`music more`). Only the player's press does (Rust only).
pub const OPTION: &str = "option";

/// What `HighlightElement` last gave an element: the colour and which time it
/// was, so that the same colour again is told from the one before.
pub const HIGHLIGHT: &str = "highlight";
const HIGHLIGHT_SERIAL: &str = "highlight_serial";

pub fn highlight_of(e: &Map) -> Option<([u8; 3], i64)> {
    let hex = e.get(HIGHLIGHT)?.as_str()?.trim().strip_prefix('#')?;
    let c = u32::from_str_radix(hex, 16)
        .ok()
        .filter(|_| hex.len() == 6)?;
    let serial = e.get(HIGHLIGHT_SERIAL).and_then(Value::as_i64).unwrap_or(0);
    Some(([(c >> 16) as u8, (c >> 8) as u8, c as u8], serial))
}

/// Element `index` is the chosen one of its group, or of the characters on
/// its page; not `on`: none of those is. Whether that is news.
fn choose_character(layout: &mut Map, index: usize, on: bool) -> bool {
    let of = |v: &Value| {
        let e = v.as_object().filter(|e| kind_of(e) == "button")?;
        let group = text_of(e.get(GROUP)).trim().to_lowercase();
        match group.is_empty() {
            true => character_of(e).map(|_| (false, text_of(e.get("page")).to_lowercase())),
            false => Some((true, group)),
        }
    };
    let Some(all) = elements_mut(layout) else {
        return false;
    };
    let Some(page) = all.get(index).and_then(of) else {
        return false;
    };
    let mut news = false;
    for (i, v) in all.iter_mut().enumerate() {
        if of(v).as_ref() != Some(&page) {
            continue;
        }
        if let Value::Object(e) = v {
            let chosen = on && i == index;
            if flag(e, CHOSEN, false) != chosen {
                e.insert(CHOSEN, Value::Bool(chosen));
                news = true;
            }
        }
    }
    news
}

/// No values at all (`lookup=None`).
pub struct NoLookup;

impl Lookup for NoLookup {
    fn get(&self, _: &str, _: &str) -> Option<StateValue> {
        None
    }
}

/// `layout_lookup(layout, lookup)`: the face's parameters as store `param`,
/// its page as `gui.page`, then `inner`.
pub struct LayoutLookup<'a> {
    pub layout: &'a Map,
    pub inner: &'a dyn Lookup,
}

/// `PARAM_STORE`, `GUI_STORE`.
pub const PARAM_STORE: &str = "param";
pub const GUI_STORE: &str = "gui";

impl Lookup for LayoutLookup<'_> {
    fn get(&self, store: &str, key: &str) -> Option<StateValue> {
        if store == PARAM_STORE {
            return params_of(self.layout)
                .and_then(|p| p.get(key))
                .map(load_json_value);
        }
        if store == GUI_STORE {
            return (key == "page").then(|| StateValue::Str(current_page(self.layout)));
        }
        self.inner.get(store, key)
    }
    fn roll(&self, by: &str) -> Shown {
        self.inner.roll(by)
    }
}

/// `params_of(layout)`.
pub fn params_of(layout: &Map) -> Option<&Map> {
    layout.get("params").and_then(Value::as_object)
}

/// `_BINDING.finditer(text)`: `(start, end, store, key)` of every
/// `{store.key}` (store: no braces, dot or space; key: no braces).
pub fn binding_spans(text: &str) -> Vec<(usize, usize, String, String)> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] != b'{' {
            i += 1;
            continue;
        }
        // The store: one or more characters other than braces, dots and
        // whitespace, then a dot.
        let mut j = i + 1;
        let start = j;
        while j < b.len() && !matches!(b[j], b'{' | b'}' | b'.') && !(b[j] as char).is_whitespace()
        {
            j += 1;
        }
        if j == start || j >= b.len() || b[j] != b'.' {
            i += 1;
            continue;
        }
        let store = &text[start..j];
        // The key: one or more characters other than braces, up to the
        // first closing brace.
        let k0 = j + 1;
        let mut k = k0;
        while k < b.len() && !matches!(b[k], b'{' | b'}') {
            k += 1;
        }
        if k == k0 || k >= b.len() || b[k] != b'}' {
            i += 1;
            continue;
        }
        out.push((i, k + 1, store.to_string(), text[k0..k].trim().to_string()));
        i = k + 1;
    }
    out
}

/// `bindings(text)`.
pub fn bindings(text: &str) -> Vec<(String, String)> {
    binding_spans(text)
        .into_iter()
        .map(|(_, _, s, k)| (s, k))
        .collect()
}

/// `format_text(text, lookup)`: each `{store.key}` replaced by its value
/// (nothing for a missing one); a literal backslash-n starts a new line.
pub fn format_text(text: &str, lookup: Option<&dyn Lookup>) -> String {
    let text = text.replace("\\n", "\n");
    let Some(lookup) = lookup else {
        return text;
    };
    if !text.contains('{') {
        return text;
    }
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for (s, e, store, key) in binding_spans(&text) {
        out.push_str(&text[at..s]);
        if let Some(v) = lookup.get(&store, &key) {
            out.push_str(&format_value(&v));
        }
        at = e;
    }
    out.push_str(&text[at..]);
    out
}

/// `_condition_parts(expression)`: `(negate, store, key, operator, value)`.
pub fn condition_parts(
    expression: &str,
) -> Option<(bool, String, String, Option<&'static str>, String)> {
    let mut e = expression.trim();
    let negate = e.starts_with('!');
    if negate {
        e = e[1..].trim();
    }
    let (left, op, right) = match split_comparison(e) {
        Some((l, o, r)) => (l, Some(o), r),
        None => (e.to_string(), None, String::new()),
    };
    let dot = left.find('.')?;
    Some((
        negate,
        left[..dot].trim().to_string(),
        left[dot + 1..].trim().to_string(),
        op,
        right,
    ))
}

/// `condition_holds(expression, lookup)`.
pub fn condition_holds(expression: &str, lookup: Option<&dyn Lookup>) -> bool {
    if expression.trim().is_empty() {
        return true;
    }
    let (Some((negate, store, key, op, expected)), Some(lookup)) =
        (condition_parts(expression), lookup)
    else {
        return false;
    };
    let result = match lookup.get(&store, &key) {
        None => false,
        Some(value) => match op {
            None => match &value {
                StateValue::Str(s) => !matches!(
                    s.trim().to_lowercase().as_str(),
                    "" | "0" | "false" | "no" | "off" | "null"
                ),
                StateValue::Bool(b) => *b,
                v => match to_number(v, Num::Int(0)) {
                    Num::Int(i) => i != 0,
                    Num::Float(f) => f != 0.0,
                    _ => true,
                },
            },
            Some(op) => compare(&value, &parse_str(&expected), op),
        },
    };
    if negate {
        !result
    } else {
        result
    }
}

/// `layout_bindings(layout)`: every `(store, key)` its text and conditions
/// read.
pub fn layout_bindings(layout: &Map) -> Vec<(String, String)> {
    let mut found = Vec::new();
    for e in elements(layout) {
        let e = el(e);
        if let Some(t) = e.get("text") {
            found.extend(bindings(&py_str(t)));
        }
        if let (BAR, Some(t)) = (kind_of(e), e.get("full")) {
            found.extend(bindings(&py_str(t)));
        }
        for item in items_of(e) {
            found.extend(bindings(&item));
        }
        for field in ["enabled_if", "visible_if"] {
            let text = py_str_or_empty(e.get(field));
            if !text.trim().is_empty() {
                if let Some((_, s, k, _, _)) = condition_parts(&text) {
                    found.push((s, k));
                }
            }
        }
    }
    found
}

/// `INTERACTIVE_TYPES`.
pub const INTERACTIVE_TYPES: [&str; 3] = ["button", "list", "flapboard"];

/// `is_interactive(layout)`: whether it can change while shown.
pub fn is_interactive(layout: &Map) -> bool {
    layout.get("pages").is_some_and(Value::truthy)
        || elements(layout)
            .iter()
            .any(|e| INTERACTIVE_TYPES.contains(&kind_of(el(e))) || is_slider(el(e)))
        || !layout_bindings(layout).is_empty()
}

/// `element_shown(element, lookup)`.
pub fn element_shown(element: &Map, lookup: Option<&dyn Lookup>) -> bool {
    if !flag(element, "visible", true) {
        return false;
    }
    let page = text_of(element.get("page"));
    if !page.is_empty() {
        if let Some(l) = lookup {
            if let Some(shown) = l.get(GUI_STORE, "page") {
                if format_value(&shown).to_lowercase() != page.to_lowercase() {
                    return false;
                }
            }
        }
    }
    condition_holds(&py_str_or_empty(element.get("visible_if")), lookup)
}

/// `element_enabled(element, lookup)`.
pub fn element_enabled(element: &Map, lookup: Option<&dyn Lookup>) -> bool {
    if !element_shown(element, lookup) || !flag(element, "enabled", true) {
        return false;
    }
    condition_holds(&py_str_or_empty(element.get("enabled_if")), lookup)
}

// ---------------------------------------------------------------------------
// I/O names
// ---------------------------------------------------------------------------

/// `_io_word(name)`.
fn io_word(name: &str) -> String {
    let word: String = name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect();
    let mut chars = word.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

/// `button_output(name)`: `On<Name>`.
pub fn button_output(name: &str) -> String {
    let word = io_word(name);
    if word.is_empty() {
        return word;
    }
    let chars: Vec<char> = word.chars().collect();
    if word.to_lowercase().starts_with("on") && chars.len() > 2 && chars[2].is_uppercase() {
        return word;
    }
    format!("On{word}")
}

/// `list_output(name)`: `On<Name>Select`.
pub fn list_output(name: &str) -> String {
    let word = io_word(name);
    if word.is_empty() {
        word
    } else {
        format!("On{word}Select")
    }
}

/// A slider's output: `On<Name>Change`, with its value.
pub fn slider_output(name: &str) -> String {
    match io_word(name) {
        word if word.is_empty() => word,
        word => format!("On{word}Change"),
    }
}

/// `row_outputs(element)`: `(row, output, text)` of a list with
/// `row_outputs` on.
pub fn row_outputs(element: &Map) -> Vec<(usize, String, String)> {
    if kind_of(element) != "list" || !flag(element, "row_outputs", false) {
        return Vec::new();
    }
    let base = list_output(&text_of(element.get("name")));
    if base.is_empty() {
        return Vec::new();
    }
    let stem = &base[..base.len() - "Select".len()];
    let mut out = Vec::new();
    let mut seen = vec![base.to_lowercase()];
    for (row, item) in items_of(element).iter().enumerate() {
        let text = row_text(item);
        let word: String = text
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect();
        let mut name = String::new();
        if !word.is_empty() {
            let mut cs = word.chars();
            let first: String = cs
                .next()
                .map(|c| c.to_uppercase().collect())
                .unwrap_or_default();
            name = format!("{stem}{first}{}", cs.as_str());
        }
        if word.is_empty() || seen.contains(&name.to_lowercase()) {
            name = format!("{stem}Row{}", row + 1);
        }
        seen.push(name.to_lowercase());
        out.push((row, name, text));
    }
    out
}

/// `row_output(element, row)`.
pub fn row_output(element: &Map, row: usize) -> String {
    row_outputs(element)
        .into_iter()
        .find(|(r, _, _)| *r == row)
        .map(|(_, n, _)| n)
        .unwrap_or_default()
}

/// `element_output(element)`.
pub fn element_output(element: &Map) -> String {
    match kind_of(element) {
        "button" => button_output(&text_of(element.get("name"))),
        "list" => list_output(&text_of(element.get("name"))),
        _ if is_slider(element) => slider_output(&text_of(element.get("name"))),
        _ => String::new(),
    }
}

/// `brush_outputs(brush)`'s names, for layouts `faces` (the GUI faces'):
/// the common outputs, then each button's and list's (and its rows'), then
/// a keypad's two.
pub fn outputs_of(faces: &[&Map]) -> Vec<String> {
    if faces.is_empty() {
        return Vec::new();
    }
    let mut out: Vec<String> = GUI_COMMON_OUTPUTS
        .iter()
        .map(|(n, _)| n.to_string())
        .collect();
    let mut seen: Vec<String> = out.iter().map(|n| n.to_lowercase()).collect();
    for layout in faces {
        for e in elements(layout) {
            let e = el(e);
            let name = element_output(e);
            if name.is_empty() || seen.contains(&name.to_lowercase()) {
                continue;
            }
            seen.push(name.to_lowercase());
            out.push(name);
            for (_, row_name, _) in row_outputs(e) {
                if !seen.contains(&row_name.to_lowercase()) {
                    seen.push(row_name.to_lowercase());
                    out.push(row_name);
                }
            }
        }
        let enter = elements(layout)
            .iter()
            .any(|e| py_str_or_empty(el(e).get("action")).to_lowercase() == "enter");
        if enter && !seen.contains(&CODE_CORRECT_OUTPUT.to_lowercase()) {
            seen.push(CODE_CORRECT_OUTPUT.to_lowercase());
            seen.push(CODE_WRONG_OUTPUT.to_lowercase());
            out.push(CODE_CORRECT_OUTPUT.into());
            out.push(CODE_WRONG_OUTPUT.into());
        }
        let flat = crate::gui_on_screen::is_on_screen(layout);
        let own = [
            (flat, crate::gui_on_screen::OUTPUTS),
            (!flat && key_needed(layout).is_some(), LOCK_OUTPUTS),
        ];
        for (_, outputs) in own.into_iter().filter(|o| o.0) {
            for (name, _) in outputs {
                if !seen.contains(&name.to_lowercase()) {
                    seen.push(name.to_lowercase());
                    out.push(name.into());
                }
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Hit testing
// ---------------------------------------------------------------------------

/// `cut_corner_size(element)`: `(code, size)`.
pub fn cut_corner_size(element: &Map) -> (usize, f64) {
    if kind_of(element) != "button" {
        return (0, 0.0);
    }
    let corner = text_of(element.get("cut_corner")).to_lowercase();
    let corner = if corner.is_empty() {
        "none".to_string()
    } else {
        corner
    };
    match CUT_CORNERS.iter().position(|c| *c == corner) {
        Some(code) if code > 0 => {
            let (_, _, w, h) = element_rect(element);
            (code, (w.min(h) * CUT_CORNER_FRACTION).max(1.0))
        }
        _ => (0, 0.0),
    }
}

/// `_in_cut_corner(element, x, y)`.
fn in_cut_corner(element: &Map, x: f64, y: f64) -> bool {
    let (code, size) = cut_corner_size(element);
    if code == 0 {
        return false;
    }
    let (ex, ey, ew, eh) = element_rect(element);
    let across = if code == 1 || code == 3 {
        x - ex
    } else {
        ex + ew - x
    };
    let down = if code == 1 || code == 2 {
        y - ey
    } else {
        ey + eh - y
    };
    across + down < size
}

/// `element_at(layout, u, v, lookup)`: the topmost button or list (row) at
/// GUI `(u, v)`.
pub fn element_at(layout: &Map, u: f64, v: f64, lookup: &dyn Lookup) -> Option<Hit> {
    if full_image(layout).is_some() {
        return None;
    }
    if !flag(layout, "enabled", true) {
        return None;
    }
    let lk = LayoutLookup {
        layout,
        inner: lookup,
    };
    let (w, h) = canvas_size(layout);
    let (x, y) = (u * w as f64, v * h as f64);
    let items = elements(layout);
    for index in (0..items.len()).rev() {
        let e = el(&items[index]);
        let kind = kind_of(e);
        if !(kind == "button" || kind == "list" || is_slider(e)) || !element_shown(e, Some(&lk)) {
            continue;
        }
        let (ex, ey, ew, eh) = element_rect(e);
        if !(ex <= x && x <= ex + ew && ey <= y && y <= ey + eh) {
            continue;
        }
        if in_cut_corner(e, x, y) {
            continue;
        }
        if kind == "list" {
            let row = ((y - ey - list_top(e, Some(layout))) / list_row_height(e, Some(layout)))
                .floor() as i64;
            let count = items_of(e).len() as i64;
            return Some(if 0 <= row && row < count {
                (index, row)
            } else {
                (index, -1)
            });
        }
        return Some((index, -1));
    }
    None
}

/// The middle of each element that can be pressed now, by index.
pub fn spots(layout: &Map, lookup: &dyn Lookup) -> Vec<(usize, (f64, f64))> {
    let lk = LayoutLookup {
        layout,
        inner: lookup,
    };
    let used = |e: &Map| matches!(kind_of(e), "button" | "list") || is_slider(e);
    elements(layout)
        .iter()
        .map(el)
        .enumerate()
        .filter(|(_, e)| used(e) && element_enabled(e, Some(&lk)))
        .map(|(i, e)| {
            let (x, y, w, h) = element_rect(e);
            (i, (x + w * 0.5, y + h * 0.5))
        })
        .collect()
}

/// `highlight_rect(layout, hit, lookup)`: the canvas rectangle the hover
/// lights, or `None` (nothing, or a greyed-out element).
pub fn highlight_rect(
    layout: &Map,
    hit: Option<Hit>,
    lookup: &dyn Lookup,
) -> Option<(f64, f64, f64, f64)> {
    let (index, row) = hit?;
    let e = el(elements(layout).get(index)?);
    let lk = LayoutLookup {
        layout,
        inner: lookup,
    };
    if !element_enabled(e, Some(&lk)) {
        return None;
    }
    let (x, y, w, h) = element_rect(e);
    if kind_of(e) == "list" {
        if row < 0 {
            return None;
        }
        let rh = list_row_height(e, Some(layout));
        return Some((
            x + 2.0,
            y + list_top(e, Some(layout)) + row as f64 * rh,
            (w - 4.0).max(0.0),
            rh,
        ));
    }
    Some((x, y, w, h))
}

// ---------------------------------------------------------------------------
// Presses and inputs (they write the layout)
// ---------------------------------------------------------------------------

fn truthy_text(v: Option<&Value>) -> bool {
    matches!(
        text_of(v).trim().to_lowercase().as_str(),
        "1" | "yes" | "true" | "on"
    )
}

/// `_keypad_set(layout, typed, message)`.
fn keypad_set(layout: &mut Map, typed: &str, message: &str) {
    let mut held = params_of(layout).cloned().unwrap_or_default();
    let entry = if truthy_text(held.get("mask")) {
        "*".repeat(typed.chars().count())
    } else {
        typed.to_string()
    };
    held.insert("typed", Value::Str(typed.to_string()));
    held.insert("entry", Value::Str(entry));
    held.insert("message", Value::Str(message.to_string()));
    layout.insert("params", Value::Object(held));
}

/// `_keypad_press(layout, element)`: the outputs a keypad key fires
/// besides its own.
fn keypad_press(layout: &mut Map, element: &Map) -> Fired {
    let action = text_of(element.get("action")).to_lowercase();
    if !matches!(action.as_str(), "type" | "clear" | "enter") {
        return Vec::new();
    }
    let held = params_of(layout).cloned().unwrap_or_default();
    let mut typed = text_of(held.get("typed"));
    let code = text_of(held.get("code"));
    match action.as_str() {
        "type" => {
            let limit = if code.is_empty() {
                KEYPAD_MAX_LENGTH
            } else {
                code.chars().count()
            };
            if typed.chars().count() < limit {
                typed.push_str(&text_of(element.get("value")));
            }
            keypad_set(layout, &typed, "");
            Vec::new()
        }
        "clear" => {
            keypad_set(layout, "", "");
            Vec::new()
        }
        _ => {
            let correct = !code.is_empty() && typed == code;
            let said = text_of(held.get(if correct {
                "correct_message"
            } else {
                "wrong_message"
            }));
            let message = if said.is_empty() {
                (if correct {
                    CODE_CORRECT_MESSAGE
                } else {
                    CODE_WRONG_MESSAGE
                })
                .to_string()
            } else {
                said
            };
            keypad_set(layout, "", &message);
            vec![(
                (if correct {
                    CODE_CORRECT_OUTPUT
                } else {
                    CODE_WRONG_OUTPUT
                })
                .to_string(),
                Some(typed),
            )]
        }
    }
}

/// `press_element(layout, index, row, lookup)`: press element `index` (row
/// `row` of a list). Returns `(output, value)` to fire on the carrier
/// (nothing for a greyed-out element).
pub fn press_element(layout: &mut Map, index: usize, row: i64, lookup: &dyn Lookup) -> Fired {
    let Some(element) = elements(layout)
        .get(index)
        .and_then(Value::as_object)
        .cloned()
    else {
        return Vec::new();
    };
    {
        let lk = LayoutLookup {
            layout,
            inner: lookup,
        };
        if !element_enabled(&element, Some(&lk)) {
            return Vec::new();
        }
    }
    let mut fired: Fired = Vec::new();
    let goto;
    match kind_of(&element) {
        "button" => {
            choose_character(layout, index, true);
            fired.push((button_output(&text_of(element.get("name"))), None));
            fired.extend(keypad_press(layout, &element));
            goto = text_of(element.get("goto"));
        }
        "list" => {
            let values = items_of(&element);
            if row < 0 || row as usize >= values.len() {
                return Vec::new();
            }
            let r = row as usize;
            // `if element.get('selected', -1) != row: element['selected'] = row`
            let same = match element.get("selected") {
                None => row == -1,
                Some(Value::Int(i)) => *i == row,
                Some(Value::Float(f)) => *f == row as f64,
                Some(Value::Bool(b)) => i64::from(*b) == row,
                Some(_) => false,
            };
            if !same {
                if let Some(Value::Object(e)) = elements_mut(layout).and_then(|v| v.get_mut(index))
                {
                    e.insert("selected", Value::Int(row));
                }
            }
            let text = row_text(&values[r]);
            fired.push((
                list_output(&text_of(element.get("name"))),
                Some(text.clone()),
            ));
            if flag(&element, "row_outputs", false) {
                fired.push((row_output(&element, r), Some(text)));
            }
            goto = row_page(&values[r]);
        }
        _ => return Vec::new(),
    }
    fired.push(("OnGuiPress".into(), Some(text_of(element.get("name")))));
    if !goto.is_empty() && set_page(layout, &goto) {
        fired.push(("OnGuiPage".into(), Some(current_page(layout))));
    }
    fired
}

/// `_split_param(param)`: `"name,rest"`.
fn split_param(param: &str) -> (String, String) {
    match param.find(',') {
        Some(i) => (param[..i].trim().to_string(), param[i + 1..].to_string()),
        None => (param.trim().to_string(), String::new()),
    }
}

/// `list_row(element, row)`: the row `row` names (an index, or an item's
/// text), or -1.
pub fn list_row(element: &Map, row: &str) -> i64 {
    let items = items_of(element);
    let text = row.trim();
    match fio_geometry::py::py_int_str(text) {
        Some(i) => {
            if 0 <= i && (i as usize) < items.len() {
                i
            } else {
                -1
            }
        }
        None => {
            let wanted = text.to_lowercase();
            items
                .iter()
                .position(|i| i.to_lowercase() == wanted)
                .map_or(-1, |i| i as i64)
        }
    }
}

/// Whether `input_lower` is one of [`GUI_INPUTS`].
pub fn is_gui_input(input_lower: &str) -> bool {
    GUI_INPUTS
        .iter()
        .any(|(n, _, _)| n.to_lowercase() == input_lower)
}

/// What a GUI on the screen has different for one player: by that player's
/// number (`Players::acting_id`), by the element's name, and its keys. An
/// input whose parameter begins with a player's word (`@!player2 `) says so
/// ([`apply_for`]); one for everybody takes the same of an element back.
pub const FOR_PLAYERS: &str = fio_format::savegame::GUI_FOR_PLAYERS;

/// The key of an element that an input writes, of those one player can have
/// for themselves.
fn own_key(input_lower: &str, element: &Map) -> Option<&'static str> {
    Some(match input_lower {
        "setguitext" if kind_of(element) == "image" => "image",
        "setguitext" => "text",
        "showelement" | "hideelement" | "toggleelement" => "visible",
        "moveelement" => "rect",
        _ => return None,
    })
}

/// `@!player2 rest`: whose it is, and the rest.
pub fn whose_input(param: &str) -> Option<(u32, &str)> {
    let (who, rest) = param.strip_prefix('@')?.split_once(' ')?;
    Some((fio_logic::player_word(who)?, rest))
}

fn target_name(input_lower: &str, param: &str) -> String {
    let name = match input_lower {
        "setguitext" | "moveelement" => split_param(param).0,
        _ => param.trim().to_string(),
    };
    name.to_lowercase()
}

/// [`apply_input`] for the screen of player `id` alone.
pub fn apply_for(layout: &mut Map, id: u32, input_lower: &str, param: &str) -> bool {
    let mut own = seen_as(layout, id).into_owned();
    let name = target_name(input_lower, param);
    let Some(i) = find_element(&own, &name) else {
        return false;
    };
    let Some(key) = own_key(input_lower, el(&elements(&own)[i])) else {
        return false;
    };
    // (Else it would take back what the others have.)
    own.remove(FOR_PLAYERS);
    apply_input(&mut own, input_lower, param);
    let Some(value) = el(&elements(&own)[i]).get(key).cloned() else {
        return false;
    };
    let map = |v: Option<&Value>| v.and_then(Value::as_object).cloned().unwrap_or_default();
    let id = id.to_string();
    let mut all = map(layout.get(FOR_PLAYERS));
    let mut of = map(all.get(&id));
    let mut has = map(of.get(&name));
    if has.get(key) == Some(&value) {
        return false;
    }
    has.insert(key, value);
    of.insert(name.as_str(), Value::Object(has));
    all.insert(id.as_str(), Value::Object(of));
    layout.insert(FOR_PLAYERS, Value::Object(all));
    true
}

/// Said for everybody, it holds for everybody: nobody has that of the
/// element for themselves any more.
fn takes_back(layout: &mut Map, input_lower: &str, param: &str) {
    if !layout.contains_key(FOR_PLAYERS) {
        return;
    }
    let name = target_name(input_lower, param);
    let key =
        find_element(layout, &name).and_then(|i| own_key(input_lower, el(&elements(layout)[i])));
    let all = layout.get(FOR_PLAYERS).and_then(Value::as_object);
    let (Some(key), Some(mut all)) = (key, all.cloned()) else {
        return;
    };
    let ids: Vec<String> = all.keys().map(|k| k.to_string()).collect();
    for id in ids {
        let has = all
            .get_mut(&id)
            .and_then(Value::as_object_mut)
            .and_then(|of| of.get_mut(&name))
            .and_then(Value::as_object_mut);
        if let Some(has) = has {
            has.remove(key);
        }
    }
    layout.insert(FOR_PLAYERS, Value::Object(all));
}

/// `layout` as player `id` has it on their screen.
pub fn seen_as(layout: &Map, id: u32) -> std::borrow::Cow<'_, Map> {
    let own = layout
        .get(FOR_PLAYERS)
        .and_then(Value::as_object)
        .and_then(|all| all.get(&id.to_string())?.as_object());
    let Some(own) = own else {
        return std::borrow::Cow::Borrowed(layout);
    };
    let mut seen = layout.clone();
    for (name, has) in own.iter() {
        let (Some(i), Some(has)) = (find_element(&seen, name), has.as_object()) else {
            continue;
        };
        if let Some(Value::Object(e)) = elements_mut(&mut seen).and_then(|v| v.get_mut(i)) {
            for (key, value) in has.iter() {
                e.insert(key.to_string(), value.clone());
            }
        }
    }
    std::borrow::Cow::Owned(seen)
}

/// `apply_input(brush, input_name, param)` on one layout: whether anything
/// changed. The caller runs it over every GUI face of the carrier.
pub fn apply_input(layout: &mut Map, input_lower: &str, param: &str) -> bool {
    let mut changed = false;
    let enabled_now = flag(layout, "enabled", true);
    takes_back(layout, input_lower, param);
    match input_lower {
        "guion" => {
            changed |= !matches!(layout.get("enabled"), None | Some(Value::Bool(true)));
            layout.insert("enabled", Value::Bool(true));
        }
        "guioff" => {
            changed |= !matches!(layout.get("enabled"), Some(Value::Bool(false)));
            layout.insert("enabled", Value::Bool(false));
        }
        "setguiparam" => {
            let (key, value) = match param.find('=') {
                Some(i) => (&param[..i], &param[i + 1..]),
                None => (param, ""),
            };
            if !key.trim().is_empty() {
                let mut held = params_of(layout).cloned().unwrap_or_default();
                held.insert(key.trim(), Value::Str(value.trim().to_string()));
                layout.insert("params", Value::Object(held));
                changed = true;
            }
        }
        "setguipage" => changed |= set_page(layout, param),
        "setguibackground" => {
            layout.insert("background", Value::Str(param.trim().to_string()));
            changed = true;
        }
        "showguiimage" | "hideguiimage" => {
            let image = if input_lower == "showguiimage" {
                param.trim()
            } else {
                ""
            };
            if !image.is_empty() {
                let shown = layout
                    .get(FULL_IMAGE_SERIAL)
                    .and_then(Value::as_i64)
                    .unwrap_or(0);
                layout.insert(FULL_IMAGE, Value::Str(image.into()));
                layout.insert(FULL_IMAGE_SERIAL, Value::Int(shown.wrapping_add(1)));
                changed = true;
            } else {
                changed |= layout.remove(FULL_IMAGE).is_some();
            }
        }
        "setguitext" => {
            let (target, text) = split_param(param);
            if let Some(i) = find_element(layout, &target) {
                if let Some(Value::Object(e)) = elements_mut(layout).and_then(|v| v.get_mut(i)) {
                    // (An image's "text" is the picture it shows; Rust only.)
                    let key = if kind_of(e) == "image" { "image" } else { "text" };
                    e.insert(key, Value::Str(text));
                    changed = true;
                }
            }
        }
        "showelement" | "hideelement" | "enableelement" | "disableelement" => {
            if let Some(i) = find_element(layout, param) {
                let field = if matches!(input_lower, "showelement" | "hideelement") {
                    "visible"
                } else {
                    "enabled"
                };
                let on = matches!(input_lower, "showelement" | "enableelement");
                if let Some(Value::Object(e)) = elements_mut(layout).and_then(|v| v.get_mut(i)) {
                    e.insert(field, Value::Bool(on));
                    changed = true;
                }
            }
        }
        "selectlistitem" => {
            let (target, row) = split_param(param);
            if let Some(i) = find_element(layout, &target) {
                if let Some(Value::Object(e)) = elements_mut(layout).and_then(|v| v.get_mut(i)) {
                    if kind_of(e) == "list" {
                        let r = list_row(e, &row);
                        e.insert("selected", Value::Int(r));
                        changed = true;
                    }
                }
            }
        }
        "setguicharacter" => {
            let (target, who) = split_param(param);
            if let Some(i) = find_element(layout, &target) {
                if let Some(Value::Object(e)) = elements_mut(layout).and_then(|v| v.get_mut(i)) {
                    changed = e.get(CHARACTER).and_then(Value::as_str).unwrap_or("") != who;
                    e.insert(CHARACTER, Value::Str(who));
                }
            }
        }
        "highlightelement" => {
            let (target, colour) = split_param(param);
            if let Some(i) = find_element(layout, &target) {
                if let Some(Value::Object(e)) = elements_mut(layout).and_then(|v| v.get_mut(i)) {
                    let n = e.get(HIGHLIGHT_SERIAL).and_then(Value::as_i64).unwrap_or(0);
                    e.insert(HIGHLIGHT, Value::Str(colour));
                    e.insert(HIGHLIGHT_SERIAL, Value::Int(n.wrapping_add(1)));
                    changed = true;
                }
            }
        }
        "choosecharacter" => {
            let none = || find_element(layout, param.trim().strip_prefix('-')?);
            if let Some(i) = find_element(layout, param) {
                changed = choose_character(layout, i, true);
            } else if let Some(i) = none() {
                changed = choose_character(layout, i, false);
            }
        }
        "moveelement" => {
            let (target, place) = split_param(param);
            let to: Option<Vec<f64>> = place
                .split(',')
                .map(|n| n.trim().parse().ok().filter(|n: &f64| n.is_finite()))
                .collect();
            let to = to.filter(|v| matches!(v.len(), 2 | 4));
            if let (Some(i), Some(mut to)) = (find_element(layout, &target), to) {
                if let Some(Value::Object(e)) = elements_mut(layout).and_then(|v| v.get_mut(i)) {
                    let (x, y, w, h) = element_rect(e);
                    to.extend([w, h].into_iter().skip(to.len() - 2));
                    changed = [x, y, w, h] != to[..];
                    if changed {
                        let rect = to.into_iter().map(Value::Float).collect();
                        e.insert("rect", Value::Array(rect));
                    }
                }
            }
        }
        "togglegui" => {
            layout.insert("enabled", Value::Bool(!enabled_now));
            changed = true;
        }
        "toggleelement" => {
            if let Some(i) = find_element(layout, param) {
                if let Some(Value::Object(e)) = elements_mut(layout).and_then(|v| v.get_mut(i)) {
                    let shown = flag(e, "visible", true);
                    e.insert("visible", Value::Bool(!shown));
                    changed = true;
                }
            }
        }
        "setlistitems" | "addlistitem" | "clearlist" => {
            let (target, text) = split_param(param);
            if let Some(i) = find_element(layout, &target) {
                if let Some(Value::Object(e)) = elements_mut(layout).and_then(|v| v.get_mut(i)) {
                    if kind_of(e) == "list" {
                        let rows: Vec<String> = match input_lower {
                            "clearlist" => Vec::new(),
                            "addlistitem" => {
                                let mut r = items_of(e);
                                r.push(text.replace("\\n", " "));
                                r
                            }
                            _ => text
                                .split(LIST_ITEM_SEPARATOR)
                                .map(|r| r.trim().to_string())
                                .filter(|r| !r.is_empty())
                                .collect(),
                        };
                        let n = rows.len() as i64;
                        e.insert(
                            "items",
                            Value::Array(rows.into_iter().map(Value::Str).collect()),
                        );
                        let selected = e
                            .get("selected")
                            .map_or(-1, |v| float_of(v).map_or(-1, |f| f as i64));
                        if !(-1 <= selected && selected < n) {
                            e.insert("selected", Value::Int(-1));
                        }
                        changed = true;
                    }
                }
            }
        }
        _ => {}
    }
    changed
}

/// `press_named(brush, param, lookup)` on one layout: press the element
/// `param` names (`"name"`, or `"list,row"`), as the player would.
pub fn press_named(layout: &mut Map, param: &str, lookup: &dyn Lookup) -> Fired {
    let (target, row) = split_param(param);
    let wanted = target.to_lowercase();
    let found = elements(layout)
        .iter()
        .position(|e| py_str_or_empty(el(e).get("name")).to_lowercase() == wanted);
    let Some(index) = found else {
        return Vec::new();
    };
    let e = el(&elements(layout)[index]);
    if is_slider(e) {
        return match row.trim().parse() {
            Ok(value) => set_slider(layout, index, value, lookup),
            Err(_) => Vec::new(),
        };
    }
    let chosen = if kind_of(e) == "list" {
        list_row(e, &row)
    } else {
        -1
    };
    press_element(layout, index, chosen, lookup)
}

// ---------------------------------------------------------------------------
// The face in the world (`FaceFrame`, `face_frame`)
// ---------------------------------------------------------------------------

type V3 = [f64; 3];

fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn mul(a: V3, s: f64) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn norm(a: V3) -> f64 {
    dot(a, a).sqrt()
}
fn unit(a: V3) -> V3 {
    mul(a, 1.0 / norm(a).max(1e-12))
}

/// `FaceFrame`: where a GUI face is and how GUI space lies on it. A point is
/// `origin + u * right + v * down`; `normal` is outward.
#[derive(Clone, Debug, PartialEq)]
pub struct FaceFrame {
    pub polygon: Vec<V3>,
    pub uv: Vec<[f64; 2]>,
    pub origin: V3,
    pub right: V3,
    pub down: V3,
    pub normal: V3,
    pub width: f64,
    pub height: f64,
}

impl FaceFrame {
    /// `point(u, v)`.
    pub fn point(&self, u: f64, v: f64) -> V3 {
        add(add(self.origin, mul(self.right, u)), mul(self.down, v))
    }

    /// The middle of the GUI rectangle.
    pub fn centre(&self) -> V3 {
        self.point(0.5, 0.5)
    }

    /// `ray_uv(origin, direction, reach)`: `(distance, u, v)` where the ray
    /// meets this face's plane from in front, inside its GUI.
    pub fn ray_uv(&self, o: V3, d: V3, reach: Option<f64>) -> Option<(f64, f64, f64)> {
        let facing = dot(d, self.normal);
        if facing >= -1e-6 {
            return None;
        }
        let t = dot(sub(self.origin, o), self.normal) / facing;
        if t < 0.0 || reach.is_some_and(|r| t > r) {
            return None;
        }
        let hit = sub(add(o, mul(d, t)), self.origin);
        let u = dot(hit, self.right) / dot(self.right, self.right).max(1e-12);
        let v = dot(hit, self.down) / dot(self.down, self.down).max(1e-12);
        if !((0.0..=1.0).contains(&u) && (0.0..=1.0).contains(&v)) {
            return None;
        }
        if !inside_polygon(&self.uv, u, v) {
            return None;
        }
        Some((t, u, v))
    }
}

/// `_inside_polygon(uv, u, v)`: inside the convex polygon, either winding.
pub fn inside_polygon(uv: &[[f64; 2]], u: f64, v: f64) -> bool {
    let n = uv.len();
    if n < 3 {
        return false;
    }
    let mut sign = 0.0;
    for i in 0..n {
        let [ax, ay] = uv[i];
        let [bx, by] = uv[(i + 1) % n];
        let c = (bx - ax) * (v - ay) - (by - ay) * (u - ax);
        if c.abs() < 1e-9 {
            continue;
        }
        if sign == 0.0 {
            sign = c;
        } else if (c > 0.0) != (sign > 0.0) {
            return false;
        }
    }
    true
}

/// `_BOX_FACES`: a box face's corners as signs of the half size, and its
/// outward normal.
fn box_face(key: &str) -> Option<([[f64; 3]; 4], V3)> {
    Some(match key {
        "north" => (
            [
                [-1.0, -1.0, 1.0],
                [1.0, -1.0, 1.0],
                [1.0, 1.0, 1.0],
                [-1.0, 1.0, 1.0],
            ],
            [0.0, 0.0, 1.0],
        ),
        "south" => (
            [
                [1.0, -1.0, -1.0],
                [-1.0, -1.0, -1.0],
                [-1.0, 1.0, -1.0],
                [1.0, 1.0, -1.0],
            ],
            [0.0, 0.0, -1.0],
        ),
        "east" => (
            [
                [1.0, -1.0, 1.0],
                [1.0, -1.0, -1.0],
                [1.0, 1.0, -1.0],
                [1.0, 1.0, 1.0],
            ],
            [1.0, 0.0, 0.0],
        ),
        "west" => (
            [
                [-1.0, -1.0, -1.0],
                [-1.0, -1.0, 1.0],
                [-1.0, 1.0, 1.0],
                [-1.0, 1.0, -1.0],
            ],
            [-1.0, 0.0, 0.0],
        ),
        "top" => (
            [
                [-1.0, 1.0, 1.0],
                [1.0, 1.0, 1.0],
                [1.0, 1.0, -1.0],
                [-1.0, 1.0, -1.0],
            ],
            [0.0, 1.0, 0.0],
        ),
        "down" => (
            [
                [-1.0, -1.0, -1.0],
                [1.0, -1.0, -1.0],
                [1.0, -1.0, 1.0],
                [-1.0, -1.0, 1.0],
            ],
            [0.0, -1.0, 0.0],
        ),
        _ => return None,
    })
}

/// `_authored_face(brush, key)`: `(corners, normal, centre)` of face `key`
/// at the brush's authored placement.
fn authored_face(brush: &Map, key: &str, solver: &dyn Solver) -> Option<(Vec<V3>, V3, V3)> {
    let (corners, normal) = if fio_geometry::brush::brush_has_geometry(brush) {
        let convex = fio_geometry::brush::get_convex(brush, solver)?;
        if !convex.is_valid() {
            return None;
        }
        let face = convex.faces().find(|f| f.key() == key)?;
        if face.indices.len() < 3 {
            return None;
        }
        let corners = face
            .indices
            .iter()
            .map(|&i| convex.mesh.verts[i as usize].to_array())
            .collect();
        (corners, face.normal.to_array())
    } else {
        let (signs, normal) = box_face(key)?;
        let b = placement::authored_box(brush, solver);
        let corners = signs
            .iter()
            .map(|s| [b[0] + s[0] * b[3], b[1] + s[1] * b[4], b[2] + s[2] * b[5]])
            .collect();
        (corners, normal)
    };
    let b = placement::authored_box(brush, solver);
    Some((corners, normal, [b[0], b[1], b[2]]))
}

/// The layout's quarter turns (`rotation` / 90, rounded, mod 4).
pub fn turns_of(layout: Option<&Map>) -> i64 {
    let r = layout.map_or(0.0, |l| number(l.get("rotation"), 0.0, None, None));
    (py_round(r / 90.0) as i64).rem_euclid(4)
}

fn turn3(p: V3, r: Option<&placement::Rot3>) -> V3 {
    match r {
        None => p,
        Some(m) => [dot(m[0], p), dot(m[1], p), dot(m[2], p)],
    }
}

/// `face_frame(brush, key, layout)` for a brush, where it is now (`runtime`:
/// a mover's displacement and spin).
pub fn brush_face_frame(
    brush: &Map,
    key: &str,
    layout: Option<&Map>,
    solver: &dyn Solver,
    runtime: Option<&Runtime>,
) -> Option<FaceFrame> {
    let (corners, normal, authored_centre) = authored_face(brush, key, solver)?;
    let n = norm(normal);
    if n < 1e-9 {
        return None;
    }
    let normal = mul(normal, 1.0 / n);
    // GUI up as authored: the world's up on a wall, north on a floor.
    let mut up = if normal[1].abs() < 0.9 {
        sub([0.0, 1.0, 0.0], mul(normal, normal[1]))
    } else {
        sub([0.0, 0.0, 1.0], mul(normal, normal[2]))
    };
    up = unit(up);
    let mut right = unit(cross(mul(normal, -1.0), up));
    for _ in 0..turns_of(layout) {
        let r = right;
        right = mul(up, -1.0);
        up = r;
    }
    let placed: CentreHalf = placement::placed_box(brush, solver, runtime);
    let rotation = placement::runtime_spin(runtime)
        .and_then(|(axis, angle)| placement::rotation_matrix(axis, angle));
    let centre_now = [placed[0], placed[1], placed[2]];
    let polygon: Vec<V3> = corners
        .iter()
        .map(|c| {
            add(
                turn3(sub(*c, authored_centre), rotation.as_ref()),
                centre_now,
            )
        })
        .collect();
    let normal = turn3(normal, rotation.as_ref());
    let right = turn3(right, rotation.as_ref());
    let up = turn3(up, rotation.as_ref());
    Some(frame_from_polygon(polygon, normal, right, up))
}

/// The tail of `face_frame`: the GUI rectangle over `polygon` in the basis
/// `right` / `up`.
fn frame_from_polygon(polygon: Vec<V3>, normal: V3, right: V3, up: V3) -> FaceFrame {
    let k = polygon.len() as f64;
    let mut middle = [0.0; 3];
    for p in &polygon {
        middle = add(middle, *p);
    }
    middle = mul(middle, 1.0 / k);
    let across: Vec<f64> = polygon
        .iter()
        .map(|p| dot(sub(*p, middle), right))
        .collect();
    let rise: Vec<f64> = polygon.iter().map(|p| dot(sub(*p, middle), up)).collect();
    let left = across.iter().copied().fold(f64::INFINITY, f64::min);
    let top = rise.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let width = (across.iter().copied().fold(f64::NEG_INFINITY, f64::max) - left).max(1e-6);
    let height = (top - rise.iter().copied().fold(f64::INFINITY, f64::min)).max(1e-6);
    let uv = across
        .iter()
        .zip(&rise)
        .map(|(a, r)| [(a - left) / width, (top - r) / height])
        .collect();
    let origin = add(add(middle, mul(right, left)), mul(up, top));
    FaceFrame {
        polygon,
        uv,
        origin,
        right: mul(right, width),
        down: mul(up, -height),
        normal,
        width,
        height,
    }
}

/// A frame from a model screen (`gui_models._face_frame`'s result).
pub fn frame_from_parts(
    polygon: Vec<V3>,
    uv: Vec<[f64; 2]>,
    origin: V3,
    right: V3,
    down: V3,
    normal: V3,
) -> FaceFrame {
    let (width, height) = (norm(right), norm(down));
    FaceFrame {
        polygon,
        uv,
        origin,
        right,
        down,
        normal,
        width,
        height,
    }
}

// ---------------------------------------------------------------------------
// What a GUI shows now (the bake's input)
// ---------------------------------------------------------------------------

/// One element as it is drawn now: shown, enabled, its text and rows with
/// their values filled in.
#[derive(Clone, Debug, PartialEq, Hash)]
pub struct ElementView {
    pub shown: bool,
    pub enabled: bool,
    pub text: String,
    pub items: Vec<String>,
    /// How full a [`BAR`] is, in [`BAR_STEPS`]: what is less than a step
    /// needs no new picture. (Its `text` is left out for the same reason.)
    pub level: u16,
    /// The roll that [`DICE`] shows.
    pub dice: Option<Shown>,
}

/// The element that shows a number as a length (Rust only): `text` is its
/// value, `{player.health}` say, and `full` the value it is full at.
pub const BAR: &str = "bar";
pub const BAR_STEPS: u16 = 1000;

/// The number `text` is, a percentage too (`90 %`).
fn number_in(text: &str) -> Option<f64> {
    let text = text.trim().trim_end_matches('%').trim_end();
    text.parse().ok().filter(|n: &f64| n.is_finite())
}

/// A bar's level: none for a value that is no number, all of it for one past
/// `full`, and never nothing while there is something left.
pub fn bar_level(value: &str, full: &str) -> u16 {
    let number = |t: &str| number_in(t);
    let full = number(full).filter(|n| *n > 0.0).unwrap_or(100.0);
    match number(value).filter(|n| *n > 0.0) {
        Some(n) => ((n / full).min(1.0) * f64::from(BAR_STEPS))
            .round()
            .max(1.0) as u16,
        None => 0,
    }
}

/// `[ElementView]` of a layout, in element order (`bake`'s reads of
/// `element_shown`, `element_enabled`, `format_text`). The renderer bakes
/// from the layout and this; equal views bake equal pictures.
pub fn resolve(layout: &Map, lookup: &dyn Lookup) -> Vec<ElementView> {
    let lk = LayoutLookup {
        layout,
        inner: lookup,
    };
    elements(layout)
        .iter()
        .map(|e| {
            let e = el(e);
            let shown = element_shown(e, Some(&lk));
            let enabled = shown && element_enabled(e, Some(&lk));
            let text = format_text(&py_str_or_empty(e.get("text")), Some(&lk));
            let items = items_of(e)
                .iter()
                .map(|i| format_text(&row_text(i), Some(&lk)))
                .collect();
            if kind_of(e) == BAR {
                let full = format_text(&py_str_or_empty(e.get("full")), Some(&lk));
                return ElementView {
                    shown,
                    enabled,
                    text: String::new(),
                    items,
                    level: bar_level(&text, &full),
                    dice: None,
                };
            }
            ElementView {
                shown,
                enabled,
                text,
                items,
                level: 0,
                dice: is_dice(e)
                    .then(|| lk.roll(&format_text(&py_str_or_empty(e.get("of")), Some(&lk)))),
            }
        })
        .collect()
}

// ---------------------------------------------------------------------------
// gui_bindings: entity values
// ---------------------------------------------------------------------------

/// What the play session knows of an entity beyond its record
/// (`gui_bindings._door_state`, `_mover_node`, `Portal.is_active`).
pub trait LiveValues {
    /// A door's state name, or `None` (then `closed`).
    fn door_state(&self, _brush: fio_world::Handle) -> Option<&'static str> {
        None
    }
    /// A mover's path state `(current_node, waiting)`, and the node it last
    /// reached.
    fn mover_path(&self, _brush: fio_world::Handle) -> Option<(String, bool)> {
        None
    }
    fn mover_reached(&self, _brush: fio_world::Handle) -> String {
        String::new()
    }
    /// A portal's `is_active()` in play.
    fn portal_active(&self, _thing: fio_world::Handle) -> Option<bool> {
        None
    }
    /// What [`DICE`] shows, and `{Name.total}` says, of the dice `by`.
    fn roll(&self, _by: &str) -> Shown {
        Shown::Sample
    }
    /// `{options.key}`: a setting of the player's own ([`OPTION`]).
    fn option(&self, _key: &str) -> Option<StateValue> {
        None
    }
    /// `{player.key}` (`player_value`); `None` outside play.
    fn player(&self, _key: &str) -> Option<StateValue> {
        None
    }
}

/// No session (the editor).
pub struct Authored;
impl LiveValues for Authored {}

/// `gui_bindings._number`: an integral float reads as an int.
fn gb_number(v: Option<&Value>, default: f64) -> StateValue {
    let n = v.and_then(float_of).unwrap_or(default);
    if n.fract() == 0.0 && n.is_finite() && n.abs() < 9.0e15 {
        StateValue::Int(n as i64)
    } else {
        StateValue::Float(n)
    }
}

fn round2(x: f64) -> StateValue {
    StateValue::Float(fio_geometry::py::py_round(x, 2))
}

/// `entity_type(entity)` for a brush record.
pub fn brush_entity_type(rec: &Map) -> String {
    for (f, kind) in [
        ("is_door", "door"),
        ("is_mover", "mover"),
        ("is_trigger", "trigger"),
    ] {
        if flag(rec, f, false) {
            return kind.into();
        }
    }
    match rec.get("type") {
        Some(v) if v.truthy() => py_str(v).to_lowercase(),
        _ => "brush".into(),
    }
}

/// `entity_value(entity, key)`: what `{Name.key}` shows of an entity
/// (`props` its record or properties, `kind` its `entity_type`, `pos` its
/// position, and whether it is hidden and disabled now), or `None`.
pub fn entity_value(
    obj: fio_world::ObjectRef,
    props: &Map,
    (hidden, disabled): (bool, bool),
    kind: &str,
    pos: Option<V3>,
    key: &str,
    live: &dyn LiveValues,
) -> Option<StateValue> {
    use fio_world::ObjectRef;
    let key = key.trim();
    let lowered = key.to_lowercase();
    let typed = match (kind, obj) {
        ("portal", ObjectRef::Thing(h)) => match lowered.as_str() {
            "active" | "open" | "enabled" => Some(StateValue::Bool(
                live.portal_active(h)
                    .unwrap_or_else(|| crate::portals::is_active(props)),
            )),
            "target" => Some(StateValue::Str(text_of(props.get("portal_target")))),
            _ => None,
        },
        ("logic_spawner", _) => {
            let spawned = gb_number(props.get("_spawn_count"), 0.0);
            let most = gb_number(props.get("max_spawn"), 0.0);
            let f = |v: &StateValue| match v {
                StateValue::Int(i) => *i as f64,
                StateValue::Float(f) => *f,
                _ => 0.0,
            };
            match lowered.as_str() {
                "spawned" | "count" => Some(spawned),
                "max" => Some(most),
                "remaining" => (f(&most) > 0.0).then(|| {
                    gb_number(Some(&Value::Float((f(&most) - f(&spawned)).max(0.0))), 0.0)
                }),
                "full" => Some(StateValue::Bool(f(&most) > 0.0 && f(&spawned) >= f(&most))),
                "spawn_type" => Some(StateValue::Str(text_of(props.get("spawn_type")))),
                _ => None,
            }
        }
        ("door", ObjectRef::Brush(h)) => {
            if matches!(lowered.as_str(), "state" | "open" | "closed" | "moving") {
                let name = live.door_state(h).unwrap_or("closed");
                Some(match lowered.as_str() {
                    "state" => StateValue::Str(name.into()),
                    "open" => StateValue::Bool(name == "open"),
                    "closed" => StateValue::Bool(name == "closed"),
                    _ => StateValue::Bool(matches!(name, "opening" | "closing")),
                })
            } else {
                None
            }
        }
        ("mover", ObjectRef::Brush(h)) => match lowered.as_str() {
            "node" => Some(StateValue::Str(live.mover_reached(h))),
            "target" | "waiting" | "moving" => Some(match (live.mover_path(h), lowered.as_str()) {
                (None, "target") => StateValue::Str(String::new()),
                (None, _) => StateValue::Bool(false),
                (Some((node, _)), "target") => StateValue::Str(node),
                (Some((_, w)), "waiting") => StateValue::Bool(w),
                (Some((_, w)), _) => StateValue::Bool(!w),
            }),
            _ => None,
        },
        ("logic_dice", _) => match (live.roll(&text_of(props.get("name"))), lowered.as_str()) {
            (Shown::Roll(r), "total") => Some(StateValue::Int(r.roll.total)),
            (Shown::Roll(r), "faces") => {
                let faces: Vec<String> = r.roll.faces.iter().map(u32::to_string).collect();
                Some(StateValue::Str(faces.join(", ")))
            }
            (Shown::Roll(r), "success") => Some(StateValue::Bool(r.roll.success() == Some(true))),
            (_, "total" | "faces") => Some(StateValue::Str(String::new())),
            (_, "success") => Some(StateValue::Bool(false)),
            _ => None,
        },
        ("monster", _) => match lowered.as_str() {
            "health" => Some(gb_number(props.get("health"), 0.0)),
            "dead" | "alive" => {
                let dead = flag(props, "dead", false)
                    || props.get("health").and_then(float_of).unwrap_or(1.0) <= 0.0;
                Some(StateValue::Bool(if lowered == "dead" {
                    dead
                } else {
                    !dead
                }))
            }
            _ => None,
        },
        _ => None,
    };
    if typed.is_some() {
        return typed;
    }
    match lowered.as_str() {
        "name" => return Some(StateValue::Str(text_of(props.get("name")))),
        "type" => return Some(StateValue::Str(kind.to_string())),
        "gui_on" | "gui_page" => {
            if let Some(held) = layouts(props) {
                let held: Vec<&Map> = held.values().filter_map(Value::as_object).collect();
                if !held.is_empty() {
                    return Some(if lowered == "gui_on" {
                        StateValue::Bool(
                            held.iter()
                                .any(|l| !matches!(l.get("enabled"), Some(Value::Bool(false)))),
                        )
                    } else {
                        StateValue::Str(current_page(held[0]))
                    });
                }
            }
        }
        "enabled" | "disabled" => {
            return Some(StateValue::Bool(disabled == (lowered == "disabled")));
        }
        "hidden" | "visible" => {
            return Some(StateValue::Bool(hidden == (lowered == "hidden")));
        }
        "x" | "y" | "z" => {
            let i = "xyz".find(&lowered).unwrap_or(0);
            return pos.map(|p| round2(p[i]));
        }
        _ => {}
    }
    if key.starts_with('_') {
        return None;
    }
    props.get(key).map(load_json_value)
}

/// `store_lookup` + `world_lookup` over a world: LogicState stores first
/// (`stores`: the session's registry in play; the authored stores in the
/// editor), then `player`, then any named entity.
pub struct WorldLookup<'a> {
    pub world: &'a fio_world::World,
    /// The session's `LogicState._persistent_registry`.
    pub stores: Option<&'a fio_logic::StoreRegistry>,
    /// The session's name index (`find_entity_by_name`); `None`: search the
    /// world's records (the editor).
    pub names: Option<&'a crate::index::EntityIndex>,
    pub live: &'a dyn LiveValues,
    pub solver: &'a dyn Solver,
}

impl WorldLookup<'_> {
    fn authored_store(&self, store: &str, key: &str) -> Option<Option<StateValue>> {
        let things = &self.world.things;
        for r in things.of_kind(Kind::LogicState) {
            let p = &things.props[r];
            let name = match p.get("store_name") {
                Some(v) if v.truthy() => py_str(v),
                _ => text_of(p.get("name")),
            };
            if name != store {
                continue;
            }
            let data = p
                .get("initial_data")
                .map(fio_logic::values::load_store)
                .unwrap_or_default();
            return Some(data.get(key).cloned());
        }
        None
    }

    fn find(&self, name: &str) -> Option<fio_world::ObjectRef> {
        use fio_world::ObjectRef;
        if name.is_empty() {
            return None;
        }
        if let Some(names) = self.names {
            return names.find_by_name(name).and_then(|e| names.object(e));
        }
        let w = self.world;
        if let Some(&r) = w.things.named(name).first() {
            return Some(ObjectRef::Thing(w.things.handle(r)));
        }
        if let Some(&r) = w.brushes.named(name).first() {
            return Some(ObjectRef::Brush(w.brushes.handle(r)));
        }
        None
    }
}

impl Lookup for WorldLookup<'_> {
    fn roll(&self, by: &str) -> Shown {
        self.live.roll(by)
    }
    fn get(&self, store: &str, key: &str) -> Option<StateValue> {
        use fio_world::ObjectRef;
        match self.stores {
            Some(reg) => {
                if let Some(data) = reg.get(store) {
                    return data.get(key).cloned();
                }
            }
            None => {
                if let Some(found) = self.authored_store(store, key) {
                    return found;
                }
            }
        }
        if store.trim().to_lowercase() == "player" {
            return self.live.player(key);
        }
        if store.trim().eq_ignore_ascii_case("options") {
            if let Some(v) = self.live.option(key) {
                return Some(v);
            }
        }
        let obj = self.find(store)?;
        let w = self.world;
        match obj {
            ObjectRef::Brush(h) => {
                let r = w.brushes.row(h)?;
                let rec = &w.brushes.records[r];
                let b = placement::authored_box(rec, self.solver);
                let switched = (w.brushes.hidden(r), flag(rec, "disabled", false));
                entity_value(
                    obj,
                    rec,
                    switched,
                    &brush_entity_type(rec),
                    Some([b[0], b[1], b[2]]),
                    key,
                    self.live,
                )
            }
            ObjectRef::Thing(h) => {
                let r = w.things.row(h)?;
                let props = &w.things.props[r];
                let kind = match props.get("type") {
                    Some(v) if v.truthy() => py_str(v).to_lowercase(),
                    _ => w.things.kind[r].to_lowercase(),
                };
                let switched = (w.things.hidden(r), w.things.disabled(r));
                entity_value(
                    obj,
                    props,
                    switched,
                    &kind,
                    Some(w.things.pos[r].to_array()),
                    key,
                    self.live,
                )
            }
        }
    }
}

#[cfg(test)]
mod tests {
    //! Oracle values from the Python (`python3 -I` at the repo root,
    //! `engine.gui_surface`), quoted per test.
    use super::*;

    fn obj(text: &str) -> Map {
        fio_json::parse(text).unwrap().as_object().unwrap().clone()
    }

    struct Fixed(Vec<(&'static str, &'static str, StateValue)>);
    impl Lookup for Fixed {
        fn get(&self, s: &str, k: &str) -> Option<StateValue> {
            self.0
                .iter()
                .find(|(a, b, _)| *a == s && *b == k)
                .map(|(_, _, v)| v.clone())
        }
    }

    #[test]
    fn one_character_of_a_page_is_chosen() {
        let tile = |name: &str, page: &str, more: &str| {
            format!(
                r#"{{"type":"button","name":"{name}","page":"{page}","character":"Marine"{more}}}"#
            )
        };
        let all = [
            tile("A", "One", r#","chosen":true"#),
            tile("B", "one", ""),
            tile("C", "Two", r#","chosen":true"#),
        ];
        let mut l = obj(&format!(
            r#"{{"pages":["One","Two"],"elements":[{},{{"type":"button","name":"Ok","page":"One"}}]}}"#,
            all.join(",")
        ));
        let chosen = |l: &Map| -> Vec<bool> {
            elements(l)
                .iter()
                .map(|e| flag(el(e), CHOSEN, false))
                .collect()
        };
        assert_eq!(press_named(&mut l, "B", &NoLookup)[0].0, "OnB");
        assert_eq!(chosen(&l), [false, true, true, false]);
        // A plain button chooses nothing.
        press_named(&mut l, "Ok", &NoLookup);
        assert!(!apply_input(&mut l, "choosecharacter", "Ok"));
        assert_eq!(chosen(&l), [false, true, true, false]);
        assert!(apply_input(&mut l, "choosecharacter", "a"));
        assert_eq!(chosen(&l), [true, false, true, false]);
        // None of them, by any of them.
        assert!(apply_input(&mut l, "choosecharacter", "-b"));
        assert_eq!(chosen(&l), [false, false, true, false]);
        assert!(!apply_input(&mut l, "choosecharacter", "-b"));
        assert!(!apply_input(&mut l, "choosecharacter", "-nobody"));
        assert!(apply_input(&mut l, "choosecharacter", "a"));
        assert!(apply_input(
            &mut l,
            "setguicharacter",
            "A,Marine, Hood, #c62828"
        ));
        assert_eq!(
            character_of(el(&elements(&l)[0])),
            Some("Marine, Hood, #c62828")
        );
        assert!(!apply_input(
            &mut l,
            "setguicharacter",
            "A,Marine, Hood, #c62828"
        ));
        // The same colour again is another highlight.
        for n in 1..3 {
            assert!(apply_input(&mut l, "highlightelement", "Ok,#46be64"));
            assert_eq!(
                highlight_of(el(&elements(&l)[3])),
                Some(([0x46, 0xbe, 0x64], n))
            );
        }
        apply_input(&mut l, "highlightelement", "Ok,green");
        assert_eq!(highlight_of(el(&elements(&l)[3])), None);
    }

    #[test]
    fn the_gui_texture_is_tools_gui_in_any_spelling() {
        // is_gui_texture
        for (name, want) in [
            ("tools/gui.png", true),
            ("TOOLS\\GUI.PNG", true),
            ("assets/textures/tools/gui.jpg", true),
            ("tools/guix.png", false),
            ("gui.png", false),
            ("", false),
        ] {
            assert_eq!(is_gui_texture(name), want, "{name}");
        }
    }

    #[test]
    fn output_names_follow_python() {
        // button_output('Floor2') == 'OnFloor2'; button_output('OnFire') ==
        // 'OnFire'; button_output('online') == 'OnOnline';
        // list_output('Floors') == 'OnFloorsSelect'.
        assert_eq!(button_output("Floor2"), "OnFloor2");
        assert_eq!(button_output("OnFire"), "OnFire");
        assert_eq!(button_output("online"), "OnOnline");
        assert_eq!(button_output("my key!"), "OnMykey");
        assert_eq!(list_output("Floors"), "OnFloorsSelect");
        // row_outputs({'type':'list','name':'Floors','row_outputs':True,
        // 'items':['Lobby','Floor 2','Lobby','*']}) ==
        // [(0,'OnFloorsLobby','Lobby'), (1,'OnFloorsFloor2','Floor 2'),
        //  (2,'OnFloorsRow3','Lobby'), (3,'OnFloorsRow4','*')]
        let e = obj(
            r#"{"type":"list","name":"Floors","row_outputs":true,"items":["Lobby","Floor 2","Lobby","*"]}"#,
        );
        let got = row_outputs(&e);
        assert_eq!(
            got,
            vec![
                (0, "OnFloorsLobby".into(), "Lobby".into()),
                (1, "OnFloorsFloor2".into(), "Floor 2".into()),
                (2, "OnFloorsRow3".into(), "Lobby".into()),
                (3, "OnFloorsRow4".into(), "*".into()),
            ]
        );
    }

    #[test]
    fn text_fills_bindings_and_conditions_read_them() {
        let lk = Fixed(vec![
            ("lift", "floor", StateValue::Int(2)),
            ("lift", "busy", StateValue::Bool(false)),
            ("door", "state", StateValue::Str("open".into())),
        ]);
        // format_text('FLOOR {lift.floor} {nope.x}\\nok', lookup) ==
        // 'FLOOR 2 \nok'
        assert_eq!(
            format_text("FLOOR {lift.floor} {nope.x}\\nok", Some(&lk)),
            "FLOOR 2 \nok"
        );
        assert_eq!(format_text("{a b.c} {.x}", Some(&lk)), "{a b.c} {.x}");
        assert!(condition_holds("", None));
        assert!(condition_holds("!lift.busy", Some(&lk)));
        assert!(!condition_holds("lift.busy", Some(&lk)));
        assert!(condition_holds("lift.floor >= 2", Some(&lk)));
        assert!(condition_holds("door.state == open", Some(&lk)));
        assert!(!condition_holds("nope.x", Some(&lk)));
        assert!(condition_holds("!nope.x", Some(&lk)));
        assert!(!condition_holds("lift.busy", None));
    }

    fn keypad() -> Map {
        obj(r#"{"size":[384,512],"params":{"code":"42"},"elements":[
            {"type":"text","name":"Entry","rect":[6,6,372,72],"text":"{param.entry}"},
            {"type":"button","name":"Key4","rect":[24,210,104,86],"text":"4","action":"type","value":"4","cut_corner":"top_left"},
            {"type":"button","name":"Key2","rect":[140,112,104,86],"text":"2","action":"type","value":"2"},
            {"type":"button","name":"Enter","rect":[256,406,104,86],"text":"OK","action":"enter"},
            {"type":"list","name":"Floors","rect":[0,0,100,100],"items":["A","B => Two"],"row_outputs":true}]}"#)
    }

    #[test]
    fn element_at_finds_the_topmost_and_skips_a_cut_corner() {
        let l = keypad();
        // element_at(layout, (24+50)/384, (210+40)/512) == (1, -1)
        assert_eq!(
            element_at(&l, 74.0 / 384.0, 250.0 / 512.0, &NoLookup),
            Some((1, -1))
        );
        // Inside Key4's cut corner (top left, 0.28 * 86 = 24.08 px): none.
        assert_eq!(element_at(&l, 26.0 / 384.0, 212.0 / 512.0, &NoLookup), None);
        // The list is first in hit order only where nothing later covers:
        // y = 3 + 31.9 * 1.5 -> row 1.
        let v = (3.0 + 22.0 * 1.45 * 1.5) / 512.0;
        assert_eq!(element_at(&l, 50.0 / 384.0, v, &NoLookup), Some((4, 1)));
        let mut off = l.clone();
        off.insert("enabled", Value::Bool(false));
        assert_eq!(
            element_at(&off, 74.0 / 384.0, 250.0 / 512.0, &NoLookup),
            None
        );
    }

    #[test]
    fn a_keypad_types_and_checks_its_code() {
        // press_element on Key4, Key2, Enter with params {'code': '42'}:
        // [('OnKey4', None), ('OnGuiPress', 'Key4')], ...,
        // [('OnEnter', None), ('OnCodeCorrect', '42'), ('OnGuiPress', 'Enter')]
        // and params message 'ACCESS GRANTED', typed ''.
        let mut l = keypad();
        let f = press_element(&mut l, 1, -1, &NoLookup);
        assert_eq!(
            f,
            vec![
                ("OnKey4".to_string(), None),
                ("OnGuiPress".to_string(), Some("Key4".to_string()))
            ]
        );
        assert_eq!(
            params_of(&l).unwrap().get("entry"),
            Some(&Value::Str("4".into()))
        );
        press_element(&mut l, 2, -1, &NoLookup);
        let f = press_element(&mut l, 3, -1, &NoLookup);
        assert_eq!(
            f,
            vec![
                ("OnEnter".to_string(), None),
                ("OnCodeCorrect".to_string(), Some("42".to_string())),
                ("OnGuiPress".to_string(), Some("Enter".to_string())),
            ]
        );
        let p = params_of(&l).unwrap();
        assert_eq!(p.get("message"), Some(&Value::Str("ACCESS GRANTED".into())));
        assert_eq!(p.get("typed"), Some(&Value::Str(String::new())));
        let f = press_element(&mut l, 3, -1, &NoLookup);
        assert_eq!(f[1], ("OnCodeWrong".to_string(), Some(String::new())));
    }

    #[test]
    fn a_list_row_selects_fires_its_text_and_goes_to_its_page() {
        let mut l = keypad();
        l.insert(
            "pages",
            Value::Array(vec![Value::Str("One".into()), Value::Str("Two".into())]),
        );
        // press_element(layout, 4, 1) == [('OnFloorsSelect', 'B'),
        // ('OnFloorsB', 'B'), ('OnGuiPress', 'Floors'), ('OnGuiPage', 'Two')]
        let f = press_element(&mut l, 4, 1, &NoLookup);
        assert_eq!(
            f,
            vec![
                ("OnFloorsSelect".to_string(), Some("B".to_string())),
                ("OnFloorsB".to_string(), Some("B".to_string())),
                ("OnGuiPress".to_string(), Some("Floors".to_string())),
                ("OnGuiPage".to_string(), Some("Two".to_string())),
            ]
        );
        assert_eq!(el(&elements(&l)[4]).get("selected"), Some(&Value::Int(1)));
        assert_eq!(current_page(&l), "Two");
        // Out of range: nothing.
        assert!(press_element(&mut l, 4, 5, &NoLookup).is_empty());
    }

    #[test]
    fn a_greyed_out_button_fires_nothing() {
        let mut l = keypad();
        let lk = Fixed(vec![("lift", "busy", StateValue::Bool(true))]);
        if let Some(Value::Object(e)) = elements_mut(&mut l).and_then(|v| v.get_mut(1)) {
            e.insert("enabled_if", Value::Str("!lift.busy".into()));
        }
        assert!(press_element(&mut l, 1, -1, &lk).is_empty());
        // Still under the cursor (element_at answers a disabled button), but
        // no highlight.
        assert_eq!(
            element_at(&l, 74.0 / 384.0, 250.0 / 512.0, &lk),
            Some((1, -1))
        );
        assert_eq!(highlight_rect(&l, Some((1, -1)), &lk), None);
    }

    #[test]
    fn inputs_write_the_layout() {
        let mut l = keypad();
        assert!(apply_input(&mut l, "setguitext", "Entry,HELLO"));
        assert_eq!(
            el(&elements(&l)[0]).get("text"),
            Some(&Value::Str("HELLO".into()))
        );
        assert!(apply_input(&mut l, "hideelement", "key4"));
        assert_eq!(
            el(&elements(&l)[1]).get("visible"),
            Some(&Value::Bool(false))
        );
        assert!(apply_input(&mut l, "setlistitems", "Floors, x | y |  "));
        assert_eq!(items_of(el(&elements(&l)[4])), vec!["x", "y"]);
        assert!(apply_input(&mut l, "selectlistitem", "Floors,y"));
        assert_eq!(el(&elements(&l)[4]).get("selected"), Some(&Value::Int(1)));
        assert!(!apply_input(&mut l, "guion", ""));
        assert!(apply_input(&mut l, "guioff", ""));
        assert!(apply_input(&mut l, "setguiparam", " title = Lobby "));
        assert_eq!(
            params_of(&l).unwrap().get("title"),
            Some(&Value::Str("Lobby".into()))
        );
        let f = press_named(&mut l, "Floors,x", &NoLookup);
        assert_eq!(f[0], ("OnFloorsSelect".to_string(), Some("x".to_string())));
    }

    #[test]
    fn a_box_face_frame_and_ray() {
        // gui_control_test's Control_Panel: pos (0, 40, 145.5), size
        // (160, 120, 3), face north. Python face_frame: origin
        // [-80, 100, 147], right [160, 0, 0], down [0, -120, 0], normal
        // [0, 0, 1], uv [[0, 1], [1, 1], [1, 0], [0, 0]];
        // ray_uv((0, 60, 200), (0, 0, -1), 128) == (53.0, 0.5, 1/3),
        // ray_uv((30, 60, 200), ...) == (53.0, 0.6875, 1/3).
        let b = obj(r#"{"pos":[0.0,40.0,145.5],"size":[160.0,120.0,3.0]}"#);
        let f = brush_face_frame(&b, "north", None, &fio_geometry::Solve, None).unwrap();
        assert_eq!(f.origin, [-80.0, 100.0, 147.0]);
        assert_eq!(f.right, [160.0, 0.0, 0.0]);
        assert_eq!(f.down, [0.0, -120.0, 0.0]);
        assert_eq!(f.normal, [0.0, 0.0, 1.0]);
        assert_eq!(f.uv, vec![[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]]);
        let (t, u, v) = f
            .ray_uv([0.0, 60.0, 200.0], [0.0, 0.0, -1.0], Some(USE_REACH))
            .unwrap();
        assert_eq!((t, u), (53.0, 0.5));
        assert!((v - 1.0 / 3.0).abs() < 1e-15);
        assert_eq!(
            f.ray_uv([30.0, 60.0, 200.0], [0.0, 0.0, -1.0], Some(USE_REACH))
                .unwrap()
                .1,
            0.6875
        );
        // From behind, or beyond the reach: nothing.
        assert!(f
            .ray_uv([0.0, 60.0, 100.0], [0.0, 0.0, 1.0], Some(USE_REACH))
            .is_none());
        assert!(f
            .ray_uv([0.0, 60.0, 400.0], [0.0, 0.0, -1.0], Some(USE_REACH))
            .is_none());
        // The brush turned: "north" is the same face still, upright, and is
        // pressed at the same place.
        let mut turned = b.clone();
        let pivot = fio_math::DVec3::new(300.0, 0.0, 20.0);
        assert!(fio_geometry::brush::rotate_brush(
            &mut turned,
            35.0,
            fio_math::DVec3::Y,
            Some(pivot)
        ));
        let g = brush_face_frame(&turned, "north", None, &fio_geometry::Solve, None).unwrap();
        let (s, c) = fio_math::det::sin_cos(35f64.to_radians());
        let way = |p: [f64; 3]| [p[0] * c + p[2] * s, p[1], p[2] * c - p[0] * s];
        let at = |p: [f64; 3]| {
            let q = way([p[0] - pivot.x, p[1], p[2] - pivot.z]);
            [q[0] + pivot.x, q[1], q[2] + pivot.z]
        };
        let near = |a: [f64; 3], b: [f64; 3]| (0..3).all(|k| (a[k] - b[k]).abs() < 1e-6);
        assert!(near(g.origin, at(f.origin)), "{:?}", g.origin);
        assert!(near(g.right, way(f.right)) && near(g.down, f.down));
        assert!(near(g.normal, way(f.normal)));
        let hit = g.ray_uv(
            at([30.0, 60.0, 200.0]),
            way([0.0, 0.0, -1.0]),
            Some(USE_REACH),
        );
        let (t, u, v) = hit.unwrap();
        assert!(near([t, u, v], [53.0, 0.6875, 1.0 / 3.0]), "{t} {u} {v}");
        // Rotated a quarter turn (Python: origin [80, 100, 147], right
        // [0, -120, 0], down [-160, 0, 0]).
        let l = obj(r#"{"rotation":90}"#);
        let f = brush_face_frame(&b, "north", Some(&l), &fio_geometry::Solve, None).unwrap();
        assert_eq!(f.origin, [80.0, 100.0, 147.0]);
        assert_eq!(f.right, [0.0, -120.0, 0.0]);
        assert_eq!(f.down, [-160.0, 0.0, 0.0]);
    }
}
