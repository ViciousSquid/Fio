//! The menu bar as the Python editor builds it (`editor/ui.py`
//! `create_menu_bar`, `_build_filter_menu`, `_build_curve_menu`,
//! `_build_plugins_menu`): the same menus, items, order, shortcuts and
//! tooltips, as one table. Items whose feature the native editor does not
//! have yet are shown disabled, saying so; the shortcuts of the working
//! ones are bound from the same table, so menu and keys cannot disagree.
//!
//! macOS has this table in the system's menu bar (`native_menu`; the one
//! platform difference allowed); elsewhere it is drawn in the window.

use super::*;
use crate::ui::{CAMERA_TIP, RENDERER_TIP};
use fio_app::brush_shapes::Display;
use fio_app::native_menu::{tidy, Node};
use fio_app::renderers::{Renderer, RENDERERS};
use fio_sim::play_camera::CameraMode;

/// What an item does. `Todo` items are shown disabled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum A {
    NewMap,
    Open,
    Procedural,
    Save,
    SaveAs,
    Settings,
    Exit,
    Undo,
    Redo,
    Copy,
    Paste,
    SnapToGrid,
    Hide,
    Unhide,
    Component(fio_editor::component::ComponentMode),
    CycleTool,
    Position,
    SaveLayout,
    RestoreLayout,
    ResetLayout,
    Play,
    DebugTables,
    MonsterDebug,
    BotDebug,
    Profiler,
    Visgroups,
    /// Tools > GUI Editor.
    GuiEditor,
    Terrain,
    LogicGraph,
    LogicWizard,
    Cutscenes,
    Navigation,
    Keys,
    About,
    /// Filter: show or hide one group (`filters::FILTERS` index).
    Filter(u8),
    ShowAllFilters,
    /// Select > Select Touching / Inside / Partial Tall / Complete Tall.
    Area(fio_editor::area::AreaSelect),
    /// View > Asset Browser.
    AssetBrowser,
    /// View > Thumbnail Size (`THUMBNAIL_SIZES` index).
    Thumb(u8),
    /// The Surface Inspector (`toggle_surface_inspector`).
    SurfaceInspector,
    Autocaulk,
    /// View > Renderer.
    Renderer(Renderer),
    /// View > Display.
    Display(Display),
    /// View > Camera: Play's.
    Camera(CameraMode),
    HdPreview,
    SysMon,
    ConnectionLinks,
    /// View > Camera > Editor > Streaming: on, or the whole world.
    EditorStreaming(bool),
    DecalTool,
    /// Curve > Curves Panel...
    CurvesPanel,
    /// Curve > a shape (`patch_tools::SHAPES`).
    Shape(&'static str),
    PatchMesh,
    /// Insert (+1) or delete (-1) two rows or columns, the first or last.
    CurveSize {
        rows: i8,
        cols: i8,
        first: bool,
    },
    CurveTranspose,
    Redisperse(Along, bool),
    SpaceEvenly(Along),
    CurveInvert,
    CurveCap,
    CapTexture,
    MatchCorner,
    CurveThicken,
    Bend,
    /// View > Opaque Triggers.
    OpaqueTriggers,
    Colours,
    CustomItems,
    Readiness,
    Overview,
    Validate,
    ExportPackage,
    PlayPackage,
    /// Not in the native editor yet.
    Todo,
}

pub(super) enum Item {
    Act {
        label: &'static str,
        key: &'static str,
        act: A,
        tip: &'static str,
        check: bool,
    },
    Sep,
    Sub(&'static str, &'static [Item]),
    /// File > Recent: the recent files.
    Recent,
    /// View: a check per dock.
    Docks,
    /// A submenu for each plugin (`windows_ui`). In no menu (owner): the
    /// plugins work, and are not shown.
    #[allow(dead_code)]
    Plugins,
}

const fn act(label: &'static str, key: &'static str, act: A, tip: &'static str) -> Item {
    Item::Act {
        label,
        key,
        act,
        tip,
        check: false,
    }
}
const fn check(label: &'static str, key: &'static str, act: A, tip: &'static str) -> Item {
    Item::Act {
        label,
        key,
        act,
        tip,
        check: true,
    }
}

const FILE: &[Item] = &[
    act("New Map", "Ctrl+N", A::NewMap, ""),
    act("Open...", "Ctrl+O", A::Open, ""),
    Item::Recent,
    Item::Sep,
    act("Save", "Ctrl+S", A::Save, ""),
    act("Save As...", "", A::SaveAs, ""),
    Item::Sep,
    act("Settings...", "", A::Settings, ""),
    Item::Sep,
    act("Exit", "Ctrl+Q", A::Exit, ""),
];

const EDIT: &[Item] = &[
    act("Undo", "Ctrl+Z", A::Undo, "Undo last action"),
    act("Redo", "Ctrl+Y", A::Redo, "Redo last action"),
    act(
        "Copy",
        "Ctrl+C",
        A::Copy,
        "Copy the selected brush or objects",
    ),
    act(
        "Paste",
        "Ctrl+V",
        A::Paste,
        "Paste the copied brush or objects",
    ),
    act(
        "Snap to Grid",
        "Ctrl+G",
        A::SnapToGrid,
        "Move what is selected onto the grid, at its present size",
    ),
    Item::Sep,
    act("Hide Selected", "H", A::Hide, ""),
    act("Unhide All", "Shift+H", A::Unhide, ""),
    Item::Sep,
    act(
        "Colours…",
        "",
        A::Colours,
        "Customise the grid's colours and the floating windows' (the pause menu)",
    ),
];

use fio_editor::area::AreaSelect;
use fio_editor::component::ComponentMode as CM;
use fio_editor::CurveCommand;
use fio_geometry::patch_tools::Along;

const TIP_TOUCHING: &str =
    "Select everything whose bounds touch the selected brush (with only curves selected: Thicken)";
const TIP_INSIDE: &str = "Select everything wholly inside the selected brush (the brush is consumed; with only curves selected: Invert)";
const TIP_PARTIAL: &str =
    "Select everything crossing the brush's column in the active 2D view, at any depth";
const TIP_COMPLETE: &str =
    "Select everything wholly within the brush's column in the active 2D view";

const SELECT: &[Item] = &[
    check("Object Mode", "Shift+O", A::Component(CM::Object), ""),
    check("Vertex Mode", "Shift+V", A::Component(CM::Vertex), ""),
    check("Edge Mode", "Shift+E", A::Component(CM::Edge), ""),
    check(
        "Face Mode (geometry)",
        "Shift+F",
        A::Component(CM::Face),
        "",
    ),
    Item::Sep,
    act(
        "Surface Inspector…",
        "T",
        A::SurfaceInspector,
        "Texture the hovered face, or the selected brush (T)",
    ),
    Item::Sep,
    act(
        "Cycle Tool / Component Mode",
        "Q",
        A::CycleTool,
        "Select, Brush, Vertex, Edge, Face",
    ),
    Item::Sep,
    act(
        "Select Touching",
        "Ctrl+T",
        A::Area(AreaSelect::Touching),
        TIP_TOUCHING,
    ),
    act(
        "Select Inside",
        "Ctrl+I",
        A::Area(AreaSelect::Inside),
        TIP_INSIDE,
    ),
    act(
        "Select Partial Tall",
        "Ctrl+Shift+T",
        A::Area(AreaSelect::PartialTall),
        TIP_PARTIAL,
    ),
    act(
        "Select Complete Tall",
        "Ctrl+Shift+I",
        A::Area(AreaSelect::CompleteTall),
        TIP_COMPLETE,
    ),
];

