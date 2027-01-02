# Multiplayer

Deathmatch, Team Deathmatch and Capture the Flag in five arenas, all but the third in the air as well, against bots, against a friend at the same computer, or
both. Everything in it is a map, its navigation, a table or code: nothing of it is in Fio.

| | |
|---|---|
| `maps/crossfire.json` | Small, with a flag at each end |
| `maps/CTF_Fortress.json` | Two nests in space with a turning ring planet between them, a flag in each, for flyers |
| `maps/kit.json` | What the game needs in a map of the player's own: the screens, the LogicStates and twelve bots. No rooms |
| `maps/*.jpg` | Their pictures, for the menu: a picture beside the map, by its name |
| `navigation/*.json` | The ways round them (**Tools > Navigation**) |
| `game/data/match.txt` | What a match is like until the menu says otherwise |
| `game/data/arenas.txt` | The arenas of the menu, with what each is made for; `only` after the mode keeps an arena to that mode, as CTF Fortress to `flying_flags` |
| `game/data/maps.txt` | Empty: Fio puts the names of the player's own maps in it |
| `game/data/own_maps.txt` | What the editor offers for a map of the player's own, and how such maps' names begin ([below](#from-the-editor)) |
| `game/data/brain.txt` | The numbers a bot weighs with, one to a line, with what each means |
| `game/data/practice.json` | What the bots learned from playing each other before the game was shipped (`practised` in `match.txt`: `no` leaves it out) |
| `assets/sprites/multiplayer` | The flags, the coins they are in the arena, Haste, Rage and their numbers |
| `assets/backgrounds` | CTF Fortress's sky: three pictures that fade into each other in a loop (`sky_cycle`) |
| `assets/textures/multiplayer/ringworld` | The ring planet: sea, land, clouds and storms |
| `src/storms.rs` | Storms: a decal with the property `sea` turns, drifts, fades before land and forms again elsewhere |
| `assets/sounds/multiplayer` | What whoever has Rage screams: two for who walks, two for flyers |
| `assets/textures/multiplayer` | The menu's frame, its two figures and the cog |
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
good they are, limits, sides) and then lets each player choose a character: with teams the marine or the hazmat suit in the team's
colour, or the team's flying monster. In **Flying Deathmatch** and **Flying CTF** everybody is a flying monster: charcoal, or with teams the
team's colour. The game is for a single player, local, or over the Internet, and
only the rows that matter for it show. The right side shows the chosen arena; **PLAY** under it begins at once for whoever plays alone. PAUSE MENU, on the settings' Video tab, is Fio's own pause menu, and so is **Shift+Escape**. JOIN, and a local or Internet game, connect the machines, which then
play one match together: the menu, R and M are the host's, and everybody has their own name, scores and messages (`Fighter::named`). Over a match **Escape** opens Fio's pause menu, whose **Multiplayer** button brings the first page up, with RESUME, NEW MATCH, ADD BOT, REMOVE BOT (`change_bots`), SPECTATE, RESTART, SETTINGS (tabs, each a page of the GUI) and EXIT (`quit_match`: as before the first match); **M** goes to the match page, and either puts it away; **Tab** shows
the scores, **R** begins again and **V** leaves the match to spectate, and comes back into it. To spectate from the start, press **SPECTATE** beside NEXT on the match page: the bots fight
and you fly about unseen (with fewer than two bots chosen there are two). **Left click** goes to the
next player and **right click** to the one before, with their health and ammunition; **Space** goes from a player's eyes to behind them, where the
mouse turns the camera, and to free flight. When you die the camera follows your killer until you click. Everybody runs; hold **Shift** to walk. **F9** adds a second player.

## To play it

Export it (**Tools > Export Game Package**) or play it in Fio: copy this folder to a place outside Fio's own, and
`assets/sprites/multiplayer` and `assets/textures/multiplayer` into the same places in Fio's `assets`; then open `maps/DM_Retro.json` and press F5. The package
has all six arenas, whichever it is made from.

## Rules worth knowing

All of them, with the numbers, are in [RULES.md](RULES.md).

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
  The console's `botbrains` shows it. To have them forget, delete the folder `game-Multiplayer-...` from Fio's `persistence`.
* Who walks begins with a pistol, who flies with their mouth. There is no other weapon to begin with, and none for close by but a flyer's
  bite, which comes by itself when it touches somebody. The shotgun and the rocket launcher lie in the map, if it has them.
* **Haste** (a Prop called `Haste`, *Collect as* **Event only**): twice as fast on foot, in the air and with a weapon, for 10 seconds. It
  is back after its **Respawn time**, 60 seconds here, and its place counts them.
* **Rage** (a Prop called `Rage`, *Collect as* **Event only**, picture `assets/sprites/multiplayer/rage.webp`): three times the damage for 8
  seconds, with a scream. The game makes it shine red. DM Fan has two and DM Retro one.
* `skill` is `easy`, `normal` or `hard`, `mixed` says whether half of the bots fly in the modes on foot.
* The bots know the weapons: the pistol never runs out, the shotgun is for close by, rockets are for far away. They fetch
  a weapon they lack, health when hurt, and shells or rockets when those run low and they have the weapon for them.
* In the flying modes everybody has only their mouth to begin with, whose slow ball never runs out, and picks up weapons as ever. A
  flag that a flyer drops falls to the floor.
* Two players at one computer are foes in Deathmatch, and may choose a side together in the other two.

## In any map

The menu's **ARENA** list has every arena, and then the maps in Fio's `maps` folder and in the player's own (`all_maps` in
`src/settings.rs`). Only maps whose names begin with `DM_` or `CTF_` are in it, and with flags only those with `CTF_`; the console's
`map <name> with kit` plays any other. They need nothing but a Player Start. Fio puts `maps/kit.json` into the map as it reads it; no file is changed.

