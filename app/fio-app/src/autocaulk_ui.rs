//! Tools > Autocaulk: "Analyse map" draws the shape of the map as it is
//! found, the inside green and all else orange; then there is what can be
//! hidden, and only then the button that does it. If asked for, collision
//! clip brushes are found too, and drawn over the shape one by one, and lamps
//! that can reach less far. Each can be done without the others. The
//! finding and the check run on a thread of their own
//! (`fio_editor::autocaulk`).

use crate::qt::{self, ShowDialog};
use crate::windows_ui::{button, note};
use crate::App;
use egui::{pos2, vec2, Color32, Rect, RichText, Sense, Ui, Vec2};
use fio_app::textures::Textures;
use fio_editor::autocaulk::clip::{ClipPlan, ClipReport};
use fio_editor::autocaulk::lamps::{LampPlan, LampReport};
use fio_editor::autocaulk::picture::{self, Picture};
use fio_editor::autocaulk::{number, Checked, Job, Plan, Report, Told};
use fio_editor::{Command, Editor};
use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Arc;

const INSIDE: Color32 = Color32::from_rgb(0x3f, 0xa3, 0x4d);
const OUTSIDE: Color32 = Color32::from_rgb(0xa8, 0x5a, 0x10);
const CLIP: Color32 = Color32::from_rgb(0x5a, 0x9b, 0xe0);
/// Round the inside, so many pixels of the screen wide, and round it all.
const LINE: Color32 = Color32::BLACK;
const THICK: f32 = 2.0;
/// The room there is for the picture of a map that is wide, and of one that is
/// high: that has what is said beside it.
const WIDE: Vec2 = vec2(384.0, 276.0);
const HIGH: Vec2 = vec2(252.0, 360.0);
/// What is said is so wide beside the picture, and so high under it.
const BESIDE: f32 = 300.0;
const UNDER: f32 = 264.0;
/// All of the picture grows in about so many seconds: the order the places
/// are found in is to be seen.
const SECONDS: f64 = 3.0;
/// And all clip brushes appear in so many.
const CLIPS: f64 = 1.5;

pub(crate) enum News {
    Told(Told),
    Found(Box<Plan>),
    Clips(Box<ClipPlan>),
    Lamps(Box<LampPlan>),
    /// So much of the check is done.
    Looked(f32),
    Checked(Box<Checked>),
}

enum Stage {
    /// Nothing is done before "Analyse map".
    Start,
    Finding,
    Found(Arc<Plan>),
    Checking(Arc<Plan>, f32),
    /// Done; what became of the faces, if they were asked for, and the map's
    /// revision then.
    Over(Option<Box<Report>>, u64),
}

/// What is asked for.
#[derive(Clone, Copy)]
struct Ticks {
    /// Faces nobody can see get nodraw.
    nodraw: bool,
    /// Faces of the inside that have nodraw get a texture.
    give_back: bool,
    clip: bool,
    /// Lamps get a smaller reach.
    lamps: bool,
    /// Only what is selected, if anything is.
    selected: bool,
}

impl Default for Ticks {
    fn default() -> Ticks {
        Ticks { nodraw: true, give_back: true, clip: false, lamps: false, selected: true }
    }
}

impl Ticks {
    /// There is something to do. (Clip brushes and lamps are for the whole map.)
    fn any(&self, selection: bool) -> bool {
        self.nodraw || !selection && (self.clip || self.lamps)
    }
}

struct Win {
    stage: Stage,
    news: Option<Receiver<News>>,
    /// Told, and not drawn yet: a place in the picture (inside?), or how many
    /// faces are looked at.
    todo: VecDeque<Told>,
    /// So much of the first is drawn; so many pixels are due.
    begun: usize,
    due: f64,
    /// Worked out, and shown when all is drawn.
    plan: Option<Box<Plan>>,
    picture: Picture,
    shown: Option<egui::TextureHandle>,
    stale: bool,
    brushes: usize,
    /// Only the selected brushes are to be done.
    selection: bool,
    /// How many brushes are selected.
    picked: usize,
    faces: usize,
    ticks: Ticks,
    /// The clip brushes, how many of them are drawn, and what was made.
    clips: Option<Arc<ClipPlan>>,
    clips_shown: f64,
    clipped: Option<ClipReport>,
    /// How the lamps can overlap less, and what was done about it.
    lamps: Option<Arc<LampPlan>>,
    lamped: Option<LampReport>,
    /// The undo step the map was at before anything was applied.
    before: u64,
}

#[derive(Default)]
pub(crate) struct AutocaulkWin(Option<Win>);

/// Checks whose window was closed.
pub(crate) type Checks = Vec<Receiver<News>>;

