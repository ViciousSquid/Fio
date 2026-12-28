//! Settings > Advanced: every setting of the renderer as a slider, to the
//! right always more. In a banner over the whole pane, always in view: the
//! level of quality, Detect and Reset, and what Fio takes this computer for.
//! Under it, scrolling, the window's own rows, then the graphics table's
//! (`fio_app::graphics`) in their boxes.
//!
//! A slider shows the value in effect, whoever chose it; moved, it is the
//! user's, and a double click gives it back to the level of quality. What only
//! full lighting has is dimmed while the view is lit simply.

use super::*;
use fio_app::graphics::{along, shown, Knob, Place, Row, AUTO, FOLLOWS, PLACES, SECTION};
use fio_app::quality::{Lighting, Quality, KEY, LEVELS};
use fio_app::texture_budget::{by_hand, size, Budget, MB};

/// Between the boxes, and between a box's rows.
const GAP: f32 = 8.0;
const ROW_GAP: f32 = 4.0;
/// A slider's row.
const SLIDER_H: f32 = 22.0;
const BUTTON_H: f32 = 28.0;
/// The words at a slider's two ends.
const LABEL_W: f32 = 158.0;
const VALUE_W: f32 = 100.0;
const WARNING: Color32 = Color32::from_rgb(0xFF, 0xA5, 0x00);
const BACK: &str = "Double-click: as Quality has it.";

/// What the Advanced tab tells of the lights: how many this graphics card
/// takes at once (512, or 256 or 128 where it binds no more: `gfx::light_rows`),
/// and how many the scene has now (in a Big World, the live ones).
pub(super) struct LightUse {
    pub(super) taken: usize,
    pub(super) there: usize,
}

impl LightUse {
    fn line(&self) -> String {
        let (taken, there) = (self.taken, self.there);
        let most = fio_app::lightgrid::MASK_LIGHTS;
        let mut line = format!("Lights at once: {taken}");
        if taken < most {
            line += &format!(" (this graphics card binds no more; {most} elsewhere)");
        }
        line + &format!(". In the scene now: {there}.")
    }
}

/// What the Advanced tab tells of the textures' memory.
pub(super) struct TextureUse {
    budget: Budget,
    /// Bytes: the map's textures, and Advanced's material maps.
    held: [u64; 2],
    /// Textures and material maps, and those kept smaller than they are.
    count: usize,
    smaller: [usize; 2],
}

impl TextureUse {
    pub(super) fn of(t: &fio_app::textures::Textures) -> TextureUse {
        let (count, smaller) = t.how_many();
        TextureUse {
            budget: t.budget.clone(),
            held: t.held(),
            count,
            smaller: [smaller, t.maps_use.1],
        }
    }

    fn line(&self) -> String {
        let ([textures, maps], [small, maps_small]) = (self.held, self.smaller);
        let mut line = format!("In use: {}", size(textures));
        if maps > 0 {
            line += &format!(", material maps {}", size(maps));
        }
        line += &format!(". Shrunk: {small} of {} textures", self.count);
        if maps_small > 0 {
            line += &format!(", {maps_small} maps");
        }
        line + "."
    }

    /// Whether `form` asks for detail that is gone until the next start.
    fn wants_back(&self, form: &Form) -> bool {
        if self.smaller == [0, 0] {
            return false;
        }
        let get = |key| form.get(SECTION, key);
        let ini = format!(
            "[Renderer]\nquality = {}\ntexture_memory = {}\ntexture_smallest = {}\n",
            get(KEY),
            get("texture_memory"),
            get("texture_smallest"),
        );
        let new = self.budget.chosen(&ini);
        new.total > self.budget.total || new.smallest > self.budget.smallest
    }
}

/// The sizes offered, in MB.
const BUDGETS: [u64; 9] = [256, 512, 1024, 1536, 2048, 3072, 4096, 6144, 8192];

