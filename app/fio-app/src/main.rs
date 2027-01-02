//! Native Fio editor: one authoritative World (`fio_editor::Editor`), edited
//! in three 2D views and a 3D view, and played in place (`PlaySession` on
//! the same World; Stop restores what Play wrote). No bake or export step.
//!
//! UI: egui (always dark). Rendering: wgpu, the 3D view drawn offscreen and
//! composited as an egui image.
//!
//! Editing: Select tool (1) picks, drags, marquees (Alt: enclose, Shift:
//! toggle); Brush tool (2) draws boxes. Right-click a 2D view to add an
//! entity. Ctrl+Z/Y undo/redo, Ctrl+C/V copy/paste, Shift+Space clone,
//! Delete, arrows nudge (in the hovered 2D view), [ ] grid, Ctrl+S save.
//! 3D view: Z (or a right drag) looks about with the mouse, WASD, Space and
//! C move (Shift runs), Z or Esc ends it; wheel to dolly, click to select.
//! F5: Play / Stop (Play takes the mouse: WASD, mouse, Space, C, Shift; Esc
//! opens the pause menu).
//!
//! Flags: `--map PATH`, `--frames N` (exit after N frames), `--screenshot
//! FILE.ppm` (with --frames: write the last frame), `--view-shot FILE.ppm`
//! (with --frames: the 3D view's own target, no UI), `--mode NAME` (the
//! View > Display: `"Solid Lit"`), `--select-brush ROW`,
//! `--play`, `--match` (that, in the game the map is for: `play_with.rs`), `--walk` (hold W in Play), `--ticks N` (no window: run N Play
//! ticks and print the player's state), `--quality low|medium|high|ultra` and
//! `--lighting simple|full` (this run only), `--parallax X` / `--lodbias X` (Advanced's parallax scale and
//! texture LOD bias, this run only), `--hd-preset key=value,...` (Advanced's
//! effects for this run, as `hd_graphics.HD_HIGH`'s keys:
//! `bloom=0,reflections=0`), `--bench N [--bench-size WxH]` (time N
//! offscreen 3D frames; with `--bench-rows all`, or some keys, each value of
//! those rows of Settings > Advanced: bench_rows.rs; with `--no-window` too,
//! after its pictures), `--console LINE` (a console command before the first frame; repeatable, e.g. `--console "r_viewdistance 1500"`),
//! `--camera x,y,z,yaw,pitch` (the editor's 3D camera, degrees; with --play,
//! the player's place and look), `--blood-demo` (or `--blood-demo=GORE`, 0..3; script three shotgun hits
//! in Play and capture the authored blood materials), `--cam x,y,z,yaw,pitch`
//! (the editor's 3D camera only), `--film FILE` (every second frame of the
//! 3D view, for `ffmpeg -f image2pipe -c:v ppm -r 30 -i FILE`; with
//! `--no-window` too), `--turn N`
//! (mouse travel per frame in Play), `--path "x,z;x,z,r;..."` with `--path-log
//! FILE` (the player walks from place to place: walk_path.rs), `--no-window`
//! with `--view-size WxH` and `--shot x,y,z,yaw,pitch=FILE` (the 3D view drawn
//! with no window or display, one picture or many: no_window.rs), `--seed N`
//! (what the random numbers of Play come from: a number or a word; without it
//! a run of flags is at 1234, and a person's Play is at a new one each time).
//!
//! Flags that answer and end, with no window: `--roll "2d6+3 10"` (dice, and
//! a target if there is one), `--odds "2d6+3 10"`, `--random "1 100"`, with
//! `--seed N` and `--times N`; `--autocaulk IN.json OUT.json` (Tools >
//! Autocaulk on a map: what it did, and the map saved with it; `--clip`
//! adds collision clip brushes, `--lamps` gives the same light with less
//! overlap).

// A built Fio on Windows opens no console window (the flags' output, for
// testing, then goes nowhere unless redirected).
#![cfg_attr(all(windows, feature = "packaged"), windows_subsystem = "windows")]

mod achievements;
mod ai_debug_ui;
#[cfg(test)]
mod antialias_tests;
mod asset_pick;
mod autocaulk_ui;
#[cfg(test)]
mod autocaulk_ui_tests;
mod autosave_ui;
mod bench_rows;
mod bench_suite;
mod bigworld_ui;
mod camera_aim;
mod collision_ui;
mod console_cmds;
mod console_each;
mod console_io;
#[cfg(test)]
mod console_tests;
mod console_tools;
mod console_ui;
#[cfg(test)]
mod console_ui_tests;
mod console_view;
mod convert_ui;
mod cookies;
mod csg_ui;
mod curves_ui;
mod customise_ui;
mod cutscene_images_ui;
#[cfg(test)]
mod cutscene_wizard_tests;
mod cutscene_wizard_ui;
mod debug_tables_ui;
mod dice_ui;
mod edit_tools;
#[cfg(test)]
mod editor_cost_tests;
#[cfg(test)]
mod example_game_tests;
#[cfg(test)]
mod figures_tests;
mod file_dialog;
#[cfg(test)]
mod files_tests;
mod files_ui;
mod focus_ui;
mod forms_ui;
#[cfg(test)]
mod frame_count_tests;
mod frame_figures;
#[cfg(test)]
mod frame_rate_tests;
#[cfg(test)]
mod frosted_glass_tests;
#[cfg(test)]
mod game_code_tests;
mod game_code_ui;
mod game_input;
#[cfg(test)]
mod game_input_tests;
mod game_saves;
mod guest_map;
mod play_with;
#[cfg(test)]
mod play_with_tests;
#[cfg(test)]
mod guest_map_tests;
#[cfg(test)]
mod game_saves_tests;
mod gfx;
mod gfx_app;
mod gfx_start;
mod gui_editor_canvas;
mod gui_editor_form;
mod gui_editor_ui;
mod gui_gfx;
mod gui_pointer;
mod gui_props_ui;
mod gui_zoom;
mod hd_ao;
mod hd_bloom;
mod hd_env;
mod hd_material_gpu;
mod hd_post;
mod hd_ssr;
mod hud;
mod hud_text;
mod inspect_ui;
mod io_ui;
mod items_ui;
mod key_hud;
mod kiosk;
mod later;
mod launcher;
mod lens_gfx;
mod level_change;
#[cfg(test)]
mod level_change_tests;
mod loading;
#[cfg(test)]
mod logic_graph_tests;
mod logic_graph_ui;
#[cfg(test)]
mod logic_wizard_tests;
mod logic_wizard_ui;
mod main_window;
#[cfg(test)]
mod main_window_tests;
mod marks_gfx;
mod marks_ui;
mod minds_ui;
mod mirror_gfx;
mod mirror_ui;
#[cfg(test)]
mod multiplayer_cost_tests;
#[cfg(test)]
mod multiplayer_tests;
#[cfg(test)]
mod multiplayer_training;
mod multisample;
mod nav_bar;
mod nav_draw;
mod nav_edit;
mod nav_guide;
mod nav_itself;
mod nav_looks;
mod nav_panel;
mod nav_play;
mod nav_scout;
mod nav_show;
mod nav_ui;
mod nav_watch;
#[cfg(test)]
mod nav_watch_tests;
#[cfg(test)]
mod nav_ui_tests;
mod net_play;
mod net_same;
mod net_ui;
mod no_window;
#[cfg(test)]
mod no_window_tests;
mod overlay;
mod owner;
mod packages_ui;
#[cfg(test)]
mod page_tests;
mod page_wants;
mod panel_windows;
mod passes;
mod persistence;
#[cfg(test)]
mod persistence_tests;
mod pick_ui;
mod play_ui;
mod player_options;
mod portal_gfx;
mod preview_ui;
mod probe_gfx;
mod prefab_ui;
mod procedural_ui;
mod profiler;
mod props_ui;
mod qt;
mod render_thread;
mod savegame_ui;
#[cfg(test)]
mod savegame_ui_tests;
#[cfg(test)]
mod scaling_tests;
mod screenshot;
mod settings_ui;
#[cfg(test)]
mod settings_ui_tests;
mod sheet2d;
mod smoking;
mod curtain;
mod splash;
mod split_screen;
#[cfg(test)]
mod start_up_tests;
mod swap_guide;
mod swap_pick;
mod swap_ui;
mod sysmon_ui;
mod terrain_brush;
mod terrain_edit_ui;
mod terrain_parts;
mod tex_arrays;
mod tool_icons;
mod ui;
#[cfg(test)]
mod untrusted_tests;
mod uploads;
mod view2d_tools;
mod view3d_tools;
mod view_hold;
mod watching;
mod view_messages;
mod view_overlay_ui;
mod view_strip;
mod view_tip;
mod visgroups_ui;
mod walk_path;
mod windows_ui;

use fio_app::console::ToastLevel;
use fio_app::graphics::{Graphics, Knob};
use fio_app::scene::Scene;
use fio_app::texture_budget::Budget;
use fio_editor::Editor;
use fio_entities::{EntityContext, RandomIds};
use fio_sim::input::TickInput;
use fio_sim::play_camera::CameraMode;
use fio_sim::session::{Eye, Held, PlaySession, TICK_DT};
use gfx::{Camera, Gfx, ViewJob};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;
use winit::application::ApplicationHandler;
use winit::event::{DeviceEvent, DeviceId, ElementState, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, ModifiersState, PhysicalKey};
use winit::window::{CursorGrabMode, Theme, Window, WindowId};

/// Classic Play's vertical field of view and near plane
/// (`glm.perspective(radians(90), aspect, 0.1, far)`).
const PLAY_FOV: f32 = 90.0;
const PLAY_NEAR: f32 = 0.1;
/// The editor's 3D view: `Camera.fov` 90 and the stock 0.1 near plane
/// (`QtGameView._paint_frame`), as Play.
pub(crate) const FLY_FOV: f32 = 90.0;
pub(crate) const FLY_NEAR: f32 = 0.1;

pub(crate) struct Opts {
    max_frames: Option<u32>,
    screenshot: Option<PathBuf>,
    /// `--view-shot FILE.ppm`: with --frames, the 3D view's target as
    /// drawn last (no UI), for before / after comparisons.
    view_shot: Option<PathBuf>,
    /// `--film FILE`: every second frame of the 3D view, PPM pictures
    /// one after another (a pipe to `ffmpeg -f image2pipe` will do).
    film: Option<std::cell::RefCell<std::fs::File>>,
    /// `--blood-demo` with `--film`: its shots are fired on film.
    demo_shots: bool,
    /// `--turn N`: mouse travel per frame in Play (right is positive).
    turn: f64,
    walk: bool,
    /// `--path`: the player walks by itself.
    path: Option<walk_path::WalkPath>,
    /// `--bench N [--bench-size WxH]`: render the 3D view N times along
    /// a camera path, report the frame times and exit.
    bench: Option<(u32, u32, u32)>,
    /// `--bench-rows`: the graphics rows timed instead (bench_rows.rs).
    bench_rows: Option<String>,
    /// `--parallax X`, `--lodbias X`: Advanced's parallax scale and texture
    /// LOD bias this run (`r_parallax`, `r_lodbias` without saving).
    parallax: Option<f32>,
    lod_bias: Option<f32>,
    /// `--hd-preset key=value,...`: Advanced's `HD_HIGH` with these values
    /// replaced, this run only (measuring or comparing an effect).
    hd_preset: fio_app::hd::HdPreset,
    /// `--debug-tables-export ZIP` with `--frames N`: Debug Tables' Export
    /// of the last frame (`debug_tables_ui`).
    debug_tables: Option<PathBuf>,
}

pub(crate) struct App {
    pub(crate) ed: Editor,
    pub(crate) achievements: achievements::Achievements,
    pub(crate) dice: dice_ui::DiceTable,
    pub(crate) net: net_ui::NetWin,
    pub(crate) autocaulk: autocaulk_ui::AutocaulkWin,
    pub(crate) autocaulk_checks: autocaulk_ui::Checks,
    pub(crate) root: PathBuf,
    /// The PlayerStart the next Play starts at (a level change's
    /// destination spawn; none: the map's primary).
    pub(crate) next_spawn: Option<String>,
    /// The map is played in a package's game, if it is.
    pub(crate) own_match: play_with::OwnMatch,
    /// The stores a level change takes along, for the Play that starts next.
    pub(crate) next_stores: Option<fio_sim::index::KeptStores>,
    /// The LogicState values as Stop left them, when it does not restore the
    /// world: the open world's next Play has them.
    pub(crate) stores: fio_sim::index::KeptStores,
    /// What the running Play keeps in files (`persistence.rs`); `None`: nothing.
    pub(crate) persistent: Option<Vec<persistence::Kept>>,
    /// Whether the console command being run is the map's own.
    pub(crate) map_command: bool,
    /// The view as it was before the map's commands changed it.
    pub(crate) view_hold: Option<Box<view_hold::Hold>>,
    /// The console's `each`, while it runs.
    pub(crate) each: Option<console_each::Each>,
    pub(crate) scene: Scene,
    pub(crate) ui: ui::UiState,
    /// Play's session, here while the frame reads it; on the simulation
    /// thread (with the World) while the UI and GPU frame are built.
    pub(crate) session: Option<PlaySession>,
    /// A console `pick`: pauses Play while a world object is selected.
    pub(crate) console_pick: Option<pick_ui::ConsolePick>,
    /// The World's owner thread: Play's ticks, and the editor's commands
    /// after each frame's UI (`owner.rs`).
    owner: owner::OwnerThread,
    /// What the work out on the owner thread is: Play's ticks (else edits).
    away_play: bool,
    /// An empty editor, held here while the real one is on the owner thread.
    spare: Option<Editor>,
    /// Edits queued by this frame's UI, applied in order by the owner.
    cmds: Vec<fio_editor::Command>,
    /// What the last command applied did (`edit_now`).
    last_outcome: Option<fio_editor::Outcome>,
    /// Ticks run on the simulation thread this run (reported at exit).
    sim_ticks: u64,
    /// Mouse motion since the last hand-off (the next ticks consume it).
    mouse: (f64, f64),
    /// A shot to queue with the next ticks.
    shot: bool,
    /// The fire button is down.
    attacks: bool,
    /// The smoke in the air, as it is drawn.
    haze: Vec<fio_physics::smoke::Smoke>,
    /// A weapon slot key (1-5) to queue with the next ticks.
    slot: Option<u8>,
    /// The keys the map gives its game, pressed and held.
    game_input: game_input::GameInput,
    /// The views the last frame drew (the benchmark suite redraws them).
    last_views: Vec<ViewJob>,
    /// `--bench-suite` (run at the first frame) and `--play-audit`.
    suite: Option<bench_suite::SuiteOpts>,
    audit: Option<bench_suite::Audit>,
    /// What the frame shows of Play while the session is away: health and
    /// tick, and the camera, taken when it was last home.
    pub(crate) hud: Option<(f64, u64)>,
    /// The water tint while the player's eye is under water
    /// (`player_underwater`, `underwater_tint`), and the clock its overlay
    /// breathes by (`ViewHud._fill_underwater_rect`).
    pub(crate) underwater: Option<[f64; 3]>,
    pub(crate) underwater_clock: Instant,
    /// The water on Play's lens.
    lens: fio_app::lens_water::LensWater,
    /// What writhes round the edges of the player's screen.
    overlay: overlay::Overlay,
    /// The console's `screenshot`.
    pub(crate) shots: screenshot::Screenshots,
    overlay_sheets: Option<[egui::TextureHandle; 3]>,
    play_cam: Option<Camera>,
    /// What the HUD needs to know of it.
    play_view: hud::View,
    /// Who is watched by one who spectates (`watching.rs`).
    watching: watching::Watching,
    /// Play's GUI screens: right mouse (use), Tab, and the use prompt (`gui_zoom.rs`).
    pub(crate) gui_play: gui_zoom::PlayGui,
    /// Play's key indicators (`key_hud`).
    pub(crate) key_hud: key_hud::KeyHud,
    /// Play's HUD (`hud`): counts, weapon, crosshair, screens, messages.
    pub(crate) play_hud: hud::PlayHud,
    /// The game's sounds (`fio_app::sound`), and the Asset Browser's preview.
    pub(crate) audio: fio_app::sound::GameAudio,
    /// The GUI screens the 3D view draws (`fio_app::gui_screens`).
    gui_screens: fio_app::gui_screens::GuiScreens,
    /// The GUIs on the players' screens (`fio_app::gui_over`).
    pub(crate) gui_over: fio_app::gui_over::GuiOver,
    pub(crate) cam: Camera,
    pub(crate) fly_speed: f32,
    opts: Opts,
    frames: u32,
    /// What a scripted run's frames wrote to the GPU's buffers.
    uploads: Vec<uploads::Counts>,
    keys: HashSet<KeyCode>,
    grabbed: bool,
    pub(crate) want_grab: bool,
    /// The mouse is free over the game, for a GUI on the first player's
    /// screen (gui_pointer.rs), and where it was last, in points.
    pub(crate) pointing: bool,
    pub(crate) pointer_at: egui::Pos2,
    closed_down: bool,
    /// The map being read (`loading.rs`).
    pub(crate) loading: Option<loading::Loading>,
    /// What hides a game until its menu is up (`curtain.rs`).
    pub(crate) curtain: Option<curtain::Curtain>,
    /// A game package named on the command line: played once there is a
    /// window to play it in.
    package_at_start: Option<(PathBuf, kiosk::Way)>,
    /// The game package played, if any.
    pub(crate) package: Option<std::sync::Arc<fio_format::package_session::PackageSession>>,
    /// The game's own code (`game_code_ui.rs`).
    pub(crate) game_code: game_code_ui::GameCode,
    /// Play's pause menu (Esc), open while `Some`; the world waits.
    pub(crate) pause: Option<fio_app::pause_menu::PauseMenu>,
    pub(crate) pause_fx: play_ui::PauseFx,
    /// The game alone in the window (`kiosk.rs`).
    pub(crate) kiosk: kiosk::Kiosk,
    /// Monster Debug and Bot Debug (`ai_debug_ui.rs`).
    pub(crate) ai_debug: ai_debug_ui::AiDebug,
    /// Bot Brains, the console's `botbrains` (`minds_ui.rs`).
    pub(crate) brains: minds_ui::BotBrains,
    /// The Inspect windows (`inspect_ui.rs`).
    pub(crate) inspectors: inspect_ui::Inspectors,
    /// Big World's debug overlay (`bigworld_ui.rs`).
    big_world: Option<bigworld_ui::BigWorldView>,
    /// A Big World map streamed round the 3D view's camera while it is
    /// edited (View > Camera > Editor > Streaming).
    pub(crate) editor_stream: fio_sim::streaming::editor::EditorStream,
    /// The map open has more to load once it is on the screen
    /// ([`App::load_rest`]), and since when that has been loading.
    pub(crate) rest_waits: bool,
    pub(crate) rest_since: Option<Instant>,
    /// ... and what is read ahead after that ([`App::warm_rest`]) waits.
    pub(crate) warm_waits: bool,
    /// The renderer, begun before there was a window (gfx_start.rs).
    start: Option<gfx_start::Start>,
    /// The start-up splash, until the first frame is out.
    splash: Option<splash::Splash>,
    /// Why there are no graphics (gfx_app.rs): Fio only says so now.
    ended: Option<String>,
    /// How often the graphics card was lost to Classic.
    graphics_lost: u32,
    /// The start in greys, Play alone in colour.
    grey: fio_app::grey_start::GreyStart,
    /// The System Monitor (F3, `sysmon_ui.rs`).
    pub(crate) sysmon: sysmon_ui::SysMon,
    /// The camera's position over the view (`pos`, `sysmon_ui.rs`).
    pub(crate) position: fio_app::engine_gui::EngineGui,
    /// Save games being written and read (`savegame_ui`).
    pub(crate) saves: savegame_ui::Saves,
    /// The autosave thread and when the next is due (`autosave_ui`).
    pub(crate) autosave: fio_app::autosave::Autosave,
    /// Editor mouse look: latched by Z, or while the right button is held
    /// after a drag began in the 3D view.
    pub(crate) freelook: bool,
    pub(crate) rmb_look: bool,
    /// Raw mouse motion has arrived (else the cursor is re-centred to look).
    raw_motion: bool,
    mods: ModifiersState,
    pub(crate) last: Instant,
    window: Option<Arc<Window>>,
    /// The panels in windows of their own, and whether those are kept over
    /// Fio's (`panel_windows`).
    pub(crate) panels: Vec<panel_windows::Panel>,
    pub(crate) panels_front: bool,
    /// The renderer, here between frames; on the render thread (`render`)
    /// while a frame is drawn. `gfx_home` takes it back.
    pub(crate) gfx: Option<Gfx>,
    render: render_thread::RenderThread,
    /// Each view target's egui texture (fixed for the run) and the size the
    /// UI asked for this frame.
    view_ids: [egui::TextureId; gfx::UI_VIEWS],
    view_sizes: [Option<[u32; 2]>; gfx::UI_VIEWS],
    /// Split screen's Player 2.
    pub(crate) split: split_screen::Split,
    /// How the 3D view is to be lit.
    pub(crate) lighting: fio_app::quality::Lighting,
    egui_ctx: egui::Context,
    egui_state: Option<egui_winit::State>,
    /// The Debug Console's log, laid out once per change.
    console_log: console_ui::LogCache,
    /// The console's command line takes the keyboard next frame.
    console_focus: bool,
    /// The Properties dock's tab before Play showed the console.
    tab_before_play: Option<bool>,
    /// The property editor's page, and its "Targeted by" index.
    page: props_ui::Page,
    targets: fio_app::props::Targets,
    /// Editor commands applied so far (what the targets index keys on).
    edits_applied: u64,
    /// Models' collision: the Collision rows and the overlay
    /// (`collision_ui.rs`).
    pub(crate) collision: collision_ui::CollisionState,
    /// What the console's own tools keep (`console_tools.rs`).
    pub(crate) tools: console_tools::Tools,
}

