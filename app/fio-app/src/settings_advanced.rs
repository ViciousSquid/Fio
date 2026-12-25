//! Settings > Advanced: the renderer in a banner over the whole pane; under it,
//! scrolling, the rows the tab always had, then the graphics table's
//! (`fio_app::graphics`) as "Quality" and "Features", and the button that
//! resets them. A row the renderer in the banner does not have is not shown;
//! what was set for it is kept.

use super::*;
use fio_app::graphics::{column, shown, Pick, Place, Row, AUTO, FOLLOWS, LOW_POWER_KEY, SECTION};
use fio_app::renderers::{Renderer, RENDERERS};
use fio_app::texture_budget::{by_hand, size, Budget, MB};

/// The first of a drop-down's list, which gives the choice back to Fio.
const AUTOMATIC: &str = "Automatic";
/// Between the boxes, and between a box's rows.
const GAP: f32 = 8.0;
const ROW_GAP: f32 = 6.0;
/// The banner, and its line of why Advanced cannot run.
const BANNER_H: f32 = 9.0 + COMBO_H + 9.0;
const BUTTON_H: f32 = 29.0;
const WARNING: Color32 = Color32::from_rgb(0xFF, 0xA5, 0x00);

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
            "[Renderer]\nrenderer = {}\ntexture_memory = {}\ntexture_smallest = {}\n",
            get("renderer"),
            get("texture_memory"),
            get("texture_smallest"),
        );
        let new = self.budget.chosen(&ini);
        new.total > self.budget.total || new.smallest > self.budget.smallest
    }
}

/// The sizes offered, in MB.
const BUDGETS: [u64; 9] = [256, 512, 1024, 1536, 2048, 3072, 4096, 6144, 8192];

/// The budget's choices, as stored and as listed: automatic, some sizes, and
/// the one in the file if it is another.
fn budgets(stored: &str) -> Vec<(String, String)> {
    let mut sizes = BUDGETS.to_vec();
    if let Some(bytes) = by_hand(stored) {
        sizes.push(bytes / MB);
        sizes.sort_unstable();
        sizes.dedup();
    }
    let sizes = sizes.into_iter().map(|mb| (mb.to_string(), size(mb * MB)));
    std::iter::once((AUTO.to_string(), AUTOMATIC.to_string()))
        .chain(sizes)
        .collect()
}

/// The place in `choices` of the budget `stored`.
fn budget_at(choices: &[(String, String)], stored: &str) -> usize {
    let mb = by_hand(stored).map(|b| (b / MB).to_string());
    let at = choices.iter().position(|(v, _)| Some(v) == mb.as_ref());
    at.unwrap_or(0)
}

/// How high `n` rows of `h` are together.
fn rows_h(n: usize, h: f32) -> f32 {
    ((h + ROW_GAP) * n as f32 - ROW_GAP).max(0.0)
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
    let renderer = drawing(win);
    let windowed = win.form.get("Kiosk", "window_mode") == "Windowed";
    let quality: Vec<&Row> = shown(Place::Quality, renderer).collect();
    let features: Vec<&Row> = shown(Place::Feature, renderer).collect();
    let gone = textures.is_some_and(|t| t.wants_back(&win.form));
    let notes = usize::from(textures.is_some()) + usize::from(gone) + usize::from(lights.is_some());
    // (The texture memory's box is the first of Quality's.)
    let quality_h =
        rows_h((1 + quality.len()).div_ceil(2), COMBO_H) + (NOTE_H + ROW_GAP) * notes as f32;
    let features_h = rows_h(features.len().div_ceil(3), CHECK_H);
    let mut boxes = vec![group_h(COMBO_H), CHECK_H, group_h(COMBO_H)];
    if windowed {
        boxes.push(group_h(SPIN_H * 2.0 + 6.0));
    }
    boxes.push(group_h(20.0 + 6.0 + CHECK_H + 6.0 + BUTTON_H));
    boxes.extend([group_h(quality_h), group_h(features_h), BUTTON_H]);
    let high = boxes.iter().sum::<f32>() + GAP * (boxes.len() - 1) as f32;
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
            as_before(ui, &mut rows, win, windowed, textures);
            let g = rows.row(group_h(quality_h));
            group_frame(ui, g, "Quality", qt::p().border);
            quality_rows(ui, inner(g), win, &quality, textures, gone, lights);
            let g = rows.row(group_h(features_h));
            group_frame(ui, g, "Features", qt::p().border);
            feature_rows(ui, inner(g), win, &features, radiosity);
            let all = qt::button(
                ui,
                rows.row(BUTTON_H),
                sid("settings-all-automatic"),
                "Reset All",
                false,
            );
            let tip = "Everything in Quality and Features, those the other renderer has too, Anisotropy and Low-power Mode\n\
                       are Fio's to choose again, and shadows are on. The renderer stays. Nothing is saved before OK.";
            if all.on_hover_text(tip).clicked() {
                win.form.all_automatic();
            }
        });
}