/// What was pressed.
#[derive(Clone, Copy, PartialEq)]
enum Want {
    Analyse,
    Apply,
    Undo,
    Close,
}

/// The textures of the map's brushes that are seen through.
pub(crate) fn see_through(ed: &Editor, textures: &mut Textures) -> std::collections::HashSet<String> {
    let mut names: Vec<String> = Vec::new();
    for rec in &ed.world.brushes.records {
        names.extend(fio_geometry::faces::face_textures(rec));
    }
    // And those a LogicSwap may give them.
    let files = fio_sim::swaps::files(&ed.world).into_iter().flat_map(|(_, files)| files);
    names.extend(files.filter_map(|f| match f {
        fio_sim::swaps::File::Texture(name) => Some(name),
        _ => None,
    }));
    names.sort_unstable();
    names.dedup();
    names.into_iter().filter(|n| textures.has_holes(n)).collect()
}

impl App {
    fn caulk_job(&mut self, ticks: Ticks) -> Job {
        let root = self.root.clone();
        let textures = self.scene.textures.get_or_insert_with(|| Textures::new(&root));
        self.ed.see_through_textures = see_through(&self.ed, textures);
        self.ed.caulk_job_of(ticks.give_back, ticks.selected)
    }

    fn picked_brushes(&self) -> usize {
        self.ed.selection.iter().filter(|o| matches!(o, fio_world::ObjectRef::Brush(_))).count()
    }

    pub(crate) fn open_autocaulk(&mut self) {
        self.whole_world();
        if self.playing() {
            return;
        }
        let ticks = self.autocaulk.0.as_ref().map(|w| w.ticks).unwrap_or_default();
        self.close_autocaulk();
        let job = self.caulk_job(ticks);
        self.autocaulk.0 = Some(Win {
            stage: Stage::Start,
            news: None,
            todo: VecDeque::new(),
            begun: 0,
            due: 0.0,
            plan: None,
            picture: job.picture(),
            shown: None,
            stale: true,
            brushes: job.brushes(),
            selection: job.selection(),
            picked: self.picked_brushes(),
            faces: 0,
            ticks,
            clips: None,
            clips_shown: 0.0,
            clipped: None,
            lamps: None,
            lamped: None,
            before: 0,
        });
        self.request_redraw();
    }

    fn analyse(&mut self) {
        // (Again, for the whole map: the wall moved since is selected now.)
        let whole = self.autocaulk.0.as_ref().is_some_and(|w| !w.selection);
        self.open_autocaulk();
        let Some(mut ticks) = self.autocaulk.0.as_ref().map(|w| w.ticks) else { return };
        ticks.selected &= !whole;
        let job = self.caulk_job(ticks);
        let clips = (ticks.clip && !job.selection()).then(|| self.ed.clip_job());
        let lamps = (ticks.lamps && !job.selection()).then(|| self.ed.lamp_job());
        let Some(w) = self.autocaulk.0.as_mut() else { return };
        let (tx, news) = std::sync::mpsc::channel();
        let ctx = self.egui_ctx.clone();
        std::thread::spawn(move || {
            let tell = teller(&tx, &ctx);
            if let Some(c) = clips {
                tell(News::Clips(Box::new(fio_par::background(|| c.work(&|_| {})))));
            }
            let plan = fio_par::background(|| job.work(&|t| tell(News::Told(t))));
            if let Some(l) = lamps {
                tell(News::Lamps(Box::new(fio_par::background(|| l.work(&plan)))));
            }
            tell(News::Found(Box::new(plan)));
        });
        (w.stage, w.news) = (Stage::Finding, Some(news));
        w.selection = !whole && w.selection;
    }

