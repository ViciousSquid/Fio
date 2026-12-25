//! Achievements (Rust only): what a Goal gives as it is reached is shown as
//! a card at the top of the Play view, and kept in `achievements.json`
//! beside `settings.ini`, so that each is given once in its game, or in its
//! map if that is of no game.
//!
//! The names come from maps, which may be anybody's: the engine cuts them
//! ([`fio_sim::goals::Achievement`]), and no more than [`IN_ALL`] are kept.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};

use egui::text::LayoutJob;
use egui::{pos2, vec2, Align2, Color32, Painter, Rect, Stroke};
use fio_json::{Map, Value};
use fio_sim::goals::Achievement;

use crate::hud_text::{Face, Font};
use crate::view_messages::opacity;
use crate::App;

/// How many are kept, of one game and of all.
const IN_GAME: usize = 200;
const IN_ALL: usize = 2000;
/// The largest file that is read.
const FILE_MOST: u64 = 4 << 20;

/// One the player has.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Kept {
    game: String,
    name: String,
    text: String,
}

/// Those the player has; read from the file as they are first asked for.
#[derive(Default)]
pub(crate) struct Achievements {
    kept: Option<Vec<Kept>>,
}

fn file(settings: &Path) -> PathBuf {
    settings.with_file_name("achievements.json")
}

/// None: there is a file, and it cannot be read.
fn read(path: &Path) -> Option<Vec<Kept>> {
    match std::fs::metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some(Vec::new()),
        Ok(m) if m.is_file() && m.len() <= FILE_MOST => {}
        _ => return None,
    }
    let doc = fio_json::parse_bytes(&std::fs::read(path).ok()?).ok()?;
    let word = |v: &Value, key: &str| {
        v.get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    let list = doc.get("achievements")?.as_array()?;
    let kept = list.iter().map(|v| Kept {
        game: word(v, "game"),
        name: word(v, "name"),
        text: word(v, "text"),
    });
    Some(kept.filter(|k| !k.name.is_empty()).take(IN_ALL).collect())
}

fn write(path: &Path, kept: &[Kept]) -> std::io::Result<()> {
    let list = kept.iter().map(|k| {
        let mut m = Map::new();
        for (key, v) in [("game", &k.game), ("name", &k.name), ("text", &k.text)] {
            m.insert(key, Value::Str(v.clone()));
        }
        Value::Object(m)
    });
    let mut doc = Map::new();
    doc.insert("achievements", Value::Array(list.collect()));
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, fio_json::dumps_compact(&Value::Object(doc)))?;
    std::fs::rename(&tmp, path)
}

/// The cards waiting to be shown, the first on the screen since `since`.
#[derive(Default)]
pub(crate) struct Cards {
    waiting: VecDeque<Achievement>,
    since: Option<f64>,
}

impl Cards {
    pub(crate) fn show(&mut self, a: Achievement) {
        self.waiting.push_back(a);
    }

    pub(crate) fn busy(&self) -> bool {
        !self.waiting.is_empty()
    }

