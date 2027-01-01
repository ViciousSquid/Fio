> Applies to Fio 4.0.

# Settings Window

**File > Settings...** opens the **Settings** window. It has six tabs: **Editor**, **Display**, **Play Modes**, **Mouse**, **Appearance** and **Advanced** (*new in 4.0*: the graphics settings that were on other tabs). Every control is stored in `settings.ini`; the key is given with each control below. For the file itself, its defaults and the keys that have no control here, see [settings.ini Reference](https://github.com/ViciousSquid/Fio/wiki/settings.ini-Reference).

## Buttons

| Button | What it does |
|---|---|
| **OK** | Saves the settings and applies them at once. *In 4.0* nothing needs a restart, so there is no Apply & Restart button (see [When a change takes effect](#when-a-change-takes-effect)). |
| **Cancel** | Closes the window without saving. **Esc** does the same. |

## Editor tab

### Layout (*new in 4.0*)

| Choice | What it does |
|---|---|
| **Hammer-inspired** | The 3D, Top, Front and Side views at once in a square, each a panel of its own, which can float separately. Properties and the Asset Browser stand to their right. |
| **Radiant-inspired** | One 2D view, with Top, Side and Front tabs. The default. |

Key: `[View] layout_2d` (`hammer` or `radiant`).

### Autosave

| Control | Range | Key |
|---|---|---|
| **Enable Autosave** | | `[Editor] autosave_enabled` |
| **Interval (min):** | 5–60 | `[Editor] autosave_interval` |

Autosave writes the open map to an autosave file in the `maps` folder, only when it has unsaved changes. The time runs from the first unsaved change. *New in 4.0:* the map's [navigation](https://github.com/ViciousSquid/Fio/wiki/Navigation) is autosaved with it, as `navigation/<map name>-<key>_autosave.json`. Open the autosaved map and its navigation comes with it.

### 3D View

| Control | What it does | Key |
|---|---|---|
| **Highlight selected brushes** | A selected brush is tinted and outlined in the 3D view. | `[Display] sync_selection` |
| **Click to select in 3D view** | A plain left click selects in the 3D view. Off, only `Shift`+click does. | `[Display] click_select_3d` |
| **Hidden lights give no light** | While editing, a light hidden with `H` stops lighting until it is shown again. In Play a hidden light never lights. | `[Display] hide_hidden_lights` |
| **Focus Player_Start on load** | A map opens with the 3D camera exactly at its Player Start, facing the way the player will. Off, the camera opens above and behind it, looking down. | `[Display] place_camera_at_player_start` |
| **Tool Brush Opacity:** (0–100%) | How opaque trigger, gravity volume and clip brushes are in the 3D view while editing. | `[Display] ToolOpacity` |

### Tooltips

One list: **Property Editor**, **Toolbar**, **Both** or **None**. Which parts of the editor show tooltips. Keys: `[Editor] property_editor_tooltips` and `[Editor] toolbar_tooltips`.

### 2D Views

| Control | What it does | Key |
|---|---|---|
| **Show connection lines** | I/O connection lines in the editor's 2D and 3D views (also `F12` and **View > Connection Links**). | `[Display] show_connections` |
| **Locked items not selectable** | Locked objects cannot be selected in the 2D views. | `[Display] locked_not_selectable_2d` |

### Cache (*new in 4.0*)

**Load textures and models before a map opens** (`[Editor] preload_assets`, on by default): the splash, or the loading panel, stays until everything the map uses is ready (a minute at most). Off, the map opens at once, and textures and models load as they are seen: a picture not ready yet is a question mark. Turn it off for very large maps, or very large textures.

Shows how much the thumbnail and material caches take on disk. **Clear Cache** empties them; they are made again as they are needed. **Max size:** (`[Editor] cache_limit_mb`, 32–65536 MB) keeps them under a limit: the least recently used files go first.

## Display tab

| Control | What it does | Key |
|---|---|---|
| **Show FPS Counter** | Frames per second in the 3D view. | `[Display] show_fps` |
| **Always Show System Monitor (F3)** | Shows [SysMon](https://github.com/ViciousSquid/Fio/wiki/System-Monitor-(SysMon)), from when it is ticked and at every start. | `[Display] always_show_sysmon` |
| **Enable High DPI Scaling** | The editor follows the screen's own scale. | `[Display] high_dpi_scaling` |
| **Large Toolbar Buttons** | Bigger toolbar buttons. | `[Display] big_toolbar_buttons` |
| **UI Font Size:** (8–24) | The size of the editor's text. | `[Display] font_size` |
| **UI Scale:** | The size of everything in the editor, 65–150%. **Auto** is 100%. | `[Display] ui_scale` |
| **Animate Connection Lines (Moving Arrows)** | Arrows travel along the connection lines. | `[Display] animate_connections` |

**Advanced Graphics Settings...** goes to the Advanced tab.

3.6's **Toolbar Zoom** and **Always Show IO Debug Console** are gone: the [Debug console](https://github.com/ViciousSquid/Fio/wiki/Debug-console) is always there, beside Properties.

## Play Modes tab

### Gameplay

| Control | What it does | Key |
|---|---|---|
| **Physics:** | **Soma**, Fio's physics, or **Off**, which leaves every `prop_physics` as scenery. From the next Play. | `[Settings] physics_mode` |
| **Gore:** | Off, Normal, Heavy or Verhoeven: how much blood an actor throws when shot (see [Gore levels](https://github.com/ViciousSquid/Fio/wiki/Monster#gore)). A change applies at once, in Play too. | `[Settings] gore` (stored as the index) |
| **Show HUD (health, etc.)** | The in-game HUD. | `[Display] show_hud` |
| **Restore the world when leaving Play** | Stop puts every brush and entity back as it was when Play started. Off, what Play changed stays in the map. | `[Settings] restore_world_on_stop` |
| **Corpses remain** | The dead stay where they fell (250 at most, 100 at quality Low). Off, they are gone after a while. | `[Settings] corpses_remain` |

### Play-session Save Mode

| Control | What it does | Key |
|---|---|---|
| **Default save mode:** | **Full**: a complete, self-contained save. **Delta**: only the changes from the original level; smallest, but needs the base map. **Both**: a delta plus a complete fallback. See [Save Games](https://github.com/ViciousSquid/Fio/wiki/Save-Games). | `[Settings] save_mode` |

### Audio

| Control | Range | Key |
|---|---|---|
| **Sound volume:** | 0–100% | `[Audio] sound_volume` |
| **Music volume:** | 0–100% | `[Audio] music_volume` |

Music is what plays from `assets/music`; everything else is sound. The pause menu's **Options** set the same two values.

**Launch packages in editor mode** (`[Kiosk] launch_in_editor`): a [package](https://github.com/ViciousSquid/Fio/wiki/.fiopak-archive) that is opened stays in the editor instead of starting as a game.

**Run games' own code** (`[Settings] run_game_code`, on; *new in 4.0*): a game's [own code](https://github.com/ViciousSquid/Fio/wiki/Game-Code) runs in Play, in its sandbox. Off, no game's code is run, and the console says so.

## Mouse tab

| Control | What it does | Key |
|---|---|---|
| **Invert Mouse Look** | Moving the mouse forward looks down, in Play and in the editor's right-mouse look. | `[Controls] invert_mouse` |
| **Mouse Speed:** (10–200%) | How fast the view turns with the mouse in Play. | `[Controls] mouse_speed` |
| **Middle Click to Drag in 2D Views** | Dragging with the middle mouse button pans the 2D views. | `[Controls] middle_click_drag` |

## Appearance tab

### Character

*New in 4.0; it replaces the glasses.* Who you are to everyone else: the other player in split-screen, mirrors, portals, and the Third Person and Overhead cameras. **Player 1** and **Player 2** each have their own. What is chosen is framed in orange for Player 1 and in green for Player 2; the others are faint, and the chosen character walks.

- The character: **Marine**, **Brute**, **Hazmat** or **Flyer** (`[Appearance] character`, `p2_character`). Until you choose, Player 1 is Hazmat and Player 2 is the Marine.
- The helmet: none, the soldier's (`variant1`) or the hazmat hood in the colour of the suit (`variant2`) (`helmet`, `p2_helmet`). Hazmat always wears his hood.
- The colour of the Marine's suit, of the hazmat suit and of the flyer, each remembered on its own (`suit_colour`, `hazmat_colour`, `flyer_colour`, and the same with `p2_`, as `#rrggbb`).

A **Flyer** flies only in maps and games that let players fly; in any other it is seen as a flyer and walks. [Multiplayer](https://github.com/ViciousSquid/Fio/wiki/Multiplayer#characters) has characters of its own to choose from.

### Pickups

How weapon pickups look in the world.

| Control | What it does | Key |
|---|---|---|
| **Pickup style:** | **Coins**: round spinning coins, the default *in 4.0*. **Neon**: square glowing tiles. | `[Appearance] pickup_style` (`flat` or `neon`) |
| **Rotates** | Weapon pickups spin about their vertical axis in Play. | `[Appearance] pickup_rotates` |

### Player 2 (Split-Screen)

**Turn Sensitivity:** (30–500 °/s, `[Controls] p2_turn_sensitivity`): how fast player 2 turns in [split-screen](https://github.com/ViciousSquid/Fio/wiki/Split‐Screen). 30 counts as 150.

## Advanced tab

*New in 4.0: one place for all graphics settings.* What the levels have and cost is in [Renderer and Quality](https://github.com/ViciousSquid/Fio/wiki/Renderer).

| Control | What it does | Key |
|---|---|---|
| **Quality** | **Automatic**, **Low**, **Medium**, **High** or **Ultra**: sets every slider below at once. Also **View > Quality**, and `F11` in Play goes to the next one. | `[Renderer] quality` |
| **Detect** | Sets everything to what suits this computer. | |
| **Reset** | Gives every slider back to the level of quality. | |
| **V-Sync** | A new picture waits for the screen: no tearing. | `[Display] vsync` |
| **Display Mode:** | How `F1` in Play shows the game: Fullscreen, Borderless or Windowed. | `[Kiosk] window_mode` |
| **Width:** / **Height:** | The window's size, 640–7680 by 480–4320. Shown only for Windowed. | `[Kiosk] res_width`, `[Kiosk] res_height` |
| **Dynamic shadows** | All shadows of lamps and sun. Fio never switches them off by itself. | `[Renderer] shadows_enabled` |

Under these are the sliders, one for each graphics setting, in the groups Picture, Shadows, Textures, Water, Distance and Effects. Hold the pointer on a name and it says what it does and costs. A double click gives a slider back to the level of quality. They are all listed, with their keys, in [settings.ini Reference](https://github.com/ViciousSquid/Fio/wiki/settings.ini-Reference#graphics-sliders).

## When a change takes effect

Everything applies as soon as you press **OK**; nothing needs a restart. **Physics** and **Restore the world when leaving Play** count from the next Play.

## Source

`SETTINGS_TABS` in `app/fio-app/src/settings.rs` lists the tabs and their controls; `settings_ui.rs` draws the window and applies the changes after **OK**.