    /// Escape closes the window, before anything else hears of it.
    pub(crate) fn autocaulk_escape(&mut self, ctx: &egui::Context) {
        let open = self.autocaulk.0.is_some() && !self.playing();
        if open
            && !egui::Popup::is_any_open(ctx)
            && !ctx.egui_wants_keyboard_input()
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            self.close_autocaulk();
        }
    }

    /// (The check goes on: what it finds is put back all the same.)
    fn close_autocaulk(&mut self) {
        if let Some(w) = self.autocaulk.0.take() {
            if let (Stage::Checking(..), Some(news)) = (&w.stage, w.news) {
                self.autocaulk_checks.push(news);
            }
        }
    }

    pub(crate) fn autocaulk_window(&mut self, ctx: &egui::Context) {
        if self.playing() || self.owner.away() {
            return;
        }
        self.autocaulk_checked();
        let Some(mut w) = self.autocaulk.0.take() else { return };
        let checked = w.hear(ctx.input(|i| i.stable_dt) as f64);
        if let Some(c) = checked {
            let report = self.end_autocaulk(*c);
            w.stage = Stage::Over(Some(Box::new(report)), self.ed.revision);
        }
        if matches!(w.stage, Stage::Start) {
            w.picked = self.picked_brushes();
            w.selection = w.picked > 0 && w.ticks.selected;
        }
        if matches!(w.stage, Stage::Finding | Stage::Checking(..)) || w.clips_to_come() {
            ctx.request_repaint();
        }
        let fits = match &w.stage {
            Stage::Found(p) => self.ed.caulk_fits(p),
            Stage::Over(_, then) => self.ed.revision == *then,
            _ => true,
        };
        let picture = w.size();
        let high = w.picture.h > w.picture.w;
        let size = match high {
            true => vec2(picture.x + 16.0 + BESIDE, picture.y.max(UNDER + 40.0)),
            false => vec2(picture.x, picture.y + UNDER + 40.0),
        };
        let (mut open, mut want) = (true, None);
        egui::Window::new("Autocaulk")
            .open(&mut open)
            .default_pos(self.beside_3d(ctx, size))
            .resizable(false)
            .collapsible(false)
            .show_dialog(ctx, |ui| {
                ui.set_width(size.x);
                let mut tell = |w: &mut Win, ui: &mut Ui| {
                    legend(ui);
                    ui.add_space(12.0);
                    want = w.says(ui, fits);
                };
                if high {
                    ui.horizontal_top(|ui| {
                        w.map(ui, picture);
                        ui.add_space(16.0 - ui.spacing().item_spacing.x);
                        ui.vertical(|ui| {
                            ui.set_width(BESIDE);
                            tell(&mut w, ui);
                        });
                    });
                } else {
                    w.map(ui, picture);
                    ui.add_space(8.0);
                    ui.vertical(|ui| {
                        // (It does not jump when there is more to say.)
                        ui.set_min_height(UNDER);
                        tell(&mut w, ui);
                    });
                }
            });
        self.autocaulk.0 = Some(w);
        match want {
            Some(Want::Apply) => self.apply_autocaulk(),
            Some(Want::Analyse) => self.analyse(),
            Some(Want::Undo) => {
                // (The clip brushes and the lamps are steps of their own.)
                let before = self.autocaulk.0.as_ref().map_or(0, |w| w.before);
                for _ in 0..3 {
                    if self.ed.undo_serial() != before {
                        self.edit(Command::Undo);
                    }
                }
                self.close_autocaulk();
            }
            Some(Want::Close) => self.close_autocaulk(),
            None if !open => self.close_autocaulk(),
            None => {}
        }
    }

    fn apply_autocaulk(&mut self) {
        self.sim_home();
        let Some(w) = self.autocaulk.0.as_mut() else { return };
        let Stage::Found(plan) = &w.stage else { return };
        if !self.ed.caulk_fits(plan) {
            return;
        }
        let plan = plan.clone();
        w.before = self.ed.undo_serial();
        if let Some(c) = w.clips.as_ref().filter(|c| c.fits(&self.ed)) {
            w.clipped = Some(self.ed.apply_clipping(c));
        }
        if let Some(l) = &w.lamps {
            w.lamped = Some(self.ed.apply_lamps(l));
        }
        let said: Vec<String> =
            w.clipped.iter().map(|c| c.text()).chain(w.lamped.iter().map(|l| l.text())).collect();
        if !w.ticks.nodraw {
            w.stage = Stage::Over(None, self.ed.revision);
            self.ui.status = said.join(" ");
            said.into_iter().for_each(|s| self.log("Info", s));
            self.request_redraw();
            return;
        }
        let check = self.ed.give_caulk(&plan);
        let (tx, news) = std::sync::mpsc::channel();
        let ctx = self.egui_ctx.clone();
        std::thread::spawn(move || {
            let tell = teller(&tx, &ctx);
            let looked = |n: usize, of: usize| tell(News::Looked(n as f32 / of.max(1) as f32));
            let checked = fio_par::background(|| check.work(&looked));
            tell(News::Checked(Box::new(checked)));
        });
        (w.stage, w.news) = (Stage::Checking(plan, 0.0), Some(news));
        said.into_iter().for_each(|s| self.log("Info", s));
        self.request_redraw();
    }

    fn end_autocaulk(&mut self, checked: Checked) -> Report {
        self.sim_home();
        let report = self.ed.caulk_put_back(checked);
        self.log("Info", report.text());
        self.ui.status = report.text();
        self.request_redraw();
        report
    }

    /// Checks whose window was closed: what they saw is put back too.
    fn autocaulk_checked(&mut self) {
        let mut done = Vec::new();
        self.autocaulk_checks.retain(|news| loop {
            match news.try_recv() {
                Ok(News::Checked(c)) => done.push(c),
                Ok(_) => {}
                Err(e) => break e == std::sync::mpsc::TryRecvError::Empty,
            }
        });
        for c in done {
            self.end_autocaulk(*c);
        }
    }
}

