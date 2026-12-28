# fio-app

The Fio program. It shows the editor, draws the 3D and 2D views, starts Play and plays exported games. `lib.rs` holds
the parts that need no window or graphics card, so that they can be tested alone; `main.rs` adds the window, the panels
and the renderer. Names help to find things: `*_ui.rs` draws a panel, and a file of the same name without `_ui` holds
what it shows; `*_gfx.rs` and `passes/` draw with the graphics card; `hd*.rs` belong to full lighting;
`*_tests.rs` are tests.

Where to begin: `main.rs` for the start and the order of a frame, `ui.rs` for the editor's layout, `owner.rs` for how edits
and Play reach the world, and `gfx.rs` with `scene.rs` for the drawing.

`build.rs` puts the icon into the Windows program. `tests/`, beside `src/`, tests the parts that need no window.

## Modules in `src/`

### Window and start-up

- `bench_suite.rs`: runs the speed measurements that the command line asks for.
- `clock.rs`: the clock of animations, which counts frames in a scripted run.
- `crash_log.rs`: writes a file when Fio crashes.
- `gfx_start.rs`: opens the graphics card and makes the renderer while the map is still being read.
- `grey_start.rs`: Fio opening in greys before the colour comes in.
- `kiosk.rs`: the game alone in the window or on the whole screen.
- `lib.rs`: lists the modules that need no window or graphics card.
- `loading.rs`: opens a map in the background and shows the Loading panel.
- `local_time.rs`: the time in the user's time zone.
- `machine.rs`: which computer Fio runs on, and whether it is a low-power one.
- `main.rs`: starts the program, reads the command line and runs each frame.
- `main_window.rs`: the window's size, place and title.
- `missing.rs`: the list of files that were not found.
- `missing_scan.rs`: looks for every file a map names.
- `native_menu.rs`: the menu bar at the top of a Mac's screen.
- `owner.rs`: the thread that owns the world, for editing and for Play.
- `panel_windows.rs`: panels dragged out into windows of their own.
- `platform.rs`: files opened from the system, quitting, and how the system names keys.
- `splash.rs`: the picture shown while Fio starts.
- `user_paths.rs`: where Fio keeps the user's settings, saves and files.
- `window_place.rs`: where a tool's window opens.

### Editor layout, settings and look

- `asset_import.rs`: copies a file from anywhere on the disk into the project.
- `autosave.rs`: writes a copy of an unsaved map every few minutes.
- `autosave_ui.rs`: decides when that happens, and says so.
- `colours.rs`: the colours the user can choose for the grid and the title bars.
- `dock_ui.rs`: draws the docked and floating panels.
- `docks.rs`: where each panel is: docked, in a tab or floating.
- `file_dialog.rs`: the Open and Save dialogs.
- `files_ui.rs`: what happens with the file chosen in a dialog.
- `convert_ui.rs`: Save As for a map of another game: says what the file will hold, and saves it.
- `quake_map.rs`: writes a map as a `.map` for Quake, Half-Life, Quake 3 or Doom 3.
- `key_bindings.rs`: the user's own keys.
- `map_reports.rs`: what a map holds, and what is wrong with it.
- `menus.rs`: the menu bar and its keys.
- `prefs.rs`: settings that the editor and Play read all the time.
- `qt.rs`: the look and layout of buttons, boxes and other controls.
- `setting_rows.rs`: the property rows of a Goal, a Receptacle and Big World Settings.
- `settings.rs`: reads and writes `settings.ini`.
- `settings_ui.rs`: the Settings window.
- `settings_advanced.rs`: its Advanced tab: every graphics setting as a slider, Detect and Reset.
- `graphics.rs`: the table of every graphics setting: its choices, its saved value, and which renderer has it.
- `bench_rows.rs`: measures what each graphics setting costs in the 3D view (`--bench-rows`).
- `tool_icons.rs`: toolbar icons drawn by code.
- `toolbar.rs`: the tool strip.
- `ui.rs`: the editor's layout: menu, panels, views and status bar.
- `windows_ui.rs`: small windows: the reports and the colours.

### 3D view

There is one renderer. Settings say how much it draws, from Low, for low-power graphics, to Ultra. In the code Classic means
simple lighting and Advanced full lighting; they share the scene and most of the drawing steps.

