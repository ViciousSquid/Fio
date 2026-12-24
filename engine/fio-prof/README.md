# fio-prof

The profiler. Code marks a piece of work with a name; while recording is on, each thread notes when its pieces began and
ended. Debug > Profiler draws them on a timeline.

## Modules in `src/`

- `lib.rs`: recording named spans on each thread, and reading them back.
- `tally.rs`: counts how many rows and records a stage of the tick looks at, to show whether its work grows with the
  map.