const THUMBNAILS: &[Item] = &[
    check("Medium", "", A::Thumb(0), ""),
    check("Small", "", A::Thumb(1), ""),
    check("Smallest", "", A::Thumb(2), ""),
];

const fn renderer(r: Renderer) -> Item {
    check(r.name(), "", A::Renderer(r), RENDERER_TIP)
}
const RENDERER: &[Item] = &[renderer(RENDERERS[0]), renderer(RENDERERS[1])];

const fn display(d: Display) -> Item {
    check(d.name(), "", A::Display(d), "")
}
const DISPLAY: &[Item] = &[
    display(Display::ALL[0]),
    display(Display::ALL[1]),
    display(Display::ALL[2]),
    display(Display::ALL[3]),
];

const fn camera(m: CameraMode) -> Item {
    check(m.name(), "", A::Camera(m), CAMERA_TIP)
}
const CAMERA: &[Item] = &[
    Item::Sub("Editor", EDITOR_CAMERA),
    Item::Sep,
    camera(CameraMode::ALL[0]),
    camera(CameraMode::ALL[1]),
    camera(CameraMode::ALL[2]),
];
const EDITOR_CAMERA: &[Item] = &[Item::Sub("Streaming", EDITOR_STREAMING)];
const STREAMING_TIP: &str =
    "For a map with Big World Settings: the 3D view holds what is near its camera, as Play does near the player.";
const EDITOR_STREAMING: &[Item] = &[
    check("On (Default)", "", A::EditorStreaming(true), STREAMING_TIP),
    check(
        "Off (Whole world)",
        "",
        A::EditorStreaming(false),
        "The 3D view shows the whole map, however far.",
    ),
];

const VIEW: &[Item] = &[
    Item::Sub("Renderer", RENDERER),
    Item::Sub("Display", DISPLAY),
    Item::Sub("Camera", CAMERA),
    Item::Sep,
    Item::Docks,
    Item::Sep,
    check(
        "HD preview",
        "",
        A::HdPreview,
        "With the Advanced renderer: draw the editor's 3D view with it too. Play always is.",
    ),
    Item::Sep,
    check("Asset Browser", "", A::AssetBrowser, "Toggle Asset Browser"),
    Item::Sub("Thumbnail Size", THUMBNAILS),
    check(
        "Surface Inspector (T)",
        "",
        A::SurfaceInspector,
        "Show or hide the Surface Inspector (T)",
    ),
    check("Visibility", "", A::Visgroups, ""),
    check(
        "Connection Links",
        "",
        A::ConnectionLinks,
        "Show I/O connection links in the editor views (F12)",
    ),
    Item::Sep,
    act("Save Layout", "Ctrl+Shift+S", A::SaveLayout, ""),
    act("Restore Layout", "Ctrl+Shift+L", A::RestoreLayout, ""),
    act("Reset Layout", "Ctrl+Shift+R", A::ResetLayout, ""),
    Item::Sep,
    check(
        "Opaque Triggers",
        "",
        A::OpaqueTriggers,
        "Triggers, gravity volumes and sections filled; off: their edges",
    ),
];

/// `engine.view_filters.FILTERS`, plus Tool brushes, Nodraw and Sections (`fio_app::filters`).
const FILTER: &[Item] = &[
    check("World brushes", "", A::Filter(0), ""),
    check(
        "Tool brushes",
        "",
        A::Filter(1),
        "Brushes with clip, trigger or GUI on any face, or nodraw on every face",
    ),
    check(
        "Nodraw",
        "",
        A::Filter(2),
        "Nodraw faces in the 3D view (a brush that is only nodraw: everywhere)",
    ),
    check("Movers & doors", "", A::Filter(3), ""),
    check("Triggers", "", A::Filter(4), ""),
    check("Gravity volumes", "", A::Filter(5), ""),
    check(
        "Sections",
        "",
        A::Filter(6),
        "The section boxes, not what is in them",
    ),
    check("Water", "", A::Filter(7), ""),
    check("Glass", "", A::Filter(8), ""),
    check("Fog", "", A::Filter(9), ""),
    check("Terrain", "", A::Filter(10), ""),
    check("Lights", "", A::Filter(11), ""),
    check("Path nodes", "", A::Filter(12), ""),
    check("Monsters", "", A::Filter(13), ""),
    check("Props & models", "", A::Filter(14), ""),
    check("Effects", "", A::Filter(15), ""),
    check("Portals", "", A::Filter(16), ""),
    check("Logic entities", "", A::Filter(17), ""),
    check("Speakers", "", A::Filter(18), ""),
    check("Player starts", "", A::Filter(19), ""),
    check("Other entities", "", A::Filter(20), ""),
    Item::Sep,
    act("Show All", "", A::ShowAllFilters, ""),
];

const CURVE_INSERT: &[Item] = &[
    act(
        "Insert (2) Columns",
        "Ctrl+Shift+Num++",
        A::CurveSize {
            rows: 0,
            cols: 1,
            first: true,
        },
        "",
    ),
    act(
        "Add (2) Columns",
        "",
        A::CurveSize {
            rows: 0,
            cols: 1,
            first: false,
        },
        "",
    ),
    act(
        "Insert (2) Rows",
        "Ctrl+Num++",
        A::CurveSize {
            rows: 1,
            cols: 0,
            first: true,
        },
        "",
    ),
    act(
        "Add (2) Rows",
        "",
        A::CurveSize {
            rows: 1,
            cols: 0,
            first: false,
        },
        "",
    ),
];
const CURVE_DELETE: &[Item] = &[
    act(
        "First (2) Columns",
        "",
        A::CurveSize {
            rows: 0,
            cols: -1,
            first: true,
        },
        "",
    ),
    act(
        "Last (2) Columns",
        "Ctrl+Shift+Num+-",
        A::CurveSize {
            rows: 0,
            cols: -1,
            first: false,
        },
        "",
    ),
    act(
        "First (2) Rows",
        "",
        A::CurveSize {
            rows: -1,
            cols: 0,
            first: true,
        },
        "",
    ),
    act(
        "Last (2) Rows",
        "Ctrl+Num+-",
        A::CurveSize {
            rows: -1,
            cols: 0,
            first: false,
        },
        "",
    ),
];
const REDISPERSE: &[Item] = &[
    act("Rows", "Ctrl+E", A::Redisperse(Along::Rows, false), ""),
    act("Columns", "", A::Redisperse(Along::Columns, false), ""),
    act(
        "Rows (Intermediate)",
        "",
        A::Redisperse(Along::Rows, true),
        "",
    ),
    act(
        "Columns (Intermediate)",
        "",
        A::Redisperse(Along::Columns, true),
        "",
    ),
];
const MATRIX: &[Item] = &[
    act("Transpose", "Ctrl+Shift+M", A::CurveTranspose, ""),
    Item::Sub("Redisperse", REDISPERSE),
    act(
        "Space Columns Evenly",
        "",
        A::SpaceEvenly(Along::Columns),
        "",
    ),
    act("Space Rows Evenly", "", A::SpaceEvenly(Along::Rows), ""),
];

