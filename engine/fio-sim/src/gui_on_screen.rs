//! A GUI shown flat on the players' screens, over the 3D view: a timer, a
//! list of who is winning, what one carries, a conversation (this port only).
//!
//! It is any GUI (`crate::gui`: a brush face's or a Prop's) whose layout
//! says `on_screen`. Its elements, texts, `{store.key}` values, buttons,
//! inputs and outputs are the same as on a face; only where it is shown
//! differs, and its face in the world is then dark. The layout's own keys,
//! each missing in a map that does not use it:
//!
//! * [`ON_SCREEN`]: on the screen, not in the world;
//! * [`ANCHOR`]: where, one of [`ANCHORS`]; [`SIZE`]: its height as part of
//!   the view's, so it looks the same at any resolution and in each view of
//!   a split screen; [`ORDER`]: the higher is drawn over the lower;
//! * [`TAKES_POINTER`]: while it is shown the player's look moves a pointer
//!   instead of the view, and use and fire press what is under it;
//! * [`SEEN_BY`]: every player, or only those who showed it;
//! * [`OPACITY`]: how much its background covers what is behind it.
//!
//! `GuiOn`, `GuiOff` and `ToggleGui` show and hide it (the layout's
//! `enabled`; false in the map: hidden at the start). For one seen by those
//! who showed it they speak for the acting player, and [`SHOWN_TO`] holds
//! whom it is shown to; saves keep both. [`ON_SHOWN`] and [`ON_HIDDEN`] fire
//! as it changes.

use std::sync::Arc;

use fio_json::{Map, Value};
use fio_world::{ObjectRef, World};

use crate::gui::{self, ElementView, Lookup};
use crate::gui_runtime::{Cx, Focus, GuiHand, GuiRuntime, Published};
use crate::players::Players;
use crate::splitflap::BoardMotion;

pub const ON_SCREEN: &str = "on_screen";
pub const ANCHOR: &str = "screen_anchor";
pub const SIZE: &str = "screen_size";
pub const ORDER: &str = "screen_order";
pub const TAKES_POINTER: &str = "takes_pointer";
/// Escape shows it when no GUI has the pointer: a game's own menu.
pub const ESCAPE_OPENS: &str = "escape_opens";
pub const SEEN_BY: &str = "seen_by";
pub const OPACITY: &str = "background_opacity";
/// Whom a GUI seen by [`ACTIVATOR`] is shown to: the players' ids, 0 for the
/// first ([`Players::acting_id`]). Missing: everyone (shown from the start).
pub const SHOWN_TO: &str = fio_format::savegame::GUI_SHOWN_TO;
/// Those it is kept to (the input `GuiFor`), as [`SHOWN_TO`] names them: for
/// nobody else is it there at all. Missing: everyone.
pub const KEPT_TO: &str = fio_format::savegame::GUI_KEPT_TO;
/// [`SEEN_BY`]: those who set off the wire that showed it.
pub const ACTIVATOR: &str = "!activator";
/// Where on the view a GUI goes; [`FILL`]: as large as fits.
pub const ANCHORS: [&str; 10] = [
    "top_left",
    "top",
    "top_right",
    "left",
    "centre",
    "right",
    "bottom_left",
    "bottom",
    "bottom_right",
    FILL,
];
pub const FILL: &str = "fill";
pub const CENTRE: &str = "centre";
pub const DEFAULT_SIZE: f64 = 0.5;
/// How far from the view's edges it keeps, in view heights.
pub const MARGIN: f64 = 0.02;

pub const ON_SHOWN: &str = "OnGuiShown";
pub const ON_HIDDEN: &str = "OnGuiHidden";
/// The mouse wheel over one, with how many notches down.
pub const ON_SCROLL: &str = "OnGuiScroll";
pub const OUTPUTS: [(&str, &str); 2] = [
    (ON_SHOWN, "Fired when the GUI comes up on the screen"),
    (
        ON_HIDDEN,
        "Fired when the GUI goes from the screen, by GuiOff or by Escape",
    ),
];

