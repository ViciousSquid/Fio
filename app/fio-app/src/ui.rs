//! The editor layout (egui, dark): menu bar, toolbar, outliner, inspector,
//! status bar, and a 2x2 view grid (3D, Top, Front, Side). Every scene
//! change goes through `fio_editor::Editor`, so undo/redo, selection and the
//! saved map follow the Python editor's rules (`fio-editor` tests).

use crate::gfx::{View2DUniform, ViewJob};
use crate::qt::ShowDialog;
use crate::{frame_camera, new_context, start_camera, App};
use egui::{pos2, vec2, Color32, Key, Modifiers, PointerButton, Rect, Sense, Stroke, StrokeKind};
use fio_app::console::ToastLevel;
use fio_app::settings::{Settings, ViewLayout};
use fio_app::view2d::View2D;
use fio_editor::ready::{pickups, Ready};
use fio_editor::{Arrow, Command, Editor, Mods, Tool, ViewKind};
use fio_json::Value;
use fio_world::ObjectRef;

#[path = "asset_browser_ui.rs"]
mod asset_browser_ui;
#[path = "decal_tool_ui.rs"]
mod decal_tool_ui;
#[path = "dock_ui.rs"]
pub(crate) mod dock_ui;
pub(crate) use dock_ui::menu_check;
#[path = "hierarchy_tree_ui.rs"]
mod hierarchy_tree_ui;
#[path = "hierarchy_ui.rs"]
mod hierarchy_ui;
#[cfg(test)]
#[path = "review_tests.rs"]
mod review_tests;
use hierarchy_tree_ui::Outline;
#[path = "menus.rs"]
pub(crate) mod menus;
pub(crate) use menus::Pending;
#[path = "surface_inspector_ui.rs"]
pub(crate) mod surface_inspector_ui;
pub(crate) use surface_inspector_ui::texture_size;
#[cfg(test)]
#[path = "surface_tests.rs"]
mod surface_tests;
#[path = "toolbar.rs"]
pub(crate) mod toolbar;

pub(crate) enum Dialog {
    None,
    /// Which file: to open, to save to.
    File(
        Box<crate::file_dialog::FileDialog>,
        crate::files_ui::FileFor,
    ),
    /// Save As, as another game's `.map`.
    Convert(Box<crate::convert_ui::Convert>),
    /// View > Reset Layout's question.
    ResetLayout,
    /// "You have unsaved changes." before New, Open or Exit.
    Unsaved(menus::Pending),
    /// Help > Keys.
    Keys,
    /// Help > About.
    About,
    /// A delta save made on another map (`_confirm_force_delta`), and what
    /// is said of it if it is not applied.
    ForceDelta(crate::savegame_ui::ReadSave, String),
    /// The console's `delete all <type>` (`_confirm_bulk_delete`): what
    /// would go, the type as typed, and the question.
    DeleteAll {
        objects: Vec<fio_world::ObjectRef>,
        type_name: String,
        question: String,
    },
    /// The console's `bind` with no arguments: the next key pressed (while
    /// `listening`), and the command it is to run.
    Bind {
        key: String,
        command: String,
        listening: bool,
    },
    /// `bind` on a key that has a command: whether to replace it.
    BindOver {
        key: String,
        old: String,
        command: String,
    },
}
pub(crate) struct UiState {
    pub tool: Tool,
    pub views: [View2D; 3],
    pub(crate) framed: [bool; 3],
    /// The 2D view with the left button down in it.
    pub(crate) pressing: Option<usize>,
    /// The 2D view under the pointer (arrow-key nudges go there).
    pub(crate) hovered_view: Option<usize>,
    /// The 2D view last under the pointer.
    last_view: usize,
    /// Snapped right-click point per view (the add-entity menu).
    menu_at: [[f64; 2]; 3],
    /// What the last right-click may convert (the menu's "Convert To:").
    menu_targets: fio_editor::convert::ConvertTargets,
    /// The look of a LogicSwap that the 3D view shows.
    pub(crate) swap: crate::swap_ui::SwapView,
    /// What was just done, until the next frame tells the Debug Console.
    pub status: String,
    pub last_status: String,
    /// The console's end when it was last told.
    console_mark: u64,
    pub filter: String,
    pub(crate) dialog: Dialog,
    pub(crate) export: crate::packages_ui::ExportUi,
    pub quit: bool,
    pub frame_ms: f64,
    /// Play: wall time of the last batch of ticks on the simulation thread.
    pub sim_ms: f64,
    /// What the last frame cost the render thread (recording, submission
    /// and the GPU wait), in ms.
    pub render_ms: f64,
    /// When F11 last changed the level of quality.
    pub renderer_cycled: Option<std::time::Instant>,
    pub dt: f32,
    pub flying: bool,
    pub scene_visible: bool,
    /// Where the 3D view was drawn last.
    pub view3d: Option<Rect>,
    pub(crate) pointer_world: Option<(ViewKind, [f64; 2])>,
    /// The 2D views shown this frame (rendered after the UI pass).
    pub jobs: Vec<ViewJob>,
    /// The shown 2D tab (tabbed layout), into `TAB_VIEWS`.
    pub tab: usize,
    pub settings: Settings,
    pub(crate) settings_win: Option<crate::settings_ui::SettingsWin>,
    pub(crate) show_tables: bool,
    /// Debug > Debug Tables (`crate::debug_tables_ui`).
    pub(crate) tables: crate::debug_tables_ui::DebugTablesUi,
    /// Debug > Profiler.
    pub profiler: crate::profiler::Profiler,
    /// View > Visibility (the toolbar's eye).
    pub visgroups: crate::visgroups_ui::VisgroupsWin,
    /// Its Sections tab: which are hidden in the views.
    pub sections: fio_app::sections::EditorSections,
    pub procedural: crate::procedural_ui::ProceduralWin,
    /// The arena in the map, section by section.
    pub sections3: crate::prefab_ui::Sections,
    /// The newest undo step of a level the generator made, when it opened.
    pub generated: Option<u64>,
    /// The Surface Inspector (T) and the face it is on.
    surface: surface_inspector_ui::SurfaceWin,
    /// The Decal tool.
    pub(crate) decal: decal_tool_ui::DecalTool,
    /// The GUI Editor windows (`crate::gui_editor_ui`).
    pub(crate) gui_editor: crate::gui_editor_ui::GuiEditors,
    /// Tools > Terrain Generator (`crate::terrain_edit_ui`).
    pub terrain: crate::terrain_edit_ui::TerrainUi,
    /// Tools > Logic Graph Editor….
    pub logic_graph: crate::logic_graph_ui::LogicGraphWin,
    /// Tools > Logic Wizard….
    pub logic_wizard: crate::logic_wizard_ui::LogicWizard,
    /// Tools > Cutscenes....
    pub cutscene: crate::cutscene_wizard_ui::CutsceneWin,
    /// The models and icons `Editor::shapes` was told of.
    pub(crate) shapes_seen: Option<(u64, usize)>,
    /// The edited brushes' vertex, edge or face handles (`view2d_tools`).
    pub(crate) handles3: crate::view2d_tools::HandlesCache,
    /// The brushes flashing after a paste, and until when.
    pub(crate) flash: Option<(std::time::Instant, Vec<fio_world::Handle>)>,
    /// Ctrl+K's drag.
    pub(crate) link: Option<crate::view2d_tools::LinkTool>,
    /// A LogicCamera being aimed, and one the 3D view is seen through.
    pub(crate) aim: Option<crate::camera_aim::Aim>,
    pub(crate) through: Option<crate::camera_aim::Through>,
    /// What the left button holds in the 3D view.
    pub(crate) press3: Option<crate::view3d_tools::Press3>,
    /// The wires of what `pick` selected in Play.
    pub(crate) pick_wires: Option<crate::view3d_tools::PickWires>,
    /// The 2D views' smaller sides, as last shown.
    pub(crate) view2d_least: [f32; 3],
    /// The right click under way is not for the menu.
    pub(crate) menu_skip: bool,
    /// The terrain's handle being dragged in a 2D view.
    pub(crate) terrain_pull: Option<crate::view2d_tools::TerrainPull>,
    /// The selected terrain's height range: (terrains, index, range).
    pub(crate) terrain_range: std::cell::RefCell<Option<(usize, usize, [f64; 2])>>,
    /// The Curves panel and what of curves the views hold.
    pub curves: crate::curves_ui::CurvesWin,
    /// Tools > Custom Items..., and the reports and Colours (`windows_ui`).
    pub items: Option<crate::items_ui::ItemsWin>,
    pub windows: crate::windows_ui::Windows,
    /// The 3D view's ground grid is drawn (G), this far each way
    /// (`set_world_size`).
    pub ground_grid: bool,
    pub world_size: i64,
    /// View > HD preview: Advanced draws the editor's 3D view too.
    pub hd_preview: bool,
    /// Hollow and Room (`crate::csg_ui`).
    pub csg: crate::csg_ui::Csg,
    pub previews: crate::preview_ui::Previews,
    pub outline: Outline,
    /// Each 2D view's type labels as laid out last.
    pub(crate) type_labels: [Option<(TypeLabelsKey, Vec<egui::Shape>)>; 3],
    /// The objects the Scene Hierarchy's right-click menu is open on.
    pub hierarchy_targets: Vec<ObjectRef>,
    /// Bytes uploaded and views rendered by the previous frame.
    pub uploaded: usize,
    pub views_drawn: usize,
    /// The dock windows (`fio_app::docks`), drawn by `dock_ui`.
    pub docks: fio_app::docks::Docks,
    title_drag: Option<dock_ui::TitleDrag>,
    /// The title of a panel's own window was taken hold of here (points).
    pub(crate) panel_grab: Option<egui::Pos2>,
    /// Such a panel is held, with Shift, over this point of Fio's window.
    pub(crate) panel_over: Option<egui::Pos2>,
    /// A panel just dropped in: fitted to the window as it is drawn.
    pub(crate) fit_floating: Option<fio_app::docks::DockId>,
    /// The rect the docks were laid out in last frame.
    pub(crate) dock_full: Rect,
    /// Each 2D view's label, remade only when the grid size changes.
    labels: [(i64, String); 3],
    /// The Filter menu's groups (edit only; Play shows everything).
    pub view_filters: fio_app::filters::ViewFilters,
    /// `World::groups_stamp` of the visgroups and cordon `view_filters` has.
    pub view_filters_stamp: u64,
    /// The `view_filters.level_version` last written into the map.
    pub view_filters_written: u64,
    /// The tool strip's icons, decoded once.
    pub(crate) icons: toolbar::Icons,
    /// The tool strip being moved by its grip.
    tool_drag: Option<toolbar::GripDrag>,
    /// The buttons its menu took off it.
    pub(crate) hidden_buttons: toolbar::Hidden,
    /// The start's grey this frame (1 to 0), and where Play is, which has none.
    pub(crate) grey: f32,
    pub(crate) play_at: Rect,
    pub(crate) native: menus::NativeMenus,
    /// The menu and status bars' height together, as last drawn.
    bars_height: f32,
    /// Where the bottom bar's fields end, as last drawn.
    bar_fields: f32,
    /// The smallest window asked for (pixels), so it is asked for once.
    least_window: Option<(u32, u32)>,
    /// The scene's `filtered_version` the editor's pick set was copied at.
    pub filtered_seen: Option<u64>,
    /// The Debug Console's log, history and input line (`console.rs`).
    pub console: fio_app::console::Console,
    /// The Properties dock's shown tab: the properties, else the console
    /// (the console at launch: owner, 2026-12-16; Python opens on Properties).
    pub console_tab: bool,
    /// What was selected when a 2D view was pressed: a new selection made
    /// there brings the properties up (`_focus_properties_tab`).
    pub(crate) props_after: Option<Vec<fio_world::ObjectRef>>,
    /// The arrow keys' run of nudges, one undo step.
    nudges: surface_inspector_ui::Run,
    /// The window's title, as last set.
    pub title: String,
    /// Help > Keys' search.
    keys_find: String,
    /// Navigation's bar, tab and tools (`nav_ui.rs`).
    pub(crate) nav: crate::nav_ui::NavUi,
    /// Play's console overlay (the key below Esc) is open.
    pub console_overlay: bool,
    /// The thread that holds the disk caches under their limit, and what it
    /// has to say (`App::prune_caches`).
    pub pruning: Option<std::thread::JoinHandle<()>>,
    pub pruned: Option<std::sync::mpsc::Receiver<String>>,
    /// The 3D view's view distance and far-plane fog (the console's
    /// `r_viewdistance`, `r_fog*`, `ambient`); the renderer is given a copy
    /// when it changes.
    pub view_distance: fio_app::view_distance::ViewDistance,
    /// View > Camera: Play's camera, now or when it starts.
    pub camera_mode: fio_sim::play_camera::CameraMode,
    /// View > Display, and what it showed before `r_wireframe` turned
    /// Wireframe on (`_display_before_wireframe`).
    pub display: fio_app::brush_shapes::Display,
    pub display_before: fio_app::brush_shapes::Display,
    /// View > Opaque Triggers (`show_triggers_as_solid`).
    pub opaque_triggers: bool,
    /// The Asset Browser dock (`asset_browser_ui`).
    pub(crate) assets: asset_browser_ui::Browser,
}

