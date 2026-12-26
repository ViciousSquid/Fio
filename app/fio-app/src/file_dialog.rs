//! The Open and Save dialogs (Python's are Qt's `QFileDialog`): any folder
//! on the disk, the places people keep things, a kind of file, a filter,
//! a new folder, and the question before a file is replaced. A folder is
//! read on a worker, so a slow or a very full one never holds a frame.

use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use egui::{vec2, Align, Key, Layout, RichText};

use crate::qt::ShowDialog;

const SIZE: egui::Vec2 = vec2(720.0, 470.0);
const PLACES: f32 = 150.0;

/// One of the kinds of file offered (`"JSON Files (*.json)"`). No
/// extensions: every file.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FileKind {
    pub label: &'static str,
    /// Lower case, without the dot; the first is added to a name saved
    /// without one.
    pub extensions: &'static [&'static str],
}

impl FileKind {
    fn takes(&self, name: &str) -> bool {
        let lower = name.to_lowercase();
        self.extensions.is_empty()
            || self.extensions.iter().any(|e| {
                lower
                    .strip_suffix(e)
                    .is_some_and(|stem| stem.ends_with('.'))
            })
    }

    fn shown(&self) -> String {
        let exts: Vec<String> = self.extensions.iter().map(|e| format!("*.{e}")).collect();
        format!(
            "{} ({})",
            self.label,
            if exts.is_empty() {
                "*".into()
            } else {
                exts.join(" ")
            }
        )
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Entry {
    name: String,
    folder: bool,
    size: u64,
    changed: Option<SystemTime>,
}

type Listing = Arc<Mutex<Option<Result<Vec<Entry>, String>>>>;

/// What the person did.
#[derive(Debug, PartialEq)]
pub enum Answer {
    Cancelled,
    /// The file, and which of the kinds was picked.
    Chosen(PathBuf, usize),
}

/// What a name typed stands for.
#[derive(Debug, PartialEq)]
enum Named {
    Nothing,
    Folder(PathBuf),
    File(PathBuf),
    /// Saving over a file that is there: ask.
    Replace(PathBuf),
    Refused(String),
}

pub struct FileDialog {
    title: String,
    saving: bool,
    kinds: Vec<FileKind>,
    kind: usize,
    folder: PathBuf,
    /// The folder as shown, and as it is being typed over.
    folder_text: String,
    name: String,
    filter: String,
    hidden: bool,
    listing: Option<Listing>,
    /// Folders before this one (the Back button).
    back: Vec<PathBuf>,
    places: Vec<(String, PathBuf)>,
    new_folder: Option<String>,
    replace: Option<PathBuf>,
    error: String,
    opened: bool,
    /// The row to bring into view after an arrow key.
    follow: bool,
}

impl FileDialog {
    #[cfg(test)]
    pub fn begins_in(&self) -> &Path {
        &self.folder
    }

    /// Open a file, starting in `folder`.
    pub fn open(
        title: &str,
        folder: &Path,
        kinds: &[FileKind],
        places: Vec<(String, PathBuf)>,
    ) -> FileDialog {
        Self::new(title, folder, "", kinds, places, false)
    }

    /// Save as `file`, unless told otherwise.
    pub fn save(
        title: &str,
        file: &Path,
        kinds: &[FileKind],
        places: Vec<(String, PathBuf)>,
    ) -> FileDialog {
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        Self::new(
            title,
            file.parent().unwrap_or(file),
            &name,
            kinds,
            places,
            true,
        )
    }

    fn new(
        title: &str,
        folder: &Path,
        name: &str,
        kinds: &[FileKind],
        mut places: Vec<(String, PathBuf)>,
        saving: bool,
    ) -> FileDialog {
        places.extend(usual_places());
        let mut seen: Vec<PathBuf> = Vec::new();
        places.retain(|(_, p)| {
            let new = !seen.contains(p);
            seen.push(p.clone());
            new
        });
        let mut folder =
            tidy(&std::path::absolute(folder).unwrap_or_else(|_| folder.to_path_buf()));
        while !folder.is_dir() && folder.pop() {}
        FileDialog {
            title: title.into(),
            saving,
            kinds: kinds.to_vec(),
            kind: 0,
            folder_text: folder.to_string_lossy().into(),
            folder,
            name: name.into(),
            filter: String::new(),
            hidden: false,
            listing: None,
            back: Vec::new(),
            places,
            new_folder: None,
            replace: None,
            error: String::new(),
            opened: false,
            follow: false,
        }
    }

    /// The kind picked at first.
    pub fn with_kind(mut self, kind: usize) -> FileDialog {
        self.kind = kind.min(self.kinds.len().saturating_sub(1));
        self
    }

    /// The kind picked now.
    pub fn kind(&self) -> usize {
        self.kind
    }

    #[cfg(test)]
    pub fn kinds(&self) -> &[FileKind] {
        &self.kinds
    }

    #[cfg(test)]
    fn folder(&self) -> &Path {
        &self.folder
    }

    fn go(&mut self, folder: PathBuf) {
        if folder != self.folder {
            self.back.push(std::mem::replace(&mut self.folder, folder));
        }
        self.arrived();
    }

    fn arrived(&mut self) {
        self.folder_text = self.folder.to_string_lossy().into();
        self.listing = None;
        self.filter.clear();
        self.error.clear();
        if !self.saving {
            self.name.clear();
        }
    }

    /// The folder's files, read by a worker the first time.
    fn listing(&mut self, ctx: &egui::Context) -> Listing {
        self.listing
            .get_or_insert_with(|| {
                let out = Listing::default();
                let (to, folder, ctx) = (out.clone(), self.folder.clone(), ctx.clone());
                std::thread::spawn(move || {
                    let read = read_folder(&folder);
                    *to.lock().unwrap() = Some(read);
                    ctx.request_repaint();
                });
                out
            })
            .clone()
    }

    /// What `name` stands for, in the folder shown.
    fn named(&self, name: &str) -> Named {
        let name = name.trim();
        if name.is_empty() {
            return Named::Nothing;
        }
        let mut path = tidy(&self.folder.join(from_home(name)));
        if path.is_dir() {
            return Named::Folder(path);
        }
        if !self.saving {
            // A name typed without its extension.
            if !fio_format::pack_maps::is_file(&path) {
                let full = self
                    .kinds
                    .get(self.kind)
                    .into_iter()
                    .flat_map(|k| k.extensions);
                match full
                    .map(|e| with_extension(&path, e))
                    .find(|p| fio_format::pack_maps::is_file(p))
                {
                    Some(p) => path = p,
                    None => return Named::Refused(format!("There is no file {}", path.display())),
                }
            }
            return Named::File(path);
        }
        if path.extension().is_none() {
            if let Some(e) = self.kinds.get(self.kind).and_then(|k| k.extensions.first()) {
                path = with_extension(&path, e);
            }
        }
        match path.parent() {
            Some(p) if p.is_dir() => {}
            _ => {
                return Named::Refused(format!(
                    "There is no folder {}",
                    path.parent().unwrap_or(&path).display()
                ))
            }
        }
        if path.is_dir() {
            Named::Refused(format!("{} is a folder", path.display()))
        } else if path.exists() {
            Named::Replace(path)
        } else {
            Named::File(path)
        }
    }

    fn submit(&mut self, name: &str) -> Option<Answer> {
        self.error.clear();
        match self.named(name) {
            Named::Nothing => {}
            Named::Folder(p) => self.go(p),
            Named::File(p) => return Some(Answer::Chosen(p, self.kind)),
            Named::Replace(p) => self.replace = Some(p),
            Named::Refused(why) => self.error = why,
        }
        None
    }

    /// Draw it; the answer, once there is one.
    pub fn show(&mut self, ctx: &egui::Context) -> Option<Answer> {
        let mut answer = None;
        let mut open = true;
        let id = egui::Id::unique("file-dialog");
        egui::Window::new(self.title.clone())
            .id(id)
            .open(&mut open)
            .collapsible(false)
            .default_size(SIZE)
            .default_pos(ctx.content_rect().center() - SIZE * 0.5)
            .show_dialog(ctx, |ui| answer = self.contents(ui));
        if !open {
            answer = Some(Answer::Cancelled);
        }
        answer
    }

    /// The parts are placed in what the window gives: none of them can make
    /// it grow.
    fn contents(&mut self, ui: &mut egui::Ui) -> Option<Answer> {
        // Escape leaves the innermost thing first.
        let inner = self.new_folder.is_some() || self.replace.is_some();
        let all = ui.available_rect_before_wrap();
        ui.allocate_rect(all, egui::Sense::hover());
        let row = ui.spacing().interact_size.y + ui.spacing().item_spacing.y;
        let head =
            all.with_max_y(all.min.y + row * if self.new_folder.is_some() { 2.0 } else { 1.0 });
        let foot = all.with_min_y(all.max.y - row * if self.error.is_empty() { 2.0 } else { 3.0 });
        let mid = egui::Rect::from_min_max(
            egui::pos2(all.min.x, head.max.y + 6.0),
            egui::pos2(all.max.x, foot.min.y - 8.0),
        );
        let line = egui::Stroke::new(1.0, crate::qt::p().border);
        ui.painter().hline(all.x_range(), mid.min.y - 5.0, line);
        ui.painter().hline(all.x_range(), mid.max.y + 3.0, line);
        ui.painter()
            .vline(all.min.x + PLACES + 5.0, mid.y_range(), line);
        let part = |rect| egui::UiBuilder::new().max_rect(rect);
        ui.scope_builder(part(head), |ui| self.head(ui));
        let places = mid.with_max_x(mid.min.x + PLACES);
        ui.scope_builder(
            part(places).layout(Layout::top_down_justified(Align::Min)),
            |ui| self.places(ui),
        );
        let listing = self.listing(ui.ctx());
        let list = mid.with_min_x(places.max.x + 11.0);
        let opened = ui
            .scope_builder(part(list), |ui| self.files(ui, &listing))
            .inner;
        let answer = ui.scope_builder(part(foot), |ui| self.foot(ui)).inner;
        let answer = opened.or(answer);
        if answer.is_none() && !inner && ui.input(|i| i.key_pressed(Key::Escape)) {
            return Some(Answer::Cancelled);
        }
        answer
    }

    fn head(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if ui
                .add_enabled(!self.back.is_empty(), egui::Button::new("Back"))
                .clicked()
            {
                self.folder = self.back.pop().unwrap();
                self.arrived();
            }
            let up = self.folder.parent().map(Path::to_path_buf);
            if ui
                .add_enabled(up.is_some(), egui::Button::new("Up"))
                .clicked()
            {
                self.go(up.unwrap());
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("New Folder").clicked() {
                    self.new_folder = Some(String::new());
                }
                let r = ui.add(
                    egui::TextEdit::singleline(&mut self.folder_text)
                        .desired_width(ui.available_width()),
                );
                if r.lost_focus() {
                    let typed = tidy(&self.folder.join(from_home(self.folder_text.trim())));
                    if typed.is_dir() {
                        self.go(typed);
                    } else if ui.input(|i| i.key_pressed(Key::Enter)) {
                        self.error = format!("There is no folder {}", typed.display());
                    } else {
                        self.folder_text = self.folder.to_string_lossy().into();
                    }
                }
            });
        });
        if let Some(name) = &mut self.new_folder {
            let (mut make, mut drop) = (false, false);
            ui.horizontal(|ui| {
                ui.label("New folder:");
                let r = ui.add(egui::TextEdit::singleline(name).desired_width(240.0));
                if ui.memory(|m| m.focused().is_none()) && !r.lost_focus() {
                    r.request_focus();
                }
                make = ui.button("Make").clicked()
                    || (r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)));
                drop = ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape));
            });
            if make && !name.trim().is_empty() {
                let path = self.folder.join(name.trim());
                match std::fs::create_dir_all(&path) {
                    Ok(()) => self.go(path),
                    Err(e) => self.error = format!("Could not make the folder: {e}"),
                }
                self.new_folder = None;
            } else if drop {
                self.new_folder = None;
            }
        }
    }

    fn places(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical()
            .id_salt("places")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let mut to = None;
                for (name, path) in &self.places {
                    let r = ui.add(egui::Button::selectable(*path == self.folder, name).truncate());
                    if r.on_hover_text(path.to_string_lossy()).clicked() {
                        to = Some(path.clone());
                    }
                }
                if let Some(p) = to {
                    self.go(p);
                }
            });
    }

    fn foot(&mut self, ui: &mut egui::Ui) -> Option<Answer> {
        let mut answer = None;
        ui.horizontal(|ui| {
            ui.label("File name:");
            let r = ui.add(
                egui::TextEdit::singleline(&mut self.name).desired_width(ui.available_width()),
            );
            if !std::mem::replace(&mut self.opened, true) {
                r.request_focus();
            }
            if r.changed() {
                self.replace = None;
            }
            if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                let name = self.name.clone();
                answer = self.submit(&name);
                r.request_focus();
            }
        });
        if !self.error.is_empty() {
            ui.colored_label(ui.visuals().error_fg_color, &self.error);
        }
        if let Some(path) = self.replace.clone() {
            ui.horizontal(|ui| {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                ui.label(
                    RichText::new(format!("{name} already exists. Do you want to replace it?"))
                        .strong(),
                );
                if ui.button("Replace").clicked() {
                    answer = Some(Answer::Chosen(path.clone(), self.kind));
                }
                if ui.button("Keep it").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                    self.replace = None;
                }
            });
            return answer;
        }
        ui.horizontal(|ui| {
            let shown: Vec<String> = self.kinds.iter().map(FileKind::shown).collect();
            egui::ComboBox::from_id_salt("kind")
                .width(190.0)
                .truncate()
                .selected_text(shown.get(self.kind).map_or("", |s| s))
                .show_ui(ui, |ui| {
                    for (i, s) in shown.iter().enumerate() {
                        ui.selectable_value(&mut self.kind, i, s);
                    }
                });
            ui.add(
                egui::TextEdit::singleline(&mut self.filter)
                    .hint_text("Filter by name")
                    .desired_width(130.0),
            );
            ui.checkbox(&mut self.hidden, "Hidden files");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Cancel").clicked() {
                    answer = Some(Answer::Cancelled);
                }
                let verb = if self.saving { "Save" } else { "Open" };
                if ui
                    .add_enabled(!self.name.trim().is_empty(), egui::Button::new(verb))
                    .clicked()
                {
                    let name = self.name.clone();
                    answer = self.submit(&name);
                }
            });
        });
        answer
    }

    /// The folder's rows, only those in view laid out.
    fn files(&mut self, ui: &mut egui::Ui, listing: &Listing) -> Option<Answer> {
        let held = listing.lock().unwrap();
        let all = match &*held {
            None => {
                ui.weak("Reading the folder\u{2026}");
                return None;
            }
            Some(Err(e)) => {
                ui.colored_label(
                    ui.visuals().error_fg_color,
                    format!("This folder cannot be read: {e}"),
                );
                return None;
            }
            Some(Ok(all)) => all,
        };
        let kind = self.kinds.get(self.kind).copied();
        let filter = self.filter.to_lowercase();
        let shown: Vec<&Entry> = all
            .iter()
            .filter(|e| self.hidden || !e.name.starts_with('.'))
            .filter(|e| e.folder || kind.is_none_or(|k| k.takes(&e.name)))
            .filter(|e| filter.is_empty() || e.name.to_lowercase().contains(&filter))
            .collect();
        if shown.is_empty() {
            ui.weak(if all.is_empty() {
                "This folder is empty."
            } else {
                "Nothing of this kind here."
            });
        }
        let mut at = shown.iter().position(|e| e.name == self.name);
        let step = ui.input(|i| {
            i.key_pressed(Key::ArrowDown) as isize - i.key_pressed(Key::ArrowUp) as isize
        });
        if step != 0 && !shown.is_empty() {
            let next = at.map_or(0, |i| {
                (i as isize + step).clamp(0, shown.len() as isize - 1) as usize
            });
            at = Some(next);
            self.name = shown[next].name.clone();
            self.follow = true;
        }
        let row = ui.spacing().interact_size.y;
        let gap = ui.spacing().item_spacing.y;
        let mut area = egui::ScrollArea::vertical()
            .id_salt(("files", &self.folder))
            .auto_shrink([false, false]);
        if let Some(i) = at.filter(|_| std::mem::take(&mut self.follow)) {
            area = area.vertical_scroll_offset(
                ((i as f32 + 0.5) * (row + gap) - ui.available_height() * 0.5).max(0.0),
            );
        }
        let now = SystemTime::now();
        let mut open = None;
        area.show_rows(ui, row, shown.len(), |ui, rows| {
            for i in rows {
                let e = shown[i];
                ui.horizontal(|ui| {
                    let wide = ui.available_width();
                    let name = if e.folder {
                        format!("{}/", e.name)
                    } else {
                        e.name.clone()
                    };
                    let text = if e.folder {
                        RichText::new(name).strong()
                    } else {
                        RichText::new(name)
                    };
                    let r = ui.add_sized(
                        vec2((wide - 210.0).max(80.0), row),
                        egui::Button::selectable(at == Some(i), text)
                            .truncate()
                            .right_text(""),
                    );
                    if !e.folder {
                        ui.add_sized(
                            vec2(65.0, row),
                            egui::Label::new(RichText::new(size_text(e.size)).weak()),
                        );
                    } else {
                        ui.add_space(65.0 + ui.spacing().item_spacing.x);
                    }
                    if let Some(age) = e.changed.and_then(|t| now.duration_since(t).ok()) {
                        ui.weak(age_text(age.as_secs()));
                    }
                    if r.clicked() {
                        self.name = e.name.clone();
                        self.replace = None;
                    }
                    if r.double_clicked() {
                        open = Some(e.name.clone());
                    }
                });
            }
        });
        drop(held);
        open.and_then(|name| self.submit(&name))
    }
}