/// `_build_curve_menu` (shape names from `engine.patch_tools.SHAPES`).
const CURVE: &[Item] = &[
    act("Curves Panel...", "", A::CurvesPanel, ""),
    Item::Sep,
    act("Cylinder", "", A::Shape("cylinder"), SHAPE_TIP),
    act("Dense Cylinder", "", A::Shape("dense_cylinder"), SHAPE_TIP),
    act(
        "Very Dense Cylinder",
        "",
        A::Shape("very_dense_cylinder"),
        SHAPE_TIP,
    ),
    act(
        "Square Cylinder",
        "",
        A::Shape("square_cylinder"),
        SHAPE_TIP,
    ),
    Item::Sep,
    act("End Cap", "", A::Shape("endcap"), SHAPE_TIP),
    act("Bevel", "", A::Shape("bevel"), SHAPE_TIP),
    act("Square End Cap", "", A::Shape("square_endcap"), SHAPE_TIP),
    act("Square Bevel", "", A::Shape("square_bevel"), SHAPE_TIP),
    Item::Sep,
    act("Cone", "", A::Shape("cone"), SHAPE_TIP),
    act("Sphere", "", A::Shape("sphere"), SHAPE_TIP),
    act("Dome", "", A::Shape("dome"), SHAPE_TIP),
    act("Arch", "", A::Shape("arch"), SHAPE_TIP),
    act("Curved Wall", "", A::Shape("curved_wall"), SHAPE_TIP),
    Item::Sep,
    act("Simple Patch Mesh...", "", A::PatchMesh, ""),
    Item::Sep,
    Item::Sub("Insert", CURVE_INSERT),
    Item::Sub("Delete", CURVE_DELETE),
    Item::Sep,
    act("Invert", "Ctrl+I", A::CurveInvert, ""),
    Item::Sub("Matrix", MATRIX),
    Item::Sep,
    act("Cap Selection", "Shift+C", A::CurveCap, ""),
    act("Cap Texture (flat)", "Ctrl+Shift+N", A::CapTexture, ""),
    act("Match Corner Texture", "Shift+6", A::MatchCorner, ""),
    act("Thicken...", "Ctrl+T", A::CurveThicken, ""),
    act("Bend Mode", "B", A::Bend, ""),
];

const TOOLS: &[Item] = &[
    act(
        "GUI Editor",
        "",
        A::GuiEditor,
        "Open the GUI Editor for the current GUI face, or bring an open GUI Editor to the front",
    ),
    Item::Sep,
    act("Autocaulk", "", A::Autocaulk, "Apply nodraw to all invisible brush faces"),
    act("Cutscenes...", "Ctrl+Shift+C", A::Cutscenes, "Author a camera-and-actor cutscene from the 3D view"),
    act("Navigation", "", A::Navigation, "How monsters find their way: meshes of nodes and links, patrols and mover paths"),
    act("Custom Items…", "", A::CustomItems, "Define the two custom item slots: weapons or pickups, with their sprites"),
    act("Logic Graph Editor…", "Ctrl+L", A::LogicGraph, "Open the visual I/O node graph editor"),
    act("Logic Wizard…", "Ctrl+Shift+W", A::LogicWizard, "Guided setup for common I/O scenarios"),
    act("HD Readiness Report...", "", A::Readiness, "List each texture the open map uses and where its HD material maps come from: hand-made, generated and committed, or generated at load."),
    Item::Sep,
    act("Terrain Generator…", "", A::Terrain, "Open the terrain editor (low‑poly terrain generator)"),
    act("Procedural Map Generator…", "", A::Procedural, "Make a map of rooms and corridors at random"),
    check("Decal Tool", "", A::DecalTool, "Place decals from textures/decals on any surface in the 3D view; Shift-click to select, drag or nudge them (as terrain stamps)"),
    Item::Sep,
    act("Export Game Package...", "Ctrl+Shift+E", A::ExportPackage, "Pack this map, the maps it leads to and all they use into one .fiopak file"),
    act("Play Game Package...", "", A::PlayPackage, "Play a .fiopak file, read where it is"),
];

const DEBUG: &[Item] = &[
    act("PLAY", "", A::Play, "Drop in and play, or stop the Play that is running (F5)"),
    Item::Sep,
    check("Sysmon (F3)", "", A::SysMon, "Frame times, GPU memory and what the 3D view draws"),
    act("Position (Ctrl+P)", "Ctrl+P", A::Position, "Open the live camera-position window (Ctrl+P, or the console's pos)"),
    act("Project Overview…", "", A::Overview, "What this map contains: brushes, movers, lights, monsters, connections, and when it was created and last saved"),
    act("Validate All Connections…", "", A::Validate, "Check every connection for a missing target, or an input or output the entity type does not have"),
    Item::Sep,
    act("Debug Tables", "", A::DebugTables, "Live RenderTable / EntityTable numerical instrument panel"),
    check("Monster Debug", "", A::MonsterDebug, "What every monster sees, hears and does, with sight lines in Play (F7 while playing)"),
    check("Bot Debug", "", A::BotDebug, "Each monster's decisions, and its last changes of mind"),
    act("Profiler", "", A::Profiler, "Every thread's work on one timeline: the editor, Play, the renderer and the workers"),
];

const HELP: &[Item] = &[
    act(
        "Keys...",
        "",
        A::Keys,
        "List every keyboard shortcut, including your own bindings",
    ),
    act("About", "", A::About, ""),
];

/// The menu bar, left to right (Python has Plugins just before Help).
pub(super) const MENUS: &[(&str, &[Item])] = &[
    ("File", FILE),
    ("Edit", EDIT),
    ("Select", SELECT),
    ("View", VIEW),
    ("Filter", FILTER),
    ("Curve", CURVE),
    ("Tools", TOOLS),
    ("Debug", DEBUG),
    ("Help", HELP),
];

/// `_build_curve_menu`'s tip on every shape.
const SHAPE_TIP: &str = "Fills the selected brush and replaces it (or goes ahead of the camera)";

const NOT_YET: &str = "Not in the native editor yet";

/// A Qt key sequence ("Ctrl+Shift+R", "H", "F3") as egui's; `None` for
/// what egui cannot name (Num+ keys, Shift+6).
pub(super) fn parse_key(seq: &str) -> Option<(Modifiers, Key)> {
    let mut m = Modifiers::NONE;
    let mut key = None;
    for part in seq.split('+') {
        match part {
            "Ctrl" => m |= Modifiers::COMMAND,
            "Shift" => m |= Modifiers::SHIFT,
            "Alt" => m |= Modifiers::ALT,
            "" | "Num" => return None,
            k => key = Some(Key::from_name(k)?),
        }
    }
    key.map(|k| (m, k))
}

/// Curve items whose keys the menu shows but others read: Ctrl+T and
/// Ctrl+I are the Select menu's with only curves selected (`area_select`),
/// Shift+6 and the keypad's are `App::curve_keys`.
fn text_only(a: A) -> bool {
    matches!(
        a,
        A::CurveThicken | A::CurveInvert | A::MatchCorner | A::CurveSize { .. }
    )
}