impl UiState {
    pub fn new(settings: Settings) -> Self {
        UiState {
            tool: Tool::Select,
            views: ViewKind::ALL.map(View2D::new),
            framed: [false; 3],
            pressing: None,
            hovered_view: None,
            last_view: 0,
            menu_at: [[0.0; 2]; 3],
            menu_targets: Default::default(),
            swap: Default::default(),
            status: String::new(),
            last_status: String::new(),
            console_mark: 0,
            filter: String::new(),
            dialog: Dialog::None,
            export: Default::default(),
            quit: false,
            frame_ms: 0.0,
            sim_ms: 0.0,
            render_ms: 0.0,
            renderer_cycled: None,
            dt: 0.016,
            flying: false,
            scene_visible: true,
            view3d: None,
            pointer_world: None,
            jobs: Vec::new(),
            tab: 0,
            settings_win: None,
            show_tables: false,
            tables: Default::default(),
            profiler: Default::default(),
            visgroups: Default::default(),
            sections: Default::default(),
            procedural: Default::default(),
            sections3: Default::default(),
            generated: None,
            surface: Default::default(),
            decal: Default::default(),
            gui_editor: Default::default(),
            terrain: Default::default(),
            logic_graph: Default::default(),
            logic_wizard: Default::default(),
            cutscene: Default::default(),
            shapes_seen: None,
            handles3: Default::default(),
            flash: None,
            link: None,
            press3: None,
            pick_wires: None,
            view2d_least: [0.0; 3],
            menu_skip: false,
            terrain_pull: None,
            terrain_range: Default::default(),
            curves: Default::default(),
            items: None,
            windows: Default::default(),
            csg: Default::default(),
            previews: Default::default(),
            aim: None,
            through: None,
            ground_grid: true,
            world_size: 2048,
            hd_preview: true,
            outline: Outline::default(),
            type_labels: Default::default(),
            hierarchy_targets: Vec::new(),
            uploaded: 0,
            views_drawn: 0,
            docks: {
                let mut d = fio_app::docks::Docks::new(settings.layout);
                d.load_ini(&fio_app::settings::read_ini(&settings.path));
                d
            },
            title_drag: None,
            panel_grab: None,
            panel_over: None,
            fit_floating: None,
            dock_full: Rect::NOTHING,
            labels: Default::default(),
            view_filters: Default::default(),
            view_filters_written: 0,
            view_filters_stamp: 0,
            icons: Default::default(),
            tool_drag: None,
            hidden_buttons: Default::default(),
            grey: 0.0,
            play_at: Rect::ZERO,
            native: Default::default(),
            bars_height: 0.0,
            bar_fields: 0.0,
            least_window: None,
            filtered_seen: None,
            console: Default::default(),
            console_tab: true,
            props_after: None,
            nudges: Default::default(),
            title: String::new(),
            keys_find: String::new(),
            nav: Default::default(),
            console_overlay: false,
            pruning: None,
            pruned: None,
            view_distance: Default::default(),
            camera_mode: Default::default(),
            display: Default::default(),
            display_before: Default::default(),
            opaque_triggers: true,
            assets: {
                let mut b = asset_browser_ui::Browser::default();
                b.load_ini(&fio_app::settings::read_ini(&settings.path));
                b
            },
            settings,
        }
    }

    /// Ask the console's "Delete all" question (the answer runs
    /// `App::delete_all_answered`).
    pub fn ask_delete_all(
        &mut self,
        objects: Vec<fio_world::ObjectRef>,
        type_name: String,
        question: String,
    ) {
        self.dialog = Dialog::DeleteAll {
            objects,
            type_name,
            question,
        };
    }
}

/// Escape or Enter in a question whose default is No.
fn ui_no_by_default(ctx: &egui::Context) -> Option<bool> {
    ctx.input(|i| i.key_pressed(Key::Escape) || i.key_pressed(Key::Enter))
        .then_some(false)
}

/// The 2D tab bar: its labels, and the view each tab shows (indices
/// into `ViewKind::ALL`: Top, Front, Side).
const TAB_LABELS: [&str; 3] = ["Top (XZ)", "Side (YZ)", "Front (XY)"];
pub(crate) const TAB_VIEWS: [usize; 3] = [0, 2, 1];

/// The 2D views' grid colours (Edit > Colours...; the origin lines green).
const fn hex(c: fio_app::colours::Rgb) -> [f32; 4] {
    [
        c[0] as f32 / 255.0,
        c[1] as f32 / 255.0,
        c[2] as f32 / 255.0,
        1.0,
    ]
}
const GRID_ORIGIN: [f32; 4] = hex([0, 255, 0]);

/// Cull Dist's tooltip (`editor/ui.py`).
const CULL_TIP: &str = "Maximum render distance. Nothing is drawn beyond it, and the fog \
fades geometry out before the clip so there is no pop-out.\n\
Updates live. Console: r_viewdistance / cullfogdist / \
cullfogdistance / r_fogdistance / r_fogdensity / r_fogcolor.";

pub(crate) const CAMERA_TIP: &str =
    "Play's camera. First Person: through the player's eyes. Third Person: from behind\n\
and above. Overhead: a top-down view (GTA 1 / Alien Swarm style). In Play, the\n\
console's cam command switches it (cam 1, cam 2, cam 3).";

/// The tooltip of View > Quality's lines.
pub(crate) const QUALITY_TIP: &str = "How much the 3D view is drawn with, for this computer's \
graphics (also Settings > Advanced, which has each of its parts).\n\
Automatic goes by the graphics card and the processor. Low is for the weakest: simple lighting,\n\
fewer pixels and smaller shadows. High is the whole picture, Ultra finer still.\n\
What was set by hand in Settings > Advanced stays as it is at every level.\n\
Changes at once; F11 goes to the next one.";

pub(crate) fn object_label(ed: &Editor, o: ObjectRef) -> String {
    match o {
        ObjectRef::Brush(h) => {
            let Some(r) = ed.world.brushes.row(h) else {
                return "?".into();
            };
            let rec = &ed.world.brushes.records[r];
            match rec
                .get("name")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            {
                Some(n) => format!("Brush {r}: {n}"),
                None if fio_geometry::brush::is_curve(rec) => format!("Curve {r}"),
                None => format!("Brush {r}"),
            }
        }
        ObjectRef::Thing(h) => {
            let Some(r) = ed.world.things.row(h) else {
                return "?".into();
            };
            let name = &*ed.world.things.names[r];
            let kind = ed.world.things.shape[r]
                .get("type")
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| ed.world.things.kind[r].to_string());
            let kind = fio_app::props::shown_kind(&kind);
            if name.is_empty() {
                kind.to_string()
            } else {
                format!("{kind}: {name}")
            }
        }
    }
}

/// Settings > Tooltips: with `on` false, no help appears over what is drawn
/// until [`unhush`] (an unreachable delay). What to put back.
pub(crate) fn hush(ctx: &egui::Context, on: bool) -> Option<f32> {
    (!on).then(|| {
        let was = ctx.global_style().interaction.tooltip_delay;
        ctx.global_style_mut(|s| s.interaction.tooltip_delay = 1e6);
        was
    })
}

pub(crate) fn unhush(ctx: &egui::Context, was: Option<f32>) {
    if let Some(delay) = was {
        ctx.global_style_mut(|s| s.interaction.tooltip_delay = delay);
    }
}

impl App {
    pub(crate) fn draw_ui(&mut self, ui: &mut egui::Ui) {
        self.autocaulk_escape(ui.ctx());
        self.shortcuts(ui);
        self.bound_keys(ui.ctx());
        let screen = ui.ctx().content_rect();
        ui.ctx()
            .layer_painter(egui::LayerId::background())
            .rect_filled(screen, 0.0, crate::qt::p().backdrop);
        self.report_status();
        self.net_frame();
        if self.kiosk.on && self.playing() {
            // The game has the window (`enter_kiosk_mode`): no bars, no
            // docks, and none of the editor's work for them.
            self.ui.hovered_view = None;
            self.ui.pointer_world = None;
            self.ui.scene_visible = true;
            egui::CentralPanel::no_frame().show(ui, |ui| {
                let all = ui.available_rect_before_wrap();
                self.view3d(ui, all);
            });
            self.dialogs(ui.ctx());
            self.dice_window(ui.ctx());
            self.networking_window(ui.ctx());
            return;
        }
        let bar = |panel: egui::Panel| panel.frame(crate::qt::bar_frame());
        // macOS has the menus along the top of the screen.
        if !self.ui.native.up {
            bar(egui::Panel::top("menu")).show(ui, |ui| self.menu_bar(ui));
        }
        // Qt's order: the status bar spans the window; the tool strip runs
        // down the right between the menu and it.
        bar(egui::Panel::bottom("status")).show(ui, |ui| self.status_bar(ui));
        // The tool strip's toolbar areas (Python allows top, bottom, right).
        let area = ui.available_rect_before_wrap();
        self.ui.bars_height = screen.height() - area.height();
        let strip = self.strip(self.ui.docks.toolbar, area, ui.ctx());
        let tips = self.ui.settings.prefs.toolbar_tooltips;
        let quiet = hush(ui.ctx(), tips);
        self.tool_strip_panel(ui, fio_app::docks::ToolbarPlace::Top, strip);
        self.tool_strip_panel(ui, fio_app::docks::ToolbarPlace::Bottom, strip);
        self.tool_strip_panel(ui, fio_app::docks::ToolbarPlace::Right, strip);
        unhush(ui.ctx(), quiet);
        egui::CentralPanel::no_frame().show(ui, |ui| self.dock_area(ui));
        let quiet = hush(ui.ctx(), tips);
        self.tool_strip_floating(ui.ctx(), strip);
        unhush(ui.ctx(), quiet);
        self.tool_strip_drag(ui.ctx(), area);
        self.dialogs(ui.ctx());
        self.export_window(ui.ctx());
        self.dice_window(ui.ctx());
        self.networking_window(ui.ctx());
        self.autocaulk_window(ui.ctx());
        self.settings_window(ui.ctx());
        self.debug_tables(ui.ctx());
        self.profiler_window(ui.ctx());
        self.visgroups_window(ui.ctx());
        self.ai_debug_windows(ui.ctx());
        self.bot_brains_window(ui.ctx());
        self.inspect_windows(ui.ctx());
        self.surface_inspector_window(ui.ctx());
        self.decal_window(ui.ctx());
        self.gui_editor_windows(ui.ctx());
        self.terrain_window(ui.ctx());
        self.logic_graph_window(ui.ctx());
        self.logic_wizard_window(ui.ctx());
        self.cutscene_window(ui.ctx());
        self.curves_window(ui.ctx());
        self.tool_windows(ui.ctx());
        self.walls_window(ui.ctx());
        self.items_window(ui.ctx());
        self.autosave_frame(ui.ctx());
    }

    /// F11 (`key_cycle_renderer`): the next level of quality, in the editor
    /// and in Play; presses closer than half a second apart are
    /// ignored.
    pub(crate) fn cycle_quality(&mut self) {
        let now = std::time::Instant::now();
        if self
            .ui
            .renderer_cycled
            .is_none_or(|t| now.duration_since(t).as_secs_f64() >= 0.5)
        {
            self.ui.renderer_cycled = Some(now);
            let next = self.ui.settings.level().next();
            self.choose_quality(Some(next));
        }
    }

