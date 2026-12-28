//! Sections of an arena in the views, while the generator is up: each in the
//! box of what it holds, to be dragged, turned and taken away, and prefabs
//! to be put beside them. A box is green where it fits and red where
//! something is in its place; near an opening like one of its own it is
//! drawn there. Let go, only the brushes that are otherwise are changed.
//! With the generator closed none of this is seen: the map is ordinary
//! brushes and entities.

use crate::nav_bar::{Button, BUTTON, DIM, EDGE, NOTE_GROUND, ON};
use crate::nav_draw::Space;
use crate::procedural_ui::{drawing, hue, id};
use crate::{qt, App};
use egui::{pos2, vec2, Align2, Color32, Key, Modifiers, Pos2, Rect, Sense, Shape, Stroke, Ui};
use fio_app::arena_gen::{self, Arena, Fit, BLOCK, PREFABS, STOREY};
use fio_json::{Map, Value};
use fio_world::ObjectRef;
use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

type P3 = [f64; 3];

const FITS: Color32 = Color32::from_rgb(0x4C, 0xD9, 0x64);
const CLASHES: Color32 = Color32::from_rgb(0xFF, 0x45, 0x3A);
const QUIET: Color32 = Color32::from_rgb(0x8F, 0xA8, 0xC8);
/// Seconds that openings glow which have just met.
const GLOW: f32 = 0.6;

/// The arena that is in the map.
#[derive(Default)]
pub(crate) struct Sections {
    pub arena: Option<Arena>,
    pub params: arena_gen::Params,
    /// The arena at each step of the map's history, for undo and redo.
    steps: BTreeMap<u64, Arena>,
    /// One that was accepted, until the map it makes is open.
    pub coming: Option<(Arena, arena_gen::Params)>,
    hold: Option<Hold>,
    pub picked: Option<usize>,
    /// The boxes of openings that have just met, and since when.
    glow: Vec<(P3, P3)>,
    since: Option<Instant>,
    /// The top view as it was last drawn, for tests.
    #[cfg(test)]
    top: Option<(fio_app::view2d::View2D, Rect)>,
    /// The library is open; the variant of each prefab in it.
    pub library: bool,
    chosen: BTreeMap<usize, usize>,
    pictures: BTreeMap<(usize, usize), crate::procedural_ui::Picture>,
}

impl Sections {
    /// Another map is open: only what the user set stays.
    pub(crate) fn forget(&mut self) {
        *self = Sections {
            library: self.library,
            coming: self.coming.take(),
            chosen: std::mem::take(&mut self.chosen),
            pictures: std::mem::take(&mut self.pictures),
            ..Default::default()
        };
    }
}

struct Hold {
    area: usize,
    view: usize,
    /// Where it was taken, in the world and on the screen.
    grab: P3,
    from: Pos2,
    /// What the drag comes to, in blocks and storeys.
    raw: P3,
    fit: Fit,
}

fn number(v: Option<&Value>, i: usize) -> f64 {
    v.and_then(|v| v.as_array()?.get(i)?.as_f64())
        .unwrap_or(0.0)
}

/// What a brush of an arena is known by in the map: its name, place, size.
fn mark(name: &str, pos: P3, size: P3) -> String {
    let r = |v: P3| v.map(|v| (v * 8.0).round() as i64);
    format!("{name} {:?} {:?}", r(pos), r(size))
}

fn mark_of(b: &Value) -> String {
    let v = |k: &str| [0, 1, 2].map(|i| number(b.get(k), i));
    mark(
        b.get("name").and_then(Value::as_str).unwrap_or(""),
        v("pos"),
        v("size"),
    )
}

