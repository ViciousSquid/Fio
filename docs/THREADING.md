# Threading audit (2026-12-21)

Owner's goal: all of Rust Fio multithreaded. ARCHITECTURE.md ("Target
engine") already sets the rules: the editor, simulation and renderer run
independently, and parallel work gives the same bits on 1 core or 64 (split
by row, merge in row order, each parallel stage tested serial against
parallel). With `fio_math::det` the bits are also the same on every OS. This
audit measures where more threads would be felt, and where they would not.

Machine: 4-core Intel Xeon (2.3 GHz, AVX-512), Linux, release builds, no GPU
(llvmpipe, which renders on the CPU). Numbers are for comparing with each
other. Renderer and 2D-view numbers from this machine measure llvmpipe, not
Fio, so they are left out (see "Not measured").

## What runs where today

* Threads: the UI (egui, editor, tessellation), the World's owner (Edit
  commands and the Play tick, `fio_sim::runner`), the renderer
  (`fio-app/src/render_thread.rs`), audio output, and two `fio_par` pools: the
  work pool (all cores) and the background pool (`fio-bg`, cores - 1).
* At start, beside all of that: `fio-gfx-start` opens the graphics card and
  makes what is drawn with, and `fio-pipes-N` make render pipelines (see
  "Done: the renderer made while the map is read", at the end).
* In Play on a Big World map, `fio-paging` (`fio-sim::streaming::page_store`):
  writes parked objects' records to its file and reads them back, decoding on
  the background pool. The tick only sends and receives; what it needs and
  has not come yet it waits for, so results do not depend on this thread.
* On the pools, in input order (the same result on any core count): map
  load (brush meshes and 2D outlines), texture decode and mips, models
  loaded for drawing, model bounds and collision files read at Play start,
  monster AI (nearest enemy) above a row threshold, ground-ray and
  wall-overlap batches, asset browser thumbnails, sky and fog fields, HD
  material maps and the brushes the scene derives again, from 64 of them.
* A map being opened has what it shows first on the background pool, and the
  rest once it is on the screen: see "Start-up", at the end.
* Kept on one thread on purpose: the Play tick. On every shipped map it is
  microseconds, less than handing work to another thread costs.

## Measurements

Reproduce with the ignored tests: `fio-diff/tests/tick_cost.rs`,
`fio-diff/tests/soma_cost.rs` (new), `fio-app/tests/load_cost.rs`
(`load_cost_per_map`, `play_big_map`; run with `--test-threads=1`).

**Play tick, shipped maps** (600 ticks walking): mean 0.0005-0.30 ms. The
only ticks over 1 ms are one-time work on the first ticks: Email_Terminals_Test
15.9 ms at tick 0, Office_1970s 3.8 ms at tick 0, gui_screens_test 1.9 ms at
tick 0, Lift_1970s_Test 2.5 ms worst (8 ticks over 1 ms).

**Soma at scale** (props dropped into a pit, half oil drums, half task
chairs, 600 ticks):

| props | mean tick | worst tick | body pairs | solve | rest | world contacts | separate |
|---|---|---|---|---|---|---|---|
| 50 | 0.011 ms | 0.86 ms | 13% | 21% | 18% | 20% | 3% |
| 200 | 0.060 ms | 2.5 ms | 23% | 13% | 18% | 17% | 3% |
| 500 | 2.0 ms | 9.4 ms | 36% | 16% | 15% | 7% | 4% |
| 1,000 | 8.6 ms | 26.4 ms | 36% | 20% | 11% | 8% | 4% |

Shares are of the whole tick. Writing the poses back to the World is most of
the rest (about 1.5 ms at 1,000) and stays on the World's thread. The body
pairs grow with the square of the count: the sweep is along x only, and a
pile is narrow in x, so nearly every pair overlaps in x and is rejected on
y and z. At 60 Hz a tick has 16.7 ms.

**Starting Play (F5)**, Office_1970s (9,406 brushes, 10,165 things, 1,588
physics props):

| work-pool threads | F5 |
|---|---|
| 1 | 1.20-1.35 s |
| 2 | 0.81-0.95 s |
| 4 | 0.74-0.75 s |

