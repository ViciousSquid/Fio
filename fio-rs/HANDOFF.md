# Handoff: Fio 4.0 Rust rewrite

Last updated 2026-12-21. Start a new session here. The other docs hold the
detail:

* `ARCHITECTURE.md`: crate layout and design rules.
* `PARITY.md`: each Python feature, its Rust home, done/partial/missing, and
  every deliberate deviation.
* `STATUS.md`: a dated log of what each piece of work did and how it was
  tested (newest at the end).
* `THREADING.md`: the multithreading audit, F5 (Play start) costs, and the
  caches.

## The project

The Python Fio (3.5/3.6, in `/engine`, `/editor`, `/tests`) is being
rewritten in Rust under `fio-rs/`, on branch `4.0-RUST-REWRITE` of
`vicioussquid/fio`. Develop and push on that branch only.

## Owner's standing rules

* **Python is the oracle** and the definitive implementation. Exact 1:1 is
  not required where a change improves the Rust version.
* **Rust improvements are pre-approved** (2026-12-21): "Python will
  eventually be totally deprecated so any Rust optimisations I will
  approve." Record each deviation in PARITY.md (and STATUS.md) as Rust-only.
* **Do not run CI yet.** Every commit subject ends with `[skip ci]`.
* **Never load something and throw the result away to load it again.**
  Cache and reuse instead (see the model cache, placed-mesh cache and the
  editor-kept collision grid in THREADING.md).
* **All of the new Rust Fio is multithreaded** (fio-par, rayon). Soma, the
  physics, uses one core, and one helper from 500 awake bodies. Results must not depend
  on the core count.
* **Deterministic maths:** simulation crates call `fio_math::det::*`, not
  platform `sin`/`atan2`/`powi` and so on, so Windows, macOS and Linux agree
  bit for bit. `fio-math/tests/portable_calls.rs` enforces this, test code
  included.
* **Console font controls** are intentionally not ported.
* **Games:** build original content only.

## Conventions

* Commit message trailer:
  ```
  Co-Authored-By: <the session's own attribution line>
  Claude-Session: <this session's url>
  ```
* Push with `git push -u origin 4.0-RUST-REWRITE`, retrying with backoff on
  network errors.
* **rustfmt:** format only files that were already rustfmt-clean, in stdin
  mode (`rustfmt --edition 2021 < f > tmp && cp tmp f`). Given a path,
  rustfmt recurses into modules and reformats unrelated files. fio-app and
  several other files are *not* rustfmt-formatted: match their style by hand.
* **Build** with `CARGO_PROFILE_DEV_DEBUG=0` to save disk. `target/debug`
  can reach about 30 GB; deleting it is the fix when the disk fills.
* **Parallel agents:** use `isolation: worktree`, with no push from the
  agent. Merge their branches yourself, then remove the worktree and branch.
  `.claude/` is in `.git/info/exclude`.

## Tests

```bash
cd fio-rs && CARGO_PROFILE_DEV_DEBUG=0 cargo test -q --workspace --no-fail-fast
```
Portable maths: about 1529 tests, all passing at handoff.

```bash
cd fio-rs && CARGO_PROFILE_DEV_DEBUG=0 cargo test -q --no-fail-fast -p fio-diff --features fio-diff/platform-libm --test trace --test soma_play --test soma_step --test portal_cases --test savegame -- --include-ignored
```
Python differential tests with platform libm. Do **not** include the
`portable` digest test in this run: it holds only for portable maths, and
fails under platform-libm by design.

* **Python fixtures:** emitters are `fio-rs/diff/python/emit_*.py`, run as
  `PYTHONHASHSEED=0 QT_QPA_PLATFORM=offscreen python3 fio-rs/diff/python/emit_X.py`
  from the repo root. Outputs go to `fio-rs/diff/fixtures`; tests are in
  `crates/fio-diff/tests`. A fresh container needs `pip install PyQt5
  pygame-ce numpy`, and PyGLM and PyOpenGL for the savegame emitter. Building fio-app or fio-audio there needs
  `apt-get install libasound2-dev`; the headless app needs `xvfb`.
* **F5 profile:**
  ```bash
  FIO_PROF=1 FIO_PRESSES=14 cargo test -p fio-app --test load_cost play_big_map -- --nocapture
  ```
  Also takes `FIO_PROF_DEPTH`, `FIO_PREWARM`, `FIO_MAP` and
  `RAYON_NUM_THREADS`.