/// Where a ray comes into a box; none where it began in it or misses it.
fn enters(o: P3, d: P3, (lo, hi): (P3, P3)) -> Option<f64> {
    let (mut near, mut far) = (f64::NEG_INFINITY, f64::INFINITY);
    for i in 0..3 {
        if d[i].abs() < 1e-9 {
            if o[i] < lo[i] || o[i] > hi[i] {
                return None;
            }
            continue;
        }
        let (a, b) = ((lo[i] - o[i]) / d[i], (hi[i] - o[i]) / d[i]);
        (near, far) = (near.max(a.min(b)), far.min(a.max(b)));
    }
    (near <= far && near > 0.0).then_some(near)
}

/// A quarter turn of what a thing looks along.
fn face_about(r: &mut Map) {
    let kind = r
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let Some(p) = r.get_mut("properties").and_then(Value::as_object_mut) else {
        return;
    };
    let turn = |v: f64| (v + if kind == "playerstart" { 90.0 } else { 270.0 }).rem_euclid(360.0);
    if let Some(a) = p.get("angle").and_then(Value::as_f64) {
        p.insert("angle", Value::from(turn(a)));
    }
    if let Some(mut all) = p.get("rotation").and_then(Value::as_array).cloned() {
        // (A portal's yaw is its first, a model's its second.)
        if let Some(v) = all.get_mut(usize::from(kind != "portal")) {
            *v = Value::from(turn(v.as_f64().unwrap_or(0.0)));
        }
        p.insert("rotation", Value::from(all));
    }
}

impl App {
    /// Whether a section is held, one is picked, and there are any.
    pub(crate) fn sections_state(&self) -> (bool, bool, bool) {
        let s = &self.ui.sections3;
        (s.hold.is_some(), s.picked.is_some(), s.arena.is_some())
    }

    /// An arena is in the map, or prefabs may be put in it.
    fn sections_on(&self) -> bool {
        self.generator_on() && self.ui.procedural.tab == 1
    }

    /// The map that was accepted has these sections.
    pub(crate) fn keep_sections(&mut self, arena: Arena, params: arena_gen::Params) {
        let steps = BTreeMap::from([(self.ed.undo_serial(), arena.clone())]);
        self.ui.sections3 = Sections {
            arena: Some(arena),
            params,
            steps,
            library: self.ui.sections3.library,
            ..Default::default()
        };
    }

    /// The whole arena in the 3D view, from outside and above, where its
    /// sections can be told apart and taken hold of.
    pub(crate) fn see_sections(&mut self) {
        let Some(a) = &self.ui.sections3.arena else {
            return;
        };
        let all = a.sections().into_iter().filter_map(|i| a.bounds(i));
        let Some((lo, hi)) = all.reduce(|a, b| {
            (
                [0, 1, 2].map(|k| a.0[k].min(b.0[k])),
                [0, 1, 2].map(|k| a.1[k].max(b.1[k])),
            )
        }) else {
            return;
        };
        let mid = [0, 1, 2].map(|k| (lo[k] + hi[k]) * 0.5);
        let far = (hi[0] - lo[0]).max(hi[2] - lo[2]) * 0.78;
        let off = [far * 0.62, far * 1.05, far * 0.62];
        self.cam.pos = [0, 1, 2].map(|k| (mid[k] + off[k]) as f32);
        self.cam.yaw = (-off[2]).atan2(-off[0]) as f32;
        self.cam.pitch = (-off[1]).atan2(off[0].hypot(off[2])) as f32;
        self.request_redraw();
    }

    /// Undo and redo take the sections along.
    pub(crate) fn sections_follow(&mut self) {
        let now = self.ed.undo_serial();
        let s = &mut self.ui.sections3;
        if let Some(a) = s.steps.get(&now) {
            s.arena = Some(a.clone());
        } else if let Some(a) = &s.arena {
            s.steps.insert(now, a.clone());
        }
        let there = |i: usize| s.arena.as_ref().is_some_and(|a| a.bounds(i).is_some());
        if s.picked.is_some_and(|i| !there(i)) {
            s.picked = None;
        }
    }

