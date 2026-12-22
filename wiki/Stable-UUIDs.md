> Applies to Fio 4.0.

# Stable UUIDs

Every brush and every entity carries a stable identifier in `id` (a brush's `id`; a thing's `properties.id`): a UUID assigned once and kept for the life of the object, across edits, moves, saves, renames, reordering, deletion and undo, and the map's own play sessions. Nothing changes it: no window edits it (the **ID** button in the Property editor only shows it), and the console's `setprop` refuses it.

## How an id is written

One way only: 32 lower-case hexadecimal digits in groups of 8, 4, 4, 4 and 12, joined by dashes.

`d955c40b-4bda-80e2-a91d-a4e6346f565d`

*New in 4.0.* The same UUID can be written otherwise (without dashes, as Fio 3.6 does for terrains and paint stamps; in capitals; in braces). Fio reads those and rewrites them in this form as the map opens, together with every mention of them. The UUID itself is the same one. Scripts that make maps should write it this way.

## Where ids come from

| When | What happens |
| --- | --- |
| A brush or thing is created, duplicated or pasted | It gets a new id. A copy keeps its own connections as they were (a clone) or has none (a paste) |
| A brush is cut, hollowed or made a room | *New in 4.0.* The first piece is still that brush, with its id, name and connections, so whatever was wired to it still works; every other piece is a new brush with a new id. All of them stay in its visgroups: wire to the visgroup to reach them all. (In 3.6 every piece is new, and wires to the brush are lost) |
| A Logic Spawner makes something in Play | It gets a new id, for that session |
| Something is deleted, and the deletion undone | It comes back with the id it had |
| A map is loaded | A brush or thing without an id gets one. Of two with the same id, the first keeps it and the second gets a new one. *New in 4.0:* text that is not a UUID (a map written by hand) is replaced with one; the connections, visgroups and Logic Graph places that used it follow, and the Console says so |
| A terrain or a paint stamp is made | It gets a new id, saved in its record; a terrain without one, or a copy, gets a new id when it loads |
| A visgroup is made | It gets an id, saved with the map |

This is a rule of the engine's core, not of the editor: the World (`fio-rs/crates/fio-world`), the one store that the editor, Play, I/O, plugins, save games and Big World streaming all write to, holds each object's id itself and puts it back if anything tries to change it.

## Why an id must never change

A connection does not hold its target: it holds the target's id. When it fires, perhaps seconds later, the game looks up whoever has that id then. If a door's id changed, every button wired to it would still be calling the old one: at best the game would find a door by the same *name*, perhaps the wrong one, and at worst nothing would happen. If two doors had one id, only one of them could ever be reached. The same goes for everything below.

## What refers to them

- **I/O connections**: `target_id`. The game resolves a target by id first and falls back to `target_name` for older maps, so renaming a target does not break its connections. A connection that targets a visgroup stores the visgroup's id; the order is entity id, group id, entity name, group name, so a group never shadows an entity ([Brush Groups](https://github.com/ViciousSquid/Fio/wiki/Brush-Groups)).
- **Visgroups**: members are listed by id, so membership survives undo, redo and renames ([View Filters and VisGroups](https://github.com/ViciousSquid/Fio/wiki/View-Filters-and-VisGroups)).
- **Terrains**: a map can hold several terrains, and each is told apart by its id.
- **Save games**: live state is overlaid onto the running world by matching ids, and a `delta` save lists changed objects by id ([Save Games](https://github.com/ViciousSquid/Fio/wiki/Save-Games)).
- **Logic gates** tell the signals they have received apart by the id of what sent them.
- The **Logic Graph** keeps each node's place by id.
- **LogicState** values of type `uuid`.
- **Big World streaming**: an object keeps its id as its cell is switched off, goes to the disk, comes back and is saved, so a wire to something far away, even a delayed one, still reaches it.

Names are for people and may repeat; ids may not. The console's entity lookups take a name or an id.