About 0.5 s of it is serial. Callgrind (one thread, 10.7 G instructions):
reading models for their bounds 58% (inflating `.fiopak` members 21%,
parsing OBJs 36%), scenery collision proxies 51%, Soma's bodies 35%
(overlapping, inclusive). The serial part is each model's collision mesh
(`model_mesh`, 13%) and its simplification (`collision_simplify`, 16%),
made one model at a time inside the body and scenery loops. Nothing is kept
between one F5 and the next: every F5 reads and inflates every model again,
though the editor has drawn them all. Lift_1970s_Test: 0.19 s on 4 threads,
0.43 s on 1. Email_Terminals_Test: 0.12 s.

**Opening and saving**, Office_1970s:

| | 1 thread | 4 threads |
|---|---|---|
| open (parse, records, brushes) | 319 ms | 244 ms |
| scene build | 381 ms | 190 ms |
| entity table and sprites | 32 ms | 16 ms |
| save (`Command::Save`) | 272 ms, the UI waits | |

**Monsters** (STATUS.md, monster arenas): 1,024 fighting monsters, 1.61 ms
median tick; the per-monster movement pass is serial.

**Odd one:** Topdown_example (6 brushes, 10 things) spends 190-290 ms in
`Scene::sync_entities`, on the UI thread. Its custom monster sprites are
small (256 px), so decoding is not it. *2026-12-24:* pictures put together from
two files (humans) are no longer made twice over, and scaling is quicker: 303 ->
226 ms. The rest is still not explained. An ordinary start no longer waits for
the views nobody sees yet ("Start-up", at the end).

## Findings, by what a player or mapper feels

1. **F5 on big maps: 0.75 s, half of it serial.** Make each distinct
   model's collision mesh and simplification on the pool before the body
   and scenery loops (the pattern `ModelBounds::read_asked` already uses),
   and keep model data from one Play session to the next. Per-model work is
   pure, so the results are the same. Expected: a first F5 near the
   bounds-reading floor, later ones much less.
2. **Soma with hundreds of moving bodies: 26 ms worst ticks at 1,000.**
   *Done, see the last section.*
   (a) A broad phase that does not degrade in piles, yielding the same pairs
   in Python's order. Algorithmic, and the biggest single gain. (b) The
   agreed design: one core, and a helper core only above a body-count
   threshold, for contact generation (each body against the world, each
   body's pairs: independent) and then the solve passes. Soma's solve is
   Jacobi (every contact in a pass reads the same velocities; each body sums
   its impulses in contact order), so it parallelises bit-identically. An
   earlier note in chat that the solver must stay serial was wrong. Profiler
   spans for every stage are in place (`fio_prof`, Debug > Profiler).
3. **Saving freezes the editor ~270 ms on a big map.** Take the level
   snapshot on the World's thread (`to_level`, ~50 ms), serialise and write
   it on a background thread; New, Open and Exit wait for the write.
4. **Opening a big map: 0.24 s + 0.19 s scene.** Opening scales poorly
   (319 -> 244 ms). Building records per object on the pool, in order, is
   the candidate; JSON parsing of one document stays serial.
5. **Very large monster battles.** The movement pass on the pool above a
   threshold, as the AI's nearest-enemy pass already is. Only matters past
   a few hundred awake monsters.
6. **First-tick spikes** (16 ms on Email_Terminals_Test): one-time setup
   done in the first tick; move it into Play start or the background. Not a
   threading change as such, but it is a visible hitch.
7. **Topdown_example's 0.2-0.3 s entity sync** on the UI thread: find what
   it does first.

## Where more threads would not help

* The Play tick on shipped maps (microseconds).
* Soma under ~200 moving bodies (under 0.1 ms a tick).
* Anything per frame that is already under ~0.1 ms: waking a worker costs
  tens of microseconds.

## Not measured (needs a real GPU)

The renderer's CPU per frame (scene publication, culling, draw lists,
shadow updates), the 2D views (drawn on the GPU from prebuilt outlines), and
the editor frame. On a machine with a GPU:

```bash
cargo build --release -p fio-app
```

```bash
target/release/fio-app --map maps/Office_1970s.json --bench-suite office.json
```

```bash
target/release/fio-app --map maps/Office_1970s.json --play-audit 20 --audit-json office_audit.json
```

## Proposed order

1. F5: models prepared on the pool, and kept between sessions.
2. Soma: broad phase, then the helper core above a threshold (done).
3. Save in the background.
4. Map open: records on the pool.
5. Monster movement pass on the pool.
6. Renderer: after measuring on a real GPU.

Each step keeps the rule: the same bits on any core count, with a test that
runs the stage on 1 and on several threads and compares.

The owner reordered this (2026-12-21): the collision grid first, because
everything that collides depends on it; the models after.

