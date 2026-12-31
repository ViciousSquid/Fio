> Applies to Fio 4.0.

# Player Start

A **Player Start** (`type: "playerstart"`) is where the player spawns when Play begins or a world is entered. A world needs at least one: with none, Play is refused with a "No Player Start" message and the editor stays as it was. Place one with 2D view right-click on empty space → **PlayerStart**. In the editor it is drawn as a clear, player-sized menu stand with a person on it (`assets/models/menu_stand.obj`), never in Play. A Prop may stand on the same stand with a picture of its own (see [Props](https://github.com/ViciousSquid/Fio/wiki/Props)).

## Properties

| Key | Type | Default | Meaning |
| --- | --- | --- | --- |
| `name` | string | generated | Identifier. A [WorldChanger](https://github.com/ViciousSquid/Fio/wiki/LevelChanger)'s `destination_spawn` refers to it. |
| `angle` | float (degrees) | `0.0` | Direction the player faces on spawning. |
| `primary` | bool | `false` | The start Play begins at. Exactly one start per world is primary. |
| `team` | string | absent | *New in 4.0.* **Team**: whose start it is in a game with sides: `red` is Orange, `blue` is Avocado (`orange` and `avocado` work as well; see [below](#teams)). Absent: anybody's. |
| `creation_index` | int | assigned | Order the start was created in its world; used to break ties. |
| `io_enabled` | bool | `true` | Whether its outputs fire. |
| `sky_image` | string | absent | On the primary start only: the world's background panorama, shown in the editor and Play. **Sky image** offers None, Clouds (`assets/backgrounds/cloudy-sky-panorama.webp`), Space (`assets/backgrounds/void-panorama-q80.webp`), or **Browse...** for any 360-degree image already in `assets/backgrounds/`. |
| `starting_weapon` | string | `none` | **Starting Weapon**: the weapon the player has on spawning: `none`, `gun1`, `gun2` or `gun3`. |
| `spawn_effect` | bool | `true` | *New in 4.0.* **Spawn effect**: whoever begins here fades in while rings of light and fire rise round them. It gives off light and has a sound (`assets/sounds/spawn.mp3`). |
| `spawn_colour` | `[r, g, b]` | white | *New in 4.0.* **Effect colour**, 0 to 255 each. An Orange or Avocado start always has the effect, in the team's own colour: neither property changes that. |
| `play_with` | string | absent | *New in 4.0.* On the primary start only: **Play with**, the game this map is made for (see [below](#play-with)). Absent or empty: **Automatic**. `nothing`: none. Else the game's title and what is chosen: `Multiplayer; mode free; bots 7`. |
| `game_keys` | string | absent | *New in 4.0.* On the primary start only: **Game keys**, the keys this world gives its game (see [below](#game-keys)). |
| `death_screen` | bool | `true` | *New in 4.0.* On the primary start only: **Death screen**, whether Fio's is shown (see [below](#the-death-screen)). |
| `death_title`, `death_line` | string | absent | *New in 4.0.* On the primary start only: the death screen's words. Empty: Fio's own. |
| `friendly_fire` | bool | `false` | *New in 4.0.* On the primary start only: **Players hurt each other**, whether one player's shots and explosions hurt the other in split screen. Off, they do no harm. It can be changed while playing: `set Start friendly_fire true`. |
| `character`, `character_2` | string | absent | *New in 4.0.* On the primary start only: **Player 1 is** and **Player 2 is**, who the players are in this map (see [below](#characters)). Empty: as chosen in Settings. |
| `random_seed` | string | absent | *New in 4.0.* On the primary start only: **Random seed**, what this world's [LogicDice](https://github.com/ViciousSquid/Fio/wiki/LogicDice) rolls come from, so that every Play rolls the same. Empty: each Play is different. |
| `hd_brightness`, `hd_exposure`, `hd_contrast`, `hd_ambient_color`, `hd_ambient` | | absent | On the primary start only: the world's **Picture** (see [below](#picture)). |
| `hd_*` | | absent | On the primary start only: the world's **HD Sky** settings (see below). |

## Which start is used

The rules are the same in the editor and in Play:

- With a name (a world change that gives `destination_spawn`): the start of that name. If none has that name the change fails; another start is never substituted.
- Without a name: the primary start. If no start is marked primary (an older map), the earliest-created one.
- After every edit, every start has a unique `creation_index`, and exactly one is primary -- the earliest-created claimant, or the earliest-created start when none claims it (the primary was deleted).

## Teams

*New in 4.0.* In a game with two sides, such as Team Deathmatch or Capture the Flag in Multiplayer, **Team** says who begins here: **Orange**, **Avocado** or anybody. Its stand in the editor has an orange, an avocado or a black figure on it, so you see at a glance which is whose. Example: in a map for Capture the Flag, give the four starts round the orange flag to Orange and those round the avocado one to Avocado. A side without a start of its own uses those that are anybody's, and in a match without sides everybody uses them all.

## Play with

*New in 4.0.* Some games in the `packages` folder can be played in maps of your own. **Play with**, on the primary start, says which one this map is for. **Play** then begins a match on it at once.

| Choice | What Play does |
| --- | --- |
| **Automatic**, as every map starts | Goes by the map's name. Each game knows which names are its own, and the row says what comes of it: `Automatic: Multiplayer, Deathmatch, 7 bots`. A map no game knows is played as always |
| **Nothing, just this map** | Plays the map as always, whatever it is called |
| A game, such as **Multiplayer** | Begins a match of that game here. Its own rows are below: with Multiplayer **Match** and **Bots** |

Example: make a map, save it as `DM_Tower.json` and press **Play**. It is a Deathmatch with 7 bots. For 3 bots, set **Bots** to 3.

- You play the map as it is in the editor, unsaved changes too. Your file is not touched.
- **Stop**, or leaving from the game's menu, brings the editor back as it was: selection, undo steps and camera.
- To play the map without the game: **Play without Multiplayer**, beside **Play**, or Shift+F5.
- The game does not have to be there. Without it Fio says so in the console and plays the map by itself.
- The setting does nothing in a game package. A map in a package is that game's already.
- On the command line `--play` plays the map by itself. Add `--match` for the match.

How a game offers this: [the Multiplayer example](https://github.com/ViciousSquid/Fio/blob/4.0-RUST-REWRITE/sdk/examples/multiplayer/README.md#from-the-editor).

## Picture

*New in 4.0.* How light or dark this world looks, with any sky or none. The rows are always there on the primary start, and the 3D view shows each change at once.

| Row | Key | Range | As every map starts | What it does | Works with |
| --- | --- | --- | --- | --- | --- |
| **Brightness** | `hd_brightness` | 0 to 3 | 1 | The whole picture, lighter or darker. Example: 1.3 for a map that is too dark on most screens | simple and full lighting |
| **Exposure** | `hd_exposure` | -4 to 4 | 0 | How much light the camera takes in: 1 is twice as much, -1 half as much. Lamps glow more as it goes up. Example: 0.5 for a cellar with few lamps | full lighting |
| **Contrast** | `hd_contrast` | 0.5 to 2 | 1.05 | How far light and dark are apart. Example: 1.25 for black shadows and bright lamps | full lighting |
| **Ambient light** | `hd_ambient_color` | a colour | white | The colour of the light that is everywhere. Example: pale blue for a moonlit yard | simple and full lighting |
| **Ambient strength** | `hd_ambient` | 0 to 1 | 0.1 | How much light there is where no lamp reaches. 0: none, so what no lamp reaches is black. Example: 0.3 to see into every corner | simple and full lighting |

- Simple lighting is what Quality **Low** has ([Renderer](https://github.com/ViciousSquid/Fio/wiki/Renderer)). Use **Brightness** for it instead of **Exposure**.
- In simple lighting a **Brightness** above 1 makes the map's lights, fog and ambient light brighter. The sky image, and the sunlight of terrain with **Own sunlight**, stay as they are. Below 1 everything gets darker.
- Under a sky, full lighting works out its exposure from all the light there is, the ambient light included. So much ambient light softens the shadows more than it brightens the picture.
- The keys can be in a sky cycle's keyframes too, so a night can have an ambient light of its own.
- The console has `r_brightness`, `r_exposure`, `r_contrast` and `ambient` ([Console commands](https://github.com/ViciousSquid/Fio/wiki/Console-commands)). They go before the map's own values and are never written into the map.
- The command `ambient 0.2` is the same as an **Ambient strength** of 0.3: the command does not count the 0.1 that is always there.

### Let players choose, and remember it

A [LogicCommand](https://github.com/ViciousSquid/Fio/wiki/LogicCommand) can run those commands, and a [LogicState](https://github.com/ViciousSquid/Fio/wiki/LogicState) with **Persistent** ticked can keep the line that was chosen. Example, with a LogicState `Settings` that holds `r_brightness 1.3` under the key `picture`, and a LogicCommand `Run`:

```text
Start.OnPlayerSpawn    → Settings.GetValue   (parameter: picture)
Settings.OnValueRead   → Run.RunCommand      (parameter left empty)
```

What a map's command sets ends when its Play stops.

## Sky and HD Sky

The primary start holds the world's sky. Making another start primary moves the sky with it. Its Property editor shows the sky image row and a collapsible **HD Sky** section; other starts show neither. A map whose sky image was stored on a non-primary start (an older map) still uses it until it is edited.

**HD Sky** is drawn with full lighting ([Renderer](https://github.com/ViciousSquid/Fio/wiki/Renderer)), with procedural clouds that drift and throw their shadow on the ground; simple lighting, which Quality **Low** has, draws the **Sky image** only, unless **Sun in simple lighting** is set (below). The keys cover the sky (`hd_sky`: Panorama when the map has a sky image, otherwise None), the sun (`hd_sun`, `hd_sun_azimuth` 135, `hd_sun_elevation` 42, `hd_sun_color`, `hd_sun_intensity` 3.4, `hd_shadow_strength` 1.0), the procedural atmosphere and clouds (`hd_turbidity`, `hd_rayleigh`, `hd_mie`, `hd_mie_g`, `hd_cloud_cover`, `hd_cloud_softness`, `hd_wind_x`, `hd_wind_z`, `hd_cloud_shadows`, `hd_ground_color`), haze (`hd_haze`, `hd_haze_falloff`) and the look (`hd_bloom`, `hd_ao`, `hd_tint`, `hd_saturation`, `hd_vignette`, `hd_grain`). Exposure and contrast are under [Picture](#picture). See [HD Sky and Daylight](https://github.com/ViciousSquid/Fio/wiki/HD-Sky-and-Daylight).

### Sky cycle

*New in 4.0.* **Sky cycle** (`sky_cycle`), on the primary start, lets the time of day pass slowly while the map is played. **Edit...** opens it as text, with an example in it. It is a list of moments, the `keyframes`, and Fio goes smoothly from each to the next:

```json
{
  "stage_seconds": 210,
  "loop": true,
  "keyframes": [
    {"name": "Day", "hd": {"hd_sun_elevation": 42}},
    {"name": "Night", "seconds": 60, "hd": {"hd_exposure": -0.5},
     "lights": [{"match": "Street*", "intensity": 1.5}]}
  ]
}
```

| Key | What it does |
| --- | --- |
| `stage_seconds` | How long it takes from one moment to the next. 210 unless you say otherwise |
| `loop` | `true`: from the last back to the first, over and over. `false`: it stays at the last |
| `ease` | `smooth` starts and ends each step gently. `linear` goes at one speed |
| `keyframes` | The moments. Each has a `name`, and may have the rows below |
| `seconds` | How long it takes from this moment to the next, instead of `stage_seconds` |
| `sky_image` | The sky picture then |
| `hd` | Any of the HD Sky and Picture keys, such as `hd_sun_azimuth` |
| `lights` | Which lights change: `match` is a name, and `*` stands for anything. `intensity` multiplies the light's own, `colour` replaces its colour |
| `classic` | Tints the picture in simple lighting, which draws no HD Sky. Example: `{"tint": [120, 140, 200], "strength": 0.6}` |

It runs only in Play. Stop puts every light back. The console's `skycycle` jumps to a moment or changes the speed: `skycycle stage 1` goes to the second one (the first is 0), `skycycle speed 20` runs twenty times as fast.

### Sun in simple lighting

*New in 4.0.* **Sun in simple lighting** (`hd_sun_classic`, 0 to 4) gives simple lighting the same sun, with its shadows. The row shows when the HD Sky has a **Sun**.

- **0**, as every map starts: there is no sun. A big light with **Follows the sun** ticked stands in for it.
- **Above 0**: how bright the sun is. 1 is as bright as a light of Intensity 1 close by, when the sun's own **Intensity** is 3.4. Lights with **Follows the sun** are then off, as in full lighting.

Example: an office lit through its windows. Tick **Sun**, set **Sun in simple lighting** to 1.2, and tick **Follows the sun** on the big light that was its sunlight.

- It costs less than the big light it replaces: its shadows are one picture instead of six.
- It gives direct sunlight only. The soft light of the sky indoors is full lighting's, so rooms still need their lamps.
- With shadows or **Sun shadows** off there is no sun and the lights shine instead. **Sun shadows** is off at Quality **Low** until you switch it on in **Settings > Advanced**. The same goes for graphics cards that read fewer than 17 textures at once.
- Terrain with **Own sunlight** on keeps its own sun.

## Game keys

*New in 4.0.* **Game keys**, on the primary start, are keys the world gives its game, between commas: `Tab, R, I, Q`. Use them to open an inventory, show a scoreboard or call a lift.

| Kind | Names |
| --- | --- |
| Letters and digits | `A` to `Z`, `0` to `9` |
| Others | `Tab`, `Enter`, `Space`, `Shift`, `Backspace`, `Insert`, `Delete`, `Home`, `End`, `PageUp`, `PageDown`, `Up`, `Down`, `Left`, `Right`, and punctuation such as `-` or `[` |
| Mouse | `Mouse1` (left), `Mouse2` (right), `Mouse3` (middle), `Mouse4`, `Mouse5` |

- Pressing a key fires `OnKeyDown` and the key's own output, such as `OnKey_Tab`. Letting go fires `OnKeyUp`. The activator is the player who pressed it. [Game code](https://github.com/ViciousSquid/Fio/wiki/Game-Code) is told too.
- **Only the keys in the list are told**, and only while the game is being played: never what is typed in the console, a menu or the editor.
- W, A, S, D, Space, C, Shift and the mouse buttons go on doing what they do in Fio as well. Any other key in the list is the game's alone: with `1` in it, 1 no longer chooses a weapon.
- Escape, F1 to F12, the console's key, your own shortcuts, and anything with Ctrl, Alt or Cmd stay Fio's.
- A name Fio does not know is reported in the console, and by **Validate All Connections**.
- In split screen the second player's keys are told as `!player2`. Gamepad buttons are not told.

A scoreboard that is up while Tab is held:

```text
Start.OnKeyDown  → Board.GuiOn     (Game keys: Tab)
Start.OnKeyUp    → Board.GuiOff
```

`Board` is a [GUI on the player's screen](https://github.com/ViciousSquid/Fio/wiki/GUI-Editor#a-gui-on-the-players-screen).

## Characters

*New in 4.0.* **Player 1 is** and **Player 2 is**, on the primary start, say who the players are in this map, whatever is chosen in Settings.

| Write | For |
| --- | --- |
| `Marine` | The marine. After commas: `No helmet`, `Helmet` or `Hood`, and the colour of the suit: `Marine, No helmet, #c62828` |
| `Hazmat` | The man in the hazmat suit, orange or in a colour of your own: `Hazmat, #3c73e1` |
| `Brute` | The third of Settings |
| `Player`, `Player 2` | As that player chose in **Settings > Appearance**. A flyer chosen there flies |
| `Flyer`, `Red flyer`, `Blue flyer` | A flying monster: charcoal, red, blue, or any colour: `Flyer, #8020c0`. It **flies**: look where you want to go; jump goes up, crouch goes down. It shoots from its mouth, without end: a slow ball that does 17 damage and comes as fast as you click, as the pistol's shots. Whom it touches it bites by itself, for 15, one a second. It can take up weapons as well: `1` is always its mouth, the other weapons have their usual keys, and the one it has taken up is on its HUD. When it dies it falls |
| `Angel` | The other flying monster: many wings and one eye, always facing you, its wings beating. Pale silver, or any colour: `Angel, #3c73e1` (dark ones are made lighter, and its eye keeps its own). When it dies it goes in on itself and nothing is left. Otherwise as `Flyer` |

It can be changed while playing, and saved games keep it: `set Start character Blue flyer`. A name Fio does not know is reported by **Validate All Connections**. To let the player choose, see [characters on a GUI](https://github.com/ViciousSquid/Fio/wiki/GUI-Editor#characters).

Without a character here, a player who chose the **Flyer** in Settings is seen as one but walks as always, so no map is broken by it.

## The death screen

*New in 4.0.* When the player dies the view turns red and says **DIED**, and Escape leaves the game. The primary start can change that:

- **Death title** and **Line under it** put your own words there. Left empty, they are Fio's. The keys do the same as before.
- With **Death screen** off, nothing is shown and Escape opens the pause menu. The game shows a screen of its own, and brings the player back.

A "Try again" screen, with **Death screen** off: make a [GUI on the player's screen](https://github.com/ViciousSquid/Fio/wiki/GUI-Editor#a-gui-on-the-players-screen) called `Again`, not **Shown at the start**, with **Takes the pointer** and a button `Retry`. Then a [LogicCommand](https://github.com/ViciousSquid/Fio/wiki/LogicCommand) `Revive` whose command is `respawn !player`, and these wires:

```text
Start.OnPlayerDeath → Again.GuiOn
Again.OnRetry       → Again.GuiOff
Again.OnRetry       → Revive.RunCommand
```

A dead player can use a GUI's pointer only while **Death screen** is off. The settings can be changed while playing: `set Start death_title OUT OF AIR` in the console, or from a LogicCommand.

## Outputs

| Output | Fired |
| --- | --- |
| `OnPlayerSpawn` | When the player spawns at this start. |
| `OnPlayerDeath` | When the player dies. *New in 4.0:* `{value}` in the wire's parameter is who did it: a UUID, `!player`, or empty when nobody did, as for a hurt trigger. A blank parameter stays blank. |
| `OnKeyDown` / `OnKeyUp` | *New in 4.0.* A player presses, or lets go of, one of the [game keys](#game-keys). The value is the key's name. |
| `OnKey_Tab`, `OnKey_R`... | *New in 4.0.* One for each game key: that key is pressed. |

It has no inputs.

## In a map

```json
{"type": "playerstart", "pos": [0, 40, 0],
 "properties": {"name": "Start", "angle": 0.0, "primary": true}}
```


## See also

[Entities (Things)](https://github.com/ViciousSquid/Fio/wiki/Entities-(Things)) · [WorldChanger](https://github.com/ViciousSquid/Fio/wiki/LevelChanger) · [HD Sky and Daylight](https://github.com/ViciousSquid/Fio/wiki/HD-Sky-and-Daylight)