fn teller<'a>(tx: &'a Sender<News>, ctx: &'a egui::Context) -> impl Fn(News) + Sync + 'a {
    let tx = std::sync::Mutex::new(tx.clone());
    move |n| {
        // (Nobody listens any more: the window was closed.)
        let _ = tx.lock().unwrap_or_else(|e| e.into_inner()).send(n);
        ctx.request_repaint();
    }
}

impl Win {
    /// What the thread told since, a frame's worth of it drawn.
    fn hear(&mut self, dt: f64) -> Option<Box<Checked>> {
        while let Some(Ok(n)) = self.news.as_ref().map(|n| n.try_recv()) {
            match n {
                News::Told(t) => self.todo.push_back(t),
                News::Found(p) => self.plan = Some(p),
                News::Clips(p) => self.clips = Some(Arc::from(p)),
                News::Lamps(p) => self.lamps = Some(Arc::from(p)),
                News::Looked(part) => {
                    if let Stage::Checking(_, now) = &mut self.stage {
                        *now = now.max(part);
                    }
                }
                News::Checked(c) => return Some(c),
            }
        }
        if matches!(self.stage, Stage::Found(_)) {
            let all = self.clips.as_ref().map_or(0, |c| c.boxes.len()) as f64;
            self.clips_shown = (self.clips_shown + dt.clamp(0.0, 0.1) * all / CLIPS).min(all);
        }
        // As many pixels as are due by now. The brushes are known at once and
        // the space between them only a while later: they are drawn slower and
        // slower until then, so that it never stands still.
        let dt = dt.clamp(0.0, 0.1);
        let all = self.picture.bits.len() as f64;
        let waits = self.plan.is_none() && self.todo.len() == 1;
        let first = self.todo.front();
        let rate = match first {
            Some(Told::Found { spans, .. }) if waits => {
                let left = (spans.len() - self.begun) as f64 / spans.len().max(1) as f64;
                all * left.min(0.4)
            }
            _ => all * 1.6 / SECONDS,
        };
        self.due = (self.due + rate * dt).min(all * 0.05);
        while let Some(t) = self.todo.front() {
            match t {
                Told::Faces(n) => self.faces = *n,
                Told::Found { inside, spans, .. } => {
                    let bit = if *inside { picture::INSIDE } else { picture::OUTSIDE };
                    while self.begun < spans.len() {
                        if self.due <= 0.0 {
                            return None;
                        }
                        let new = self.picture.mark(&spans[self.begun], bit);
                        self.stale |= new > 0;
                        // (A brush under others is work too.)
                        self.due -= new.max(4) as f64;
                        self.begun += 1;
                    }
                }
            }
            self.begun = 0;
            self.todo.pop_front();
        }
        if let Some(p) = self.plan.take() {
            self.picture = p.picture.clone();
            self.stale = true;
            self.stage = Stage::Found(Arc::from(p));
        }
        None
    }

    fn clips_to_come(&self) -> bool {
        let all = self.clips.as_ref().map_or(0, |c| c.boxes.len()) as f64;
        matches!(self.stage, Stage::Found(_)) && self.clips_shown < all
    }

    /// The clip brushes that are to be seen by now, over the picture at `r`.
    fn draw_clips(&self, ui: &Ui, r: Rect, dots: f32) {
        let Some(c) = &self.clips else { return };
        let line = egui::Stroke::new(1.0 / dots, LINE);
        for b in c.boxes.iter().take(self.clips_shown.ceil() as usize) {
            let at = |p: &fio_math::DVec3| {
                let (x, y) = self.picture.part(p);
                (x * r.width() as f64, y * r.height() as f64)
            };
            let hull = fio_geometry::convex::convex_hull_2d(&b.corners().iter().map(at).collect::<Vec<_>>());
            let mut pts: Vec<_> = hull.iter().map(|(x, y)| r.min + vec2(*x as f32, *y as f32)).collect();
            // (One seen from its thin side is still to be seen.)
            let on = Rect::from_points(&pts);
            if on.width() < 3.0 || on.height() < 3.0 {
                let on = Rect::from_center_size(on.center(), on.size().max(vec2(3.0, 3.0)));
                pts = vec![on.left_top(), on.right_top(), on.right_bottom(), on.left_bottom()];
            }
            // (Seen through: one may lie over a whole room.)
            ui.painter().add(egui::Shape::convex_polygon(pts, CLIP.gamma_multiply(0.45), line));
        }
    }

