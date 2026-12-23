# Deathmatch

A small game made with what any game has: a map, its navigation, a table and code. One arena, four bots, a frag limit and
a time limit, scores, kills told of as they happen, supplies, teams or everyone for themselves.

| | |
|---|---|
| `maps/arena.json` | The arena. Every Monster is a bot, every Player Start a place to come back at, every Prop that is collected a supply. The screens are brushes named `Clock`, `Feed` and `Board`. |
| `navigation/arena.json` | The ways round it (**Tools > Navigation**) |
| `game/data/match.txt` | The rules, to change without building anything |
| `src/lib.rs` | The match: who is in it, the scores, the screens, orders for the bots, saved games |
| `src/brain.rs` | What a bot wants; runs in a helper |
| `src/rules.rs` | Reads `match.txt` |
| `game/game.wasm` | `src`, built |

**Tab** shows the scores and **R** begins again.

## To play it

Copy this folder to a place outside Fio's own (what lies in there is taken for part of Fio), open `maps/arena.json` in
Fio and press F5; or **Tools > Export Game Package** makes a `.fiopak` of it.

## To build it

    cargo test
    cargo build --release --target wasm32-unknown-unknown
    cp target/wasm32-unknown-unknown/release/deathmatch.wasm game/game.wasm

`game/game.wasm` is kept in Git, so that Fio's tests can play this without the WebAssembly target: build it again when
`src` or the SDK changes. (`cargo test -p fio-app example_game`, in `fio-rs`, plays it.) In a copy elsewhere, set the path
to `fio-game-sdk` in `Cargo.toml`.

The file has the names of the folders it was built in, for the lines that tell of a fault. To leave your own out of what
you give away, build with `RUSTFLAGS="--remap-path-prefix=$(cd ../..; pwd)=sdk"` before `cargo`.
