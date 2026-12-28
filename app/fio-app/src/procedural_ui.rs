//! The Procedural Map Generator: a bar over the 3D view, as Navigation's
//! is. Rooms makes `editor/procedural_generator.py`'s maps, each press a new
//! one. Multiplayer rolls an arena (`arena_gen`) and shows its picture;
//! Accept builds it, and until then the open map is left alone.

use crate::nav_bar::{Button, Icon, BUTTON, DIM, EDGE, NOTE_GROUND, ON};
use crate::{qt, App};
use egui::{pos2, vec2, Align2, Color32, Id, Pos2, Rect, Sense, Shape, Stroke, Ui, Vec2};
use fio_app::arena_gen::{self, Arena, Cell, Joins, Kind, Mark, Mode, DIRS, LOOKS, STOREY};
use fio_app::procedural::{limits, new_seed, Params, WORLD_SIZES};
use std::time::{Duration, Instant};

const GROUND: Color32 = Color32::from_rgb(0x1B, 0x21, 0x2B);
const GREEN: Color32 = Color32::from_rgb(0x2E, 0x7D, 0x32);
/// Rooms' Generate rests this long after a press.
const COOLDOWN: Duration = Duration::from_secs(1);
const SIZE_NAMES: [&str; 3] = [
    "Small (1024x1024)",
    "Medium (2048x2048)",
    "Large (4096x4096)",
];
/// A line of the bar.
const LINE: f32 = 34.0;
const CARD: Vec2 = vec2(372.0, 344.0);

pub(crate) struct ProceduralWin {
    pub open: bool,
    pub params: Params,
    last: Option<Instant>,
    /// 0: Rooms; 1: Multiplayer.
    pub tab: usize,
    pub arena: arena_gen::Params,
    rolling: Option<std::thread::JoinHandle<Rolled>>,
    pub rolled: Option<Rolled>,
    /// The one shown is in the editor.
    accepted: bool,
    /// How high the bar was, its settings wrapped to the view's width.
    pub high: f32,
}

impl Default for ProceduralWin {
    fn default() -> Self {
        ProceduralWin {
            open: false,
            params: Params::default(),
            last: None,
            tab: 1,
            arena: arena_gen::Params::default(),
            rolling: None,
            rolled: None,
            accepted: false,
            high: LINE * 3.0,
        }
    }
}

/// An arena nobody has accepted yet, and its picture.
pub(crate) struct Rolled {
    pub arena: Arena,
    pub params: arena_gen::Params,
    picture: Picture,
    facts: String,
}

/// Quads and dots within (0, 0) to (1, 1), back to front.
pub(crate) struct Picture {
    quads: Vec<([Pos2; 4], Color32)>,
    dots: Vec<(Pos2, Color32, f32)>,
}

impl Picture {
    pub fn paint(&self, p: &egui::Painter, r: Rect) {
        let side = r.width().min(r.height()) * 1.12;
        let place = |q: Pos2| r.center() + (q.to_vec2() - vec2(0.5, 0.5)) * side;
        let mut mesh = egui::Mesh::default();
        for (q, c) in &self.quads {
            let n = mesh.vertices.len() as u32;
            q.iter().for_each(|q| mesh.colored_vertex(place(*q), *c));
            mesh.add_triangle(n, n + 1, n + 2);
            mesh.add_triangle(n, n + 2, n + 3);
        }
        let p = p.with_clip_rect(r.intersect(p.clip_rect()));
        p.add(Shape::mesh(mesh));
        for (q, c, big) in &self.dots {
            p.circle(place(*q), *big, *c, Stroke::new(1.0, Color32::BLACK));
        }
    }
}

pub(crate) fn id(what: &str) -> Id {
    Id::NULL.with(egui::IdSalt::new(("procedural", what)))
}

/// Lays labels and fields along lines, on to the next where one is full.
struct Flow {
    at: Pos2,
    x0: f32,
    x1: f32,
}