pub fn is_on_screen(layout: &Map) -> bool {
    layout.get(ON_SCREEN).is_some_and(Value::truthy)
}

pub fn takes_pointer(layout: &Map) -> bool {
    is_on_screen(layout) && layout.get(TAKES_POINTER).is_some_and(Value::truthy)
}

/// Whether Escape brings it up (it takes the pointer, or Escape could not put
/// it away again).
pub fn escape_opens(layout: &Map) -> bool {
    takes_pointer(layout) && layout.get(ESCAPE_OPENS).is_some_and(Value::truthy)
}

pub fn for_activator(layout: &Map) -> bool {
    layout.get(SEEN_BY).and_then(Value::as_str) == Some(ACTIVATOR)
}

pub fn order_of(layout: &Map) -> f64 {
    gui::number(layout.get(ORDER), 0.0, None, None)
}

pub fn anchor_of(layout: &Map) -> &str {
    let named = layout.get(ANCHOR).and_then(Value::as_str);
    named.filter(|a| ANCHORS.contains(a)).unwrap_or(CENTRE)
}

pub fn size_of(layout: &Map) -> f64 {
    gui::number(layout.get(SIZE), DEFAULT_SIZE, Some(0.02), Some(1.0))
}

/// How much of what is behind it a GUI's background hides, 0 to 1.
pub fn opacity_of(layout: &Map) -> f64 {
    gui::number(layout.get(OPACITY), 1.0, Some(0.0), Some(1.0))
}

/// Whether the player of [`Players::acting_id`] `id` sees `layout` on their
/// screen now.
pub fn seen_by(layout: &Map, id: u32) -> bool {
    if !is_on_screen(layout) || !layout.get("enabled").is_none_or(Value::truthy) {
        return false;
    }
    if !kept_to(layout).is_none_or(|ids| ids.contains(&i64::from(id))) {
        return false;
    }
    match layout.get(SHOWN_TO).and_then(Value::as_array) {
        Some(ids) if for_activator(layout) => ids.iter().any(|v| v.as_i64() == Some(i64::from(id))),
        _ => true,
    }
}

fn kept_to(layout: &Map) -> Option<Vec<i64>> {
    let ids = layout.get(KEPT_TO)?.as_array()?;
    Some(ids.iter().filter_map(Value::as_i64).collect())
}

/// `GuiFor`: a GUI on the screen is there for the players `param` names, and
/// for nobody else; for everybody where it names none.
pub fn keep_to(layout: &mut Map, param: &str) {
    let ids: Vec<Value> = param
        .split_whitespace()
        .filter_map(fio_logic::player_word)
        .map(|id| Value::Int(i64::from(id)))
        .collect();
    match ids.is_empty() {
        true => drop(layout.remove(KEPT_TO)),
        false => drop(layout.insert(KEPT_TO, Value::Array(ids))),
    }
}

/// `GuiOn`, `GuiOff` or `ToggleGui` (in lower case) on a GUI on the screen,
/// set off by player `me`, one of `everyone`: what fires, if it changed.
pub fn show_input(
    layout: &mut Map,
    input: &str,
    me: u32,
    everyone: &[u32],
) -> Option<&'static str> {
    let before = seen_by(layout, me);
    let on = match input {
        "guion" => true,
        "guioff" => false,
        _ => !before,
    };
    if on == before {
        return None;
    }
    let mut enabled = on;
    if for_activator(layout) {
        let mut ids: Vec<u32> = everyone
            .iter()
            .copied()
            .filter(|&id| id != me && seen_by(layout, id))
            .collect();
        if on {
            ids.push(me);
        }
        enabled = !ids.is_empty();
        let ids = ids.into_iter().map(|id| Value::Int(i64::from(id)));
        layout.insert(SHOWN_TO, Value::Array(ids.collect()));
    }
    layout.insert("enabled", Value::Bool(enabled));
    Some(if on { ON_SHOWN } else { ON_HIDDEN })
}

