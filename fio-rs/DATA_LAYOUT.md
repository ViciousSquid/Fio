# Data layout: what is stored where, and why

An audit of how the Rust engine holds its data (2026-12-24), the layout it
should have, what was changed for it, and what was looked at and left alone.
Figures are in [PERFORMANCE.md](PERFORMANCE.md) ("Kept changes", "Tried and
dropped"); what ran on which core is in [THREADING.md](THREADING.md).

The question asked of each store was not "is it an array of structs or a
struct of arrays?" but **who reads it, how often, and which of its fields
together**. The answers differ, so the layouts do.

## The rule

Fio's own, kept from the Python engine and the one every proposal here is
ranked by: **do less work, rather than the same work faster.**

1. Do not look again at what has not changed. The journals say what has;
   a reader that scans instead must show that the scan is cheaper.
2. Do not work out again what is still right. Keep it with what it was made
   from (a revision, a stamp), and drop it when that moves.
3. Do not copy what can be read where it is.
4. Lay data out for the loop that reads it, and only where that loop shows in
   a profile.

A change is measured first, made as small as will do, and measured again. It
leaves the play digests as they were, on any number of cores, unless a
difference from Python is meant and listed in [PARITY.md](PARITY.md).

Most figures are of `Office_1970s`. It is the **Big World demonstration map**
(9,406 brushes, 10,165 things, 1,588 of them physics props): the streaming's
worst case, chosen because it is where the engine misses a frame. An ordinary
map's tick is microseconds, and these changes do not show on it.

## In short

* The World is one lossless store of records with a few typed columns beside
  them. That is right, and stays: the records are the map file, unknown keys
  included; the columns are what is read every tick.
* The published tables were NumPy's: one byte column a field, because that is
  what the oracle hashes. They are now typed rows laid out for the renderer;
  the bytes are made in the test harness, where the oracle is.
* Most of what made a tick slow was not the layout of anything. It was **work
  done for the whole of something when a little of it changed**: the stash of
  parked bodies repacked once for each that came back, the brush grid filed
  again because a *thing* was added, every hidden brush's geometry derived
  again because it was shown. Those are fixed one by one, with the data where
  it was.
* Nothing measured supports an entity-component system, or one table for
  everything. The stores have different lifetimes (a map, a session, a tick, a
  frame) and different owners (the World's thread, the renderer).

## The stores

| Store | Holds | Shape | Read by | Verdict |
|---|---|---|---|---|
| `fio_world::BrushStore`, `ThingStore` | the map: **authoritative** | a record (`Map`: ordered keys) a row, plus columns `pos`, `size`, `flags`, `revision`, ids | everyone | keep |
| `fio_world::journal` | which slots changed, and how | an append-only log, one cursor a reader | every derived store | keep; trimming fixed |
| `fio_sim::writes::WriteLog` | what Play wrote and what was there before | a map from object to its changed keys | Stop, saves | keep; typed and bulk paths added |
| `fio_sim::entity_table` | what the renderer draws of each thing | dense columns for filters, one 32-byte row for sprites, `matrix` alone, shared `Look`s | sprites, models, lights | **changed** |
| `fio_sim::brush_table` | where each brush is now | one `Row` a brush | debug tables, the parity harness (shadows resolve a row by the same rule) | **changed** |
| `fio_physics::SpatialGrid` | brush boxes and planes for collision, by cell | parallel columns, rows in filing order | every ray, sweep and body | keep; queries changed |
| `soma::Soma` (`Bodies`, supports, tiers) | moving bodies | parallel `f64` columns, awake and resting together | the physics step | keep |
| `Soma::stash` | parked bodies | the same columns, packed, in parking order | nothing until a body returns | keep; the repack is now one a batch |
| `fio_ai::MonsterTable` | what a monster tick reads of every monster not parked | parallel columns; a row's record is read again when it was written to. Who is parked is known from the journal (`fio_ai::pace::News`), and nobody goes over the monsters to find out | the AI | keep |
| `fio_app::Scene` | geometry, coloured and placed, for the GPU | items (CPU) and pools (as on the GPU) | the renderer | keep; see below |
| `gfx::GpuPool`, `CasterPool` | the same on the graphics card | vertex buffers | the GPU | keep |

### Why physics keeps its columns

The solver reads most fields of a body together, which argues for one struct.
But its inner passes do not read the columns at all: `solve::prepare` copies
what a contact needs into packed `Row`s, and the twenty passes run over those.
What does run over the columns are passes over one or two of them (gravity,
damping, speed limits, flags). A struct a body would make those slower and
leave the solver as it is.

### Why the World keeps its records

`Map::get` is a linear search by text, and typed components would be quicker.
But a component for each kind of entity must still write back to the record at
Save and at Stop, keep unknown keys and key order, and be kept in step with
every editor form, input and plugin key. Where a key turned out to be hot it
was given a typed way in (`WriteLog::set_thing_turn` for `rotation`)
and the record stayed the one truth. What is no part of the map, that the
streaming has parked an object and at what tier it runs, is in columns alone
(`BrushStore::flags`, `ThingStore::flags`, `ThingStore::tier`).
The profile does not show a third such key on the maps that ship.

## What was changed

Each was measured before and after. Numbers 1 to 9 leave play as it was to the
last bit, on 1 and 8 workers; how that was shown, with two faults they brought
to light put right on both sides, is in PERFORMANCE.md. Number 10 changes play
on purpose.

1. **Typed tables, with the oracle's bytes made in the harness.**
   `EntityTable` and `BrushTable` hold Rust types; `fio_diff::numpy` turns them
   into the columns Python hashes. The engine no longer carries a layout only
   the tests want.
2. **The broad phase hands pairs over as it finds them**
   (`SpatialGrid::visit_box_pairs`). It made two lists and five temporaries a
   call, three calls a substep. The order is Python's still, and a test
   compares it with the listed reference.
3. **A turned body writes one key** (`WriteLog::set_thing_turn`), where it
   copied the thing's whole property map, compared it key by key and committed
   it twice.
4. **Bodies come back from the stash together** (`Soma::unstow` takes the
   batch). See "The stash".
5. **A thing that comes or goes does not refile the brush grid**
   (`World::brush_epoch`). One dropped weapon or a shot's light had every brush
   of the map filed again. In the same tick the pick-ups' list was compared
   with itself, item by item; it is looked up now.
6. **Cells are switched without a write to a record.** Parking an object sets
   bits of its flag column. Its record, its revision and the write log are left
   alone, and nothing that draws or collides derives it again.
7. **The journal's log is moved only when half of it is spent**, not at every
   drain behind a slow reader.
8. **Scene keeps a hidden brush's geometry**, with three smaller fixes. See
   the next part.
9. **The AI's writes are noted, not looked for.** After each AI step every
   monster's whole record was compared with a copy, to find what the AI wrote.
   Now the World notes what each write replaces while the AI runs
   (`ThingStore::note`), and the notes go into the log
   (`WriteLog::record_notes`). No copies, and a monster that did nothing costs
   nothing.
10. **Monsters go by the streaming's four tiers** (`fio_ai::pace`). The tiers
    were there, on every thing, and the AI read every monster of the map every
    step to find most of them parked. A parked one is now not read at all, an
    active one steps every second time and a distant one every sixth, with the
    time it is owed. Leaving the parked ones out changes nothing in play; the
    slower steps do, and are listed in PARITY.md ("Monsters by tier").

Two faults of the port showed on the way, because the accidental work had
hidden them:

* **A brush an input hid stayed solid to loose bodies** until some *thing* came
  or went and had the grid filed again. It now leaves the grid when the tick
  ends, as in Python (`SpatialGrid::read_change`); one the streaming parked
  stays filed. The same goes for a solid that a game's code makes a trigger,
  fog or water, or a clip brush that lets others through.
* **A hidden monster's shot was taken down without telling anyone**
  (`is_shooting` removed from the record in place), so its picture could go on
  shooting. The removal goes through the World now.

## The Scene's storage

`fio-app/src/scene.rs` and what it feeds. The question was whether its pools,
spans, dirty ranges and cached items are useful render-side storage or
duplicates of data held elsewhere.

**Mostly the first.** None of it is a copy of World data: the World holds
planes, sizes and texture names, and the Scene holds what is worked out from
them.

### What is authoritative, derived and cached

| Data | Is | Made from | Current by |
|---|---|---|---|
| `World` records and columns | authoritative | the map, edits, Play | |
| `Item` (triangles, fills, segments, caster, bounds, label) | derived, kept | one record: windings solved, faces triangulated, textures looked up | the journal, `BrushStore::content`, seams |
| `Pool::data` | a mirror of the GPU's buffer | the item, coloured for the selection, placed by its runtime transform, or nulled by a filter | rewritten with the item |
| `Span`, dirty ranges, retired spans | bookkeeping of the mirror | | |
| `GpuPool` | the buffer drawn | `Pool::data` | dirty ranges |
| `CasterPool` (CPU and GPU) | positions alone, for shadow maps | `Item::caster` | the caster's `Arc` |
| The collision grid's boxes and planes | derived, by the simulation | the same record | its own journal cursor |

### Where data is copied or transformed

```
World record ──derive──▶ Item.tris ──colour, place, filter──▶ Pool.data ──dirty ranges──▶ GPU buffer
                │             └─ positions ─▶ Item.caster ──place──▶ CasterPool.data ───▶ GPU buffer
                ├──▶ Item.fill  ×3 views ──colour──▶ Pool ───▶ GPU buffer
                └──▶ Item.segs  ×3 views ──colour──▶ Pool ───▶ GPU buffer
```

The first arrow is the dear one (solving a brush). The second is a copy with
arithmetic. The rest are plain copies.

### What it weighs

`Office_1970s`, 9,406 brushes and 10,165 things (`scene_cost what_holds_what`):

| Held on the CPU | Elements | MB |
|---|---|---|
| 3D pool (triangle corners, 64 bytes) | 326,880 | 19.95 |
| 2D pools, three views: fills | 169,308 | 3.88 |
| 2D pools, three views: segments | 112,872 | 3.87 |
| Brush items themselves | 9,406 | 4.66 |
| Brush items: triangles | 326,232 | 19.91 |
| Brush items: fills, segments | 338,616 | 9.05 |
| Brush items: casters | 577,664 | 7.30 |
| Thing items, with their triangles | 10,165 | 5.08 |

About 74 MB in all; the pools' 28 MB are on the graphics card as well.

### Is anything redundant?

* **`Item.tris` and `Pool::data` hold the same triangles twice** on the CPU
  (about 20 MB each on this map). They are not the same data: the pool's are
  coloured, placed and filtered, and the item's are what they are made from
  when a selection, a filter or a mover changes. *They could be one* if the
  colour, the filter bit and the transform went to the shader as a row per
  object. Then only the record of an object would be uploaded when it moved,
  and the item's copy could go. That is worth doing, but it changes every 3D
  pass and must be judged on a real graphics card, so it is **recommended, not
  done** (see "Left", 1).
* **Two sets of boxes and planes**, the Scene's and the collision grid's.
  Leave them: they differ (textures and seams against clip brushes and travel
  boxes), they are on different threads, and sharing would tie a frame to a
  tick.
* **The caster's positions** repeat the triangles' at 12 bytes instead of 64.
  Shadow maps read nothing else and the sky light reads them too. Leave them.
* **A thing's `Item` is as large as a brush's** and uses little of it: about
  5 MB on this map. Small, and left.

### Are dirty ranges and compaction efficient?

Dirty ranges, yes: an edit uploads what it changed, and a frame where nothing
changed uploads nothing. Two faults were found around them, and one gap:

* **The Scene could not tell "shown again" from "changed"** (fixed). Streaming
  hides and shows a cell's brushes by three flags in their records, and each
  one's geometry was solved again on the main thread, up to 6,601 brushes in a
  frame. `BrushStore::content` now moves with every write *but* the streaming's of
  those flags, and a brush it hides keeps its item for when it shows. (One
  hidden by an input or in the editor is derived again when shown, and so is
  one whose record has been on the disk: its item goes with the record.) What
  must be derived is derived on every core once there are 64 of them.
* **Retired spans were never used again** (fixed). A brush hidden and shown
  got a new span at the end, so the pools grew until more than half was
  retired, and then all ten pools were laid out and uploaded again. Most brushes
  are boxes and their spans are all of one length, so a retired span is now
  given to the next object of just its length.
* **A brush standing where it stood was placed again** whenever anything else
  in the scene changed, its caster made anew and its shadows redrawn (fixed:
  `Item::posed_at`). The shadow maps told casters apart by *address*, so a new
  caster made where an old one had been could have passed for it (fixed: they
  hold the `Arc`).
* **Ranges that nearly touch are written one by one.** Each is a
  `write_buffer` call. Whether merging across small gaps pays depends on the
  driver, so it needs a graphics card to answer (see "Left", 2).

Compaction is one decision for all ten pools. That was wasteful when it was
frequent. With spans used again it is rare, so it is left as it is.

### Measured

1,200 frames of Play on the office map on an Apple M5, middle of three runs,
nothing drawn (so what is written, not what the writing costs a driver). "On
the disk" is how the app plays a Big World map:

| | Before | After, on the disk | After, in memory |
|---|---|---|---|
| The first frame's sync | 65 ms | 13 ms | 14 ms |
| Sync a frame, mean | 0.25 ms | 0.09 ms | 0.05 ms |
| Sync a frame, p99 | 5.6 ms | 1.9 ms | 0.8 ms |
| Sync a frame, worst | 52 ms | 16 ms | 7.9 ms |
| Brushes derived in one frame, most | 6,601 | 5,449 | 3,550 |
| Brushes derived a frame, mean | 33.7 | 30.4 | 16.7 |
| Whole-pool uploads | 40 | 20 | 20 |
| Written a frame, mean | 75 KB | 61 KB | 61 KB |
| Writes a frame, mean | 2.6 | 5.5 | 5.5 |
| The frame after Stop | 117 ms | 42 ms | 46 ms |

So as the app plays, most of the gain is the deriving on every core, and less
of it the keeping: what goes to the disk loses its item (see "Left", 9).

There are more writes than before, and they are smaller: a span used again
lies where it lay, and not at the end beside the others (see "Left", 2).

A filter put on and off ten times held 6,699,660 elements in the pools
before, and 609,060, which is what it began with, after.

## The stash of parked bodies

Bodies in cells the player has left are parked: out of the arrays the solver
runs over, into `Soma::stash`. Coming back, each was taken out by a repack of
some sixty columns, so *n* returning cost *n* × all that were parked. Now a
batch costs one repack, and physics is no longer in the worst ticks at all
(0.5 to 0.8 ms of each of the five worst roving the office map).

**Must the stash be packed?** No. Nothing iterates it at tick rate. It needs
two things only: a parked body found from its handle, and an order that does
not depend on chance for the two walks over all of it (a journal that
overflowed, a saved game put back). A design that never moves a parked body:

* one record a body in a vector of slots, and a list of free slots;
* a map from handle to slot;
* a parking number in each record. The rare whole walks sort by it. (A
  separate list in parking order would have to be shifted when a body leaves
  the middle of it, which is the cost being removed.)

It would turn a return from *all that are parked* into *those that return*. It
is **not built**, because after the batched repack the stash does not show in
the ticks that matter. It is the thing to build if a map parks many thousands
of bodies; the sign would be `body flags` in `PLAY_SPANS` output.

## The tick, stage by stage

"No reaching back" (ARCHITECTURE.md) asked of every stage of
`PlaySession::tick_on`, in its order: what it goes over with nothing
changing, and what tells it that something did. "Flat" is: it looks at no
more on a map with twice as much in it. That is counted, not timed
(`fio_prof::tally`, in debug builds alone: rows gone over, records opened,
handles and keys looked up), by `fio-sim/tests/no_reaching_back.rs`, on a Big
World map with 800 monsters, 5,000 props and all else in proportion, and on
`Office_1970s`, each against itself with twice as much. The stages that still
grow are listed in that test with the reason, and one that is mended has to
leave the list.

| Stage (as the test names it) | Goes over, at rest | Opens records | Is told by | Now |
|---|---|---|---|---|
| game: begins, its turn | the events of the tick | no | the event list; what a game's own code asks is its own | flat |
| explosions: finished | explosions playing | no | their list | flat |
| movers, doors, groups | the movers that run, the doors not shut | no | the active and live lists; `MoverTable::take_coded` (door sounds); `moved_since` (groups) | **mended**, flat |
| carried lights, paths, rotations | what rides a mover that moved; paths and Rotates that go on; models that moved or turned | the path node gone to | `moved_since`, the journal (`crate::watch`), each one's list | **mended**, flat |
| game keys | keys pressed | no | the input latch | flat |
| io, gravity volumes, timers, fades | outputs waiting, timers that run, fades; **every gravity volume** | no | the queues; the journal (timers) | timers **mended**; the volumes are the physics' |
| sky cycle | the lights it drives, while its clock goes | no | its clock (held or over: nothing) | **mended**, flat |
| texture lights | those whose picture is due its next frame, or tinted | no | when each is due, soonest first | **mended**, flat |
| cutscene | the shot playing | no | its state | flat |
| grid (three times) | brushes that changed | those brushes' | the journal; the movers' stamp (then every mover) | flat |
| player | the cells about them | the brush underfoot | where they stand | flat |
| gui boards | carriers with a split-flap board | theirs | the World's epoch | flat but for boards |
| gui aim, use key | **every GUI carrier**; the doors and LevelChangers filed where the player stands | carriers' | the epoch; `MoverTable::door_in_reach` | doors **mended**; carriers are `gui_runtime.rs` |
| pickups | **every Prop's handle**; pickups in the cells about; monsters up and about that take them | those near | the thing epoch; the journal (monsters) | the monsters' part **mended**; the rest is `pickups.rs` |
| monsters: left behind | monsters written to since the last tick, if they drop things | theirs | the journal | **mended**, flat |
| physics | **every body's thing** in the office, bodies awake | no | the journal, then a pass over the bodies | `props.rs`, fio-physics |
| physics: after; crossed cells | impacts, bodies at rest, bodies that crossed | theirs | lists the step leaves | flat |
| monsters meet bodies | monsters not parked, once a physics step | no | the step count; the AI's list | the list's copy and compare **mended**, flat |
| triggers | **every trigger**, on its interval | every one's | nothing | `triggers.rs` |
| tidy prompt; streaming | one cell compare | no | the player's cell, the epoch | flat |
| portals | **every portal** | when written to | revisions | `portals.rs` |
| player combat; marks, noise, projectiles | shots, marks, projectiles in flight | what is hit | their lists | flat |
| explosions | barrels burning, husks, debris | theirs | their lists; the journal (which explosives stand) | **mended** for things that come and go, flat |
| effects | Effects among the things that changed, when any came or went | theirs | the journal | **mended**, flat |
| streaming: paged out | the queue, a few a tick | those that go | its queue | flat |
| monster ai | monsters not parked | those written to, or in a fight | the journal (`fio_ai::pace::News`) | **mended**, flat |

The drawn tables come after the ticks. `EntityTable::begin_frame_changes`
reads the things the journal names; a thing that comes or goes still has the
whole table gone over (`begin_frame`), and so has every Rotate of the map,
still or not (`runtime_rows`). `BrushTable::sync` goes over every brush, and
only the debug tables and the parity harness ask it.

### What it looked at

Rows / records / lookups in 60 ticks of a player standing still, before →
after. Twice the map doubled the "before" of every stage
here but for the office's timers; it changes the "after" of no stage that was
mended, only of the six still listed (and there of what is still to be mended
in them).

| Stage | Big World map | Office_1970s |
|---|---|---|
| movers, doors, groups | 3,600/0/3,660 → 0/0/60 | 4,860/0/780 → 0/0/60 |
| carried lights, paths, rotations | 6,000/9,600/9,660 → 0/0/60 | 660/1,440/1,440 → 92/0/120 |
| io, gravity volumes, timers, fades | 2,400/1,200/1,200 → 1,200/0/0 | 830/1,932/649 → 862/1,092/1,070 |
| texture lights | 1,200/0/0 → 0 | 0 |
| gui aim, use key | 2,400/240/1,260 → 0/240/1,380 | 4,500/10,560/5,520 → 0/10,560/5,580 |
| pickups | 0/1,080/313,200 → 0/1,020/303,600 | 0/1,500/570,480 → 16/1,500/570,496 |
| monsters: left behind | 0/4,800/4,800 → 0 | 0 |
| physics | 0 | 16/0/23,884, as it was |
| triggers | 80/2,080/1,520, as it was | 492/29,056/10,854, as it was |
| portals | 2,400/0/0, as it was | 0 |
| monster ai | 24,150/600/72,150 → 300/600/150 | 0 |

(The office's timers run and flicker its lamps, so their stage has work to do.
The triggers' own rows were counted for the first figures only: their file is
another session's. "Before" is of the counter's first run.)

### How a stage is told

* `fio_world::journal`: every write, move, parking and tier of a thing or
  brush, by slot. A system in the simulation listens with a
  `crate::watch::Watch` of its own, detached at Stop.
* `WriteLog::open`: written in this phase and not committed, so not in the
  journal yet. The timers ask it, because one that fires may switch the next.
* `MoverTable::moved_since`: the brushes whose runtime place changed; what
  rides a mover listens with `crate::watch::Riders`.
* `crate::reach::Reach`: boxes filed by cell, for what is asked at a point.

Each list kept that way has one writer, and in debug builds a check against
going over everything; `fio-sim/tests/tick_at_rest.rs` plays a minute with
all of it in use under those checks.

## Left, in the order they look worth doing

1. **Colour, filter and transform out of the 3D vertices** and into a row per
   object. Saves the second CPU copy of the triangles (about 20 MB on the
   office map) and most uploads for movers and selection. Touches every 3D
   pass; needs a real graphics card.
2. **Fewer, larger uploads.** Merge ranges across small gaps; split a pool's
   compaction from the others'. Measure on a real card first.
3. **Streaming's flags as columns.** Done (number 6 above).
4. **The AI's shadow copies.** Done (number 9 above).
5. **One parse of a model for drawing, bounds and collision.** An OBJ with mesh
   collision is read three times at the first F5. This is loading, not layout,
   but it is the largest repeated work found.
6. **The slot stash** above, if a map ever needs it.
7. **`kind` as a small number.** Whole-map loops compare it as text. They run
   when things come and go, not each tick.
8. **Trigger polls** clone the list of triggers and look keys up by text in
   lists, so their cost goes with the square of the triggers. The most any
   shipped map has is ten, and it does not show in a profile. Not worth a
   change until a map has hundreds.
9. **Items of brushes on the disk.** They are dropped with the record, so on a
   Big World map as the app plays it a brush that comes back is still solved
   again. Keeping them would save most of what is left of the Scene's sync,
   for about the memory the disk was meant to save. Weigh the two first.
10. **The AI's threads from 512 monsters.** All near, 512 take twice as long on
    every core as on one, on the M5 as in the container; 2,048 gain. The
    threshold wants moving up. Maps that ship have at most 40.
11. **The stages still listed** in `fio-sim/tests/no_reaching_back.rs`.
12. **Whole-map passes when one thing comes or goes**: the entity index
    (`index.rs`), the Props' list, GUI carriers, portal links, the AI's list
    of PathNodes (`fio_ai::patrol`, when their number changes) and the drawn
    table's reconcile.
13. **Monsters asleep on a map that does not stream.** Each asks how far the
    player is, every AI step. Filed by cell, only those near would.
14. **The timer on the screen** (`Gameplay::screen_timer`) opens every
    timer's record, once a frame, when the map has any.

## Looked at and turned down

* **One central table, or an ECS.** No loop was found that reads components
  from several stores at once and is slow for it. It would put the lossless
  record, the session's log and the renderer's rows under one lifetime.
* **Bodies as one struct each.** See above.
* **Dropping the 2D pools in Play.** They cost memory (about 17 MB with their
  items) but nothing a frame, and the editor's 2D views stay live in Play.
* **Cell switching always in bulk.** Slower on one core by about a fifth; kept
  for several cores only.