    /// The window is never made too small for the tool strip's buttons: tall
    /// enough for a strip that runs top to bottom, where the screen has the
    /// height for one (`Strip::fitted` lays it along the top where not), and
    /// wide enough for one that runs across.
    pub(crate) fn keep_strip_room(&mut self, window: &winit::window::Window, ctx: &egui::Context) {
        /// What the desktop's own bars and the title bar take, about.
        const DESKTOP: f64 = 90.0;
        if self.ui.bars_height <= 0.0 {
            return;
        }
        let ppp = ctx.pixels_per_point();
        let px = |points: f32| (points * ppp).ceil() as u32;
        let screen = window
            .current_monitor()
            .map(|m| m.size())
            .filter(|s| s.width > 0 && s.height > 0);
        let desktop = (DESKTOP * window.scale_factor()) as u32;
        let mut h = px(360.0);
        if self.ui.docks.toolbar.vertical() {
            let tall = px(toolbar::least_run(true, self.ui.hidden_buttons) + self.ui.bars_height);
            if screen.is_none_or(|s| tall + desktop <= s.height) {
                h = tall;
            }
        }
        // The bottom bar needs the more: its fields, as they are drawn, and
        // Play. (Its right margin is its left one.)
        let bar = toolbar::least_bar(self.ui.bar_fields)
            + f32::from(crate::qt::bar_frame().inner_margin.right);
        let w = px(toolbar::least_run(false, self.ui.hidden_buttons).max(bar))
            .min(screen.map_or(u32::MAX, |s| s.width));
        if self.ui.least_window == Some((w, h)) {
            return;
        }
        self.ui.least_window = Some((w, h));
        window.set_min_inner_size(Some(winit::dpi::PhysicalSize::new(w, h)));
        let now = window.inner_size();
        if (now.width < w || now.height < h)
            && !window.is_maximized()
            && window.fullscreen().is_none()
        {
            let _ = window.request_inner_size(winit::dpi::PhysicalSize::new(
                now.width.max(w),
                now.height.max(h),
            ));
        }
    }

    pub(crate) fn shortcuts(&mut self, ui: &mut egui::Ui) {
        if self.gui_editor_keys(ui) {
            return;
        }
        self.logic_graph_keys(ui.ctx());
        self.bend_keys(ui);
        if ui.ctx().egui_wants_keyboard_input() {
            return;
        }
        let cmd = Modifiers::COMMAND;
        // Cmd+Shift+Z redoes too (macOS's convention; Ctrl+Y is the menu's).
        if !self.playing() && ui.input_mut(|i| i.consume_key(cmd | Modifiers::SHIFT, Key::Z)) {
            self.redo();
        }
        self.menu_shortcuts(ui);
        // (Before Play's own key, which would take it for its own.)
        let alone = menus::parse_key(&self.ui.settings.prefs.keys.play_mode)
            .filter(|(m, _)| !m.shift && !self.playing() && !self.nothing_open())
            .is_some_and(|(m, key)| {
                ui.input_mut(|i| i.consume_key(m | Modifiers::SHIFT, key))
            });
        if alone {
            self.play_alone();
        }
        let k = |m: Modifiers, key: Key| ui.input_mut(|i| i.consume_key(m, key));
        // `[Shortcuts]` may move these.
        let keys = &self.ui.settings.prefs.keys;
        let moved = [
            &keys.play_mode,
            &keys.cycle_renderer,
            &keys.sysmon,
            &keys.toggle_wireframe,
            &keys.show_connections,
        ]
        .map(|k| menus::parse_key(k));
        let console = (self.playing() && keys.console != "`")
            .then(|| menus::parse_key(&keys.console))
            .flatten();
        let mut hit = |key: Option<(Modifiers, Key)>| key.is_some_and(|(m, key)| k(m, key));
        let ([play, cycle, sysmon, wire, links], console) = (moved.map(&mut hit), hit(console));
        if play {
            self.play_or_open();
        }
        // Play's console, moved from the key below Escape (which still
        // opens it).
        if console {
            self.toggle_console();
        }
        if sysmon {
            self.toggle_sysmon();
        }
        if wire {
            self.cmd_wireframe("");
        }
        if cycle {
            self.cycle_quality();
        }
        if self.playing() {
            return;
        }
        // A key the user bound wins over the editor's own that no menu has
        // (`_has_user_binding`).
        self.bound_keys(ui.ctx());
        if links {
            self.toggle_connection_links();
        }
        // An open menu takes the Esc that closes it.
        if ui.input(|i| i.key_pressed(Key::Escape)) && egui::Popup::is_any_open(ui.ctx()) {
            return;
        }
        self.nav_keys_pressed(ui);
        self.sections_keys(ui);
        // The Decal tool's keys and the Surface Inspector's face come first.
        self.decal_keys(ui);
        self.surface_keys(ui);
        self.brush_keys(ui);
        self.curve_keys(ui);
        self.tool_keys(ui);
        let k = |m: Modifiers, key: Key| ui.input_mut(|i| i.consume_key(m, key));
        if k(Modifiers::SHIFT, Key::Space) {
            self.clone_sel();
        }
        if k(Modifiers::NONE, Key::Delete) || k(Modifiers::NONE, Key::Backspace) {
            if !self.clear_parts() {
                self.edit(Command::Delete);
            }
        }
        if k(Modifiers::CTRL, Key::Tab) {
            // MainWindow.cycle_2d_view: the next 2D tab (Hammer: the next
            // 2D dock of the 2D area).
            match self.ui.settings.layout {
                ViewLayout::Radiant => self.ui.tab = (self.ui.tab + 1) % 3,
                // All of them are on show.
                ViewLayout::Hammer => {}
            }
        }
        if k(Modifiers::NONE, Key::P) {
            // The Properties dock's toggle action (shortcut P).
            let on = self
                .ui
                .docks
                .get(fio_app::docks::DockId::Properties)
                .is_some_and(|d| d.visible);
            self.ui
                .docks
                .set_visible(fio_app::docks::DockId::Properties, !on);
        }

        // F: the Asset Browser's FACE button; Esc leaves Face Mode.
        if k(Modifiers::NONE, Key::F) {
            let on = self.ui.assets.face_mode;
            self.toggle_face_mode(!on);
        }
        if self.ui.assets.face_mode && k(Modifiers::NONE, Key::Escape) {
            self.toggle_face_mode(false);
        }

        // Shift+R: the free-rotate tool on / off; Esc aborts its drag, or
        // leaves it.
        if k(Modifiers::SHIFT, Key::R) {
            let on = !self.ed.rotate_mode;
            self.edit(Command::SetRotateMode(on));
        }
        // R alone: the 3D gizmo's next mode.
        if k(Modifiers::NONE, Key::R) {
            let next = self.ed.gizmo_mode().next();
            self.edit(Command::SetGizmoMode(next));
        }
        if self.ed.rotate_mode && k(Modifiers::NONE, Key::Escape) {
            if self.ed.rotating().is_some_and(|r| r.dragging) {
                self.edit(Command::CancelRotate);
            } else {
                self.edit(Command::SetRotateMode(false));
            }
        }
        if k(Modifiers::NONE, Key::G) {
            self.ui.ground_grid = !self.ui.ground_grid;
        }
        // (In Play they step through the navigation shown: `nav_show.rs`.)
        if !self.playing() && k(Modifiers::NONE, Key::OpenBracket) {
            self.edit(Command::GridHalve);
        }
        if !self.playing() && k(Modifiers::NONE, Key::CloseBracket) {
            self.edit(Command::GridDouble);
        }
        {
            // The view under the pointer, else the one in front.
            let view = self
                .ui
                .hovered_view
                .map_or_else(|| self.active_2d_view(), |v| ViewKind::ALL[v]);
            for (key, arrow) in [
                (Key::ArrowUp, Arrow::Up),
                (Key::ArrowDown, Arrow::Down),
                (Key::ArrowLeft, Arrow::Left),
                (Key::ArrowRight, Arrow::Right),
            ] {
                for shift in [false, true] {
                    let m = if shift {
                        Modifiers::SHIFT
                    } else {
                        Modifiers::NONE
                    };
                    if k(m, key) {
                        // A key held, or tapped quickly, is one undo step.
                        let run = self.ui.nudges.now(std::time::Duration::from_millis(500));
                        self.edit(Command::Burst {
                            run,
                            label: "Nudge".into(),
                            commands: vec![Command::Nudge { view, arrow, shift }],
                        });
                    }
                }
            }
        }
    }

    fn undo(&mut self) {
        self.edit(Command::Undo);
    }

    fn redo(&mut self) {
        self.edit(Command::Redo);
    }

    fn clone_sel(&mut self) {
        let view = self.ui.hovered_view.map(|v| ViewKind::ALL[v]);
        self.edit(Command::CloneCarry { view });
    }

    pub(crate) fn save(&mut self) {
        self.save_then(None);
    }

    /// Save, then go on with `then` once the map is on the disk (Save As
    /// may ask where first; cancelled, `then` is dropped).
    pub(crate) fn save_then(&mut self, then: Option<Pending>) {
        self.sim_home();
        // Never the game in progress: what is saved is the map.
        if self.playing() {
            self.toggle_play();
        }
        let Some(path) = &self.ed.path else {
            return self.save_as(then);
        };
        if fio_app::user_paths::shipped(&self.root, path) {
            // Saving it in place would write inside the install, which the
            // next build replaces (and break a signed Fio.app's signature).
            let text = "Shipped maps are saved as a copy in your maps folder";
            self.ui.console.toast(ToastLevel::Info, text, None);
            return self.save_as(then);
        }
        self.write_view_filters();
        // At once: New, Open and Exit go ahead after it.
        self.edit_now(Command::Save);
        if let Some(then) = then.filter(|_| !self.ed.is_modified() && !self.nav_unsaved()) {
            self.proceed(then);
        }
    }

