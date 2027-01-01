> Applies to Fio 4.0.

# Entities (Things)

An **entity** ("thing") is a placed object with a position and properties: `{"type": ..., "pos": [x, y, z], "properties": {...}}` in a map. Every entity has `name`, a stable `id` ([Stable UUIDs](https://github.com/ViciousSquid/Fio/wiki/Stable-UUIDs)) and `io_enabled`, and takes part in the [I/O system](https://github.com/ViciousSquid/Fio/wiki/Triggers-&-The-I-O-Logic-System). An entity whose type Fio does not know (a missing plugin's, an old one) is kept as it is, does nothing, and is saved back untouched.

## Placing entities

The 2D views' right-click menu is context sensitive:

* **On empty space** it lists what can be made there. First **Pickup**, with **Pistol**, **Shotgun**, **Rocket launcher**, **Shot ammo**, **Rocket ammo**, **Sml Health** and **Lrg Health**: each is a prop_physics that is ready to be walked over and taken, and comes back after it was (weapons in 8 seconds, the rest in 20; untick **Respawn** in its properties for one that is gone for good). They are Fio's own, and the same in every map. In the Top view it is placed over the floor below the 3D view's camera, so on a map with several floors fly to the right one first. A map that is played in a game package has that game's own menu under it: Multiplayer's is **Multiplayer**, with **Orange Flag**, **Green Flag**, **Orange spawn** and **Green spawn**. Then the entities: **BigWorld**, **Light**, **Effect**, **PlayerStart**, **Prop**, **Prop Physics**, **Monster**, **Speaker**, **Spawner**, **WorldChanger**, **Reflection Probe**, **Shaker**, **Goal**, **Receptacle**; the **Logic Entities** submenu (**LogicRelay**, **LogicTimer**, **LogicGate**, **LogicCommand**, **LogicDice**, **LogicSwap**, **State Store**); **Nodes** (**_Camera**, **PathNode**); **Portal** (**Portal (single)**, **Portal Pair (linked)**).
* **On a selected brush, a curve or a selected entity** it lists what that object can do and become. A box brush has **Hollow**, as on the strip over the 3D view. A brush and a Prop get a **Convert To:** submenu: **Light Volume**, **Terrain** and **Prop Physics** for the brush under the cursor, **Gravity Volume** for the selected brushes, and **Prop Physics** / **Prop** for Props.

Two entities are not on that menu: a **Light Volume** is made from a brush (**Convert To → Light Volume**), and a **Decal** is placed with the Decal tool (the Asset Browser's **DECAL** button). A model from the [Asset Browser](https://github.com/ViciousSquid/Fio/wiki/Asset-Browser) is placed as a Prop.

## Core entities

Grouped as the editor groups them.

| Entity | `type` | Category | What it is |
| --- | --- | --- | --- |
| [Player Start](https://github.com/ViciousSquid/Fio/wiki/Player-Start) | `playerstart` | Gameplay | Where the player spawns. Required to play a world. |
| [Monster](https://github.com/ViciousSquid/Fio/wiki/Monster) | `monster` | Gameplay | Hostile actor. |
| [Prop](https://github.com/ViciousSquid/Fio/wiki/Prop) | `prop` | Gameplay | Model or sprite scenery that collides. |
| [prop_physics](https://github.com/ViciousSquid/Fio/wiki/Prop) | `prop_physics` | Gameplay | A Prop the physics simulates; the only kind that can be carried, collected or explode. Replaces the old [Pickup](https://github.com/ViciousSquid/Fio/wiki/Pickup). |
| [WorldChanger](https://github.com/ViciousSquid/Fio/wiki/LevelChanger) | `levelchanger` | Gameplay | Takes the player to another map. |
| [Goal](https://github.com/ViciousSquid/Fio/wiki/Goals-and-Receptacles) | `goal` | Gameplay | *New in 4.0.* Counts how much of something the player has done. May give an achievement. |
| [Receptacle](https://github.com/ViciousSquid/Fio/wiki/Goals-and-Receptacles) | `receptacle` | Gameplay | *New in 4.0.* A shelf or bin that Props are put into. |
| [Big World Settings](https://github.com/ViciousSquid/Fio/wiki/BigWorld-Plugin) | `bigworld` | Big World | Only what is near the player is live, for very large maps. One a map. |
| [Light](https://github.com/ViciousSquid/Fio/wiki/Light) | `light` | Environment | Point light, optionally shadow-casting, with an optional projected image (cookie) and path. |
| [Light Volume](https://github.com/ViciousSquid/Fio/wiki/Light-Volumes-and-Cookies) | `light_volume` | Environment | A light that lights exactly a box, from a source anywhere. |
| [Effect](https://github.com/ViciousSquid/Fio/wiki/Effects-Explosions-and-Shaker) | `effect` | Environment | FIRE, ORB, EXPLOSION, CUSTOM or PARTICLES effect with its own light and an optional particle emitter. Explodes on `Explode`. |
| [Speaker](https://github.com/ViciousSquid/Fio/wiki/Speaker) | `speaker` | Environment | Positional or global sound. |
| [Reflection Probe](https://github.com/ViciousSquid/Fio/wiki/Reflection-Probe) | `reflection_probe` | Environment | Local reflections for water (and, with full lighting, for every surface). |
| [Portal](https://github.com/ViciousSquid/Fio/wiki/Portal) | `portal` | Environment | Walk-through window to another place. |
| [Decal](https://github.com/ViciousSquid/Fio/wiki/Decals) | `decal` | Environment | An image, words or a wet patch painted onto surfaces. |
| [Shaker](https://github.com/ViciousSquid/Fio/wiki/Effects-Explosions-and-Shaker#shaker) | `shake` | Environment | Shakes the screen on its `Shake` input. Purely visual. |
| [PathNode](https://github.com/ViciousSquid/Fio/wiki/PathNodes) | `path_node` | AI | A point on a path for monsters, cameras, lights, movers, teleports and spawners. Two of them can also hang a [cable](#cables). |

## Cables

*New in 4.0.* A cable, a telephone wire or a rope hangs between two PathNodes. There is no entity for it:

1. Place a **PathNode** where the cable starts and one where it ends.
2. In the first node's properties choose the second as its **Next Node**.
3. Set **Link**, below it, from **Path** to **Cable**.

The cable is there at once, in the editor and in Play. These appear while Link is Cable:

| Property | Key | Default | What it does |
| --- | --- | --- | --- |
| Tension | `cable_tension` | 0.8 | `1.0` is a straight line between the two nodes. `0.1`, the lowest, is fully loose: the middle hangs half as deep as the ground between the nodes is long. At 0.8 it hangs like a telephone wire (a fortieth), at 0.5 a sixth. |
| Sway | `cable_sway` | 0 | How much the air moves it in Play, from 0 (it hangs still) to 1. A loose cable swings slowly and far, a tight one fast and little, and no two are in step. Example: `0.4` for cables beside a large fan. |
| Appearance | `cable_look` | Cable | **Festoon** hangs glowing bulbs from it. **Bunting** hangs a line of flags from it. They follow the sag, whatever the tension is. Thickness, Colour and Texture are a cable's alone. |
| Bulbs | `cable_festoon` | Warm white | With Festoon: **Warm white**, **Coloured** (red, amber, green and blue in turn), or **One colour**. |
| Bulb colour | `cable_festoon_colour` | warm white | With One colour: any colour. The bulbs always glow at full strength, so a dark colour glows as its bright one does. |
| Gives light | `cable_light` | off | With Festoon: the bulbs light what is round them, not only themselves. No shadows. |
| Strength | `cable_light_strength` | 1.0 | With Gives light: how brightly. |
| Style | `cable_bunting` | Orange/Green | With Bunting: **Orange/Green**, or **Vintage** (burnt orange, mint, cream and brown). |
| Thickness | `cable_thickness` | 2 | In units. |
| Colour | `cable_colour` | black | With a texture this is **Tint**, and white by default. |
| Texture | `cable_texture` | none | Wrapped once round the cable and repeated along it. |

(The link itself is kept as `link`: `cable`.)

* Several nodes may lead to the same Next Node, so that a bundle of wires ends in one place. A node has one Next Node, so wires that spread from one place want a node each.
* **Drag an end in the 3D view.** A ring shows on the end of a cable under the cursor: press and drag it. The other end stays where it is, and the cable stays as long as it was: it hangs deeper as the ends come together and pulls tight as they part. Pulled further than it reaches, it gets longer. Its Tension is changed to match, and one Undo takes it all back.
* A cable goes with its nodes: move one, in the editor or in Play, and the cable follows.
* The inputs `Hide`, `Show` and `ToggleVisibility` on either node hide or show the cable.
* It is lit and throws shadows as a brush does. Nothing collides with it.
* The path stays a path: a mover or a camera told to follow the nodes goes from one to the other in a straight line, so on a cable of tension 1.0 it is a cable car.

## Logic entities

See [Logic Entities](https://github.com/ViciousSquid/Fio/wiki/Logic-Entities).

| Entity | `type` | What it is |
| --- | --- | --- |
| LogicRelay | `logic_relay` | Forwards a trigger; can fire once. |
| LogicGate | `logic_gate` | AND / OR style gate over named inputs. |
| [LogicTimer](https://github.com/ViciousSquid/Fio/wiki/LogicTimer) | `logic_timer` | Fires on an interval or once. |
| [LogicDice](https://github.com/ViciousSquid/Fio/wiki/LogicDice) | `logic_dice` | *New in 4.0.* Rolls dice and gives random numbers. |
| [LogicSwap](https://github.com/ViciousSquid/Fio/wiki/LogicSwap) | `logic_swap` | *New in 4.0.* Swaps models, textures, cables and groups for others, as Play starts or at a signal. |
| [LogicCommand](https://github.com/ViciousSquid/Fio/wiki/LogicCommand) | `logic_command` | Runs a console command. |
| [LogicCamera](https://github.com/ViciousSquid/Fio/wiki/Camera) | `logic_camera` | Cinematic camera; plays [cutscenes](https://github.com/ViciousSquid/Fio/wiki/Cutscenes). On the menu as **Nodes → _Camera**. |
| [LogicSpawner](https://github.com/ViciousSquid/Fio/wiki/Spawner) | `logic_spawner` | Creates entities on demand. On the menu as **Spawner**. |
| [LogicState](https://github.com/ViciousSquid/Fio/wiki/LogicState) | `logic_state` | A typed key/value store. On the menu as **State Store**. |

## Brush entities

A brush becomes something more through flags on its record, set from the **Behaviours** in its Property editor ([Brushes](https://github.com/ViciousSquid/Fio/wiki/Basic-concept:--Brushes)). Some kinds exclude each other: a gravity volume is never a trigger, mover, door, physics brush, water or fog; a physics brush is never a trigger, mover, door, water or fog; a trigger is never water or fog.

| Kind | Flag | I/O type | Page |
| --- | --- | --- | --- |
| Trigger | `is_trigger` | `trigger` | [Triggers & The I/O Logic System](https://github.com/ViciousSquid/Fio/wiki/Triggers-&-The-I-O-Logic-System) |
| Door | `is_door` | `door` | [Doors and Movers](https://github.com/ViciousSquid/Fio/wiki/Doors-and-Movers) |
| Mover | `is_mover` | `mover` | [Doors and Movers](https://github.com/ViciousSquid/Fio/wiki/Doors-and-Movers) |
| Physics brush (prop_physics) | `is_physics` | `brush` | [Soma physics](https://github.com/ViciousSquid/Fio/wiki/Physics) |
| Gravity volume | `is_gravity_volume` | `gravity` | [Gravity Volumes](https://github.com/ViciousSquid/Fio/wiki/Gravity-Volumes) |
| Clip / nodraw | every face the clip or nodraw texture | `clip` / `nodraw` (only `Hide` and `Show`) | [Collision and Tool Textures](https://github.com/ViciousSquid/Fio/wiki/Collision-and-Tool-Textures) |
| Water | a Water shader | `brush` | [Water](https://github.com/ViciousSquid/Fio/wiki/Water) |
| Fog | a Fog shader, `is_fog` | `brush` | [Fog](https://github.com/ViciousSquid/Fio/wiki/Fog) |
| Mirror | a face with the `tools/mirror.jpg` texture (*new in 4.0*) | — | [Mirrors](https://github.com/ViciousSquid/Fio/wiki/Mirrors) |
| Curve | a patch block on the brush | — | [Curves](https://github.com/ViciousSquid/Fio/wiki/Curves) |

A plain brush accepts `Enable`, `Disable`, `Toggle`, `Kill`, `Hide`, `Show`, `ToggleVisibility`, `SetTint`, `ClearTint`, and `GlowOn`, `GlowOff` and `ToggleGlow` (for a brush with the Glow shader; doors and movers take these too). A brush with a GUI face adds the GUI inputs and an output per GUI button ([GUI Editor](https://github.com/ViciousSquid/Fio/wiki/GUI-Editor)). Brushes sharing a `brush_group` move together, and ride a mover or door in the group ([Brush Groups](https://github.com/ViciousSquid/Fio/wiki/Brush-Groups)). Terrain is its own object ([Terrain](https://github.com/ViciousSquid/Fio/wiki/Terrain)).

**A gravity volume is always a box.** Its slopes are not looked at: the volume pulls in the whole upright box round the brush. Example: a wedge pulls also in the empty half above its slope, and a turned brush in the corners round it. For a slanted room use several boxes, each as small as fits. Where two overlap, the smaller one counts.

**Fog has two settings for how thick it is.** Density (`fog_density`) goes by the brush's size, so the same number is thinner in a bigger brush. **Opaque Distance** (`fog_distance`) is in units and the same in every brush: that far into the fog nothing can be seen. Above 0 it goes before Density. 0, as every fog brush starts: Density counts. Example: 700 in a corridor where the far door is to be hidden.

## Entities of 3.6's plugins

4.0 has no plugins. What the plugins of 3.6 brought:

| Entity in a 3.6 map | In 4.0 |
| --- | --- |
| `BigWorldSettings` | [Big World](https://github.com/ViciousSquid/Fio/wiki/BigWorld-Plugin), built in |
| `TidyReceptacle`, `TidyGoal` | Become a [Receptacle and a Goal](https://github.com/ViciousSquid/Fio/wiki/Goals-and-Receptacles) as the map is opened |
| `DeathmatchSettings`, `DeathmatchSpawn`, `DeathmatchNode`, `DeathmatchFlag`, `DeathmatchBot` | Kept and saved as they were, and do nothing. [Multiplayer](https://github.com/ViciousSquid/Fio/wiki/Multiplayer) needs none of them |

## Common inputs

Most visible entities accept `Hide`, `Show` and `ToggleVisibility`; most switchable ones `Enable`, `Disable` and `Toggle`. The console lists the real set for any type: `inputs <entity>` and `outputs <entity>`. A Light Volume and a Reflection Probe have no I/O of their own.

## A menu stand

*New in 4.0.* A Prop with the preset **Menu Stand** is a clear plastic stand, 100 high, the one a Player Start is shown by. **Picture** (`texture`) is what stands in it; without one it is empty. Its see-through parts stay clear plastic, and in the 2D views it is seen as well. Best twice as high as wide. Example: `poster.webp` for a notice in the lobby. In a model of your own, give the part for the picture a material called `picture`: that part takes the Prop's `texture` and the rest keeps its own look.

## Hide back faces

*New in 4.0.* **Hide back faces** (`hide_back_faces`) draws only the sides of a Prop's model that face you: about half the work for a big one. Use it for closed shapes. Example: a machine or a rock. Leave it off for thin sheets that are seen from both sides, such as leaves, flags or fences: from behind they would vanish. Off by default. A model turned inside out by a negative **Scale** ignores it.

## Fade by where the player stands

*New in 4.0.* **Fade by where the player stands** (`sight_fade`) makes a Prop come and go by where each player is. Everybody sees their own: in a match, one player can have it before them while another, elsewhere, does not. It is only for the eye: nobody is held up by it or let through. Off by default.

| Setting | Property | What it does |
|---|---|---|
| **Seen from** | `sight_side` | `all` (anywhere), `below`, `above` or `front`, which is the way its Yaw points |
| **Angle** | `sight_angle` | how far off that way it can still be seen from, in degrees. Not for *anywhere* |
| **Full within** | `sight_near` | it is all there up to this distance from the player's eye |
| **Gone beyond** | `sight_far` | past this distance it is gone. 0: seen from any distance. Smaller than *Full within*: it comes as you walk away |
| **Fade time** | `sight_time` | the seconds it takes to come or go |
| **Opacity** | `sight_opacity` | how solid it is at most: 0.6 can be seen through |

Example: a NO ENTRY sign that fills a hole in the ceiling, with *Seen from* **below**, *Angle* 50 and *Opacity* 0.7. Whoever stands under the hole sees it fade in; from above there is only the hole. Tick **Hide back faces** as well. In the editor it is always shown.

## Barrels that come back

*New in 4.0.* A Prop that explodes is gone for good, unless **Comes back after** says otherwise: the seconds until it stands where it was again, whole. Example: 20 for a barrel in a multiplayer map. It waits while somebody stands in its place. The `Respawn` input brings one back at once, and `OnRespawn` fires whenever one is back.

## Med health and Sml health

*New in 4.0.* There are two kinds of health to pick up, under **Collect as**:

| | **Med health** (`health`) | **Sml health** (`sml_health`) |
| --- | --- | --- |
| Looks like | The first aid pouch | A green hexagon with a white plus. It always faces you |
| Gives | 25, unless its **Amount** says otherwise | 5, unless its **Amount** says otherwise |
| Up to | The maximum, 100 | 1.2 times the maximum, 120 |
| Is left lying | While you have the maximum or more | At 120 |

Med health is the Health of before: it has only a new name, and old maps need no change. If it gives more than you need, the rest is lost. Example: you have 90 and take 50: 100.

Over the maximum you lose 1 health a second until you are back at it. That begins 1 second after the last Sml health you took. Example: you have 98 and take two Sml health: 108, and 8 seconds later 100. Damage counts as always.

**Put several Sml health near each other and they do a Mexican wave.** They find each other when play starts: 160 units from one to the next is near enough. Each rises in turn, from the farthest to the nearest as you see them, every 2 seconds. Taking one does not put the others out of time. One that lies alone bobs up and down gently. Only the picture rises: they are picked up where they lie. A small round shadow lies under each, and shrinks as it rises.

Both come back in the same way: tick **Respawns**, 20 seconds unless you say otherwise. A Monster that **Collects health** takes Sml health it walks over also when it is whole, up to 1.2 times what it began with. It goes looking only for Med health.

## A Speaker's sound with a beginning and an end

*New in 4.0.* A looping [Speaker](https://github.com/ViciousSquid/Fio/wiki/Speaker) can repeat only a part of its sound:

1. Open the sound in a sound editor and mark the part that repeats as a **loop**.
2. Save it as WAV. Ogg and MP3 files do not keep the mark.
3. Tick **Looping** on the Speaker.

Play then goes from the start of the file to the end of the marked part, and repeats that part. `StopSound` plays what comes after it once; when there is nothing after it, the sound stops at once. Example: an engine that starts, runs and dies away, all in one file.

- Only the first loop in the file counts.
- A file without a mark repeats as a whole.
- A Speaker without **Looping** plays the whole file once and does not look at the mark.

## Shells and rockets

*New in 4.0.* The rocket launcher has ammunition of its own. **Collect as** > **Shotgun ammo** (`ammo`) is a box of shells, **Rocket ammo** (`rockets`) a box of rockets: three, unless its **Amount** says otherwise. The pistol never runs out. An item of your own says in **Tools > Custom Items** which it **Uses**. Example: a grenade launcher that uses rockets. Whatever is taken shrinks into whoever took it, and a weapon comes to hand at once; the number keys still change it.

## When will it be back?

*New in 4.0.* Whoever collects something is heard, up to 768 units away, and a weapon has a sound of its own. The sound comes from them, so it gives away where they are. Monsters that hear go to look. A pickup that comes back is heard too, up to 512 units away. While it is away, its place counts down the seconds, slightly see-through. Example: somebody took the health pack, and you see that it is there again in 12. Untick **Show countdown** (`respawn_timer`) on a pickup that should come back unannounced, for example in a level where surprise is part of it. It is on for every pickup with **Respawns** ticked, in old maps as well.

## A pickup of your own

*New in 4.0.* Make a Prop collectible and set **Collect as** to **Event only**. It gives nothing by itself: what happens is what you wire to its `OnCollected`, whose activator is whoever took it. Monsters that carry weapons take it too when they walk over it, unless **Who can collect?** says players only.

```text
Haste.OnCollected  → Cmd.RunCommand   (parameter: "speed !activator 2")
Haste.OnCollected  → Cmd.RunCommand   (parameter: "speed !activator 1", delay 10)
```

A property changes how it looks. Set it in the console with `setprop`, for example `setprop Haste coin [245, 232, 197]`:

| Property | Example | Effect |
| --- | --- | --- |
| `coin` | `[245, 232, 197]` | Its picture turns as a coin, whose edge has this colour. When it is taken it shrinks into whoever took it; when it is back it grows from a dot, a little too large and then as it should be |
| `glow` | `[255, 31, 26]` | It gives off light in this colour, 0 to 255 each, and lights up what is near. The light is out while the pickup is away. A Monster can have it too. It costs one lamp without shadows |