/// The clock the animated textures play by: unpaused Play seconds.
fn texture_clock(s: &PlaySession) -> f64 {
    s.render_clock()
}

pub(crate) fn camera_from_eye(e: &Eye) -> Camera {
    // Eye dir (sin a·cos p, sin p, cos a·cos p) == Camera dir
    // (cos y·cos p, sin p, sin y·cos p) for y = pi/2 - a.
    Camera {
        pos: [e.pos[0] as f32, e.pos[1] as f32, e.pos[2] as f32],
        yaw: (std::f64::consts::FRAC_PI_2 - e.angle) as f32,
        pitch: e.pitch as f32,
        fov_y: PLAY_FOV,
        near: PLAY_NEAR,
        view: e.basis.map(|[f, u]| {
            [
                [f[0] as f32, f[1] as f32, f[2] as f32],
                [u[0] as f32, u[1] as f32, u[2] as f32],
            ]
        }),
        clip: None,
    }
}

/// `cam` with the shake's wobble applied (`fio_app::effects::shaken`).
fn shaken_camera(cam: Camera, w: &fio_sim::explosions::Wobble) -> Camera {
    let (f, _, u) = cam.basis();
    let f64v = |v: [f32; 3]| v.map(f64::from);
    let (eye, forward, up) = fio_app::effects::shaken(f64v(cam.pos), f64v(f), f64v(u), w);
    let f32v = |v: [f64; 3]| v.map(|x| x as f32);
    Camera {
        pos: f32v(eye),
        view: Some([f32v(forward), f32v(up)]),
        ..cam
    }
}

pub(crate) fn new_context() -> EntityContext {
    EntityContext::new(Box::new(RandomIds::new()))
}

impl App {
    fn grab(&mut self, on: bool) {
        if let Some(w) = self.look_window().cloned() {
            if on {
                let _ = w
                    .set_cursor_grab(CursorGrabMode::Locked)
                    .or_else(|_| w.set_cursor_grab(CursorGrabMode::Confined));
            } else {
                let _ = w.set_cursor_grab(CursorGrabMode::None);
            }
            w.set_cursor_visible(!on);
            // Without a grab on this platform we still look while focused.
            self.grabbed = on;
        }
    }

    /// What is written when Fio ends, once.
    fn close_down(&mut self) {
        if std::mem::replace(&mut self.closed_down, true) {
            return;
        }
        self.sim_home();
        self.render_home();
        if let Some(g) = &self.gfx {
            g.stop_making();
        }
        self.save_layout();
        self.persistence_at_close();
        self.saves.finish();
        self.wait_for_autosave();
    }

    /// What the system asked since the last frame (`fio_app::platform`).
    fn answer_asked(&mut self) {
        // (In Play it is looked after with the session at home.)
        if self.ui.nav.itself.is_out() && !self.playing() && !self.owner.away() {
            self.nav_itself_see();
            let beat = std::time::Duration::from_millis(200);
            self.egui_ctx.request_repaint_after(beat);
        }
        fio_app::platform::may_quit(
            !self.playing() && !self.ed.is_modified() && !self.nav_unsaved(),
        );
        for asked in fio_app::platform::asked() {
            match asked {
                fio_app::platform::Asked::Quit if self.kiosk.on && self.playing() => {
                    self.ask_quit_game()
                }
                fio_app::platform::Asked::Quit => self.request_close(),
                fio_app::platform::Asked::Open(path) => self.open_asked(path),
            }
        }
    }

    pub(crate) fn request_redraw(&self) {
        if let Some(w) = &self.window {
            w.request_redraw();
        }
    }

    /// Editor mouse look is on (Z's latch or a held right button).
    pub(crate) fn looking(&self) -> bool {
        !self.playing() && (self.freelook || self.rmb_look)
    }

    /// `_sync_editor_mouselook`: the mouse is taken while the look is on.
    pub(crate) fn sync_look(&mut self) {
        let on = self.looking();
        if on {
            self.end_look_through();
        }
        if on != self.grabbed {
            self.grab(on);
            if !on {
                self.keys.clear();
            }
        }
        self.request_redraw();
    }

    /// `set_editor_freelook` (Z).
    pub(crate) fn set_freelook(&mut self, on: bool) {
        if self.playing() {
            return;
        }
        self.freelook = on;
        self.sync_look();
    }

    /// `stop_editor_mouselook` (Esc, focus lost).
    pub(crate) fn stop_look(&mut self) {
        self.freelook = false;
        self.rmb_look = false;
        self.sync_look();
    }

    /// A mouse move while the mouse is taken: Play's look, or the editor's.
    fn look_delta(&mut self, dx: f64, mut dy: f64) {
        if !self.grabbed || self.look_window().is_some_and(|w| !w.has_focus()) {
            return;
        }
        // [Controls] invert_mouse: forward looks down (Play and editor look);
        // not the cursor of a zoomed GUI screen.
        if self.ui.settings.invert_mouse && !(self.playing() && self.gui_play.holds) {
            dy = -dy;
        }
        if self.playing() {
            if self.pause.is_none() {
                // (Not the pointer of a screen: that goes as the hand does.)
                let speed = match self.gui_play.holds {
                    true => 1.0,
                    false => f64::from(self.ui.settings.mouse_speed) / 100.0,
                };
                self.mouse.0 += dx * speed;
                self.mouse.1 += dy * speed;
            }
        } else if self.looking() {
            self.editor_look_turn(dx, dy);
            self.request_redraw();
        }
    }

    fn held(&self) -> Held {
        let k = |c| self.keys.contains(&c);
        Held {
            forward: k(KeyCode::KeyW) || self.opts.walk,
            back: k(KeyCode::KeyS),
            left: k(KeyCode::KeyA),
            right: k(KeyCode::KeyD),
            jump: k(KeyCode::Space),
            crouch: k(KeyCode::KeyC),
            // (macOS tells of Shift as of a change of the modifiers, not always
            // as of a key. The second player's Shift is not the first's.)
            sprint: k(KeyCode::ShiftLeft)
                || k(KeyCode::ShiftRight)
                || self.mods.shift_key() && self.grabbed && self.split.shown.is_none(),
            attack: self.attacks,
        }
    }

    pub(crate) fn playing(&self) -> bool {
        self.session.is_some() || (self.owner.away() && self.away_play)
    }

    /// Take the renderer back from the render thread (waiting for the frame
    /// sent last, if it is still drawing) and return it. Called where the
    /// GPU is needed outside the frame: uploads, resizes, settings, reads.
    pub(crate) fn gfx_home(&mut self) -> Option<&mut Gfx> {
        self.render_home();
        self.gfx.as_mut()
    }

    fn render_home(&mut self) -> Option<gfx::Capture> {
        // A model that comes while a frame is drawn asks for its pictures
        // now: at the next frame they would be a whole frame later.
        let beat = std::time::Duration::from_millis(10);
        while self.scene.models_coming() && !self.render.drawn_within(beat) {
            self.scene.take_models();
        }
        let done = self.render.collect()?;
        self.gfx = Some(done.gfx);
        self.ui.render_ms = done.ms;
        self.frame_done(done.ms);
        // (A frame on a card that is lost fails first; then the card says so,
        // and `redraw` sees to it.)
        let lost = |g: &Gfx| {
            let _ = g.device.poll(wgpu::PollType::Poll);
            g.trouble.said().is_some()
        };
        let failed = done.panic.filter(|_| !self.gfx.as_ref().is_some_and(lost));
        if let Some(msg) = failed {
            eprintln!("fio-app: a render frame failed: {msg}");
            let text = format!("A render frame failed: {msg}");
            self.ui.status.clone_from(&text);
            // Python's failing renderer tells the console too.
            let console = &mut self.ui.console;
            console.toast(ToastLevel::Error, text, Some("Renderer"));
        }
        self.screenshot_drawn(done.capture.as_ref());
        done.capture
    }

    /// The egui texture of view target `slot`, drawn at `w`x`h` pixels this
    /// frame (the renderer sizes the target before it draws).
    pub(crate) fn view_texture(&mut self, slot: usize, w: u32, h: u32) -> egui::TextureId {
        self.view_sizes[slot] = Some([w.max(1), h.max(1)]);
        self.view_ids[slot]
    }