    /// The left button in one view. Whether the sections have it.
    pub(crate) fn sections_input(&mut self, ui: &Ui, space: &Space, resp: &egui::Response) -> bool {
        if !self.sections_on() || self.ui.sections3.arena.is_none() {
            self.ui.sections3.hold = None;
            return false;
        }
        if self.ui.sections3.hold.is_none() {
            self.sections_follow();
        }
        #[cfg(test)]
        if let Space::Flat {
            view,
            kind: fio_editor::ViewKind::Top,
            rect,
        } = space
        {
            self.ui.sections3.top = Some((*view, *rect));
        }
        let view = match space {
            Space::Deep { .. } => 9,
            Space::Flat { kind, .. } => kind.axes().0 * 3 + kind.axes().1,
        };
        let (at, pressed, down, shift) = ui.input(|i| {
            (
                i.pointer.latest_pos(),
                i.pointer.primary_pressed(),
                i.pointer.primary_down(),
                i.modifiers.shift,
            )
        });
        let bar = self.ui.procedural.high;
        let covered = |p: Pos2| space.is_3d() && p.y < space.rect().min.y + bar;
        let over = resp.contains_pointer()
            && at.is_some_and(|p| space.rect().contains(p) && !covered(p))
            && !self.looking();
        if let Some(p) = at.filter(|_| over && pressed) {
            let hit = self.section_under(space, p);
            let s = &mut self.ui.sections3;
            s.picked = hit.map(|h| h.0);
            if let (Some((area, grab)), Some(a)) = (hit, &s.arena) {
                s.hold = Some(Hold {
                    area,
                    view,
                    grab,
                    from: p,
                    raw: [0.0; 3],
                    fit: a.fit(area, (0, 0, 0)),
                });
            }
        }
        if self
            .ui
            .sections3
            .hold
            .as_ref()
            .is_some_and(|h| h.view == view)
        {
            if let (Some(p), true) = (at, down) {
                self.section_drag(space, p, shift);
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            } else {
                self.section_let_go();
            }
            ui.ctx().request_repaint();
        } else if over && at.is_some_and(|p| self.section_under(space, p).is_some()) {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
        }
        true
    }

    /// The section under the pointer, and where it is touched.
    fn section_under(&self, space: &Space, p: Pos2) -> Option<(usize, P3)> {
        let a = self.ui.sections3.arena.as_ref()?;
        let all = a
            .sections()
            .into_iter()
            .filter_map(|i| Some((i, a.bounds(i)?)));
        match space {
            Space::Deep { cam, rect } => {
                let (o, d) = cam.ray([f64::from(p.x - rect.min.x), f64::from(p.y - rect.min.y)]);
                let (o, d) = (o.to_array(), d.to_array());
                let (i, t) = all
                    .filter_map(|(i, b)| Some((i, enters(o, d, b)?)))
                    .min_by(|x, y| x.1.total_cmp(&y.1))?;
                Some((i, [0, 1, 2].map(|k| o[k] + d[k] * t)))
            }
            Space::Flat { view, kind, rect } => {
                let c = rect.center();
                let w = view.to_world(
                    [f64::from(c.x), f64::from(c.y)],
                    [f64::from(p.x), f64::from(p.y)],
                );
                let (u, v) = kind.axes();
                let inside = |b: &(P3, P3)| {
                    (b.0[u]..b.1[u]).contains(&w[0]) && (b.0[v]..b.1[v]).contains(&w[1])
                };
                // Of those over each other the one that is picked, else the
                // topmost.
                let picked = self.ui.sections3.picked;
                let (i, b) = all.filter(|x| inside(&x.1)).max_by(|x, y| {
                    (Some(x.0) == picked)
                        .cmp(&(Some(y.0) == picked))
                        .then(x.1 .1[1].total_cmp(&y.1 .1[1]))
                })?;
                let mut at = b.0;
                (at[u], at[v]) = (w[0], w[1]);
                Some((i, at))
            }
        }
    }