/// Every working item with a shortcut, for the key handler and Help > Keys.
pub(super) fn bound() -> Vec<(&'static str, &'static str, A)> {
    fn walk(items: &[Item], out: &mut Vec<(&'static str, &'static str, A)>) {
        for it in items {
            match it {
                Item::Act {
                    label, key, act, ..
                } if !key.is_empty() && *act != A::Todo && !text_only(*act) => {
                    out.push((label, key, *act))
                }
                Item::Sub(_, sub) => walk(sub, out),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    for (_, items) in MENUS {
        walk(items, &mut out);
    }
    // egui matches a key ignoring Shift and Alt the pattern does not name:
    // the most specific sequences are tried first (Ctrl+Shift+S before Ctrl+S).
    out.sort_by_key(|(_, k, _)| std::cmp::Reverse(k.matches('+').count()));
    out
}

/// The key of a menu's item: Save, Restore and Reset Layout's may be moved
/// (`[Controls]`, `update_shortcuts`).
fn key_of(prefs: &fio_app::prefs::Prefs, a: A, key: &'static str) -> &'static str {
    let [save, restore, reset] = prefs.layout_keys;
    match a {
        A::SaveLayout => save,
        A::RestoreLayout => restore,
        A::ResetLayout => reset,
        _ => key,
    }
}

/// Help > Keys: (group, key, what it does), a group's rows together.
pub(crate) fn key_rows(
    prefs: &fio_app::prefs::Prefs,
    binds: &[(String, String)],
) -> Vec<(&'static str, String, String)> {
    fn walk(
        title: &'static str,
        items: &[Item],
        prefs: &fio_app::prefs::Prefs,
        out: &mut Vec<(&'static str, String, String)>,
    ) {
        for it in items {
            match it {
                Item::Act {
                    label, key, act, ..
                } if !key.is_empty() && *act != A::Todo => {
                    out.push((title, key_of(prefs, *act, key).into(), (*label).into()))
                }
                Item::Sub(_, sub) => walk(title, sub, prefs, out),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    for (title, items) in MENUS {
        walk(title, items, prefs, &mut out);
    }
    let moved = fio_app::prefs::SHORTCUTS.iter().zip(prefs.keys.list());
    out.extend(moved.map(|((_, what, _), key)| ("Moved in Settings", key.into(), (*what).into())));
    out.extend(
        OTHER_KEYS
            .iter()
            .map(|(key, what)| ("Views and Play", (*key).into(), (*what).into())),
    );
    // The mouse in Play, and the user's own keys (`bind`).
    let (uses, own): (Vec<_>, Vec<_>) = binds.iter().partition(|(_, c)| c.trim() == "use");
    let mut hand: Vec<&str> = uses.iter().map(|(key, _)| key.as_str()).collect();
    hand.push("Right click");
    for (key, what) in [
        ("Left click".to_string(), "Attack; throw what you hold"),
        (hand.join(" / "), "Use, open, pick up, put down"),
    ] {
        out.push(("Views and Play", format!("{key}, in Play"), what.into()));
    }
    out.extend(own.into_iter().map(|(key, command)| {
        ("Your own", key.clone(), format!("Console command: {command}"))
    }));
    out
}

impl App {
    pub(crate) fn menu_bar(&mut self, ui: &mut egui::Ui) {
        egui::MenuBar::new().ui(ui, |ui| {
            for (title, items) in MENUS {
                ui.menu_button(*title, |ui| {
                    // A menu too tall for the window (Curve's, on a small
                    // one) scrolls, or its last items could not be reached.
                    let tall: f32 = items
                        .iter()
                        .map(|i| if matches!(i, Item::Sep) { 8.0 } else { 22.0 })
                        .sum();
                    let room = ui.ctx().content_rect().bottom() - ui.min_rect().top() - 12.0;
                    if tall > room {
                        egui::ScrollArea::vertical()
                            .max_height(room)
                            .show(ui, |ui| self.menu_items(ui, items));
                    } else {
                        self.menu_items(ui, items);
                    }
                });
            }
        });
    }

    fn menu_items(&mut self, ui: &mut egui::Ui, items: &'static [Item]) {
        crate::qt::menu(ui);
        for it in items {
            match it {
                Item::Sep => {
                    ui.separator();
                }
                Item::Sub(title, sub) => {
                    ui.menu_button(*title, |ui| self.menu_items(ui, sub));
                }
                Item::Docks => self.dock_toggles(ui),
                Item::Plugins => self.plugins_menu(ui),
                Item::Recent => {
                    ui.menu_button("Recent", |ui| self.recent_menu(ui));
                }
                Item::Act {
                    label,
                    key,
                    act,
                    tip,
                    check,
                } => {
                    let key = key_of(&self.ui.settings.prefs, *act, key);
                    let label = self.dynamic_label(*act, label);
                    let enabled = self.enabled(*act);
                    if *check {
                        let mut on = self.checked(*act);
                        let resp = ui
                            .add_enabled_ui(enabled, |ui| {
                                dock_ui::menu_check(
                                    ui,
                                    &mut on,
                                    &label,
                                    &fio_app::platform::shown_keys(key),
                                )
                            })
                            .inner;
                        let resp = if *act == A::Todo {
                            resp.on_disabled_hover_text(NOT_YET)
                        } else {
                            resp
                        };
                        let resp =
                            if matches!(act, A::Renderer(_) | A::Camera(_) | A::EditorStreaming(_))
                            {
                                resp.on_hover_text(*tip)
                            } else {
                                resp
                            };
                        if resp.clicked() {
                            self.run(*act);
                            ui.close();
                        }
                        continue;
                    }
                    let mut b = egui::Button::new(label);
                    if !key.is_empty() {
                        b = b.shortcut_text(fio_app::platform::shown_keys(key));
                    }
                    let resp = ui.add_enabled(enabled, b);
                    let resp = if *act == A::Todo {
                        resp.on_disabled_hover_text(NOT_YET)
                    } else if tip.is_empty() {
                        resp
                    } else {
                        resp.on_hover_text(*tip)
                    };
                    if resp.clicked() {
                        self.run(*act);
                        ui.close();
                    }
                }
            }
        }
    }

    /// Labels that follow the state (Play's is STOP while playing).
    fn dynamic_label(&self, a: A, label: &str) -> String {
        match a {
            A::Play if self.playing() => "STOP".into(),
            _ => label.into(),
        }
    }

    fn enabled(&self, a: A) -> bool {
        let playing = self.playing();
        match a {
            A::Todo => false,
            // (A map with no Big World Settings has none, and in Play it is
            // Play that streams.)
            A::EditorStreaming(_) => !playing && self.editor_stream.available(),
            A::HdPreview => self.renderer == fio_app::renderers::Renderer::Advanced,
            // (Offered where the card can run it.)
            A::Renderer(fio_app::renderers::Renderer::Advanced) => {
                fio_app::renderers::advanced_here().is_ok()
            }
            A::SysMon | A::ConnectionLinks | A::Renderer(_) | A::Display(_) | A::Camera(_) => true,
            A::Undo => !playing && self.ed.history.can_undo(),
            A::Redo => !playing && self.ed.history.can_redo(),
            A::Play
            | A::DebugTables
            | A::MonsterDebug
            | A::BotDebug
            | A::Profiler
            | A::Keys
            | A::About
            | A::Exit
            | A::Settings => true,
            A::SaveLayout | A::RestoreLayout | A::ResetLayout => true,
            // State only; applied when editing resumes.
            A::Filter(_) | A::ShowAllFilters | A::Visgroups => true,
            A::AssetBrowser | A::Thumb(_) | A::Position => true,
            A::Colours | A::Readiness | A::Overview | A::Validate => true,
            _ => !playing,
        }
    }

    fn checked(&self, a: A) -> bool {
        match a {
            A::Component(m) => self.ed.manip.mode == m,
            A::EditorStreaming(on) => self.editor_stream.on() == on,
            A::HdPreview => {
                self.renderer == fio_app::renderers::Renderer::Advanced && self.ui.hd_preview
            }
            A::Renderer(r) => self.renderer == r,
            A::Display(d) => self.ui.display == d,
            A::Camera(m) => self.ui.camera_mode == m,
            A::ConnectionLinks => self.ui.settings.prefs.show_connections,
            A::Filter(g) => self.ui.view_filters.shows(g),
            A::Visgroups => self.ui.visgroups.open,
            A::SurfaceInspector => self.ui.surface.open,
            A::SysMon => self.sysmon.on,
            A::MonsterDebug => self.ai_debug.monsters,
            A::BotDebug => self.ai_debug.bots,
            A::DecalTool => self.ui.decal.active,
            A::OpaqueTriggers => self.ui.opaque_triggers,
            A::AssetBrowser => self
                .ui
                .docks
                .get(fio_app::docks::DockId::Assets)
                .is_some_and(|d| d.visible),
            A::Thumb(k) => fio_app::asset_browser::THUMBNAIL_SIZES
                .get(k as usize)
                .is_some_and(|(n, _)| *n == self.ui.assets.thumb_name),
            _ => false,
        }
    }

    fn recent_list(&self) -> Vec<String> {
        let text = fio_app::settings::read_ini(&self.ui.settings.path);
        fio_app::settings::recent_files(&text)
            .into_iter()
            .filter(|p| fio_format::pack_maps::is_file(p.as_ref()))
            .collect()
    }

    fn recent_menu(&mut self, ui: &mut egui::Ui) {
        crate::qt::menu(ui);
        let files = self.recent_list();
        if files.is_empty() {
            ui.add_enabled(false, egui::Button::new("No recent files"));
            return;
        }
        for p in files {
            let name = std::path::Path::new(&p)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or(p.clone());
            if ui.button(name).on_hover_text(&p).clicked() {
                self.guard_unsaved(Pending::Open(crate::loading::Source::File(p.into())));
                ui.close();
            }
        }
    }

    /// Carry out a menu action or its shortcut.
    pub(super) fn run(&mut self, a: A) {
        // Menu actions read or edit the World: bring it home first.
        self.sim_home();
        if !self.enabled(a) {
            return;
        }
        self.stop_cutscene_preview();
        match a {
            A::Renderer(r) if r == self.renderer => {}
            A::Renderer(r) => self.choose_renderer(r),
            A::Display(d) => self.ui.display = d,
            A::Camera(m) => self.set_camera_mode(m),
            A::HdPreview => self.ui.hd_preview = !self.ui.hd_preview,
            A::SysMon => self.toggle_sysmon(),
            A::ConnectionLinks => self.toggle_connection_links(),
            A::EditorStreaming(on) => self.editor_stream.choose(on),
            A::NewMap => self.guard_unsaved(Pending::New),
            A::Open => self.guard_unsaved(Pending::AskOpen),
            A::ExportPackage => self.open_export(),
            A::PlayPackage => self.guard_unsaved(Pending::AskPackage),
            A::Save => self.save(),
            A::SaveAs => self.save_as(None),
            A::Settings => self.open_settings(),
            A::Procedural => self.toggle_procedural(),
            A::Exit => self.guard_unsaved(Pending::Exit),
            A::Undo => self.undo(),
            A::Redo => self.redo(),
            A::Copy => self.edit(fio_editor::Command::Copy),
            A::Paste => self.edit(fio_editor::Command::Paste),
            A::SnapToGrid => self.snap_to_grid(),
            A::Hide => self.edit(fio_editor::Command::Hide),
            A::Unhide => self.edit(fio_editor::Command::UnhideAll),
            A::Component(m) => self.set_component_mode(m),
            A::CycleTool => self.cycle_tool(),
            A::Position => self.cmd_pos(),
            A::SaveLayout => {
                self.save_layout();
                self.ui.status = "Layout saved.".into();
            }
            A::RestoreLayout => {
                let text = fio_app::settings::read_ini(&self.ui.settings.path);
                if fio_app::settings::get_ini(
                    &text,
                    fio_app::docks::LAYOUT_SECTION,
                    fio_app::docks::DOCKS_KEY,
                )
                .is_none()
                {
                    self.ui.status = "No saved layout found. Save a layout first.".into();
                } else {
                    let mut d = fio_app::docks::Docks::new(self.ui.settings.layout);
                    d.load_ini(&text);
                    self.ui.docks = d;
                    self.ui.framed = [false; 3];
                    self.restore_window(&text);
                    self.ui.status = "Layout restored.".into();
                }
            }
            A::ResetLayout => self.ui.dialog = Dialog::ResetLayout,
            A::Play => self.play_or_open(),
            A::DebugTables => self.ui.show_tables = true,
            A::MonsterDebug if self.ai_debug.monsters => self.hide_monster_debug(),
            A::MonsterDebug => self.show_monster_debug(None),
            A::BotDebug => self.cmd_bot_debug(if self.ai_debug.bots { "off" } else { "on" }),
            A::Profiler => self.ui.profiler.set_open(true),
            A::Visgroups => self.toggle_visgroups(),
            A::GuiEditor => self.open_gui_editor_from_tools(),
            A::Terrain => self.open_terrain_editor(),
            A::LogicGraph => self.open_logic_graph(),
            A::LogicWizard => self.open_logic_wizard(),
            A::Cutscenes => self.open_cutscene_wizard(),
            A::Navigation => self.toggle_navigation(),
            A::Keys => self.ui.dialog = Dialog::Keys,
            A::About => self.ui.dialog = Dialog::About,
            A::Filter(g) => {
                // `set_view_filter`: the views follow on the next sync.
                let shown = !self.ui.view_filters.shows(g);
                self.ui.view_filters.set_shown(g, shown);
            }
            A::ShowAllFilters => {
                self.ui.view_filters.show_all();
            }
            A::Area(op) => self.area_select(op),
            A::SurfaceInspector => self.toggle_surface_inspector(),
            A::Autocaulk => self.edit(fio_editor::Command::Autocaulk),
            A::DecalTool => self.set_decal_tool(!self.ui.decal.active),
            A::OpaqueTriggers => self.ui.opaque_triggers = !self.ui.opaque_triggers,
            A::AssetBrowser => self.toggle_asset_browser(),
            A::Thumb(k) => self.set_thumbnail_size(k as usize),
            A::CurvesPanel => self.set_curves_panel(true),
            A::Shape(kind) => self.create_curve(kind, (3, 3)),
            A::PatchMesh => self.ask_patch_mesh(),
            A::CurveSize { rows, cols, first } => {
                let at = first.then_some(0);
                self.run_curve_command(CurveCommand::Resize {
                    rows: rows.into(),
                    cols: cols.into(),
                    at,
                });
            }
            A::CurveTranspose => self.run_curve_command(CurveCommand::Transpose),
            A::Redisperse(along, between) => {
                self.run_curve_command(CurveCommand::Redisperse { along, between })
            }
            A::SpaceEvenly(along) => self.run_curve_command(CurveCommand::Space(along)),
            A::CurveInvert => self.run_curve_command(CurveCommand::Invert),
            A::CurveCap => self.cap_curve(),
            A::CapTexture => self.run_curve_command(CurveCommand::CapTexture),
            A::MatchCorner => self.match_corner(),
            A::CurveThicken => self.thicken_curve(),
            A::Bend => self.start_bend(),
            A::Colours => self.open_colours(),
            A::CustomItems => self.open_custom_items(),
            A::Readiness => self.open_readiness(),
            A::Overview => self.open_overview(),
            A::Validate => self.open_validation(),
            A::Todo => {}
        }
    }

    /// The 2D view the area selections work in (`_active_2d_view`): the
    /// shown tab (Radiant), else the 2D view last under the pointer.
    pub(crate) fn active_2d_view(&self) -> ViewKind {
        match self.ui.settings.layout {
            fio_app::settings::ViewLayout::Radiant => ViewKind::ALL[TAB_VIEWS[self.ui.tab]],
            fio_app::settings::ViewLayout::Hammer => ViewKind::ALL[self.ui.last_view],
        }
    }

    fn area_select(&mut self, op: AreaSelect) {
        // Ctrl+T / Ctrl+I with only curves selected are Thicken / Invert.
        if self.ed.only_curves_selected() {
            match op {
                AreaSelect::Touching => return self.thicken_curve(),
                AreaSelect::Inside => return self.run_curve_command(CurveCommand::Invert),
                _ => {}
            }
        }
        let skip_locked = self.ed.locked_not_selectable_2d;
        let view = self.active_2d_view();
        self.edit(fio_editor::Command::AreaSelect {
            op,
            view,
            skip_locked,
        });
    }

    /// `check_unsaved_changes` before `then`: ask Save / Discard / Cancel
    /// when the map has changes, else go ahead.
    pub(crate) fn guard_unsaved(&mut self, then: Pending) {
        // The map is the editor's, which Play may have on its own thread:
        // the spare one left here has no changes to ask about.
        self.sim_home();
        // (Navigation its file does not hold is unsaved work as well: the
        // map may have been written when it could not be.)
        if self.ed.is_modified() || self.nav_unsaved() {
            // Leave Play first, as closing the window does: "Save" is then
            // the map as it was made, not the game in progress
            // (`closeEvent`, `_refuse_file_command_in_play`).
            if self.playing() {
                self.toggle_play();
            }
            self.ui.dialog = Dialog::Unsaved(then);
        } else {
            self.proceed(then);
        }
    }

    pub(crate) fn proceed(&mut self, then: Pending) {
        match then {
            Pending::New => {
                if self.playing() {
                    self.toggle_play();
                }
                self.set_package(None);
                match Editor::new_map(
                    fio_editor::default_registry(Some(&self.root)),
                    new_context(),
                ) {
                    Ok(ed) => {
                        self.ed = ed;
                        self.after_load();
                        self.let_go_of_code();
                        self.ui.status = "New map".into();
                    }
                    Err(e) => self.ui.status = format!("New failed: {e:?}"),
                }
            }
            Pending::Open(source) => {
                self.load(source, crate::loading::Then::Open);
            }
            Pending::AskOpen => self.ask_open(),
            Pending::AskPackage => self.ask_package(),
            Pending::Package(p) => self.play_package(&p),
            Pending::Generated(map) => self.load_generated(*map),
            Pending::LoadSave(map, save) => self.load_onto_map(map, save),
            Pending::Exit => self.ui.quit = true,
        }
    }

    /// Note `path` in File > Recent (`add_recent_file`).
    pub(crate) fn note_recent(&mut self, path: &std::path::Path) {
        let abs = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        let text = self.ui.settings.read_text();
        let out = fio_app::settings::with_recent(&text, &abs.to_string_lossy());
        if out != text {
            if let Err(e) = self.ui.settings.write_text(&out) {
                eprintln!("fio-app: recent files not saved: {e}");
            }
        }
    }

    /// The table's shortcuts (working items only).
    pub(super) fn menu_shortcuts(&mut self, ui: &mut egui::Ui) {
        for (_, key, a) in bound() {
            if let Some((m, k)) = parse_key(key_of(&self.ui.settings.prefs, a, key)) {
                if ui.input_mut(|i| i.consume_key(m, k)) {
                    self.run(a);
                }
            }
        }
    }
}

/// What a line of the system's menu bar does.
#[derive(Clone, Debug, PartialEq)]
enum Line {
    Run(A),
    Recent(String),
    Dock(fio_app::docks::DockId),
    Demo(usize, usize),
    Switch(usize),
    Place(&'static str),
    AboutPlugin(usize),
    /// A heading.
    Nothing,
}

/// The system's menu bar (macOS), once it is up.
#[derive(Default)]
pub(crate) struct NativeMenus {
    pub up: bool,
    /// What each tag does, as last shown.
    lines: Vec<Line>,
    /// File > Recent, and the settings file's time it was read at.
    recent: Option<(Option<std::time::SystemTime>, Vec<String>)>,
}

/// In the application menu, where a Mac has them, and so in no other.
const APP_MENU: [A; 3] = [A::About, A::Settings, A::Exit];

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
impl App {
    /// Put the menus in the system's bar.
    #[cfg(target_os = "macos")]
    pub(crate) fn install_native_menus(&mut self, window: std::sync::Arc<winit::window::Window>) {
        use fio_app::native_menu::{install, AppTags};
        // `[Display] macos_native_menu_bar = False`: a bar in the window.
        if !fio_app::settings::display_bool_or(
            &self.ui.settings.read_text(),
            "macos_native_menu_bar",
            true,
        ) {
            return;
        }
        let titles: Vec<&str> = MENUS.iter().map(|(t, _)| *t).collect();
        let wake = Box::new(move || window.request_redraw());
        self.ui.native.up = install(
            &titles,
            AppTags {
                about: 0,
                settings: 1,
                quit: 2,
            },
            wake,
        );
    }

    /// What was chosen there, done; and what the menus hold now, shown.
    #[cfg(target_os = "macos")]
    pub(crate) fn native_menus_frame(&mut self) {
        if !self.ui.native.up {
            return;
        }
        for tag in fio_app::native_menu::chosen() {
            self.choose_native(tag);
        }
        fio_app::native_menu::sync(self.native_menus());
    }

    pub(crate) fn choose_native(&mut self, tag: usize) {
        let Some(line) = self.ui.native.lines.get(tag).cloned() else {
            return;
        };
        match line {
            Line::Run(a) => self.run(a),
            Line::Recent(p) => {
                self.guard_unsaved(Pending::Open(crate::loading::Source::File(p.into())))
            }
            Line::Dock(id) => {
                let on = self.ui.docks.get(id).is_some_and(|d| d.visible);
                self.ui.docks.set_visible(id, !on);
            }
            Line::Demo(p, d) => {
                let p = &fio_app::plugins::PLUGINS[p];
                self.open_demo(p, &p.demos[d]);
            }
            Line::Switch(i) => self.switch_plugin(i, !self.ui.settings.plugins.on(i)),
            Line::Place(class) => self.place_at_origin(class),
            Line::AboutPlugin(i) => self.ui.windows.plugin = Some(&fio_app::plugins::PLUGINS[i]),
            Line::Nothing => {}
        }
    }

    /// Every menu's lines now, in `MENUS`' order.
    pub(crate) fn native_menus(&mut self) -> Vec<Vec<Node>> {
        let read = std::fs::metadata(&self.ui.settings.path)
            .and_then(|m| m.modified())
            .ok();
        if self
            .ui
            .native
            .recent
            .as_ref()
            .is_none_or(|(at, _)| *at != read)
        {
            self.ui.native.recent = Some((read, self.recent_list()));
        }
        let mut lines: Vec<Line> = APP_MENU.into_iter().map(Line::Run).collect();
        let menus = MENUS
            .iter()
            .map(|(_, items)| self.native_items(items, &mut lines))
            .collect();
        self.ui.native.lines = lines;
        menus
    }

    fn native_items(&self, items: &[Item], lines: &mut Vec<Line>) -> Vec<Node> {
        let mut out = Vec::new();
        for it in items {
            match it {
                Item::Sep => out.push(Node::Sep),
                Item::Sub(title, sub) => {
                    out.push(Node::Sub(title.to_string(), self.native_items(sub, lines)))
                }
                Item::Act { act, .. } if APP_MENU.contains(act) => {}
                Item::Act {
                    label,
                    key,
                    act,
                    tip,
                    check,
                } => {
                    let key = key_of(&self.ui.settings.prefs, *act, key);
                    let label = self.dynamic_label(*act, label);
                    // "Position (Ctrl+P)": the system writes the key itself.
                    let label = label
                        .strip_suffix(&format!(" ({key})"))
                        .map(str::to_string)
                        .unwrap_or(label);
                    let node = native_line(
                        lines,
                        Line::Run(*act),
                        label,
                        tip,
                        self.enabled(*act),
                        check.then(|| self.checked(*act)),
                    );
                    out.push(match node {
                        Node::Item {
                            label,
                            tip,
                            enabled,
                            check,
                            tag,
                            ..
                        } => Node::Item {
                            label,
                            key,
                            tip,
                            enabled,
                            check,
                            tag,
                        },
                        n => n,
                    });
                }
                Item::Recent => {
                    let files = self.ui.native.recent.iter().flat_map(|(_, f)| f);
                    let mut sub: Vec<Node> = files
                        .map(|p| {
                            let name = std::path::Path::new(p)
                                .file_name()
                                .map_or(p.clone(), |n| n.to_string_lossy().into());
                            native_line(lines, Line::Recent(p.clone()), name, p, true, None)
                        })
                        .collect();
                    if sub.is_empty() {
                        sub.push(native_line(
                            lines,
                            Line::Nothing,
                            "No recent files",
                            "",
                            false,
                            None,
                        ));
                    }
                    out.push(Node::Sub("Recent".into(), sub));
                }
                Item::Docks => {
                    for d in self
                        .ui
                        .docks
                        .docks
                        .iter()
                        .filter(|d| d.id != fio_app::docks::DockId::Assets)
                    {
                        out.push(native_line(
                            lines,
                            Line::Dock(d.id),
                            d.id.menu_name(),
                            "",
                            true,
                            Some(d.visible),
                        ));
                    }
                }
                Item::Plugins => {
                    for (i, p) in fio_app::plugins::PLUGINS.iter().enumerate() {
                        let on = self.ui.settings.plugins.on(i);
                        let mut sub = Vec::new();
                        if on {
                            for (k, d) in p.demos.iter().enumerate() {
                                sub.push(native_line(
                                    lines,
                                    Line::Demo(i, k),
                                    d.label,
                                    d.tip,
                                    true,
                                    None,
                                ));
                            }
                        }
                        sub.push(Node::Sep);
                        sub.push(native_line(
                            lines,
                            Line::Switch(i),
                            "Enabled",
                            "",
                            true,
                            Some(on),
                        ));
                        sub.push(Node::Sep);
                        sub.push(native_line(
                            lines,
                            Line::Nothing,
                            "Add entity (at origin):",
                            "",
                            false,
                            None,
                        ));
                        for (label, class) in p.entities {
                            sub.push(native_line(
                                lines,
                                Line::Place(class),
                                format!("   {label}"),
                                "",
                                on && !self.playing(),
                                None,
                            ));
                        }
                        sub.push(Node::Sep);
                        sub.push(native_line(
                            lines,
                            Line::AboutPlugin(i),
                            "About…",
                            "",
                            true,
                            None,
                        ));
                        out.push(Node::Sub(p.name.into(), tidy(sub)));
                    }
                }
            }
        }
        tidy(out)
    }
}

fn native_line(
    lines: &mut Vec<Line>,
    does: Line,
    label: impl Into<String>,
    tip: &str,
    enabled: bool,
    check: Option<bool>,
) -> Node {
    lines.push(does);
    Node::Item {
        label: label.into(),
        key: "",
        tip: tip.into(),
        enabled,
        check,
        tag: lines.len() - 1,
    }
}

/// What waits on the unsaved-changes question.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Pending {
    New,
    /// File > Open...: ask which.
    AskOpen,
    Open(crate::loading::Source),
    AskPackage,
    /// Play a game package.
    Package(std::path::PathBuf),
    /// Open a map the Procedural Map Generator made.
    Generated(Box<fio_json::Value>),
    /// Open the map a save was made on, then play the save (`load` from the
    /// editor).
    LoadSave(crate::loading::Source, crate::savegame_ui::ReadSave),
    Exit,
}

/// Help > Keys: the shortcuts the native editor answers to.
pub(super) const OTHER_KEYS: &[(&str, &str)] = &[
    ("Shift+click in the 3D view", "Select (Settings can let a plain click select too)"),
    ("Shift+Alt+click", "Select the next object behind it"),
    ("P", "Show or hide Properties"),
    ("Ctrl+Tab", "Next 2D view"),
    ("Delete / Backspace", "Delete the selection"),
    ("Shift+Space", "Clone the selection: the copies follow the cursor until a click (Esc puts them away)"),
    ("[ / ]", "Grid smaller / larger; the terrain brush's size while it is out (Shift: its strength)"),
    ("1 / 2", "Select tool / Brush tool"),
    ("3 / 4 / 5", "Edit the selected brushes' or terrain's vertices / edges / faces (Ctrl on a brush's edge in Vertex mode adds a corner)"),
    ("R", "The 3D gizmo: Move, Rotate, Scale (Ctrl while dragging: the grid the other way)"),
    ("Shift+R", "Rotate the selection in a 2D view"),
    ("X, then Enter / Shift+Enter", "Clip: two points in a 2D view, then cut / split"),
    ("Ctrl+K", "Link the selected entity: drag to another"),
    ("Esc", "Back out of a drag, a tool, a mode, then the selection"),
    ("Shift+Click, Alt+Shift+Click in 3D", "Select, or what is behind"),
    ("Shift / Ctrl + wheel in 2D", "The selected light's radius / intensity"),
    ("Arrows (Shift: by more)", "Nudge in the 2D view under the pointer, else the one in front"),
    ("Shift+S", "Surface Inspector (as T)"),
    ("F", "Face Mode: click a face to texture it"),
    ("Page Up / Page Down", "Rotate the face's or the brush's textures"),
    ("Shift+5", "Fit the textures"),
    ("Arrows, Shift+Arrows", "Nudge, rotate the Surface Inspector's face"),
    ("Right drag + WASD/QE", "Fly the 3D view"),
    ("F9, in Play", "Split screen: a second player in, or out"),
    ("N, in Play", "Navigation: show or hide it"),
    ("[ / ], in Play", "Navigation: the mesh, patrols or mover paths before / next"),
    ("F9 / F10 / F11, recording navigation", "Pause, undo the last stretch, drop a node (split screen waits)"),
    ("Arrows, Right Ctrl, End", "The second player: walk and turn, jump, crouch"),
    ("Right Shift, Enter, Page Up / Page Down", "The second player: fire, use, previous / next weapon"),
    ("Gamepad", "The second player: A jump, B crouch, X use, right trigger fire, bumpers weapon, left stick in: run"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_working_shortcut_parses_and_none_repeats() {
        let b = bound();
        assert!(b.len() >= 10);
        let mut seen = std::collections::HashSet::new();
        for (label, key, _) in &b {
            let k = parse_key(key).unwrap_or_else(|| panic!("{label}: {key}"));
            assert!(seen.insert(k), "{key} bound twice");
        }
        assert_eq!(
            parse_key("Ctrl+Shift+R"),
            Some((Modifiers::COMMAND | Modifiers::SHIFT, Key::R))
        );
        assert_eq!(parse_key("F3"), Some((Modifiers::NONE, Key::F3)));
        assert_eq!(parse_key("Ctrl+Num++"), None);
    }

    fn find<'a>(items: &'a [Node], name: &str) -> Option<&'a Node> {
        items.iter().find_map(|n| match n {
            Node::Item { label, .. } if label == name => Some(n),
            Node::Sub(_, sub) => find(sub, name),
            _ => None,
        })
    }

    #[test]
    fn the_systems_menus_hold_and_do_what_the_windows_do() {
        let mut a = crate::console_tests::app("native-menu");
        let menus = a.native_menus();
        assert_eq!(menus.len(), MENUS.len());
        let at = |menus: &[Vec<Node>], title: &str| {
            MENUS
                .iter()
                .position(|(t, _)| *t == title)
                .map(|i| menus[i].clone())
                .unwrap()
        };
        // The application menu has these.
        for (menu, name) in [("File", "Exit"), ("File", "Settings..."), ("Help", "About")] {
            assert_eq!(find(&at(&menus, menu), name), None);
        }
        assert!(menus.iter().all(|m| !m.is_empty()
            && m.first() != Some(&Node::Sep)
            && m.last() != Some(&Node::Sep)));
        let mut choose = |menu: &str, name: &str| {
            let menus = a.native_menus();
            let Some(Node::Item {
                tag,
                enabled,
                check,
                ..
            }) = find(&at(&menus, menu), name).cloned()
            else {
                panic!("no {name}")
            };
            a.choose_native(tag);
            a.sim_home();
            (enabled, check)
        };
        assert_eq!(choose("View", "Opaque Triggers"), (true, Some(true)));
        assert_eq!(choose("View", "Opaque Triggers"), (true, Some(false)));
        assert_eq!(choose("View", "Properties/Console"), (true, Some(true)));
        assert_eq!(choose("View", "Properties/Console"), (true, Some(false)));
        // The renderers, first of all, the one in use ticked.
        assert!(
            matches!(&at(&menus, "View")[..4], [Node::Sub(t, sub), Node::Sub(d, modes), Node::Sub(c, cams), Node::Sep]
            if t == "Renderer" && sub.len() == RENDERERS.len() && d == "Display" && modes.len() == Display::ALL.len()
                && c == "Camera" && cams.len() == CameraMode::ALL.len() + 2)
        );
        assert_eq!(choose("View", "Classic"), (true, Some(true)));
        assert_eq!(choose("View", "Advanced"), (true, Some(false)));
        assert_eq!(choose("View", "Advanced"), (true, Some(true)));
        assert_eq!(choose("View", "Classic"), (true, Some(false)));
        assert_eq!(choose("Edit", "Undo"), (false, None));
        // The plugins are not shown (owner).
        assert!(!MENUS.iter().any(|(t, _)| *t == "Plugins"));
        assert_eq!(choose("Curve", "Cone"), (true, None));
        assert_eq!(choose("Edit", "Undo"), (true, None));
        assert_eq!(
            choose("Debug", "Position"),
            (true, None),
            "its key is not in its name"
        );
    }

    /// View > Camera > Editor > Streaming, its two lines: enabled, ticked.
    fn streaming(a: &mut crate::App) -> [(bool, bool); 2] {
        let menus = a.native_menus();
        let view = MENUS.iter().position(|(t, _)| *t == "View").unwrap();
        let sub = |items: &[Node], name: &str| {
            items
                .iter()
                .find_map(|n| match n {
                    Node::Sub(t, sub) if t == name => Some(sub.clone()),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("no {name}"))
        };
        let camera = sub(&menus[view], "Camera");
        // The editor's own at the top, a line under it (owner).
        assert!(matches!(&camera[0], Node::Sub(t, _) if t == "Editor"));
        assert!(matches!(camera[1], Node::Sep));
        let lines = sub(&sub(&camera, "Editor"), "Streaming");
        ["On (Default)", "Off (Whole world)"].map(|name| match find(&lines, name) {
            Some(Node::Item { enabled, check, .. }) => (*enabled, *check == Some(true)),
            _ => panic!("no {name}"),
        })
    }

    #[test]
    fn a_big_world_is_streamed_round_the_editors_camera() {
        const SWITCH: &str = r#",
    {"type": "BigWorldSettings", "pos": [0, 0, 0], "properties": {"id": "bw", "name": "bw", "activation_radius": 1024.0, "deactivation_radius": 1024.0}},
    {"type": "Light", "pos": [0, 64, 0], "properties": {"id": "lamp", "name": "lamp"}}"#;
        let far = |a: &crate::App| {
            (0..3)
                .map(|r| a.ed.world.brushes.is_parked(r))
                .collect::<Vec<_>>()
        };
        // None in the map: the whole world, greyed.
        let mut a = crate::console_tests::app("stream-none");
        a.cam.pos = [90_000.0, 100.0, 0.0];
        a.sync_scene();
        assert_eq!(streaming(&mut a), [(false, false), (false, true)]);
        a.run(A::EditorStreaming(true));
        a.sync_scene();
        a.sync_view_limit();
        assert_eq!(streaming(&mut a), [(false, false), (false, true)]);
        assert_eq!(
            (far(&a), a.ui.view_distance.limit()),
            (vec![false; 3], None)
        );

        // Given one, it is on.
        let mut a = crate::console_tests::app_with("stream", SWITCH);
        a.cam.pos = [90_000.0, 100.0, 0.0];
        a.sync_scene();
        a.sync_view_limit();
        assert_eq!(streaming(&mut a), [(true, true), (true, false)]);
        assert_eq!(
            (far(&a), a.ui.view_distance.limit()),
            (vec![true; 3], Some(1024.0))
        );
        assert_eq!((a.scene.triangle_count(), a.scene.lights.len()), (0, 0));
        let whole = a.scene.view_2d(0);
        assert!(!whole.0.is_empty(), "the 2D views show it all");
        // The camera brings it in.
        a.cam.pos = [0.0, 100.0, 0.0];
        a.sync_scene();
        let shown = a.scene.triangle_count();
        assert_eq!(far(&a), [false; 3]);
        assert!(shown > 0 && a.scene.view_2d(0) == whole);
        assert_eq!(a.scene.lights.len(), 3);
        // Off: all of it, from anywhere.
        a.cam.pos = [90_000.0, 100.0, 0.0];
        a.run(A::EditorStreaming(false));
        a.sync_scene();
        a.sync_view_limit();
        assert_eq!(streaming(&mut a), [(true, false), (true, true)]);
        assert_eq!(
            (far(&a), a.ui.view_distance.limit()),
            (vec![false; 3], None)
        );
        assert_eq!(a.scene.triangle_count(), shown);
        a.run(A::EditorStreaming(true));
        a.sync_scene();
        assert_eq!(far(&a), [true; 3]);
        // Nothing of it is an edit, and what is far is not "hidden".
        assert!(!a.ed.history.can_undo());
        assert_eq!(a.ed.unhide_all(), 0);
        // Play starts from the whole world and streams it round the player.
        a.toggle_play();
        assert_eq!(far(&a), [false; 3]);
        assert_eq!(streaming(&mut a), [(false, true), (false, false)]);
        a.toggle_play();
        a.sync_scene();
        assert_eq!(far(&a), [true; 3]);
    }
}