    /// How large the picture is shown: as wide to high as the map is.
    fn size(&self) -> Vec2 {
        let of = vec2(self.picture.w.max(1) as f32, self.picture.h.max(1) as f32);
        let room = if of.y > of.x { HIGH } else { WIDE };
        let size = of * (room.x / of.x).min(room.y / of.y);
        // (What is said under it needs its room.)
        vec2(size.x.max(if of.y > of.x { 0.0 } else { WIDE.x }), size.y).ceil()
    }

    fn map(&mut self, ui: &mut Ui, size: Vec2) {
        let (all, _) = ui.allocate_exact_size(size, Sense::hover());
        let of = vec2(self.picture.w as f32, self.picture.h as f32);
        let dots = ui.ctx().pixels_per_point();
        let shown = (of * (size.x / of.x).min(size.y / of.y) * dots).round().max(vec2(1.0, 1.0));
        let r = Rect::from_center_size(all.center(), shown / dots);
        // (Pixel on pixel, or the line would not be sharp.)
        let r = r.translate((r.min.to_vec2() * dots).round() / dots - r.min.to_vec2());
        let nothing = qt::p().backdrop;
        ui.painter().rect_filled(all, 0.0, nothing);
        let shown = [shown.x as usize, shown.y as usize];
        if self.stale || self.shown.as_ref().is_none_or(|t| t.resolution() != shown) {
            let rgb = |c: Color32| [c.r(), c.g(), c.b()];
            let colours = [INSIDE, OUTSIDE, LINE, nothing].map(rgb);
            let pixels = self.picture.drawn(shown, THICK as f64, colours);
            let pixels = pixels.into_iter().map(|[r, g, b]| Color32::from_rgb(r, g, b)).collect();
            let img = egui::ColorImage::new(shown, pixels);
            let how = egui::TextureOptions::LINEAR;
            match self.shown.as_mut() {
                Some(t) => t.set(img, how),
                None => self.shown = Some(ui.ctx().load_texture("autocaulk", img, how)),
            }
            self.stale = false;
        }
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        if let Some(t) = &self.shown {
            ui.painter().image(t.id(), r, uv, Color32::WHITE);
        }
        self.draw_clips(ui, r, dots);
        let frame = egui::Stroke::new(THICK / dots, LINE);
        ui.painter().rect_stroke(r, 0.0, frame, egui::StrokeKind::Inside);
        if matches!(self.stage, Stage::Start) {
            let (at, f) = (egui::Align2::CENTER_CENTER, egui::TextStyle::Body.resolve(ui.style()));
            let text = match self.picture.from_the_side() {
                true => "The map's shape appears here, seen from the side",
                false => "The map's shape appears here, seen from above",
            };
            // (In as many lines as it needs.)
            let job = |ui: &Ui| ui.painter().layout(text.to_string(), f, qt::p().dim, size.x - 32.0);
            let text = job(ui);
            ui.painter().galley(at.anchor_size(all.center(), text.size()).min, text, qt::p().dim);
        }
    }

