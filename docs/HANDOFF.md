# Handoff: Fio 4.0 Rust rewrite

Last updated 2026-12-24. **The code is frozen** (owner, 2026-12-24): change
none of it unless the owner asks. Start a new session here. The other docs hold the
detail:

* `ARCHITECTURE.md`: crate layout and design rules.
* `PARITY.md`: each Python feature, its Rust home, done/partial/missing, and
  every deliberate deviation.
* `STATUS.md`: a dated log of what each piece of work did and how it was
  tested (newest at the end).
* `THREADING.md`: the multithreading audit, F5 (Play start) costs, and the
  caches.
* `REPORT.md`: the native architecture in one page: what was found, changed and
  measured, and what is left.
* `DATA_LAYOUT.md`: what each table holds and why it is shaped so, every loop
  that remains with its cost and reason, and what was looked at and turned down.
* `PERFORMANCE.md`: what was measured, where and how.
* `GRAPHICS.md`: the renderers.

* Say "world", not "level", in anything a person reads; stored names stay
  (`levelchanger`, `ChangeLevel`).

## The project

Fio 4.0 is the Rust program (`engine/`, `editor/`, `app/`), on branch `4.0-RUST-REWRITE` of
`vicioussquid/fio`. Develop and push on that branch only.

## Owner's standing rules

* **There is no Python Fio on this branch** (deleted 2026-12-24; last in
  `5c9c59b3`). The tests hold Rust to what was recorded of it. A result may change
  where that improves Fio: say so in PARITY.md.
* **UUIDs and the I/O system are the engine's core** (owner, many times).
  Every brush and entity has a UUID of its own, given as it is made, written
  `8-4-4-4-12` in lower case, that never changes; a copy gets a new one. The
  World holds it (`fio-world`: `ids.rs`, `store::hold_id`), so no write can
  change it. Whatever refers to an object does so by its UUID, falling back to
  its name only for old maps, and looks it up when it is needed, never keeping
  a row. New code that makes, copies, finds or remembers objects is held to
  this, with a test. Wiki: `Stable-UUIDs.md`.
* **Rust improvements are pre-approved** (2026-12-21): "Python will
  eventually be totally deprecated so any Rust optimisations I will
  approve." Record each deviation in PARITY.md (and STATUS.md) as Rust-only.
* **Do less work, rather than the same work faster**, and **no reaching back**
  (2026-12-24, engine-wide): what a tick or a frame needs is in dense tables,
  written once when the thing changes; nothing goes over what has not changed to
  find out whether there is something to do. ARCHITECTURE.md has the rule.
  `fio-sim/tests/no_reaching_back.rs` counts the tick; a loop that has to stay
  is listed in DATA_LAYOUT.md with its cost.
* **No two objects share a UUID**, ever; a terrain and its paint, and a
  cutscene's list of actors, are the only things that carry another's.
* **Shadows never go off by themselves**, on any machine. Fio recognises the
  machine it is on; what it chooses can be overruled on the Advanced tab.
* **Checks:** `[skip ci]` on a commit that is one of several to come, not on
  the last. rust-workspace.yml tests on Linux and Windows, and on the owner's Mac when run by hand
  with `own_mac` (never for a pull request); FULL BUILD ALL PLATFORMS makes the
  packages. Windows draws by Direct3D: a WGSL function with a result has to end
  in a `return` for its compiler, not in a `discard` or a `switch`.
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
CARGO_PROFILE_DEV_DEBUG=0 cargo test -q --workspace --no-fail-fast
```
Portable maths: 2,418 tests in 237 test programs, all passing (2026-12-23;
57 more are `#[ignore]`: the long fuzzing runs and the timing harnesses).

```bash
CARGO_PROFILE_DEV_DEBUG=0 cargo test -q --no-fail-fast -p fio-diff --features fio-diff/platform-libm --test trace --test soma_play --test soma_step --test portal_cases --test savegame -- --include-ignored
```
Python differential tests with platform libm. Do **not** include the
`portable` digest test in this run: it holds only for portable maths, and
fails under platform-libm by design.

* **Python fixtures** (`tests/diff/fixtures`) are read by the tests in
  `tests/fio-diff/tests`. Their emitters went with Python (last in `5c9c59b3`).