/// What `folder` holds, the maps packs have there among it.
fn read_folder(folder: &Path) -> Result<Vec<Entry>, String> {
    let mut out: Vec<Entry> = std::fs::read_dir(folder)
        .map_err(|e| e.to_string())?
        .flatten()
        .filter_map(|e| {
            // Through a link: what it leads to.
            let m = std::fs::metadata(e.path()).ok()?;
            Some(Entry {
                name: e.file_name().to_string_lossy().into(),
                folder: m.is_dir(),
                size: m.len(),
                changed: m.modified().ok(),
            })
        })
        .collect();
    out.extend(
        fio_format::pack_maps::in_folder(folder)
            .into_iter()
            .filter_map(|name| {
                let (size, changed) = fio_format::pack_maps::size_and_time(&folder.join(&name))?;
                Some(Entry {
                    name,
                    folder: false,
                    size,
                    changed,
                })
            }),
    );
    out.sort_by_cached_key(|e| (!e.folder, e.name.to_lowercase(), e.name.clone()));
    Ok(out)
}

/// Home, Desktop, Documents, Downloads, and the disks.
fn usual_places() -> Vec<(String, PathBuf)> {
    let mut out: Vec<(String, PathBuf)> = Vec::new();
    for (name, dir) in [
        ("Home", dirs::home_dir()),
        ("Desktop", dirs::desktop_dir()),
        ("Documents", dirs::document_dir()),
        ("Downloads", dirs::download_dir()),
    ] {
        out.extend(dir.filter(|d| d.is_dir()).map(|d| (name.to_string(), d)));
    }
    if cfg!(windows) {
        for letter in 'A'..='Z' {
            let drive = PathBuf::from(format!("{letter}:\\"));
            // A and B were floppies: asking one waits for it.
            if letter > 'B' && drive.is_dir() {
                out.push((format!("{letter}:"), drive));
            }
        }
    } else {
        out.push(("Computer".into(), PathBuf::from("/")));
        if cfg!(target_os = "macos") {
            for e in std::fs::read_dir("/Volumes")
                .into_iter()
                .flatten()
                .flatten()
            {
                out.push((e.file_name().to_string_lossy().into(), e.path()));
            }
        }
    }
    out
}