- `antialias.rs`: the smoothing of edges: off, a filter over the picture, or 2, 4 or 8 samples a pixel.
- `brush_shapes.rs`: brushes drawn see-through or as lines: triggers, clip brushes, wireframe.
- `cull.rs`: leaves out what the camera cannot see, on the graphics card.
- `curve_mesh.rs`: curves as triangles and wires for the views.
- `gfx.rs`: the renderer: it holds the scene on the graphics card and draws each view again only when something in it
  changed.
- `gfx_app.rs`: the renderer as the window has it, and what happens when the graphics card gives up.
- `cables.rs`: the cables that hang between path nodes: their shape, and which of them a changed node touches.
- `card.rs`: what simple and full lighting need of a graphics card.
- `advanced.rs`: makes full lighting when it is asked for, where the card can run it.
- `later.rs`: makes the ways of drawing (pipelines) when first needed or just before, so that Fio starts sooner.
- `mapview.rs`: loads a map and turns its brushes into triangles.
- `multisample.rs`: draws the solid world with 2, 4 or 8 samples a pixel and brings them back to one.
- `passes.rs`: the list of drawing steps in the 3D view, and what each must offer.
- `passes/`: the drawing steps; see its README.
- `present_stats.rs`: how long frames took.
- `render_thread.rs`: the renderer's own thread.
- `quality.rs`: the four levels of quality, the two ways of lighting, and their names in the settings.
- `scene.rs`: the scene as the graphics card wants it, changed only where the world changed.
- `mesh_table.rs`: the tables the 3D view is drawn from: a row for each corner, face and object.
- `holes.rs`: the free places in those tables, to be used again.
- `uploads.rs`: gathers a frame's small writes to the graphics card into few.
- `see_through.rs`: glass, water and fog brushes.
- `split_screen.rs`: two players on one screen.
- `view_distance.rs`: how far the camera sees, and the fog at that distance.

### 3D view: light, sky and water

- `atmosphere.rs`: the settings of the procedural sky, and the light it gives.
- `aux_lights.rs`: light from glowing brushes and screens.
- `cells.rs`: files things by where they are, to find those near a place, such as the lights that reach a pickup.
- `clouds.rs`: the cloud layer of every sky, in both renderers: its settings, its noise and its light.
- `cookies.rs`: the pictures that lights project.
- `fog_volume.rs`: the two looks of fog volumes.
- `lens_gfx.rs`: draws water drops on the camera.
- `lens_water.rs`: how those drops run and dry.
- `light_table.rs`: the lights that are lit, packed for the renderer.
- `lightgrid.rs`: which lights reach which part of the world.
- `pickup_lights.rs`: the lights that fall on pickups, filed by where they reach.
- `probe_gfx.rs`: takes the pictures that reflection probes hold.
- `shadow_maps.rs`: which lights cast shadows, and when a shadow is drawn again.
- `sky.rs`: the sky picture and how it fades.
- `water_caustics.rs`: the dancing light that water throws.
- `water_joins.rs`: joins water brushes that touch into one surface.

### 3D view: full lighting only

- `hd.rs`: its brightness calculations.
- `hd_ao.rs`: shading in corners.
- `hd_bloom.rs`: glow round bright places, and shafts of sunlight.
- `hd_env.rs`: the surroundings that surfaces reflect, the light of the sky (radiosity with it) and the
  exposure.
- `hd_material.rs`: finds the material maps of textures.
- `hd_material_gpu.rs`: puts those maps on the graphics card.
- `hd_noise.rs`: the noise picture that film grain and clouds use.
- `hd_post.rs`: the order of the finishing steps of a frame.
- `hd_ssr.rs`: reflections of what is on screen.
- `material_gen.rs`: makes material maps for a texture that has none.
- `radiosity.rs`: the sky's light bouncing on from the surfaces it meets, in their colours, up to five times.
  Off unless switched on, with a tick on the player start or the `radiosity` command.
- `skylight.rs`: how much of the sky's light reaches each place.

### 3D view: textures, models, sprites and effects

