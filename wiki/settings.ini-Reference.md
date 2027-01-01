> Applies to Fio 4.0.

# settings.ini Reference

`settings.ini` holds Fio's editor and game settings. Most of it is written by the [Settings window](https://github.com/ViciousSquid/Fio/wiki/Settings-Window) (**File > Settings...**); the rest by menus, panels and console commands that remember a choice, or by hand. This page lists every section and key, what each does, its value in the shipped file, the value Fio uses when the key is absent, and where it is set.

Fio 4.0 and Fio 3.6 can share one file: 4.0 changes only its own keys and leaves every other line exactly as it was. A key marked *not read in 4.0* is kept (and, if it has a control, saved), but Fio 4.0 does not act on it.

## Where the file lives

| How Fio runs | File used |
| :--- | :--- |
| Source checkout whose folder can be written | `settings.ini` in the checkout |
| Source checkout that is read-only | The per-user copy (below) |
| A packaged Fio | Always the per-user copy, never the install folder |

The per-user folder is `~/Library/Application Support/Fio` on macOS, `%APPDATA%\Fio` on Windows, and `$XDG_DATA_HOME/Fio` (normally `~/.local/share/Fio`) elsewhere. The first time it is used, the install's own `settings.ini` (the shipped defaults, or what an earlier build saved there) is copied into it.

## How it is read and written

- It is a standard INI file. Section names are case-sensitive; key names are not (`ToolOpacity` and `toolopacity` are the same key). A line that starts with `#` or `;` is a comment.
- A value that cannot be read (`font_size = big`) counts as absent: the default is used.
- 4.0 changes the one line a setting is on, or adds the line to its section; comments, order and keys it does not know stay as they are.
- Every save writes a temporary file and swaps it in, so a failed write never leaves the file truncated.
- *In 4.0* a damaged file, with no settings in it that can be read, is set aside as `settings.ini.corrupt` and the console says so. Fio starts with the defaults.

*In 4.0* nothing set in the Settings window needs a restart: it takes effect when the Settings window is closed with **OK**, or at once when set from a menu, the bottom bar or the console.

In the tables, **Shipped** is the value in the repository's `settings.ini` (blank: the key is not in it), and **Default** is what Fio uses when the key is missing.

## [Display]