* **A fresh container** needs `apt-get install libasound2-dev` for fio-app and fio-audio; the headless app needs `xvfb`.
* **F5 profile:**
  ```bash
  FIO_PROF=1 FIO_PRESSES=14 cargo test --release -p fio-app --test load_cost play_big_map -- --ignored --nocapture
  ```
  Also takes `FIO_PROF_DEPTH`, `FIO_PREWARM`, `FIO_MAP` and
  `RAYON_NUM_THREADS`.
* **Pictures with no window (use this for every screenshot):**
  ```bash
  fio-app --no-window --map maps/X.json --play --renderer Advanced \
    --shot 0,92,0,90,-5=a.png --shot 200,92,0,180,0=b.png [--frames 8] [--view-size 1280x800]
  ```
  No window, no display, no Dock icon, no sound; the map is loaded once for all the `--shot`s. The 3D view only.
  `--camera` with `--view-shot FILE` takes one. `--console`, `--play-console` and `--path` work too (`no_window.rs`).
* **Seeing the editor round it** needs a display:
  ```bash
  xvfb-run -a -s "-screen 0 1280x800x24" target/debug/fio-app --map maps/X.json [--play] --frames 40 --screenshot out.ppm
  ```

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
  what is written, change what the tests expect.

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
- Surface Inspector button on the toolbar; Texture Lock in the Asset Browser's
  strip (`fio-editor::texture_lock`, tests `fio-app/tests/texture_lock.rs`: the
  same texel at the same place before and after). Play narrows with the window,
  whose least width is measured from the bottom bar's fields.

* **`.fiopak` version 4** (owner: his distribution platform). Fio 4 writes
  version 4 and reads 4 and later (`asset_archive::{MARK, readable}`), the shipped archives
  included. `tools/pack_assets.py` (Python, not to be changed) writes none: after
  it, `echo "fiopak 4" | zip -z assets/NAME.fiopak`
  (`every_pack_fio_ships_is_of_its_version` tells if forgotten).
  **A package holds nothing Fio ships with** (owner): `fio-format/shipped.txt`
  lists it; after changing anything in `assets/`, `FIO_WRITE_SHIPPED=1 cargo
  test -p fio-format --test shipped`. Once 4.0 is out never change or remove a
  shipped asset: worlds rely on them; add a new one. A package may hold 1024 MB
  (owner). After touching the
  exporter: `FIO_TRANSFER_WORLDS=300 cargo test --release -p fio-app --test
  transfer_worlds`, `--test package_edges`, and fio-diff's `transfer*`. The workflow's
  `package-out`/`package-in` jobs play each system's packages on the others.
  Both ways in (Tools > Play Game Package, the asset browser's Maps tab) end in
  `play_package`; Settings > Play Modes says editor or fullscreen.

## Owner's plan: Fio as a toolkit for many games (after the port)

Agreed 2026-12-22; nothing of it is built except where said.

* **Priority:** Fio 4 stays as generic as possible, "a world editor for many
  different games": able to make games such as MiniWind and Levitate (both
  forks of Fio 3.5 with a `game/` package), and optionally to edit them.
  The test for a feature: two different games need it -> Fio; one does -> the
  game. No genre word in the engine or the editor.
* **One Fio, many games.** A game is played and shared as one `.fiopak`, and
  in no other form. While it is made it is a project folder that Fio looks
  after; opening a game's `.fiopak` in the editor unpacks it into one.
* **Agreed 2026-12-22, not built:** every game has a fixed ID (a UUID in its
  manifest; its saves, settings and lasting values belong to it, whatever its
  version or file name), and add-ons: a second `.fiopak` laid over a game,
  naming that game's ID, its files before the game's. Show the design first.
* **Direction liked by the owner 2026-12-22, still a brainstorm, NOT approved to
  build: generic, multi-use primitives.** A feature goes into Fio only if a
  shooter would want it anyway; MiniWind owns everything RPG (items, quests,
  conversations, skills, shops). Where older notes here give Fio quest or
  conversation files, this comes before them. The list: any object can be
  used (an output); a collectible that gives nothing but its `OnCollected`; a
  GUI that fills the screen; a GUI that points at an object; a LogicState that
  starts from a file; templates; game packages with an ID and add-ons. From
  MiniWind's 12 quests, shop and combat walked through on paper: a GUI list
  filled from a store; `{store.key}` and `{value}` in wire parameters, one
  inside another; rounding; a hit whose damage the wires decide; more than
  two custom items a game.