- `effects.rs`: fires, explosions, particles, scorch marks and blood, ready to be drawn.
- `gif_textures.rs`: animated pictures on brush faces.
- `model_glb.rs`: glTF models, ready to be drawn.
- `model_obj.rs`: OBJ models, ready to be drawn.
- `models.rs`: which models are drawn, where and with what material.
- `look_tile.rs`: draws a character to choose by, in Settings and on GUIs; one that moves on slides.
- `monster_looks.rs`: puts together the pictures of human monsters.
- `placed_decals.rs`: the map's decals, ready to be drawn.
- `resample.rs`: scales pictures, quickly.
- `sprites.rs`: which sprites are drawn, and which way they face.
- `terrain.rs`: the terrains the 3D view draws, built in the background.
- `tex_arrays.rs`: the arrays on the graphics card that hold the textures, one for each size.
- `texture_budget.rs`: how much memory textures may take on this computer, and what is made smaller when it is not
  enough.
- `textures.rs`: loads textures and sorts them by size for the graphics card.

### Mirrors and portals

- `mirror_gfx.rs`: draws the picture in a mirror.
- `mirror_ui.rs`: a mirror's Fade Distance row.
- `mirror_views.rs`: which mirrors are seen, and from where they are drawn.
- `portal_gfx.rs`: draws the view through a portal, and its shimmer.
- `portal_views.rs`: which portals are seen, and from where their views are drawn.

### 2D views, and what the views show for editing

- `bigworld_ui.rs`: the overlay that shows what a Big World map has live.
- `edit_tools.rs`: which tool is in hand, its keys, and what Escape does.
- `focus_ui.rs`: turns the views to a chosen object.
- `marks_gfx.rs`: draws icons, paths and links in the 2D views.
- `marks_ui.rs`: the names written in the 2D views.
- `model_wire.rs`: a model's edges for the 2D views.
- `preview.rs`: plays a mover, door or turning model while editing.
- `preview_ui.rs`: starts and stops those previews.
- `sheet2d.rs`: lines, shapes and text over a 2D view.
- `type_labels.rs`: the words on brushes in the 2D views, such as DOOR or TRIGGER.
- `view2d.rs`: the camera of a 2D view.
- `view2d_tools.rs`: the handles and tools drawn in the 2D views.
- `view3d_tools.rs`: the handles in the 3D view, and dragging them.
- `view_aids.rs`: the 3D view's floor grid, outlines and link lines.
- `view_ground.rs`: terrain in the 2D views.
- `view_links.rs`: the links between objects, as lines.
- `view_marks.rs`: icons, radii, arrows and names of entities.
- `view_overlay_ui.rs`: what the 2D views show the user, such as the camera and the marquee.
- `view_strip.rs`: the tools across the top of the 3D view.
- `view_tip.rs`: the tips in the 3D view.

### Assets

- `asset_browser.rs`: what the Asset Browser lists, in what order and layout.
- `asset_browser_ui.rs`: the Asset Browser.
- `asset_index.rs`: the list of a project's assets, loose and in packs.
- `asset_loader.rs`: makes thumbnails in the background, the newest request first.
- `asset_pick.rs`: the list behind a Browse button.
- `asset_thumbs.rs`: makes thumbnails of pictures and models, and keeps them on disk.

### Scene Hierarchy, groups and visibility

- `brush_groups.rs`: finds, names and changes brush groups.
- `filters.rs`: which kinds of object the editor hides, with visgroups and the cordon.
- `hierarchy.rs`: the names, order and search of the Scene Hierarchy.
- `hierarchy_menu.rs`: its right-click menu.
- `hierarchy_tree.rs`: its tree of groups and objects.
- `hierarchy_tree_ui.rs`: draws the tree.
- `hierarchy_ui.rs`: draws the menu, and does what is chosen.
- `sections.rs`: which sections of the map the editor hides, and what its list says of each.
- `visgroups_ui.rs`: the Visibility window.

### Property pages

- `custom_items.rs`: a map's two item slots of its own.
- `customise_ui.rs`: the Customise Sprites window of a monster, and a key door's key.
- `forms.rs`: the rows of a brush's property tabs, and what each writes.
- `forms_ui.rs`: draws those rows.
- `hd_sky_form.rs`: the HD Sky and Clouds rows of the player start.
- `inspect.rs`: an entity's properties as text.
- `inspect_ui.rs`: the Inspect windows.
- `io_ui.rs`: the I/O tab: an object's connections.
- `items_ui.rs`: the Custom Items window.
- `light_form.rs`: special rows for lights and logic gates.
- `page_data.rs`: what a property page needs of other objects.
- `page_wants.rs`: requests of the property page that are more than a value.
- `props.rs`: which tabs and rows a property page has.
- `props_ui.rs`: the Properties panel.

