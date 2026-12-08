> Applies to Fio 3.6.0.0.

# Settings Window

**File > Settings...** opens the **Settings** window (`editor/SettingsWindow.py`). It has six tabs: **Editor**, **Display**, **Play Modes**, **Mouse**, **Split Screen** and **Appearance**. Every control is stored in `settings.ini`; the key is given with each control below. For the file itself, its defaults and the keys that have no control here, see [settings.ini Reference](https://github.com/ViciousSquid/Fio/wiki/settings.ini-Reference).

## Buttons

| Button | What it does |
|---|---|
| **Apply & Restart** | Saves the settings and restarts Fio. If Play is running it is stopped first, and unsaved map changes get the usual Save / Discard / Cancel prompt. The restart is skipped if `settings.ini` could not be written. |
| **OK** | Saves the settings and applies the ones that can change while Fio runs (see [When a change takes effect](#when-a-change-takes-effect)). |
| **Cancel** | Closes the window without saving. |

## Editor tab

### Autosave

| Control | Range | Key |
|---|---|---|
| **Enable Autosave** | | `[Editor] autosave_enabled` |
| **Interval (min):** | 5–60 | `[Editor] autosave_interval` |

Autosave writes the open map to an autosave file on this timer, only when it has unsaved changes and never during Play. A new interval starts counting when you press **OK**.

### 3D View

| Control | What it does | Key |
|---|---|---|
| **Highlight selected brushes** | The selected brush is tinted and outlined in yellow in the 3D view. Off, the selection shows only by its transform gizmo (and a selected Thing's dashed bounds). | `[Display] sync_selection` |
| **Click to select in 3D view** | A plain left click selects in the 3D view, as `Shift`+click does. A press on the gizmo's handles still drags them. Off, only `Shift`+click selects (`Shift`+`Alt`+click cycles through what lies behind). | `[Display] click_select_3d` |
| **Hidden lights give no light** | A light hidden with `H` stops lighting the 3D view until it is shown again. Off, a hidden light still lights the editor. In Play a hidden light never lights. | `[Display] hide_hidden_lights` |
| **Focus Player_Start on load** | Loading a map moves the 3D camera to the Player Start and centres the 2D views on it. | `[Display] place_camera_at_player_start` |
| **Tool Brush Opacity:** (0–100%) | How opaque clip, trigger and gravity brushes are drawn in the 3D view while editing, in every display mode. They are never drawn in Play. | `[Display] ToolOpacity` |

### 2D Views

| Control | What it does | Key |
|---|---|---|
| **Show connection lines** | I/O connection lines between entities, in the 2D and 3D views. **View > Connection Links** (`F1`) switches the same setting while you work, and Fio remembers it for the next start. | `[Display] show_connections` |
| **Locked items not selectable** | Locked objects cannot be selected in the 2D views. | `[Display] locked_not_selectable_2d` |

### Tooltips

| Control | What it does | Key |
|---|---|---|
| **Property Editor** | Tooltips on the [Property editor](https://github.com/ViciousSquid/Fio/wiki/Property-editor)'s fields and buttons. | `[Editor] property_editor_tooltips` |
| **Toolbar** | Tooltips on the toolbar's buttons. | `[Editor] toolbar_tooltips` |

## Display tab

| Control | What it does | Key |
|---|---|---|
| **Show FPS Counter** | Frames per second in the 3D view. | `[Display] show_fps` |
| **Always Show System Monitor (F3)** | Shows [SysMon](https://github.com/ViciousSquid/Fio/wiki/System-Monitor-(SysMon)) at start-up. | `[Display] always_show_sysmon` |
| **Always Show IO Debug Console** | Starts the editor on the [Debug console](https://github.com/ViciousSquid/Fio/wiki/Debug-console) tab. | `[Display] always_show_io_debug` |
| **UI Font Size:** (8–24) | The size of the editor's text. | `[Display] font_size` |
| **UI Scale:** | **Auto** or 65, 70, 75, 80, 85, 90, 100, 110, 125 or 150%. The size of toolbar buttons, panels and other controls; text keeps the UI Font Size. Auto is 100%, except on macOS where controls shrink to suit the screen. | `[Display] ui_scale` |
| **Enable V-Sync** | Syncs drawing to the display. | `[Display] vsync` |
| **Enable High DPI Scaling** | Qt's scaling for high-density screens. | `[Display] high_dpi_scaling` |
| **Large Toolbar Buttons** | Bigger toolbar buttons. | `[Display] big_toolbar_buttons` |
| **Toolbar Zoom** | The toolbar's icons swell under the cursor. Also the `toolbarzoom` console command. | `[Display] ToolbarZoom` |

### Connection Visualization

| Control | What it does | Key |
|---|---|---|
| **Animate Connection Lines (Moving Arrows)** | Arrows move along I/O connection lines. | `[Display] animate_connections` |

### Renderer Performance

A line at the top says which kind of platform Fio detected.

| Control | What it does | Key |
|---|---|---|
| **Low-power Mode (reduced shaders)** | Cheaper lighting shaders and a smaller dynamic-light budget, for low-power ARM devices and x64 emulation. Low-power Mode always uses Classic. | `[Renderer] lowpower_mode` |
| **Renderer:** | Classic (Fio's original renderer), [HD_High](https://github.com/ViciousSquid/Fio/wiki/HD_High-Renderer), and any other renderer added to Fio. Choosing HD_High also ticks **Present the game on its own window** on the Play Modes tab; choosing another renderer clears it. | `[Renderer] renderer` |
| **Enable Dynamic Shadows** | Shadows from lights with `casts_shadows` on. | `[Renderer] shadows_enabled` |
| **Auto-Detect Best Settings** | On a low-power platform, turns Low-power Mode on and shadows off; otherwise the reverse. A message says what it detected. | |

## Play Modes tab

### Gameplay

| Control | What it does | Key |
|---|---|---|
| **Physics:** | **Off**: the player is not held by gravity or walls, no physics engine is loaded, and physics Props are scenery. **Soma**: Fio's physics, at 30 Hz. Takes effect the next time Play starts. Also the `phys_mode` console command. | `[Settings] physics_mode` and `[Settings] physics` |
| **Show HUD (health, etc.)** | The in-game HUD. | `[Display] show_hud` |
| **Gore:** | Off, Normal, Heavy or Verhoeven: how much blood an actor throws when shot. | `[Settings] gore` (stored as the index) |
| **Show glasses** | The players' glasses billboards in Play, including split-screen and portal views. | `[Display] show_glasses` |
| **Restore the world when leaving Play** | On, Stop puts every brush and entity back as it was when Play started. Off, the editor keeps showing what happened in Play (dead monsters, hidden objects) until the next Play. | `[Settings] restore_world_on_stop` |

### Play-session Save Mode

| Control | What it does | Key |
|---|---|---|
| **Default save mode:** | **Full**: a complete, self-contained save. **Delta**: only the changes from the original level; smallest, but needs the base map. **Both**: a delta plus a complete fallback. See [Save Games](https://github.com/ViciousSquid/Fio/wiki/Save-Games). | `[Settings] save_mode` |

### Audio

| Control | Range | Key |
|---|---|---|
| **Sound volume:** | 0–100, step 5 | `[Audio] sound_volume` |
| **Music volume:** | 0–100, step 5 | `[Audio] music_volume` |

Music is what plays from `assets/music`; everything else is sound. The pause menu's **Options** set the same two values.

### Window Mode (Fullscreen Mode F12)

How kiosk mode (`F12` in Play) shows the game.

| Control | What it does | Key |
|---|---|---|
| **Display Mode:** | Fullscreen, Borderless or Windowed. | `[Kiosk] window_mode` |
| **Width:** / **Height:** | The window size, 640–7680 by 480–4320. Shown only for Windowed. | `[Kiosk] res_width`, `[Kiosk] res_height` |
| **Present the game on its own window (experimental)** | Kiosk mode draws on a native window of its own instead of through the 3D view. If the platform cannot, kiosk mode carries on in the 3D view. See [Native Kiosk Presentation](https://github.com/ViciousSquid/Fio/wiki/Native-Kiosk-Presentation). | `[Kiosk] native_surface` |
| **Launch packages in editor mode** | Opening a `.fiopak` loads its map in the editor instead of starting kiosk mode. | `[Kiosk] launch_in_editor` |

## Mouse tab

| Control | What it does | Key |
|---|---|---|
| **Invert Mouse Look** | Moving the mouse forward looks down, in Play and in the editor's right-mouse look. | `[Controls] invert_mouse` |
| **Middle Click to Drag in 2D Views** | The middle mouse button pans the 2D views. | `[Controls] middle_click_drag` |

## Split Screen tab

| Control | Range | Key |
|---|---|---|
| **Turn Sensitivity:** | 30–500 °/s | `[Controls] p2_turn_sensitivity` |

How fast player 2 turns. It is read when Play starts. See [Split-Screen](https://github.com/ViciousSquid/Fio/wiki/Split‐Screen).

## Appearance tab

### Glasses (Player 1)

A grid of the six styles: Classic, Pink Cat-Eye, Pixel Shades, Yellow Sunnies, Pink Sunnies and Green Sunnies. These are the glasses other players see you wearing, in split-screen and in portals. Player 2 always wears the classic pair. Key: `[Appearance] glasses`.

### Pickups

How weapon pickups look in the world. Flat without Rotates is the classic look.

| Control | What it does | Key |
|---|---|---|
| **Pickup style:** | **Neon**: square glowing tiles. **Flat**: round badges. | `[Appearance] pickup_style` |
| **Rotates** | Weapon pickups spin about their vertical axis in Play. | `[Appearance] pickup_rotates` |

## When a change takes effect

After **OK**, these apply at once:

- Gore, tooltips, the UI font size and the audio volumes.
- Autosave, if it was switched or its interval changed.
- The kiosk window mode, if kiosk mode is running.
- Glasses, hidden lights, Tool Brush Opacity and the pickup look.
- Highlight selected brushes, Click to select in 3D view, Invert Mouse Look and Show connection lines.
- The renderer.
- Toolbar Zoom and the toolbar button size.
- The Restore Layout and Reset Layout shortcuts (`[Controls] restore_layout`, `reset_layout`); see [Docking, Layouts and Menus](https://github.com/ViciousSquid/Fio/wiki/Docking-Layouts-and-Menus).

Physics takes effect the next time Play starts.

A change to **Enable High DPI Scaling** or **UI Scale** needs a restart, and a **Restart Required** message says so. **Enable V-Sync** and **Low-power Mode** are read when Fio or the renderer starts, so use **Apply & Restart** for them too.

## Source

`editor/SettingsWindow.py` builds the window. `MainWindow.show_settings_dialog` in `editor/main_window.py` applies the changes after **OK**.