## Done: the collision grid kept between edits and Play (2026-12-21)

Play used to file the grid from the brush records at every F5, and again at
every population during Play (a moved or reshaped brush repopulates). A
callgrind of that filing (Office_1970s, 9,406 brushes, about 120 M
instructions) found it was the records' predicates, not geometry: about 60%
in `is_water_brush` and `blocks_player`, lower-casing every face's texture
name to look for "water".

Now `fio_physics::grid_prep::BrushPrep` keeps, per brush, everything the
grid derives from its record alone: its filing for both physics settings,
its pass mask, its collider (boxes and solved shape), a gravity volume's or
still water's bounds, and an angled brush's baked triangles. It is current
by the World's brush journal: a refresh forgets the brushes written since
(added and removed ones included) and works out the missing ones on every
core. The editor owns one (`Editor::grid_prep`), refreshed on the World's
owner thread after each frame's edits; F5 lends it to the session's grid
(`PlaySession::start_prepared`), whose populations file from it and keep it
current while playing; Stop gives it back, and the brushes Play changed are
worked out again at the next refresh. Movers and moving water are still
read where their runtime puts them at each population.

Guards: `fio-physics/tests/grid_prep.rs` makes random edits of every kind
(move, resize, flags, add, insert, remove, whole-record replace, writes
through `brush_record_mut`) on 7 shipped maps, hands the prep between grids
as the editor and Play do, and compares every field of the grid with one
filed from the records; it fails when invalidation is broken on purpose.
Debug builds also check every kept entry against its record at each
population, so a write that bypassed the journal panics there. A journal
cursor now names its journal, so a prep moved to another World (a map
opened) starts over instead of reading the wrong journal.

Measured, Office_1970s, release, this 4-core container (noisy):

| | before | after |
|---|---|---|
| filing the grid, 1 thread | 9.5-11 ms | 2.2-4 ms (from kept data) |
| grid part of F5 (groups, bodies, filing, bakes), 4 threads | 16.7 ms | 6.5-7.7 ms |
| grid part of F5, 1 thread | 20.6 ms | 7.3-11 ms |
| working out every brush, once after a map opens (owner thread) | - | 8.5-9 ms on 1 thread, about 5 ms on 4 |

What is left of the grid part: `Groups::attach` (about 3 ms, grouped brushes
entered as movers) and the filing itself (cells and line-of-sight lists).
The whole F5 is still 0.6-1.1 s, the models' share (next).

## Done: one model cache for the editor and Play (2026-12-21)

(In a Big World F5 asks only for the models near the start; the rest are read
ahead by a thread as the player comes nearer, `fio-sim/src/approach.rs`.)

Every F5 used to make a new asset reader, new bounds and a new collision
cache, and read, inflate, parse and simplify every model again; the
editor's collision view kept a second copy of its own. Python keeps all
three per file stamp across sessions and reads the open map's models on a
background thread (`warm_level_collision`); the Rust port had neither.

Now `fio_sim::model_cache` keeps each model's bounds, triangles and
simplified collision for the whole process, keyed by path and file stamp
(`Assets::stamp`: a loose file's path, modification time and size; an
archive member's archive, CRC and size; for simplified collision the
collision file's stamp too). An edited model or a saved `.collision.json`
is read afresh and the older version dropped. Each value is a slot filled
once, so the background read-ahead and F5 asking for the same model wait
for one reading. `prefetch` reads the files in turn and parses on every
core. The session's bounds and collision caches, and the editor's collision
view, answer from it; Play starts by reading ahead everything the map's
things need (`Want::of_world`, Python's `read_key`), and the editor reads
the same ahead in the background when a map opens (`model_cache::warm`).
The editor's simplified collision now falls back to the model when a
collision file's pieces make no mesh, as Python's `_read_simple_mesh`
does (it used to give none).

Guards (`fio-sim/src/model_cache.rs` tests): every model of four shipped
maps read ahead on 1 and 4 threads and one by one equals what the files
give read directly; two readers at once get the same value; an edited
model and a collision file saved then removed are read again (fails when
the stamp is ignored on purpose); Play on physics_test is the same cold and
warm. The full suites pass in both maths modes.

Measured, release, this 4-core container (noisy):

| | before | after |
|---|---|---|
| Office_1970s F5, nothing read yet, 4 threads | 0.63 s | 0.52 s |
| Office_1970s F5, nothing read yet, 1 thread | 1.15 s | 1.11 s |
| Office_1970s F5 after the editor's read-ahead (or a second F5) | same as first | 0.17-0.28 s |
| Lift_1970s_Test F5 after read-ahead | 0.19-0.43 s | 0.02 s |
| The read-ahead itself (background, Office_1970s) | - | 0.27-0.30 s on 4 threads, 0.87-0.92 s on 1 |

What is left of a warm Office_1970s F5 (callgrind, one thread): placing
each prop's triangles where it stands (`PlacedMesh::place` and
`MeshColumns::prepare`, about a quarter, for props and scenery), BigWorld
streaming's start (about a quarter, much of it growing vectors one push
at a time), the entity index (8%) and waking floating bodies (5%). None of
it reads a file. (A warm F5 measured slower on 4 work-pool threads than on
1 here; looked into below: it was noise.)