impl Flow {
    fn take(&mut self, wide: f32) -> Rect {
        if self.at.x + wide > self.x1 && self.at.x > self.x0 {
            self.at = pos2(self.x0, self.at.y + LINE);
        }
        let r = Rect::from_min_size(
            pos2(self.at.x, self.at.y + (LINE - 26.0) * 0.5),
            vec2(wide, 26.0),
        );
        self.at.x += wide + 14.0;
        r
    }

    /// A label and the field after it, `wide`.
    fn field(&mut self, ui: &Ui, label: &str, wide: f32) -> Rect {
        let f = qt::font(ui);
        let words = qt::text_width(ui, label, &f) + 7.0;
        let r = self.take(words + wide);
        qt::label(ui, r, label, qt::p().text);
        Rect::from_min_max(pos2(r.min.x + words, r.min.y), r.max)
    }

    fn button(&mut self, ui: &Ui, b: Button, key: &str) -> egui::Response {
        let r = self.take(b.wide(ui));
        b.show(ui, r, id(key))
    }
}

/// The arena from a corner above it, a block's floor over the next: within
/// (0, 0) to (1, 1).
/// What colour a kind of area has, in the picture and in the views.
pub(crate) fn hue(kind: Kind) -> [f32; 3] {
    match kind {
        Kind::Atrium => [236.0, 150.0, 62.0],
        Kind::Hall => [132.0, 158.0, 196.0],
        Kind::Vault => [150.0, 142.0, 190.0],
        Kind::Corridor => [110.0, 176.0, 164.0],
        Kind::Stairs => [150.0, 196.0, 132.0],
    }
}

