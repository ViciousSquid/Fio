# Fio 4.0: the native Rust architecture, reported (24 December 2026)

What was asked: look critically at the architecture and the data layout of the
Rust engine, and make it a native one rather than Python written in Rust. The
frozen build is named in [AUDIT.md](AUDIT.md). This page is the summary; each
part names the document with the detail.

Unless it says the Mac, every time below was taken in a cloud container with 4 cores and no graphics
card. Times of drawing there are software's and say nothing of a real card.
What was timed on another machine says so. Most figures are of `Office_1970s`,
the Big World demonstration map: 9,406 brushes, 10,165 things, 1,588 of them
physics props.

## 1. The audit: what was found

Detail: [DATA_LAYOUT.md](DATA_LAYOUT.md).

* **What made a tick or a frame slow was hardly ever the shape of a table.** It
  was work done for the whole of something when a little of it had changed: all
  parked bodies packed again for each that came back, the brush grid filed again
  because a light was added, every monster's record read to find the few awake.
* **The published tables were NumPy's**: a column of bytes a field, because
  that is what the comparisons with Python hash.
* **The World itself was right**: one lossless store of records, with typed
  columns beside them for what is read each tick.
* **Nothing measured supports an entity-component system** or one table for
  everything. The stores live for different times and have different owners.

## 2. The target

Detail: [ARCHITECTURE.md](ARCHITECTURE.md).

* One World, which its own thread owns, in the editor and in Play. The renderer
  reads what is published from it.
* **Do less work, rather than the same work faster.**
* **No reaching back**: what a tick or a frame needs is in dense tables, written
  once when the thing changes. A stage reads its table and the list of what
  changed or is awake, and nothing else.
* **No two objects share a UUID.** Terrain with its paint, and a cutscene's list
  of its actors, are the only exceptions.
* The same play to the last bit on any number of cores, and on Linux, Windows
  and macOS.

## 3. What was changed

| | Where |
|---|---|
| Typed tables for what is drawn and for the brushes; Python's bytes are made in the test harness alone | `fio-sim`: `entity_table.rs`, `brush_table.rs` |
| Streaming by four tiers, in columns; Play sets up what is near first; the editor streams by the same code | `fio-sim`: `streaming.rs` |
| Monsters in one standing table; parked ones cost nothing | `fio-ai`: `roll.rs`, `crowd.rs` |
| Triggers, movers, timers, delayed inputs, sounds and GUI screens: what is idle is not gone over | `fio-sim`, `fio-logic` |
| Bodies at rest cost nothing, and what lies on a lift goes with it | `fio-physics`: `soma` |
| Thin corners for the 3D views (24 bytes for 64), coloured and placed from tables; uploads gathered | `fio-app`: `mesh_table.rs`, `uploads.rs` |
| Rows that keep their place: a thing that comes or goes changes one row | `fio-sim`, `fio-app` |
| What moves is drawn between ticks | `fio-sim`: `motion.rs` |
| Classic needs nothing of Advanced, which is made when it is picked | `fio-app`: `advanced.rs`, `card.rs` |
| Texture memory that fits the machine; each model is read and parsed once | `fio-app`: `texture_budget.rs`; `fio-sim`: `model_file.rs` |
| UUIDs kept unique by the World itself | `fio-world`: `ids.rs` |
| The folders `engine`, `editor`, `app` and `tests`, with READMEs | the top of the repository |

New features asked for on the way: clouds, radiosity, antialiasing, a light's
colour that fades, the Advanced tab ([STATUS.md](STATUS.md)).

**What went with the Python program:** its map generators (the Office map's
too: the map stays, what made it does not), documents that were of Python alone,
and 12 workflows. All of it is in `5c9c59b3`.

**A test map that was kept.** `BigWorld_streaming_test` is no longer shipped,
as asked. It stays as test input only, at
`tests/diff/fixtures/maps/BigWorld_streaming_test.json`, because Python's
recorded results on it are what the streaming is compared with. Deleting it
would lose those comparisons, and they cannot be recorded again without Python.

## 4. Speed

Detail: [PERFORMANCE.md](PERFORMANCE.md). Lower is better.

| | Before | Now |
|---|---|---|
| **A tick of Play, office** | | |
| mean | 3.09 ms | 2.01 ms |
| 99 of 100 within | 28.9 ms | 7.3 ms |
| worst | 76.8 ms | 10.9 ms |
| **Two players, office, from the disk** (after the row above) | | |
| 99 of 100 within | 6.2 ms | 2.7 ms |
| worst | 36 ms | 10.5 ms |
| **800 monsters**, a tick of the AI | | |
| all fighting | 0.303 ms | 0.224 ms |
| all asleep | 0.014 ms | 0.001 ms |
| **A tick with nothing going on**, instructions, office | 578,700 | 153,900 |
| **A frame of Play prepared, nothing moving**, office | about 720 us | about 390 us |
| **A thing comes or goes**, in the renderer, of 800 | 270 to 390 us | 2.7 to 4.7 us |
| **1,800 lights**, the entities' stage | 20.4 ms | 0.8 ms |
| **A tick in which the third gun is fired**, office with 800 monsters | 122 ms | 0.7 ms |
| **Start-up on the office**: its content is there | 3.63 s | 1.45 s |
| first picture | 10.4 s | 7.6 s |
| **First Play on the office** | 288 to 306 ms | 242 to 261 ms |
| **The 3D views' corners**, office | 19.95 MB | 9.28 MB |