    /// What it does or found, and the buttons there are for that.
    fn says(&mut self, ui: &mut Ui, fits: bool) -> Option<Want> {
        let mut want = None;
        match &self.stage {
            Stage::Start => {
                says(ui, "Finds the inside of the map. What is it to do there?");
                ui.add_space(6.0);
                ui.scope(|ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    self.choices(ui);
                });
                ui.add_space(6.0);
                note(ui, "Nothing is changed before you have seen what it found.");
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let any = self.ticks.any(self.selection);
                    let analyse = ui.add_enabled_ui(any, |ui| button(ui, "Analyse map", true)).inner;
                    if analyse
                        .on_hover_text(
                            "Draws the shape of the map as it is found, for example a room with a Player Start in it \
                             in green. Holes in the walls do not matter.",
                        )
                        .on_disabled_hover_text("Tick what Autocaulk is to do first")
                        .clicked()
                    {
                        want = Some(Want::Analyse);
                    }
                    if button(ui, "Cancel", false).clicked() {
                        want = Some(Want::Close);
                    }
                });
            }
            Stage::Finding => {
                let now = match self.faces {
                    0 if self.ticks.clip && !self.selection && self.clips.is_none() => {
                        "Finding small brushes a clip brush can stand for".to_string()
                    }
                    0 => format!("Finding inside and outside between {}", count(self.brushes, "brush", "brushes")),
                    n => format!("Looking which of {} can be seen", count(n, "face", "faces")),
                };
                says(ui, RichText::new(now).strong());
                note(ui, "Nothing in the map is changed yet.");
                ui.add_space(10.0);
                if button(ui, "Cancel", false).clicked() {
                    want = Some(Want::Close);
                }
            }
            Stage::Found(plan) => {
                let r = &plan.report;
                if self.ticks.nodraw {
                    findings(ui, r);
                }
                let clips = self.clips.as_ref().map_or(0, |c| c.boxes.len());
                if let Some(c) = &self.clips {
                    clipping(ui, &c.report, false);
                }
                let lamps = self.lamps.as_ref().map_or(0, |l| l.report.changed);
                if let Some(l) = &self.lamps {
                    lighting(ui, &l.report, false);
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let n = r.applied();
                    let hide = format!("Apply nodraw ({})", count(n, "face", "faces"));
                    let nodraw = match (n, r.given_back) {
                        _ if !self.ticks.nodraw => None,
                        (0, 0) => None,
                        (0, b) => Some(format!("Give {} a texture back", count(b, "face", "faces"))),
                        _ => Some(hide),
                    };
                    let clip = (clips > 0).then(|| format!("Add {}", count(clips, "clip brush", "clip brushes")));
                    let lamp = (lamps > 0).then(|| format!("Change {}", count(lamps, "lamp", "lamps")));
                    let apply = match [nodraw, clip, lamp].map(|a| a.into_iter().collect::<Vec<_>>()).concat() {
                        a if a.len() > 1 => Some(format!("Apply all {}", a.len())),
                        a => a.into_iter().next(),
                    };
                    if !fits {
                        if button(ui, "Analyse again", true)
                            .on_hover_text("The map was changed since, for example a wall was moved")
                            .clicked()
                        {
                            want = Some(Want::Analyse);
                        }
                    } else if apply.is_some()
                        && button(ui, apply.as_deref().unwrap_or_default(), true)
                            .on_hover_text(match self.ticks.nodraw {
                                true => {
                                    "These faces are no longer drawn, for example the back of a wall that looks out \
                                     into the void. Shadows stay as they are. Then Fio looks for them from all over \
                                     the inside, and any that can be seen gets its texture back."
                                }
                                false => "Changes the map as it says above. Undo takes it back.",
                            })
                            .clicked()
                    {
                        want = Some(Want::Apply);
                    }
                    if button(ui, if apply.is_some() { "Cancel" } else { "Close" }, false).clicked() {
                        want = Some(Want::Close);
                    }
                });
            }
            Stage::Checking(plan, part) => {
                let n = count(plan.report.applied(), "face", "faces");
                let now = format!("Checking that none of {n} can be seen: {:.0}%", part * 100.0);
                says(ui, RichText::new(now).strong());
                note(ui, "Fio looks from all over the inside. A face that can be seen gets its texture back.");
                ui.add_space(8.0);
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 6.0), Sense::hover());
                ui.painter().rect_filled(r, 0.0, qt::p().field);
                let done = Rect::from_min_size(r.min, vec2(r.width() * part, r.height()));
                ui.painter().rect_filled(done, 0.0, INSIDE);
            }
            Stage::Over(r, _) => {
                if let Some(r) = r {
                    over(ui, r);
                }
                if let Some(c) = &self.clipped {
                    clipping(ui, c, true);
                }
                if let Some(l) = &self.lamped {
                    lighting(ui, l, true);
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if button(ui, "Close", true).clicked() {
                        want = Some(Want::Close);
                    }
                    if fits
                        && (r.as_ref().is_some_and(|r| r.applied() + r.given_back > 0)
                            || self.clipped.as_ref().is_some_and(|c| c.made > 0)
                            || self.lamped.as_ref().is_some_and(|l| l.changed > 0))
                        && button(ui, "Undo", false)
                            .on_hover_text("Every face and brush as it was before, for example if a wall looks wrong now")
                            .clicked()
                    {
                        want = Some(Want::Undo);
                    }
                });
            }
        }
        want
    }

    /// Everything there is to choose, a tick each.
    fn choices(&mut self, ui: &mut Ui) {
        let (t, whole) = (&mut self.ticks, !self.selection);
        ui.checkbox(&mut t.nodraw, "Hide faces nobody can see").on_hover_text(
            "Puts nodraw on every face nobody in the map can see, for example the back of a wall that looks out into \
             the void. Untick it for clip brushes or lamps alone.",
        );
        ui.indent("give back", |ui| {
            ui.add_enabled(t.nodraw, egui::Checkbox::new(&mut t.give_back, "Give inside faces a texture back"))
                .on_hover_text(
                    "A face that has nodraw already but looks at the inside gets the texture most of its brush has, \
                     for example a floor that was hidden by mistake. Brushes with nodraw all over stay as they are.",
                )
                .on_disabled_hover_text("Part of hiding faces: tick that first");
        });
        let only = "Only for the whole map: untick 'Only the selected brushes', or select nothing";
        ui.add_enabled(whole, egui::Checkbox::new(&mut t.clip, "Add collision clip brushes"))
            .on_hover_text(
                "Groups of small brushes that stand close together get one plain clip brush over them, for example \
                 five pipes along a wall, and no longer have a collision of their own. Players and monsters are \
                 stopped as before and no way gets shut. Shots go through a clip brush, so walls and big blocks keep \
                 their collision. It is an undo step of its own.",
            )
            .on_disabled_hover_text(only);
        ui.add_enabled(whole, egui::Checkbox::new(&mut t.lamps, "Same light with less overlap"))
            .on_hover_text(
                "Lamps get a smaller Radius and, where it is needed, a higher Intensity, so that fewer of them reach \
                 one place and every surface stays as bright as it was. Example: a hall under nine big lamps. Most of \
                 what a lamp costs is the outer half of its reach, where it gives next to no light. Lamps that cast \
                 shadows, move, have a cookie, are off or are switched by something stay as they are. It is an undo \
                 step of its own.",
            )
            .on_disabled_hover_text(only);
        let text = match self.picked {
            0 => "Only the selected brushes".to_string(),
            n => format!("Only the selected brushes ({})", number(n)),
        };
        // (With nothing selected it is the whole map, whatever was ticked.)
        let mut none = false;
        let on = if self.picked > 0 { &mut t.selected } else { &mut none };
        ui.add_enabled(self.picked > 0, egui::Checkbox::new(on, text))
            .on_hover_text("Faces of other brushes stay as they are, for example to do one new room again")
            .on_disabled_hover_text("Select brushes first, for example those of one room");
    }
}

