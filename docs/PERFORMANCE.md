# Performance of Fio 4.0 (Rust)

The state of this document: **the baseline is taken**; what has been
optimised since is under "Kept changes". What a real graphics card makes of the
frozen build is under "On a real graphics card".

Every figure below was measured, on the machine described (the container, unless it says the Mac), in a release
build with nothing else running. Where something was only read in the code
it says so.

## The rule: the same look for less

The owner's standing rule for every map and every change: if it can look the
same and cost less, it does. So each map gets Autocaulk with **Same light with
less overlap**, and the pictures before and after are compared. Where a
difference can be seen, the look wins and that part stays as it was.

## The machine

A cloud container. It decides what the figures below can and cannot say.

| | |
|---|---|
| Processor | Intel Xeon, 2.1 GHz, **4 cores**, one thread each |
| Memory | 16 GB |
| Graphics card | **none**: Vulkan through llvmpipe (LLVM 20.1.2), drawing on the CPU, under Xvfb 1280x800 |
| Sound device | none |
| System, compiler | Linux 6.18 x86-64, rustc 1.97.0 |

So:

* Simulation figures (ticks, F5, loading, saving, monsters, physics) are
  real, for a slow four-core x86 machine. An Apple M5 will be several times
  faster per core; the *shape* (which map, which stage, how it grows) is
  what carries over.
* **Every figure that draws is the software renderer's and is not a
  graphics figure.** They are recorded so that the commands are known to
  work, and marked. No graphics improvement will be claimed from here.
* "8 or more threads" cannot be measured on four cores. Eight workers on
  four cores were run to show that the results do not change; the timing
  says nothing about an eight-core machine.

## What was measured: the baseline

The frozen build `2db7d6ca`, with two changes that alter no behaviour of
Fio: the measuring tools print the 99th percentile and the worst case
(`0018c9f`), and `play_digest` can read the office map from its pack
(`11a6ce3`; without it the tick timings stop at that map).

The raw output of every run, and every table in full, is in
`tests/bench/review/baseline-container/` (`SUMMARY.md` there). What follows is the
part that matters. "Spread" is the lowest and highest of the repeats'
medians.

### Play: the cost of a tick

