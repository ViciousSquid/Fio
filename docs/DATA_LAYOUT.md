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
  what the comparison with Python hashed. They are now typed rows laid out for the renderer;
  the bytes are made in the test harness.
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
| `fio_sim::brush_table` | where each brush is now | one `Row` a brush | debug tables, the digests of the tests (shadows resolve a row by the same rule) | **changed** |
| `fio_physics::SpatialGrid` | brush boxes and planes for collision, by cell | parallel columns, rows in filing order | every ray, sweep and body | keep; queries changed |
| `soma::Soma` (`Bodies`, supports, tiers) | moving bodies | parallel `f64` columns, awake and resting together | the physics step | keep |
| `Soma::stash` | parked bodies | the same columns, packed, in parking order | nothing until a body returns | keep; the repack is now one a batch |
| `fio_ai::roll::Roll` | every monster of the map, and what its record says of it, as numbers | a `Fact` a monster, in the map's order; current by the journal | the AI, shots, blasts | **new**; see "The monsters" |
| `fio_ai::crowd::Crowd` | where the living monsters stand | cells of 256 units, each a list of place, row and side | whoever asks who is near | **new** |
| `fio_ai::MonsterTable` | what the monsters were as the tick's pass began, and what the pass made of them | parallel columns, a row a monster, written when it changed | the AI, bodies that meet monsters | **changed**: it stands |
| `fio_sim::watch::Watch` | which stages have a row for a thing, and which things were written | a word a slot, a list a stage | the stages of the tick | new: "The stages between the player and the physics" |
| `fio_sim::movers::MoverTable`, `fio_logic::timing`, `fio_logic::manager`'s queue | movers and doors; timers; delayed inputs | rows, and the list of those awake or a heap of times | the tick | keep; what is idle is not gone over |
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

1. **Typed tables, with the bytes of a digest made in the harness.**
   `EntityTable` and `BrushTable` hold Rust types; `fio_diff::columns` turns them
   into the columns a digest is made of. The engine no longer carries a layout only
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
    went with the square of the triggers. The office map has 160. A row is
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
    listed for a shot, the portals, the screens, the Effects, the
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
19. **The editor's lists follow the journals object by object**, and many
    objects are removed or put back in one pass over the columns. See "The
    editor's loops", and PERFORMANCE.md, "The editor over a large map".
20. **A write brings only its own columns in step.** Writing one key of an
    object read several others for the columns made from them. The stores
    look at the key written, and the session's log hands on which keys it
    found changed (`World::commit_thing_keys`, `commit_brush_keys`).
21. **The monsters' table stands** (`fio_ai::roll`, `crowd`, `rest`). See
    "The monsters". Play is the same to the last bit (six faults said otherwise
    until `play_digest` was run: PARITY.md), but for what PARITY.md lists
    under "Monsters at rest".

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

## The monsters

`MonsterTable` was read afresh each AI step: every monster's record was asked
for its revision, and a dozen more loops went over all the rows. Now nothing
goes over all of them.

* **The roll** (`fio-ai/src/roll.rs`). One journal cursor. What it names is read
  again, if its revision moved; the AI's own writes (heading, `is_shooting`,
  `awake`, damage, ...) are noted as they are made (`Roll::write`) and are not
  read back. Whoever hangs on changes has a queue of the rows that changed.
  What is no number, the names it goes by and what it carries, is the row's `Kit`
  (`supplies.rs`), read when the `Fact` is.