Not done then: the drawing side (`fio-app/src/models.rs`) read and parsed the
same model files again for the GPU (done since, see "One parse of a model"
below), and every `Assets` indexed the `.fiopak` archives again, 1-3 ms each
(done since, see "Files" below).

## Done: one parse of a model (2026-12-24)

The model cache kept what collision makes of a model, but made it from up to
two readings of the file (one looked through for its bounds, one parsed for
its triangles), and the renderer's loader read and parsed it once more. On
Office_1970s, 236 model files: 202 opened and parsed twice, 33 three times.

Now `fio_sim::model_file` opens and parses a file once. The renderer, bounds
and collision hold the same parsed model (an `Arc`, never written after), and
each makes of it, on the workers as before, what it keeps. OBJs have one
parser for all three (`fio_physics::obj`), glTFs had one (`fio_format::gltf`).

- **As a person opens a map** the models drawn come first and collision is read
  ahead once they are all there. So the open map says beforehand what it
  collides with (`model_cache::want`), and the renderer's loader, while it
  holds a parsed model, makes that too (`model_cache::note`: the bounds, and
  the triangles where they are wanted). The read-ahead then opens only what is
  not drawn, and simplifies.
- **As a script opens one** the two run at once. A file one has finished with
  is kept while the other is still to come to it: until the read-ahead holds
  all its files, and until the renderer has every model it asked for
  (`expect`, `all_taken`, `drawing_settled`; no timer). Nothing is kept where
  there is no read-ahead.
- **Bounds.** Of a file parsed whole they come with the parsing: the OBJ
  parser notes the span bounds would find, or that it cannot tell (words
  parted by unusual spaces, `1_0`), and then the text is looked through as
  before. A file wanted for its bounds alone, that no one has open, is still
  only looked through: a full parse would cost more.
- **GUI screens** on models (`gui_models`) are looked for in the file's text by
  a reader of their own, as before: one more opening, not counted below.
- **glTF with its buffers in files beside it.** Collision reads these as
  empty, the renderer reads them, so such a model is still parsed twice. No
  shipped model is one.
- **A difference.** Digits grouped by `_` in an OBJ (`1_0`) are now read by
  the renderer as Python and collision read them; it had taken them for no
  number.

Tests: `fio_sim::model_file` (bounds bit for bit for thousands of damaged
files, sharing, keeping and dropping), `fio-app/tests/models_once.rs` (a map
opened and played: each file parsed once, none held after). By hand, against
the build before: the 339 shipped models and 3,000 damaged ones give the same
bits for bounds, triangles, simplified collision (the damaged ones) and drawn
vertices, whoever reads first.

Measured, release, a 4-core cloud container (noisy), nothing drawn, medians of
7, against the build with the start-up's changes (`models_once`'s ignored test,
Office_1970s, everything loaded at once):

| | before | after |
|---|---|---|
| model files opened and parsed | 504 | 236 |
| models ready to draw | 1,018 ms | 1,005 ms |
| collision read ahead too, and the first F5 done | 1,468 ms | 1,154 ms |
| processor time, all of it | 4.1 s | 2.9 s |
| memory at the peak, over the map's own (medians of 5) | +138 MB | +124 MB |

The models are drawn no sooner to speak of: what is saved is the second and
third reading, which come after.

## Done: placed meshes kept between Play sessions (2026-12-21)