fn legend(ui: &mut Ui) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let mut one = |c: Color32, text: &str, tip: &str| {
            let (r, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
            ui.painter().rect_filled(r, 0.0, c);
            ui.label(text).on_hover_text(tip);
            ui.add_space(14.0);
        };
        one(INSIDE, "Inside", "Where players can be or look, for example a room with a Player Start in it and all it leads to");
        one(OUTSIDE, "Outside", "Everything else, for example the void round the map and the walls themselves");
    });
}

/// What fits no line goes on in the next.
fn says(ui: &mut Ui, text: impl Into<egui::WidgetText>) {
    ui.add(egui::Label::new(text).wrap());
}

fn count(n: usize, one: &str, many: &str) -> String {
    format!("{} {}", number(n), if n == 1 { one } else { many })
}

/// A number, and what it is of.
fn line(ui: &mut Ui, n: usize, c: Color32, text: &str) {
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(64.0, 20.0), Sense::hover());
        let f = qt::bold(ui);
        ui.painter().text(r.right_center(), egui::Align2::RIGHT_CENTER, number(n), f, c);
        ui.label(text);
    });
}

fn findings(ui: &mut Ui, r: &Report) {
    let look = |n: usize, one: &'static str, many: &'static str| if n == 1 { one } else { many };
    line(
        ui,
        r.void,
        qt::p().text,
        &format!("{} out into the void", look(r.void, "face looks", "faces look")),
    );
    line(
        ui,
        r.covered,
        qt::p().text,
        &format!("{} covered by other brushes", look(r.covered, "face is", "faces are")),
    );
    line(
        ui,
        r.already,
        qt::p().dim,
        &format!("{} nodraw or caulk already", look(r.already, "face has", "faces have")),
    );
    if r.given_back > 0 {
        let text = look(r.given_back, "nodraw face of the inside gets", "nodraw faces of the inside get");
        line(ui, r.given_back, qt::p().text, &format!("{text} a texture back"));
    }
    if r.selection {
        note(ui, "Only of the selected brushes.");
    }
    if r.unsure > 0 {
        let n = count(r.unsure, "face", "faces");
        note(ui, &format!("The picture and the rooms disagree about {n}. Applying settles it by looking."));
    }
    let text = match &r.leak {
        _ if r.no_room => "There is nobody in the map and no room, so faces to the void are left alone.",
        Some(l) if l.open => {
            "The map is open to the sky, so a face to the void goes only if all of the inside is behind it."
        }
        _ => return,
    };
    ui.add_space(4.0);
    note(ui, text);
}