### Tools for brushes, curves, decals and terrain

- `collision.rs`: a model's collision as rows of settings and as lines.
- `collision_ui.rs`: shows and edits a model's collision.
- `csg_ui.rs`: the Subtract, Hollow and Room tools.
- `curves_ui.rs`: the Curves panel, its dialogs, and handling curves in the views.
- `decal_tool_ui.rs`: the Decal tool.
- `model_collision.rs`: a model's collision as the editor shows it.
- `procedural.rs`: the Procedural Map Generator.
- `procedural_ui.rs`: its window.
- `surface_inspector_ui.rs`: the Surface Inspector: how a texture lies on a face.
- `terrain_brush.rs`: sculpting and painting terrain in the 3D view.
- `terrain_edit_ui.rs`: the Terrain Editor.
- `terrain_parts.rs`: dragging a terrain's points, edges and faces.

### Logic and cutscenes

- `cutscene_images_ui.rs`: shows a cutscene's images over the game.
- `cutscene_wizard.rs`: a cutscene being made: actors, camera, events.
- `cutscene_wizard_ui.rs`: the Cutscene Wizard.
- `logic_graph.rs`: the map's connections as a graph of nodes and wires.
- `logic_graph_ui.rs`: the Logic Graph Editor.
- `logic_wizard.rs`: ready-made pieces of logic.
- `logic_wizard_ui.rs`: the Logic Wizard.

### Navigation

- `nav_bar.rs`: navigation's bar over the 3D view.
- `nav_draw.rs`: draws nodes, links and routes in the views.
- `nav_edit.rs`: navigation's tools in the views.
- `nav_guide.rs`: says what to do next about a map's navigation.
- `nav_panel.rs`: the Navigation tab.
- `nav_play.rs`: records navigation while playing.
- `nav_show.rs`: shows navigation during Play.
- `nav_ui.rs`: what the navigation bar, tab and tools share.

### Screens in the world, and the GUI Editor

- `gui_bake.rs`: draws a screen's layout into a picture.
- `gui_canvas.rs`: draws the GUI Editor's layout in the background.
- `gui_editor_canvas.rs`: the GUI Editor's canvas and the mouse on it.
- `gui_editor_form.rs`: the GUI Editor's properties.
- `gui_editor_ui.rs`: the GUI Editor.
- `gui_film.rs`: animated pictures on screens.
- `gui_flap.rs`: draws the letters of split-flap boards.
- `gui_gfx.rs`: draws screens in the 3D view.
- `gui_over.rs`: draws the screens shown flat over the player's view.
- `gui_props.rs`: the screens listed on a brush's or prop's property page.
- `gui_props_ui.rs`: draws that list.
- `gui_screens.rs`: which screens the 3D view shows, and how each is lit.
- `gui_zoom.rs`: using screens in Play, and zooming to them.

### Play

- `game_code.rs`: finds and prepares a game's own code for Play.
- `game_code_ui.rs`: gives Play its game's code, and tells the user about it.
- `game_input.rs`: passes the keys a map asks for to its game.
- `game_saves.rs`: saves shared by all worlds of one game.
- `gamepad.rs`: reads the second player's gamepad.
- `hud.rs`: health, ammo, the weapon in hand, the crosshair, the FPS counter and the death screen.
- `hud_text.rs`: the fonts and text of that display.
- `key_hud.rs`: pictures of keys that tell the player what to press.
- `level_change.rs`: goes from one map to another in Play.
- `packages_ui.rs`: exports a game package, and plays one.
- `pause_menu.rs`: the pages of the pause menu.
- `pick_ui.rs`: picking an object in Play with the console's `pick`.
- `play.rs`: keeps an older name for the session of `fio-sim`.
- `player_options.rs`: the player's own settings on a game's GUI.
- `net_ui.rs`: the Networking window, over `fio-net`, and the question before a package may use the network.
- `play_ui.rs`: the pause menu on screen, and looking round with the mouse.
- `savegame_ui.rs`: saves and loads games from the console and the pause menu.
- `sound.rs`: plays the simulation's sounds.
- `view_hold.rs`: puts back view settings that a map changed in Play.
- `achievements.rs`: what goals give: the card in Play, and the file they are kept in.
- `view_messages.rs`: the three lines of messages in Play.

