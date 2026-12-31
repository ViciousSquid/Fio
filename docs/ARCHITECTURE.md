# Fio — architecture

A native Rust successor to Fio 3.6, which was written in Python. That Python
was the **behavioural specification** until it was deleted from this branch
(2026-12-24); the `.py` files named here and in the code's comments are in
`5c9c59b3`. Nothing is compared with it any more (2026-12-26): the tests hold Fio to
what is written in them and to recordings of its own. PARITY.md has what was ported and what differs.

## Core idea preserved

> The map is the program. The editor is the engine.

There is one `World`. The editor mutates it; Play runs the simulation on the
same `World`; the renderer reads tables published from it. There is no export
or bake step, and no separate "game" representation.

```
          fio-format (load/save/.fiopak)
                     │
                     ▼
fio-geometry ──► fio-world  ◄──── edit ──── fio-editor (UI, undo)
                     │  ▲
           publish   │  │ simulate (fixed tick)
                     ▼  │
                 fio-sim ── fio-logic (LogicState, I/O, gates, timers)
                     │   └─ fio-physics (player, collision, rigid)
                     ▼
          fio-render (contract) ─► fio-app's renderer
```

## Crates

| Crate | Responsibility | Python reference |
|---|---|---|
| `fio-json` | JSON with Python `json` parity: ordered keys, int/float, NaN, byte-identical `dumps` | stdlib `json` |
| `fio-math` | `DVec3` (f64), `Vec3` (f32), `Aabb`, `DMat3`, `Mat4`, `Plane` | numpy, PyGLM |
| `fio-format` | Map document model, validation, version migration, `.fiopak` (ZIP) read/write, `.fiosave` | `engine/level_validation.py`, `engine/fiopak.py`, `editor/editor_state.py` (load/save), `engine/brush_placement.py` (MAP_VERSION), `engine/savegame.py` |
| `fio-geometry` | Convex brushes from planes, windings, box planes, clipping, hulls, transforms, collision meshes, UV axes, face materials | `engine/brush_geometry.py`, `engine/brush_faces.py`, `engine/brush_placement.py`, `engine/brush_kinds.py`, `engine/patch_geometry.py` |
| `fio-logic` | LogicState values and stores, Entity I/O connections, dispatch queue with delays, relays/gates/timers/counters | `editor/state_values.py`, `editor/things.py` (LogicState), `editor/io_system.py`, `editor/io_handlers.py`, `engine/logic_timing.py`, `engine/logic_triggers.py` |
| `fio-world` | The live world: brush store + entity store as SoA tables, stable ids, change journal, spatial grid, render/entity table publication | `engine/render_table.py`, `engine/entity_table.py`, `engine/change_journal.py`, `engine/spatial*.py`, `editor/things.py` |
| `fio-physics` | Player movement (Quake-2 rules), brush collision, rigid bodies | `engine/player.py`, `engine/physics/*` |
| `fio-sim` | Fixed-timestep logic thread: movers, doors, monsters, triggers, portals, session | `engine/logic_*.py`, `engine/mover_table.py`, `engine/monster_*.py` |
| `fio-render` | Renderer contract | `engine/renderer/**` |
| `fio-editor` | Editor model, GPU/UI-free: selection, undo/redo, grid, gestures, placement, clipboard, save — all through the one `World` | `editor/editor_state.py`, `editor/main_window.py`, `editor/view_2d.py`, `editor/placement.py`, `editor/component_edit.py` |
| `fio-app` | Desktop editor (egui UI, wgpu views, Play in place) and player; Android planned | `main.py`, `editor/`, `player/` |
| `fio-diff` | Differential-testing harness against the Python reference | `tools/trace_play.py` |

Dependency direction is strictly downward in the table above; no cycles.

## Conventions

* **Data-oriented.** Hot, homogeneous data lives in struct-of-arrays tables
  (`Vec<f32>`/`Vec<DVec3>` columns, a row per brush/entity) with version
  counters so unchanged rows are not republished. Authored, irregular data
  (arbitrary brush keys, entity properties) stays in an ordered property bag
  (`fio_json::Map`) so unknown keys round-trip losslessly.
* **Lossless compatibility.** Loading then saving a map with no edits must
  produce the same JSON value. Unknown keys are preserved. Version migrations
  mirror the Python exactly (`MAP_VERSION = 5`, `CANONICAL_MAP_VERSION = 4`).
* **Precision.** `f64` wherever the Python uses Python floats / float64
  NumPy; `f32` where it uses PyGLM `vec3` or float32 arrays.