Each Mesh / Simplified model a Prop stands as (a body's height columns,
`MeshColumns`, or a scenery proxy's triangles and boxes, `MeshShape`) is
now worked out once and found again by the next F5
(`fio_sim::placed_cache`). Python makes them again at each Play start
(`_placed_mesh`).

- Key: the source mesh (the model's triangles or its simplified
  collision, as the model cache holds them, by address; the entry holds
  the mesh, so the address is not reused while the entry lives), the
  Prop's position and its basis, bit for bit. A changed model file gives
  a new source mesh, and a moved or turned Prop a new key.
- What a start does not find is worked out on every core
  (`placed_cache::fill`), then used in thing order as before.
- Only Play's start keeps what it places; spawns and debris placed while
  Play runs use what is kept but add nothing. After each start,
  `placed_cache::sweep` drops what that start did not use, so the cache
  holds one session's worth. `model_cache::clear` clears it too.
- `MeshProxy` now shares its triangles and boxes (`Arc<MeshShape>`) and
  keeps only its source and grid cells; its fields read as before.

Tests: every Mesh / Simplified model of Lift_1970s_Test and
Email_Terminals_Test (each as both shapes) gives, on 1 and 4 threads, kept
or not, what placing the model afresh gives (both fail when the key
ignores the position on purpose); moved and turned Props are other
entries; a sweep keeps exactly what was asked since the last; Lift's Play
is the same, mesh proxies and a second of ticks, with nothing kept and with
everything kept.

Measured, release, Office_1970s after the read-ahead (medians of 14
presses; the props stage is Soma's bodies, placing included):

| | first F5 | later F5 |
|---|---|---|
| props stage, 1 thread | 40 ms | 15-20 ms |
| props stage, 4 threads | 30 ms (placing spread over the 4) | 16-17 ms |

### The "slower on 4 threads" F5: noise

`load_cost play_big_map` now names Play start's stages (`fio_prof`
scopes, `FIO_PROF=1`), presses F5 `FIO_PRESSES` times and prints each
stage's median from the second press on. Office_1970s, warm, two runs
each:

| | total | entity index | scenery | props | streaming |
|---|---|---|---|---|---|
| 1 thread, run 1 | 162.9 ms | 22.3 | 31.0 | 17.3 | 64.4 |
| 4 threads, run 1 | 158.8 ms | 21.7 | 30.9 | 15.8 | 61.2 |
| 1 thread, run 2 | 186.0 ms | 26.4 | 35.5 | 20.0 | 72.3 |
| 4 threads, run 2 | 165.9 ms | 23.4 | 32.3 | 16.9 | 64.3 |

The same setting moves by up to 15% between runs, in every stage at once,
serial stages included: this container's speed varies. One press against
one press could show either side ahead. A warm F5 now hands the workers
about 0.3 ms of work, so the thread count cannot change it much either
way. What it spends is serial: BigWorld streaming's start (about 60 ms),
the scenery stage (about 31 ms: about 12 ms of it is instructions, by
callgrind, `read_asked` bounds 22%, `model_world_box` 18%, malloc 17%; the
rest is likely the model files' stamps, a `stat` each, and `Assets::new`
indexing the archives), the entity index (about 22 ms), the props stage
(about 16 ms) and preparing the bodies (about 7 ms). Those are the next
targets.

## Done: F5's serial stages, and Stop (2026-12-21)

The stages the last section left are now each read on every core and merged
in row order, so the result does not depend on the core count:

- **Streaming's start.** The active cells and tiers never read what parking
  writes, so they are settled first. Then every object is given its flags and
  tier in one pass over the columns, in place of up to three logged and
  committed passes. (A row that this hides or shows is journalled once.) The cell
  index and the grid's reading of the changes (`SpatialGrid::sync`) are
  worked out on every core too.
- **Entity index** (`EntityIndex::rebuild`): names, ids and connections read
  on every core, filed brushes first in row order.
- **Scenery:** what builds, where its box is and its proxy, on every core;
  the proxies are numbered in thing order in between.
- **Files:** a `.fiopak`'s index is read once per version of the file for
  the whole process (`assets::open_archive`; about 20 places make an
  `Assets`, and each used to index every archive again). Play start asks the
  disk about each path once (`Assets::holding`).
- **Stop** (`WriteLog::restore`): each record's values are moved back into
  place on every core. It used to copy every record twice, on one thread.

Tests: streaming's start against the same writes made one by one (records
with their key order, columns, journals, the log, a walk across cells, what
Stop gives back) on 1 and 4 threads, on a made map of 1,400 of each and
BigWorld_streaming_test; Stop's records against the old key-by-key copy for
random records, writes and editor edits; archive indexes shared until the
file changes. The full suites pass in both maths modes.

Measured, release, Office_1970s, warm: the median of a run's presses, the
quickest of three runs each, old and new taken in turn. This container's
speed varies by up to a factor of two between runs.

