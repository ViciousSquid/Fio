# Parity matrix: Python Fio → Rust Fio

**Python Fio was deleted from this branch on 2026-12-24, by the owner's
decision.** This file is the record of what was ported and of every
difference that was meant. The `.py` files it names are in the last commit that
had them, `5c9c59b3` (`git show 5c9c59b3:engine/terrain.py`), and Python Fio 3.6
itself is on the branch `3.6.0.0_Latest`.

**Nothing is compared with Python any more (owner, 2026-12-26).** Fio 4.0 is a clean break. The recordings of Python Fio
(`tests/diff/fixtures`), the tests that read them and the `platform-libm` feature are deleted; what is said of them below is how
things were when it was written. The tests hold Fio to what is written in them, or to recordings Fio made of itself
(`tests/diff/README.md`).

States: **done** (ported, tested, compared with Python at the time), **partial** (works, gaps
listed), **missing** (not started). "Evidence" names the test or check that
proves it. Line counts are the Python source (tests and tools excluded).

## Owner rules (2026-12-16)

* **Out of scope:** the standalone player, Python plugins, and multiplayer
  (2026-12-15). Their rows stay below, marked out of scope. Packages and
  export were too, until the owner asked for every remaining feature.
* **Version:** Rust Fio says its own (`version.txt`, 4.0.1.0).
* **Priorities:** the asset browser, weapons and the HUD, audio, and
  finishing the renderers (both of them).
* **The oracle was the Python build, with Debug Tables.** Python's Debug >
  Debug Tables exports a `fio-debug-tables-v1` snapshot (RenderTable,
  EntityTable, MonsterTable, TerrainTable, Soma, gravity, portals, key
  microscope, memory). Rust's Debug Tables writes the same snapshot, so the
  two were compared table by table on the same map and inputs, alongside
  pixel captures under Xvfb (`diff/python/capture_*.py`).
* **Better is allowed.** Where a more optimised approach exists, take it
  instead of copying Python's; list it with the row's deviations.
* **Rust improvements are pre-approved (owner, 2026-12-21).** Python will
  be deprecated entirely: any optimisation or fix that makes Rust better
  is approved without asking, result-changing ones included where
  Python's behaviour is a defect. Keep it deterministic and list it with
  the row's deviations (ARCHITECTURE.md).
* **Console font controls are intentionally omitted (owner, 2026-12-18).** Do not port Python's console font controls to the Rust version.

## The deletion, and what was open at it

The gate this file held was: every row done, the whole test suite passing with
the recordings of Python, the two engines timed against each other, and the
documents about Rust. At the deletion:

* **One row was partial**: Big World counted two objects that share an id as
  two. Closed: no two can share one (2026-12-24, `World::own_id`).
* **The two engines had not been timed scenario by scenario.** What there is:
  the monster arenas of STATUS.md (a Play tick 19 times as fast with 48
  monsters, 5.8 times with 1,024). The harness, `bench/run.py`, is in
  `5c9c59b3`, and can still be run from there.
* **Out of scope** (owner, 2026-12-16), so in no Fio 4.0: the standalone
  players (desktop and Android), Python plugins, and multiplayer.
* Python's command-line tools and the scripts that made the shipped models,
  textures, sounds and maps went too (owner, 2026-12-24). What they made is
  in `assets/` and `maps/`.

The recordings of Python stayed until 2026-12-26; they are in `f4016ebc` (`tests/diff/fixtures`), the scripts that made
them in `5c9c59b3` (`fio-rs/diff/python`).

## Data and format

