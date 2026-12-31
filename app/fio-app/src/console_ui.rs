//! The Debug Console's UI (`editor/debug_console.py`'s `DebugConsole`, and
//! the Play overlay of `engine/qt_game_view.py`): the Properties dock's
//! "Properties | Debug Console" tabs, the console's toolbar, log and command
//! line, and Play's command line over the bottom of the 3D view.
//!
//! Each message is laid out once (a block, kept while the width, the font
//! and the wired names stay as they are); a frame adds up their heights and
//! draws the ones in sight. A toast's colours are its card's fade
//! (`console_text::ToastFades`), given when it is drawn.

use crate::dice_ui::{paint_box, Rows};
use crate::qt;
use crate::App;
use egui::text::{LayoutJob, TextFormat};
use egui::text_selection::LabelSelectionState;
use egui::{pos2, vec2, Align2, Color32, FontFamily, FontId, Rect, Sense, Stroke};
use fio_app::console::{Entry, ToastLevel, CATEGORY_COLORS, ECHO_COLOR};
use fio_app::console_text::{self as text, card_colours, highlight, line_colour, Link};
use fio_app::dice_draw::Layout;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// The console's text size (`FONT_SIZE_DEFAULT`, points).
const FONT_PT: f32 = 10.0;
/// Play's command line: its height and placeholder.
const OVERLAY_H: f32 = 36.0;
/// How many of the latest messages show above Play's command line.
const OVERLAY_LINES: usize = 8;
const OVERLAY_HINT: &str = "Enter Command (or type help)   Esc to close";
const INPUT_HINT: &str = "Enter Command (or type help)";
const LOG_FILL: Color32 = Color32::from_rgb(0x1a, 0x1a, 0x1a);
const LOG_BORDER: Color32 = Color32::from_rgb(0x33, 0x33, 0x33);

/// The green filter button (`FILTER_BUTTON_STYLE`): its fills at rest and
/// under the pointer, shut and open.
const FILTER_SHUT: [Color32; 2] = [
    Color32::from_rgb(0x2E, 0x7D, 0x32),
    Color32::from_rgb(0x38, 0x8E, 0x3C),
];
const FILTER_OPEN: [Color32; 2] = [
    Color32::from_rgb(0x43, 0xA0, 0x47),
    Color32::from_rgb(0x4C, 0xAF, 0x50),
];
/// The filter column's width.
const FILTER_PANEL_W: f32 = 150.0;
/// A card: its bar, its body's padding (left, right, top and bottom), and
/// the gap above and below it.
const CARD_BAR: f32 = 3.0;
const CARD_PAD: [f32; 3] = [7.0, 8.0, 2.0];
const CARD_GAP: f32 = 2.0;
/// A toast's copy button (an error's), its close button, the space before
/// each.
const COPY_W: f32 = 16.0;
const CLOSE_W: f32 = 14.0;
const BUTTON_GAP: f32 = 12.0;

/// How a message is framed.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Look {
    Line,
    /// A typed command: a blank line above it.
    Echo,
    /// An accent bar, then a body.
    Card {
        bar: Color32,
        body: Color32,
    },
    Toast {
        level: ToastLevel,
        serial: u64,
    },
    Group,
}

/// How the start-up banner begins.
const BANNER: &str = "Fio version ";

/// One message, laid out.
struct Block {
    look: Look,
    galley: Arc<egui::Galley>,
    /// The words' place in the block, and its size.
    inset: egui::Vec2,
    size: egui::Vec2,
    /// Where its links are in the words.
    links: Vec<(Rect, Link)>,
    /// How often its toast had been logged (`\u{d7}N` is in the words).
    count: u32,
    /// The box of the dice that fall over its words.
    dice: egui::Vec2,
}

impl Block {
    /// Where that box is, the block at `at`.
    fn box_at(&self, at: egui::Pos2) -> Rect {
        Rect::from_min_size(at + vec2(0.0, CARD_GAP), self.dice)
    }
}

/// Messages as laid out for one width and font.
#[derive(Default)]
struct Blocks {
    key: Option<(u32, u32, u64, u32)>,
    by_id: HashMap<u64, Block>,
}

impl Blocks {
    /// Lay out what is not yet, for `entries` in a column `wrap` wide.
    fn lay_out<'a>(
        &mut self,
        ui: &egui::Ui,
        entries: impl Iterator<Item = (u64, &'a Entry)>,
        wrap: f32,
        px: f32,
        linked: (&HashSet<String>, u64),
        dice: &Rows,
    ) {
        let key = (
            wrap as u32,
            (px * 16.0) as u32,
            linked.1,
            ui.ctx().pixels_per_point().to_bits(),
        );
        if self.key != Some(key) {
            self.key = Some(key);
            self.by_id.clear();
        }
        for (id, e) in entries {
            let n = if let Entry::Toast { count, .. } = e {
                *count
            } else {
                0
            };
            if self.by_id.get(&id).is_none_or(|b| b.count != n) {
                let mut b = block(ui, e, wrap, px, linked.0);
                if let Some(t) = dice.get(&id) {
                    b.dice = Layout::of(t).size;
                    let over = b.dice.y + 2.0 * CARD_GAP;
                    b.inset.y += over;
                    b.size = vec2(b.size.x.max(b.dice.x), b.size.y + over);
                }
                self.by_id.insert(id, b);
            }
        }
    }

    /// Drop what has left the history.
    fn trim(&mut self, console: &fio_app::console::Console) {
        if self.by_id.len() > console.entries().len() + 64 {
            let kept: HashSet<u64> = console.ids().collect();
            self.by_id.retain(|id, _| kept.contains(id));
        }
    }
}

/// The log as laid out for the dock and for Play's overlay, and the wired
/// names its links are made of.
#[derive(Default)]
pub(crate) struct LogCache {
    dock: Blocks,
    overlay: Blocks,
    names: text::LinkedNames,
    /// Bumped when `names` changes: the words are laid out again.
    pub(crate) names_rev: u64,
    /// How full the letters' picture was when last looked at.
    pub(crate) letters: f32,
    /// The dock's cards as last drawn (toast, card, close button, copy
    /// button), for the tests.
    pub(crate) cards: Vec<(u64, Rect, Rect, Option<Rect>)>,
    /// The links, the filter button and the filter boxes as last drawn.
    #[cfg(test)]
    pub(crate) links: Vec<(Rect, Link)>,
    #[cfg(test)]
    pub(crate) places: HashMap<&'static str, Rect>,
}

