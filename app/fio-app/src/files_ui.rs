//! What the Open and Save dialogs are for: maps, game packages, terrain
//! stamps, heightmaps, debug tables (`file_dialog.rs` is the dialog).

use std::path::{Path, PathBuf};

use fio_app::console::ToastLevel;
use fio_app::quake_map::Game;
use fio_app::user_paths;

use crate::file_dialog::{Answer, FileDialog, FileKind};
use crate::ui::{Dialog, Pending};
use crate::App;

/// What becomes of the file chosen.
pub(crate) enum FileFor {
    OpenMap,
    /// Save the map there, then go on with what waited on the save.
    SaveMap(Option<Pending>),
    PlayPackage,
    ExportPackage,
    DebugTables,
    BotBrains,
    Heightmap,
    ExportHeightmap,
    ImportStamps,
    ExportStamps,
}

const MAP: FileKind = FileKind {
    label: "JSON Files",
    extensions: &["json"],
};
const SAVE_MAP: [FileKind; 2] = [
    FileKind {
        label: "Map",
        extensions: &["json"],
    },
    FileKind {
        label: "Map, minified JSON",
        extensions: &["json"],
    },
];
const PACKAGE: FileKind = FileKind {
    label: "Game Packages",
    extensions: &["fiopak"],
};
const ANY: FileKind = FileKind {
    label: "All files",
    extensions: &[],
};

impl App {
    fn ask_file(&mut self, dialog: FileDialog, then: FileFor) {
        self.ui.dialog = Dialog::File(Box::new(dialog), then);
    }

    /// The folders maps are in: the shipped ones, the user's, and those of
    /// the recent maps.
    pub(crate) fn map_places(&self) -> Vec<(String, PathBuf)> {
        let mut out = vec![("Fio's maps".to_string(), self.root.join("maps"))];
        let mine = user_paths::user_maps_dir();
        if mine.is_dir() {
            out.push(("My maps".into(), mine));
        }
        let text = fio_app::settings::read_ini(&self.ui.settings.path);
        for recent in fio_app::settings::recent_files(&text) {
            let Some(folder) = Path::new(&recent).parent().filter(|p| p.is_dir()) else {
                continue;
            };
            if !out.iter().any(|(_, p)| p == folder) {
                out.push((
                    folder
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into(),
                    folder.into(),
                ));
            }
        }
        out
    }

    /// `load_level`: File > Open..., unsaved changes settled.
    pub(crate) fn ask_open(&mut self) {
        let folder = user_paths::map_dialog_dir(&self.root, self.ed.path.as_deref(), false);
        self.ask_file(
            FileDialog::open("Load World", &folder, &[MAP], self.map_places()),
            FileFor::OpenMap,
        );
    }

    /// `save_level_as`: where the user's maps are, under the map's name.
    pub(crate) fn save_as(&mut self, then: Option<Pending>) {
        let current = self.ed.path.as_deref();
        let folder = user_paths::map_dialog_dir(&self.root, current, true);
        let name = current
            .and_then(|p| p.file_name())
            .unwrap_or("untitled.json".as_ref());
        let mut kinds = SAVE_MAP.to_vec();
        // Not where something waits on the save: a conversion does not keep
        // all of the work.
        if then.is_none() {
            kinds.extend(Game::ALL.map(|g| FileKind {
                label: g.label(),
                extensions: &["map"],
            }));
        }
        let dialog = FileDialog::save(
            "Save World As",
            &folder.join(name),
            &kinds,
            self.map_places(),
        );
        self.ask_file(
            dialog.with_kind(self.ed.minified as usize),
            FileFor::SaveMap(then),
        );
    }

    /// `play_game_package`: where packages were exported to, else those the
    /// project has.
    pub(crate) fn ask_package(&mut self) {
        let mine = user_paths::writable_dir(&self.root, "packages");
        let shipped = self.root.join("packages");
        let holds = std::fs::read_dir(&mine).into_iter().flatten().flatten();
        let any = holds
            .map(|e| e.file_name())
            .any(|n| n.to_string_lossy().to_lowercase().ends_with(".fiopak"));
        let folder = if any || !shipped.is_dir() {
            mine
        } else {
            shipped.clone()
        };
        // (A checkout has one folder for both.)
        let mut places = vec![("Fio's packages".to_string(), shipped)];
        let mine = user_paths::writable_dir(&self.root, "packages");
        if mine != places[0].1 {
            places.push(("My packages".into(), mine));
        }
        self.ask_file(
            FileDialog::open("Select Game Package", &folder, &[PACKAGE], places),
            FileFor::PlayPackage,
        );
    }

