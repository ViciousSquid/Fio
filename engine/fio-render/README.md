# fio-render

Building blocks for tables that describe a scene to a renderer: typed columns and small ids for names. No other crate uses
it at present; the renderer itself is in `app/fio-app`.

## Modules in `src/`

- `column.rs`: columns of numbers of a fixed type and width.
- `intern.rs`: gives each new name the next number.
- `lib.rs`: lists the modules.
- `py.rs`: reads loosely typed settings as numbers, flags and colours.
