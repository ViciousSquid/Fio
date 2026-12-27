# fio-diff

Plays maps with set input and checks what comes of it: against Fio's own recordings in `../diff`, or against a second play
that must come out the same (saved and loaded, streamed, on other threads). It is also a program that compares two Debug
Tables exports.

## Modules in `src/`

- `lib.rs`: opens maps, plays them, and keeps and compares checksums.
- `main.rs`: the command line: comparing or exporting Debug Tables.
- `columns.rs`: lays out the engine's tables as bytes, for the checksums.
- `tables.rs`: compares two Debug Tables exports, table by table.

`tests/` has a file for each subject, such as monsters, save games, streaming and terrain. `examples/` has small programs
that measure a play or print its tables.
