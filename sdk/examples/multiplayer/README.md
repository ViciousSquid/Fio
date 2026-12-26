# Multiplayer

Deathmatch, Team Deathmatch and Capture the Flag in three arenas, against bots, against a friend at the same computer, or
both. Everything in it is a map, its navigation, a table or code: nothing of it is in Fio.

| | |
|---|---|
| `maps/courtyard.json` | Open, for everyone against everyone |
| `maps/crossfire.json` | Small, with a flag at each end |
| `maps/fortress.json` | Two keeps with an upper floor, a flag in each |
| `navigation/*.json` | The ways round them (**Tools > Navigation**) |
| `game/data/match.txt` | What a match is like until the menu says otherwise |
| `game/data/arenas.txt` | The arenas of the menu, with what each is made for |
| `game/data/brain.txt` | The numbers a bot weighs with, one to a line, with what each means |
| `game/data/practice.json` | What the bots learned from playing each other before the game was shipped (`practised` in `match.txt`: `no` leaves it out) |
| `assets/sprites/multiplayer` | The flags |
| `assets/textures/multiplayer` | The menu's frame and cog |
| `src/lib.rs` | The match: who is in it, the scores, the screens, orders for the bots, saved games |
| `src/flags.rs` | The flags' rules |
| `src/spots.rs` | Where somebody comes back |
| `src/brain.rs` | What a bot wants; runs in a helper |
| `src/rules.rs` | Reads `brain.txt` |
| `src/mind.rs` | What one bot knows: whom it saw where, which supplies are back, how good it is |
| `src/lessons.rs` | What each bot has learned, as items and as JSON |
| `src/settings.rs` | Reads the two tables; the rows of the menu |
| `game/game.wasm` | `src`, built |

The menu begins with **START** and **JOIN**, and a cog for the player's own settings. START sets up the match (mode, arena, bots, how
good they are, limits, sides) and then lets each player choose a character: with teams the marine in the team's colour or the
team's flying monster. The game is for a single player, local, or over the Internet, and
only the rows that matter for it show. SAVE OR LEAVE, on the cog's page, is Fio's own pause menu, and so is **Shift+Escape**. JOIN, and a local or Internet game, connect the machines; playing one match
together over the connection is still to come in Fio. **Escape** (or **M**) brings the match up again and puts it away, **Tab** shows
the scores, **R** begins again and **V** leaves the match to watch it, and comes back into it. **F9** adds a second player.

## To play it

Export it (**Tools > Export Game Package**) or play it in Fio: copy this folder to a place outside Fio's own, and
`assets/sprites/multiplayer` and `assets/textures/multiplayer` into the same places in Fio's `assets`; then open `maps/courtyard.json` and press F5. The package
has all three arenas, whichever it is made from.

## Rules worth knowing

* Out of the box nobody wins by frags: a match lasts 15 minutes, and Capture the Flag ends with the tenth capture (`frag_limit`, `team_limit`,
  `time_limit`, `capture_limit`).
* Whoever comes back cannot be hurt for a second and a half (`protection`).
* Killing a friend, or oneself, costs a frag. Friends do not hurt each other unless `friendly_fire` is `yes`.
* A flag is brought home by touching it, or by itself after 40 seconds (`flag_return`). Bringing in the other one counts
  only while one's own is at home.
* The bots learn (`wiki/Bots.md` has all of how they think). Fio counts who walks where over the navigation (**Heat map** is ticked on each arena's mesh); a bot that
  sees nobody goes where it is busy and where it won before. A bot knows only what it saw or heard itself, and nothing goes
  through walls; of the flags a team tells each other, by the LogicStates `Red knows` and `Blue knows`. What each knows is in
  its inventory (`knows Health West`), and is kept for the next play: the longer they play the better they get.
  **Debug > Bot Brains** shows it. To have them forget, delete `game-Multiplayer-...-memory.json` from Fio's saves.
* The bots know the weapons: the pistol never runs out, the shotgun is for close by, rockets are for far away. They fetch
  a weapon they lack, health when hurt, and ammo when it runs low and what they have needs it.
* Two players at one computer are foes in Deathmatch, and may choose a side together in the other two.

## An arena of one's own

A map with a primary Player Start, as many Player Starts as you like (called `Red ...` or `Blue ...` they are one side's),
Monsters for the bots, Props that are collected as supplies, the screens (copy the brushes `Clock`, `Feed`, `Status`,
`Board` and `Menu`, and the LogicStates `Match`, `Red knows` and `Blue knows`), navigation, and a line in `game/data/arenas.txt`. With props called
`Red flag` and `Blue flag` it can be played for the flags. For the package to have it, one arena needs a LogicCommand
that says `map <name>`.

## To build it

    cargo test
    cargo build --release --target wasm32-unknown-unknown
    cp target/wasm32-unknown-unknown/release/multiplayer.wasm game/game.wasm

`game/game.wasm` is kept in Git, so that Fio's tests can play this without the WebAssembly target: build it again when
`src` or the SDK changes. (`cargo test -p fio-app multiplayer` plays it.) To leave the names of your own folders out of what
you give away, build with `RUSTFLAGS="--remap-path-prefix=$(cd ../..; pwd)=sdk"`.
