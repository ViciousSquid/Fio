# Parity matrix: Python Fio → fio-rs

The goal (owner, 2026-12-15): **delete Python Fio from the branch, leaving
only the Rust version, once it has full parity and is faster.** This file is
the gate. Python stays until every row below is **done**, because it is the
oracle for the differential tests and the baseline for the benchmarks.

States: **done** (ported, tested, parity evidence), **partial** (works, gaps
listed), **missing** (not started). "Evidence" names the test or check that
proves it. Line counts are the Python source (tests and tools excluded).

## Deletion gate

Python is deleted only when all of these hold:

1. Every row below is **done**.
2. `cargo test --workspace` passes, including every differential fixture.
3. The differential fixtures cover: map load/save (all shipped maps),
   entity classes, editor operations, Play traces (all `trace_play.py`
   maps), physics, and the renderers (image diffs on a fixed scene set).
4. The comparative benchmark suite (owner, 2026-12-15) has been run: the
   original Python Fio and Rust Fio, on the same machine, against identical
   maps and scripted workloads, and Rust is faster on every scenario. Each
   measures one thing:

   | Benchmark | What it tells us |
   |---|---|
   | Map loading | geometry and parsing performance |
   | Map saving | serialisation performance |
   | Editor frame | CPU overhead of maintaining the editor (idle and editing) |
   | 2D drawing | orthographic rendering preparation |
   | Play tick | actual simulation performance |
   | Render frame | end-to-end rendering performance (Classic and Advanced, Python's HD_High) |
   | CPU utilisation | whether cores are actually being exploited (per-core busy time per scenario) |
   | Memory | whether Rust reduces memory overhead (peak and steady RSS) |

   The suite (`fio-rs/bench/`, built 2026-12-15; `bench/README.md`)
   drives both programs with the same maps and scripted inputs, each run
   in a fresh process, and reports medians with spread: `bench/run.py`
   runs `bench/python_fio.py` and `fio-app --bench-suite` (stepped,
   comparable), then `tools/audit_play.py --loop` and `fio-app
   --play-audit` (as shipped: cores and memory), under Classic and
   HD_High (`--renderers`). Its
   numbers are the release gate; no comparison is quoted before parity
   (the Rust-only profiles in `tick_cost.rs` / `load_cost.rs` are not
   comparisons).
5. The shipped tools and plugins that the Python editor runs are ported or
   explicitly retired by the owner.
6. Docs (README, docs/) describe the Rust build.

The fixtures Python emits (`diff/fixtures/**`) are committed, so the tests
keep running after Python is gone.

## Data and format

| Area | Python | Rust | State | Evidence / gaps |
|---|---|---|---|---|
| JSON | stdlib | `fio-json` | done | 37 maps byte-identical round trip |
| Map documents, `.fiopak`, migrations | `engine/level*`, `asset_archives.py`, `savegame.py` (1.6k) | `fio-format` | partial | 94 tests; savegame capture/restore, package asset discovery, bzip2/LZMA members missing |
| Entity classes | `editor/things.py` (2.6k), plugin classes | `fio-entities` | done | 39 tests + diff fixtures over 14k entities |
| Brush geometry, placement, kinds, faces | `brush_geometry.py`, `brush_placement.py`, `brush_kinds.py`, `brush_faces.py` (4.7k) | `fio-geometry` | partial | 184 tests; patches (`patch_geometry.py`, `patch_tools.py`, 1.8k) missing |
| World store, journals | `entity_table.py`, `render_table.py`, `mover_table.py` (7.5k) | `fio-world` | partial | entity table published to the renderer from the things journal (only named rows read; Play's Rotate animations and Prop fades/carry while running); brush render table (`fio-sim::brush_table`, incremental) |
| Terrain | `terrain.py`, `terrain_table.py`, `terrain_style.py` (6.1k) | `fio-sim` (hook) | partial | collision/streaming only; editing, styles, GL missing |

## Simulation (Play)

| Area | Python | Rust | State | Evidence / gaps |
|---|---|---|---|---|
| Logic, I/O, triggers, timers | `logic_*.py`, `io_system.py` | `fio-logic`, `fio-sim` | done | 174 tests; trace parity |
| Player movement | `player.py` (3k) | `fio-physics::player` | done | trace parity, 8 maps × 600 ticks |
| Spatial grid, LOS | `spatial_grid.py` (2k) | `fio-physics::grid` | done | ported tests |
| Movers, doors, rotate | `mover_table.py` | `fio-sim` | done | trace parity |
| Monsters | `monster_*.py` (5.7k) | `fio-ai` | partial | crossfire, flyers, knockback untraced |
| Monsters meet bodies | `monster_physics.py` | `fio-sim::monster_physics` | partial | `MonsterPhysics.after_step` after each Soma step, only with monsters (impact damage, crush against world or heavy body, heavy shove incl. flyers, shared momentum and knockback, walked-into pushes, blame); exact on fixture `monster_physics` (`monster_bodies`, `monster_bodies_wall`: per tick bodies, monster pos/health/dead/awake, pass counters). Not ported: monsters under gravity volumes (`_shove_along`, `_knock`, `_slide`; monster gravity is not ported), registered actors (plugin bots) |
| Combat | `logic_combat.py` (1.8k) | `fio-sim` | partial | armed fixture; barrels in the hitscan, projectile hits and blasts (`_spend_armed`, `_set_off_blasts`) held by the explosions fixtures; `_jolt` is `Soma::impulse` through the seam (its impulse is replayed against Python's Soma in `monster_physics`); rocket light missing; models' collision boxes (scenery Props and each body's proxy, which Python's `collision_rows` hold and `Soma._publish` moves) do not stop hitscan rays yet; rocket light, `_jolt`'s body push (seam) missing |
| Portals | `logic_portals.py` (1.4k) | `fio-sim` | partial | I/O inputs done (`io_world_inputs.rs`); view roll, bodies, PortalSight, event drain missing; physics bodies through open pairs once per Soma step (`portals/bodies.rs`: `_update_bodies`, `_refresh_moved`, `_transit_body`, safe exit, `gravity_moved`) and the exit push of bodies in the player's way, exact on fixture `soma_portal` (drop, loop, roll, push; `diff/python/emit_soma_portal_fixtures.py`); view roll, held body carried through (`take_held_through`), PortalSight, event drain missing |
| Rigid bodies | `physics/rigid.py` (3.2k) | `fio-physics::rigid` | partial | body rows, shapes, registration, `world_contacts` (box path, bit-exact fixture); `rigid.step` (contacts, solver, rest, substeps) missing, so woken bodies do not move |
| Soma (soft) bodies | `physics/soma.py` (3.4k) | `fio-physics::soma` | partial | start settling (fixture `soma_start`); controls (`soma::control`: hold / let_go / steer / impulse / kinematic / wake) with `prop_runtime.py`'s held-body carry, throw and drop (`fio-sim::pickups`); the API apart from stepping (`soma::{api, query, monsters, stow}`: bodies added / removed / parked and back, `impulse_radial`, `topple`, `stand`, `teleport_body`, `sync_entity_position`, `restore_placements`, the queries, the monster calls, `_refresh_flags` through the thing journal, `_audit_flags`; wrappers on `fio-sim::props::PropPhysics`) exact on fixture `soma_api` (3 maps, ~200 ops, every column after each); stepping (`soma::fixed`: `step` / `_fixed_step` in Python's order over `rigid::step`, `soma::{after, gravity, player}`, driven by `fio-sim::props::PropPhysics::step` each tick, poses written back through the journal) exact on rigid fixtures `rigid_step` (13 scenes), `soma_after`, `soma_gravity`, `soma_player`, and on whole Play sessions `soma_step` for drop, roll, topple, barrel-on-its-side, a stack and a pile of drums; between steps bodies are drawn at Python's blended poses (`render_poses` written over the entity table's `pos` / `model_base_matrix`, `fio-sim::entity_table::overlay_bodies`, trace parity unchanged); masses are kilograms throughout (legacy maps' masses x20 on load, `mass_unit: kg` saved) and a prop_physics' mass goes with its volume when its scale is edited in the property editor, a typed mass overriding it; gaps listed in that test (`KNOWN`): `is_physics` brush bodies (`brush_body.py`), one ulp of NumPy SVML `arccos`/`sin` in a held body's spin. Owner rule (Rust): **a drum (cylinder body) meets other bodies as its cylinder, never as its model's mesh**, as a ball meets them as its ball; Python's Soma is held to the rule only inside the fixture emitter (`emit_soma_step_fixtures.py`, `drums_as_cylinders`). Design reference: Doom 3's `idPhysics_RigidBody` (dhewm3), Python the oracle. Python is reference only and is not changed. Owner-approved Rust-only deviations (each documented here). Landed (identical results for non-degenerate input; a fuzz of Python's Soma over 8,300 degenerate scenarios found the cases): an edge through a ball's centre or a drum's axis pushes the body away from the box across the edge instead of giving a zero or noise normal (`rigid::edges`), a zero normal gives a zero impulse in the solver instead of a division by zero (`rigid::solve`), a hold's NaN or infinite turn is no turn (`soma::control`); tests `fio-physics/tests/degenerate.rs`. To land once stepping matches the fixtures bit-exactly: zero-normal contact guard, inertia ratio cap (tested thoroughly), `phys_timescale` as step rate (more normal-sized steps, not bigger ones); the player meets the bodies in Play as Python's does (`Soma::body_colliders`: `player_colliders`' proxies as colliders of `Player::update` -- turned boxes, unturned boxes on the AABB passes, balls that hold nobody up; `Ground::Body` and `Soma::ground_row` for riding; none with the player's physics off, and no player for `Soma.step` then), exact tick by tick on Play fixtures `soma_play` (`fio-diff/tests/soma_play.rs`, 10 of 11 maps; `soma_player_crowd` waits on `_standing_meshes`); and `_standing_meshes` (a Mesh body standing as placed, e.g. a book, meets other bodies as its mesh in Python, as its box in Rust: `soma_play`'s `KNOWN`); brushes made prop_physics (`brush_body.py`; `fio-sim::brush_bodies`: chosen as `prepare_physics_brushes` does, out of the session's `SpatialGrid` (`set_physics_bodies`), registered after the models in brush order, a clipped one with Collision AABB as its box, drawn at the body's published pose through the brush table's runtime source `PlayRuntime` and in the 3D view by `fio-app` `Scene::sync_brush_poses`, which draws movers and doors moved too) exact on `soma_step`'s `physics_test`, `soma_brushes` (dropped, stacked, dense on light, rolling, bouncing, weightless, non-solid, clipped) and `soma_brush_chamber` (gravity_test without monsters) and test `brush_bodies_match_python`; the first fixed step's wake of floating bodies asks the gravity volumes as Python does; gaps listed in that test (`KNOWN`): gravity_test's Flyer meeting the bodies (`monster_physics.py`'s `Soma.meet_monster` not called yet: Drum_3 at tick 42, the brush Crate_1 at tick 46), one ulp of NumPy SVML `arccos`/`sin` in a held body's spin; a clipped brush with Collision Mesh is still its box to bodies and to the player (Mesh bodies not ported) |
| Explosions | `explosions.py` (1.5k) | `fio-sim::explosions` | partial | `ExplosionRuntime` (damage, fuses, burning, chain, blast on player / monsters, wrecks, scorch, shake, sounds, outputs, save record), Effect explosions (`explode_effect`, `finish_explosions`, `preview_explosion`, `EffectStore`), `explode_at`; bit-exact fixtures `diff/fixtures/explosions` (5 scenarios, every tick); not ported: pushing / jolting / throwing bodies (one seam, `explosions/seam.rs`, not wired to Soma), impact damage, `.glb` bounds, `damage_source` |
| Cutscenes | `cutscene_runtime.py` | `fio-sim` | partial | |
| GUI screens | `gui_surface*.py` (3k) | `fio-sim::gui*`, `fio-app::gui_*` | partial | layouts, bindings, presses, GUI I/O, aim, bake (modern, terminal, split-flap at rest), the GUI pass in Classic and Advanced; plus the owner's Zoom toggle (Tab leaves). Panel draws in Play (GUI-checked); every gui_control_test button works (test: aims, presses, readouts, Stop restore); aim, press and Zoom not GUI-checked yet |
| Model collision (meshes, simplified, `.collision.json`, scenery proxies) | `collision_simplify.py`, `collision_file.py`, `logic_collision.py` (model parts) | `fio-physics::{collision_simplify, collision_file, model_mesh}`, `fio-sim::model_collision` | partial | model triangles, simplified meshes and collision files exact (`collision`, 339 models); Mesh / Simplified prop_physics as Soma mesh bodies (`soma_step` `soma_mesh`); scenery proxies built at Play start exact (`scenery`, 3,331 proxies on 38 maps): boxes in the grid, meshes for the player, the test map `scenery_props` traced exactly for 600 ticks. Missing: Big World's deferred models, mesh proxies as grid rows (Soma, sight), carried / turning / deferred / exploded models, mid-session rebuilds |
| Gravity volumes / frames | `gravity_volumes.py`, `gravity_frame.py`, `monster_gravity.py` | `fio-physics::{gravity_volumes, gravity_frame}`, `fio-sim` | partial | volume runtime on the grid's gravity index, I/O inputs with blends and outputs at Python's times, the player's pull, frames, reorientation, roll and rolled Play camera; exact on three Play fixtures (`fio-diff/tests/gravity.rs`). Monster gravity, Soma bodies' pull, portal frame carry, savegame reload, Player 2 missing |
| Sound | `sounds`, audio | — | missing | |
| Savegames | `savegame.py` | — | missing | Soma's part ready: `migrate_masses` (`fio-format`), `restore_placements` (fixture `soma_api`) and the overlay's physics call `PlaySession::restore_saved_placements` (`savegame_bodies.rs`, Python's refile-then-restore order); a save holds no other Soma state |
| World streaming (BigWorld) | `plugins/bigworld` (core in Rust) | `fio-sim::streaming` | partial | overhead tiers, disk persistence |

## Rendering

| Area | Python | Rust | State | Evidence / gaps |
|---|---|---|---|---|
| Renderer contract | `renderer/api.py`, `core/*` (8k) | `fio-render` (data side), `fio-app::gfx` | partial | flat-shaded 3D only |
| Classic (forward) | `renderer/forward/*` (9.5k) | `fio-app::gfx`, `textures`, `mapview::brush_mesh` | partial | done: textured brushes (Python's box and angled-face UVs, natural scale, turn/scale/shift; `.fiopak` textures; white fallback), untextured brushes in their colour, Glow colour, caulk skipped, nodraw editor-only, point lights and light volumes as `textured.frag` (first 128), distance fog and clear colour, back-face culling, Python's start camera; checked against Python captures; **sprite pass** as `draw_sprites_instanced` (camera-facing or fixed-yaw quads sized by `sprite_size`, Python's recipe resolution and preloaded keys, a live monster's 8 view rotations, `_render_kind_words` classification — oracle fixture over all 65536 class/hidden/show cases — alpha discard 0.1, fog, blended without depth writes, back to front; Classic and Advanced; instances rebuilt only when the entity table's version or the eye changes; the table reads only the rows the things journal names). **model pass** (`passes/models.rs`, `models.rs`, `model_obj.rs`): every row `_render_kind_words` calls a model (prop, prop_physics, editor models, Oil drums, balls, `.fiopak` packs) drawn from its OBJ/MTL as `forward/instancing.py` draws it: runs by recipe, opaque groups then clear groups blended, double-sided, manual texture or Kd/map_Kd x tint, cut-out under 0.1, the same lamps / volumes / fog as brushes; editor models after the opaque ones and not from inside; fading props (render_alpha < 1) blended without depth writes before the sprites; models load in the background, uploaded once; instances rewritten only for the rows the entity table's change log names. Checked against Python captures (physics_test, physics_demo, conference_room, Office_Floor, Office_1970s; Edit and Play). Missing: GLB models (draw nothing yet; Reel_To_Reel_Test, one on Office_Floor), `_discover_base_color_texture`, Play's model distance cull, model shadows. Also missing: sky/backgrounds, glass/water/fog passes, path nodes / effects / portals still marker boxes, decals, shadows, cookies, caustics, emissive decal/effect lights, translucent triggers and clip brushes, 3D overlay icons/wireframes, Solid Lit/Wireframe modes, occlusion, portals; Missing: sky/backgrounds, glass/water/fog passes, models/props (still marker boxes, as are path nodes, effects and portals), decals, shadows, cookies, caustics, emissive decal/effect lights, translucent triggers and clip brushes, 3D overlay icons/wireframes, Solid Lit/Wireframe modes, occlusion, portals |
| Advanced (Python's HD_High; renamed by the owner, settings saying `HD_High` still load as it) | `renderer/hd_high/*` (17k) | `fio-app::hd`, `gfx` (`fs_hd`, `POST_SHADER`), `renderers` | partial | done: live switching (bottom bar, F11, Settings, `--renderer`), HDR target, `fioShade` lamps/volumes/GGX/ambient/indoor ground/fog, indoor exposure (tested against Python), compose (tone, grade, vignette, grain), FXAA, 8x/16x anisotropy. Models through `fioShade` (MTL Pr/Pm or the environment's roughness/metal, Ke emission, solid-surface environment term), opaque/clear/fading as Classic; material-map hook left for lane H. Missing: material maps (brushes and models), normal/parallax, bloom, AO, SSR, sky/sun/shadows, generated maps, `hd_*` properties, exact grain noise; done: live switching (bottom bar, F11, Settings, `--renderer`), HDR target, `fioShade` lamps/volumes/GGX/ambient/indoor ground/fog, indoor exposure (tested against Python), compose (tone, grade, vignette, grain), FXAA, 8x/16x anisotropy, **material maps on brushes** (normal + height, ORM, sidecar `parallax`/`emission`; parallax occlusion mapping, see the Materials row); Missing: generated maps (`material_maps.generate`), maps on models and terrain layers, bloom, AO, SSR, sky/sun/shadows, `hd_*` properties, exact grain noise |
| Shaders | `shaders.py` (4.8k) | — | missing | |
| Models (GLB/OBJ) | `glb_loader.py`, `obj_loader.py` (1.9k) | `fio-app::model_obj`, `models` | partial | OBJ/MTL as `obj_loader.py`: `fio:up` / `fio:scale` tags, Z-up detection and turn, origin repair, fan triangulation, material groups in first-use order (clear ones last), Kd/Ke/Pr/Pm/d/Tr/map_Kd/map_Ka and texture lookup order, project paths (`assets/`, `plugins/`, `.fiopak`); unit tests. Missing: GLB (`glb_loader.py`), `_discover_base_color_texture` |
| Materials, textures | `material_maps.py`, resources | — | missing |; Advanced: per brush texture, `<name>_n` (OpenGL normal, height in alpha or a separate `_h`), `<name>_m` (AO, roughness, metalness, 1 - emission) and `<name>.mat.json` found as Python finds them (png, webp, jpg; loose or `.fiopak`; tool textures, cookies, effects and companions flat), sidecar values read with Python's `float()` -- oracle fixture `diff/fixtures/materials` (`emit_material_fixtures.py`: all 806 images under `assets/textures` through the real `_material_for`, 16 sidecar edge cases, the file rules, PIL's luma); maps decoded once on the background pool, uploaded once (two a frame, as Python), rows written only when maps arrive; tangent-space normal mapping and steep parallax with linear refinement (view-angle step count, texel-footprint steps, distance fade 600..1100), ORM into the GGX shading (occlusion on ambient and reflections), map emission x `EMISSIVE_GAIN`; the diffuse and its alpha test read at the parallaxed UV (Rust has no depth prepass, so the two agree by construction); Tangent frame: per face from its drawn UVs (`hd_material::face_axes`, so turned / scaled / shifted textures follow; Python takes the same vectors from screen-space derivatives per pixel: identical for planar faces, without the derivative noise), six halves per vertex; Owner-requested Rust additions: `r_parallax [scale]` (Python's scale is the fixed `HD_HIGH["parallax"]` 1.0; 0 off, at most 4) and `r_lodbias` / `image_lodbias [bias]` (Doom 3's `image_lodBias`: gradients scaled by 2^bias for the diffuse and its maps; -16..16), both live (one 16-byte uniform write) and saved as `[Renderer] parallax` / `lodbias`; `--parallax`, `--lodbias`, `--cam` flags for this run; Missing: maps generated at load for textures without any (`material_maps.generate`, 37 stock lift-panel textures; flat here), models' and terrain layers' maps, at most 128 textures with maps per size class |
| Sky cycle | `sky_cycle.py` | `fio-sim::sky_cycle`, `hd_sky`, `Scene::sync_look` | partial | runtime exact against Python (fio-diff `sky_cycle`); lights, HD look and Classic tint reach the renderers; panoramas wait for a sky pass |
| Sky panel | `hd_sky_panel.py` | — | missing | |
| HUD, gizmo, picking overlays | `view_hud.py`, `view_gizmo.py`, `view_picking.py` (3.1k) | `fio-app` | partial | 3D click picking only; `pick`'s physics side in `fio-sim::pick` (`_physics_body_at` through Soma's raycast before the nearest wall, `prop_runtime.freeze` / `unfreeze`), unit-tested, not yet called (no `pick` command) |

## Editor

| Area | Python | Rust | State | Evidence / gaps |
|---|---|---|---|---|
| Editor model (selection, undo, draw, drag, nudge, clone, place) | `editor_state.py`, `selection.py`, `placement.py`, `main_window.py` (parts) | `fio-editor` | partial | 8 diff scenarios; groups, resize handles, scale/rotate, vertex/face edit missing |
| Main window, menus, shortcuts | `main_window.py` (8.2k), `ui.py`, `shortcuts*.py` | `fio-app::ui`, `menus.rs` | partial | every Python menu and item in order with its shortcut (`menus.rs` table); working: File (New, Open, Recent, Save, Save As, Settings, Exit with the unsaved prompt), Edit (Undo, Redo, Copy, Paste, Hide Selected, Unhide All — diff fixture `hide_unhide`), View (docks, Save/Restore/Reset Layout), Filter (all 18 groups + Tool brushes + Nodraw + Show All), Select (Touching / Inside / Partial Tall / Complete Tall, Ctrl+T / Ctrl+I / Ctrl+Shift+T / Ctrl+Shift+I — diff fixture `area_select`; Thicken / Invert with only curves selected not yet), Debug (PLAY, Debug Tables), Help (Keys, About). Greyed: the rest, each tied to a row below. Tool strip as Python's, movable by its grip to the top, bottom, right or floating (kept in `[Layout] toolbar`), and by the grip's right-click menu (Top / Right, owner request) (icons from `editor.fiopak`, sizes from `big_toolbar_buttons`, Play green / Stop red): Select, Brush, Clone and Play work, the rest dimmed; status bar as Python's (Grid Size, Cull Dist, Display, Cam, Renderer shown disabled until their features land) |
| View filters (Filter menu) | `engine/view_filters.py` | `fio-app::filters`, scene | partial | plus the native editor's own **Tool brushes** (owner request: would-be world brushes with clip, trigger or GUI on any face, or nodraw on every face; Python counts them as world, and the oracle test maps them so) and **Nodraw** (owner request: a face filter in the renderer: nodraw faces tagged per vertex and dropped by a uniform, as Python's `RUN_NODRAW` in Play; a nodraw-only brush is hidden everywhere); groups: oracle fixture over every object of all 37 maps; scene + picking tests; Terrain group waits for editor terrain; visgroups and cordon: see below |
| Docks | `ui.py`, `dock_floating.py`, `hierarchy_dock.py` | `fio-app::docks`, `dock_ui.rs` | done | 8 tests (model, ini round trip); xdotool: float, Shift-dock, re-dock, close/P, fold, Hammer, persistence |
| Settings window | `SettingsWindow.py` | `settings_ui.rs` | done | screenshots vs Python, ini round trip |
| 2D views | `view_2d.py` (6.8k) | `fio-app` + `fio-editor` | partial | draw, select, drag, marquee, zoom/pan; `[Display] locked_not_selectable_2d` honoured by click, marquee and area selections (diff fixture `locked_2d`); right-click menu as Python's empty-space menu (Things, Logic Entities / Nodes / Portal submenus, orange strip on the menu and green on submenus, `CONTEXT_MENU_STYLE`; Prop Physics and Portal Pair shown disabled until ported; the menu over a selected brush or Thing: Convert To > Prop Physics / Prop on Props (`fio-editor::convert`, `set_prop_physics` + `convert_prop`: `PROP_PHYSICS_DEFAULTS`, the model's material, the standard mass scaled with volume, `topples_by_default`; `fio-entities` fixture `diff/fixtures/mass`) and Prop Physics / Convert back to brush on a brush (`set_brush_physics`), each one undo step; Light Volume, Terrain, Gravity Volume and Select Inside shown disabled); brush descriptions (TRIGGER / MOVER / DOOR / PHYSICS / GRAVITY / CLIP / NODRAW / COLLISION) inside brushes, turned and fitted, with the mover/door motion arrow; mover door half blue half orange; dashed trigger, fog and gravity pens (`type_labels`, ported `test_view2d_type_labels.py`); gravity and dolly direction marks, flash look missing; handles, clipping, vertex, measurement, entity icons, connection lines missing. Entity hit tests: LightVolume by its outline or source and PathNode by its 10 px square, as Python (fixture `locked_2d`); still the plain 12 px square where Python hits a model by its projected bounds, a sprite by its pixmap rect and a portal by its gizmo |
| 3D view in the editor | `qt_game_view.py` (4.1k) | `fio-app` | partial | textured, pick; mouse look as Python's (`set_editor_freelook`, `LogicEditor`): Z latches it, a right drag holds it, Esc or Z ends it, 0.15 deg/px, WASD along the ground, Space/C up/down, 300 u/s, Shift x2.5, `invert_mouse`, drive keys are not shortcuts meanwhile (xdotool check). Missing: gizmo, face pick, wheel as FOV (Rust dollies) |
| Play input and pause menu | `qt_game_view.py`, `view_pause.py`, `pause_menu.py`, `pause_menu_window.py` | `fio-app::pause_menu`, `play_ui.rs` | partial | Play takes the mouse at once (raw motion, else cursor re-centring), `invert_mouse`; Esc opens the pause menu (world paused, mouse freed, blurred backdrop /16 fading 1 s) with Python's pages, keys, mouse (hover, click, slider drag), window chrome (drag, collapse, [X] resumes) and metrics; Esc goes back / closes; a dead player's Esc leaves Play; Options sliders write `[Audio]`, Video writes `[Kiosk] window_mode`. 3 tests + xdotool check. Missing: Save/Load slots (shown disabled: no session capture/restore yet), plugin items, kiosk Quit |
| Property editor | `property_editor.py` (8.9k), `entity_inspector.py`, `component_edit.py` | `fio-app::props`, `forms`, `props_ui.rs`, `forms_ui.rs` | partial | Name, ID (UUID) button, Targeted by; brush tabs by Python's rules, General (shader, lock, six behaviours via `brush_kinds`), Trigger, Mover, Door, Physics, Gravity, Glass, Glow, Water, Fog and Appearance with Python's controls and side effects, undoable; thing rows in Python's order and widget choice, skip rules, shared edits across a selection; I/O tab (connection editor, `io_ui.rs`). Monster, Path Node, Cinematic Camera, Shake and Spawner groups; Light colour, Attach to Mover, Follow Path, colour from texture and cookie image (Light Volume texture colour, Decal attach); Portal attach, target with linked-group active sync (one undo step) and shimmer. Decal text, font, size, offsets, tint and emissive rows. PlayerStart Primary (one step, sky and HD sky move with it), Starting Weapon, Sky image, Sky cycle row and JSON dialog. Spawner Fire and Monster Spawn Settings. LogicState key-value table. Prop General (Representation, Presets, Variant, Scale, Rotation, Tint, Sprite), Collision and Animation (Rotate) tabs. prop_physics Interaction, Collection, Explosive and Physics. Missing: GUI Screen, flames spawner, blast preview, collision preview, rotate preview, mover/door preview, light volume, clip section, plugin tabs |
| Scene hierarchy | `scene_hierarchy.py` (1.9k) | outliner | partial | flat filtered list only |
| Asset browser | `asset_browser.py` (2.8k), thumbnails | — | missing | |
| Debug console, console commands | `debug_console.py`, `console_commands.py` (5.8k) | `fio-app::console`, `console_cmds.rs`, `console_io.rs`, `console_view.rs`, `console_ui.rs`, `view_distance.rs` | partial | Properties / Console tabs (vertical, by decision), category filter, Clear, history, the key below Esc, Play overlay, map logic's queued commands (user-only refused) and log lines; 86 of Python's 141 command names: help, clear, condump, play/stop, quit, map, list, info, get/set, fire, send, toggle, trigger, hide/show, tint, outputs/inputs, connect/disconnect, connections, spawn, delete/kill (delete all asks), portal_*, monster_kill/revive/revive_all, god/buddha/notarget, noclip, physics, setpos, saves, skycycle, r_renderer, r_list/r_info, view distance and fog; `console_tests.rs` (9), `view_distance` (2), fio-editor operations (2), `console_cheats` (2). Missing: toasts, entity links, filter panel, font buttons; map-changing commands in Play; 55 names needing absent subsystems (HUD/messages, save/load, cam, phys_*, wireframe/shadows/water, debug overlays, bind, pick, kiosk) |
| I/O editor | `io_editor_widget.py` | `io_ui.rs`, `fio-editor::io_edit` | done | table, dialog, UUID targets, undo; GUI-surface outputs to come |
| Logic graph, logic wizard | `logic_graph_widget.py`, `logic_wizard.py` | — | missing | |
| Terrain editor | `terrain_editor.py`, `terrain_brush_*.py` (3k) | — | missing | to look and behave as the Visgroups & Cordon window (owner's decision) |
| Cutscene wizard | `cutscene_wizard.py` (2k) | — | missing | |
| GUI editor | `gui_editor.py` (1.9k) | — | missing | |
| Face texture / surface inspector, decals | `face_texture.py`, `surface_inspector.py`, `decal_*.py` | — | missing | |
| Visgroups & Cordon window | `visgroups_window.py` | `visgroups_ui.rs` | done | User, Groups, Auto and Cordon tabs, padlock; Group Selection... / Edit... wait for the group dialog |
| Brush groups | `brush_groups.py` | `Editor::regroup_copies`, `fio_app::brush_groups` | partial | copies leave their groups; listed, renamed, ungrouped and selected in Visgroups; moving with mates, the group dialog and Play followers are to port |
| Packages, export | `package_*.py`, `export_job.py` | — | missing | |
| Plugin host | `plugins/api.py`, `manager.py`, `host.py` (3.7k) | `fio-plugin` | partial | untested, not wired in |
| Shipped plugins | `plugins/deathmatch`, `tidy`, `bigworld` | `fio-plugin` (Tidy, Deathmatch) | partial | Tidy, BigWorld and Deathmatch's editor side (its entity classes and map content) to port; plugins run sandboxed (WASM) |
| Multiplayer (Deathmatch's runtime, LAN, lobby) | `plugins/deathmatch` | — | out of scope | owner, 2026-12-15: multiplayer will be a whole new mode, not a plugin; ignored for now, not part of the deletion gate |
| Procedural map generator | `procedural_map_gen.py`, `procedural_generator.py` | — | missing | to look and behave as the Visgroups & Cordon window (owner's decision) |
| Procedural buildings/foliage (owner request) | — (new) | — | missing | |
| macOS native menu bar | Qt | — | missing | the one platform difference allowed |

## Object identity (UUIDs)

Every brush (`brush['id']`) and thing (`properties['id']`) has a UUID; it is
the identity I/O connections, groups, cutscenes, saves and BigWorld use.
Audited against the Python source on 2026-12-15. In the hot runtime paths
Python itself keys by `id(obj)`; Rust uses generational handles there, which
is equivalent within a session and also catches stale references.

| Use | Python | Rust | State | Evidence / gaps |
|---|---|---|---|---|
| Ids on load: backfill missing, dedupe (first holder keeps), keep file ids verbatim | `EditorState._dedupe_loaded_ids` | `fio-format::level::dedupe_loaded_ids` | done | `fio-editor/tests/ids.rs`: all shipped maps, 25,261 ids kept, none minted |
| Fresh UUID4 on create, clone, paste (OS randomness) | `uuid.uuid4()` | `fio-entities::RandomIds`, `fio-format::ids` | done | `ids.rs`: 100k minted, all UUID4, no repeats |
| id → object lookup | `find_entity_by_id` (brushes, then things) | `World::lookup_id` (`id_index`, O(1)); a shared id passes to the next holder | done | `fio-world` `a_shared_id_passes_to_the_next_holder` |
| I/O dispatch by `target_id`, then group id, then names; a rename keeps the connection | `io_system.py` | `fio-logic::manager` | done | `fio-diff/tests/io_by_id.rs` (rename, decoy with the old name, dangling id, no id) |
| Delayed events, gates, timers, LogicState keyed by UUID | `io_system.py`, `io_handlers.py` | `fio-logic` | done | `fio-logic` tests |
| Legacy Model inputs re-aimed at load, matched by UUID | `retarget_legacy_model_inputs` | `fio-world::load` | done | `io_by_id.rs` (things and brushes) |
| Monster `Respawn` restores the spawn health recorded by UUID | `world_runtime.monster_spawn_health` | `GameState::monster_spawn_health` | done | `io_by_id.rs` |
| Cutscene actors, look-at, direct and legacy events by UUID | `cutscene_runtime.py` | `fio-sim::cutscene` | partial | fight events and spawning a missing actor not ported |
| Selection survives undo by id, then row | `editor_state.py` | `fio-editor` | done | editor fixtures |
| Copies leave their originals' brush groups | `brush_groups.regroup_copies` | `Editor::regroup_copies` | done | `ids.rs` `copies_leave_their_originals_groups` |
| Inspector shows the id read-only | property editor "ID" | `fio-app::props_ui` | done | the ID button shows and hides the UUID, read-only and selectable |
| "Targeted by" list | `property_editor.py` | `fio-app::props::Targets` | done | green "Targeted by:" line, index rebuilt per World change; test `props_targets` |
| I/O editor writes `target_id` | `io_editor_widget.py` | `io_ui.rs`, `fio-editor::io_edit` | done | also the console's `connect` |
| Drag-link, logic graph, logic and cutscene wizards (write `target_id`) | `entity_linking.py`, `logic_graph_widget.py`, wizards | — | missing | |
| Visgroups (member UUIDs, hide by id, prune dead ids) | `view_filters.py` | `fio_app::filters`, `Scene::set_filters` | done | written into the map's top level while used; `filters` + `scene` tests |
| Savegame: state captured and restored per UUID | `savegame.py` | `fio-format::savegame` (document layer only) | missing | no capture or restore |
| BigWorld: index, parking and restore keyed by UUID | `plugins/bigworld/manager.py` | `fio-sim::streaming` (by handle) | partial | equivalent within a session; two objects sharing an id count as two |
| BigWorld cell deltas, disk streaming, `sync_world` | `persistence.py`, `streaming.py`, `runtime.py` | — | missing | |
| BigWorld editor streaming (resident set, merge back by UUID) | `editor_streaming.py` | `World::subset` (no merge) | missing | the editor holds the whole world |
| Render mesh cache keyed by `(owner UUID, surface)` | `render_table.py` | per handle | partial | a move or undo re-derives the brush mesh (correct, slower) |
| Pickup spin phase from `crc32(UUID)` | `pickup_look.py` | — | missing | no pickup spin |
| Console `ent_fire` / `pick` by UUID | `console_commands.py` | `console_cmds.rs`, `PlaySession::fire_input_to` | partial | `ent_fire` delivers to the found object's UUID (`io_by_id::ent_fire_reaches_only_the_object_whose_uuid_it_carries`); `pick` not ported |
| Console `phys_*` (Soma's controls) | `console_commands.py` (`cmd_phys_*`) | `fio-sim::phys_console`, `console_cmds.rs` | done (but `phys_mode`) | gravity / timescale / friction / damping clamped and set, sleep, info (`phys`), reset; Python's messages, toasts and `min`/`max` with NaN; every body woken and its gravity asked anew (`wake_all` with the session's gravity field); unit-tested |
| Plugin physics events, crossed cells | `logic_thread.py` (`events_wanted`, `drain_events`, `CROSSED_CELL_EVENT`), `plugins/bigworld` `refile_things` | `fio-sim::plugin_events`, `session.rs`, `streaming.rs` | done (Play side) | Soma records events only while a host listens to one of `PHYSICS_EVENTS`; `physics.*`, `physics.crossed_cell`, `portal_body_transit` emitted in Python's order and exact on fixture `soma_portal`; streaming (core BigWorld) re-files the crossed bodies at once (`Streaming::refile_things`, unit-tested). No plugin host drains the stream yet (`PlaySession::plugin_events`) |

## Player (standalone runtime)

| Area | Python | Rust | State | Evidence / gaps |
|---|---|---|---|---|
| Desktop/Android player | `player/` (11k) | — | missing | Android planned |

## Order of work

1. Editor shell parity: docks (done), menus and shortcuts, property editor,
   scene hierarchy, debug console.
2. Classic renderer (textures, lighting, models): the 3D view's look.
3. 2D view tools: handles, vertex/face editing, clipping, groups.
4. Asset browser, face texture tools.
5. The remaining editors (I/O, terrain, cutscene, GUI, logic graph).
6. Play gaps: rigid, Soma (and the explosions' body seam), sound, GUI screens, savegames.
7. HD_High.
8. Plugins, packages, player.
9. Benchmarks, then the deletion gate.