| Key | Type | Shipped | Default | Set in | Meaning |
| :--- | :--- | :--- | :--- | :--- | :--- |
| `show_caulk` | bool | `True` | — | — | Obsolete: nothing reads it, and Fio no longer writes it |
| `sync_selection` | bool | `True` | `True` | Settings > Editor > **Highlight selected brushes** | The selected brush is tinted and outlined in the 3D view; off, only its gizmo shows it. |
| `click_select_3d` | bool | `True` | `True` | Settings > Editor > **Click to select in 3D view** | A plain left click selects in the 3D view, as `Shift`+click does (a press on the gizmo still drags it). |
| `hide_hidden_lights` | bool | | `False` | Settings > Editor > **Hidden lights give no light** | A light hidden with `H` stops lighting the editor's 3D view until shown again. In Play a hidden light never lights. |
| `place_camera_at_player_start` | bool | `True` | `True` | Settings > Editor > **Focus Player_Start on load** | Loading a map moves the 3D camera to the Player Start and centres the 2D views on it. Off, the camera opens above and behind it |
| `selection_transparency` | int 0–100 | `50` | — | — | Obsolete: nothing reads it, and Fio no longer writes it |
| `ToolOpacity` | int 0–100 | `30` | `30` | Settings > Editor > **Tool Brush Opacity** | How opaque clip, trigger and gravity brushes are drawn in the 3D view while editing (never drawn in Play). Out-of-range values are clamped. See [Collision and Tool Textures](https://github.com/ViciousSquid/Fio/wiki/Collision-and-Tool-Textures) |
| `show_connections` | bool | `True` | `True` | Settings > Editor > **Show connection lines**, `F12`, **View > Connection Links** | I/O connection lines in the 2D and 3D views |
| `locked_not_selectable_2d` | bool | `True` | `False` | Settings > Editor > **Locked items not selectable** | Locked brushes and entities cannot be selected in the 2D views |
| `show_fps` | bool | `True` | `False` | Settings > Display > **Show FPS Counter**; console `fps` | FPS counter in the 3D view |
| `always_show_sysmon` | bool | `False` | `False` | Settings > Display > **Always Show System Monitor (F3)** | Opens the [System Monitor](https://github.com/ViciousSquid/Fio/wiki/System-Monitor-(SysMon)) expanded at start-up |
| `always_show_io_debug` | bool | `True` | — | — | 3.6's. *Not read in 4.0*: the console is always beside Properties |
| `font_size` | int 8–24 | `11` | `11` | Settings > Display > **UI Font Size** | Editor font size in points |
| `ui_scale` | `auto` or percent | | `auto` | Settings > Display > **UI Scale** | Size of everything in the editor. A percentage is clamped to 50–200. `auto` is 100% |
| `vsync` | bool | `True` | `True` | Settings > Advanced > **V-Sync**; console `vsync` / `r_vsync` | Ties drawing to the display. The `vsync` command and the Settings box act at once |
| `high_dpi_scaling` | bool | `True` | `True` | Settings > Display > **Enable High DPI Scaling** | High-DPI scaling (the editor follows the screen's scale). |
| `macos_native_menu_bar` | bool | | `True` | By hand | macOS only: menus in the system menu bar at the top of the screen. `False` keeps a menu bar inside the window, as on Windows and Linux. |
| `big_toolbar_buttons` | bool | `False` | `False` | Settings > Display > **Large Toolbar Buttons** | Larger toolbar icons |
| `toolbar_hidden` | text | (none) | | Right-click the toolbar | *New in 4.0.* The buttons taken off the toolbar, separated by commas: `select`, `brush`, `clone`, `rotate90`, `drop`, `merge`, `subtract`, `clip`, `curves`, `terrain`, `generator`, `surface`, `cutscenes`, `snap`, `grid3d`, `visgroups`, `isolate` |
| `animate_connections` | bool | `False` | `False` | Settings > Display > **Animate Connection Lines** | Moving arrows on I/O connection lines in the 2D views |
| `show_hud` | bool | `True` | `True` | Settings > Play Modes > **Show HUD** | The Play HUD |
| `hudopacity` | float 0–100 | `100` | `100` | Console `hudopacity` | HUD opacity in percent |
| `hudfade` | bool | `True` | `True` | Console `hudfade 0\|1` | The health HUD fades in when you take damage |
| `damage_indicators` | bool | `True` | `True` | By hand | Marks at the edge of player one's view pointing towards where damage came from |
| `show_model_collision` | bool | | `False` | Property Editor > a model's **Collision** section > **Show** | Draw the selected model's collision shape in the views |
| `prompt` | `top` / `bottom` / `off` | `top` | `top` | By hand | Where Play's opening key hints stand |
| `show_glasses` | bool | `True` | — | — | 3.6's. Not read: the glasses gave way to the characters |
| `disable_toasts` | bool | `False` | — | — | In the shipped file; not read |

## [Settings]

| Key | Type | Shipped | Default | Set in | Meaning |
| :--- | :--- | :--- | :--- | :--- | :--- |
| `physics_mode` | `off` / `soma` | | `soma` | Settings > Play Modes > **Physics**; console `phys_mode` | Physics for Play, from the next Play. `off`: no physics engine is loaded and `prop_physics` are scenery. See [Physics](https://github.com/ViciousSquid/Fio/wiki/Physics). |
| `physics` | bool | `True` | — | Written with `physics_mode` | The older on/off switch, kept for older Fio builds. `False` means Off whatever `physics_mode` says; with no `physics_mode`, `True` means Soma. |
| `gore` | int 0–3 | | `1` | Settings > Play Modes > **Gore** | Blood thrown when an actor is shot: 0 Off, 1 Normal, 2 Heavy, 3 Verhoeven ([Gore levels](https://github.com/ViciousSquid/Fio/wiki/Monster#gore)) |
| `restore_world_on_stop` | bool | `True` | `True` | Settings > Play Modes > **Restore the world when leaving Play** | Stop puts every brush and entity back as it was when Play started. Off, what Play changed stays in the map. *New in 4.0:* on when the key is missing (3.6: off) |
| `run_game_code` | bool | `True` | `True` | Settings > Play Modes > **Run games' own code** | A game's [own code](https://github.com/ViciousSquid/Fio/wiki/Game-Code) runs in Play, in its sandbox. *New in 4.0* |
| `corpses_remain` | bool | | `True` | Settings > Play Modes > **Corpses remain**; the game's menu | The dead stay where they fell. *New in 4.0* |
| `announcer` | `Male` / `Female` | | `Male` | [Multiplayer](https://github.com/ViciousSquid/Fio/wiki/Multiplayer)'s settings > **Announcer** | Whose voice calls the match. *New in 4.0* |
| `save_mode` | `full` / `delta` / `both` | `full` | `full` | Settings > Play Modes > **Default save mode** | How save and quicksave write a play session. See [Save Games](https://github.com/ViciousSquid/Fio/wiki/Save-Games) |
| `simplified_collision` | bool | `True` | `True` | By hand | Newly placed models collide as their simplified mesh. See [Collision and Tool Textures](https://github.com/ViciousSquid/Fio/wiki/Collision-and-Tool-Textures) |

## [Controls]

| Key | Type | Shipped | Default | Set in | Meaning |
| :--- | :--- | :--- | :--- | :--- | :--- |
| `middle_click_drag` | bool | `True` | value of `MiddleClickDrag`, else `True` | Settings > Mouse > **Middle Click to Drag in 2D Views** | Middle mouse button pans the 2D views. `MiddleClickDrag` (written `middleclickdrag` in the shipped file) is the older name, used only when `middle_click_drag` is missing |
| `invert_mouse` | bool | `False` | `False` | Settings > Mouse > **Invert Mouse Look** | Moving the mouse forward looks down, in Play and in the editor's right-mouse look |
| `mouse_speed` | int 10–200 | | `100` | Settings > Mouse > **Mouse Speed**; the game's menu | How fast the view turns with the mouse in Play, in percent. *New in 4.0* |
| `p2_turn_sensitivity` | int, °/s | `30` | `150` | Settings > Appearance > Player 2 > **Turn Sensitivity** (30–500) | How fast player 2 turns with the arrow keys or the right stick. *In 4.0* 30 and below, or no value, counts as 150 |
| `save_layout` | key sequence | | `Ctrl+Shift+S` | By hand | Shortcut of **View > Save Layout**. |
| `restore_layout` | key sequence | | `Ctrl+Shift+L` | By hand | Shortcut of **View > Restore Layout**. |
| `reset_layout` | key sequence | | `Ctrl+Shift+R` | By hand | Shortcut of **View > Reset Layout**. |

## [Shortcuts]

The keys of a few commands can be moved here, by hand; a key is written as `F5`, `Ctrl+P` and so on. A key that cannot be read is ignored and the default used. The editor's other keys are fixed ([Docking, Layouts and Menus](https://github.com/ViciousSquid/Fio/wiki/Docking-Layouts-and-Menus)), and [`bind`](https://github.com/ViciousSquid/Fio/wiki/Console-commands) ties your own keys to console commands.

| Key | Default | What it does |
|---|---|---|
| `key_show_connections` | `F12` | Connection links on or off |
| `key_sysmon` | `F3` | [System Monitor](https://github.com/ViciousSquid/Fio/wiki/System-Monitor-(SysMon)) |
| `key_play_mode` | `F5` | Play / Stop |
| `key_cycle_renderer` | `F11` | Next level of quality, in Play |
| `key_console` | `` ` `` | Play's console. The key below Escape opens it too |
| `key_toggle_wireframe` | `F2` | Wireframe on or off, as `r_wireframe` does |

## [KeyBindings]

Console commands bound to keys with the console's `bind` command, one per line: `<key> = <command>`. Key names are percent-encoded (`+` is kept) and a `%` in a command is doubled. See [Console commands](https://github.com/ViciousSquid/Fio/wiki/Console-commands).

## [Tooltips]

`camera_movement_learned` is Fio 3.6's; 4.0 does not read it.

## [Renderer]

*New in 4.0.* See [Renderer and Quality](https://github.com/ViciousSquid/Fio/wiki/Renderer).

| Key | Type | Shipped | Default | Set in | Meaning |
| :--- | :--- | :--- | :--- | :--- | :--- |
| `quality` | `auto`, `low`, `medium`, `high`, `ultra` | `auto` | `auto` | Settings > Advanced > **Quality**; **View > Quality**; `F11` in Play; console `r_quality` | The level of quality. `auto` is what suits the computer |
| `shadows_enabled` | bool | `True` | `True` | Settings > Advanced > **Dynamic shadows**; console | All shadows of lamps and sun |
| `lowpower_mode` | bool | | `False` | — | 3.6's. `True` is read as quality Low while there is no `quality` |

### Graphics sliders

In `[Renderer]` as well, one key for each slider of **Settings > Advanced**. `auto`, or no line, is what the level of quality has. A value of your own stays at every level.

| Group | Slider | Key | Values | What it does |
|---|---|---|---|---|
| Picture | **Lighting** | `lighting` | `simple`, `full` | [Simple or full](https://github.com/ViciousSquid/Fio/wiki/Renderer#simple-and-full-lighting). The largest step of all after the render scale |
| Picture | **Render scale** | `render_scale` | 50–200 | How many pixels the 3D view is drawn with, in percent. The surest gain of all: 50 draws a quarter of them. Text and menus stay sharp |
| Picture | **Antialiasing** | `antialiasing` | 0, 1, 2, 4, 8 | How edges are smoothed: off, a filter over the picture, or that many samples in each pixel |
| Picture | **Sky quality** | `sky_cubemap_size` | 64–2048 | How fine the sky picture is |
| Picture | **Frame rate limit** | `frame_limit` | 0 (none)–240 | No more pictures a second than this. Saves power, heat and fan noise |
| Shadows | **Shadow quality** | `shadow_map_size` | 256–2048 | The size of a lamp's shadow picture. A [Light](https://github.com/ViciousSquid/Fio/wiki/Light) whose own is 0 uses it |
| Shadows | **Shadowed lights** | `shadow_lamps` | 1, 2 | How many lamps cast shadows at once, beside the sun |
| Shadows | **Sun shadows** | `sun_shadows` | `True`, `False` | The shadows the sun casts |
| Shadows | **Largest lamp shadow** | `shadow_map_limit` | 512–4096 | A limit for lamps that ask for more |
| Shadows | **Shadow edges** | `shadow_edges` | 0, 1, 2 | Hard, less soft or soft |
| Shadows | **Sun shadow size** | `sun_shadow_size` | 1024–4096 | The size of the sun's shadow picture |
| Shadows | **Cloud shadows** | `cloud_shadows` | `True`, `False` | What a procedural sky's clouds throw on the ground |
| Shadows | **Player shadows** | `playershadows` | `True`, `False` | Players and monsters throw their own shape as a shadow. Off until you switch it on |
| Textures | **Texture memory** | `texture_memory` | MB | What the textures of a map may take together. Above that the largest are shrunk first |
| Textures | **Smallest texture** | `texture_smallest` | 64–1024 | They are shrunk to no less than this |
| Textures | **Anisotropy** | `anisotropy` | 2, 4, 8, 16 | How sharp textures stay at a slant |
| Textures | **Surface depth** | `parallax` | 0–4 | How deep bricks and tiles look. 0 is off. The console's `r_parallax` |
| Textures | **Surface relief** | `material_maps` | `True`, `False` | The bumps, gloss and metal of a texture ([Material Maps](https://github.com/ViciousSquid/Fio/wiki/Material-Maps)) |
| Textures | **Texture sharpness** | `lodbias` | -16–16 | Lower is sharper at a distance. The console's `r_lodbias` |
| Water | **Water quality** | `water_detail` | 0, 1, 2 | 2: each water as its map made it. 1: none reflects what is on the screen. 0: nor does it bend what is behind it |
| Water | **Water surface** | `water_grid` | 16, 32, 64 | How many pieces across a water's waves are |
| Water | **Water ripples** | `water_ripples` | `True`, `False` | The small ripples on every water |
| Water | **Water caustics** | `water_caustics` | `True`, `False` | The dancing light water throws round it |
| Water | **Water on the lens** | `lens_water` | `True`, `False` | Drops on the view as you come out of water |
| Water | **Reflections** | `reflections` | 8–48 | How far shiny surfaces look across the picture for what they mirror |
| Water | **Screen reflections** | `screen_reflections` | `True`, `False` | What is on the screen, mirrored in floors and water. Among the dearest |
| Water | **Reflection probes** | `reflection_probes` | `True`, `False` | The surroundings a [Reflection Probe](https://github.com/ViciousSquid/Fio/wiki/Reflection-Probe) pictures. Off, the sky is shown |
| Water | **Reflection probe size** | `probe_size` | 32–256 | The width of each of its views |
| Water | **Mirrors** | `mirrors` | 0–8 | How many [mirrors](https://github.com/ViciousSquid/Fio/wiki/Mirrors) are drawn at once |
| Water | **Mirror and portal size** | `inner_view_scale` | 25–100 | How many pixels a view in a mirror or through a portal has, in percent |
| Distance | **Object distance** | `model_distance` | 25–100 | How far off models are drawn, in percent of the view distance |
| Distance | **Object detail** | `model_detail` | 25–400 | How far off models keep their finer shapes |
| Distance | **Smallest object** | `smallest_object` | 0–16 | Models smaller than this many pixels are left out |
| Distance | **Terrain detail** | `terrain_detail` | 25–200 | How far off the ground keeps its finer shapes |
| Distance | **Grass** | `grass` | 0, 50, 100 | None, the near half, or all of it |
| Distance | **Screens drawn from** | `gui_draw_distance` | 256–4096, 0 (any) | How near you must be for a GUI screen to be drawn |
| Distance | **Lights at once** | `lights_at_once` | 32–512 | How many lamps shine at a time, the nearest first |
| Distance | **Scorch marks** | `decals` | `True`, `False` | What an explosion leaves on a wall |
| Distance | **Bodies that stay** | `bodies` | 100, 250 | How many dead lie about at most in a match |
| Effects | **Ambient occlusion** | `ambient_occlusion` | 0, 6, 12, 16 | The soft dark where things meet |
| Effects | **Bloom** | `bloom` | `True`, `False` | The glow round what is very bright |
| Effects | **Sun shafts** | `sun_shafts` | `True`, `False` | Rays past an edge that hides the sun |
| Effects | **Light cookies** | `light_cookies` | `True`, `False` | The pictures lamps project |
| Effects | **Fog volumes** | `fog_volumes` | 0–3 | The fog brushes of a map: off, flat, half the steps, full |
| Effects | **Heat haze** | `heat_haze` | `True`, `False` | The shimmer over fires and explosions |
| Effects | **Muzzle light** | `muzzle_light` | `True`, `False` | A shot fired in the dark lights what is near |
| Effects | **Clouds** | `clouds` | `True`, `False` | Moving clouds, where a map has any |
| Effects | **Particles** | `particles` | 0, 25, 50, 100 | Smoke, steam, sparks and mist, in percent |
| Effects | **Film grain** | `film_grain` | `True`, `False` | Fine noise over the picture |
| Effects | **Vignette** | `vignette` | `True`, `False` | Darker corners |
| Effects | **Radiosity** | `radiosity` | `True`, `False` | Light from the sky that bounces indoors |

`renderer`, `occlusion_culling`, `geo_batching`, `water_quality` and `arm_mode` are 3.6's and are not read.

## [Kiosk]

Kiosk mode is Play with the whole window to itself and the editor hidden (`F1` in Play, or start Fio with `--kiosk`).

| Key | Type | Shipped | Default | Set in | Meaning |
| :--- | :--- | :--- | :--- | :--- | :--- |
| `window_mode` | `Fullscreen` / `Borderless` / `Windowed` | `Fullscreen` | `Fullscreen` | Settings > Advanced > **Display Mode**; pause menu > Options > Video | How the game window is shown |
| `res_width` | int 640–7680 | `1280` | `1280` | Settings > Advanced > **Resolution (Windowed Only)** | Window width in Windowed mode (no larger than the screen) |
| `res_height` | int 480–4320 | `720` | `720` | Same | Window height in Windowed mode |
| `native_surface` | bool | | — | — | 3.6's. *Not read in 4.0*: 4.0 always presents straight to its window ([Native Kiosk Presentation](https://github.com/ViciousSquid/Fio/wiki/Native-Kiosk-Presentation)) |
| `launch_in_editor` | bool | `False` | `False` | Settings > Play Modes > **Launch packages in editor mode** | Opening a [`.fiopak`](https://github.com/ViciousSquid/Fio/wiki/.fiopak-archive) loads its start map in the editor instead of starting kiosk mode. |

## [Audio]

| Key | Type | Shipped | Default | Set in | Meaning |
| :--- | :--- | :--- | :--- | :--- | :--- |
| `sound_volume` | int 0–100 | | `100` | Settings > Play Modes > **Sound volume**; pause menu > Options | Volume of every game sound except music |
| `music_volume` | int 0–100 | | `100` | Settings > Play Modes > **Music volume**; pause menu > Options | Volume of what plays from `assets/music` |

## [Appearance]

| Key | Type | Shipped | Default | Set in | Meaning |
| :--- | :--- | :--- | :--- | :--- | :--- |
| `character`, `p2_character` | name | | `hazmat`, `<None>` | Settings > Appearance > **Character** | Who the first and the second player are: `<None>` (Marine), `variant1` (Brute), `hazmat`, `flyer`. For the first player, `<None>` counts only with a `helmet` or `suit_colour` beside it, as the window writes them. |
| `helmet`, `p2_helmet` | name | | as he comes | Settings > Appearance > **Character** | `<None>`, `variant1` (the soldier's) or `variant2` (the hazmat hood). Hazmat always wears his. |
| `suit_colour`, `p2_suit_colour` | `#rrggbb` | | green | Settings > Appearance > **Suit Colour** | The colour of the Marine's suit. |
| `hazmat_colour`, `flyer_colour`, `p2_hazmat_colour`, `p2_flyer_colour` | `#rrggbb` | | each one's own | The same | The colour of the hazmat suit and of the flyer. |
| `pickup_style` | `flat` / `neon` | | `flat` | Settings > Appearance > **Pickup style** | Weapon pickups as round coins (`flat`, **Coins** in Settings and the default *in 4.0*) or square glowing tiles (`neon`) |
| `pickup_rotates` | bool | | `True` | Settings > Appearance > **Rotates** | Weapon pickups spin during Play |

## [Editor]

| Key | Type | Shipped | Default | Set in | Meaning |
| :--- | :--- | :--- | :--- | :--- | :--- |
| `property_editor_tooltips` | bool | `True` | `True` | Settings > Editor > Tooltips > **Property Editor** | Tooltips on the Property Editor. |
| `toolbar_tooltips` | bool | `True` | `True` | Settings > Editor > Tooltips > **Toolbar** | Tooltips on the toolbar. |
| `texture_lock` | bool | `True` | absent | Asset Browser > Textures > the padlock | On, textures go with their brush and stretch as it is resized; off, they stay where they are. |
| `swap_guide` | bool | | on | LogicSwap's page > **Start here** | *New in 4.0.* **Start here** opens by itself on a [LogicSwap](https://github.com/ViciousSquid/Fio/wiki/LogicSwap). Off, the **?** button still opens it. |
| `scout_in_play` | bool | | on | Navigation tab > Scout > **Scout maps in Play** | *New in 4.0.* A map with monsters and no mesh is scouted as it is played ([Navigation](https://github.com/ViciousSquid/Fio/wiki/Navigation#maps-without-a-mesh)). |
| `navigation_guide` | bool | `True` | absent | Navigation tab > Start here > **Don't show this again** | *New in 4.0.* **Start here** opens by itself with the Navigation tab. Off, the **?** button still opens it. |
| `autosave_enabled` | bool | | `True` | Settings > Editor > **Enable Autosave** | Autosave the open map on a timer |
| `autosave_interval` | int, minutes | | `10` | Settings > Editor > **Interval (min)** (5–60) | Autosave interval. The Settings window shows (and saves) one below 5 as 5 |
| `cache_limit_mb` | int, MB | | `1024` | Settings > Editor > Cache > **Max size** | How large the disk caches may be. The least recently used files go first |
| `preload_assets` | bool | | `True` | Settings > Editor > Cache > **Load textures and models before a map opens** | Off, a map opens at once and its textures and models load as they are seen |
| `curve_convert_menu` | `buttons` / `items` / `icon_items` | | `buttons` | By hand | How a brush's right-click menu offers to make it a curve: three small buttons in a row, a menu item each, or a menu item each with its icon. See [Curves](https://github.com/ViciousSquid/Fio/wiki/Curves) |

## [Layout]

Written when the layout is saved (**View > Save Layout**, or closing Fio). See [Docking, Layouts and Menus](https://github.com/ViciousSquid/Fio/wiki/Docking-Layouts-and-Menus).

| Key | Shipped | Default | Meaning |
| :--- | :--- | :--- | :--- |
| `docks` | | — | *New in 4.0.* Where each panel is, whether it shows, and the sizes between them |
| `toolbar` | | right | *New in 4.0.* Where the toolbar is: right, top, bottom, or floating at a place |
| `window` | | maximised | *New in 4.0.* The window's width, height, left and top in pixels, then `max` (maximised) or `own` |
| `console_pinned` | | `False` | *New in 4.0.* The console stays in view in Play ([Debug console](https://github.com/ViciousSquid/Fio/wiki/Debug-console)) |
| `panel_windows`, `panel_windows_hammer` | | | *New in 4.0.* The panels in windows of their own, and where: `name,width,height,x,y;...` |
| `console_height` | | `0.3` | *New in 4.0.* Its share of the height there, `0.1` to `0.9` |
| `navigation`, `navigation_hammer` | | expanded | *New in 4.0.* The Navigation tab's size in the Radiant and the Hammer layout: `expanded` or `shrunk`, then the three sizes dragged to (`-` where none was) |
| `scene_hierarchy_collapsed` | `False` | `False` | Whether the [Scene Hierarchy](https://github.com/ViciousSquid/Fio/wiki/Scene-Hierarchy) dock is collapsed |
| `scene_hierarchy_width` | `150` | `200` | Its width in pixels |

`geometry`, `state` and `version` are Fio 3.6's layout. 4.0 leaves them alone, so each version keeps its own.

## [AssetBrowser]

| Key | Type | Shipped | Default | Set in | Meaning |
| :--- | :--- | :--- | :--- | :--- | :--- |
| `thumbnail_size` | `medium` / `small` / `smallest` | | `smallest` | **View > Thumbnail Size** | Thumbnail size: 90, 72 or 58 pixels |
| `WireframePreviews` | bool | `False` | `False` | By hand | Model thumbnails drawn as wireframes instead of rendered, shaded and textured |
| `hidden_packs` | text | | | The checkboxes in the Asset Browser's folder panel | *New in 4.0.* The packs unticked there: their file names, with `\|` between |
| `HideFiopakTextures`, `HideFiopakModels` | bool | `True` | | — | *Not read in 4.0*, which has a checkbox for each pack instead |

See [Asset Browser](https://github.com/ViciousSquid/Fio/wiki/Asset-Browser).

## [GridColours] and [WindowColours]

Set with **Edit > Colours…**. Colours are `#rrggbb`; an invalid one falls back to the default. The grid's defaults are 4.0's own.

| Section | Key | Default | Meaning |
| :--- | :--- | :--- | :--- |
| `[GridColours]` | `major` | `#3a4455` | 2D grid major lines |
| `[GridColours]` | `minor` | `#29313e` | 2D grid minor lines |
| `[GridColours]` | `background` | `#1b212b` | 2D view background |
| `[WindowColours]` | `header` | `#425f5d` | Title bar of the windows floating in the 3D view (SysMon, the pause menu) |

## Other sections

| Section | Key | Default | Set in | Meaning |
| :--- | :--- | :--- | :--- | :--- |
| `[History]` | `recent_files` | empty | Opening and saving maps | JSON list of the five most recent maps (**File > Recent**) |
| `[Plugins]` | `disabled` | empty | | The plugins that are switched off (`deathmatch`, `tidy`), separated by commas; one left out is on. Without this line both are off. A map that uses one has it on while it is open. Big World is always there: its entity is its switch |
| `[Visgroups]` | `always_on_top` | `False` | The lock button in the Visibility window | Keep that window on top of everything. See [View Filters and VisGroups](https://github.com/ViciousSquid/Fio/wiki/View-Filters-and-VisGroups) |
| `[TerrainEditor]` | `always_on_top` | `False` | The padlock in the Terrain Editor | *New in 4.0.* Keep that window on top of everything |
| `[View]` | `layout_2d` | `radiant` | Settings > Editor > **Layout** | *New in 4.0.* `radiant`: one 2D view with tabs. `hammer`: Top, Side and Front each a window of their own |

## Source

| What | Where (in `app/fio-app/src`) |
| :--- | :--- |
| Which file is used | `user_paths.rs` (`settings_path`) |
| Reading and writing | `settings.rs` (`get_ini`, `set_ini`, `Settings`) |
| The Settings window | `settings.rs` (`SETTINGS_TABS`), `settings_ui.rs` |
| Key bindings | `key_bindings.rs` |
| Shipped defaults | `settings.ini` |
