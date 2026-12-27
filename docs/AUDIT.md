# For the audit: Fio 4.0, frozen 24 December 2026

**The frozen build is `19f622d1`** ("The folders: engine, editor, app and tests at the top"). Later commits only change documents, unless
said here. It takes the place of `2db7d6ca`; what came between, `git log 2db7d6ca..19f622d1`, all asked for by the owner:

| | Where |
|---|---|
| **The data layout gone over, end to end**: a tick and a frame read dense tables and what changed, and look at nothing else. Tests count it; every loop that remains is listed with its cost and reason | `docs/DATA_LAYOUT.md`, `docs/ARCHITECTURE.md`, `fio-sim/tests/no_reaching_back.rs`, `fio-app/src/frame_count_tests.rs` |
| **No two objects share a UUID**; a map that breaks this is mended as it opens | `fio-world/src/ids.rs` |
| Big World: four tiers, Play starts what is near, the editor streams as Play does | `fio-sim/src/streaming.rs` |
| **What moves is drawn between ticks**; what rests on a lift goes with it | `fio-sim/src/motion.rs`, `fio-physics` (`soma::aboard`) |
| **Classic needs nothing of Advanced**, and goes on when Advanced cannot be made or the card is lost | `fio-app/src/advanced.rs`, `card.rs`, `gfx_app.rs` |
| Scrolling clouds, radiosity, antialiasing, a light's colour that fades; the Advanced tab; texture memory that fits the machine | `docs/GRAPHICS.md`, `docs/STATUS.md` |
| The Python program is gone, and so (2026-12-26) are the recordings of it the tests compared with | `docs/PARITY.md` |
| The folders | the READMEs |

**Where Python was right to the last bit and Rust now differs** is in `PARITY.md`.

Not tested of these: any of it by hand on a real graphics card (timed on an Apple M5 since: PERFORMANCE.md); a card that truly has too little for Classic or
Advanced (the limits were imposed, the failures made); a driver's own refusal; antialiasing of 2 and 8 samples. Known: a card that gives a
shader fewer than five storage buffers cannot run Fio, and is told so; what rides a lift is drawn up to 1.8 units low while it moves and
right when it stops; in Play a brush or light that moves takes somewhat longer on a larger map, and it is not found why.

What follows was written for `2db7d6ca` and the build before it.

## Frozen 23 December 2026