    /// One frame of Play's time. Mouse captured (no UI input can reach the
    /// World): the ticks run on the simulation thread while this frame's UI
    /// and GPU work run here, and the frame shows the World as of the last
    /// hand-off with the camera turned by all the mouse motion so far.
    /// Otherwise (mouse free, so menus and dialogs may act) they run here.
    fn play_frame(&mut self, elapsed: f64) {
        self.sim_home();
        self.finish_ticks();
        self.tell_game_fault();
        let Some(mut s) = self.session.take() else {
            return self.nothing_played();
        };
        let mut held = self.held();
        if let Some(k) = self.opts.path.as_mut().and_then(|w| w.step(&mut s)) {
            held = k;
        }
        // --frames runs advance one tick per frame so the scripted
        // result does not depend on the GPU's pace.
        let dt = if self.opts.max_frames.is_some() {
            TICK_DT
        } else {
            elapsed
        };
        let run = !self.world_paused();
        // (With commands still to be run there is no tick before them.)
        let ticks = run && s.gameplay.state.commands_due == 0;
        let mut mouse = std::mem::take(&mut self.mouse);
        let before = self.watching.at().and(self.play_cam);
        self.feed_watching(&mut s, &mut held, &mut mouse, if run { dt } else { 0.0 });
        let freed = before.filter(|_| self.watching.at().is_none());
        let (mut dx, dy) = mouse;
        dx += self.opts.turn;
        let shared = self.shares_play();
        if run && !shared {
            s.add_mouse(dx, dy);
            // A click goes in only when the tick can do something with it
            // (`PlaySession::click`: Python's view gate, plus a held body).
            let filmed = self.opts.demo_shots && matches!(self.frames, 60 | 130 | 200);
            if std::mem::take(&mut self.shot) || filmed {
                s.click();
            }
            if let Some(slot) = self.slot.take() {
                s.queue_weapon_slot(slot);
            }
            self.gui_play.feed(&mut s, self.view_sizes[0], PLAY_FOV);
        }
        if freed.is_some() {
            self.session = Some(s);
            self.leave_watched(freed);
            s = self.session.take().expect("just put there");
        }
        s.flyer_in_settings = self.flyers();
        self.feed_game_keys(&mut s, run);
        if shared {
            self.shared_feed(&mut s, held, (dx, dy), dt, ticks);
        }
        self.feed_second(&mut s, run);
        let away = ticks && self.grabbed;
        if ticks && !away {
            // A fault in a tick ends Play, as on the simulation thread
            // (`sim_home`): not Fio, with the user's unsaved map.
            let ticks = std::panic::AssertUnwindSafe(|| {
                s.advance_to_commands(&mut self.ed.world, dt, held)
            });
            if let Err(e) = std::panic::catch_unwind(ticks) {
                self.session = Some(s);
                return self.play_failed("a simulation tick", e.as_ref());
            }
            if s.unfinished() {
                self.session = Some(s);
                self.finish_ticks();
                match self.session.take() {
                    Some(on) => s = on,
                    None => return self.nothing_played(),
                }
            }
        }
        // Where what moves is this frame, and where it is seen from.
        let stage = fio_prof::tally::within("what moves placed");
        s.place_things(&self.ed.world);
        s.foresee(&self.ed.world, self.net.play.part());
        for place in 0..s.players.len() {
            s.place_camera_of(place, &self.ed.world);
        }
        drop(stage);
        if let Some(w) = &mut self.opts.path {
            w.note(&s);
        }
        self.session = Some(s);
        // Publish while the World is here: journals, entity table, sprites.
        self.sync_scene();
        let stage = fio_prof::tally::within("hud");
        let s = self.session.as_ref().unwrap();
        let mode = s.players.camera.mode();
        let mut cam = play_camera_of(s, s.seat());
        let ears = camera_from_eye(&s.render_eye());
        self.ui.camera_mode = mode;
        // A Shake wobbles the view and nothing else (`ShakeRuntime.apply`).
        let now = s.render_clock();
        let wobble = self.session.as_mut().unwrap().explosions.shake.wobble(now);
        if let Some(w) = &wobble {
            cam = shaken_camera(cam, w);
        }
        let watched = self.watched_camera(if run { dt } else { 0.0 });
        let s = self.session.as_ref().unwrap();
        self.play_view = hud::View::of(s, s.seat());
        if let Some((theirs, mode)) = watched {
            cam = theirs;
            self.play_view = hud::View {
                mode,
                aim: None,
                player: cam.pos.map(f64::from),
            };
        }
        self.play_cam = Some(cam);
        self.gui_play.read(s);
        let interaction = &s.players.hud;
        self.key_hud
            .name_use(console_tools::use_key(&self.tools.binds, &self.game_input));
        self.key_hud.read(
            &interaction.hud_message,
            interaction.hud_key_name.as_deref(),
            s.gui_prompt(),
        );
        self.play_hud.stuck = self.net.play.stuck();
        self.play_hud.packaged = self.package.is_some() && self.kiosk.on;
        match self.watched_has() {
            Some(has) => self.play_hud.show_watched(has),
            None => self.play_hud.read(&self.ed.world, s),
        }
        let p = &s.players[s.seat()];
        let busy = p.gui.focus.is_some() || p.gui.holds_player() || p.hands.held.is_some();
        self.play_hud.smoking.wants = self.attacks && run && !busy && !self.play_hud.state.dead;
        self.play_hud.images.read(s, &self.root);
        self.take_options();
        self.gui_over.read(self.session.as_mut(), &self.ed.world);
        // A LogicCamera's lines (`consume_cinematic_messages`).
        let lines = self.session.as_mut().unwrap().cutscene.consume_messages();
        let now = self.play_hud.now();
        for (line, text) in lines {
            let n = match line.as_str() {
                "message2" => 2,
                "message3" => 3,
                _ => 1,
            };
            self.play_hud.messages.show(n, &text, now);
        }
        let s = self.session.as_ref().unwrap();
        self.hud = Some((s.player_health(), s.ticks));
        let player = !s.cutscene.takes_view() && watched.is_none();
        let under = player && s.players.body.eye_underwater;
        self.underwater = under.then(|| water_tint(&s.players.body));
        // The lens it leaves wet; it stands still while the game does.
        let wading =
            player && fio_app::lens_water::wets_bottom_half(s.players.body.water_depth_frac, under);
        let look = s.render_eye();
        self.lens.frame(
            if run { dt } else { 0.0 },
            under,
            wading,
            [look.angle, look.pitch],
        );
        // (Of whoever is looked through, a bot too.)
        let seen = self.watching.at();
        let lit = match seen {
            Some(h) => {
                let of = self.ed.world.things.row(h).map(|r| &self.ed.world.things.props[r]);
                of.and_then(|p| p.get(fio_ai::props::OVERLAY))
                    .and_then(fio_sim::entity_table::glow_of)
            }
            None => s.players[s.seat()].overlay,
        };
        let lit = lit.filter(|_| !s.cutscene.takes_view());
        self.overlay.frame(if run { dt } else { 0.0 }, lit, seen);
        // (Whoever's eyes these are: it is the camera that is near.)
        self.lens.bloodied(&s.explosions.gibs, cam.pos.map(f64::from), cam.forward().map(f64::from));
        self.read_second(wobble.as_ref(), if run { dt } else { 0.0 });
        // The ticks' sounds, heard where the player is (in First Person,
        // from this frame's camera).
        let first = mode == CameraMode::FirstPerson;
        let second = self.split.shown.as_ref().map(|two| two.ears);
        drop(stage);
        let heard = self.play_hud.smoking.heard();
        let crackles = heard.crackles.then_some(smoking::CRACKLES);
        self.audio.in_hand(crackles, &heard.begins);
        let smoke = &self.session.as_ref().unwrap().grid.smoke;
        if let Some(panes) = fio_app::haze::changed(&mut self.haze, smoke) {
            self.scene.see_through.set_haze(panes);
        }
        self.audio_frame(if first || !player { cam } else { ears }, second, true);
        let stage = fio_prof::tally::within("navigation shown");
        self.nav_itself_see();
        self.nav_see();
        self.nav_show_see();
        drop(stage);
        if away {
            let session = self.session.take().unwrap();
            self.send_ticks(session, dt, held);
        }
    }

    /// What map logic and the game's code queued for the console
    /// (`RunCommand`) runs here, with the World home, as Python's main thread
    /// runs it; then the ticks this frame has left, and what those ask for
    /// before the one after them.
    fn finish_ticks(&mut self) {
        loop {
            self.run_map_commands();
            let paused = self.world_paused();
            let Some(s) = self.session.as_mut().filter(|s| s.unfinished()) else {
                return;
            };
            if paused {
                return s.leave_rest();
            }
            if s.gameplay.state.commands_due != 0 {
                return;
            }
            let ticks = std::panic::AssertUnwindSafe(|| s.go_on(&mut self.ed.world));
            if let Err(e) = std::panic::catch_unwind(ticks) {
                return self.play_failed("a simulation tick", e.as_ref());
            }
        }
    }

    /// Play ended in the middle of a frame.
    fn nothing_played(&mut self) {
        self.play_cam = None;
        self.hud = None;
        self.underwater = None;
        self.split.leave();
        self.lens.clear();
        self.overlay.clear();
    }