* The map's own monsters are put away and take no part. Its pickups are supplies; one that does not respawn is gone until the next match.
* A map with fewer than six Player Starts gets more places to come back at, up to eight (`more` in `src/spots.rs`): on the floor, where one can
  walk to from a Player Start, far from each other.
* Without navigation of its own, a scout goes over the map as the match begins.
* A picture beside the map is its picture in the menu: `maps/<name>.png`.
* The teams are Orange and Avocado, Fio's own colours: `#be4812` and `#a4ac48`, `TEAMS` in `src/lib.rs`. Maps and saved games call them
  `red` and `blue`; `orange` and `avocado` work as well.
* Capture the Flag needs the props `Red flag` and `Blue flag` (or `Orange flag` and `Avocado flag` or `Green flag`); without them it is a Team Deathmatch.
* The console does the same: `map MonsterTest with kit`.

If the screens of the arenas change, change them in `maps/kit.json` as well.

## From the editor

A game can be played from the editor, in the map that is open there: **Play with**, on the map's primary Player Start. Fio knows nothing about
any one game. A package offers itself with a data file, `game/data/own_maps.txt`. This one's:

```text
kit     kit
rules   match.txt
always  menu no
choice  mode Match: free Deathmatch, teams Team Deathmatch, flags Capture the Flag, flying Flying Deathmatch, flying_flags Flying CTF
number  bots Bots: 0 to 12, 7
named   DM_: mode free
named   CTF_: mode flags
named   CTF_Fortress: mode flying_flags
place   {"label": "Orange spawn", "type": "PlayerStart", "properties": {"team": "red"}}
```

| Line | What it says |
|---|---|
| `kit` | The map in `maps/` with what the game needs in a map. Without this line the package offers nothing |
| `rules` | The data file that gets what is chosen, each on a line at its end, for that Play only: `mode flags` |
| `always` | A line that it gets as well, whatever is chosen. `menu no` begins the match at once |
| `choice` | A rule, its name in the editor, and after the colon what it can be: a word and its name each. The first is the usual one |
| `number` | A rule, its name, from where to where it goes, and the usual number |
| `named` | How a map's name begins, and what is usual there. Such a map is played with this game without any setting. The longest beginning counts |
| `place` | A row of the game's own menu (called as the package is) in the right-click menu of the 2D views, on a map that is played with it: a thing that is ready to use when it is placed. `label` is the row. `type` is `prop_physics`, `Prop` or `PlayerStart`. `name` is what one is named (else as the row), `properties` what it has. Of the names in `only` a map has one: where it is there, it is selected and no other is placed |

* Up to 8 of `choice` and `number` together. A line that says nothing is told in the console.
* Fio puts the kit into the map as it is in the editor, as the console's `map <name> with kit` does with a file. A map that has all the kit's LogicStates by
  their names was made for the game, as an arena or a copy of one: it gets nothing of the kit.
* The menu here goes by the same file: `DM_Tower` in the player's `maps` folder is offered with 7 bots.

## An arena of one's own

