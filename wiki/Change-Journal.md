> This page describes Fio 3.6 (Python). For 4.0 (Rust), read **In Fio 4.0** first.

## In Fio 4.0

The rule is the same, but nobody can forget to follow it: every change goes through the `World`, which records it. Whoever copies the world (the renderer, physics) holds a cursor and reads what changed since it last looked. Rows that did not change cost nothing. A reader that falls too far behind is told to read everything again.

Code: `journal.rs` and `store.rs` in `fio-rs/crates/fio-world/src`.

---

# Change Journal

The change journal (`engine/change_journal.py`) is how the tables that copy the scene find out that something in it changed while the world runs. The render projections ([RenderTable](https://github.com/ViciousSquid/Fio/wiki/RenderTable), [EntityTable](https://github.com/ViciousSquid/Fio/wiki/EntityTable)), the decal table, the mover table and the Soma physics engine ([Physics](https://github.com/ViciousSquid/Fio/wiki/Physics)) each keep entity or brush state in rows of their own. None of them looks at every object every frame to see whether it changed: whoever changes a value says so to the journal, and each table takes the list of what changed once per frame or tick.

## The rule

**A table hears of a change through this journal and nowhere else.** It never re-reads an object to find out whether something changed. So whoever changes a value that a table is resolved from must record it here. A value written without telling the journal is not seen by any table: the entity goes on being drawn, or simulated, as it was.

For `hidden` and `disabled` there is exactly one way to write:

| Function | Writes | Use it for |
|---|---|---|
| `engine.spatial.set_live_flag(obj, flag, value)` | the flag as it is in effect now | ordinary runtime changes |
| `engine.spatial.clear_live_flag(obj, flag)` | removes the flag (it reads as its default again) | the journalled `properties.pop(flag)` |
| `engine.spatial.set_authored_flag(obj, flag, value)` | the authored value, even while a streaming layer has the object parked | what the map means: an I/O Hide, a restored save |
| `plugins.api.set_flag` / `clear_flag` | the same, for plugins | plugin code |

Each records `STATE | VISIBILITY`. `tests/regression/test_flags_are_journalled.py` fails on any code in the engine, the editor or a shipped plugin that writes `properties['hidden']` or `properties['disabled']` directly (the writers themselves and the Big World streaming layer, which journals what it writes, are the allowed exceptions).

Soma checks its awake bodies every `AUDIT_FLAGS_EVERY` = 120 steps. When it finds a flag or simulation tier that changed without the journal, it prints once per entity: `[Soma] '<name>': 'hidden', 'disabled' or its simulation tier was changed without the change journal, so physics has not heard of it. ...` It reports the mistake; it does not repair it.

Editor transactions do not use the journal: an edit goes through `EditorState.mark_world_changed` and the render-dirty set, because every editor gesture already has an undo checkpoint to hang a notification on. The journal is for what changes while the world is running.

## Flags

A record is an object and a set of flags. Flags recorded for the same object between two drains are OR-ed together.

| Flag | Value | Means | Written by |
|---|---|---|---|
| `MOVED` | 1 | Only the transform changed. The new position travels with it. | `Thing.pos` itself, on assignment (`TrackedPosition`); `moved(obj)`; `set_positions(objs, positions)` |
| `STATE` | 2 | Anything else a row is resolved from: a property the renderer reads (`hidden`, `dead`, a light's `state`, a brush's tint), runtime render state (a carried prop's yaw, a respawn fade, an effect being triggered), or gameplay state another table keeps (`disabled`, the simulation tier). | `touch(obj)` (the default flag); `TrackedAttribute` on assignment |
| `VISIBILITY` | 4 | Only the live `hidden` flag changed: a streaming layer parking or unparking the object. Nothing authored about it changed. | `touch(obj, VISIBILITY)` from Big World (`plugins/bigworld/runtime.py`); `set_live_flag` and friends add it to `STATE` |
| `FACING` | 8 | Only the entity's heading (`properties['angle']`) changed. | `touch(obj, FACING)`: monsters turning to face where they walk or shoot (`engine/monster_facing.py: face_direction`) |
| `TURNED` | 16 | Only a model's turn (`properties['rotation']`) changed. The new angles travel with it. | `set_turns(objs, turns)`: a Soma body that turned during a step |

`VISIBILITY`, `FACING` and `TURNED` exist so that a table can re-read one value instead of resolving the whole row again. A Big World cell crossing parks thousands of rows at once, a monster turns most ticks, and a tumbling body turns every step; resolving each row's textures, class, sprite recipes or every column again for those would cost far more than the change.

## Writing

| Call | What it does |
|---|---|
| `obj.pos = [x, y, z]` | `Thing.pos` (in `editor/things.py`, and `plugins/entitybase.py` for plugin entities) is a `TrackedPosition` descriptor. Assigning stores a list of three floats and records `MOVED` with the position. Changing the list in place (`thing.pos[1] = y`) bypasses it, so the engine never does that: assign a new list. |
| `touch(obj, flags=STATE)` | Records *flags* for *obj*. Call it after writing any other value a table reads. |
| `moved(obj)` | Records `MOVED` with the object's current `pos`. |
| `set_positions(objs, positions)` | Assigns `pos` on many entities and records them as one batch under one lock. `positions` is any `(N, 3)` sequence, a NumPy array included. Used by the dense monster pass and by Soma. |
| `set_turns(objs, turns)` | Writes `properties['rotation']` on many entities and records them as one `TURNED` batch with their angles. |
| `TrackedAttribute(default, flags=STATE)` | A class attribute for runtime state that is not authored but that a row is resolved from. Assigning it records *flags*; reading an instance that never assigned it returns *default*. Props use it for `_respawn_fade_alpha`, `_carry_sprite_yaw`, `_rotate_angle` and `_rotate_axis`; entities for `_fade_alpha`. |
| `JOURNAL.record(obj, flags, position=None)`, `JOURNAL.record_many(objs, flags, positions=None, turns=None)` | The underlying calls. `record_many` is one lock and one pass per subscriber for a whole batch. |
| `is_tracked(obj)` | Whether the object's class journals its own position changes. |

Other writers include the I/O system (`IOManager` touches every input's target after the input runs, whatever it changed), the monster AI, movers, props, explosions, GUI faces, console commands, save restore, the Scene Hierarchy and the Deathmatch and Big World plugins.

## Reading

`JOURNAL` is the one process-wide journal. A table calls `JOURNAL.subscribe(self)` when it is built and `JOURNAL.drain(self)` once per frame or tick. `drain` returns `{id(obj): flags}` for everything recorded since that table's last drain. Each subscriber has its own pending set, so the two double-buffered render tables each see every change, whichever of them the next frame is built in. Subscribers are held weakly: a table that is collected drops out.

| Reader | Subscribes to | What it does with a change |
|---|---|---|
| `RenderTable` (`engine/render_table.py`) | everything | A brush with `STATE` has its row resolved again; one with only a move has its transform refreshed. Movers and doors in Play are not journalled: the `MoverTable` publishes their positions. |
| `EntityTable` (`engine/entity_table.py`) | everything | Also takes `drain_positions` (the `MOVED` positions) and `drain_turns` (the `TURNED` angles), so moved rows, and turned rows of turnable models, are written from the payload without reading the entity. `FACING` re-reads only a monster's heading (other rows that use a heading are resolved again); `VISIBILITY` re-reads only the hidden flag. `STATE` resolves the row again. See [EntityTable](https://github.com/ViciousSquid/Fio/wiki/EntityTable#bringing-the-table-up-to-date). |
| `DecalTable` (`engine/decal_table.py`) | everything | Re-reads the placed decals named and rewrites the rows whose key changed; a decal that appears, disappears or brings new words makes it reconcile every placed decal. |
| `MoverTable` (`engine/mover_table.py`) | everything | Re-reads the brush parameters of the movers and doors named; for `VISIBILITY` alone it only parks or wakes the row. |
| Soma (`engine/physics/soma.py`) | `STATE` and `VISIBILITY` only | Takes the hidden and disabled flags and simulation tiers again for the bodies named. Soma is not told of `MOVED`, `FACING` or `TURNED`: it hears of a body's movement and turn from itself. |

`subscribe(subscriber, flags)` with a *flags* mask stores only records that share a bit with it, as Soma's does.

### Overflow

A subscriber that stops draining (a table no frame uses any more, or one held undrained by a slow paint) keeps at most `PENDING_LIMIT` = 1 << 17 pending objects. Past that, its pending set is replaced by `OVERFLOW`, and its next `drain` returns `OVERFLOW`: the table refreshes every row instead. A subscriber the journal does not know is subscribed by its first `drain` and told `OVERFLOW`, because it has missed everything.

## Threads

The journal has one lock (`ChangeJournal._lock`), so any thread can record: the logic thread, the monster AI thread and the GUI thread all do. Each table drains on the thread that builds it, which for the render tables, the mover table and Soma is the logic thread. See [Fio Runtime Architecture](https://github.com/ViciousSquid/Fio/wiki/Fio-Runtime-Architecture).

## Tests

| Test | What it holds |
|---|---|
| `tests/engine/test_change_journal.py` | each subscriber sees every change once; the position payload; the bound on a subscriber that stops draining; an unknown subscriber refreshes everything; I/O, console and Big World changes reach the tables; a journal-kept table matches a rebuild; no engine code moves an entity in place |
| `tests/regression/test_flags_are_journalled.py` | no direct `hidden`/`disabled` writes; a journalled flag stops and releases a body; a direct write is not heard and Soma reports it once |