* **Seeing the real app headless:**
  ```bash
  xvfb-run -a -s "-screen 0 1280x800x24" fio-rs/target/debug/fio-app --map maps/X.json [--play] --frames 40 --screenshot out.ppm
  ```
  `--view-shot` captures the 3D view only. `--renderer Classic|Advanced`,
  `--console`, `--play-console` and `--camera` also exist.

## Crates (short)

| Crate | What it holds |
| --- | --- |
| fio-json | The JSON `Value` type |
| fio-format | Map and level files; legacy mass ×20 → kg |
| fio-entities | Entity classes and their defaults |
| fio-world | `World` and map loading |
| fio-geometry | Brushes and CSG |
| fio-physics | Soma, the physics engine |
| fio-ai | Monsters |
| fio-sim | The Play session: props, pickups, portals, terrain, combat, I/O |
| fio-editor | Editor operations |
| fio-app | egui/wgpu app: renderer, console, forms |
| fio-diff | Python parity tests |
| fio-par | Parallel helpers |
| fio-prof | Named timing scopes |
| fio-math | Portable deterministic maths |

## Recently done (this session, newest last)

* **Shared caches:**
  * Model cache, kept across the editor and Play.
  * Editor-kept collision grid, copied at F5.
  * Placed-mesh cache (`fio-sim/src/placed_cache.rs`).
  * F5 stages named in fio_prof.
* **The "4-thread F5 slowdown"** was measurement noise (THREADING.md).
* **Agent lanes merged:**
  * GUI screens (`gui_screens` test).
  * Monster gravity (`fio-ai/src/gravity.rs`).
  * Terrain (`fio-sim/src/terrain/*`).
  * Click gate (`PlaySession::click`).
  * Portal simulation (`portal_cases`).
  * Portal rendering (`portal_views.rs`, `portal_gfx.rs`; edge shimmer
    Feather/Rim/Pulse).
* **Throwing a held body by click** (Rust-only):
  * Speed is `throw_speed(mass) = min(700, 450 * sqrt(8 / kg))`, so a 2 kg
    body goes 700, 20 kg 285, 199 kg 90.
  * The `soma_play_throw` fixture's emitter patches Python's throw to match.