    /// Something of Play's (`what`) panicked: Play ends, restoring the
    /// authored world.
    pub(crate) fn play_failed(&mut self, what: &str, panic: &(dyn std::any::Any + Send)) {
        let why = panic
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| panic.downcast_ref::<&str>().copied());
        let text = format!(
            "Play stopped: {what} failed: {}",
            why.unwrap_or("no reason given")
        );
        if self.session.is_some() {
            self.toggle_play();
        }
        self.log("Error", text.clone());
        self.ui.status = text;
    }

    /// Fio as it opens: no map, and nothing made yet.
    pub(crate) fn nothing_open(&self) -> bool {
        let w = &self.ed.world;
        !self.playing()
            && self.ed.path.is_none()
            && !self.ed.is_modified()
            && w.brushes.is_empty()
            && w.things.is_empty()
    }

    /// The Play button, F5 and Debug > PLAY: with no map, which to open.
    pub(crate) fn play_or_open(&mut self) {
        if self.nothing_open() {
            self.ask_open();
        } else if self.playing() {
            self.toggle_play();
        } else {
            self.play_own();
        }
    }

    /// F5: enter Play on the editor's own World, or stop and restore it.
    pub(crate) fn toggle_play(&mut self) {
        self.clear_console_pick();
        self.ui.previews.stop();
        self.nav_watch_stop();
        self.end_look_through();
        self.ui.aim = None;
        self.sim_home();
        self.mouse = (0.0, 0.0);
        self.gui_play.clear();
        self.gui_over.read(None, &self.ed.world);
        self.key_hud.clear();
        self.play_hud.clear();
        self.watching = Default::default();
        self.haze.clear();
        self.scene.see_through.set_haze(Vec::new());
        self.slot = None;
        self.game_input.clear();
        if let Some(mut s) = self.session.take() {
            self.drop_load();
            // Leaving Play stops every game sound, before the session goes
            // and again after (`stop_all_sounds`, twice in Python).
            self.audio.stop_all(Some(&mut s));
            let walked = s.take_nav();
            let said = s.take_game_memory();
            let lasting = self.persistent.is_some().then(|| s.kept_stores(&self.ed.world));
            // (What others did here too is nobody's work on the map.)
            let shared = self.shares_play() || self.net.play.turns;
            let follows = self.follows_play();
            let restore = self.ui.settings.prefs.restore_world || shared;
            let policy = match restore {
                true => fio_sim::writes::StopPolicy::RestoreAuthored,
                false => fio_sim::writes::StopPolicy::KeepPlayChanges,
            };
            let (prep, kept) = s.stop_keeping(&mut self.ed.world, policy);
            // `_reset_logic_state_stores()`, unless the world is kept too.
            self.stores = if restore {
                Default::default()
            } else {
                s.kept_stores(&self.ed.world)
            };
            self.game_code.data = None;
            if let Some(prep) = prep {
                self.ed.grid_prep = prep;
            }
            self.audio.stop_all(None);
            self.end_debug_draw();
            self.give_back_view();
            // (A map may have changed them for its Play.)
            let (parallax, lod_bias) = (self.ui.settings.parallax, self.ui.settings.lod_bias);
            let antialias = self.ui.settings.edges();
            if let Some(g) = self.gfx_home() {
                g.set_antialias(antialias);
                g.set_parallax(parallax);
                g.set_lod_bias(lod_bias);
            }
            self.drop_pause();
            self.ui.console_overlay = false;
            if let Some(t) = self.tab_before_play.take() {
                self.ui.console_tab = t;
            }
            self.grab(false);
            self.edit(fio_editor::Command::PruneSelection);
            // What the console did to the map stays with it, as edits.
            if !kept.removed.is_empty() {
                self.edit_now(fio_editor::Command::RemoveObjects {
                    label: "Delete (in Play)".into(),
                    objects: kept.removed,
                });
            }
            if !kept.made.is_empty() {
                self.edit_now(fio_editor::Command::AddRecords {
                    label: "Spawn (in Play)".into(),
                    brushes: Vec::new(),
                    things: kept.made,
                });
            }
            self.ui.status = match restore {
                true => "Play stopped: the world is back as authored".into(),
                false => "Play stopped: the world is as Play left it".into(),
            };
            if follows {
                self.persistent = None;
            } else {
                self.nav_from_play(walked);
                self.persistence_from_play(lasting);
                self.persistent = None;
                self.memory_from_play(said);
            }
            self.own_match_over();
            self.shared_play_stopped();
        } else if self.ed.in_operation() || self.ed.dragging().is_some() {
            self.ui.status = "Finish the current edit before Play".into();
        } else {
            // Play starts from the bend as it is.
            self.ed.end_bend(true);
            self.freelook = false;
            self.rmb_look = false;
            self.keep_work_from_code();
            self.net_play_begins();
            // Every file the world and the engine name, looked for now: some
            // are asked for only later (a weapon-switch sound).
            self.scan_missing_files();
            // The level's speaker sounds and music, decoded as Play starts.
            self.audio.begin_level(&self.ed.world);
            let given = self.net.play.given.as_ref();
            self.ed.world.physics_off = !given.map_or(self.ui.settings.prefs.physics, |g| g.physics);
            // The logic's `debug_log` lines go to the console.
            self.ed.world.log_io = true;
            self.ed.world.seeding = given.map_or(self.dice.seeding, |g| fio_dice::Seeding::Fixed(g.seed));
            self.ed.world.play_roll = given.map_or_else(|| self.play_roll(), |g| g.roll);
            let given = given.is_some();
            self.dice.play_starts();
            // A Play the user starts is a new game, where Stop restores the
            // world; one that goes on in another world never is.
            if self.ui.settings.prefs.restore_world || given {
                self.stores = Default::default();
            }
            self.persistence_to_play();
            let stores = self.next_stores.take().filter(|_| !given);
            self.rest_for_play();
            // Play streams the world itself, from all of it.
            self.editor_stream.stop(&mut self.ed.world);
            // (And switches the sections itself.)
            self.ui.sections.stop(&mut self.ed.world);
            self.session = PlaySession::start_with_stores(
                &mut self.ed.world,
                &self.root,
                &mut self.ed.grid_prep,
                self.next_spawn.take().as_deref(),
                stores.as_ref().unwrap_or(&self.stores),
            );
            if given {
                self.given_to_play();
            } else {
                self.sight_to_play();
                self.memory_to_play();
                self.nav_to_play();
                self.stream_play();
            }
            if let Some(s) = self.session.as_mut() {
                s.begins = true;
            }
            if let Some(s) = self.session.as_mut().filter(|_| !given) {
                s.set_camera_mode(self.ui.camera_mode);
                s.gunfire.set_gore_level(self.ui.settings.prefs.gore);
            }
            self.scene
                .sprites
                .keep_bodies(self.ui.settings.prefs.corpses_remain);
            self.ui.status = match &self.session {
                Some(s) => format!("Playing from PlayerStart {:?}", s.start.pos),
                None => "No PlayerStart: place one (right-click a 2D view) to Play".into(),
            };
            self.keys.clear();
            // As Python, Play takes the mouse at once for looking, and the
            // Properties dock shows the console (`_store_and_switch_to_debug_console`).
            self.want_grab = self.session.is_some();
            if self.session.is_some() {
                // Play's opening hint, where `[Display] prompt` puts it.
                let ini = fio_app::settings::read_ini(&fio_app::settings::Settings::default_path(
                    &self.root,
                ));
                let place = fio_app::settings::get_ini(&ini, "Display", "prompt");
                self.key_hud
                    .start(key_hud::PromptPlace::parse(place.as_deref()));
                if let Some(s) = self.session.as_ref() {
                    self.play_hud.start(&ini, s);
                }
            }
            if self.session.is_some() {
                self.tab_before_play = Some(self.ui.console_tab);
                self.ui.console_tab = true;
            }
            // (Last: what it has to say is said over the game.)
            self.give_game_code();
        }
    }

    /// Forget the input Play has not taken in yet (a load replaced the
    /// session it was meant for).
    pub(crate) fn clear_play_input(&mut self) {
        self.mouse = (0.0, 0.0);
        self.shot = false;
        self.slot = None;
        self.game_input.forget();
        self.gui_play.clear();
        self.last = Instant::now();
    }

    /// `_process_sound_queue`: the session's sounds (when `with_session`
    /// and it is here) played, loops mixed for `cam`; what went missing
    /// told to the console.
    /// The frame's sounds, each heard from the nearer of the players' ears.
    fn audio_frame(&mut self, cam: Camera, second: Option<Camera>, with_session: bool) {
        let ear = |c: Camera| fio_app::sound::listener(c.pos, c.forward());
        let ears = [ear(cam), ear(second.unwrap_or(cam))];
        let listeners = &ears[..1 + usize::from(second.is_some())];
        let session = if with_session {
            self.session.as_mut()
        } else {
            None
        };
        self.audio.frame(session, &self.ed.world, listeners);
        for (category, line) in self.audio.messages() {
            if category == "Notice" {
                self.ui.status = line.clone();
            }
            self.ui.console.log(category, line);
        }
        for line in fio_sim::pictures::told() {
            self.ui.console.log("Warning", line);
        }
    }

    /// `_apply_audio_volumes`: `[Audio]`'s volumes, as saved.
    pub(crate) fn apply_audio_volumes(&mut self) {
        let s = &self.ui.settings;
        let (sound, music) = (
            s.audio_volume("sound_volume"),
            s.audio_volume("music_volume"),
        );
        self.audio.set_volumes(sound, music);
    }

    /// Where the arrows on the animated links are (`_animating_links`): they
    /// go 0.9 of a link a second. None: they are off, or in Play.
    fn links_travel(&self) -> Option<f32> {
        let s = &self.ui.settings;
        let on = s.prefs.show_connections
            && s.prefs.animate_connections
            && !self.playing()
            && self.scene.marks.has_io_links();
        let t = fio_app::clock::since(self.underwater_clock);
        on.then(|| (t * 0.9).fract() as f32)
    }

    /// Where the 3D view is seen from: who watches another sees from that
    /// one's camera, not from where they are themselves (the killer they
    /// follow would always face them).
    pub(crate) fn seen_from(&self) -> [f64; 3] {
        if let Some(cam) = self.watching.at().and(self.play_cam) {
            return cam.pos.map(f64::from);
        }
        match self.session.as_ref() {
            Some(s) => s.view().eye.pos,
            None => self.cam.pos.map(f64::from),
        }
    }

    /// Bring the scene's pools up to date from the World's journals and
    /// upload what changed (nothing on an idle frame).
    pub(crate) fn sync_scene(&mut self) {
        if self.owner.away() {
            // The World is on the owner thread (Play's ticks): the scene was
            // brought up to date before it went, and its uploads wait for the
            // renderer, which is home now.
            self.upload_scene();
            return;
        }
        // The editor follows the settings (a new map, or the Settings window).
        self.ed.locked_not_selectable_2d = self.ui.settings.locked_not_selectable_2d;
        // A visgroup or cordon change goes into the map at once.
        if self.ui.view_filters.level_version != self.ui.view_filters_written
            || self.ed.world.groups_stamp() != self.ui.view_filters_stamp
        {
            self.write_view_filters();
        }
        self.look_through_frame();
        if !self.playing() {
            let _stage = fio_prof::tally::within("editor streaming");
            self.editor_stream
                .select(&mut self.ed.world, &self.ed.selection);
            self.editor_stream.frame(
                &mut self.ed.world,
                &fio_geometry::GeoCache::new(),
                self.cam.pos.map(f64::from),
            );
            let sections = &mut self.ui.sections;
            sections.frame(&mut self.ed.world, self.ed.revision);
            sections.refresh(&self.ed.world);
        }
        let stage = fio_prof::tally::within("settings and filters");
        self.scene.set_editing(!self.playing());
        // The view filters apply while editing; Play shows the world as it is.
        let filters = (!self.playing()).then_some(&self.ui.view_filters);
        self.scene.set_filters(filters);
        let display = if self.playing() {
            self.ui.display.in_play()
        } else {
            self.ui.display
        };
        self.scene.set_display(display);
        let tools = &mut self.scene.tools;
        tools.shown = self.session.is_none();
        tools.filled = self.ui.opaque_triggers;
        tools.opacity = self.ui.settings.tool_opacity;
        let prefs = &self.ui.settings.prefs;
        self.scene.set_prefs(
            prefs.sync_selection,
            self.playing() || prefs.hide_hidden_lights,
        );
        // Nodraw faces are drawn while editing and dropped in Play, as
        // Python's renderer does, or by Filter > Nodraw: a uniform, so the
        // mesh is not rewritten either way.
        let hide_nodraw =
            self.playing() || !self.ui.view_filters.shows(fio_app::filters::group::NODRAW);
        let playing = self.playing();
        if let Some(g) = self.gfx.as_mut() {
            g.hide_nodraw = hide_nodraw && display != fio_app::brush_shapes::Display::SolidLit;
            g.display = display;
            g.playing = playing;
        }
        let picked = self.console_pick.as_ref().and_then(|pick| pick.selected);
        let mut selection = self.ed.selection.clone();
        if let Some(target) = picked {
            if !selection.contains(&target) {
                selection.push(target);
            }
        }
        drop(stage);
        self.preview_frame();
        let swapped = self.swap_show();
        let eye = self.seen_from();
        self.scene.sync_bubble(self.session.as_ref(), eye);
        self.scene.sync(&mut self.ed.world, &selection);
        self.scene.entities.set_preview(self.ui.previews.turn());
        // (A lift with a scout on it, while its way is shown.)
        let lifts = self.ui.nav.watch.lifts();
        self.scene.carried_lights = lifts.map_or_else(Vec::new, |l| l.lights());
        match &self.session {
            Some(s) => s.pits(&self.ed.world, &mut self.scene.sprites.pits),
            None => self.scene.sprites.pits.clear(),
        }
        // Play's movers, doors and brush bodies drawn where they are now.
        let runtime = self.session.as_ref().map(|s| s.drawn_runtime());
        self.scene.sync_brush_poses(
            &self.ed.world,
            runtime
                .as_ref()
                .map(|r| r as &dyn fio_physics::MoverRuntime)
                .or(self.ui.drawn_elsewhere()),
        );
        let clock = self.session.as_ref().map(|s| s.render_clock());
        self.scene.sway_cables(clock);
        // The terrains: their chunks built in the background as the camera
        // nears them; with nothing to do, a few compares.
        let seen = self.watching.at().and(self.play_cam);
        let forward = match self.session.as_ref().map(|s| s.view().eye) {
            _ if seen.is_some() => seen.unwrap().forward().map(f64::from),
            Some(fio_sim::session::Eye {
                basis: Some([f, _]),
                ..
            }) => f,
            Some(e) => [
                e.angle.sin() * e.pitch.cos(),
                e.pitch.sin(),
                e.angle.cos() * e.pitch.cos(),
            ],
            None => self.cam.forward().map(f64::from),
        };
        let eye = self.seen_from();
        self.scene.sync_terrain(
            &self.ed.world,
            self.session.as_ref(),
            fio_app::terrain::Eye { pos: eye, forward },
        );
        // Picking leaves out what the filters hide: copied when that changes.
        if self.ui.filtered_seen != Some(self.scene.filtered_version) {
            self.ui.filtered_seen = Some(self.scene.filtered_version);
            // As Python's set_view_filter: the selection is left as it is.
            self.ed.view_hidden = self.scene.filtered.clone();
        }
        // Entities: the rows the things journal named (and Play's running
        // animations), then the sprite instances for this eye; with nothing
        // changed and the eye still, a few compares.
        if let Some(g) = self.gfx.as_mut() {
            g.last_cam = eye;
            g.last_look = Some(forward);
        }
        // Split screen: the same for the second player's.
        let second = self.session.as_ref().filter(|s| s.split());
        self.scene.eye2 = second.map(|s| s.view_of(1).eye.pos);
        self.gui_screens.eye2 = self.scene.eye2;
        // Play's portals, as their views are drawn, and the mirrors it may
        // see; then the entities, as they are seen in them.
        self.scene
            .sync_portals(&self.ed.world, self.session.as_ref());
        self.scene
            .sync_mirrors(eye, self.ui.view_distance.far_plane());
        self.scene
            .sync_entities_picked(&self.ed.world, self.session.as_ref(), eye, picked);
        // The 2D views' icons, wireframes and links, from the same table.
        let eye_on = self.ui.previews.eye.map(fio_world::ObjectRef::Thing);
        self.scene.marks.previews = fio_app::view_marks::Previews {
            sight: eye_on,
            blast: eye_on,
        };
        self.scene.sync_marks(
            &mut self.ed.world,
            &selection,
            self.ui.view_filters.level_version,
        );
        let links = self.ui.settings.prefs.show_connections;
        let faces = self.face_marks();
        self.scene.sync_aids(
            &self.ed.world,
            &fio_app::view_aids::Want {
                playing,
                links,
                // The ground grid (G, the toolbar's Grid 3D).
                grid: (self.ui.ground_grid && self.opts.view_shot.is_none())
                    .then_some((self.ed.grid.size, self.ui.world_size)),
                selection: &selection,
                objects_version: self.scene.objects_version,
                faces,
            },
        );
        let travel = self.links_travel();
        if let Some(g) = self.gfx.as_mut() {
            g.marks.show_links = links;
            g.marks.travel = travel;
        }
        // A scripted run's render clocks are its frames (`fio_app::clock`).
        if self.opts.max_frames.is_some() {
            fio_app::clock::set_scripted(self.frames as f64 * TICK_DT);
        }
        // The Effects: their rows, fires and fireballs, scorch marks, lights.
        self.scene
            .sync_effects(&self.ed.world, self.session.as_ref(), eye);
        // The GIFs on brush faces, by Play's texture clock.
        let texture_clock = self.session.as_ref().map(texture_clock);
        if let Some(t) = self.scene.textures.as_mut() {
            t.animate(texture_clock);
        }
        // The collision overlay: the selected models' (Show) and the
        // console's, built again only when something it draws changed.
        self.sync_collision_overlay();
        let stage = fio_prof::tally::within("hit shapes");
        self.sync_shapes();
        drop(stage);
        self.sync_debug_draw();
        // The GUI screens: the carriers the journals name derived again, a
        // picture baked when its values changed, the aim's hover per frame.
        let gui_eye = match self.session.as_ref() {
            Some(s) if seen.is_none() => s.gui_camera().unwrap_or_else(|| s.view().eye).pos,
            _ => eye,
        };
        let near = self.scene.graphics.gui_distance();
        let now = match self.session.as_ref() {
            Some(s) => s.render_clock(),
            None => self.scene.effects.editor_clock(),
        };
        let _stage = fio_prof::tally::within("gui screens: pose");
        self.gui_screens.pose(&self.ed.world, &self.scene.entities);
        self.gui_screens.sync_with(
            &mut self.ed.world,
            self.session.as_mut(),
            self.ui.drawn_elsewhere(),
            gui_eye,
            near,
            now,
        );
        // The light the emissive brushes and screens give, GIFs by the
        // clock Play's texture lights keep (their first frame in the editor).
        let clock = self
            .session
            .as_ref()
            .map_or(0.0, |s| s.texture_lights.clock);
        let runtime = self.session.as_ref().map(|s| s.drawn_runtime());
        self.scene.aux_lights.sync(
            &self.root,
            &mut self.ed.world,
            runtime
                .as_ref()
                .map(|r| r as &dyn fio_physics::MoverRuntime)
                .or(self.ui.drawn_elsewhere()),
            &self.gui_screens.emitters,
            self.gui_screens.emitters_version,
            clock,
        );
        // The light the portals give.
        (self.scene).sync_portal_lights(self.session.as_ref(), eye);
        let ahead = self.gfx.as_ref().and_then(|g| g.last_look);
        let ahead = ahead.unwrap_or_default();
        (self.scene).sync_muzzle_lights(&self.ed.world, self.session.as_ref(), eye, ahead);
        // The 3D view's finish: the map's HD look, or in Play the sky
        // cycle's moment (two compares unless one of them changed).
        self.scene.sync_look(&self.ed.world, self.session.as_ref());
        self.sync_map_ambient();
        self.scene.sync_radiosity(&self.ed.world);
        // The sky panorama: the map's, or the sky cycle's, faded (sky.rs).
        self.scene.sync_sky(&self.ed.world, self.session.as_ref());
        self.swap_seen(swapped);
        self.upload_scene();
    }

    /// Upload what the scene and the GUI screens changed, if the renderer is
    /// home (in Play the scene is synced before the renderer comes back, so
    /// the frame's second call does it). Pending uploads include the first
    /// build, which may predate the renderer; with nothing pending this is a
    /// few flag checks.
    fn upload_scene(&mut self) {
        // View > HD preview off: the editor's view is lit simply, Play's not.
        let shown = match self.lighting {
            fio_app::quality::Lighting::Full
                if !self.ui.hd_preview && self.session.is_none() =>
            {
                fio_app::quality::Lighting::Simple
            }
            r => r,
        };
        self.page.form.classic = shown == fio_app::quality::Lighting::Simple;
        if let Some(g) = self.gfx.as_mut().filter(|g| g.wanted() != shown) {
            // (One that has failed says so first.)
            if g.news.is_none() {
                g.set_lighting(shown);
            }
        }
        if let Some(mut g) = self.gfx.take() {
            g.apply(&mut self.scene);
            g.apply_gui(&mut self.gui_screens);
            self.gfx = Some(g);
        }
        if let Some(news) = self.gfx.as_mut().and_then(|g| g.news.take()) {
            self.hear_of_advanced(news);
        }
    }

    /// `--bench`: the 3D view from `n` cameras turning a full circle (and
    /// pitching gently) about the start camera; prints min / median / p95 /
    /// mean frame times, and writes the last frame with `--screenshot`.
    fn run_bench(&mut self, n: u32, w: u32, h: u32) {
        let [w, h] = self.scene.graphics.drawn_size([w, h]);
        let Some(g) = self.gfx.as_mut() else { return };
        let info = &g.adapter_info;
        println!(
            "fio-app: bench on {} ({:?}, {:?}), renderer {}",
            info.name,
            info.device_type,
            info.backend,
            g.lighting().name()
        );
        let n = n.max(1);
        let cams: Vec<gfx::Camera> = (0..n)
            .map(|i| {
                let t = i as f32 / n as f32;
                let mut c = self.cam;
                c.yaw += t * std::f32::consts::TAU;
                c.pitch += 0.25 * (t * std::f32::consts::TAU * 2.0).sin();
                c
            })
            .collect();
        // One warm-up frame (pipeline and texture residency).
        g.bench_3d(&cams[..1], w, h, false);
        let (mut times, shot) = g.bench_3d(&cams, w, h, self.opts.screenshot.is_some());
        let taken = g.lights_taken();
        let mean = times.iter().sum::<f64>() / times.len() as f64;
        times.sort_by(|a, b| a.total_cmp(b));
        let pick = |q: f64| times[((times.len() - 1) as f64 * q).round() as usize];
        println!(
            "fio-app: bench {n} frames at {w}x{h}, {} triangles, {} lights: min {:.2} ms, median {:.2} ms, p95 {:.2} ms, mean {:.2} ms, p99 {:.2} ms, worst {:.2} ms",
            self.scene.triangle_count(),
            self.scene.lights.len().min(taken),
            pick(0.0),
            pick(0.5),
            pick(0.95),
            mean,
            pick(0.99),
            pick(1.0)
        );
        if let (Some(c), Some(p)) = (shot, &self.opts.screenshot) {
            match c.write_ppm(p) {
                Ok(()) => println!("fio-app: last bench frame written to {}", p.display()),
                Err(e) => eprintln!("fio-app: screenshot {}: {e}", p.display()),
            }
        }
    }

    fn redraw(&mut self, el: &ActiveEventLoop) {
        let Some(window) = self.window.clone() else {
            return;
        };
        if self.ended.is_some() {
            return self.end_shown(el, None);
        }
        if let Some(o) = self.suite.take() {
            self.render_home();
            self.sync_scene();
            self.run_suite(el, o);
            return;
        }
        if let Some((n, w, h)) = self.opts.bench {
            self.render_home();
            self.sync_scene();
            match self.opts.bench_rows.take() {
                Some(keys) => self.run_bench_rows(&keys, n, [w, h]),
                None => self.run_bench(n, w, h),
            }
            el.exit();
            return;
        }
        fio_prof::scope!("frame");
        #[cfg(target_os = "macos")]
        self.native_menus_frame();
        self.answer_asked();
        let now = Instant::now();
        self.audit_input();
        let elapsed = (now - self.last).as_secs_f64();
        self.last = now;
        self.ui.frame_ms = elapsed * 1000.0;
        if self.looking() {
            self.editor_look_move(elapsed.min(0.1) as f32);
        }
        self.poll_loading();
        self.poll_game_code();
        self.settle_kiosk();
        // A scripted run waits for its saves, to be the same every time.
        self.poll_saves(self.opts.max_frames.is_some());
        // Play (the pause menu stops the world and banks none of its time)
        // publishes inside `play_frame`; the editor syncs here.
        if self.playing() {
            self.play_frame(elapsed);
        } else {
            self.sync_scene();
            self.drain_load_notices();
            self.drain_missing();
            self.pruning_said();
            // Python processes the sound queue in Edit too: tracked loops
            // and the preview.
            self.audio_frame(self.cam, None, false);
        }
        self.drain_scan(false);
        self.screenshots_step();
        self.ui.jobs.clear();
        self.ui.dt = elapsed.min(0.1) as f32;
        let ctx = self.egui_ctx.clone();
        // Settings > UI scale and High DPI scaling, from this frame on.
        let zoom = self.ui.settings.prefs.zoom(window.scale_factor() as f32);
        if ctx.zoom_factor() != zoom {
            ctx.set_zoom_factor(zoom);
        }
        let input = self
            .egui_state
            .as_mut()
            .expect("egui state")
            .take_egui_input(&window);
        let ui_span = fio_prof::Scope::new("ui");
        let mut full = ctx.run_ui(input, |ui| {
            self.claim_panels(ui.ctx());
            self.console_log.watch_letters(ui.ctx());
            // (Its clock starts when the splash has gone.)
            self.ui.grey = if self.playing() {
                self.grey = Default::default();
                0.0
            } else if self.splash.is_some() {
                f32::from(u8::from(self.grey != Default::default()))
            } else {
                self.grey.amount(now)
            };
            if let Some(next) = self.grey.next(now) {
                ui.ctx().request_repaint_after(next);
            }
            self.draw_ui(ui);
            self.draw_curtain(ui.ctx());
            self.loading_panel(ui.ctx());
            self.console_log.watch_letters(ui.ctx());
        });
        drop(ui_span);
        self.update_title(&window);
        if self.opts.max_frames.is_none() && self.opts.bench.is_none() && self.suite.is_none() {
            self.keep_strip_room(&window, &ctx);
        }
        let mut textures = std::mem::take(&mut full.textures_delta);
        self.egui_state
            .as_mut()
            .unwrap()
            .handle_platform_output(&window, full.platform_output);
        self.sync_pointing();
        if self.want_grab {
            self.want_grab = false;
            self.grab(true);
        }
        if self.ui.quit {
            self.close_down();
            textures.clear();
            el.exit();
            return;
        }
        let mut jobs = None;
        if !self.panels.is_empty() || !self.ui.docks.outside().is_empty() {
            jobs = Some(ctx.tessellate(std::mem::take(&mut full.shapes), full.pixels_per_point));
        }
        let (panels, panels_wait) = self.draw_panels(el);
        // This frame's edits go to the World's owner, applied there while
        // this thread tessellates and takes the renderer back.
        self.send_edits();
        let jobs = jobs.unwrap_or_else(|| {
            fio_prof::scope!("tessellate");
            ctx.tessellate(full.shapes, full.pixels_per_point)
        });
        // Everything up to here ran while the render thread drew the last
        // frame; the renderer comes back now, for this frame's uploads.
        self.render_home();
        // The card's own callbacks may have been heard from.
        if let Some(why) = self.gfx.as_ref().and_then(|g| g.trouble.said()) {
            self.graphics_again(&why);
            if self.ended.is_some() {
                return self.end_shown(el, None);
            }
        }
        // The edits come home (Play's ticks stay out until the next frame).
        if !self.away_play {
            self.sim_home();
        }
        // Edits made by this frame's UI reach the GPU in the same frame.
        self.sync_scene();
        let cam = match self.play_cam.filter(|_| self.playing()) {
            Some(c) => c,
            None => self.preview_camera(self.cam),
        };
        // Big World's horizon follows the session.
        self.sync_view_limit();
        if let (Some(g), Some(f), 0) = (&self.gfx, &self.opts.film, self.frames % 2) {
            use std::io::Write;
            // The view as drawn by the frame before.
            if let (Some(c), true) = (g.read_target(0), self.frames > 0) {
                if let Err(e) = f.borrow_mut().write_all(&c.ppm()) {
                    eprintln!("fio-app: --film: {e}");
                }
            }
        }
        self.frames += 1;
        if let (Some(g), Some(_)) = (&self.gfx, self.opts.max_frames) {
            self.uploads.push(g.queue.take_counts());
        }
        let last = self.opts.max_frames.is_some_and(|n| self.frames >= n);
        let mut views = std::mem::take(&mut self.ui.jobs);
        if self.ui.scene_visible {
            views.push(ViewJob::D3(cam));
            if let Some(two) = self.split.shown.as_ref().filter(|_| self.playing()) {
                views.push(ViewJob::Second(two.cam));
            }
        }
        let generation = self.scene.generation;
        let mut capture = None;
        // Advanced's material maps still arriving: keep drawing.
        let mut materials_loading = false;
        if let Some(mut g) = self.gfx.take() {
            for (drops, lens) in g.lens_drops.iter_mut().zip([&self.lens, &self.split.lens]) {
                drops.clear();
                if self.scene.graphics.on(Knob::LensWater) {
                    drops.extend(lens.rows());
                }
            }
            // ... or its exposure easing toward the view's openness, or it is
            // itself still being made.
            materials_loading = g.materials_loading() || g.animating() || g.probes.waiting();
            self.ui.uploaded = std::mem::take(&mut g.uploaded_last);
            self.ui.views_drawn = g.views_drawn_last;
            self.ask_figures(&mut g);
            let shot = self.screenshot_sent(full.pixels_per_point);
            let frame = render_thread::FrameJob {
                views,
                sizes: {
                    // The 3D views at the render scale; what shows them fits
                    // them to their place.
                    let mut sizes = std::mem::take(&mut self.view_sizes);
                    for slot in [0, gfx::SECOND_SLOT] {
                        sizes[slot] = sizes[slot].map(|s| self.scene.graphics.drawn_size(s));
                    }
                    sizes
                },
                generation,
                prims: jobs,
                textures: std::mem::take(&mut textures),
                ppp: full.pixels_per_point,
                capture: last || shot,
                grey: (self.ui.grey > 0.0).then(|| {
                    // Play and the dialogs open over it all.
                    let k = full.pixels_per_point;
                    let rects = std::iter::once(self.ui.play_at)
                        .chain(crate::qt::dialogs_shown(&self.egui_ctx));
                    let mut keep = [[0.0; 4]; fio_app::grey_start::KEPT];
                    for (to, r) in keep.iter_mut().zip(rects) {
                        *to = [r.left() * k, r.top() * k, r.right() * k, r.bottom() * k];
                    }
                    fio_app::grey_start::Grey {
                        amount: self.ui.grey,
                        keep,
                    }
                }),
                panels,
            };
            if self.frames == 2 {
                gfx_start::rest(&g);
            }
            self.last_views.clone_from(&frame.views);
            self.frame_sent(now);
            self.render.send(g, frame);
            if self.frames > 1 && self.splash.take().is_some() {
                // The keyboard was the splash's.
                window.focus_window();
            }
            if self.splash.is_none() && self.loading.is_none() {
                self.load_rest();
            }
            self.rest_has_come();
            if last {
                capture = self.render_home();
            }
        }
        textures.clear(); // no-op unless there was no renderer
        if last {
            if let Some(c) = &capture {
                let (colours, frac) = c.stats();
                println!(
                    "fio-app: readback {}x{}: {colours} unique colours, {:.1}% pixels differ from corner pixel",
                    c.width,
                    c.height,
                    frac * 100.0
                );
                if let Some(p) = &self.opts.screenshot {
                    match c.write_ppm(p) {
                        Ok(()) => println!("fio-app: screenshot written to {}", p.display()),
                        Err(e) => eprintln!("fio-app: screenshot {}: {e}", p.display()),
                    }
                }
            }
            self.sim_home();
            if let Some(p) = self.opts.debug_tables.clone() {
                match self.export_debug_tables(&p) {
                    Ok(n) => println!(
                        "fio-app: debug tables written to {} ({n} bytes)",
                        p.display()
                    ),
                    Err(e) => eprintln!("fio-app: debug tables export: {e}"),
                }
            }
            if let Some(s) = &self.session {
                report(s, "final");
                if let Some(c) = s.paging(&self.ed.world) {
                    println!(
                        "fio-app: disk streaming: {} records away now, {} out and {} back so far, {} waited for, file {} bytes",
                        c.away, c.out, c.back, c.waits, c.file
                    );
                }
                println!(
                    "fio-app: {} ticks ran on the simulation thread",
                    self.sim_ticks
                );
            }
            if let (Some(g), Some(p)) = (&self.gfx, &self.opts.view_shot) {
                match g.read_target(0).map(|c| c.write_ppm(p)) {
                    Some(Ok(())) => println!("fio-app: 3D view written to {}", p.display()),
                    Some(Err(e)) => eprintln!("fio-app: view shot {}: {e}", p.display()),
                    None => eprintln!("fio-app: view shot: no 3D view"),
                }
            }
            if let Some(g) = &self.gfx {
                let (w, drawn) = (g.view_work, g.figures.picture(0));
                println!(
                    "fio-app: last 3D view: {} render passes, {} draws, {} colour copies, {} depth copies, {} hooks",
                    drawn.passes, drawn.draws, w.colour_copies, w.depth_copies, w.hooks
                );
                // (Models, mostly: the brushes' are the card's culling's.)
                println!(
                    "fio-app: last 3D view: {} triangles in the draws the CPU wrote",
                    drawn.tris
                );
                // (The first frames fill the tables.)
                if let Some(c) = self.uploads.get(5..).filter(|c| !c.is_empty()) {
                    println!("fio-app: {}", crate::uploads::told(c));
                }
                if let Some(t) = &self.scene.textures {
                    let ([_, small], [made, maps_made]) =
                        (<[usize; 2]>::from(t.how_many()), g.texture_bytes());
                    let ([textures, maps], maps_small) = (t.held(), t.maps_use.1);
                    let mb = |b: u64| b as f64 / fio_app::texture_budget::MB as f64;
                    println!(
                        "fio-app: textures: {:.1} MB used, {:.1} allocated, {small} of {} shrunk, {:.1} at their own sizes; material maps: {:.1} used, {:.1} allocated, {maps_small} shrunk",
                        mb(textures), mb(made), t.how_many().0, mb(t.places.wanted()), mb(maps), mb(maps_made)
                    );
                }
            }
            println!("fio-app: rendered {} frames, exiting", self.frames);
            el.exit();
            return;
        }
        if self.audit_frame(el, now) {
            return;
        }
        let sysmon_wait = self.sysmon_wait();
        let again = self.playing()
            || self.links_travel().is_some()
            || self.looking()
            || self.scene.textures.as_ref().is_some_and(|t| t.loading())
            || self.scene.models.as_ref().is_some_and(|m| m.cache.loading())
            || materials_loading
            // Terrain is being built, or its grass sways.
            || self.scene.terrain.loading()
            || self.scene.terrain.animating
            || self.scene.sky.animating()
            // Water and fog volumes move with their clock while drawn.
            || !self.scene.see_through.water.is_empty()
            || !self.scene.see_through.fog.is_empty()
            || self.pause_fx.fading()
            || self.saves.busy()
            // An Effect animates (a fire, a fireball, particles).
            || self.scene.effects.animating
            // A mover, door or model previews its motion.
            || self.ui.previews.running()
            || self.ui.through.is_some()
            // A GIF plays on a GUI screen.
            || self.gui_screens.animating
            || self.scene.aux_lights.measuring()
            || self.opts.max_frames.is_some()
            || self.ui.flying
            || panels_wait.is_zero()
            || sysmon_wait.is_zero()
            || full
                .viewport_output
                .get(&egui::ViewportId::ROOT)
                .is_some_and(|v| v.repaint_delay.is_zero());
        if again {
            window.request_redraw();
        } else {
            self.tools.rest = true;
            // What to wake for (`new_events`), rather than draw every display
            // refresh: the UI's own time (a console toast about to fade).
            let ui = full
                .viewport_output
                .get(&egui::ViewportId::ROOT)
                .map(|v| v.repaint_delay.min(panels_wait).min(sysmon_wait))
                .filter(|d| *d < std::time::Duration::from_secs(3600));
            if let Some(next) = ui {
                el.set_control_flow(ControlFlow::WaitUntil(now + next));
            }
        }
    }
}