**The frozen build was `2db7d6ca`.** Later commits only change documents, unless said here. (The one after it took the `wiki/` folder out, with the console test that read a page of it; the next made `fio-diff/tests/trace.rs`, which compares with Python, allow for terrain's solid walls, as two other tests did. Nothing in Fio itself.) It takes the place of `a58bff66`; what
came between, `git log a58bff66..2db7d6ca`, all asked for by the owner:

| | Where |
|---|---|
| **Terrains on top of others**, with solid strata walls; Blocks terrain has them too | `fio-sim/src/terrain/stack.rs`, `fio-diff/tests/terrain_stack.rs` |
| **Terrain Editor** in four tabs; the Vertex, Edge and Face tools on terrain; heightmap export | `fio-app/src/terrain_parts.rs`, `fio-sim/src/terrain/parts.rs`, `export.rs` |
| **Packs with maps in them**, and the 1970s as one pack. A map of a pack is a stranger's file, read as a loose one is; names in it cannot lead out of `maps/` | `fio-format/src/pack_maps.rs` |
| The Asset Browser marks what is in a pack, and each pack has a checkbox and a menu | `fio-app/src/asset_browser.rs`, `asset_browser_ui.rs` |
| Panels in windows of their own; the console pinned in Play | `fio-app/src/panel_windows.rs`, `STATUS.md` |
| Characters: Marine, Hazmat and Brute, chosen for each player | `fio-app/src/settings_ui.rs`, wiki `Player-Start` |
| A map's own death screen, the player in cutscenes, a bar element for GUIs | `STATUS.md` |

Known and not mended: the navigation mesh does not know that smooth strata walls lean out past their edge; the sides of a hole
cut within a terrain are ground, so a player is lifted up them (as in Python); cutting with Subtract makes level steps, not
slopes; terrain points move up and down only. Panel windows were tried on Linux (X11) alone.

**One fault in `a58bff66`, mended in `ac073e08`:** when a map runs so many console commands at once that they take
more than a tenth of a second, the rest wait for the next frame, and up to a frame's ticks went by before them; none should
(`finish_ticks`, `fio-app/src/main.rs`). It came out of a Windows test that failed once on a slow disk; that failure itself was
the test's, which did not wait.

**The whole of the Python source was compared again, and gaps were closed** (`PARITY.md`, "The whole of the Python
source, compared again"). Those that reach furthest: aiming in turned gravity
(`fio-sim/src/combat.rs`), LogicState stores that cross to another world (`fio-sim/src/index.rs`, `fio-app/src/level_change.rs`),
Big World's radii per player (`fio-sim/src/streaming.rs`, `streaming/fit.rs`) and a reader of Ogg files, which strangers may
make (`fio-audio/src/ogg.rs`; new library: `lewton`). Not tested of these: the crash log on a real Windows crash of a driver;
Big World with one player overhead and the other not, on a screen. Known: a wire's `sees:` puts a player's eyes above them by
the world's up, in turned gravity too; a save holds its own world's LogicStates only, so those of the others are lost when it is
loaded after a restart (Python the same).

What follows was written for `a58bff66`: what changed since the build frozen before it (`db17571f`), what was attacked, what broke and was mended, and, plainly, what
has not been tested. `git log db17571f..` has every commit. How things work: `PARITY.md`; for users: the [wiki](https://github.com/ViciousSquid/Fio/wiki).

## What is new

| | Where |
|---|---|
| **Navigation**: meshes, patrols and mover paths in one tab; recorded by walking; suggestions; shown in Play (N, [ and ]); monsters go round walls, through doors and portals, and in lifts | `fio-nav`, `fio-ai/src/nav.rs`, `fio-sim/src/nav.rs`, `fio-app/src/nav_*.rs`, wiki `Navigation` |
| **A game's own code** from its `.fiopak`, in a sandbox: data files, `near` and `sees` for crowds, helpers on other cores, up to 16 MB saved | `fio-game`, `sdk/`, wiki `Game-Code` |
| **An example Deathmatch**, whole: map, bots, scoreboard, matches | `sdk/examples/deathmatch` |
| **Multiplayer**, a larger one: Deathmatch, teams and Capture the Flag in five arenas, set up in a menu | `sdk/examples/multiplayer` |
| A GUI on the player's screen; keys passed to the game; the game asked before a hit lands; OnDeath, OnDamaged and OnPlayerDeath say who | wiki `GUI-Editor`, `Player-Start`, `Monster` |
| Monsters stand on terrain; water's caustics fall on bodies; the cutscene camera has the view | |
| Editor: the Hammer-inspired layout; a monster's AI tab; the Curves tab with Pipe Bender; the shape buttons in the 3D view; Snap to Grid; Settings without a restart; SysMon 180 wide | |
| LogicState holds 100 keys by default (25 before) | |

## Older maps play as they did

The same program (`fio-diff/tests/play_digest.rs`) played every shipped map, 58 test maps and 46 made for it in both
versions: 60 s each, 5 minutes for 16 of them, scripted players, 1 and 8 workers, the whole state compared every second.
The only differences, each traced to its commit by switching it off:

1. Monsters over terrain stand on it (BigWorld_streaming_test and Topdown_example, of the shipped maps).
2. A barrel's hard landing is always noticed. Some falls from very high did nothing before. The speeds (450 and 950 units a
   second) are as they were. No shipped map has explosive barrels.
3. A LogicState with no Capacity set takes 100 keys before it is full.
4. `{value}` on OnDeath, OnDamaged and OnPlayerDeath is who did it, where it was empty.

By reading, not run: a map may no longer run the console's `clear`. A map saves to the same bytes as before. A tick takes the
same time, within the noise of the measurement.

## What was attacked, and what broke

Two reviewers, separately, tried to break out of the sandbox and to bring Fio down with hostile maps, packages, saves,
pictures, sounds, models, navigation files and game code. **The sandbox held.** What they found was in Fio around it, and
is mended, each with a test:

- Paths and links that led out of the project were followed.
- Settings a map changed stayed changed; maps could clear the console and fill the recent files.
- Floods of deliveries, commands, values and things made had no end; commands ran on after Stop.
- Tiny files that claimed to be vast (a 50-byte GIF, a 400 KB sound, deep or many-keyed JSON) ended or froze Fio.
- Objects put absurdly far away overflowed the grid; one cheap `near` could loop for ever.
- Two maps of one name in different folders shared their save slots.

The tests on Windows found one more: a map not yet on the disk was taken to be in the wrong project folder when Windows wrote
that folder in two ways; and a path out through a folder that is not there counted as inside the project.

On macOS a link inside a project was refused when the project lay in a folder with two names (`/tmp`, `/var`).

The example game found four more: an exported game had no navigation; nor had a project outside Fio's folder; saves forgot
monsters' routes; and a game's commands gave other results at other frame rates.

Fuzzing at the end was clean: 25 maps, 2,000 rounds each, with and without game code, 11 seeds in release and 5 with every
check on; 96,000 damaged saves; 135,000 damaged maps; 8,690 damaged packages.

What may be said: "A game's own code runs in a sandbox. It is given no way to read your files, use the internet or run other
programs." It may not be said of a whole package, whose pictures, sounds, models and maps Fio's ordinary loaders read.

**The interpreter** is never made unless a game brings code (`give_game_code`, `fio-app/src/game_code_ui.rs`): checked
with breakpoints on its constructors.

## Limits to know

- 200 monsters on a 10,000-node mesh: no tick over 4 ms. A 40,000-node mesh whose links a wire switches every tick: some 14 ms,
  once or twice. Long ways take some ticks to find; on 2,000 nodes and more a switched link may take half a second to be noticed.
- A map's `each` stops at a time limit, so what it reaches can differ on a slow machine.
- The other limits: wiki `Map-format-(.json)` and `sdk/README.md`.
- What a game still cannot do: have bots follow an order and fight at once; ask the mesh for a way; find an object by its
  name; change the DIED screen. A project outside Fio's folder has no assets or cutscenes of its own (by reading).

## Not tested

- By hand on a real graphics card: all of this. The app was looked at in software only, at 2 to 25 frames a second;
  it was timed on an Apple M5 afterwards (PERFORMANCE.md, "On a real graphics card").
- A real gamepad; caustics in split screen; the Save As window's navigation (the saving behind it is tested); the Curves panel's
  Float window; the magnet button by hand; the Navigation tab dragged to size in the Hammer layout, or floating.
- Navigation in worlds streamed in pages, flying by mesh, investigating by mesh, ways over terrain, and portals that move.
- Game code, helpers and navigation in a second player's half of the screen, beyond what is drawn.
- An autosave that cannot be written before a game's code runs; junctions and network links on Windows.
- Code signing: the Mac app is not notarised.
