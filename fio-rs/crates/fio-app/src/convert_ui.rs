//! Save As, once a game's `.map` is picked as the type: what the file will
//! hold, where it goes, Save (`quake_map.rs` writes the text). Never where
//! to: only the type is asked.

use std::path::PathBuf;

use egui::text::{LayoutJob, TextFormat, TextWrapping};
use egui::{pos2, vec2, Align2, Color32, FontId, Id, Key, Modifiers, Rect, Sense, Stroke};
use fio_app::console::ToastLevel;
use fio_app::quake_map::{self, Counts, Game, Summary};
use fio_app::{mapview, user_paths};

use crate::qt::{self, ShowDialog};
use crate::ui::Dialog;
use crate::App;

const WIDTH: f32 = 560.0;
const PAD: f32 = 14.0;
const KEPT: Color32 = Color32::from_rgb(0x4c, 0xaf, 0x50);
const LEFT_OUT: Color32 = Color32::from_rgb(0xf4, 0x43, 0x36);

/// The window: worked out when it opens and when the type changes, for the
/// counts walk the whole map.
pub(crate) struct Convert {
    pub(crate) game: Game,
    summary: Summary,
    pub(crate) path: PathBuf,
    /// The file is there already.
    pub(crate) replaces: bool,
}

pub(crate) fn sid(what: &str) -> Id {
    Id::unique(("convert-map", what))
}