* **A parked monster keeps its row.** A row is a monster's place in the map's
  order, so a cell crossed moves none. The price is memory, 557 bytes a row (and
  its words), parked or not, and a longer listing when a monster comes or goes:
  with 100 awake beside 0, 800, 3,000 or 10,000 parked, 20, 113, 424 or 1,526 us
  (an unlikely number; 800 is `monster_scale`'s). A step costs nothing for them:
  18 us with any of those numbers.
  **Who is in the table is asked of `MonsterAi::tabled`**, never of whether there
  is a row: Python's table has no parked ones, and what it says of who is missing
  (a chase forgets where one was stuck, who had turned on it is ticked on its own)
  goes for them.
* **PathNodes** (`nodes.rs`) are rows as well, each read again when its record's
  revision is another: an output fired in the midst of a tick may have written it.
* **The table** is written from one of those queues, at the moment it used to be
  read (`MonsterAi::gather`): Python's tick sees the monsters as they were when
  it began, so the columns are not simply what the World says now. The rows that
  are not where the table has them are a queue of their own (`Displaced`), which
  is why the crowd can answer for the table as well as for the World.
* **Who steps** (`pace.rs`). Lists by whose turn it is: the near, the active for
  each step in two, the distant for each in six. A step takes three of them.
  What a monster is owed is worked out from the count of steps.
* **Who rests** (`rest.rs`). A monster the next step would do nothing with is on
  no list: hidden, off, waiting for its trigger, asleep, dead where it fell. A
  write to it, or a move, puts it back. What else may concern one looks for it:
  a player or an enemy that moved asks who sleeps near, a new noise who sleeps in
  its reach, and ground that is gone, or a mover off its travel
  (`SpatialGrid::ground_stamp`), stirs the dead. (Bystanders, awake with nothing
  to do, rested for a while and do so no more: who dies or shouts in the midst of
  a step is heard of by those whose turn comes later in it, and one at rest heard
  a step late.)
* **Whom each is after, of several players** (`choose_quarries`): a dense column
  gone over each step, asleep or not, as whom one is after hangs on whom it was
  after. With 10, 100, 800 and 3,000 asleep the step takes 0.5, 1.0, 4.2 and 15 us;
  with one player there is no such loop.
* **Who is ticked on its own** (`MonsterAi::is_alone`), not in the batch, which
  only knows how to go for an enemy, shoot it and search:

  | Who | Why |
  |---|---|
  | nobody's enemy (`non_hostile`) | it has no target; its tick is a patrol, a walk or an investigation |
  | told whom to fight (`target_name`) | whom it is after is found by name each step |
  | counts its shots, has weapons, seeks pickups | errands, choosing a weapon, backing away when dry. With nothing of that at hand the batch could have it, but **it would fight worse**: on its own it aims at who is still alive at its turn, the batch aims for all at once and wastes shots on the dying. Of 800 in `monster_scale`'s `supplies`, 337 are left after 600 ticks as it is and 484 if the batch has them; of `arms`, 89 and 326. (Plain ones differ as much: `battle` leaves 398, or 179 with each on its own.) Left as it was: which it should be is a choice about the game |
  | goes by a navigation mesh | the way is its own |
  | just woken, `_kill`, turned on somebody gone | one step |
  | in a gravity volume; all of them under `notarget` | another up; Python's own path |

  There is no list of them kept: the batch goes over the awake ones of the step
  in any case, and the answer is in the fact it reads there.
* **Who is near** (`crowd.rs`): the nearest enemy, a shot's way, a shout, a death
  and its witnesses, projectiles, blasts, portals, and bodies that meet monsters.

The writers are one each: `MonsterAi::sync` the roll and the crowd,
`MonsterAi::gather` the table (and the AI's pass, `MonsterTable::put`). A debug
build compares 64 rows a step of all three with the records, and goes over the
resting ones to see that nothing would have woken them.
`fio-ai/src/standing_tests.rs` counts (10 monsters at rest, or 3,000: no record
read, no row gone over; those ticked on their own open none but to write to it)
and asks each question of random crowds beside a loop
over all of them.

### Against going over all of them

A step's lists are not dearer when monsters are few: the AI, ms a tick, before
(3c0d3f2) and now, the middle of three runs, one worker, same hashes:

| Monsters | battle | horde | asleep | office |
|---|---|---|---|---|
| 10 | 0.005, 0.003 | 0.002, 0.002 | 0.001, 0.000 | 0.012, 0.012 |
| 40 | 0.015, 0.013 | 0.006, 0.006 | 0.001, 0.000 | 0.026, 0.024 |
| 100 | 0.033, 0.023 | 0.012, 0.010 | 0.003, 0.000 | 0.048, 0.043 |

One question, "who is within 100 units of here" (a projectile's tick), is
another matter (`near_cost` in `standing_tests.rs`), us:

| Monsters | A loop over their places | Cells |
|---|---|---|
| 10 | 0.03 | 0.13 |
| 40 | 0.11 | 0.19 |
| 100 | 0.28 | 0.27 |
| 800 | 2.2 | 1.0 |
| 3,000 | 8.3 | 2.1 |

So the loop is the faster below some 100. The cells are kept for all: places
stand in the cells and nowhere else, so a loop would want a second column of
them kept, to save 0.1 us a projectile.

### Loops over monsters that remain

Measured in the cloud container, one thread, release without LTO.
`standing_cost` in `standing_tests.rs` and `monster_scale` print them.

| Loop | Goes over | Costs | Why it is still there |
|---|---|---|---|
| `step_rows`, `chase` | the awake monsters whose step it is | 0.13 ms a step for 800 standing about (0.16 us each) | each measures how far off whom it goes for is, and its clocks run: for one that walks or fights they change every step. One standing about with nobody near could rest as a sleeper does. In the way is `body_t`, its clock for looking at bodies, which runs while a body lies anywhere, shows in when it finds one, and is counted up step by step |
| `update_monster` and what it calls (`patrol`, `supplies`, `inventory`, `doors`, `portals`, `nav`) | those ticked on their own, above | 0.19 ms a step for 800 that seek pickups (0.24 us each), 0.59 before | each has something of its own to do. No record is opened. (Two thirds of what it was: a line of sight to a player however far off, cast now when there is a shot to be had) |
| `alerts_tick`, `apply_knockback`, `chase_stuck` | those showing "!" or alert, shoved, stuck | within "ai: alerts", 0.002 ms a tick in the battle | a clock or a speed of every row changes each step |
| `MonsterPhysics::pass` | the bodies that move and, when a monster walked, every solid body | 0.058 ms a tick in the office (1,588 bodies, 800 monsters), 0.105 before | the lists of bodies are Soma's (`moving_rows`, `solid_rows`), which has no cells of bodies to ask; the monsters are no longer gone over |
| `Pickups::monsters_take` | those that can use some pickup now, a list kept by what is written to them (`MonsterAi::needy`), 60 times a second | below | a pickup may have come to where it stands. What lies near is measured first; its record is opened within reach |
| `Targets::refresh`, for a player's shot and each frame in third person | every monster's row | below | one compare of a revision a monster, no record opened |
| `HowLight::at` (`fio-sim/src/how_light.rs`) | every Light, LightVolume and Effect, for each look of a monster fooled by the dark (five a second) and each ask for `light` | 50 such monsters and 40 lamps: 0.044 ms a step, 0.028 without (a Mac, release without LTO) | a compare of a revision a lamp, no record opened, and a ray only to those that reach. No answer is kept: it would then matter who asked first |
| `MonsterAi::enlist` | every monster (and thing, for their kinds) | 0.12 ms for 800 | when a monster comes or goes, a save is put back or the journal overflows. The map's order is the row, so the rows after it move. Only a record that changed is read |
| `nav_tick` | those that follow a way, in a step after one that ran out of work | below, with the alerts' tick | who has waited longest goes first |

By how many monsters, us (`monster_cost` in `fio-sim/src/loop_cost.rs`; before is
`afcf2ab`; the pickups' are a tick of `props`, all of the monsters taking health):

| | 10 | 100 | 800 | 3,000 |
|---|---|---|---|---|
| `Targets::refresh`, nothing changed (as it was) | 0.04 | 0.13 | 0.8 | 3.3 |
| `monsters_take`, all whole | 2.8 → 0.5 | 17 → 0.3 | 205 → 0.3 | 977 → 0.3 |
| `monsters_take`, all hurt | 7.8 → 1.5 | 76 → 11 | 776 → 94 | 3,650 → 473 |
| `push_monsters_from_exit` | 0.6 → 0.2 | 5.5 → 0.2 | 45 → 0.7 | 307 → 2.3 |
| `nav_tick` | 0.1 | 1.2 → 0.4 | 3.5 → 3.3 | 13 → 8.9 |
| the AI's step, all going by a mesh | 19 → 17 | 254 → 150 | 730 → 604 | 1,887 → 970 |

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
| `Item` (fills, segments, caster, bounds, label) | derived, kept | one record: windings solved, faces triangulated, textures looked up | the journal, `BrushStore::content`, seams |
| The 3D tables (`Pools::tris`, `faces`, `objects`) | derived, kept: a mirror of the GPU's buffers, and the only copy of the triangles | the same solve, once; the object's row from its colour, selection, filter, and runtime transform | corners and faces when the brush is derived; its row when it changes |
| `Pool::data` of the 2D views | a mirror of the GPU's buffer | the item, coloured for the selection, or nulled by a filter | rewritten with the item |
| `Span`, dirty ranges, retired spans | bookkeeping of the mirror | | |
| `GpuPool` | the buffer drawn | `Pool::data` | dirty ranges |
| `CasterPool` (CPU and GPU) | positions alone, for shadow maps | `Item::caster` | the caster's `Arc` |
| The collision grid's boxes and planes, and what each brush stops | derived, by the simulation | the same record | its own journal cursor |
| The lists of things of a kind (names, pick-ups, monsters, screens, wires) | derived, by the simulation | the things' records | `World::things_since` |

### Where data is copied or transformed

```
World record ──derive──▶ corners, faces ──place──▶ 3D tables ──dirty ranges──▶ GPU buffers
                │   selection, filter, transform ──▶ a row of 3D objects ───▶ GPU buffer
                ├──▶ Item.caster ──place──▶ CasterPool.data ───▶ GPU buffer
                ├──▶ Item.fill  ×3 views ──colour──▶ Pool ───▶ GPU buffer
                └──▶ Item.segs  ×3 views ──colour──▶ Pool ───▶ GPU buffer
```

The first arrow is the dear one (solving a brush). The rest are copies.

The 3D tables (`mesh_table.rs`) are read one through the other by the vertex
shader:

| Table | A row | Bytes |
|---|---|---|
| `tris` | a corner: its place as authored, its UV, its face | 24 |
| `faces` | a face: its normal, texture and axes, its object | 32 |
| `objects` | an object: its colour (tinted while selected), whether it is shown, where its transform is | 16 |
| `objects` | a runtime transform, for a brush Play has moved | 4 × 16 |

So selecting, filtering, hiding, showing and moving an object write its rows
and no corners. An object that is not shown keeps its corners, and the culling
chunks leave them out: a chunk draws from its first shown corner to its last,
and one with none is not drawn.

### What it weighs

`Office_1970s`, 9,406 brushes and 10,165 things (`scene_cost what_holds_what`):

| Held on the CPU | Elements | MB |
|---|---|---|
| 3D tables: triangle corners | 326,880 | 7.48 |
| 3D tables: faces | 54,481 | 1.66 |
| 3D tables: objects | 9,081 | 0.14 |
| 2D pools, three views: fills | 169,308 | 3.88 |
| 2D pools, three views: segments | 112,872 | 3.87 |
| Brush items themselves | 9,406 | 5.45 |
| Brush items: fills, segments | 338,616 | 9.05 |
| Brush items: casters | 577,664 | 7.30 |
| Thing items themselves | 10,165 | 5.89 |

About 45 MB in all; the tables' and pools' 17 MB are on the graphics card as
well. (With a 64-byte corner that held everything, and the items' own copy of
the triangles, it was 74 MB and 28 MB.)

### Is anything redundant?

* **Two sets of boxes and planes**, the Scene's and the collision grid's.
  Leave them: they differ (textures and seams against clip brushes and travel
  boxes), they are on different threads, and sharing would tie a frame to a
  tick.
* **The caster's positions** repeat the triangles' at 12 bytes instead of 24.
  Shadow maps read nothing else and the sky light reads them too. Leave them.
* **The colours of a brush's sides** (`Item::skin`, `radiosity.rs`) are there only while the
  console's `radiosity` is on: worked out from its triangles when the brush is, or for every brush
  once when it is switched on (8,947 brushes: 10 ms). The volume's thread is handed them with the
  textures' mean colours (`Textures::means`, worked out at the decode) only when a volume is made.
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
  retired, and then all ten pools were laid out and uploaded again. What is
  free in a pool is now joined where it touches and filled in a row
  (`holes.rs`), and a cell's brushes are put in together, so they lie side by
  side and are one range when they go.
* **A brush that went to the disk had its corners blanked** (fixed). Its row
  says that it is not shown, which is enough: its corners stay, free to be
  written over, and its faces and its row are given to nobody until the last
  of them is. One that comes back to find them as they were is shown by its
  row alone.
* **A brush standing where it stood was placed again** whenever anything else
  in the scene changed, its caster made anew and its shadows redrawn (fixed:
  `Item::posed_at`). The shadow maps told casters apart by *address*, so a new
  caster made where an old one had been could have passed for it (fixed: they
  hold the `Arc`).
* **Ranges that nearly touch were written one by one** (fixed). Ranges less
  than 1 KB apart are one write, and a frame's small writes go through one
  mapped chunk and one encoder (`uploads.rs`), not a staging buffer each.
* **Whoever followed the Scene looked at every item to see what had changed**
  (fixed). The brushes that moved, the casters that changed and the records
  that went to the disk are lists (`fio_world::change_log`), read from where the
  reader left off.

The 3D tables are compacted apart from the 2D views' pools.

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

(Those are of the work on streaming, before the 3D tables. What the tables
changed is below.)

So as the app plays, most of the gain is the deriving on every core, and less
of it the keeping: what goes to the disk loses its item (see "Left", 7).

A filter put on and off ten times held 6,699,660 elements in the pools
before, and 609,060, which is what it began with, after.

The 3D tables, against the build before them: the same 1,200 frames in the
container. The counts are exact, and a write is one range of one pool. (Times
there are too rough to give: the cores were shared.)

| | In memory, before | After | On the disk, before | After |
|---|---|---|---|---|
| Writes a frame, mean | 5.5 | 2.6 | 5.5 | 2.3 |
| Writes in one frame, most | 1,265 | 464 | 1,265 | 388 |
| The same with near ranges joined, as they are written: mean / most | | 0.5 / 99 | | 0.8 / 141 |
| Written a frame, mean | 61 KB | 17 KB | 61 KB | 37 KB |
| Written in one frame, most | 13.4 MB | 3.2 MB | 13.4 MB | 6.5 MB |
| Corners in the player's view, mean | 34,882 | 28,424 | 34,882 | 27,564 |

The frames that write the most are those where the pools are laid out again.
All brushes filtered out and in again wrote 28.4 MB, and write 8.1 MB, nearly
all of it the 2D views'.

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
| every model instance against the view distance (and since 24 December the view's four sides), up to three times | every drawn view | once a view, kept while neither moved |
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
| a digest's bytes (`fio_diff::columns`), the debug tables | every row | the map's | **yes** | nothing |
| interning recipes, `light_offsets` | rows as they are read | the map's among those read in one frame: it numbers the recipes, and the runs are in that order | no | recipe numbers |

Saves, the write log and the play digests do not read the table: they go by the
World's own rows, which stay in the map's order with no gaps.

So: nearly all need the map's order, only the digests and the debug tables need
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
* The digests and the debug tables read a table that is always read whole, and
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
  nothing when a thing passes. In a tick they look at those whose mover moved
  (`Parenting::lights_due`, `decals_due`), and groups likewise (`Groups::due`).

### What is left of it

`no_reaching_back.rs` (`PASSING_STAYS`) holds the first two to a limit; they
were timed by `rows_read_again` (`loop_cost.rs`), among 8,192 things.

| Goes over | Cost, us | The other way | Most on a shipped map | Holds |
|---|---|---|---|---|
| every portal's row, read again | 0.3 to 0.4 of 2, 1.4 to 4.1 of 16, 5.8 to 8.5 of 64, 24 to 46 of 256 | only finding its row again: 0.05, 0.06 to 0.16, 0.16 to 0.24, 0.35 to 0.78. Not taken: what the tick knows of the bodies by a portal starts afresh with the links, and play would not be the same | 2 (in `maps/`) | to some 64 |
| every Effect's row: place and lifetime | 0.1 of 2, 0.2 to 0.7 of 16, 0.6 to 0.8 of 64, 1.3 to 2.8 of 256 | as for the portals. Not taken: Python's reconcile takes them from the record then, and an Effect moved untold is put right by it | 5 | to some 64 |
| the monsters that take pick-ups, those that drop things, the AI's list | 8 to 40 with 400 monsters | kept by what is written to a monster; read again when a monster comes or goes, not for another thing | none | "The monsters" |
| the World's rows after one that goes, a block a column | 28 to 40 for the first of 10,000; about 1 for one Play made | steady rows in the World as well: every saved map, write log and digest goes by its order, and each reader would have to skip gaps | | to some 10,000 things: only a person or a console takes one from the front |
| the run a model joins or leaves | 4.4 with 1,024 in it | gaps in the run: drawn as instances | | as above, "The loops that are left" |
| every row, when the gaps are squeezed out | 540 with 800 things, 3,500 to 7,100 with 8,192 | squeezed out a few at a time: each reader renumbers what it keeps each time | | while a map's Play loses fewer than some thousand things a minute |

## The textures' memory

`fio-app/src/texture_budget.rs` (what they may take, and which gives way),
`textures.rs` and `hd_material.rs` (the pictures), `tex_arrays.rs` (the arrays
on the graphics card).

**One budget for the machine**, worked out once at start and shared: the map's
textures first, full lighting's material maps from what those leave. Simple lighting
has no material maps, so there the map has all of it. In full lighting the map
leaves them a quarter: with nothing left every surface would be flat. The
decals' array keeps its own limit of 64 MB, as before, and the frame's targets
and shadow maps are not counted.

| Memory | Textures may take | of which the map (simple; full lighting) |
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

At Low quality it is 256 MB on every machine, the least there is, and a texture may shrink to 64 pixels (`Budget::auto_at`). The
table is what the other levels have.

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
the last word, and `texture_smallest`; both on Settings > Advanced,
with what the open map uses. A change is in force with OK, but detail that was given up comes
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

## The stages between the player and the physics

Movers and doors, timers and delayed inputs, what is carried, lights, sounds,
Effects and explosives, cutscenes, the camera (2026-12-24). Each has a table of
what is awake, written when something changes; `fio-sim/tests/idle.rs` counts
what a second of Play looks at, with one and with 120 of everything idle, and
wants the same number; `no_reaching_back.rs` counts the whole tick on larger
maps, and these stages are off its list of those that grow (`fio_prof::tally`).

**How a stage hears of a change.** `fio_sim::watch::Watch` reads the thing
journal once for all of them. It has a word for each thing's slot, saying which
stages have a row for it, and leaves each stage the things of its own that
were written, moved, came or went. It is the only reader; a stage whose list is
empty is done. Who goes with a mover asks the mover table what has moved
(`MoverRuntime::moved_since`). Debug builds compare the timers', the door
sounds', the picture lights' and the on-screen GUIs' tables with the records,
and each look for a screen with all the carriers.

| Stage | Went over, each tick | Goes over now |
|---|---|---|
| Delayed inputs (`IoManager::update`) | every one waiting, copied | those due (`fio_logic::due`) |
| Logic timers | every timer's record, by name | those that run |
| Door sounds | every door | those whose state was written |
| GUI screens within reach of the aim (`GuiRuntime::near`) | every carrier, a player | those filed in the player's cell, filed again when written or moved (`file_moved`) |
| The use key's doors, level changers | every one, a player | those in the player's cell (`fio_sim::reach`) |
| Doors and movers | those open or started | the same, less those a tick leaves as they were |
| Path followers, the path camera | a PathNode by name, its record | the node as kept, until a PathNode is written |
| Groups; parented lights and decals | every leader, light and decal | those whose mover moved, or that were moved |
| Carried and turning models' collision | every one, twice, with a search for its Rotate | those that moved or turned |
| Rotate | every motion | those a step still changes |
| Lights on paths | every one | those under way |
| Lights by a picture | every one | those whose next frame is due |
| The sky's lights | every one, four times a second | none while the clock stands |
| Husks and debris | every one | none before the first is due |
| GUIs on the screen | each one's layout, by name | its facts, read when its carrier is written |
| A cutscene's tracks and fights | every key and fight | the two keys about the moment; the fights on |
| Looping sounds (a frame) | every one | those heard in the listeners' cells, when one moves |

Measured on made maps with idle objects of one kind (`fio-diff`'s `idle_stages`,
release, a cloud container of 4 cores, the median of three runs of 400 ticks,
with and without these changes in turn; microseconds a tick, an empty map 1.6
to 2.7). 75 is what the largest map has of any of them (the office's doors; of
the rest at most 12 Rotates, 7 timers, 6 lights on movers, 4 by a picture):

| | 75, before | 75, after | 2,000, before | 2,000, after |
|---|---|---|---|---|
| delayed inputs waiting | 22.8 | 1.6 | 1,101 | 3.0 |
| lights lit by a still picture | 25.1 | 1.6 | 1,144 | 1.6 |
| models that could turn | 5.0 | 1.9 | 2,791 | 4.1 |
| shut doors | 8.6 | 5.3 | 1,047 | 2,199 |
| movers at rest, lights on them | 8.3 | 5.0 | 2,436 | 1,226 |
| movers at rest, brushes on them | 13.4 | 12.3 | 9,366 | 3,951 |
| timers that are off | 1.9 | 1.6 | 26.7 | 3.1 |
| lights on paths, stopped | 1.5 | 1.6 | 6.0 | 1.6 |

GUI screens, timed later on their own (what they add to an empty map's tick,
the middle of five runs, before and after): 0.2 and 0.1 with 8, 0.7 and 0.4
with the office's 48, 29 and 0.1 with 2,000.

With 8 of each the two are alike to within the noise (1.5 to 4). So the plain
loops over timers and path lights were as quick as the lists up to about 75,
more than any map has; the timers' went for the records it opened, and the
paths' could be put back at no loss. An empty map's tick is 0.2 us longer
with the lists than without (1.7 against 1.5). At 2,000 the times of doors and movers vary
by up to twice from run to run: they are nearly all `Player::canonical`, below,
which callgrind counts at the same instructions with and without.

**Loops that remain.** The costs are over 4,000 of what each goes over, unless
it says otherwise (`idle.rs`, `what_is_left_costs`; the same container, the
middle of three runs).

| Loop | Goes over | Cost | Why it is still there |
|---|---|---|---|
| `Player::canonical` (`fio-physics/player.rs`) | every mover and door, each against all before it, a player a tick | 1,000 us and up for 2,000 shut doors, 4 us for the office's 75 | It makes the player's list of what moves. The physics' to mend, as are `gravity_frame.rs`'s and the grid's walk over all movers when one moves |
| `OnScreen::read` | the revision of each on-screen GUI's carrier, a tick and a frame a player | 1.1 us a tick for 64 | Which carriers were written is `gui_runtime.rs`'s to keep; no record is opened |
| `Explosions::blast` | every monster; every explosive Prop | 91 us; 346 us | In a blast, not a tick. Wants the monsters and the Props' boxes by cell, which their own tables are to have |
| `Explosions::listen_for_impacts` | every explosive Prop | not measured apart | When a body is made or taken away: `PropPhysics` does not say which |
| `Host::count`, `find`; `nearest:<kind>` | every thing's kind or place | 21, 28; 19 us | When a game or a wire asks. They want the World's lists by kind |
| `PlaySession::first_met` (a game's ray) | every monster's place, every model's box | 34 us for the monsters | When a game asks. As the blast's |
| `dolly_zoom::cast` | every brush's record | 343 us | As a player steps into a dolly trigger. It counts still, solid brushes by their authored box; the grid files movers and models as well, and has no ray with that rule yet |
| `IoManager::cancel_pending` | the inputs waiting | 21 us | When a LogicRelay is told `CancelPending`. An index by sender would be written for every delayed input to serve it |

What a tick does go over because each row changes in it: doors opening, open
(their time runs) and closing, movers under way, timers that run, light fades,
burning barrels, motions that turn, the actors of a cutscene that plays.

## The editor's loops

The rule is ARCHITECTURE.md's "No reaching back". Which loops there are was not
read out of the code but counted: each interaction was run under callgrind on
`Office_1970s` (9,406 brushes, 10,165 things) and on a quarter of it, and what
grew was looked into (`editor_counted` in `editor_cost_tests.rs`). A frame at
rest is 3.3 million instructions; 1.21 million of them grew with the map, and
0.025 million do now, with what is on the screen.

What the editor looks things up in, each with one writer and a test against a
look at every record over random edits:

| Table | Written by | Says |
|---|---|---|
| `named`, `grouped`, `of_kind` of the stores (`fio_world::filed`) | the stores' own writes, once somebody has asked | who has a name, a group; which things are of a kind |
| `flags`: `HIDDEN_ITSELF`, `LOCKED`, `PIECE`, `MOVER` | the stores' own writes | what a pick or a list leaves out or takes |
| `BoundsIndex` (`bounds`, cells, `reach`) | its `refresh`, by the journals | where a brush is; how far from its place an entity can be hit |
| `hierarchy::Objects`, the `Outline`'s node of each slot | `Outline::refresh` | the tree |
| `props::Targets`, `console_text::LinkedNames`, `view_links::Links` | their own `sync`, by the journals | what is wired to what |
| `ModelBalls` | `follow_models` | the ball round each drawn model |

### Those that stay

"Instructions" are of one frame or one call, on the office map, with nothing
else changed. A loop over a dense column was timed against keeping a list
(`editor_cost_loops`, slowest of the sittings), us:

| Objects | Near a point: every place | By cells, and a move | Of a kind: every flag | A list, and a write |
|---|---|---|---|---|
| 1,000 | 2.2 | 0.30, 0.08 | 0.60 | 0.20, 0.05 |
| 10,000 | 22 | 0.64, 0.14 | 5.4 | 1.3, 0.13 |
| 100,000 | 226 | 2.8, 0.23 | 42 | 7.6, 0.16 |

`of_kind` keeps the list: an edit asks it some 90 times on the office map, the
GUI screens' conditions most of them, and the loop over `kinds` made that
9.4 of an edit's 15.5 million instructions. A kind that is more than
one in 16 of the things is found by the loop all the same: every monster, each
tick, for the AI.

The list is the quicker to ask and is paid for at every write or move, in Play
too. The loops below are asked once a click. At 10,000 objects the list pays
only where fewer than about 150 moves (30 writes) come between two clicks. The
largest map that ships has 10,165 things and 9,406
brushes.

**Kept because the loop is the better way (dense columns, once a click):**

| Where | Goes over | Rows | When |
|---|---|---|---|
| `pick.rs` `candidates_2d_indexed` | places and `reach` of the things | 10,165 | a 2D click |
| `pick.rs` `objects_in_rect_indexed` | places of the things | 10,165 | a marquee let go |
| `pick.rs` `ray_hits` | types and places of the things | 10,165 | a 3D click |
| `handles.rs` `snap_target` | places | 19,571 | each move while a wire is drawn (Ctrl+K) |
| `convert.rs` `brush_at_2d_of` | places and sizes of the brushes | 9,406 | a right click in a 2D view |
| `collision_edit.rs` `pieces`; `forms.rs` `Lists::of`; `paths.rs` `walkers` | `flags` of the brushes, for the paths `kinds` too | 9,406 | a page made; the paths read again |

`snap_target` is asked at each move, not each click, at about 45 us a move
(worked out from the table, not timed): it is the first of these to go by cells.

**Go over what is on show, or wired, not over the map:**

| Where | Goes over | Rows | Instructions |
|---|---|---|---|
| `marks_ui.rs` `labels` | entities' words, each view, each frame | 20 | 92,000 |
| `view_overlay_ui.rs` `link_words` | links drawn, each view, each frame | 1,971 | 22,000 |
| `view_aids.rs` `Aids::sync` | links' and marks' 3D lines, when a brush is selected or dragged | 1,971 | 650,000 to 710,000 |
| `view_marks.rs` `move_links` | links drawn, when an end of one moved | 1,971 | in 1,070,000 for the marks |
| `gui_runtime.rs` `GuiViews::refresh` | GUI screens, when a carrier of one was written | 44 | 2,080,000 |
| `decal_tool_ui.rs` `model_surface` | balls round the drawn models | 1,588 | (0.03 ms the whole surface) |

They have not been timed against a list of what changed. `Aids::sync` makes the
one buffer the 3D view draws its lines from; the selection's own would have to
be a buffer beside it, in `marks_gfx.rs`. Words are placed anew each frame
because egui is told all it draws each frame; the brushes' 302 type labels,
which were most of it, are now kept until a brush or the view moves.

**Not mended yet, and they break the rule:**

| Where | Goes over | Instructions | What would remove it |
|---|---|---|---|
| `hierarchy_tree.rs` `build` | every object, from the kept entries, when one comes or goes, at a letter of a search, or a rename in A to Z order | 33,500,000 | Put the one row in or out. A brush with no name is called by its row ("Brush 12"), so the number must be put in as the row is drawn, and the rows' ends counted by folder |
| `entity_table.rs` `begin_frame` | every thing, when one comes or goes | 10,300,000 | A table by slot, not by row (`fio-sim`) |
| `streaming/editor.rs` `frame` | every thing's type, when one comes or goes | 9,500,000 | `ThingStore::kinds` in `switch_row`, which reads the type's text (`fio-sim`'s streaming, being changed by others) |
| `gui_screens.rs` `pose` | every thing's place, when one comes or goes | 2,500,000 | Goes with the entity table's rows |
| `collision_ui.rs` `sync_collision_overlay` | every thing's revision each frame, every model's lines at an edit, while `showcollision` is on | (0.45 ms; 4 to 6 ms) | The journals, and a span of the buffer for each |
| `view_links.rs` `wires_of`, `link.rs` `wires_of` | every record, once an object is picked | (9 ms) | `Links` and `Targets` know it; the words need the records of those alone |
| `io_ui.rs` `all_entity_names`, `target_menu` | every record, when the connection dialog opens | not measured | The names from `filed`, once it lists them |
| `logic_graph.rs` | every record, at an edit while its window is open | not measured | As the hierarchy |

One thing deleted or put back is therefore a frame of 14 to 15 ms on this map.

What a command says of the whole map goes over the whole map: Select All, Unhide
All, Isolate, Select Inside, the reports, saving. So does the first look after a
map is opened, or after a journal ran over.

## Loops that remain in a tick

Found by running, not by reading: `tests/bench/loops_that_grow.sh` plays 60 ticks at
rest under callgrind, on a Big World map (800 monsters, 5,000 props, 20 of
each thing that moves, tells or can be used) and on `Office_1970s`, each as it
is and with twice as much in it, and names every line that costs more on the
larger. What a loop costs is that growth: about what the smaller map's share
of it is, in instructions a tick. With `FIO_COMES=1` a light comes or goes
before every tick. It then plays 60 ticks each of shots, doors, crossed cells,
a fight and blasts beside the player, and names what grows beyond that. Lines
in the first two tables are commit 3c0d3f27's. (The monsters' were `Pace::choose`,
37,300, and the lists of who drops and takes things, 4,100 and about 140,000 when
a thing came or went; they are gone: "The monsters".)

A tick at rest, in instructions, and on the doubled map: Big World 255,900 and
490,900, the office 153,900 and 170,000. (Before the player's own loop was
mended the office's were 578,700 and 1,509,700.)

`fio-sim/tests/no_reaching_back.rs` holds the stages to it: one that looks at
more on the larger map has to be in its list `STAYS`, within a limit, and a
mended one has to leave it. The test sees records, `FastMap` keys and handles
by itself, but a loop over a plain column only where `tally::rows` counts it:
the script is what finds a new one of those.

### At rest

| Loop | Goes over | How often | Big World | Office | Stays, or who mends it |
|---|---|---|---|---|---|
| `Portals::release_player_from_closed_holes`, `open_holes`, `open_pairs`, `refresh`, `transit_player` portals.rs:1226, 1095, 482, 925, 1738 | every portal, a dense row | a tick, a player | 39,000 | 0 | stays: 0.32 us for 8 pairs, 1.1 for 40. No shipped map has more than one pair |
| `Triggers::sample_use_prompt` triggers.rs:714 | the triggers that wait for the use key, a row each | a tick, a player | 0 | 1,230 | for now: 0.11 us for 50, and the office has 40, the most of any shipped map. By cell it is 0.010, faster from 10 on (0.023 against 0.009), but for those that go with a mover. To be filed with the GUI carriers |
| `Table::advance`, `poll_due` trigger_table.rs, triggers.rs:854 | every trigger's time to its next poll, a dense row, which every poll changes | ten a second | 230 | 730 | stays: 0.49 us a poll for 125 against 1.4 for a queue, and the loop wins at every number up to 10,000 |
| `Soma::rows_in_box` | the kept boxes | a player's move | under 1,000 | 2,340 | stays, up to some 1,000 bodies: "Loops over every body that remain" above |
| `GravityVolumes::update` gravity_volumes.rs | every volume's blend, a dense row | a tick | 150 | 0 | stays: 0.019 us for 40, 0.007 for 2. No shipped map has more than one |

### When a thing comes or goes, besides

| Loop | Goes over | Big World | Office | Stays, or who mends it |
|---|---|---|---|---|
| `monster_handles` host.rs | every thing's kind, when what came or went is a monster | not run again | not run again | stays: "Loops over monsters that remain" |
| `Portals::keep_links` | every portal, read again | 4,200 | 0 | stays: a row a portal, when things come or go |

`Portals::rebuild_links` went over every thing for the portals, again for each
group that opens by itself, and over every name for the ones they lead to,
whatever had come or gone: 423,000 of a tick on the Big World map. The links
are kept now while nothing that came, went or was written to is a portal, or
has or had a name one leads to (`ThingStore::renamed` tells of a new name).

### While something happens, besides

What grows beyond a tick at rest, spread over the 60 ticks of each action (10
shots; a door opened and shut and a lift sent off; 10 crossings; one monster
awake; 6 barrels blown up).

| When | Loop | Goes over | Big World | Office | Why it stays |
|---|---|---|---|---|---|
| a shot | `Targets::refresh`, `living` targets.rs:107, 124 | every monster, a dense row | 4,600 | 900 | stays: 0.8 us for 800 ("Loops over monsters that remain") |
| a shot | `Explosions::trace`, `model_box` explosions/runtime.rs | every explosive Prop still standing, its record opened | 2,500 | 0 | stays: some 15,000 instructions a shot on that map, none between shots. One shipped map has any, and it has one |
| a cell crossed | `Tiers::update`, `Cells::update`, `cells_within` streaming.rs | the cells within the radii | 1,500 | 600 | stays: it is the crossing's own work, and grows with what is near |
| a cell crossed | `Soma::retain_rows`, from `stow` and `unstow` | every body in the arrays | under 200 | 1,200 of 136,500 | stays: one repack a crossing, 0.12 to 0.15 ms of a tick that has one ("The stash of parked bodies") |
| a monster awake | `PortalSight::aim` portal_sight.rs:59 | every open pair, a dense row | 1,500 | 0 | stays: no shipped map has more than one pair |
| a blast | `PropPhysics::refresh_flags`, `Journal::drain` | what was written since the last step, once | 32,600 | under 200 | stays: a list of what changed, read when something first moves |
| a blast | `Soma::portal_candidates` query.rs:411 | the kept boxes, for each portal | 9,600 | 0 | stays with the portals |

`Player::canonical` went over every mover and door for each of them, and
`update_in` looked each up by handle, twice a move. The list is kept now
(`fio_physics::Moving`) and a move takes the movers near it from the grid's
cells. The stage "player", us a tick, the middle of 15 times 240 ticks
(`tick_at_rest.rs`, `a_player_among_movers`), before and after:

| Movers | 8 | 100 | 1,000 | 5,000 | Office |
|---|---|---|---|---|---|
| before | 1.1 | 7.3 | 374 | 8,398 | 45 |
| after | 0.9 | 0.9 | 0.9 | 0.9 | 10 |

Every mover is still gathered, once or twice a tick, for a player in a gravity
frame, one that holds the jump key in water, one that goes over 60 units in a
tick, and where there are fewer than three. For the first two that is as it
was, and has to be: a turned mover anywhere in the level decides whether the
capsule's pass runs, and that picks between two floors of the same height. A mover off the travel it is filed
for (one on a path) is still met wherever it is (`SpatialGrid::off_range`), by
every query of the grid.

`GuiRuntime::through_portal` copied every open pair of portals, each tick:
38,000 instructions for the Big World map's 20.

### Not in these tables

* A brush hidden or shown, a save, a level change: not played by the script.
  `fio-sim/src/loop_cost.rs` times the shots, the grid and the lists.
* `BrushTable::sync` goes over every brush; no tick and no frame calls it, only
  the debug tables and the digests of the tests.
* `EntityTable`, with the renderer's own loops, is in "The renderer's rows".
* Terrain, saves and links have no loop that grows in a tick at rest.

The times are the best of 200 (`cargo test --release -p fio-sim --lib
loops_that_stay -- --ignored --nocapture`), cloud container.

## Loops that remain in a frame

A frame as it is made in Play and in the editor, its 3D view and its three 2D
views, on `Office_1970s` with a few things it lacks (a fire, a pair of portals,
a mirror) and on the same map with a second office 40,000 units off.
`fio-app/src/frame_count_tests.rs` counts every stage of it, in Classic and
Advanced: while nothing moves, while the camera does, and while one light, prop,
monster or brush does. A stage that looks at more on the larger map must be in
its list `UNMENDED`, within a limit, and one that is mended has to leave it.

The count sees records, `FastMap` keys and handles by itself, and a loop over a
plain column only where `tally::rows` says it. Those that say nothing were
looked for by time: the frames were timed on both maps, and one that took longer
on the larger was stopped at intervals to see where it was. That found the first
row below. `tests/bench/loops_in_a_frame.sh` is meant to do it line by line, as
`loops_that_grow.sh` does the tick; in this container callgrind ran out of room
before the map had loaded, so it has yet to give a result.

**Grow with the map:**

| Loop | Goes over | When | Rows (two offices) | Cost | Why it is still there |
|---|---|---|---|---|---|
| `Marks2D::sync` marks_gfx.rs | every prop drawn as its model's wireframe in the 2D views, placed and sorted again | a prop moves, in the editor; in Play those not parked | 9,077 (18,153); 4,383 in Play | some 700 us a frame, 1,500 on two (that a prop moves, less that a monster does) | **the dearest left.** Wants the one instance written where it stands, as the models' runs do. Its two allocations a row are gone |
| `Sprites::draw` sprites.rs | every sprite, placed and sorted again | the camera moves, in the editor | 695 (1,389) | 48 us at 700, 437 at 7,168 ("The renderer's rows") | each is at another distance; in the editor also those past the view distance, which it does not know |
| `Sprites::light_pickups` | the cells about each light that changed | a fire flickers: every frame | 81 cells (162) | not timed apart | a fire far off in the editor looks too |
| `EffectTable`, four loops | every Effect's row, those parked too | every frame there are any | 4 to 7 (8 to 14) | 0.08 us at 5, 0.71 at 100 | the loop holds: no shipped map has more than 5 |
| `portal_views::rows_of` | every portal of the simulation, a dense row | a frame of Play | 2 (4) | not timed | no shipped map has more than a pair. Its record is read only when written |
| `move_links` view_marks.rs, `Aids::sync` view_aids.rs | the links of what moved; the lines of the 3D view | an end of a link moves | 5 (7); 221 (242) | "The editor's loops" | there |

**Do not grow, but look at what has not changed:**

| Loop | Goes over | Rows, records, lookups | Why |
|---|---|---|---|
| `GuiScreens::sync` gui_screens.rs | the faces of every screen not parked, a few times; the values of those near | 1,380, 2,372, 119 a frame of Play | A value may come from a mover, a timer or the player, and nothing says that it moved. It is most of what a still frame of Play costs. Wants a list of what each screen reads, and its writers to tell |
| `near_runs` passes/models.rs | every model instance against the view distance and the view's four sides | 9,458 when the camera moves or turns, in the editor | the loop is the quicker way at every size tried ("The renderer's rows") |
| `Gfx::sync_env` gfx.rs | the box of every brush slot, for Advanced's openness | when the camera moves | not timed; it wants the casters by cell |
| Big World's figures bigworld_ui.rs | the active cells, on a map that shows them (the office does) | 578 lookups | a tool's own picture |

**Mended last**, looked at in one frame, before and after:

| | Before | Now |
|---|---|---|
| GUI screens, records opened, a frame of Play (two offices) | 9,870 (12,966) | 2,372 (2,372) |
| the editor's streaming, lookups, when a thing moves | 10,178 (20,348) | 9 (9) |
| portals, records, a frame of Play | 14 (28) | none |

**Timed**: the median of 400 frames in microseconds, two runs, a release build
without link-time optimisation, in the same container. The renderer is told of
what changed; the recording and drawing of the views are left out. Before is
agent/batch10 (44ae9a2b), and now is that with these mends, before agent/batch11
came to it; the counts have been taken again since, the times have not.

| Frame | Before | Now | Two offices, before | Now |
|---|---|---|---|---|
| editor, nothing moves | 51, 90 | 51, 51 | 59, 57 | 55, 90 |
| editor, the camera | 631, 679 | 449, 425 | 734, 705 | 500, 531 |
| editor, a light | 495, 526 | 504, 467 | 566, 570 | 578, 552 |
| editor, a prop | 1,229, 1,171 | 871, 857 | 2,504, 2,455 | 1,786, 1,633 |
| editor, a monster | 212, 204 | 159, 157 | 263, 243 | 154, 86 |
| editor, a brush | 553, 583 | 633, 584 | 723, 677 | 696, 693 |
| Play, nothing moves | 732, 715 | 381, 402 | 966, 973 | 413, 405 |
| Play, the camera | 824, 842 | 535, 544 | 1,030, 1,033 | 666, 629 |
| Play, a light | 764, 1,016 | 607, 602 | 1,174, 1,140 | 738, 697 |
| Play, a prop | 1,167, 1,253 | 590, 591 | 1,497, 1,488 | 652, 636 |
| Play, a monster | 694, 694 | 235, 253 | 1,051, 1,027 | 285, 279 |
| Play, a brush | 1,135, 1,118 | 735, 713 | 1,663, 1,614 | 909, 960 |

A brush or a light that moves in Play still takes longer on the larger map by
more than the count says: what does is not found yet.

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
| the moving brushes, for a monster that steps near one | brushes that moved this tick | about 1 us a tick (0.2 to 2 over three runs), with 100 monsters stepping among 50 lifts (`smooth_motion many_at_once`) | a compare of two numbers each, and only inside the box round them all; a grid would be made anew each tick. A body is looked for in no list of brushes: the step says what went with which (`PropPhysics::rides`) |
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

1. **The entity table by a list of changes.** `EntityTable`, and the model
   casters of the shadow maps after it, go over every thing when any has
   changed (about 0.1 ms a frame on the office map).
2. **Movers' shadow casters by their transform.** A door that moves still has
   its caster's positions (12 bytes a corner) written again; the shadow pass
   could read the 3D tables' transform.
3. **Streaming's flags as columns.** Done (number 6 above).
4. **The AI's shadow copies.** Done (number 9 above).
5. **One parse of a model for drawing, bounds and collision.** Done
   (`fio_sim::model_file`; THREADING.md, "One parse of a model").
6. **The slot stash** above, if a map ever parks some ten thousand bodies.
7. **Items of brushes on the disk.** They are dropped with the record, so on a
   Big World map as the app plays it a brush that comes back is still solved
   again. Keeping them would save most of what is left of the Scene's sync,
   for about the memory the disk was meant to save. Weigh the two first.
8. **Awake monsters with nobody near**, at rest like the sleeping ones (first
   row of "Loops over monsters that remain").

## Looked at and turned down

* **One central table, or an ECS.** No loop was found that reads components
  from several stores at once and is slow for it. It would put the lossless
  record, the session's log and the renderer's rows under one lifetime.
* **Bodies as one struct each.** See above.
* **Dropping the 2D pools in Play.** They cost memory (about 17 MB with their
  items) but nothing a frame, and the editor's 2D views stay live in Play.
* **Cell switching always in bulk.** Slower on one core by about a fifth; kept
  for several cores only.