* **MiniWind on Fio, the minimum: studied 2026-12-23 (all of its code against
  Fio 4's), NOT approved to build.** Its rules cannot be wires (836 people and
  creatures with days, routes and memories), so it needs the first item, which
  reverses "no game code" below: the owner's decision. (1) A game's own code in
  its `.fiopak`, sandboxed: start, each tick, stop, and wires in and out.
  (2) Objects, by UUID: find, read, change, move, make, remove, fire an input;
  LogicStates with them. (3) Questions of the world: the ground's height, what
  a line hits, whether a body fits. (4) A GUI on the screen, clear or opaque,
  that can hold the world still. (5) Keys, buttons and pointer to the game.
  Properties on what exists: Monster (moved by the game; standing on terrain,
  which the AI does not do now); Player Start (speed, jump, top health).
  Plainer without: overhead height and turn, own overhead pictures, biomes,
  weather. The map loads now, but 1,467 of its 1,916 things are types Fio does
  not know: converted to Fio's own, their extra properties kept.
* **The owner's test for each of those, 2026-12-23 (brainstorm, NOT approved to
  build): only what Deathmatch as a `.fiopak` needs as well.** Checked against
  the hooks in `plugins/deathmatch/runtime.py`. Pass: (1) to (5), a monster the
  game moves (its bots are `disabled` to Fio's AI), and a sixth, missed above:
  **the game is asked before a hit lands** (who, by whom, how much; friendly
  fire, spawn protection, kills and respawns there; dice and armour in
  MiniWind). "Move" means walking with the player's body, which already stands
  on terrain. Fail, so out: holding the world still, the pointer on the ground,
  Player Start speed and jump. With game code, neither game needs the LogicState
  additions below or a native bot brain; those stand or fall by themselves.
* **Questions of the world belong to LogicState** (owner, 2026-12-23), so (3) above is no system of its own, and
  (2) is what Fio had with a little more. **Approved and built** the same day
  (PARITY.md, "Wires that reach any object"): live keys; `setprop` by UUID;
  `!activator`; `OnSpawn` with the UUID; a Spawner at any object; `setpos` for
  any entity; `walkto`; and the console's `give`, `hurt`, `angle`, `each`,
  `take`, `push`, `respawn`, `clone`, `speed`, `sound`, `pause`. The minimum left, NOT approved to build, is four: game
  code; a GUI on the screen; keys to the game; asked before a hit lands. Live keys, worked out
  when asked and never stored: `Compare` and `GetValue` on, say,
  `sees:player`, `distance:player`, `ground`, `fits:<name>`, about whoever set
  off the wire, as object-local values are. Game code asks the same questions
  by the same names and gets numbers, not text. LogicState answers; it does
  not loop. A stored key of the same name keeps its meaning.
* **"Export Game" is the package manager grown up** (`fio-format::{package,
  package_assets, package_export}`, Tools > Export Game Package): the same
  gathering, manifest and layout, plus the game's title screen, icon and the
  Fio version it needs; also a standalone game (Fio's player with the
  package inside, no Fio to install). Old packages stay valid.
* **No scripts, no game code, no new kinds of entity** (approved, with the
  additions below). A game is maps, assets
  and settings: existing entities, I/O and the Logic Graph. Where a wire
  cannot reach something yet, an existing entity gets inputs, outputs and
  properties, off by default: Player Start (speed, grip, jump, turning,
  bounce, team; action outputs), GUI (shown as the HUD), Monster (go to,
  guard, fetch, with pathfinding). Entities wired together can be saved as a
  template and placed again, linked as Hammer's instances are (values per
  copy, "Break Link" makes a prefab of it); one box in the Logic Graph.
  Every copy's objects have UUIDs of their own, its wires staying inside it.
* **The 2D views' right-click menu gets no more built-in entries** (owner),
  but a game adds a submenu of its own, named after it, with its entities, as
  Python's plugins do (`FioPlugin.category`, `top_level_menu`); shown only
  while that game's project is open. People add their own entities as
  templates (approved): these live in the project and are placed from that
  submenu or the Asset Browser. New powers go into existing entities'
  properties.