| | F5, 4 threads | F5, 1 thread | Stop, 4 threads | Stop, 1 thread |
|---|---|---|---|---|
| before | 175 ms | 201 ms | 91 ms | 119 ms |
| after | 119 ms | 134 ms | 47 ms | 42 ms |

By stage, 4 threads, same runs: streaming 70 -> 36 ms, entity index 26 ->
12 ms, scenery 34 -> 20 ms. One thread gains nearly as much: most of the
saving is work no longer done. What is left of streaming is mostly writing
20,000 records (about 21 ms), bound by memory more than by cores: Stop is no
quicker on 4 threads than on 1. Next: the props stage (about 17-20 ms, two
serial passes over every thing before the bodies are registered), props
prepare and gameplay start (about 7 ms each).

## Done: Soma on several cores (2026-12-21)

Finding 2. The contacts and the poses are the same bits as before, on any
number of cores.

**Less work on one core first:**

- **Broad phase** (`rigid::pairs::columns`). The sweep along x now compares
  a body only with those in the nine square columns (cells of y and z)
  around it. The same pairs in the same order, so nothing after it can
  tell. Used where the plain sweep would look at eight or more others a
  body; bodies over four times the median size are swept against all, and
  bodies that are not finite or past 1e9 units keep the plain sweep.
- **Pairs apart** are dropped at the first axis they are apart along, the
  line between their centres tried first (it was all sixteen, always).
- **`_balanced`** worked out the same sixteen sines and cosines for every
  supporting contact; now once a call. `1 / n ** 0.75` once per count.

**Then shared between cores:**

- **Body pairs:** runs of pairs, each found on its own, laid out afterwards
  in Python's order (every pair's first stage before any pair's second).
  Points in a standing model are still asked together: how OpenBLAS rounds
  them depends on how many there are.
- **World contacts:** runs of points (not where the map has solid curves,
  whose points are asked together).
- **Solve** (`solve::Part`): the bodies are cut into slabs along the longer
  of x and z, about as many contacts in each. A contact between two slabs
  is worked out by both, from the same velocities and so to the same bits,
  and each adds it to its own body, in contact order. So a Jacobi pass needs
  one meeting, not two (contacts, then bodies), and nothing is locked.

**Helpers that stay awake** (`fio_par::team`). Handed to the pool stage by
stage, this gained next to nothing: a stage is around 100 us and a pass less,
and waking a sleeping worker costs about as much. A team calls its helpers
once a step and they watch for the next stage until it ends. The World's
thread takes jobs along with them and waits only for jobs already begun, so
it does not depend on a helper turning up. The helpers are threads of their
own (`fio-team-N`), not the pool's: a pool worker that waits runs whatever
else is queued, and two teams could end up each inside the other. A test
found exactly that in the first version. Stages started inside a team's job
run inline.

**When (owner, 2026-12-21):** from 500 awake bodies (`step::SHARED_FROM`),
with one helper (`step::HELPERS`). The first version took every core from 96
bodies; the table below shows why not: up to 500 bodies one core is well
within the 16.7 ms tick, a second barely shortens it, and a third and fourth
gain little even at 1,000, while the helpers' cores are taken from the
renderer and the editor for the whole step. Below 500 Soma is on the World's
thread alone: its stages ask `fio_par::team_size()`, so none goes to the pool
by itself. In a team, pairs are shared from 192, the solve from 512 contacts,
world contacts from 2,048 points.

**Tests:** `fio-physics/tests/soma_threads.rs`: 640 boxes, drums and balls
heaped in a pit with a step, a slope and ground, every contact and body after
every step bit-equal on 1, 2 and 4 threads, under the world's gravity
and their own; the broad phase against every two bodies looked at, order
included, over 240 random sets. `fio-par`: teams over thousands of stages,
several open at once, stages inside jobs, a panic in a job.

**Measured** with a helper for every other core and from 96 bodies, which is
what the choice above was made from (`soma_cost`, release, 600 ticks, an idle 4-core container, the
best of three runs each, old and new in turn; mean / worst tick in ms):

