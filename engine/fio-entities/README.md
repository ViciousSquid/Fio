# fio-entities

The kinds of entity a map can hold (lights, monsters, props, player starts and so on): how each is made, what settings it
starts with, how it is named, and how it is read from and written to a map.

## Modules in `src/`

- `class.rs`: the registry of entity types, and making an entity of one.
- `core.rs`: the built-in entity types and their default settings.
- `effect.rs`: the Effect entity's settings and how they are put in order.
- `env.rs`: what making an entity reads from the project, such as the decal pictures it has.
- `goals.rs`: the Goal and Receptacle entity types, and the maps of the Tidy plugin they came from.
- `io.rs`: an entity's connections as they are loaded and saved.
- `lib.rs`: lists the modules and explains the registry.
- `literal.rs`: reads settings that old maps stored as text and turns them into values.
- `naming.rs`: gives new entities their ids and numbered names.
- `prop.rs`: the Prop's settings, its collection types and its mass.
- `pyval.rs`: comparing, rounding and printing loosely typed values.
- `thing.rs`: one placed entity: its type, position, properties and connections.
