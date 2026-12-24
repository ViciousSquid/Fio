# fio-world

The one live world that the editor changes, the simulation plays and the renderer draws. It stores brushes and entities,
gives each a lasting handle, and keeps a journal of changes so that others need to look only at what changed.

## Modules in `src/`

- `change_log.rs`: what changed in a table made from the world, for whoever keeps something built from that table.
- `fasthash.rs`: a fast hash for the world's own small keys.
- `filed.rs`: finds objects by a word of theirs, such as a name, group or type.
- `ids.rs`: sees that every object has a UUID of its own.
- `journal.rs`: the record of what changed, read by each user at its own pace.
- `kind.rs`: the type of an entity as a small number, for quick passes over all of them.
- `lib.rs`: lists the modules.
- `load.rs`: makes a world from a map file.
- `reach.rs`: how far from the middle of the world an object may be.
- `slots.rs`: handles that stay good while rows move about in memory.
- `spatial.rs`: the square cells the world is divided into.
- `store.rs`: the brushes and the entities: their full records, and columns of what is read often.
- `world.rs`: the world itself, and the ways to change it.