impl ApplicationHandler for App {
    /// Ended by the system (a Mac's Quit): what Exit writes is written.
    fn exiting(&mut self, _: &ActiveEventLoop) {
        if fio_app::platform::quitting() {
            self.close_down();
        }
    }

    /// The wake `redraw` asked for (a toast about to fade): draw, then
    /// wait for events again.
    fn new_events(&mut self, el: &ActiveEventLoop, cause: winit::event::StartCause) {
        if let winit::event::StartCause::ResumeTimeReached { .. } = cause {
            el.set_control_flow(ControlFlow::Wait);
            self.request_redraw();
        }
    }

    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("Fio")
            .with_theme(Some(Theme::Dark))
            .with_window_icon(window_icon(&self.root))
            .with_inner_size(winit::dpi::LogicalSize::new(1280.0, 800.0));
        // Where it was left; at first the whole screen (`showMaximized`).
        let scripted = self.scripted();
        let attrs = if scripted {
            attrs
        } else {
            crate::main_window::apply(attrs, el, &self.ui.settings.read_text())
        };
        let window = Arc::new(el.create_window(attrs).expect("create window"));
        #[cfg(target_os = "macos")]
        self.install_native_menus(window.clone());
        if let Some(s) = &mut self.splash {
            s.progress(86, "Starting the graphics card");
        }
        let mut gfx = match gfx_start::finish(self.start.take(), &window) {
            Ok(gfx) => gfx,
            Err(why) => {
                self.no_graphics(&why);
                return self.end_shown(el, None);
            }
        };
        if let Some(s) = &mut self.splash {
            s.progress(
                92,
                &format!("Preparing the renderer on {}", gfx.adapter_info.name),
            );
        }
        // (What the machine is, first: the Automatics and the textures' budget
        // follow from it.)
        let text = self.ui.settings.drawn_text();
        let machine = fio_app::machine::opened(&gfx.adapter_info);
        self.ui.settings.read_graphics();
        let lighting = fio_app::quality::possible(self.ui.settings.graphics.lighting());
        let wanted = self.ui.settings.edges();
        let antialias = self.fit_gfx(&mut gfx, lighting);
        let max_tex = gfx.device.limits().max_texture_dimension_2d as usize;
        self.egui_state = Some(egui_winit::State::new(
            self.egui_ctx.clone(),
            egui::ViewportId::ROOT,
            &window,
            Some(window.scale_factor() as f32),
            Some(Theme::Dark),
            Some(max_tex),
        ));
        let budget = Budget::new(&text, &gfx.adapter_info);
        let found = format!("{machine}. {}", budget.line());
        self.start_banner(&gfx.adapter_info, found);
        if antialias != wanted {
            self.log("Warning", antialias.instead_of(wanted));
        }
        if let Some(t) = self.scene.textures.as_mut() {
            t.set_budget(budget);
        }
        if let Some(s) = &mut self.splash {
            s.progress(97, "Sending the pictures to the graphics card");
        }
        self.gfx = Some(gfx);
        window.request_redraw();
        let wake = window.clone();
        fio_app::platform::wake_with(move || wake.request_redraw());
        self.window = Some(window);
        self.last = Instant::now();
        if std::mem::take(&mut self.kiosk.at_start) {
            self.enter_kiosk();
        }
        if let Some((path, way)) = self.package_at_start.take() {
            self.kiosk.way = Some(way);
            self.open_asked(path);
        }
    }

    fn device_event(&mut self, _: &ActiveEventLoop, _: DeviceId, ev: DeviceEvent) {
        if let DeviceEvent::MouseMotion { delta: (dx, dy) } = ev {
            self.raw_motion = true;
            self.look_delta(dx, dy);
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, id: WindowId, ev: WindowEvent) {
        if self.ended.is_some() {
            return self.end_shown(el, Some(&ev));
        }
        // (The splash's window has events too.)
        let panel = self.panels.iter().position(|p| p.window.id() == id);
        let Some(window) = panel
            .map(|i| self.panels[i].window.clone())
            .or(self.window.clone())
            .filter(|w| w.id() == id)
        else {
            return;
        };
        if self.loading_takes(&ev) {
            return;
        }
        if panel.is_some_and(|i| self.panel_event(i, &ev)) {
            return;
        }
        // Keys the app takes before egui: Play's Esc and pause-menu keys,
        // Z (editor look) and Esc ending it.
        if let WindowEvent::KeyboardInput { event, .. } = &ev {
            // The key below Escape toggles the console in both modes, and is
            // never typed into a field (`ConsoleShortcutFilter`).
            if console_ui::is_console_key(event) && self.pause.is_none() {
                if event.state == ElementState::Pressed && !event.repeat {
                    self.toggle_console();
                }
                window.request_redraw();
                return;
            }
            if let PhysicalKey::Code(k) = event.physical_key {
                let what = game_input::Press::Key(k);
                if event.state == ElementState::Released {
                    self.game_release(what);
                } else if self.game_press(what, event.repeat) {
                    window.request_redraw();
                    return;
                }
                if event.state == ElementState::Pressed && self.app_key(k, event.repeat) {
                    window.request_redraw();
                    return;
                }
            }
        }
        if let WindowEvent::MouseInput { state, button, .. } = &ev {
            let what = game_input::Press::Mouse(*button);
            match state {
                ElementState::Pressed => _ = self.game_press(what, false),
                ElementState::Released => self.game_release(what),
            }
        }
        if let WindowEvent::ModifiersChanged(m) = &ev {
            self.mods = m.state();
        }
        // While the mouse is taken for looking, the game (or the editor's
        // look) gets the input, not egui: no hover, clicks or keys reach
        // the panels under the hidden cursor. A button's release always
        // does (egui saw its press), and in the editor's look so does a key
        // that does not drive the camera (Ctrl+S still saves).
        let play_look = self.playing()
            && (self.grabbed || self.pointing && self.on_play_view())
            && self.pause.is_none();
        let edit_look = self.looking();
        let to_egui = match &ev {
            WindowEvent::MouseInput {
                state: ElementState::Released,
                ..
            } => true,
            WindowEvent::KeyboardInput { event, .. } => {
                let drive = matches!(event.physical_key, PhysicalKey::Code(k) if play_ui::drive_key(k))
                    && (self.mods.is_empty() || self.mods == ModifiersState::SHIFT);
                if self.pause.is_some() {
                    // Every key is the menu's while it is open.
                    event.state == ElementState::Released
                } else if play_look {
                    false
                } else if edit_look {
                    !drive
                } else {
                    true
                }
            }
            WindowEvent::CursorMoved { .. }
            | WindowEvent::MouseInput { .. }
            | WindowEvent::MouseWheel { .. }
            | WindowEvent::Ime(_) => !(play_look || edit_look),
            _ => true,
        };
        if to_egui {
            let state = match panel {
                Some(i) => self.panels.get_mut(i).map(|p| &mut p.state),
                None => self.egui_state.as_mut(),
            };
            if let Some(st) = state {
                let r = st.on_window_event(&window, &ev);
                if r.repaint {
                    window.request_redraw();
                }
            }
        }
        match ev {
            // Closing the game's window asks, as the pause menu's Quit does.
            WindowEvent::CloseRequested if self.kiosk.on && self.playing() => {
                self.ask_quit_game();
                window.request_redraw();
            }
            WindowEvent::CloseRequested => {
                // As Python's closeEvent: unsaved changes ask first; the
                // layout is saved when the frame sees `quit`.
                self.request_close();
                window.request_redraw();
            }
            WindowEvent::DroppedFile(path) => {
                self.open_asked(path);
                window.request_redraw();
            }
            WindowEvent::Resized(s) => {
                if let Some(g) = self.gfx_home() {
                    g.resize(s.width, s.height);
                }
                window.request_redraw();
            }
            WindowEvent::Focused(false) => {
                // Released on any focus loss; Play takes it back on return.
                self.keys.clear();
                self.attacks = false;
                self.game_input.let_go();
                if self.looking() {
                    self.stop_look();
                } else {
                    self.grab(false);
                }
            }
            WindowEvent::Focused(true) => {
                if self.playing() && self.pause.is_none() && !self.typing_over_play() {
                    self.want_grab = true;
                    window.request_redraw();
                }
            }
            WindowEvent::MouseInput {
                state: ElementState::Released,
                button: winit::event::MouseButton::Left,
                ..
            } => (self.gui_play.held, self.attacks) = (false, false),
            // Play's fire button (Python's `mousePressEvent` in play): kept
            // for the next frame, where `PlaySession::click` judges it
            // against the session as its latest tick left it (Python's view
            // reads the published frame): it goes in while a GUI screen is
            // focused (or zoomed), a body is held (thrown: a deviation, see
            // `click`), or the weapon in hand is `shot_ready`; otherwise it
            // is dropped, so clicks never wait behind a cooldown. The tick
            // then gives it to the screen, the held body or the weapon.
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: winit::event::MouseButton::Left,
                ..
            } if play_look => {
                // A dead player's click does nothing (`mousePressEvent`).
                if !self.hud_click()
                    && (!self.play_hud.state.dead
                        || self.gui_play.points()
                        || self.watching.dying())
                {
                    (self.shot, self.attacks) = (true, true);
                    self.gui_play.held = self.pointing;
                }
                window.request_redraw();
            }
            // Play's use button. It is edge-triggered, so holding RMB does
            // not repeatedly activate a nearby object.
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: winit::event::MouseButton::Right,
                ..
            } if play_look => {
                self.press_use();
                window.request_redraw();
            }
            WindowEvent::MouseInput {
                state: ElementState::Released,
                button: winit::event::MouseButton::Right,
                ..
            } => {
                if self.rmb_look {
                    self.rmb_look = false;
                    self.sync_look();
                }
            }
            // The wheel is for the game's own menu while that is up.
            WindowEvent::MouseWheel { delta, .. } if play_look => {
                let notches = match delta {
                    winit::event::MouseScrollDelta::LineDelta(_, y) => y,
                    winit::event::MouseScrollDelta::PixelDelta(by) => {
                        (by.y / window.scale_factor()) as f32 / 50.0
                    }
                };
                if self.gui_play.scroll(notches) {
                    window.request_redraw();
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.point(position);
                // No raw motion on this platform: look by re-centring the
                // cursor (as Python's polling does) while the mouse is taken.
                if !self.raw_motion && self.grabbed && (play_look || edit_look) {
                    let size = window.inner_size();
                    let c = winit::dpi::PhysicalPosition::new(
                        size.width as f64 / 2.0,
                        size.height as f64 / 2.0,
                    );
                    let (dx, dy) = (position.x - c.x, position.y - c.y);
                    if dx != 0.0 || dy != 0.0 {
                        let _ = window.set_cursor_position(c);
                        self.look_delta(dx, dy);
                    }
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if let PhysicalKey::Code(k) = event.physical_key {
                    if event.state == ElementState::Pressed {
                        if play_look && self.gui_key(k, event.repeat) {
                            window.request_redraw();
                            return;
                        }
                        if play_look && !event.repeat && self.gui_play.key(k) {
                            // Tab (leave a zoomed screen); right mouse handles use.
                        }
                        if play_look && !event.repeat && self.play_setting_key(k) {
                            // (One of `[Shortcuts]`: done.)
                            window.request_redraw();
                        } else if play_look && self.second_key(k, event.repeat) {
                            window.request_redraw();
                        } else if play_look && !event.repeat && self.play_binding(k) {
                            // One of the user's own keys (`bind`).
                            window.request_redraw();
                        } else if play_look || edit_look {
                            self.keys.insert(k);
                        }
                    } else {
                        self.keys.remove(&k);
                    }
                }
            }
            WindowEvent::RedrawRequested => {
                if !self.too_soon(el) {
                    self.redraw(el);
                }
            }
            _ => {}
        }
    }
}