fn over(ui: &mut Ui, r: &Report) {
    let (one, many) = ("face is no longer drawn", "faces are no longer drawn");
    line(ui, r.applied(), INSIDE, if r.applied() == 1 { one } else { many });
    if r.put_back > 0 {
        line(ui, r.put_back, qt::p().text, "could be seen, and got their texture back");
    }
    if r.given_back > 0 {
        line(ui, r.given_back, qt::p().text, "with nodraw before got a texture back");
    }
    ui.add_space(4.0);
    let from = count(r.places, "place", "places");
    let (text, colour) = match &r.seen_at {
        Some((at, name)) => (
            format!(
                "Checked from {from}: {} can still be seen, one at {:.0}, {:.0}, {:.0} on {name}.",
                count(r.seen, "nodraw face", "nodraw faces"),
                at.x,
                at.y,
                at.z
            ),
            qt::p().text,
        ),
        None => (format!("Checked from {from}: none of these faces can be seen."), INSIDE),
    };
    says(ui, RichText::new(text).color(colour).strong());
    if let Some((at, name)) = &r.bare_at {
        note(
            ui,
            &format!(
                "{} had nodraw or caulk before and can be seen from inside, one at {:.0}, {:.0}, {:.0} on {name}. They look out into the void, or their brush has no texture, so they were left as they were.",
                count(r.bare, "face", "faces"),
                at.x,
                at.y,
                at.z
            ),
        );
    }
    note(
        ui,
        &format!("Triangles drawn: {} before, {} now.", number(r.triangles.0), number(r.triangles.1)),
    );
}

/// What the clip brushes stand for.
fn clipping(ui: &mut Ui, r: &ClipReport, done: bool) {
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        let (at, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
        ui.painter().rect(at, 0.0, CLIP, egui::Stroke::new(1.0, LINE), egui::StrokeKind::Inside);
        ui.label(RichText::new("Clipping").strong());
    });
    if r.made == 0 {
        note(ui, "Nothing to simplify: no small brushes stand close enough together.");
        return;
    }
    let what = if r.made == 1 { "clip brush for" } else { "clip brushes for" };
    let what = format!("{what} {}", count(r.covered, "small brush", "small brushes"));
    line(ui, r.made, qt::p().text, &what);
    let text = format!(
        "Solid brushes: {} before, {} {}. Ways checked: {}, changed: {}.",
        number(r.solid.0),
        number(r.solid.1),
        if done { "now" } else { "then" },
        number(r.ways),
        number(r.changed)
    );
    note(ui, &text);
}

/// How far the lamps overlap.
fn lighting(ui: &mut Ui, r: &LampReport, done: bool) {
    ui.add_space(6.0);
    ui.label(RichText::new("Same light with less overlap").strong());
    if r.changed == 0 {
        note(ui, "No lamp to change: none can reach less far and give the same light.");
        return;
    }
    let text = format!(
        "{} {}. On average {:.1} lamps reach a place {}, {:.1} before. The light differs by {:.1}% on average.",
        count(r.changed, "lamp", "lamps"),
        if done { "changed" } else { "to change" },
        r.reach.1,
        if done { "now" } else { "then" },
        r.reach.0,
        r.differs.0 * 100.0
    );
    note(ui, &text);
}

/// `--autocaulk IN.json OUT.json`, with `--clip` collision clip brushes too,
/// and with `--lamps` the same light with less overlap:
/// no window; what was done, a line each.
pub(crate) fn headless(args: &[String]) -> Option<Result<Vec<String>, String>> {
    let i = args.iter().position(|a| a == "--autocaulk")?;
    let (Some(from), Some(to)) = (args.get(i + 1), args.get(i + 2)) else {
        return Some(Err("--autocaulk needs a map and where to save it: --autocaulk in.json out.json".into()));
    };
    let run = || {
        let begun = std::time::Instant::now();
        let root = fio_sim::assets::default_project_root();
        let mut ed = Editor::open(
            std::path::Path::new(from),
            fio_editor::default_registry(Some(&root)),
            crate::new_context(),
        )
        .map_err(|e| format!("{from}: {e}"))?;
        ed.see_through_textures = see_through(&ed, &mut Textures::new(&root));
        let clip = args.iter().any(|a| a == "--clip").then(|| {
            let plan = Arc::new(ed.clip_job().work(&|_| {}));
            ed.apply_clipping(&plan)
        });
        let plan = Arc::new(ed.caulk_job().work(&|_| {}));
        let lamps = args.iter().any(|a| a == "--lamps").then(|| {
            let lamps = Arc::new(ed.lamp_job().work(&plan));
            ed.apply_lamps(&lamps)
        });
        let r = ed.apply_caulk(&plan);
        ed.save_as(std::path::Path::new(to)).map_err(|e| format!("{to}: {e}"))?;
        let mut lines = vec![
            r.text(),
            format!(
                "Before: {} faces with nodraw or caulk, {} triangles drawn. After: {} faces, {} triangles.",
                r.already,
                r.triangles.0,
                r.already + r.applied(),
                r.triangles.1
            ),
        ];
        lines.extend(clip.map(|c| c.text()));
        lines.extend(lamps.map(|l| l.text()));
        lines.push(format!("{to} written, {:.1} s", begun.elapsed().as_secs_f64()));
        Ok(lines)
    };
    Some(run())
}