`PLAY_TIME=1 cargo test --release -p fio-diff --test play_digest --
--ignored --nocapture`. Each map is played 3,600 ticks (a minute) by three
scripts: `walk` (forward, turning), `rove` (all over the map, shooting and
using) and `pair` (two players: the simulation's side of split screen), on
1, 4 and 8 workers. Five repeats. A tick has 16.7 ms at 60 Hz.

Two of the shipped maps are Big World maps (an enabled `bigworldsettings`
entity, activation radius 2,048): `BigWorld_streaming_test` (3,604 plain
brushes, 44 things) and **`Office_1970s`**, the only one furnished as a
game would be (9,406 brushes, 10,165 things). So the office rows below
*are* the Big World streaming measurement; the test map is too light to
show its cost.
This first table keeps the far cells in memory, as the command above does.
The app does not: see the table after it.

| map | script | median ms (spread) | p99 ms | worst ms |
|---|---|---|---|---|
| Simple_Map_Test (small) | walk | 0.0011 (0.0009–0.0017) | 0.003 | 0.10 |
| Simple_Map_Test | pair | 0.0022 (0.0019–0.0041) | 0.010 | 0.50 |
| **Office_1970s** (Big World, furnished) | walk | 0.066 (0.061–0.078) | 0.58 | 8.4 |
| **Office_1970s** | **rove** | 0.20 (0.19–0.24) | **17.8** | **55.5** |
| **Office_1970s** | **pair** | 0.74 (0.61–0.93) | **14.6** | **33.4** |
| BigWorld_streaming_test (Big World, bare) | walk | 0.0083 (0.0079–0.0085) | 0.19 | 2.3 |
| BigWorld_streaming_test | rove | 0.014 (0.013–0.017) | 0.41 | 6.2 |
| BigWorld_streaming_test | pair | 0.022 (0.018–0.023) | 0.48 | 6.0 |
| Terrain_Test_medium | walk | 0.0018 (0.0011–0.0021) | 0.003 | 1.0 |
| Terrain_Stacked_Test | rove | 0.0027 (0.0026–0.0038) | 0.019 | 2.9 |
| MonsterTest | rove | 0.0037 (0.0033–0.0041) | 0.033 | 0.67 |
| physics_test | rove | 0.0050 (0.0047–0.0073) | 0.056 | 0.51 |
| Portal_Test | rove | 0.0045 (0.0030–0.0083) | 0.035 | 6.4 |

(One worker. "Worst" is the worst tick of all five repeats.)

### Play on a Big World map as the app plays it: far cells on the disk

In the app, F5 on a Big World map puts what is far from the player on the
disk (`owner.rs` `stream_play`), unless the map sets `keep_in_memory`;
neither shipped Big World map does. `PLAY_DISK=1` makes `play_digest` do
the same. Seven rounds, memory and disk turn about in one sitting, one
worker (`baseline-container/interleaved/frozen/`).

| | | median ms (spread) | mean | p99 ms | worst ms |
|---|---|---|---|---|---|
| Office_1970s, walk | in memory | 0.065 (0.060–0.087) | 0.11 | 0.57 | 9.4 |
| | **on disk** | 0.057 (0.054–0.065) | 0.12 | 0.59 | 10.9 |
| Office_1970s, rove | in memory | 0.20 (0.19–0.25) | 0.82 | 18.0 | 54.9 |
| | **on disk** | 0.26 (0.22–0.30) | 1.11 | **20.3** | **69.0** |
| Office_1970s, pair | in memory | 0.65 (0.61–0.76) | 1.57 | 13.8 | 27.3 |
| | **on disk** | 0.68 (0.65–0.74) | 1.76 | **16.0** | **46.0** |
| BigWorld_streaming_test, rove | in memory | 0.017 (0.014–0.018) | 0.041 | 0.47 | 6.4 |
| | on disk | 0.014 (0.013–0.016) | 0.059 | 1.79 | 4.6 |

(As first run, the roving scripts of a `PLAY_DISK` run stood still whenever
their next target was on the disk, so they timed a shorter journey. Mended
before these figures were taken: `REVIEW.md`, fixed, no. 16.)

**What it says.** Every shipped map but one plays in a few thousandths of a
millisecond a tick. The one is the office map, and what costs there is Big
World streaming of a furnished map: when the player moves about it the median
tick is still under a third of a millisecond, but one tick in a hundred
takes 16 to 20 ms and the worst take 46 to 69 ms (three or four frames lost
at 60 Hz). Keeping the far cells on the disk, against keeping them in
memory, adds about a third to the roving tick's mean, an eighth to its p99
and a quarter to its worst; walking a short way it adds nothing. That is
the simulation's one hot spot on the shipped maps; it is in the tail, not
the median, and it is streaming, not the size of the map as such (walking,
the same map ticks in under 0.1 ms).

The container's disk is a network volume of unknown speed. On the Mac's
own SSD the disk part may weigh less: the script below measures both.

**How far to trust a figure from this container.** The same build and the
same command, at three times in one night, gave an office `rove` (in
memory) median of 0.20, 0.25 and 0.20 ms, a mean of 0.81, 0.96 and 0.82 and
a worst of 55, 77 and 55: the machine itself moves by a fifth or more
between sittings, far more than the spread of five repeats run back to
back. So the tables here are good for the shape and for anything
compared within one sitting, and **every before-and-after in Part 3 will be
run turn about** (frozen, mine, frozen, mine) in one sitting, as the table
above and the one under "The review's fixes" were.

### Play: 1, 4 and 8 workers, and one core

| Office_1970s, far cells in memory | 1 worker | 4 workers | 8 workers (on 4 cores) | 1 core only (`taskset -c 0`) |
|---|---|---|---|---|
| walk, median ms | 0.066 | 0.064 | 0.058 | 0.073 |
| rove, median / p99 / worst | 0.20 / 17.8 / 55.5 | 0.21 / 17.8 / 64.0 | 0.23 / 19.0 / 57.9 | 0.23 / 19.3 / 57.7 |
| pair, median / p99 / worst | 0.74 / 14.6 / 33.4 | 0.71 / 13.7 / 33.9 | 0.64 / 13.7 / 37.7 | 0.74 / 14.3 / 39.9 |

**What it says.** The number of workers makes no difference a repeat would
not also make: the tick is one thread's work on these maps, and so are its
spikes. With the far cells on disk it is the same (`rove` p99 20.8, 20.8
and 20.2 ms on 1, 4 and 8 workers; `pair` 16.4, 14.8 and 15.3; five
repeats, one sitting). (`RAYON_NUM_THREADS=1` does not hold Fio to one
core: the background pool and the helper threads stay. `taskset` does.)

### Monsters

`ai_crowd crowd_tick_cost` and `monster_arena arena_cost`: the AI step
alone, milliseconds per AI tick, three repeats.

| awake monsters | 1 thread (spread) | all 4 cores (spread) |
|---|---|---|
| 64 (crowd) | 0.041 (0.040–0.046) | 0.050 (0.038–0.055) |
| 256 | 0.142 (0.137–0.143) | 0.166 (0.135–0.168) |
| 512 | 0.431 (0.372–0.460) | 0.582 (0.463–0.664) |
| 1,024 | 1.42 (1.13–1.46) | 1.19 (1.03–1.28) |
| 2,048 | 3.23 (2.94–3.48) | 2.42 (2.24–2.60) |
| 1,024 fighting (arena 8 x 128) | 2.03 (1.98–2.25) | 1.87 (1.85–2.22) |

**What it says.** A thousand monsters cost 1.4 ms of a 16.7 ms tick. Using
all cores is *slower* than one from 64 to 512 monsters and gains a quarter
at most above that: the cores are not earning their keep here.

**Not covered:** monsters walking by a navigation mesh. No shipped map has
navigation, and these crowds do not use it. It needs a map made for it
(Part 3, if wanted).

### Physics bodies

`soma_cost`: props dropped into a walled pit, 600 ticks, three repeats.

| moving props | mean tick ms (spread) | worst tick ms |
|---|---|---|
| 50 | 0.015 (0.015–0.016) | 0.90 |
| 200 | 0.059 (0.058–0.065) | 3.0 |
| 500 | 1.94 (1.83–2.11) | 9.0 |
| 1,000 | 5.81 (5.57–6.40) | **18.4** |

**What it says.** Fine to 200. Between 200 and 500 the cost rises
thirty-fold for two and a half times the bodies, and at 1,000 the worst tick
is over the 16.7 ms a frame has.

### F5 (Play start) and Stop on the office map

This times `PlaySession::start` and `stop`. The app does one thing more
after it on a Big World map, which this command leaves out: it writes the
far cells to the disk (`stream_play`). That step has no timing of its own
yet; it is inside the app's figures only.

`FIO_PROF=1 FIO_PRESSES=14 cargo test --release -p fio-app --test load_cost
play_big_map -- --ignored --nocapture`, five repeats.

| | median ms | spread |
|---|---|---|
| First F5 (nothing read yet) | 422 | 382–451 |
| Later F5 (median of presses 2 to 14) | 117 | 109–128 |
| of which: streaming | 36 | 35–38 |
| scenery | 25 | 20–33 |
| props | 17 | 16–18 |
| entity index | 9 | 8–10 |
| Stop | 46 | 44–48 |

In the first press about 270 ms on each of the four threads is "model
prefetch": the models read and prepared.

**Only what is near is set up.** The figures above are from before a Big
World left its far bodies and model collision to be made as the player comes
near (`fio-sim/src/approach.rs`). Before and after, in turn, with 800 monsters
(`cargo test --release -p fio-diff --test monster_scale
play_start_cost -- --ignored --nocapture`, three rounds of 15 presses, 4
threads):

| | before, ms | after, ms |
|---|---|---|
| Office, later F5, median of each round | 43.1–45.0 | 31.9–34.1 |
| Office, later F5, quickest press of each round | 41.9–42.8 | 30.1–32.1 |
| Office, first F5, each round | 288–306 | 242–261 |
| `spread`, later F5, median of each round | 5.7–5.9 | 5.7–5.9 |

Walking the whole office map then costs no more a tick: with each tick timed
at its quickest of 8 runs (`RUNS=8 WORKERS=1 SCENES=office`,
`whole_tick_cost`, three rounds), the worst is 2.78–2.94 ms before and
2.73–2.80 after, p99 1.54–1.73 and 1.58–1.61, the mean 0.63–0.64 and
0.62–0.63 ms.

### Loading and saving

| | median | spread | from |
|---|---|---|---|
| Office map, file to World | 327 ms | 276–395 | `load_cost open_big_map`, 5 repeats |
| Office map, file to a World ready to draw (models and textures waited for) | 3,378 ms | one run of 3 loads | `--bench-suite` `load_ms` |
| Office map saved | 198 ms | one run of 3 saves | `--bench-suite` `save_ms` |
| BigWorld map, ready to draw | 189 ms | one run | `--bench-suite` |
| Small map, ready to draw | 4.8 ms | 4.7–7.5 | `--bench-suite`, 5 repeats |
| Memory the office map's records take | +105 MB | | `load_cost big_map_records_memory` |

From `load_cost load_cost_per_map` (five repeats), the entity tables of four
small maps take far longer than their size suggests:

| map | things | entities ready, ms |
|---|---|---|
| _SHOWCASE | 59 | 505 |
| Wet_Decal_Test | 9 | 400 |
| Topdown_example | 10 | 275 |
| Elevator_Test | 53 | 104 |
| Office_1970s | 10,165 | 20 |

### Memory

| | |
|---|---|
| Simulation alone, office map, a minute of Play (3,600 ticks, `rove`), far cells in memory | peak 176 MB |
| The same, an hour's worth (216,000 ticks) | peak 185 MB (+9 MB) |
| A minute, far cells **on disk** (as the app plays it) | peak 205 MB |
| An hour's worth, far cells on disk | peak 213 MB (+8 MB) |
| Resident through ten minutes' worth, sampled twice a second: in memory / on disk | 177 to 179 MB / 207 to 210 MB, flat in both |
| Whole program at rest in Play, small map (`--play-audit`) | 582 MB *with the software renderer* |
| Whole program in Play, office map (`--play-audit`) | 2,050 MB *with the software renderer* |

The simulation does not grow in any way that matters over an hour, either
way. Over that hour the tick itself was slower than over the first minute
(in memory: median 0.31 ms against 0.22, p99 21 against 17, worst 102; on
disk: median 0.44 against 0.26, p99 31 against 20, worst 131): either the
longer walk reaches heavier parts of the map or something slows as Play
goes on. Not yet known which; first on the list for Part 3.

**Keeping the far cells on the disk did not lower the simulation's
resident memory on the office map: it was 30 MB higher** (208 MB against
177), while the roving tick cost about a third more. Two cautions
before reading much into it: resident memory is what the system has given
the program, and the allocator here (glibc) may keep what Fio has freed, so
this does not show how much Fio holds live; and the Mac has a different
allocator and a faster disk. It is a figure to take again on the Mac, and
then a question for the owner rather than something to change: disk paging
is a feature, and at 10,000 things it may simply be below the size it is
meant for.

The whole-program figures include the software renderer keeping every
texture in ordinary memory. They are not what a machine with a graphics
card will show. An hour of Play *with* drawing was not run here (at 14
frames a second it would say nothing): it is in the Mac commands.

### Program size and start-up

| | |
|---|---|
| `fio-app`, release as the workspace builds it (thin LTO, line tables kept) | 291.0 MB |
| The same, stripped | 41.6 MB |
| Start to first frame and out, small map | 4.9 s (4.7–5.2), 5 repeats, **software renderer** |
| The same, office map | 13.0 s (11.5–13.8), **software renderer** |

Of the 4.9 s, about 3 s is the software driver compiling the drawing
pipelines (sampled with a debugger: the main thread sits in
`create_render_pipeline`; since changed, see "The renderer at start"). Start-up has to be measured on the Mac. One
thing seen in passing: the user packs are listed twice at start, three
seconds apart ("[Assets] User pack …" printed twice); whether they are read
twice was not followed up. (Before "Start-up: what a map shows is loaded first",
under "Kept changes".)

### Figures that draw (software renderer: not graphics figures)

Recorded to show the commands work and to have this container's numbers
beside a later run on the same container.

| | small map | office map |
|---|---|---|
| Editor frame, whole window, wall ms (median) | 13.6 | 14.3 |
| Editor frame, UI thread's CPU ms (median / p99 / worst) | 1.04 / 1.77 / 3.03 | 2.54 / 4.46 / 4.61 |
| Three 2D views drawn, ms | 6.1 | 753 |
| Play frame drawn at 640x360, ms | 7.2 | 1,814 |
| `--bench 100 --bench-size 1280x720`, ms a frame | 40.3 (36.9–42.5) | not run |
| `--play-audit 20`: ticks a second / paints a second | 59.8 / 26.9 | 59.2 / 14.4 |
| `--play-audit 20`: cores used by main / fio-sim / fio-render | 0.07 / 0.00 / 0.02 | 0.15 / 0.02 / 0.02 |

The one line here that is Fio's own: in the audit the simulation keeps its
60 ticks a second on the office map while the software renderer manages 14
frames, and Fio's own threads use about a fifth of one core between them.

## The commands, as checked

Run from the repository's root unless it says otherwise.

| Command | Checked | Note |
|---|---|---|
| `fio-app --map maps/X.json --bench-suite OUT.json [--suite-frames N]` | works | The office map takes about 25 minutes on a software renderer. `--map maps/Office_1970s.json` finds the map inside its pack. |
| `fio-app --map maps/X.json --play-audit 20 --audit-json OUT.json` | works | `--play-console splitscreen` added to it gives split screen. |
| `fio-app --bench N --bench-size 1280x720` | works | Printed no p99 and no worst frame: added (`bench … p99 … worst`). |
| `fio-app --map maps/X.json --play --frames N` | works | Its last lines say what a frame wrote to the GPU's buffers (`buffer uploads a frame`: writes, bytes, copies, batches). |
| `cargo test --release -p fio-app --bin fio-app what_writes_cost -- --ignored --nocapture` | works | N small buffer writes a frame, each on its own against gathered (`uploads.rs`), on this machine's driver. |
| `cargo test --release -p fio-app --test scene_cost -- --ignored --nocapture` | works | What the Scene holds, writes and costs over 1,200 frames of the office map. `FIO_DISK=1`: far cells on the disk. |
| `PLAY_TIME=1 cargo test --release -p fio-diff --test play_digest -- --ignored --nocapture` | **failed** on the frozen build | Stopped at the office map (in a pack). Mended, `11a6ce3`. |
| The same with `PLAY_DISK=1` (far cells on the disk, as the app plays a Big World) | ran, but **measured the wrong thing** | The roving scripts stood still for every target on the disk. Mended, `26a7960`. |
| `FIO_PROF=1 FIO_PRESSES=14 cargo test --release -p fio-app --test load_cost play_big_map -- --ignored --nocapture` | works | `HANDOFF.md` gave it without `--ignored`, which runs nothing. Corrected. |
| Debug > Profiler | not checked | Needs a person at the window. |
| `fio-rs/bench/run.py` | not used | As asked. |

`xvfb-run -a -s "-screen 0 1280x800x24"` goes before `fio-app` where there
is no screen.

## On a real graphics card: the frozen build on an Apple M5

The owner's MacBook (Apple M5, 10 cores, 24 GB, macOS 27.3, on its charger, low
power mode off), 24 December 2026. The program is the one GitHub built
(run 51610125623, `bc55057e`), unpacked in a folder of its own with settings of its
own. The usual applications were open, with little to do.