pub(crate) fn drawing(arena: &Arena, marks: &[(Mark, (i32, i32, i32))]) -> Picture {
    let flat = |x: f32, y: f32, z: f32| pos2((x - z) * 0.866, (x + z) * 0.5 - y);
    let high = |s: i32, h: i32| (s as f32 * 1.25 + h as f32 / STOREY as f32) * 1.7;
    let mut order: Vec<_> = arena.cells.iter().collect();
    order.sort_by_key(|((x, s, z), _)| (*s, x + z, *x));
    let top = order.iter().map(|c| c.0 .1).max().unwrap_or(0);
    let shade = |c: [f32; 3], by: f32| {
        let [r, g, b] = c.map(|v| (v * by).clamp(0.0, 255.0) as u8);
        Color32::from_rgb(r, g, b)
    };
    let mut picture: Vec<([Pos2; 4], Color32)> = Vec::new();
    for (&at, &(area, cell)) in order {
        let (x, z) = (at.0 as f32, at.2 as f32);
        let hue = hue(arena.areas[area].kind);
        let by = 0.62 + 0.38 * at.1 as f32 / top.max(1) as f32;
        let corners = |low: [f32; 4]| {
            let [a, b, c, d] = low;
            [
                flat(x, a, z),
                flat(x + 1.0, b, z),
                flat(x + 1.0, c, z + 1.0),
                flat(x, d, z + 1.0),
            ]
        };
        let level = |h: i32| high(at.1, h);
        match cell {
            Cell::Air => {}
            Cell::Floor(h) => picture.push((
                corners([level(h); 4]),
                shade(hue, by * if h > 0 { 1.14 } else { 1.0 }),
            )),
            Cell::Pillar => picture.push((corners([level(0); 4]), shade(hue, by * 0.55))),
            Cell::Ramp(d, lo, hi) => {
                let (l, h) = (level(lo), level(hi));
                let of = [[l, h, h, l], [l, l, h, h], [h, l, l, h], [h, h, l, l]][d];
                let step = (lo / (STOREY / 8)) % 2 == 0;
                picture.push((corners(of), shade(hue, by * if step { 1.22 } else { 1.12 })));
            }
        }
        // The two walls behind it, low.
        let y = level(0);
        for (dir, a, b) in [(2, (x, z), (x, z + 1.0)), (3, (x, z), (x + 1.0, z))] {
            if arena.walled(at, dir) && !arena.open_side(at, dir) {
                let (p, q) = (flat(a.0, y, a.1), flat(b.0, y, b.1));
                let up = vec2(0.0, -if cell == Cell::Air { 0.55 } else { 0.85 });
                picture.push((
                    [p, q, q + up, p + up],
                    shade(hue, by * if dir == 2 { 0.5 } else { 0.68 }),
                ));
            }
        }
    }
    let mut dots = Vec::new();
    let on = |at: (i32, i32, i32), up: f32| {
        flat(at.0 as f32 + 0.5, high(at.1, 0) + up, at.2 as f32 + 0.5)
    };
    for &(what, at) in marks {
        let (c, r) = match what {
            Mark::Haste => (Color32::from_rgb(0xFF, 0xE6, 0x5A), 5.0),
            Mark::Flag(false) => (Color32::from_rgb(0xE5, 0x39, 0x35), 6.0),
            Mark::Flag(true) => (Color32::from_rgb(0x42, 0x8B, 0xF5), 6.0),
            Mark::Launcher | Mark::Shotgun => (Color32::WHITE, 3.0),
            _ => continue,
        };
        dots.push((on(at, 0.4), c, r));
    }
    for (i, pair) in arena.gates.iter().enumerate() {
        let [r, g, b] = arena_gen::PORTALS[i % 3].map(|c| c as u8);
        for gate in pair {
            let (dx, dz) = DIRS[gate.dir];
            let [p, q] = gate.cells.map(|c| {
                (
                    c.0 as f32 + 0.5 + dx as f32 * 0.45,
                    c.2 as f32 + 0.5 + dz as f32 * 0.45,
                )
            });
            let y = high(gate.cells[0].1, 0);
            let (p, q) = (flat(p.0, y, p.1), flat(q.0, y, q.1));
            picture.push((
                [p, q, q + vec2(0.0, -1.3), p + vec2(0.0, -1.3)],
                Color32::from_rgb(r, g, b),
            ));
        }
    }
    let mut all = Rect::NOTHING;
    picture
        .iter()
        .flat_map(|q| q.0)
        .for_each(|p| all.extend_with(p));
    let scale = 1.0 / all.width().max(all.height()).max(1.0);
    let place = |p: Pos2| ((p - all.center()) * scale + vec2(0.5, 0.5)).to_pos2();
    picture.iter_mut().for_each(|q| q.0 = q.0.map(place));
    dots.iter_mut().for_each(|d| d.0 = place(d.0));

    Picture {
        quads: picture,
        dots,
    }
}

fn drawn(params: arena_gen::Params, arena: Arena) -> Rolled {
    let picture = drawing(&arena, &arena.marks(&params));
    let top = arena.cells.keys().map(|c| c.1).max().unwrap_or(0);
    let areas: std::collections::BTreeSet<usize> = arena.cells.values().map(|c| c.0).collect();
    let across = |f: fn(&(i32, i32, i32)) -> i32| {
        let (lo, hi) = arena
            .cells
            .keys()
            .map(f)
            .fold((i32::MAX, i32::MIN), |m, v| (m.0.min(v), m.1.max(v)));
        (hi - lo + 1) * arena_gen::CELL
    };
    let count =
        |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
    let facts = [
        count(areas.len(), "area", "areas"),
        count(top as usize + 1, "floor", "floors"),
        format!("{} x {}", across(|a| a.0), across(|a| a.2)),
        count(arena.brushes(params.look).len(), "brush", "brushes"),
    ]
    .join("  ·  ");
    Rolled {
        arena,
        params,
        picture,
        facts,
    }
}

impl App {
    pub(crate) fn toggle_procedural(&mut self) {
        let open = !self.ui.procedural.open;
        if open && self.ui.nav.open {
            self.open_navigation(false);
        }
        self.ui.procedural.open = open;
    }

