# Writing a game for Fio

A game's own code is one file, `game/game.wasm`, in the project's folder. It goes into the `.fiopak` with the rest, and
runs in a sandbox: it can do what is listed here, and nothing else on the player's computer. `fio-game-sdk` is the Rust
side of it; `examples/hello` is a small game to start from, `examples/deathmatch` a whole one, with its map, and
`examples/multiplayer` a larger one, with a menu, several maps and Capture the Flag.

## Once

    rustup target add wasm32-unknown-unknown

## A game

Copy `examples/hello`, and set the path to `fio-game-sdk` in its `Cargo.toml`. The parts that matter there are
`crate-type = ["cdylib"]` and the `[profile.release]`, which keeps the file small.

    #[derive(Default)]
    struct MyGame { /* what it remembers */ }

    impl Game for MyGame { /* the calls it wants, below */ }

    game!(MyGame);               // or game!(MyGame, before_hit);

Build it and put it in place:

    cargo build --release --target wasm32-unknown-unknown
    cp target/wasm32-unknown-unknown/release/hello.wasm MY_PROJECT/game/game.wasm

It starts with Play. If it stops, the console says why; for a panic, the line before that says where.

## What Fio calls

All are optional.

| | |
|---|---|
| `start(fio)` | Play began. |
| `tick(fio, dt)` | Once a tick, after its events. |
| `output(fio, source, output, value, activator)` | An output fired that was listened to. |
| `key(fio, player, key, down)` | A key went down or up; see Keys below. |
| `before_hit(hit) -> f64` | The damage to do instead: 0 for none, below 0 heals. Only with `game!(MyGame, before_hit)`. |
| `save() -> Cow<[u8]>` | What a saved game is to keep: bytes made now (`bytes.into()`), or ones kept ready; see Big saves. |
| `load(fio, state)` | That given back to a new game, in place of `start`. |
| `help(job) -> Vec<u8>` | In a helper: do a job; see Helpers below. |
| `helped(fio, helper, answer)` | A helper's answer to a job of the last tick. |

`before_hit`, `save` and `help` have no `fio`: they answer from what they remember or are given.

### Keys

The map's primary Player Start must list a key in its `game_keys` (`G, Tab`), or the game is never told of it. A key's
name comes to `key` written one way, whatever the list has: letters are capitals (`"G"`), and others are as `"Tab"`,
`"PageUp"` and `"Mouse1"`.

## What a game may ask

An `Object` stands for an object's UUID, or a player. One that is gone answers `None` or `false`; nothing here fails
harder than that.

| | |
|---|---|
| `find(kind)`, `find_into(kind, list)` | The objects of a type, in the map's order; `""` for all, `"player"` for players. |
| `position(who)` | Where it is. |
| `positions(whos, places)` | Where many are, in one call: use this for a crowd. |
| `property(who, key)`, `number(who, key)` | A property, as text or as a number. |
| `set_property(who, key, value)` | Set one, as the console's `setprop` does. |
| `remembered()`, `remember(text)` | A text the game keeps from one play to the next, on the player's computer: what was learned, the best scores. It is not in saved games. Up to 256 KB. Make it JSON with a `minds` part, and **Debug > Bot Brains** shows it as charts (`wiki/Bots.md` has the form). |
| `value(who, key)` | A live value, as LogicState has them: `sees:!player`, `distance:<uuid>`, `ground`, `nearest:monster`; and where the navigation keeps a heat map, `heat` (0 to 1, where it stands), `busiest:1` (`x y z`) and `heat:1`. |
| `input(who, input, parameter)` | Fire an input, as a wire does. |
| `command(line)` | Run a console command, of those a map may run. It is done after this tick and before the next one, at any frame rate; what it asks of the console itself is done after the next. |
| `walk(who, x, z, speed)` | Walk a monster this tick, the way `x`, `z`. |
| `ray(from, to, ignore)` | What a line meets first. |
| `near(from, to, radius, most, found)` | For each of many, those of many others within a radius, nearest first. |
| `sees(from, to, radius, most, found)` | The same, but only those with no wall, closed door or hill between, whichever way they face. |
| `listen(who, output)` | Be told of an output; `Object::NONE` for anybody's, `""` for any. |
| `log(line)` | A line in the console. |
| `random()` | From 0 up to 1, the same in the same play. |
| `time()` | Seconds of Play. |
| `object(name)`, `name(who)` | From a UUID (or `!player`) to an `Object`, and back. |
| `helpers(count)` | Have up to 8 helpers; only in `start` and `load`, once. |
| `give(helper, job)` | A job for one of them, the first being 0. |
| `data_names()` | The names of the game's data files. |
| `data(name)`, `data_text(name)` | A data file, as bytes or as text. |
| `data_part(name, offset, room)` | Part of a big one. |