/// One line of the page.
enum Line {
    /// A row of the graphics table.
    Table(&'static Row),
    /// An on/off setting that is not in the table: its section and key.
    Switch(&'static str, &'static str, &'static str),
    TextureMemory,
    Note(String, Color32),
}

/// The lines of the box `place`.
fn lines(
    place: Place,
    win: &SettingsWin,
    textures: Option<&TextureUse>,
    lights: Option<&LightUse>,
) -> Vec<Line> {
    let mut lines = Vec::new();
    match place {
        Place::Shadows => lines.push(Line::Switch(
            SECTION,
            "shadows_enabled",
            "All shadows of lamps and sun. Fio never switches them off by itself.",
        )),
        Place::Textures => lines.push(Line::TextureMemory),
        _ => {}
    }
    lines.extend(shown(place).map(Line::Table));
    match place {
        Place::Picture => lines.push(Line::Switch(
            "Display",
            "vsync",
            "A new picture waits for the screen to have shown the last: no tearing, and no more pictures than the screen shows.",
        )),
        Place::Textures => {
            lines.extend(textures.map(|t| Line::Note(t.line(), qt::p().text)));
            if textures.is_some_and(|t| t.wants_back(&win.form)) {
                let note = "What is shrunk now gets its detail back when Fio is started again.";
                lines.push(Line::Note(note.into(), WARNING));
            }
        }
        Place::Distance => lines.extend(lights.map(|l| Line::Note(l.line(), qt::p().text))),
        _ => {}
    }
    lines
}

pub(super) fn advanced_tab(
    ui: &mut egui::Ui,
    pane: Rect,
    page: Rect,
    win: &mut SettingsWin,
    textures: Option<&TextureUse>,
    lights: Option<&LightUse>,
    radiosity: bool,
) {
    let top = banner(ui, pane, page, win);
    // (The bar goes in the pane's margin: the boxes are as wide as ever.)
    let list = Rect::from_min_max(pos2(page.min.x, top + 10.0), pos2(pane.max.x, page.max.y));
    let windowed = win.form.get("Kiosk", "window_mode") == "Windowed";
    let boxes = PLACES.map(|(place, title)| (title, lines(place, win, textures, lights)));
    let box_h = |lines: usize| group_h((SLIDER_H + ROW_GAP) * lines as f32 - ROW_GAP);
    let window_h = group_h(COMBO_H + if windowed { SPIN_H + 6.0 } else { 0.0 });
    let high = window_h + boxes.iter().map(|b| GAP + box_h(b.1.len())).sum::<f32>();
    let mut inside = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(list)
            .id_salt("settings-advanced-list"),
    );
    inside.set_clip_rect(list.intersect(ui.clip_rect()));
    egui::ScrollArea::vertical()
        .id_salt(sid("settings-advanced-scroll"))
        .auto_shrink([false, false])
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
        .show(&mut inside, |ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(page.width(), high), Sense::hover());
            let mut rows = Rows::new(rect, GAP);
            window_rows(ui, rows.row(window_h), win, windowed);
            for (title, lines) in &boxes {
                let g = rows.row(box_h(lines.len()));
                group_frame(ui, g, title, qt::p().border);
                let mut at = Rows::new(inner(g), ROW_GAP);
                for line in lines {
                    let r = at.row(SLIDER_H);
                    match line {
                        Line::Table(row) => table_row(ui, r, win, row, radiosity),
                        Line::Switch(section, key, tip) => {
                            switch(ui, r, &mut win.form, section, key, tip)
                        }
                        Line::TextureMemory => texture_memory(ui, r, &mut win.form, textures),
                        Line::Note(text, colour) => qt::label(ui, r, text, *colour),
                    }
                }
            }
        });
}

/// One slider with its words: what it is called and stands at.
struct Slider<'a> {
    id: Id,
    label: &'a str,
    value: &'a str,
    tip: &'a str,
    /// Where the handle is, 0 to 1, and how many stops there are.
    at: f32,
    stops: usize,
    dim: bool,
}

/// What was done to a slider.
enum Moved {
    To(usize),
    /// Double-clicked.
    Back,
}

impl Slider<'_> {
    fn show(self, ui: &mut egui::Ui, r: Rect) -> Option<Moved> {
        let colour = if self.dim { qt::p().dim } else { qt::p().text };
        let cells = columns(r, &[Some(LABEL_W), None, Some(VALUE_W)], 8.0);
        qt::label(ui, cells[0], self.label, colour);
        qt::label(ui, cells[2], self.value, colour);
        let words = ui.interact(cells[0], self.id.with("label"), Sense::click());
        let words = words.on_hover_text(self.tip);
        let (bar, to) = qt::stepped(ui, cells[1], self.id, self.at, self.stops, self.dim);
        if words.double_clicked() || bar.double_clicked() {
            return Some(Moved::Back);
        }
        bar.on_hover_text(self.tip);
        to.map(Moved::To)
    }
}