| Area | Python | Rust | State | Evidence / gaps |
|---|---|---|---|---|
| JSON | stdlib | `fio-json` | done | 37 maps byte-identical round trip |
| Map documents, `.fiopak`, migrations | `engine/level*`, `asset_archives.py`, `savegame.py` (1.6k) | `fio-format` | done | every compression Python's zipfile writes is read (stored, deflate, bzip2, LZMA), checked with `packages.json`; archives are read through one set of rules and limits (`asset_archive.rs`): nothing is extracted, a name that climbs out is refused; packages have their own row |
| Entity classes | `editor/things.py` (2.6k) | `fio-entities` | done | 39 tests + diff fixtures over 14k entities. **Deviation (owner, 2026-12-25):** a relay, gate or timer is never drawn in Play, whatever picture or model it is given (Python shows their editor pictures there; `class_bits`) |
| Brush geometry, placement, kinds, faces | `brush_geometry.py`, `brush_placement.py`, `brush_kinds.py`, `brush_faces.py` (4.7k) | `fio-geometry` | done | 184 tests; curves: see the Curves row and "Curves in detail" |
| World store, journals | `entity_table.py`, `render_table.py`, `mover_table.py` (7.5k) | `fio-world` | done | entity table published to the renderer from the things journal (only named rows read; Play's Rotate animations and Prop fades/carry while running); brush render table (`fio-sim::brush_table`, incremental) |
| Terrain | `terrain.py`, `terrain_table.py`, `terrain_style.py`, `terrain_set.py` (6.5k) | `fio-sim::terrain` (`style`, `heightmap`, `sculpt`, `set`, `weld`; drawing: `look`, `mesh`, `grass`, `paint`, `frame`, `table`), `fio-app::terrain`, `passes/terrain` | done | collision complete for Play: height function (scalar f64 and NumPy-f32 batch), terraces (smooth/sharp/blocks), heightmap blobs (every NumPy numeric type, additive/replace, NumPy-scalar f32 arithmetic), sculpt tiles, several terrains (`additional_terrains`: first-wins, welds with PCG64/SeedSequence jitter, Big World fill holes), kill height from `_layer_height_range`. Diff fixture `terrain/features.json` (6 shipped maps + 29 feature cases, ~21k points, scalar + batch + kill low) bit-exact under platform-libm; trace parity now `same` on Terrain_Test_medium/medium2/small2. Deviations: collision is always the height function (Python's GUI switches to the built chunk grid, interpolated at the chunk's LOD, once a renderer has built it: camera- and frame-budget-dependent; gap up to 14 units on sharp-terrace risers, ~0.1 elsewhere); a record without a usable or unique id gets a fixed id (Python: random uuid4, so its weld jitter changes per run); a truncated sculpt-tile zlib stream is dropped (Python keeps the partial cells). Big-endian and Fortran-order heightmaps are read; a `float16` one as `float32` (deviation: Python's scalar height is then `float16` whole, steps of 1/16 and more). Not loaded: a `long double` one. A map from before the paint resolution or tiled stamps has its stamps baked again when its terrain is next painted, not as it loads (no map here has any). **Drawn** (2026-12-21) in Classic and Advanced, in the editor and Play: height-grid chunks at Python's four details with its schedule, Blocks meshes, every style's colours, layers, details and dither, ground textures, painted tiles, grass, strata walls, welds between looks, holes, Big World's fill and streaming. Oracle fixture `terrain/mesh.json` (31 cases: grids and Blocks within 1e-3, blades within 2e-3, walls / pins / holes / gradients equal, builds asked for equal frame by frame on 4 camera paths) and picture comparisons (STATUS, 2026-12-21). Built in the background on every core, the same on any number; an edit rebuilds the chunks it touches; F5, Stop and an unchanged terrain rebuild nothing. Rust-only: terrain is lit by the shared light grid (Python: the 8 nearest lamps); it is drawn in the views through portals (Python leaves it out); Advanced's walls have the brightness Classic's have (Python's `HDTerrainGL` does not convert the wall program: about 30% darker); a filled world's height range is the authored ground's in Play too (Python: only in the editor); one build serves the editor and Play; grass is grown within 3328 units (it is drawn to 3072) and waits for the textures' mean colours instead of growing twice; blades stand on the scalar f64 height; paint saved at another resolution is resampled without fading its tile's outer texels; the strata's filter width has no jump at a bed's boundary; ground shows its vertex colours until its textures are read. Limits: 16 holes a terrain (Python: the 16 nearest); the ground's normal maps must share one size class. Edited in the Terrain Editor (its row). Water's caustics fall on the ground too (the one light loop, `light_from` / `cookie_tint`). Terrain casts no shadow, as in Python **Rust-only, by the owner's word: no seams between chunks.** A biome's colours (and untextured grass) go by the whole terrain's range of heights, where Python stretches them over each chunk's own; Python's darkening of a chunk's triangles by row is an even tone; two chunks at different details draw their shared side through the same points. **Rust-only (owner, 2026-12-23):** strata walls for Blocks terrains (`strata_blocks`, off by default; Python ignores it): upright, the rock laid by the block. The top layer of every strata wall is the ground's own, fading into the rock over the next (Python: a thin lip over brown earth). The ground, blocks and their sides are not drawn seen from beneath or within (Python shows them). `stacked` (no key unless on; Python ignores it): a terrain on top of others, the highest ground wins, no weld, its walls down to the foot of what it covers (`terrain::stack`). A solid terrain's drawn walls stop players, props, monsters and shots (Python: anything under the ground is lifted to its top). The walls' foot goes by the ground before Subtract's cuts (Python: with them) |

## Simulation (Play)

| Area | Python | Rust | State | Evidence / gaps |
|---|---|---|---|---|
| Logic, I/O, triggers, timers | `logic_*.py`, `io_system.py` | `fio-logic`, `fio-sim` | done | 174 tests; trace parity **Rust only (2026-12-24):** a trigger brush with an angled shape fires inside that shape (its planes, `trigger_table`), not in the box round it; a box fires as before; **(2026-12-27, owner):** a trigger with the action `hurt` hurts Monsters too when Monsters is ticked in its Detection Filters (`apply_monster_damage`) |
| Player movement | `player.py` (3k) | `fio-physics::player` | done | trace parity, 8 maps × 600 ticks. **Deviation (owner, 2026-12-24):** what comes against the player's side never throws them down through a floor, up onto a wall, or into something else; they leave it by the side (`leave_box`, `fio-sim/tests/never_in_walls.rs`). **Rust only (owner, 2026-12-25):** a solid with planes, such as a stair turned by an angle, is stepped onto as a box is: the same height, the same room above, onto a face that is ground (`step_onto`, `fio-physics/tests/player.rs`) **Deviation (Rust improvement, 2026-12-25):** a solid whose faces meet at a sharp edge is touched only within the player's radius of its own box; by its planes alone, as Python has it, a splinter of rock held the player still from more than 100 units off (`Player::beside`). **Deviation (Rust improvement, 2027-01-01):** the end of a wall cut to meet another at a corner has no side of its own; the side of its box stands for it, so nobody who slides along the other wall is held by it (`Player::past_edge`) **Deviation (2026-12-25, `portal_fit.rs` `hull_fits`):** at a portal's exit the player is tested round (radius 25) against faces that stand at an angle to the world's axes, as when walking; Python tests the square box, whose corners reach 34.8 at 35 degrees and pushed the player off the line in a turned doorway. Walls along the axes are tested as before: `Portal_Test` and `portal_test_moving` walk the same tick for tick. |
| Spatial grid, LOS | `spatial_grid.py` (2k) | `fio-physics::grid` | done | ported tests |
| Movers, doors, rotate | `mover_table.py` | `fio-sim` | done | trace parity; group followers enter the table as movers placed by `restore_placement` (`fio-sim::groups`, fixture `groups`). **Owner deviation (2026-12-16):** a player standing on a turning brush (rotating mover, swinging door, turning group follower, Rotate / carried model proxy) is orbited round its centre and their view yaw turns by the spin's vertical component (`fio-sim::ride_spin`, `fio-diff/tests/ride_spin.rs`); Python only translates the rider. **Deviation (owner, 2026-12-24):** a leaf that swings is stopped by a player it would touch as it is turned; Python's stopped for whoever was in the box round it (`leaf_into`) **Rust only (2026-12-24):** `door_direction` may be a direction `[x, y, z]` as well as a name, so a door in an angled wall slides along that wall; an angled leaf that swings hangs on its own edge; what stands in the way is tested against the leaf's own shape (`fio-physics::travel`) |
| Monsters | `monster_*.py` (5.7k) | `fio-ai` | done | seeing, aiming, shooting (two legs), chasing, walking and knocked through open portal pairs, the mouth's hold and a portal-aware patrol's route (`fio-ai::{portal_sight, portals}`), crossfire and infighting (12 monsters and 48), flyers and knockback bit-exact on fixture `monster_play` (12 maps, `fio-diff/tests/monster_play.rs`, every monster and projectile each tick; `platform-libm` for the last place of a heading). Deviation: `PortalSight.aim` is its scalar rule at every count (Python: NumPy from 64 agents x pairs). F7 shows what each monster sees (`ai_debug_ui.rs`). Far monsters on a streaming map think less often and parked ones not at all, under any camera (Python: only under an overhead one): "Monsters by tier" below |
| Monsters meet bodies | `monster_physics.py` | `fio-sim::monster_physics` | done | `MonsterPhysics.after_step` after each Soma step, only with monsters (impact damage, crush against world or heavy body, heavy shove incl. flyers, shared momentum and knockback, walked-into pushes, blame); exact on fixture `monster_physics` (`monster_bodies`, `monster_bodies_wall`: per tick bodies, monster pos/health/dead/awake, pass counters). Monsters under gravity volumes too (framed axis, `walked_by` off the up, extent along the up, `_knock`, `_slide`, `_shove_along`, walked-into pushes in the floor plane), exact on `monster_gravity` and on `soma_step`'s gravity_test (the Flyer under the chamber's up gravity meets Drum_3 and the brush Crate_1). Not ported: registered actors (plugin bots) |
| Combat | `logic_combat.py` (1.8k) | `fio-sim` | done | armed fixture; barrels in the hitscan, projectile hits and blasts (`_spend_armed`, `_set_off_blasts`) held by the explosions fixtures; `_jolt` is `Soma::impulse` through the seam (its impulse is replayed against Python's Soma in `monster_physics`); models' collision stops hitscan, projectiles, rockets, blasts and monsters' sight (fixtures `play_inputs/{behind_props, stands_on_meshes}`). **Deviations (better):** a physics Prop stops shots and the GUI aim where it is now (Python: where it stood at Play start until it is moved by hand); hitscan meets a Mesh / Simplified Prop's triangles, not its box |
| Portals | `logic_portals.py` (1.4k) | `fio-sim` | done | I/O inputs done (`io_world_inputs.rs`); physics bodies (Props and brushes made `prop_physics`: every body is an `ObjectRef`) through open pairs once per Soma step (`portals/bodies.rs`) and the exit push of bodies, exact on fixture `soma_portal`; the event drain (outputs, plugin `portal_transit` / `portal_exit_push`, sounds, monster noise, monsters' exit push), the view carried through (`carry_view_through`, `take_player`, frame-aware exit push), projectiles through (`transit_projectile`, float32 like NumPy) and the held body (`hands_through_portal`, `take_held_through`, `_carry_held_through`) exact on six cases (`fio-diff/tests/portal_cases.rs`, `diff/python/emit_portal_cases.py`; `gravity_exit` needs `platform-libm`). Deviations: scalar projectile path only (same answers); a held body is taken through until it is wholly behind the plane (Python only while its centre is in front, and at a walk the body, up to a step ahead of the hands, is often already past it and is left behind); no plugin event for the portal noise. PortalSight for the monsters: `Portals::update_sight` (Monsters row) |
| Rigid bodies | `physics/rigid.py` (3.2k) | `fio-physics::rigid` | done | body rows, shapes, `world_contacts`, pairs, solver, rest, substeps (`rigid::{step, solve, rest, pairs, ...}`); exact on fixtures `rigid_step` (13 scenes), `rigid_world`, `rigid_solver`; driven by Soma (next row) Rust-only: a column broad phase and one helper core from 500 awake bodies; the same bits as one core (THREADING.md) |
| Soma (soft) bodies | `physics/soma.py` (3.4k) | `fio-physics::soma` | done | start settling (fixture `soma_start`); controls (`soma::control`: hold / let_go / steer / impulse / kinematic / wake) with `prop_runtime.py`'s held-body carry, throw and drop (`fio-sim::pickups`); the API apart from stepping (`soma::{api, query, monsters, stow}`: bodies added / removed / parked and back, `impulse_radial`, `topple`, `stand`, `teleport_body`, `sync_entity_position`, `restore_placements`, the queries, the monster calls, `_refresh_flags` through the thing journal, `_audit_flags`; wrappers on `fio-sim::props::PropPhysics`) exact on fixture `soma_api` (3 maps, ~200 ops, every column after each); stepping (`soma::fixed`: `step` / `_fixed_step` in Python's order over `rigid::step`, `soma::{after, gravity, player}`, driven by `fio-sim::props::PropPhysics::step` each tick, poses written back through the journal) exact on rigid fixtures `rigid_step` (13 scenes), `soma_after`, `soma_gravity`, `soma_player`, and on whole Play sessions `soma_step` for drop, roll, topple, barrel-on-its-side, a stack and a pile of drums; between steps bodies are drawn at Python's blended poses (`render_poses` written over the entity table's `pos` / `model_base_matrix`, `fio-sim::entity_table::overlay_bodies`, trace parity unchanged); masses are kilograms throughout (legacy maps' masses x20 on load, `mass_unit: kg` saved) and a prop_physics' mass goes with its volume when its scale is edited in the property editor, a typed mass overriding it; gaps listed in that test (`KNOWN`): `is_physics` brush bodies (`brush_body.py`), one ulp of NumPy SVML `arccos`/`sin` in a held body's spin. Owner rule (Rust): **a drum (cylinder body) meets other bodies as its cylinder, never as its model's mesh**, as a ball meets them as its ball; Python's Soma is held to the rule only inside the fixture emitters (`emit_soma_step_fixtures.py`, `drums_as_cylinders`); without it two drums that touch move differently from the first Soma step (tick 2) on, a deviation and not a port error: the Player 2 emitter lacked it, which is what was seen there; every emitter with loose drums needs it. Bodies placed touching (drums in a row, drum on box, toppling drum on ball, one inside another), both row orders, a player walking into them, are exact for 480 ticks: `soma_play_contact`, `soma_play_contact_reversed`, and `player2`'s `touching`. Design reference: Doom 3's `idPhysics_RigidBody` (dhewm3), Python the oracle. Python is reference only and is not changed. Owner-approved Rust-only deviations (each documented here). Landed (identical results for non-degenerate input; a fuzz of Python's Soma over 8,300 degenerate scenarios found the cases): an edge through a ball's centre or a drum's axis pushes the body away from the box across the edge instead of giving a zero or noise normal (`rigid::edges`), a zero normal gives a zero impulse in the solver instead of a division by zero (`rigid::solve`), a hold's NaN or infinite turn is no turn (`soma::control`); tests `fio-physics/tests/degenerate.rs`. To land once stepping matches the fixtures bit-exactly: zero-normal contact guard, inertia ratio cap (tested thoroughly), `phys_timescale` as step rate (more normal-sized steps, not bigger ones); the player meets the bodies in Play as Python's does (`Soma::body_colliders`: `player_colliders`' proxies as colliders of `Player::update` -- turned boxes, unturned boxes on the AABB passes, balls that hold nobody up; `Ground::Body` and `Soma::ground_row` for riding; none with the player's physics off, and no player for `Soma.step` then), exact tick by tick on Play fixtures `soma_play` (`fio-diff/tests/soma_play.rs`, all 14 maps, `soma_play_throw` with the use key and the fire button); `_standing_meshes` (a Mesh body standing as placed, e.g. a book, meets other bodies as its mesh: `Soma::stand_meshes`; `soma_player_crowd`, `soma_mesh`); brushes made prop_physics (`brush_body.py`; `fio-sim::brush_bodies`: chosen as `prepare_physics_brushes` does, out of the session's `SpatialGrid` (`set_physics_bodies`), registered after the models in brush order, a clipped one with Collision AABB as its box, drawn at the body's published pose through the brush table's runtime source `PlayRuntime` and in the 3D view by `fio-app` `Scene::sync_brush_poses`, which draws movers and doors moved too) exact on `soma_step`'s `physics_test`, `soma_brushes` (dropped, stacked, dense on light, rolling, bouncing, weightless, non-solid, clipped) and `soma_brush_chamber` (gravity_test without monsters) and test `brush_bodies_match_python`; the first fixed step's wake of floating bodies asks the gravity volumes as Python does; gravity_test (its Flyer meeting Drum_3 and the brush Crate_1) exact over all 360 ticks since `soma_step` runs the monster AI as `FioTestSession.step` does and monster gravity is ported; Soma bodies' own pull by gravity volumes (`soma::gravity`, the session's field) exact there and on `soma_gravity`; gaps: one ulp of NumPy SVML `arccos`/`sin` in a held body's spin. A clipped brush made prop_physics with Collision Shape Mesh meets bodies as its faces while it stands as placed and the player as its faces however it is turned (`BodyDesc::{mesh, faces}`), exact on fixture `soma_play_faces`. Rust-only (owner, 2026-12-21, "a prop_physics is a prop_physics"): a physics brush is carried as a prop_physics is -- its record has a prop_physics's carry settings (`carry_enabled`, `carry_reach`, `carry_distance`, `carry_offset`, `drop_velocity`, `drop_angular_velocity`; `brush_body::make` writes them, carryable, as a placed prop_physics; absent, not carryable, so old maps play as before) and `fio-sim::pickups` takes, holds (`Soma.hold`), throws (`throw_speed` of its body's mass) and puts down Props and physics brushes by one path (`Pickups::held` an `ObjectRef`), `_too_heavy` with its body's mass; Prop-only: outputs, billboard facing; a held brush goes through a portal as a held Prop does (STATUS.md "Carryable physics brushes") |
| Explosions | `explosions.py` (1.5k) | `fio-sim::explosions` | done | `ExplosionRuntime` (damage, fuses, burning, chain, blast on player / monsters, wrecks, scorch, shake, sounds, outputs, save record), Effect explosions (`explode_effect`, `finish_explosions`, `preview_explosion`, `EffectStore`), `explode_at`; bit-exact fixtures `tests/diff/fixtures/explosions` (5 scenarios, every tick); bodies pushed, jolted and thrown through one seam (`explosions/seam.rs`), brushes made prop_physics too; explosive Props hurt by hard knocks (`impact_damage`, fixture `play_inputs/impacts`, to 1e-7: debris turns through libm's sine) |
| I/O inputs, light paths, parenting, dolly zoom | `prop_runtime.py`, `light_paths.py`, `logic_parenting.py`, `dolly_zoom.py`, `shake.py`, `model_rotate.py` | `fio-sim::{io_host, light_paths, parenting, dolly_zoom, decal_text, model_rotate}` | done | every input any class registers does its work (`fio-diff --test play_inputs`: `every_registered_input_is_ported` fires them all, `unported_inputs` stays 0); 13 scripted scenes, every tick, against Python (`emit_play_inputs_fixtures.py`: outputs, positions, settings, rotations, marks, health). Deviations: `SetCustomGif` with nothing named is ignored; `Wake` wakes the body it names; `Drop` lets go only of the Prop it is sent to; a light's `parent_offset` is worked out for the session, not written into the light; `Collect` and `Respawn` run at the end of the phase that sent them (at most 64 rounds a tick); a Prop that rotates fires `OnRotateBeat` at each of its Beats per turn (`rotate_beats`, none unless set), which Python has not (owner, 2026-12-25) |
| Cutscenes | `cutscene_runtime.py` | `fio-sim` | done | playback with `fight` events and spawned actors ("Cutscene actors" below); image events over the Play view (`fio-sim::cutscene_images`, `cutscene_images_ui.rs`; which are refused, fades and rectangles exact on fixture `cutscene_images`), decoded on a thread as the cutscene starts; a camera key's FOV is drawn (Python stores it and draws the player's). A package's own cutscenes are out of scope with the packages |
| GUI screens | `gui_surface*.py` (3k) | `fio-sim::gui*`, `fio-app::gui_*` | done | layouts, bindings, presses, GUI I/O, aim, bake (modern, terminal, split-flap), the GUI pass in Classic and Advanced; plus the owner's Zoom toggle (Tab leaves). Panel draws in Play (GUI-checked); every gui_control_test button works (test: aims, presses, readouts, Stop restore). Aim, focus, hover hit, Use / fire presses (no shot while a screen takes the click), `published_focus` and every output fired match Python tick by tick (`diff/python/emit_gui_fixtures.py`, `fio-diff --test gui_screens`: panel, armed, gui_control_test). Deviation (better): a wall blocks the aim in every map; Python's `_blocked` sees nothing below 16 collision brushes (`collision_rows()` None). Deviation (owner, 2026-12-24): on a model's screen a terminal's text keeps inside what the model's own frame leaves open (`gui_models::opening`, worked out once with the model); in Python the frame round the retro terminals covers the first and last lines. The glass goes on behind the frame, and pointing, hover and Zoom follow the text. Split-flap boards turn cell by cell and clatter (`fio-sim::splitflap`; cells, motion, bursts, file, volume and position match Python, `fio-diff --test splitflap`). Deviations: they go by the session clock, not the wall clock, so a replay sounds the same; the flap falls as Python's (`gui_flap::board_quads`, fixture `splitflap_quads`), drawn as quads over the screen from one atlas of characters a colour, so a board that turns, or is told another text, bakes nothing; its falling flaps are drawn last, furthest row first, since the pass writes no depth, and the cursor over them. Elements scroll and blink at Python's speed by the session's clock (still while paused), in both renderers: each moving element is baked once as a picture of its own and moved by a uniform (offset or alpha), so nothing is baked again and a still screen costs nothing. Deviation: they move on screens with nothing to press too (signs, a terminal's cursor), which Python draws still. In Advanced their soft edges are corrected for blending in linear light, or moving words outshone still ones. Aim, press and Zoom not GUI-checked yet. GIFs play (Rust-only, owner's request; Python shows the first frame): as an element or the background, both styles, in Play by Play's clock, in the editor's 3D view and on the GUI Editor's canvas (`gui_film`: decoded and drawn on a thread, each drawn picture kept while there is room) |
| Model collision (meshes, simplified, `.collision.json`, scenery proxies) | `collision_simplify.py`, `collision_file.py`, `logic_collision.py` (model parts) | `fio-physics::{collision_simplify, collision_file, model_mesh}`, `fio-sim::model_collision` | done | model triangles, simplified meshes and collision files exact (`collision`, 339 models); Mesh / Simplified prop_physics as Soma mesh bodies (`soma_step` `soma_mesh`); scenery proxies built at Play start exact (`scenery`, 3,331 proxies on 38 maps): boxes in the grid, meshes for the player, the test map `scenery_props` traced exactly for 600 ticks. Mesh proxies and solid curves are grid rows (sight, monsters and rays down by the box, Soma by the triangles, found by ground square: one column of a 900-triangle mesh 0.9 us instead of 88 us, debug build; fixture `play_inputs/stands_on_meshes`), carried, turning and exploded models included. Deviation: Big World's far models are built at Play start, not later |
| Gravity volumes / frames | `gravity_volumes.py`, `gravity_frame.py`, `monster_gravity.py` | `fio-physics::{gravity_volumes, gravity_frame}`, `fio-sim` | done | volume runtime on the grid's gravity index, I/O inputs with blends and outputs at Python's times, the player's pull, frames, reorientation, roll and rolled Play camera; exact on three Play fixtures (`fio-diff/tests/gravity.rs`). Portal frame carry done (`portal_cases`). Monster gravity (`fio-ai::gravity`, `monster_gravity.py`: `select` with cells, held rows, grace, the smallest and nested volumes, `_take` / `_release`, `update_row`, `fall` with zero-g drift and the standing cache, `_blocked` / `_ground` / `floor_clamp` / `try_step` along the up, eyes, flyers' hover aim, `unreachable`; the `MonsterAI` hooks: rows under gravity sit out the dense pass, `_flatten`, `_ground_vector`, `_side_direction`, `_step_blocked`, alerts' `_reachable`, doors only upright; `GRow` per table row carried by `_reconcile`; `_sprite_up` reaches the entity table's fixed-yaw column as Python's code) exact bit for bit on fixture `monster_gravity` (`diff/python/emit_monster_gravity_fixtures.py`, 2 maps x 360 ticks: ceiling, east wall, zero-g, weak and I/O-flipped volumes; positions, health, `_sprite_up`, `g_*` rows, bodies). Soma bodies' pull exact (`soma::gravity`). Deviations: a portal's mouth does not unblock a monster's step under gravity (portal holes in `_blocked` not ported); Stop puts `_sprite_up` back through the write log rather than `drop_sprites`. A saved monster's `gravity_vel` is put back, and Player 2 has a pull of its own. Missing: registered actors under gravity (plugin bots) |
| Sound | `view_audio.py`, `speaker_audio.py`, `gameplay_sounds.py`, `audio_archives.py`, `sound_debug.py` (1k) | `fio-audio`, `fio-sim` (`SoundRequest`, `take_sounds`), `fio-app::sound` | done | **owner priority (2026-12-16)**. `fio-audio`: own WAV reader, MP3 (nanomp3), library, positional mix, lock-free 32-voice mixer, sinc resampler, cpal device; checked against pygame (`tests/{decode_fixture,spatial_fixture,view}.rs`). Simulation's sound requests exact (`fio-diff/tests/sounds.rs`, 89 requests). App wiring (`fio-app::sound`: preload, level sounds, queue played against the Play camera, loops follow, stop on leaving Play, `[Audio]` volumes) is in but not yet checked by ear or by test. Sounds and music inside `.fiopak` archives play as loose files do (`library.rs`), and `debugsounds` shows where each is heard from (`debug_draw.rs`, `sound_debug.py`). Deviation: a looping sound has a voice only where it is heard, and comes in where it would be had it played all along (Python plays it at no volume, and plays none past its 8 channels, wherever they are) |
| Savegames | `savegame.py` (1.6k), `logic_session.py` (`save_session`, `load_session`), `console_commands.py` (save / load) | `fio-format::savegame` (document, modes, `plan`), `fio-sim::savegame` (`capture_save`, `restore_save`), `savegame_bodies`, `fio-ai::saved`, `fio-app::savegame_ui`, `local_time` | done | Full, delta and both, and Big World's per-cell saves; `restore_auto` with exact / related / incompatible bases and the "Base map mismatch" question; versions 1-3; malformed and newer files refused with Python's messages before anything changes; written atomically. `save` `load` `quicksave` `quickload`, the pause menu's slots, a map's own slots (at most 16). Files work in both directions: on 15 maps Rust's save after 151 ticks is Python's value for value, each side loads the other's, and the 120 ticks after agree (`fio-diff/tests/savegame.rs`, `diff/python/emit_savegame_fixtures.py`). What is and is not kept, and every deviation: "Savegames in detail" below |
| World streaming (BigWorld) | `plugins/bigworld` (core in Rust) | `fio-sim::streaming` | done | core streaming in Play (Rust-only: Play start works out the active cells first, then writes every object once on every core; same records, log and Stop as Python's park-then-activate order); per-cell saves (see Savegames); disk streaming, on by default (Rust-only design, see "Disk streaming in detail"); what comes and goes during Play is filed (`sync_world`, below). The overhead camera's fit (`streaming::fit`) is per player. The menu, the switch and the debug overlay: see "The shipped plugins" |

## Rendering

| Area | Python | Rust | State | Evidence / gaps |
|---|---|---|---|---|
| Renderer contract | `renderer/api.py`, `core/*` (8k) | `fio-render` (data side), `fio-app::{gfx, passes, quality, render_thread}` | done | **Rust only since 2026-12-28 (owner): one renderer.** Its Lighting is simple (Python's Classic) or full (HD_High), a row of the graphics table that the level of quality fills in (`fio-app::{quality, graphics}`; GRAPHICS.md). Below, Classic and Advanced are those two. Classic and Advanced behind one stage loop (Opaque, Sky, Decals, Effects, Haze, Blended, Sprites, Translucent, Overlay) on their own render thread; live switching. Frame reads are one mechanism (2026-12-16): a pass asks per stage for a colour copy, the opaque depth and/or a hook (`ScenePass::reads`, `passes::Plan`), the same in Classic and Advanced (whose resolve is the first hook); one shared binding set (group 2 `frame_colour` / `frame_depth` / `frame_samp`); no split and no copy when nothing reads. Pixel-identical before/after on 10 scenes x 2 renderers (`--view-shot`, scripted clocks). Deviation (better, same picture): no depth copies at all (after the opaque stage the view's pass holds depth read-only and samples it), Advanced is one pass fewer when it does not resolve. Portal views (2026-12-21, `fio_app::portal_views`, `portal_gfx.rs`, `Gfx::draw_portal_views`): Play's views through open portals in Classic and Advanced -- candidates, distance fade, direction, the 4-view budget, recursion 1, virtual camera, oblique near plane (`Camera::clip`), rim, Feather/Rim shimmer with pulse, fades; the GUI screens are drawn in the views as in the 3D view (`portal_overlay`). Checked against Python captures of Portal_Test (aperture mean abs diff 1.2 Classic, 1.4 Advanced, against 19.9 before) and portal_test_moving. Deviations (better): each view is drawn whole into its own target and laid over the aperture as one depth-tested quad at the end of the opaque stage (no stencil in any pipeline: Python's stencil cut, virtual scene and depth flatten give the same picture); a fading portal blends over the wall behind it (Python faded it to what was drawn before the world's brushes) and its shimmered edge meets the wall at any opacity; the rim is drawn over the shimmer (Python's was dashed); the distance fade is measured from the eye (Python: the hull's middle); a view's occlusion and reflections are left to the 3D view's frame (Advanced). Not drawn: portals seen inside portals (Python's recursion is 1: none either), the aperture planes' narrower culling of a view (`_portal_aperture_planes`; GPU chunk culling uses the view's oblique frustum). The Display box (Textured, Solid Lit, Wireframe, Overlay; F2, `r_wireframe`, in Play too), curves, the 3D view's icons, links and outlines (`view_marks.rs`) and the clip pass (`passes/shapes.rs`) are done. Left out: occlusion queries (`forward/occlusion.py`, `cell_cull.py`), see "What the renderers do beyond Python" |
| Classic (forward) | `renderer/forward/*` (9.5k) | `fio-app::gfx`, `textures`, `mapview::brush_mesh`, `passes/*` | done | done (each checked against Python captures): textured brushes (Python's UVs, `.fiopak` textures, untextured colour, Glow, caulk skipped, nodraw editor-only), point lights and light volumes (first 128), distance fog, back-face culling, Python's start camera; sprites (`draw_sprites_instanced`, oracle over all 65536 kind words); OBJ/MTL models (opaque, clear, fading, editor models); sky (panoramas in a cube, sky-cycle fades); glass; water (waves, ripples, refraction, absorption, caustics, foam, SSR, sun, sky reflection, underwater); point-light shadows; effects (fires, fireballs, particles, haze, scorch, Effect lights, shake). Lights of emissive brushes and of screens (`aux_lights.rs`), lights coloured by a texture in Play (`fio_sim::texture_light`). Also done (see "What the renderers do beyond Python"): blood, wet, emissive, picture and text decals, see-through trigger / gravity / clip brushes (`see_through.rs`, `passes/shapes.rs`), touching water as one surface (`water_joins.rs`), convex and turned water, water's caustic light (`water_caustics.rs`), reflection probes (`probe_gfx.rs`), Effects in water's reflections, water on the lens (`lens_water.rs`, `lens_gfx.rs`), GIFs on faces (`gif_textures.rs`), pickups' spin and light, rockets' light, curves, Solid Lit / Wireframe / Overlay (`brush_shapes.rs`). Not ported: occlusion queries **Rust only (2026-12-24):** a light volume may be turned (its yaw), in both renderers; a brush's Smooth Shading (off unless ticked) shades the edges it shares with other smooth brushes as one surface without changing the brushes (`smooth_brushes`) |
| Advanced (Python's HD_High; renamed by the owner, settings saying `HD_High` still load as it) | `renderer/hd_high/*` (17k) | `fio-app::{hd, hd_post, hd_ao, hd_ssr, hd_bloom, hd_noise, hd_material, hd_material_gpu}`, `gfx` (`fs_hd`) | done | done: everything Classic has (above), in an HDR target through `fioShade` (lamps, volumes, GGX, ambient, indoor ground, fog), indoor exposure, material maps on brushes (normal + height, ORM, sidecars; parallax occlusion mapping; `r_parallax`, `r_lodbias`), point-light shadows (`POINT_SHADOW_GLSL`), models' data and reflectance for the resolve (smooth models reflected), the post chain (SAO, SSR, bloom, sun shafts, compose with NumPy's grain, FXAA), `HdPreset` / `--hd-preset`. Lane R6 (STATUS 2026-12-16): the panorama's sky light (`skylight.rs` = `skylight.py`, panorama ambient, 512x256 environment map with mips for rough reflections, the resolve's fallback and haze, openness-eased exposure: `hd_env.rs`); the sun (`fioShade`'s sun term from the HD sky settings) with `fioSunShadow` (`passes/sun_map.rs`: `_env_sun_frame` incl. the follow window, brushes with sun-facing faces culled, models' meshes both sides, redrawn only when a caster, the sun or its frame moves, and then only what has moved, over a copy of the standing casters' map); shafts from the real sun; light cookies and `fioCookieShadow` (also Classic, `cookies.rs`). Checked on conference_room, Office_1970s and Projector_Test against Python captures. The procedural sky (`atmosphere.rs`, `passes/atmosphere.rs`; fixture `sky/atmosphere`), the clouds over any sky and their shadows (`clouds.rs`), reflection probes on water and smooth surfaces, generated material maps (`material_gen.rs`, Python's bytes and cache names; fixture `materials/generated`), material maps on models. Deviations: the sky volume is Rg16Float (Python RG16); the map shader needs 17+ sampled textures (asks the adapter for up to 32); the sun map keeps apart what has not moved in this session, where Python keeps apart what never can (a mover, a door, a brush body; same depth; 2026-12-29, STATUS.md). Deviations awaiting a decision: blending in linear HDR where Python blends gamma-encoded (glass, smoke, sprites, tool brushes; water is blended as Python's), bloom in Rgba16Float (Python R11G11B10F) |
| Shadows | `forward/lighting.py` (`render_shadow_maps`), `hd_high/lighting.py`, `shaders.py` (`SHADOW_GLSL`, `POINT_SHADOW_GLSL`, `depth_cube`), `core/visibility.py` | `fio-app::shadow_maps`, `passes/shadows.rs`, `gfx` (`point_shadow`, `point_shadow_hd`) | done | point lights done in both renderers: `casts_shadows` lights, at most 8 nearest, one depth-map array, Python's casters, sizes, softness, bias and update policy (only changed faces redrawn, idle frames draw nothing); models cast as their meshes; checked against Python captures of Light_Test and dLight_Test and in Play. Deviation: 32-bit float depth (Python 24-bit Classic, 16-bit HD). Advanced's sun shadow and cookie shadows (both renderers) done (lane R6). Terrain receives lamp, sun and cookie shadows (2026-12-21). Shadows are on for every machine unless `shadows_enabled` in settings.ini (the Settings checkbox) says otherwise; Python left them off on low-power ARM (owner, 2026-12-24). Props receive the lamps' shadows in both renderers, as the brushes do (a fan's blades over the beam before them); in Python a lamp lit a prop through whatever stood between (owner, 2026-12-25). **Rust only (owner, 2026-12-25):** a brush drawn with a picture that has holes (alpha under 0.1: leaves, a grating) throws the shadow of the picture, of a lamp and of the sun; its nodraw and caulk faces throw none (Python: its whole box does; `Caster::picture`, `picture_shadow_tests.rs`) |
| Cables between path nodes | none | `fio-app::cables`, `Scene::string`, `forms::PATH_NODE` | Rust only (owner 2026-12-25) | A PathNode's `link`: `cable`, `cable_tension`, `cable_thickness`, `cable_colour`, `cable_texture`, `cable_look`, `cable_bunting`; Python keeps the keys and draws nothing. `fio-app/tests/cables.rs`; STATUS, "Cables between path nodes" |
| Effects, explosions, scorch, shake | `forward/passes.py` (`draw_effects_instanced`: fires, explosions, particles), `core/heat_haze.py`, `explosion_rows.py`, `forward/decals.py` (IMAGE kind), `entity_table.py` Effect columns, `shake.py::apply` | `fio-sim::effect_render`, `fio-app::effects`, `passes/effects.rs` | done | Classic and Advanced. Rows exact against Python (fio-diff `effect_render`: explosion, particle and haze instance rows, Effect lights with the flash and NumPy-sine fire flicker, alive flags, GIF frame per tick, in 4 explosion scenarios; the journal-driven table equals a full read every tick). Drawn as Python: FIRE/ORB/CUSTOM GIF billboards back to front (Pillow's frame timings), EXPLOSION sprite-sheet fireball (17 blended frames, growth, flash, soft edge), stateless particles (48 a row, Python's hash and presets), explosion and fire heat haze over a frame copy, scorch decals (projected box, `dst*(src+1-a)`, 90 s life, 20 s fade), Effect lights in the light list in slot order (flash, flicker) and in Advanced's exposure lamps (`_env_lamps` key), the Shake's wobble on Play's view. Effect marker boxes gone (the pass draws them). Advanced: blended in the linear HDR target, where Python blends its gamma-encoded frame (sprites the same; decals exact by a 2.2 power). Water reflects them (`EffectShare`); blood and placed decals: see "Face texture / surface inspector, decals" **Rust only (2026-12-24):** an emitter may bend the air above it (Heat haze), as a fire does |
| Fog volumes (fog brushes) | `draw_fog_volumes`, `fog_arm.frag` | `fio-app::fog_volume`, `passes/fog_volumes.rs`, `forms::FOG` | done (deviates, owner 2026-12-22) | **One look since 2026-12-28 (owner): volumetric; `fog_style` is no longer read.** Before: two looks, the brush's Appearance (`fog_style`, Rust-only; Python ignores the key). Standard, the default and every existing map's: Quake 3's fog in place of Python's noisy haze (one flat unlit colour, opacity the square root of the ray's length in the volume over its opaque distance). Volumetric: drifting patches, lamp glow (`bake_lamps`), Advanced's sun through its shadow map, thinner towards the top; it replaces the level-wide `r_fogvolumetric` and the bottom bar's Fog box, both removed. Opaque Distance (`fog_distance`, Rust-only) in world units; without it 3 x the cube root of the volume / `fog_density`. `fog_noise_scale` is not read. A volume over 4096 x 1024 x 4096 bakes its lamps in a window following the camera, so one brush may hold a whole level. Fog volumes fade into the distance fog (Python's do not). Missing: shadows of lamps in the fog, light volumes in it |
| View distance, distance fog | `view_distance.py`, `set_cull_distance`, `bound_view_horizon`, `render_cull` | `fio-app::{view_distance, cull}`, `console_view.rs`, `ui.rs` | done | Cull Dist on the bottom bar (500 to 20000, step 250) and `r_viewdistance` are one setting; Big World's activation radius limits it in Play. Rust-only (owner 2026-12-22): a true distance, nothing is drawn past it at any angle, in the editor and in Play (brush chunks, models and terrain skipped whole, the rest cut per pixel); Python clips at its flat far plane and culls by distance in Play only. GUI screens take the distance fog, which Python leaves out |
| Shaders | `shaders.py` (4.8k) | `fio-app::gfx` and `passes/*` (WGSL) | done | every shader Python draws a frame with has its counterpart in the pass that uses it |
| Models (GLB/OBJ) | `glb_loader.py`, `obj_loader.py` (1.9k) | `fio-format::gltf`, `fio-app::{model_obj, model_glb, models}` | done | OBJ/MTL as `obj_loader.py` (tags, Z-up, origin repair, triangulation, material groups, lookups, `.fiopak`), loaded in the background, uploaded once. GLB as `glb_loader.py` (`GLBLoader`: GLB and `.gltf`, accessors, `fio_scale`, decode budget; `GLB._build_gl_buffers`; the model pass's draw groups, opaque first, own surface and emission per material) in both renderers: `tests/glb_models.rs` against `diff/python/emit_glb_render_fixtures.py` (the 5 shipped GLBs, 135 groups, every corner's position / normal / uv bit-exact, materials exact); one parser for drawing and collision (`fio-physics::model_mesh::glb_mesh`, `collision` fixture). Deviations (owner-approved, none affects the shipped models): embedded and `data:` textures are drawn (Python drew them white), image URIs are percent-decoded and looked for beside the model first, glTF's v turned to OBJ's so textures are upright (Python drew them flipped), strips and fans drawn as their triangles and points / lines not drawn (Python drew every primitive as a triangle list), `.gltf` drawn (Python's renderer refused it), `data:application/gltf-buffer` buffers accepted. Python ignores nodes and so does Rust. An OBJ without its MTL finds its picture by name (`_discover_base_color_texture`); models have material maps in Advanced |
| Materials, textures | `material_maps.py`, `textures.py`, `texture_filtering.py`, `animated_texture.py` | `fio-app::{textures, hd_material, hd_material_gpu}` | done | textures decoded in the background (PNG, JPEG, WebP; loose or `.fiopak`), anisotropy; Advanced's maps (`_n`, `_h`, `_m`, `.mat.json`) found as Python finds them (oracle fixture `materials`, all 806 images), decoded once, uploaded two a frame. Generated maps, maps has them made and cached (`material_gen.rs`), on models and GIFs on brush faces are done. Not ported: Python's cap of 128 map layers a size (memory is bounded by the budget). **Deviation (owner 2026-12-24):** textures and material maps have one memory budget for the machine; over it the largest are drawn a step smaller, none left out (`texture_budget.rs`; DATA_LAYOUT.md, "The textures' memory"). Python has no such limit **Rust only (owner, 2026-12-28): `"scroll": [right, down]` in a texture's `.mat.json`**, pictures a second: it goes by in Play, on solid and see-through surfaces alike (`hd_material::sidecar_scroll`; `scaling_tests`). |
| Sky cycle | `sky_cycle.py` | `fio-sim::sky_cycle`, `hd_sky`, `Scene::sync_look` | done | runtime exact against Python (fio-diff `sky_cycle`); lights, HD look and Classic tint reach the renderers; panoramas drawn and cross-faded by the sky pass. **Rust-only (owner, 2026-12-25: moving shadows):** keyframes that set `hd_sun_azimuth` and `hd_sun_elevation` move the sun and with it Advanced's sun shadows (`fio-sim` test `moving_sun`, `fio-app` test `the_shadows_go_with_the_sun`): a bearing goes the short way round (Python: 350 to 10 by way of 180), a transition the sun goes far in is cut into steps of a tenth of a degree (Python: 512 steps, however far), the sun's map is drawn again for each such step and not while the sun is out (intensity 0), and `radiosity` works out the sun's bounced light again every four degrees. A Light with `follows_sun` ("Follows the sun"; `sun_aim` `[x, y, z]`, "Shines at") stands in for the sun, Classic's too: under a sky cycle it is kept on the sun's side of that point, as far off as it was placed and facing it, moved every fifth of a degree while it is lit. **2026-12-26:** in Play the sun's and such a lamp's maps are drawn again for one picture in 6 at most (`SUN_PICTURES`; a leap of 10 degrees at once), the lamp's next map 2 faces a picture into a slot of its own (`Shadows::hold`, up to 2048 wide), and two views of a world wider than 18,000 have a sun map each (`SunMap::for_view`). Where Advanced's own sun shines, a lamp with `follows_sun` lights nothing in Advanced, has no map and does not count for the exposure (`Gfx::own_sun`); dust motes, which that sun does not light, still take its light Rust only: `hd_sun_classic`, the sun in Classic (0: none, as Python) |
| Sky panel | `hd_sky_panel.py`, `sky_cycle_panel.py` | `fio-app::hd_sky_form`, `forms::sky_cycle_*`, `forms_ui.rs`, `fio-sim::hd_sky` | done | On the primary PlayerStart: Sky image, Sky cycle (summary, Edit's JSON dialog that refuses a value with problems, Clear), and the HD Sky section, folded: Sky kind, exposure, bloom, occlusion, tint, saturation, contrast, vignette, grain, and the panorama's or the procedural sky's own rows, only those the chosen sky uses; then the Clouds section (Rust's: on or off, cover, softness, wind, shadows), under any sky. Values an older map left on another start are read, and moved by the first edit; making another start primary takes the sky and the cycle along. Seen in the app; unit tests in `hd_sky_form.rs` and `forms.rs`. **Deviation:** HD preview (View menu) is for the session and not saved |
| Gizmo, picking overlays | `view_gizmo.py`, `view_picking.py`, `view_debug_draw.py`, `view_io_links.py`, `view_light_volumes.py` (3k) | `fio-editor::{gizmo, component, marks, link}`, `fio-app::view3d_tools` | done | Move / Rotate / Scale gizmo (R cycles, chips, snap, Ctrl frees it, Esc cancels, readout, lock axes, dial), its drag one undo step; vertex, edge and face handles; face pick; the connection lines (F12); light volumes' boxes and sources, dragged; the wires of what `pick` selected in Play; the console's debug drawing (`passes/debug_draw.rs`). Evidence: `fio-editor/tests/manip.rs`, `gizmo`'s tests, the editor fixtures below, xdotool runs. **Deviations:** a drag is worked out from where it began, not from the last mouse move, so it does not drift; one that ends where it began leaves no undo step; locked objects are left out of a group; an unrelated command during a drag ends it as a step of its own; the chips stand below the "3D" label; a right click cancels a component drag. As in Python the gizmo and handles are over everything |
| Kiosk (F1), Play's function keys | `kiosk_surface.py`, `qt_game_view.py` (`keyPressEvent`), `main_window.py` | `kiosk.rs`, `main.rs` (`play_function_key`) | done | F1 gives the game the whole window as fullscreen, borderless or a window of `[Kiosk] res_width` x `res_height` (Settings, Options > Video, both at once); Quit in the pause menu asks first, and so does closing the window; the mouse is taken back. F6: model collision (`PlaySession::toggle_model_collision`), F11: the renderer, F3: the System Monitor, F7: Monster Debug, F9: split screen; E also chooses in the pause menu. F3 and F11 go by `[Shortcuts]` (`play_setting_key`). **Rust-only:** one window throughout, so `native_surface` and `r_nativekiosk` are gone (owner, 2026-12-24); the quit question is a page of the pause menu (Esc or Back: no), not a message box over it; kiosk stays through a level change; `--kiosk` starts in it; F6 sets the built collision aside and puts it back, Python builds it all again |
| "!" and "?" over monsters | `monster_alert.py` | `fio-ai::alert`, `fio-app::sprites`, `scene.rs`, `portal_views.rs` | done | alerted and searching monsters carry their icon in both renderers, in mirrors and portals; Python's glasses are replaced by the player's character (below). **Rust-only (better):** the icons bob on the render clock; portals show the player's own body, with monsters sorted and faced for the portal's eye |
| Monster Debug (F7, `monsterdebug`), Bot Debug (`botdebug`) | `editor/monster_debug.py`, `editor/bot_debug.py` | `fio-ai::debug`, `ai_debug.rs`, `ai_debug_ui.rs` | done | state, target, senses, path and timers of a monster, with its sight lines in the 3D view; open beside the 3D view. **Rust-only:** read four times a second while the simulation is home, so nothing is charged when closed; sight lines are worked out after the tick; the noise line is orange; the shout line does not name who shouted; Bot Debug is one page with more rows; both are in the Debug menu. Deathmatch bots do not exist in Rust Fio |
| System Monitor (F3) | `engine/sysmon.py` | `sysmon.rs`, `sysmon_ui.rs` | done | graph, readouts and counts, all measured in one presented frame, five times a second; what each says: ARCHITECTURE.md, "The figures Fio shows" (owner, 2026-12-24: the source of truth). The FPS and frame time are the frames that the window presented in the last second, no longer smoothed as Python's; the graph has one place for each of the last sixty and a fixed scale. What is not known is a dash. **Differs:** compact (owner, 2026-12-23): 180 wide and as high as its lines, not 360 by 248; names and figures in two columns; Passes, not Draws; Tris is one number, all that was drawn; "GPU mem", not VRAM: as far as somebody tells, and the line and its tooltip say who (Fio's own count, Metal's, or Fio's textures alone); Things are without the lights, which have a line of their own (in view / all), and so have the shadows in view (owner, 2026-12-24); no FPS while the 3D view's counter shows it; each line has a tooltip in the editor; the panel stays inside the view; F3 in Play leaves the mouse with the game; its key and `always_show_sysmon` are in Settings |
| Splash, crash log, console banner | `main.py`, `crash_log.py`, `debug_console.py` | `splash.rs`, `crash_log.rs`, `console_ui.rs` | done | picture, bar and stage while the map is read and the renderer starts (not for scripted runs); a panic goes to `fio_crash.log`, a fatal signal to `fio_fault.log`. **Differs:** stages are Rust Fio's own and name what is being loaded; the splash goes with the first frame, not after a fixed five seconds; no fault log on Windows (panics are logged there) |
| Split screen and Player 2 (F9, `ss`, gamepad) | `logic_player.py`, `threaded_game_state.py`, `qt_game_view.py`, `view_hud.py`, `sdl_runtime.py` | `fio-sim::{players, input}`, `fio-ai`, `fio-logic::triggers`, `split_screen.rs`, `gamepad.rs`, `gfx.rs` (`ViewJob::Second`) | done | **Rust-only (owner, 2026-12-22): there is no Player 2.** `PlaySession::players` is a list of up to 8 equal players in a fixed order; split screen adds the second. What a player does comes as a `PlayerInput` (axes, look and named actions), never as keys. With one player every parity fixture passes unchanged. With several, unlike Python: each has their own health, armour, weapons, ammunition, keys, hands, view mode, HUD, god / buddha / notarget; a pickup is whoever's touches it (two at once: the first in the list); doors, screens, receptacles and use triggers go by the keys, aim and use key of who uses them; outputs and delayed inputs act on the player who set them off, else on the first; a monster goes for the nearest player it can see (else the nearest), and leaves that one for another only when that is a fifth nearer, looking about every 8th AI tick, or at once when they die; shots, explosions and hazards hurt whoever they reach, players' shots each other only with `PlaySession::gunfire.friendly_fire` (off); Big World is there round every player; everybody is carried by movers and goes through portals; a sound is heard by the nearest player's ear; a save holds a `players` list when there are several, beside Python's `player` and `player2`; the death screen is one's own half, and play is over when all are dead. Every player shoves the bodies they run into, and can be shoved and crushed by them (Python's Player 2 is only stopped by them). Player 2 faces as the first does (Python: backwards); the pad's crouch works; stick right walks right, stick up looks up; the turn speed is in degrees a second, and unset or 30 and below counts as 150; a pad plugged in later is found. Movement still matches Python tick by tick until a body is shoved (`diff/python/emit_player2_fixtures.py`, `fio-diff --test player2`); the rest: `fio-sim/tests/players.rs` (two and three players, also on 1 and 4 cores). The second player's keys are fixed (listed in Help, Keys), the pad's buttons too. Alt fire and reload are named actions nothing uses yet. **As Python:** exposure comes from the first player's view, and `cam` is theirs. The gamepad reading is unit-tested only (no pad on the build machine) |
| HUD and messages | `view_hud.py`, `view_messages.py`, `overhead_sprite.py` (2k) | `fio-app::{hud, hud_text, view_messages, key_hud}`, `fio-sim::hud` | done | **owner priority (2026-12-16)**. Done (egui painter overlay, both renderers): health / armour / ammo / weapon readouts in the four `[Display]` HUD styles with Python's bundled fonts and Qt's 96-dpi metrics (from the fonts' hhea tables), opacity and fade, `_hud_stat_lines`, `_hud_corner_layout`, the weapon-switch flash, item icons and keys, damage direction marks, death screen (the world keeps ticking under it: owner deviation, see STATUS), level-complete screen (E / Enter / click continue, Esc cancel), screen timer, FPS counter (every mode), `view_messages` toasts and `message`/`message2`/`message3`, `hudstyle`/`hudtext`/`hudopacity`/`hudfade`/`fps` console commands, key prompts with Python's bold font and margins; HUD state published from the sim only on change (`fio_sim::hud::Hud`). Layout maths unit-tested against Python-computed values. Deviations: muzzle flash and damage marks follow counters (shots, hit numbers) so no frame misses them across hand-offs; a mark is dated by the frame that first sees it. Split screen (F9), `pick`'s clone and wires, a level change's destination and generated levels are done. Not there: F3's editor sprites in Play and its label (F3 is the System Monitor alone here). The render menu is dead code in Python (never shown) |
| Weapons (player side) | `logic_combat.py`, `items.py`, `projectile_table.py`, `pickup_look.py`, `core/pickup_pass.py`, `qt_game_view.py` (slot keys) | `fio-sim::{combat, items, pickups}`, `fio-app::{hud, sprites}`, `passes/sprites.rs` | done | **owner priority (2026-12-16)**. Simulation exact (armed fixtures). Done: slot keys 1-5 (Python has no wheel switching in Play), first-person weapon with switch / lower offsets and muzzle flash, crosshair, weapon pickups' look (`[Appearance]` Neon / Flat, spin from the Rotate clock, edge, lit by world with lines of sight to shadow-casting lights) in the sprite pass for both renderers (one program, so the back-to-front order needs no split), rockets (additive) and monster projectiles (blended, per-monster sprites), the armed projectile's light in the renderer's light list (not a session Light thing; also an Advanced lamp), bullet marks. Deviation: projectiles and marks are drawn in the sprite stage (in Advanced, in scene light before the tonemap) rather than after the finished frame. Models stop shots (Combat row). No pixel capture against Python yet |

## Editor

| Area | Python | Rust | State | Evidence / gaps |
|---|---|---|---|---|
| Editor model (selection, undo, draw, drag, nudge, clone, place) | `editor_state.py`, `selection.py`, `placement.py`, `main_window.py` (parts) | `fio-editor` | done | 20 diff scenarios (`diff/python/emit_editor_fixtures.py`, among them `resize_brush`, `component_edit`, `delete_corner`, `clip_and_split`, `conversions`, `place_pair_and_physics`, `link_entities`); brush groups (mates move together) and the Shift+R free-rotate tool done; resize handles, group resize and rotate, Component Mode (Q; vertex, edge, face; insert, marquee, delete), clip and split, conversions to and from Light Volume, Gravity Volume and Prop Physics, Select Inside. **Deviations:** a lone brush resized to its least size keeps its opposite side; a group resize in the Front and Side views moves the side that is held (Python moves the other); cancelling a clone brings the old selection back; carrying a clone, a run of the wheel over a Light, and placing a Portal Pair are one undo step each |
| Main window, menus, shortcuts | `main_window.py` (8.2k), `ui.py`, `shortcuts*.py` | `fio-app::ui`, `menus.rs` | done | every Python menu and item in order with its shortcut (`menus.rs` table); every item works. File (New, Open, Recent, Save, Save As, Settings, Exit with the unsaved prompt), Edit (Undo, Redo, Copy, Paste, Hide Selected, Unhide All — diff fixture `hide_unhide`), View (docks, Save/Restore/Reset Layout), Filter (all 18 groups + Tool brushes + Nodraw + Show All), Select (Touching / Inside / Partial Tall / Complete Tall, Ctrl+T / Ctrl+I / Ctrl+Shift+T / Ctrl+Shift+I — diff fixture `area_select`; with only curves selected they thicken / invert them), Curves (all of it), Debug (PLAY, Sysmon, Project Overview, Validate All Connections, Debug Tables, Profiler), Plugins (all but LAN Multiplayer), Help (Keys, About). The new windows and tools are described under "Editor windows" below. Tool strip as Python's, movable by its grip to the top, bottom, right or floating (kept in `[Layout] toolbar`), and by the grip's right-click menu (Top / Right, owner request) (icons from `editor.fiopak`, sizes from `big_toolbar_buttons`, Play green / Stop red): Select, Brush, Room, Hollow, Clone, Subtract, Cutscenes, Terrain, the vertex, edge, face and clip tools, Visgroups, Grid and Play work; status bar as Python's: Grid Size, Cull Dist, Display and Cam work (Renderer is a submenu at the top of View here, owner 2026-12-22) |
| Editor windows: Colours, Custom Items, HD Readiness Report, Project Overview, Validate All Connections, autosave; Subtract, Hollow, Room | `main_window.py`, `item_editor.py`, `hd_readiness.py` | `map_reports.rs`, `colours.rs`, `custom_items.rs`, `items_ui.rs`, `windows_ui.rs`, `autosave.rs`, `autosave_ui.rs`, `csg_ui.rs`, `fio-editor::csg` | done | Overview, Validate and Readiness equal Python's on every shipped map (`tests/editor_windows.rs`); Hollow, Room, Subtract and terrain cuts against `tests/diff/fixtures/csg`. Autosave: `[Editor] autosave_enabled` / `autosave_interval`, Python's `maps/<name>-<hash>_autosave.json`, written on a worker; `App::keep_unsaved_work()` writes it at once and says where. All seen in the app under Xvfb. **Deviations:** Readiness says "No maps (drawn flat)", counts a packed texture as present and lists terrain layers; in Validate the first of two objects with one name wins, and a click selects the object with the problem; the reports follow the map while open; the Windows colour also colours the pause menu and SysMon; the grid's default colours are Rust's slate; the autosave interval runs from the first unsaved change and an unchanged map is not written again; Plugins has only About (Big World, Deathmatch and Tidy are built in, there is nothing to enable); a refused item is explained in the Custom Items window; Subtract cuts plain boxes and leaves angled, behaviour and shader brushes as they were with a message (Python flattens them), and cuts every unlocked terrain under the brush (Python: the edited one); Hollow and Room refuse angled brushes; Room cuts only its own brush; Grid Size is a list of powers of two, 2048 at first; Show whole world is View > Camera > Editor > Streaming, On when a Big World map is opened |
| Debug Tables | `tools/debug_tables.py` (1.6k) | `fio-sim::debug_tables`, `fio-app::debug_tables_ui`, `fio-diff::tables`, `fio-format::npy` | done | Python's tabs (PIPELINE with Rust's GPU pools and work counters, RENDERTABLE, ENTITYTABLE, MONSTERTABLE, TERRAINTABLE, SOMA, GRAVITY, PORTALS, KEY MICROSCOPE, MEMORY, SELECTION), FOLLOW SELECTION (chain identical to Python's on gravity_test thing 7) and Export as `fio-debug-tables-v1` (same member names, column names, dtypes, trailing shapes; `.npy` byte-identical headers) plus `row_ids.json`; headless on both sides (`diff/python/export_debug_tables.py`, `fio-app --debug-tables-export [--play-ticks N]`, `fio-diff export-tables`), compared by `fio-diff tables` (rows by id, float tolerances). Ratchet `tests/debug_tables.rs` on 4 committed Python exports. Results and the column mapping: `tests/diff/DEBUG_TABLES.md` (conference_room, Portal_Test, MonsterTest same in Edit and after 120/600 ticks; physics_test, gravity_test, Office_1970s findings listed there). Present in Rust: RenderTable warm columns (5 of 32), EntityTable `trace_play` columns (11 of 82), MonsterTable (24 of 37, no `g_*`), SomaRows (45 of 45), GravityVolumes (12/12), PortalSight (7/7). TerrainTable (16 of 19 columns, in the window; a headless export has no view; Rust-only `terrain` column, as every terrain is listed). The other columns of those two tables (materials and classification of brushes; lights, portals, effects and pickups) are not shown because Rust has no such columns: the app reads them from the records into its GPU pools. An instrument that made them up would show what the engine does not hold. Deviations: Render/Entity tables exported at live count (no spare capacity); no `visible_brush_slots` or key microscope (Rust culls by GPU chunk and draws per texture, no per-brush CPU frustum pass) |
| View filters (Filter menu) | `engine/view_filters.py` | `fio-app::filters`, scene | done | plus the native editor's own **Tool brushes** (owner request: would-be world brushes with clip, trigger or GUI on any face, or nodraw on every face; Python counts them as world, and the oracle test maps them so) and **Nodraw** (owner request: a face filter in the renderer: nodraw faces tagged per vertex and dropped by a uniform, as Python's `RUN_NODRAW` in Play; a nodraw-only brush is hidden everywhere); groups: oracle fixture over every object of all 37 maps; scene + picking tests; the Terrain group hides the drawn terrain; visgroups and cordon: see below |
| Docks | `ui.py`, `dock_floating.py`, `hierarchy_dock.py` | `fio-app::docks`, `dock_ui.rs` | done | 8 tests (model, ini round trip); xdotool: float, Shift-dock, re-dock, close/P, fold, Hammer, persistence |
| Settings window | `SettingsWindow.py` | `settings_ui.rs`, `prefs.rs` | done | screenshots vs Python, ini round trip; what each setting does: "The property page and the settings"; every one has its effect. **Deviation (owner 2026-12-24):** Python takes every ARM but a few, and no x86, for low power; Rust goes by the models of processor and graphics (`machine.rs`), and low power no longer switches shadows off. **Rust-only (owner, 2026-12-24):** Advanced (`settings_advanced.rs`) begins with the renderer in a dark banner, its name in the accent; under Python's rows come Quality (drop-downs: the textures' memory with what the open map uses, render scale, shadows, water, ...), Features (checkboxes) and Reset All. What the renderer in the banner does not have is not shown. GRAPHICS.md lists them all. Low-power Mode shows what the machine is until it is clicked, and leaves the renderer alone **Rust only (owner, 2026-12-28):** the Advanced tab is sliders for every graphics setting, with Detect and Reset in place of Auto-Detect's questions. |
| 2D views | `view_2d.py` (6.8k) | `fio-app` + `fio-editor` | done | draw, select, drag, marquee, zoom/pan; `[Display] locked_not_selectable_2d` honoured by click, marquee and area selections (diff fixture `locked_2d`); right-click menu as Python's empty-space menu (Things with Prop Physics, Logic Entities / Nodes / Portal submenus with Portal Pair; the menu over a selected brush or Thing: Convert To > Prop Physics / Prop on Props (`fio-editor::convert`, `set_prop_physics` + `convert_prop`: `PROP_PHYSICS_DEFAULTS`, the model's material, the standard mass scaled with volume, `topples_by_default`; `fio-entities` fixture `tests/diff/fixtures/mass`) and Prop Physics / Convert back to brush on a brush (`set_brush_physics`), each one undo step; Light Volume, Terrain, Gravity Volume and Select Inside); brush descriptions (TRIGGER / MOVER / DOOR / PHYSICS / GRAVITY / CLIP / NODRAW / COLLISION) inside brushes, turned and fitted, with the mover/door motion arrow; mover door half blue half orange; dashed trigger, fog and gravity pens (`type_labels`, ported `test_view2d_type_labels.py`); the ways a gravity volume pulls and a dolly walk runs; the entities' icons, wireframes, portals, light volumes, names, radii and links (`view_marks`, `view_links`, `marks_gfx`); terrains' outlines and handles; the camera; resize, group, component and light volume handles, clip line, marquee, the flash of pasted brushes; Ctrl+K; the wheel zooms, Shift / Ctrl + wheel sets a selected Light's radius / intensity. Exact hit tests (`fio-editor::marks`): a model by its projected corners, an icon by its picture's rectangle, a portal by its centre or aperture, a path node by its square, a light volume by its outline or source (fixture `locked_2d`). **Deviations:** the camera's cone follows the way it looks (Python's is wrong in Front and Side); what lies over the picture is kept until the scene or the view changes; Esc closes an open menu before anything else; "Pickup" at the top of the menu places pickups that are ready to use, and under it a game that the map is played in has a menu of its own, which its package describes (`fio-editor::ready`; `place` in its `own_maps.txt`; Rust only); a right click over a Thing that is not selected offers new entities, as over nothing (Python's menu there is that Thing's own); a run of the wheel over a Light can be undone. The plugins' submenus: "The shipped plugins" |
| 3D view in the editor | `qt_game_view.py` (4.1k) | `fio-app` | done | textured, pick; mouse look as Python's (`set_editor_freelook`, `LogicEditor`): Z latches it, a right drag holds it, Esc or Z ends it, 0.15 deg/px, WASD along the ground, Space/C up/down, 300 u/s, Shift x2.5, `invert_mouse`, drive keys are not shortcuts meanwhile (xdotool check). The wheel changes the field of view, as Python's; `click_select_3d` honoured; the gizmo and handles above |
| Play input and pause menu | `qt_game_view.py`, `view_pause.py`, `pause_menu.py`, `pause_menu_window.py` | `fio-app::pause_menu`, `play_ui.rs` | done | Play takes the mouse at once (raw motion, else cursor re-centring), `invert_mouse`; Esc opens the pause menu (world paused, mouse freed, blurred backdrop /16 fading 1 s) with Python's pages, keys, mouse (hover, click, slider drag), window chrome (drag, collapse, [X] resumes) and metrics; Esc goes back / closes; a dead player's Esc leaves Play; Options sliders write `[Audio]`, Video writes `[Kiosk] window_mode`. 3 tests + xdotool check. The left click (`mousePressEvent`'s Play branch) is judged in `fio-sim` by `PlaySession::click` against the session as its latest tick left it (Python's published frame): dead, nothing; it goes in while a GUI screen is focused (or zoomed) or the weapon in hand is `shot_ready`, otherwise it is dropped (no click waits behind a cooldown, a switch or a lowered weapon); the tick then gives it to the screen, the held body, the weapon. Deviation (owner, 2026-12-21): the throw is slower and falls with the mass (`pickups::throw_speed`: `450 * sqrt(8 kg / mass)`, at most 700; Python: 750 for everything up to 20 kg); `soma_play_throw` is emitted with Python's throw at Rust's speed. Deviation (Rust better, owner rule 2026-12-21): it also goes in while a body is held, and the tick throws it: Python's view queues nothing then (unarmed no weapon; armed the held body lowers it, so never `shot_ready`), leaving `prop_runtime.throw()` -- "Attack throws", its tick, HUD and tests -- unreachable by a click. The throw itself is exact on `soma_play`'s `soma_play_throw` (taken by use, carried, thrown, a heavier one put down; what is held compared each tick); the gate by unit tests (`pickups::tests::an_unarmed_click_goes_in_only_to_throw_a_held_body`, `an_armed_click_goes_in_when_shot_ready_or_to_throw`, `gui_runtime::play_tests::an_unarmed_click_on_a_focused_screen_presses_it`). Save Game / Load Game: three slots, labelled with the time saved, and before them one of its own while Multiplayer is played (Rust only); a load closes the menu. E answers Yes as Enter does, here and on the level-complete screen. Missing: plugin items |
| Property editor | `property_editor.py` (8.9k), `entity_inspector.py`, `component_edit.py` | `fio-app::props`, `forms`, `props_ui.rs`, `forms_ui.rs` | done | Name, ID (UUID) button, Targeted by; brush tabs by Python's rules, General (shader, lock, six behaviours via `brush_kinds`), Trigger, Mover, Door, Physics, Gravity, Glass, Glow, Water, Fog and Appearance with Python's controls and side effects, undoable; thing rows in Python's order and widget choice, skip rules, shared edits across a selection; I/O tab (connection editor, `io_ui.rs`). Monster, Path Node, Cinematic Camera, Shake and Spawner groups; Light colour, Attach to Mover, Follow Path, colour from texture and cookie image (Light Volume texture colour, Decal attach); Portal attach, target with linked-group active sync (one undo step) and shimmer. Decal text, font, size, offsets, tint and emissive rows. PlayerStart Primary (one step, sky and HD sky move with it), Starting Weapon, Sky image, Sky cycle row and JSON dialog. Spawner Fire and Monster Spawn Settings. LogicState key-value table. Prop General (Representation, Presets, Variant, Scale, Rotation, Tint, Sprite), Collision and Animation (Rotate) tabs. prop_physics Interaction, Collection, Explosive and Physics. Collision tab and prop_physics rows: Show (`[Display] show_model_collision`), status line, Edit / Select Pieces, Save, Discard with Python's tips and states; collision editing (`fio-editor::collision_edit`: start, save, discard as single undo steps, pieces are `collision_of` brushes; fixture `collision_edit`: brushes to 1e-9, saved file byte-exact on `drum_turned`, up to signed zeros on `catwalk_tilted`); the selected Prop's collision drawn in 2D and 3D (green Simplified outlines, yellow AABB, cyan Mesh) and the console's `showcollision` overlay; a clip / nodraw brush's section (`_add_solid_tool_section`: its line, a clip brush's Blocks filter, and on a collision piece whose it is with Save / Discard / Select Model). A physics brush's Physics tab also has a prop_physics's Carryable box and its Advanced carry settings (Rust-only, owner 2026-12-21: `forms::BRUSH_CARRY`). Effect panel, preview buttons, Leaves flames behind, HD Sky, Destination Spawn, Speaker sound; Customise Sprites (2D View Sprite is kept but not drawn, as in Python), a key door's key ("Linked to", Select Key Prop), a water's High quality probe, Light volume, LogicGate and light rows with Python's controls: "The property page and the settings". The plugins' entities have their rows too: "The shipped plugins" |
| Scene hierarchy | `scene_hierarchy.py` (1.9k) | `hierarchy` (names, order, search: fixture against Python), `hierarchy_tree`, `hierarchy_tree_ui`, `hierarchy_menu`, `hierarchy_ui` | done | a compact tree of sections, types and groups; search, sort, hidden / lock marks; the right-click menu, with Focus on (`focus_on_bounds`) and Inspect (`fio-app::inspect`: a live list of the entity's properties; Python asks its plugins for more, there are none here). Rust-only (owner approved): the tree itself, a tag (colour and symbol) set on several rows at once, tags drawn over brushes and entities in the 2D views, an entity's tag stored as `tag_colour` (Python would read `color` on a light as its light); the section NavMesh, with the map's navigation meshes (a double click opens one in the Navigation tab) |
| Asset browser | `asset_browser.py`, `asset_thumbnails.py`, `model_thumbnails.py`, `asset_dialog.py`, `audio_list.py` (4.4k) | `asset_browser.rs` (listing, layout, actions), `asset_index.rs` (loose + `.fiopak`), `asset_thumbs.rs` (decode, model rasteriser, disk cache), `asset_loader.rs` (background), `asset_browser_ui.rs` (dock), `fio-editor::pick` (face pick) | done | **owner priority (2026-12-16)**. Done: bottom dock under the 3D view (View > Asset Browser, Thumbnail Size); Textures / Models / Maps / Audio tabs; folder tree (collapsed, home, `.fiopak` packs); tile packing, spans, labels, model borders, wet-decal marks, animated GIF badge and preview; thumbnails decoded off the UI thread, only visible tiles, LRU of uploads; model thumbnails by a port of `model_thumbnails.py`'s rasteriser (OBJ and GLB with embedded, `data:` and companion textures; sidecar PNG, wireframe fallback, `GLB`/`OBJ` label); FACE mode (F, Esc, orange outline), middle-click face pick, apply texture (undoable), FIT, brush Tint, DECAL folder; Models `+` adds a Prop as `add_model_to_scene` (defaults, small-OBJ scale, name, placement ahead); Maps tab opens a map (unsaved check), Maps/Packages link; Audio tab with lengths, Sounds/Music link, play preview through `GameAudio`'s `AudioView` preview, Give to Speaker. Evidence: `tests/asset_browser.rs` against fixtures from `diff/python/emit_asset_browser_fixtures.py` (32 tile packings, every tab's listing with sizes, spans, info and thumbnail sizes, audio lengths, maps/packages; 22 model thumbnails: 19 pixel-identical, 3 differ on under 0.5% edge pixels where faces tie in depth; the 5 shipped GLBs' thumbnails pixel-identical in `tests/glb_models.rs`); screenshots vs Python (`diff/python/capture_asset_browser.py`); xdotool: pick face + click texture applies, Ctrl+Z undoes, `+` adds `ball`. Deviations: (owner-requested look) the toolbar is a narrow one-column strip on the left edge (scrolls with the wheel when the dock is short), drawn like the Properties dock's side tabs; the folder-panel hamburger sits in the tab row left of Textures on every tab (off on Maps); the Surface Inspector's magnifier is the strip's first button; FACE (a wire cube, front face Fio orange) and FIT (a ring with four outward arrowheads) are square icons like the rest, names in tooltips; Give to Speaker is the Speaker sprite with an orange arrow pointing at it; the Audio and Maps tabs' "Showing:" links are strip toggles. Rust-only addition: the Audio tab's `+` adds a Speaker with the selected sound 64 units ahead of the 3D view's eye where it looks, stopped short of brushes and nudged out of any (`fio_editor::placement::placement_along_view`, unit-tested), selected, one undo step; its plus is green when pointed at, grey otherwise. model thumbnails rendered in parallel and wireframes off the UI thread; own cache file names; the listing refreshes when the window regains focus (no file watcher); double-click on a model adds it (Python's tooltip says so, its code does nothing); drag and drop of a texture onto a 3D face or a model into a view; image thumbnails scaled bicubic (Qt smooth scaling differs slightly). Gaps: JPEG draft scaling of model textures, face drag, packages play (out of scope); the Browse dialogs are `asset_pick.rs` (row Property editor) |
| Debug console, console commands | `debug_console.py`, `console_commands.py`, `missing_files.py`, `sound_debug.py`, `view_debug_draw.py`, `PresentationStats` (5.8k) | `fio-app::{console, console_text, missing, key_bindings, debug_draw, present_stats, view_distance}`, `console_cmds.rs`, `console_io.rs`, `console_view.rs`, `console_tools.rs`, `console_ui.rs`, `passes/debug_draw.rs` | done | Properties / Console tabs (vertical, by decision), category filter, Clear, history, the key below Esc, Play overlay, map logic's queued commands (user-only refused) and log lines. Toasts: cards in `TOAST_STYLES`' colours under All / Toasts / their category, ×N within `TOAST_REPEAT_SECONDS`, the fade and its rise under the pointer, close button, an error's copy button. Wired entities' names and web addresses are links (a click filters by the entity, again undoes it). The filter column (Movers, Triggers, Doors, Monsters, Pathfinding, Cutscenes, Plugins) and Filter Empty; `[Category]` prefixes, category and I/O cards, group boxes. **All 141 of Python's 141 command names** (and 5 of Rust Fio's own); the 2026-12-21 ones: `missing`, `bind`, `pos`, `r_presentation`, `r_vsync`/`vsync`, `r_waterquality`/`waterquality`, `reflections`, `sg`, `hitboxes`, `debugsounds`, and `pick`'s words kill, unkill, open, close, fire, freeze, unfreeze. **Rust-only:** the toolbar wraps to a second row where Python's scrolls; the filter column has a fixed width; the log draws only what is in sight; markup in a message shows as typed (no Rust message has any); the start-up banner names the GPU and its driver and has no handler count; Play's overlay shows its last 8 messages as the same cards, without buttons; `r_vsync` and the Settings box act at once (Python's only save), and the box is ticked when nothing is saved, as `r_vsync` reads it; `r_presentation` has one path, `window` (Python: `widget`, `native`); `reflections` also covers Advanced's surfaces; the scan for missing files (`missing_scan.py`: at start-up, a map change and Play start; fixture `missing_scan`) runs on a thread, and looks for a plugin's sprite in the plugin's own folder too (Python calls it missing); what the console changes of the map in Play (`spawn`, `pick clone`, `delete`, `connect`, `disconnect`, `portal_create`, `portal_delete`: `fio-sim::map_edits`) goes back at Stop with "Restore the world when leaving Play" on, UUIDs, wires and order as they were, and with it off stays as undoable steps (Python: always as the latter); `bind` refuses `Num+` keys, saves names in lower case as configparser does and reads them back as Qt spells them; the "Soma: Object X has no mass (defaulting to 20KG)" toast. Python's font controls are left out (owner). Tests: `console_tests.rs`, `console_ui_tests.rs` (the drawn panel, clicked), the modules' own, `pickups::a_frozen_body_stays_and_cannot_be_carried` |
| I/O editor | `io_editor_widget.py` | `io_ui.rs`, `fio-editor::io_edit` | done | table, dialog, UUID targets, undo, GUI elements' outputs and the GUI inputs; Debug > Validate All Connections (Python's report word for word on every shipped map). See "The I/O system, proved against Python" |
| Logic graph, logic wizard | `logic_graph_widget.py`, `logic_wizard.py` | `fio-app::{logic_graph, logic_wizard}`, `logic_graph_ui.rs`, `logic_wizard_ui.rs` | done | Fixtures from the real Python classes: `logic_graph` (15 steps of a session: nodes, places, pins, wires, words, saved connections) and `logic_wizard` (all 26 scenarios: every entity and connection key for key). A GUI screen's own inputs, and its buttons' and rows' outputs, are pins (and are in the Properties I/O tab, which lacked them). Office_1970s: the same 98 connections without a wire; built in 0.27 s (debug) against 60 s. Graph deviations: it follows any change to the map while it has no edits of its own (Python: undo, redo and load), and is hidden during Play; a dragged node's place is kept at once, without Apply; an Apply that changes nothing makes no undo step; the edit dialog leaves a delay finer than its box alone if untouched; Discard discards (Python's hidden window kept the edits); another map drops unapplied edits; Select in editor works (Python never connected it); fitting zooms in at most 2x; no scroll bars or button icons. A Prop's stored GUI layouts all count as its screens, without looking whether its model still has each. Wizard deviations: what it makes is one undo step and Cancel leaves nothing (Python added at once, outside undo); its connections reach the map with the graph closed (Python wrote them to objects it had replaced); a role holds the entity chosen, not the first of its name; no scenario icons (Fio UI has none of them) |
| Terrain editor | `terrain_editor.py`, `terrain_brush_*.py`, `terrain_selection.py` (3k) | `fio-app::{terrain_edit_ui, terrain_brush}`, `fio-sim::terrain::{edit, sculpt, stamps}`, `fio-editor::level_delta` | done | everything in its seven tabs, lock, several terrains, brush bar (raise, lower, smooth, flatten, texture stamps), choosing, moving and nudging stamps, stamp import/export, rows and menu in the hierarchy, Convert To > Terrain, Add Terrain Beside; in the 2D views its outline, Shift+click, edge handles (whole chunks) and height handles. Saved records, dabs and baked stamps equal Python's bit for bit (`fio-diff` `terrain_edit`). **Deviations:** the window looks and behaves as Visibility (owner's decision), its tabs down the left edge as the Properties and Console tabs (owner's decision), four of them (Shape, Look, Grass, Place) with sections that fold, and a setting shown only while it does something (owner, 2026-12-23); Vertices per Chunk is gone, which changed nothing (a map keeps its `base_resolution`), and Close, as the title bar has one; Regenerate is Redraw, W/F Wireframe, Flat Plain grey, in its menu; a held drag sculpts, as a ridge no higher than a click (Python sculpts on the press only); a paint drag lays stamps a radius apart; sculpting and every panel edit can be undone, one gesture one step; chosen stamps are ringed, not tinted; file paths are typed in a dialog; rebuilding is in the background, without a progress dialog; heightmap strength and blend show once an image is loaded (they are only saved with one); a resize in the 2D views is worked out from its start, so ground dragged over and back keeps its sculpt (Python crops it away), an edge stops exactly at a neighbour's, Esc cancels it. Wireframe draws one terrain as lines (never saved); Subtract cuts the terrain under a brush (`csg_ui.rs`). Rust-only: the Vertex, Edge and Face tools move the sculpt up and down (`terrain_parts.rs`, `fio-sim::terrain::parts`); Export… writes the ground as a 16-bit greyscale heightmap (`terrain::export`), and a 16-bit image keeps its shades when loaded (Python reads 8 bits) |
| Cutscene wizard | `cutscene_wizard.py` (2k) | `fio-app::cutscene_wizard`, `cutscene_wizard_ui.rs`, `fio-editor::temporary` | done | A session played through both editors gives the same lists, messages, preview poses, cutscene file (to the letter) and LogicCamera: `tests/diff/fixtures/cutscene_wizard`. **Rust-only:** a smaller window that stays beside the 3D view; files are chosen from a filtered list; the made actors leave no trace in the undo history when the wizard closes, and Apply is one undo step; they stay after Apply until it closes (Python takes them out at Apply); an edit, a menu command or closing ends the preview and puts everything back; an I/O event edited to name another entity gets that one's `target_id` (Python keeps the old one, which Play goes by); a new actor's and a camera key's position is rounded to 0.001; the lists are always up to date (Python's summary waits after a camera capture, its exact list after an actor is removed). The trigger settings are saved, and neither engine starts a cutscene by them: the window says so |
| LogicCamera as a view: at the start, for spectators, at the end; its aim and its eye | none | `fio-sim::views`, `fio-app::camera_aim` | done | Rust-only. A map that ticks nothing plays as before |
| GUI editor | `gui_editor.py` (1.9k) | `fio-sim::gui_edit`, `fio-editor::gui_edit`, `fio-app::{gui_canvas, gui_editor_ui, gui_editor_canvas, gui_editor_form}` | done | canvas (add, select, move, resize, snap, order, duplicate, delete, nudge), properties, pages, styles, bindings and conditions, actions (the I/O dialog), `.fiogui` files, Apply (fit the brush), live Preview; opened from Tools > GUI Editor and Edit GUI... on a brush's GUI face or a Prop. The canvas is drawn by Play's baker. Every edit leaves Python's layout, byte for byte (`diff/python/emit_gui_editor_fixtures.py`, `fio-diff --test gui_editor`: 237 steps, 485 calls). Deviations: Preview works on a copy (presses never alter the design); a drag that changes nothing leaves no undo step; an Align menu; Zoom beside Python's Use settings; Load GUI lists `assets/gui` with a picture, and Load and Save As take a typed path (no system file dialog); Tools > GUI Editor also takes the selection's first screen; Edit GUI... is on the property page (Python's is in the Surface Inspector); Ctrl+Z, Y and S work in it, on the level; it hides during Play and closes with the map; words for icons on the toolbar; only the seven shipped fonts are offered, not others put in `assets/fonts` |
| Curves (Quake 3 patches): drawing, tools, panel, Bend | `engine/patch_geometry.py`, `patch_tools.py`, `patch_seams.py`, `patch_corner.py`, `editor/curve_commands.py`, `curves_panel.py`, the curve parts of `view_2d.py`, `qt_game_view.py`, `component_edit.py` | `fio-geometry::{patch, patch_mesh, patch_tools, patch_seams, patch_corner}`, `fio-editor::{curves, curve_bend}`, `Command::Curve`, `fio-app::curve_mesh`, `curves_ui.rs` | done | "Curves in detail". Fixtures from Python: `curves/tools.json` (shapes, tools, tessellation, seams, corner), `curves/commands.json` (227 sequences, 1495 steps of the commands, points and Bend, each undone to the start). Vertex Mode (Select > Vertex Mode, 3, Shift+V, the panel's button) takes the points, every way out of it lets go of them |
| Face texture / surface inspector, decals | `face_texture.py`, `surface_inspector.py`, `decal_tool.py`, `decal_handles.py`, `engine/decal_table.py`, `decal_textures.py`, `decal_text.py` | `fio-editor::{face_texture, decal_edit}`, `Command::{Burst, Autocaulk}`, `surface_inspector_ui.rs`, `decal_tool_ui.rs`, `fio-app::placed_decals`, `passes/placed_decals.rs` | done | Surface Inspector (T, Shift+S, Select and View menus, the Asset Browser's magnifier): one face or the whole brush, shift, scale, rotate with their steps, Fit W x H, Natural, Axial, Match Grid, Flip H / V, Apply, GUI (opens the GUI Editor on a tools/gui face, dimmed on any other), Pick (Face Mode); it shows the World's own record every frame. Keys: Shift+5 fits, Page Up / Down and Shift+arrows turn, arrows nudge. The selected face is orange in the 3D view, the hovered one faint white. Tools > Autocaulk (Fio's own since 2026-12-27: `fio_editor::autocaulk`, `autocaulk_ui.rs`; see the deviation). Decal tool (Tools menu, DECAL button): click places the selected image turned to the surface, Shift-click selects, drag moves across surfaces, arrows nudge, panel for width, height, aspect, depth, rotation, opacity; edge handles in the 2D views, snapped to the grid. A run of edits, a drag or a resize is one undo step. Placed decals are drawn in Classic and Advanced: images, tint, words, emissive (with their light), wet patches with screen-space reflections (`decalfade`). Evidence: `fio-editor/tests/face_texture.rs` against `diff/python/emit_face_texture_fixtures.py`; `surface_tests.rs`; xdotool runs. The decal pictures were looked at, not compared with captures of Python. **Deviations:** Autocaulk parts the exact space between all brushes into inside and void, shows that shape before anything is changed, hides every face that does not touch it, checks that with rays, gives nodraw faces of the inside a texture back and can add collision clip brushes (Python: box brushes, one place before each face's middle); its test is `fio-editor/tests/autocaulk.rs`, Python's recording is only its input now; the Decal tool's selection is the editor's own (Python keeps two); the surface under the cursor is found by a ray against brushes, terrain and models (Python reads the depth buffer); only the images a map's decals name are loaded; a wet patch's reflection is blurred by a ring of samples (Python: the frame's mips). **Rust-only:** Copy and Paste of a face's texture and mapping. The face highlight is drawn in the scene, just off the surface, and the user's own fonts are drawn. Decals out of view are not skipped (`visible_decals`): a cost, not a difference in what is seen. **Deviation (owner, 2026-12-25):** in Advanced a decal only multiplies its surface's light (`stain_fs_hd`); Python sends the factor through the tone curve, where one just past 1 becomes nearly 4 and glows |
| Visibility window (Python: Visgroups & Cordon) | `visgroups_window.py` | `visgroups_ui.rs` | done | User, Groups, Auto and Cordon tabs, padlock; Group Selection... / Edit... wait for the group dialog |
| Brush groups | `brush_groups.py`, `brush_group_dialog.py`, `logic_groups.py` | `Editor::regroup_copies`, `Editor::with_mates`/`movable`, `fio_app::brush_groups` (`GroupDialog`), `fio-sim::groups` | done | copies leave their groups; listed, renamed, ungrouped and selected in Visgroups; the group dialog (Group Selection..., Edit...: name, join, rename, untick members, one mover, Ungroup; one undo step); a drag or nudge carries the mates (unlocked), one undo step. **Play** (`logic_groups`): followers ride their mover or door (moved, turned, colliding, carrying a standing player, drawn there with glass and shadows), grouped entities follow, `CarriedModels` (a grouped or Rotate solid model's collision proxy, aabb or Mesh, follows it and carries a rider), `_group_home` written and read at attach, Stop restores; a rider of a turning follower or model also turns their view (owner deviation, see Movers): `fio-diff/tests/groups.rs` bit-exact 600 ticks on a test map (mover, spinner, swing and sliding doors, grouped and turning models, a player riding a turning desk) and the lifts of Elevator_Test and Lift_1970s_Test (fixture `tests/diff/fixtures/groups`, emitter `emit_group_fixtures.py`). Rotating: the Shift+R free-rotate tool carries the mates, one undo step; Esc restores the selection exactly (Rust choice: Python rotates back with rounding), plane turns NumPy-exact. The Scene Hierarchy's right-click Add to Group... / Edit Group... opens the dialog; Ungroup there also ungroups a group left with one member, and Show/Hide Group covers the whole group. Not ported (no host yet): `_group_home` in a saved game's capture (no savegame runtime) |
| Packages, export | `package_*.py`, `export_job.py`, `sky_assets.py`, `asset_dialog.py` (Other File...), `loading_overlay.py` | `fio-format::{package, package_assets, package_export, package_session}`, `fio-app::{packages_ui, file_dialog, files_ui, asset_import, loading}` | done | Tools > Export and Play Game Package; members, texts, manifest and warnings equal Python's exporter on a project with each kind of reference (`fio-diff/tests/packages.rs`); see "Files: maps, packages, loading" |
| Plugin host | `plugins/api.py`, `manager.py`, `host.py` (3.7k) | — | removed | owner, 2026-12-16 and 2026-12-25: Fio 4 has no plugins; a game is a project or a package with code of its own (`fio-game`) |
| Shipped plugins | `plugins/tidy`, `bigworld` | `fio-sim::{goals, receptacles, streaming}`, `bigworld_ui.rs`, `fio-app::setting_rows` | done | Fio's own entities now: see "Goals and receptacles" and "The shipped plugins" |
| Multiplayer, Deathmatch | `plugins/deathmatch` | `sdk/examples/deathmatch` | out of scope | owner, 2026-12-15: multiplayer will be a whole new mode. The plugin's entities are gone too (owner, 2026-12-25); the example game has a Deathmatch of its own, and `sdk/examples/multiplayer` has the plugin's modes and arenas as a package |
| Procedural map generator | `procedural_map_gen.py`, `procedural_generator.py` | `fio_app::procedural`, `procedural_ui`, `level_change` | done | the generator to the last value for a seed (`tests/procedural.rs`), with `Rules::Fixed` for the maps the app makes; its window beside the 3D view (Tools menu, toolbar). Rust-only (owner, 2026-12-22): the player starts facing the longest open view, never a wall (Python: always angle 0) |
| Procedural buildings/foliage (owner request) | — (new) | — | not started (no Python original) | |
| macOS native menu bar | Qt | `fio-app::native_menu`, `menus.rs` | done | the one platform difference allowed; its menus show their shortcuts and the window answers them |
| A built Fio's own files | `user_paths.py`, `main_window._map_dialog_dir`, `save_level` | `fio-app::user_paths`, `fio-format::user_files` | done | nothing is written inside the install; see "A built Fio, and macOS" |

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
| Cutscene actors, look-at, direct and legacy events by UUID | `cutscene_runtime.py` | `fio-sim::cutscene` | done | actors spawned from their `definition` for the cutscene's time, `fight` events (`cutscene/fights.rs`) exact on `monster_play`'s scene `monsters_cutscene` (played to its end, replaced, stopped in a fight). Deviations: a Monster actor turns by its track (Python writes a `yaw` nothing reads); a save made while a spawned actor is on stage does not keep it (Python's does, for good) |
| Selection survives undo by id, then row | `editor_state.py` | `fio-editor` | done | editor fixtures |
| Copies leave their originals' brush groups | `brush_groups.regroup_copies` | `Editor::regroup_copies` | done | `ids.rs` `copies_leave_their_originals_groups` |
| Inspector shows the id read-only | property editor "ID" | `fio-app::props_ui` | done | the ID button shows and hides the UUID, read-only and selectable |
| "Targeted by" list | `property_editor.py` | `fio-app::props::Targets` | done | green "Targeted by:" line, index rebuilt per World change; test `props_targets` |
| I/O editor writes `target_id` | `io_editor_widget.py` | `io_ui.rs`, `fio-editor::io_edit` | done | also the console's `connect` |
| Drag-link, logic graph, logic and cutscene wizards (write `target_id`) | `entity_linking.py`, `logic_graph_widget.py`, wizards | `fio-editor::link`, `fio-app::{logic_graph, logic_wizard, cutscene_wizard}` | done | the graph and both wizards write `target_id` as Python does (fixtures above). Ctrl+K drags a connection between two objects in the 2D and 3D views (`fio-editor::link`, fixture `link_entities`) |
| Visgroups (member UUIDs, hide by id, prune dead ids) | `view_filters.py` | `fio_app::filters`, `Scene::set_filters` | done | written into the map's top level while used; `filters` + `scene` tests |
| Savegame: state captured and restored per UUID | `savegame.py` | `fio-format::savegame`, `fio-sim::savegame` | done | see "Savegames in detail" |
| BigWorld: index, parking and restore keyed by UUID | `plugins/bigworld/manager.py` | `fio-sim::streaming` (by handle) | done | equivalent within a session. Python had a rule for two objects that share an id; here none ever do: the World gives the second one of its own (`fio-world/src/world.rs`, `own_id`) |
| BigWorld cell deltas, disk streaming | `persistence.py`, `streaming.py`, `runtime.py` | `fio-sim::streaming::{paging, page_store}`, `fio-sim::savegame`, `fio-format::savegame` | done (Rust's own design) | per-cell saves load both ways; far objects' records leave memory in Play: "Disk streaming in detail" |
| BigWorld `sync_world` | `runtime.py` | `fio-sim::streaming` | done | what comes (a spawner, the console, debris, a pickup) is filed in its cell, parked when far and tiered, what goes is let go and what wandered is filed again, as the world's epoch moves: one integer compared on any other tick. Fixture `streaming/spawned` against `BigWorldSession`. Deviation: a cutscene's own actors are not parked when far from the player |
| BigWorld editor streaming (resident set, merge back by UUID) | `editor_streaming.py` | `fio-sim::streaming::editor` | different on purpose | the editor holds the whole world and parks what is far from the 3D view's camera, by Play's own streaming, so nothing has to be merged back. On whenever a Big World map is opened (Python remembered the last choice); the 2D views show the whole map; what is drawn when it is selected stays drawn while it is, wherever it is dragged |
| Render mesh cache keyed by `(owner UUID, surface)` | `render_table.py` | per handle | done | a move or undo re-derives the brush mesh (correct, slower) |
| Pickup spin phase from `crc32(UUID)` | `pickup_look.py` | `fio-app::sprites::spin_phase` | done | unit-tested against Python's values |
| Console `ent_fire` / `pick` by UUID | `console_commands.py` | `console_cmds.rs`, `console_tools.rs`, `PlaySession::{fire_input_to, freeze_prop, unfreeze_prop}` | done (but debug) | `ent_fire` delivers to the found object's UUID (`io_by_id::ent_fire_reaches_only_the_object_whose_uuid_it_carries`), as `pick`'s open / close / fire do to the picked one; what is typed waits for the console to close, then happens in order (`a_picked_objects_words_happen_when_the_console_closes`). `pick`'s wires are drawn over the view: "The picked object" |
| Console `phys_*` (Soma's controls) | `console_commands.py` (`cmd_phys_*`) | `fio-sim::phys_console`, `console_cmds.rs` | done | `phys_mode` sets the Physics setting for the next Play; gravity / timescale / friction / damping clamped and set, sleep, info (`phys`), reset; Python's messages, toasts and `min`/`max` with NaN; every body woken and its gravity asked anew (`wake_all` with the session's gravity field); unit-tested |
| Plugin physics events, crossed cells | `logic_thread.py` (`events_wanted`, `drain_events`, `CROSSED_CELL_EVENT`), `plugins/bigworld` `refile_things` | `fio-sim::plugin_events`, `session.rs`, `streaming.rs` | done (Play side) | Soma records events only while a host listens to one of `PHYSICS_EVENTS`; `physics.*`, `physics.crossed_cell`, `portal_body_transit` emitted in Python's order and exact on fixture `soma_portal`; streaming (core BigWorld) re-files the crossed bodies at once (`Streaming::refile_things`, unit-tested). No plugin host drains the stream yet (`PlaySession::plugin_events`) |

## The I/O system, proved against Python

Played in both versions and compared after every input (2026-12-22):

| What | How | Result |
|---|---|---|
| Every input a class lists, the generic ones and a bogus one, on 33 kinds of object (every core type, GUI faces, fog, water, ladders, `io_enabled` off, an unknown type), with well-formed and odd parameters, each in many states | `diff/python/emit_io_table_fixtures.py`, `fio-diff --test io_table`: every output fired with its tick and value, every changed value of every object, the queue, fire-once marks, gates, doors, movers, camera, commands, level changes | all the same: 225 sessions, 7382 inputs |
| Wirings: same names, stale names, dead ids, ids typed as names, brush groups and visgroups by id and name, nesting, delays (also negative), `{value}`, fire once, loops and the depth guard, explosion chains, `CancelPending`, `Kill` with events queued, gates with several sources, odd hand-written records, spawned things | the same test, `wiring.json` | the same |
| What no input fires: a player at a locked door, a level changer, carrying, dropping and throwing Props, pickups, a barrel shot until it burns and goes up, monsters shot, killed, losing sight of the player, attacking, killing him, patrolling; movers, lights and the camera along PathNodes; portals walked through; and inputs to what a mover carries or a journey moves in that same tick | the same test, `playing.json` (keys, mouse, use and shots scripted) | the same, but for what is marked in the deviations, and `playing/ridden` since 2026-12-24 ("What rests on a brush that moves goes with it") |
| The I/O tables (names, order, tooltips, parameter types, what a group accepts, which inputs have code) | `diff/python/emit_io_registry_fixtures.py`, `fio-logic --test io_registry` | the same |
| Ids and connections through load, clone, copy, paste, delete, rename, hide, undo, redo and save, with duplicate, empty and missing ids, old records and unknown types | `io_copies`, `io_edits` in `fio-editor --test editor_fixtures` | the same |

**Not covered by the table:** the plugins' inputs and outputs. Tidy's have
their own fixture ("Goals and receptacles").

Deviations (better):

* A physics Prop placed in the map fires `OnRest` when its body comes to
  rest. Python means to, but asks the physics world before there is one.
* A Prop's `Wake` wakes its body; Python sets a mark nothing reads.
* A Prop's `Drop` counts for the tick it comes in; in Python one sent to a
  Prop nobody holds waits, and makes the player drop it on picking it up.
* An Effect's `SetCustomGif` with nothing is ignored; Python stores `.`.
* Editing a connection keeps the object its `target_id` names, and shows its
  present name. Python looks the stored name up again: after a rename, or
  with two objects of one name, changing only the delay re-aimed the wire.
* A pasted unknown entity (a missing plugin's) is saved with its own id and
  name. Python writes the original's back, so the map holds the id twice.
* A brush's connection whose delay is no number stays as it was written;
  Python refuses the whole map (for an entity's, so do both). A parameter
  written as a number works in Play and is saved as it was; Python's Play
  raises at it.
* An unknown entity's own connections are listed, can be edited and are
  validated; Python keeps them in the record, out of sight.
* Validate All Connections with nothing wrong ends "0 of N connection(s)
  have problems." (Python: a colon and nothing after it).

## Player (standalone runtime)

| Area | Python | Rust | State | Evidence / gaps |
|---|---|---|---|---|
| Desktop/Android player | `player/` (11k) | — | out of scope | owner, 2026-12-16 |

## The whole of the Python source, compared again (2026-12-23)

Before the freeze, eight readers compared the Python source with this one, area by area, and every gap they found was
looked at in both. Closed then:

* **Play:** aiming and use triggers follow the player's gravity frame; LogicState stores go along to another world, and
  outlast Stop when it keeps the world (`KeptStores`); Big World is fitted to an overhead player's screen, and a monster
  in its distant tier hears no shout and sees no body or shot; a mover, a camera or a cutscene sent to nothing says so.
* **Music with an intro and an ending** (`music`, `Library::fetch`, `decode_with`): decoded aside as the game goes on, one sound of which the middle repeats. `{options.announcer}` in a `sound`.
* **Sound:** Ogg Vorbis (`fio-audio::ogg`, checked against pygame); three to eight channels are mixed down as SDL does.
* **Editor:** the window's title, size and place; the face highlight hidden by what is in front of it; faces of filtered
  brushes not picked; a burst of nudges one undo step, in a 2D view too; a bound key before the editor's own; layout
  keys; previews of movers in the 2D views; a Portal's Angle, a LogicState's live values, one colour for several
  brushes, one mover a group, a Spawner's whole list, names typed as well as picked; user fonts on GUI screens.
* **Maps in packs (Rust only, owner, 2026-12-23):** `maps/<name>.json` in a user pack is one of the project's maps
  (`fio_format::pack_maps`; a loose file of the name comes first, saving writes one). `assets/theme_1970s.fiopak` holds
  all of the 1970s: six maps and what were six packs, the IBM 1052, reels, CRT and swivel chair of `models_office` and a
  loose texture. Python 3.6 on this branch sees its assets but not its maps. `theme_*.fiopak` is not counted as shipped
  (`shipped.rs`), so an exported package takes what it uses of one. In the Asset
  Browser bold italics mark what is in a pack (`mark_packs`), and each pack has a checkbox (`[AssetBrowser] hidden_packs`; `theme_1970s` is unticked at first,
  `without_packs`): this replaces Python's `HideFiopakTextures` and `HideFiopakModels`, which Rust no longer reads. Relief maps in it are rounded by up to 4 of 255.
* **Files:** a `settings.ini` with a byte-order mark; a damaged one set aside as `.corrupt`; a native crash on Windows
  written to `fio_fault.log` (one stack, not every thread's).

**Different, and known:**

* **Play has the whole window**, or with the console pinned (owner, 2026-12-23) all but a strip under the game with the
  Properties and Console tabs (`Docks::play_split`, `App::pinned_console`). Properties only shows there, live values and
  all. Python keeps all its panels beside the view, in all but kiosk mode.
* **Tool windows stay inside the main window** (Settings, Curves, the logic graph and the like). Panels do not (owner,
  2026-12-23): one dragged past the window's edge has a window of its own, on another monitor too, dropped back over
  Fio's it floats or (Shift) docks (`panel_windows`, `Docks::take_out`, `[Layout] panel_windows`). In Play only
  Properties/Console stays out; Python's all do.
* **Python's command-line tools** have no Rust version: `fio_to_map.py`, `export_legacy_map.py`, `make_material_maps.py`,
  `procedural_map_gen.py`, `pack_assets.py`, `inside_outside*.py`, `nodraw_outside.py`.
* **Very old terrain paint** (`texture_stamps`, and `paint_stamps` from before tiling) is kept in the file, not baked on a
  load. No map here has any.
* **Opus in an `.ogg`**, Vorbis' floor 0 and more than eight channels are refused with a message.
* Monsters off an overhead screen think at every tick (Python: five times a second, to save work).
* The first start does not choose graphics settings for a slow card by itself: Settings offers Auto-Detect (owner,
  2026-12-23: leave it there; it is only for slow ARM machines, such as a Raspberry Pi).
* A map's own "Stream around editor camera" (`editor_streaming`) is Python's only: kept in the map, not shown.
  View > Camera > Editor > Streaming takes its place.
* A mover's preview in a 2D view is drawn beside its authored outline, which stays.
* Editing a LogicState's table writes the rows edited, not every value shown. (Python writes them all, against its own
  comment.)
* A Prop authored collected keeps its `carry_enabled` when the map is saved.
* A stray line in `settings.ini` does not condemn the file.
* A package carries the fonts its GUIs are drawn in (Python: decals' only).

Out of scope, by the owner's word: multiplayer, Deathmatch's matches and bots inside Fio, plugins of a user's own, the
Android player.

## Order of work (owner, 2026-12-16)

1. Debug Tables with Python's export format (the oracle for what follows).
2. ~~One mid-frame split of the view's pass~~ (done 2026-12-16).
3. In parallel: the asset browser; weapons and the HUD; audio.
4. The renderers finished: ~~GLB~~ (done 2026-12-21) and the model gaps; the sun, sky lighting,
   sun and cookie shadows; decals, fog volumes, see-through tool brushes, water's extras,
   display modes, overlays, portal views: ~~all done~~ 2026-12-22; occlusion left out,
   ~~terrain~~ (done 2026-12-21) and ~~curve drawing~~ (done 2026-12-22).
5. Then: 2D view tools, face texture tools, the remaining editors,
   the other Play gaps.
6. Benchmarks, then the deletion gate.

## What the renderers do beyond Python

Deliberate differences of picture or method; everything else is meant to match.

* **Touching water is one surface.** Waves, foam and rest height are worked out from every
  brush of a body and the meshes share their vertices, so L and T shapes, four round a corner
  and tops up to a unit apart meet too, where Python's part. Each brush keeps its own tint.
* **See-through trigger and gravity brushes** are drawn at `[Display] ToolOpacity`. Python's look
  brighter than that: it blends them with whatever mode was left set (after its FPS counter,
  source x 1). Not filled, they show their true edges, not triangles. Advanced shades them as
  Classic does and blends in scene light. In a dark room (exposure up) the tint over the view
  is stronger than Python's.
* **View > Display.** In Solid Lit, Wireframe and Overlay Advanced shows Classic's picture, as
  Python does. A selected brush is yellow in Wireframe. Glass is still drawn in Solid Lit.
  Terrain without textures reads its colours against the whole terrain's heights, so chunks do
  not show.
* **GIFs on faces** are decoded at the first Play (1024 px, 192 MB at most) and stop with the
  pause; models' and sprites' play too.
* **Water on the lens** stands still while paused and takes a cutscene's tint.
* **Clouds are a layer of their own** (owner, 2026-12-24), not the procedural sky's: `hd_clouds`
  (Rust's key, on or off) puts them over a panorama, the procedural sky or the plain background, in
  Classic and Advanced, with Python's keys for cover, softness, wind and shadows. A map without the
  key shows what it did: clouds with a procedural sky, in Advanced, and none with any other. One
  shader function (`CLOUD_WGSL`, `passes/atmosphere.rs`) in the sky's own far-plane triangle: one
  read of a noise (`clouds.rs`; 512 x 512, made on a thread for the first map with clouds) where a ray
  goes up to the layer, none below the horizon, behind a wall or from above the layer. Python's clouds
  took eleven reads; ours have
  other shapes, the same share of the sky and the same light on the ground. Over a picture they take
  its light and stay behind its skyline, found once on the thread that decodes it. They stand still
  while editing and while paused, and drift in Play. Portals, mirrors and
  Advanced's environment map show them; water's reflection of a panorama is still the picture alone.
* **Reflection probes** wait for textures and models still loading, are taken again at a map
  load and at Play, and leave out billboards and editor models.
* **Generated material maps** are made in the background when first seen; there is no step
  before Play.
* **Where two waters overlap on screen** in Advanced, the background's share is per colour
  channel: an approximation of Python's.
* **Far from the origin** depths are worked out from the eye, which keeps close surfaces apart;
  Python's flicker there (the edge of Office_1970s' wall map).
* **The sky light of a large map** follows the view as Python's does, but the next piece is worked
  out on a thread while the last one serves; only a jump out of it waits. Up to 4 million cells of 32
  or 48 units a map is had whole instead (`LARGE_CELL_SIZES`): past its window the light is an open
  sky's, so the far side of a portal in a cave was pale until one stood in it, and the step through waited.
* **Through a portal** Advanced's view has the occlusion and reflections of the player's own
  (`Camera::cut_depth` undoes the slanted near plane); a mirror's and a probe's do without.
* **`radiosity`** (owner; Python has none): a console command, off when Fio starts, with which
  Advanced's sky light goes on from the surfaces it meets, up to 5 times. Off, the picture is as it was.
  A map says with its primary PlayerStart's `radiosity` (a box under the sky's rows) whether it is loaded
  with it on. No other start is asked.
* **A Light's `SetColor`** (owner; Python changes at once): the light fades into the new colour over 0.3
  seconds as it is drawn. Its `colour` is the new one at once, so what reads it, saves and recordings
  are as Python's (`fio-sim::colour_fades`).
* **Wide or tall pictures** lie in square layers: their detail levels are averaged and chosen by the
  picture's own texels, as Python's are for its own shape (close, not equal to the pixel).
* **Occlusion queries are not ported.** Python asks the card which 512-unit cells are hidden, to
  save draw calls; here the world is a few draws, chunks are culled on the card and the opaque
  depth test already drops hidden fragments, so little is to be had. (Reasoned, not measured.)

## Savegames in detail

**Not kept across a save and a load** (as Python, unless said):

* A Prop body's speed and spin: every body comes back at rest, a thrown husk
  in mid-air included.
* The random number generators' state, so shots' spread and monsters' choices
  after a load differ from an uninterrupted Play.
* Projectiles in flight (Python clears them; Rust keeps them, `runtime.rust.in_the_air`), a running cutscene (ended, its position is
  not saved), the level-complete screen and a zoomed GUI screen (left).
* A body in the hands: put down on a load. **Rust-only**; Python goes on
  holding it.
* A door's wait counter, a monster's missed detour, portal goal, the span of
  an eased rotation, and the tick an investigation began.
* Things made during Play (spawned after its start) are in the saved level but
  are not made again; ones made since the save stay.
* A sky cycle's lamps are written at once at the load, so their colour and
  intensity differ by the step the cycle had not yet applied.
* Email_Terminals_Test's body pile leaves Python's course at tick 198 with or
  without a save (the known solver divergence), so its comparison stops at 60
  ticks after the load; Office_Floor's for Rust's files at the load, as
  Python's opening leaf moves one tick into the player first.

**Big World saves** (`world_mode: "bigworld"`, `cell_deltas`): a map with an
enabled Big World entity saves one delta per 512-unit cell, as both of
Python's sessions do, its parked entities as they were before they were
parked. Rust loads what Python's in-memory and disk sessions write, and both
load Rust's and save it again unchanged (`fio-diff/tests/savegame.rs`,
`diff/python/emit_bigworld_save_fixtures.py`). An ordinary save of a Big World
map, as Rust wrote before, still loads. **Rust-only:**

* A load during Play puts back as authored what the session had changed and
  the save does not mention; Python leaves it changed.
* A map never saved to a file can be saved per cell too.
* A save of another map asks the "Base map mismatch" question here as for
  other saves; Python refuses it.
* Python bug, not copied: its experimental disk session has no `tiers`, so
  real Play in it stops at the first monster tick
  (`engine/monster_ai.py`, `near_rect`). The emitter gives it one.

**Rust-only:**

* `runtime.rust`, which Python ignores: the clocks and tick parity, exact
  times of queued I/O, logic gates' inputs, light fades, respawn waits and
  fades, connections that fire once, the last shot, monsters' aggro, stuck
  record and knockback, noises, physics brushes' poses, trigger contacts and
  polls, and the interaction hints. Without it (a Python save) each starts as
  Python's does.
* `moving_brushes[*].index` and a door's `swing_side` are written too. A
  waiting door is saved as opening. A door or mover the save does not know
  keeps its state (a door is shut).
* A hinged door's leaf and what it pushes are in place at the load itself,
  not a tick later. Noises heard are put on the new clock, or forgotten.
* No door sounds at a load. An empty list of queued I/O clears the queue.
* A damaged entry of a runtime table is skipped alone, not with its table.
* `hidden` / `disabled` false and absent are the same in a delta.
* Comparing, writing, reading and checking run on a thread of their own; the
  capture and the restore are on the World's thread between ticks. A load
  holds Play's ticks, and the commands given after it, until it is in; Stop
  drops it. Closing Fio waits for a save under way.
* The base map is read once and kept until its file changes. `load` from the
  editor does not open the save's map again when it is open and unchanged.
* `\` and `/` both end a folder in a save's name on every system.

## Disk streaming in detail

**Rust-only** (owner, 2026-12-22: "I want BigWorld to support disk streaming
by default"). In Play, on every map whose Big World entity is enabled, the
records of parked objects beyond the deactivation radius + 512 units (and a
further 512 before they go) leave memory for a file, and are read back ahead
of the player. Python's `disk_streaming` is written into every map as `false`,
so it is no choice and is not read. `keep_in_memory: true` on the entity
(property editor: "Keep Whole World In Memory In Play") opts out; Python
keeps the property and ignores it. It is stored only when set.

Play is the same as with everything in memory, on every tick:
`fio-diff/tests/disk_streaming.rs` compares all of the World, player, monsters,
sounds, published tables, saves and the authored map after Stop, over three
rooms of everything six thousand units apart, Office_1970s and (by
hand) a generated map; on 1 and 4 threads, with a slow, a full
and a damaged disk. `fio-app/tests/disk_streaming.rs` does so for the scene.

**What leaves memory:** the record, write-log entry and AI shadow copy of
parked plain brushes, lights and monsters.

**What stays, so that nothing misbehaves:**

* Anything the map names: I/O targets, parents, patrols, visgroups, cutscene
  actors, by name or id, found as any string of the map or its cutscenes.
* Doors, movers, triggers, water, gravity volumes, GUI screens,
  groups' members, brushes with a key not known to be plain; props, scenery,
  physics props, portals, path nodes, speakers, logic; lights with a cookie, a
  path or a parent, and every light under a sky cycle; a monster still alert.
* One small row per object (id, place, size, flags, collision entry, an entry
  in the entity index) and a stub of its record: parked solids still block
  sight, bodies and distant monsters, as with everything in memory.
* Parked physics bodies, and all models, textures and sounds.

**Limits:**

* The editor holds the whole map to edit it, so opening a map and pressing F5
  need as much memory as before; what falls is what Play then holds.
* The file is made from the World at F5 (unsaved edits included), is private
  to that Play and gone with it: no cache to go stale, to clean or to share.
  Python's `cell_<x>_<z>.json` folders are not read.
* A record that does not read back whole is taken from the map file, or
  rebuilt from its row, with one console message. Its changes in Play are
  lost; an object without a unique id may get its twin's record.
* Debug Tables: an angled brush first shown while away has its stated size as
  its bounds until it is back (the export brings everything back first).

## Play's cameras (First Person, Third Person, Overhead)

`fio-sim::play_camera`; `logic_camera.py`, `overhead_sprite.py`. View > Camera, the `cam` command, saves and a map's own `cam` lines all set the
same mode; a newly opened map starts in First Person, as Python's.

**Rust only** (owner): in Overhead every monster is drawn at the player's size
(`GROUND_SPRITE`), whatever its sprite size.

**Overhead** is Python's: 800 above the player, north up, the seven top-down
pictures lying on the ground, level aim, no gun or crosshair, the held item's
icon in the corner, the 80-unit near plane. In a Big World it is no higher than
the activation radius, and what is live, the tiers and the view limit are fitted
to the player's screen. Not ported: a tilt or a turning north, which Python has
settings for but nothing sets.

**Rust-only, by the owner's word:**

* **Third Person**: 240 behind the player's eye and 48 above, looking 10 degrees
  further down. The player is the marine of the `human` monster pictures, seen
  from the side the camera is on. Walls, slopes, curves, solid models and the
  ground bring the camera in at once (it goes back out over about half a
  second); the marine fades and then goes when it is very close.
* Shots still leave from the eye along the look, so aiming is the same as in
  First Person. The crosshair is drawn where the look meets the world.
* `cam 1`, `cam 2`, `cam 3` are First Person, Third Person and Overhead, and
  `cam` alone steps to the next. **Python's `cam 2` is a two-second toggle**
  between its two cameras: a map that has that line gets Third Person here. A
  time comes after the camera (`cam 3 0.5`), or first when it is none of the
  three (`cam 0`). Python's names (`cam topdown`, `cam fp`) work as they did.
* Sounds are heard from the player, not from the camera, in Third Person, as
  Python does in Overhead.
* A save made in Third Person says so; Python reads it as First Person.

## Walking soldiers (Rust-only)

By the owner's word: soldiers' legs move. Python has one standing and one
shooting picture for each of the eight views, and so do the `flying` monsters,
which are left as they are.

* `walk_<1..4>_<view>.png` beside the `human` soldiers' `idle_<view>.png`, made
  from those by `tools/make_walk_frames.py`: the leg each picture draws whole is
  cut at the hip and knee and posed as both legs; the body is the picture's own.
* The picture goes by distance covered (104 units for two steps), so it keeps
  time with any speed, whatever the camera. It is drawing only (`sprites.rs`):
  the entity table and the simulation are as Python's. One firing as it walks
  wears `shoot_walk_<1..4>_<view>.png`: the shooting picture on the same legs.
* A monster set with its own idle pictures walks if it has `walk_` ones beside
  them, all four for the view.

## Monsters from above (Rust-only)

In the Overhead camera the monsters lie flat and turn with their heading, as
the player does: `top_idle`, `top_shoot`, `top_dead` and, for the soldiers,
`top_walk_1..4` and `top_shoot_walk_1..4` beside their own pictures, made by
`tools/make_overhead_sprites.py`. Python shows their standing pictures, tipped
toward the camera. A monster with pictures of the mapper's own keeps those, as
does one standing along another up (a gravity volume). A picture is as wide as
the sprite is tall. They load when Overhead first shows them.

## Drawn between ticks (Rust-only; owner, 2026-12-24)

Python draws loose bodies between Soma's steps and everything else where the
last tick put it, under a camera that glides: moving things shifted against the
view by up to two ticks of their movement. Rust draws everything at the
camera's moment (`fio_sim::motion`, whose head says how late each kind is).
The simulation is what it was, and so is each recorded comparison: they read
the tables as a tick leaves them, and so does a frame that falls just on a tick
(`--frames`). Differences to know of:

* A monster is seen on its way through its step, not at the end of it: up to
  two ticks behind where a shot finds it, one on average.
* On a mover, and on a physics brush, the camera glides with it. It went in
  ticks before, as they did.
* Of a jump of 64 units or more a tick nothing is drawn between, nor of a
  teleport, a portal, a respawn or a save, however short.
* What a thing on its way gives out is heard from where the thing is drawn.
  (A loop stays where it began, in both.)
* A lift that starts at once, not easing in, is a tick or two ahead of what
  stands on it, as in the simulation; what stands on it is then drawn catching
  up over two ticks.

## Monsters by tier (Rust-only; owner, 2026-12-24)

Big World gives every object near the players one of four tiers, and the
monsters' AI goes by them (`fio-ai::pace`). Without a Big World entity every
monster is near and nothing here applies.

| Tier | Python | Here |
|---|---|---|
| near (within 1024, as far as a monster sees) | every AI step, 30 a second | the same, to the last bit |
| active (to the activation radius) | every AI step | every second one, 15 a second |
| distant (resident, on its way out) | every AI step | every sixth, 5 a second |
| dormant (parked) | read every step, found hidden, left | not read at all |

* A monster that sits a step out gets its time with the next: it walks as far,
  falls as long, and gives up on a way that is blocked after as long. It is
  still seen, heard and shot at, and one that comes near steps at once.
  Because its steps are longer, where an active or distant monster stands can
  differ from Python's by a step (6 or 18 units of walking), by more once it
  has had something to go round, and it shoots on its own steps: a distant one
  every 1.6 s where a near one does every 1.5.
* Python paces monsters only under an overhead camera, the ones off the
  screen, five steps a second. That is not ported apart: under an overhead
  camera the tiers themselves are fitted to the screen.
* Which monster steps when follows from its place in the map and the count of
  steps, so play is the same on any number of cores and with the far cells on
  the disk. The time a monster is owed (at most a fifth of a second) and whose
  turn it is are not in a save: after a load they start from nothing.
* A parked monster shown by the map stays where it is until its cell is in.

## Monsters at rest (Rust-only, 2026-12-24)

A monster that has nothing to do is not gone over until something concerns it
(`fio-ai::rest`; DATA_LAYOUT.md, "The monsters"). That changes nothing in play.

It was said so here before it was true. Until `play_digest` was run with `rove`
and `pair` beside the version before it, and with maps of a hundred monsters of
every sort among gravity volumes, this was wrong:

* what a chase knew of a stuck monster was kept while it was parked, and stood in
  the save: its next chase began with a sidestep left over;
* a monster that had turned on one parked since went for it with the others, and
  not on its own;
* a monster that *walked* into a gravity volume was not pulled by it (only one
  written to was, or set there);
* the dead at rest were not lifted by a mover that follows its PathNodes;
* with several players a sleeping monster made up its mind whom it was after only
  when one came near, and could wake to another than it had;
* with `notarget`, the first to ask for an enemy after somebody was parked asked
  of where they had been.

Each has a test (`standing_tests.rs`, `fio-sim/tests/monster_rest.rs`). What does
differ still from going over all of them each step:

* In the tick in which a monster comes or goes, who is near a shot or a death is
  asked of where the monsters are then, not where the last step left them.
* `drops_items`, and what kinds of pickup it takes, count from when they are
  set. They were read once a session.
* Debug Tables' MonsterTable has the parked monsters' rows too, as Python's
  does. A row at rest shows what its last step made of it.

## Monsters and pickups (Rust-only; owner, 2026-12-22)

Python's monsters shoot for ever and leave pickups alone; so do Rust's unless
the monster's own properties say otherwise (`limited_ammo`, `ammo`,
`takes_health`, `takes_ammo`, `seeks_pickups`: the "Supplies" group).

* `fio_ai::supplies` has the shots and the walk to a pickup; the session's
  pickup tick (`Pickups::monsters_take`) has what is taken. A map with no
  taker pays one check a tick. A monster with `limited_ammo` or
  `seeks_pickups` goes the scalar way, not the dense one. A save has what
  each is off to fetch (`errands`).
* What it began with is the authored record's (`WriteLog::began_with`), so the
  ceiling is right after a save is loaded, and Stop puts the ammo back.
* A pickup is found by its cells, nearest first, in a clear walking line; no
  path is searched for. One it gets no nearer to for 1 s is given up for 5 s.
* `collect_by` (everyone, players, monsters) is new on a pickup; the player
  passes by one for monsters only, the `Collect` input too.
* **Rockets are counted apart** (owner, 2026-12-27; Python has one number for
  every weapon): `WeaponSpec.rockets` (`"ammo_type": "rockets"` in an item's
  definition, written only then), `Arms::rockets`, the collect type and pickup
  effect `rockets`. A monster has its rockets as the item `rockets` (at most 20;
  a launcher the map gives it with none named has 10). A save from before, which
  has no `player_rockets`, gives one with the launcher as many as its ammo.
* **The shotgun spreads** (owner; Python's is one straight ray of 75): 7 pellets
  of 11 over a cone of 5.6 degrees, turned from shot to shot (`WeaponSpec.as_one`:
  those that hit the same one are one blow, one `OnDamaged`, one wound). A
  monster's loses with distance instead, down to a fifth at 1024 units.
* **A Prop's `hide_back_faces`** (owner): its triangles are drawn one-sided
  (`ModelRecipe::one_sided`), unless its scale turns it inside out. What
  shadows it throws is the same.
* **The preset Menu Stand** (owner): a Prop of the Player Start's own stand,
  with `texture` as the picture in it: a model's material named `picture` takes
  the Prop's texture, the others keep theirs. A Player Start of a `team` has
  its figure in that colour (`start_picture`).
* **A pickup taken shrinks into its taker** (`Pickups::taken_in`, 0.28 s, only
  to be seen): weapons, ammunition, health, and whatever has a `coin`.
* `OnCollected` has the monster as its activator, and the player who took it when it was a player (in Python the pickup itself, so
  `!activator` in a LogicCommand found nobody; `console_tests::a_map_knows_who_took_a_pickup`). New on a monster: inputs
  `GiveHealth`, `GiveAmmo`; outputs `OnPickup`, `OnLowAmmo`, `OnOutOfAmmo`.
* **Changed for the player too:** a pickup that respawns comes back where it
  was placed and turned as it was, not where it was taken (Python leaves it
  there). One nobody moved, or with a `parent_mover`, is as in Python.
* Tests: `fio-sim/tests/monster_supplies.rs`, and in `fio-sim/src/pickups.rs`.

## Monsters' inventories and weapons (Rust-only; owner, 2026-12-22)

All off unless the monster's own properties say so (`inventory_enabled`,
`inventory`, `uses_weapons`, `takes_keys`, `drops_items`: the "Inventory"
group). `fio_ai::inventory` is the one way to what a monster carries.

* `inventory` is an object of names and counts in the monster's record: saved,
  streamed, put back by Stop and `Respawn`. With `limited_ammo` the item
  `ammo` is the `ammo` property.
* Weapons: `fio_sim::monster_arms::choose` weighs each weapon it carries and
  has the shots for by damage, distance and mode (written for Fio, from
  nothing). `damage` 25 has each weapon do what a player's does, more or less of it as much more or less; the others as their items' damage
  is to 25. Never faster than a monster's own shots (1.5 s). A rocket goes
  through the projectile store and `Gunfire`'s armed rows, as the player's.
  `weapon_in_hand` is what it last shot with. Its picture does not change
  with the weapon. Flying monsters too (2026-12-26): one with nothing to
  shoot with shoots from its mouth, as it always has. A player who is a flyer has the same shot (`items::mouth`, slot 1) and the crosshair for it.
* **Rust only:** a flyer that a fight has pressed into something rises out of it (`fio-ai::nav::way_out`). What is over it is asked of the
  brushes themselves (`SpatialGrid::has_clear_line`), never of their boxes: over a ramp's slope is air, in a gravity volume too. What
  monsters see still ends at an angled brush's box. Test: `a_flyer_gets_out_of_a_ramp`.
* **Differs:** a flyer that comes down under a ceiling thinner than it is tall stays below it (`fio-ai::terrain::floor_under`). Python took the
  ceiling's top for its floor and put it on the roof.
* `careful_fire` (off by default): no rocket while a friend is within its blast where it would burst, or somebody walks into its way;
  it chooses again among what has no blast.
* A key door (`door_needs_key`) is a door to a monster with the
  `door_key_name` it asks for, else a wall, as is a locked one.
* `drops_items`: when it dies, its weapons, keys (names ending `_key`) and
  shots become session pickups on the floor below it. The rest stays.
* Inputs `GiveItem`, `TakeItem` (all or nothing), `CheckItem`; outputs
  `OnItemGiven`, `OnItemTaken`, `OnHasItem`, `OnItemMissing`.
* Tests: `fio-sim/tests/monster_inventory.rs`.

## A monster too near a wall (Rust-only)

A monster keeps 100 units from a wall, and its step is refused if it ends
nearer. One that is nearer already (it fell off a ledge beside a desk, was
thrown there, or the map has it there) could so not make any step at all, and
stood there for good. It may step now to where it is no nearer than it is
(`fio_ai::ai::leaves`), and so walks away or along. It gets into no place
narrower than the one it is in by that, and through no wall.

A walker stands by its middle. Over a slit up to 16 units wide the brushes on
both sides of it carry it (`fio_ai::terrain::over_slit`), dead or alive: it fell
between two platforms that did not quite meet, and stood inside them for good.
Python's fall in. Asked only of who would fall; not under a gravity volume.
With navigation, one that was held on its way to every node it can see (close
under a ledge: the one on top) goes for the nearest it has not tried; so does
its own way round what stands about. The node it is on its way to now stays.
Tests: `fio-sim/tests/monster_wedged.rs`, `navigation.rs`, `blocked_way.rs`.

## Monsters' Behaviours (Rust-only; owner, 2026-12-30)

Five properties, all of them off (or, for the last, 100) unless a record says so. A monster without any is ticked in the
batch as before and asks one bool of its `Fact`; the recorded traces against Python are unchanged.

* `fooled_by_dark`: sight reaches `fio_mind::seen_in(light)` of its distance, 0.2 in full darkness, 1 in good light. The light is
  that where the one looked at stands (`fio_sim::how_light`: Lights, LightVolumes, burning Effects and the sun or moon, each with
  one ray against the solid world; not bounced light, glowing brushes, panoramas or the ambient strength). Whoever fired in the last half
  second is seen as by day; within 96 units everybody is.
* `remembers`: sight needs a clear line, looked along at every step while it sees them, else five times a second. Lost: it goes to where they were or, if that is in view
  from there, on along their way; ten seconds later it is forgotten.
* `flees`: at a third of its first health or less, to health it takes (`supplies`), else to the nearest place its enemy does not
  see (round one corner, if it has no navigation); 8 s at the most, 3 s of rest, then 20 s without another flight.
* `hunts`: when a look round found nobody, up to 6 places within 200 to 1,200 units of there, the likeliest first, for 30 s in all.
* `ai_skill` 0 to 100: reaction 0.9 s to none, 35 % to all of the shots meet, 90 to 720 degrees a second. (Not `skill`: Multiplayer's bots
  have a word there.)

Which monster is unlucky when comes of its handle and the tick (`mindful::luck`), so a replay is the same and the session's own dice are
not drawn from. All of it is in a saved game (`mind`). Multiplayer's bots think with the same sums (`fio-mind`); of the
properties they set only `fooled_by_dark`, as the rest is their own code's. Tests: `fio-sim/tests/monster_minds.rs`, `how_light`, `fio-mind`.

## The player's team, and "Wake when sees enemy" (Rust-only)

A monster of team `player` is the player's ally. In Python it is a team like
1, 2 and 3: it fights the others and, with none in sight range, the player.
Every monster of another team, or of none, does as in Python.

* `fio_ai::props::hostile` is the one rule of who is whose enemy: an ally's are
  the monsters of every other team, `non_hostile` or not (as between any two
  teams), and those of none that are not `non_hostile`. Every search for an
  enemy goes by it.
* It never targets, chases, shoots at, hunts or shouts about the player, and
  fires neither `OnSeePlayer` nor `OnLostPlayer`. It does not look into the
  player's own noises (shots, splashes, portals) or shots that land near it;
  a blast, which may be anybody's, it does.
* The player's shots, strikes and projectiles pass it by, and its projectiles
  pass the player by. Explosions, and bodies the player throws, hurt it still;
  it does not turn on him.
* With nobody left to fight it patrols, or walks back to its post. It does not
  follow the player.
* `SetTarget` naming a monster: it fights that one until it is dead, whoever it
  is. Naming anything else: it walks there. (Python's rule, kept for all other
  monsters, walks there and shoots at the player.)
* The neutral NPC is Python's `non_hostile` with no team, unchanged; only its
  tip says so now.
* The form's "Wake when sees player" (`wake_on_sight`) reads "Wake when sees
  enemy": the player, or a monster of an enemy team, as it always was; for an
  ally a hostile monster only.
* Monster Debug and Bot Debug name as Target the monster it is after. Python
  says "Player" for a team's enemy that has not hurt it yet. Bot Debug has a row
  "Attacks the player".

Tests: `fio-sim/tests/player_team.rs`, `who_is_whose_enemy` and the
`nearest_enemy` ones in `fio-ai`.

## Mirrors (Rust-only)

A brush face in `tools/mirror.jpg` (in `editor_tools.fiopak`) is a mirror, in
both renderers, while editing and in Play. In Python the same face shows that
picture.

* `mirror_views.rs` (what is reflected), `mirror_gfx.rs` (its pass). The faces
  of one plane are one mirror. The world is drawn again from behind the glass,
  over the part of the view that shows it, and laid over the faces.
* Sprites are chosen for each reflection by where it sees them from, so a
  soldier's face shows in a mirror behind him. The player shows in every mirror
  in Play, whatever the camera.
* Mirrors show in mirrors: up to 8 reflections a frame (`MAX_MIRRORS`), those
  the light reaches the eye from soonest. Past that, and for a mirror seen
  through a portal, the glass is plain and dark. A portal in a mirror shows
  no view.
* **Fade Distance** (Properties > General > Mirror; `mirror_fade_distance` on
  the brush): over the last quarter of it the reflection fades to plain glass.
  Without the key it is the view's cull distance, whatever that is now; with it,
  the lower of the two. A mirror in a mirror fades sooner by as far as the two
  stand apart, before the room in it is cut away by the cull distance.
* All that is drawn in the world shows: pickups, props, monsters and their
  wounds, water, glass, fire, explosions, blood and scorch marks. Not the held
  weapon and the HUD, which are no part of it.
* Blood, scorches, soft explosions and water read the depth of the view, which
  in a mirror or a portal is cut at the glass: `Camera::cut_depth` gives the
  distance back. (Through a portal, blood and scorches were misplaced before.)
* A reflection's own reflections and ambient occlusion (Advanced) are left out,
  as in a portal's view.

## Antialiasing (Rust-only)

The console's `antialiasing X` (`aa X`), in the editor's 3D view and in Play, for both renderers
(`fio-app::antialias`; `hd_post.rs`, `multisample.rs`). Saved as `[Renderer] antialiasing`, as `r_lodbias` is; a map's own
is for its Play. No menu entry.

| X | What is drawn |
|---|---|
| `default`, or never used | each renderer as Python has it: Advanced the edge filter (its preset's `fxaa`), Classic nothing |
| `0`, `off` | nothing in either |
| `1`, no number | the edge filter (FXAA) at the end of the frame. Classic's is Advanced's shader, through a target of its own |
| `2`, `4`, `8` | that many samples a pixel, and no filter. A count the card or a format in use has not becomes the next lower one (under 2: the filter), and the answer says so |

* **What has the samples:** what writes the depth (brushes, terrain, models, lines, the faces of portals and mirrors) and the
  sky behind it. They are shaded once a pixel. A cut-out texture's edge covers as many samples as its alpha says.
* **Resolved once, before the decals.** The later passes read and draw on one sample a pixel as ever, so glass, water, fog,
  sprites and the editor's lines have the edges they had. The depth kept is the pixel's farthest: a decal still lies on its
  wall, and an edge in front of water or fog has no halo of what is behind them. The price: there it is a step again.
* **Advanced's light** is weighted by how it will be shown; the plain mean of a lamp and a dark wall is a lamp.
* **One sample a pixel stays** in the pictures of portals, mirrors and probes, and in the shadow maps.
* The targets and pipelines are made by the first frame that needs them and let go when another setting is chosen. The threads
  that make the other pipelines at a start (`gfx_start.rs`) are never given these (`multisample::Sampled`, `later::Kept`).

Measured in a cloud container drawing in software (llvmpipe, 4 cores; it has 1 and 4 samples only) at 1280x720: the mean of
frames turning once about. It says nothing of a graphics card.

| | Small scene (posts, water, fog, glass, a fence), 20 frames: Classic / Advanced | Office_1970s, 6 frames: Classic / Advanced | Targets: Classic / Advanced |
|---|---|---|---|
| `0` | 50 / 164 ms | 3.7 / 3.6 s | - / - |
| `1` | 70 / 183 ms | 3.5 / 3.5 s | 3.5 MB / - |
| `4` | 82 / 208 ms | 3.5 / 3.7 s | 28 MB / 70 MB |

In the Office the models' triangles are nearly all of it, and the settings differ by less than one run from the next. By their
formats `2` takes half the memory of `4`, and `8` twice. (Half of Classic's is its colour, which need take none on a tile-based
card.) The first frame after a switch took longer by about 20 ms (Classic's `1`), 70 to 86 ms (Classic's `4`) and 130 to 160 ms
(Advanced's `4`), less the second time as the driver keeps the shaders; back to `0` or `default` it made nothing.

## Blood round corners (Rust-only)

A blood mark lies flat on the face it hit (a box brush that stands square; on
anything else it faces the way it flew, as before). Where another surface
meets that one inside the picture, the picture folds and goes on at its true
size: down a wall and across the floor (`decal_place` in `passes/effects.rs`).
A surface of another room behind the wall gets none. Scorch marks keep
Python's projection.

## Light from portals (Rust-only; owner, 2026-12-25)

Three options of a portal, all off until ticked, in Classic and Advanced, only in Play (`fio-app::portal_lights`):

* **Rim gives light** (`rim_light`): the rim lights what is around it in the Rim Colour, while the portal is open and in view (its
  picture was drawn in the last frame). No shadows.
* **Light comes through** (`light_through`): the lamps before the other portal shine out of this one, cut to its shape, in their
  colour, with shadows. While the portal is open and near enough to be seen through, looked at or not.
* **Door of light** (`glare`): from `glare_blind` (520) on the portal is nothing but light in its Colour, with a glow about it, and
  shines into the room as a spotlight with shadows; from `glare_clear` (130) in one sees through, and between them the light goes
  smoothly. `glare_left` is how much of it stays from near. While nothing but light is seen the far side is not drawn
  (`View::dazzles`), so from afar such a portal costs less than a plain one. The eyes' getting used to it goes by where the eye
  is, not by time: the same at any frame rate.

The first two each have a strength (`rim_light_strength`, `light_through_strength`; 1) and a reach (`rim_light_reach`, `light_through_reach`; 0: by
the portal's size), and an input for on and one for off (RimLightOn, RimLightOff, LightThroughOn, LightThroughOff; DoorOfLightOn, DoorOfLightOff). The two come and go
over 0.3 seconds. The light through is one spotlight standing for all the lamps there, where the strongest of them is; whether a wall
stands between those lamps and the portal is not asked, and the sun and the sky do not come through. A map without either draws as
before. Python Fio ignores the keys.

## Too big for a portal (Rust-only)

What is held that does not fit a portal's aperture, as it is turned now, sticks
on the frame, still in the hands, and the player cannot go through until they
let go of it, or turn it so that it fits (`Portals::jammed`,
`hold_player_back`). Python drops it at the portal and lets the player go on.

Blood marks, scorches too, tint the surface as it was before any mark (the
frame's copy), so marks upon marks keep the blood's colour; Python multiplies
them, and many together go black. One mark alone looks the same. Wet blood's
reflection finds its hit by halving the last step, darkens by its own mark and
fades at the end of its reach.

## Gore level 3, "Verhoeven" (Rust-only)

Python's level 3 is more and larger marks. Here it also has
(`combat::verhoeven`):

* marks thrown every way, back at the shooter and up at a ceiling too, a pool
  under the victim, far more of both at a kill, and brighter blood;
* blood in the air (`BloodSpurt`): out of both sides of a hit; at a kill a
  burst every way that is soon down (no fountain: owner). A drop's place
  is worked out from the clock, so nothing is stepped. Drops are drawn after
  the sprites, stop at no wall (the world hides them) and are not kept in a
  savegame;
* a monster that a blast kills bursts as well (`Arms::bleed_blasted`); at the
  other levels, as in Python, blasts leave no blood.

At every level a mark is a film of liquid (`blood_film` in `passes/effects.rs`;
Classic and Advanced): the picture says where it lies, noise in world units how
thick, so its edge frays, it has clots and a dried rim, and it goes from clear
red where it is thin to a dark brown where it is deep. Python multiplies the
picture as it is. Which marks there are, where and how many is Python's.

It keeps 384 marks, the other levels 128. Levels 0 to 2 are as they were.
`--blood-demo=0..3` shows a level.

## A GUI that needs a key (Rust-only)

`needs_key` and `key_name` on a GUI face, as on a door. Until the player uses
the screen with that key in hand it shows a lock screen, the key's picture and
"needed", and takes no presses. `OnUnlocked` and `OnLockedUse` fire. Only in
Play: the editor shows the GUI itself.

## An image over a whole GUI (Rust-only)

`ShowGuiImage` (parameter: a texture, e.g. `effects/fire01.gif`) fills a GUI
from edge to edge with an image or a GIF, over everything on it, its lock
screen, border and terminal look too; a GIF starts at its first frame each
time. Nothing on the GUI can be pressed until `HideGuiImage`. Play only: Stop
brings the GUI back as authored.

## A GUI that is off shows a dark screen's picture (Rust-only)

`assets/textures/gui_dark.png` (the owner's): a GUI that is off (`GuiOff`,
`ToggleGui`, or made so), one too far away to be drawn, an image or background
whose file is missing (in its own rectangle), and in Play a face or model
screen with the GUI texture and no GUI. Python fills them with one colour, or
leaves the tool texture.

## Curves in detail

* **Drawing.** One mesh per curve, as `tessellate_patch`, in both renderers,
  Play, the shadow maps, captures and mirrors; the 2D views draw the wire. Only
  the curve that changed and the neighbours whose seam did are made again.
  Seams are looked for with a spatial hash of edge ends rather than against
  every other curve; same joins. 400 cylinders in stacks of ten (release build,
  one run on a busy machine): surfaces 25 ms (Python 248), seams 53 ms the first
  time (105) and 12 ms after (100).
* **Commands.** Every item of the Curves menu, the panel, the right-click menu
  of the outline, the 2D views and the 3D view, a brush's Cylinder / Bevel /
  Mesh row (`[Editor] curve_convert_menu`: buttons, items, icon_items), control
  points and Bend mode. Each is one undo step.
* **showcollision** draws each solid curve's rough mesh.

Differences from Python:

* The panel is a tab of the Properties dock, not laid over it; Float puts it
  in a window over the 3D view. A bend's fields are at its top, and Pipe
  Bender (B) is among its Operations.
* B with a curve seen end-on turns the 2D views' tab to one with the circle.
* A right-click finds the selected brush under the pointer even where a later
  brush (a floor) overlaps it; Python looks at the last brush alone. The 3D
  view offers a selected brush the Cylinder / Bevel / Mesh row too.
* The panel's button turns the control points on by themselves (Esc leaves
  them), without Python's component mode.
* A drag box round control points can start over another brush (in Python it
  selects that brush, so inside a room there was no box); a click there still
  selects it.
* Simple Patch Mesh asks its two sizes in one dialog, not two in a row.
* An edit made during a bend keeps the bend first, as a step of its own, and
  Undo during a bend takes back only the bend (Python mixes the two).
* A command that changes nothing (spacing even rows again) leaves no undo
  step.
* Ctrl(+Shift) with the main row's + and - do what the keypad's do: egui does
  not tell the two apart (where + needs Shift, that is the columns' key).
* Normal and height maps on a curve have a tangent at each vertex that follows
  the surface; Python works it out per pixel. A mirror texture is a plain
  picture on a curve: only a flat face can reflect.
* Decals and face picks land on the drawn surface, not on the curve's box.

## Tool windows open beside the 3D view (Rust-only)

`App::beside_3d` (`window_place.rs`): Surface Inspector, Decal, Visgroups,
Debug Tables, Profiler, Terrain Editor, Logic Graph and Cutscenes open clear
of the 3D view, or over as little of it as the window's size lets them. Not
the GUI Editor (owner's choice), nor dialogs that must be answered, such as
the Logic Wizard.

## The property page and the settings

Deviations from Python (its source is `property_editor.py`,
`effect_editor.py`, `SettingsWindow.py`, `shortcuts.py`):

* **Previews** (mover, door, rotate, shake, explosion) draw the object at a
  runtime pose: the map, its saved state and the undo history are never
  touched. They follow the settings as they are edited, and go on through a
  save or an undo; another selection, or Play, ends them.
* **Leaves flames behind**, the fires' picture, the water's probe, HD Sky and
  Light volume are each one undo step (Python leaves the fires' picture out
  of the undo history). With several waters selected each gets its probe.
* A list shows a value it does not offer as it is (Python shows the default).
* Sliders have their number beside them, to type in.
* **No restart**: UI scale and High DPI scaling are followed at once.
* **Defaults kept** where Python's fallback, for a settings.ini without the
  key, would change what this editor has always done: a plain click in the 3D
  view selects, leaving Play restores the world, a middle drag pans the 2D
  views, High DPI scaling is on. The settings.ini in the repository says the
  same.
* **The Shortcuts section** moves Play / Stop, the next renderer, the System
  Monitor (F3) and the wireframe display (F2), in the editor and in Play; the
  I/O links (F12) in the editor; and Play's console, which the key below
  Escape opens too.
* **Minified maps**: a map kept on one line is saved so again; Save As has a
  box for it (Python: the dialog's file type).
* The disk caches are also held to their limit after a save.

## Going from level to level in Play (Rust-only differences)

`level_change.rs`. A LevelChanger, its `ChangeLevel` and `Trigger` inputs and
the console's `map` read the next level before the open one is touched, so a
level that cannot be gone to leaves Play running, with the reason in the
console. Unsaved edits are kept in the autosave file, as in Python. A level
the generator made and nobody edited is replaced without a question.

What a player holds goes along (owner, 2026-12-26; in Python it stays): the
same Prop with its UUID, its wires and its properties as they are then, in
the same player's hands and as they held it (`fio_sim::carried_over`). It is
there for that Play: Stop takes it out, no map file has it. In a map with a
Prop of that UUID, such as the one it is from, it is that Prop, so that there
is never a second. No `OnDropped` or `OnCarried` is fired. A physics brush
stays behind, and so does what an explosive Prop was hurt so far.

## Weapon pickups are coins unless asked otherwise (Rust-only)

`[Appearance] pickup_style`: with no setting, pickups are spinning coins
(`flat`, "Coins" in Settings); Python's default is Neon. A settings file that
says `neon` keeps Neon.

## Colour, spelt so (Rust-only)

The interface says "colour" throughout (the owner is British). Keys in files
keep Python's spelling, and so do inputs (`SetColor`).

## What rests on a brush that moves goes with it (Rust-only; owner, 2026-12-24)

Python wakes no body for a mover: one asleep on a lift stays where it is and
the lift goes up through it, and one awake is left behind by a train. In Rust
(`fio_physics::soma::aboard`, `rigid::carry`; tests
`fio-sim/tests/movers_carry.rs`):

* A prop_physics (or a brush made one) that rests on a mover, a door, a part
  of a group or a carried or turning model goes with it, up, down, sideways
  and round, and so does what is stacked on it. Asleep, it is carried as it
  lies and sleeps on, unless something is in its way or it stands partly on
  something that stays: then it wakes, and walls and other bodies hold it
  back while the mover goes on. Nothing is thrown: when the mover stops, what
  is on it stops, as the player does.
* What a mover comes into is woken and pushed.
* Parked by Big World, it goes with its mover all the same. What the map or an
  input has hidden stays where it is, parked or not.
* A brush made prop_physics that starts to go wakes what rests on it, though
  that has rested there since Play began or was parked since. How well it
  holds on is friction's matter.
* A load carries nothing: movers and bodies are where the save has them.
* A mover that goes more than 64 units in a step of the bodies (`SetPosition`,
  or a very fast train) was put there: nothing is given its speed. What rests
  on it goes along, as the player does, where nothing is between; else it
  stays, awake, and falls. One that travels while it is hidden carries nothing.
  While a cutscene plays the bodies stand still, but what is on a mover stays
  on it.

* In a Big World a body whose cell nobody has come near is not made yet
  (`fio_sim::approach`). As a mover leaves its authored place, those over it
  are made, and go with it as if they had been there since Play began.

With no body on or against a mover, play is as before to the bit (every map
that ships). Two recordings from Python hold its behaviour and are left as they
are; the tests list the bodies in them that ride, with where they have to be
instead, and compare all the rest to the end:

* `play_inputs`, `stands_on_meshes`: the drum `on_riding` falls on a table
  that rides a lift. In Python it falls asleep at a height of 145 and the
  table goes on through it to 192 and back; here it goes up and down with the
  table, 20.7 over it, and rests 12 ticks sooner. The drum `on_wheel`, on a
  table that turns at 30 degrees a second, turns with it.
* `io_table`, `playing/ridden`: the body `bd` comes down on a train. In Python
  it stays behind at x = 600 and falls to the floor; here it goes along. It
  comes to rest (`OnRest`) sooner, and what that sets off comes as long after
  it as in Python.

## Sections (Rust-only; owner, 2026-12-24)

A section is a brush that is only a box round a part of the map (`is_section`; its name is the section's). What it touches is of it:
brushes by their boxes, a door or a mover by all of its way, things by where they stand. While every section something is of is off,
it is parked: not seen, not solid to players and shots, and at rest. It comes back as it was. Inputs TurnOff, TurnOn and Toggle;
outputs OnTurnedOn and OnTurnedOff. `section_on` (true) is how Play starts. `section_auto` ("Only while a player is inside") switches
it by where the players are, all of them counted, and a cutscene's camera; while nobody is in any such section they stay as they are.

* Logic, player starts, PathNodes, settings and what is wired to a section, by way of logic too, are never parked.
* It works on any map. With the Big World the streaming goes on as it does, and what it has away stays away.
* What moves is of the section it is in: a monster that walks into one that is off is parked there.
* No record is written, and Stop puts all back. A save keeps which sections are on.
* As with what the streaming parks, a loose body that is not of the section still meets the brushes of one that is off.

## Small differences (Rust-only)

* The asset browser's button strip has one size; Python's right-click menu
  for Small and Large is not there.
* A cutscene takes the whole view in split screen.
* While a corner or an edge is dragged in the 2D views, its mark follows it.
* **The launcher** (`fio-app/src/launcher.rs`; Rust only; owner, 2027-01-01):
  Fio started with no arguments asks what for, every time: "Start Editor", or
  under "More options" "Start Multiplayer" (`packages/Multiplayer.fiopak`).
  Nothing is loaded before it is answered. A package played from it, or named
  on the command line, is the game alone: Fio ends when it is left
  (`kiosk.rs`, `alone`), unless F1 went to the editor first.
* **`.fiopak` files are Fio's** (`fio-app/src/associate.rs`; Rust only;
  owner, 2027-01-01): a built Fio tells Windows (`HKCU`, no installer) and
  Linux (the person's own `mime` and `applications` folders) at each start
  what they do not know yet; on a Mac the bundle's `Info.plist` does. The
  extension is not taken from a program that has it. `--edit <file>` opens a
  package in the editor whatever Settings says.
* **The cigarette is smoked** (`fio-app/src/smoking.rs`; owner, 2027-01-01): the fire button held with item slot 4's own picture in hand
  (`custom1HUD.png`, no shooting) brings the hand up to the mouth, and the smoke comes out as it goes down. Two cut-out photographs laid on
  the same cigarette, the one giving way to the other (`assets/sprites/smoking_*.png`). It crackles for as long as the button is held, and the
  longer that is (to six seconds) the more smoke and breath there is (`assets/sounds/smoking_*.ogg`). Breath upon breath becomes fog where it was
  breathed out, which fades in, stays there and slowly goes. That is the match's own (`fio-sim/src/smoke.rs`): every machine has the same, and a
  saved game; clouds that touch flow into one, and there are eight at most. Monsters do not see through thick smoke (`SpatialGrid::sees`,
  `fio-physics/src/smoke.rs`), no more than a person does (`haze.rs`, drawn by the fog volumes' pass at every quality). An item with another picture is held as before.

## Files: maps, packages, loading

* **The file dialog is Fio's own** (`file_dialog.rs`), the same on each system
  (Python: Qt's or the system's). Folders by click, by typing (`~` too), Back
  and Up; places (Fio's maps, My maps, the recent maps' folders, Home, disks);
  a filter by name, hidden files, New Folder; Enter opens or saves. A file to
  be replaced is asked about in the dialog. A folder is listed on a worker.
* **Deviation**: when New, Open or Exit asks and Save is chosen for an untitled
  map, Save As opens and the rest follows once it is saved.
* **Other File...** in every asset list takes a file from anywhere and copies it
  into the project by the rule Python has for the sky alone: nothing is written
  over, the same content is used again, another file of the name gets `_1`.
  **Deviation**: Python refuses a sound, cookie or texture from elsewhere and
  keeps a model's or sprite's path as it is, which no other machine has. A
  model brings its materials and textures, in a folder of its own.
* **Loading** (`loading.rs`): Python's panel and stage names. **Deviations**: the
  map is read on a worker and the window keeps drawing, so there is no blurred
  still picture; no panel for a map read within 0.15 s; keys and clicks wait.
  The last stage, "Refreshing the editor", is on the main thread.
  Every model's GUI screens are now read once for the editor and Play together,
  on all cores; a model with no such material is told by its few material
  lines. Office_1970s.json (12 MB), release build, 4 busy cores, two runs in
  turn: 7.6 and 5.5 s against 12.3 and 7.9 s, of which the window stood still
  2.7 and 2.0 s against 9.7 and 6.5 s.
* **Export**: compressed on all cores (the same file whatever their number),
  with progress and Stop; what deflate cannot shrink is stored. **Deviations**:
  the open map is packed as it is now under its own name (Python:
  `export_temp_...`); images shown by cutscenes and the user's own maps beside
  the open one are packed too; a package over the player's size limit is said
  to be; every warning is in the console, not the first five alone.
* **A played package** is read where it is and ends when another map is opened.
  Its maps come first in a level change, then the project's, then (Rust-only)
  the user's own maps folder. A `.fiopak` on the command line, dropped on the
  window or opened from Finder is played. Plugins a package asks for are named
  and not run: Fio has none in Rust.
* **Debug Tables**' Export, heightmaps and terrain stamps use the same dialog.
* The start-up scan for missing files was read against `missing_scan.py` again:
  a played package's maps and cutscenes and the user's own maps now count.

## A built Fio, and macOS

A built Fio (`--features fio-app/packaged`) writes nothing in its own folder,
so a signed `Fio.app` stays whole and an update loses nothing. Checked by
running one laid out as `Fio.app/Contents/{MacOS,Resources}` from `/` through
Save, Play and quit: no file in it changed.

* Settings, saves, autosaves and logs: the per-user folder, as Python's.
  Saving a map that came with Fio says so and opens Save As in
  `Documents/Fio/maps`, as Python's.
* **Deviation, cutscenes, `.fiogui` files and model collision settings**:
  Python writes these into the install. A built Fio keeps the user's in the
  per-user folder (`fio-format::user_files`), where they are read before the
  shipped ones; a source checkout keeps its own.
* **Deviation, macOS**: the application menu's Quit (Cmd+Q), the Dock's and a
  log-out ask about unsaved changes (`fio-app::platform`), and a map opened
  from Finder or dropped on the Dock icon or the window is opened. The bundle
  must name the document types in `Info.plist` for Finder to offer Fio.
* Shortcuts are Cmd on a Mac as Qt's are, and written so (Shift+Cmd+S); console
  key binds take Cmd for `Ctrl` and Control for `Meta`, as Qt does.
* **Deviation**: a map named on the command line without `--map` is opened.

## The shipped plugins

Python had three. Fio 4 has none, and nothing that hosts one (owner,
2026-12-25): no Plugins menu, no `plugins` folder, no `fio-plugin`.

* **Tidy** became two entities of Fio's own: "Goals and receptacles".
* **Big World** is the entity Big World Settings: `enabled` off makes the
  whole map active; the debug overlay (counts, cells round the player) shows
  when the map's settings ask for it. It is "BigWorld" in the 2D view's right-click menu, and the first there (owner). One a map: a second is refused, from
  the console and by pasting too, and the one there is selected. Its globe is
  not drawn in Play (Python hangs it in the played map); the overlay has no
  Visual Horizon and Terrain Chunks rows and has On Disk.
* **Deathmatch** is gone: its bots, spawns, flags, nodes, settings, maps and
  pictures. A map that has them loads; they are of a type nobody knows, do
  nothing, and are saved as they were.

A file of theirs that a map names is found where it lies now
(`fio_entities::goals::moved_file`). Their property rows have Python's
labels, ranges and help (`fio-app::setting_rows`); a slot's spacing and offset
are three numbers, not a typed text.

* **A cutscene has the 3D view** (`CutsceneState::eye`, `place_camera_of`;
  until 2026-12-23 Play stayed at the player's eye). Its camera moves on
  between ticks, and a cut goes there at once. **Deviation:** a camera on a
  path, or with a "look at", looks where it is meant to; Python draws that
  angle with X and Z changed over.

## Goals and receptacles

A **Goal** is how much of something a player is to do (`fio-sim::goals`). It
counts one of two things (`counts`): what its inputs say, so whatever a map's
wires or a game's code can tell of (lamps lit, foes gone, laps run); or the
Props of its `category` that have been put into **Receptacles**
(`fio-sim::receptacles`). Python's Tidy plugin had the second alone, and
these are what became of it (owner, 2026-12-25).

* Goal: `counts` (`inputs` or `put_away`), `target` (a number, or `all` of the
  Props there are), `category`, `label` and `show_hud` for the line on the
  screen, `achievement` and `achievement_text`, `disabled`. Inputs `Add`,
  `Subtract` (1 if nothing is said), `SetCount`, `SetTarget`, `Reset`,
  `Enable`, `Disable`; outputs `OnProgress` (`3/10`) and `OnComplete`, once
  until its `Reset`.
* Receptacle: `accepts`, `capacity`, `slot_cols`, `slot_spacing`,
  `slot_offset`, `reach`, `rotation`, `disabled`; inputs `Reset`, `Enable`,
  `Disable`; outputs `OnObjectPlaced` (how many) and `OnFull`.
* Prop: `category`; the input `Reset` puts any Prop back where Play began, as
  it stood; the output `OnPutAway`.
* An achievement is given as its goal is reached: a card at the top of the
  view, and a line in `achievements.json` beside `settings.ini`, so that it is
  given once in a game, or in a map that is of none. The console's
  `achievements` lists them; `achievements clear` forgets this game's. A map
  cannot run it. Names are cut to 60 characters and texts to 160, and no more
  than 200 of a game and 2000 in all are kept: maps are anybody's.
* What a goal has counted and that it is done are in a saved game, and never in
  the map.
* Nothing is counted each tick: a goal hears of what is put away and of its
  inputs, and the line is made as one changes (`fio-diff --test tidy`,
  `goals_cost_nothing_while_nothing_changes`).

**A map of Python's Tidy** is converted as it loads
(`fio_entities::goals::from_tidy`): `tidygoal` and `tidyreceptacle` are `goal`
(counting what is put away, labelled "Tidied") and `receptacle`, a Prop's
`tidy_category` is its `category`, its `OnTidied` is `OnPutAway`. Prompt,
hands, places and outputs with their values are Python's tick for tick on
`fixtures/tidy.json`, but for these **deviations**:

* An emptied slot is filled before a new one is begun. (Python counts what is
  in and takes that slot: after one Prop's `Reset`, two lie in one place.)
* The line shows every goal that says so and is on, side by side; Python shows
  the first. One that is done shows for six seconds more and leaves; Python's
  stays, and counts on. With no goal there is no line; Python then counts
  whatever is put away.
* A Prop that can be picked up says so while it is looked at ("Pick up"), in
  the place of the goals' line.
* `OnProgress` is fired by the goals whose count changed; Python fires it for
  all.
* What is put away is turned as the receptacle is, and so are the slots;
  Python has no turned receptacle.
* A category matches whatever the case (Python never counts one with a
  capital).
* What is put away stays so in a saved game.

## The picked object

The console's `pick`: the tip at the top of the view names what is under the
mouse; once picked, the object's I/O wires are drawn over the view with their
words, orange out and blue in (which wires: `diff/python/
emit_pick_wire_fixtures.py`, 5258 on seven maps). A right click gives up.

Deviations: another object may be clicked with the console open; a brush made
a physics Prop hides what is behind it but is not picked (Python calls it a
mover, whose words do nothing to it). `spawn`, `delete`, `connect`,
`disconnect` and the `portal_*` commands work in Play; Stop puts the map back.

The Inspect window (`fio-app::inspect`) shows Python's rows (`diff/python/
emit_inspect_fixtures.py`), read again four times a second in Play too, and
follows its entity by UUID through Stop.

## The console's I/O, the toolbar's room, a Mac's menus (2026-12-22)

* The Debug Console has Play's I/O (its main purpose, says the owner): every
  output that fires and input that runs, from the first `OnPlayerSpawn` on.
  Until now the port's Play kept none (`World::log_io`; the tests and benches
  still keep none). **Rust only**: a line ends with its value and who set it
  off (`button.OnTrigger -> door.Fire = 5 by walker`); a touched volume says
  who came and went; and what did nothing says why (its I/O switched off, no
  such input on that type). Filter Empty also hides `(no connections)`,
  which Python writes and its own filter misses.
* **Rust only** (owner): the tool strip always has every button on screen
  (`toolbar.rs` `Strip::fitted`). The window has a least size; large buttons
  shrink to fit, never below the default size; where default buttons do not fit
  from top to bottom, the strip lies along the top until they do. The setting
  itself is not changed.
* **Rust only** (owner): the Surface Inspector is a toolbar button. Its place in
  the Asset Browser's strip is Texture Lock (`fio-editor::texture_lock`,
  `[Editor] texture_lock`): on, the default, is Python's behaviour to the byte;
  off, moves and resizes (handles, gizmo, arrows, components, `pos`/`size`)
  rewrite each face's mapping so that it stays put in the world. Turning is
  never held; tool faces, curves, and faces that come to lie another way keep
  their own mapping.
* **Rust only** (owner): the window is never narrower than the bottom bar's
  fields, as drawn, and Play at its least width (`toolbar::least_bar`). Play
  fills the bar right of Cull Dist and narrows with the window.
* **Rust only** (owner): the toolbar is six coloured groups with lines between
  (`toolbar.rs` `GROUPS`). New on it: Rotate 90° (Shift: the other way), Drop to
  Floor, Merge, Snap, Isolate, and the level generator (a die) apart from
  Terrain. Vertex, Edge, Face, Room and Hollow moved to the 3D view's strip.
* **Rust only** (owner): right-clicking the toolbar anywhere gives Position (Top,
  Right) and a tick for every button (`Hidden`, `[Display] toolbar_hidden`), and
  Show All. A group with no button left goes, line and all. Buttons come
  and go in 0.26 s (`COME`), the rest sliding; Show All is always in the menu,
  greyed with nothing hidden, so that its rows keep still.
* **Rust only**: a game package also holds a GUI's pictures, files named in a
  wire's parameter, a texture's companion maps, maps reached by a wire's
  `ChangeLevel` parameter or a `map` command, and the user's own folder
  (`user_files`). Assets Fio ships with are left out unless changed
  (`fio_format::shipped`, `shipped.txt`), listed in the manifest's
  `fio_assets`; of the user's own only what is used goes in (Python packs every
  sprite and sound). Full paths in what is packed become the project's own
  (`fio_format::own_paths`). The export window has no Close button, only its X (owner).
  Everything in the played package comes before this Fio's own
  files (`asset_archive::is_own`). Worlds are packed exactly as saved, not
  turned into map version 4 (that lost brush planes); the new file is read back
  whole before it replaces the old; too big is an error; a map file is taken
  once however it is named. `fio-diff/tests/{transfer,transfer_play}.rs`,
  `fio-app/tests/{transfer_worlds,package_edges}.rs`.
* **Rust only** (owner): `.fiopak` is version 4: the ZIP comment `fiopak 4`,
  and `fiopak_version`, `exporter` in `metadata.json`. Fio 4 reads that and
  later, asset packs included (`asset_archive::readable`). Python ignores the mark.
* **Rust only** (owner): the editor says "world" where Python says "level"
  (Load World, WorldChanger; `props::shown_kind`), and new ones are named
  `WorldChanger_<n>`. What maps and wires store (`levelchanger`, `LevelChanger`,
  `ChangeLevel`, `generate_level`) is as in Python, so maps go both ways.
* **Rust only** (owner): Fio opens with no map, unless one is asked for. Play (the
  button, F5, Debug > PLAY) then asks which to open (`play_or_open`).
* **Rust only** (owner): Fio opens in greys with Play alone in colour, bright; after
  3 seconds the colour comes in over 3 (`grey_start.rs`, one pass over the finished
  window, gone afterwards). Opening a map starts that at once; Play ends it. A dialog keeps its
  colours. Not
  when a map or game is asked for on the command line, nor in scripted runs.
* **Rust only** (owner): Big World is always on: a Big World Settings entity is its
  only switch, and it is always in the 2D view's menu. A map with none pays nothing.
* **Rust only** (owner): there is no Plugins menu, and there are no plugins
  ("The shipped plugins"). In the 2D view's menu Goal, Receptacle and Big
  World Settings are with the other Things.
* **Rust only** (owner): a dark strip along the top of the 3D view
  (`view_strip.rs`) has the buttons for the tool or selection: move, rotate,
  scale, vertex, edge, face, Room and Hollow for a brush; which side to keep,
  Cut and Start again for Clip. It lies over the picture, which keeps its size.
* **Rust only**: `fio-editor::arrange`: a quarter turn as seen in the 2D view last
  used, textures and all; a drop by the exact gap between hulls (a brush group as
  one body, entities each alone; out of the floor if sunk in it); a merge of
  brushes that together are one convex shape, keeping the wired one's UUID and
  refusing, with the reason in the console, gaps, curves, special brushes and
  two wired ones. Isolate (`filters.rs`) is of the views alone, never saved.
* **Rust only**: what the Filter menu, a visgroup or the cordon hides is left out
  of the 3D view's sprites, models and decals too, as of the 2D views.
* **Rust only** (owner): the 3D view has no "3D" label, only the keys while flying.
* **Rust only** (owner): Display (Wireframe, Solid Lit, Textured, Overlay) is View >
  Display and Cam is View > Camera, not boxes on the bottom bar.
* **Rust only** (owner): Play is at the bottom bar's right end, not on the
  tool strip (`toolbar.rs` `play_button`); the bar has no message line. What
  Python writes there goes to the Debug Console (`report_status`), a failure as
  a card that brings the console to the front. The
  window is never narrower than the bar needs.
  It is dark until the pointer is on it: it fades to Python's green (Stop's red)
  as a band of light crosses it once, and back.
* macOS: the menus are the system's (`native_menu.rs`), from the one table in
  `menus.rs`. About, Settings and Quit are in the application menu; Services,
  Hide and a Window menu are the system's. The keys are shown there and acted
  on by the window, so typing into a field is never taken for a shortcut.
  `tests/macos_menu.rs` drives it on a real Mac in CI.
* `fio-diff` puts Big World's marker back before it compares a trace (Python
  draws it in Play, this port does not), so both maps are still held to every
  other bit.
* **Rust only** (owner): a flying monster bites whom it touches (`bite_reach`,
  half its sprite's height and 16, at least 96), monsters as well as players,
  for 15, once a second, as a player who flies does (`BITE_DAMAGE`,
  `BITE_INTERVAL`; Python's for twice its damage, at its shots' pace). Python's bite reaches 80 and it holds at 85, so it
  spat from there. A weapon that hurts more is used instead, a rocket never.
  It draws blood (marks, a spurt, the wound on the sprite) and has a sound of
  its own, `bite.wav`; a player's bite likewise.
* **Rust only** (owner): `keeps_off` (0 to 1000, default 0: as Python): a flying
  monster that sees its enemy stays so far away and shoots, and gives way to
  whoever comes nearer than three quarters of it. Test: `a_flyer_that_keeps_off_spits`.
* **Rust only** (owner): a flyer that uses weapons bites besides its shots, on
  a timer of its own (`bite_timer`), as a player does. Test:
  `a_bite_keeps_nobody_from_spitting`.
* **Rust only** (owner): `leads` (0 to 100 %, default 0: as Python): a flying
  monster aims its ball at where its target will be, by the speed it has seen
  (`aims_ahead`). Test: `a_flyer_that_aims_ahead_hits_who_runs`.
* **Rust only** (owner): spit that hits a wall leaves a splat (`Gunfire::splat`),
  drawn by the blood decals' pass with a surface of its own (`spit_slime`); 10 s,
  then 3 s in which it eats itself away; 64 at most, at any gore level. Test:
  `spit_splats_on_what_it_hits`.
* **Rust only** (owner): the pistol, and a flyer's mouth where others have a
  pistol, do 17 (`PISTOL_DAMAGE`): six shots for 100 health. Python's does 25.
* **Rust only** (owner): `shoots_every` on a monster, the seconds from shot to
  shot; Python's 1.5 without it. Below that each takes up to a third longer.
* **Rust only** (owner): an Angel that dies in Play goes in on itself in 0.6 s
  and is not drawn dead. (The editor shows its dead picture.) Only what is
  drawn differs: the monster is dead at once and falls as before.
* **Rust only** (owner): one more human monster: `hazmat`, in an orange
  hazmat suit; and the default human wears a suit of any colour (`tint`, 0-255;
  Suit Colour in the property editor, shown for him only), green until one is
  picked. He is made of the pictures in `human/custom`; those in `human` are
  Python's soldier, not drawn here. He wears that soldier's backpack
  (owner), but a player who looks like him does not (`human/custom/no_pack`); Brute and Hazmat have none. (`custom` was his own variant for a day: a
  map or setting with it opens as Default, bare-headed in white.) `variant1` is
  called Brute in the windows and stored as before. Any human can go without a
  helmet, or wear the soldier's (`helmet` = `variant1`) or the hazmat hood in
  the colour of his suit (`variant2`); the hazmat man always wears his hood
  (owner), whatever a map or setting says. The Brute comes bareheaded.
  The hazmat man has a white suit too (`human/hazmat/white`), worn when he has a
  `tint`; without one he is orange as before. Flying monsters (owner) are one
  white one (`flying/white`, of Python's `variant1` drawing) in their `tint`;
  without one, red or blue by `variant`. The property editor has a Colour for
  them instead of a Variant, and gives a new one charcoal (64, 68, 75).
  Since then their Variant is Flyer or **Angel** (`flying/angel`, owner): one
  picture that always faces who looks, of 16 frames, in any `tint` but for
  its eye. Python's `flying/variant1` is gone: a map that has it opens as the
  plain flyer in blue. **Rust only** as well: a walking player or monster can
  have a flyer's trail (`trail`), a picture above its head (`above`) and shoot
  faster (`fire_scale`; `firing`). Monsters and players are lit where they
  stand, each pixel by itself and by the walls' own rule (dark is dark), unless a monster's `lit_by_world` is false
  (owner; 3.6 draws them bright). What dies sinks into its remains, and an
  Angel goes in on itself and leaves none (`Sinking`, `Imploding`: looks
  only, the body is there at once). A pickup can be of the type `event`,
  which gives nothing, turn as a coin (`coin`, its edge's colour) and count
  down until it is back: every pickup that comes back does, unless its
  `respawn_timer` is false (owner; 3.6 shows nothing). A Prop
  that blew up can come back (`explosive_respawn`, seconds; the input
  `Respawn`), and a saved game keeps how long it has to wait. A thing that is
  hidden in Play is not drawn, whatever it is: Python hid models only.
  Looks only. A picture with the other head is put together as it loads
  (`fio-app::monster_looks`) from the body's and a strip with the head. Fio
  3.6 shows `hazmat` and every colour as the green soldier, and every head as it
  comes. A spawner's Random does not draw `hazmat`, as its choices are Python's.
* **Rust only** (owner): Settings > Appearance chooses who each player is, of
  the same humans, helmets and colours (`[Appearance] character`, `helmet`,
  `suit_colour`, and `p2_` for the second), shown to the other player, in
  mirrors and portals, in Third Person and (from above) in Overhead. Python's
  glasses, with `show_glasses` and `showglasses`, are gone.
  In the window Player 1's choices are marked in orange and Player 2's in
  green, the others are faint, and the chosen character walks (`WALK_FPS`). Player 1 is Hazmat until
  someone chooses (`Look::of_player`), Player 2 the Marine (`<None>` as stored; so called in the Property Editor too).
* **Rust only** (owner): the pictures a map can want in Play (every way each of
  its monsters, those its spawners make and the players may be seen, their
  shots) and its models are loaded before it can be played. First, behind the
  splash at start-up and later behind the "Loading" panel, for a minute at most,
  those the map shows as it opens; then, once it is on the screen, the rest in
  the background (THREADING.md, "Start-up"). Play pressed before those have
  come waits for them behind the panel. With `[Editor] preload_assets` off
  nothing is waited for. Both say
  the step under way, with the count and the last file's name. A picture first
  asked for later (`spawn`, an edit) is a question mark until it has come
  (`textures::LOADING`; it was a white box, and Python draws nothing); a player
  is always drawn as they are.
* **Rust only** (owner): the property editor's Name row is a darker banner.
* **Rust only** (owner): an `id` that is not a UUID (a map written by hand) is
  given one as the map opens in the editor, its connections, visgroups and
  Logic Graph place following, and the Console says so; so is the second of two
  that share one (Python's `_dedupe_loaded_ids`) and one that has none. Both
  are worked out from the map, so they are the same each time it opens. No edit
  changes an `id` (`setprop` refuses it; Python lets it), and none can add an
  object with one already in the map (`fio_world::ids`, `store::hold_id`, `fio-editor/tests/uuids.rs`). A UUID is written one way,
  `8-4-4-4-12` in lower case with dashes (`fio_format::ids::official`): another
  way (Python's `.hex`, on terrains and stamps) is rewritten as the map opens,
  as is every mention of it. A saved game from before is
  read with the same changes (`Mended::follow_save`).
* **UUIDs and I/O, gone over again** (owner: "foundational"; `fio-diff/tests/
  uuids_play.rs`). The World is the only table of UUIDs: Play finds a target
  in it (`EntityIndex::find_by_id`), a visgroup's members too, and what is
  spawned is added to the index alone (`EntityIndex::added`) instead of the
  whole map being read again (25,000 objects, `io_bench`: a wire to a group
  of 50 3.4 ms, now 0.07; a spawn 6.2 ms, now 0.008; a wire by UUID 1.7 us,
  as before). **Rust only**: a relay's `CancelPending` drops
  its own events, not a namesake's; a gate does not count a wire whose UUID is
  another object's; a generated level's objects have UUIDs (Python's are
  `wall_3_4_n`). Mended: a LogicState made in Play held no values; the pieces
  of a cut brush fell out of its visgroup on saving; a record a damaged disk
  file lost was not found in a map whose ids had been put right.
* **Rust only** (owner's art): the Default human from above is the new one
  (sleeves, dark gear, three heads); the walking, firing and dead frames the
  sheet lacked are made from its parts. Hazmat from above is made in the same
  style (orange hood, a slim visor; bald with no helmet).
* **Rust only** (owner): Play's mouse is Deus Ex's: left attacks, and throws what
  is held; right uses, picks up and puts down. The console's `use` does what the
  right button does, so `bind E use` puts it on E too. Prompts show the mouse, or
  the key that is bound (`KeyHud::name_use`): one blank key picture for all, with
  the name written on it and its middle lengthened for a wide one (Python had a
  picture for each of five keys). Help > Keys names it too. What can be taken
  says so ("Pick up") until something has been picked up.
* **Rust only** (owner): Hollow is on a brush's right-click menu in the 2D views.
* **Rust only** (owner): a brush's colour, or a `tint` (console, `SetTint`),
  multiplies its textures (`mapview::texture_tint`); Python draws a textured
  brush in white. The default grey (what Reset writes) is no tint. Mirror and
  nodraw faces are never tinted.
* **Rust only** (owner): one colour picker everywhere: lights, brushes, tints,
  suits, sky, GUI elements, link colours and the Asset Browser's Tint button,
  which has no OK and Cancel: a colour is one undo step as the mouse lets go.
* **Rust only** (owner): in Advanced, sprites and the editor's lines, icons and
  tints do not glow (`passes::NO_BLOOM`: they mark the frame's alpha, and the
  bloom leaves marked pixels out). Their own colours are as before. A rocket's
  glow, fires, explosions and GUI screens still do.

## Edge cases mended (2026-12-22)

Found by a hunt for what breaks the port; each has a test (`edge_*.rs`). In all
of them Python does the worse thing or has the fault too, unless it says so.

* **Rust only**: Save, Undo and Redo in the middle of a drag or a turn end it
  first, as one step (the port's own fault: it stopped the edit, or left a
  change nothing could undo).
* **Rust only**: with more steps made than are kept, undoing them all does not
  make the map look saved.
* **Rust only**: a brush that would be over 10,000,000 units out or large, or
  cover more than 262,144 cells, is refused where it is drawn, moved or
  resized; Save refuses a map that could not be opened again, names the brush
  or entity at fault, and leaves the old file.
* **Rust only**: `settings.ini` in Windows-1252 (Python on Windows writes the
  system's encoding) is read, and written back in it. A file that cannot be
  read is never written over.
* **Rust only**: a floating panel in a window smaller than its title bar stays
  at the edge (the port's own fault: it stopped the program).
* **Rust only**: a wire's delay too small for the clock to tell from none is
  none, so a loop of them meets the loop guard; the game stood still.
* **Rust only**: a light whose radius is over 128 of Big World's cells is
  always live, not filed in every cell it reaches (memory ran out).
* **Rust only**: Big World where Python goes wrong
  (`fio-sim/tests/big_world_edges.rs`, `streaming/play.rs`):
  * a mover, door or physics brush is filed where it is, not where it was
    authored: a train is there for who rides it, and one that comes from far
    away is seen and solid, with its group;
  * a parked thing that is moved (the console, a script, its mover, a light's
    path, a cutscene, a save that is loaded) comes in where it is put, and a
    brush moved or resized in Play is filed again;
  * a light that I/O makes reach further is lit where it reaches (it is never
    filed for less again, so a flicker costs nothing); a negative radius or
    none files it in its own cell;
  * the other side of a portal, or wherever a script or the console puts a
    player, is live in that tick; Python has it a tick later, the floor too;
  * the world is live round a cutscene's camera as well while it plays. The
    game is stopped then, so nothing there acts;
  * of several Big World entities the first that is enabled counts, not the
    first; a radius of 0, below 0 or no number is the default;
  * explosives are told apart when one goes and another comes in one step.
  A room seen through a portal from further than its radius is still empty
  until the player is through.
* **Rust only**: a save's player over 10,000,000 units out, or faster than
  1,000,000 units a second, keeps the map's place or no speed.
* **Rust only**: Subtract leaves locked brushes, and says so with the angled
  ones. What Subtract, Hollow and Make Room cut keeps its hiding, brush group
  and visgroups in every piece, and the first piece is the brush still: its
  UUID, its name (Python: `wall_left`) and its connections, so that wires from
  and to it work.
* **Rust only**: a curve or a clip brush is refused as a cutter: loading its
  map took that away again.
* **Rust only**: Make Room puts at most 32 lights along a side, further apart in
  a room over 32,768 units wide.
* **Rust only**: top-level keys of a map this build does not know are kept when
  it is saved.
* **Rust only**: an entity with no type is no part of the scene, as in Python
  (which means to skip it), but the editor writes it back, after the others,
  where Python loses it.
* **Rust only**: an OBJ's coordinate that is no finite number is 0;
  simplifying the model for collision stopped at one.

## Wires that reach any object (Rust-only; owner, 2026-12-23)

All approved by the owner as generic additions. A map that uses none of them
plays as before.

* **Console**: every command that takes an entity's name takes its UUID.
  `setprop` keeps a number a number when the value there is one (Python writes
  text). `setpos <entity> <place>` moves any entity but a brush; `walkto
  <monster> <place>` is new. A place is an entity, `!player` or `x y z`.
* **LogicCommand**: the word `!activator` in a command is whoever began the
  chain: a UUID, or `!player` (`!player2`), put in when the line is queued.
* **`OnSpawn`** has the new entity's UUID as its value, through `{value}` only:
  a blank parameter stays blank, so old wires do as they did.
* **Spawner**: `target_node` may be any named entity, a UUID, `!activator` or
  `!player`; a PathNode of the name comes first, as before.
* **LogicState** holds 100 keys unless its Capacity says (owner, 23 Dec; Python
  25). A map that gives a Capacity keeps it.
* **LogicState**: live keys (`fio-sim::live_values`): `sees:`, `distance:`,
  `ground`, `fits:`, `nearest:`, `prop:`, for `Compare`, `TestValue` and
  `GetValue`, only when no such key is stored.
* **`give`, `hurt`, `angle`, `each`** (`fio-app::console_each`): what a pickup,
  a hurt trigger or a shot would do, to the player or a monster (`hurt` blames
  nobody); a turn to the right by so many degrees, or to face an entity; and a command on every
  object of a type or tag colour, one undo step in the editor.
* **`take`, `push`, `respawn`, `clone`** (the same file): `give` undone, never
  more than there is; a speed added to a player, to a monster along the ground
  (its knockback) or to a Soma body, whatever its mass; back to life and place,
  keeping what a player carries; and a copy as the original began this Play
  (in the editor: its own Clone). `respawn` takes the place of
  `monster_revive`, whose name still runs it, where the monster fell.
* **`speed`, `sound`, `pause`** (the same file): `world_speed` makes the ticks
  come sooner or later and changes none of them; `Player::speed_scale` and a
  monster's `speed_scale` multiply the walking speed (1: Python's, bit for
  bit); a Speaker's request with no Speaker, whose file a `.fiopak` takes
  (`package::command_sounds`); and the pause menu.
* **`walk_to`** (a monster's property, `fio-ai::patrol`): a straight line with
  the patrol's own steps, before a patrol and after a fight; arrival is within
  24 units of a spot or PathNode (which fires `OnMonsterArrived`), 96 of
  anything else. No pathfinding.
* **Checked against Python**: every recorded session still agrees, but for the
  value `OnSpawn` has now, which the comparisons allow for (`io_table.rs`,
  `gui_screens.rs`), and two tooltips (`io_registry.rs`).

## Navigation (Rust only)

`fio-nav` (documents, routes, checks, recorder), `fio-ai/src/nav.rs` (monsters following), `fio-sim/src/nav.rs`
(Play: wires, recording, saves), `fio-editor/src/{navigation,paths}.rs` (edits with undo), `fio-app/src/nav_*.rs`
(tab, bar, drawing, guide, Play's display).

* One file per map, `navigation/<map>.json`: meshes, nodes and links, each with a UUID. Its file is never written by Play. A map
  without one plays bit for bit as before.
* Orders say where, a mesh how: a route is looked for only when the straight way is blocked; at most 8 monsters look
  for one in a tick, over at most 20,000 nodes; a search not finished goes on in the next. From 2,000 nodes the graph
  is rebuilt after a switch every nodes/2000 ticks at most (30). Counted in nodes and ticks, never in time. A door or lift that is stuck is left alone for about 20 s, then tried again.
* **Heat map** (`fio-nav/src/heat.rs`; a mesh's `learns`, off by default): every fourth monsters' tick, whoever walked and
  is now well past the middle of a link from the node they were last at makes it warmer by one; past 2,000 at a node all
  are halved. Counts only add up, so the order and the threads make no difference. No route changes for it: it is for maps and games to
  ask (`heat`, `busiest:<n>`); a flyer is told of the flyers' meshes, who walks of the others, and no mesh nobody went by is the busiest. A player who flies counts. In saves; after Play it is in the open map's navigation, unsaved and no undo step.
* **Straying** (`fio-ai/src/nav/stray.rs`; a monster's `strays`, 0 to 100, 0 by default): now and then it goes a stretch of its own over
  floor it can walk, and then looks for its way again. Drawn with `fio-dice` from its UUID and the tick: the same with any number of threads.
  A monster without it goes bit for bit as before.
* **Jumping** (`fio-ai/src/jump.rs`; a monster's `jumps`, 0 to 100 percent, 0 by default; 15, 40 and 65 for Multiplayer's bots): a walker
  hops with a player's `JUMP_STRENGTH`, as fast as it runs, the way it is going. Every 48 ticks in a fight, seldomer on its way, and, whatever
  the percentage, when it gets nowhere, then also aside. The whole jump is tried out first. From its slot and the tick; saves have it.
* **Other ways than the shortest** (`fio-nav/src/apart.rs`, `fio-ai/src/nav/detours.rs`; a monster's `detours`, 0 to 100 percent, 0 by default,
  50 for Multiplayer's bots): on a trip of 1,500 units or more it draws one of at most four ways that are no more than so much longer than the
  shortest and lead for 40 % or more through ground 400 units from the others, each as often as the third power of how short it is. It
  keeps to it until it is there, is stuck, or has not gone there for 40 seconds; saves have it. From its UUID, the tick and its place. Not on
  meshes of over 1,000 nodes. A monster without it goes bit for bit as before.
* A lift is waited for where the way on to it is free on that floor (`Scene::boards`), so not behind its shaft's wall. Who is put
  elsewhere while waiting for one or riding it (a bot that died) looks anew from there (`PUT_ELSEWHERE` in `fio-ai/src/nav.rs`).
* The Scene Hierarchy's section **NavMesh** has every mesh of the open map (`Item::Mesh`); a double click opens the Navigation tab with it.
* Two kinds of mesh, walkers and flyers (`fio-nav/src/kinds.rs`); a map gets those it has monsters for or that were asked for. "Humans" in
  a file is read as walkers; "small creatures" with nodes still works and is not offered.
* **Movers** have one description, `fio-nav/src/movers.rs` (`Service`): stops, what sends it where (wires followed through relays, timers, gates and
  doors), and where one stands to press that. Scout, suggestions, the tab, routes and monsters all read it. Riding what runs by itself is for all;
  pressing is a monster's `calls_lifts`, off by default, on for Multiplayer's bots. Left alone after 25 s; not called away from a rider.
* **The scout** (`scout.rs`) keeps clear of the box of each solid model that stays put (`Scene::furnish`, given by
  `fio-sim/src/model_collision.rs`); what can be pushed is left out. What it did not reach, and why: `missed.rs`. That looks at brushes under
  ordinary gravity only, not at terrain.
* **A scout is watched after it is back** (`fio-nav/src/replay.rs`, `fio-app/src/nav_watch.rs`): its mesh is put in at once, and then its way over
  that mesh is shown, new ground first, 25 s at most. A lift it rides is drawn where it takes it, with its brush group and Lights
  (`preview::Carried`, a `MoverRuntime` as a mover's preview is): the World is never written. Props, decals and doors of the lift stay.
  Who is seen is drawn by `nav_draw_one` alone. Nothing of it at Play.
* **A map without a mesh** gets one while it is played (`fio-nav/src/scouted.rs`, `PlaySession::{nav_order, give_meshes}`, `fio-app/src/nav_itself.rs`).
  The same map gives the same mesh, UUIDs too; the tick it comes at is an input to the play, like a key, and a save has the mesh. With
  no window, and with `--ticks`, it is there before the first tick; benches have none. The mark `scouted` goes with a promotion or an edit by
  hand; `stamp` is a hash of what is solid, for making it anew. At most 75,000 places, and no map of over 60,000 objects.
* **Not getting on** (`fio-ai/src/nav.rs`): one that goes straight and has not got on for 0.6 s goes by the nodes; one on its way to a node tries
  another after 1.5 s; one that has walked for 3 s without leaving a place 128 wide walks in a circle and stops going straight there. It slides
  along a wall that is not quite along its way, climbs stairs steeper than its shoulders are wide, does not go straight over a gap wider than 20
  that it would fall into, and minds no debris. A flyer goes over what lies too low for its middle.
* **Flyers' nodes** have `air`, the radius of open air round them (640 at most): a flyer cuts corners in it, and strays in it.
* **Gravity volumes**: a node keeps the way up it is for; routes, bots and lifts work in that frame (`turn.rs`).
* Not done: scouts drawn as monsters, platforms that never stop, turntables. The recorder does not link jumps:
  monsters cannot.
* No tests: paged worlds (nor their heat), investigating by mesh, routes over terrain, portals that move. One that flies and finds its slanted way barred tries along it, then up or down to where the way on is free, then the nearest place beside it with a free way up; and going straight at its goal it keeps going as long as it gets on, though a corner comes in and out of sight.

## A game's own code (Rust only)

* It is called at the end of every tick: first what happened, in order, then `tick`. Its commands are held to what a
  LogicCommand may run. A save keeps its state (up to 16 MB).
* The interpreter does not exist until an installed game asks for it.
* Unsaved work is kept (`autosave_ui.rs`) before such a game is played.
* A package may be played in a person's own map: `map <file> with <kit>` (`guest_map.rs`) puts what a map of the package has into it as
  it is read, and an empty data file `maps.txt` is read with the names of the maps there are.

## What files and maps may do (Rust only)

* A file that asks for absurd amounts is refused, not tried: the limits are in the [wiki](https://github.com/ViciousSquid/Fio/wiki/Map-format-(.json)). Pictures go
  through `fio-sim/src/pictures.rs`, sounds through `fio-audio/src/library.rs`.
* A path or link out of the project is not followed, but for `assets`, `maps`, `cutscenes` and `navigation` themselves.
* Every console command is in `MAP_MAY` or `USER_ONLY` (`fio-logic/src/commands.rs`). View settings a map changes are
  put back at Stop (`view_hold.rs`).

## Dice and random numbers (Rust only; owner, 2026-12-25)

* `fio-dice` is the engine's own source of chance: a generator that starts from a seed, dice in words, whole and broken random
  numbers, picks by weight, shuffles and the odds of a roll. Python has none of it; the way dice are written comes from MiniWind.
* `LogicDice` (`logic_dice`) rolls for a map by its inputs and answers by its outputs; it keeps its last 50 results. A LogicState
  reads them as `dice:NAME`, `dice:NAME:5` and `dice:NAME:highest|lowest|sum|average|count`.
* The same tumbling dice are drawn over the game, in the console, in the Dice window and on a GUI (an Image whose picture is `@dice`).
* Every roll and every random number a map or a person asks for is told in the console, whatever is kept silent about its result.
  Not told: the engine's own picks (monsters, spread of shots, the level generator, new ids) and a game's code's `random()`.
* The seed is 1234 unless the Player Start gives another or asks for a fresh one at each Play. Map logic and hand rolls have a run
  of numbers each, so typing `dice` in the console does not change what the map rolls next. A saved game goes on where it was.
* Not there: keeping the highest of several dice, and dice that roll again on their best side.

## LogicSwap (Rust only; owner, 2026-12-28)

* `logic_swap` owns the list of what may change and into what (`fio_logic::swap`); Play reads it, nothing is worked out per frame.
* A Prop that is carried or turning keeps the collision it had when its model is swapped. A model that would overlap something is not used.
* "Only when nobody's looking" looks along straight lines from each player. What shows a target in a mirror or through a portal is not thought of.
* An object's `variations` stay as they are, beside it.
* Its page has the Asset Browser's room too, as Navigation has, with one Expand/Shrink for both (`App::wide_page`, `[Layout]`); from 640 across it stands in
  columns that scroll by themselves (`swap_ui::columns`).

## Cables while editing (Rust only; owner, 2026-12-28)

* `FACE_FLAGS` and `FACE_CABLE` (`mapview.rs`): in the editor's 3D view bunting is as bright as its picture, and a dark cable light grey. The shader
  goes by whether it is Play, so nothing is made again when Play starts, and Play looks as it did.

## Barrels

The Oil Barrel's looks are Rust's own (`fio-entities::prop`): Blue, Orange, Avocado, Black, White (tinted by the Prop's colour), and Red for those that explode and only those; Python's grey one is shown Blue. The preset weighs 190 kg (Python: 20) and is 70 high (Python: 65.18). Textures are made from CC0 photographs of Poly Haven (rusty_metal_03/04/05, rust_coarse_01, green_metal_rust).

* A physics object dropped, thrown or struck at more than 450 units a second is damaged, and at 950 goes off at once.
  Impact damage, unticked, stops it.

## Brushes that are only seen (Rust only)

* `no_collision` counts on a brush too: nothing collides with it, shots included (`classify.rs` `is_only_seen`).
* What is seen through an open portal is live in a Big World, and its lamps count among a view's nearest.

## Streaming and far models (Rust only, 2026-12-25)

* A LightVolume is filed in every cell its box reaches (the circle round it, and the 16 units it fades over), parked hidden and not
  disabled, and has no tier, as a Light. Python files it in the one cell of its middle, so a hall it lights went dark while the hall
  was live and in view. Python is gone, so what was recorded of its Play on such a map is
  recorded again as Rust's: `tests/diff/portable_digests.json` (2026-12-25), by their own
  `FIO_DIFF_BLESS=1`. With Python's filing the old digest of Office_1970s held at `9b5ab32`, so nothing else of that work moved the
  simulation. The same recording takes in what "Relays, logic gates and timers are never drawn in Play" (`35013b37`) changed of
  `class_bits` on five maps, and with it the digest of Lift_1970s_Test, which were not recorded when it went in. The trace's
  fixtures are still Python's own: where a component now reads 0 or 1, the ratchet no longer watches it on that map.
* The light grid is 48 cells by 8 layers over the lights of an ordinary reach (Python's: 32 by 4 over every light's reach); the
  pixels are the same. Classic's soft shadow reads 8 of its 20 taps where those agree, which a few pixels in a million show
  (STATUS.md, "What a pixel pays for").
* Glass with a Roughness is frosted (STATUS.md, "Frosted glass"). Python's was blurred by at most 4 pixels and showed the sharp
  picture through it. Roughness 0 is as Python's.
* A Spotlight's shadow map is drawn only where its cone falls, from what is in the cone (Python's: all six faces, from everything
  within its radius); no pixel differs, since nothing reads the rest (STATUS.md, "What a pixel pays for").
* The lamps that get a shadow map are picked once for a picture, the eight nearest the player or where the player stands to what a
  portal on the screen shows (Python's: each view the eight nearest its own camera, so their maps were drawn again for every view
  of every frame; STATUS.md, "What a pixel pays for").
* A Spotlight is listed in the light grid's cells by its cone (Python's, and Rust's before: by the box round its radius); no
  pixel differs, since beside its cone it adds nothing.
* A curve may be shader Glass, and is drawn as curved glass, both sides of its one sheet (STATUS.md, "Curved glass"). Python's
  curves could have no shader: its loader took one off, and so did Rust's until 2026-12-25.
* The shaders take 512 lights where Python's took 128, or 256 or 128 on a card that binds no more (STATUS.md, "512 lights at
  once"). Settings > Advanced has a line that tells how many, which Python's had not.
* A model far off is drawn with fewer triangles (`passes/models.rs`, `FAR`): its corners moved to the first met in a cell of a 64th
  of its radius from 7 radii of its sphere away, of a 24th from 18.5, where that leaves less than half or saves 1,000 triangles; a
  model of 3,000 triangles or more has one of a 128th from 3.5 as well. (In a picture 1,700 high; nearer in a lower one.) In a lamp's shadow map by its
  distance from the lamp. Rows that fade are drawn whole. Of a 1,230 x 714 picture at the office's start 0.1 % of the pixels differ.
* A lamp's shadow map is drawn again in the parts a change shows in; faces nobody is near enough to see by wait; a lamp whose light
  ends far from the player has a smaller map (half from 512 units, a quarter from 1,536); a model under a texel across in a map is
  left out of it; a model that moves less than 0.05 units is as it was to the lamps (STATUS.md, "Lamps' shadow maps, drawn in parts").
- **The death camera** (`watching.rs`, `deathcam <killer> | <text>`; Rust only): the killer is followed from behind at once, DEAD and the text fade after 3 s and the killer's name after 8 s; a click is the game's (Mouse1). `damage_numbers` (`hurt_numbers.rs`: three lines at most, 2 s) and `alert_marks` are off and on by default; Multiplayer sets both.
- **The curtain** (`curtain.rs`; Rust only): a package played alone shows the splash on black until its own menu (**Escape opens it**) is up, for 20 s at most; without such a menu there is none.
- **Spectating** (`watching.rs`, `spectate <who> ...`; Rust only): a camera in the eyes of a monster, or behind it with the player's third-person distances, instead of the player's own; the HUD reads that monster's stock. The game's code says who. The one looked through is left out of the picture.
- **always_run** (`PlaySession::always_run`; Rust only, off): Shift turned about. **Rockets** (Rust only, owner): the blast is 300 far with force 750 (160 and 500 in 3.6); a monster fires one from as far as its blast.
- **Corpses remain** (Settings > Play Modes, on; Rust only): whoever comes back to life in Play leaves their body where it fell, 250 at most (100 at Low, `Knob::Bodies`), drawn alone (`Sprites::leave`): nothing in the simulation or a saved game knows of them. Loading a game clears them.
- **LogicState: Persistent** (Rust only, owner): its store is kept in `persistence/<UUID>.json` from session to session, in every world of its game by the store's name (STATUS.md, "Persistence"). LogicStates of one store name have the same values at every moment, not only as Play begins.
