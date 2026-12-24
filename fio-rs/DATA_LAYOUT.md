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
| `fio_world::BrushStore`, `ThingStore` | the map: **authoritative** | a record (`Map`: ordered keys) a row, plus columns `pos`, `size`, `flags`, `revision`, ids, and a thing's `kinds` | everyone | keep |
| `fio_logic` trigger rows (`trigger_table.rs`) | what a poll asks of each trigger, and who is due | typed rows, read again when the journal names their brush | the trigger polls | **changed** |
| `fio_world::journal` | which slots changed, and how | an append-only log, one cursor a reader | every derived store | keep; trimming fixed |
| `fio_sim::writes::WriteLog` | what Play wrote and what was there before | a map from object to its changed keys | Stop, saves | keep; typed and bulk paths added |
| `fio_sim::entity_table` | what the renderer draws of each thing | rows in the map's order that keep their place; dense columns for filters, one 32-byte row for sprites, `matrix` alone, shared `Look`s | sprites, models, lights | **changed** |
| `fio_sim::motion` | where what moves is drawn between ticks | a dense row for each thing and brush that moved in its last step; by thing slot, where each was last (32 bytes) | the entity table, moving brushes, lights, effects, decals, portals, once a frame | new (2026-12-24) |
| `fio_sim::brush_table` | where each brush is now | one `Row` a brush | debug tables, the parity harness (shadows resolve a row by the same rule) | **changed** |
| `fio_physics::SpatialGrid` | brush boxes and planes for collision, by cell | parallel columns, rows in filing order | every ray, sweep and body | keep; queries changed |
| `soma::Soma` (`Bodies`, supports, tiers) | moving bodies | parallel `f64` columns, awake and resting together | the physics step | keep |
| `Soma::stash` | parked bodies | the same columns, packed, in parking order | nothing until a body returns | keep; the repack is now one a batch |
| `fio_ai::MonsterTable` | what a monster tick reads of every monster not parked | parallel columns, read afresh each AI tick | the AI | keep; see "Left" 4 |
| `fio_sim::targets` | what a shot or an aim asks of each monster | a row a monster, by the record's revision | player shots, the third-person camera | **changed** |
| `fio_app::Scene` | geometry, coloured and placed, for the GPU | items (CPU) and pools (as on the GPU) | the renderer | keep; see below |
| `gfx::GpuPool`, `CasterPool` | the same on the graphics card | vertex buffers | the GPU | keep |
| `fio_app::light_table`, `pickup_lights` | the lit lights; those the lit pick-ups are lit by | rows in slot order; the same by cell | light packing, shadows, sprites | see "The renderer's rows" |
| `Textures`, `Materials`, `tex_arrays::Arrays` | pictures, and where each is kept | an array a size class; `Places`, a bucket and a layer each | the renderer | **changed**: one budget; see "The textures' memory" |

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

Each was measured before and after. Numbers 1 to 9 and 11 to 17 leave play as it was to the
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
11. **Triggers are rows** (`fio_logic`, `trigger_table.rs`). A poll cloned the
    list of triggers, read each one's filters, mode and interval from its
    record again, and looked its timer up by key text in a list, so the cost
    went with the square of the triggers. The office map has 123. A row is
    read again only when the journal names its brush (a mover's place is asked
    each time), a tick counts timers down, and only triggers that are due, on
    and wanted by somebody are tested. A debug build reads every kept row
    again and compares.
12. **A thing's kind is a number too** (`fio_world::Kind`, `ThingStore::kinds`).
    The text stays: it is what is saved and shown, and what tells kinds the
    engine has no name for apart. Loops over things compare the byte. Two
    checks made every tick went altogether: whether each listed monster is
    still one, and whether each listed prop is still there. The World counts
    what comes, goes and is made another kind (`thing_epoch`, `rekinded`).
13. **What a shot asks of the monsters is in rows** (`fio_sim`, `targets.rs`):
    dead or not, whose side, and the size of the sphere to hit. Each shot, and
    each frame of a third-person camera, read four keys of every monster's
    record. A row is read again when the record's revision has moved, and a
    hidden monster's is not read at all; places come from the World's column.
14. **What a shot asks of a brush is in the grid's columns**
    (`SpatialGrid::brushes_along`, `classify::shots`). Every pellet, every
    projectile's tick and every look at a screen read every record of the map,
    eight to ten keys each. The grid now names the brushes in the cells along
    the line, in store order, with their boxes and a byte that says what they
    stop. Records are read only of what the grid has no current row of: Soma's
    bodies and brushes too large to file (`apart`), those to be filed when the
    tick ends (`awaited`), and what its journal cursor has yet to drain
    (`Journal::pending`).
15. **Who came and went is kept** (`World::things_since`): the last 256, one
    for each step of `thing_epoch`. The name index, the pick-ups, the monsters
    listed for a shot or a blast, the portals, the screens, the Effects, the
    streaming's cells and the wires a LogicGate counts take those few and look
    at no other thing. Further behind than that, or after a thing was put in
    between others, they look at all. (The Effects' drawn rows, `EffectTable`,
    take the things their caller names instead: see "The renderer's rows".)
16. **A brush hidden, shown or moved is put in its place in the grid**
    (`grid/refile.rs`), where every brush was filed again. `BrushPrep` says
    which entries were made anew. Movers and doors too, also when one is only
    written to (a speed), and from the first change of a session on. More than
    sixteen, or water or a gravity volume, and all are filed as before; so they
    are, once, for the first brush after scenery was added on a Big World's
    approach (number 18).
17. **A mover that moved is one row** (`MoverRuntime::moved_since`), not every
    mover of the map.