/// A row of the graphics table: the value in effect, on its choices from the
/// least work to the most.
fn table_row(ui: &mut egui::Ui, r: Rect, win: &mut SettingsWin, row: &Row, radiosity: bool) {
    let now = match win.form.graphics().get(row.knob) {
        // (-1 is a value like any other in the other rows.)
        FOLLOWS if row.knob == Knob::Radiosity => f32::from(u8::from(radiosity)),
        v => v,
    };
    let stops = row.stops();
    let dim = !row.in_simple && drawing(win) == Lighting::Simple;
    let only = if dim {
        "\nOnly full lighting has it."
    } else {
        ""
    };
    let moved = Slider {
        id: sid(("graphics", row.key)),
        label: row.label,
        value: &row.name_of(now),
        tip: &format!("{}{only}\n{BACK}", row.tip),
        at: row.along(now),
        stops: stops.len(),
        dim,
    }
    .show(ui, r);
    match moved {
        // (A click on where it stands leaves it to the level.)
        Some(Moved::To(i)) if stops[i].value != now => {
            win.form.set(SECTION, row.key, stops[i].stored.into());
        }
        Some(Moved::Back) => win.form.set(SECTION, row.key, AUTO.into()),
        _ => {}
    }
}

/// An on/off setting that is not in the table.
fn switch(ui: &mut egui::Ui, r: Rect, form: &mut Form, section: &str, key: &str, tip: &str) {
    let f = field(section, key);
    let Field::Check { label, .. } = *f else {
        unreachable!()
    };
    let on = form.checked(f);
    let moved = Slider {
        id: sid(("settings", section.to_string(), key.to_string())),
        label,
        value: if on { "On" } else { "Off" },
        tip,
        at: f32::from(u8::from(on)),
        stops: 2,
        dim: false,
    }
    .show(ui, r);
    match moved {
        Some(Moved::To(i)) => form.set_checked(f, i == 1),
        Some(Moved::Back) => form.set_checked(f, true),
        None => {}
    }
}

/// What the textures may take: its Automatic is this machine's own.
fn texture_memory(ui: &mut egui::Ui, r: Rect, form: &mut Form, textures: Option<&TextureUse>) {
    const KEY: &str = "texture_memory";
    let budget = textures.map(|t| &t.budget);
    let auto = budget.map(|b| b.auto_at(form.level()));
    let now = by_hand(form.get(SECTION, KEY)).or(auto);
    let sizes = BUDGETS.map(|mb| mb as f32);
    let tip = format!(
        "What the textures of a map may take together, with its material maps.\nThis computer: {}.\n{BACK}",
        budget.map_or("not known yet", |b| &b.found)
    );
    let moved = Slider {
        id: sid(("graphics", KEY)),
        label: "Texture memory",
        value: &now.map_or("Not known yet".into(), size),
        tip: &tip,
        at: along(&sizes, now.map_or(0.0, |b| b as f32 / MB as f32)),
        stops: BUDGETS.len(),
        dim: false,
    }
    .show(ui, r);
    match moved {
        Some(Moved::To(i)) if now != Some(BUDGETS[i] * MB) => {
            form.set(SECTION, KEY, BUDGETS[i].to_string());
        }
        Some(Moved::Back) => form.set(SECTION, KEY, AUTO.into()),
        _ => {}
    }
}

/// The lighting the page is for: simple where the card can do no other.
fn drawing(win: &SettingsWin) -> Lighting {
    match win.full_here {
        Ok(()) => win.form.graphics().lighting(),
        Err(_) => Lighting::Simple,
    }
}