    /// The generator's bar is up.
    pub(crate) fn generator_on(&self) -> bool {
        self.ui.procedural.open && !self.playing() && !self.ui.nav.open
    }

    /// The bar along the top of the 3D view, and what was rolled under it.
    pub(crate) fn generator_bar(&mut self, ui: &mut Ui, view: Rect) {
        let r = Rect::from_min_size(
            view.min,
            vec2(view.width(), self.ui.procedural.high.min(view.height())),
        );
        ui.interact(r, id("ground"), Sense::click_and_drag());
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(r).id_salt("generator-bar"));
        ui.set_clip_rect(ui.clip_rect().intersect(r));
        let ui = &mut ui;
        let p = ui.painter().clone();
        p.rect_filled(r, 0.0, GROUND);
        p.hline(r.x_range(), r.min.y + LINE - 0.5, Stroke::new(1.0, EDGE));
        p.hline(r.x_range(), r.max.y - 0.5, Stroke::new(1.0, EDGE));

        // The tabs, what to do now, and the way out.
        let y = r.min.y + LINE * 0.5;
        let mut row = crate::nav_bar::Along {
            x: r.min.x + 8.0,
            y,
        };
        for (i, (name, tip)) in [
            ("Rooms", "Rooms and corridors at random on one floor\nFor example, a quick map to try monsters in"),
            ("Multiplayer", "Arenas for Free for All, Team Deathmatch and Capture the Flag\nWith several floors, bridges, ramps and portals"),
        ]
        .into_iter()
        .enumerate()
        {
            let on = self.ui.procedural.tab == i;
            let b = Button { text: name, fill: if on { ON } else { BUTTON }, ink: Color32::WHITE, high: 25.0, ..Default::default() };
            if row.put(ui, b, id(name)).on_hover_text(tip).clicked() {
                self.ui.procedural.tab = i;
            }
        }
        let close = Rect::from_min_size(pos2(r.max.x - 40.0, y - 13.0), vec2(32.0, 26.0));
        let b = Button {
            icon: Some(Icon::Close),
            ..Default::default()
        };
        if b.show(ui, close, id("close"))
            .on_hover_text("Close the generator")
            .clicked()
        {
            self.ui.procedural.open = false;
        }
        let (held, picked, edited) = self.sections_state();
        let w = &self.ui.procedural;
        let say = match (w.tab, &w.rolled, w.rolling.is_some()) {
            (0, ..) => "Generate opens a new map each time",
            (_, _, true) => "Rolling…",
            (_, None, _) if !edited => "1 of 2   Choose the settings, then press Roll",
            _ if held => "Green fits, red overlaps. It snaps to openings that match. Shift: up and down",
            _ if picked => "Drag it. R turns it, Del takes it away. Add puts a prefab beside it",
            _ if edited && (w.accepted || w.rolled.is_none()) => {
                "Drag a section by its box: it joins where openings meet. Close this to edit as usual"
            }
            _ => {
                "2 of 2   Accept builds it. Roll again makes another; your map is not touched"
            }
        };
        p.with_clip_rect(Rect::from_min_max(
            pos2(row.x, r.min.y),
            pos2(close.min.x - 6.0, r.max.y),
        ))
        .text(
            pos2(row.x + 10.0, y),
            Align2::LEFT_CENTER,
            say,
            qt::font(ui),
            DIM,
        );