### Console

- `console.rs`: the console's history, and how a typed line is understood.
- `console_cmds.rs`: runs the console's commands.
- `console_each.rs`: the console commands that act on players and objects, such as `give`, `hurt` and `each`.
- `console_io.rs`: the console commands for entities, connections and portals.
- `console_text.rs`: the colours, links and filters of the console's lines.
- `console_tools.rs`: the console commands about the program itself, such as `bind`, `missing` and `reflections`.
- `console_ui.rs`: the console.
- `console_view.rs`: the console commands for view distance, fog, `noclip` and physics.

### System Monitor, profiler and debugging

- `ai_debug.rs`: what the Monster Debug and Bot Debug windows show.
- `ai_debug_ui.rs`: those windows, and the monsters' lines of sight.
- `debug_draw.rs`: the lines of the console's debug drawing.
- `debug_tables_ui.rs`: the Debug Tables window and its export.
- `drawn.rs`: counts the passes, draws and triangles of a frame as they are recorded.
- `frame_figures.rs`: what it took to draw the frame in the window, for the System Monitor.
- `gpu_memory.rs`: how much graphics memory Fio uses, for the System Monitor.
- `in_view.rs`: whether a light reaches into a view, for the System Monitor's count of lights and shadows.
- `profiler.rs`: the Profiler window.
- `sysmon.rs`: the figures of the System Monitor, and when they are taken.
- `sysmon_ui.rs`: the System Monitor over the 3D view (F3).

### Tests

- `advanced_tests.rs`: tests of simple lighting without full, and of both on smaller cards.
- `antialias_tests.rs`: tests of the `antialiasing` command and what it draws with.
- `console_tests.rs`: tests of the console's commands.
- `console_ui_tests.rs`: tests of clicking in the console.
- `cutscene_wizard_tests.rs`: tests of the Cutscene Wizard.
- `edge_dock_tests.rs`: tests of floating panels.
- `editor_cost_tests.rs`: measures what edits, mouse moves and frames cost on a large map; run by hand.
- `example_game_tests.rs`: plays the example game from `sdk/` as a package.
- `figures_tests.rs`: checks the System Monitor's figures against scenes counted by hand.
- `files_tests.rs`: tests of saving, and of exporting and playing packages.
- `frame_rate_tests.rs`: tests that a play is the same at any frame rate.
- `frame_count_tests.rs`: counts what a frame looks at, and holds it to the same on a map twice the size.
- `game_code_tests.rs`: tests of that.
- `game_input_tests.rs`: tests of those keys.
- `game_saves_tests.rs`: tests of those saves.
- `graphics_tests.rs`: tests of the table of graphics settings.
- `gui_gfx_test.rs`: tests of that drawing.
- `mesh_table_test.rs`: tests of the 3D view's tables.
- `level_change_tests.rs`: tests of that.
- `scaling_tests.rs`: tests that every level draws, that models scale with the distance, and of scrolling textures.
- `settings_ui_tests.rs`: tests of the Advanced tab.
- `logic_graph_tests.rs`: tests of the Logic Graph's window.
- `logic_wizard_tests.rs`: tests of the Logic Wizard.
- `main_window_tests.rs`: tests of the whole window.
- `nav_ui_tests.rs`: tests of the Navigation tab.
- `page_tests.rs`: tests of the property page and the settings.
- `radiosity_tests.rs`: tests of radiosity on a graphics card: what it makes, when, and that off leaves nothing.
- `radiosity_truth.rs`: tests of radiosity against rays followed one by one to the sky.
- `review_tests.rs`: tests for faults found in a review.
- `savegame_ui_tests.rs`: tests of that.
- `start_up_tests.rs`: tests of pressing Play, or switching streaming off, before a map has finished loading.
- `surface_tests.rs`: tests of the Surface Inspector and the Decal tool.
- `untrusted_tests.rs`: tests that a stranger's map or game cannot do harm.
