> Applies to Fio 4.0.

# Console commands

This page is the complete reference for every console command in Fio: what each does and what it accepts. Commands are typed into the [Debug Console](https://github.com/ViciousSquid/Fio/wiki/Debug-console), into the in-play command line, bound to a key with `bind`, or queued by map logic through a [`logic_command`](https://github.com/ViciousSquid/Fio/wiki/LogicCommand) entity.

Fio 4.0 runs every command name of Fio 3.6's console, and some of its own, marked *new in 4.0*.

Fio has no separate cvar system. Every setting reachable from the console is a command; a command that takes a value usually prints the current value when run with no argument.

## How a command line is parsed

1. The line is trimmed and split once on whitespace. The first word, lower-cased, is the command name; the rest is passed to the command as one string. There is no `;` chaining and no variable expansion; each command splits its own arguments.
2. While a [`pick`](#pick) has something selected, one of its words typed alone (`kill`, `unkill`, `clone`, `save`, `debug`, `open`, `close`, `fire`, `freeze`, `unfreeze`) is kept for the picked object instead of running as a command.
3. Command names are case-insensitive. **Entity names are case-sensitive** and must match exactly; brushes are searched before things.
4. A name that is not a command prints `Unknown command`.

A command that changes a running Play takes effect between two ticks.

### Commands from map logic

A [`logic_command`](https://github.com/ViciousSquid/Fio/wiki/LogicCommand) entity's `RunCommand` input queues a console command. Two rules apply to those:

* These names are refused, since they are for a person only: `bind`, `botbrains`, `botdebug`, `condump`, `monsterdebug`, `phys_mode`, `pick`, `play`, `quit`, `r_nativekiosk`, `r_quality`, `r_renderer`, `r_vsync`, `stop`, `vsync`.
* Commands that normally save a setting to `settings.ini` (`hudopacity`, `hudfade`, `fps`) apply it for the session only.

### Argument conventions

| Convention | Accepted by | Values |
| --- | --- | --- |
| Switch | `r_distancefog`, `physics`, `phys_sleep`, `hitboxes`, `reflections`, `debugsounds` | `on 1 true yes` / `off 0 false no`; no argument toggles |
| Colour, 0-255 integers | `tint`, `portal_color` | Three integers, each clamped to 0..255 |
| Colour, either form | `r_fogcolor`, `ambient` (three-value form) | Three numbers. If any is above 1.0 all three are treated as 0-255 and divided by 255; otherwise they are 0.0-1.0 |
| Colour, floats | `r_clearcolor` | Three floats, each clamped to 0.0..1.0 |

"Play only" below means the command prints `Command '<name>' can only be used in Play Mode.` in the editor.

## General

| Command | Arguments | Effect |
| --- | --- | --- |
| `help` | none | Prints every command with a line about it, in sections. |
| `play` | none | Starts Play, as the Play button does. Prints a note if Play is already running. User-only. |
| `stop` | none | Stops Play and returns to the editor. Prints a note if Play is not running. User-only. |
| `condump` | `[N]` | Writes the console history, or only its last `N` messages, as plain text to `logs/console.txt`. If that file exists the name becomes `console_1.txt`, `console_2.txt` and so on: a file is never overwritten. The history is the logger's buffer of the newest 1000 messages, without the `condump` line itself. User-only. |
| `clear` | none | Clears the console and its history. |
| `bind` | `<key> <command...>` | Binds a key to a console command line, kept in the `[KeyBindings]` section of `settings.ini`. If the key is already bound you are asked before it is replaced. On a Mac, `Ctrl` here is the Command key. User-only. |
| `bind` | none | Opens the dialog to bind a key: press the key, then type the command. |
| `fps` | none | Shows or hides the FPS counter. Saved as `[Display] show_fps`, unless run by map logic. |
| `map` | `<name>` | Opens `maps/<name>.json` (`.json` is added if missing). The file must be inside `maps/`; anything else is refused with `map: '<name>' is outside the maps folder`. In the editor the unsaved-changes question applies. In Play the world changes without leaving Play; a world that cannot be opened, or that has no PlayerStart, leaves you where you are and says why. |
| `map` | `<name> with <kit>` | *New in 4.0.* While a game package is played: one of your own maps, with what the game needs in it. The map is looked for in Fio's `maps` folder, then in your own maps folder; nowhere else. The kit is a map of the package that has only what its game needs: screens, LogicStates, bots. It stands round your map's Player Start, and no file is changed. The game goes on there, and saves work. Example: `map MonsterTest with kit` in Multiplayer. A map of yours that leads on to another keeps the kit. |
| `quit` | none | Closes Fio at once, without asking about unsaved changes. User-only. |
| `pos` | none | Shows the camera position over the 3D view, live. `pos` again hides it. In Play it is the player's view. |

`condump` writes to the `logs` folder beside `settings.ini`, or to the same folder name in the per-user data folder when the install folder is read-only.

A key is written as `F5`, `K` or `Ctrl+K`; anything else is refused with `bind: '<key>' is not a key`. The keys of the number pad (`Num+...`) cannot be bound. In Play a bound key runs its command, and wins over the same key's own job, except `F5`, which always stops Play.

## Entities

| Command | Aliases | Arguments | Effect |
| --- | --- | --- | --- |
| `list` | `entities`, `ents`, `ls` | none | Lists every brush (`name [Trigger\|Mover\|Door\|Brush]`) and every thing (`name (type=...)`). |
| `ent` | `info` | `<name>` | Brush: prints its first 20 keys and its I/O connections. Thing: prints every property. |
| `spawn` | | `prop <health\|sml_health\|ammo\|rockets\|gun1\|gun2\|gun3\|custom1\|custom2\|key> [value]` | Adds a collectible `prop_physics` at `[0, 0, 0]` named `Prop_<item>_<n>`, with collision off so it stays where it is spawned. `value` (default `25`) is stored as `collect_value`. `gun1`/`gun2`/`gun3`/`custom1`/`custom2` spawn that [item](https://github.com/ViciousSquid/Fio/wiki/Items)'s pickup (`collect_type = item`, sprite from the map's item definitions). |
| `spawn` | | `light` | Adds a Light at `[0, 100, 0]` named `Light_<n>`. |
| `spawn` | | `playerstart [name]` (also `player_start`, `start`) | Editor only. Places a PlayerStart on the floor ahead of the camera and selects it. |
| `spawn` | | `worldchanger` (or `levelchanger`) | Adds a WorldChanger at `[0, 40, 0]` named `WorldChanger_<n>` with `target_map = "Simple_Map_Test.json"`. |
| `delete` | `kill` | `<name>` | Removes one brush or thing. |
| `delete` | `kill` | `all <type>` | Removes every entity of a type, after a Yes/No confirmation dialog. The type is compared with punctuation and case removed, against a thing's class name or `properties.type`, or for brushes `trigger`/`mover`/`door` (from the `is_*` flags), `type` or `classname`. |
| `hide` | | `<name>` | Sets the authored `hidden` flag (a parked object of a [Big World](https://github.com/ViciousSquid/Fio/wiki/BigWorld-Plugin) map included). |
| `show` | | `<name>` | Clears `hidden`, same path as `hide`. |
| `tint` | | `<name> <R> <G> <B>` | Sets `tint` to `[R, G, B]` (0-255 integers) on a brush or a thing's properties. |
| `tint` | | `<name> clear` | Removes `tint`. |
| `setprop` | `set` | `<name> <key> <value...>` | Writes a property (brush dict key or thing property). The value is stored as text, except that `true`/`false` become booleans when the current value is a boolean or absent, and a number stays a number when the current value is one. Changing `active`, `portal_target` or `name` on a Portal brings its linked group into step. |
| `getprop` | `get` | `<name> <key>` | Prints the value, or `<not found>`. Takes exactly two words. |

An entity's UUID is accepted wherever a command takes an entity's `<name>`. When two share a name, the UUID says which.

`spawn`, `delete`, `setprop`, `connect`, `disconnect` and the `portal_*` editing commands are undo steps in the editor.

### each

*New in 4.0.* `each <type or tag> <command>` runs a command on every entity of a type (`monster`, `light`, `door`, `prop_physics`…), with a tag colour (`red`, `blue`…), or on every `player`. Leave the entity's name out of the command: `each` puts it in.

```text
each monster setprop team 2
each red hide
each player give ammo 50
```

It runs `setprop`, `getprop`, `hide`, `show`, `tint`, `ent`, `fire`, `send`, `trigger`, `toggle`, `connect`, `disconnect`, `monster_kill`, `monster_revive`, `setpos`, `angle`, `walkto`, `give`, `take`, `hurt`, `push`, `respawn`, `clone`, `speed`, `firing`, `trail`, `above`, `glow`, `overlay`, `voice` and `gib`. In the editor all of it is one undo step. It answers with one line: how many it ran on, and how many could not.

## I/O

| Command | Aliases | Arguments | Effect |
| --- | --- | --- | --- |
| `fire` | `ent_fire` | `<name> <input> [parameter...]` | Fires an **input** on an entity. In Play the input reaches exactly the entity found, by its UUID, as a connection would. In the editor it reports that inputs require Play Mode. |
| `send` | | `<name> <input> [parameter...]` | Sends an input by name only, to everything of that name. It does nothing outside Play. |
| `trigger` | | `<name>` | A door or mover brush receives `Toggle` (Play only; nothing is dispatched in the editor); anything else receives `Trigger` (via `fire`). |
| `toggle` | | `<name>` | Equivalent to `send <name> Toggle`. |
| `outputs` | | `<name>` | Lists the outputs registered for the entity's I/O type. |
| `inputs` | | `<name>` | Lists the inputs registered for the entity's I/O type. |
| `connect` | | `<source> <output> <target> <input> [delay] [parameter...]` | Adds a connection to the source. `delay` is seconds (default `0`; a non-number is an error). The target's UUID is recorded when the target exists; a missing target only warns. `fire_once` is always false. |
| `disconnect` | | `<source> [output] [target] [input]` | Removes the source's connections that match every filter supplied (case-insensitive). With no filter, removes all of them. |
| `list_connections` | `connections` | none | Prints every connection in the world as `source.Output → target.Input` and a total. Any argument is ignored. |

## Dice and random numbers

*New in 4.0.* See [LogicDice](https://github.com/ViciousSquid/Fio/wiki/LogicDice) for how dice are written and everything a roll can be told.

| Command | Aliases | Arguments | Effect |
| --- | --- | --- | --- |
| `dice` | `diceroll` | `[2d6+3 [target] [advantage\|disadvantage]] [silent\|text\|console\|window [view\|NAME]] [scale N] [size WxH] [speed N] [hold S] [times N] [for WORDS] [seed N]` | Rolls dice and shows them where it is told. Alone, it opens the **Dice** window |
| `dice odds` | | `<dice> [target]` | The range, the average and how likely the target is |
| `dice results` / `dice clear` | | none | Lists the last 50 rolls / forgets them |
| `dice help` | | none | All of this, in the console |
| `random` | | `[low high]` | A random number, 1 to 100 unless told otherwise; whole if both ends are |
| `seed` | | `[number\|word\|new]` | Says or sets what random numbers come from |

## Monsters and AI

| Command | Aliases | Arguments | Effect |
| --- | --- | --- | --- |
| `monster_kill` | `kill_monster` | `<name>` | Sets `health = 0` and `dead = True` on a Monster and, in Play, fires its `OnDeath` output. |
| `monster_revive` | | `<name>` | The old name of [`respawn`](#game-commands): brings a Monster back where it fell. |
| `monster_revive_all` | | none | The same for every Monster in the world. `each monster respawn` brings them back where they began. |
| `debugsounds` | | `[on\|off]` | Draws each noise in Play (gunfire, explosion, splash, portal) as a fading disc on the floor, as far as monsters can hear it and cut by walls. No argument toggles. |
| `pick` | | none | Play only. See [pick](#pick). User-only. |
| `notarget` | | none | Play only. Monsters ignore the player. They still fight each other, if they are of different teams. |
| `walkto` | | `<monster> <place>` | *New in 4.0.* Play only. Wakes a Monster and walks it to a place: an entity (name or UUID), `!player`, or `<x> <y> <z>`. With no place it stays where it is. See [Monster](https://github.com/ViciousSquid/Fio/wiki/Monster#walking-to-a-place). |

### pick

`pick` pauses the world and waits for a click in the 3D view. Click a monster, a door, a mover or a physics Prop: it is selected, and its name and UUID are shown in the view. Type one or more of its words with no arguments; they happen, in order, when the console closes.

| Target | Words |
| --- | --- |
| Monster | `kill`, `unkill`, `clone`, `debug`: opens the Monster Debug window on it |
| Door | `open`, `close` |
| Mover | `fire` |
| Physics Prop | `freeze`, `unfreeze`, `clone`, `save` |

A frozen body stays where it is and cannot be carried. Clicking another target selects it instead. `pick` again, **Esc**, or a click on empty space ends the pick and the world goes on.

`clone` puts a copy, with a UUID of its own, 32 units away; it is gone when Play stops. `save` keeps where the Prop is now as its place in the map, which then has unsaved changes. Point at something and the view names it; once it is picked, its connections are drawn over the view, orange going out and blue coming in.

## Player and play session

| Command | Aliases | Arguments | Effect |
| --- | --- | --- | --- |
| `god` | | none | Play only. Toggles invincibility; turning it on turns `buddha` off. |
| `buddha` | | none | Play only. Health cannot drop below 2; turning it on turns `god` off. |
| `nav_record` | | `[mesh \| patrol \| pause \| resume \| undo \| node \| stop]` | Play only. Records navigation as you walk: a mesh for monsters, or a patrol's stops. `undo` takes back the last stretch, `node` leaves a node where you stand, `stop` finishes. Only you can run it, never a map. |
| `nav_show` | | `[on \| off \| toggle \| next \| prev \| all \| patrols \| movers \| <mesh>]` | Play from the editor only. Shows the map's navigation over the game, as `N`, `[` and `]` do. Only you can run it, never a map. |
| `noclip` | | none | Play only. Switches the player's collision and gravity off and on, to fly through the world: W goes where you look, Space up and C down. It prints `Noclip: OFF` when you can fly and `ON` when physics is back on. |
| `physics` | | `[on\|off]` | Play only. Sets the same thing by name: `on` walks, `off` flies. No argument toggles. |
| `setpos` | `teleport` | `<x> <y> <z>` | Play only. Moves the player to a finite world position, zeroes velocity and tells the portal runtime the player teleported. |
| `setpos` | `teleport` | `<name> <place>` | *New in 4.0.* Play only. Moves any entity but a brush, to another entity (name or UUID), `!player` or `<x> <y> <z>`. `!player` as the name is the player. Stop puts everything back. |
| `cam` | `camera` | `[1\|2\|3] [seconds]` | Play's camera: `1` first person, `2` third person (*new in 4.0*), `3` overhead; alone, the next one. The time comes after the camera (`cam 3 0.5`; default `1` second, `0` at once). A lone number that is none of the three is a time: `cam 0` steps to the next camera at once. The names of 3.6 still work: `overhead top topdown top-down td down`, `fp first firstperson first-person fps person`. See [Camera](https://github.com/ViciousSquid/Fio/wiki/Camera). |
| `ss` | | none | Play only. Turns split-screen on or off, as **F9** does. See [Split-Screen](https://github.com/ViciousSquid/Fio/wiki/Split‐Screen). |
| `screenshot` | | none | *New in 4.0.* Saves what the view shows as a JPEG, without the console over it. The console prints the full path as a link that opens the picture. User-only. |
| `monsterdebug` | | `[on\|off]` | Opens or closes the Monster Debug window: overview, inspector, perception, combat and patrol. **F7** in Play. User-only. |
| `botbrains` | | | Opens or closes [Bot Brains](https://github.com/ViciousSquid/Fio/wiki/Bots#look-inside-bot-brains): what a game's bots have learned. User-only. |
| `botdebug` | | `[on\|off]` | Opens or closes [Bot Debug](https://github.com/ViciousSquid/Fio/wiki/Bots#bot-debug): the decisions of every bot, and of every Monster in a map without bots. User-only. |
| `message` | | `"text"` | Play only. Shows a transient message on the first play-view message line. |
| `message2` | | `"text"` | Play only. The same on the second line. |
| `message3` | | `"text"` | Play only. The same on the third line, drawn in the Rushford font. |
| `tip` | | `"[KEY] words"` | Play only. Shows a key tip: the key's cap with the words beside it. |

`message`, `message2` and `message3` strip one pair of matching outer quotes, truncate the text to 50 characters, and show it for 7 seconds with a 1-second fade at each end. Each line has its own FIFO queue: a message that arrives while that line is busy is shown after the current one finishes.

## Game commands

*New in 4.0.* Made for map logic: a [`logic_command`](https://github.com/ViciousSquid/Fio/wiki/LogicCommand) runs them as well as the console does.

`<who>` is an entity's name or UUID, `!player` (`!player2` for the second) or, from a wire, `!activator`. A `<place>` is any of those or `<x> <y> <z>`. All but `respawn`, `clone` and `each` are Play only, and Stop puts everything back.

| Command | Aliases | Arguments | Effect |
| --- | --- | --- | --- |
| `give` | | `<who> <what> [amount]` | See [give and hurt](#give-and-hurt). |
| `take` | | `<who> <what> [amount]` | See [take](#take). |
| `hurt` | | `<who> <amount> [by <whom>] [with <kind>]` | See [give and hurt](#give-and-hurt). |
| `push` | | `<who> <way> <speed>` | See [push](#push). |
| `angle` | | `[who] <degrees>`, or `[who] <entity>` | Turns the player that far to the right (a negative number: left), or to face an entity, given by name, UUID or `!player`. With `<who>` (name or UUID) it turns that entity: a Monster, PlayerStart, Prop, model or Portal. To set a Monster's heading outright, use `setprop <name> angle <degrees>`. |
| `respawn` | `monster_revive` | `<who> [place]` | Brings back the player, a Monster or a Prop, at the place or, with none, where it began. The player comes back with full health, no armour and everything carried, and faces the way a PlayerStart does. `respawn !player !spectator` puts them at a [camera for spectators](https://github.com/ViciousSquid/Fio/wiki/Logic-Entities#a-camera-that-stands-still), if the map has one. A Monster gets back the health, ammo and items it began with, is shown, and fires `OnRespawn`. In the editor it makes a dead Monster alive again where it is. |
| `clone` | | `<name> [place]` | Makes another of an entity, at the place or 32 units beside the original, with a name (`Goblin (copy)`) and always a UUID of its own. In the editor it is the editor's own Clone, for brushes too, and one undo step. In Play the copy is as the original began this Play, wires included, is shown even when the original is hidden, and is gone at Stop; brushes are not cloned in Play. For a wire that tells you the new UUID, use a Spawner. |
| `speed` | | `<world\|sky\|who> <times>` | See [speed](#speed). |
| `firing` | | `<who> <times>` | See [firing](#firing-trail-and-above). |
| `trail` | | `<who> [on\|off]` | See [trail](#firing-trail-and-above). |
| `above` | | `<who> [picture] [\| picture]` | See [above](#firing-trail-and-above). |
| `glow` | | `<who> [red green blue]` | See [glow](#firing-trail-and-above). |
| `arrive` | | `<who or place> [red green blue]` | See [arrive](#firing-trail-and-above). |
| `overlay` | | `<who> [red green blue]` | See [overlay](#firing-trail-and-above). |
| `voice` | | `<who> [sound]` | See [voice](#firing-trail-and-above). |
| `gib` | | `<who> [by <whom>]` | See [gib](#gib). |
| `alert_marks` | | `on` or `off` | In Play: whether ! and ? show over the heads of Monsters. Example: `alert_marks off`. |
| `damage_numbers` | | `on` or `off` | In Play: shows over whoever is hit what it cost them, the newest on top. Example: `damage_numbers on`. |
| `deathcam` | | `<killer> [\| what is said [\| who is dead]]`, or `off [\| who]` | In Play: the camera of the first player, or of the one named (`!player2`), follows this Monster and the mouse turns it, as for a player it has killed. Example: `deathcam Gooch \| Killed by Gooch with Pistol`. |
| `spectate` | | `<who> ... [\| more]`, or `off` | In Play: left click watches the next of these Monsters and right click the one before, with their health and ammunition on the HUD; Space goes from their eyes to behind them to free flight. What stands after the bar is shown with the controls: `spectate Rook Fern \| V: join`. |
| `always_run` | | `[on\|off]` | In Play: players run, and walk with Shift held. Off when Play begins; Multiplayer switches it on. |
| `music` | | `[file] [0 to 1]` | Plays music of `assets/music` over and over, everywhere, until it is another. `music "Track 01.ogg" 0.4` is heard at 40 % of the Music volume. Without a file the music comes to its end. If `Track 01 Intro.ogg` and `Track 01 Ending.ogg` lie beside it, the intro is heard once at first and the ending once at last. Save games do not keep it. |
| `sound` | | `<file> [place]` | Plays a sound once, as a Speaker would, with no Speaker: at the place, heard up to 512 units away, or everywhere. The file is one in `assets/sounds` (`hit.mp3`) or `assets/music` (`music/theme.ogg`); put it in quotes if its name has blanks. `{options.announcer}` in its name is `male` or `female`, as the player has it in Settings. For a loop, or a sound to be stopped again, use a [Speaker](https://github.com/ViciousSquid/Fio/wiki/Speaker). A `.fiopak` takes the sounds its commands name. |
| `pause` | | `[on\|off]` | Opens or closes the pause menu, as **Esc** does. The world stands still behind it, so no timer or wire can close it again. |
| `quitgame` | | none | Asks the player whether to quit the game, with the question the pause menu's Quit asks. Yes stops Play and leaves kiosk mode; Fio closes only if it was started for the game alone (**Start Multiplayer**, or a double-clicked `.fiopak`). After a No a map or a game cannot ask again for 10 seconds. |
| `each` | | `<type or tag> <command>` | See [each](#each). |

### give and hurt

`<who>` is `!player` (`!player2` for the second), or a Monster's name or UUID.

| `<what>` | The player | A Monster |
| --- | --- | --- |
| `health`, `ammo` | The amount (default `25`), health up to 100 | The same, up to what it began with. Ammo needs its **Limited ammo** |
| `sml_health` | The amount (default `5`), health up to 120; over 100 it counts down | Not given: it picks it up where it lies |
| `rockets` | The amount (default `25`), for the rocket launcher | The same, up to 20. It needs its **Limited ammo** |
| `armour` | The amount (default `25`), up to 100 | An item of that name |
| `key <name>` | The key | The key, in its inventory |
| `gun1`, `gun2`, `gun3`, `custom1`, `custom2` | That item, as if picked up | That item, in its inventory |
| any other word | Refused | An item of that name; the amount is how many (default `1`) |

A Monster takes items only with its inventory on, and fires `OnItemGiven`.

`hurt` goes by the game's own rules: the player's armour takes its share and `god` still protects; a Monster fires `OnDamaged` and, at 0, `OnDeath`, and blames nobody unless told whom; an explosive Prop catches fire or goes off. A negative amount heals.

`by` says who did it, as if they had struck: the victim turns on them, `OnDeath` names them, and nobody else is blamed. `with` says how: `bullet`, `melee`, `projectile`, `explosion`, `impact`, `fall`, `crush`, `trigger`, `fluid` or `command`. So a wire or a game's own code can make a sword or a spell: `hurt Goblin 20 by !player with melee`.

```text
Shop.OnGuiPress      → Cmd.RunCommand   (parameter: "give !player key Vault")
PoisonPool.OnTrigger → Cmd.RunCommand   (parameter: "hurt !activator 10")
```

### take

`take <who> <what> [amount]` is `give` the other way round. The amount may be `all`; without one it is 25 `ammo` or `armour`, or one item.

- From the player: `ammo`, `rockets`, `armour`, `key <name>`, a weapon (`gun1`…) or `all`, which is every weapon, key, shot and armour. The next weapon comes to hand. Health is `hurt`'s.
- From a Monster: any item it carries (`rockets` is one), `ammo` with its **Limited ammo**, or `all`. It fires `OnItemTaken`.
- When there is too little, nothing is taken and a Monster fires `OnItemMissing`.

### push

`<who>` is `!player`, a Monster or a Prop with physics. `<way>` is `up`, `down`, `forward`, `back`, `left` or `right` (the last four go by the way it faces), or a place to be pushed towards: a name, a UUID, `!player` or `<x> <y> <z>`. The speed is in units a second, at most 5000, and is added to its own; below 0 it is pushed away.

A Prop takes the same speed whatever it weighs, and tumbles on by Soma's rules. A Monster is only pushed along the ground.

```text
JumpPad.OnTrigger   → Cmd.RunCommand   (parameter: "push !activator up 600")
BoostPad.OnTrigger  → Cmd.RunCommand   (parameter: "push !activator forward 800")
Bumper.OnTrigger    → Cmd.RunCommand   (parameter: "push !activator Bumper -500")
Shrine.OnGuiPress   → Cmd.RunCommand   (parameter: "take !player key Vault")
Start.OnPlayerDeath → Cmd.RunCommand   (parameter: "respawn !player Temple")
```

### speed

`1` is as usual, `0.5` half as fast, `2` twice.

| `<what>` | Range | Effect |
| --- | --- | --- |
| `world` | 0.05..8 | Everything: players, monsters, bodies, doors, timers, day and night |
| `sky` | 0..10000 | Day and night alone (the map's sky cycle), as `skycycle speed` |
| `!player` | 0..8 | How fast that player walks and swims; `0` roots them to the spot |
| a Monster | 0..8 | How fast it walks or flies; it shoots as often as ever ([firing](#firing-trail-and-above) changes that) |

Movers and doors have a speed of their own: `setprop <name> speed <units a second>`. Save games keep all of them.

```text
Haste.OnCollected  → Cmd.RunCommand   (parameter: "speed !activator 1.5")
Haste.OnCollected  → Cmd.RunCommand   (parameter: "speed !activator 1", delay 10)
Bed.OnGuiPress     → Cmd.RunCommand   (parameter: "speed sky 100")
Slow.OnTrigger     → Cmd.RunCommand   (parameter: "each monster speed 0.5")
Flag.OnCollected   → Cmd.RunCommand   (parameter: "sound flag.wav Base")
```

### firing, trail and above

*New in 4.0.* More for a power-up, for a player or a Monster. Save games keep them.

| Command | Example | Effect |
| --- | --- | --- |
| `firing <who> <times>` | `firing !player 2` | How fast they shoot: 0.05 to 8, `1` as usual. A weapon that has no wait between shots, like the pistol, shoots twice for each click at `2` |
| `trail <who> [on\|off]` | `trail Goblin` | The waves in the air that flying monsters leave behind them, for somebody who walks too |
| `above <who> [picture]` | `above !player assets/sprites/health.png` | A picture over their head. Without a picture: nothing |
| `glow <who> [red green blue]` | `glow !player 255 31 26` | They give off light in that colour, 0 to 255 each. Without a colour: no more. A pickup shines too, if you give it the property `glow` with three such numbers; its light is out while it is away |
| `arrive <who> [red green blue]` | `arrive Goblin 255 125 8` | The spawn effect: for 2.3 seconds rings of light, fire and stones rise round them from the floor and light up what is near, while they fade in. Without a colour it is white. `x y z` works as well, for the light and fire alone. A Player Start plays it by itself |
| `overlay <who> [red green blue]` | `overlay !player 255 72 20` | Something in that colour writhes round the edges of their screen, and the middle stays clear. It comes in 1 second. Without a colour it goes in 2. Give it to a monster, and whoever spectates it sees it |
| `voice <who> [sound]` | `voice Goblin engine-room.wav` | A sound goes along with them, over and over. Without a sound it comes to its end. Save games do not keep it |

A sound that is played over and over can have a beginning and an end of its own. Mark the part that repeats as a **loop** in a sound editor and save it as WAV. Fio plays the beginning once, repeats the marked part, and plays the rest when the sound is stopped. A looping Speaker does the same.

Pictures called by a number, `9.png` in the same folder as `10.png`, are loaded one ahead, so a countdown does not flicker.

A player can also hold a "key" that is only a picture: `give !player key assets/sprites/health.png` shows it on the HUD where keys are, and `take !player key assets/sprites/health.png` takes it away.

### gib

*New in 4.0.* `gib <who> [by <whom>]` blows a dead player or Monster to pieces: they fly, there is a lot of blood, the view shakes and no body is left. `by !player` shakes that player's view wherever they are. Whoever comes back to life is whole again. With `gore` at 0 only the view shakes.

Example, for a boss that bursts when it dies:

```
Boss.OnDeath  → Cmd.RunCommand   (parameter: "gib Boss", delay 0.1)
```

## Physics (dynamic bodies)

All are Play only and act on the session's physics, Soma; see [Physics](https://github.com/ViciousSquid/Fio/wiki/Physics). The value commands require an argument, clamp it to the range shown and wake every body.

| Command | Arguments | Range | Default | Effect |
| --- | --- | --- | --- | --- |
| `phys_gravity` | `<units/s²>` | -5000..5000 | -800 | Global gravity; `0` disables it. |
| `phys_timescale` | `<multiplier>` | 0..4 | 1 | Simulation speed; `0` pauses bodies. |
| `phys_friction` | `<multiplier>` | 0..4 | 1 | Scales authored friction. |
| `phys_damping` | `<multiplier>` | 0..4 | 1 | Scales authored damping. |
| `phys_sleep` | `[on\|off]` | | on | Automatic body sleeping; no argument toggles. |
| `phys_info` (alias `phys`) | none | | | Prints the five values above. |
| `phys_reset` | none | | | Restores the defaults above. |

## HUD

| Command | Aliases | Arguments | Effect |
| --- | --- | --- | --- |
| `hudstyle` | `hudtext` | `0\|1\|2\|3\|4 [font]` | Selects the HUD style for the session: `0` hidden, `1` Rushford, `2` O.K. Retro, `3` HornetDisplay, `4` LCD/custom. A font family name is accepted only with style `4`. No argument prints the current style. Not saved. |
| `hudopacity` | | `0..100` | HUD opacity in percent. No argument prints it. Saved as `[Display] hudopacity`. |
| `hudfade` | | `0\|1` | Disables or enables the damage-driven health fade. No argument prints it. Saved as `[Display] hudfade`. |

## Save games

Saves live in `saves/` in Fio's folder (or your user folder, when that cannot be written) with the extension `.fiosave`. A save name is reduced to its base name (no directories) and the extension is added if missing; with no name the slot is `quicksave`. See [Save Games](https://github.com/ViciousSquid/Fio/wiki/Save-Games).

| Command | Aliases | Arguments | Effect |
| --- | --- | --- | --- |
| `save` | `savegame` | `[name]` | Play only. Writes the session, using the mode in `[Settings] save_mode` (`full`, `delta` or `both`). |
| `load` | `loadgame` | `[name]` | In Play, applies the save to the running session. From the editor, opens the save's map (looked up by base name in `maps/` only), enters Play, then applies it. A delta save made on a different base map prompts before being force-applied. |
| `quicksave` | `qs` | none | `save quicksave`. |
| `quickload` | `ql` | none | `load quicksave`. |
| `saves` | `listsaves` | none | Lists the `.fiosave` files with their map and save time. |

## Rendering

| Command | Aliases | Arguments | Effect |
| --- | --- | --- | --- |
| `r_list` | | none | Prints the level of quality and the current shadow, water, view distance, fog and ambient settings. |
| `r_info` | | none | Identical to `r_list`. |
| `r_quality` | | `[auto\|low\|medium\|high\|ultra]` | *New in 4.0.* How much is drawn. `low` is the least there is, for the weakest graphics; `auto` is what suits this computer. Saved as `[Renderer] quality`. With no argument tells the level. User-only. Example: `r_quality low`. |
| `r_renderer` | | none | *4.0:* There is one renderer; how much it draws is `r_quality`. |
| `r_parallax` | | `[scale]` | *New in 4.0.* Full lighting: the depth of parallax mapping, times each texture's own (`0` off, `1` the default, at most `4`). Saved as `[Renderer] parallax`. |
| `r_lodbias` | `image_lodbias` | `[bias]` | *New in 4.0.* Full lighting: texture sharpness, -16 to 16; negative is sharper, positive blurrier. Saved as `[Renderer] lodbias`. |
| `r_presentation` | | `[reset]` | Prints the frame timings of Fio's window. `reset` clears them. |
| `r_nativekiosk` | | `[on\|off\|toggle]` | Keeps the `[Kiosk] native_surface` setting of 3.6 and changes nothing else: 4.0 always presents straight to its window. User-only. See [Native Kiosk Presentation](https://github.com/ViciousSquid/Fio/wiki/Native-Kiosk-Presentation). |
| `phys_mode` | | `[off\|soma]` | Physics for Play, from the next Play: the Settings window's **Physics**. No argument says which. User-only. |
| `r_shadows` | `shadows` | none | Switches shadows off and on for the session. |
| `r_waterquality` | `waterquality` | `[cheap\|expensive]` | Session-only cap over each water brush's own High quality flag: `cheap` forces every water brush onto the cheap path, `expensive` lets each brush decide. No argument toggles. Never saved. |
| `r_vsync` | `vsync` | none | Switches V-Sync over, at once, and saves it as `[Display] vsync`. User-only. |
| `r_clearcolor` | | `<r> <g> <b>` | Sets the background colour; three floats in 0.0..1.0. |

### View distance, fog and ambient light

They change what is drawn, not what is loaded or simulated. None of them is saved with the map or in `settings.ini`; a map sets them at run time by firing them from a `logic_command`.

| Command | Aliases | Arguments | Effect |
| --- | --- | --- | --- |
| `r_viewdistance` | `viewdistance`, `r_culldistance`, `culldistance`, `r_cullfogdist`, `cullfogdist`, `r_cullfogdistance`, `cullfogdistance`, `farplane` | `[units]` | Sets how far you can see: the same setting as **Cull Dist** on the bottom bar. *In 4.0* it is a true distance: nothing past it is drawn at any angle, in the editor and in Play. In a Big World map the activation radius limits it in Play. Clamped to 500..20000 (default 4096); a clamped request prints a warning. No argument prints the distance and the fog band. |
| `r_distancefog` | `distancefog` | `[on\|off]` | Enables or disables far-plane fog (default on). No argument toggles. Turning it off warns that geometry will pop at the far plane. |
| `r_fogdistance` | `fogdistance`, `fogdist` | `<start> <end>` \| `<end>` \| `auto` | Pins where fog starts and where it becomes opaque. One number sets only the end. `auto` un-pins both. No argument prints the band. |
| `r_fogstart` | `fogstart` | `<units>` \| `auto` | Pins or un-pins the fog start. |
| `r_fogend` | `fogend` | `<units>` \| `auto` | Pins or un-pins the fog end. |
| `r_fogdensity` | `fogdensity` | `[value]` | `0` (default) is a linear ramp from start to end; a positive value adds an exponential-squared curve, `1 - exp(-(density * (dist - start))²)`, and the larger of the two is used. |
| `skycycle` | `r_skycycle` | `[speed <x> \| stage <n> \| seek <seconds> \| hold \| go \| restart]` | Play only. The map's [sky cycle](https://github.com/ViciousSquid/Fio/wiki/HD-Sky-and-Daylight), its day and night: how fast it runs (0..10000), a jump to a stage or a time, stand still, go on, or from the start at the usual speed. No argument prints where it is. |
| `r_wireframe` | `wireframe` | `[on\|off]` | toggles | Sets **View > Display** to Wireframe (a box on the bottom bar in 3.6), and back to what it was. |
| `r_fogcolor` | `fogcolor`, `r_fogcolour`, `fogcolour` | `[<r> <g> <b>]` | Fog colour, which is also the background past the far plane. Default `(0.10, 0.10, 0.15)`. |
| `ambient` | `r_ambient` | `<level>` \| `<r> <g> <b>` \| `off` \| `default` | World-wide omnidirectional light added on top of each shader's own ambient; no entity is created. A single number is a grey level (a value above 1 is read as 0-255). `off` or `none` sets it to zero. *New in 4.0:* it goes before the map's own ([Player Start](https://github.com/ViciousSquid/Fio/wiki/Player-Start#picture)); `default` gives that back. No argument prints it. |
| `r_brightness` | `brightness` | `<0 to 3>` \| `default` | *New in 4.0.* How bright the picture is, in place of the map's own **Brightness**; 1 is as it was made. `off` or `default` gives the map's own back. No argument prints it. Example: `r_brightness 1.3`. |
| `r_exposure` | `exposure` | `<-4 to 4>` \| `default` | *New in 4.0.* Full lighting: how much light the camera takes in, in place of the map's own **Exposure**; 1 is twice as much, -1 half as much. `off` or `default` gives the map's own back. No argument prints it. Example: `r_exposure 0.5`. |
| `r_contrast` | `contrast` | `<0.5 to 2>` \| `default` | *New in 4.0.* Full lighting: how far light and dark are apart, in place of the map's own **Contrast**. `off` or `default` gives the map's own back. No argument prints it. Example: `r_contrast 1.25`. |

How the fog band is worked out: an un-pinned start is 60% of the view distance and an un-pinned end is 92%. The end is clamped to at most 98% of the view distance, and the start is kept at least 1 unit below the end. `r_fogdistance` and `r_fogend` print a warning when the requested end had to be pulled back.

## Debug overlays

| Command | Aliases | Arguments | Effect |
| --- | --- | --- | --- |
| `sg` | | none | Play only. Toggles the [spatial grid](https://github.com/ViciousSquid/Fio/wiki/Spatial-Grid) overlay. |
| `showcollision` | `collisionvis`, `collision`, `collisions` | `[on\|all\|off\|mesh\|aabb\|toggle]` | Draws the models' and entities' collision: `on` or `all` shows both kinds, `mesh` shows mesh collision triangles, `aabb` shows AABB boxes, `off` hides them. `toggle` or no argument cycles `off → all → mesh → aabb`. AABB boxes are yellow and mesh triangles cyan. Works in the editor and in Play. |
| `hitboxes` | | `[on\|off\|toggle]` | Play only. Outlines every shootable monster's actual hit sphere (what player shots and melee test) in pink. |
| `reflections` | | `[on\|off\|toggle]` | Turns every screen-space reflection (water, wet [decals](https://github.com/ViciousSquid/Fio/wiki/Decals), *in 4.0* also every shiny surface in full lighting) on or off. On, they still fade with distance. Works in the editor and in Play. |
| `playershadows` | | `[on\|off\|toggle]` | *New in 4.0.* Players and monsters throw their own shape as a shadow, away from each lamp near them. The 12 nearest to you throw one, up to 1,800 units away; the others throw none. Off by default. Works in the editor and in Play, and is saved: `playershadows = True` under `[Renderer]` in `settings.ini`. Example: `playershadows` switches it. |
| `antialiasing` | `aa` | `[0\|1\|2\|4\|8\|default]` | *New in 4.0.* Smooth edges: `0` none, `1` an edge filter, `2`, `4` or `8` that many samples a pixel. `default` goes by the [quality](https://github.com/ViciousSquid/Fio/wiki/Renderer). Saved as `[Renderer] antialiasing`. |
| `radiosity` | | `[1\|0]` | *New in 4.0.* Full lighting, under a sky: daylight bounces off what it falls on and lights what is beside it. Off as Fio starts, unless the map has it on. |
| `decalfade` | | `[distance]` | How far from the camera wet decals reflect: fully to two thirds of the distance, fading to none at it. `0` turns decal reflections off. Default 1536. No argument prints the current value. |
| `achievements` | | `[clear]` | *New in 4.0.* Lists the achievements the player has in this map or game ([Goals](https://github.com/ViciousSquid/Fio/wiki/Goals-and-Receptacles)). `clear` forgets them, so that each can be given again. |
| `missing` | | `[clear]` | Lists every file asked for this session and not found: kind, path, what wanted it and how often. `missing clear` forgets them, so each is reported again. See [Missing Files](https://github.com/ViciousSquid/Fio/wiki/Missing-Files). |

## Portals

All portal commands address a [Portal](https://github.com/ViciousSquid/Fio/wiki/Portal) entity by its `name`.

| Command | Arguments | Effect |
| --- | --- | --- |
| `portal_list` | none | Lists every portal: name, `portal_target`, active state, position and rim colour. |
| `portal_create` | `<name1> <name2> [x y z]` | Creates two portals linked to each other, both active, 64 units either side of the position on X. Without a position the 3D camera position is used. |
| `portal_link` | `<name> <target>` | Sets `portal_target` and re-syncs the linked group. The target need not exist yet. |
| `portal_color` | `<name> <R> <G> <B>` | Sets the rim `color` (0-255 integers) on every portal with that name. |
| `portal_enable` | `<name>` | Activates the portal and its linked group, as the `Enable` input does. |
| `portal_disable` | `<name>` | Deactivates the portal and its linked group. |
| `portal_delete` | `<name> [and_pair]` | Removes the portal; with the literal word `and_pair` also removes the portal named by its `portal_target`. |

## Commands of 3.6 that are gone

`addbot`, `removebot`, `fraglimit` and `dflaglight` belonged to the [Deathmatch Plugin](https://github.com/ViciousSquid/Fio/wiki/Deathmatch-Plugin) of Fio 3.6. In [Multiplayer](https://github.com/ViciousSquid/Fio/wiki/Multiplayer) you add and remove bots from the menu over a match. `spectate` is another command now, [see above](#game-commands).

## Names that are not commands

`r_fog`, `r_water`, `r_glass`, `r_lighting`, `r_deferred` and `fog`, `water`, `glass`, `lighting`, `deferred` are not commands. Typing one prints the unknown-command message. *In 4.0* `r_fogvolumetric` and `toolbarzoom` are not commands either: volumetric fog is a setting of each [fog brush](https://github.com/ViciousSquid/Fio/wiki/Fog).

## Extending and testing

* The list of commands is `ACCEPTED`, and the words of `help` are `HELP_SECTIONS`, both in `app/fio-app/src/console.rs`. What map logic must not run goes in `USER_ONLY`.
* The commands themselves are in `console_cmds.rs`, `console_each.rs` (the game commands), `console_io.rs`, `console_view.rs`, `console_tools.rs` and `savegame_ui.rs` in the same folder.
* A test fails when a command is missing from `help` or from this page.
* Tests: `console_tests.rs`, `console_ui_tests.rs`, and those in `console.rs`.