* **Carryable physics brushes** (Rust-only, "a prop_physics is a
  prop_physics"):
  * Physics brushes have `carry_enabled` and the other carry settings.
    `Pickups::held` is an `ObjectRef` (Prop or brush).
  * New physics brushes default to carryable. Old maps without the key are
    not carryable.
  * Not yet: brush bodies through portals, and OnCarried/OnDropped I/O for
    brushes.
* **Fixed a portal bug:** brush bodies were reported to portals as
  `NO_THING`, and `row_of(NO_THING)` returned the first brush row. Brush
  bodies are now left out of portal candidates, and `row_of(NO_THING)` is
  `None`.
* **Debug Console toasts:**
  * `Entry::Toast`, `ToastLevel` with Python's `TOAST_STYLES` colours, and a
    ×N count for repeats within 2 s.
  * The new toast "Soma: Object X has no mass (defaulting to 20KG)" fires at
    map load (`LoadReport::massless` → `Editor::load_notices`) and in Play
    (`PropPhysics::take_notices`).
  * Fade, copy and close buttons: 2026-12-21 (below).

* **F5's serial stages and Stop** (THREADING.md, last section): streaming's
  start, entity index and scenery on every core, `.fiopak` indexes shared by
  the process, Stop moving records back. Warm F5 175 -> 119 ms, Stop 91 -> 47
  ms on Office_1970s.
* **Soma on several cores** (THREADING.md, last section): a broad phase for
  piles; one core, and one helper core from 500 awake bodies (owner's choice)
  for pairs, world contacts and solver. Same bits on any core count.
  `fio_par::team` keeps helpers awake through many short stages: use it for
  such work, not the pool.

* **Debug Console finished but for absent subsystems** (STATUS.md, last
  section): toast fade / copy / close, entity links, the filter column, 12
  more command names, `pick`'s words. `console_tools.rs` holds the new
  commands; `console_text.rs` the words, colours and fades.

* **Savegames** (STATUS.md; PARITY.md, "Savegames in detail"):
  `PlaySession::capture_save` / `restore_save` (`fio-sim/src/savegame.rs`),
  `fio_format::savegame::{with_mode, plan}`, and the app's side in
  `savegame_ui.rs` (a thread for the files, the console's commands, the pause
  menu's slots). When something new keeps state in Play, add it there: to
  Python's keys if Python has it, else to `runtime.rust`. After a change to
  what is written, make the fixtures again (the commands are at the top of
  `emit_savegame_fixtures.py`).

* **Terrain is drawn** in both renderers, in the editor and Play (STATUS.md;
  ARCHITECTURE.md, "Drawn terrain"). For the Terrain Editor:
  change the terrain records in the World and the view follows, rebuilding the
  chunks that differ (`Ground::adopt`); nothing else has to be told.
  `emit_terrain_mesh_fixtures.py` writes its fixture and `capture_view.py`
  takes `--camera` and `--no-grid`.
* **Big World from the disk, and per-cell saves** (STATUS.md, last section;
  PARITY.md, "Disk streaming in detail"): `fio-sim/src/streaming/paging.rs`
  and `page_store.rs`. In Play on a streamed map a far object's record may be
  a stub: `world.brushes.is_away(row)`. New code run in a tick that reads
  records of parked objects, a new brush key that makes a brush more than a
  shape, or a new way for one object to name another has to be looked at with
  `Paging::may_go` in mind; `fio-diff/tests/disk_streaming.rs` compares both
  modes (`FIO_MAPS=a.json,b.json ... --ignored given_maps` for other maps), and
  `keep_in_memory` on the entity rules paging out as a cause. Code outside the
  tick calls `App::whole_world` first. Per-cell save fixtures:
  `emit_bigworld_save_fixtures.py` (commands at its top).
* **Cameras** (first person, Third Person, Overhead; `cam 1|2|3`), soldiers
  that walk, monsters seen from above.
* **Mirrors** (`tools/mirror`, Rust-only; `mirror_views.rs`, `mirror_gfx.rs`).
  A pass that reads the frame's depth must use `Camera::cut_depth`: a mirror's
  and a portal's views have a slanted near plane.
* **Monsters and physics brushes through portals**, cutscene fights.
* **Blood round corners; a held body too big for a portal sticks** (Rust-only).
* **Surface Inspector, Decal tool, placed decals, Autocaulk.**
* **GUI Editor** (and split-flap boards that turn, with their clatter),
  **Terrain Editor, Logic Graph, Logic Wizard, Cutscene Wizard.**
* **A GUI can need a key**; **tool windows open beside the 3D view**: a new
  tool window takes its place from `App::beside_3d` (not the GUI Editor);
  **gore level 3** (PARITY.md, at the end; all Rust-only).

## Next candidates

1. **F5 (Play start), what is left** of about 120 ms warm: writing the
   parked records ~21 ms (memory-bound), props ~17-20 ms (two serial passes
   over every thing in `PropPhysics::start_with`), props prepare and gameplay
   start ~7 ms each.
2. **Soma, what is left** at 1,000 bodies: writing the poses back
   (`PropPhysics::apply`, on the World's thread), separation, rest and the
   shapes' points, all still on one core.
3. **Procedural Map Generator** (opens beside the 3D view), HD Readiness,
   Custom Items, vertex/edge/face modes, curve drawing, Ctrl+K drag-link: the
   menus' `todo(...)` rows are the list. The Surface Inspector's GUI button is
   still disabled, though the GUI Editor is there now.
4. **Console, what is left:** 9 of Python's 141 command names, each waiting
   for a part of Fio that Rust does not have: wireframe display (2), split screen, player glasses,
   the bot and monster debug windows, kiosk mode, wet decals' reflections,
   and `phys_mode` (Play always runs Soma). `console::UNAVAILABLE` holds the
   list and the reasons. Also `pick`'s clone, save, debug and I/O wires, and
   map-changing commands in Play.
5. **Savegames, what is left:** a Prop body's speed, which Python does not
   keep either.
6. **Disk streaming, what is left:** props, parked bodies and assets still
   stay in memory; a map opened for Play alone need not hold it all; an
   editor that holds only what it shows (PARITY.md, "Disk streaming").
7. **Terrain Editor, what is left:** wireframe, outline handles, properties,
   brush subtraction. **Cutscenes:** on-screen images.
8. **Others:** player glasses, caustic
   lights (then on terrain too), plugin bots under gravity.

PARITY.md's "partial" and "missing" rows are the full backlog.