    fn section_drag(&mut self, space: &Space, p: Pos2, shift: bool) {
        let s = &mut self.ui.sections3;
        let (Some(h), Some(a)) = (&mut s.hold, &s.arena) else {
            return;
        };
        let mut by = [0.0; 3];
        match space {
            Space::Deep { .. } if shift => {
                by = h.raw;
                by[1] = f64::from(h.from.y - p.y) / space.scale(h.grab).max(1e-6);
            }
            Space::Deep { cam, rect } => {
                // Over the ground, as high as it was taken.
                let (o, d) = cam.ray([f64::from(p.x - rect.min.x), f64::from(p.y - rect.min.y)]);
                let t = (h.grab[1] - o.y) / d.y;
                if d.y.abs() > 0.02 && t > 0.0 && t < 60000.0 {
                    let at = o + d * t;
                    by = [
                        at.x - h.grab[0],
                        h.raw[1] * f64::from(STOREY),
                        at.z - h.grab[2],
                    ];
                } else {
                    return;
                }
            }
            Space::Flat { view, kind, .. } => {
                let (u, v) = kind.axes();
                let c = space.rect().center();
                let to = |q: Pos2| {
                    view.to_world(
                        [f64::from(c.x), f64::from(c.y)],
                        [f64::from(q.x), f64::from(q.y)],
                    )
                };
                let (from, now) = (to(h.from), to(p));
                (by[u], by[v]) = (now[0] - from[0], now[1] - from[1]);
            }
        }
        let raw = if shift && space.is_3d() {
            [h.raw[0], by[1] / f64::from(STOREY), h.raw[2]]
        } else {
            [
                by[0] / f64::from(BLOCK),
                by[1] / f64::from(STOREY),
                by[2] / f64::from(BLOCK),
            ]
        };
        h.raw = raw;
        let was = h.fit;
        h.fit = a.snap(h.area, raw);
        // The moment it snaps to an opening is seen.
        if h.fit.by != was.by && h.fit.mates > 0 && h.fit.clear {
            s.since = Some(Instant::now());
        }
    }

    fn section_let_go(&mut self) {
        let Some(h) = self.ui.sections3.hold.take() else {
            return;
        };
        if h.fit.by != (0, 0, 0) {
            self.section_move(h.area, h.fit.by);
        }
    }

    /// Put a section so many blocks and storeys from where it is.
    pub(crate) fn section_move(&mut self, area: usize, by: (i32, i32, i32)) {
        let Some(a) = &self.ui.sections3.arena else {
            return;
        };
        let met = a.fit(area, by).mates;
        let mut moves = vec![(area, by)];
        moves.extend(a.goes_along(area).map(|t| (t, (-by.0, by.1, -by.2))));
        let Some(next) = a.moved(area, by) else {
            self.ui.status = "Something is in the way there: the section stays where it was".into();
            return;
        };
        self.sections_become("Move section", next, &moves);
        self.sections_note();
        self.ui.status = match met {
            0 => "Section moved: no opening of it meets another here".into(),
            1 => "Section moved and joined".into(),
            n => format!("Section moved and joined in {n} places"),
        };
    }