    /// A map (or a game package) asked for from outside: on the command
    /// line, from Finder, or dropped on the window.
    pub(crate) fn open_asked(&mut self, path: std::path::PathBuf) {
        if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("json"))
        {
            self.guard_unsaved(Pending::Open(crate::loading::Source::File(path)));
        } else if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("fiopak"))
        {
            self.guard_unsaved(Pending::Package(path));
        } else {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            self.ui.console.toast(
                ToastLevel::Error,
                format!(
                    "Fio cannot open {name}: it opens maps (.json) and game packages (.fiopak)"
                ),
                None,
            );
        }
    }

    /// Write the visgroups and the cordon into the map, as Python's
    /// `to_level_data` saves them: only when used, without the ids of
    /// deleted objects. Not an undo step; the map is left modified.
    pub(crate) fn write_view_filters(&mut self) {
        // The map's own have changed since (a cut brush's pieces joined its
        // visgroups, or that was undone): they are the ones to keep.
        if self.ed.world.groups_stamp() != self.ui.view_filters_stamp
            && self.ui.view_filters.level_version == self.ui.view_filters_written
        {
            return self.load_view_filters();
        }
        let f = &self.ui.view_filters;
        self.ui.view_filters_written = f.level_version;
        let (groups, cordon) = if f.used() {
            let w = &self.ed.world;
            let live: std::collections::HashSet<&str> = w
                .brushes
                .ids
                .iter()
                .chain(w.things.ids.iter())
                .map(|i| &**i)
                .filter(|i| !i.is_empty())
                .collect();
            let (g, c) = f.to_level_data(Some(&live));
            (Some(g), Some(c))
        } else {
            (None, None)
        };
        self.ed.set_level_value("visgroups", groups);
        self.ed.set_level_value("cordon", cordon);
        self.ui.view_filters_stamp = self.ed.world.groups_stamp();
    }

    /// The map's visgroups and cordon (`load_level_data`).
    pub(crate) fn load_view_filters(&mut self) {
        let w = &self.ed.world;
        self.ui
            .view_filters
            .load_level_data(w.level_value("visgroups"), w.level_value("cordon"));
        self.ui.view_filters_written = self.ui.view_filters.level_version;
        self.ui.view_filters_stamp = self.ed.world.groups_stamp();
    }

    pub(crate) fn after_load(&mut self) {
        self.grey.hurry(std::time::Instant::now());
        self.net.same.opened();
        self.ui.generated = None;
        self.game_code.made_by = None;
        self.stores = Default::default();
        self.close_gui_editors();
        // They are the last map's.
        self.ui.sections3.forget();
        self.ui.items = None;
        self.ui.windows = Default::default();
        self.ui.csg = Default::default();
        self.ui.view_filters.isolate(None);
        self.autosave.map_changed();
        fio_format::user_files::forget_refused(&self.root);
        // `reset_camera_mode`: a map that wants another switches to it.
        self.ui.camera_mode = Default::default();
        self.load_view_filters();
        // The texture table (and the GPU layers it journals) outlives a map.
        let textures = self.scene.textures.take();
        // So do the models loaded (their GPU copies with them), and the sky
        // (its panoramas, and a fade into the new map's).
        let models = self.scene.models.take().map(|mut m| {
            m.reset();
            m
        });
        let sky = std::mem::take(&mut self.scene.sky);
        // (And the flames, whose pictures the pass knows by number.)
        let effects = std::mem::take(&mut self.scene.effects).next_map();
        // (And what Settings > Advanced says.)
        let graphics = self.scene.graphics;
        self.scene = fio_app::scene::Scene::new();
        self.scene.set_graphics(graphics);
        self.scene.textures = textures;
        self.scene.models = models;
        self.scene.sky = sky;
        self.scene.effects = effects;
        self.scene.looks = self.player_looks();
        self.ui.filtered_seen = None;
        (self.ui.aim, self.ui.through) = (None, None);
        self.cam = start_camera(&self.ed, self.ui.settings.prefs.camera_at_start);
        // A person sees it from there: what that shows is loaded first, as
        // when Fio starts (`App::load_rest` has the rest).
        self.rest_waits = self.waits_for_loads();
        if self.rest_waits {
            self.show_first();
        } else {
            // (Before the scene asks for the models it draws: their files
            // are then parsed once for both.)
            self.warm_collision();
        }
        self.sync_scene();
        if self.ui.settings.prefs.preload_assets {
            match self.rest_waits {
                true => self.wait_behind_splash(),
                false => self.scene.precache(&self.ed.world),
            }
        }
        self.fly_speed = frame_camera(&self.scene).1;
        self.ui.framed = [false; 3];
        self.ui.outline = Outline::default();
        self.logic_graph_map_changed();
        self.cutscene_map_changed();
        self.nav_map_changed();
        if !self.rest_waits {
            self.scan_missing_files();
        }
        // Its textures and thumbnails are new: the caches held to their size.
        self.prune_caches();
        // So are the pictures its lights take their colours from.
        fio_sim::texture_light::warm(self.root.clone(), &self.ed.world);
    }

    /// What was last done, or could not be, is told by the Debug Console
    /// (unless whoever did it told it there); a failure brings it to the front.
    pub(crate) fn report_status(&mut self) {
        let said = std::mem::take(&mut self.ui.status);
        let mark = std::mem::replace(&mut self.ui.console_mark, self.ui.console.mark());
        // (Said every frame of a drag, it is one message.)
        let again = said == self.ui.last_status;
        if !said.is_empty() && !again {
            let failure = is_failure(&said);
            if !self.ui.console.said_since(mark, &said) {
                match failure {
                    true => self.ui.console.toast(ToastLevel::Error, said.clone(), None),
                    false => self.ui.console.log("Info", said.clone()),
                }
                self.ui.console_mark = self.ui.console.mark();
            }
            self.ui.console_tab |= failure;
            self.nav_put_by(failure);
        }
        self.ui.last_status = said;
    }

    /// The status bar as Python's (`create_status_bar`): Grid Size (the
    /// world size), Cull Dist, Display and Cam, then Play (Python's is on the
    /// tool strip, and a message is here).
    /// The controls the native editor does not drive yet are shown disabled
    /// at Python's defaults; the frame counters are in Debug Tables.
    fn status_bar(&mut self, ui: &mut egui::Ui) {
        let bar = ui.max_rect();
        let fields = ui.horizontal(|ui| {
            ui.add_space(8.0);
            ui.label("Grid Size:");
            egui::ComboBox::from_id_salt("bar-grid-size")
                .width(70.0)
                .selected_text(self.ui.world_size.to_string())
                .show_ui(ui, |ui| {
                    for n in (9..=14).map(|k| 1i64 << k) {
                        ui.selectable_value(&mut self.ui.world_size, n, n.to_string());
                    }
                })
                .response
                .on_hover_text("How far the 3D view's ground grid (G) reaches from the middle of the world, in units");
            ui.add_space(8.0);
            // The view distance (`set_cull_distance`), live; the console's
            // `r_viewdistance` moves the same one. Not saved, as Python's.
            ui.label("Cull Dist:");
            let was = self.ui.view_distance.distance().round() as i64;
            let mut distance = was;
            let (r, _) = ui.allocate_exact_size(egui::vec2(96.0, 28.0), egui::Sense::hover());
            // In a child: the field's parts do not move the bar's cursor.
            let mut field = ui.new_child(egui::UiBuilder::new().max_rect(r));
            crate::qt::spin(
                &mut field,
                r,
                egui::Id::NULL.with(egui::IdSalt::new("bar-cull-dist")),
                &mut distance,
                fio_app::view_distance::MIN_VIEW_DISTANCE as i64,
                fio_app::view_distance::MAX_VIEW_DISTANCE as i64,
                250,
                "",
            )
            .on_hover_text(CULL_TIP);
            if distance != was {
                self.set_cull_distance(distance as f64);
            }
            ui.min_rect().right()
        });
        self.ui.bar_fields = fields.inner;
        self.see_own_match();
        self.play_button(ui, toolbar::play_rect(bar, fields.inner));
    }

    /// Play is seen in `mode` from now on (`set_camera_mode`): at once in
    /// Play, else what Play starts with.
    pub(crate) fn set_camera_mode(&mut self, mode: fio_sim::play_camera::CameraMode) {
        // (Where one aims goes by it, on every machine.)
        if !self.map_command && self.not_while_shared() {
            return;
        }
        self.sim_home();
        self.ui.camera_mode = mode;
        if let Some(s) = self.session.as_mut() {
            s.set_camera_mode(mode);
        }
    }

    /// Draw the 3D view at `asked` (None: Automatic) from now on, and save it
    /// (View > Quality, F11, `r_quality`; Settings > Advanced has it too).
    pub(crate) fn choose_quality(&mut self, asked: Option<fio_app::quality::Quality>) {
        self.sim_home();
        let saved = self.ui.settings.save_quality(asked);
        self.apply_quality();
        self.share_texture_memory();
        // (A game's menu may show it.)
        self.tell_options();
        let now = self.quality_name();
        self.ui.status = match saved {
            Ok(()) => format!("Quality: {now}"),
            Err(e) => format!("Quality setting not saved: {e}"),
        };
        self.tell_renderer(fio_app::console::ToastLevel::Success, format!("Quality: {now}"));
        self.request_redraw();
    }

    /// `High`, or `Automatic (High)`.
    pub(crate) fn quality_name(&self) -> String {
        let s = &self.ui.settings;
        match s.quality {
            Some(q) => q.name().to_string(),
            None => format!("Automatic ({})", s.level().name()),
        }
    }

    /// The "2D Views" tab bar (the Python editor's `right_tabs`: Top, Side,
    /// Front): tabs on the view's card, the current one the
    /// accent with white bold text.
    fn tab_strip(&mut self, ui: &mut egui::Ui, strip: Rect) {
        let look = crate::qt::p();
        let painter = ui.painter_at(strip);
        // Tabs on the view's card, one accent.
        painter.rect_filled(strip, 0.0, look.window);
        let inner = strip.shrink2(vec2(6.0, 5.0));
        let w = (inner.width() - 12.0) / 3.0;
        for (t, label) in TAB_LABELS.iter().enumerate() {
            let r = Rect::from_min_size(
                pos2(inner.min.x + (w + 6.0) * t as f32, inner.min.y),
                vec2(w, inner.height()),
            );
            let resp = ui.interact(r, ui.scope_id().with(("tab2d", t)), Sense::click());
            if resp.clicked() {
                self.ui.tab = t;
            }
            let sel = t == self.ui.tab;
            let fill = if sel {
                look.accent
            } else if resp.hovered() {
                look.field_hover
            } else {
                look.field
            };
            painter.rect_filled(r, 0.0, fill);
            let f = if sel {
                crate::qt::bold(ui)
            } else {
                crate::qt::font(ui)
            };
            painter.text(
                r.center(),
                egui::Align2::CENTER_CENTER,
                *label,
                f,
                if sel { Color32::WHITE } else { look.dim },
            );
        }
    }

    /// Debug > Debug Tables (`crate::debug_tables_ui`): Python's tabs and
    /// Export over Rust's tables, with the GPU pools and work counters in
    /// its PIPELINE tab.
    fn debug_tables(&mut self, ctx: &egui::Context) {
        if self.ui.show_tables {
            self.debug_tables_window(ctx);
        }
    }

    /// Debug > Profiler (`crate::profiler`).
    fn profiler_window(&mut self, ctx: &egui::Context) {
        if !self.ui.profiler.is_open() {
            return;
        }
        self.ui.profiler.collect();
        let mut open = true;
        let at = self.beside_3d(ctx, vec2(760.0, 420.0));
        egui::Window::new("Profiler")
            .open(&mut open)
            .default_pos(at)
            .default_width(760.0)
            .show_dialog(ctx, |ui| self.ui.profiler.ui(ui));
        if !open {
            self.ui.profiler.set_open(false);
        }
        // Keep drawing while it records, so the timeline moves.
        ctx.request_repaint();
    }

    /// Where a tool's window with contents of `size` opens: beside the 3D
    /// view (`fio_app::window_place`).
    pub(crate) fn beside_3d(&self, ctx: &egui::Context, size: egui::Vec2) -> egui::Pos2 {
        let screen = ctx.content_rect();
        let size = size + fio_app::window_place::FRAME;
        match self
            .ui
            .view3d
            .filter(|_| !self.ui.docks.is_outside(fio_app::docks::DockId::View3D))
        {
            Some(view) => fio_app::window_place::beside(view, screen, size),
            None => screen.center() - size * 0.5,
        }
    }

    /// File > Settings...: the View section (2D layout), saved to the
    /// project's settings.ini (`[View] layout_2d`).
    /// The layout changed (Settings > Editor > Layout): frame the views
    /// shown anew.
    /// The window's close button: as File > Exit (unsaved changes ask).
    pub(crate) fn request_close(&mut self) {
        if self.playing() {
            self.toggle_play();
        }
        if self.kiosk.alone {
            return self.proceed(menus::Pending::Exit);
        }
        self.guard_unsaved(menus::Pending::Exit);
    }

    pub(crate) fn layout_changed(&mut self) {
        // Each layout keeps its own arrangement.
        self.save_layout();
        self.ui.docks = fio_app::docks::Docks::new(self.ui.settings.layout);
        self.ui.docks.load_ini(&self.ui.settings.read_text());
        self.ui.framed = [false; 3];
    }

    fn view3d(&mut self, ui: &mut egui::Ui, rect: Rect) {
        self.ui.view3d = Some(rect);
        let ppp = ui.ctx().pixels_per_point();
        let painter = ui.painter_at(rect);
        // Split screen: each player's half, both of one size.
        let half = Rect::from_min_size(rect.min, vec2((rect.width() * 0.5).floor(), rect.height()));
        let two = self.split.shown.as_ref().filter(|_| self.playing());
        let two = two.map(|two| (*two, half.translate(vec2(half.width(), 0.0))));
        let one = if two.is_some() { half } else { rect };
        let size = [one.width(), one.height()].map(|v| (v * ppp) as u32);
        let tex = self.view_texture(0, size[0], size[1]);
        crate::qt::paint_view(&painter, tex, one);
        if let Some((_, half)) = two {
            let tex = self.view_texture(crate::gfx::SECOND_SLOT, size[0], size[1]);
            crate::qt::paint_view(&painter, tex, half);
        }
        // The strip of tools across the top has its own presses.
        let strip = self.strip_rect(rect);
        let below = Rect::from_min_max(
            pos2(rect.left(), strip.map_or(rect.top(), |s| s.bottom())),
            rect.max,
        );
        let resp = ui.interact(below, ui.scope_id().with("view3d"), Sense::click_and_drag());
        let playing = self.playing();
        // Play shows the game alone, as Python's.
        if !playing {
            // The keys while flying (no "3D" label otherwise: owner).
            if self.looking() {
                crate::qt::view_label(
                    &painter,
                    below.min + vec2(8.0, 6.0),
                    "Looking: WASD, Space, C · Shift runs · Z or Esc ends",
                    egui::FontId::proportional(13.0),
                );
            }
            if let Some(through) = self.through_label() {
                let at = below.min + vec2(8.0, 6.0);
                let font = egui::FontId::proportional(13.0);
                crate::qt::view_label(&painter, at, &through, font);
            }
            self.section_names(&painter, rect);
            self.play_hud.edit_fps(&painter, below);
            self.dice_boxes(&painter, below);
            self.engine_guis(ui, below);
        }
        if playing {
            // Under water, the view is tinted (`_draw_underwater_overlay`),
            // under everything else drawn over it.
            let tints = [
                Some((self.underwater, one)),
                two.map(|(two, half)| (two.tint, half)),
            ];
            for (tint, half) in tints
                .into_iter()
                .flatten()
                .filter_map(|(t, half)| Some((t?, half)))
            {
                underwater_overlay(
                    &painter,
                    half,
                    tint,
                    self.underwater_clock.elapsed().as_secs_f64(),
                );
            }
            self.draw_overlays(&painter, one, two.map(|(_, half)| half));
            // The HUD (`crate::hud`), with the use prompt (`[RMB] Open`, a
            // GUI screen's), tips, the opening `[ESC] Pause  [F1]
            // Fullscreen` and plain messages of `key_hud` in it; damage
            // indicators, the death and level-complete screens, messages.
            let point = resp
                .interact_pointer_pos()
                .or(resp.hover_pos())
                .filter(|p| one.contains(*p));
            let mut clicked = resp.clicked();
            self.nav_show_view(ui, one, two.map(|(_, half)| half));
            self.draw_big_world(&painter, one);
            self.console_pick_frame(&painter, one, point);
            if self.watching.dying() {
                self.play_hud.state.death = None;
            }
            if let Some(cam) = self.play_cam {
                self.play_hud.draw(
                    &painter,
                    rect,
                    one,
                    &self.root,
                    &cam,
                    self.play_view,
                    &mut self.key_hud,
                );
                self.watching.draw(&painter, one);
                if let Some((two, half)) = two {
                    let split = &mut self.split;
                    let keys = [&mut self.key_hud, &mut split.key_hud];
                    self.play_hud.draw_second(
                        &mut split.hud,
                        &painter,
                        one,
                        half,
                        &self.root,
                        &two.cam,
                        two.view,
                        keys,
                    );
                }
                // The game's own GUIs over it (none over a finished level).
                if self.play_hud.state.level_complete.is_none() {
                    self.gui_over.yours = self.scene.looks;
                    self.gui_over.paused = self.pause.is_some();
                    if (0..2).any(|p| self.gui_over.wants_times(p)) {
                        self.gui_over.times =
                            self.tools.stats.times(fio_app::sysmon::POINTS).collect();
                    }
                    self.gui_over.draw(&painter, 0, one, &self.root);
                    if let Some((_, half)) = two {
                        self.gui_over.draw(&painter, 1, half, &self.root);
                    }
                }
                if self.play_hud.animating() || (two.is_some() && self.split.hud.animating()) {
                    ui.ctx().request_repaint();
                }
            }
            // A right click gives up a pick that awaits its click.
            if resp.secondary_clicked()
                && self
                    .console_pick
                    .as_ref()
                    .is_some_and(|p| p.selected.is_none())
            {
                self.cancel_console_pick();
            }
            clicked &= !self.console_pick_tip(&painter, one, point, clicked);
            if self.pause.is_none() && clicked {
                if self.console_pick.is_some() {
                    self.console_pick_click(point, one);
                } else if !self.typing_over_play() {
                    // The mouse was freed (focus went elsewhere): take it back.
                    self.want_grab = true;
                } else if self.console_held() {
                    self.close_console_overlay();
                }
            }
            self.nav_play_view(ui, one);
            self.pick_wires(ui, one);
            self.dice_boxes(&painter, rect);
            self.engine_guis(ui, rect);
            self.console_overlay(ui, rect);
            self.pause_overlay(ui, rect);
            return;
        }
        // A right drag in the view looks about while the button is held
        // (`_editor_right_mouse_held`); WASD, Space and C then move.
        let holding = self.ui.press3.is_some() || self.ui.link.is_some() || self.ui.aim.is_some();
        if resp.drag_started_by(PointerButton::Secondary) && !self.rmb_look && !holding {
            self.rmb_look = true;
            self.sync_look();
        }
        self.ui.flying = self.looking();
        if resp.hovered() {
            // The wheel is the lens (`wheelEvent`), Qt's 120 a notch.
            let notches = crate::view2d_tools::wheel_notches(ui);
            if notches != 0.0 {
                self.end_look_through();
                self.cam.fov_y = (self.cam.fov_y - notches * 6.0).clamp(30.0, 120.0);
            }
        }
        let cam = self.cam;
        let linking = self.link_over(
            ui,
            rect,
            resp.contains_pointer(),
            |app, o| {
                let p = crate::view2d_tools::place(&app.ed.world, o)?;
                app.project(rect, p.into())
            },
            |app, p| {
                app.ed
                    .nearest_3d(
                        &crate::view3d_tools::camera(&cam, rect),
                        [(p.x - rect.min.x) as f64, (p.y - rect.min.y) as f64],
                    )
                    .map(|n| n.0)
            },
        );
        let linking = linking
            || self.swap_pick_over(
                ui,
                rect,
                &resp,
                |app, o| {
                    let p = crate::view2d_tools::place(&app.ed.world, o)?;
                    app.project(rect, p.into())
                },
                |app, p| {
                    app.ed
                        .nearest_3d(
                            &crate::view3d_tools::camera(&cam, rect),
                            [(p.x - rect.min.x) as f64, (p.y - rect.min.y) as f64],
                        )
                        .map(|n| n.0)
                },
            );
        let space = crate::nav_draw::Space::Deep {
            cam: crate::view3d_tools::camera(&cam, rect),
            rect,
        };
        let nav = self.nav_input(ui, space, &resp);
        let sections = self.sections_input(ui, &space, &resp);
        self.view3d_edit(ui, rect, &resp, linking || nav || sections);
        if nav {
            self.nav_view(ui, space);
            self.nav_bar(
                ui,
                Rect::from_min_size(
                    rect.min,
                    vec2(rect.width(), crate::nav_bar::HEIGHT.min(rect.height())),
                ),
            );
            self.nav_notes(ui, space);
            self.nav_menu(ui.ctx());
        } else if self.generator_on() {
            self.sections_view(ui, &space);
            self.generator_bar(ui, rect);
        } else if let Some(strip) = strip {
            self.view_strip(ui, strip);
        }
    }

    /// Each section's name in the 3D view, over the middle of its box.
    fn section_names(&self, painter: &egui::Painter, rect: Rect) {
        for s in self.ui.sections.rows() {
            let brush = fio_world::ObjectRef::Brush(s.brush);
            if self.scene.filtered.contains(&brush) {
                continue;
            }
            let Some(at) = self.project(rect, s.top.into()) else {
                continue;
            };
            let name = match s.shown {
                true => s.name.clone(),
                false => format!("{} (hidden)", s.name),
            };
            let [r, g, b] = fio_app::brush_shapes::SECTION_COLOUR.map(|c| (c * 255.0) as u8);
            painter.text(
                at,
                egui::Align2::CENTER_BOTTOM,
                name,
                egui::FontId::proportional(13.0),
                egui::Color32::from_rgb(r, g, b),
            );
        }
    }

    fn view3d_edit(&mut self, ui: &mut egui::Ui, rect: Rect, resp: &egui::Response, linking: bool) {
        // Face Mode and the middle click's face pick (the Asset Browser);
        // the Decal tool takes the left button first.
        if self.view3d_curves(ui, rect, resp) {
            return;
        }
        let decals = self.view3d_decals(ui, rect, resp);
        self.view3d_faces(rect, resp);
        let sculpting = !decals && self.view3d_terrain(ui, rect, resp);
        self.view3d_tools(ui, rect, resp, !(linking || decals || sculpting));
    }

    /// What the GPU draws a 2D view with: its camera at `ppp` physical
    /// pixels a point, and the grid.
    pub(crate) fn view2d_uniform(&self, kind: ViewKind, v: &View2D, ppp: f32) -> View2DUniform {
        // Where its lines would be under 4 px apart, every 2nd, 4th... one is
        // drawn. (View2D.draw_grid draws none; side by side, the views would
        // disagree on whether there is a grid.)
        let grid = if self.ed.grid.visible {
            v.grid_step(self.ed.grid.size as i64, 4.0) as f32
        } else {
            0.0
        };
        View2DUniform {
            center: [v.center[0] as f32, v.center[1] as f32],
            zoom: (v.zoom * ppp as f64) as f32,
            ppp,
            ysign: if kind.y_up() { -1.0 } else { 1.0 },
            grid,
            background: hex(self.ui.settings.colours.background),
            minor: hex(self.ui.settings.colours.minor),
            major: hex(self.ui.settings.colours.major),
            origin: GRID_ORIGIN,
        }
    }

    fn view2d(&mut self, ui: &mut egui::Ui, rect: Rect, idx: usize) {
        let kind = ViewKind::ALL[idx];
        let (i1, i2) = kind.axes();
        let c = [rect.center().x as f64, rect.center().y as f64];
        if !self.ui.framed[idx] {
            let (lo, hi) = self.scene.bounds;
            if lo[0] <= hi[0] {
                let (a, b) = ([lo[i1], lo[i2]], [hi[i1], hi[i2]]);
                self.ui.views[idx].frame(a, b, [rect.width() as f64, rect.height() as f64]);
            }
            self.ui.framed[idx] = true;
        }
        self.ui.view2d_least[idx] = rect.width().min(rect.height());
        let resp = ui.interact(
            rect,
            ui.scope_id().with(("view2d", idx)),
            Sense::click_and_drag(),
        );
        let v = self.ui.views[idx];
        let to_s = |w: [f64; 2]| {
            let s = v.to_screen(c, w);
            pos2(s[0] as f32, s[1] as f32)
        };
        let to_w = |p: egui::Pos2| v.to_world(c, [p.x as f64, p.y as f64]);
        let painter = ui.painter_at(rect);

        // The scene is drawn on the GPU from the scene's 2D pools (re-drawn
        // only when this camera or the scene changes); here only the image
        // and the gesture overlay.
        {
            let ppp = ui.ctx().pixels_per_point();
            let tex = self.view_texture(
                1 + idx,
                (rect.width() * ppp).round() as u32,
                (rect.height() * ppp).round() as u32,
            );
            crate::qt::paint_view(&painter, tex, rect);
            let u = self.view2d_uniform(kind, &v, ppp);
            self.ui.jobs.push(ViewJob::D2 {
                slot: 1 + idx,
                pool: idx,
                u,
            });
        }
        // The brushes' descriptions (TRIGGER / MOVER / DOOR / PHYSICS ...)
        // inside them and the entities' names, over the image.
        let font = crate::qt::font(ui).family;
        // The ground, a picture's width past the view: made again rarely.
        {
            let (a, b) = (to_w(rect.left_top()), to_w(rect.right_bottom()));
            let (lo, hi) = (
                [0, 1].map(|k| a[k].min(b[k])),
                [0, 1].map(|k| a[k].max(b[k])),
            );
            if self
                .scene
                .marks
                .sync_ground(&self.ed.world, idx, lo, hi, v.zoom)
            {
                ui.ctx().request_repaint();
            }
        }
        let over = crate::view_overlay_ui::Over {
            painter: &painter,
            view: &v,
            centre: c,
            rect,
            family: &font,
        };
        over.terrain_names(&self.scene.marks.ground[idx].labels);
        crate::marks_ui::labels(&painter, &self.scene.marks, idx, &v, c, rect, &font);
        over.directions(self.scene.labels_2d().0);
        over.trigger_boxes(&self.ed.world, &self.ed.selection);
        if self.ui.settings.prefs.show_connections {
            over.link_words(&self.scene.marks);
        }
        over.camera(&self.play_cam.filter(|_| self.playing()).unwrap_or(self.cam));
        // Laid out again when a brush, the view or the letters' picture is
        // another.
        let key = TypeLabelsKey {
            labels: {
                self.scene.labels_2d();
                self.scene.labels_version
            },
            view: v,
            centre: c,
            rect,
            ppp: ui.ctx().pixels_per_point(),
            letters: self.console_log.names_rev,
            family: font.clone(),
        };
        if self.ui.type_labels[idx].as_ref().is_none_or(|k| k.0 != key) {
            let labels = self.scene.labels_2d().0;
            let shapes = type_labels_2d(&painter, labels, idx, &v, c, rect, font.clone());
            self.ui.type_labels[idx] = Some((key, shapes));
        }
        if let Some((_, shapes)) = &self.ui.type_labels[idx] {
            painter.extend(shapes.iter().cloned());
        }
        if let Some(b) = self.ui.view_filters.cordon_box() {
            over.cordon(b);
        }
        // The selected models' collision while the Properties' Show is on.
        crate::collision_ui::draw_2d(&painter, &self.scene.collision.show, kind, |w| {
            v.to_screen(c, w)
        });
        let grid = self.ed.grid.size;
        let label = &mut self.ui.labels[idx];
        if label.0 != grid || label.1.is_empty() {
            *label = (grid, format!("{}   grid {}", kind.label(), grid));
        }
        crate::qt::view_label(
            &painter,
            rect.min + vec2(8.0, 6.0),
            &label.1,
            egui::FontId::proportional(13.0),
        );
        self.draw_decal_handles(&painter, kind, to_s);
        self.tools_2d(ui, &painter, kind, rect);
        self.preview_2d(&painter, i1, i2, &to_s);
        if let Some((from, to, hits)) = self.marquee_2d(kind, ui.input(|i| i.modifiers.alt)) {
            over.marquee(&self.ed.world, &hits, from, to);
        }
        // The tags last: over every brush, entity and handle.
        tags_2d(&painter, self.scene.labels_2d().1, &v, c, rect);
        let flat = crate::nav_draw::Space::Flat { view: v, kind, rect };
        self.sections_view(ui, &flat);
        if self.nav_on() {
            self.nav_view(
                ui,
                crate::nav_draw::Space::Flat {
                    view: v,
                    kind,
                    rect,
                },
            );
        }
        // `draw_rotate_overlay`: the rotate tool's banner, its pivot and the
        // angle turned so far.
        if self.ed.rotate_mode {
            let mode = if self.ed.grid.snap {
                format!(
                    "{}° steps, grid {} - [ ] to change",
                    self.ed.rotate_snap_deg(),
                    grid
                )
            } else {
                "free".to_string()
            };
            painter.text(
                rect.min + vec2(10.0, 30.0),
                egui::Align2::LEFT_TOP,
                format!("ROTATE MODE ({mode}) — drag to spin the selection  (Esc to exit)"),
                egui::FontId::proportional(13.0),
                Color32::from_rgb(255, 200, 0),
            );
            if let Some(r) = self.ed.rotating().filter(|r| r.view == kind) {
                let c = to_s(r.pivot);
                let dash = egui::Shape::dashed_line(
                    &(0..=48)
                        .map(|i| {
                            c + 26.0
                                * vec2(
                                    (i as f32 / 48.0 * std::f32::consts::TAU).cos(),
                                    (i as f32 / 48.0 * std::f32::consts::TAU).sin(),
                                )
                        })
                        .collect::<Vec<_>>(),
                    Stroke::new(1.0, Color32::from_rgb(255, 210, 0)),
                    4.0,
                    3.0,
                );
                painter.extend(dash);
                let white = Stroke::new(1.0, Color32::WHITE);
                painter.line_segment([c - vec2(6.0, 0.0), c + vec2(6.0, 0.0)], white);
                painter.line_segment([c - vec2(0.0, 6.0), c + vec2(0.0, 6.0)], white);
                if r.dragging {
                    painter.text(
                        c + vec2(30.0, 4.0),
                        egui::Align2::LEFT_BOTTOM,
                        format!("{:+.0}°", r.applied),
                        egui::FontId::proportional(13.0),
                        Color32::from_rgb(60, 220, 90),
                    );
                }
            }
        }

        // Input.
        let notches = crate::view2d_tools::wheel_notches(ui);
        let (ptr, pressed, released, down, m, sec_pressed) = ui.input(|i| {
            (
                i.pointer.interact_pos(),
                i.pointer.primary_pressed(),
                i.pointer.primary_released(),
                i.pointer.primary_down(),
                i.modifiers,
                i.pointer.secondary_pressed(),
            )
        });
        let mods = Mods {
            shift: m.shift,
            alt: m.alt,
            ctrl: m.command || m.ctrl,
        };
        let hovered = resp.hovered() || resp.contains_pointer();
        let (curves_press, curves_wheel) =
            self.view2d_curves(ui, &painter, idx, hovered, &to_s, &to_w);
        if hovered {
            self.ui.hovered_view = Some(idx);
            self.ui.last_view = idx;
            if let Some(p) = ptr {
                self.ui.pointer_world = Some((kind, to_w(p)));
                if notches != 0.0 && !curves_wheel {
                    if (mods.shift || mods.ctrl)
                        && !self.playing()
                        && self.ed.wheel_light().is_some()
                    {
                        self.edit(Command::LightWheel {
                            up: notches > 0.0,
                            intensity: !mods.shift,
                        });
                    } else {
                        // A quarter closer a notch, a fifth back.
                        let k = if notches > 0.0 { 1.25f64 } else { 0.8 };
                        self.ui.views[idx].zoom_at(
                            c,
                            [p.x as f64, p.y as f64],
                            k.powf(f64::from(notches.abs())),
                        );
                    }
                }
                if sec_pressed {
                    self.ui.menu_at[idx] = self.ed.grid.snap2(to_w(p));
                    let zoom = self.ui.views[idx].zoom;
                    self.ui.menu_targets = self.ed.convert_targets(kind, to_w(p), zoom);
                    self.read_convert_style();
                }
            }
        }
        // A right drag pans; the middle button too, when Settings say so.
        if resp.dragged_by(PointerButton::Secondary)
            || (self.ui.settings.prefs.middle_click_drag && resp.dragged_by(PointerButton::Middle))
        {
            let d = resp.drag_delta();
            self.ui.views[idx].pan_pixels([d.x as f64, d.y as f64]);
        }
        let zoom = self.ui.views[idx].zoom;
        let (a1, a2) = kind.axes();
        let nav = crate::nav_draw::Space::Flat {
            view: self.ui.views[idx],
            kind,
            rect,
        };
        let sections = self.sections_input(ui, &nav, &resp);
        let nav = self.nav_input(ui, nav, &resp) || sections;
        let linking = nav
            || self.link_over(
                ui,
                rect,
                hovered,
                |app, o| crate::view2d_tools::place(&app.ed.world, o).map(|p| to_s([p[a1], p[a2]])),
                |app, p| app.ed.hit_2d(kind, to_w(p), zoom),
            )
            || self.swap_pick_over(
                ui,
                rect,
                &resp,
                |app, o| crate::view2d_tools::place(&app.ed.world, o).map(|p| to_s([p[a1], p[a2]])),
                |app, p| app.ed.hit_2d(kind, to_w(p), zoom),
            );
        if hovered && !linking && !self.playing() {
            if sec_pressed && self.carrying() {
                self.edit(Command::CancelHeld);
                self.ui.menu_skip = true;
            } else if let (Some(p), true) = (ptr, self.ed.wants_hover() && !down) {
                if ui.input(|i| i.pointer.is_moving()) || self.carrying() {
                    self.edit(Command::Hover2d {
                        view: kind,
                        at: to_w(p),
                        zoom,
                    });
                }
            }
            self.tool_cursor(ui, kind, ptr.map(to_w), zoom);
        }
        // A selected decal's edge in hand owns the mouse until it is let go.
        let resizing = self.decal_resize(idx, ptr.map(to_w), down);
        // Shift on a LogicCamera drags the way it looks out of it.
        let free = pressed
            && hovered
            && self.ui.pressing.is_none()
            && !resizing
            && !linking
            && !curves_press
            && !self.carrying();
        let aiming = self.aim_2d(kind, ptr.map(|p| (p, to_w(p))), free, down, mods, zoom);
        if let Some(ends) = self.aim_arrow() {
            let ends = ends.map(|p| p.to_array()).map(|p| to_s([p[a1], p[a2]]));
            let mut out = Vec::new();
            self.draw_aim(ui.ctx(), &mut out, rect, ends, Some(kind));
            painter.extend(out);
        }
        let resizing = resizing || aiming;
        let fresh = pressed
            && hovered
            && self.ui.pressing.is_none()
            && !resizing
            && !linking
            && !curves_press
            && !self.carrying();
        let mine = crate::terrain_parts::Pointer {
            over: hovered && !resizing && !linking && !curves_press && self.ui.pressing.is_none(),
            pressed: fresh,
            down,
            right: sec_pressed,
            shift: mods.shift,
        };
        let resizing = resizing || self.parts_2d(kind, ptr.map(to_w), zoom, &mine);
        let fresh = fresh && !resizing;
        let resizing = resizing || self.pull_terrain(ui, kind, ptr.map(to_w), fresh, down, zoom);
        if pressed
            && hovered
            && self.ui.pressing.is_none()
            && !resizing
            && !linking
            && !curves_press
        {
            let from = ui.input(|i| i.pointer.press_origin()).or(ptr);
            let from = from.filter(|p| !self.begin_decal_resize(idx, to_w(*p), zoom));
            if let Some(p) = from {
                let (tool, at) = (self.ui.tool, to_w(p));
                if !self.press_terrain_2d(kind, at, mods.shift, zoom) {
                    self.ui.props_after = Some(self.ed.selection.clone());
                    self.edit(Command::Press2d {
                        view: kind,
                        tool,
                        at,
                        mods,
                        zoom,
                    });
                    self.ui.pressing = Some(idx);
                }
            }
        }
        if self.ui.pressing == Some(idx) {
            if let Some(p) = ptr {
                if down {
                    self.edit(Command::Move2d { at: to_w(p) });
                }
            }
            if released || !down {
                self.edit(Command::Release2d { mods, zoom });
                self.ui.pressing = None;
            }
        }
        let at = self.ui.menu_at[idx];
        // Python's empty-space menu (`View2D.contextMenuEvent`): the
        // standard Things, then Logic Entities, Nodes and Portal submenus;
        // Fio's orange strip along its top and green along every submenu's
        // (`CONTEXT_MENU_STYLE`). (label, class.)
        const PORTAL_PAIR: &str = "portal pair";
        const THINGS: [(&str, Option<&str>); 14] = [
            // (First, by the owner's word.)
            ("BigWorld", Some("BigWorld")),
            ("Light", Some("Light")),
            ("Effect", Some("Effect")),
            ("PlayerStart", Some("PlayerStart")),
            ("Prop", Some("Prop")),
            ("Prop Physics", Some("prop_physics")),
            ("Monster", Some("Monster")),
            ("Speaker", Some("Speaker")),
            ("Spawner", Some("LogicSpawner")),
            ("WorldChanger", Some("LevelChanger")),
            ("Reflection Probe", Some("ReflectionProbe")),
            ("Shaker", Some("Shake")),
            // (Python has these three under its plugins' names.)
            ("Goal", Some("Goal")),
            ("Receptacle", Some("Receptacle")),
        ];
        const SUBMENUS: [(&str, &[(&str, Option<&str>)]); 3] = [
            (
                "Logic Entities",
                &[
                    ("LogicRelay", Some("LogicRelay")),
                    ("LogicTimer", Some("LogicTimer")),
                    ("LogicGate", Some("LogicGate")),
                    ("LogicCommand", Some("LogicCommand")),
                    ("LogicDice", Some("LogicDice")),
                    ("LogicSwap", Some("LogicSwap")),
                    ("State Store", Some("LogicState")),
                ],
            ),
            (
                "Nodes",
                &[
                    ("_Camera", Some("LogicCamera")),
                    ("PathNode", Some("PathNode")),
                ],
            ),
            (
                "Portal",
                &[
                    ("Portal (single)", Some("Portal")),
                    ("Portal Pair (linked)", Some(PORTAL_PAIR)),
                ],
            ),
        ];
        let mut place: Option<&'static str> = None;
        let mut ready: Option<Ready> = None;
        // (A map that is played in a package's game: what is taken comes back
        // there, and the game has a menu of what it needs.)
        let game = self.own_match.shown.as_ref().map(|m| m.offer.clone());
        let mut convert: Option<Command> = None;
        let mut to_terrain = None;
        let mut hollow = None;
        let (mut to_curve, mut curve_act) = (None, None);
        let targets = &self.ui.menu_targets;
        let item = |ui: &mut egui::Ui,
                    label: &str,
                    class: Option<&'static str>,
                    place: &mut Option<&'static str>| {
            if ui
                .add_enabled(class.is_some(), egui::Button::new(label))
                .clicked()
            {
                *place = class;
                ui.close();
            }
        };
        if self.nav_has_menu() {
            return;
        }
        if self.ui.menu_skip {
            // That right click put carried copies away.
            self.ui.menu_skip = ui.input(|i| i.pointer.secondary_down());
            return;
        }
        resp.context_menu(|ui| {
            crate::qt::menu(ui);
            // The object menu first (`contextMenuEvent`): what the selected
            // brush under the cursor, the selected brushes and the Props
            // can become, in one "Convert To:" submenu; back to a plain
            // brush on the menu itself.
            let t = targets;
            if let Some(rec) = t.curve.and_then(|h| self.ed.world.brushes.record(h)) {
                // A curve is only a surface: its own commands.
                curve_act = crate::curves_ui::curve_menu(ui, rec);
                ui.separator();
            } else if t.brush.is_some() && !t.brush_locked {
                to_curve = self.brush_to_curve_menu(ui);
            }
            let mut conv = |ui: &mut egui::Ui, label: &str, c: Option<Command>, tip: &str| {
                let enabled = c.is_some();
                if ui.add_enabled(enabled, egui::Button::new(label)).on_hover_text(tip).clicked() {
                    convert = c;
                    ui.close();
                }
            };
            let brush_forward = t.brush.is_some() && !t.brush_physics;
            let volumes = !t.gravity.is_empty() && !t.all_gravity && !t.all_sections;
            let has_convert = t.brush.is_some() || volumes || t.any_plain || t.any_physics;
            if has_convert {
                ui.menu_button("Convert To:", |ui| {
                    crate::qt::menu(ui);
                    if let Some(b) = t.brush {
                        conv(ui, "Light Volume", (!t.brush_locked).then_some(Command::LightVolumeFromBrush(b)), "Replace this brush with a light that lights exactly its box");
                        if !t.brush_locked {
                            let tip = "Replace this brush with a terrain covering its footprint (whole chunks), its lowest point on the brush's floor";
                            if ui.button("Terrain").on_hover_text(tip).clicked() {
                                to_terrain = Some(b);
                                ui.close();
                            }
                        }
                        if !t.brush_physics {
                            conv(
                                ui,
                                "Prop Physics",
                                Some(Command::SetBrushPhysics { brush: b, physics: Some(true) }),
                                "Make this brush a physics object: it falls, is pushed and tumbles in play, weighing as much as its size. It stays a brush to move, resize and clip.",
                            );
                        }
                    }
                    if volumes {
                        conv(
                            ui,
                            "Gravity Volume",
                            Some(Command::ToggleGravityVolumes(t.gravity.clone())),
                            "Make the selected brushes gravity volumes: inside, the player, monsters and physics objects fall the way the volume says. Invisible and not solid in play; resize and nudge it like any brush.",
                        );
                        conv(
                            ui,
                            "Section",
                            Some(Command::ToggleSections(t.gravity.clone())),
                            "Make the selected brushes sections: everything a section touches can be hidden and switched off together, by a trigger or while no player is inside. Invisible and not solid in play; resize and nudge it like any brush.",
                        );
                    }
                    if t.any_plain {
                        let label = if brush_forward { "Prop Physics (selected props)" } else { "Prop Physics" };
                        conv(
                            ui,
                            label,
                            Some(Command::ConvertProps { things: t.props.clone(), physics: true }),
                            "Make this Prop a prop_physics: it falls, is pushed and can be carried in play. Its model, look, name and connections are kept.",
                        );
                    }
                    if t.any_physics {
                        conv(
                            ui,
                            "Prop",
                            Some(Command::ConvertProps { things: t.props.clone(), physics: false }),
                            "Make this prop_physics a plain Prop: still scenery that only collides. Its physics, carrying, collecting and exploding settings are dropped.",
                        );
                    }
                    crate::qt::menu_strip(ui, crate::qt::SUBMENU_STRIP);
                });
            }
            if let (Some(b), true) = (t.brush, t.brush_physics) {
                conv(
                    ui,
                    "Convert back to brush",
                    Some(Command::SetBrushPhysics { brush: b, physics: Some(false) }),
                    "Make this brush still scenery again",
                );
            }
            if t.all_gravity {
                conv(
                    ui,
                    "Convert back to brush",
                    Some(Command::ToggleGravityVolumes(t.gravity.clone())),
                    "Make the selected gravity volumes plain brushes again",
                );
            }
            if t.all_sections {
                conv(
                    ui,
                    "Convert back to brush",
                    Some(Command::ToggleSections(t.gravity.clone())),
                    "Make the selected sections plain brushes again",
                );
            }
            if let Some(brush) = t.brush {
                // The tool strip's Hollow.
                let why = self.ed.hollow_refusal(brush, 0.0);
                let tip = why.as_deref().unwrap_or("Turn this brush into a hollow shell: asks how thick the walls are");
                let b = ui.add_enabled(why.is_none(), egui::Button::new("Hollow")).on_hover_text(tip).on_disabled_hover_text(tip);
                if b.clicked() {
                    hollow = Some(brush);
                    ui.close();
                }
                conv(ui, "Select Inside", Some(Command::SelectInside { brush, view: kind }), "");
            }
            let these = self.ed.selection.clone();
            let swaps = t.on_object && !self.ed.swappable(&these).is_empty();
            if swaps {
                conv(
                    ui,
                    "Swap these...",
                    Some(Command::SwapThese(these)),
                    "Make a LogicSwap of what is selected: it swaps their models or textures for others, as Play starts and at any trigger. With a LogicSwap among them, they are added to it.",
                );
            }
            if has_convert || t.brush.is_some() || t.all_gravity || t.all_sections || swaps {
                ui.separator();
            }
            if !t.on_object {
                let mut ours = vec![("Pickup".to_string(), pickups())];
                let own = game.as_ref().map(|g| (g.title(), g.places.clone()));
                ours.extend(own.filter(|o| !o.1.is_empty()));
                for (title, rows) in ours {
                    ui.menu_button(title, |ui| {
                        crate::qt::menu(ui);
                        for what in rows {
                            if ui.button(&what.label).clicked() {
                                ready = Some(what);
                                ui.close();
                            }
                        }
                        crate::qt::menu_strip(ui, crate::qt::SUBMENU_STRIP);
                    });
                }
                ui.separator();
                for (label, class) in THINGS {
                    item(ui, label, class, &mut place);
                }
                ui.separator();
                for (title, rows) in SUBMENUS {
                    ui.menu_button(title, |ui| {
                        crate::qt::menu(ui);
                        for (label, class) in rows.iter().copied() {
                            item(ui, label, class, &mut place);
                        }
                        crate::qt::menu_strip(ui, crate::qt::SUBMENU_STRIP);
                    });
                }
            }
            crate::qt::menu_strip(ui, crate::qt::MENU_STRIP);
        });
        if let (Some(a), Some(h)) = (curve_act, self.ui.menu_targets.curve) {
            self.run_curve_act(h, a);
        }
        if let (Some(kind), Some(h)) = (to_curve, self.ui.menu_targets.brush) {
            self.edit_now(Command::Select(vec![ObjectRef::Brush(h)]));
            self.create_curve(kind, (3, 3));
        }
        if let Some(b) = hollow {
            self.ask_walls_of(b, false);
        }
        if let Some(b) = to_terrain {
            self.convert_brush_to_terrain(b);
        }
        if let Some(c) = convert {
            self.edit(c);
        }
        if let Some(what) = ready {
            // (Of several floors, the one that the 3D view's camera is over.)
            self.edit(Command::PlaceReady { what: Box::new(what), view: kind, at, under: self.cam.pos[1].into() });
        }
        if let Some(class) = place {
            self.edit(if class == PORTAL_PAIR {
                Command::PlacePortalPair { view: kind, at }
            } else {
                Command::PlaceEntity {
                    class: class.into(),
                    view: kind,
                    at,
                }
            });
        }
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        let mut close = false;
        match &mut self.ui.dialog {
            Dialog::None => return,
            Dialog::Bind { .. } => return self.bind_dialog(ctx),
            Dialog::BindOver { .. } => return self.bind_over_dialog(ctx),
            Dialog::File(..) => return self.file_dialog(ctx),
            Dialog::Convert(_) => return self.convert_window(ctx),
            Dialog::Unsaved(then) => {
                let then = then.clone();
                let mut choice = None;
                egui::Window::new("Unsaved Changes")
                    .collapsible(false)
                    .resizable(false)
                    .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0))
                    .show_dialog(ctx, |ui| {
                        ui.label(egui::RichText::new("You have unsaved changes.").strong());
                        ui.label("Do you want to save your changes?");
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            if ui.button("Save").clicked()
                                || ui.input(|i| i.key_pressed(Key::Enter))
                            {
                                choice = Some(0);
                            }
                            if ui.button("Discard").clicked() {
                                choice = Some(1);
                            }
                            if ui.button("Cancel").clicked()
                                || ui.input(|i| i.key_pressed(Key::Escape))
                            {
                                choice = Some(2);
                            }
                        });
                    });
                match choice {
                    Some(0) => {
                        self.ui.dialog = Dialog::None;
                        // A map with no path (or a shipped one) asks where
                        // first, and `then` goes on once it is saved.
                        self.save_then(Some(then));
                        return;
                    }
                    Some(1) => {
                        self.ui.dialog = Dialog::None;
                        self.proceed(then);
                        return;
                    }
                    Some(_) => close = true,
                    None => {}
                }
            }
            Dialog::Keys => {
                let mut open_ = true;
                egui::Window::new("Keys")
                    .open(&mut open_)
                    .collapsible(false)
                    .default_size([460.0, 520.0])
                    .show_dialog(ctx, |ui| {
                        let mut rows = menus::key_rows(&self.ui.settings.prefs, &self.tools.binds);
                        ui.add(
                            egui::TextEdit::singleline(&mut self.ui.keys_find)
                                .hint_text("Filter by key or description")
                                .desired_width(f32::INFINITY),
                        );
                        let all = rows.len();
                        let find = self.ui.keys_find.trim().to_lowercase();
                        rows.retain(|(_, key, what)| {
                            [key.as_str(), what, &fio_app::platform::shown_keys(key)]
                                .iter()
                                .any(|s| s.to_lowercase().contains(&find))
                        });
                        let count = if rows.len() == all {
                            format!("{all} shortcuts")
                        } else {
                            format!("{} of {all} shortcuts", rows.len())
                        };
                        ui.weak(count);
                        egui::ScrollArea::vertical()
                            .auto_shrink(false)
                            .show(ui, |ui| {
                                let mut from = 0;
                                while from < rows.len() {
                                    let group = rows[from].0;
                                    let to = rows[from..]
                                        .iter()
                                        .position(|r| r.0 != group)
                                        .map_or(rows.len(), |n| from + n);
                                    ui.add_space(4.0);
                                    ui.colored_label(
                                        crate::qt::p().accent,
                                        egui::RichText::new(group.to_uppercase()).strong(),
                                    );
                                    egui::Grid::new(("keys", group))
                                        .striped(true)
                                        .num_columns(2)
                                        .show(ui, |ui| {
                                            for (_, key, what) in &rows[from..to] {
                                                ui.monospace(fio_app::platform::shown_keys(key));
                                                ui.label(what);
                                                ui.end_row();
                                            }
                                        });
                                    from = to;
                                }
                            });
                    });
                close = !open_;
            }
            Dialog::About => {
                let version = fio_app::user_paths::version();
                egui::Window::new("About Fio")
                    .collapsible(false)
                    .resizable(false)
                    .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0))
                    .show_dialog(ctx, |ui| {
                        ui.vertical_centered(|ui| {
                            ui.heading("Fio");
                            ui.label(
                                egui::RichText::new("Real-time world machine")
                                    .strong()
                                    .color(Color32::from_gray(0xcc)),
                            );
                            ui.label(version);
                            ui.hyperlink_to(
                                "https://github.com/ViciousSquid/Fio",
                                "https://github.com/ViciousSquid/Fio",
                            );
                            ui.hyperlink_to(
                                egui::RichText::new("view the wiki")
                                    .color(Color32::from_rgb(0xA7, 0xB4, 0x54)),
                                "https://github.com/ViciousSquid/Fio/wiki",
                            );
                            ui.add_space(6.0);
                            if ui.button("OK").clicked() {
                                close = true;
                            }
                        });
                    });
            }
            Dialog::ResetLayout => {
                let mut reset = false;
                egui::Window::new("Reset Layout")
                    .collapsible(false)
                    .resizable(false)
                    .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0))
                    .show_dialog(ctx, |ui| {
                        ui.label("Reset dock and toolbar layout to the Fio default?");
                        ui.horizontal(|ui| {
                            reset = ui.button("Yes").clicked();
                            close = ui.button("No").clicked();
                        });
                    });
                if reset {
                    self.reset_layout();
                    close = true;
                }
            }
            Dialog::ForceDelta(save, refusal) => {
                // `QMessageBox.question(..., "Base map mismatch", ...)`, No
                // by default.
                let (save, refusal) = (save.clone(), refusal.clone());
                let mut answer = ui_no_by_default(ctx);
                egui::Window::new("Base map mismatch")
                    .collapsible(false)
                    .resizable(false)
                    .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0))
                    .show_dialog(ctx, |ui| {
                        ui.label(format!(
                            "'{}' is a delta save made on a different base map.\n\nApply its changes to the \
                             current map anyway? Entities that don't exist here will be skipped.",
                            save.file()
                        ));
                        ui.horizontal(|ui| {
                            if ui.button("Yes").clicked() {
                                answer = Some(true);
                            }
                            if ui.button("No").clicked() {
                                answer = Some(false);
                            }
                        });
                    });
                if let Some(yes) = answer {
                    self.ui.dialog = Dialog::None;
                    self.force_delta(save, refusal, yes);
                    return;
                }
            }
            Dialog::DeleteAll { question, .. } => {
                // `QMessageBox.question(..., "Delete all", ...)`, No by default.
                let mut answer = None;
                egui::Window::new("Delete all")
                    .collapsible(false)
                    .resizable(false)
                    .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0))
                    .show_dialog(ctx, |ui| {
                        ui.label(question.as_str());
                        ui.horizontal(|ui| {
                            if ui.button("Yes").clicked() {
                                answer = Some(true);
                            }
                            if ui.button("No").clicked() {
                                answer = Some(false);
                            }
                        });
                    });
                if let Some(yes) = answer {
                    if let Dialog::DeleteAll {
                        objects, type_name, ..
                    } = std::mem::replace(&mut self.ui.dialog, Dialog::None)
                    {
                        self.delete_all_answered(objects, &type_name, yes);
                    }
                }
            }
        }
        if close {
            self.ui.dialog = Dialog::None;
        }
    }
}