/// The level of quality with Detect and Reset, on the darkest of the theme's
/// colours from one side of the pane to the other, and a line of what Fio
/// takes this computer for. Returns where it ends.
fn banner(ui: &mut egui::Ui, pane: Rect, page: Rect, win: &mut SettingsWin) -> f32 {
    let why = win.full_here.as_ref().err().cloned();
    let notes = 1 + usize::from(why.is_some());
    let high = 9.0 + BUTTON_H + (4.0 + NOTE_H) * notes as f32 + 7.0;
    let r = Rect::from_min_size(pane.min, vec2(pane.width(), high));
    ui.painter().rect_filled(r, 0.0, qt::p().backdrop);
    let all = Rect::from_min_max(
        pos2(page.min.x + GROUP_LEFT, r.min.y + 9.0),
        pos2(page.max.x - GROUP_LEFT, r.max.y),
    );
    let mut rows = Rows::new(all, 4.0);
    let cells = columns(rows.row(BUTTON_H), &[None, Some(78.0), Some(78.0)], 8.0);

    let (_, reason) = st::detect_low_power();
    let suits = Quality::automatic();
    let level = win.form.level();
    let level_row = columns(cells[0], &[Some(52.0), None, Some(56.0)], 8.0);
    qt::label(ui, level_row[0], "Quality", qt::p().text);
    qt::label(ui, level_row[2], level.name(), qt::p().text);
    let tip = format!(
        "{}\nDouble-click: what suits this computer.",
        crate::ui::QUALITY_TIP
    );
    let id = sid(("settings", SECTION, KEY));
    let at = level as usize as f32 / (LEVELS.len() - 1) as f32;
    let words = ui
        .interact(level_row[0], id.with("label"), Sense::click())
        .on_hover_text(&tip);
    let (bar, to) = qt::stepped(ui, level_row[1], id, at, LEVELS.len(), false);
    if words.double_clicked() || bar.double_clicked() {
        win.form.set(SECTION, KEY, AUTO.into());
    } else if let Some(to) = to.map(|i| LEVELS[i]).filter(|to| *to != level) {
        win.form.set(SECTION, KEY, to.stored().into());
        win.detected = false;
    }
    bar.on_hover_text(&tip);

    let detect = qt::button(ui, cells[1], sid("settings-detect"), "Detect", false);
    let tip = "Sets everything below to what suits this computer, the level of quality too.\n\
               Shadows stay on, or are switched on. Nothing is saved before OK.";
    if detect.on_hover_text(tip).clicked() {
        win.form.all_detected();
        win.detected = true;
    }
    let reset = qt::button(ui, cells[2], sid("settings-reset"), "Reset", false);
    let tip =
        "Every slider below goes back to what the level of quality has, and shadows are on.\n\
               The level itself stays. Nothing is saved before OK.";
    if reset.on_hover_text(tip).clicked() {
        win.form.all_automatic();
    }

    let line = rows.row(NOTE_H);
    let text = match win.detected {
        true => format!("Detected, and set to {}: {reason}.", suits.name()),
        false => format!("{} suits this computer: {reason}.", suits.name()),
    };
    let mut fits = ui.new_child(egui::UiBuilder::new().max_rect(line));
    fits.set_clip_rect(line.intersect(ui.clip_rect()));
    qt::label(&fits, line, &text, qt::p().dim);
    ui.interact(line, sid("settings-machine"), Sense::hover())
        .on_hover_text(&text);
    if let Some(why) = why {
        let line = rows.row(NOTE_H);
        let note = "This graphics card cannot draw full lighting.";
        qt::label(ui, line, note, WARNING);
        ui.interact(line, sid("settings-no-full"), Sense::hover())
            .on_hover_text(why);
    }
    r.max.y
}

/// The window's own rows, which no renderer has a part in.
fn window_rows(ui: &mut egui::Ui, g: Rect, win: &mut SettingsWin, windowed: bool) {
    group_frame(ui, g, "Window Mode (Fullscreen Mode F1)", qt::p().border);
    let mut b = Bound {
        ui,
        form: &mut win.form,
    };
    let mut r = Rows::new(inner(g), 6.0);
    let rest = b.form_row(r.row(COMBO_H), LABEL_W + 8.0, "Display Mode:");
    b.combo(rest, "Kiosk", "window_mode");
    if windowed {
        let cells = halves(r.row(SPIN_H));
        for (cell, (label, key)) in cells
            .into_iter()
            .zip([("Width:", "res_width"), ("Height:", "res_height")])
        {
            let rest = b.form_row(cell, 56.0, label);
            b.spin(rest, "Kiosk", key, 1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The budget in settings.ini is shown and kept whatever it is.
    #[test]
    fn a_budget_chosen_by_hand_is_kept() {
        // Written again as it was, by OK on another tab.
        let ini = "[Renderer]\ntexture_memory = 700\ntexture_smallest = 128\n";
        let out = Form::load(ini).apply(ini);
        assert!(out.starts_with(ini), "{out}");
        assert_eq!(Form::load("").get("Renderer", "texture_memory"), "auto");
        assert_eq!(Form::load("").get("Renderer", "texture_smallest"), AUTO);
    }

    #[test]
    fn the_lights_a_card_takes_are_told() {
        let line = |taken| LightUse { taken, there: 294 }.line();
        assert_eq!(line(512), "Lights at once: 512. In the scene now: 294.");
        assert_eq!(
            line(256),
            "Lights at once: 256 (this graphics card binds no more; 512 elsewhere). \
             In the scene now: 294."
        );
        assert!(line(128).starts_with("Lights at once: 128 (this"));
    }

    #[test]
    fn what_the_map_uses_is_told() {
        let mut t = TextureUse {
            budget: Budget::default(),
            held: [225 * MB, 0],
            count: 220,
            smaller: [0, 0],
        };
        assert_eq!(t.line(), "In use: 225 MB. Shrunk: 0 of 220 textures.");
        (t.held[1], t.smaller) = (60 * MB, [12, 30]);
        assert_eq!(
            t.line(),
            "In use: 225 MB, material maps 60 MB. Shrunk: 12 of 220 textures, 30 maps."
        );
    }
}