**A picture alone**: `--play --bench 120 --bench-size 1920x1080`, the player's
view turned once round at the start of each map, each picture begun when the
one before it was finished by the card. Medians of three runs, ms:

| Map | Classic | Advanced |
|---|---|---|
| Simple_Map_Test | 1.0 | 2.3 |
| Terrain_Test_medium | 1.0 | 1.8 |
| Portal_Test | 1.2 | 2.7 |
| _SHOWCASE | 2.3 | 4.7 |
| conference_room (has radiosity on) | 2.8 | 7.2 |
| **Office_1970s** | **31.3** | **44.5** |
| Office_1970s at 960x540 | 31.1 | 39.5 |
| Office_1970s at 320x180 | 30.7 | 37.6 |

**Play as it is played**: `--play-audit 15`, the whole window (3D view 2840x1687),
held to 60 pictures a second:

| Map | Classic | Advanced |
|---|---|---|
| conference_room | 60 a second | 60 a second |
| Office_1970s | 27 a second | 18 a second |

Ticks were 60 a second in all four.

**Since then, models out of the camera's view are left out** (`452926c1`). The same
Mac and program settings, the two builds turn about, medians in ms:

| Map | Classic, before | now | Advanced, before | now |
|---|---|---|---|---|
| **Office_1970s**, 1920x1080 | 31.3 | **11.8** | 44.5 | **20.7** |
| Office_1970s at 960x540 | 31.1 | 10.8 | 39.5 | 15.9 |
| Office_1970s at 320x180 | 30.7 | 10.5 | 37.6 | 13.3 |
| Office_1970s in Play, whole window | 27 a second | 60 a second | 18 a second | 52 a second |

The other five maps take what they took. All of it is of the office map as it was on
that day; its corridors were widened after, and it has not been timed since. The
text and the table below are of the build before.

**The office is slow for its models, not its pixels.** A picture 36 times smaller
takes Classic the same time. With Object distance at 25 % it takes 9.7 ms for
35.4 in Classic and 17.7 for 45.2 in Advanced; no other row takes off more than a
seventh. The map has 9,458 models of 58 million triangles; 7,790 of them, 49
million, lie within the view distance of the start (counted from the map and its
model files, so without what the streaming has not brought in).
`passes/models.rs` (`near_runs`) leaves a model out only when it is past the view
distance, **not when it is behind the camera**, as `cull.rs` does for brushes.
Over all directions about 31 % of those triangles lie within 55 degrees to either
side of the way one looks (5 to 73 %). So leaving out what is out of view should
take off much of the time; how much has not been measured. The dearest are
`Terminal_70s.obj` (329 of them, 28,766 triangles each) and `Task_Chair_70s.obj`
(416 of 16,612), which have no simpler shape for far away.

**Antialiasing and radiosity**, `--bench 20 --bench-rows all` at 1920x1080, ms:

| | _SHOWCASE Classic | _SHOWCASE Advanced | Office Classic | Office Advanced |
|---|---|---|---|---|
| Antialiasing off | 2.5 | 5.9 | 35.4 | 46.9 |
| Edge filter | 2.7 | 6.0 | 35.4 | 47.0 |
| 2 samples | 2.8 | 5.5 | 36.1 | 50.0 |
| 4 samples | 2.9 | 6.1 | 37.7 | 52.6 |
| 8 samples | 3.4 | 8.0 | 39.7 | 58.1 |
| Radiosity off | 2.6 | 6.0 | 35.4 | 47.4 |
| Radiosity on | 2.6 | 6.1 | 35.4 | 47.5 |

The Mac grew some 5 % slower in the course of a table, so a row is to be held
against its neighbours and not against the first; differences under about 10 %
on _SHOWCASE and 5 % on the office are noise. (The edge filter's figure in
Advanced is the frame limit's rows', which draw the same.) In Advanced the
picture after a table was not the same to the byte as the one before; in Classic
it was. That was not looked into.

Not timed there: split screen, mirrors, the editor's 2D views, an hour of Play.

## The review's fixes: is play unchanged?

The fixes of Part 1 are not optimisations, but they touch the simulation
(monsters and pick-ups made during Play, the Player Start, terrain), so the
same proof was asked of them as will be asked of every Part 3 change.

**Digests.** `PLAY_OUT=DIR cargo test --release -p fio-diff --test
play_digest -- --ignored --nocapture` plays every shipped map for a minute
under each of the three scripts, on 1 and on 8 workers, writes a digest of
the whole state every 60 ticks, and saves every map again. Run on the
frozen build and on `4.0-review`, and the two folders compared:

| | frozen against fixed |
|---|---|
| 234 play digests (39 maps, 3 scripts, 1 and 8 workers) | **all the same**; 1 and 8 workers agree in both |
| 39 maps saved again | 28 the same byte for byte; 11 differ only in `created`, which a map saved without one is given at the moment of saving (so they differ between any two runs of one build) |
| The two Big World maps with the far cells on the disk, 12 digests | **all the same**, and each the same as its in-memory digest |

**Times.** Frozen and fixed turn about, seven rounds in one sitting, one
worker (`baseline-container/interleaved/`):

| | frozen: median (spread) / p99 / worst ms | fixed: median (spread) / p99 / worst ms |
|---|---|---|
| Office_1970s walk | 0.065 (0.060–0.087) / 0.57 / 9.4 | 0.068 (0.059–0.077) / 0.60 / 8.2 |
| Office_1970s rove | 0.20 (0.19–0.25) / 18.0 / 54.9 | 0.21 (0.19–0.27) / 18.0 / 70.4 |
| Office_1970s pair | 0.65 (0.61–0.76) / 13.8 / 27.3 | 0.71 (0.60–0.77) / 13.7 / 27.4 |
| Office_1970s rove, on disk | 0.26 (0.22–0.30) / 20.3 / 69.0 | 0.26 (0.23–0.31) / 20.3 / 81.8 |
| Office_1970s pair, on disk | 0.68 (0.65–0.74) / 16.0 / 46.0 | 0.72 (0.63–0.79) / 15.8 / 46.4 |
| BigWorld_streaming_test rove | 0.017 (0.014–0.018) / 0.47 / 6.4 | 0.017 (0.015–0.017) / 0.48 / 6.0 |

No difference that the spread does not cover. (The single worst tick of a
run is the least steady figure here: it moves by a quarter from run to run
of one build.)

What a mapper or player sees differently after the fixes is listed in
`REVIEW.md`; none of it is in the paths timed here.

## Kept changes

### The tick's stages go over what is awake (2026-12-24)

Timers, delayed inputs, doors and movers, what is carried, lights, Effects and
explosives, cutscenes, looping sounds. What each went over and goes over now,
the times and what is left: [DATA_LAYOUT.md](DATA_LAYOUT.md), "The stages between
the player and the physics". 38 maps played by three scripts for 1,800 ticks
(`play_digest`), at 1 and at 8 workers, are to the last bit what they were.

### Data layout, and monsters by tier (2026-12-24)

What was changed and why: [DATA_LAYOUT.md](DATA_LAYOUT.md). Same container as
above (4 cores, no graphics card), release builds with LTO, old and new turn
about. "Before" is the branch with the review's fixes in. `Office_1970s` is
the **Big World demonstration map**, and so the streaming's worst case, not an
ordinary map. `BigWorld_streaming_test` is no longer shipped; it is kept with
the maps of the tests, in `tests/diff/maps/`.

**In the container.** A tick on the office map (3,600 ticks, middle of 5 runs,
ms):