/// Where `layout` is on a view `aspect` wide for its height: x, y, width and
/// height in view heights, from its top left.
pub fn place(layout: &Map, aspect: f64) -> [f64; 4] {
    let (cw, ch) = gui::canvas_size(layout);
    let shape = cw as f64 / ch as f64;
    let anchor = anchor_of(layout);
    let wanted = if anchor == FILL { 1.0 } else { size_of(layout) };
    let h = wanted.min(aspect / shape);
    let w = h * shape;
    let along = |room: f64, start: bool, end: bool| {
        let edge = MARGIN.min(room * 0.5);
        match (start, end) {
            (true, _) => edge,
            (_, true) => room - edge,
            _ => room * 0.5,
        }
    };
    let x = along(
        aspect - w,
        anchor.ends_with("left"),
        anchor.ends_with("right"),
    );
    let y = along(
        1.0 - h,
        anchor.starts_with("top"),
        anchor.starts_with("bottom"),
    );
    [x, y, w, h]
}

/// One GUI on a player's screen, as the app draws it.
#[derive(Clone, Debug)]
pub struct ScreenGui {
    pub carrier: ObjectRef,
    pub face: String,
    /// The layout and its values as this player sees them: the same `Arc`s
    /// for as long as nothing in them changed.
    pub layout: Arc<Map>,
    pub views: Arc<Vec<ElementView>>,
    revision: u32,
    dynamic: bool,
    /// The motions of its split-flap boards, by element.
    pub boards: Vec<(u32, BoardMotion)>,
    /// The pointer is on it.
    pub focus: Option<Published>,
}

impl ScreenGui {
    /// One that is no object's of the map: the engine's own.
    pub fn alone(
        face: &str,
        layout: Arc<Map>,
        views: Arc<Vec<ElementView>>,
        on: Option<(f64, f64, usize)>,
    ) -> ScreenGui {
        let carrier = ObjectRef::Brush(fio_world::Handle {
            slot: u32::MAX,
            gen: u32::MAX,
        });
        let focus = on.map(|(u, v, element)| Published {
            carrier,
            face: face.into(),
            u,
            v,
            hit: Some((element, -1)),
            pressed: false,
        });
        ScreenGui {
            carrier,
            face: face.into(),
            layout,
            views,
            revision: 0,
            dynamic: false,
            boards: Vec::new(),
            focus,
        }
    }
}

/// What says whether a GUI is up, for whom and over which others: read from
/// its layout when its carrier has been written, and not before.
#[derive(Clone, Debug, Default, PartialEq)]
struct Facts {
    enabled: bool,
    takes_pointer: bool,
    escape_opens: bool,
    order: f64,
    /// Those it is shown to, where that is not everyone.
    only: Option<Vec<i64>>,
    /// [`KEPT_TO`].
    kept: Option<Vec<i64>>,
}

impl Facts {
    fn of(layout: &Map) -> Facts {
        let ids = layout
            .get(SHOWN_TO)
            .and_then(Value::as_array)
            .filter(|_| for_activator(layout));
        Facts {
            enabled: is_on_screen(layout) && layout.get("enabled").is_none_or(Value::truthy),
            takes_pointer: takes_pointer(layout),
            escape_opens: escape_opens(layout),
            order: order_of(layout),
            only: ids.map(|ids| ids.iter().filter_map(Value::as_i64).collect()),
            kept: kept_to(layout),
        }
    }

    fn is_for(&self, id: u32) -> bool {
        let id = i64::from(id);
        self.kept.as_ref().is_none_or(|ids| ids.contains(&id))
    }

    /// [`seen_by`].
    fn seen_by(&self, id: u32) -> bool {
        self.enabled
            && self.is_for(id)
            && self
                .only
                .as_ref()
                .is_none_or(|ids| ids.contains(&i64::from(id)))
    }
}

/// One of [`OnScreen::faces`]: the carrier and its face, and its facts as of
/// the carrier's revision.
struct Face {
    at: (ObjectRef, String),
    read: Option<(u32, Facts)>,
}