impl App {
    /// Whether the frame rate limit (Settings > Advanced) has this picture
    /// wait; the loop wakes when it is due (`new_events`). A script's and a
    /// benchmark's never do.
    fn too_soon(&self, el: &ActiveEventLoop) -> bool {
        let Some(least) = self.scene.graphics.frame_time() else {
            return false;
        };
        let measured = self.opts.max_frames.is_some() || self.opts.bench.is_some();
        let due = self.last + least;
        if measured || self.suite.is_some() || self.audit.is_some() || Instant::now() >= due {
            return false;
        }
        el.set_control_flow(ControlFlow::WaitUntil(due));
        true
    }

    /// A key press the app handles before egui; true when it was used.
    fn app_key(&mut self, k: KeyCode, repeat: bool) -> bool {
        if self.playing() && self.ui.console_overlay {
            if k == KeyCode::Escape {
                self.close_console_overlay();
                return true;
            }
            return false;
        }
        if self.playing() && self.typing_over_play() {
            // (Networking, or its question to a package.)
            if k == KeyCode::Escape {
                match self.net.open {
                    true => self.close_networking(),
                    false => self.answer_network(None),
                }
                return true;
            }
            return false;
        }
        if self.playing() {
            if k == KeyCode::Escape && self.console_pick.is_some() {
                self.cancel_console_pick();
                return true;
            }
            // Escape hides the GUI on the screen that has the pointer.
            let free = self.pause.is_none() && self.play_hud.state.level_complete.is_none();
            if k == KeyCode::Escape && !repeat && free {
                // With Shift it is Fio's own menu even then. A game's menu
                // comes back by the row it has there (the owner, 2026-12-30:
                // never both at once).
                if self.mods.shift_key() {
                    self.open_pause();
                    return true;
                }
                if self.gui_play.close() {
                    return true;
                }
            }
            return self.hud_key(k, repeat)
                || self.pause_key(k, repeat)
                || self.play_function_key(k, repeat)
                || self.nav_show_key(k, repeat);
        }
        if self.looking() && k == KeyCode::Escape {
            self.stop_look();
            return true;
        }
        // Z (no modifiers) latches editor mouse look on or off, unless a
        // text field has the keyboard.
        if k == KeyCode::KeyZ && self.mods.is_empty() {
            if self.looking() || !self.egui_ctx.egui_wants_keyboard_input() {
                if !repeat {
                    self.set_freelook(!self.freelook);
                }
                return true;
            }
        }
        false
    }
}

/// The app's icon (`assets/icon.ico`), for the window's bar and the taskbar.
fn window_icon(root: &std::path::Path) -> Option<winit::window::Icon> {
    let bytes = fio_sim::assets::Assets::new(root).bytes("assets/icon.ico")?;
    let image = fio_sim::pictures::load(&bytes).ok()?.to_rgba8();
    let (w, h) = image.dimensions();
    winit::window::Icon::from_rgba(image.into_raw(), w, h).ok()
}

impl App {
    /// The console's start-up banner (`register_all_input_handlers`), its
    /// last lines the graphics driver's (Python's: OpenGL's) and what was
    /// `found`: the machine, and what textures may take of its memory.
    fn start_banner(&mut self, gpu: &wgpu::AdapterInfo, found: String) {
        let version = fio_app::user_paths::version();
        let version = version.trim_start_matches("version ");
        let driver = [&gpu.driver, &gpu.driver_info].map(|s| s.trim()).join(" ");
        println!("fio-app: {found}");
        let lines = vec![
            "https://github.com/vicioussquid/Fio".into(),
            "Type 'help' to see all available commands".into(),
            format!("{} | {} | {}", gpu.backend, gpu.name, driver.trim()),
            found,
        ];
        self.ui
            .console
            .group("Info", format!("Fio version {version}"), lines);
    }

    /// Play's function keys (`QtGameView.keyPressEvent`; those of
    /// `[Shortcuts]`: `play_setting_key`), whether the mouse
    /// is taken or not. True when the key was used.
    fn play_function_key(&mut self, k: KeyCode, repeat: bool) -> bool {
        // (While navigation is being recorded, its keys come first.)
        if self.mods.is_empty() && self.nav_play_key(k, repeat) {
            return true;
        }
        // F11, or the key Settings > Shortcuts gives it.
        if self
            .press_names(k)
            .contains(&self.ui.settings.prefs.keys.cycle_renderer)
        {
            if !repeat {
                self.cycle_quality();
            }
            return true;
        }
        if !self.mods.is_empty() {
            return false;
        }
        match k {
            KeyCode::F1 if !repeat => self.toggle_kiosk(),
            KeyCode::F6 if !repeat => self.toggle_model_collision(),
            KeyCode::F7 if !repeat => self.toggle_monster_debug(),
            KeyCode::F9 if !repeat => self.toggle_split_screen(),
            KeyCode::F1 | KeyCode::F6 | KeyCode::F7 | KeyCode::F9 => {}
            _ => return false,
        }
        self.request_redraw();
        true
    }

    /// `world_paused`: Play stands still (the pause menu, a console pick, a
    /// level being read).
    pub(crate) fn world_paused(&self) -> bool {
        // (Nobody stops the others' world for a menu of their own.)
        let own = self.pause.is_some() || self.console_pick.is_some();
        own && !self.shares_play()
            || self.play_awaits()
            || self.load_pending()
            || self.loading.is_some()
    }

    /// F6: the scenery models are solid, or not (`toggle_model_collision`).
    fn toggle_model_collision(&mut self) {
        if self.not_while_shared() {
            return;
        }
        self.whole_world();
        let Some(s) = self.session.as_mut() else {
            return;
        };
        let on = s.toggle_model_collision(&mut self.ed.world);
        let text = format!("Model Collision: {}", if on { "ON" } else { "OFF" });
        self.play_toast(text);
    }

    /// `show_toast` in Play: the console, and the view's message line (the
    /// status bar is out of sight in kiosk mode).
    pub(crate) fn play_toast(&mut self, text: String) {
        self.ui
            .console
            .toast(ToastLevel::Info, text.clone(), Some("Play"));
        let now = self.play_hud.now();
        self.play_hud.messages.show(1, &text, now);
        self.ui.status = text;
    }
}

/// The camera the player at `place` sees through: a zoomed GUI screen's, or
/// their own (a cinematic's shot, a dolly zoom).
fn play_camera_of(s: &PlaySession, place: usize) -> Camera {
    let zoomed = s.gui_camera_of(place);
    let mut cam = camera_from_eye(&zoomed.unwrap_or_else(|| s.view_of(place).eye));
    if zoomed.is_none() {
        cam.fov_y = s.view_fov_of(place) as f32;
    }
    let camera = &s.players[place].camera;
    if camera.mode() == CameraMode::Overhead && !camera.changing() && !s.cutscene.takes_view() {
        // Nothing is near a camera so high: a further near plane tells
        // surfaces at the ground apart (Python's `_near`).
        cam.near = (s.overhead_height() * 0.1).max(1.0) as f32;
    }
    cam
}

/// The colour of the water `p`'s eye is under.
fn water_tint(p: &fio_physics::Player) -> [f64; 3] {
    match p.water_tint[..] {
        [r, g, b, ..] => [r, g, b],
        _ => [0.0, 0.4, 0.6],
    }
}

fn report(s: &PlaySession, label: &str) {
    let p = &s.players.body;
    println!(
        "fio-app: player {label}: tick {} pos ({:.2}, {:.2}, {:.2}) feet {:.2} vel ({:.2}, {:.2}, {:.2}) on_ground {} ducked {} in_water {} penetration {:.4}",
        s.ticks, p.pos.x, p.pos.y, p.pos.z, s.feet(), p.velocity.x, p.velocity.y, p.velocity.z, p.on_ground, p.ducked, p.in_water, s.penetration()
    );
}

/// The editor's 3D camera at open: at the primary PlayerStart's eye, facing
/// its angle (what Play will show first); else framing the whole world.
/// Settings' "Place camera at PlayerStart" off (`at_start`): above and
/// behind the start instead, looking down at it.
pub(crate) fn start_camera(ed: &Editor, at_start: bool) -> Camera {
    // As Python's open_level (place_camera_at_player_start, on by
    // default): exactly at the start, facing the way the player spawns
    // (yaw = angle - 180), level; with no start, (0, 150, 400) facing -Z,
    // 20 degrees down.
    match fio_sim::session::pick_start(&ed.world) {
        Some(st) if !at_start => Camera {
            pos: [
                st.pos[0] as f32,
                st.pos[1] as f32 + 80.0,
                st.pos[2] as f32 + 200.0,
            ],
            yaw: (-90.0f32).to_radians(),
            pitch: (-20.0f32).to_radians(),
            fov_y: FLY_FOV,
            near: FLY_NEAR,
            view: None,
            clip: None,
        },
        Some(st) => Camera {
            pos: [st.pos[0] as f32, st.pos[1] as f32, st.pos[2] as f32],
            yaw: (std::f64::consts::FRAC_PI_2 - fio_sim::session::game_angle(st.angle)) as f32,
            pitch: 0.0,
            fov_y: FLY_FOV,
            near: FLY_NEAR,
            view: None,
            clip: None,
        },
        None => Camera {
            pos: [0.0, 150.0, 400.0],
            yaw: (-90.0f32).to_radians(),
            pitch: (-20.0f32).to_radians(),
            fov_y: FLY_FOV,
            near: FLY_NEAR,
            view: None,
            clip: None,
        },
    }
}

/// A free-fly camera framing the editor's world.
pub(crate) fn frame_camera(scene: &Scene) -> (Camera, f32) {
    let (lo, hi) = match scene.bounds {
        b if b.0[0] <= b.1[0] => b,
        _ => ([-512.0; 3], [512.0; 3]),
    };
    let centre: Vec<f64> = (0..3).map(|k| (lo[k] + hi[k]) * 0.5).collect();
    let ext = (0..3).map(|k| hi[k] - lo[k]).fold(1.0f64, f64::max);
    // From outside the bounds, above and to one side, looking at the centre.
    let dir = [0.55f64, 0.6, 0.85];
    let l = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt();
    let dist = ext * 0.95;
    let pos: Vec<f64> = (0..3).map(|k| centre[k] + dir[k] / l * dist).collect();
    let look: Vec<f64> = (0..3).map(|k| -dir[k] / l).collect();
    let cam = Camera {
        pos: [pos[0] as f32, pos[1] as f32, pos[2] as f32],
        // forward = (cos y cos p, sin p, sin y cos p)
        yaw: look[2].atan2(look[0]) as f32,
        pitch: look[1].asin() as f32,
        fov_y: FLY_FOV,
        near: FLY_NEAR,
        view: None,
        clip: None,
    };
    (cam, (ext as f32 / 10.0).clamp(50.0, 2000.0))
}