| Far cells, script, workers | Median | Mean | p99 | Worst |
|---|---|---|---|---|
| on disk (as the app plays it), rove, 1 | 0.176 → 0.178 | 0.89 → 0.65 | 16.8 → 9.0 | 53 → 34 |
| on disk, rove, 4 | 0.172 → 0.176 | 0.87 → 0.60 | 16.6 → 6.9 | 53 → 26 |
| on disk, pair, 1 | 0.614 → 0.474 | 1.44 → 0.99 | 13.3 → 8.0 | 27 → 26 |
| on disk, pair, 4 | 0.609 → 0.475 | 1.42 → 0.96 | 12.6 → 6.8 | 24 → 24 |
| in memory, rove, 1 | 0.153 → 0.153 | 0.71 → 0.50 | 15.7 → 8.2 | 47 → 30 |
| in memory, rove, 4 | 0.149 → 0.153 | 0.69 → 0.45 | 14.6 → 5.8 | 47 → 22 |
| in memory, pair, 1 | 0.574 → 0.455 | 1.32 → 0.88 | 11.7 → 6.9 | 21 → 19 |
| in memory, pair, 4 | 0.573 → 0.458 | 1.30 → 0.85 | 10.5 → 5.9 | 20 → 16 |

A roving player's median has not moved, nor two players' worst with the cells
on the disk. **The worst ticks still miss a 60 Hz frame here**; what is left in
them is mostly the switching of cells (DATA_LAYOUT.md, "Left", 3).

A tick on the old streaming map, bare but with monsters (1 worker, middle of
15 runs, ms):

| Script | Median | Mean | p99 | Worst |
|---|---|---|---|---|
| rove | 0.0140 → 0.0050 | 0.030 → 0.029 | **0.32 → 0.52** | 4.4 → 3.3 |
| pair | 0.0183 → 0.0087 | 0.036 → 0.034 | **0.34 → 0.53** | 4.4 → 3.3 |

The median is the monsters by tier and the comparisons not made. **p99 is
worse**, and on the M5 too. The old engine with nothing but the two faults put
right (hidden brushes leaving the grid, which has it filed again) had it at
0.83 and 1.30 in an earlier sitting, so it is most likely the price of being
right; that build had no LTO, so this is a pointer and not a measurement.

**On an Apple M5** (10 cores, macOS, the Mac otherwise idle; `0d38ee1a`
against `e6d3084f`, turn about; no window, so nothing drawn). Middle of 4 runs
for the first four rows, the far cells on the disk **as the app plays it**; of
5 for the next two; of 15 for the old map. ms:

| Map, script, workers | Median | Mean | p99 | Worst |
|---|---|---|---|---|
| Office, on disk, rove, 1 | 0.088 → 0.091 | 0.50 → 0.36 | 10.3 → 5.3 | 27.8 → 16.8 |
| Office, on disk, rove, 10 | 0.088 → 0.091 | 0.50 → 0.34 | 10.5 → 5.3 | 28.0 → 12.5 |
| Office, on disk, pair, 1 | 0.341 → 0.255 | 0.80 → 0.52 | 6.4 → 4.6 | 13.9 → 14.2 |
| Office, on disk, pair, 10 | 0.340 → 0.255 | 0.80 → 0.51 | 6.3 → 4.6 | 14.1 → 13.2 |
| Office, in memory, rove, 10 | 0.079 → 0.081 | 0.36 → 0.21 | 6.6 → 2.0 | 23.2 → 9.4 |
| Office, in memory, pair, 10 | 0.329 → 0.254 | 0.72 → 0.43 | 4.5 → 2.3 | 14.1 → 8.0 |
| Old streaming map, rove, 1 | 0.0073 → 0.0028 | 0.0149 → 0.0137 | **0.17 → 0.26** | 2.4 → 1.9 |
| Old streaming map, pair, 1 | 0.0098 → 0.0049 | 0.0178 → 0.0168 | **0.17 → 0.26** | 2.4 → 1.9 |

The runs lie within a few hundredths of each other, so this is a firmer answer
than the container's: on all the Mac's cores the office map's worst tick was
28 ms and is 12.5, inside a 60 Hz frame. With two players the worst has not
moved. The old map's p99 is worse, and that is no noise. (One run of the
in-memory pair on 10 workers had a single tick of 53 ms, and one of rove one
of 18; the others have none.)

| On the M5 | Before | After |
|---|---|---|
| Scene sync a frame, on disk: mean, p99, worst | 0.25, 5.6, 52 ms | 0.09, 1.9, 16 ms |
| The same, in memory | 0.25, 5.5, 54 ms | 0.05, 0.8, 7.9 ms |
| The first frame's sync | 65 ms | 13 ms |
| The frame after Stop | 116–148 ms | 42–47 ms |
| 1,000 loose bodies, a tick | 2.36 ms | 1.61 ms |
| 200 loose bodies, a tick | 0.037 ms | 0.031 ms |
| 512 monsters, all near, 1 thread, an AI tick | 0.19 ms | 0.16 ms |
| 1,024 monsters | 0.44 ms | 0.38 ms |
| 2,048 monsters | 1.20 ms | 1.05 ms |

What the disk costs the Scene: a brush whose record has been away is derived
again when it shows. On the M5, too, **512 monsters take twice as long on all
cores as on one**, before and after (0.33 against 0.16 ms), and 1,024 a third
longer; only 2,048 gain.

**The rest, in the container.** The Scene (what the renderer is fed, office
map, 1,200 frames, middle of 3): sync mean 0.58 → 0.27 ms, p99 11.6 → 5.4,
worst 123 → 45 with the far cells on the disk; 0.57 → 0.12, 12.0 → 1.8 and 118
→ 20 in memory. Buffer writes went up from 2.6 to 5.5 a frame while the bytes
went down; what that does on a graphics card is not known. 1,000 loose bodies:
4.9 → 3.7 ms a tick. Monsters all near, one thread, an AI tick: 512, 0.34 →
0.27 ms; 1,024, 0.97 → 0.80; 2,048, 2.62 → 2.29.

**Is play unchanged?** 38 maps, 3 scripts, on 1 and 8 workers: all 228 digests
are those of the old engine with the two faults put right, and 1 worker agrees
with 8. The two faults themselves change 50 of the old engine's 234 (that count
has the old streaming map in it). On that map the slower steps of far monsters
change play, on purpose; with every tier stepping each time, play there was the
same but for the harness's dump of a table's insides.

Commands: `PLAY_TIME=1 PLAY_MAPS=... PLAY_SCRIPTS=rove,pair PLAY_WORKERS=1,4`
with `play_digest`; add `PLAY_SPANS=20` for the worst ticks stage by stage.
`PLAY_DISK=1` and `FIO_DISK=1` keep the far cells on the disk.
`cargo test --release -p fio-app --test scene_cost -- --ignored --nocapture`.