/// The GUIs on the screens of a session.
#[derive(Default)]
pub struct OnScreen {
    /// The carriers' faces that say so, in the map's order.
    faces: Vec<Face>,
    /// What each player's screen shows, by place, the lowest first.
    shown: Vec<Vec<ScreenGui>>,
}

fn revision(world: &World, carrier: ObjectRef) -> Option<u32> {
    match carrier {
        ObjectRef::Brush(h) => world.brushes.row(h).map(|r| world.brushes.revision[r]),
        ObjectRef::Thing(h) => world.things.row(h).map(|r| world.things.revision[r]),
    }
}

fn layout<'w>(world: &'w World, (carrier, face): &(ObjectRef, String)) -> Option<&'w Map> {
    GuiRuntime::record(world, *carrier).and_then(|r| gui::layout_for(r, face))
}

/// Everyone in the session, as [`Players::acting_id`] names them.
pub fn everyone(players: &Players) -> Vec<u32> {
    (0..players.len())
        .map(|place| id_at(players, place))
        .collect()
}

fn id_at(players: &Players, place: usize) -> u32 {
    match place {
        0 => 0,
        _ => players.get(place).map_or(0, |p| p.id),
    }
}

impl OnScreen {
    /// Find the faces again: the carriers are others.
    pub(crate) fn follow(&mut self, world: &World, carriers: &[ObjectRef]) {
        self.faces.clear();
        for &c in carriers {
            let Some(rec) = GuiRuntime::record(world, c) else {
                continue;
            };
            let faces = match c {
                ObjectRef::Brush(_) => gui::brush_gui_faces(rec),
                ObjectRef::Thing(_) => gui::layouts(rec)
                    .into_iter()
                    .flat_map(Map::keys)
                    .map(|k| k.to_string())
                    .collect(),
            };
            let on = |f: &String| gui::layout_for(rec, f).is_some_and(is_on_screen);
            self.faces
                .extend(faces.into_iter().filter(on).map(|f| Face {
                    at: (c, f),
                    read: None,
                }));
        }
    }

    pub fn is_empty(&self) -> bool {
        self.faces.is_empty()
    }

    /// The facts of those whose carrier has been written read again; a face
    /// that has gone has none.
    fn read(&mut self, world: &World) {
        fio_prof::tally::rows(self.faces.len());
        for f in &mut self.faces {
            let now = revision(world, f.at.0);
            if now.is_none() || f.read.as_ref().map(|r| r.0) != now {
                f.read = now.and_then(|r| Some((r, Facts::of(layout(world, &f.at)?))));
            }
            fio_prof::tally::aside(|| {
                debug_assert_eq!(
                    f.read.as_ref().map(|r| r.1.clone()),
                    layout(world, &f.at).map(Facts::of)
                )
            });
        }
    }

    /// The GUIs that take player `id`'s pointer now, the uppermost first.
    fn takers(&mut self, world: &World, id: u32) -> Vec<(ObjectRef, String)> {
        self.read(world);
        let known = self
            .faces
            .iter()
            .filter_map(|f| Some((&f.at, &f.read.as_ref()?.1)));
        let mut out: Vec<_> = known
            .filter(|(_, x)| x.takes_pointer && x.seen_by(id))
            .collect();
        out.sort_by(|a, b| a.1.order.total_cmp(&b.1.order));
        out.reverse();
        out.into_iter().map(|(at, _)| at.clone()).collect()
    }

    /// The GUI that Escape opens for player `id`: the uppermost that asks for
    /// it, when it is not up (as of the last tick).
    fn opener(&self, id: u32) -> Option<&(ObjectRef, String)> {
        let asks = self.faces.iter().filter_map(|f| {
            let facts = &f.read.as_ref()?.1;
            (facts.escape_opens && facts.is_for(id)).then_some((&f.at, facts))
        });
        asks.max_by(|a, b| a.1.order.total_cmp(&b.1.order))
            .filter(|(_, x)| !x.seen_by(id))
            .map(|(at, _)| at)
    }