/// A window-less app for tests: `ed` as the open map, `root` the project
/// folder (`logs/`, `saves/`), settings read from (and written to) a file
/// in `root`. No renderer: what is drawn is not looked at.
#[cfg(test)]
pub(crate) fn headless_app(ed: Editor, root: PathBuf) -> App {
    // (No test asks a server on the Internet for this machine's address.)
    fio_net::ask_for_addresses("127.0.0.1:34780");
    let scene = Scene::new();
    let settings = fio_app::settings::Settings::load(&root.join("settings.ini"));
    let cam = Camera {
        pos: [0.0, 150.0, 400.0],
        yaw: -std::f32::consts::FRAC_PI_2,
        pitch: 0.0,
        fov_y: FLY_FOV,
        near: FLY_NEAR,
        view: None,
        clip: None,
    };
    let tools = console_tools::Tools::new(&settings);
    let gui_screens = fio_app::gui_screens::GuiScreens::new(&root);
    let audio = fio_app::sound::GameAudio::new(&root, false);
    App {
        ed,
        achievements: Default::default(),
        autocaulk: Default::default(),
        autocaulk_checks: Default::default(),
        net: Default::default(),
        dice: Default::default(),
        root,
        next_spawn: None,
        own_match: Default::default(),
        next_stores: None,
        persistent: None,
        stores: Default::default(),
        map_command: false,
        view_hold: None,
        each: None,
        scene,
        ui: ui::UiState::new(settings),
        session: None,
        console_pick: None,
        owner: owner::owner_thread(),
        away_play: false,
        spare: Some(owner::spare_editor()),
        cmds: Vec::new(),
        last_outcome: None,
        sim_ticks: 0,
        mouse: (0.0, 0.0),
        shot: false,
        attacks: false,
        haze: Default::default(),
        slot: None,
        game_input: Default::default(),
        last_views: Vec::new(),
        suite: None,
        audit: None,
        hud: None,
        underwater: None,
        underwater_clock: Instant::now(),
        lens: Default::default(),
        overlay: Default::default(),
        shots: Default::default(),
        overlay_sheets: None,
        play_cam: None,
        play_view: Default::default(),
        watching: Default::default(),
        gui_play: Default::default(),
        key_hud: Default::default(),
        play_hud: Default::default(),
        audio,
        gui_screens,
        gui_over: Default::default(),
        cam,
        fly_speed: 300.0,
        opts: Opts {
            max_frames: None,
            screenshot: None,
            view_shot: None,
            film: None,
            demo_shots: false,
            turn: 0.0,
            walk: false,
            path: None,
            bench: None,
            bench_rows: None,
            parallax: None,
            lod_bias: None,
            hd_preset: Default::default(),
            debug_tables: None,
        },
        frames: 0,
        uploads: Vec::new(),
        keys: HashSet::new(),
        grabbed: false,
        want_grab: false,
        pointing: false,
        pointer_at: egui::Pos2::ZERO,
        closed_down: false,
        loading: None,
        curtain: None,
        package_at_start: None,
        package: None,
        game_code: Default::default(),
        pause: None,
        pause_fx: Default::default(),
        kiosk: Default::default(),
        ai_debug: Default::default(),
        brains: Default::default(),
        inspectors: Default::default(),
        big_world: None,
        editor_stream: Default::default(),
        rest_waits: false,
        rest_since: None,
        warm_waits: false,
        start: None,
        splash: None,
        ended: None,
        graphics_lost: 0,
        grey: Default::default(),
        sysmon: Default::default(),
        position: Default::default(),
        saves: Default::default(),
        autosave: Default::default(),
        freelook: false,
        rmb_look: false,
        raw_motion: false,
        mods: ModifiersState::empty(),
        last: Instant::now(),
        window: None,
        panels: Vec::new(),
        panels_front: false,
        gfx: None,
        render: render_thread::RenderThread::new(),
        view_ids: [egui::TextureId::default(); gfx::UI_VIEWS],
        view_sizes: [None; gfx::UI_VIEWS],
        split: Default::default(),
        lighting: fio_app::quality::Lighting::Simple,
        egui_ctx: egui::Context::default(),
        egui_state: None,
        console_log: Default::default(),
        console_focus: false,
        tab_before_play: None,
        page: Default::default(),
        targets: Default::default(),
        edits_applied: 0,
        collision: Default::default(),
        tools,
    }
}