    /// The first card, at the top of the view: a word above, its name, its
    /// text; the next follows as it has gone.
    pub(crate) fn draw(&mut self, painter: &Painter, rect: Rect, now: f64) {
        if self
            .since
            .is_some_and(|t| now - t >= crate::view_messages::SHOWN)
        {
            self.waiting.pop_front();
            self.since = None;
        }
        let Some(a) = self.waiting.front() else {
            return;
        };
        let elapsed = now - *self.since.get_or_insert(now);
        let mut p = painter.clone();
        p.multiply_opacity(opacity(elapsed, 0.6) as f32);
        let most = (rect.width() - 48.0).clamp(80.0, 520.0);
        let line = |text: &str, face, pt, colour| {
            painter.layout(
                text.to_string(),
                Font::pt(face, pt).id(),
                colour,
                most - 48.0,
            )
        };
        let mut lines = vec![
            line(
                "ACHIEVEMENT",
                Face::UiBold,
                9.0,
                Color32::from_rgb(230, 190, 90),
            ),
            line(&a.name, Face::UiBold, 17.0, Color32::WHITE),
        ];
        let gap = 6.0;
        let top = rect.top() + (rect.height() * 0.06).floor();
        if !a.text.is_empty() {
            let (font, grey) = (Font::pt(Face::Ui, 11.0).id(), Color32::from_gray(205));
            let mut job = LayoutJob::simple(a.text.clone(), font, grey, most - 48.0);
            let mut text = painter.layout_job(job.clone());
            // (In a small view, as many of its rows as there is room for.)
            let taken: f32 = lines.iter().map(|g| g.size().y + gap).sum::<f32>() + 28.0;
            let room = rect.bottom() - 4.0 - top - taken;
            if text.size().y > room {
                let row = text.size().y / text.rows.len().max(1) as f32;
                job.wrap.max_rows = (room / row).floor().max(0.0) as usize;
                text = painter.layout_job(job);
            }
            if text.size().y <= room {
                lines.push(text);
            }
        }
        let wide = lines.iter().map(|g| g.size().x).fold(200.0, f32::max) + 48.0;
        let high = lines.iter().map(|g| g.size().y + gap).sum::<f32>() - gap + 28.0;
        let at = pos2(rect.center().x, top);
        let card = Align2::CENTER_TOP.anchor_size(at, vec2(wide, high));
        p.rect(
            card,
            6.0,
            Color32::from_rgba_unmultiplied(18, 18, 22, 225),
            Stroke::new(1.5, Color32::from_rgb(230, 190, 90)),
            egui::StrokeKind::Inside,
        );
        let mut y = card.top() + 14.0;
        for g in lines {
            let (x, high) = (card.center().x - g.size().x / 2.0, g.size().y);
            p.galley(pos2(x, y), g, Color32::WHITE);
            y += high + gap;
        }
    }
}

impl App {
    /// Whose the achievements of the open world are.
    fn achievements_of(&self) -> String {
        match self.game() {
            Some(game) => game.prefix().trim_end_matches('-').to_string(),
            None => self.world_name(),
        }
    }

    /// Those the player has, and the file they are in if it can be written.
    fn achievements(&mut self) -> &mut Vec<Kept> {
        let path = file(&self.ui.settings.path);
        self.achievements
            .kept
            .get_or_insert_with(|| read(&path).unwrap_or_default())
    }

    fn save_achievements(&mut self) {
        let path = file(&self.ui.settings.path);
        // (One that cannot be read is somebody's: it is left as it is.)
        let kept = match read(&path) {
            Some(_) => write(&path, self.achievements()),
            None => Err(std::io::Error::other("the file there cannot be read")),
        };
        if let Err(e) = kept {
            self.log(
                "Warning",
                format!("Achievements are not saved in {}: {e}", path.display()),
            );
        }
    }

    /// What the goals gave since: a card for each the player had not.
    pub(crate) fn take_achievements(&mut self) {
        let Some(s) = self.session.as_mut() else {
            return;
        };
        let given = std::mem::take(&mut s.gameplay.state.achievements);
        if given.is_empty() {
            return;
        }
        let game = self.achievements_of();
        let mut new = false;
        for a in given {
            let kept = self.achievements();
            if kept.iter().any(|k| k.game == game && k.name == a.name) {
                continue;
            }
            if kept.len() < IN_ALL && kept.iter().filter(|k| k.game == game).count() < IN_GAME {
                kept.push(Kept {
                    game: game.clone(),
                    name: a.name.clone(),
                    text: a.text.clone(),
                });
                new = true;
            }
            self.log("Info", format!("Achievement: {}", a.name));
            self.play_hud.cards.show(a);
        }
        if new {
            self.save_achievements();
        }
    }