    /// Whether some GUI is the game's own menu, up or not.
    pub(crate) fn has_opener(&self) -> bool {
        let asks = |f: &Face| f.read.as_ref().is_some_and(|r| r.1.escape_opens);
        self.faces.iter().any(asks)
    }

    /// Whether Escape opens a GUI for the player at `place` now.
    pub(crate) fn opens(&self, players: &Players, place: usize) -> bool {
        self.opener(id_at(players, place)).is_some()
    }

    /// What the screen of the player at `place` shows, brought up to date
    /// with `lookup` (theirs): a GUI is worked out again only when it
    /// changed or its text reads a value.
    pub(crate) fn refresh(
        &mut self,
        world: &World,
        players: &Players,
        place: usize,
        lookup: &dyn Lookup,
    ) {
        if self.shown.len() <= place {
            self.shown.resize_with(place + 1, Vec::new);
        }
        let id = id_at(players, place);
        self.read(world);
        let mut held = std::mem::take(&mut self.shown[place]);
        let mut now = Vec::new();
        for f in &self.faces {
            let Some((revision, _)) = f.read.as_ref().filter(|r| r.1.seen_by(id)) else {
                continue;
            };
            let (face, revision) = (&f.at, *revision);
            let Some(l) = layout(world, face) else {
                continue;
            };
            let l = &*gui::seen_as(l, id);
            let kept = held
                .iter()
                .position(|g| g.carrier == face.0 && g.face == face.1);
            let mut g = match kept.map(|i| held.swap_remove(i)) {
                Some(mut g) => {
                    let changed = g.revision != revision && *g.layout != *l;
                    g.revision = revision;
                    if changed {
                        g.layout = Arc::new(l.clone());
                        g.dynamic = crate::gui_runtime::reads_values(l);
                    }
                    if changed || g.dynamic {
                        let views = gui::resolve(l, lookup);
                        if *g.views != views {
                            g.views = Arc::new(views);
                        }
                    }
                    g
                }
                None => ScreenGui {
                    carrier: face.0,
                    face: face.1.clone(),
                    layout: Arc::new(l.clone()),
                    views: Arc::new(gui::resolve(l, lookup)),
                    revision,
                    dynamic: crate::gui_runtime::reads_values(l),
                    boards: Vec::new(),
                    focus: None,
                },
            };
            g.boards.clear();
            now.push(g);
        }
        now.sort_by(|a, b| order_of(&a.layout).total_cmp(&order_of(&b.layout)));
        self.shown[place] = now;
    }

    pub(crate) fn shown_mut(&mut self, place: usize) -> &mut Vec<ScreenGui> {
        &mut self.shown[place]
    }

    pub fn shown(&self, place: usize) -> &[ScreenGui] {
        self.shown.get(place).map_or(&[], Vec::as_slice)
    }
}

impl GuiHand {
    /// Escape: hide the uppermost GUI that takes the pointer (at the next
    /// tick). Whether there is one.
    pub fn request_close(&mut self) -> bool {
        self.close_asked = self.pointer.is_some();
        self.close_asked
    }
}

impl GuiHand {
    /// The system's own pointer is at `at` on the view, as
    /// [`GuiHand::pointer`] is, if it has moved; its button is `held`.
    pub fn point(&mut self, at: Option<(f64, f64)>, held: bool) {
        self.placed = at.or(self.placed);
        self.held = held;
    }

    /// An arrow key: `way` right and down, each -1, 0 or 1.
    pub fn arrow(&mut self, way: (i8, i8)) {
        self.moves.push(way);
    }

    /// The mouse wheel, so many notches down (less than 0: up).
    pub fn scroll(&mut self, notches: i32) {
        self.wheel = self.wheel.saturating_add(notches);
    }

    /// Escape, when no GUI has the pointer: show the one it opens, at the
    /// next tick.
    pub(crate) fn request_open(&mut self) {
        self.open_asked = self.pointer.is_none();
    }
}

