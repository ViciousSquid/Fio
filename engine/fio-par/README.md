# fio-par

Spreads work over all cores. It offers only operations whose result does not depend on how many cores there are, so a
game stays the same on every machine.

## Modules in `src/`

- `lib.rs`: the worker pool, and working through a list or a range on it.
- `team.rs`: workers kept awake for many short pieces of work in a row.