* **No unnecessary dependencies.** `std` first. Accepted so far: none outside
  the workspace. Expected later: `miniz_oxide` (deflate for `.fiopak`), a GPU
  API (`wgpu`) and a windowing layer (`winit`) for rendering/apps. Anything
  else needs a stated reason in the crate's `Cargo.toml`.
* **Parallelism.** `fio_par`'s pool over rows for bulk table work;
  the simulation tick is deterministic regardless of thread count.
* **Target engine (owner, 2026-12-15).** Not Python turned into Rust: an
  engine where the **editor, the simulation and the renderer operate
  independently**, and **geometry, physics and AI exploit multiple cores
  deterministically**. Concretely:
  1. *Independent.* Each runs on its own thread and owns its own state. The
     simulation thread owns the authoritative World (in Edit and in Play);
     the editor reads published snapshots and changes the World only by
     commands applied between ticks (undo/redo are commands too); the
     renderer thread consumes published render tables and the camera and
     never touches the World. None waits on another: a slow frame does not
     slow the tick, a long solve does not freeze the UI.
  2. *Deterministic.* The World after N ticks with the same inputs is
     bit-identical on 1 core or 64: parallel work splits by row, each row's
     result depends only on its inputs, and results merge in row order
     (floating-point sums included). Every parallel stage has a test that
     runs it serial and parallel and compares bits.
  3. *Cheap to go parallel.* A persistent worker pool (no thread spawned
     per call), with a size threshold below which a stage runs inline, so
     tick-rate work can use it when the load is there and pays nothing when
     it is not.
  4. *Soma on cores (from Gustafsson, "Parallelizing the physics solver",
     BSC 2025).* Soma's contact solve is Jacobi, not Gauss-Seidel: every
     contact in a pass reads the same velocities and the impulses are
     summed per body afterwards (scaled by `SHARE_POWER`). So it needs no
     graph colouring: a pass is two parallel loops, contacts then bodies,
     each body summing its contacts in contact order (bit-identical to the
     serial sum). Contact generation (bodies against the grid, pairs) has
     no dependencies at all and goes first. Fio's loads are small (tens to
     hundreds of awake props; Python's loop beats NumPy below 80
     contacts) while a sleeping worker takes tens of microseconds to wake,
     so the solve stays inline below a measured contact count; the 20
     passes of 2 loops are 40 barriers a step, which is where wake latency
     would show. Order: the port bit-exact first, then a timeline
     profiler, then contact generation on the pool, then parallel passes
     above the threshold, then (only if the timeline shows gaps between
     loops) workers kept spinning for the length of a solve.
     The profiler is `fio-prof` (std only; puffin_egui needs an older
     egui): `fio_prof::scope!("name")` spans per thread, `fio_par`'s
     workers named after the stage that handed them work, drawn by
     Debug > Profiler. Instrumented: the UI frame, tessellation, the render
     thread, the World owner's work, the Play tick's stages, monster AI.
  Where it stands is tracked in STATUS.md; the steps below are the order.
  The 2026-12-21 threading audit (measurements, findings, next steps) is
  THREADING.md.
  Done: one owner thread for the World in Edit and Play (the editor acts
  only by commands); worker pool; background texture decode with logical
  texture ids; render thread; on the pool: brush meshes and outlines,
  model bounds at Play start, texture headers, monster AI (nearest enemy),
  ground rays and wall-overlap batches.
* **Do less work, rather than the same work faster (owner, 2026-12-24).**
  Fio's first rule: do not revisit what has not changed, work out twice what
  is still right, or copy what can be read in place. Results stay the same to
  the last bit. What each store holds, why it is shaped as it is and what is
  left to do is in DATA_LAYOUT.md.
* **No two objects ever share a UUID: a hard rule (owner, 2026-12-24).** "It
  must be impossible." The World keeps it, whoever adds or writes an object:
  one that comes with an id another has is given one of its own
  (`World::own_id`), and an object's id never changes (`store::hold_id`). A map
  that breaks the rule is put right as it opens (`fio_world::ids::mend`),
  terrains included. What is no object may have an object's id, to find it by:
  a terrain's paint, a cutscene's list of its actors. Code may take it that an id leads to one
  object, and need not look for a second.
