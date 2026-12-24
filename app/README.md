# app

The program itself: what opens when Fio is started. It puts a window, panels, a renderer and sound round the `engine/` and
`editor/` folders. It is where a map is edited, played on screen, and where exported games run.

## Components

| Component | What it does |
|---|---|
| `fio-app/` | The Fio program: the window, the editor's panels, the renderer, and Play on screen. |

## What is in `fio-app`

| Part | What it does | Begin with |
|---|---|---|
| Start-up and frames | Opens the window, loads the map, runs each frame. | `main.rs`, `loading.rs` |
| Editor panels | Menus, toolbars, property pages, dialogs. | `ui.rs`, `props_ui.rs` |
| 3D view | Draws the world with Classic, for low-power graphics, or Advanced, for stronger cards. | `gfx.rs`, `scene.rs`, `passes.rs` |
| 2D views | Top, front and side, with their handles and marks. | `view2d.rs`, `view2d_tools.rs` |
| Play | Pause menu, display, saves, sound, gamepad. | `play_ui.rs`, `hud.rs` |
| Console and System Monitor | Typed commands, and figures of how fast Fio runs. | `console_cmds.rs`, `sysmon.rs` |

All of these files are in `fio-app/src/`; `fio-app/README.md` lists every one.

## Running it

From the top folder of the repository:

```bash
cargo run --release -p fio-app -- --map maps/_SHOWCASE.json
```