A map with a primary Player Start, as many Player Starts as you like (**Team** makes one Orange's or Avocado's own: in a game with teams each side comes
back at its own, at one of **Anyone** only when somebody stands on all of those, and never at the other side's unless it has none),
Monsters for the bots, Props that are collected as supplies, the screens (copy the brushes `Clock`, `Status`,
`Board` and `Menu`, and the LogicStates `Match`, `Red knows` and `Blue knows`), navigation, a line in `game/data/arenas.txt`, and if you like a picture for the menu beside it (`maps/<name>.png`, 1600 by 900). With props called
`Orange flag` and `Avocado flag` it can be played for the flags: a Prop drawn as a sprite, 90 by 90, with
`assets/sprites/multiplayer/orange_flag_coin.png` (`avocado_flag_coin.png`) and the property `coin`, the colour of its edge (`[245, 232, 197]`).
It turns as every pickup does, its middle 50 above the floor. For the package to have it, one arena needs a LogicCommand
that says `map <name>`.

**For some matches only**: a LogicRelay called `Flags on` is triggered when a match for the flags begins, and one called
`Flags off` when any other does. Example: `Flags on` shows a fence and `Flags off` hides it.
A brush that is hidden stops nobody. Let them also open and shut the links of the navigation mesh that cross it.

**Seen from a LogicCamera**: place one high in a corner, aim it (hold Shift and drag from it) and tick **Show to spectators** and **Show when it ends**. Who
watches with **V** begins there, and everybody sees the arena from there behind the scores when the match is over. Of several
one is chosen; without one the match plays as ever. The arenas have one each, called `Overlook`. **Show when the map starts** is
better left off here: the menu opens at once, and would wait until that view is over.

For the flying modes it needs a second navigation mesh, for **Flying** monsters, with nodes up in the air as well as low over the floor;
and, if it is open to the sky, a lid: a brush over the walls with `tools/clip.jpg` on every face. It stops whoever flies, and no shots,
and is not seen in Play. The six arenas have both.

## To build it

    cargo test
    cargo build --release --target wasm32-unknown-unknown
    cp target/wasm32-unknown-unknown/release/multiplayer.wasm game/game.wasm

`game/game.wasm` is kept in Git, so that Fio's tests can play this without the WebAssembly target: build it again when
`src` or the SDK changes. (`cargo test -p fio-app multiplayer` plays it.) To leave the names of your own folders out of what
you give away, build with `RUSTFLAGS="--remap-path-prefix=$(cd ../..; pwd)=sdk"`.

## To train them

The numbers in `game/data/brain.txt` were first set by hand, then by play: bots with slightly other numbers play
matches against bots with those of now, and the numbers go towards those of the winners. Only the score counts. A bot sees and
hears no more while it is trained than in a match with you.

The trainer is a test of the app, in `app/fio-app/src/multiplayer_training.rs`. Use a release build:

```bash
cd app/fio-app
FIO_TRAIN=train FIO_TRAIN_OUT=/tmp/brain.txt cargo test --release -p fio-app --bin fio-app trains_the_bots -- --ignored --nocapture
```

| `FIO_TRAIN` | What it does |
|---|---|
| `train` | Looks for better numbers and writes them to `FIO_TRAIN_OUT` after each generation |
| `compare` | Plays the numbers in `FIO_TRAIN_WITH` against `brain.txt`, each match both ways round, and says by how much they are better in each arena, with how far that may be off |
| `practice` | Has the bots play every arena and writes what they have learned to `FIO_TRAIN_OUT`: `practice.json` |
| `still` | Tells of each time a bot stood still for 3 seconds with no enemy in view: where, and what it was at |

| Setting | |
|---|---|
| `FIO_TRAIN_TRIES`, `FIO_TRAIN_GENERATIONS` | How many tries in a generation (24), and how many generations (12) |
| `FIO_TRAIN_ROUNDS` | How often each arena is played (1). For `compare`, 12 or more |
| `FIO_TRAIN_SEED` | Other luck. Compare with a seed that was not trained with |
| `FIO_TRAIN_FROM` | Begin with (or compare against) the numbers in this file, not those in `brain.txt` |
| `FIO_TRAIN_STATE`, `FIO_TRAIN_MINUTES` | A file to go on from, written after each generation; begin no other generation after so many minutes |
| `FIO_TRAIN_FLYING` | Set to anything: the flying modes instead of those on foot |
| `FIO_TRAIN_WHERE` | Other places to play in, a map and a mode each: `DM_Retro free, CTF_Fortress flying_flags` |
| `FIO_TRAIN_ARENAS` | A folder with `maps` and `navigation` (and `assets`) of arenas that are not in the package |
| `FIO_TRAIN_MORE` | Set to anything: `practice` goes on from what they know already, not from nothing |
| `FIO_TRAIN_WATCH` | Set to anything: for `still`, the player only watches. Else they stand there and are killed now and then |
| `FIO_TRAIN_PLAYERS` | Matches at once (4) |
| `FIO_TRAIN_SECONDS` | How long a match is |

The numbers of now come from seven generations. In 60 new rounds (600 matches) they beat those set by hand in all five kinds of match:
by 0.084 +-0.012 altogether, where 0 is even and 1 is all to one side. Most in Team Deathmatch (0.14), least in Fortress for the flags (0.024).

The scores of `train` jump about, as each try plays only a few matches. Whether the numbers are better is what `compare` says.