* **No reaching back: a hard rule, engine-wide (owner, 2026-12-24).** "There
  is never any reason to reach back and examine." What a tick or a frame needs
  is in dense tables, written once when the thing changes. A stage reads its
  table and the list of what changed or is awake. It does not open a record,
  look a key up by name, or go over rows that have not changed, to find out
  whether there is something to do. This holds in the simulation, the physics,
  the renderer and the editor.
  * With nothing changed, what a stage looks at does not grow with the map,
    but for the loops listed as below. That is tested by counting.
  * A loop that breaks this is mended, or shown by measurement to be the
    faster way (below). Measuring also says which to mend first.
  * It covers the loops that were there before the rule as well as new ones.
    One that remains is listed in DATA_LAYOUT.md by name: what it goes over,
    what it was measured to cost, and why it stays. A plain loop over a dense
    column can be the better way: for a small N, or where keeping a list costs
    more than the loop. That is a good reason when both ways were measured;
    say up to what N it holds. "It looks cheap" is not one.
  * The World stays the one authority: a derived table has one writer and a
    check against a rebuild.
* **Rust improvements are pre-approved (owner, 2026-12-21).** Python will
  be deprecated entirely. Any optimisation or correction that makes the
  Rust version better is approved in advance, including ones that change
  a result where Python's behaviour is a defect (example: Python lets a
  GUI screen be aimed at through a wall in maps under 16 collision
  brushes; Rust does not). No need to ask first: do it, keep it
  deterministic, and list it as a deviation in the PARITY row and STATUS
  so the differential tests know what differs and why.
* **Nothing loaded twice (owner, 2026-12-21).** Nothing is loaded or worked
  out, thrown away, and then loaded or worked out again. What is derived
  from the map or the assets (a model's meshes, a brush's collider) is
  kept, by whoever needs it next, until its source changes, and handed
  from the editor to Play and back rather than rebuilt. Where Python does
  a piece of work (at Play start, say) is not a reason to do it there:
  work goes where it costs least. Its guard is the invalidation: a kept
  value is current by the World's change journal or the file's stamp, and
  a test edits at random and compares the kept result with a fresh one.
  Done so far: the collision grid's per-brush data
  (`fio_physics::grid_prep`), the models' collision data
  (`fio_sim::model_cache`) and the models' files, parsed once for drawing
  and collision (`fio_sim::model_file`); THREADING.md.
* **Threads (no GIL).** Python runs a logic thread, a 30 Hz
  `MonsterAIThread` and the Qt/render thread over one World behind locks,
  taking turns on the GIL. Rust gives each piece of state one owner per
  phase instead of shared locks:
  1. The World has one owner thread (`fio_sim::runner::Owner`, used by
     `fio-app/src/owner.rs`), in both modes. Play: the editor (which owns
     the World) and the session move to it for the frame's ticks and back
     at the next frame, which publishes from them (journals, entity table,
     sprites) before handing them over again. Edit: the UI reads the World
     while it builds a frame and queues `fio_editor::Command`s (undo and
     redo included); after the UI the editor and the commands move to the
     owner, which applies them while the UI thread tessellates and takes the
     renderer back, and they return before the scene sync, so an edit is
     drawn in the frame that made it. What each command did comes back as an
     `Outcome` (the status line). Menus, Save, Open, F5 and quit take the
     state home first and apply what is still queued, in order. While the
     mouse is free in Play (menus and dialogs can act) the ticks run in the
     frame instead.
  2. Monster AI keeps Python's 30 Hz schedule as a step of the tick, not a
     competing thread; within a tick, row work (monster thinking, physics
     broadphase) splits across cores with scoped threads and merges in a
     fixed order, so results do not depend on the core count.
  3. No locks on hot paths: hand-offs are buffer swaps and queues.
  4. Kept from Python, because they are not GIL workarounds: column tables,
     change journals and "read only what changed". In Rust they matter for
     memory bandwidth and cache, and a published table that only its owner
     writes is what makes the thread hand-off free.
  5. Dropped from Python: the AI thread, locks around the World, and the
     caches that only existed because Python was slow to recompute (each
     is reviewed when its code is ported; a cache is kept only where
     invalidating it is cheaper than recomputing).
  6. Where the cores go: map load (parse, brush solve and triangulation per
     brush, texture decode — already parallel), big edits (CSG over many
     brushes), monster thinking and physics broadphase per tick, BigWorld
     chunk building on background workers, shadow/light data when lights
     change, asset browser thumbnails. The UI thread never waits on a file,
     a decode or a solve.
  7. Input latency: mouse look is applied to the camera on the render
     thread at once; the tick only consumes the accumulated turn, so the
     view never lags a tick behind the mouse.
  8. One moment is drawn. The camera is drawn between the last two ticks, by
     the unspent part of a tick, and so is all that moves
     (`fio_sim::motion`, the one table of it): brushes and what they carry,
     monsters, physics bodies, projectiles, lights, decals, portals, fires.
     What stands on a moving brush is drawn from where the brush is *drawn*,
     and what a player holds from that player's drawn eye. The simulation
     does not know of it; only what moved in its last step has a row. A new
     pass that draws something that moves takes its place from there
     (`PlaySession::drawn_runtime`, `Motion::things`), not from the World;
     and which brushes are drawn elsewhere than at its last frame it is told
     (`MoverRuntime::moved_since`, by `fio_physics::inputs::Following`), so
     it asks no other.
