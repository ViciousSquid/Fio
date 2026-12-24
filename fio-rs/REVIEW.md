# Review of Fio 4.0 (Rust)

What was reviewed: `fio-rs/` at the frozen commit `2db7d6ca` (the branch
`4.0-RUST-REWRITE` stood two documentation commits later, at `346de46`).
The Python version was read only to settle what a behaviour was meant to
be. Security was out of scope and is not covered here.

How: the whole test suite was run first; five passes then read the code by
area (saving and loading; the simulation; threads, `unsafe` and growth;
terrain; assets, packs and caches). Everything those passes reported was
read again before it was believed. A fault was fixed only after a test
failed because of it; the tests are in `crates/*/tests/review.rs`,
`crates/fio-app/src/review_tests.rs` and beside the code they test.

Every line below says whether the fault was **reproduced** (a test failed
before the fix and passes after) or only **read** (the code says so; nothing
was run that shows it).

## The tests

| | binaries | passed | failed | ignored |
|---|---|---|---|---|
| Frozen build (`346de46`) | 232 | 2,406 | 0 | 57 |
| `4.0-review` with the fixes | 237 | 2,418 | 0 | 57 |

Run as `xvfb-run -a -s "-screen 0 1280x800x24" cargo test --workspace
--no-fail-fast`. The ignored ones are the long fuzzing runs (out of scope)
and the timing harnesses used for `PERFORMANCE.md`.

## Findings, most serious first

### Fixed

Each is one commit on `4.0-review`, with its test.

1. **Saving from the "Unsaved Changes" question during Play wrote the game
   in progress over the map.** Critical: lost work. *Reproduced.*
   `crates/fio-app/src/menus.rs` (`guard_unsaved`), `ui.rs` (`save_then`),
   `crates/fio-editor/src/command.rs` (`C::Save`).
   To make it happen: change a map, press F5, then File > Exit (Cmd+Q), a
   Recent map, a map dropped on the window, or a map double-clicked in the
   Asset Browser; answer **Save**. The file then held the world as Play had
   left it: monsters moved or dead, doors open, anything a script deleted
   gone. Closing the window by its button was already right (it left Play
   first).
   Fix `b151190`: the question leaves Play first, and the editor refuses to
   save a world that is in Play, whoever asks.
   **What a mapper sees change:** answering that question ends Play.
   In passing, `guard_unsaved` now brings the editor home from the owner
   thread before it asks whether the map has changes (it could ask the spare
   one, which never has any). That part was *read*, and has no test of its
   own.

2. **Ctrl+Z while a terrain brush stroke is held crashed Fio.** High: a
   crash, with whatever was unsaved. *Reproduced* (the texture-stamp case;
   the sculpt case, where the stroke was written over the undone ground, was
   *read*).
   `crates/fio-app/src/terrain_brush.rs:579` and `:650`, `owner.rs`
   (`edit`).
   To make it happen: Add terrain on top, begin stamping on the new terrain,
   press Ctrl+Z with the button still down, move the pointer. Panic: index
   out of bounds.
   Fix `5057b3b`: Undo and Redo let go of a stroke or a point drag in hand;
   a stamp whose terrain is gone is not laid.
   **What a mapper sees change:** the stroke in hand is dropped by Undo.

3. **Two objects could be given the same UUID when a map opens.** High for
   what Fio is built on (every reference is by UUID), narrow to reach.
   *Reproduced.* `crates/fio-world/src/ids.rs` (`mend`).
   To make it happen: a map with an object that has no `id` (written by hand
   or by a script) is opened and saved, which gives that object an id made
   from its place in the file. Later another id-less object is put *before*
   it. On opening, the newcomer was given the very id the first one now
   carries.
   Fix `62ebc1e`: an id made from a place is never one that an object of
   the file carries. Maps without such a clash are given exactly the ids
   they were before.