18. **What a Big World has yet to make waits in lists by cell**
    (`fio-sim/src/approach.rs`): physics bodies, and scenery whose collision
    comes from its model. The cells in reach are looked up when a player
    crosses a border; what else came in is the streaming's own list
    (`Streaming::take_entered`). Nothing goes over what waits elsewhere.

Numbers 14 to 17 leave play as it was to the last bit. Each kept column and
list has one writer, and is compared with one made from the records: in every
debug build for 13 and 14, by `kept_lists.rs` in fio-sim, over random worlds,
for 11 and 12.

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
| The collision grid's boxes and planes, and what each brush stops | derived, by the simulation | the same record | its own journal cursor |
| The lists of things of a kind (names, pick-ups, monsters, screens, wires) | derived, by the simulation | the things' records | `World::things_since` |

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
of it the keeping: what goes to the disk loses its item (see "Left", 7).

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

* **Things come or go:** mended, see "Rows that keep their place". What is left
  of it is listed there.
* **A prop with a Rotate animation:** each is turned every frame of Play, seen
  or not (hidden ones not). About 1 us each; 12 at most on a shipped map. The
  view distance is not known where the table is made.
* **Play begins:** `Scene::sync_brush_poses`, the panes, glowing brushes and
  screens ask every brush of theirs where it is, once; and again should more
  have moved than the log of it keeps. (A mover that moved is one brush for
  each of them now: see "Drawn between ticks".)
* **A water that changes, a glowing brush that comes or goes:** the rows of all
  of that kind, laid out again by slot. All again and its own row alone (`two_ways`, us):
  0.08 and 0.06 of 9, 0.28 and 0.13 of 100, 2.9 and 0.39 of 1,024, 24 and 8.2
  of 8,192. The most on a shipped map: 1 and 9. Holds to some 100 of a kind;
  the pick-ups' light, which takes all the glowing brushes again with one,
  adds 4 to 7 us of 100 and 49 to 100 of 1,024. (Decals are mended: one is
  taken out or put in, 2.4 us of 1,024 where it was 420 to 470.)
* **A model that joins or leaves a run:** the rows of that run, as they are
  drawn in the map's order (4.4 us with 1,024 in it).
* **The sun's map** is drawn whole when a caster in it changed: that is the
  graphics card's work, and Python's second map for what stands is not ported.

## Rows that keep their place

The entity table (`fio-sim/src/entity_table.rs`) had a row for each thing, in
the map's order and with no gaps, so a thing that came or went made every row
after it another thing's.

### What each reader needs of it

Written down before anything was changed (2026-12-24).