fn main() {
    let asked: Vec<String> = std::env::args().skip(1).collect();
    match dice_ui::headless(&asked).or_else(|| autocaulk_ui::headless(&asked)) {
        Some(Ok(lines)) => return lines.iter().for_each(|l| println!("{l}")),
        Some(Err(why)) => {
            eprintln!("fio-app: {why}");
            std::process::exit(2)
        }
        None => {}
    }
    // (Finder adds a `-psn_…` of its own.)
    let alone = asked.iter().all(|a| a.starts_with("-psn_"));
    let mut args = asked.into_iter();
    let mut seeding = None;
    let mut max_frames = None;
    let mut ticks = None;
    let mut walk = false;
    let mut path: Option<walk_path::WalkPath> = None;
    let mut play = false;
    let mut in_game = false;
    let mut kiosk = false;
    let mut blood_demo: Option<usize> = None;
    let mut screenshot = None;
    let mut view_shot = None;
    let mut film = None;
    let mut turn = 0.0;
    let mut select_brush: Option<usize> = None;
    let mut display = None;
    let mut select_thing: Option<usize> = None;
    let mut bench: Option<u32> = None;
    let mut bench_rows: Option<String> = None;
    let mut this_run = fio_app::quality::ThisRun::default();
    let mut parallax: Option<f32> = None;
    let mut lod_bias: Option<f32> = None;
    let mut cam_at: Option<[f32; 5]> = None;
    let mut hd_preset = fio_app::hd::HdPreset::default();
    let mut bench_size = (1280u32, 720u32);
    let mut no_window = false;
    let mut view_size = [1280u32, 800];
    let mut shots: Vec<no_window::Shot> = Vec::new();
    let mut suite_out: Option<PathBuf> = None;
    let mut suite_frames = 300u32;
    let mut audit_seconds: Option<f64> = None;
    let mut audit_out: Option<PathBuf> = None;
    let mut console_lines: Vec<String> = Vec::new();
    let mut gui_editor: Option<String> = None;
    let mut play_console: Vec<String> = Vec::new();
    let mut camera: Option<Vec<f32>> = None;
    let mut dt_export: Option<PathBuf> = None;
    let mut asked_for: Option<PathBuf> = None;
    let mut way = kiosk::Way::AsSet;
    let mut map_given = false;
    let mut play_ticks = 0u64;
    let rss_start = bench_suite::mem_mb().0;
    let root = fio_sim::assets::default_project_root();
    fio_format::user_files::set(&root, fio_app::user_paths::own_files_dir(&root));
    if let Some(dir) = fio_app::settings::Settings::default_path(&root).parent() {
        fio_app::crash_log::install(dir);
    }
    let settings_said =
        fio_app::settings::check_file(&fio_app::settings::Settings::default_path(&root));
    if let Some(said) = &settings_said {
        eprintln!("[Settings] {said}");
    }
    let mut map = root
        .join("maps/Simple_Map_Test.json")
        .to_string_lossy()
        .into_owned();
    let num = |v: Option<String>, flag: &str| -> u64 {
        v.and_then(|v| v.parse().ok())
            .unwrap_or_else(|| panic!("{flag} needs a number"))
    };
    while let Some(a) = args.next() {
        match a.as_str() {
            "--frames" => max_frames = Some(num(args.next(), "--frames") as u32),
            "--ticks" => ticks = Some(num(args.next(), "--ticks")),
            "--mode" => {
                let name = args.next().unwrap_or_default();
                let all = fio_app::brush_shapes::Display::ALL;
                display = Some(
                    all.into_iter()
                        .find(|d| d.name() == name)
                        .expect("--mode needs View > Display's name for it"),
                );
            }
            "--select-brush" => select_brush = Some(num(args.next(), "--select-brush") as usize),
            "--select-thing" => select_thing = Some(num(args.next(), "--select-thing") as usize),
            "--map" => {
                map = args.next().expect("--map needs a path");
                map_given = true;
            }
            "--screenshot" => {
                screenshot = Some(PathBuf::from(
                    args.next().expect("--screenshot needs a path"),
                ))
            }
            "--no-window" => no_window = true,
            "--seed" => {
                let text = args.next().unwrap_or_default();
                let seed = fio_dice::seed_of(&text).expect("--seed needs a number or a word");
                seeding = Some(fio_dice::Seeding::Fixed(seed));
            }
            "--view-size" => {
                let v = args.next().expect("--view-size needs WxH");
                let (w, h) = v.split_once('x').expect("--view-size needs WxH");
                view_size = [w.parse().expect("width"), h.parse().expect("height")];
            }
            "--shot" => {
                let shot = args.next().expect("--shot needs x,y,z,yaw,pitch=FILE");
                shots.push(no_window::Shot::read(&shot).unwrap_or_else(|why| panic!("{why}")));
            }
            "--view-shot" => {
                view_shot = Some(PathBuf::from(
                    args.next().expect("--view-shot needs a path"),
                ))
            }
            "--film" => {
                let path = args.next().expect("--film needs a path");
                let file = std::fs::OpenOptions::new()
                    .write(true)
                    .create(true)
                    .truncate(true)
                    .open(&path)
                    .unwrap_or_else(|e| panic!("--film {path}: {e}"));
                film = Some(std::cell::RefCell::new(file));
            }
            "--turn" => {
                let v = args.next().expect("--turn needs a number");
                turn = v.parse().expect("--turn needs a number");
            }
            "--bench" => bench = Some(num(args.next(), "--bench") as u32),
            "--bench-size" => {
                let v = args.next().expect("--bench-size needs WxH");
                let (w, h) = v.split_once('x').expect("--bench-size needs WxH");
                bench_size = (w.parse().expect("width"), h.parse().expect("height"));
            }
            "--quality" => {
                let name = args.next().expect("--quality needs a level");
                let level = fio_app::quality::Quality::parse(&name);
                assert!(level.is_some(), "--quality: low, medium, high or ultra");
                this_run.quality = level;
            }
            "--lighting" => {
                let name = args.next().expect("--lighting needs simple or full");
                let lighting = fio_app::quality::Lighting::parse(&name);
                assert!(lighting.is_some(), "--lighting: simple or full");
                this_run.lighting = lighting;
            }
            // (What scripts from when there were two renderers ask for.)
            "--renderer" => {
                let name = args.next().expect("--renderer needs a name");
                this_run.quality = Some(fio_app::quality::Quality::High);
                this_run.lighting = Some(fio_app::quality::lighting_of_renderer(&name));
            }
            "--parallax" => {
                let v: f32 = args
                    .next()
                    .and_then(|v| v.parse().ok())
                    .expect("--parallax needs a number");
                parallax = Some(v.clamp(0.0, fio_app::hd_material::PARALLAX_MAX));
            }
            "--lodbias" => {
                let v: f32 = args
                    .next()
                    .and_then(|v| v.parse().ok())
                    .expect("--lodbias needs a number");
                let m = fio_app::hd_material::LOD_BIAS_MAX;
                lod_bias = Some(v.clamp(-m, m));
            }
            // The 3D camera at open: x,y,z,yaw,pitch (degrees; yaw 0 looks
            // along +X, 90 along +Z).
            "--cam" => {
                let v: Vec<f32> = args
                    .next()
                    .expect("--cam needs x,y,z,yaw,pitch")
                    .split(',')
                    .map(|c| c.trim().parse().expect("--cam needs numbers"))
                    .collect();
                cam_at = Some(v.try_into().expect("--cam needs five numbers"));
            }
            "--hd-preset" => {
                hd_preset = fio_app::hd::HdPreset::parse(
                    &args.next().expect("--hd-preset needs key=value,..."),
                )
                .unwrap_or_else(|e| panic!("--hd-preset: {e}"))
            }
            "--bench-suite" => {
                suite_out = Some(PathBuf::from(
                    args.next().expect("--bench-suite needs a path"),
                ))
            }
            "--bench-rows" => bench_rows = args.next(),
            "--suite-frames" => suite_frames = num(args.next(), "--suite-frames") as u32,
            "--play-audit" => {
                audit_seconds = Some(
                    args.next()
                        .and_then(|v| v.parse().ok())
                        .expect("--play-audit needs seconds"),
                )
            }
            "--audit-json" => {
                audit_out = Some(PathBuf::from(
                    args.next().expect("--audit-json needs a path"),
                ))
            }
            // The GUI Editor on a face of the selected object: FACE[:ELEMENT].
            "--gui-editor" => gui_editor = args.next(),
            "--console" => console_lines.push(args.next().expect("--console needs a command line")),
            // Console lines run once Play has started (`--play`), e.g. `ent_fire Door Open`.
            "--play-console" => {
                play_console.push(args.next().expect("--play-console needs a command line"))
            }
            "--camera" => {
                let v = args.next().expect("--camera needs x,y,z,yaw,pitch");
                let n: Vec<f32> = v
                    .split(',')
                    .map(|x| x.trim().parse().expect("--camera: a number"))
                    .collect();
                assert!(n.len() == 5, "--camera needs x,y,z,yaw,pitch (degrees)");
                camera = Some(n);
            }
            // Debug Tables' Export (`fio-debug-tables-v1`). Without
            // `--frames`: headless, after `--play-ticks N` ticks of the
            // tests' walk (`TickInput::trace_play`; 0: Edit).
            "--debug-tables-export" => {
                dt_export = Some(PathBuf::from(
                    args.next().expect("--debug-tables-export needs a path"),
                ))
            }
            "--play-ticks" => play_ticks = num(args.next(), "--play-ticks"),
            "--walk" => walk = true,
            "--path" => {
                let v = args.next().expect("--path needs places");
                path = Some(walk_path::WalkPath::read(&v));
            }
            "--path-log" => {
                let to = args.next().expect("--path-log needs a file");
                let w = path.as_mut().expect("--path-log comes after --path");
                w.log = Some(std::fs::File::create(&to).expect("--path-log"));
            }
            "--play" => play = true,
            // Play as the Play button does it: in the game the map is for.
            "--match" => (play, in_game) = (true, true),
            // Straight into kiosk mode, as a shipped game starts.
            "--kiosk" => kiosk = true,
            "--blood-demo" => blood_demo = Some(3),
            a if a.starts_with("--blood-demo=") => {
                blood_demo = Some(
                    a["--blood-demo=".len()..]
                        .parse()
                        .expect("--blood-demo=0..3"),
                )
            }
            // A game package for the editor, not to be played (its "Edit in
            // Fio", `associate.rs`).
            "--edit" => way = kiosk::Way::Edit,
            // A file: a map double-clicked, or dropped on the program.
            other if !other.starts_with('-') => asked_for = Some(PathBuf::from(other)),
            other => eprintln!("fio-app: ignoring unknown argument {other}"),
        }
    }
    if audit_seconds.is_some() || blood_demo.is_some() {
        play = true;
    }
    if no_window {
        max_frames = max_frames.or(Some(no_window::FRAMES));
        // `--camera` is where the run starts: the first picture is from there.
        if let Some(file) = view_shot.take() {
            shots.insert(0, no_window::Shot { at: None, file });
        }
        if shots.is_empty() {
            eprintln!("fio-app: --no-window needs a --shot or a --view-shot");
            std::process::exit(2);
        }
    } else if !shots.is_empty() {
        eprintln!("fio-app: --shot is for --no-window: ignored");
    }
    // The splash, unless a script runs Fio: some of those have no display.
    let scripted = max_frames.is_some()
        || ticks.is_some()
        || bench.is_some()
        || suite_out.is_some()
        || audit_seconds.is_some()
        || dt_export.is_some();
    let mut el = (!scripted).then(|| EventLoop::new().expect("event loop"));
    if el.is_some() {
        fio_app::platform::listen();
        if fio_app::user_paths::is_packaged() {
            fio_app::associate::tell(&root);
        }
    }
    // Started by itself, Fio asks what for.
    let game = root.join("packages/Multiplayer.fiopak");
    if let Some(el) = el.as_mut().filter(|_| alone && game.exists()) {
        match launcher::ask(el, &root) {
            Some(launcher::Choice::Multiplayer) => {
                (asked_for, way) = (Some(game), kiosk::Way::Play);
            }
            Some(launcher::Choice::File(path)) => asked_for = Some(path),
            Some(launcher::Choice::Nothing) => return,
            Some(launcher::Choice::Editor) | None => {}
        }
    }
    let mut splash = el.as_mut().and_then(|el| splash::Splash::open(el, &root));
    let mut stage = |percent, what: &str| {
        if let Some(s) = splash.as_mut() {
            s.progress(percent, what);
        }
    };
    // The graphics card's own work, beside the map's: not where a script
    // measures the map's, or draws nothing.
    let measured = bench.is_some() || suite_out.is_some() || audit_seconds.is_some();
    let draws = ticks.is_none() && (dt_export.is_none() || max_frames.is_some());
    let start = (draws && !measured)
        .then(|| {
            let path = fio_app::settings::Settings::default_path(&root);
            let ini = fio_app::settings::read_ini(&path);
            gfx_start::Start::begin(this_run.over(ini))
        })
        .flatten();
    // Fio opens with no map, unless one is asked for: a double-clicked one is
    // opened below. (A script that names none is given a small one.)
    let empty = !map_given && !scripted && max_frames.is_none() && !play;
    let map_name = std::path::Path::new(&map)
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let load_t = Instant::now();
    let kb =
        fio_format::pack_maps::size_and_time(map.as_ref()).map_or(0, |(len, _)| len.div_ceil(1024));
    stage(
        20,
        &if empty {
            "Making an empty map".to_string()
        } else {
            format!("Reading {map_name} ({kb} KB)")
        },
    );
    let registry = fio_editor::default_registry(Some(&root));
    let opened = if empty {
        Editor::new_map(registry, new_context())
    } else {
        Editor::open_staged(&map, registry, new_context(), || {})
    };
    let mut ed = opened.unwrap_or_else(|e| {
        eprintln!("fio-app: {e:?}");
        std::process::exit(1)
    });
    let ini = fio_app::settings::read_ini(&fio_app::settings::Settings::default_path(&root));
    let prefs = fio_app::prefs::Prefs::load(&ini);
    let mut cam = start_camera(&ed, prefs.camera_at_start);
    if let Some(n) = camera.as_deref().or(cam_at.as_ref().map(|a| &a[..])) {
        cam.pos = [n[0], n[1], n[2]];
        cam.yaw = n[3].to_radians();
        cam.pitch = n[4].to_radians();
    }
    let eye = cam.pos.map(f64::from);
    // A person looks at the map from where the camera is: a Big World map is
    // streamed round it from the start (and is no scene of the whole first),
    // and what it shows now is loaded before what it does not. The map's
    // model collision is read in the background when it is on the screen
    // (`App::load_rest`).
    let mut editor_stream = fio_sim::streaming::editor::EditorStream::default();
    let mut screens = None;
    if scripted {
        // (Not where a script measures the machine.)
        if bench.is_none() && suite_out.is_none() {
            fio_sim::model_cache::warm(
                root.clone(),
                fio_sim::model_cache::Want::of_world(&ed.world),
            );
        }
    } else {
        // (Made with the models drawn, whose files are parsed then.)
        fio_sim::model_cache::want(&fio_sim::model_cache::Want::of_world(&ed.world));
        editor_stream.frame(&mut ed.world, &fio_geometry::GeoCache::new(), eye);
        // The GUI screens of the models shown, which mean reading them.
        let t = &ed.world.things;
        let shown = (0..t.len()).filter(|&r| !t.hidden(r));
        screens = loading::warm_screens(&root, shown.map(|r| &t.props[r]));
    }
    stage(
        40,
        &format!(
            "Building {} brushes and {} things",
            ed.world.brushes.len(),
            ed.world.things.len()
        ),
    );
    let mut scene = Scene::new();
    let mut textures = fio_app::textures::Textures::new(&root);
    let drawn_ini = this_run.over(ini.clone());
    textures.set_budget(Budget::before_the_card(&drawn_ini));
    scene.textures = Some(textures);
    scene.models = Some(fio_app::models::Models::new(&root));
    // A scripted run waits for its models as for its textures.
    if let Some(m) = scene.models.as_mut() {
        m.blocking = max_frames.is_some() || bench.is_some() || suite_out.is_some();
    }
    scene.terrain.wait = max_frames.is_some() || bench.is_some() || suite_out.is_some();
    // The sky's panoramas, and its cube maps' size (`[Renderer] sky_cubemap_size`).
    scene.sky.panoramas.set_root(&root);
    scene.set_graphics(Graphics::read(&drawn_ini));
    scene.looks = [0, 1].map(|p| fio_app::monster_looks::Look::from_ini(&ini, p));
    if !scripted {
        scene.set_editing(true);
        scene.ask(&ed.world, eye);
    }
    scene.sync(&mut ed.world, &ed.selection);
    if !scripted && prefs.preload_assets {
        // Every picture and model the map shows is here before the window
        // opens; all of them, where it is played at once.
        if play || kiosk {
            scene.load_rest(&ed.world, true);
        }
        // (The fires' pictures are this thread's to decode: while it would
        // wait, not in the first frame.)
        scene.sync_effects(&ed.world, None, eye);
        let say = |what: &str, part: f32| stage(50 + (24.0 * part) as u32, what);
        scene.wait_for_loads(&ed.world, eye, loading::LONGEST, say);
    }
    // (Quicker than the first frame would read them, one by one.)
    if let Some(s) = screens {
        let _ = s.join();
    }
    // Textures decode in the background; a scripted run (--frames, --bench)
    // waits for them so it draws the same frame every time.
    let load_s = load_t.elapsed().as_secs_f64();
    let rss_loaded = bench_suite::mem_mb().0;
    if max_frames.is_some() || bench.is_some() || suite_out.is_some() {
        if let Some(t) = scene.textures.as_mut() {
            if max_frames.is_some() {
                let looks = [0, 1].map(|p| fio_app::monster_looks::Look::from_ini(&ini, p));
                fio_app::sprites::Sprites::precache(&ed.world, &looks, t);
            }
            t.wait();
            t.gifs.wait = true;
        }
        scene.sky.panoramas.wait = true;
    }
    println!(
        "fio-app: map {}: {} brushes ({} drawn), {} things, {} triangles",
        if empty { "(none)" } else { &map },
        ed.world.brushes.len(),
        scene.brushes_drawn(),
        ed.world.things.len(),
        scene.triangle_count()
    );

    if let Some(n) = ticks {
        ed.world.seeding = seeding.unwrap_or_default();
        ed.world.play_roll = match seeding {
            Some(fio_dice::Seeding::Fixed(seed)) => Some(seed),
            _ => None,
        };
        let Some(mut s) = PlaySession::start(&mut ed.world) else {
            eprintln!("fio-app: --ticks needs a map with a PlayerStart");
            std::process::exit(1)
        };
        s.set_navigation(
            &ed.world,
            fio_nav::load(&root, &map).ok().flatten().map(Arc::new),
        );
        // (Before its first tick, for the play to be the same each time.)
        if let Some(order) = s.nav_order(&ed.world) {
            let mut meshes = Vec::new();
            order.run(&Default::default(), |made| meshes.push(made.mesh));
            s.give_meshes(&ed.world, &meshes);
        }
        report(&s, "spawn");
        let held = Held {
            forward: walk,
            ..Default::default()
        };
        let mut worst = 0.0f64;
        for i in 0..n {
            let own = path.as_mut().and_then(|w| w.step(&mut s));
            s.tick(&mut ed.world, own.unwrap_or(held));
            if let Some(w) = &mut path {
                w.note(&s);
            }
            worst = worst.max(s.penetration());
            if (i + 1) % 60 == 0 || i + 1 == n {
                report(&s, "tick");
            }
        }
        println!("fio-app: {n} ticks, worst penetration {worst:.4}");
        return;
    }

    if let Some(row) = select_brush {
        if row < ed.world.brushes.len() {
            let h = ed.world.brushes.handle(row);
            ed.set_selection([fio_world::ObjectRef::Brush(h)]);
        }
    }
    if let Some(row) = select_thing {
        if row < ed.world.things.len() {
            let h = ed.world.things.handle(row);
            ed.set_selection([fio_world::ObjectRef::Thing(h)]);
        }
    }
    if let (Some(out), None) = (&dt_export, max_frames) {
        let selected = followed_id(&ed);
        let (mut snap, _session) = fio_sim::debug_tables::scripted(&mut ed.world, play_ticks);
        snap.select(selected);
        let extras = fio_sim::debug_tables::Extras {
            renderer: "-".into(),
            ..Default::default()
        };
        let code = match fio_sim::debug_tables::export_zip(&snap, &extras)
            .map_err(|e| e.to_string())
            .and_then(|b| {
                std::fs::write(out, &b)
                    .map(|_| b.len())
                    .map_err(|e| e.to_string())
            }) {
            Ok(n) => {
                println!(
                    "fio-app: debug tables written to {} ({n} bytes)",
                    out.display()
                );
                0
            }
            Err(e) => {
                eprintln!("fio-app: debug tables export: {e}");
                1
            }
        };
        std::process::exit(code);
    }
    let mut settings =
        fio_app::settings::Settings::load(&fio_app::settings::Settings::default_path(&root));
    settings.this_run = this_run;
    settings.read_graphics();
    let (_, fly_speed) = frame_camera(&scene);
    let egui_ctx = egui::Context::default();
    // Always dark, whatever the OS theme.
    egui_ctx.set_theme(egui::ThemePreference::Dark);
    let mut el = (!no_window).then(|| el.unwrap_or_else(|| EventLoop::new().expect("event loop")));
    stage(75, "Starting the renderer");
    if let Some(el) = &el {
        el.set_control_flow(ControlFlow::Wait);
    }
    // The Python editor's bundled font, at its [Display] font_size.
    qt::install_fonts(&egui_ctx, &root, settings.font_size);
    // The editor's one look (the same on every platform).
    qt::apply_style(&egui_ctx);
    let map_path = PathBuf::from(&map);
    let suite = suite_out.map(|out| bench_suite::SuiteOpts {
        map: map_path.clone(),
        out,
        frames: suite_frames,
    });
    let audit = audit_seconds.map(|seconds| {
        bench_suite::Audit::new(bench_suite::AuditOpts {
            map: map_path.clone(),
            out: audit_out
                .clone()
                .unwrap_or_else(|| PathBuf::from("play_audit.json")),
            seconds,
            load_s,
            rss_start,
            rss_loaded,
        })
    });
    let tools = console_tools::Tools::new(&settings);
    let sysmon = sysmon_ui::SysMon::from_ini(&settings.read_text());
    let gui_screens = fio_app::gui_screens::GuiScreens::new(&root);
    // The sound device, unless FIO_NO_AUDIO is set (headless runs).
    let mut audio = fio_app::sound::GameAudio::new(
        &root,
        !no_window && std::env::var_os("FIO_NO_AUDIO").is_none(),
    );
    audio.set_volumes(
        settings.audio_volume("sound_volume"),
        settings.audio_volume("music_volume"),
    );
    let mut app = App {
        ed,
        achievements: Default::default(),
        autocaulk: Default::default(),
        autocaulk_checks: Default::default(),
        net: Default::default(),
        // A script's Play is the same each time, a person's is not.
        dice: dice_ui::DiceTable::new(seeding.unwrap_or(match scripted {
            true => fio_dice::Seeding::Same,
            false => fio_dice::Seeding::Fresh,
        })),
        root,
        next_spawn: None,
        own_match: Default::default(),
        next_stores: None,
        persistent: None,
        stores: Default::default(),
        map_command: false,
        view_hold: None,
        each: None,
        scene,
        ui: ui::UiState::new(settings),
        session: None,
        console_pick: None,
        owner: owner::owner_thread(),
        away_play: false,
        spare: Some(owner::spare_editor()),
        cmds: Vec::new(),
        last_outcome: None,
        sim_ticks: 0,
        mouse: (0.0, 0.0),
        shot: false,
        attacks: false,
        haze: Default::default(),
        slot: None,
        game_input: Default::default(),
        last_views: Vec::new(),
        suite,
        audit,
        hud: None,
        underwater: None,
        underwater_clock: Instant::now(),
        lens: Default::default(),
        overlay: Default::default(),
        shots: Default::default(),
        overlay_sheets: None,
        play_cam: None,
        play_view: Default::default(),
        watching: Default::default(),
        gui_play: Default::default(),
        key_hud: Default::default(),
        play_hud: Default::default(),
        audio,
        gui_screens,
        gui_over: Default::default(),
        cam,
        fly_speed,
        opts: Opts {
            max_frames,
            screenshot,
            view_shot,
            demo_shots: blood_demo.is_some() && film.is_some(),
            film,
            turn,
            walk,
            path,
            bench: bench.map(|n| (n, bench_size.0, bench_size.1)),
            bench_rows,
            parallax,
            lod_bias,
            hd_preset,
            debug_tables: dt_export,
        },
        frames: 0,
        uploads: Vec::new(),
        keys: HashSet::new(),
        grabbed: false,
        want_grab: false,
        pointing: false,
        pointer_at: egui::Pos2::ZERO,
        closed_down: false,
        loading: None,
        curtain: None,
        package_at_start: None,
        package: None,
        game_code: Default::default(),
        pause: None,
        pause_fx: Default::default(),
        ai_debug: Default::default(),
        brains: Default::default(),
        inspectors: Default::default(),
        big_world: None,
        editor_stream,
        rest_waits: !scripted,
        rest_since: None,
        warm_waits: false,
        start,
        splash,
        ended: None,
        graphics_lost: 0,
        grey: Default::default(),
        sysmon,
        position: Default::default(),
        kiosk: Default::default(),
        saves: Default::default(),
        autosave: Default::default(),
        freelook: false,
        rmb_look: false,
        raw_motion: false,
        mods: ModifiersState::empty(),
        last: Instant::now(),
        window: None,
        panels: Vec::new(),
        panels_front: false,
        gfx: None,
        render: render_thread::RenderThread::new(),
        view_ids: [egui::TextureId::default(); gfx::UI_VIEWS],
        view_sizes: [None; gfx::UI_VIEWS],
        split: Default::default(),
        lighting: fio_app::quality::Lighting::Simple,
        egui_ctx,
        egui_state: None,
        console_log: Default::default(),
        console_focus: false,
        tab_before_play: None,
        page: Default::default(),
        targets: Default::default(),
        edits_applied: 0,
        collision: Default::default(),
        tools,
    };
    // Said once, where a map maker will see it, instead of stopping the start.
    if let Some(said) = settings_said {
        app.ui.console.log("Warning", format!("Settings: {said}"));
    }
    app.load_view_filters();
    app.nav_map_changed();
    app.ui.nav.itself.when = match () {
        _ if app.opts.bench.is_some() || app.suite.is_some() || app.audit.is_some() => {
            nav_itself::When::Never
        }
        _ if app.opts.max_frames.is_some() => nav_itself::When::First,
        _ => nav_itself::When::Beside,
    };
    app.read_autosave_settings();
    // What the map names and the project lacks, told in the console.
    if scripted && app.opts.bench.is_none() && app.suite.is_none() {
        app.scan_missing_files();
    }
    // The HUD's `[Display]` settings (the FPS counter shows in Edit too).
    app.ui.display = display.unwrap_or_default();
    app.play_hud.look = hud::Look::from_ini(&app.ui.settings.read_text());
    // `[Appearance]`'s pickup look (Neon or Flat, rotating or still).
    app.ui.hidden_buttons = crate::ui::toolbar::Hidden::load(&app.ui.settings.read_text());
    app.scene.sprites.look = fio_app::sprites::PickupLook::from_ini(&app.ui.settings.read_text());
    app.scene.looks = app.player_looks();
    if let Some(spec) = &gui_editor {
        app.open_gui_editor_at(spec);
    }
    for line in &console_lines {
        app.console_command(line, false);
    }
    if play {
        match in_game {
            true => app.play_own(),
            false => app.toggle_play(),
        }
        // `--camera` in Play: the player there, looking that way.
        if let (Some(n), Some(s)) = (&camera, app.session.as_mut()) {
            s.players.body.pos = fio_math::Vec3::new(n[0], n[1], n[2]);
            s.players.body.angle = std::f64::consts::FRAC_PI_2 - f64::from(n[3]).to_radians();
            s.players.body.pitch = f64::from(n[4]).to_radians();
        }
        if let Some(s) = &app.session {
            report(s, "spawn");
        }
        if let Some(gore) = blood_demo {
            let s = app
                .session
                .as_mut()
                .expect("--blood-demo needs a PlayerStart");
            if s.players.arms.active_id() != Some("gun2") {
                panic!("--blood-demo map must award the shotgun as starting_weapon");
            }
            s.gunfire.set_gore_level(gore);
        }
        if let (Some(gore), false) = (blood_demo, app.opts.demo_shots) {
            let s = app.session.as_mut().expect("the demo's session");
            // Give the scene the same settling ticks used by the gameplay
            // integration tests, then fire three real shotgun hits. This
            // exercises hitscan, wound state, world projection and rendering.
            for _ in 0..30 {
                s.step(&mut app.ed.world, &TickInput::default());
            }
            for shot in 0..3 {
                if shot > 0 {
                    for _ in 0..61 {
                        s.step(&mut app.ed.world, &TickInput::default());
                    }
                }
                s.step(
                    &mut app.ed.world,
                    &TickInput {
                        shoot: true,
                        ..TickInput::default()
                    },
                );
            }
            if gore > 0 && s.gunfire.blood.is_empty() {
                panic!("--blood-demo fired but produced no world blood decals");
            }
            println!(
                "fio-app: blood demo fired {} shotgun shots and produced {} world decals",
                s.players.arms.shots,
                s.gunfire.blood.len()
            );
        }
        for line in &play_console {
            app.console_command(line, false);
        }
    }
    app.kiosk.at_start = kiosk;
    // Fio opened by itself, by a person: a map or a game asked for has its
    // colours from the start.
    if !map_given && asked_for.is_none() && !kiosk && app.opts.max_frames.is_none() {
        app.grey = fio_app::grey_start::GreyStart::Asked;
    }
    if let Some(path) = asked_for {
        let path = std::path::absolute(&path).unwrap_or(path);
        if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("fiopak"))
        {
            app.package_at_start = Some((path, way));
        } else {
            app.open_asked(path);
        }
    }
    let Some(el) = el.as_mut() else {
        if let Err(why) = app.run_unseen(&shots, view_size) {
            eprintln!("fio-app: --no-window: {why}");
            std::process::exit(1);
        }
        return;
    };
    // (On demand: a plain run would end at once, the splash having ended its own.)
    winit::platform::run_on_demand::EventLoopExtRunOnDemand::run_app_on_demand(el, &mut app)
        .expect("run");
}

/// The primary selection's authored id (Debug Tables' FOLLOW SELECTION).
pub(crate) fn followed_id(ed: &Editor) -> Result<String, &'static str> {
    let w = &ed.world;
    let id = match ed.primary().ok_or("NO SELECTION")? {
        fio_world::ObjectRef::Brush(h) => w.brushes.row(h).map(|r| w.brushes.ids[r].to_string()),
        fio_world::ObjectRef::Thing(h) => w.things.row(h).map(|r| w.things.ids[r].to_string()),
    };
    id.filter(|s| !s.is_empty()).ok_or("SELECTION HAS NO ID")
}
