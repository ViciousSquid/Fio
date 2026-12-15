# Comparative benchmark: Python Fio vs Rust Fio

One script runs both engines on the same maps and workloads, each in a fresh
process on the same machine, and writes one report.

```bash
cd fio-rs && cargo build --release -p fio-app && cd ..
```

On macOS (or a Linux desktop), from the repository root:

```bash
python3 fio-rs/bench/run.py --renderers Classic HD_High --frames 300 --seconds 12
```

Each run opens its own window; leave them alone (and the machine awake)
until the report is written. On a Linux machine without a desktop, start a
virtual display first and run under it:

```bash
Xvfb :99 &
```

```bash
DISPLAY=:99 python3 fio-rs/bench/run.py --frames 300 --seconds 12
```

Every run's output is shown as it comes (`--quiet` hides it) and kept
beside the results as `MAP.RENDERER.RUN.log`. A run that fails or passes
`--timeout` (default 900 s) is reported and the next one starts.

Results go to `fio-rs/bench/results/` (git-ignored):

- `report.md`: a table per map;
- `report.json`: every raw result plus the machine;
- one JSON per run.

Options:

- `--maps` takes file names in `maps/`.
- `--arenas 4x12 8x64 8x128` also runs the monster arenas from
  `fio-rs/diff/maps/` (teams x monsters per team, fighting to the last; copied
  into `maps/` for the run and removed after). Add `--maps` with no names to
  run only the arenas.
- `--renderers Classic HD_High` runs each map under each renderer (default:
  Classic). Both engines read the renderer from `settings.ini` (set for each
  run, then restored); Rust also gets `--renderer`. Every result records the
  renderer it ran with.
- `--skip-python`, `--skip-rust` and `--skip-audit` run part of the suite.
- `settings.ini` and `maps/` are snapshotted before the runs and restored if anything changed.

## The runs

For each map there are four runs, each in its own process:

| Run | Command | What it is |
|---|---|---|
| Python suite | `fio-rs/bench/python_fio.py MAP --out F --frames N` | The suite below, through Python's `MainWindow` (`tools/bench_compare.py`'s `Bench`). The logic thread is stopped so that each step runs on the main thread. |
| Rust suite | `fio-app --map MAP --bench-suite F --suite-frames N` | The same suite, through Rust's `App` (`crates/fio-app/src/bench_suite.rs`). |
| Python audit | `tools/audit_play.py MAP --loop --seconds S --json F` | Python Fio plays the map as shipped: its own threads and Qt's frame loop. |
| Rust audit | `fio-app --map MAP --play-audit S --audit-json F` | Rust Fio plays the map as shipped: its own threads and a 60 Hz frame loop. |

The suites are stepped and single-threaded, so every run does the same
work and the timings compare.

The audits are free-running, so they show how each engine spreads work
over cores.

Both feed the same scripted input:

- walk forward;
- strafe left during alternate 1.5 s spans;
- turn ±6 px a frame, switching every 0.75 s;
- fire every 20th frame.

That is `bench_compare._script`, mirrored by `bench_suite::script`, and a
unit test checks the two match.

## What each benchmark measures

| Benchmark | What it tells us | Python | Rust |
|---|---|---|---|
| Map loading | Geometry and parsing | `load_level_file`, ×3 | `Editor::open`, then `Scene::sync` (brush meshes, 2D outlines), then `sync_entities`, ×3 |
| (Rust) Map loading with textures | | — | As above, plus waiting for the background texture decode |
| Map saving | Serialisation | `_map_texts(False)`, then the paint file and the map written atomically, ×3, no backup | `Editor::map_text(false)`, then `commit_map_texts`, ×3, no backup |
| Editor frame | CPU cost of keeping the editor up | `window.repaint()` + `glFinish` + `processEvents`, 1280x800 window; 120 frames after 30 | `redraw` of the whole window (UI, 2D, 3D), 1280x800; 120 frames after 30 |
| Editor frame, CPU | The UI thread's own CPU | `time.thread_time` | `/proc/thread-self/schedstat` |
| 2D drawing | Orthographic drawing | Top, Front, Side at 640x480, framed on the map, panned (+2, +1) and `render`ed into a QImage; 80 frames after 10 | The same three views and framing: draw jobs submitted, then waited for; 80 frames after 10 |
| Play tick | Simulation | `logic._step_frame` (plus `monster_ai.update` every other tick) | `PlaySession::step` + `step_monster_ai` |
| Render frame | End-to-end rendering | `_publish_frame`, `try_swap`, `paintGL`, `glFinish`, 3D view 640x360 | `sync_scene` (publication to the render tables), the 3D view drawn at 640x360 and waited for |
| CPU utilisation | Whether cores are used | Audit: CPU seconds per second, per thread (`/proc/self/task`) | The same |
| Memory | Whether Rust reduces memory overhead | Audit RSS while playing; suite RSS peak (`VmHWM`) | The same |

Play runs 30 warm-up frames, then `--frames` measured frames.

## Caveats

- **Platforms.** CPU per thread and memory come from `/proc` on Linux and
  from Mach on macOS (`tools/proc_stats.py`, `bench_suite::probe`). On
  Windows the timings stand but CPU and memory read zero.
- **Software rendering.** In a container without a GPU, both engines draw
  with llvmpipe: Python through OpenGL, Rust through Vulkan. Render frame,
  2D drawing and the audits' paint rates then mostly measure llvmpipe. Most
  of the CPU in the audits is llvmpipe's worker threads, not Fio. Compare
  runs on one host only, and rerun on a real GPU for render numbers.
- **2D drawing differs in kind.** Python paints each view with QPainter on
  the CPU. Rust draws prebuilt outline pools on the GPU. That is the design
  difference the benchmark is meant to show, but under llvmpipe the "GPU"
  is CPU too.
- **Textures.** Python decodes every texture at start-up, before the
  timers start. Rust decodes per map, in the background. `load_ms` leaves
  textures out on both sides; Rust's `load_with_textures_ms` shows the
  decode separately.
- **Pacing.** Both audits are paced at 60 Hz. A faster engine shows up as
  lower CPU and steadier frames, not as more frames.
- **Parity.** Until Rust Fio reaches feature parity (`fio-rs/PARITY.md`),
  it does less per frame on maps that use what it lacks yet. Read the
  comparison as provisional until then. These are numbers for the deletion
  gate, not claims.
- **Python's load.** Some of Python's work can land on the first paint
  after `load_level_file` rather than in it. The editor frame and render
  frame then absorb it.