/// The renderer the page is for: a file that asks for Advanced where it cannot
/// run gets Classic.
fn drawing(win: &SettingsWin) -> Renderer {
    match win.advanced {
        Ok(()) => win.form.renderer(),
        Err(_) => Renderer::Classic,
    }
}

/// "Renderer" and its drop-down, on the darkest of the theme's colours from
/// one side of the pane to the other. Returns where it ends.
fn banner(ui: &mut egui::Ui, pane: Rect, page: Rect, win: &mut SettingsWin) -> f32 {
    let Field::Choice { label, options, .. } = *field(SECTION, "renderer") else {
        unreachable!()
    };
    let why = win.advanced.as_ref().err();
    let high = BANNER_H + if why.is_some() { NOTE_H + 4.0 } else { 0.0 };
    let r = Rect::from_min_size(pane.min, vec2(pane.width(), high));
    ui.painter().rect_filled(r, 0.0, qt::p().backdrop);
    let row = Rect::from_min_size(
        pos2(page.min.x + GROUP_LEFT, r.min.y + 9.0),
        vec2(page.width() - 2.0 * GROUP_LEFT, COMBO_H),
    );
    let w = qt::text_width(ui, label, &qt::font(ui)) + 12.0;
    qt::label(ui, row, label, qt::p().text);
    let combo = Rect::from_min_max(pos2(row.min.x + w, row.min.y), row.max);
    let entries = RENDERERS.map(|r| qt::Entry {
        text: options[r as usize].1,
        name: r.name().len(),
        can: r == Renderer::Classic || why.is_none(),
    });
    let mut at = drawing(win) as usize;
    let id = sid(("settings", "Renderer", "renderer"));
    if qt::named_combo(ui, combo, id, &mut at, &entries) {
        win.form
            .set(SECTION, "renderer", RENDERERS[at].name().into());
    }
    if let Some(why) = why {
        let line = Rect::from_min_size(
            pos2(combo.min.x, row.max.y + 4.0),
            vec2(combo.width(), NOTE_H),
        );
        qt::label(ui, line, "This graphics card cannot run Advanced.", WARNING);
        ui.interact(line, sid("settings-no-advanced"), Sense::hover())
            .on_hover_text(why);
    }
    r.max.y
}