    /// The map's arena is `next`: the brushes that are otherwise go and
    /// come, and what stands in the sections that moved goes along.
    fn sections_become(&mut self, label: &str, next: Arena, moves: &[(usize, (i32, i32, i32))]) {
        let s = &mut self.ui.sections3;
        let Some(old) = s.arena.replace(next) else {
            return;
        };
        let look = s.params.look;
        let (was, now) = (
            old.brushes(look),
            s.arena
                .as_ref()
                .map(|a| a.brushes(look))
                .unwrap_or_default(),
        );
        let text = |b: &[Value]| {
            b.iter()
                .map(|b| (fio_json::dumps_compact(b), mark_of(b)))
                .collect::<Vec<_>>()
        };
        let (was_text, now_text) = (text(&was), text(&now));
        let (has, had): (BTreeSet<&String>, BTreeSet<&String>) = (
            now_text.iter().map(|t| &t.0).collect(),
            was_text.iter().map(|t| &t.0).collect(),
        );
        let ours: BTreeSet<&String> = was_text.iter().map(|t| &t.1).collect();
        let gone: BTreeSet<&String> = was_text
            .iter()
            .filter(|t| !has.contains(&t.0))
            .map(|t| &t.1)
            .collect();
        let come: Vec<Value> = now
            .iter()
            .zip(&now_text)
            .filter(|(_, t)| !had.contains(&t.0))
            .map(|(b, _)| b.clone())
            .collect();

        let turned = label == "Turn section";
        let shift = |p: P3| -> Option<P3> {
            let area = old.area_at(p)?;
            let by = moves.iter().find(|m| m.0 == area)?.1;
            if turned {
                return Some(old.quartered(area, p));
            }
            (by != (0, 0, 0)).then_some([
                p[0] + f64::from(by.0 * BLOCK),
                p[1] + f64::from(by.1 * STOREY),
                p[2] + f64::from(by.2 * BLOCK),
            ])
        };
        let b = &self.ed.world.brushes;
        let (mut out, mut along) = (Vec::new(), Vec::new());
        for row in 0..b.len() {
            let (pos, size) = (b.pos[row].to_array(), b.size[row].to_array());
            let name = b.records[row]
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("");
            let mark = mark(name, pos, size);
            let o = ObjectRef::Brush(b.handle(row));
            if gone.contains(&mark) {
                out.push(o);
            } else if !ours.contains(&mark) {
                // One the user made in there.
                along.extend(shift(pos).map(|to| (b.handle(row), to)));
            }
        }
        let t = &self.ed.world.things;
        let things: Vec<_> = (0..t.len())
            .filter_map(|r| Some((t.handle(r), shift(t.pos[r].to_array())?)))
            .collect();

        self.ed.begin(label);
        self.ed.remove_objects(label, &out);
        for (h, to) in along {
            self.ed.edit_brush(h, |r| {
                r.insert("pos", Value::from(to.map(Value::from).to_vec()));
            });
        }
        for (h, to) in things {
            self.ed.set_thing_pos(h, to);
            if turned {
                self.ed.edit_thing(h, face_about);
            }
        }
        self.add_made(label, come, Vec::new());
        self.ed.commit();
        self.sections_glow(moves.iter().map(|m| m.0).collect());
    }

    /// Records with ids of their own.
    fn add_made(&mut self, label: &str, brushes: Vec<Value>, things: Vec<Value>) {
        let mut doc = Map::new();
        doc.insert("brushes", Value::from(brushes));
        doc.insert("things", Value::from(things));
        fio_editor::ids::mend(&mut doc);
        let of = |k: &str| -> Vec<Map> {
            let all = doc.get(k).and_then(Value::as_array).into_iter().flatten();
            all.filter_map(|v| v.as_object().cloned()).collect()
        };
        self.ed.add_records(label, &of("brushes"), &of("things"));
    }

    fn sections_glow(&mut self, of: Vec<usize>) {
        let s = &mut self.ui.sections3;
        let Some(a) = &s.arena else { return };
        s.glow = of.into_iter().flat_map(|i| a.met(i)).collect();
        s.since = Some(Instant::now());
    }

    /// R and Delete, for the section that is picked; Esc lets go.
    pub(crate) fn sections_keys(&mut self, ui: &Ui) {
        if !self.sections_on() || self.ui.sections3.arena.is_none() {
            return;
        }
        let key = |k| ui.input_mut(|i| i.consume_key(Modifiers::NONE, k));
        if self.ui.sections3.hold.is_some() {
            if key(Key::Escape) {
                self.ui.sections3.hold = None;
            }
            return;
        }
        let Some(i) = self.ui.sections3.picked else {
            return;
        };
        if key(Key::Escape) {
            self.ui.sections3.picked = None;
        } else if key(Key::R) {
            self.section_turn(i);
        } else if key(Key::Delete) || key(Key::Backspace) {
            self.section_remove(i);
        }
    }