/// Player `id` has gone: no GUI is kept to them or has anything for them, for
/// whoever may be called so next.
pub(crate) fn forget(run: &mut GuiRuntime, cx: &mut Cx<'_>, id: u32) {
    run.carriers(cx.world);
    let faces: Vec<_> = run.on_screen.faces.iter().map(|f| f.at.clone()).collect();
    for face in faces {
        let Some(l) = layout(cx.world, &face) else {
            continue;
        };
        let mut now = l.clone();
        for key in [KEPT_TO, SHOWN_TO] {
            let ids = l.get(key).and_then(Value::as_array);
            if let Some(ids) = ids {
                let left = ids.iter().filter(|v| v.as_i64() != Some(i64::from(id)));
                now.insert(key, Value::Array(left.cloned().collect()));
            }
        }
        if let Some(all) = now.get_mut(gui::FOR_PLAYERS).and_then(Value::as_object_mut) {
            all.remove(&id.to_string());
        }
        if now != *l {
            cx.write_layout(face.0, &face.1, now);
        }
    }
}

/// The acting player's tick with the GUIs that take their pointer: where it
/// is, what it is on, a press, Escape. `None` when there are none, and the
/// player aims at the world; else whether the use key was theirs.
pub(crate) fn tick_pointer(
    run: &mut GuiRuntime,
    cx: &mut Cx<'_>,
    use_pressed: bool,
) -> Option<bool> {
    let takers =
        match run.on_screen.is_empty() || (cx.players.vitals.dead && !cx.players.gui.when_dead) {
            true => Vec::new(),
            false => run.on_screen.takers(cx.world, cx.players.acting_id()),
        };
    if std::mem::take(&mut cx.players.gui.open_asked) && takers.is_empty() {
        let id = cx.players.acting_id();
        if let Some(face) = run.on_screen.opener(id).cloned() {
            show(cx, &face, "guion");
        }
    }
    if takers.is_empty() {
        let hand = &mut cx.players.gui;
        (hand.pointer, hand.close_asked, hand.wheel) = (None, false, 0);
        return None;
    }
    if cx.players.gui.zoom.is_some() {
        run.drop_zoom(cx);
    }
    let hand = &mut cx.players.gui;
    let moves = std::mem::take(&mut hand.moves);
    let wheel = std::mem::take(&mut hand.wheel);
    let (aspect, height) = (hand.view.aspect, hand.view.height_px.max(1.0));
    // One that has just come up has the pointer in the middle.
    let fresh = hand.pointer.is_none();
    let motion = std::mem::take(&mut hand.cursor_motion);
    let at = hand.pointer.unwrap_or((0.0, 0.5));
    let motion = if fresh { (0.0, 0.0) } else { motion };
    let half = aspect * 0.5;
    let at = hand
        .placed
        .take()
        .unwrap_or((at.0 + motion.0 / height, at.1 + motion.1 / height));
    let mut at = (at.0.clamp(-half, half), at.1.clamp(0.0, 1.0));
    hand.pointer = Some(at);
    hand.prompt = None;
    if std::mem::take(&mut hand.close_asked) {
        show(cx, &takers[0], "guioff");
        return Some(true);
    }
    for way in moves {
        at = by_key(run, cx, &takers[0], at, way);
        cx.players.gui.pointer = Some(at);
    }
    let on = |world: &World, f: &(ObjectRef, String)| {
        let [x, y, w, h] = place(layout(world, f)?, aspect);
        Some(((at.0 + half - x) / w, (at.1 - y) / h))
    };
    // A slider that is dragged keeps the pointer, wherever that is.
    let dragged = cx.players.gui.sliding.take();
    let dragged = dragged.filter(|_| cx.players.gui.held);
    let dragged = dragged.filter(|(f, _)| takers.contains(f));
    if let Some((f, index)) = dragged {
        if let Some((u, v)) = on(cx.world, &f) {
            run.slide(cx, &f, index, Slide::To(u, v));
            cx.players.gui.focus = Some(Focus {
                carrier: f.0,
                face: f.1.clone(),
                u,
                v,
                hit: Some((index, -1)),
            });
            cx.players.gui.sliding = Some((f, index));
            return Some(true);
        }
    }
    let under = takers.into_iter().find_map(|f| {
        let (u, v) = on(cx.world, &f)?;
        ((0.0..=1.0).contains(&u) && (0.0..=1.0).contains(&v)).then_some((f, u, v))
    });
    let previous = cx.players.gui.focus.take();
    cx.players.gui.focus = under.map(|(f, u, v)| {
        let hit = layout(cx.world, &f).and_then(|l| {
            let l = gui::seen_as(l, cx.players.acting_id());
            cx.with_lookup(|lk| gui::element_at(&l, u, v, lk))
        });
        Focus {
            carrier: f.0,
            face: f.1,
            u,
            v,
            hit,
        }
    });
    let current = cx.players.gui.focus.clone();
    GuiRuntime::announce(cx, previous.as_ref(), current.as_ref());
    GuiRuntime::beep_on_new_button(cx, previous.as_ref(), current.as_ref());
    if let Some(on) = current.filter(|_| wheel != 0) {
        cx.fire(on.carrier, ON_SCROLL, Some(&wheel.to_string()));
    }
    if use_pressed {
        run.press(cx);
    }
    Some(use_pressed)
}

