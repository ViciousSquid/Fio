# engine

Everything a Fio world needs to exist, to be played, to be heard and to be described to a renderer. Nothing here opens a
window or knows of the editor; both the editor and the program are built on these crates.

Each component is a Rust crate in a folder of its own, with its source in `src/` and mostly its tests in `tests/`. Its README
lists its files.

## Components

### The world and its files

| Component | What it does |
|---|---|
| `fio-world/` | The live world: its brushes, its entities and what changed in them. |
| `fio-entities/` | The kinds of entity a map can hold, with their settings and defaults. |
| `fio-geometry/` | The shapes of brushes and curves. |
| `fio-format/` | The files Fio reads and writes: maps, packages, saves, models, archives. |

### Playing it

| Component | What it does |
|---|---|
| `fio-sim/` | Plays a map: the session that ticks everything else, 60 times a second. |
| `fio-physics/` | Collision, player movement and moving bodies. |
| `fio-logic/` | Connections between objects, timers, triggers and stored values. |
| `fio-net/` | Machines connected by a friend code, an address or the own network. |
| `fio-dice/` | Random numbers from a seed, dice in words (`2d6+3`) and the odds of a roll. |
| `fio-mind/` | What any mind in a game goes by, as plain sums: memory that fades, reaction and aim, how well the dark hides, where to look next. Monsters and Multiplayer's bots think with it. |
| `fio-ai/` | What monsters perceive, decide and do. |
| `fio-nav/` | Navigation meshes and the routes monsters take over them. |
| `fio-inside/` | Which parts of a map are inside and which are void. |
| `fio-audio/` | Reads sound files, mixes them and sends them to the speakers. |
| `fio-game/` | The sandbox that a game's own code runs in. |

### Used by all the others

| Component | What it does |
|---|---|
| `fio-math/` | Vectors, matrices and functions that give the same bits on every machine. |
| `fio-json/` | Reads and writes JSON without losing the order of keys or the type of numbers. |
| `fio-par/` | Runs work on all cores, with the same result on any number of them. |
| `fio-prof/` | The profiler, which records what each thread did and when. |
| `fio-render/` | Columns and ids for tables that a renderer could read. No other crate uses it at present; the renderer is in `app/fio-app`. |

## Where to begin

Start with `fio-world/src/world.rs`, the world that everything reads and changes. Then read `fio-sim/src/session.rs`, which
starts, ticks and stops Play, and `fio-sim/src/gameplay.rs`, which has the order of things within a tick. How the parts fit
together is written down in `docs/ARCHITECTURE.md`.
