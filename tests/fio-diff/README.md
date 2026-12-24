# fio-diff

Plays maps with recorded input and compares every tick with what was recorded, naming the first tick and the first thing
that differ. It is also a program that compares two Debug Tables exports.

## Modules in `src/`

- `lib.rs`: plays a recording again and reports where the results part.
- `main.rs`: the command line: the table of results, and comparing or exporting Debug Tables.
- `numpy.rs`: lays out the engine's tables as the bytes the recordings were made from.
- `tables.rs`: compares two Debug Tables exports, table by table.

`tests/` has a file for each subject compared, such as physics, portals, monsters, save games and terrain. `examples/` has
small programs that measure a play or print its tables.