/// "Quality": the textures' memory, then the table's drop-downs, two to a
/// row.
fn quality_rows(
    ui: &mut egui::Ui,
    r: Rect,
    win: &mut SettingsWin,
    rows: &[&Row],
    textures: Option<&TextureUse>,
    gone: bool,
    lights: Option<&LightUse>,
) {
    const MEMORY: &str = "Texture memory:";
    let renderer = drawing(win);
    let form = &mut win.form;
    let font = qt::font(ui);
    let label_w = rows
        .iter()
        .map(|row| row.label)
        .chain([MEMORY])
        .map(|l| qt::text_width(ui, l, &font))
        .fold(0.0, f32::max)
        + 8.0;
    let mut lines = Rows::new(r, ROW_GAP);
    let mut cells = Vec::new();
    for _ in 0..(1 + rows.len()).div_ceil(2) {
        cells.extend(columns(lines.row(COMBO_H), &[None, None], 16.0));
    }
    let put = |ui: &mut egui::Ui, cell: Rect, label: &str, tip: &str| {
        qt::label(ui, cell, label, qt::p().text);
        let id = sid(("graphics-tip", label.to_string()));
        ui.interact(cell, id, Sense::hover()).on_hover_text(tip);
        Rect::from_min_max(pos2(cell.min.x + label_w, cell.min.y), cell.max)
    };
    let column = column(renderer, form.low_power());
    // The memory's Automatic is this machine's own.
    let budget = textures.map(|t| &t.budget);
    let tip = format!(
        "What the textures of a map may take together, with Advanced's material maps.\nThis computer: {}.",
        budget.map_or("not known yet", |b| &b.found)
    );
    let at = put(ui, cells[0], MEMORY, &tip);
    let stored = form.get(SECTION, "texture_memory").to_string();
    let choices = budgets(&stored);
    let mut i = budget_at(&choices, &stored);
    let labels: Vec<&str> = choices.iter().map(|c| c.1.as_str()).collect();
    let auto = budget.map(|b| size(b.auto[renderer as usize]));
    let shown = match (i, &auto) {
        (0, Some(auto)) => auto,
        _ => labels[i],
    };
    let id = sid(("graphics", "texture_memory"));
    if qt::combo_showing(ui, at, id, &mut i, &labels, shown) {
        form.set(SECTION, "texture_memory", choices[i].0.clone());
    }
    for (row, cell) in rows.iter().zip(&cells[1..]) {
        let at = put(ui, *cell, row.label, row.tip);
        drop_down(ui, at, form, row, row.auto[column]);
    }
    if let Some(t) = textures {
        qt::label(ui, lines.row(NOTE_H), &t.line(), qt::p().text);
    }
    if gone {
        let note = "What is shrunk now gets its detail back when Fio is started again.";
        qt::label(ui, lines.row(NOTE_H), note, WARNING);
    }
    if let Some(l) = lights {
        qt::label(ui, lines.row(NOTE_H), &l.line(), qt::p().text);
    }
}

/// A row's box: the value in effect (`auto` until one is picked); its list
/// begins with Automatic.
fn drop_down(ui: &mut egui::Ui, r: Rect, form: &mut Form, row: &Row, auto: f32) {
    let pick = row.pick(form.get(SECTION, row.key));
    let shown = row.name_of(row.value(form.get(SECTION, row.key), auto));
    let own = match pick {
        Pick::Own(v) => Some(fio_app::hd_material::show(v)),
        _ => None,
    };
    let mut labels = vec![AUTOMATIC];
    labels.extend(row.choices.iter().map(|c| c.label));
    labels.extend(own.as_deref());
    let was = match pick {
        Pick::Auto => 0,
        Pick::Listed(i) => 1 + i,
        Pick::Own(_) => labels.len() - 1,
    };
    let mut now = was;
    let id = sid(("graphics", row.key));
    if qt::combo_showing(ui, r, id, &mut now, &labels, &shown) && now != was {
        let stored = match now {
            0 => AUTO,
            i => row.choices[i - 1].stored,
        };
        form.set(SECTION, row.key, stored.into());
    }
}