    /// The arena as it is belongs to the map's step as it is.
    fn sections_note(&mut self) {
        let now = self.ed.undo_serial();
        let s = &mut self.ui.sections3;
        s.steps.extend(s.arena.clone().map(|a| (now, a)));
    }

    pub(crate) fn section_turn(&mut self, i: usize) {
        match self.ui.sections3.arena.as_ref().and_then(|a| a.quarter(i)) {
            Some(next) => {
                self.sections_become("Turn section", next, &[(i, (0, 0, 0))]);
                self.sections_note();
            }
            None => self.ui.status = "There is no room to turn it here".into(),
        }
    }

    pub(crate) fn section_remove(&mut self, i: usize) {
        let Some(a) = &self.ui.sections3.arena else {
            return;
        };
        let (next, was) = (a.without(i), a.clone());
        self.ed.begin("Remove section");
        let t = &self.ed.world.things;
        let start = |r: usize| &*t.kind[r] == "playerstart";
        let inside: Vec<ObjectRef> = (0..t.len())
            .filter(|r| !start(*r) && was.area_at(t.pos[*r].to_array()) == Some(i))
            .map(|r| ObjectRef::Thing(t.handle(r)))
            .collect();
        self.ed.remove_objects("Remove section", &inside);
        self.sections_become("Remove section", next, &[]);
        self.ed.commit();
        self.sections_note();
        self.ui.sections3.picked = None;
    }

    /// Put a prefab beside the section that is picked, or wherever its
    /// openings meet one that is free.
    pub(crate) fn prefab_add(&mut self, prefab: usize, variant: usize) {
        let s = &mut self.ui.sections3;
        let a = s.arena.get_or_insert_with(Arena::default);
        let Some((next, i)) = a.add(prefab, variant, s.picked) else {
            self.ui.status = "There is no wall free for it: move a section away first".into();
            return;
        };
        let lights = next.lights_of(i, s.params.look);
        let first = next.sections().len() == 1;
        self.ed.begin("Add prefab");
        self.sections_become("Add prefab", next, &[(i, (0, 0, 0))]);
        self.add_made("Add prefab", Vec::new(), lights);
        self.ed.commit();
        self.sections_note();
        self.ui.sections3.picked = Some(i);
        self.ui.status = if first {
            "The first section is there: add another, and they join".into()
        } else {
            "Added, and joined where the openings meet".into()
        };
    }