| Reader | Goes over | Order | No gaps | Keeps by row, from frame to frame |
|---|---|---|---|---|
| `Sprites::split`, `draw` | the rows changed; all sprites when the eye moves | the map's: it settles which of two sprites at one distance is drawn first | no | `sprite_rows` (sorted), `spins`, `lit`, `pickup_light`, the drawn list |
| `Sprites::step_walkers` | the rows moved | none | no | each soldier's step (`gaits`, `walking`, `stepping`) |
| `Sprites::update_play` (alert icons) | `alerts()` | the map's; an icon's bobbing starts from its row's **number** in that order | no | nothing |
| `Models::update`, `lay_out`, `plan` | the rows changed; a run's rows; all of them for a plan | the map's within a run (fading ones are blended in it) | no | class, recipe and instance of each row; each instance's row |
| shadow casters (`passes/shadows.rs`) | the rows changed | none: a caster is found by its key | no | the caster's key |
| `Scene::sync_probes` | the things changed | the map's: the first of two probes that reach a place wins | no | `probe_rows` (sorted) |
| `Scene::sync_entities` (picked, left out by a filter) | what is named | none | no | the set of rows left out |
| `GuiScreens::pose` | the rows changed | none | no | nothing (by the World's slot) |
| `ViewMarks::model` | one row | none | no | nothing |
| the oracle's bytes (`fio_diff::numpy`), the debug tables | every row | the map's | **yes**: they are Python's columns | nothing |
| interning recipes, `light_offsets` | rows as they are read | the map's among those read in one frame: it numbers the recipes, and the runs are in that order | no | recipe numbers |

Saves, the write log and the play digests do not read the table: they go by the
World's own rows, which stay in the map's order with no gaps.

So: nearly all need the map's order, only the oracle and the debug tables need
no gaps, and all who keep anything keep it by row.

### The ways, and the one taken

Timed on a model of the table with the same columns, half of it sprites and
half models of 20 recipes, after as many had come and gone as there are
(`fio-sim/tests/row_ways.rs`; cloud container, the second of two runs, us,
middle; in brackets the mean):

| Things | Way | One goes, one comes | Models planned | Sprites placed and sorted | Rows filtered |
|---|---|---|---|---|---|
| 100 | rows close up (as it was) | 2.9 (3.1) | 0.69 | 0.82 | 0.11 |
| | **gaps, squeezed out at a quarter** | 0.07 (0.20) | 0.75 | 0.86 | 0.13 |
| | gaps filled again from a free list | 0.07 (0.08) | 0.71 | 0.84 | 0.10 |
| | the last row put in the gap | 0.10 (0.11) | 0.68 | 0.86 | 0.10 |
| 800 | rows close up | 24 (25) | 5.6 | 8.5 | 0.71 |
| | **gaps** | 0.08 (0.34) | 5.7 | 8.6 | 0.92 |
| | free list | 0.09 (0.09) | 5.8 | 8.8 | 0.77 |
| | last row | 0.14 (0.15) | 5.7 | 8.7 | 0.77 |
| 8,192 | rows close up | 510 (519) | 29 | 88 | 12 |
| | **gaps** | 0.11 (0.38) | 33 | 84 | 15 |
| | free list | 0.18 (0.21) | 157 | 117 | 20 |
| | last row | 0.21 (0.21) | 147 | 107 | 20 |

A free list and a swap give up the map's order, so each row must hold what it
sorts by, and whoever wants the order has to ask it: a plan of the models is
five times as dear with 8,192 things, and the sprites a quarter dearer. That
is the dearer frame a cheaper spawn was not to buy.

**Taken: gaps.** A thing that comes takes the row after all the others, as it
does in the World; one that goes leaves a blank row. The rows are in the map's
order for nothing, and a row is no other thing's until the gaps are squeezed
out, so what a reader keeps by row is right until then. They are when there
are more than 1,024 (`MOST_GAPS`) and more than a quarter of the rows are, at
a whole read (`begin_frame`: a map opened, a journal that overflowed), or when
the editor's undo puts a thing back between others.

* A reader is told of both by `changes_since`, as of any row written. It drops
  what it keeps of a row with no `handle`.
* `rows_version` moves when the rows are numbered anew; `renumbered` says where
  each went, which the soldiers' steps follow. (They stayed by the old numbers
  before: after a thing went, every soldier after it took over another's.)
* `rank` is a row's number in the map without the gaps, for the alert icons.
* The oracle and the debug tables read a table that is always read whole, and
  so has no gaps.
* `entity_table.rs` (its tests) holds the table to one read whole in every frame, number
  for number, over 500 frames of random comings and goings; `frame_rows.rs`
  does so for what the renderer makes of it.

* **Drawn between ticks** (`fio_sim::motion`): its rows are its own, found by
  handle, and it tells the table by handle. `smooth_scene.rs`
  (`a_gap_and_rows_numbered_anew_break_no_step`) has a lift, its lamp and stain
  and loose drums on their way while things go before them and come after, and
  the rows are numbered anew six times: every step is the thing's speed times
  the frame's time, and what is kept is what a fresh scene makes.
* Whoever holds a `Handle` asks the table for its row (`EntityTable::row`), and
  whoever holds a row and wants the record asks the World by its `handle`. A
  row number is good in one of the two only. In a packed table the two are
  equal, so a mix-up shows in no test but one in which something went.

### What a thing that comes or goes costs now

The renderer's part of the frame (`Scene::sync_entities`, `frame_rows --
--ignored what_the_loops`, release, us, the middle; the range over three runs before
and three after in turn; the container is shared and swings by half):

| | 800 things, before | after | 8,192, before | after |
|---|---|---|---|---|
| A thing comes, goes | 270 to 390 | 2.7 to 4.7 | 3,600 to 6,100 | 2.5 to 8.8 |
| The map's first goes, and is put last | not timed | 2.3 to 3.5 | not timed | 6.2 to 12 |
| A decal hidden, shown | 22 to 31 | 1.8 to 3.1 | 420 to 470 | 2.6 to 4.8 |
| The camera moves (every row read), five runs each | 55 | 48 | 790 | 600 |
| The same with the gaps as many as may be | | 51, beside 63 without | | 490, beside 550 |
| The frame that squeezes the gaps out | | 540 | | 3,500 to 7,100 |

So no frame is dearer but the one that squeezes, which costs what *each* coming
or going did before. It comes once in more than 1,024 goings, and once in some
2,700 with 8,192 things.

In the tick (`one_passes`, `fio-sim/src/loop_cost.rs`: us, the middle, before
and after):

| | 8,192 things | Office_1970s, 10,165 |
|---|---|---|
| The whole tick in which a physics Prop goes | 1,580 to 1,640 → 540 to 950 | 940 → 51 |
| of that, the pick-ups listed: the record of every Prop was read for the furthest reach | 940 to 980 → 4 to 8 | 860 → 3.5 |
| The World closing up behind the map's first thing | 120 to 125 → 28 | 150 → 36 to 40 |
| the same behind the last (what Play made is last) | 1.6 → 1.5 | 0.75 → 0.75 |

A quiet tick is as dear as that now: 560 to 1,000 us and 45 to 48 in the same
runs.

* **Pick-ups** keep the few Props that reach further than the usual, and how far.
* **Portals** were linked again, each thing's kind read as text and each name
  looked up. They are (`Portals::links_hold`) only when a portal passed, or a thing with a name
  one leads to, or any thing was given another name (`ThingStore::renamed`).
* **Explosives and the monsters a shot may hit** take the few that passed.
* **The "movers" stage** was put at 140 to 340 us a tick. That is what
  `LOOP_SPANS` prints for 200 ticks together. It is 0.2 us of a quiet tick on
  a map of 6,000 brushes, and 1 to 3 us on one of 8,192 things whether one
  passed or not; over 1,200 ticks of the office map it took 3.2 ms in all.
  Nothing to mend.
* **Parented lights and decals** find their movers once, as Play starts, and do
  nothing when a thing passes. What they look at in each tick is mended on
  `agent/sweep-world`.

### What is left of it

`no_reaching_back.rs` (`PASSING_STAYS`) holds the first three to a limit; the
first two were timed by `rows_read_again` (`loop_cost.rs`), among 8,192 things.

| Goes over | Cost, us | The other way | Most on a shipped map | Holds |
|---|---|---|---|---|
| every portal's row, read again | 0.3 to 0.4 of 2, 1.4 to 4.1 of 16, 5.8 to 8.5 of 64, 24 to 46 of 256 | only finding its row again: 0.05, 0.06 to 0.16, 0.16 to 0.24, 0.35 to 0.78. Not taken: what the tick knows of the bodies by a portal starts afresh with the links, and play would not be the same | 2 (in `maps/`) | to some 64 |
| every Effect's row: place and lifetime | 0.1 of 2, 0.2 to 0.7 of 16, 0.6 to 0.8 of 64, 1.3 to 2.8 of 256 | as for the portals. Not taken: Python's reconcile takes them from the record then, and an Effect moved untold is put right by it | 5 | to some 64 |
| the monsters that take pick-ups, those that drop things, the AI's list | 8 to 40 with 400 monsters | listed as they change: built on `agent/sweep-ai`, and not twice | 40 | until that is merged |
| the World's rows after one that goes, a block a column | 28 to 40 for the first of 10,000; about 1 for one Play made | steady rows in the World as well: every saved map, write log and digest goes by its order, and each reader would have to skip gaps | | to some 10,000 things: only a person or a console takes one from the front |
| the run a model joins or leaves | 4.4 with 1,024 in it | gaps in the run: drawn as instances | | as above, "The loops that are left" |
| every row, when the gaps are squeezed out | 540 with 800 things, 3,500 to 7,100 with 8,192 | squeezed out a few at a time: each reader renumbers what it keeps each time | | while a map's Play loses fewer than some thousand things a minute |

## The textures' memory

`fio-app/src/texture_budget.rs` (what they may take, and which gives way),
`textures.rs` and `hd_material.rs` (the pictures), `tex_arrays.rs` (the arrays
on the graphics card).

**One budget for the machine**, worked out once at start and shared: the map's
textures first, Advanced's material maps from what those leave. Classic makes no
material maps, so there the map has all of it. Once Advanced draws, the map
leaves them a quarter: with nothing left every surface would be flat. The
decals' array keeps its own limit of 64 MB, as before, and the frame's targets
and shadow maps are not counted.

| Memory | Textures may take | of which the map (Classic; Advanced) |
|---|---|---|
| **shared** (integrated, or no card), under 22 GB found | a sixth of it, 256 MB at the least | all; three quarters |
| &nbsp;&nbsp;4 GB | 683 MB | 683; 512 MB |
| &nbsp;&nbsp;8 GB | 1.3 GB | 1.3; 1 GB |
| &nbsp;&nbsp;16 GB | 2.7 GB | 2.7; 2 GB |
| **shared**, 22 GB found or more (sold as 24) | 8 GB | 4; 4 GB, as it always was |
| **a card's own** | two thirds of it, no more than half the computer's | |
| &nbsp;&nbsp;2 GB | 1.3 GB | 1.3; 1 GB |
| &nbsp;&nbsp;4 GB | 2.7 GB | 2.7; 2 GB |
| &nbsp;&nbsp;6 GB | 4 GB | 4; 3 GB |
| &nbsp;&nbsp;8 GB | 5.3 GB | 4; 4 GB |
| &nbsp;&nbsp;12 GB or more | 8 GB | 4; 4 GB |
| **a card's own, not known** | as a card with a quarter of the computer's memory, 1 to 6 GB | |
| **it does not say what it is** | the less of that and of the shared table | |

Low-power graphics (`machine.rs`: Intel's HD and UHD, an SQ3's) with shared
memory have a sixth of it too, and 4 GB at the most however much there is.

*Why a sixth:* the system, the browser, the map, its models and the frame itself
live in the same memory, and a picture passes through it while it is decoded.
What a system reports is less than what was sold (15.3 GB of 16), so the figures
in use are a little lower. *Why a jump at 22 GB:* a budget is a limit, not a use;
from there on 8 GB can be spared, and an Apple computer with 24 GB, which calls
its graphics integrated, is to look as it did. *Why two thirds:* the card's own
memory is for graphics, but the frame, the shadows and the desktop need theirs.
*Why no more than half the computer's:* pictures are decoded there, whatever the
card holds.

**What is known, and what is guessed.** wgpu says what kind of card it is, not
what memory it has.

| | Computer's memory | A card's own memory |
|---|---|---|
| Linux | known (`/proc/meminfo`) | AMD's known (`mem_info_vram_total` of its PCI device); NVIDIA's and Intel's **estimated** |
| Windows | known (`GlobalMemoryStatusEx`) | known where the driver wrote it in the registry (`HardwareInformation.qwMemorySize`), else **estimated** |
| macOS | known (`hw.memsize`) | Apple's own share the computer's; a card of its own in an older Mac is **estimated** |

The line in the console at start says which: "graphics card with 8 GB" was read,
"taken for 4 GB" is a guess. wgpu's `memory_budget_thresholds` would have the
driver refuse earlier than it must, on DX12 and some Vulkan drivers only; it is
not used. A refusal is caught instead (`Fit::Refused`): the budget falls to three
quarters of what was asked for, the textures go down for it, and it is asked
again. (Not every driver refuses: some move textures to the computer's memory,
which is slow, not fatal.)

**What gives way.** Nothing within the budget. Over it, all of the largest size
go down one step (2048, 1024, 512, 256) before any of the next; within a size
those asked for last go first, for what is near is asked for first. None goes
below 256 pixels (`texture_smallest`), even if the budget is passed; material
maps may go down to 64, which is more to look at than none. `Places` works this
out from the sizes and the order of asking, both known from the files' headers
before any is decoded, so the order they are decoded in changes nothing. It is
done when a texture is added or the budget falls, never a frame.

**The same pixels.** A picture kept smaller is its own mip chain without the
largest levels, whether it was cut as it was decoded, while it waited, or on the
card, where the levels it keeps are copied to a smaller array and nothing is read
again.

**What is allocated.** An array has room for up to double what it holds, but the
spare is no more than a 128th of its share for each size, and what is allocated
stays within the budget with it. Before, 65 textures of 2048 pixels had room for
128. While an array is made anew the old one is there too, for the length of the
copy.

**When.** The map's textures are asked for before the card is opened. Until then
they may take half the computer's memory, which is no less than any card will be
given, and are fitted once more when it is known, before the first is uploaded.

**Settings.** `[Renderer] texture_memory` = `auto` or a number of MB, which has
the last word, and `texture_smallest`; both on Settings > Advanced, with what the
open map uses. A change is in force with OK, but detail that was given up comes
back only at the next start.

**Left:** textures stay until Fio closes, so opening one map after another adds
up (as before); under a small budget the later ones are then less sharp.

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
is **not built**: measured, the repack costs too little on the largest map
that ships. In a cloud container, one worker, 1,500 ticks across
`Office_1970s` with 800 monsters (`whole_tick_cost`, with spans put in for the
purpose), with up to 1,400 bodies parked and up to 805 coming back in one tick:

| | |
|---|---|
| The repack, mean over all ticks | 0.004 to 0.005 ms of 1.6 to 2.1 |
| In the 51 ticks that had one, mean | 0.12 to 0.15 ms of 3.3 to 4.2 |
| The dearest repack | 0.24 to 0.28 ms, in ticks of 1.1 to 1.5 |
| In the worst tick (8.6 to 12.5 ms) | 0.05 to 0.07 ms |

By how many are parked (`fio-sim/tests/parked_bodies.rs`, microseconds of
`refresh_flags`, 64 bodies live, range of three runs):

| Parked | 1 returns | 256 return | A tick when none does |
|---|---|---|---|
| 400 | 20 to 27 | 44 to 64 | 1.1 to 1.7 |
| 1,600 | 84 to 122 | 127 to 146 | 3.5 to 4.7 |
| 10,000 | 762 to 840 | 851 to 855 | 19 to 24 |

So it is the thing to build if a map parks some ten thousand bodies. `body
flags` in `PLAY_SPANS` output is not by itself the sign: in the worst tick
above it was 1.5 to 2.1 ms, most of it other work (see the next part).

## Bodies at rest

What a loose prop costs while it rests near the player (`fio-sim/tests/
parked_bodies.rs`; cloud container, one worker, two runs of five, the middle
of each, ms a tick). "Driven": a heavy body goes through them; 6 to 22 are
awake at a time. The bodies end the same to the last bit.

| At rest | Nothing moves, before | now | Driven, before | now |
|---|---|---|---|---|
| 100 | 0.010 to 0.011 | the same | 0.065 | 0.058 to 0.072 |
| 1,000 | 0.028 to 0.032 | 0.024 | 0.28 to 0.29 | 0.18 |
| 5,000 | 0.075 to 0.076 | 0.044 to 0.047 | 1.04 to 1.05 | 0.55 to 0.69 |

Of 5,000 at rest, 0.008 to 0.009 ms is physics.

* **The broad phase** sorted every body several times a step. Those outside
  the box round all the moving ones are left out before the sort
  (`rigid::pairs::within_reach`).
* **No body is held against every other.** What a body in the air stands on is
  looked for among those whose boxes can touch it, by the same broad phase
  (`soma::beneath`), and is the same body as before. All of 5,000, ms:

  | | On the floor | In stacks of five | In the air |
  |---|---|---|---|
  | Before | 1.8 to 3.1 | 13 to 18 | 35 to 43 |
  | Now | 1.8 to 2.2 | 2.2 to 2.5 | 1.7 to 2.0 |

* **What rests on bodies hidden together is woken once for all of them**
  (`Soma::refresh_flags`), not by a look at every body for each.
* **A thing's body is found from its slot** (`PropPhysics::place`): what the
  journal names is looked up, where a table of every thing was made and every
  body and every parked one gone through. A tick in which one flag changed, us:
  3.5 to 4.3 before with 1,600 parked and 0.4 to 0.5 now; 20 and 0.6 with
  10,000. A debug build checks the places against the lists.
* **Who crossed a cell** is read from the rows whose origin was written
  (`Soma::take_moved`), not by comparing every origin.
* **The step turns and copies only the bodies it moves or meets**
  (`Bodies::rotations_of`; `rest::balanced`, which filled 128 bytes a body).

### What a mover that moved has on it

A body asleep on a lift was not woken by it, and the lift went up through it.
Now each step of the bodies takes the movers that moved since the last one
from their table's list (`MoverRuntime::moved_since`,
`PropPhysics::movers_that_moved`), and looks only at what each has near it
(`soma::aboard`):

* **The bodies' boxes are filed in a grid** of 128-unit cells
  (`soma::cells`), the live ones' and the parked ones' each. A row is filed
  again when its origin is written (`Soma::set_origin`, the one writer).
  Nothing is filed, and nothing noted, before a mover first moves; while none
  moves again the notes stop at one a body.
* **What rests on a mover and sleeps is carried asleep**, its row and its box
  alone written, unless something is in its way or it stands on something that
  stays; only then is it woken and stepped with the mover
  (`rigid::carry`). Kept awake, a leaning stack falls apart, on a floor too.
* **Parked bodies go with their mover too**, without being stepped: the thing
  is written where it is, and the streaming files it from the journal.

5,000 crates at rest near the player and a lift of 512 by 512 elsewhere, one
worker, cloud container, ms a tick, the mean of 600 ticks, the middle of five,
two runs of each (`parked_bodies.rs`,
`a_lift_goes_and_5000_rest_elsewhere`; before, what is on the lift is not
carried):

| The lift | Tick, before | now | Of it physics, before | now |
|---|---|---|---|---|
| stands | 0.019 | 0.021 | 0.006 | 0.006 |
| goes, nothing on it | 0.020 | 0.022 | 0.006 | 0.006 to 0.007 |
| goes, 4 crates on it | 0.020 | 0.029 | 0.006 | 0.013 |
| goes, 100 crates on it | 0.020 | 0.058 to 0.059 | 0.006 | 0.042 to 0.043 |

(Between two builds of the same code the whole tick differs by as much as the
first two rows do: it was 0.021 before and 0.020 now in another pair.)

Loops this has brought that go over more than what is on a mover:

| Loop | Goes over | Cost | Why it stays |
|---|---|---|---|
| `Soma::file_bodies`, the first time a mover moves, and the next time one does after rows went (a body removed or parked) | every body's box, once | the first ticks' dearest is 0.36 to 0.58 ms with 5,000, where it was 0.04 to 0.10 | Rows are renumbered then, and every column is repacked too (above). To follow the renumbering costs a walk of the grid as well. |
| `PropPhysics::movers_that_moved` | every mover, when their list does not go back so far (more than 1,024 moves between two steps, or rows of the table gone) | 0.7 us for 100 movers, 6.3 for 1,000, 43 to 45 for 5,000; told of one, 0.07 to 0.11 whatever their number | A mover that has not moved is a look in two tables. With so many moves to tell, most movers have moved. |
| `PropPhysics::movers_put` | every mover | 0.3 us for 100, 2.9 for 1,000, 18 for 5,000 | Once, at Play start and after a load. |
| `Soma::wake_on_brushes` | the bodies awake in this step | 0.07 us for 100, 0.5 for 1,000, 2.7 for 5,000 | One flag each, of those the step goes over many times. |
| `PlaySession::make_aboard` | in a Big World with bodies yet to be made: the cells under a mover that leaves its authored place | 0.02 us with no mover moved; with 5,000 bodies unmade, 0.2 us in the tick a mover leaves its place, 21 for 100 at once; 0.06 and 0.7 on their way (`make_aboard_timed`); nothing after the last body is made | What stands there goes with it, so it has to be there. |

(`parked_bodies.rs`; `every_mover_asked` in `props.rs`; `brushes_among` in
`soma/aboard.rs`; one worker, cloud container, the middle of 41, two runs.)

### Loops over every body that remain

Run each tick or step with nothing awake, 5,000 bodies (`cargo test --release
-p fio-physics --lib -- --ignored --nocapture loops_over`):

| Loop | Goes over | Cost | The other way, and why it stays |
|---|---|---|---|
| `Soma::rows_in_box`, for `player_colliders` and `player_clear` (and `player_push`, walking) | the kept boxes | 5.5 us a call; 1.0 for 1,000; 0.15 for 100 | Sorted by x: 1.8, 0.8 and 0.36 us, so the loop wins below some 1,000. The sort would be made again after every step that moves a body. One grid of boxes kept from step to step would replace this and the broad phase's sort. |
| `any_set` over `awake`, `recover`, `kinematic`, `held` | one flag each | 0.06 us each; 0.02 for 1,000 | A sorted list with 20 set: 0.04 and 0.016 us, so they are level at 1,000 and 0.02 us apart at 5,000. `awake` is written in some 25 places. |

Not timed one by one, and not run each tick at rest: `Soma::ground_row` (while
the player stands on a body), `first_body` (a shot), `row_of_brush`,
`moving_rows` and `solid_rows` (monsters; the first ends at once with none
awake), `wake_dependents` (a pass a level of the stack, once a batch).

Run in a step only when a body is awake: the flags the solver is given,
`settle_due`'s and `moving`'s filters and `was_awake` (`fixed.rs`),
`after_solve`, `stand_meshes`, `ask_step_gravity` (with gravity volumes),
the bounding boxes and masks of `need_near`, `substep` and `settle`, the
counts of `held_by`, `recover` (when a body has just come to rest), and
`world_boxes`, which makes every box again after a step that moved any: 35 us
for 5,000. They are the 0.4 to 0.6 ms a tick of physics with one body driven
through 5,000. **No list or kept column has been timed against them yet.** A
kept grid of boxes, updated by the bodies that moved, would remove most.

A repack (a body removed, parked or back) goes over every column, and
`PropPhysics::renumbered` over every place, once a batch.

## Loops that remain in a tick

Found by running, not by reading: `bench/loops_that_grow.sh` plays 60 ticks at
rest under callgrind, on a Big World map (800 monsters, 5,000 props, 20 of
each thing that moves, tells or can be used) and on `Office_1970s`, each as it
is and with twice as much in it, and names every line that costs more on the
larger. What a loop costs is that growth: about what the smaller map's share
of it is, in instructions a tick. With `FIO_COMES=1` a light comes or goes
before every tick. On commit 3c0d3f27 with the two loops mended below; the
lines are that tree's.

`fio-sim/tests/no_reaching_back.rs` holds the stages to it: one that looks at
more on the larger map has to be in its list `STAYS`, within a limit, and a
mended one has to leave it. The test sees records, `FastMap` keys and handles
by itself, but a loop over a plain column only where `tally::rows` counts it:
the script is what finds a new one of those.

### At rest

| Loop | Goes over | How often | Big World | Office | Stays, or who mends it |
|---|---|---|---|---|---|
| `Player::canonical` player.rs:453 | every mover, for each it gathers | a player's move | 35,900 | **776,700** | agent/sweep-world. Half the office's tick, and it grows with the square |
| `Player::update_in`, `collider_of`, `SpatialGrid::collider` player.rs:709, 461; grid.rs:1524 | every mover | the same | 12,900 | 60,900 | agent/sweep-world |
| `Pace::choose`, `pace::seen` pace.rs:135, 43 | every monster | an AI step | 37,300 | 0 | agent/sweep-ai |
| `Monsters::left_behind`, `takers` monsters.rs:511, 487; `Pickups::monsters_take` pickups.rs:1118 | every monster that drops or takes things, its record opened | a tick | 4,100 and the records | 0 | agent/sweep-ai |
| `Portals::release_player_from_closed_holes`, `open_holes`, `open_pairs`, `refresh`, `transit_player` portals.rs:1226, 1095, 482, 925, 1738 | every portal, a dense row | a tick, a player | 39,000 | 0 | stays: 0.32 us for 8 pairs, 1.1 for 40. No shipped map has more than one pair |
| `CarriedModels::follow` groups.rs:530 | every carried or turning model | twice a tick | 7,600 | 0 | agent/sweep-world |
| `TextureLights::refresh` texture_light.rs:301 (`py_round`: text and back) | every light that follows a picture | a tick | about 60,000 | 0 | agent/sweep-world |
| `Triggers::sample_use_prompt` triggers.rs:720 | the triggers that wait for the use key, a dense row | a tick, a player | 0 | 1,480 | stays: under 0.5 us for the office's 123. The other way, by cell, not timed |
| `Table::advance`, `poll_due` trigger_table.rs, triggers.rs:854 | every trigger's time to its next poll, a dense row, which every poll changes | ten a second | 230 | 730 | stays: 0.49 us a poll for 125 against 1.4 for a queue, and the loop wins at every number up to 10,000 |
| `GuiRuntime::near` gui_runtime.rs:834 | every GUI carrier, a dense row (its record until now) | a tick, a player | under 1,000 | 1,230 | for now: 0.09 us for 50, and the office has 48. By cell it is 0.009, faster at every number, but for the carriers that move. To be filed in `reach.rs` when agent/sweep-world brings it |
| `interact::handle` interact.rs:171 | every door | a tick, a player | under 1,000 | 1,000 | agent/sweep-world |
| `door_sounds` gameplay.rs:774 | every door's state | a tick | under 1,000 | 930 | agent/sweep-world |
| `Soma::rows_in_box` | the kept boxes | a player's move | under 1,000 | 2,340 | stays, up to some 1,000 bodies: "Loops over every body that remain" above |
| `update_logic_timers`, `Parenting::update_lights`, `Groups::update` timing.rs:263, parenting.rs:175, groups.rs:363 | every timer, parented light, group | a tick | 2,900 | 1,150 | agent/sweep-world |
| `GravityVolumes::update` gravity_volumes.rs | every volume's blend, a dense row | a tick | 150 | 0 | stays: 0.019 us for 40, 0.007 for 2. No shipped map has more than one |

### When a thing comes or goes, besides

| Loop | Goes over | Big World | Office | Stays, or who mends it |
|---|---|---|---|---|
| `monster_handles` host.rs:547 | every thing's kind | 31,300 | 34,400 | agent/sweep-ai |
| `Monsters::relist`, `takers`, `left_behind` monsters.rs:487, 511 | every monster's record | about 140,000 | 0 | agent/sweep-ai |
| `Portals::keep_links` | every portal, read again | 4,200 | 0 | stays: a row a portal, when things come or go |

`Portals::rebuild_links` went over every thing for the portals, again for each
group that opens by itself, and over every name for the ones they lead to,
whatever had come or gone: 423,000 of a tick on the Big World map. The links
are kept now while nothing that came, went or was written to is a portal, or
has or had a name one leads to (`ThingStore::renamed` tells of a new name).

### Not in these tables

* **What runs only while something happens** (a shot, a blast, a door on its
  way, a fight, a cell crossed, a brush hidden) is not played by the script.
  `fio-sim/src/loop_cost.rs` times the shots, the grid and the lists.
* `BrushTable::sync` goes over every brush; no tick and no frame calls it, only
  the debug tables and the parity harness.
* `EntityTable`, with the renderer's own loops, is in "The renderer's rows".
* Terrain, saves and links have no loop that grows in a tick at rest.

The times are the best of 200 (`cargo test --release -p fio-sim --lib
loops_that_stay -- --ignored --nocapture`), cloud container.

## Drawn between ticks

`fio_sim::motion` (2026-12-24). Its one writer is the end of the tick, from the
lists the tick leaves: who the mover table says moved
(`MoverRuntime::moved_since`), Soma's `stepped`, the things journal. A row goes
when its thing has stood a step. With nothing moving a tick looks at three empty
lists and a frame at none, and no reader is told of a change.

**How a reader is told.** Of things, by the log of the table it reads
(`EntityTable`, `LightTable`): a row between two poses is written at each frame,
once more in the frame in which it comes to rest, and then not. Of brushes, by
one log in `Motion`: those drawn elsewhere than the frame before. It is what
`drawn_runtime()` answers `moved_since` from, and `inputs::Following` is how
far a reader has read it. The scene's brushes and shadows, the glass, water and
fog, the edges, the glowing brushes and the screens each look at those, and at
what was written since as authored. `frame_rows.rs` counts it: with a lift, a
lamp and a stain on it, two doors and a drum going, three brushes are asked
where they are in each frame, on nine rooms and on eighty-one.
`smooth_scene.rs` plays at random and holds what is kept against a scene made
afresh.

The loops in it, and in those that read it at every frame in which something
moves:

| Loop | Over | Cost | Why it stays |
|---|---|---|---|
| the rows, a tick and a frame | what is on its way | below | that is the work |
| the lights, decals, Effects and table rows drawn on their way | the same, each looked up by slot | below, in "entities" | the same |
| the moving brushes, for a thing that steps near one | brushes that moved this tick | 12 us a tick, with 100 monsters stepping among 50 lifts (`smooth_motion many_at_once`) | a compare of two numbers each, and only inside the box round them all; a grid would be made anew each tick |
| the panels of a screen that moved | that screen's | | the screens' buffer is uploaded whole: one `write_buffer` |
| the table's rows and brushes, once | the map | things: 240 us on the office map, 83 with a Big World's 6,000 (`tick_at_rest`); brushes: 22 to 26 us on the office map | at Play's first tick or frame, after a saved game, and when a log was overrun: where each is |

Measured in the container (4 cores, release). A tick at rest is what it was:
34.6 us on the office map, 34.8 without it; the table's own part is 0.13 to
0.22 us, with up to 20,000 things. With things going (`moving_cost`: 400
furnished rooms at rest, and 0; 40 drums, 6 monsters and 4 lifts; 500, 100 and
50, each lift with a lamp and a stain on it), frames at 144 Hz, mean us:

| On their way | | A tick | of it motion | Place | Scene sync | Brush poses | Entities | Effects, glows | A frame |
|---|---|---|---|---|---|---|---|---|---|
| 0 | in ticks | 140 | | | 0.2 | 0.05 | 0.5 | 0.1 | 0.9 |
| | between them | 142 | 0.2 | 0.05 | 0.2 | 0.05 | 0.5 | 0.15 | 1.0 |
| 50 | in ticks | 212 | | | 7.0 | 13.6 | 7.7 | 0.3 | 28.6 |
| | between them | 217 | 4.0 | 1.7 | 6.9 | 2.3 | 13.2 | 0.4 | 24.5 |
| 650 | in ticks | 540 | | | 57.5 | 27.7 | 94.5 | 0.9 | 181 |
| | between them | 582 | 41 | 22 | 55.9 | 27.5 | 199 | 2.1 | 307 |

"In ticks" is the code without it: what moves is drawn again in 60 frames of
each 144, between them in every one. The brush poses cost no more for that, as
one brush is looked at for each that moved, and not all 1,651.

A shadow map's faces are drawn again when a caster or the light in them is
drawn elsewhere. That was once a tick for a moving brush or light, and is now
once a frame: the same at 60 Hz, up to 2.4 times as often at 144 Hz, and for as
long as it moves. It is not held back to the ticks, for a shadow that steps
under a lift that glides is the fault this is there to mend.

## Streaming's waits

What a tick on a Big World map waited for or went over, and does not now
(2026-12-24; figures in PERFORMANCE.md, "Streaming's waits"):

* **The disk, for a place that is known of** (`Paging::know`). Read ahead:
  where a player starts again, once they are dead or have fallen below all
  there is; the far side of a portal and the node of a teleport trigger, from
  512 units off. The list of triggers is made as disk streaming begins. One
  changed later, a jump by a script or the console, and a respawn of a living
  player are waited for; there, what is switched on at once is read first.
  Results never depend on it: what is late is waited for, as before.
* **The phrases of the map, for each name with a space or a slash**
  (`Names::holds`). They are found by a sorted list of their breaks.
* **Every string of the map in one tick after a load** (`gather_names`): 2,048
  objects a tick, and nothing goes to the disk until it is done.
* **Every changed thing, for the few with a body** (`PropPhysics::
  refresh_flags`): the journal is drained of the slots that have one, and the
  places are numbered once for those that come and go together.

The loops that stay. The first two: `cargo test --release -p fio-sim --lib --
--ignored --nocapture ways_and_names`, microseconds, cloud container.

| Loop | Goes over | Cost | The other way, and why it stays |
|---|---|---|---|
| `Paging::know` | each linked portal and teleport trigger, when a player has moved 128 units, with the far cells on the disk | 0.02 for 10, 0.17 for 100, 1.7 for 1,000, 17 for 10,000 | Filed by cell: 0.07, 0.13, 0.10, 0.10. The loop holds up to about 80; at 1,000 it loses 1.6 us each 128 units walked, and a list by cell would have to follow portals that are carried. |
| `Names::list` | the phrases' breaks, sorted, once a gathering | 26 for 100 phrases, 276 for 1,000, 3,189 for 10,000 | Reading the phrases through for each name: 2.6, 29 and 315 a name, against 0.14, 0.19 and 0.24. The list pays from some ten names on; the office map asks for 19,125. |
| `SpatialGrid::refile_some` | every row and cell (`renumber`), every mover (`filed_as_now`) | 0.2 to 0.3 ms a refiling on the office map | Filing all of it: 6 to 7 ms. Rows that keep their numbers would make it less; not built, not timed. |
| `Journal::drain_of` for the body flags | what a cell switched, up to 8,300 things | 0.2 ms, in the ticks that switch cells | A journal of bodies alone would be told by who parks; not built, not timed. |
| `Soma::stow`, `unstow` | every row that is live, every row that is parked | 0.1 to 0.3 ms each | See "The stash of parked bodies". |

## Left, in the order they look worth doing

1. **Colour, filter and transform out of the 3D vertices** and into a row per
   object. Saves the second CPU copy of the triangles (about 20 MB on the
   office map) and most uploads for movers and selection. Touches every 3D
   pass; needs a real graphics card.
2. **Fewer, larger uploads.** Merge ranges across small gaps; split a pool's
   compaction from the others'. Measure on a real card first.
3. **Streaming's flags as columns.** Done (number 6 above).
4. **The AI's shadow copies.** Done (number 9 above).
5. **One parse of a model for drawing, bounds and collision.** Done
   (`fio_sim::model_file`; THREADING.md, "One parse of a model").
6. **The slot stash** above, if a map ever parks some ten thousand bodies.
7. **Items of brushes on the disk.** They are dropped with the record, so on a
   Big World map as the app plays it a brush that comes back is still solved
   again. Keeping them would save most of what is left of the Scene's sync,
   for about the memory the disk was meant to save. Weigh the two first.
8. **The AI's threads from 512 monsters.** All near, 512 take twice as long on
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