    pub(crate) fn ask_export(&mut self, title: &str) {
        // A title is not always a file name.
        let name: String = title
            .chars()
            .map(|c| {
                if r#"/\:*?"<>|"#.contains(c) || c.is_control() {
                    '_'
                } else {
                    c
                }
            })
            .collect();
        let file = user_paths::writable_dir(&self.root, "packages").join(format!("{name}.fiopak"));
        self.ask_file(
            FileDialog::save("Export Game Package", &file, &[PACKAGE], Vec::new()),
            FileFor::ExportPackage,
        );
    }

    pub(crate) fn ask_debug_tables(&mut self) {
        let file = user_paths::writable_dir(&self.root, "logs").join("fio-debug-tables.zip");
        let kind = FileKind {
            label: "Zip archives",
            extensions: &["zip"],
        };
        self.ask_file(
            FileDialog::save("Export Debug Tables", &file, &[kind], Vec::new()),
            FileFor::DebugTables,
        );
    }

    pub(crate) fn ask_minds(&mut self) {
        let file = user_paths::writable_dir(&self.root, "logs").join("bot-brains.json");
        let kind = FileKind {
            label: "JSON",
            extensions: &["json"],
        };
        self.ask_file(
            FileDialog::save("Save Bot Brains", &file, &[kind], Vec::new()),
            FileFor::BotBrains,
        );
    }

    pub(crate) fn ask_heightmap(&mut self) {
        let kind = FileKind {
            label: "Images",
            extensions: &["png", "jpg", "jpeg", "bmp", "tga", "webp", "gif"],
        };
        let folder = self.root.join("assets/textures");
        self.ask_file(
            FileDialog::open(
                "Load Heightmap Image",
                &folder,
                &[kind, ANY],
                self.map_places(),
            ),
            FileFor::Heightmap,
        );
    }

    pub(crate) fn ask_heightmap_export(&mut self) {
        let kind = FileKind {
            label: "PNG image",
            extensions: &["png"],
        };
        let folder = user_paths::map_dialog_dir(&self.root, self.ed.path.as_deref(), true);
        let map = self
            .ed
            .path
            .as_ref()
            .and_then(|p| Some(p.file_stem()?.to_string_lossy().into_owned()));
        let name = format!("{}_heightmap.png", map.unwrap_or_else(|| "terrain".into()));
        self.ask_file(
            FileDialog::save(
                "Export Heightmap",
                &folder.join(name),
                &[kind],
                self.map_places(),
            ),
            FileFor::ExportHeightmap,
        );
    }

    pub(crate) fn ask_stamps(&mut self, save: Option<&str>) {
        let kind = FileKind {
            label: "Terrain paint",
            extensions: &["paint", "terrainstamps", "stamp"],
        };
        let folder =
            user_paths::map_dialog_dir(&self.root, self.ed.path.as_deref(), save.is_some());
        let places = self.map_places();
        match save {
            Some(name) => self.ask_file(
                FileDialog::save("Export Stamp", &folder.join(name), &[kind], places),
                FileFor::ExportStamps,
            ),
            None => self.ask_file(
                FileDialog::open("Import Stamp", &folder, &[kind, ANY], places),
                FileFor::ImportStamps,
            ),
        }
    }

    /// Draw the dialog open now, and carry out its answer.
    pub(crate) fn file_dialog(&mut self, ctx: &egui::Context) {
        let Dialog::File(dialog, then) = &mut self.ui.dialog else {
            return;
        };
        let answer = dialog.show(ctx);
        // A game picked: no file is asked for (`convert_ui.rs`).
        let game = dialog
            .kind()
            .checked_sub(SAVE_MAP.len())
            .and_then(|i| Game::ALL.get(i));
        if let (Some(&game), FileFor::SaveMap(None), None | Some(Answer::Chosen(..))) =
            (game, then, &answer)
        {
            return self.ask_convert(game);
        }
        let Some(answer) = answer else { return };
        let Dialog::File(_, then) = std::mem::replace(&mut self.ui.dialog, Dialog::None) else {
            return;
        };
        if let Answer::Chosen(path, kind) = answer {
            self.file_chosen(path, kind, then);
        }
    }

    pub(crate) fn file_chosen(&mut self, path: PathBuf, kind: usize, then: FileFor) {
        let text = path.to_string_lossy().into_owned();
        match then {
            FileFor::OpenMap => {
                self.load(
                    crate::loading::Source::File(path),
                    crate::loading::Then::Open,
                );
            }
            FileFor::SaveMap(then) => self.save_map_to(path, kind == 1, then),
            // The one way in, as from the asset browser, Finder or a drop.
            FileFor::PlayPackage => self.proceed(Pending::Package(path)),
            FileFor::ExportPackage => self.export_package(path),
            FileFor::DebugTables => self.debug_tables_to(&path),
            FileFor::BotBrains => self.save_minds(&path),
            FileFor::Heightmap => self.load_heightmap(&text),
            FileFor::ExportHeightmap => self.export_heightmap(&text),
            FileFor::ImportStamps => self.import_stamps(&text),
            FileFor::ExportStamps => self.export_stamps(&text),
        }
    }

    fn save_map_to(&mut self, path: PathBuf, minified: bool, then: Option<Pending>) {
        if user_paths::shipped(&self.root, &path) {
            // The next build would replace it.
            self.say(
                ToastLevel::Error,
                "Maps cannot be saved inside Fio itself; choose another folder".into(),
            );
            return self.save_as(then);
        }
        self.write_view_filters();
        let was = std::mem::replace(&mut self.ed.minified, minified);
        if !matches!(
            self.edit_now(fio_editor::Command::SaveAs(path)),
            fio_editor::Outcome::Saved(Ok(_))
        ) {
            self.ed.minified = was;
        } else if let Some(then) = then {
            self.proceed(then);
        }
    }
}