/// What a slider is set to.
pub(crate) enum Slide {
    /// Where the pointer is on the GUI (0..1).
    To(f64, f64),
    /// So many steps on.
    By(f64),
}

/// An arrow key, `way` right and down: the pointer goes from `at` to the
/// middle of the next thing to press that way on `face`; along a slider it
/// sets that. Where the pointer is then.
fn by_key(
    run: &mut GuiRuntime,
    cx: &mut Cx<'_>,
    face: &(ObjectRef, String),
    at: (f64, f64),
    way: (i8, i8),
) -> (f64, f64) {
    let aspect = cx.players.gui.view.aspect;
    let Some(l) = layout(cx.world, face) else {
        return at;
    };
    let l = &*gui::seen_as(l, cx.players.acting_id());
    let [x, y, w, h] = place(l, aspect);
    let (cw, ch) = gui::canvas_size(l);
    let (cw, ch) = (cw as f64, ch as f64);
    let from = ((at.0 + aspect * 0.5 - x) / w, (at.1 - y) / h);
    let (hit, spots) = cx.with_lookup(|lk| {
        let hit = gui::element_at(l, from.0, from.1, lk).map(|h| h.0);
        (hit, gui::spots(l, lk))
    });
    let slider = hit.filter(|i| gui::elements(l)[*i].as_object().is_some_and(gui::is_slider));
    if let (Some(i), true) = (slider, way.0 != 0) {
        run.slide(cx, face, i, Slide::By(f64::from(way.0)));
        return at;
    }
    let from = (from.0 * cw, from.1 * ch);
    let way = (f64::from(way.0), f64::from(way.1));
    let far = |to: &(f64, f64)| {
        let d = (to.0 - from.0, to.1 - from.1);
        let along = d.0 * way.0 + d.1 * way.1;
        let across = (d.0 * way.1).abs() + (d.1 * way.0).abs();
        (along > 1.0).then_some(along + 2.0 * across)
    };
    let next = spots
        .into_iter()
        .filter(|(i, _)| Some(*i) != hit)
        .filter_map(|(_, to)| Some((far(&to)?, to)))
        .min_by(|a, b| a.0.total_cmp(&b.0));
    match next {
        Some((_, to)) => (x + to.0 / cw * w - aspect * 0.5, y + to.1 / ch * h),
        None => at,
    }
}

/// `GuiOn` or `GuiOff` (`input`) for the acting player.
fn show(cx: &mut Cx<'_>, face: &(ObjectRef, String), input: &str) {
    let Some(mut l) = layout(cx.world, face).cloned() else {
        return;
    };
    let (me, all) = (cx.players.acting_id(), everyone(cx.players));
    if let Some(output) = show_input(&mut l, input, me, &all) {
        cx.write_layout(face.0, &face.1, l);
        cx.fire(face.0, output, None);
    }
}