impl LogCache {
    /// Asked as each window's pass begins and ends: egui draws the letters'
    /// picture anew when it is nearly full, and words laid out before that
    /// would show the wrong letters. It is then emptier than it was.
    pub(crate) fn watch_letters(&mut self, ctx: &egui::Context) {
        let full = ctx.fonts(|f| f.font_atlas_fill_ratio());
        if full < self.letters {
            self.names_rev += 1;
        }
        self.letters = full;
    }
}

/// Play's command line (one for the run, so focus can be asked for it).
fn play_console_id() -> egui::Id {
    egui::Id::NULL.with(egui::IdSalt::new("play-console"))
}

fn rgb(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

fn mono(px: f32) -> FontId {
    FontId::new(px, FontFamily::Monospace)
}

fn mono_bold(px: f32) -> FontId {
    FontId::new(px, FontFamily::Name("mono-bold".into()))
}

/// `e` laid out in a column `wrap` wide.
fn block(ui: &egui::Ui, e: &Entry, wrap: f32, px: f32, linked: &HashSet<String>) -> Block {
    let line_h = ui.fonts_mut(|f| f.row_height(&mono(px)));
    let mut job = LayoutJob::default();
    let plain = |color: Color32| TextFormat {
        font_id: mono(px),
        color,
        ..Default::default()
    };
    let mut targets: Vec<(usize, usize, Link)> = Vec::new();
    // The words with their links and colours, `ink` elsewhere.
    let mut rich = |job: &mut LayoutJob, words: &str, ink: Color32| {
        for p in highlight(words, linked) {
            let color = p.color.map_or(ink, rgb);
            let font_id = if p.bold { mono_bold(px) } else { mono(px) };
            let underline = if matches!(p.link, Some(Link::Url(_))) {
                Stroke::new(1.0, color)
            } else {
                Stroke::NONE
            };
            let from = job.text.chars().count();
            job.append(
                &p.text,
                0.0,
                TextFormat {
                    font_id,
                    color,
                    underline,
                    ..Default::default()
                },
            );
            if let Some(l) = p.link {
                targets.push((from, job.text.chars().count(), l));
            }
        }
    };
    // The space around the words: left, top, right, and room kept at the
    // end of the last line.
    let (look, pad, tail) = match e {
        Entry::Echo(c) => {
            // `<br>] cmd<br>`: a blank line above it.
            job.append(
                &format!("] {c}"),
                0.0,
                TextFormat {
                    font_id: mono_bold(px),
                    ..plain(rgb(ECHO_COLOR))
                },
            );
            (Look::Echo, [0.0, line_h, 0.0, 0.0], 0.0)
        }
        Entry::Log { category, text } => {
            let colour = line_colour(category, text);
            let card = card_colours(category, colour);
            rich(
                &mut job,
                &format!("[{category}] {text}"),
                rgb(card.map_or(colour, |c| c.1)),
            );
            match card {
                Some((bar, _, body)) => {
                    let look = Look::Card {
                        bar: rgb(bar),
                        body: rgb(body),
                    };
                    (
                        look,
                        [
                            CARD_BAR + CARD_PAD[0],
                            CARD_PAD[2] + CARD_GAP,
                            CARD_PAD[1],
                            CARD_PAD[2] + CARD_GAP,
                        ],
                        0.0,
                    )
                }
                None => (Look::Line, [0.0; 4], 0.0),
            }
        }
        Entry::File {
            category,
            text,
            path,
        } => {
            let ink = plain(rgb(line_colour(category, text)));
            job.append(&format!("[{category}] {text} "), 0.0, ink.clone());
            let color = rgb(text::LINK);
            let look = TextFormat {
                font_id: mono_bold(px),
                color,
                underline: Stroke::new(1.0, color),
                ..Default::default()
            };
            for (words, to) in [
                (path.display().to_string(), Link::File(path.clone())),
                ("Show in folder".into(), Link::Folder(path.clone())),
            ] {
                let from = job.text.chars().count();
                job.append(&words, 0.0, look.clone());
                targets.push((from, job.text.chars().count(), to));
                job.append("  ", 0.0, ink.clone());
            }
            (Look::Line, [0.0; 4], 0.0)
        }
        Entry::Toast {
            level,
            text,
            serial,
            count,
            ..
        } => {
            // Its ink is its fade's, given when it is drawn. `\u{d7}N` goes
            // after its first line.
            let (first, rest) = text
                .split_once('\n')
                .map_or((text.as_str(), None), |(a, b)| (a, Some(b)));
            job.append(first, 0.0, plain(Color32::PLACEHOLDER));
            if *count > 1 {
                job.append(
                    &format!("  \u{d7}{count}"),
                    0.0,
                    TextFormat {
                        font_id: mono_bold(px),
                        ..plain(Color32::PLACEHOLDER)
                    },
                );
            }
            if let Some(rest) = rest {
                job.append(&format!("\n{rest}"), 0.0, plain(Color32::PLACEHOLDER));
            }
            let copy = if *level == ToastLevel::Error {
                BUTTON_GAP + COPY_W
            } else {
                0.0
            };
            let look = Look::Toast {
                level: *level,
                serial: *serial,
            };
            (
                look,
                [
                    CARD_BAR + CARD_PAD[0],
                    CARD_PAD[2] + CARD_GAP,
                    CARD_PAD[1],
                    CARD_PAD[2] + CARD_GAP,
                ],
                copy + BUTTON_GAP + CLOSE_W,
            )
        }
        Entry::Group {
            category,
            title,
            lines,
        } => {
            let colour = rgb(fio_app::console::category_color(category));
            // The start-up banner's version is large (`VERSION_BANNER_PX`).
            let head = if title.starts_with(BANNER) {
                TextFormat {
                    font_id: mono_bold(px.max(18.0)),
                    color: Color32::WHITE,
                    ..Default::default()
                }
            } else {
                plain(colour)
            };
            job.append(title, 0.0, head);
            for l in lines {
                job.append("\n", 0.0, plain(colour));
                rich(&mut job, l, colour);
            }
            (Look::Group, [13.0, 11.0, 13.0, 11.0], 0.0)
        }
    };
    job.wrap.max_width = (wrap - pad[0] - pad[2] - tail).max(20.0);
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    // The links' places: a rectangle for each run of one on a row.
    let mut links: Vec<(Rect, Link)> = Vec::new();
    if !targets.is_empty() {
        let mut at = 0;
        for row in &galley.rows {
            for g in &row.row.glyphs {
                if let Some((_, _, l)) = targets.iter().find(|(a, b, _)| (*a..*b).contains(&at)) {
                    let r = Rect::from_min_size(
                        row.pos + vec2(g.pos.x, 0.0),
                        vec2(g.advance_width, row.row.size.y),
                    );
                    match links.last_mut() {
                        Some((last, m))
                            if m == l
                                && last.min.y == r.min.y
                                && (last.max.x - r.min.x).abs() < 1.0 =>
                        {
                            *last = last.union(r)
                        }
                        _ => links.push((r, l.clone())),
                    }
                }
                at += 1;
            }
            at += row.ends_with_newline as usize;
        }
    }
    let last = galley.rows.last().map_or(0.0, |r| r.pos.x + r.row.size.x);
    let words = vec2(galley.size().x.max(last + tail), galley.size().y);
    let count = if let Entry::Toast { count, .. } = e {
        *count
    } else {
        0
    };
    Block {
        look,
        inset: vec2(pad[0], pad[1]),
        size: words + vec2(pad[0] + pad[2], pad[1] + pad[3]),
        galley,
        links,
        count,
        dice: egui::Vec2::ZERO,
    }
}

/// A block's frame at `at`: a card's bar and body, a group's outline. The
/// words' colour where they have none of their own.
fn paint_frame(
    p: &egui::Painter,
    b: &Block,
    at: egui::Pos2,
    amounts: (f32, f32),
) -> (Color32, Color32) {
    let r = Rect::from_min_size(at, b.size);
    let card = |bar: Color32, body: Color32| {
        let r = r.shrink2(vec2(0.0, CARD_GAP));
        p.rect_filled(r, 0.0, body);
        p.rect_filled(
            Rect::from_min_max(r.min, pos2(r.min.x + CARD_BAR, r.max.y)),
            0.0,
            bar,
        );
    };
    match b.look {
        Look::Line | Look::Echo => {}
        Look::Card { bar, body } => card(bar, body),
        Look::Toast { level, .. } => {
            let c = text::toast_colours(level, amounts);
            card(rgb(c.bar), rgb(c.body));
            return (rgb(c.ink), rgb(c.close));
        }
        Look::Group => {
            let r = r.shrink2(vec2(0.0, 4.0));
            p.rect_filled(r, 0.0, rgb(text::GROUP_BODY));
            p.rect_stroke(
                r,
                0.0,
                Stroke::new(1.0, rgb(text::GROUP_BORDER)),
                egui::StrokeKind::Inside,
            );
        }
    }
    (Color32::WHITE, Color32::TRANSPARENT)
}

/// Where a toast's (copy, close) buttons are, its block at `at`: after its
/// last line, the copy button an error's only.
fn toast_buttons(b: &Block, at: egui::Pos2) -> (Option<Rect>, Rect) {
    let Some(row) = b.galley.rows.last() else {
        return (None, Rect::NOTHING);
    };
    let y = at.y + b.inset.y + row.pos.y + row.row.size.y * 0.5;
    let mut x = at.x + b.inset.x + row.pos.x + row.row.size.x;
    let mut next = |w: f32| {
        let r = Rect::from_center_size(pos2(x + BUTTON_GAP + w * 0.5, y), vec2(w, 16.0));
        x = r.max.x;
        r
    };
    let copy = matches!(
        b.look,
        Look::Toast {
            level: ToastLevel::Error,
            ..
        }
    )
    .then(|| next(COPY_W));
    (copy, next(CLOSE_W))
}

/// The copy button: an orange "i" in an orange circle (`_toast_copy_image`),
/// sunk with its card by `faint`.
fn paint_copy(p: &egui::Painter, r: Rect, faint: f32) {
    let c = rgb(text::mix(
        ECHO_COLOR,
        text::CONSOLE_BG,
        text::TOAST_FAINT * faint,
    ));
    let at = r.center() - vec2(8.0, 8.0);
    p.circle_stroke(r.center(), 6.8, Stroke::new(1.4, c));
    p.line_segment(
        [at + vec2(8.0, 7.0), at + vec2(8.0, 11.6)],
        Stroke::new(1.4, c),
    );
    p.circle_filled(at + vec2(8.0, 4.6), 1.0, c);
}

/// A drawing pin: solid and upright when it holds, a leaning outline when
/// it does not.
fn paint_pin(p: &egui::Painter, c: egui::Pos2, held: bool, colour: Color32) {
    let turn = egui::emath::Rot2::from_angle(if held {
        0.0
    } else {
        std::f32::consts::FRAC_PI_4
    });
    let at = |x: f32, y: f32| c + turn * vec2(x, y);
    if !held {
        let line = Stroke::new(1.5, colour);
        p.add(egui::Shape::closed_line(
            vec![
                at(-4.0, -8.0),
                at(4.0, -8.0),
                at(2.6, -5.0),
                at(2.6, -1.0),
                at(5.5, 2.5),
                at(-5.5, 2.5),
                at(-2.6, -1.0),
                at(-2.6, -5.0),
            ],
            line,
        ));
        p.line_segment([at(0.0, 2.5), at(0.0, 9.0)], line);
        return;
    }
    let shape = |v: Vec<egui::Pos2>| egui::Shape::convex_polygon(v, colour, Stroke::NONE);
    p.add(shape(vec![
        at(-4.5, -8.0),
        at(4.5, -8.0),
        at(4.5, -5.5),
        at(-4.5, -5.5),
    ]));
    p.add(shape(vec![
        at(-2.8, -5.5),
        at(2.8, -5.5),
        at(2.8, -0.5),
        at(-2.8, -0.5),
    ]));
    p.add(shape(vec![
        at(-2.8, -0.5),
        at(2.8, -0.5),
        at(6.0, 2.5),
        at(-6.0, 2.5),
    ]));
    p.line_segment([at(0.0, 2.5), at(0.0, 9.0)], Stroke::new(1.6, colour));
}

/// What a click in the log asked for.
enum Click {
    Link(Link),
    Copy(u64),
    Close(u64),
}

impl App {
    /// The Properties dock: its two tabs and the one shown. The console
    /// works in Play too; the properties do not.
    pub(crate) fn properties_dock(&mut self, ui: &mut egui::Ui, body: Rect, playing: bool) {
        let inner = body.shrink(6.0);
        if let Some(was) = &self.ui.props_after {
            if !self.ed.selection.is_empty() && self.ed.selection != *was {
                self.ui.console_tab = false;
                self.ui.props_after = None;
            } else if !ui.input(|i| i.pointer.any_down()) {
                // (Its edits are applied after the frame of the press.)
                self.ui.props_after = None;
            }
        }
        let curves = self.curves_docked();
        let names = ["Properties", "Console", "Navigation", "Curves"];
        let mut tab = if curves && self.ui.curves.tab && !playing {
            3
        } else if self.ui.nav.tab && !playing {
            2
        } else {
            self.ui.console_tab as usize
        };
        let was = tab;
        let w = ui
            .scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
                qt::vertical_tab_bar_in(
                    ui,
                    inner.min,
                    ui.scope_id().with("props-tabs"),
                    &names[..3 + usize::from(curves)],
                    &mut tab,
                    inner.height(),
                )
            })
            .inner;
        if tab != was {
            self.ui.nav.tab = tab == 2;
            self.ui.curves.tab = tab == 3;
            if tab != 2 {
                self.ui.console_tab = tab == 1;
            } else if !self.ui.nav.open {
                self.open_navigation(true);
            }
            self.ui.console.scroll_to_end = true;
            self.request_redraw();
        }
        let page = Rect::from_min_max(pos2(inner.min.x + w + 6.0, inner.min.y), inner.max);
        if tab == 3 && !playing {
            self.curves_page(ui, page);
        } else if self.ui.nav.tab && !playing {
            self.nav_page(ui, page);
        } else if self.ui.console_tab {
            self.console_panel(ui, page);
        } else {
            ui.scope_builder(
                egui::UiBuilder::new().max_rect(page.shrink2(vec2(4.0, 0.0))),
                |ui| {
                    ui.add_enabled_ui(!playing, |ui| {
                        egui::ScrollArea::vertical()
                            .id_salt("props")
                            .auto_shrink(false)
                            .show(ui, |ui| {
                                let quiet = crate::ui::hush(
                                    ui.ctx(),
                                    self.ui.settings.prefs.editor_tooltips,
                                );
                                self.property_page(ui);
                                crate::ui::unhush(ui.ctx(), quiet);
                            });
                    });
                },
            );
        }
    }

    /// The wired names (`linked_entity_names`), brought up to date while the
    /// World is here.
    fn refresh_console_names(&mut self) {
        if !self.owner.away() && self.console_log.names.sync(&mut self.ed.world) {
            self.console_log.names_rev += 1;
        }
    }

    /// The console: "Filter:" and its categories, "Filter Empty", Clear and
    /// the filter column's button; the log and that column; the command
    /// line.
    pub(crate) fn console_panel(&mut self, ui: &mut egui::Ui, r: Rect) {
        let q = qt::p();
        let font = qt::font(ui);
        let row_h = (font.size * 1.35 + 10.0).round();
        // The toolbar: on two rows where one is too narrow for it.
        let label_w = qt::text_width(ui, "Filter:", &qt::bold(ui)) + 4.0;
        let empty_w = qt::text_width(ui, "Filter Empty", &font) + 32.0;
        let button_w = 52.0f32.max(qt::text_width(ui, "Clear", &font) + 16.0);
        let rest_w = empty_w + 8.0 + 2.0 * button_w + 8.0;
        // (The pin comes first, at the left.)
        let lead = row_h + 8.0;
        let combo_room = r.width() - lead - label_w - 8.0;
        let two = combo_room - rest_w - 8.0 < 90.0;
        let combo_w = 200.0f32
            .min(if two {
                combo_room
            } else {
                combo_room - rest_w - 8.0
            })
            .max(40.0);
        let bar = Rect::from_min_size(
            r.min,
            vec2(r.width(), if two { row_h * 2.0 + 4.0 } else { row_h }),
        );
        ui.painter().text(
            pos2(bar.min.x + lead, bar.min.y + row_h * 0.5),
            Align2::LEFT_CENTER,
            "Filter:",
            qt::bold(ui),
            Color32::from_gray(0x88),
        );
        let mut labels: Vec<&str> = CATEGORY_COLORS.iter().map(|(c, _)| *c).collect();
        labels.sort_unstable();
        labels.insert(0, "All");
        // The entity filtered by is a choice of its own while it is chosen.
        let entity = self
            .ui
            .console
            .entity
            .as_ref()
            .map(|n| format!("Entity: {n}"));
        labels.extend(entity.as_deref());
        let mut current = match (&entity, &self.ui.console.filter) {
            (Some(_), _) => labels.len() - 1,
            (None, Some(f)) => labels.iter().position(|l| l == f).unwrap_or(0),
            (None, None) => 0,
        };
        let combo = Rect::from_min_size(
            pos2(bar.min.x + lead + label_w + 8.0, bar.min.y),
            vec2(combo_w, row_h),
        );
        if qt::combo(
            ui,
            combo,
            ui.scope_id().with("console-filter"),
            &mut current,
            &labels,
        ) {
            self.ui.console.filter = (current > 0).then(|| labels[current].to_string());
            self.ui.console.entity = None;
            self.ui.console.scroll_to_end = true;
        }
        let (mut x, y) = if two {
            (bar.min.x, bar.min.y + row_h + 4.0)
        } else {
            (combo.max.x + 8.0, bar.min.y)
        };
        let mut place = |w: f32| {
            let b = Rect::from_min_size(pos2(x, y), vec2(w, row_h));
            x += w + 8.0;
            b
        };
        let mut only = !self.ui.console.show_empty;
        if qt::check(
            ui,
            place(empty_w),
            ui.scope_id().with("console-empty"),
            &mut only,
            "Filter Empty",
        )
        .on_hover_text("Hide messages about 0 connections")
        .clicked()
        {
            self.ui.console.show_empty = !only;
            self.ui.console.scroll_to_end = true;
        }
        let n = self.ui.console.entries().len();
        if qt::button(
            ui,
            place(button_w),
            ui.scope_id().with("console-clear"),
            "Clear",
            false,
        )
        .on_hover_text(format!("{n} message{}", if n == 1 { "" } else { "s" }))
        .clicked()
        {
            self.ui.console.clear();
        }
        let burger = place(button_w);
        let pin = Rect::from_min_size(bar.min, vec2(row_h, row_h));
        #[cfg(test)]
        self.console_log.places.insert("pin", pin);
        #[cfg(test)]
        self.console_log.places.insert("filter", burger);
        let open = self.ui.console.hide_open;
        let resp = ui
            .interact(burger, ui.scope_id().with("console-hide"), Sense::click())
            .on_hover_text("Show / hide entity filters");
        ui.painter().rect_filled(
            burger,
            0.0,
            if open { FILTER_OPEN } else { FILTER_SHUT }[resp.hovered() as usize],
        );
        let rim = if open {
            Color32::WHITE
        } else {
            Color32::from_rgb(0x1B, 0x5E, 0x20)
        };
        ui.painter()
            .rect_stroke(burger, 0.0, Stroke::new(1.0, rim), egui::StrokeKind::Inside);
        for dy in [-5.0, 0.0, 5.0] {
            let c = burger.center() + vec2(0.0, dy);
            ui.painter().line_segment(
                [c - vec2(8.0, 0.0), c + vec2(8.0, 0.0)],
                Stroke::new(2.0, Color32::WHITE),
            );
        }
        if resp.clicked() {
            self.ui.console.hide_open = !open;
        }
        let pinned = self.ui.docks.console_pinned;
        let resp = ui
            .interact(pin, ui.scope_id().with("console-pin"), Sense::click())
            .on_hover_text(if pinned {
                "Pinned: the console stays in view in Play. Click to unpin."
            } else {
                "Not pinned. Click to keep the console in view in Play."
            });
        let p = ui.painter();
        p.rect_filled(
            pin,
            0.0,
            if pinned {
                q.accent
            } else if resp.hovered() {
                q.sub_button_hover
            } else {
                q.field
            },
        );
        paint_pin(
            p,
            pin.center(),
            pinned,
            if pinned { Color32::BLACK } else { q.text },
        );
        if resp.clicked() {
            self.ui.docks.console_pinned = !pinned;
            self.request_redraw();
        }
        // The command line, at the foot, after its "]".
        let foot = Rect::from_min_max(pos2(r.min.x, r.max.y - row_h), r.max);
        let prompt = FontId::new(14.0, FontFamily::Name("mono-bold".into()));
        ui.painter().text(
            pos2(foot.min.x + 1.0, foot.center().y),
            Align2::LEFT_CENTER,
            "]",
            prompt,
            rgb(ECHO_COLOR),
        );
        let input = Rect::from_min_max(pos2(foot.min.x + 14.0, foot.min.y), foot.max);
        #[cfg(test)]
        self.console_log.places.insert("line", input);
        // The log between, and the filter column at its right.
        let mut log = Rect::from_min_max(
            pos2(r.min.x, bar.max.y + 4.0),
            pos2(r.max.x, foot.min.y - 4.0),
        );
        if open && log.height() > 8.0 {
            let w = FILTER_PANEL_W.min(log.width() * 0.5).round();
            let column = Rect::from_min_max(pos2(log.max.x - w, log.min.y), log.max);
            log.max.x -= w + 4.0;
            self.console_hide_column(ui, column);
        }
        if log.height() > 8.0 {
            ui.painter().rect_filled(log, 0.0, LOG_FILL);
            ui.painter().rect_stroke(
                log,
                0.0,
                Stroke::new(1.0, LOG_BORDER),
                egui::StrokeKind::Inside,
            );
            self.console_log_view(ui, log);
        }
        let id = if self.playing() {
            play_console_id()
        } else {
            ui.scope_id().with("console-input")
        };
        if self.console_line(ui, input, id, INPUT_HINT, Some(q.field)) {
            ui.memory_mut(|m| m.request_focus(id));
        }
        if std::mem::take(&mut self.console_focus) {
            ui.memory_mut(|m| m.request_focus(id));
        }
    }

    /// Play's pinned panel, under the game: the dock's Properties and Console
    /// tabs, to choose between while the pointer is free (the game is
    /// paused, or the console asked for). Properties only shows: what Play
    /// has now of the object selected. The console has the keyboard once it
    /// is asked for (its key, or a click in its line) and keeps it from one
    /// line to the next; Esc, the key again or a click in the game give it
    /// back.
    pub(crate) fn pinned_console(&mut self, ui: &mut egui::Ui, r: Rect) {
        let q = qt::p();
        ui.painter().rect_filled(r, 0.0, q.window);
        let title = Rect::from_min_size(r.min, vec2(r.width(), 24.0));
        ui.painter().rect_filled(title, 0.0, q.card);
        let paused = self.pause.is_some();
        let hint = match (self.ui.console_overlay, paused) {
            (true, true) => "Esc goes back to the menu",
            (true, false) => "Esc goes back to the game",
            (false, true) => "Click a tab, or in the console",
            _ => "Esc pauses · the console key types here",
        };
        ui.painter().text(
            title.right_center() - vec2(8.0, 0.0),
            Align2::RIGHT_CENTER,
            hint,
            qt::font(ui),
            q.dim,
        );
        let body = Rect::from_min_max(pos2(r.min.x, title.max.y), r.max).shrink(6.0);
        ui.scope_builder(egui::UiBuilder::new().max_rect(body), |ui| {
            ui.set_clip_rect(body);
            let mut tab = usize::from(self.ui.console_tab);
            let was = tab;
            let w = qt::vertical_tab_bar_in(
                ui,
                body.min,
                ui.scope_id().with("play-tabs"),
                &["Properties", "Console"],
                &mut tab,
                body.height(),
            );
            if tab != was {
                self.ui.console_tab = tab == 1;
                self.ui.console.scroll_to_end = true;
                self.request_redraw();
            }
            let page = Rect::from_min_max(pos2(body.min.x + w + 6.0, body.min.y), body.max);
            if self.ui.console_tab {
                return self.console_panel(ui, page);
            }
            // (A tick may have the world: the page reads it.)
            self.sim_home();
            ui.scope_builder(
                egui::UiBuilder::new().max_rect(page.shrink2(vec2(4.0, 0.0))),
                |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("play-props")
                        .auto_shrink(false)
                        .show(ui, |ui| self.property_page(ui));
                },
            );
        });
        if !self.ui.console_overlay && ui.memory(|m| m.has_focus(play_console_id())) {
            self.ui.console_overlay = true;
            self.keys.clear();
        }
    }

    /// Whether Play's console is the pinned one, not the line over the view.
    pub(crate) fn console_held(&self) -> bool {
        self.ui.docks.console_pinned && !self.kiosk.on
    }

    /// "Hide:": the boxes that hide some lines from the log.
    fn console_hide_column(&mut self, ui: &mut egui::Ui, r: Rect) {
        ui.painter()
            .rect_filled(r, 0.0, Color32::from_rgb(0x25, 0x25, 0x25));
        ui.painter().rect_stroke(
            r,
            0.0,
            Stroke::new(1.0, LOG_BORDER),
            egui::StrokeKind::Inside,
        );
        let id = ui.scope_id().with("console-hide-column");
        let before = self.ui.console.hide;
        ui.scope_builder(egui::UiBuilder::new().max_rect(r.shrink(6.0)), |ui| {
            egui::ScrollArea::vertical()
                .id_salt("console-hide-scroll")
                .auto_shrink(false)
                .show(ui, |ui| {
                    let (row, _) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 18.0), Sense::hover());
                    ui.painter().text(
                        row.left_center(),
                        Align2::LEFT_CENTER,
                        "Hide:",
                        qt::bold(ui),
                        Color32::from_gray(0x88),
                    );
                    ui.painter().hline(
                        row.x_range(),
                        row.max.y + 1.0,
                        Stroke::new(1.0, Color32::from_gray(0x44)),
                    );
                    for (words, tip, on) in self.ui.console.hide.boxes() {
                        let (row, _) = ui
                            .allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
                        #[cfg(test)]
                        self.console_log.places.insert(words, row);
                        qt::check(ui, row, id.with(words), on, words).on_hover_text(tip);
                    }
                });
        });
        if self.ui.console.hide != before {
            self.ui.console.scroll_to_end = true;
        }
    }

    /// The log itself: the shown messages in a column, newest at the foot.
    fn console_log_view(&mut self, ui: &mut egui::Ui, log: Rect) {
        self.refresh_console_names();
        let now = std::time::Instant::now();
        let px = FONT_PT * 96.0 / 72.0;
        let wrap = (log.width() - 22.0).max(40.0);
        let cache = &mut self.console_log;
        let console = &mut self.ui.console;
        cache.dock.lay_out(
            ui,
            console.shown_with_ids(),
            wrap,
            px,
            (&cache.names.names, cache.names_rev),
            &self.dice.rows,
        );
        cache.dock.trim(console);
        let (fallen, pen, root) = (self.play_hud.now(), &mut self.dice.pen, &self.root);
        let dice = &self.dice.rows;
        // Bring the cards' fades to now, and wake for the next of them.
        if let Some(wait) = console.fades.step(now) {
            ui.ctx().request_repaint_after(wait);
        }
        // Each shown block and its top; the first typed command has no
        // blank line above it.
        let mut rows: Vec<(u64, f32)> = Vec::new();
        let mut y = 0.0;
        let mut lead = 0.0;
        for (id, _) in console.shown_with_ids() {
            let b = &cache.dock.by_id[&id];
            if rows.is_empty() && b.look == Look::Echo {
                lead = b.inset.y;
            }
            rows.push((id, y - lead));
            y += b.size.y;
        }
        let total = y - lead;
        let stick = std::mem::take(&mut console.scroll_to_end);
        let mut clicked: Option<Click> = None;
        let mut pointed: Option<u64> = None;
        cache.cards.clear();
        #[cfg(test)]
        cache.links.clear();
        let out = ui
            .scope_builder(egui::UiBuilder::new().max_rect(log.shrink(4.0)), |ui| {
                // Kept at the end while it is there; a new message brings
                // it back (`_scroll_to_latest`).
                let mut area = egui::ScrollArea::vertical()
                    .id_salt("console-log")
                    .auto_shrink(false)
                    .stick_to_bottom(true);
                if stick {
                    area = area.vertical_scroll_offset(1.0e7); // egui clamps it (f32::MAX overflows to NaN)
                }
                area.show_viewport(ui, |ui, view| {
                    ui.set_min_size(vec2(ui.available_width(), total));
                    let origin = ui.min_rect().min;
                    // A selection reaches over blocks out of sight: every
                    // block takes part while there is one, so that Copy has
                    // all of it.
                    let selecting = ui
                        .ctx()
                        .plugin::<LabelSelectionState>()
                        .lock()
                        .has_selection();
                    for (id, top) in &rows {
                        let b = &cache.dock.by_id[id];
                        if !selecting && (top + b.size.y < view.min.y || *top > view.max.y) {
                            continue;
                        }
                        let at = origin + vec2(0.0, *top);
                        let amounts = match b.look {
                            Look::Toast { serial, .. } => console.fades.amounts(serial),
                            _ => (0.0, 0.0),
                        };
                        let (ink, close_ink) = paint_frame(ui.painter(), b, at, amounts);
                        if let Some(t) = dice.get(id) {
                            paint_box(pen, ui.painter(), root, t, b.box_at(at), fallen);
                            if !t.rests(fallen) {
                                ui.ctx().request_repaint();
                            }
                            // What they came to is not said before they land.
                            if !t.landed(fallen) {
                                continue;
                            }
                        }
                        let words = Rect::from_min_size(at + b.inset, b.galley.size());
                        #[cfg(test)]
                        cache.links.extend(
                            b.links
                                .iter()
                                .map(|(r, l)| (r.translate(words.min.to_vec2()), l.clone())),
                        );
                        let resp = ui.interact(
                            words,
                            ui.scope_id().with(("console-block", id)),
                            Sense::click_and_drag(),
                        );
                        LabelSelectionState::label_text_selection(
                            ui,
                            &resp,
                            words.min,
                            b.galley.clone(),
                            ink,
                            Stroke::NONE,
                        );
                        if let Some(p) = resp.hover_pos() {
                            if let Some((_, l)) = b
                                .links
                                .iter()
                                .find(|(r, _)| r.contains(p - words.min.to_vec2()))
                            {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                if resp.clicked() {
                                    clicked = Some(Click::Link(l.clone()));
                                }
                                resp.on_hover_text(match l {
                                    Link::Entity(n) => format!("Click to filter by {n}"),
                                    Link::Url(u)
                                        if u.to_lowercase()
                                            .starts_with("https://github.com/vicioussquid/fio") =>
                                    {
                                        "Open Fio on GitHub".into()
                                    }
                                    Link::Url(_) => "Open this link in your browser".into(),
                                    Link::File(_) => "Open this file".into(),
                                    Link::Folder(_) => "Show this file in its folder".into(),
                                });
                            }
                        }
                        let Look::Toast { serial, .. } = b.look else {
                            continue;
                        };
                        let card = Rect::from_min_size(at, b.size).shrink2(vec2(0.0, CARD_GAP));
                        if ui.rect_contains_pointer(card) {
                            pointed = Some(serial);
                        }
                        let (copy, close) = toast_buttons(b, at);
                        if let Some(r) = copy {
                            paint_copy(ui.painter(), r, amounts.0);
                            let resp = ui.interact(
                                r,
                                ui.scope_id().with(("toast-copy", serial)),
                                Sense::click(),
                            );
                            if resp
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                            {
                                clicked = Some(Click::Copy(serial));
                            }
                        }
                        // The close button shows only on the card pointed at.
                        let m = close.center();
                        for d in [vec2(3.5, 3.5), vec2(3.5, -3.5)] {
                            ui.painter()
                                .line_segment([m - d, m + d], Stroke::new(1.4, close_ink));
                        }
                        let resp = ui.interact(
                            close,
                            ui.scope_id().with(("toast-close", serial)),
                            Sense::click(),
                        );
                        if resp
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            clicked = Some(Click::Close(serial));
                        }
                        cache.cards.push((serial, card, close, copy));
                    }
                })
            })
            .inner;
        console.fades.highlight(pointed, now);
        if console.fades.step(now) == Some(std::time::Duration::ZERO) {
            ui.ctx().request_repaint();
        }
        // The offset is clamped by the last frame's size: until the end is
        // reached, ask again.
        let end = (out.content_size.y - out.inner_rect.height()).max(0.0);
        if stick && out.state.clamped_offset().y + 1.0 < end {
            console.scroll_to_end = true;
            ui.ctx().request_repaint();
        }
        match clicked {
            Some(Click::Link(Link::Entity(name))) => console.click_entity(&name),
            Some(Click::Link(Link::Url(url))) => ui.ctx().open_url(egui::OpenUrl::new_tab(url)),
            Some(Click::Link(Link::File(path))) => fio_app::platform::open_file(&path),
            Some(Click::Link(Link::Folder(path))) => fio_app::platform::show_in_folder(&path),
            Some(Click::Copy(serial)) => {
                if let Some(words) = console.toast_text(serial) {
                    ui.ctx().copy_text(words.to_string());
                }
            }
            Some(Click::Close(serial)) => {
                console.remove_toast(serial);
            }
            None => {}
        }
    }

    /// A command line: Up/Down walk the history, Enter runs the line. True
    /// when a line ran (the field keeps the keyboard).
    fn console_line(
        &mut self,
        ui: &mut egui::Ui,
        r: Rect,
        id: egui::Id,
        hint: &str,
        fill: Option<Color32>,
    ) -> bool {
        let focused = ui.memory(|m| m.has_focus(id));
        if focused {
            let (up, down) = ui.input_mut(|i| {
                (
                    i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp),
                    i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown),
                )
            });
            let c = &mut self.ui.console;
            let step = if up {
                c.history_up().map(str::to_string)
            } else if down {
                c.history_down().map(str::to_string)
            } else {
                None
            };
            if let Some(line) = step {
                c.input = line;
                // The cursor to the line's end.
                if let Some(mut st) = egui::TextEdit::load_state(ui.ctx(), id) {
                    let end = egui::text::CCursor::new(c.input.chars().count());
                    st.cursor
                        .set_char_range(Some(egui::text::CCursorRange::one(end)));
                    st.store(ui.ctx(), id);
                }
            } else if down {
                c.input.clear();
            }
        }
        let px = FONT_PT * 96.0 / 72.0 + 1.0;
        let edit = egui::TextEdit::singleline(&mut self.ui.console.input)
            .id(id)
            .font(mono(px))
            .hint_text(hint)
            .text_color(rgb(ECHO_COLOR))
            .margin(vec2(10.0, 6.0))
            .desired_width(r.width());
        // The overlay's line has no frame of its own (`border: none`).
        let edit = match fill {
            Some(c) => edit.background_color(c),
            None => edit.frame(egui::Frame::NONE.inner_margin(egui::Margin::symmetric(10, 6))),
        };
        let resp = ui.put(r, edit);
        if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            let line = std::mem::take(&mut self.ui.console.input);
            self.console_submit(&line);
            self.ui.console.reset_history_position();
            return true;
        }
        false
    }

    /// Play's console: a command line over the bottom of the 3D view
    /// (`_open_console_overlay`); Enter runs the line and closes it, Esc
    /// closes it.
    pub(crate) fn console_overlay(&mut self, ui: &mut egui::Ui, view: Rect) {
        // (A screenshot is of what is under it.)
        if !self.ui.console_overlay || self.console_held() || self.shots.taking {
            return;
        }
        let r = Rect::from_min_max(pos2(view.min.x, view.max.y - OVERLAY_H), view.max);
        let id = play_console_id();
        // `rgba(10, 10, 10, 220)`, a 2 px orange line along the top.
        let fill = Color32::from_rgba_unmultiplied(10, 10, 10, 220);
        ui.painter().rect_filled(r, 0.0, fill);
        // Play fills the window, so the replies show above the line while
        // it is open: the latest few, newest at the foot.
        let px = FONT_PT * 96.0 / 72.0;
        let cache = &mut self.console_log;
        let console = &self.ui.console;
        let skip = console.entries().len().saturating_sub(OVERLAY_LINES);
        let latest = || console.ids().zip(console.entries()).skip(skip);
        cache.overlay.lay_out(
            ui,
            latest(),
            r.width() - 20.0,
            px,
            (&cache.names.names, cache.names_rev),
            &self.dice.rows,
        );
        cache.overlay.trim(console);
        let fallen = self.play_hud.now();
        let height: f32 = latest()
            .map(|(id, _)| cache.overlay.by_id[&id].size.y)
            .sum();
        if height > 0.0 {
            // At most a dozen lines tall (`help` is longer): its foot shows.
            let dice = latest()
                .map(|(id, _)| cache.overlay.by_id[&id].dice.y)
                .fold(0.0, f32::max);
            let shown = height.min(12.0 * px * 1.3 + dice);
            let back = Rect::from_min_max(
                pos2(r.min.x, r.min.y - shown - 12.0),
                pos2(r.max.x, r.min.y),
            );
            ui.painter()
                .rect_filled(back, 0.0, Color32::from_rgba_unmultiplied(10, 10, 10, 200));
            let painter = ui.painter().with_clip_rect(back.shrink2(vec2(0.0, 6.0)));
            let mut at = pos2(r.min.x + 10.0, r.min.y - 6.0 - height);
            for (id, _) in latest() {
                // Every card in full: they are only here while they are read.
                let b = &cache.overlay.by_id[&id];
                let (ink, _) = paint_frame(&painter, b, at, (0.0, 0.0));
                let falls = self.dice.rows.get(&id);
                if let Some(t) = falls {
                    paint_box(
                        &mut self.dice.pen,
                        &painter,
                        &self.root,
                        t,
                        b.box_at(at),
                        fallen,
                    );
                    if !t.rests(fallen) {
                        ui.ctx().request_repaint();
                    }
                }
                if falls.is_none_or(|t| t.landed(fallen)) {
                    painter.galley(at + b.inset, b.galley.clone(), ink);
                }
                for (n, (r, l)) in b.links.iter().enumerate() {
                    let (Link::File(path) | Link::Folder(path)) = l else {
                        continue;
                    };
                    let r = r.translate((at + b.inset).to_vec2()).intersect(back);
                    if !r.is_positive() {
                        continue;
                    }
                    let resp =
                        ui.interact(r, ui.scope_id().with(("over-link", id, n)), Sense::click());
                    if resp
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        match l {
                            Link::File(_) => fio_app::platform::open_file(path),
                            _ => fio_app::platform::show_in_folder(path),
                        }
                    }
                }
                at.y += b.size.y;
            }
        }
        let ran = self.console_line(
            ui,
            r.shrink2(vec2(0.0, 2.0)).translate(vec2(0.0, 1.0)),
            id,
            OVERLAY_HINT,
            None,
        );
        ui.painter().line_segment(
            [r.left_top(), r.right_top()],
            Stroke::new(2.0, rgb(ECHO_COLOR)),
        );
        if std::mem::take(&mut self.console_focus) || !ran && !ui.memory(|m| m.has_focus(id)) {
            ui.memory_mut(|m| m.request_focus(id));
        }
        // (It stays for dice that fall in it, and to say where a screenshot
        // is.)
        if ran && !self.shots.asked && !self.dice.falls_in_console(fallen) {
            self.close_console_overlay();
        }
    }

    /// The key below Escape: in Play the overlay opens or closes; editing,
    /// the Properties dock shows the console, or the properties again.
    pub(crate) fn toggle_console(&mut self) {
        if self.playing() {
            if self.ui.console_overlay {
                self.close_console_overlay();
            } else {
                self.open_console_overlay();
            }
            return;
        }
        use fio_app::docks::DockId;
        let shown = self
            .ui
            .docks
            .get(DockId::Properties)
            .is_some_and(|d| d.visible);
        self.ui.docks.set_visible(DockId::Properties, true);
        let nav = self.ui.nav.tab || self.ui.curves.tab;
        self.nav_put_by(true);
        if shown && self.ui.console_tab && !nav {
            self.ui.console_tab = false;
        } else {
            self.ui.console_tab = true;
            self.ui.console.scroll_to_end = true;
            self.console_focus = true;
        }
    }

    pub(crate) fn open_console_overlay(&mut self) {
        self.ui.console_overlay = true;
        self.ui.console_tab |= self.console_held();
        self.ui.console.input.clear();
        self.ui.console.reset_history_position();
        self.console_focus = true;
        self.keys.clear();
        self.grab(false);
        self.want_grab = false;
    }

    pub(crate) fn close_console_overlay(&mut self) {
        self.ui.console_overlay = false;
        self.egui_ctx
            .memory_mut(|m| m.surrender_focus(play_console_id()));
        if self.playing() && self.pause.is_none() {
            // Closing the console after a successful pick ends it: what was
            // typed happens and Play resumes. Closing it before a click leaves the picker
            // armed and the cursor free for the viewport.
            if self
                .console_pick
                .as_ref()
                .is_some_and(|p| p.selected.is_some())
            {
                self.end_pick();
            }
            if self.console_pick.is_some() {
                self.want_grab = false;
                self.grab(false);
            } else {
                self.want_grab = true;
            }
        }
    }
}

/// The key below Escape, whatever the layout prints on it (`console_key.py`):
/// the grave position (Backquote; on a Mac's ISO keyboard, the Section key,
/// which reports IntlBackslash), or a key that types ` ~ § ±.
pub(crate) fn is_console_key(event: &winit::event::KeyEvent) -> bool {
    use winit::keyboard::{KeyCode, PhysicalKey};
    match event.physical_key {
        PhysicalKey::Code(KeyCode::Backquote) => return true,
        PhysicalKey::Code(KeyCode::IntlBackslash) if cfg!(target_os = "macos") => return true,
        _ => {}
    }
    matches!(event.text.as_deref(), Some("`" | "~" | "§" | "±"))
}