A saved game has to keep `name(who)`, not the `Object`: the number is another one next time.

## Big saves

`save` is one call, and Fio waits for it, so a big state made from its parts then is a hitch that can be seen. Keep the
state ready instead: bytes in the game's own memory, laid out as they are to be saved, in which `tick` changes what has
changed. `save` then only says where they are, and nothing is copied step by step:

    fn save(&mut self) -> Cow<'_, [u8]> {
        Cow::Borrowed(&self.state)
    }

Measured for the most that may be kept, 16 MB, on a busy desktop: ready, 3 to 16 ms, which is Fio taking its copy;
made from 2 million small parts, 180 to 280 ms and half the steps that `save` has. Both are before Fio writes the
file. (`sdk/tests/big_state` does it both ways.) A small state, up to some 100 KB, can as well be made on the spot.

Mind the 64 MB of memory: while `load` runs, the state is there once as Fio gives it, beside what the game makes of it.

## Helpers

Thinking that is too much for a tick can be done on other cores while Fio does the rest of the tick and draws. A helper
is another instance of the same game: made with `Default`, never started, and with a memory of its own. Fio carries
bytes between them and does no more; what they say, and who does what, is the game's.

    fn start(&mut self, fio: &Fio) { fio.helpers(4); }          // and in load

    fn tick(&mut self, fio: &Fio, _dt: f64) { fio.give(0, &job); /* 1, 2, 3 ... */ }

    fn help(&mut self, job: &[u8]) -> Vec<u8> { /* think */ }

    fn helped(&mut self, fio: &Fio, helper: u32, answer: &[u8]) { /* do what was decided */ }

- An answer comes exactly one tick later, just before `tick`, helper by helper and each one's in the order of its jobs.
  That is so on every machine: the next tick waits for a slow helper, and with one core they work in turn. So a game
  is not told how many cores there are.
- A helper can ask Fio nothing: no world, no data files, no log (a panic in one is not explained). What it has to know
  is in the job; objects are best left out, and spoken of by their place in a list the game keeps.
- Work: 5 million steps a tick for all helpers together, shared out evenly by how many were started, whether or not they
  all have work. That is 10 to 20 ms, which a machine of one core has to wait in full (0.1 s at the very worst). Spread
  bigger thinking over ticks, some of the crowd in each.
- A tick's jobs, and its answers, are at most 1 MB and 1,000. `give` is `false` past that; too much in answers stops the
  game, as does anything else that goes wrong in a helper. Taking the answers is part of the next tick's own work.
- A saved game keeps the jobs and answers under way, and gives them after a load if the game then has as many helpers;
  if not they are dropped, and the console says so. What the jobs were about is the game's to save, if it matters. What
  a helper remembers is not kept: it may hold what can be made again (a table), and nothing the play depends on.
- `give` is `false` in `load`: the jobs of the saved game come first.

`examples/crowd` has 800 monsters keep apart. Measured on a busy desktop of 4 cores, a tick of it takes 6.5 ms with all
its thinking in the tick and 1.2 ms with four helpers, most of that for 800 walks. With one core, or no time between
two ticks, it is 4.5 ms: helpers use other cores, and make nothing faster by themselves.