/// "Features": the table's checkboxes, three to a row. `radiosity`: as the
/// map or the console has it.
fn feature_rows(ui: &mut egui::Ui, r: Rect, win: &mut SettingsWin, rows: &[&Row], radiosity: bool) {
    let renderer = drawing(win);
    let form = &mut win.form;
    let mut lines = Rows::new(r, ROW_GAP);
    let column = column(renderer, form.low_power());
    for three in rows.chunks(3) {
        let cells = columns(lines.row(CHECK_H), &[None; 3], 6.0);
        for (row, cell) in three.iter().zip(cells) {
            let stored = form.get(SECTION, row.key);
            let auto = match row.auto[column] {
                FOLLOWS => f32::from(u8::from(radiosity)),
                v => v,
            };
            let mut on = row.value(stored, auto) > 0.0;
            let id = sid(("graphics", row.key));
            let box_ = qt::check(ui, cell, id, &mut on, row.label);
            if box_.on_hover_text(row.tip).clicked() {
                form.set(SECTION, row.key, row.switched(on).into());
            }
        }
    }
}

/// The tab's rows from before the table: the textures' filter, the window,
/// and what Fio takes this computer for.
fn as_before(
    ui: &mut egui::Ui,
    rows: &mut Rows,
    win: &mut SettingsWin,
    windowed: bool,
    textures: Option<&TextureUse>,
) {
    let (low_power, reason) = st::detect_low_power();
    let mut b = Bound {
        ui,
        form: &mut win.form,
    };
    let g = rows.row(group_h(COMBO_H));
    group_frame(b.ui, g, "Texture Filtering", qt::p().border);
    let lw = b.text_w("Anisotropy:") + 6.0;
    let rest = b.form_row(inner(g), lw, "Anisotropy:");
    b.combo(rest, "Renderer", "anisotropy");

    let row = rows.row(CHECK_H);
    b.check(row, "Display", "vsync");

    let g = rows.row(group_h(COMBO_H));
    group_frame(b.ui, g, "Window Mode (Fullscreen Mode F1)", qt::p().border);
    let lw = b.text_w("Display Mode:") + 6.0;
    let rest = b.form_row(inner(g), lw, "Display Mode:");
    b.combo(rest, "Kiosk", "window_mode");

    if windowed {
        let g = rows.row(group_h(SPIN_H * 2.0 + 6.0));
        group_frame(b.ui, g, "Resolution (Windowed Only)", qt::p().border);
        let mut r = Rows::new(inner(g), 6.0);
        let lw = b.text_w("Height:") + 6.0;
        let rest = b.form_row(r.row(SPIN_H), lw, "Width:");
        b.spin(rest, "Kiosk", "res_width", 1);
        let rest = b.form_row(r.row(SPIN_H), lw, "Height:");
        b.spin(rest, "Kiosk", "res_height", 1);
    }

    let g = rows.row(group_h(20.0 + 6.0 + CHECK_H + 6.0 + BUTTON_H));
    group_frame(b.ui, g, "Renderer Performance", qt::p().border);
    let mut r = Rows::new(inner(g), 6.0);
    // Python's "✓ reason" / "⚠️ reason - optimizations recommended"; the
    // bundled font has neither glyph, so the mark is drawn.
    let (text, colour) = if low_power {
        (format!("{reason} - optimizations recommended"), WARNING)
    } else {
        (reason.to_string(), Color32::from_rgb(0x90, 0xEE, 0x90))
    };
    let row = r.row(20.0);
    let m = pos2(row.min.x + 6.0, row.center().y);
    let mark = if low_power {
        vec![
            m + vec2(0.0, -6.0),
            m + vec2(6.0, 5.0),
            m + vec2(-6.0, 5.0),
            m + vec2(0.0, -6.0),
        ]
    } else {
        vec![
            m + vec2(-5.0, 0.0),
            m + vec2(-1.5, 3.5),
            m + vec2(5.0, -4.0),
        ]
    };
    b.ui.painter().line(mark, Stroke::new(1.5, colour));
    qt::label(
        b.ui,
        Rect::from_min_max(pos2(row.min.x + 16.0, row.min.y), row.max),
        &text,
        colour,
    );
    let [a, c] = halves(r.row(CHECK_H));
    low_power_check(&mut b, a);
    b.check(c, "Renderer", "shadows_enabled");
    if qt::button(
        b.ui,
        r.row(BUTTON_H),
        sid("settings-autodetect"),
        "Auto-Detect Best Settings",
        false,
    )
    .clicked()
    {
        // `_auto_detect_settings_for`: offer only what differs.
        // (Shadows are never offered off: `shadow_maps::read_settings`.)
        let light = if low_power {
            "less to draw in Classic, for low-power hardware"
        } else {
            "this hardware can afford the full picture"
        };
        let shadows = "shadows are part of the picture on any hardware";
        let all = [
            (
                LOW_POWER_KEY,
                AUTO,
                b.form.low_power(),
                low_power,
                "Low-power Mode",
                light,
            ),
            (
                "shadows_enabled",
                "True",
                win_checked(b.form, "shadows_enabled"),
                true,
                "Dynamic Shadows",
                shadows,
            ),
        ];
        let word = |on: bool| if on { "ON" } else { "OFF" }.to_string();
        let mut offers: Vec<Offer> = all
            .into_iter()
            .filter(|&(_, _, now, then, ..)| now != then)
            .map(|(key, value, now, then, name, why)| Offer {
                key,
                value: value.into(),
                name,
                now: word(now),
                then: word(then),
                why,
            })
            .collect();
        // What was found at start; a budget chosen by hand stays unless the
        // answer is Yes.
        let mut reason = reason.to_string();
        if let Some(t) = textures {
            reason += &format!("; {}", t.budget.found);
            if let Some(now) = by_hand(b.form.get("Renderer", "texture_memory")) {
                offers.push(Offer {
                    key: "texture_memory",
                    value: AUTO.into(),
                    name: "Texture budget",
                    now: size(now),
                    then: format!(
                        "Automatic, {}",
                        size(t.budget.auto[b.form.renderer() as usize])
                    ),
                    why: "what this machine can give",
                });
            }
        }
        win.prompt = Some(if offers.is_empty() {
            Prompt::Info { title: "Auto-Detect Best Settings", text: format!("Detected: {reason}\n\nThe current settings already suit it; nothing to change.") }
        } else {
            Prompt::Offer {
                offers,
                at: 0,
                reason,
            }
        });
    }
}