**Later: physics looks at what moves or changed, not at every body.** One body
driven through 1,000 props at rest: 0.28 → 0.18 ms a tick; through 5,000: 1.04
→ 0.55 to 0.69. 5,000 in the air at Play start: 35 to 43 → 2 ms to tell what
they stand on. The office map's times are within the spread, but for `body
flags` in its worst tick, 1.3 to 2.1 → 0.8 to 1.3 ms (cloud container; the same
bodies to the last bit). What was changed and which loops remain:
DATA_LAYOUT.md, "Bodies at rest".

Not measured: whole-program memory, file loading, and anything drawn.

### The editor over a large map (2026-12-24)

Editor code that went through every object of the map to act on a few of
them. Same container (4 cores, software graphics), `Office_1970s` (9,406
brushes, 10,165 things), release builds without LTO,
the middle of three runs. The whole window is laid out by egui with no window
and no renderer behind it, so **nothing drawn is in these figures**. ms:

| A frame of the editor | Before | After |
|---|---|---|
| At rest; flying the camera | 0.48; 0.48 | 0.30; 0.38 |
| Dragging a brush, each mouse move | 23.0 | 0.88 |
| Dragging 200 things | 25.2 | 2.2 |
| A property written | 23.7 | 0.69 |
| The same, of the object selected | 40.6 | 1.0 |
| The same, with the console on show | 31.1 | 0.70 |
| The same, with a search typed in the hierarchy | 19.8 | 0.67 |
| A name written | 32.4 | 0.69 |
| The same, the hierarchy A to Z | 39.0 | 15 |
| A letter typed in the hierarchy's search | 19.9 | 9.2 |
| Another object selected | 18.8 | 2.0 |
| A property written, `showcollision all` on | 30.8 | 4.8 to 6.2 |
| A thing deleted, or that undone | not measured | 14 to 15 |

| One call | Before | After |
|---|---|---|
| The surface under the pointer (a decal dragged; 40 a frame while flying with navigation on show) | 12.3 | 0.02 |
| What a 2D click may take | 1.19 | 0.04 |
| The nearest object of a 3D click | 0.95 | 0.10 |
| Delete, undo, redo of 1 thing | 0.58, 0.16, 0.17 | 0.24, 0.10, 0.06 |
| Delete, undo, redo of 1,000 brushes | 80, 91, 83 | 1.3, 2.5, 1.5 |
| Delete, undo, redo of 1,000 things | 140, 137, 138 | 7.0, 4.5, 5.5 |

"After" is of a later sitting and has the rest of this file's work of the day in
it, which "before" has not. The container was as quick both times: solving
every brush, which has not changed, took 2.4 and 2.5 ms.

What was done, each held by a test that makes edits at random and compares
with everything read anew (or, for the stores, with one after another):

* **The hierarchy** keeps what it reads of each object
  (`hierarchy::Objects`) and reads again those the journals name. Only when
  that is another is the tree built again, and a name alone is written into it.
* **"Targeted by"** (`props::Targets`) keeps the objects that aim at something
  and what at. It was made anew from the whole map at every command, a
  selection among them.
* **The console's links** (`console_text::LinkedNames`) are gathered again when
  a name or a wire changed, not at every edit and spawn.
* **The views' links** (`view_links`) are matched up again only when a name, id
  or group a link was looked for by changed.
* **The surface under a ray** goes along the bounds index's cells and stops
  where it has met something (`BoundsIndex::along`); a prop's record is copied
  only when the ray meets the ball round it, nearer than what it has met.
* **Many objects removed or put back** move each column once
  (`World::remove_brushes`, `insert_brushes_at` and their like for things).
* **Names, groups and types** are looked up in the stores (`named`, `grouped`,
  `of_kind`): the GUI screens' conditions, a copy's new name, the PlayerStarts
  asked for five times an edit, what moves with a group.
* **Picking** goes by the bounds index and dense columns; a record is opened of
  what is hit.
* **The 2D views' type labels** are laid out again when one, or the view, moved.

Every loop that is left, and why: DATA_LAYOUT.md, "The editor's loops".

`cargo test --release -p fio-app --bin fio-app editor_cost -- --ignored
--nocapture --test-threads=1`.

### Streaming flags in columns (2026-12-24)

Who is parked, hidden by streaming and in which tier is in typed columns, no
longer keys in every object's record (`5d52a81a`). The state is the same after
every tick in six scenes, with 1 and 4 workers, in memory and from the disk
(`fio-diff/tests/monster_scale.rs`: `TRACE`, `DUMP`; one drawn x is `-0.0` for
`0.0`). Medians of 7 runs, ms a tick, 1 worker, cloud container, before → now:

| | Mean | p99 | Worst |
|---|---|---|---|
| Office map | 3.09 → 2.01 | 28.9 → 7.3 | 76.8 → 10.9 |
| Office map, far cells on the disk | 3.28 → 2.93 | 32.6 → 12.5 | 105.8 → 26.9 |
| `spread` | 0.117 → 0.108 | 0.505 → 0.259 | 0.85 → 0.43 |
| `spread`, on the disk | 0.172 → 0.178 | 0.761 → 0.522 | 1.21 → 0.94 |

The office scene's worst ticks are teleports: the player falls out of the map
and starts again. An ordinary cell crossing there went from 6.99 to 3.07.

### 800 monsters (2026-12-24)

`tests/fio-diff/tests/monster_scale.rs`: 800 monsters in six scenes, a whole
tick (logic, the drawn tables, the AI). In the container (4 cores, LTO off,
600 ticks), mean ms a tick, before → after, with the same state hashes before
and after and on 1 and 4 workers:

| Scene | 1 worker | 4 workers |
|---|---|---|
| battle: teams in sight of each other | 0.75 → 0.41 | after: 0.40 |
| horde: all after the player | 0.21–0.32 → 0.19 | 0.26 → 0.19 |
| maze: the horde among pillars and props | 0.26 → 0.20 | 0.29 → 0.20 |
| asleep: nobody has seen the player | 0.05–0.07 → 0.03 | 0.07 → 0.03 |
| spread: over a Big World map, most parked | 0.05 → 0.05 | 0.09 → 0.05 |

The battle's p99 went from 6.3 to 1.5 ms and its worst tick from 13.5 to 4.0.
Where most of the 800 are parked, as in a Big World map, standing still costs
next to nothing either way, and what costs is **crossing from cell to cell**:
over 1,500 ticks on one worker, with 800 monsters put into the office map, the
mean was 1.60 ms, p99 15.0 and the worst tick 43.1.

### The sky light volume, and `radiosity` (2026-12-24)

A cloud container (4 cores, software graphics), release build, median of 7, on one thread of its own (`volume_cost` in
`radiosity_tests.rs`; "before" is the same code of before, timed the same way):

| | Office_1970s | conference_room | a white room |
|---|---|---|---|
| cells | 1,100,800 of 32 | 32,164 of 16 | 430,944 of 16 |
| the volume made, before | 154.5 ms | 3.4 ms | 36.2 ms |
| `radiosity` off | 66.8 ms | 1.3 ms | 16.3 ms |
| 1 bounce | 153.1 ms | 3.2 ms | 50.7 ms |
| 2 | 180.2 ms | 3.7 ms | 58.0 ms |
| 4 | 209.7 ms | 4.7 ms (3 were enough) | 70.6 ms |
| 8 | 293.8 ms | 4.7 ms (3 were enough) | 96.3 ms |
| its texture, off and on | 4,300 KB | 125 KB | 1,683 KB |
| the bounces' texture, only on | 3,300 KB | 96 KB | 1,262 KB |
| the brushes' colours, only on | 978 KB | 5 KB | under 1 KB |

A sun adds up to 16 ms on the office map. The light of the volume was spread along z and y a line at a time, against the order the
cells lie in; now a layer or a row of lines goes side by side, to the same bits. On the frame's thread: 8 ms once when it is switched
on (office map), 0.4 ms each time a volume is made, and the two uploads.

From how many no more is seen (the same view against 8, texels of the picture more than 2 of 255 levels off): the white room 98 %
at 1, 83 % at 2, 42 % at 4, 8 % at 5, 0.2 % at 6; the office 42 %, 19 %, 0.7 % at 4; conference_room none at 1.

A frame at 1280x720 in software drawing (mean of the runs' means; before, off, 1, 8): white room 87.7, 87.4, 90.0, 90.4 ms;
office 1,250, 1,243, 1,256, 1,258 ms. Nothing here says how a real graphics card does.

### Start-up: what a map shows is loaded first (2026-12-24)

What was changed and why: [THREADING.md](THREADING.md), "Start-up". This is the
content half (splash, map, scene, pictures, models); the renderer's own start is
another piece of work and is in the totals as it was.

Same kind of container (4 cores, **software graphics**), release with LTO off
and 16 codegen units, old and new program built alike, one after the other with
nothing else running. `FIO_LOAD_TIMES=1`, an empty home folder, a 1280 x 800
virtual display; each line of the program's times stamped from outside, from
the moment it was started. Medians of 5 first starts, in seconds.

| | Office_1970s | _SHOWCASE | no map |
|---|---|---|---|
| map read | 0.26 → 0.21 | 0.01 → 0.00 | |
| scene built | 0.27 → 0.25 | 0.03 → 0.42 (a) | |
| pictures and models found and waited for | 3.07 → 0.97 (b) | 1.56 → 0.06 | 0.95 → 0 |
| **start to all content ready** | **3.63 → 1.45** | **1.63 → 0.50** | **0.99 → 0.03** |
| graphics card started | 2.35 → 2.37 | 2.40 → 2.41 | 2.40 → 2.67 |
| first pictures drawn | 4.35 → 3.77 | 2.86 → 2.39 | 0.53 → 0.28 |
| **start to first picture** | **10.4 → 7.6** | **6.9 → 5.3** | **3.9 → 3.0** |
| **start to everything loaded** | **10.4 → 11.1** | **6.9 → 6.6** | **3.9 → 4.0** |
| processor time to the first picture | 18.9 → 11.1 | 11.2 → 6.3 | 6.3 → 3.4 |

(a) The decals' images and the fires' animations are decoded here now; they were
in the next stage, and in the first frame. (b) From the end of the scene to the
renderer's start: the stages "Finding", "Loading pictures" and "Loading models"
take turns.

A second start with the same home folder (medians of 3) to the first picture:
Office 10.0 → 6.8, _SHOWCASE 5.7 → 4.0, no map 4.1 → 2.4.

Everything is loaded a little later in the office because its last pictures are
taken in between frames that take the software renderer one to three seconds
each; the loading itself is less work than it was. To be seen on the Mac.

Reading the office map alone (`load_cost open_big_map`): 285–294 → 211–216 ms,
and 72 MB resident when it is open against 105: its records were copied twice on
their way into the World.

The same pictures: `--frames 5 --view-shot` of eight maps, old against new, not
a byte different.

Of the small maps whose entity tables took so long (above), with everything
loaded and waited for (`load_cost load_cost_per_map`, one run each, old and new):
_SHOWCASE 745 → 179 ms and Wet_Decal_Test 606 → 118, which were the decals'
images, decoded and scaled one by one, and humans' pictures, put together twice
over; Topdown_example 303 → 226 and Elevator_Test 143 → 123, whose rest is not
explained.

### The renderer at start (2026-12-24)

From the start of the program to its first picture. How it works now:
THREADING.md, "Done: the renderer made while the map is read". The container
above; LTO off, 16 codegen units; `FIO_LOAD_TIMES=1`, Xvfb, no sound; the
program before and after in turn, five times each, nothing else running;
medians in ms. A *first* start has an empty home folder, a *second* finds
there what the software driver keeps of its own compiling.

| process start to first picture | first, before | after | second, before | after |
|---|---|---|---|---|
| no map | 5,482 | 2,339 | 5,150 | 1,949 |
| Simple_Map_Test | 7,593 | 3,867 | 6,002 | 2,085 |
| _SHOWCASE | 10,532 | 6,724 | 6,839 | 3,806 |
| Office_1970s | 15,005 | 11,554 | 12,445 | 9,554 |

By the splash's stages, second start, before / after:

| stage | Simple_Map_Test | Office_1970s |
|---|---|---|
| Reading the map | 7 / 20 | 360 / 390 |
| Building | 12 / 13 | 395 / 363 |
| Finding its pictures and models | 84 / 123 | 162 / 182 |
| Loading pictures, then models | 1,605 / 1,283 | 3,893 / 4,110 |
| **Starting the graphics card** | **3,728 / 30** | **3,427 / 17** |
| Preparing the renderer | 8 / 17 | 9 / 15 |
| Sending the pictures to the card, first picture | 480 / 514 | 4,295 / 4,388 |

The stages while the map is read are not slower code: the renderer's threads
now take cores beside them, on a machine with four.

What the graphics stage was (one run on the small map with the libraries'
own scopes timed): 127 pipelines, 3.9 s, of which **the driver's own compiling
3.7 s**; reading and checking WGSL 0.24 s; writing SPIR-V 0.05 s; instance,
adapter and device 0.08 s. **2.6 s of it was the terrain's fourteen**, on a map
with no terrain. A first picture draws with 5 (no map) to about 35 of them.
So the gain is mostly work not done before the picture, not work moved. The
processor time to the first picture fell too: 9.9 to 6.2 s on the small map.

**This is the software driver.** It compiles on the processor, and how long a
graphics card's driver takes over the same pipelines is not known from here;
what carries over is how many it is asked for before the first picture. To be
measured on the Mac with the same command.

The first use of what was put off, _SHOWCASE, the render thread's ms for the
first frame after it, before / after, two runs each (a usual frame is 45–60):

| | 0.2 s after the first picture | 5 s after |
|---|---|---|
| Classic to Advanced | 232, 273 / 460, 310 | 238, 247 / 245, 232 |
| Play | 82, 96 / 83, 81 | 95, 86 / 95, 97 |

So only a switch of renderer in the first moments waits longer than it did.
On the small map the last pipeline is made 1.5 to 2 s after the first picture;
on _SHOWCASE, redrawing all the while, after about 5 s.

The pictures are the same: `--frames 4 --view-shot` of the 32 maps in `maps/`
and Office_1970s, in both renderers, in Edit and in Play, 132 pairs, byte for
byte.

### Advanced made when it is picked (2026-12-24)

The rule and the table of Classic's full-screen steps: ARCHITECTURE.md,
"Classic is independent". Same container (4 cores, software graphics), LTO
off, 16 codegen units, before and after in turn, nothing else running. **No
graphics card was measured, and no weak one tried.**

| | Classic, before | after | with Advanced |
|---|---|---|---|
| render pipelines made (all of them, no wireframes) | about 130 | 62 | 131 |
| bind groups | not counted | 34 | 58 |
| textures, on a small map | not counted | 26 | 46 |

Process start to first picture, medians of two or three with the driver's cache
warm; the processor time of all threads until then:

| | before | after |
|---|---|---|
| Classic, Simple_Map_Test | 1.41 s, 4.20 s | 1.24 s, 3.58 s |
| Classic, _SHOWCASE | 2.80 s, 7.58 s | 2.53 s, 6.50 s |
| Advanced saved, Simple_Map_Test | 1.46 s, 4.26 s | 1.41 s, 4.00 s |
| Advanced saved, _SHOWCASE | 2.94 s, 8.65 s | 2.82 s, 7.84 s |

(Before the start-up work under "Start-up" above came in. With it in both, start
to first picture is 1.13 s and 1.16 s in Classic on _SHOWCASE, no difference;
with Advanced saved it is 1.2 s and 1.4 s, and 0.6 s and 0.6 s on
Simple_Map_Test, for 0.2 to 0.4 s more of the processor: Advanced has all its
pipelines before it draws.)

Before, Advanced's pipelines were also made in the seconds after the first
picture, picked or not. That is no longer paid by who does not pick it, but by
who does, at the first switch (at 1280x800, one run each; "cold": the driver has
compiled none of it before):

| the first switch while running | _SHOWCASE | Simple_Map_Test | Terrain_Test_small2 |
|---|---|---|---|
| the UI thread stands still for | 3 ms | 3 ms | 3 ms |
| Classic goes on drawing for | 1.8 s | 0.6 s | 2.8 s |
| ... a frame of it (before the switch) | 91 ms (86) | 24 (14) | 96 (89) |
| Advanced's first frame, cold | **4.1 s** | **3.1 s** | **4.1 s** |
| ... warm | 486 ms | 226 | 257 |
| a usual frame of Advanced's | 140 ms | 60 | 145 |
| a second switch, and its frame | 0, 133 ms | 0, 51 | 0, 143 |

The cold first frame is this driver compiling again as it first draws, which
the pipelines being there does not spare it; a card's driver does most of that
as the pipelines are made. To be measured on the Mac. `cargo test --release -p
fio-app --bin fio-app -- the_first_switch --ignored --nocapture`, with
`SWITCH_MAP` for the map and an empty `HOME` for a cold one.

Splits and copies left out where no water, glass or fog is in view: over 28
pictures (three display modes; _SHOWCASE and DevTest seen four ways; both
renderers), 108 render passes on the view became 92, and 56 copies of the frame
40.

The pictures are the same: `--frames 4 --view-shot` of the 32 maps in `maps/`,
both renderers, Edit and Play, 128 pairs, and those 28, byte for byte.

## Tried and dropped

* **wgpu's pipeline cache kept on the disk.** Not built. wgpu has it for
  Vulkan alone (not Metal, not DirectX 12), its loading is `unsafe` (it trusts
  the file), and Vulkan drivers keep a cache of their own: the first and second
  starts above differ by it.

### Lights, shadow maps, models and sprites (2026-12-24)

What was changed: [DATA_LAYOUT.md](DATA_LAYOUT.md), "The renderer's rows". The
processor's part alone, on the main thread, in a cloud container (4 cores,
software graphics: nothing here says what a graphics card would do). Release
builds of before and after in turn, one run each, the same spans in both,
median us a frame over 30 frames of Play standing still, Classic. The last
frame's picture was the same to the byte in each of 15 pairs (still and
walking, edited and played; Advanced on the two maps of lights).

| | Office_1970s | 1,054 brushes, 200 lights | 9,461 brushes, 1,800 lights |
|---|---|---|---|
| entities: table, sprites, models, pick-ups' lights | 207 → 54 | 510 → 128 | 20,378 → 820 |
| shadow maps | 4.4 → 4.2 | 393 → 63 | 3,439 → 109 |
| model instances sent | 32 → 70 | 103 → 22 | 507 → 106 |
| lights packed | under 3 | 39 → 38 | 103 → 45 |
| glowing brushes and screens | 33 → 3.6 | 43 → 1.8 | 307 → 2.2 |
| Advanced: caster boxes | not run | 40 → 4.9 | 468 → 5.3 |

The two maps of lights are generated: rooms with a third of their ceiling lamps
casting shadows, drums (one in sixteen turning), lit pick-ups, fires, and two
lifts that never stop. Office_1970s has no light that casts a shadow.

* "Model instances sent" now holds the test against the view distance, which
  was made inside the draws, up to three times a view, where no span saw it;
  hence the office map's rise.
* `Scene::sync_brush_poses`, not touched, took longer on the large map (84 →
  140 us): most likely because no scan before it brings the brushes into the
  cache.

### Triggers as rows, kinds as numbers (2026-12-24)

What and why: [DATA_LAYOUT.md](DATA_LAYOUT.md), "What was changed", 11 to 13.
Same container, release without LTO, one worker, old and new turn about, five
runs each. The machine was shared and busy, so the medians and the counts are
to be read, and not the means.

| The trigger stage of a tick | Median, us | p99, us | Allocations, whole tick |
|---|---|---|---|
| office map, its own 123 triggers | 9.6–9.9 → 0.47–0.48 | 160–192 → 34–40 | 436 → 109 |
| 400 triggers and 800 monsters on the old streaming map | 48–49 → 1.8 | 930–4,078 → 33–38 | 1,379 → 17 |

Instructions a tick by callgrind (`monster_scale`, 800 monsters; the step, the
AI and what is published), which no load disturbs:

| Scene | Before | Triggers as rows | All three |
|---|---|---|---|
| office | 7.41 M | 7.15 M | 6.90 M |
| asleep (all monsters far) | 439 k | 439 k | 424 k |

Play is unchanged: 228 play digests on 1 and 4 workers and six with the far
cells on the disk, and the hashes of `monster_scale` on 1, 2 and 4 workers in
memory and on the disk, are those of before.

Commands: `cargo test --release -p fio-diff --test trigger_scale -- --ignored
--nocapture`; `whole_tick_cost` of `monster_scale`; for the shots' rows,
`target_cost` in `fio-sim`, not timed yet.

### Loops over the whole map in play (2026-12-24)

Play looked at every brush, thing or monster of the map to act on a few. What
is asked is now in the grid's dense columns, or in a kept list told who came
and went; DATA_LAYOUT.md, numbers 14 to 17, says how.

In the container, shared with other work while these were taken: read them for
their size, not their last digit. Release build, link-time optimisation off, 16
codegen units, before and after alike. Middle value, in microseconds. "Plain"
is a made map of 6,000 brushes, 1,001 things and 800 monsters without Big
World; "office" is `Office_1970s.json` with 800 monsters, 9,406 brushes and
10,965 things.

| | plain before | after | office before | after |
|---|---:|---:|---:|---:|
| a pellet's ray, 10,000 units | 713 | 4.6 | 1,672 | 20.8 |
| a projectile's tick: is it in a wall? | 684 | 0.16 | 1,637 | 0.63 |
| a projectile's tick: the first wall | 642 | 0.31 | 1,616 | 1.4 |
| a screen aimed at: is anything between? | 657 | 1.7 | 1,644 | 6.1 |
| the monsters listed, for a blast or a fire | 2.9 | 0.12 | 13.8 | 0.12 |
| a thing went: the name index | 290 | 2.6 | 7,460 | 14.4 |
| a brush hidden or shown: the grid | 1,623 | 59 | 2,785 | 122 |
| a brush moved: the grid | 1,617 | 94 | 2,753 | 229 |
| a thing came or went: portals linked | 42 | 0.13 | 753 | 0.18 |
| a thing came or went: screens listed | 95 | 0.13 | 863 | 0.17 |
| a thing came or went: a gate's inputs counted | 730 | 0.16 | 13,144 | 0.29 |
| a thing came or went: pick-ups listed | 4.2 | 0.17 | 215 | 0.47 |
| a quiet tick: pick-ups listed | 0.21 | 0.02 | 12.2 | 0.02 |
| a thing came or went: the streaming's cells | 0.10 | 0.07 | 42 | 1.1 |
| **a quiet tick** | 99 | 101 | 271 | 217 |
| **a tick in which a thing comes or goes** | 1,229 | 765 | 7,898 | 1,861 |
| **a tick with the shotgun fired** | 989 | 202 | 1,986 | 342 |
| **a tick with the third gun fired** | 52,482 | 279 | 121,827 | 685 |
| **a tick with 40 projectiles in the air** | 44,633 | 257 | 95,078 | 1,125 |

The Effects' two lists gained nothing that matters: 3.6 → 1.3 and 28 → 25 on
the plain map, 7.9 → 0.13 and 4.5 → 0.18 on the office map. Of a tick in which
a thing comes or goes, most of what is left is the monsters listed again.

`cargo test --release -p fio-sim --lib -- loop_cost --ignored --nocapture`;
`LOOP_SPANS=1` adds what each stage took.

### The monsters' table stands (2026-12-24)

`monster_scale`, `whole_tick`, 800 monsters, 600 ticks, in the cloud container
(4 cores, shared), release without LTO, one worker. Before is `3c0d3f2`, which
has the changes above. The state hashes are the same in all six, on 1 and 4
workers. The AI runs every other tick; ms a tick:

| Scene | AI, mean | Whole tick, median | p99 | Worst |
|---|---|---|---|---|
| battle | 0.303 → 0.224 | 0.342 → 0.169 | 2.05 → 1.42 | 5.0 → 5.4 |
| horde | 0.105 → 0.066 | 0.142 → 0.093 | 0.46 → 0.36 | 2.4 → 1.3 |
| maze | 0.176 → 0.128 | 0.189 → 0.168 | 0.62 → 0.48 | 0.96 → 0.61 |
| asleep | 0.014 → 0.001 | 0.033 → 0.016 | 0.06 → 0.03 | 0.08 → 0.04 |
| spread | 0.029 → 0.021 | 0.068 → 0.058 | 0.14 → 0.13 | 0.17 → 0.14 |
| office | 0.242 → 0.221 | 0.804 → 0.802 | 2.39 → 2.44 | 4.4 → 4.4 |

One run each; runs differ by a tenth or so, and the worst tick by more. (The
battle's worst tick is mended below.)
"gathered" went from 0.010 to 0.0015 ms a tick in the battle, "monster physics"
from 0.105 to 0.058 in the office (both against `535fc60`).

### Monsters ticked on their own (2026-12-24)

The same method, one worker, on a slower day; before is `75823f9`, which has not
the standing table. The better of two runs each; they differ by up to a third.
Hashes are the same in all eleven scenes on 1 and 4 workers, and with the disk in
`spread` and `office`; so are `play_digest`'s of every shipped map and of 24 maps
of a hundred monsters of every sort (PARITY.md, "Monsters at rest"). The last
five scenes are `monster_scale`'s of monsters that are not in the batch; ms a tick:

| Scene | AI, mean | Logic, mean | Worst tick |
|---|---|---|---|
| battle | 0.362 → 0.236 | 0.01 → 0.02 | 6.1 → 4.3 |
| horde | 0.122 → 0.071 | 0.01 | 2.7 → 1.1 |
| maze | 0.183 → 0.126 | 0.01 | 0.93 → 0.58 |
| asleep | 0.015 → 0.001 | 0.003 | 0.09 → 0.05 |
| spread | 0.033 → 0.026 | 0.01 | 0.23 → 0.34 |
| office | 0.262 → 0.187 | 0.45 → 0.41 | 5.4 → 4.6 |
| patrol (nobody hostile) | 0.311 → 0.214 | 0.01 | 2.7 → 1.6 |
| told (to walk somewhere) | 0.246 → 0.132 | 0.01 | 0.90 → 0.43 |
| supplies (few shots, pickups) | 4.69 → 0.49 | 1.07 → 0.16 | 32 → 5.5 |
| arms (weapons, keys) | 4.11 → 0.34 | 0.93 → 0.10 | 28 → 7.7 |
| named (told whom to fight) | 0.55 → 0.19 | 0.02 | 1.7 → 0.75 |

**The battle's worst tick** is number 88: they all fire in one step, every 90
ticks, 761 shots and 449 deaths. The standing table had made it half a millisecond
dearer (five runs each, the middle: 4.8 before it, 5.3 with it) though it took
fewer instructions: each death opened the state of everyone in sight to pass over
those who had an enemy already. The step's own pass knows that of its rows
(`MonsterAi::sees`): 3.9 ms, against 5.0 run beside it.

### Streaming's waits (2026-12-24)

What the worst ticks of Big World streaming spend their time on, and what is
left of it. What was changed: DATA_LAYOUT.md, "Streaming's waits". Cloud
container (4 cores), one worker, link-time optimisation off, old and new turn
about with nothing else running; milliseconds.

The office map with 800 monsters, 950 ticks, the player crossing it and falling
out seven times (`monster_scale`, `PACE=1`), three runs each:

| | Median | p99 | Worst |
|---|---|---|---|
| Far cells on the disk | 1.50–1.62 → 1.44–1.55 | 8.3–9.7 → 6.3–7.3 | 19.7–21.0 → 10.2–11.2 |
| In memory | 0.82–0.84 → 0.83–0.86 | 4.9–5.1 → 5.0–5.2 | 8.1–8.4 → 7.6–7.7 |

| On the disk, middle of three runs | Sum over the run | Worst tick |
|---|---|---|
| waiting for the disk | 29.7 → 1.3 | 7.0 → 0.4 |
| page out | 223 → 64 | 8.3 → 0.9 |
| body flags | 21.0 → 15.2 | 1.5 → 0.6 |

The seven falls: 7.2 to 19.9 a tick → 5.8 to 8.6, none waiting for the disk.

`play_digest`, 3,600 ticks (one run of each on the office map but where it says
more, three on the old streaming map):

| | Median | p99 | Worst |
|---|---|---|---|
| Office, in memory, rove | 0.14 → 0.15 | 1.9 → 1.1 | 6.9 → 4.0 |
| Office, in memory, pair | 0.38 → 0.35 | 2.7 → 2.3 | 7.3 → 4.3 |
| Office, on the disk, rove (two runs) | 0.16, 0.17 → 0.19, 0.17 | 6.0, 5.8 → 1.8, 1.6 | **12.1, 11.7 → 12.9, 8.6** |
| Office, on the disk, pair | 0.41 → 0.40 | 6.2 → 2.7 | 36.1 → 10.5 |
| Old streaming map, rove | 0.009–0.013 → 0.009–0.013 | **0.08–0.12 → 0.07–0.10** | 1.6–2.0 → 0.7–1.1 |
| Old streaming map, pair | 0.016–0.024 → 0.016–0.019 | **0.10–0.15 → 0.10–0.13** | 2.1–3.2 → 0.8–1.0 |

Why the p99 and the worst ticks had stood still while the mean fell: they were
other work. An input that hid, showed or wrote to one door or mover filed the
whole collision grid again (6 to 7 ms on the office map, 1 on the old one, 13
to 17 times a run), and on the disk each new name was sought in every phrase
of the map.

**What did not improve.** The old map's p99, within the spread. The medians,
and the in-memory p99 with 800 monsters: there it is loose bodies that move,
3 to 6 ms of physics a tick. The worst tick of `rove` on the disk: a script
puts the player down where nobody could tell, which waits 2 to 4 ms still
(3 to 5 before), 26 times in the run.
Many monsters' sight changing at once (5 ms in the worst tick in memory) is
the monsters' own ("The monsters' table stands", above).

Play is unchanged: 24 digests (walk, rove and pair on both maps, 1 and 4
workers, in memory and on the disk, saves and a load among them) and the
tick-by-tick traces of the six scenes of `monster_scale`, 1 and 4 workers, in
memory and on the disk.

## Tried and dropped

* **Fire animations decoded on every core as a map opens.** No faster on the one
  shipped map with several (_SHOWCASE: 0.41 s against 0.42 to build).
* **Switching cells in bulk on one core.** 324–340 ms over the run against
  255–282 one by one, so one core keeps the plain loop. On four cores bulk is
  quicker (185–217 against 279) and is what runs.
* **A stash of parked bodies in slots that never move.** Designed, not built:
  with up to 1,400 parked the repack is 0.005 ms a tick, and 0.05 to 0.07 ms of the
  worst (DATA_LAYOUT.md, "The stash of parked bodies").

## What to look at first in Part 3

In the order the baseline suggests. Each is to be profiled before anything
is changed, one change at a time, kept only if the gain is clearly more
than the spread, with the play digests compared on 1 and 8 workers after
any change to the simulation.

1. **Big World streaming of a furnished map: the office map's slow ticks**
   (as the app plays it, p99 16 to 20 ms and worst 46 to 69 ms when roving
   or with two players; somewhat less with the far cells kept in memory).
   The only place the simulation misses a frame on a shipped map.
   `tick_cost office_streaming_spike` is a starting point; the slowdown
   over an hour of Play belongs here, and so does timing the step that
   writes the far cells out at F5.
2. **The office map from file to drawable: 3.4 s**, of which reading the
   file into a World is 0.33 s. The rest is models and textures.
3. **First F5**, most of it model prefetch, which most of the office map's
   models are near enough to the start to need; and the things the
   review found read or decoded twice (`REVIEW.md`, "Left alone").
4. **Entity tables of small maps taking 0.1 to 0.5 s** (_SHOWCASE,
   Wet_Decal_Test, Topdown_example, Elevator_Test).
5. **Physics between 200 and 1,000 moving bodies** (thirty-fold for two and
   a half times the bodies; worst tick 18 ms at 1,000).
6. **Monster AI on several cores**: slower than one core from 64 to 512
   monsters.
7. **Stop on the office map: 46 ms.**
8. Everything that draws, start-up and whole-program memory: **after the
   Mac's figures**, not before.

And one question rather than a change, once the Mac has answered it too:
on the office map, keeping the far cells on the disk cost a third more on
the roving tick and 30 MB *more* resident memory than keeping them in
memory. If the Mac shows the same, is this map below the size disk paging
is meant for, and should a map of this size keep itself in memory? That is
a change to how a shipped map plays, so it is the owner's to make.

### What the textures take (2026-12-24)

Why and how: [DATA_LAYOUT.md](DATA_LAYOUT.md), "The textures' memory". Fio's own
count of what its arrays hold and what is allocated for them, with every texture
loaded (`--frames 3`, which prints it), in MB. "Before" is the branch this one
started from. Software graphics, 16 GB: **no real integrated or dedicated card
was tried**, and what a driver adds to an array is not in the figures.

| | budget | textures: used / allocated | material maps: used / allocated | shrunk: textures, maps |
|---|---|---|---|---|
| **Office_1970s**, Classic | before | 526 / 715 | | |
| | 8 GB | 526 / 623 | | 0 of 400 |
| | 2 GB | 526 / 570 | | 0 |
| | 1 GB | 526 / 551 | | 0 |
| | 512 MB | 510 / 511 | | 1 |
| **Office_1970s**, Advanced | before | 526 / 715 | 611 / 899 | |
| | 8 GB | 526 / 623 | 611 / 688 | 0, 0 |
| | 2 GB | 526 / 560 | 611 / 644 | 0, 0 |
| | 1 GB | 526 / 548 | 459 / 460 | 0, 9 |
| | 512 MB | 383 / 384 | 113 / 114 | 29, 117 |
| **_SHOWCASE**, Classic | before | 373 / 470 | | |
| | 8 GB | 373 / 419 | | 0 of 365 |
| | 2 GB; 1 GB; 512 MB | 373 / 403; 395; 385 | | 0 |
| **_SHOWCASE**, Advanced | before | 373 / 470 | 65 / 88 | |
| | 8 GB | 373 / 419 | 65 / 88 | 0, 0 |
| | 2 GB; 1 GB; 512 MB | 373 / 399; 392; 378 | 65 / 88; 69; 66 | 0, 0 |

So no shipped map comes near 4 GB, and the office is whole in Classic from about
530 MB and in Advanced from about 1.2 GB. Where a computer has 4 GB (683 MB) it
is as it was in Classic.

The same pictures: `--view-shot` of the 38 maps (the packs' too) in both
renderers, old against new, under 8 GB and under what this machine is given
(2.6 GB), are the same to the byte but for `Email_Terminals_Test`. That one is
never the same twice: seven runs of the old program differ among themselves by
10 to 85 pixels in Classic, and from four of the new by 10 to 92. The office's and _SHOWCASE's are also the same from 1 GB up.

Opening the office in Advanced has its peak of the computer's memory about 5%
higher than before (4.3 GB against 4.2, most of it the software renderer's):
the material maps' files are all read before the first is decoded, for their
sizes. Under 512 MB the peak is 3.2 GB.

### The unfinished office (2026-12-25)

`maps/Office_1970s_unfinished.json` as replaced that day (24,702 brushes, 5,233 things), at `6675cab`. A cloud container of
**2 cores**, software graphics: nothing here is a graphics card's time. Builds without link-time optimisation.

**Triangles in the draws the CPU writes**, a frame of Play at the PlayerStart, Classic, 1230x714 (`--play --frames 30`, whose last
lines say it; `FIO_FAR_MODELS=0` is before). Nearly all of them are models drawn into the lamps' shadow maps:

| | Before | Now |
|---|---|---|
| A frame, all passes | 54.2 million | 14.6 million |
| The same on the earlier file (15,568 brushes) | 44.9 million | 11.8 million |
| of that, models in the view itself | 2.21 million | 0.88 million |

The picture of that frame differs in 0.15 % of its pixels, in 0.07 % by more than 24 of 255.

**With the lamps' maps drawn in parts** (STATUS.md; `FIO_SHADOW_WHOLE=1` is before, far models on in both), at `b250865` and the
same file, triangles and draws of a frame:

| | Before | Now |
|---|---|---|
| Standing at the PlayerStart, frame 40 | 13.2 million, 1,716 draws | 1.76 million, 696 draws |
| Walking forward, frame 90 | 9.53 million, 1,290 draws | 0.72 million, 495 draws |

Both pictures are the same to the byte either way. So a frame that was 54 million triangles is under 2 million.

**The scene following the streaming** (`scene_cost play_frames`, 1,200 frames, a jump across the map every 80 ticks), old and new
turn about, two runs each, ms:

| | Before | Now |
|---|---|---|
| The first frame's sync | 170, 167 | 92, 85 |
| Sync a frame, mean | 0.45, 0.42 | 0.22, 0.23 |
| Sync a frame, worst | 104, 104 | 46, 47 |
| The frame after Stop | 151, 206 | 127, 89 |
| Stop | 230, 195 | 176, 194 |
| A tick, mean | 0.49, 0.45 | 0.49, 0.51 |

Stop and the tick are within the spread. Not measured: a frame's time on a graphics card, which is what the triangles were counted
for; Play start; the `--path` route of ENGINE_CHANGES_2026-12-25.md.

### The sun's standing map, and a tick in the arenas (2026-12-29)

STATUS.md, "Shadows and Multiplayer audited", has what was done. Triangles drawn into the sun's map in a frame in which something moved
(Medium, a walk of 240 frames in Play from the PlayerStart, `FIO_SHADOW_TELL=1`; `FIO_SUN_WHOLE=1` is before):

| | Before | Now |
|---|---|---|
| The unfinished office, a frame | 1,200,927 in 284 draws, every frame | 18,206 in 44 draws (median of 218 frames) |
| The same, the standing map drawn again | every frame | 22 of 240 frames, 15 of them as the world streams in |
| The Atrium, a frame | 131,864, in 80 of 240 frames | 4,040 (median of 60 frames); 131,877 in the other 20 |

The last picture of each walk is the same file to the byte. Not measured: a frame's time on a graphics card.

The lamps' maps in the arenas with a fan, the same kind of walk: triangles and models drawn into them in a view that drew any (the
median; `FIO_SHADOW_SPLIT=0` is before). A lamp in whose light something moves has a standing map now, as the sun has:

| | Before | Now |
|---|---|---|
| CTF_Tunnel, Low | 19,175 and 28 models | 274 and none |
| CTF_Tunnel, Medium | 20,030 and 33 models | 262 and none |
| DM_Fan, Low | 38,667 and 24 models | 504 and none |
| DM_Fan, Medium | 37,467 and 20 models | 504 and none |

The same pictures to the byte; as many texels touched as before; six faces more of memory for such a lamp (25 MB at 1,024).

A tick of a match of 60 seconds with 8 bots (`what_a_match_costs`; the release profile, ms):

| Arena | Median before | now | 99th before | now |
|---|---|---|---|---|
| crossfire | 0.069 | 0.067 | 1.90 | 1.84 |
| DM_Retro | 0.226 | 0.185 | 5.62 | 3.61 |
| DM_Fan | 0.293 | 0.245 | 8.51 | 4.79 |
| CTF_Tunnel | 0.162 | 0.139 | 27.38 | 4.44 |
| CTF_Fortress | 0.608 | 0.530 | 11.42 | 5.83 |

A build with more than one codegen unit is no measure of a tick: the same code was up to five times slower in one of 16.
