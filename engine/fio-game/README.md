# fio-game

Lets a game bring its own code, as a WebAssembly file, without trusting it. The code can call what is offered here and
read its own data files; it cannot reach other files, the network or the rest of the computer. How to write such code is
in `sdk/`.

## Modules in `src/`

- `lib.rs`: the two interfaces: what the simulation calls in a game, and what a game may ask.
- `sandbox.rs`: loads a game's code and runs it within its limits.
- `sandbox/`: the parts of the sandbox; see its README.
- `testing.rs`: a stand-in for the simulation, for tests.