| props | before | after, 1 thread | 2 | 3 | 4 |
|---|---|---|---|---|---|
| 50 | 0.010 / 0.60 | 0.007 / 0.42 | 0.008 / 0.46 | 0.008 / 0.45 | 0.008 / 0.49 |
| 200 | 0.061 / 2.6 | 0.048 / 2.0 | 0.055 / 2.2 | 0.045 / 1.7 | 0.046 / 1.7 |
| 500 | 1.99 / 9.3 | 1.50 / 7.2 | 1.39 / 6.6 | 1.36 / 6.2 | 1.32 / 7.2 |
| 1,000 | 8.45 / 23.0 | 6.75 / 19.6 | 5.39 / 14.3 | 5.25 / 14.1 | 4.98 / 15.8 |

At 1,000, per tick: body pairs 3.03 -> 1.12 ms, solve 1.61 -> 0.77, rest
0.87 -> 0.34, world contacts 0.69 -> 0.58. A third and fourth thread add
little. With other programs taking most of the cores the gain from threads
goes (four were then no better than one, and the worst tick can be longer: a
helper put aside in the middle of a job is waited for). What is left at 1,000
is mostly on one core: writing the poses back to the World (about 1.5 ms),
separation, rest and working out the shapes' points.

As it is now (one helper from 500 bodies, same benchmark on a busier
machine, mean / worst): 500 props 1.6 / 7.8 ms, on one core; 1,000 props
5.6 / 13.5 ms with the helper, 6.5 / 16.7 without.

## Start-up, and opening a map (2026-12-24)

The rule: **what the map shows as it opens is loaded first and waited for; the
rest is loaded once it is on the screen.** In order, on the main thread:

1. The map is read, and the camera put where it will look from.
2. A Big World map is streamed round that camera (`EditorStream::frame`)
   *before* there is a scene of it, not after.
3. `Scene::ask`: every texture the brushes name gets its id and size (their UVs
   need no more), the entities are read, and the pictures and models of what is
   shown start loading on the background pool. The GUI screens of the models
   shown are read there too (`loading::warm_screens`).
4. `Scene::sync` builds the scene while they load. A parked brush is made
   *flat*: its outlines for the 2D views, its label and its share of
   `Scene::bounds`, but no triangles and no shadow caster. Those are made when
   it is switched on, on every core from 64 brushes. (One with a tool's texture
   or a curve is made whole.)
5. `Scene::wait_for_loads` sleeps on a channel (`Textures::wake`,
   `ModelCache::wake`) that every picture and model that has come is told on. A
   model asks for its own pictures the moment it is there.
6. The window opens and is given the renderer, made meanwhile (below). After
   its first picture `App::load_rest` lets go what waited: the models first,
   for they have pictures of their own to ask for, then the pictures, with what
   Play wants at any moment (`Sprites::precache`: the players, every pose of
   the monsters); and it looks for missing files.
7. While a frame is drawn the main thread has nothing to do but wait for the
   renderer (`App::render_home`). As long as models are coming it takes them up
   there (`Scene::take_models`) and has their pictures loaded. Left to the next
   frame, each model's pictures were a whole frame later: over a second with
   the software renderer on the office map.
8. When the last of it has come (`App::rest_has_come`), the other models'
   screens and collision are read ahead (`App::warm_rest`). They share the
   background pool, so they are not begun before: nobody sees them.

What counts as shown: all that is not parked or hidden; and the icon of every
thing, for the 2D views have them all. So nothing near the camera appears late.
Two things do, for a second or so, on a Big World map: in the 2D views the
wireframes of models far away (a small box until then), and what is beyond
the streaming's radius if someone flies there at once. View > Camera > Editor >
Streaming at "Off" brings all of it, as ever.

* **Play** needs the rest: pressed before it has come, it waits behind the
  "Loading" panel and no tick runs (`App::rest_for_play`). The collision is
  read ahead from then on; what is not read by the time it is needed is read as
  Play starts, as before.
* **Kiosk mode at start** (and `--play`) has everything loaded behind the
  splash. **A game package** at start opens an empty Fio first and then the
  package's map, whose rest is waited for behind the panel, for it is played.
* **Nothing may wait on the background pool** (`fio_par::background`): it has
  one thread less than there are cores. What measured the colours that screens
  throw (`aux_lights`) waited there for its next job and so held a thread for
  good, on two cores the only one; and since a thread that waits for the rest
  of its batch takes up other work meanwhile, a batch of models could end up
  under it and never be done. Work that comes one by one now goes to the pool
  one by one.
* **`[Editor] preload_assets` off:** the same order, and nothing is waited for.
* **Scripts and tests** (`--frames`, `--bench`, no window) have everything at
  once, in the order they always had, and wait for all of it.