    /// The boxes, over what a view shows.
    pub(crate) fn sections_view(&mut self, ui: &Ui, space: &Space) {
        if !self.sections_on() {
            return;
        }
        let s = &self.ui.sections3;
        let Some(a) = &s.arena else { return };
        let p = ui.painter().with_clip_rect(space.rect());
        let faint = |c: Color32, by: f32| c.gamma_multiply(by);
        for i in a.sections() {
            let Some(b) = a.bounds(i) else { continue };
            let held = s
                .hold
                .as_ref()
                .filter(|h| h.area == i || a.goes_along(h.area) == Some(i));
            if let Some(h) = held {
                let by = if h.area == i {
                    h.fit.by
                } else {
                    (-h.fit.by.0, h.fit.by.1, -h.fit.by.2)
                };
                let to = [
                    f64::from(by.0 * BLOCK),
                    f64::from(by.1 * STOREY),
                    f64::from(by.2 * BLOCK),
                ];
                let c = if h.fit.clear { FITS } else { CLASHES };
                let there = (add(b.0, to), add(b.1, to));
                let pulse = s
                    .since
                    .map_or(0.0, |t| 1.0 - (t.elapsed().as_secs_f32() / 0.25).min(1.0));
                let mated = h.fit.clear && h.fit.mates > 0;
                fill(
                    &p,
                    space,
                    there,
                    faint(c, if mated { 0.26 + 0.3 * pulse } else { 0.17 }),
                );
                edges(
                    &p,
                    space,
                    there,
                    Stroke::new(if mated { 3.0 + 3.0 * pulse } else { 1.8 }, c),
                );
                edges(&p, space, b, Stroke::new(1.0, faint(QUIET, 0.35)));
                if mated && h.area == i {
                    if let Some(at) = space.at(add(there.0, scale(sub(there.1, there.0), 0.5))) {
                        p.text(
                            at,
                            Align2::CENTER_CENTER,
                            "Snaps here",
                            qt::bold(ui),
                            Color32::WHITE,
                        );
                    }
                }
            } else if s.picked == Some(i) {
                fill(&p, space, b, faint(ON, 0.10));
                edges(&p, space, b, Stroke::new(2.2, ON));
            } else {
                // In the picture's colours, to tell them apart.
                let [r, g, b2] = hue(a.areas[i].kind).map(|v| v as u8);
                let c = Color32::from_rgb(r, g, b2);
                fill(
                    &p,
                    space,
                    b,
                    faint(c, if space.is_3d() { 0.10 } else { 0.07 }),
                );
                edges(&p, space, b, Stroke::new(1.0, faint(c, 0.75)));
            }
        }
        if let Some(t) = s
            .since
            .map(|t| t.elapsed().as_secs_f32())
            .filter(|t| *t < GLOW && s.hold.is_none())
        {
            for b in &s.glow {
                fill(&p, space, *b, faint(Color32::WHITE, 0.5 * (1.0 - t / GLOW)));
                edges(
                    &p,
                    space,
                    *b,
                    Stroke::new(3.0, faint(Color32::WHITE, 1.0 - t / GLOW)),
                );
            }
            ui.ctx().request_repaint();
        }
    }

    /// The library: every prefab, its variants, and Add.
    pub(crate) fn prefab_library(&mut self, ctx: &egui::Context, view: Rect, under: f32) {
        if !self.ui.sections3.library {
            return;
        }
        let wide = 236.0;
        let r = Rect::from_min_max(
            pos2(view.min.x + 12.0, under + 12.0),
            pos2(view.min.x + 12.0 + wide, view.max.y - 12.0),
        );
        if r.height() < 120.0 {
            return;
        }
        let mut add = None;
        egui::Area::new(id("library")).order(egui::Order::Middle).fixed_pos(r.min).show(ctx, |ui| {
            let (r, _) = ui.allocate_exact_size(r.size(), Sense::click_and_drag());
            ui.painter().rect(r, 6.0, NOTE_GROUND, Stroke::new(1.0, EDGE), egui::StrokeKind::Inside);
            ui.painter().text(r.min + vec2(12.0, 17.0), Align2::LEFT_CENTER, "Prefabs", qt::bold(ui), Color32::WHITE);
            let inner = Rect::from_min_max(r.min + vec2(8.0, 32.0), r.max - vec2(4.0, 8.0));
            let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(inner));
            egui::ScrollArea::vertical().auto_shrink(false).show(&mut ui, |ui| {
                let s = &mut self.ui.sections3;
                for (i, kind) in PREFABS.iter().enumerate() {
                    let (r, _) = ui.allocate_exact_size(vec2(wide - 24.0, 170.0), Sense::hover());
                    ui.painter().rect_filled(r.shrink2(vec2(0.0, 3.0)), 4.0, BUTTON);
                    let v = s.chosen.entry(i).or_insert(0);
                    let names: Vec<&str> = kind.variants.iter().map(|v| v.0).collect();
                    ui.painter().text(r.min + vec2(10.0, 16.0), Align2::LEFT_CENTER, kind.name, qt::bold(ui), Color32::WHITE);
                    let line = Rect::from_min_size(pos2(r.min.x + 8.0, r.max.y - 36.0), vec2(r.width() - 16.0, 26.0));
                    let (l, b) = line.split_left_right_at_x(line.max.x - 58.0);
                    if names.len() > 1 {
                        qt::combo(ui, l, id("variant").with(i), v, &names);
                    } else {
                        qt::label(ui, l, names[0], DIM);
                    }
                    let v = *v;
                    let picture = s.pictures.entry((i, v)).or_insert_with(|| {
                        let shape = arena_gen::Shape::of(kind.variants[v].1, kind.variants[v].2, 0);
                        drawing(&Arena::of(&shape, kind.kind), &[])
                    });
                    picture.paint(ui.painter(), Rect::from_min_max(r.min + vec2(8.0, 26.0), pos2(r.max.x - 8.0, line.min.y - 4.0)));
                    let go = Button { text: "Add", fill: ON, ink: Color32::WHITE, high: 26.0, ..Default::default() };
                    let b = Rect::from_min_max(pos2(b.min.x + 8.0, b.min.y), b.max);
                    if go.show(ui, b, id("add").with(i)).on_hover_text("Put it beside the section that is picked, where the openings meet\nThen drag it wherever you like").clicked() {
                        add = Some((i, v));
                    }
                }
            });
        });
        if let Some((i, v)) = add {
            self.prefab_add(i, v);
        }
    }
}

