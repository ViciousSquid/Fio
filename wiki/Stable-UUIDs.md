> Applies to Fio 4.0.

# Stable UUIDs

Every brush and every entity carries a stable identifier in `id` (a brush's `id`; a thing's `properties.id`): a UUID4 string assigned once and kept for the life of the object, across saves, renames and reordering.

## Where ids come from

| When | What happens |
| --- | --- |
| A brush or thing is created, duplicated or pasted | It gets a new id |
| A map is loaded | A brush or thing without an id gets one. Of two with the same id, the second gets a new one |
| A terrain is made | It gets 32 hex digits without dashes, saved in its record; a record without one, or a copy, gets a new id when it loads |
| A visgroup is made | It gets an id, saved with the map |

The code is `ids.rs` in `fio-rs/crates/fio-format/src`.

## What refers to them

- **I/O connections**: `target_id`. The game resolves a target by id first and falls back to `target_name` for older maps, so renaming a target does not break its connections. A connection that targets a visgroup stores the visgroup's id; the order is entity id, group id, entity name, group name, so a group never shadows an entity ([Brush Groups](https://github.com/ViciousSquid/Fio/wiki/Brush-Groups)).
- **Visgroups**: members are listed by id, so membership survives undo, redo and renames ([View Filters and VisGroups](https://github.com/ViciousSquid/Fio/wiki/View-Filters-and-VisGroups)).
- **Terrains**: a map can hold several terrains, and each is told apart by its id.
- **Save games**: live state is overlaid onto the running world by matching ids, and a `delta` save lists changed objects by id ([Save Games](https://github.com/ViciousSquid/Fio/wiki/Save-Games)).
- **LogicState** values of type `uuid`.
- **Big World streaming** identifies records by id.

Names are for people and may repeat; ids may not. The console's entity lookups take a name or an id.