**What did not get better, or got worse:**

* Everything loaded on the office takes 11.1 s, 10.4 before: what is seen comes
  sooner, and the rest later.
* When the tiers came in, the slowest ticks on a small map and with two players
  did not improve. The worst were mended after, with the streaming's waits (the
  small map's with two players: 2.1 to 3.2 ms, then 0.8 to 1.0). Its "99 of 100
  within" still stands where it did, about 0.1 ms.
* On the office map with 800 monsters, in memory, 99 ticks of 100 are within 5
  ms, as before: that is loose bodies that move. From the disk, a script that puts the
  player down somewhere far off still waits: 8.6 to 12.9 ms at worst.
* Both renderers now need five storage buffers a shader. Classic needed three.
* With some hundreds of things moving at once, drawing between ticks costs
  about 0.13 ms a frame (650 things).

## 5. Is it still right?

* **Against Python's recordings:** play, monsters, physics, saves, the editor's
  operations and the maps' round trips. Differences that are meant are in
  [PARITY.md](PARITY.md).
* **Any number of cores, three systems:** the same digests of the World.
* **Against going slow again:** `fio-sim/tests/no_reaching_back.rs` counts what
  a tick looks at, and `fio-app/src/frame_count_tests.rs` a frame, each on a map
  and on one twice as large.
* **Pictures:** before and after of each step, byte for byte. Where one was
  meant to change it is said in STATUS.md.
* **Packages:** each system's `.fiopak` is played on the other two.
* **An independent review** of what was joined found one real fault (a GUI
  screen shown where a deleted prop had stood), mended.
* **Found by the last checks, and mended:** on Windows with Direct3D 12 the 2D
  grid's shader, and on weak cards the water's, did not compile.
* **The checks of the frozen build all pass** (GitHub runs 51610125452 and
  51610125623): the tests on Linux and Windows and on the owner's Mac, the comparisons
  with Python, the packages of each system played on all three, and Fio built for
  Windows (x64 and ARM64), macOS and Linux.

* **Timed on a real graphics card**, the owner's MacBook (Apple M5), 1920x1080,
  Classic and Advanced: five of the six maps tried take 1.0 to 2.8 ms and 1.8 to 7.2 ms a picture.
  **The office took 31 and 45 ms, and takes 12 and 21** since models out of the camera's
  view are left out: in Play 60 pictures a second in Classic and 52 in Advanced, for 27 and 18. Antialiasing of 2, 4 and 8
  samples works there; radiosity makes no difference that can be measured.
  The tables: [PERFORMANCE.md](PERFORMANCE.md), "On a real graphics card".

**Not tested:** any of it by hand on a real graphics card; a card
that truly has too little; a driver's own refusal of a shader.

## 6. What is left, the most worthwhile first

1. **The office's dearest models have no simpler shape for far away**: 329 terminals
   of 28,766 triangles and 416 chairs of 16,612. That map is the one that still
   takes Advanced longer than a sixtieth of a second on an Apple M5.
2. **The 2D views' wireframes**: all 9,077 are placed again when one prop moves
   in the editor, 0.7 ms.
3. **GUI screens near the player** read 2,400 records a frame of Play, since
   nothing tells them that a value they show has changed.
4. **A brush or light that moves in Play** takes somewhat longer on a larger map
   than the counts explain. Why is not known.
5. **What rides a lift** is drawn up to 1.8 units low while it moves: it is one
   tick behind.
6. **Awake monsters with nobody near** could rest as sleeping ones do.
7. **A moving door's shadow** has its corners written again; the shadow pass
   could read the table the 3D view does.
8. **The Hierarchy** is built again when an object comes or goes: the dearest
   thing left in the editor on a very large map.

Turned down, with the reasons, in DATA_LAYOUT.md: one central table, bodies as
one struct each, cells always switched in bulk.

### Every loop that remains

All are in [DATA_LAYOUT.md](DATA_LAYOUT.md), with what each costs and why it
stays:

| Part | Under |
|---|---|
| The tick | "Loops that remain in a tick" |
| The frame | "Loops that remain in a frame", "The loops that are left" |
| Monsters | "Loops over monsters that remain" |
| Physics | "Loops over every body that remain" |
| The editor | "Those that stay" |

Four reasons cover nearly all. The loop is the quicker way at the sizes there
are (0.3 us for 8 portals). Every row really is new (sprites, when the camera
moves). It runs once a click. Or it is not mended yet, and is in the list above
or marked so there.

## 7. The documents

[ARCHITECTURE.md](ARCHITECTURE.md) (rules and shape), [DATA_LAYOUT.md](DATA_LAYOUT.md)
(tables and loops), [PERFORMANCE.md](PERFORMANCE.md) (measurements, and what was
tried and dropped), [GRAPHICS.md](GRAPHICS.md) (settings and what they cost),
[THREADING.md](THREADING.md), [PARITY.md](PARITY.md), [AUDIT.md](AUDIT.md),
[HANDOFF.md](HANDOFF.md) (start here for the next session), [STATUS.md](STATUS.md) (the log), and a
README in each folder.
