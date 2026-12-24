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
| `fio_ai::MonsterTable` | what a monster tick reads of every monster not parked | parallel columns, read afresh each AI tick | the AI | keep; see "Left" 4 |
| `fio_app::Scene` | geometry, coloured and placed, for the GPU | items (CPU) and pools (as on the GPU) | the renderer | keep; see below |
| `gfx::GpuPool`, `CasterPool` | the same on the graphics card | vertex buffers | the GPU | keep |
| `fio_app::light_table`, `pickup_lights` | the lit lights; those the lit pick-ups are lit by | rows in slot order; the same by cell | light packing, shadows, sprites | see "The renderer's rows" |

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

## The renderer's rows

What the lights, shadow maps, models, sprites, decals, water, glass and terrain
of a frame look at (2026-12-24), under ARCHITECTURE.md's "No reaching back".
With nothing changed and the camera still, nothing; `tests/frame_rows.rs`
counts it on nine rooms and on eighty-one, and compares what was kept over
random changes with what a scene made afresh has.

**How a change travels.** A derived table notes the keys it writes in a
`fio_world::change_log::ChangeLog`: a list with a version each. A reader keeps
the version it last read at and asks for what came after; one that was off too
long is told to read everything. Nobody subscribes, so a pass that is off
costs nothing. (The journal is the World's, and has a cursor for each
consumer; this is for the tables made from it.)

| Table | Written by | Its log is read by |
|---|---|---|
| `EntityTable` (rows) | its refresh, from the things journal | sprites, models, the models' casters, GUI screens |
| `Scene::caster_changes` (brush slots) | the scene's sync, when a caster is another `Arc` | the shadow pass, Advanced's caster boxes |
| `CasterPool::changes` (a key and the bounds it left or took) | the shadow pass | each lamp's map (`Drawn::follow`), the sun's |
| `LightTable` (the lit lights, by slot) | the scene's sync | light packing, shadows, the pick-ups' lights |
| `PickupLights` (the places lights reached and reach) | the scene | the lit pick-ups near them |

**How a place is looked up.** `cells::Cells` files a thing in the one cell of
its centre, in a grid whose cells are no smaller than its reach. A lamp that
comes finds its casters by it, a pick-up its lights, a light its pick-ups.

### What was mended

| Went over | When | Now |
|---|---|---|
| every thing, for the models' casters, the probes and the sprites' rows | any thing moved: in Play, every frame | the rows that changed |
| every brush, for the shadow casters, the sun's box and Advanced's caster boxes | any brush moved (a door, a lift) | the brushes whose caster changed; the sun's box when a standing one did |
| every caster in the map, eight times | any caster changed | the casters that changed, against the eight maps |
| every sprite, sorted | any thing moved, a soldier stepped, a pick-up spun | the rows concerned, each taken out and put back |
| every lit pick-up against every light | any thing moved, any fire flickered | the pick-ups in reach of a light that changed, against the lights that reach them |
| every thing slot, for its light | any light changed (a fire: every frame) | the lit lights |
| every sprite row, for a soldier's step | every frame of Play | the ones that moved |
| every model instance against the view distance, up to three times | every drawn view | once a view, kept while neither moved |
| every model row planned again | one joined or left a run (a fade, a cell parked) | the runs concerned |
| every placed decal against the selection | every frame | when the selection changed |
| every scorch and blood mark, for its age | every frame of Play | from when the first begins to fade |
| every glowing brush, listed and compared | every frame; its record read again when any mover moved | when one changed; a mover's own |
| all glass, water and fog made again | a pane of any of them moved | that kind |
| every pane, volume, water body and terrain chunk put in order | every drawn view | when the eye or they moved |
| every light, for the eight nearest that cast | every drawn view | when the camera went half the way to where another could be nearer |
| every thing, for an Effect | any thing came or went | the Effect that did |
| a lamp's map drawn again | a model turned in place near it (it casts a box that does not turn) | not at all |

### The loops that are left

