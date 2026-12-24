# fio-json

A JSON reader and writer that gives back exactly what it read: keys keep their order, and `5` and `5.0` stay different.
Maps, packages and saves all go through it.

## Modules in `src/`

- `key.rs`: object keys, with equal ones sharing one copy in memory.
- `lib.rs`: the JSON value and the ordered map.
- `parse.rs`: reads JSON text.
- `pyfloat.rs`: writes a number in the shortest form that reads back the same.
- `write.rs`: writes JSON text, compact or indented.