* **Fit the machine (owner, 2026-12-24).** What may take much memory asks what
  there is. Textures have one budget, worked out once at start from the kind of
  graphics card and the memory it draws from (`fio-app/src/texture_budget.rs`):
  4 GB for the map's where that can be spared, about 700 MB on a computer with
  4 GB and integrated graphics. Past it the largest textures are drawn a step
  smaller; none is left out. The table, what each system tells and what is
  estimated: DATA_LAYOUT.md, "The textures' memory".
* **One place knows the machine (owner, 2026-12-24):** `fio-app/src/machine.rs`
  says whether it is a low-power one, and why, by the model of the processor (on
  ARM) and of the graphics Fio draws with, never by a maker's name: an SQ3 is, an
  M1 or a Snapdragon X Elite is not. Its two tables take a row for another model;
  one that is in neither goes by the kind of card and the memory, and the reason
  says so. Asked once; before the graphics are open the processor alone answers.
  `FIO_ARM_MODE` forces it, a saved setting is never changed by it, and shadows
  are not its business: they are on until the user switches them off.
* **Errors.** Validation errors carry the Python's message text so tests can
  compare them.
* **Tooling hazard.** When writing Rust test fixtures, do not put literal
  backslash-u escape sequences (backslash, `u`, four hex digits) in source
  text: some editing tools decode them. Build such strings at runtime, e.g.
  `"%u00e9".replace('%', "\\")`.

## One renderer, two ways of lighting

Since 2026-12-28 there is one renderer (owner: "get rid of the Classic renderer
altogether but give its scaling abilities to Advanced, so that there is only
one renderer, but it can detect and scale down"). What it draws is one table of
settings, filled in by four levels of quality (`graphics.rs`, `quality.rs`;
GRAPHICS.md). **Simple** and **full lighting** are a row of that table. They
are what the renderers Classic and Advanced were, and in names and comments of
the code, and below, Classic means the one and Advanced the other.

The two are kept apart in the code for the weakest cards' sake: a machine at
Low has nothing of full lighting on its card.


A rule (owner, 2026-12-24): "Make Classic independent. Do not construct the
Advanced pipeline unless it is selected and supported. A failure to initialise
Advanced should never prevent Classic from starting." "Make GPU limits
capability-driven. Do not request limits that exceed what the adapter actually
supports. Reduce or disable features where necessary." "The Classic renderer is
designed for integrated graphics/low performance GPUs." "Advanced does not need
to carry the baggage of burden of running on low power GPUs." "Never disable
shadows."

What it comes to in `fio-app`:

* **`Gfx` is Classic.** All that is Advanced's alone (its WGSL, pipelines,
  layouts, frame targets, noise and environment textures, material maps, sun
  map) is in `advanced::Advanced`, the `Both`s of the passes
  (`ScenePass::advanced`) and `Shadows::sun`. None of it exists before
  `Gfx::set_lighting(Lighting::Full)`; a test counts what the card holds.
  New code of Advanced's goes there, never into `Gfx::make` or a pass's `new`.