Each was measured in the container (4 cores, software graphics; release build,
`frame_rows -- --ignored`, and the frames in PERFORMANCE.md). "Every row
changes" is a loop that does no more than is new.

Two kinds. "Largest" is the most any shipped map has.

**Kept because the loop is the quicker way, or every row is new.** Both ways
were timed where there are two (us, median):

| Goes over | When | Loop | The other way | Largest | Holds |
|---|---|---|---|---|---|
| model instances, against the view distance | the camera or an instance moved | 0.55 at 530, 9.4 at 9,500, 39 at 40,000 | by cell and put in order: 2.9, 74, 448 | 9,458 | at every size tried |
| standing casters, for the sun's box (and the sky light's volume) | one that stands still changed | 0.55 at 530, 9.7 at 9,500 | the six edges kept sorted: 0.34 and 0.47 for each that changed | 9,406 | from some 20 changed at once, which a cell crossed or a map edited in bulk is; for a single one sorting is quicker by 9 us, and would be paid for by every brush of every crossing |
| a lamp's casters, every one tried | a lamp takes a map or moves | 0.45 at 300 brushes, 3.8 at 3,072 | by cell: 0.66 and 0.46 | 9,406 | up to somewhere between 300 and 3,000: **cells are used** |
| sprites, placed and sorted again | the camera moved, or more than 1 in 16 changed | 48 at 700, 437 at 7,168 | none: each is at another distance. One that moves alone is patched, under 1 | 4 props, 2 monsters, 530 lights in the editor | |
| panes, waters, fog volumes, terrain chunks, put in order | the eye or they moved | in PERFORMANCE.md | none, as the sprites | 123 panes | |
| lit lights, for Advanced's indoor exposure | a light changed | 0.48 at 530, 1.7 at 2,000 | a running sum: not the same to the last bit | 530 | |
| lights that cast, for the eight nearest | one changed, or the camera left the room the last look gave it | 6.2 at 100, 61 at 1,024 | kept meanwhile: 0.05 | 1 | |
| Effects' rows | each frame there are any | 0.08 at 5, 0.71 at 100, 7.0 at 1,000 (explosions not playing) | not timed; a burning one changes every frame | 5 | |

**Not mended, and why.**

* **Things come or go:** every row of the entity table and of what is made from
  it. 0.33 ms with 800 things, 2.9 ms with 8,192, on the frame a thing is
  spawned or removed. The rows are in the map's order and close up behind one
  that goes, so all after it are others' rows. It wants rows that stay, as the
  World's slots do; that touches every reader of the table.
* **A prop with a Rotate animation:** each is turned every frame of Play, seen
  or not (hidden ones not). About 1 us each; 12 at most on a shipped map. The
  view distance is not known where the table is made.
* **A mover moved:** each pane and glowing brush that Play may move is asked
  where it is, and `Scene::sync_brush_poses` goes over every brush (22 to 26 us
  on the office map, 140 on a map of 9,461 loaded brushes). The runtime says
  that something moved and not what.
* **A decal that comes or goes, a water that changes, a glowing brush that
  does:** all of that kind, laid out again (0.2 ms with 1,024 decals). The most
  on a shipped map: 9, 1 and 9.
* **A model that joins or leaves a run:** the rows of that run, as they are
  drawn in the map's order (4.4 us with 1,024 in it).
* **The sun's map** is drawn whole when a caster in it changed: that is the
  graphics card's work, and Python's second map for what stands is not ported.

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

## Looked at and turned down

* **One central table, or an ECS.** No loop was found that reads components
  from several stores at once and is slow for it. It would put the lossless
  record, the session's log and the renderer's rows under one lifetime.
* **Bodies as one struct each.** See above.
* **Dropping the 2D pools in Play.** They cost memory (about 17 MB with their
  items) but nothing a frame, and the editor's 2D views stay live in Play.
* **Cell switching always in bulk.** Slower on one core by about a fifth; kept
  for several cores only.