/// `~` and `~/x` in the home folder, as Qt takes them.
fn from_home(typed: &str) -> PathBuf {
    match (typed.strip_prefix('~'), dirs::home_dir()) {
        (Some(""), Some(home)) => home,
        (Some(rest), Some(home)) if rest.starts_with(['/', '\\']) => home.join(&rest[1..]),
        _ => PathBuf::from(typed),
    }
}

/// `path` without `.` and `..` (the way back up is the one shown).
fn tidy(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            part => out.push(part),
        }
    }
    out
}

/// `path` with `.ext` after its name, whatever dots that has.
fn with_extension(path: &Path, ext: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{ext}"));
    path.with_file_name(name)
}

fn size_text(bytes: u64) -> String {
    match bytes {
        0..1024 => format!("{bytes} B"),
        1024..1_048_576 => format!("{} KB", bytes / 1024),
        _ => format!("{:.1} MB", bytes as f64 / 1_048_576.0),
    }
}

fn age_text(seconds: u64) -> String {
    let (n, unit) = match seconds {
        0..60 => return "just now".into(),
        60..3600 => (seconds / 60, "minute"),
        3600..86_400 => (seconds / 3600, "hour"),
        86_400..2_592_000 => (seconds / 86_400, "day"),
        2_592_000..31_536_000 => (seconds / 2_592_000, "month"),
        _ => (seconds / 31_536_000, "year"),
    };
    format!("{n} {unit}{} ago", if n == 1 { "" } else { "s" })
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAPS: [FileKind; 2] = [
        FileKind {
            label: "Map",
            extensions: &["json"],
        },
        FileKind {
            label: "All files",
            extensions: &[],
        },
    ];

    #[test]
    fn a_name_typed_is_a_folder_a_file_or_a_question() {
        let t = std::env::temp_dir().join(format!("fio-file-dialog-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&t);
        std::fs::create_dir_all(t.join("sub")).unwrap();
        std::fs::write(t.join("a.json"), "{}").unwrap();
        std::fs::write(t.join("b.txt"), "").unwrap();
        let open = FileDialog::open("Load World", &t, &MAPS, Vec::new());
        assert_eq!(open.named(" "), Named::Nothing);
        assert_eq!(open.named("sub"), Named::Folder(t.join("sub")));
        assert_eq!(open.named("sub/.."), Named::Folder(t.clone()));
        assert_eq!(open.named("a"), Named::File(t.join("a.json")));
        assert_eq!(
            open.named(&t.join("a.json").to_string_lossy()),
            Named::File(t.join("a.json"))
        );
        assert!(matches!(open.named("c.json"), Named::Refused(_)));

        let save = FileDialog::save("Save World As", &t.join("a.json"), &MAPS, Vec::new());
        assert_eq!((save.folder(), save.name.as_str()), (t.as_path(), "a.json"));
        assert_eq!(save.named("a"), Named::Replace(t.join("a.json")));
        assert_eq!(save.named("sub/new"), Named::File(t.join("sub/new.json")));
        assert_eq!(
            save.named("new.v2.json"),
            Named::File(t.join("new.v2.json"))
        );
        assert!(matches!(save.named("nowhere/x.json"), Named::Refused(_)));

        let read = read_folder(&t).unwrap();
        let names: Vec<&str> = read.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["sub", "a.json", "b.txt"]);
        assert!(
            MAPS[0].takes("A.JSON")
                && !MAPS[0].takes("json")
                && !MAPS[0].takes("b.txt")
                && MAPS[1].takes("b.txt")
        );
        // A folder that is gone: the nearest one there is.
        assert_eq!(
            FileDialog::open("x", &t.join("gone/deep"), &MAPS, Vec::new()).folder(),
            t
        );
        std::fs::remove_dir_all(&t).unwrap();
    }

    #[test]
    fn sizes_and_ages() {
        assert_eq!(
            (size_text(12), size_text(2048), size_text(3 << 20)),
            ("12 B".into(), "2 KB".into(), "3.0 MB".into())
        );
        assert_eq!(
            (age_text(5), age_text(90), age_text(200_000)),
            (
                "just now".into(),
                "1 minute ago".into(),
                "2 days ago".into()
            )
        );
    }
}