fn add(a: P3, b: P3) -> P3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn sub(a: P3, b: P3) -> P3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn scale(a: P3, by: f64) -> P3 {
    a.map(|v| v * by)
}

fn corner((lo, hi): (P3, P3), n: usize) -> P3 {
    [0, 1, 2].map(|i| if n >> i & 1 == 0 { lo[i] } else { hi[i] })
}

fn edges(p: &egui::Painter, space: &Space, b: (P3, P3), pen: Stroke) {
    for n in 0..8 {
        for i in (0..3).filter(|i| n >> i & 1 == 0) {
            if let Some([(q, _), (r, _)]) = space.ends(corner(b, n), corner(b, n | 1 << i)) {
                p.line_segment([q, r], pen);
            }
        }
    }
}

/// The box as one see-through shape: what its corners go round.
fn fill(p: &egui::Painter, space: &Space, b: (P3, P3), c: Color32) {
    let mut at: Vec<Pos2> = (0..8).filter_map(|n| space.at(corner(b, n))).collect();
    if at.len() < 8 {
        return;
    }
    at.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    let half = |of: &mut dyn Iterator<Item = &Pos2>| {
        let mut out: Vec<Pos2> = Vec::new();
        for q in of {
            while let [.., a, b] = out[..] {
                if (b.x - a.x) * (q.y - a.y) - (b.y - a.y) * (q.x - a.x) > 0.0 {
                    break;
                }
                out.pop();
            }
            out.push(*q);
        }
        out.pop();
        out
    };
    let mut round = half(&mut at.iter());
    round.extend(half(&mut at.iter().rev()));
    if round.len() > 2 {
        p.add(Shape::convex_polygon(round, c, Stroke::NONE));
    }
}

#[cfg(test)]
impl App {
    /// The middle of a section in the top view, and the points a block takes.
    pub(crate) fn section_on_screen(&self, area: usize) -> Option<(Pos2, f32)> {
        let (lo, hi) = self.ui.sections3.arena.as_ref()?.bounds(area)?;
        let (view, rect) = self.ui.sections3.top?;
        let c = rect.center();
        let mid = [(lo[0] + hi[0]) * 0.5, (lo[2] + hi[2]) * 0.5];
        let s = view.to_screen([f64::from(c.x), f64::from(c.y)], mid);
        let at = pos2(s[0] as f32, s[1] as f32);
        rect.contains(at)
            .then_some((at, (view.zoom * f64::from(BLOCK)) as f32))
    }
}