fn win_checked(form: &Form, key: &str) -> bool {
    form.checked(field("Renderer", key))
}

/// Low-power Mode: as the machine is, until it is clicked.
fn low_power_check(b: &mut Bound, r: Rect) {
    let Field::Choice { label, .. } = *field(SECTION, LOW_POWER_KEY) else {
        unreachable!()
    };
    let mut on = b.form.low_power();
    let id = b.id(SECTION, LOW_POWER_KEY);
    let tip = "What Automatic is in Classic: on, smaller shadows and a coarser picture, for a machine with little to spare.\n\
               What you set by hand counts all the same, and Advanced's Automatic is its full quality on any machine.";
    let box_ = qt::check(b.ui, r, id, &mut on, label);
    if box_.on_hover_text(tip).clicked() {
        let word = if on { "True" } else { "False" };
        b.form.set(SECTION, LOW_POWER_KEY, word.into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The budget in settings.ini is shown and kept whatever it is.
    #[test]
    fn a_budget_chosen_by_hand_is_kept() {
        let choices = budgets("auto");
        assert_eq!(choices[0], ("auto".into(), "Automatic".into()));
        assert_eq!(choices.len(), 1 + BUDGETS.len());
        assert_eq!(budget_at(&choices, "auto"), 0);
        assert_eq!(choices[budget_at(&choices, "512")].1, "512 MB");
        let choices = budgets("700");
        assert_eq!(
            choices[budget_at(&choices, "700")],
            ("700".into(), "700 MB".into())
        );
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
