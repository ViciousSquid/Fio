> Applies to Fio 3.6.0.0.

# Stable UUIDs

Every brush and every entity carries a stable identifier in `id` (a brush dict's `id`; a thing's `properties['id']`): a UUID4 string assigned once and kept for the life of the object, across saves, renames and reordering.

## Where ids come from

| When | What happens | Where |
| --- | --- | --- |
| A thing is created | `properties['id'] = str(uuid.uuid4())` unless one is given | `editor/things.py: Thing.__init__` |
| A thing is duplicated | The clone gets a new id | `Thing` clone |
| A map is loaded | A brush record without an id gets one (`setdefault`) | `EditorState._deserialize_brushes` |
| Ids are missing or duplicated | `ensure_entity_ids()` assigns fresh ones | `editor/editor_state.py` |
| Paste / duplicate of brushes | New ids | `editor/editor_state.py` |
| A terrain is made | `id = uuid.uuid4().hex` (32 hex digits, no dashes), saved in its record; a record without one gets a new id when it loads | `engine/terrain.py` |
| A map loads with two terrains of the same id | The copy gets a fresh id | `engine/terrain_set.py` |
| A visgroup is made | `id = str(uuid.uuid4())`, saved with the map; a visgroup loaded without one gets one, kept from the next save | `engine/view_filters.py: Visgroup` |

## What refers to them

- **I/O connections**: `OutputConnection.target_id`. The runtime resolves a target by id first and falls back to `target_name` for older maps, so renaming a target does not break its connections. A connection that targets a visgroup stores the visgroup's id; the order is entity id, group id, entity name, group name, so a group never shadows an entity ([Brush Groups](https://github.com/ViciousSquid/Fio/wiki/Brush-Groups)).
- **Visgroups**: members are listed by id, so membership survives undo, redo and renames ([View Filters and VisGroups](https://github.com/ViciousSquid/Fio/wiki/View-Filters-and-VisGroups)).
- **Terrains**: a map can hold several terrains, and each is told apart by its id.
- **Save games**: live state is overlaid onto the running world by matching ids, and a `delta` save lists changed objects by id ([Save Games](https://github.com/ViciousSquid/Fio/wiki/Save-Games)).
- **Render tables**: `slot_of_id` maps an id to its dense row.
- **LogicState** values of type `uuid`.
- **Undo/redo and BigWorld streaming** identify records by id.

Names are for people and may repeat; ids may not. The console's entity lookups take a name or an id.