* **Classic binds what Classic uses.** The two have their own lights' group
  (`light_layout`) and their own WGSL: `wgsl_for` leaves out of Classic's the
  entry points with `_hd` in their names and what stands between `//#advanced`
  and `//#both`. Textures a shader reads at once, of the 16 a basic card has:

  | | Classic | was | Advanced |
  |---|---|---|---|
  | any shader (brush textures 6, shadow maps, cookies, the frame's copy and depth) | 10 | 14 | 15 |
  | models | 10 | 20 | 21 |
  | the world's surfaces | 10 | 14 | 21 |
  | GUI screens, mirrors, portals, placed decals | 11 | 15 | 16 |
  | terrain | 11 | 16 | 17 |
  | the sky | 12 | 16 | 17 |
  | the sky with moving clouds (without the lights' group) | 9 | 9 | 9 |
  | lit fog | 13 | 17 | 18 |
  | fires, explosions, blood | 15 | 19 | 20 |
  | water | 16 | 20 | 21 |

  Of storage buffers a shader reads four at the most, which is the least
  Vulkan and WebGPU promise. (A terrain read five until 2026-12-28.) The tests
  of full lighting run on a card limited to four.
* **A limit is asked for as the lesser of what is wanted and what the card
  has** (`card::asked`, over the whole of `wgpu::Limits`), with no least value.
  What Classic does with less is one table, on `card::Classic`, with one line
  in the log. The shadows are not in it: with fewer layers fewer lights have a
  map at a time, the nearest, and a map is no wider than the card's pictures.
* **Advanced's needs are one table**, `card::ADVANCED` (and the picture formats
  beside it). A card that lacks one is not offered it:
  `quality::full_here()` says so, and why, to whoever offers it. Advanced
  has no lesser variants and no fallbacks inside it. Classic is the fallback.
* **Whatever stops Advanced, Classic goes on**, with one plain message, and the
  saved setting is not written. While Advanced is made, all it asks of the card
  is asked in error scopes (`later::asked`, `later::Device::checked`), Classic
  draws, and Advanced draws only when its pipelines are all there (but those
  for `antialiasing` 2, 4 or 8, which each renderer makes as it first draws
  so). Once it
  draws, what goes wrong is noted by the card's callbacks (`gfx::Trouble`), and
  the graphics are made again with Classic (`App::graphics_again`), as they are
  when the card is lost. The world, the editor and Play are not touched.
  `FIO_ADVANCED_FAILS=limit|feature|shader|pipeline|memory|lost|"lost later"`
  brings each about.
* **No graphics at all** ends Fio with a message in a window that needs no
  card (`App::no_graphics`), unsaved work kept.

What Classic does over the whole of a frame, in order; there is nothing else.
Each line but the first and the last is there only when what it is for is.

| Step | For | Reads | Writes |
|---|---|---|---|
| The view's pass: cleared, the world, the passes by stage | always | | colour, depth |
| The sky (one triangle, where the depth is still clear) | a sky picture, moving clouds | its cube maps, the clouds' noise | colour |
| The pass ended and begun again, its depth kept (no copy) | decals, explosions, particles; fog volumes and water in view | | |
| A copy of the colour before the decals | blood and scorches, a portal's shimmer | colour | the copy |
| ... before the effects | wet patches | colour | the copy |
| ... before the haze | heat haze, an explosion's | colour | the copy |
| ... before the water | water in view | colour | the copy |
| ... before the glass | glass in view | colour | the copy |
| The samples made one a pixel: the colour as its pass ends, the depth by one triangle | `antialiasing` 2, 4 or 8 | the samples | colour, depth |
| The sky cycle's tint (one triangle) | a sky cycle with a tint | | colour, multiplied |
| The edge filter (one triangle) | `antialiasing 1` | the picture | the picture |
| Drops on the lens: a copy, then one triangle | Play, water on the lens | colour | colour |
| A mirror's or portal's view: all of the above, only the part that shows | one in view | | its own picture |
| A probe's picture: five small views and one triangle, once | a map with a reflection probe *and water* | | its own picture |
| The interface, with the view as a picture in it | always | the view | the window |

A copy is made again only if something drew since the last one
(`passes::Plan`). Taken out 2026-12-24, the pictures the same: the splits and
copies for water, glass and fog of which nothing is in view (one box each, kept
with their rows, against the view's sides), and the probes' pictures where
nothing in Classic shows them.

## World streaming is core; BigWorld is the switch

In Python, world streaming is the shipped `bigworld` plugin. In Rust it is
part of the engine: Fio 4 has no plugins (owner, 2026-12-25).

* **The switch.** A map streams when it contains a `BigWorld` entity
  (type `bigworld`) whose `enabled` field is set; its fields
  (`plugins/bigworld/config.py::FIELDS`: radii, persistent types, terrain
  fill, ...) are the configuration. No entity: `Streaming::start` and
  `edit_view` return `None` and nothing else runs. The class is registered by
  `Registry::core` (`fio-entities/src/core.rs::streaming_switch_class`), with
  Python's fields, defaults and order.
* **The name.** Python calls the entity `BigWorldSettings`. Rust calls it
  `BigWorld` (owner decision). `Registry::from_dict` migrates a legacy
  `bigworldsettings` record on load and Rust saves `bigworld`; nothing else
  about the record changes. Shipped maps keep the old name on disk.
* **Play** (`fio-sim/src/streaming.rs`, after `plugins/bigworld/manager.py`,
  `session.py`, `tiers.py`). At Play start every non-persistent brush and
  thing is filed into 512-unit cells and parked, then the cells within the
  activation radius of the player are activated; objects spanning several cells
  are reference counted. Afterwards a tick costs one cell comparison until the player
  crosses a cell border; a crossing costs the cells entering and leaving the
  radius and the objects in them. What is parked at the start is not set up
  either (`fio-sim/src/approach.rs`): physics bodies, and the collision of
  scenery that is made from its model's file, wait in lists by cell and are
  made as a player (or a cutscene's camera) comes near, a few a tick, before
  their cell is switched on; what is brought in some other way (a portal's far
  side, a thing put beside the player) is made on that tick. Which are made in
  a tick follows from where everything is, never from time taken. Parked is a flag of the object's column
  (`World::park_brushes`, `park_things`; `BrushStore::hidden`,
  `ThingStore::is_off` say what comes of it), and its cell's tier (near,
  active, distant, dormant) is a column too: no record is written, so a
  record says what the map says and Stop has nothing of it to put back. The
  journal is told `VISIBILITY` alone, when it hides or shows something.
  What moves is filed again where it is (`streaming/play.rs`), told by who
  knows: the mover table's list of what it moved (its rows give the box, no
  record is read), the brush journal, and the thing journal's `WHILE_PARKED`
  (what was written while it was parked). A resident thing that walked is
  filed at the next crossing, as in Python. The cells follow the players, and
  a cutscene's camera while it plays.
  Monsters go by the tier (`fio-ai::pace`): near ones
  step every AI step, active ones every second, distant ones every sixth,
  with the time they are owed; dormant ones are not read.
* **A match on several machines** (`fio-sim/src/together.rs`; an experiment).
  The world is one on all of them, so what is parked is too: the cells follow
  every player, and every bot of a team (`PlaySession::find_bots`, at most 32),
  by the match's shared state alone. What one machine shows is its own matter:
  `streaming/bubble.rs` works out which of the live cells are round its own
  player and eye, and `Scene::sync_bubble` neither makes nor draws what is
  live for the others alone, the way the view filters leave things out; the
  world is not told. Each machine keeps the far records on its own disk as in
  any Play: a record that is late is waited for, so no speed shows. One is
  away only when it is far from everybody.
* **A match played alone** keeps its bots alive in the same way, and draws all
  that is live. There a bot is a monster with a team that the game's running
  code has given `careful_fire`, as Multiplayer does with each of its bots. The
  monsters with a team on a map played by itself are parked as ever.
* **Edit** (`fio-sim/src/streaming/editor.rs`). The editor holds the whole map
  and streams it as Play does, by the same `Streaming`, round the 3D view's
  camera (View > Camera > Editor > Streaming; "Off (Whole world)" stops it).
  What an edit made, moved or removed is filed again as the journals name it
  (`Streaming::edited`). Parked objects are out of the 3D view, its lights and
  its shadows; the 2D views, saving, exporting and undo have them all. Play
  starts from the whole world and streams it itself. A map with no Big World
  Settings has none of it, for a compare a frame.
* **Python's Edit** (`streaming::edit_view`, after
  `plugins/bigworld/editor_streaming.py::EditorCellStream.local_data`): only
  the records resident around the PlayerStart, in file order, for the frames
  recorded from Python that `fio-diff` compares.
