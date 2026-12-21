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
* On the pools, in input order (the same result on any core count): map
  load (brush meshes and 2D outlines), texture decode and mips, models
  loaded for drawing, model bounds and collision files read at Play start,
  monster AI (nearest enemy, write log) above a row threshold, ground-ray and
  wall-overlap batches, asset browser thumbnails, sky and fog fields, HD
  material maps.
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
small (256 px), so decoding is not it. Not yet explained.

## Findings, by what a player or mapper feels

1. **F5 on big maps: 0.75 s, half of it serial.** Make each distinct
   model's collision mesh and simplification on the pool before the body
   and scenery loops (the pattern `ModelBounds::read_asked` already uses),
   and keep model data from one Play session to the next. Per-model work is
   pure, so the results are the same. Expected: a first F5 near the
   bounds-reading floor, later ones much less.
2. **Soma with hundreds of moving bodies: 26 ms worst ticks at 1,000.**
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
fio-rs/target/release/fio-app --map maps/Office_1970s.json --bench-suite office.json
```

```bash
fio-rs/target/release/fio-app --map maps/Office_1970s.json --play-audit 20 --audit-json office_audit.json
```

## Proposed order

1. F5: models prepared on the pool, and kept between sessions.
2. Soma: broad phase, then the helper core above a threshold.
3. Save in the background.
4. Map open: records on the pool.
5. Monster movement pass on the pool.
6. Renderer: after measuring on a real GPU.

Each step keeps the rule: the same bits on any core count, with a test that
runs the stage on 1 and on several threads and compares.
