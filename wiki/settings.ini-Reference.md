> Applies to Fio 3.6.0.0.

# settings.ini Reference

`settings.ini` holds Fio's editor and game settings. Most of it is written by the [Settings window](https://github.com/ViciousSquid/Fio/wiki/Settings-Window) (**File > Settings...**); the rest by menus, panels and console commands that remember a choice, or by hand. This page lists every section and key Fio reads or writes, what each does, its value in the shipped file, the value the code uses when the key is absent, and where it is set.

## Where the file lives

| How Fio runs | File used |
| :--- | :--- |
| Source checkout whose folder can be written | `settings.ini` in the checkout |
| Source checkout that is read-only | The per-user copy (below) |
| Built Fio (a frozen executable or `Fio.app`) | Always the per-user copy, never the install folder |

The per-user folder is `~/Library/Application Support/Fio` on macOS, `%APPDATA%\Fio` on Windows, and `$XDG_DATA_HOME/Fio` (normally `~/.local/share/Fio`) elsewhere. The first time it is used, the install's own `settings.ini` (the shipped defaults, or what an earlier build saved there) is copied into it (`editor/user_paths.py: settings_path`). The crash logs (`fio_crash.log`, `fio_fault.log`) are written beside whichever file is in use.

## How it is read and written

- `main.py` reads it before the `QApplication` exists (for V-Sync, the UI scale, high-DPI scaling, the macOS menu bar and the font size); `MainWindow` reads it again when it is built.
- It is a standard INI file read by `editor/settings_file.py: SettingsParser`, a `ConfigParser`. Section names are case-sensitive; key names are not (`big_toolbar_buttons` and `Big_Toolbar_Buttons` are the same key). `%` is interpolation syntax, so a literal `%` is written `%%`.
- A duplicated section or key does not stop the file loading: the last one wins.
- A value that cannot be converted (`font_size = big`) is replaced by the code's default, and a warning is written to the [Debug Console](https://github.com/ViciousSquid/Fio/wiki/Debug-console) once the window exists.
- A file that cannot be parsed is retried as UTF-8 with a byte-order mark (what Notepad's "UTF-8 with BOM" writes). If that fails too it is renamed `settings.ini.corrupt`, the defaults apply, and the Debug Console says so. The next save writes a clean file, and your old values are still in the `.corrupt` file to copy back by hand.
- Every save writes the whole file to a temporary file and swaps it in, so a failed write never leaves it truncated. A save that fails (a read-only or full disk) shows one error toast per session and does not interrupt what you were doing.

Settings marked *restart* are read only at start-up; **Apply && Restart** in the Settings window saves and restarts Fio. Everything else takes effect when the Settings window is closed with **OK**, or at once when set from a menu or the console.

In the tables, **Shipped** is the value in the repository's `settings.ini` (blank: the key is not in it), and **Default** is what the code uses when the key is missing.

## [Display]

| Key | Type | Shipped | Default | Set in | Meaning |
| :--- | :--- | :--- | :--- | :--- | :--- |
| `show_caulk` | bool | `True` | — | — | Obsolete: nothing reads it, and Fio no longer writes it |
| `sync_selection` | bool | `True` | `True` | Settings > Editor > **Highlight selected brushes** | The selected brush is tinted and outlined in the 3D view; off, only its gizmo shows it |
| `click_select_3d` | bool | `True` | `False` | Settings > Editor > **Click to select in 3D view** | A plain left click selects in the 3D view, as `Shift`+click does (a press on the gizmo still drags it) |
| `hide_hidden_lights` | bool | | `False` | Settings > Editor > **Hidden lights give no light** | A light hidden with `H` stops lighting the editor's 3D view until shown again. In Play a hidden light never lights |
| `place_camera_at_player_start` | bool | `True` | `True` | Settings > Editor > **Focus Player_Start on load** | Loading a map moves the 3D camera to the Player Start and centres the 2D views on it |
| `selection_transparency` | int 0–100 | `50` | — | — | Obsolete: nothing reads it, and Fio no longer writes it |
| `ToolOpacity` | int 0–100 | `30` | `30` | Settings > Editor > **Tool Brush Opacity** | How opaque clip, trigger and gravity brushes are drawn in the 3D view while editing (never drawn in Play). Out-of-range values are clamped. See [Collision and Tool Textures](https://github.com/ViciousSquid/Fio/wiki/Collision-and-Tool-Textures) |
| `show_connections` | bool | `True` | `True` | Settings > Editor > **Show connection lines**, `F1`, **View > Connection Links** | I/O connection lines in the 2D and 3D views. `F1` (`[Shortcuts] key_show_connections`) switches it and saves the choice |
| `locked_not_selectable_2d` | bool | `True` | `False` | Settings > Editor > **Locked items not selectable** | Locked brushes and entities cannot be selected in the 2D views |
| `show_fps` | bool | `True` | `False` | Settings > Display > **Show FPS Counter**; console `fps` | FPS counter in the 3D view |
| `always_show_sysmon` | bool | `False` | `False` | Settings > Display > **Always Show System Monitor (F3)** | Opens the [System Monitor](https://github.com/ViciousSquid/Fio/wiki/System-Monitor-(SysMon)) expanded at start-up |
| `always_show_io_debug` | bool | `True` | `False` | Settings > Display > **Always Show IO Debug Console** | Shows the Debug Console tab at start-up |
| `font_size` | int 8–24 | `11` | `11` | Settings > Display > **UI Font Size** | Editor font size in points |
| `ui_scale` | `auto` or percent | | `auto` | Settings > Display > **UI Scale** | *Restart.* Size of controls (not text): `auto`, or 65, 70, 75, 80, 85, 90, 100, 110, 125, 150. A hand-written percentage is clamped to 50–200. `auto` is 100% except on macOS, where controls shrink to fit the screen. `QT_SCREEN_SCALE_FACTORS` or `QT_SCALE_FACTOR` in the environment overrides it |
| `vsync` | bool | `True` | `True` | Settings > Display > **Enable V-Sync**; console `vsync` / `r_vsync` (toggle) | *Restart.* Swap interval of the GL surface format |
| `high_dpi_scaling` | bool | `True` | `True` | Settings > Display > **Enable High DPI Scaling** | *Restart.* Qt's high-DPI scaling (never on macOS, where Cocoa handles Retina itself) |
| `macos_native_menu_bar` | bool | | `True` | By hand | macOS only: menus in the system menu bar at the top of the screen. `False` keeps a menu bar inside the window, as on Windows and Linux |
| `big_toolbar_buttons` | bool | `False` | `False` | Settings > Display > **Large Toolbar Buttons** | Larger toolbar icons |
| `animate_connections` | bool | `False` | `False` | Settings > Display > **Animate Connection Lines** | Moving arrows on I/O connection lines in the 2D views |
| `show_hud` | bool | `True` | `True` | Settings > Play Modes > **Show HUD** | The Play HUD |
| `hudopacity` | float 0–100 | `100` | `100` | Console `hudopacity` | HUD opacity in percent |
| `hudfade` | bool | `True` | `True` | Console `hudfade 0\|1` | The health HUD fades in when you take damage |
| `prompt` | `top`, `bottom` or `off` | `top` | `top` | Edit settings.ini | Where Play's opening hint (the **ESC** Pause and **F12** Fullscreen keycaps) shows: right at the top of the view, at the very bottom, or not at all. Read when Play starts |
| `damage_indicators` | bool | `True` | `True` | By hand | Marks at the edge of player one's view pointing towards where damage came from |
| `show_glasses` | bool | `True` | `True` | Settings > Play Modes > **Show glasses** | Draw the player's glasses in Play (split-screen and portal views) |
| `show_whole_world` | bool | | `False` | **View > Show whole world** | Big World maps: load every editor cell. Off (the default), a map whose BigWorldSettings has `editor_streaming` on keeps only the cells around the 3D camera loaded ([BigWorld Plugin](https://github.com/ViciousSquid/Fio/wiki/BigWorld-Plugin)) |
| `show_model_collision` | bool | | `False` | Property Editor > a model's **Collision** section > **Show** | Draw the selected model's collision shape in the views |
| `disable_toasts` | bool | `False` | — | — | In the shipped file; not read |

## [Settings]

| Key | Type | Shipped | Default | Set in | Meaning |
| :--- | :--- | :--- | :--- | :--- | :--- |
| `physics_mode` | `off` / `soma` | | `soma` | Settings > Play Modes > **Physics**; console `phys_mode` | Physics for Play, from the next Play. `off`: no physics engine is loaded and `prop_physics` are scenery. See [Physics](https://github.com/ViciousSquid/Fio/wiki/Physics) |
| `physics` | bool | `True` | — | Written with `physics_mode` | The older on/off switch, kept for older Fio builds. `False` means Off whatever `physics_mode` says; with no `physics_mode`, `True` means Soma |
| `gore` | int 0–3 | | `1` | Settings > Play Modes > **Gore** | Blood thrown when an actor is shot: 0 Off, 1 Normal, 2 Heavy, 3 Verhoeven. An old `True`/`False` reads as Normal/Off |
| `restore_world_on_stop` | bool | `True` | `False` | Settings > Play Modes > **Restore the world when leaving Play** | Stop puts every brush and entity back as it was when Play started |
| `save_mode` | `full` / `delta` / `both` | `full` | `full` | Settings > Play Modes > **Default save mode** | How save and quicksave write a play session. See [Save Games](https://github.com/ViciousSquid/Fio/wiki/Save-Games) |
| `simplified_collision` | bool | `True` | `True` | By hand | Newly placed models collide as their simplified mesh. See [Collision and Tool Textures](https://github.com/ViciousSquid/Fio/wiki/Collision-and-Tool-Textures) |

## [Controls]

| Key | Type | Shipped | Default | Set in | Meaning |
| :--- | :--- | :--- | :--- | :--- | :--- |
| `middle_click_drag` | bool | `True` | value of `MiddleClickDrag`, else `False` | Settings > Mouse > **Middle Click to Drag in 2D Views** | Middle mouse button pans the 2D views. `MiddleClickDrag` (written `middleclickdrag` in the shipped file) is the older name, used only when `middle_click_drag` is absent |
| `invert_mouse` | bool | `False` | `False` | Settings > Mouse > **Invert Mouse Look** | Moving the mouse forward looks down, in Play and in the editor's right-mouse look |
| `p2_turn_sensitivity` | int, °/s | `30` | `10` | Settings > Split Screen > **Turn Sensitivity** (30–500) | How fast player 2 turns with the arrow keys or the right stick |
| `save_layout` | key sequence | | `Ctrl+Shift+S` | By hand | Shortcut of **View > Save Layout** |
| `restore_layout` | key sequence | | `Ctrl+Shift+L` | By hand | Shortcut of **View > Restore Layout** |
| `reset_layout` | key sequence | | `Ctrl+Shift+R` | By hand | Shortcut of **View > Reset Layout** |

## [Shortcuts]

Key sequences in Qt's spelling (`F1`, `Ctrl+K`). They are checked in the 3D view and listed in the shortcuts reference.

| Key | Shipped | Default | Action |
| :--- | :--- | :--- | :--- |
| `key_show_connections` | `F1` | `F1` | Show or hide I/O connection lines |
| `key_toggle_wireframe` | `F2` | `F2` | Toggle wireframe rendering |
| `key_sysmon` | `F3` | `F3` | Toggle the System Monitor |
| `key_console` | | `` ` `` | Open or close the console overlay in Play |
| `key_play_mode` | `F5` | `F5` | Listed in the shortcuts reference; the Play button's own shortcut stays `F5` |

## [KeyBindings]

Console commands bound to keys with the console's `bind` command, one per line: `<key> = <command>`. Key names are percent-encoded (`+` is kept) and a `%` in a command is doubled. The section is rewritten whole whenever a binding changes. See [Console commands](https://github.com/ViciousSquid/Fio/wiki/Console-commands).

## [Tooltips]

| Key | Shipped | Default | Meaning |
| :--- | :--- | :--- | :--- |
| `camera_movement_learned` | `False` | `False` | Set `True` the first time you move the editor camera with `W` `A` `S` `D` in mouse look; the camera-movement hint is then no longer shown |

## [Renderer]

| Key | Type | Shipped | Default | Set in | Meaning |
| :--- | :--- | :--- | :--- | :--- | :--- |
| `renderer` | name | `Classic` | `Classic` | Settings > Display > **Renderer**; the bottom bar's **Renderer** box | `Classic`, `HD_High` or another registered renderer (`hd`, `forward` and letter case are accepted). Switches live. Low-power mode always uses Classic. A renderer that cannot start is not kept: the setting goes back to the one drawing. See [HD_High Renderer](https://github.com/ViciousSquid/Fio/wiki/HD_High-Renderer) |
| `lowpower_mode` | bool | | detected | Settings > Display > **Low-power Mode**; **Auto-Detect Best Settings** | Cheaper lighting shaders with a 48-light budget instead of 128. When absent, on for detected low-power ARM devices and off elsewhere |
| `shadows_enabled` | bool | `True` | not low-power | Settings > Display > **Enable Dynamic Shadows** | Cube-map shadows from lights with `casts_shadows` |
| `shadow_map_size` | int | `1024` | `1024` | By hand | Resolution of shadow cube maps, clamped to 256–2048. A [Light](https://github.com/ViciousSquid/Fio/wiki/Light) whose own `shadow_map_size` is 0 (Default) uses it |
| `sky_cubemap_size` | int | `512` | `384` | By hand | Per-face resolution of the sky cube map made from a panorama, clamped to 64–2048 |
| `occlusion_culling` | bool | `True` | `True` | By hand | GPU occlusion queries cull hidden cells |
| `gui_draw_distance` | float | | `1024` | By hand | How near (world units) a GUI screen must be to the camera to show its GUI, in Play and in the editor; further away it is a blank screen. `0` shows every screen's GUI |
| `geo_batching` | `elements` / `multidraw` / `off` | | `elements` | By hand | How angled brushes' faces are batched; an unknown value is `elements` |

The Settings window removes an old `water_quality` key when it saves (water quality is set per water brush). The old `arm_mode` key is not read; use `lowpower_mode`.

## [Kiosk]

Kiosk mode is Play in the game window, with all editor chrome hidden (`F12` in Play; also how packages are played).

| Key | Type | Shipped | Default | Set in | Meaning |
| :--- | :--- | :--- | :--- | :--- | :--- |
| `window_mode` | `Fullscreen` / `Borderless` / `Windowed` | `Fullscreen` | `Fullscreen` | Settings > Play Modes > **Display Mode**; pause menu > Options > Video | How the game window is shown |
| `res_width` | int 640–7680 | `1280` | `1280` | Settings > Play Modes > **Resolution (Windowed Only)** | Window width in Windowed mode (no larger than the screen) |
| `res_height` | int 480–4320 | `720` | `720` | Same | Window height in Windowed mode |
| `native_surface` | bool | `False` | `False` | Settings > Play Modes > **Present the game on its own window**; console `r_nativekiosk`; follows the renderer choice | Present kiosk frames on a native window of their own. See [Native Kiosk Presentation](https://github.com/ViciousSquid/Fio/wiki/Native-Kiosk-Presentation) |
| `launch_in_editor` | bool | `False` | `False` | Settings > Play Modes > **Launch packages in editor mode** | Opening a [`.fiopak`](https://github.com/ViciousSquid/Fio/wiki/.fiopak-archive) loads its start map in the editor instead of starting kiosk mode |

## [Audio]

| Key | Type | Shipped | Default | Set in | Meaning |
| :--- | :--- | :--- | :--- | :--- | :--- |
| `sound_volume` | int 0–100 | | `100` | Settings > Play Modes > **Sound volume**; pause menu > Options | Volume of every game sound except music |
| `music_volume` | int 0–100 | | `100` | Settings > Play Modes > **Music volume**; pause menu > Options | Volume of what plays from `assets/music` |

## [Appearance]

| Key | Type | Shipped | Default | Set in | Meaning |
| :--- | :--- | :--- | :--- | :--- | :--- |
| `glasses` | style | | `classic` | Settings > Appearance > **Glasses (Player 1)** | Player one's glasses as others see them: `classic`, `cateye_pink`, `pixel_shades`, `sunnies_yellow`, `sunnies_pink`, `sunnies_green`. Player 2 always wears `classic` |
| `pickup_style` | `neon` / `flat` | | `neon` | Settings > Appearance > **Pickup style** | Weapon pickups as square glowing tiles (`neon`) or round badges (`flat`) |
| `pickup_rotates` | bool | | `True` | Settings > Appearance > **Rotates** | Weapon pickups spin during Play |

## [Editor]

| Key | Type | Shipped | Default | Set in | Meaning |
| :--- | :--- | :--- | :--- | :--- | :--- |
| `property_editor_tooltips` | bool | `True` | `True` | Settings > Editor > Tooltips > **Property Editor** | Tooltips on the Property Editor |
| `toolbar_tooltips` | bool | `True` | `True` | Settings > Editor > Tooltips > **Toolbar** | Tooltips on the toolbar |
| `autosave_enabled` | bool | | `True` | Settings > Editor > **Enable Autosave** | Autosave the open map on a timer |
| `autosave_interval` | int, minutes | | `10` | Settings > Editor > **Interval (min)** (5–60) | Autosave interval. A hand-set value is clamped to 1–60; the Settings window shows (and saves) one below 5 as 5 |
| `curve_convert_menu` | `buttons` / `items` / `icon_items` | | `buttons` | By hand | How a brush's right-click menu offers to make it a curve: three small buttons in a row, a menu item each, or a menu item each with its icon. See [Curves](https://github.com/ViciousSquid/Fio/wiki/Curves) |

## [Layout]

Written when the layout is saved (**View > Save Layout**, entering kiosk mode, closing Fio). See [Docking, Layouts and Menus](https://github.com/ViciousSquid/Fio/wiki/Docking-Layouts-and-Menus).

| Key | Shipped | Default | Meaning |
| :--- | :--- | :--- | :--- |
| `geometry` | | — | The main window's geometry (Qt, hex) |
| `state` | | — | The docks and toolbars (Qt, hex) |
| `version` | `4` | `1` | Layout format. A saved `state` from another version is dropped and the default layout is used |
| `scene_hierarchy_collapsed` | `False` | `False` | Whether the [Scene Hierarchy](https://github.com/ViciousSquid/Fio/wiki/Scene-Hierarchy) dock is collapsed |
| `scene_hierarchy_width` | `150` | `200` | Its expanded width in pixels |

## [AssetBrowser]

| Key | Type | Shipped | Default | Set in | Meaning |
| :--- | :--- | :--- | :--- | :--- | :--- |
| `thumbnail_size` | `medium` / `small` / `smallest` | | `smallest` | Right-click blank space in a grid | Thumbnail size: 90, 72 or 58 pixels |
| `WireframePreviews` | bool | `False` | `False` | By hand | Model thumbnails drawn as wireframes instead of rendered, shaded and textured |
| `HideFiopakModels` | bool | `True` | `True` | By hand | Hide models supplied by `.fiopak` archives from the Models tab's home view; opening a pack or folder still shows them. `False` shows all models in the home view |
| `asset_browser_toolbar_size` | `small` / `large` | | `small` | Right-click the space beside the **Tint** and **DECAL** buttons | Size of those two buttons |

See [Asset Browser](https://github.com/ViciousSquid/Fio/wiki/Asset-Browser).

## [GridColours] and [WindowColours]

Set with **Edit > Colours…**. Colours are `#rrggbb`; an invalid one falls back to the default.

| Section | Key | Default | Meaning |
| :--- | :--- | :--- | :--- |
| `[GridColours]` | `major` | `#5a5a5a` | 2D grid major lines |
| `[GridColours]` | `minor` | `#404040` | 2D grid minor lines |
| `[GridColours]` | `background` | `#2b2b2b` | 2D view background |
| `[WindowColours]` | `header` | `#425f5d` | Title bar of the windows floating in the 3D view (SysMon, the pause menu) |

## Other sections

| Section | Key | Default | Set in | Meaning |
| :--- | :--- | :--- | :--- | :--- |
| `[History]` | `recent_files` | empty | Opening and saving maps | JSON list of the five most recent maps (**File > Recent**) |
| `[Plugins]` | `disabled` | empty | **Plugins >** *plugin* **> Enabled** | Comma-separated package names (lower case) of plugins switched off. See [Plugin API](https://github.com/ViciousSquid/Fio/wiki/Plugin-API) |
| `[Visgroups]` | `always_on_top` | `False` | The lock button in the VisGroups window | Keep that window on top of everything. See [View Filters and VisGroups](https://github.com/ViciousSquid/Fio/wiki/View-Filters-and-VisGroups) |

## Source

| What | Where |
| :--- | :--- |
| Which file is used | `editor/user_paths.py` (`settings_path`, `user_data_dir`) |
| Tolerant reading, `.corrupt` | `editor/settings_file.py` (`SettingsParser`, `read_settings`) |
| Saving | `editor/main_window.py: MainWindow.save_config` |
| The Settings window | `editor/SettingsWindow.py` |
| Shipped defaults | `settings.ini` |