4. **A monster or Prop spawned in the same tick as another thing left was
   never taken in.** Medium. *Reproduced* for a monster; the Prop case uses
   the same check and the same fix, and was *read*.
   `crates/fio-sim/src/monsters.rs` (`refresh`), `monsters/walk.rs:41`,
   `pickups.rs` (`refresh`).
   To make it happen: remove one thing and spawn a monster before the
   monsters are next counted (a cutscene actor removed and a spawner fired by
   its `OnFinished`; the console's remove then spawn). The number of things
   is the same, which is all that was looked at: the monster stood still for
   good and could not be hurt.
   Fix `2ab2e54`: the World counts things added and removed
   (`thing_epoch`), and both look at that too.

5. **The Player Start was remembered by its row.** Medium. *Reproduced.*
   `crates/fio-sim/src/session.rs` (`Start`, `add_player`, the death check).
   To make it happen: in Play, remove any thing stored before the Player
   Start, then die. `OnPlayerDeath` fired from whatever thing now sat in the
   start's old row; a second player joining was given that thing's
   "starting weapon".
   Fix `372a34b`: the session keeps the start's handle.

6. **Dragging a terrain's points went Scale × height gain too far.** Medium.
   *Reproduced.* `crates/fio-sim/src/terrain/parts.rs` (`Drag::raised`).
   To make it happen: a terrain at Scale 2x; drag a vertex, edge or face up
   by 100 in a side view: it rose 200.
   Fix `16ec6ae`. Nothing changes at Scale 1x with gain 1.
   **What a mapper sees change:** on a scaled terrain the point now follows
   the pointer.

7. **"Add terrain on top" floated or sank at any Scale but 1x.** Medium.
   *Reproduced* (at 2x its lowest ground was at 1,046 where 647 was meant).
   `crates/fio-sim/src/terrain/edit.rs` (`on_top`).
   Fix `ce78d55`. Nothing changes at Scale 1x.

8. **After a second map was opened, every in-world GUI screen was worked
   out again on every frame, for the rest of the session.** Medium: no wrong
   picture, steady waste. *Reproduced.*
   `crates/fio-app/src/gui_screens.rs` (`follow`).
   The app keeps one `GuiScreens`; it held the first map's journal cursors,
   which answer "everything changed" on any other World.
   Fix `f3d34d8`. Its cost on a real machine was not measured.

9. **A looping sound of one to five frames stopped the audio thread on a
   slow device.** Low: narrow. *Reproduced.*
   `crates/fio-audio/src/mixer.rs:217-241`.
   To make it happen: an output device at 8, 16 or 22 kHz (a headset on a
   call) and a looping sound shorter than one step. Panic: index out of
   bounds.
   Fix `123e6c6`.

10. **A level sound that is there but cannot be decoded was decoded twice,
    logged twice and toasted as "file not found".** Low. *Reproduced.*
    `crates/fio-audio/src/library.rs` (`begin_level`, `get`).
    Fix `a17451c`.
    **What a mapper sees change:** the toast says "(it could not be read)".

11. **Exit, New and Open did not ask when the navigation file could not be
    written.** Low. *Reproduced.* `crates/fio-app/src/menus.rs`, `ui.rs`,
    `main.rs` (`may_quit`).
    To make it happen: save a map whose navigation cannot be written beside
    it (a read-only `navigation` folder). The title keeps its star, but Exit
    went ahead and the navigation was lost.
    Fix `d0d3015`.
    **What a mapper sees change:** the Unsaved Changes question appears.

12. **The portable-maths check did not look at `fio-nav` or `fio-game`.**
    Low. `crates/fio-math/tests/portable_calls.rs`. With them added the
    check failed on three `powi(2)` in `fio-nav` (`body.rs:209`,
    `scene.rs:302`, `suggest.rs:500`), which monsters' paths go through.
    Fix `852aa49`: plain products. `fio-game` needed nothing.

13. **`fio-app` named `ttf-parser` and did not use it.** `511a3d5`.

14. **`play_digest` could not play the office map.** The map now lives in
    `assets/theme_1970s.fiopak`; the test lists it but read it with
    `std::fs`, so `every_map_is_played_alike` (the proof that play is
    unchanged, and the `PLAY_TIME` timings) stopped with "No such file or
    directory" on reaching it. *Reproduced* on the frozen build.
    `crates/fio-diff/tests/play_digest.rs:76, 653`. Fix `11a6ce3` (a test
    harness only).

15. **The measuring tools gave no 99th percentile and no worst case** for
    several figures the brief asks for. `0018c9f`, and `13e49af` for
    `--bench` (printing only).

16. **A `PLAY_DISK` run of `play_digest` did not rove.** With a Big World's
    far cells on the disk (as the app plays `Office_1970s` and
    `BigWorld_streaming_test`), the `rove` and `pair` scripts look up their
    next target in the world, do not find it, and stand still until the
    turn passes. *Reproduced* on the frozen build: on
    `BigWorld_streaming_test` the player has not left its start after 60
    ticks, and the digests differ from the in-memory run's, which looks
    like a fault of disk streaming and is not one. Its timings were those
    of a shorter journey. `crates/fio-diff/tests/play_digest.rs:326`. Fix
    `26a7960` (a test harness only, `PLAY_DISK` runs only: a target on the
    disk is sought where it was when Play began). After it the disk and
    in-memory digests are the same: see "Found sound".

### Needs your decision

These are faults or choices where the right behaviour is yours to say. None
is changed.

A. **A pack added or replaced while Fio runs is not seen by what is
   already loaded.** Medium. *Read*; a test is drafted, not applied.
   `crates/fio-sim/src/assets.rs:215-227`,
   `crates/fio-format/src/asset_archive.rs:280-290`.
   The Asset Browser and File > Open notice a new `.fiopak` in `assets/`
   (they look at the folder each time); textures, models, sounds and HD
   materials do not until a game package is set or Fio restarts. So an item
   from a pack just dropped in can be placed from the browser and then draws
   as missing. To decide: look at the folder again when the window is
   focused (cheap: one directory listing), or say that packs are read at
   start.

B. **A model that failed to load is never tried again**, and the console's
   `missing clear` forgets textures and sounds but not models. Medium.
   *Read.* `crates/fio-app/src/models.rs:121-123, 165-202`,
   `console_tools.rs:206-213`. A model file mended on disk stays "failed"
   until restart. Also the drawn model is kept by path alone while its
   collision follows the file's stamp, so after a model file is replaced the
   two can disagree. To decide: retry on `missing clear` and on the file's
   stamp changing?

C. **A damaged, empty or over-large texture gives white or a question mark
   and no message.** Medium. *Read.* `crates/fio-app/src/textures.rs`
   (`:236-244, 357-364, 471-475, 623-628, 742-744`). The reason is known at
   the point of failure and dropped. To decide: a Debug Console line and
   one toast, as sounds have?

D. **A texture stamp is not drawn while it is being laid**, and the chunks
   under it lose their paint until the button comes up. Medium. *Read*, and
   not seen: it needs a screen. `crates/fio-app/src/terrain_brush.rs:590-601`,
   `passes/terrain.rs:749-774`. Please look on the Mac: Terrain > brush,
   stamp a texture, hold and drag.

E. **Game code is stopped by the wall clock** (10 s in all, 250 ms a tick).
   `crates/fio-game/src/sandbox/limits.rs:112-119`, `sandbox.rs:272-279`.
   On a slow or busy machine the same game code can be stopped where a fast
   one lets it finish, so a game can differ between machines. It is not in
   `AUDIT.md`'s list of limits. To decide: keep (a guard against a hang), or
   count work instead of time.

F. **"Restore the world on Stop" defaults to on in Rust and off in Python**
   (`crates/fio-app/src/prefs.rs:186`). Probably meant; say if not.

G. **Big World: `Tiers::update` walks a hash set**
   (`crates/fio-sim/src/streaming.rs:1085-1099`). The final values are the
   same in any order, but the order of the writes they cause can differ
   between x86-64 and Apple silicon (the hash table groups 16 or 8 slots).
   *Read*; it cannot be shown on one machine. A sort would settle it and
   costs little; it changes the order of some writes on this platform, so I
   have left it for your word and a digest comparison.

H. **Dependencies.** 412 external packages across all platforms (265 on
   Linux, 230 on macOS, 229 on Windows for `fio-app`). All licences are
   permissive, with these to know about:
   * `option-ext`, MPL-2.0 (through `dirs` → `dirs-sys`). File-level
     copyleft: fine to ship unmodified, but it is the one non-permissive
     licence in the tree. `dirs` is used for the user's folders only.
   * `self_cell`, Apache-2.0 OR GPL-2.0-only (through `epaint`): take
     Apache.
   * `libbz2-rs-sys` (bzip2 licence), `clipboard-win` and `error-code`
     (BSL-1.0), `tiny-skia` (BSD-3): permissive, notices to keep.
   * `r-efi` is build-time only.
   Duplicates worth one look: `miniz_oxide` 0.8 (asked for by `fio-format`)
   beside 0.9 (through `flate2`); `wasmparser` 0.228 (through `wasmi`)
   beside 0.264 (asked for, deliberately). The rest (`bitflags` 1 and 2,
   `hashbrown` three times, `windows-sys` three times, `thiserror` 1 and 2,
   the `objc2` family) come from other people's crates.
   Two crates of the workspace are used by no other: `fio-plugin` (588
   lines) and `fio-render` (529 lines). Dead, or waiting?

### Left alone, and why

Not proven, with no way found to make them happen, or too small to touch
before you have seen them. All *read*.

* **Quit can wait up to 10 s when there is no audio device**
  (`crates/fio-audio/src/output.rs:87-94, 213-217`): the quit is signalled
  without the lock the retry wait holds, so a quit that arrives while a
  retry is opening the device is missed until the wait ends. A race; no
  test could be made to fail on demand. Two lines would mend it.
* **A panic on the paging thread would bring Fio down at Stop**
  (`crates/fio-sim/src/streaming/page_store.rs:161-179`), and the
  thumbnail, model and terrain loader threads do not contain a panic
  (`asset_loader.rs:175-225`, `models.rs:178-181`, `terrain.rs:105-126`).
  No way to make one panic was found.
* **Mixer commands are dropped when its queue of 1,024 is full**, Stop
  included (`crates/fio-audio/src/mixer.rs:138-144`).
* **A journal reader that does not drain in Play** (the outline,
  `hierarchy_tree_ui.rs:43-47`) keeps the journals at their cap of 131,073
  entries (`crates/fio-world/src/journal.rs:173-190`). A cost, not a fault:
  for Part 3.
* **`fio-prof` never forgets a thread that ended**
  (`crates/fio-prof/src/lib.rs:72-111`). Small.
* **GUI images are not forgotten when the game package changes**
  (`gui_bake.rs:428-433`); **thumbnails**: more than 768 on screen evict
  each other, and every return to the window decodes them all again
  (`asset_browser_ui.rs:473-543`).
* **Texture layers and drawn models are never let go** while Fio runs:
  memory grows with every map opened. Measured in `PERFORMANCE.md` if it
  shows.
* **Things read or decoded twice** (the rule is to cache): the drawing
  loader parses model files the model cache already holds
  (`models.rs:335-431`); `model_cache::prefetch` reads each file twice; a
  WAV is decoded once for its size and again for its sound
  (`fio-audio/src/decode.rs:36-46`); a pack is opened and its directory
  parsed again for every sound (`library.rs:507-516`). All for Part 3, each
  to be measured first.
* **Model cache**: two spellings of one path evict each other
  (`model_cache.rs:140-150`); `model_cache::clear()` is documented as
  "Settings > Clear Cache" and nothing calls it.
* **Terrain, small**: the heightmap export's hint ("its Strength is N") is
  right only at Scale 1x without sculpt, and the export is written in place,
  not through a temporary file (`terrain_edit_ui.rs:1374-1378`); Place >
  Edges accepts "from" past "to" and silently makes a 5 × 5 terrain
  (`:1893-1905`); the selected terrain's height span is cached by the
  address of its set (`view2d_tools.rs:463-476`).
* **The paint file is written before the map, as two atomic writes**
  (`crates/fio-format/src/fileio.rs:215-235`), as Python does: a failure
  between the two leaves new paint with the old map.

### Found sound

Worth saying, since these were looked at hardest:

* Saving: temporary file, flush to disk, rename (`fileio.rs`); a failed
  save leaves the old file; a failed open leaves the open map untouched;
  autosave writes its own file and not in Play; undo is capped.
* All 52 `unsafe` sites were read and hold. They are in `fio-par` (the
  row splitter and the worker team), the macOS, Windows and Linux probes of
  `fio-app` (menus, crash log, gamepad, local time, memory), one
  `malloc_trim`, and test code. `fio-game` forbids `unsafe`. The macOS
  `objc2` calls were read on Linux and could not be run.
* No clock, random number or thread count reaches the simulation (game
  code's time limit apart: E above); hash tables use a fixed seed;
  parallel results are merged in order.
* Caches other than those named above are bounded.
* Big World disk streaming plays exactly as the world kept in memory:
  both Big World maps (`Office_1970s`, `BigWorld_streaming_test`), three
  scripts, a minute each, on 1 and on 8 workers, give the same digests
  with the far cells on the disk as without (*measured*, after no. 16).
  What it costs in time and memory is in `PERFORMANCE.md`.

## Documents found wrong

Corrected on this branch:

* `HANDOFF.md` said "about 1529 tests": there are 2,418 now.
* `HANDOFF.md`'s F5 profile command lacked `--ignored` (the test is
  `#[ignore]`, so as written it ran nothing) and `--release`.
* `THREADING.md` still listed "every `Assets` indexes the archives again"
  as not done, above the section that says it was done.

Not corrected (outside `fio-rs/`): the workflow
`.github/workflows/rust-workspace.yml` fails any changed Rust file that
`rustfmt` would alter, while `HANDOFF.md` says to match by hand the many
files that are not rustfmt-formatted. Of the files changed here two were
rustfmt-clean and still are, and the new ones are; the other twenty-odd
were not, so that step would fail on this branch as it would have on the
commits before it. One of the two wants changing.

`PERFORMANCE.md` lists each measuring command as it was checked.

## What was not tested

* Anything on a real graphics card, on macOS or on Windows. The container
  has four cores, software drawing and no sound device.
* Security, the game-code sandbox as a sandbox, and the long fuzzing tests
  (out of scope).
* Big World disk streaming as the app drives it (`owner.rs` `stream_play`
  and `hold`, with its paging thread) ran only inside the bench suite and
  the play audit. The proof that it plays as the world in memory is of the
  simulation driven by the test harness.
* The Python version.
* Read by nobody in this review: `fiopak.rs`, `package*.rs`,
  `user_files.rs`, `validation.rs`, `game_saves.rs`, `savegame_bodies.rs`;
  `gameplay.rs`, `game_host.rs`, `live_values.rs`, the simulation's
  `nav.rs`, interaction, parenting, groups and items; most of Soma (the
  physics solver) and the logic handlers; terrain `grass.rs`, `look.rs`,
  `npy.rs`, `frame.rs`, `weld.rs` and the terrain shader; `zip.rs:620-963`,
  `model_glb.rs`, `procedural.rs`, `ogg.rs` from line 330; the threads of
  `gif_textures`, `gui_film`, `gui_canvas`, `hd_env`, `sky`, `loading`.
* Undo after Stop with "keep Play's changes"; copy and paste of ids; a
  savegame whose base map is inside a pack; F5 or Stop while a terrain
  stroke is held.
