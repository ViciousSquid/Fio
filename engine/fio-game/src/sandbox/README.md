# sandbox

The parts of the sandbox in `../sandbox.rs`, which runs a game's own code.

## Modules

- `calls.rs`: every call a game's code can make, checked and charged before it is answered.
- `gate.rs`: checks a WebAssembly file before it is loaded.
- `helpers.rs`: extra copies of a game's code that work on other cores between two ticks.
- `limits.rs`: how much memory, work and data a game's code may use.
- `tests.rs`: tests with code that tries to break out, overload the machine or simply go wrong.