/// A tag's circle.
pub(crate) fn ui_tag(p: &egui::Painter, at: egui::Pos2, radius: f32, colour: Color32) {
    p.circle(
        at,
        radius,
        colour,
        Stroke::new(1.0, Color32::from_black_alpha(190)),
    );
}

/// The tags' circles in one 2D view (`draw_brush_color_tag`,
/// `draw_thing_color_tag`): in the object's bottom right corner; on a brush
/// too small for that, on its middle.
fn tags_2d(
    painter: &egui::Painter,
    tags: &[fio_app::scene::Tag2D],
    v: &View2D,
    c: [f64; 2],
    rect: Rect,
) {
    let (a, b) = v.kind.axes();
    for t in tags {
        let at = |p: &[f64; 3]| {
            let s = v.to_screen(c, [p[a], p[b]]);
            pos2(s[0] as f32, s[1] as f32)
        };
        let r = Rect::from_two_pos(at(&t.lo), at(&t.hi));
        let r = if t.thing { r.expand(10.0) } else { r };
        if !r.intersects(rect) {
            continue;
        }
        let [red, green, blue] = t.colour;
        let place = |lo: f32, hi: f32| {
            if hi - lo < 18.0 {
                (lo + hi) * 0.5
            } else {
                hi - 9.0
            }
        };
        let place = pos2(place(r.min.x, r.max.x), place(r.min.y, r.max.y));
        ui_tag(painter, place, 7.0, Color32::from_rgb(red, green, blue));
    }
}