* **Which pictures are kept small.** Ids and layers are given when a picture is
  *asked for*, not when it is decoded, so waiting changes neither. Only the
  order of asking is another: the players and the monsters' poses now come
  after the things' icons and the near models' pictures. It matters only past
  the budget for textures (`DATA_LAYOUT.md`, "The textures' memory") or 2,048 of
  one size; what is near is then the sharper.
* **A model** goes from its file to its mesh on one core, and is sent as soon as
  it is done. It went with its whole batch through four stages, each as slow as
  its slowest.
* **A human's picture** (`monster_looks`) is put together once, as it is
  decoded. Its size is read from the two files' headers.
* **Scaling** (`resample.rs`) is the image crate's own sum, byte for byte, taken
  row by row.
* **The splash** keeps its picture as the window shows it and draws a running
  count at most 15 times a second. Its bar never goes back.

`FIO_LOAD_TIMES=1` prints each stage, and how long after the first picture the
rest had come. Figures: PERFORMANCE.md, "Start-up". Tests:
`fio-app/tests/shown_first.rs` (every shipped map with every other brush parked:
the same bounds and 2D views, and the same triangles once they are switched on;
what is loaded before what; the same ids as when all is asked for at once; a
model that comes between two frames), `fio-app/src/start_up_tests.rs` (Play
pressed at once with `preload_assets` on and off, streaming switched off at
once), `aux_lights` (no thread of the pool is kept), `resample`, `splash`.

## Done: the renderer made while the map is read (2026-12-24)

The renderer used to be made on the main thread, whole, after the map, its
pictures and its models, though it needs none of them.

* `fio-gfx-start` (`fio-app/src/gfx_start.rs`) starts before the map is read:
  instance, adapter, device, then `Gfx::make`: every layout, buffer and pass.
  It waits only for the window's surface, which the main thread makes (macOS
  wants window and surface there) and sends it; the thread hands the `Gfx`
  back and ends. The adapter is asked for without a surface. wgpu takes the
  first in its order that can draw to the surface, so if the first of all
  can, it is the same one; if it cannot, or the thread failed, the main
  thread makes the renderer as before (`Gfx::new`).
* Pipelines are made late (`later.rs`). A pass describes them as it would to
  wgpu and holds a `later::RenderPipeline`: a `OnceLock` and the description,
  made by whoever needs it first. Two who need one at the same time: one
  makes it, the other waits. What a pipeline is does not depend on who made
  it, so neither does the picture.
* `fio-pipes-N` make them ahead of use, in three calls: while the map is read,
  what nearly every first picture draws with; once the window is there, the
  rest of the renderer in use (the ground's only if the map has any); after
  the first picture, on one thread more, everything else, so that Play and
  the other renderer find theirs made. Half the cores, four at most, for the
  first two. They end before the program does (`later::Device::stop`).
  (Of Advanced this is no longer so: see below.)
* A script's run (`--frames`, `--bench`, `--bench-suite`, `--play-audit`)
  makes them all before its first frame and stops at one that fails, as
  before; the measuring ones do not start the thread, whose work would be in
  the map's figures.

Tests: `later.rs` (made once by eight threads at a time; one that fails; one
wgpu refuses, on a thread and where it is drawn with) and `gfx_start.rs`
(every pipeline Fio has is made; the lists of names match the shaders).
Figures: PERFORMANCE.md, "The renderer at start".

### Full lighting, when it is asked for (2026-12-24)

(Advanced here is full lighting, Classic simple lighting: one renderer since 2026-12-28.)

Of what is above, `Gfx::make` now makes Classic alone, and `later::Device` has
Classic's pipelines alone. Advanced has a `later::Device` of its own
(`Device::checked`), made with the rest of it when it is picked
(`fio-app/src/advanced.rs`; the rule is in ARCHITECTURE.md):

* **Saved in the settings**: `fio-gfx-start` makes it after Classic's groups,
  while the map is read, and its threads make its pipelines. The main thread
  waits for them before the first picture (`Gfx::finish_advanced`), but not
  for the ground's on a map without a terrain.
* **Picked while running**: the layouts, textures and descriptions are made on
  the UI thread (3 ms), the pipelines by `fio-pipes-N`. Classic draws until
  they are all there; `Gfx::apply` looks once a frame until then, and not
  after.
* **Never picked**: nothing. `gfx_start::rest` makes Classic's others after the
  first picture, no longer Advanced's.
* The card's callbacks (`gfx::Trouble`) come on any thread and only write down
  what they are told. The main thread reads it when the renderer is home, and
  there makes the graphics again if it must.