* **Terrain** (`fio-sim/src/terrain.rs`, after `engine/terrain.py`). The
  procedural height function (NumPy-seeded Perlin tables, biome features,
  sculpt offsets, CSG cutters) answers the player's ground queries through
  `fio_physics::Terrain`. `terrain_fill` + `terrain_infinite` on the switch
  widen its bounds as Python's `set_world_extent` does.
* **Drawn terrain** (`fio-sim/src/terrain/table.rs`, `fio-app/src/terrain.rs`,
  `passes/terrain.rs`). `Ground` holds the chunks of every terrain and says
  what is due (`Job`); `build` makes a job from immutable data on any thread;
  `Ground::store` takes it in. Each product has an id never used again, and
  the renderer uploads the ids it has not seen. `Ground::adopt` is how an edit
  arrives: it compares the terrains with those it holds and marks the chunks
  that differ. The editor and Play share one parsed `TerrainSet`
  (`TerrainSet::shared`), so F5 and Stop mark nothing.

## The figures Fio shows

The System Monitor (F3) is where they are defined; whoever else shows one shows
the same. Each is measured where the thing happens, in a frame that reached the
window (owner, 2026-12-24: "the reliable source of truth for the information it
displays").

**One frame.** All that is written in the opened panel is of one frame. A frame
is measured five times a second (`sysmon::Monitor`): chosen before it is drawn,
its figures noted as it is presented, shown together when the card has told its
part, one to three frames later. Nobody waits for the card. What is not known is a dash:
until the first set after the panel is opened, and after another map, Play's
start or stop, another renderer, a pause and its end. The graph alone moves
with every frame.

**The picture in the window.** A frame draws a view again only when it changed,
and shows the picture it has of the others. Passes, draws, triangles and brushes
are those that made the pictures the frame shows, and of the interface over
them. Where the view moves or anything in it does, all of it was drawn in that
very frame; while nothing does, in the editor or in Play, the panel tells of the
last drawing of each view, not of a frame that only repaints the interface.

| Figure | What it is | Where it is counted |
|---|---|---|
| FPS | Frames that the window presented in the last second, up to and with this one. In the first second, and where a frame takes longer than one: by the time between them | `present_stats::Rate`, as `Gfx::frame` has presented |
| ms | 1000 / FPS: the mean frame time over that second | the same |
| graph | The last sixty frames, each at the time since the one before it | the same (`PresentStats::times`) |
| TPS | Ticks that Play ran in that second, dated by the frame that first shows them; 0 while paused and out of Play | the same `Rate`, of the session's tick number |
| Brushes | `a / b`: brushes of which the card was given a triangle in the main 3D view itself (not in its mirrors, portals and shadow maps), of all that the World has, hidden ones too. The culling keeps or leaves 64 triangles at a time, so a brush out of view that shares them with one in view is drawn, and counts. One whose faces are all nodraw is given to the card, which throws it away | the culling's own draws, read back, over `cull::BrushChunks`; glass, water, fog, trigger, gravity and clip brushes by their passes (`drawn::brushes`) |
| Culled | The brushes not drawn, in a hundred: 100 (b - a) / b | the two numbers above |
| Tris | Triangles that draw commands gave the card: the views, their mirrors and portals, shadow maps, full-screen passes, the interface. Instances count each; those of no size (a table's filler) and those a shader throws away count; lines do not | `drawn.rs` as the draw is recorded; what the culling left: its draws, read back |
| Things | Things that the World has, but its lights: hidden, dead and parked ones too, as `b` of Brushes | `ThingStore::len`, less the lights |
| Lights | `a / b`: Lights and LightVolumes that are on and whose reach comes into the main 3D view, of all that the World has, hidden ones too. In view is exact (the reach's ball or box and the view's solid touch, within the view distance); a wall between is not looked at. The renderer takes 128 lights, and no more can be in view. Emissive decals, brushes and screens, Effects, rockets, what water casts and the sun shine too but are no light things: they are in neither number | `Gfx::count_lit`, over the packed light rows (`in_view.rs`); `ThingStore::count_of` |
| Shadows | One for each pair of a light in view (`a` of Lights) that has a shadow map and an object, brush or model, that casts and is within its reach; and in Advanced one for each object that the sun's shadow map draws. At most eight lights have a map at a time, the nearest. None with shadows off or in Wireframe. The sun reaches everything, so all its casters count, also those beyond its map in a world wider than 18,000 units | the shadow pass: each map keeps the number with its list of casters, as they come and go (`shadow_maps::Drawn::shadows`); the sun's are the lengths of the tables it draws |
| Passes | Render passes begun, one that only clears too. Compute passes and copies are none, nor those that wgpu begins of its own to clear a new texture | `drawn.rs` as the pass is begun |
| GPU mem | Who tells depends on the API, and the line and its tooltip say which (`gpu_memory.rs`). Vulkan, DX12: `a / b`, Fio's own count: what its buffers and textures have, of what was taken from the driver to put them in. Upload and read-back buffers too, which a card of its own has in the computer's memory; not the window's own images, pipelines, the driver's needs or other programs. Metal: `a`, the driver's count of all that this program has of the card, with "shared" where the card has no memory of its own (Apple's chips): then it is part of the computer's, and no total is claimed. OpenGL tells nothing: the line is then "Textures", Fio's own count of those alone | wgpu's allocator; `MTLDevice.currentAllocatedSize`; `Textures::held` |

**A rest is no frame.** The editor draws when something happens. The first
frame after a quarter of a second in which nothing was to be drawn begins the
FPS and the graph anew; until the next one the FPS is not known.

**Every pass and draw is counted.** They go through `drawn::Begin` and
`drawn::Draw` (`begin_counted`, `draw_list`, `draw_strip`, `draw_lines`,
`draw_list_indexed`, `draw_written`, `draw_culled`), egui's through
`drawn::draw_ui`; a test reads the source for one that does not. The count is a
few additions and always on (about 20 ns a draw), but for the interface's
meshes, which only a measured frame goes over; and only that copies the
culling's draws (16 bytes a chunk) for reading. Measured on a map of 20,001
brushes (lavapipe, 2026-12-24): 0.19 ms a measured frame, 0.12 of them the
allocator's report; 1 ms a second with the panel open, about 1 us a frame with
it shut.

**Nothing is gone over to be counted.** `BrushChunks` is kept as the triangle
table is written: for each chunk how many brushes begin in it and whether one
goes on into it from the chunk before. Reading an answer is one walk over the
chunks, the table the card itself culls by.

**The FPS is said in one place.** While the 3D view has its FPS counter
(`App::fps_counter_shows`: `show_fps`, and in Play once there is a camera) the
opened panel leaves the FPS out; the frame time and TPS stay. The counter is
painted over a panel that was moved there.

**One count of textures.** `Textures::held` (the budget's places,
`texture_budget.rs`) is what Settings > Advanced, `--frames` and the monitor's
"Textures" line say. The memory that is taken in all is another figure, and
`gpu_memory.rs` alone reads it.

**Who else shows them.** The FPS counter shows the panel's number while the
panel is open, else the same count taken anew five times a second.
`r_presentation` reports on the last 1200 frames, not the last second, so its
fps differs. Debug Tables (window and export) shows the measured draws and
triangles; the export draws the views once more to count them. `--frames`
prints the last 3D view's own passes and draws. `--bench` prints the triangles
in the scene's table and `--bench-suite` milliseconds of work: neither is a
frame that was presented. Terrain's Edit panel counts one terrain's chunks in view for
whoever shapes it, on the CPU and not of a frame.

## Matches over the network

Every machine has the whole world and runs the same ticks (`fio-sim/src/together.rs`). What goes to and fro is what each
player does. The host makes a **frame** of everybody's for each tick, and all machines run the frames in order, bots and
monsters included. A match, and each new beginning in it, starts from one save of the host's, the host too.

- **Loose things are told of besides** (`together_bodies.rs`). A frame also says how some of the host's moving bodies are
  before its tick: place, turn, speed, spin, and whether they rest and on what. All machines, the host too, go on from
  exactly those numbers. At most 6 bodies are in a frame, each again after 4 ticks at the earliest, whoever waited longest
  first. One that comes to rest is told of once more. That is up to 23 KB/s for each guest, plus what is repeated, and
  nothing where nothing moves. A line with 2.2 KB of frames still to come gets none until it has caught up.
- **Worlds are compared** once a second by `digest`, in six parts. Where only `bodies` differ, the host tells of all its
  bodies, one after the other, and the match goes on. Where anything else does, all begin again from the host's world; the
  fourth time in three minutes the guest is out.
- **What must hold:** a tick may ask for nothing that is this machine's own: not the clock, not whose eyes it is seen
  through, not a file that the others may not have, not what another thread has done by now.

## Verification

1. **Each crate's own tests**, in its `tests` folder and beside the code, with what is expected written in the test.
2. **Every shipped map** is loaded, checked, and written back the same, byte for byte (`fio-json/tests/corpus.rs`).
3. **Plays** (`fio-diff`): maps are played with set input and compared with Fio's own recordings in `tests/diff`, or with a second
   play that must come out the same: saved and loaded, streamed, or on other threads. `portable_digests.json` holds on every
   system. When a result is meant to change, record it again and read the difference before committing it:

   ```bash
   FIO_DIFF_BLESS=1 cargo test -p fio-diff
   ```

4. **Rules on the code**: `fio-math/tests/portable_calls.rs` (deterministic maths), `fio-sim/tests/no_reaching_back.rs` (what a
   tick may look at), `fio-app/src/frame_count_tests.rs` (what a frame may do).

## Status

See `STATUS.md`.