        let x0 = r.min.x + 10.0;
        let mut flow = Flow {
            at: pos2(x0, r.min.y + LINE),
            x0,
            x1: r.max.x - 10.0,
        };
        if self.ui.procedural.tab == 0 {
            self.rooms_settings(ui, &mut flow);
        } else {
            self.arena_settings(ui, &mut flow);
        }
        let high = flow.at.y + LINE - r.min.y;
        if (high - self.ui.procedural.high).abs() > 0.5 {
            self.ui.procedural.high = high;
            ui.ctx().request_repaint();
        }
        if self.ui.procedural.tab == 1 {
            let ctx = ui.ctx().clone();
            self.arena_card(&ctx, view, r.max.y);
            self.prefab_library(&ctx, view, r.max.y);
        }
    }

    fn rooms_settings(&mut self, ui: &mut Ui, flow: &mut Flow) {
        let w = &mut self.ui.procedural;
        let p = &mut w.params;
        let mut size = WORLD_SIZES
            .iter()
            .position(|s| *s == p.world_width)
            .unwrap_or(1);
        if qt::combo(
            ui,
            flow.field(ui, "Map size", 170.0),
            id("size"),
            &mut size,
            &SIZE_NAMES,
        ) {
            (p.world_width, p.world_height) = (WORLD_SIZES[size], WORLD_SIZES[size]);
        }
        for (label, key, v, (min, max), step) in [
            ("Rooms", "rooms", &mut p.room_count, limits::ROOM_COUNT, 1),
            ("Smallest", "min", &mut p.min_room, limits::MIN_ROOM, 64),
            ("Largest", "max", &mut p.max_room, limits::MAX_ROOM, 64),
        ] {
            qt::spin(
                ui,
                flow.field(ui, label, 78.0),
                id(key),
                v,
                min,
                max,
                step,
                "",
            );
        }
        let f = flow.field(ui, "Wall texture", 150.0);
        ui.put(
            f,
            egui::TextEdit::singleline(&mut p.wall_tex)
                .id(id("wall"))
                .align(egui::Align2::LEFT_CENTER),
        )
        .on_hover_text("A file of assets/textures; default.png where there is none of that name");
        for (label, on) in [
            ("Random walls", &mut p.random_wall_texture),
            ("Random floors", &mut p.random_floor_texture),
        ] {
            let r = flow.take(36.0 + qt::text_width(ui, label, &qt::font(ui)));
            qt::check(ui, r, id(label), on, label);
        }
        for (label, key, on, v, (min, max)) in [
            (
                "Monsters",
                "monsters",
                &mut p.spawn_monsters,
                &mut p.monster_count,
                limits::MONSTER_COUNT,
            ),
            (
                "Health",
                "health",
                &mut p.spawn_health,
                &mut p.health_count,
                limits::HEALTH_COUNT,
            ),
            (
                "Steps",
                "steps",
                &mut p.enable_floors,
                &mut p.floor_room_count,
                limits::FLOOR_ROOM_COUNT,
            ),
        ] {
            let words = 36.0 + qt::text_width(ui, label, &qt::font(ui));
            let r = flow.take(words + 66.0);
            let (l, f) = r.split_left_right_at_x(r.min.x + words);
            qt::check(ui, l, id(key), on, label);
            qt::spin(ui, f, id(key).with("n"), v, min, max, 1, "");
        }
        let left = w.last.and_then(|t| COOLDOWN.checked_sub(t.elapsed()));
        let (fill, ink) = if left.is_none() {
            (GREEN, Color32::WHITE)
        } else {
            (BUTTON, DIM)
        };
        let go = flow.button(
            ui,
            Button {
                text: "Generate",
                fill,
                ink,
                ..Default::default()
            },
            "generate",
        );
        if let Some(wait) = left {
            ui.ctx().request_repaint_after(wait);
        } else if go
            .on_hover_text("Make a new map with these settings")
            .clicked()
        {
            w.last = Some(Instant::now());
            let params = w.params.clone();
            self.generate_map(&params);
        }
    }

    fn arena_settings(&mut self, ui: &mut Ui, flow: &mut Flow) {
        let p = &mut self.ui.procedural.arena;
        let tip = |ui: &Ui, r: Rect, key: &str, text: &str| {
            ui.interact(r, id(key).with("tip"), Sense::hover())
                .on_hover_text(text);
        };
        let r = flow.field(ui, "Game", 160.0);
        tip(ui, r, "mode", "Free for All arenas are never symmetrical\nCapture the Flag arenas are, so that both teams have the same way to go");
        let mut mode = usize::from(p.mode == Mode::CaptureTheFlag);
        if qt::combo(ui, r, id("mode"), &mut mode, &arena_gen::MODES) {
            p.mode = [Mode::Deathmatch, Mode::CaptureTheFlag][mode];
        }
        let r = flow.field(ui, "Size", 96.0);
        tip(
            ui,
            r,
            "arena size",
            "How much ground it may take\nFor example, Tiny for 2 to 4 fighters, Medium for 8",
        );
        qt::combo(
            ui,
            r,
            id("arena size"),
            &mut p.size,
            &arena_gen::SIZES.map(|s| s.0),
        );
        let r = flow.field(ui, "Floors", 56.0);
        tip(
            ui,
            r,
            "floors",
            "Floors over each other, joined by ramps\nFor example, 2 for a bridge over a hall",
        );
        qt::spin(ui, r, id("floors"), &mut p.floors, 1, 4, 1, "");

        // Open spaces to the left, tight corridors to the right.
        let f = qt::font(ui);
        let (a, b) = ("Open spaces", "Tight corridors");
        let (wa, wb) = (
            qt::text_width(ui, a, &f) + 8.0,
            qt::text_width(ui, b, &f) + 8.0,
        );
        let r = flow.take(wa + 130.0 + wb);
        qt::label(ui, r, a, qt::p().text);
        let bar = Rect::from_min_size(pos2(r.min.x + wa, r.min.y), vec2(130.0, r.height()));
        qt::slider(ui, bar, id("tight"), &mut p.tight)
            .on_hover_text("Left: big open spaces. Right: many tight corridors\nEven the tightest is over 200 units wide");
        qt::label(
            ui,
            Rect::from_min_max(pos2(bar.max.x + 8.0, r.min.y), r.max),
            b,
            qt::p().text,
        );

        let r = flow.field(ui, "Joins", 104.0);
        tip(ui, r, "joins", "Where two areas meet\nOpen ends: the whole wall between them is gone\nDoorways: a doorway in the wall\nBoth: mostly open, a doorway here and there");
        let mut joins = p.joins as usize;
        if qt::combo(ui, r, id("joins"), &mut joins, &arena_gen::JOINS) {
            p.joins = [Joins::Doorways, Joins::Open, Joins::Both][joins];
        }
        let r = flow.field(ui, "Portals", 56.0);
        tip(ui, r, "portals", "Pairs of linked portals, at most\nThey lead out of dead ends and between places that are a long walk apart");
        qt::spin(ui, r, id("portals"), &mut p.portals, 0, 3, 1, "");
        let r = flow.field(ui, "Look", 118.0);
        tip(ui, r, "look", "The textures: Blockout has plain ones to build on\n1970s office gives each area its own carpet, walls and ceiling");
        qt::combo(ui, r, id("look"), &mut p.look, &LOOKS.map(|l| l.name));
        let busy = self.ui.procedural.rolling.is_some();
        let again = self.ui.procedural.rolled.is_some();
        let b = Button {
            text: if again { "Roll again" } else { "Roll" },
            fill: if busy { BUTTON } else { ON },
            ink: Color32::WHITE,
            ..Default::default()
        };
        if flow
            .button(ui, b, "roll")
            .on_hover_text("Make an arena with these settings, and see it first")
            .clicked()
        {
            self.roll_arena(new_seed());
        }
        let on = self.ui.sections3.library;
        let b = Button {
            text: "Prefabs",
            fill: if on { ON } else { BUTTON },
            ink: Color32::WHITE,
            ..Default::default()
        };
        if flow
            .button(ui, b, "prefabs")
            .on_hover_text("Rooms, corners, bays, middles, stairs and corridors to add yourself\nThey join where their openings meet")
            .clicked()
        {
            self.ui.sections3.library = !on;
        }
    }

    pub(crate) fn roll_arena(&mut self, seed: i64) {
        let w = &mut self.ui.procedural;
        if w.rolling.is_none() {
            let p = w.arena.clone();
            w.rolling = Some(std::thread::spawn(move || {
                let arena = arena_gen::roll(&p, seed);
                drawn(p, arena)
            }));
        }
    }

    /// What was rolled, once it is there.
    pub(crate) fn arena_came(&mut self, ctx: &egui::Context) {
        let w = &mut self.ui.procedural;
        if w.rolling.as_ref().is_some_and(|r| r.is_finished()) {
            if let Some(Ok(rolled)) = w.rolling.take().map(|r| r.join()) {
                (w.rolled, w.accepted) = (Some(rolled), false);
            }
        }
        if w.rolling.is_some() {
            ctx.request_repaint_after(Duration::from_millis(30));
        }
    }

    /// The picture of what was rolled, with Accept and Roll again.
    fn arena_card(&mut self, ctx: &egui::Context, view: Rect, under: f32) {
        self.arena_came(ctx);
        let w = &self.ui.procedural;
        if w.accepted || w.rolled.is_none() {
            return;
        }
        let at = pos2(view.max.x - CARD.x - 12.0, under + 12.0);
        // (All of it is in the view, though the picture be smaller.)
        let high = (view.max.y - 12.0 - at.y).clamp(190.0, CARD.y);
        let (mut accept, mut again) = (false, false);
        egui::Area::new(id("card"))
            .order(egui::Order::Middle)
            .fixed_pos(at)
            .show(ctx, |ui| {
                let (r, _) = ui.allocate_exact_size(vec2(CARD.x, high), Sense::click_and_drag());
                let Some(rolled) = &self.ui.procedural.rolled else {
                    return;
                };
                let p = ui.painter().clone();
                p.rect(
                    r,
                    6.0,
                    NOTE_GROUND,
                    Stroke::new(1.0, EDGE),
                    egui::StrokeKind::Inside,
                );
                let side = CARD.x - 24.0;
                let picture =
                    Rect::from_min_size(r.min + vec2(12.0, 10.0), vec2(side, high - 86.0));
                rolled.picture.paint(&p, picture);
                p.text(
                    pos2(r.center().x, picture.max.y + 12.0),
                    Align2::CENTER_CENTER,
                    &rolled.facts,
                    qt::font(ui),
                    DIM,
                );
                let line = Rect::from_min_max(
                    pos2(r.min.x + 12.0, r.max.y - 42.0),
                    pos2(r.max.x - 12.0, r.max.y - 12.0),
                );
                let [left, right] = qt::halves(line);
                accept = qt::button_in(
                    ui,
                    left,
                    id("accept"),
                    "Accept",
                    true,
                    [GREEN, GREEN.gamma_multiply(1.15)],
                )
                .on_hover_text("Build it in the editor, as brushes and entities")
                .clicked();
                let busy = self.ui.procedural.rolling.is_some();
                again = qt::button(
                    ui,
                    right,
                    id("again"),
                    if busy { "Rolling…" } else { "Roll again" },
                    false,
                )
                .on_hover_text("Another one with the same settings")
                .clicked();
            });
        if accept {
            self.accept_arena();
        } else if again {
            self.roll_arena(new_seed());
        }
    }

    /// Build what was rolled: a new map, after the open one's unsaved
    /// changes were asked about.
    pub(crate) fn accept_arena(&mut self) {
        let Some(r) = &self.ui.procedural.rolled else {
            return;
        };
        let map = r.arena.build(&r.params);
        self.ui.sections3.coming = Some((r.arena.clone(), r.params.clone()));
        self.ui.procedural.accepted = true;
        self.open_generated(map);
    }
}
