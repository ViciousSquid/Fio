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
| `fio_sim::watch::Watch` | which stages have a row for a thing, and which things were written | a word a slot, a list a stage | the stages of the tick | new: "The stages between the player and the physics" |
| `fio_sim::movers::MoverTable`, `fio_logic::timing`, `fio_logic::manager`'s queue | movers and doors; timers; delayed inputs | rows, and the list of those awake or a heap of times | the tick | keep; what is idle is not gone over |
| `fio_ai::MonsterTable` | what a monster tick reads of every monster not parked | parallel columns, read afresh each AI tick | the AI | keep; see "Left" 4 |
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

## The stages between the player and the physics

Movers and doors, timers and delayed inputs, what is carried, lights, sounds,
Effects and explosives, cutscenes, the camera (2026-12-24). Each has a table of
what is awake, written when something changes; `fio-sim/tests/idle.rs` counts
what a second of Play looks at, with one and with 120 of everything idle, and
wants the same number. (`looked` in each table is that count.)

**How a stage hears of a change.** `fio_sim::watch::Watch` reads the thing
journal once for all of them. It has a word for each thing's slot, saying which
stages have a row for it, and leaves each stage the things of its own that
were written, moved, came or went. It is the only reader; a stage whose list is
empty is done. The mover table tells who goes with a mover that it moved
(`MoverTable::take_stirred`). Debug builds compare the timers', the Effects',
the explosives', the door sounds', the picture lights' and the on-screen GUIs'
tables with the records.

| Stage | Went over, each tick | Goes over now |
|---|---|---|
| Delayed inputs (`IoManager::update`) | every one waiting, copied | those due (`fio_logic::due`) |
| Logic timers | every timer's record, by name | those that run |
| Door sounds | every door | those whose state was written |
| The use key's doors, level changers | every one, a player | those in the player's cell (`fio_sim::reach`) |
| Doors and movers | those open or started | the same, less those a tick leaves as they were |
| Path followers, the path camera | a PathNode by name, its record | the node as kept, until a PathNode is written |
| Groups; parented lights and decals | every leader, light and decal | those whose mover moved, or that were moved |
| Carried and turning models' collision | every one, twice, with a search for its Rotate | those that moved or turned |
| Rotate | every motion | those a step still changes |
| Lights on paths | every one | those under way |
| Lights by a picture | every one | those whose next frame is due |
| The sky's lights | every one, four times a second | none while the clock stands |
| Effects, explosive Props | every thing, when any came or went | those that came, went or were written |
| A cutscene's tracks and fights | every key and fight | the two keys about the moment; the fights on |
| Third-person aim (a frame) | every thing, by its kind | the monsters |
| Looping sounds (a frame) | every one | those heard in the listeners' cells, when one moves |

Measured on made maps with 2,000 idle objects of one kind (`fio-diff`'s
`idle_stages`, release, a cloud container of 4 cores, the median of three runs
of 400 ticks, old and new in turn; microseconds a tick, an empty map 1.3 to
1.7):

| 2,000 of | Before | After |
|---|---|---|
| delayed inputs waiting | 588 | 2.8 |
| models that could turn | 2,460 | 4.8 |
| lights lit by a still picture | 1,185 | 1.7 |
| timers that are off | 12.4 | 2.9 |
| lights on paths, stopped | 5.7 | 1.7 |
| Effects, one thing made a tick | 2,601 | 255 |
| explosive Props, one thing made a tick | 243 | 207 |

This container's times vary by up to twice. Shut doors (1.0 ms) and movers at
rest (1.7 ms with lights on them, 4.0 ms with brushes) cost what they did to
within that, for a loop that is not of these stages: `Player::canonical`, below.
Counted instead, in instructions, by callgrind (300 of each kind, 460 ticks,
million): the timers and delayed inputs 440 to 7.3, the picture lights 527 to
2.9, the models' collision 223 to none, the Effects 162 to 0.7, the parented
and travelling lights and Rotate 72 to 3.6, movers, doors and groups 55 to 9.2,
the explosives 30 to 3.0; `Watch::sync` is new, at 17. All of it 3,053 to 1,587,
of which `canonical` is 881 in both. On the shipped maps the difference is
within the noise: they have few of anything idle.

**Loops that remain.** The costs are over 4,000 of what each goes over, unless
it says otherwise (`idle.rs`, `what_is_left_costs`; the same container, the
middle of three runs).

| Loop | Goes over | Cost | Why it is still there |
|---|---|---|---|
| `Player::canonical` (`fio-physics/player.rs`) | every mover and door, each against all before it, a player a tick | 1,000 us for 2,000 shut doors | It makes the player's list of what moves. The physics' to mend, as are `gravity_frame.rs`'s and the grid's walk over all movers when one moves |
| `Portals::rebuild_links` (`portals.rs`) | every thing, when one comes or goes | 236 million instructions in 920 ticks over 300 things: the most of what a tick with a thing made in it still costs | The portals' branch |
| `GravityVolumes::update` (`fio-physics`) | every gravity volume, a tick | 0.3 us for 256 | Its blends want a list of those that run. The physics' |
| `OnScreen::read` | the revision of each on-screen GUI's carrier, a tick and a frame a player | 1.2 us a tick for 64 | Which carriers were written is `gui_runtime.rs`'s to keep; no record is opened |
| `Explosions::blast` | every monster; every explosive Prop | 174 us; 333 us | In a blast, not a tick. Wants the monsters and the Props' boxes by cell, which their own tables are to have |
| `Explosions::listen_for_impacts` | every explosive Prop | not measured apart | When a body is made or taken away: `PropPhysics` does not say which |
| `Host::count`, `find`; `nearest:<kind>` | every thing's kind or place | 18, 139; 8 us | When a game or a wire asks. They want the World's lists by kind |
| `PlaySession::first_met` (a game's ray) | every monster's place, every model's box | 21 us for the monsters | When a game asks. As the blast's |
| `dolly_zoom::cast` | every brush's record | 356 us | As a player steps into a dolly trigger. It counts still, solid brushes by their authored box; the grid files movers and models as well, and has no ray with that rule yet |
| `IoManager::cancel_pending` | the inputs waiting | 18 us | When a LogicRelay is told `CancelPending`. An index by sender would be written for every delayed input to serve it |

What a tick does go over because each row changes in it: doors opening, open
(their time runs) and closing, movers under way, timers that run, light fades,
burning barrels, motions that turn, the actors of a cutscene that plays.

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