/// What a 2D view's type labels were laid out for.
#[derive(PartialEq)]
pub(crate) struct TypeLabelsKey {
    labels: u64,
    view: View2D,
    centre: [f64; 2],
    rect: Rect,
    ppp: f32,
    /// Moves when the letters' picture is drawn anew.
    letters: u64,
    family: egui::FontFamily,
}

/// The brushes' type labels in one 2D view (`View2D._draw_brush_type_label`):
/// each centred in its brush, turned along the long side and kept upright,
/// shrunk from 10 to 6 points to fit inside it (left off when it cannot),
/// in white at 180; a mover's or door's tiny arrow beside it for the way
/// it travels, the first thing left off when the brush is short. Only
/// brushes in view are placed.
fn type_labels_2d(
    painter: &egui::Painter,
    labels: &[fio_app::scene::Label2D],
    idx: usize,
    v: &View2D,
    c: [f64; 2],
    rect: Rect,
    family: egui::FontFamily,
) -> Vec<egui::Shape> {
    let mut out: Vec<egui::Shape> = Vec::new();
    use fio_app::type_labels::{fit_label, MOTION_ARROW};
    let text_colour = Color32::from_rgba_unmultiplied(255, 255, 255, 180);
    let arrow_colour = Color32::from_rgba_unmultiplied(255, 255, 255, 200);
    // Qt's points at 96 dpi.
    let font = |points: u32| egui::FontId::new(points as f32 * 4.0 / 3.0, family.clone());
    for l in labels {
        let hull = &l.hulls[idx];
        if hull.len() < 3 {
            continue;
        }
        let outline: Vec<[f64; 2]> = hull
            .iter()
            .map(|p| v.to_screen(c, [p[0] as f64, p[1] as f64]))
            .collect();
        let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
        for p in &outline {
            for k in 0..2 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
        let bounds = Rect::from_min_max(
            pos2(lo[0] as f32, lo[1] as f32),
            pos2(hi[0] as f32, hi[1] as f32),
        );
        if !bounds.intersects(rect) || bounds.width() < 12.0 && bounds.height() < 12.0 {
            continue;
        }
        let motion = l.motion[idx];
        let measure = |points: u32| {
            let g = painter.layout_no_wrap(l.text.to_string(), font(points), text_colour);
            (g.size().x as f64, g.size().y as f64)
        };
        let Some(fit) = fit_label(&outline, motion.is_some(), measure) else {
            continue;
        };
        let galley = painter.layout_no_wrap(l.text.to_string(), font(fit.points), text_colour);
        let (w, h) = (galley.size().x, galley.size().y);
        let a = fit.angle.to_radians() as f32;
        let tc = fit.text_centre();
        let (cs, sn) = (a.cos(), a.sin());
        // The galley turns about its top-left: put its centre on tc.
        let half = vec2(w / 2.0, h / 2.0);
        let corner = pos2(tc[0] as f32, tc[1] as f32)
            - vec2(half.x * cs - half.y * sn, half.x * sn + half.y * cs);
        let words = egui::epaint::TextShape::new(corner, galley, text_colour).with_angle(a);
        out.push(words.into());
        if let (true, Some(deg)) = (fit.arrow, motion) {
            let ac = fit.arrow_centre();
            let o = pos2(ac[0] as f32, ac[1] as f32);
            let r = (deg as f32).to_radians();
            let turn =
                |x: f32, y: f32| o + vec2(x * r.cos() - y * r.sin(), x * r.sin() + y * r.cos());
            let s = MOTION_ARROW as f32;
            out.push(egui::Shape::line_segment(
                [turn(-s / 2.0, 0.0), turn(s / 2.0 - 2.0, 0.0)],
                Stroke::new(1.5, arrow_colour),
            ));
            out.push(egui::Shape::convex_polygon(
                vec![
                    turn(s / 2.0, 0.0),
                    turn(s / 2.0 - 4.0, -3.0),
                    turn(s / 2.0 - 4.0, 3.0),
                ],
                arrow_colour,
                Stroke::NONE,
            ));
        }
    }
    out
}

/// `ViewHud._fill_underwater_rect`: a vertical gradient in the water's
/// tint over `rect`, its top breathing slowly.
fn underwater_overlay(painter: &egui::Painter, rect: egui::Rect, tint: [f64; 3], seconds: f64) {
    let [r, g, b] = tint.map(|c| (c.clamp(0.0, 1.0) * 255.0) as i32);
    let wobble = (seconds * 1.7).sin() * 10.0;
    let c = |r: i32, g: i32, b: i32, a: i32| {
        Color32::from_rgba_unmultiplied(r as u8, g as u8, b as u8, a.clamp(0, 255) as u8)
    };
    let stops = [
        (0.0, c(r, g, b, (95.0 + wobble) as i32)),
        (
            0.55,
            c(
                (r as f64 * 0.6) as i32,
                (g as f64 * 0.7) as i32,
                (b as f64 * 0.75) as i32,
                130,
            ),
        ),
        (
            1.0,
            c(
                (r as f64 * 0.3) as i32,
                (g as f64 * 0.4) as i32,
                (b as f64 * 0.5) as i32,
                165,
            ),
        ),
    ];
    let mut mesh = egui::Mesh::default();
    for (k, (at, colour)) in stops.iter().enumerate() {
        let y = rect.top() + rect.height() * at;
        mesh.colored_vertex(egui::pos2(rect.left(), y), *colour);
        mesh.colored_vertex(egui::pos2(rect.right(), y), *colour);
        if k > 0 {
            let i = (k as u32) * 2;
            mesh.add_triangle(i - 2, i - 1, i);
            mesh.add_triangle(i - 1, i + 1, i);
        }
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// Whether a line of what was done says that it could not be.
fn is_failure(said: &str) -> bool {
    const SIGNS: [&str; 14] = [
        "failed",
        "Failed",
        "not saved",
        "not copied",
        "Could not",
        "could not",
        "Cannot",
        "cannot",
        "No PlayerStart",
        "No saved layout",
        "Finish the current edit",
        "no longer exists",
        "Portal pair:",
        "only from assets",
    ];
    // Asked for with nothing, or the wrong thing, to do it to.
    SIGNS.iter().any(|s| said.contains(s))
        || said.ends_with(" first")
        || said.starts_with("Leave Play")
}

#[cfg(test)]
mod failure_tests {
    use super::is_failure;

    #[test]
    fn a_failure_is_told_from_the_rest() {
        for said in [
            "Save failed: disk full",
            "No PlayerStart: place one (right-click a 2D view) to Play",
            "Select a brush first",
            "Settings not saved: denied",
        ] {
            assert!(is_failure(said), "{said}");
        }
        for said in [
            "",
            "Playing from PlayerStart [0.0, 48.0, 250.0]",
            "Saved maps/a.json",
            "Undo Move",
            "Copied 3",
            "Quality: Low",
            "Play stopped: the world is back as authored",
        ] {
            assert!(!is_failure(said), "{said}");
        }
    }
}
