> Applies to Fio 4.0. New in 4.0.

# Game Code

A world is its own program: triggers, relays, timers and [LogicState](https://github.com/ViciousSquid/Fio/wiki/LogicState) wired together with [I/O](https://github.com/ViciousSquid/Fio/wiki/Triggers-&-The-I-O-Logic-System). Most games need nothing else. For what wires do badly, such as bots, match rules or a role-playing game's characters, a game can bring **code of its own**. It goes into the [`.fiopak`](https://github.com/ViciousSquid/Fio/wiki/.fiopak-archive) with the worlds, and runs in a sandbox.

| | |
| --- | --- |
| The file | `game/game.wasm` in the project's folder, beside `maps` and `assets` |
| What it is | A WebAssembly module, 12 MB at most |
| Runs | In Play only |
| Written in | Rust, with Fio's [SDK](https://github.com/ViciousSquid/Fio/tree/4.0-RUST-REWRITE/sdk), or anything else that makes plain WebAssembly |
| Turned off by | Settings > Play Modes > **Run games' own code** |

Code has to be compiled to WebAssembly. A Python game, or a 3.6 plugin, cannot be dropped in as it is.

## The sandbox

Game code has no way out but the calls [listed below](#what-code-can-ask-of-fio).

**It cannot:**

- read or write files, or see what is on the computer (it can read the [data files](#data-files) the game itself brought)
- use the internet or the local network
- run or see other programs
- read Fio's memory
- tell the time of day
- see what is typed, except the keys its own world [asks for](https://github.com/ViciousSquid/Fio/wiki/Player-Start#game-keys), and those only while the game is being played

**It has limits** on its memory and on how much work it does. Code that hangs, goes over a limit or fails is stopped. The console says why, and the world plays on without it.

**What the sandbox does not promise:**

- That a game is good, fair or fast. Code can use all the work it is allowed in every tick, and that makes Fio slow.
- What a game shows. Its worlds, pictures, sounds and words are its author's.
- What a game does to its own world. It can change it, spoil it, and run any console command a map may run.
- Anything about the other files in a package. The sandbox is for `game/game.wasm`; Fio's ordinary loaders read the maps, models, pictures and sounds.
- That no fault will ever be found, in Fio or in [wasmi](https://github.com/wasmi-labs/wasmi), the interpreter that runs the code. No sandbox can promise that. One that broke the interpreter could make Fio close. If you find a way out of the sandbox, please report it as an [issue](https://github.com/ViciousSquid/Fio/issues).

In what it does to the world, game code can do what a map's wires can do, and it is held to the same console commands as [LogicCommand](https://github.com/ViciousSquid/Fio/wiki/LogicCommand).

## Where code comes from

Play runs the code of the open package, or of the project the open map belongs to. It never runs code from Fio's own folders, from a user pack, or while you are only editing.

**Play Game Package** says when a game has its own code. So does the export window when the package will hold some.

## Making a game

You need [Rust](https://www.rust-lang.org/tools/install), and once:

```bash
rustup target add wasm32-unknown-unknown
```

The SDK has a whole small game too: [`examples/deathmatch`](https://github.com/ViciousSquid/Fio/tree/4.0-RUST-REWRITE/sdk/examples/deathmatch), an arena with bots, scores and matches. The largest is Fio's own [Multiplayer](https://github.com/ViciousSquid/Fio/wiki/Multiplayer), in [`examples/multiplayer`](https://github.com/ViciousSquid/Fio/tree/4.0-RUST-REWRITE/sdk/examples/multiplayer).

Copy the SDK's [`examples/hello`](https://github.com/ViciousSquid/Fio/tree/4.0-RUST-REWRITE/sdk/examples/hello) and set the path to `fio-game-sdk` in its `Cargo.toml`. A small game that counts kills:

```rust
use fio_game_sdk::{game, Fio, Game, Object};

#[derive(Default)]
struct MyGame {
    kills: u32,
}

impl Game for MyGame {
    fn start(&mut self, fio: &Fio) {
        fio.listen(Object::NONE, "OnDeath");
    }

    fn output(&mut self, fio: &Fio, _source: Object, _output: &str, _value: &str, _activator: Object) {
        self.kills += 1;
        fio.log(&format!("Kills: {}", self.kills));
    }
}

game!(MyGame);
```

Build it, put it in the project and press Play:

```bash
cargo build --release --target wasm32-unknown-unknown
```

```bash
cp target/wasm32-unknown-unknown/release/hello.wasm MY_PROJECT/game/game.wasm
```

Code that has been built again is used from the next Play.

## What Fio calls

All are optional.

| Call | When |
| --- | --- |
| `start(fio)` | Play began |
| `tick(fio, dt)` | Once a tick, 60 times a second, after its events |
| `output(fio, source, output, value, activator)` | An output fired that the game listens to |
| `key(fio, player, key, down)` | One of Player Start's [game keys](https://github.com/ViciousSquid/Fio/wiki/Player-Start#game-keys) went down or up |
| `before_hit(hit) -> f64` | A hit is about to land; see [Hits](#hits) |
| `save() -> Cow<[u8]>` | The game is being saved, or the player is leaving for another world. Give back what is to be kept |
| `load(fio, state)` | What was saved is given back, in place of `start`. The game has to `listen` again here |
| `help(job) -> Vec<u8>` | In a helper: do a job; see [Helpers](#helpers) |
| `helped(fio, helper, answer)` | A helper's answer to a job of the last tick |

## What code can ask of Fio

Objects are known by their [UUID](https://github.com/ViciousSquid/Fio/wiki/Stable-UUIDs), players by `!player` and `!player2`. An object that is gone answers with nothing; it is not an error.

| Call | What it does |
| --- | --- |
| `find(kind)` | The objects of a type, such as `monster`; `player` for the players |
| `position(who)`, `positions(whos, places)` | Where one object is, or many at once |
| `property(who, key)`, `number(who, key)` | A property, as text or as a number |
| `set_property(who, key, value)` | Sets one, as the console's `setprop` does |
| `value(who, key)` | A [live value](https://github.com/ViciousSquid/Fio/wiki/LogicState): `sees:!player`, `distance:<uuid>`, `ground`, `nearest:monster` |
| `input(who, input, parameter)` | Fires an input, as a wire does |
| `command(line)` | Runs a console command, of those a map may run |
| `walk(who, x, z, speed)` | Walks a monster for this tick: steps, slopes and collisions are seen to |
| `ray(from, to, ignore)` | What a line meets first |
| `near(from, to, radius, most, found)` | For each of many, the nearest of many others within a radius. Much cheaper than asking one at a time |
| `sees(from, to, radius, most, found)` | The same, but only those with no wall, closed door or hill between |
| `data_names()`, `data(name)`, `data_text(name)` | The game's own [data files](#data-files) |
| `helpers(count)`, `give(helper, job)` | Start [helpers](#helpers), and give one a job |
| `listen(who, output)` | Be told when an output fires |
| `log(line)` | A line in the console |
| `random()`, `time()` | Chance, and seconds of Play |
| `object(name)`, `name(who)` | From a UUID to an object, and back |

## Hits

A game built with `game!(MyGame, before_hit)` is asked before every hit on a player, a monster or an explosive Prop. It is told who is hurt, who did it, how (`bullet`, `melee`, `projectile`, `explosion`, `impact`, `fall`, `crush`, `trigger`, `fluid` or `command`), the weapon and the damage. It answers with the damage to do:

- the same number leaves the hit as it was
- **0** and the hit never happened: no blood, no cry, no anger
- **below 0** heals, up to full health

That is enough for friendly fire, armour classes, critical hits or a shield. Each pellet of a shotgun is a hit of its own. A `Kill` input and `monster_kill` are orders, not hits. Fio itself has no harm from falls or water: `fall` and `fluid` are for a game that adds it, with [`hurt`](https://github.com/ViciousSquid/Fio/wiki/Console-commands#give-and-hurt).

## Data files

Anything in the project's `game/data` folder goes into the `.fiopak`, and the game's code can read it: tables, conversations, levels. It is the only folder it can read, and it can't write to it. A name is the path inside `game/data`, such as `levels/one.txt`, right to the letter.

## Helpers

A game with a lot of thinking to do, such as a crowd, can have up to 8 **helpers** that think on other cores while Fio gets on with the tick. Each is a sandboxed copy of the game with 32 MB of its own. It can't touch the world: the game sends it a job, as bytes, and gets bytes back.

The answer comes exactly one tick later on every machine, however many cores it has, so the game still plays the same everywhere. A game that asks for no helpers pays nothing for them.

## The same everywhere

The same world, keys and code play the same on every machine and at any frame rate. A command runs after the tick that asked for it and before the next one. Take chance from `random()`.

## Limits

| | |
| --- | --- |
| Work | 20 million steps for a tick, 300 million for `start` and `load`, 100 million for `save` |
| Calls to Fio | 50,000 a tick |
| Memory | 64 MB, and 32 MB for each helper |
| Data files | 10,000, of 16 MB each |
| Saved state | 16 MB |
| The file | 12 MB |

The SDK's [README](https://github.com/ViciousSquid/Fio/blob/4.0-RUST-REWRITE/sdk/README.md) has them all, and what each call costs.

## See also

[.fiopak archive](https://github.com/ViciousSquid/Fio/wiki/.fiopak-archive) · [Player Start](https://github.com/ViciousSquid/Fio/wiki/Player-Start) · [GUI Editor](https://github.com/ViciousSquid/Fio/wiki/GUI-Editor#a-gui-on-the-players-screen) · [Triggers & I/O](https://github.com/ViciousSquid/Fio/wiki/Triggers-&-The-I-O-Logic-System)