/// How many of a kind are written and left out, each with its name.
fn kinds(s: &Summary) -> [(&'static str, usize, usize); 5] {
    let of = |f: fn(&Counts) -> usize| (f(&s.written), f(&s.left_out));
    let row = |name, (w, l): (usize, usize)| (name, w, l);
    [
        row("Brushes", of(|c| c.brushes)),
        row("Curves", of(|c| c.curves)),
        row("Point lights", of(|c| c.lights)),
        row("PlayerStart", of(|c| c.player_starts)),
        row("Light volumes", of(|c| c.light_volumes)),
    ]
}

/// The list: whether the kind is written, its name, how many.
pub(crate) fn rows(s: &Summary) -> Vec<(bool, &'static str, String)> {
    let mut out = Vec::new();
    for (name, written, left) in kinds(s) {
        let brushes = name == "Brushes";
        if written + left == 0 && !brushes {
            continue;
        }
        let mut how = Vec::new();
        if written > 0 || left == 0 {
            how.push(match name {
                "Brushes" => format!("{written} kept"),
                "Curves" => format!("{written} as patches"),
                _ => written.to_string(),
            });
        }
        if left > 0 {
            how.push(format!("{left} left out"));
        }
        out.push((written > 0 || left == 0, name, how.join(", ")));
    }
    let others = if s.others > 0 {
        format!("{} left out", s.others)
    } else {
        "left out".into()
    };
    out.push((false, "Everything else", others));
    out
}

/// What was written, in words (and what was not).
fn told(s: &Summary) -> String {
    let count = |n: usize, name: &str| match (name, n) {
        ("PlayerStart", 1) => "1 PlayerStart".to_string(),
        ("PlayerStart", _) => format!("{n} PlayerStarts"),
        ("Brushes", 1) => "1 brush".into(),
        (_, 1) => format!("1 {}", name.to_lowercase().trim_end_matches('s')),
        _ => format!("{n} {}", name.to_lowercase()),
    };
    let all = kinds(s);
    let written: Vec<String> = all
        .iter()
        .filter(|(name, n, _)| *n > 0 || *name == "Brushes")
        .map(|(name, n, _)| count(*n, name))
        .collect();
    let mut left: Vec<String> = all
        .iter()
        .filter(|(.., n)| *n > 0)
        .map(|(name, _, n)| count(*n, name))
        .collect();
    if s.others > 0 {
        left.push(format!("{} of everything else", s.others));
    }
    let mut out = written.join(", ");
    if !left.is_empty() {
        out += &format!("; left out: {}", left.join(", "));
    }
    out
}

impl App {
    /// The map as made, never the game in progress.
    fn map_to_convert(&mut self) {
        self.sim_home();
        if self.playing() {
            self.toggle_play();
        }
    }

    /// A game was picked as the type: this window in the file dialog's place.
    pub(crate) fn ask_convert(&mut self, game: Game) {
        self.map_to_convert();
        let map = self.ed.path.as_deref();
        let path =
            user_paths::map_dialog_dir(&self.root, map, true).join(quake_map::file_name(map, game));
        let (summary, replaces) = (quake_map::summary(&self.ed.world, game), path.exists());
        self.ui.dialog = Dialog::Convert(Box::new(Convert {
            game,
            summary,
            path,
            replaces,
        }));
    }

    pub(crate) fn convert_window(&mut self, ctx: &egui::Context) {
        let Dialog::Convert(c) = &self.ui.dialog else {
            return;
        };
        let mut kind = 1 + Game::ALL.iter().position(|g| *g == c.game).unwrap_or(0);
        let (mut save, mut cancel, mut changed) = (false, false, false);
        // Asked first: a list open takes Escape for itself.
        let popup = egui::Popup::is_any_open(ctx);
        let q = qt::p();
        let frame = egui::Frame::NONE
            .fill(q.window)
            .stroke(Stroke::new(1.0, q.popup_border));
        egui::Modal::new(sid("window"))
            .frame(frame)
            .show_dialog(ctx, |ui| {
                ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                let (f, bold) = (qt::font(ui), qt::bold(ui));
                let line = f.size + 8.0;
                let row = |ui: &mut egui::Ui, h: f32| {
                    let (r, _) = ui.allocate_exact_size(vec2(WIDTH, h), Sense::hover());
                    r.shrink2(vec2(PAD, 0.0))
                };

                let head = row(ui, line + 14.0);
                ui.painter()
                    .rect_filled(head.expand2(vec2(PAD, 0.0)), 0.0, q.card);
                ui.painter().text(
                    head.left_center(),
                    Align2::LEFT_CENTER,
                    "Save As",
                    bold.clone(),
                    q.text,
                );
                let shut = Rect::from_center_size(
                    pos2(head.max.x - 6.0, head.center().y),
                    vec2(24.0, 24.0),
                );
                let r = ui.interact(shut, sid("close"), Sense::click());
                cross(
                    ui,
                    shut.center(),
                    if r.hovered() { Color32::WHITE } else { q.dim },
                );
                cancel = r.clicked();

                row(ui, 12.0);
                let r = row(ui, line + 6.0);
                ui.painter().text(
                    r.left_center(),
                    Align2::LEFT_CENTER,
                    "Type",
                    f.clone(),
                    q.text,
                );
                let mut labels = vec!["Fio map"];
                labels.extend(Game::ALL.map(Game::label));
                changed = qt::combo(
                    ui,
                    r.with_min_x(r.min.x + 64.0),
                    sid("type"),
                    &mut kind,
                    &labels,
                );

                row(ui, 12.0);
                let r = row(ui, line);
                ui.painter().text(
                    r.left_center(),
                    Align2::LEFT_CENTER,
                    "What goes in the file",
                    f.clone(),
                    q.dim,
                );
                row(ui, 4.0);
                let list = rows(&c.summary);
                let card = row(ui, line * list.len() as f32 + 8.0);
                ui.painter().rect_filled(card, 0.0, q.field);
                // The counts in one column, as wide as the widest.
                let widest = list
                    .iter()
                    .map(|(.., how)| qt::text_width(ui, how, &f))
                    .fold(0.0, f32::max);
                for (i, (kept, name, how)) in list.iter().enumerate() {
                    let y = card.min.y + 4.0 + line * (i as f32 + 0.5);
                    let mark = pos2(card.min.x + 15.0, y);
                    if *kept {
                        let pts =
                            [vec2(-4.5, 0.0), vec2(-1.5, 3.5), vec2(4.5, -4.0)].map(|d| mark + d);
                        ui.painter().line(pts.to_vec(), Stroke::new(1.8, KEPT));
                    } else {
                        cross(ui, mark, LEFT_OUT);
                    }
                    ui.painter().text(
                        pos2(card.min.x + 36.0, y),
                        Align2::LEFT_CENTER,
                        name,
                        f.clone(),
                        q.text,
                    );
                    ui.painter().text(
                        pos2(card.max.x - 12.0 - widest, y),
                        Align2::LEFT_CENTER,
                        how,
                        f.clone(),
                        q.dim,
                    );
                }

                row(ui, 14.0);
                let r = row(ui, line);
                ui.painter().text(
                    r.left_center(),
                    Align2::LEFT_CENTER,
                    "Saves to",
                    f.clone(),
                    q.dim,
                );
                let galley = ui.painter().layout_job(saves_to(c, &f, &bold));
                let r = row(ui, galley.size().y + 4.0);
                ui.painter().galley(r.min, galley, q.text);
                ui.interact(r, sid("path"), Sense::hover())
                    .on_hover_text(c.path.to_string_lossy());
                if c.replaces {
                    let r = row(ui, line);
                    let text = "This file is there already: it will be replaced.";
                    ui.painter().text(
                        r.left_center(),
                        Align2::LEFT_CENTER,
                        text,
                        f.clone(),
                        q.accent_hover,
                    );
                }
                let r = row(ui, line);
                let text = "Your Fio map stays open and is not changed.";
                ui.painter().text(
                    r.left_center(),
                    Align2::LEFT_CENTER,
                    text,
                    f.clone(),
                    q.note,
                );

                row(ui, 12.0);
                let r = row(ui, 1.0).expand2(vec2(PAD, 0.0));
                ui.painter().rect_filled(r, 0.0, q.popup_border);
                row(ui, 11.0);
                let r = row(ui, line + 8.0);
                let button = Rect::from_min_max(pos2(r.max.x - 80.0, r.min.y), r.max);
                save = qt::button(ui, button, sid("save"), "Save", true).clicked();
                let button = button.translate(vec2(-88.0, 0.0));
                cancel |= qt::button(ui, button, sid("cancel"), "Cancel", false).clicked();
                row(ui, 11.0);
            });
        if !popup {
            ctx.input_mut(|i| {
                cancel |= i.consume_key(Modifiers::NONE, Key::Escape);
                save |= i.consume_key(Modifiers::NONE, Key::Enter);
            });
        }
        if cancel {
            self.ui.dialog = Dialog::None;
        } else if changed {
            match kind {
                0 => self.save_as(None),
                k => self.ask_convert(Game::ALL[k - 1]),
            }
        } else if save {
            self.save_converted();
        }
    }

    /// Save: a file beside the map. The map, its path and whether it is
    /// saved stay as they are, and it is not among the recent ones.
    fn save_converted(&mut self) {
        let Dialog::Convert(c) = std::mem::replace(&mut self.ui.dialog, Dialog::None) else {
            return;
        };
        self.map_to_convert();
        let mut textures = self.scene.textures.as_mut();
        let mut size_of = |name: &str| match &mut textures {
            Some(t) => t.resolve(name).1,
            None => mapview::UNLOADED_SIZE,
        };
        let (text, summary) = quake_map::convert(&self.ed.world, c.game, &mut size_of);
        let folder = c.path.parent().map_or(Ok(()), std::fs::create_dir_all);
        let at = c.path.display();
        match folder.and_then(|()| fio_format::fileio::write_text_atomic(&c.path, &text)) {
            Ok(()) => {
                let text = format!("Saved {at} for {}: {}", c.game.label(), told(&summary));
                self.say(ToastLevel::Success, text);
            }
            Err(e) => self.say(ToastLevel::Error, format!("Could not save {at}: {e}")),
        }
    }
}

fn cross(ui: &egui::Ui, c: egui::Pos2, colour: Color32) {
    for d in [vec2(4.0, 4.0), vec2(4.0, -4.0)] {
        ui.painter()
            .line_segment([c - d, c + d], Stroke::new(1.6, colour));
    }
}

/// `maps/<name><ending>.map`, the ending in the accent colour.
fn saves_to(c: &Convert, f: &FontId, bold: &FontId) -> LayoutJob {
    let part = |p: Option<&std::ffi::OsStr>| p.unwrap_or_default().to_string_lossy().into_owned();
    let (name, folder) = (
        part(c.path.file_stem()),
        part(c.path.parent().and_then(|p| p.file_name())),
    );
    let ending = c.game.ending();
    let q = qt::p();
    let mut job = LayoutJob {
        // A long name goes on the next line, wherever it has to break.
        wrap: TextWrapping {
            max_width: WIDTH - PAD * 2.0,
            break_anywhere: true,
            ..Default::default()
        },
        ..Default::default()
    };
    let start = format!("{folder}/{}", name.strip_suffix(ending).unwrap_or(&name));
    job.append(&start, 0.0, TextFormat::simple(f.clone(), q.text));
    job.append(
        ending,
        0.0,
        TextFormat::simple(bold.clone(), q.accent_hover),
    );
    job.append(".map", 0.0, TextFormat::simple(f.clone(), q.text));
    job
}