    /// `achievements [clear]`: those the player has in the open game or map;
    /// `clear`: they can be given again.
    pub(crate) fn cmd_achievements(&mut self, a: &str) {
        let game = self.achievements_of();
        match a.trim().to_lowercase().as_str() {
            "" => {
                let mut lines: Vec<String> = Vec::new();
                for k in self.achievements().iter().filter(|k| k.game == game) {
                    lines.push(if k.text.is_empty() {
                        k.name.clone()
                    } else {
                        format!("{}: {}", k.name, k.text)
                    });
                }
                if lines.is_empty() {
                    lines.push("No achievements here yet.".into());
                }
                lines.into_iter().for_each(|l| self.log("Info", l));
            }
            "clear" => {
                let kept = self.achievements();
                let had = kept.len();
                kept.retain(|k| k.game != game);
                let gone = had - kept.len();
                if gone > 0 {
                    self.save_achievements();
                }
                self.log("Info", format!("Forgot {gone} achievement(s) of this map or game: each can be given again."));
            }
            _ => self.log("Error", "Usage: achievements [clear]"),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::console_tests::{app_with, run};

    /// Two cards come one after the other, inside a view as small as may be.
    #[test]
    fn cards_wait_for_each_other() {
        let root = fio_sim::assets::default_project_root();
        let ctx = egui::Context::default();
        crate::qt::install_fonts(&ctx, &root, 9.0);
        let view = egui::Rect::from_min_size(egui::pos2(40.0, 30.0), egui::vec2(300.0, 200.0));
        let card = |name: &str| super::Achievement {
            name: name.into(),
            text: "Every book is back on the shelf. ".repeat(4),
        };
        let mut cards = super::Cards::default();
        cards.show(card("Everything in its place"));
        cards.show(card("Second"));
        let mut lines = |now: f64| {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                cards.draw(&ui.painter().clone(), view, now);
            });
            out.textures_delta.clear();
            let drawn = |s: &&egui::Shape| s.visual_bounding_rect().is_positive();
            let shapes: Vec<_> = out.shapes.iter().map(|s| &s.shape).filter(drawn).collect();
            for s in &shapes {
                assert!(
                    view.contains_rect(s.visual_bounding_rect()),
                    "{:?}",
                    s.visual_bounding_rect()
                );
            }
            let text = shapes.iter().filter_map(|s| match s {
                egui::Shape::Text(t) => Some(t.galley.text().to_string()),
                _ => None,
            });
            text.collect::<Vec<_>>()
        };
        // (Each comes in from nothing, and stands for seven seconds.)
        assert!(lines(1.0).is_empty());
        assert_eq!(lines(2.0)[1], "Everything in its place");
        assert_eq!(lines(7.9)[1], "Everything in its place");
        assert!(lines(8.1).is_empty());
        assert_eq!(lines(9.0)[1], "Second");
        assert!(lines(16.0).is_empty());
        assert!(!cards.busy());
    }

    const GOAL: &str = r#",{"type":"goal","pos":[0,0,0],"properties":{"name":"all_lit","id":"5f0c9b1e-0d0e-4a53-9d0e-0f4f7f2f7a10","target":"2","achievement":"Lamplighter","achievement_text":"Lit both."}}"#;

    fn step(a: &mut crate::App) {
        a.session
            .as_mut()
            .unwrap()
            .step(&mut a.ed.world, &Default::default());
        a.run_map_commands();
    }

    /// Given once, shown, listed, and there in the next run of Fio; `clear`
    /// lets it be given again. A file that is not one is left alone.
    #[test]
    fn an_achievement_is_given_once() {
        let mut a = app_with("achievements", GOAL);
        assert_eq!(
            run(&mut a, "achievements"),
            ["[Info] No achievements here yet."]
        );
        run(&mut a, "play");
        run(&mut a, "send all_lit Add");
        step(&mut a);
        assert!(!a.play_hud.cards.busy());
        run(&mut a, "send all_lit Add");
        step(&mut a);
        assert!(a.play_hud.cards.busy());
        assert_eq!(
            run(&mut a, "achievements"),
            ["[Info] Lamplighter: Lit both."]
        );
        let path = a.root.join("achievements.json");
        assert!(std::fs::read_to_string(&path)
            .unwrap()
            .contains("Lamplighter"));

        // Another run of Fio, which reads the file.
        a.achievements = Default::default();
        a.play_hud.cards = Default::default();
        let again = |a: &mut crate::App| {
            run(a, "send all_lit Reset");
            run(a, "send all_lit SetCount 2");
            step(a);
        };
        again(&mut a);
        assert!(!a.play_hud.cards.busy());
        run(&mut a, "achievements clear");
        assert_eq!(
            run(&mut a, "achievements"),
            ["[Info] No achievements here yet."]
        );
        again(&mut a);
        assert!(a.play_hud.cards.busy());

        std::fs::write(&path, "not ours").unwrap();
        run(&mut a, "achievements clear");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "not ours");
    }
}