## Data files

Whatever is in the project's `game/data` folder goes into the `.fiopak`, and the game's code can read it: tables,
dialogue, levels. It is the only folder it can read, and it can write none. (The hello example shows
`data/greeting.txt` if it is put at `game/data/greeting.txt`.)

A name is the path inside `game/data`, with `/`: `levels/one.txt`. It must be right to the letter, capitals too, on
every system; anything else is `None`, and so is `..` or a path from the root. There are no files in `before_hit` and
`save`: read what they need beforehand. Fio holds only the last file read, so read a file once, in `start` and `load`,
and keep what is wanted of it.

**The player's own maps.** Put an empty file `game/data/maps.txt` in your game, and in its package Fio fills it: with the
names of the maps in Fio's own `maps` folder and in the player's, one to a line, sorted, without `.json` and without
those the package has itself. No other file of the player's is told of. To go to one, ask for it with a *kit*, a map of
your package that has no rooms, only what your game needs in every map: screens, LogicStates, monsters.

    fio.command("map MonsterTest with kit");        // MonsterTest, and all of the package's maps/kit.json

The kit stands round the map's Player Start, which is 0, 0, 0 in the kit. A property of it that is exactly `$map` is the
map's name. A Player Start in the kit is no place: what it says (keys, death screen) counts for the map's own. If the
map cannot be read or has no Player Start, the game stays where it is. For the package to have the kit, one of its maps
needs a LogicCommand that says `map <name> with <kit>`.

## Limits

The ones a game may meet; `engine/fio-game/src/sandbox/limits.rs` has them all, with the reasons. Going over the first
five stops the game for good, helpers included.

| | |
|---|---|
| Work | 20 million steps for a tick with its events and hits; 300 million each for `start`, `load` and `save`. |
| Calls to Fio | 50,000 a tick. Each also takes steps: 100 for a position, 1,000 for a live value (50,000 for `nearest:`, `busiest:` and `heat`, which look at every object or node: `near` is far cheaper for many), 5,000 for a walk or a ray, 10,000 for a `find`, 20,000 for a command. |
| Memory | 64 MB, and 32 MB for each helper started: 320 MB with all 8. Functions 1,000 deep. |
| Saved state | 16 MB, not counting what helpers were at. |
| Helpers | 8; 5 million steps a tick for all together; 1 MB and 1,000 each of jobs and of answers a tick. |
| Objects and properties | 200,000 different objects met, and 32 MB of properties set, in one Play. |
| The file | 12 MB, and no piece of data over 1 MB. |
| `near`, `sees` | 4,096 in each list, and 64 found for one. For `sees` a wide radius allows fewer in `to`: 4,096 up to 9,000 units, 800 up to 50,000. Steps: 30 for each in the lists, 2 for each pair measured, 300 for each line of sight and for each 1,024 units of it. |
| Data files | 10,000, of 16 MB each. Reading takes 20,000 steps for a file and 1 for each 2 bytes of all of it, so `start` can read some 500 MB and a tick 30 MB. |
| Text | 4,096 bytes to Fio, 256 for a name; longer is refused. 65,536 from Fio; longer is cut. |
| Lines, listens | 100 lines a tick, 1,000 listens; more are ignored. |
| Numbers | Places, ways and speeds up to 1,000,000; more, or not a number, is refused. |

A step is one WebAssembly instruction, some 2 to 4 ns. Fio does not wait for a game that is merely slow: 4 million steps
a tick is about a whole tick at 60 a second.

## The same everywhere

The same map, keys and code give the same play on every machine. There is no clock, no thread but the helpers and no
file of the computer's here to break that: `std::time`, `std::thread` and `std::fs` compile, but fail when used. Take
chance from `random()`, and use `BTreeMap` where the order of what is in it matters.

## Another language

Anything that makes plain WebAssembly will do. The exact functions, with their types, are at the top of
`engine/fio-game/src/sandbox.rs`.