* **A project can extend the editor, as data** (approved; owner: "the property editor,
  etc can be extended when needed by games"): property rows and tabs for its
  templates, extra rows on Fio's own entities, item and monster kinds, I/O
  lists, Logic Graph boxes, Asset Browser and hierarchy icons, map checks.
  `fio-app::forms` already describes pages as lists of `Field`s, but of
  `&'static str` compiled in: they must also come from a project's files. Any
  added key round-trips through maps, saves and packages, and a map opened
  without its project keeps what it does not know. No project: no change.
  MiniWind (`game/host.py` `register`, `game/editor_ui.py`) shows what is
  needed. As data already: rows with type, default, range, choices from a
  list, group, help; extra rows on a Fio entity; one-per-map types; LogicState
  key suggestions; an Inspect page. Hand-drawn there, to be field types here:
  a table of rows (inventory, loot, schedule, spells), a picker from a data
  table with icons, a reference to an entity picked in the view (UUID), a
  branching tree with conditions and actions (dialogue), rows that hold rows
  (quests), a row's choices filtered by another's.
* **Monster AI gets Deathmatch's bot brain and pathfinding, natively** (owner):
  A* over linked nodes with walk tests against live doors, movers and lifts
  (`navigation.py`, `moving_navigation.py`), goals by desire (`fuzzy.py`),
  skill, vision and hearing, getting unstuck. On Monster and PathNode as
  properties, off by default: a monster without them stays bit-identical to
  Python. One monster table, batched, results independent of core count.
  **Every ability of the bots goes in** (owner: "even if they don't
  necessarily need to use every ability", for later games to build on), each
  switched on by itself on any Monster, readable and settable by I/O:
  - *Moving:* the player's body (steps, jumps, crouch, swim, gravity frames);
    routes over linked nodes, straight lines when clear, live doors; lifts and
    platforms (approach, wait, board, ride, leave); sidestep, jump and replan
    when stuck; exploring without nodes.
  - *Senses:* vision range, field of view, line of sight, keeping a target
    unless another is much nearer, memory of the last place seen; hearing
    shots, explosions, splashes and footsteps with walls in the way; making
    footsteps of its own.
  - *Fighting:* strafing, preferred range, backing off, firing on the move,
    reaction time and aim error by skill, choosing a weapon by distance,
    ammunition, every weapon the player has.
  - *Supplies:* health, armour, ammo, weapons and keys wanted by need, fetched
    and picked up, given up when out of reach.
  - *Deciding:* retreat, resupply, objective, chase, fight, investigate, roam,
    by desire; aggression; roles (attack, defend, carry, escort) and an
    objective any wire can give.
  - *Life:* respawn, spawn protection, hurt zones, falling out of the world,
    names, teams, scores as values the wiring can read.
  Monster Debug shows the goal, the desires and the route.
  Bots move with the player's own body and controls.
  **Licence** (owner): Deathmatch's code may be reused under Fio's MIT, except
  what came from Quake 3 (GPL), which is reimplemented. The code does not say
  which lines those are, so the seven files marked GPL-2.0-or-later (`teams`,
  `fuzzy`, `supplies`, `spawning`, `lan`, `lobby`, `network_game`) are all
  treated so: one agent writes down what they do, without code; another, that
  has not read them or Quake's source, writes the Rust from that. The rest
  (`navigation`, `moving_navigation`, `runtime`, ...) may be ported.
  To check before a release: the player's movement (`fio-physics::player`,
  "Quake 2's pmove rules"), curves and fog brushes for the same question.
  **From MiniWind (MIT), general behaviours** (owner: "the monster additions
  above are good"), one version where a bot has the same: allegiances (who is
  hostile, neutral or friendly to whom, and who hunts the player:
  `engine/hostility.py`); fleeing and calling for help; daily routines over
  PathNodes and Fio's time of day; following, waiting and escorting, across
  levels; witnesses (`OnWitnessed` from sight and hearing). Next to those:
  ranged fighters keeping their distance, weapon switching, stamina, memory of
  the player, small talk, ownership, off-screen travel in Big World. Dice,
  spells, bounties, rumours, the storyteller and the like stay MiniWind's.
  **Ask the owner first** (their words): show the design of the Monster's new
  settings, and of each of the features below, before building any of it.
* **Explained as it is built** (owner: "needs proper documentation/tooltips";
  tooltips "can be disabled"). Nothing below is done without:
  a tooltip on every new row, input, output and target, in plain words with an
  example (`Compare`: "Is one value bigger than another? gold >= price"); a
  "?" that opens its help page inside Fio, offline; a wiki page that starts
  with a worked example; a small demo map to open and take apart; and errors
  in the console that say how to put it right. Simple things stay simple:
  common choices first, the rest in a closed section.
  Settings > Editor > Tooltips turns them off. Today its None covers the
  toolbar, the property editor and Debug Console only: make it silence every
  window's (`ui::hush`), GUI, terrain and Logic Graph editors too.
* **"Make a game like MiniWind"** (owner asked): when the pieces are in, a wiki
  tutorial from New Game to Export Game, each step done in the real program
  with a picture, ending in one village, one shop, one quest and one dungeon;
  its finished project ships as a sample. A step that needs code or is
  awkward is a fault in Fio, to fix before the tutorial is called done.
* **The map is the program: one system, not two** (owner). JSON may define
  rules, entities, items; it must never become a second scripting language
  beside the map. What it defines appears in the editor as entities, inputs
  and outputs, and runs only through them. A feature that would act without a
  wire does not go in.
* **The I/O system is the code** (owner: reluctant to have a full scripting
  language, "because I want the IO system to be the code"). Wires are the
  program, the Logic Graph is where it is read and written, JSON is its data,
  templates are its functions. So: no script files, no text form of the
  graph to program in; JSON never holds an action, it only names an output to
  fire, and its one kind of condition is the GUI's ("Visible if"). Whatever
  happens in a game can be seen as a wire. When a game cannot be wired, the
  answer is a new input, output or property on an entity.
* **The Logic Graph as a proper code editor** (approved; owner: "inspired by
  Unreal Blueprints", and "needs to be exposed better": in reach from the
  toolbar, an entity's right-click menu and its I/O tab, docked beside the 3D
  view as other tools are, open in Play): in Play wires light
  up as they fire, with the value carried; pause when a chosen wire fires and
  step wire by wire; from anything that happened back to what caused it;
  templates as single boxes that open; notes and coloured frames; every wire
  drawn (to groups, `!self`, tags); fire one output by hand. Play and Stop
  leave the graph as it was.
* **Debug Console, IO filter: its main purpose** (owner): every I/O event, who
  activated what, with the value and why one did nothing. The graph's tracing
  and the console show one and the same record of events.
* **A game's items, conversations and quests are JSON files in its project**
  (owner's idea): `data/items.json`, `data/conversations/*.json`,
  `data/quests/*.json`; written by an editor window or by hand, checked on
  load with the file and line of a mistake, read again without a restart,
  packed in the `.fiopak`. A quest file says what (stages, goals, words,
  rewards); wires say when, into and out of it. Entities are meant by UUID
  or by tag, never by name alone. Data only: no expressions beyond
  LogicState's own.
* **Smarter wire targets** (approved): in a wire's target list, beside names,
  groups and UUIDs: `!activator` (who began the chain; each delivery already
  carries it), `!self` (whose output it is), `!caller` (who sent the last
  wire), `!player` (the nearest), `#tag` (all with a text tag; not the
  hierarchy's coloured tags). Resolved on delivery, delayed wires too; in the
  Logic Graph as targets of their own; checked by Validate All Connections.
  Ordinary wires keep their UUIDs and behave bit for bit as now.
* **LogicState for games** (approved), all optional; a store that uses none of
  it behaves as Python's:
  1. `{store.key}` in any wire's parameter (today only a GUI's text has it);
  2. `Compare` one value with another;
  3. how long a store lasts: this Play, this game, for ever (kept in a file).
     Unset: as now, until Fio closes, past Stop too;
  4. whose it is: the world's, each player's, each team's, each template
     copy's;
  5. chance: a random number, one picked from a list (seeded, saved, the same
     on every machine);
  6. lists: add, remove, count, contains, next;
  7. tables: rows and columns, sorted, shown by a GUI;
  8. `OnReached`: a value meets a limit;
  9. values that count down, refill or fade with time;
  10. one-line formulas.
  No loops and no functions: it is not to become a scripting language.
  Needed by: Deathmatch 1, 3, 4, 7; MiniWind 1, 2, 6, 7; Levitate 3, 8, 9.
- **A monster's picture does NOT show the weapon it holds** (owner, 2026-12-22: tried, disliked, dropped).
  Do not draw pistol frames or pick pictures by weapon.
- **Bottom bar** (owner, 2026-12-22): only Grid Size, Cull Dist and Play, which fills the rest. Renderer,
  Display and Camera are View submenus.
- **The original dark-haired player does not become a character** (owner, 2026-12-22: scrapped).
- **The main toolbar stays** (owner, 2026-12-22): useful all the time, as in GtkRadiant and Hammer. A strip at
  the top of the 3D view for the tool in use is an addition, never a replacement. Both are built as drawn
  (`toolbar.rs`, `view_strip.rs`, `fio-editor::arrange`). The strip is a solid dark bar (see-through was
  drawn, not liked), the FPS counter below it while it shows. The grey start is built (`grey_start.rs`). Fio opens
  with NO map (owner: never an example).
- **There are no plugins** (owner, 2026-12-25): no Plugins menu, no plugins folder. Tidy became Goal and Receptacle,
  Deathmatch is gone. Do not bring the word back into the interface. Big World has no switch but its entity (owner).
- **Navigation: approved and built** (owner, 2026-12-23), with monsters following it. What it is: PARITY.md,
  "Navigation"; for users: the [wiki](https://github.com/ViciousSquid/Fio/wiki/Navigation). The owner's wishes that shaped it: patrols and mover paths in the same
  tab, each kind its own colour; "Start here" on opening, with "Don't show this again"; expanded by default, and it
  always remembers its size; N, [ and ] show it in Play.
  Revised (owner, 2026-12-27): walkers and flyers only; lifts understood by all alike; the scout goes round furniture and tells what it missed;
  flyers have a mesh of open air; one gravity at a time in the views. Lifts that move in the
  editor with a scout on them: approved and built. Scouts drawn as monsters: NOT approved yet.
- **The Curves panel is a tab of the Properties dock** (owner, 2026-12-23): never over the 2D views, where curves are
  worked on.
- **LogicState holds 100 keys** by default (owner, 2026-12-23; Python 25). **Awake** heads a monster's General tab, and
  what it hears, its team, patrol, supplies and inventory are its **AI** tab, compact, two to a line.
* **Brainstorm only, NOT approved (owner, 2026-12-22): "Advanced AI", a tick
  box per monster, off by default.** (The inventory and the weapons were
  approved later that day and are done: `fio_ai::inventory`.) PathNodes as a
  navigation graph (Deathmatch's `navigation.py` and `moving_navigation.py`
  are not among the GPL files); links learnt from where monsters and players
  walk; routes cached and shared. And an "AI" tab for a monster with all that
  belongs there. Show the design, and a picture of the tab, first.
  Multiplayer is out of scope for now (owner, same day).
* **Suggested, not yet approved:** items as data with an inventory,
  conversations, actions and keys per game, a game clock, damage types,
  vehicles and seats, sound fades and music by state, text input and sliders
  on GUIs, objectives, checkpoints and lasting progress, subtitles and
  translation, more cameras, animated models. Build what one of the three
  games needs first.
* **Players are a list of equals** (being built), then multiplayer in the
  engine: one machine in charge, the others show copies; off unless a game
  asks for it.
* **First game package: Deathmatch** (owner), the showcase of how Fio is
  extended: maps, templates (flag, spawn, supplies), rules wired from general
  entities, HUD and scoreboard as GUIs, bots that are Fio's monsters. Then
  Levitate by wiring alone; then one town and one quest of MiniWind.

## Next candidates

1. **F5 (Play start), what is left** (quickest later press on the office map
   30 ms; the stages are of a 55 ms one, on a busy machine): the live scenery ~11 ms, the entity index ~8.5 ms and the cell
   index ~5 ms (one pass each over every record), gameplay start ~7 ms, the
   grid ~5.5 ms, the live bodies ~5 ms.
2. **Soma, what is left** at 1,000 bodies: writing the poses back
   (`PropPhysics::apply`, on the World's thread), separation, rest and the
   shapes' points, all still on one core.
3. **The menus' `todo(...)` rows** and `console::UNAVAILABLE` are the list of
   what has no Rust side yet.
4. **Merging lanes:** PARITY.md's rows are long lines; merge them word by
   word. Run the whole suite after every merge: lanes that pass alone have
   broken each other.
5. **Savegames, what is left:** a Prop body's speed, which Python does not
   keep either.
6. **Disk streaming, what is left:** props, parked bodies and assets still
   stay in memory; a map opened for Play alone need not hold it all; an
   editor that holds only what it shows (PARITY.md, "Disk streaming").
7. **Others:** plugin bots under gravity.

PARITY.md's "partial" and "missing" rows are the full backlog.
