> Applies to Fio 3.6.0.0.

# Effects, Explosions and Shaker

Three things make a scene burn, glow, blow up and rattle:

* An **Effect** is an animated billboard (fire, an orb, an explosion, a GIF of your own, or particles alone) with its own light and an optional particle emitter.
* An **explosion** is what an Effect plays when it is sent `Explode`: a fireball, flash, sound, sparks, heat haze, screen shake and, if it is given some, a blast that damages and pushes. Exploding barrels are `prop_physics` that spawn such an Effect.
* A **Shaker** (`Shake`) wobbles the camera view when told to. It is purely visual.

| | |
| :--- | :--- |
| Effect class | `engine/effect_entity.py: Effect` (`type` `effect`) |
| Effect runtime | `engine/effect_table.py: EffectStore` |
| Explosions | `engine/explosions.py` (`explode_effect`, `ExplosionRuntime`, explosive props) |
| Heat haze | `engine/renderer/core/heat_haze.py` (both renderers) |
| Shaker class | `editor/things.py: Shake` (`type` `shake`) |
| Shake runtime | `engine/shake.py: ShakeRuntime` |
| Place them | 2D view right-click on empty space → **Effect** or **Shaker** |

## Effect

An Effect's **Type** decides what it draws. Every type may also carry a particle **Emitter**; PARTICLES is the emitter alone. Particles are stateless: the renderer works each one out from a seed, its index and the time, so an emitter costs no per-particle state.

| Type | What it is |
| :--- | :--- |
| `FIRE` | An animated flame, one of five GIFs (`assets/textures/effects/fire01.gif` … `fire05.gif`). The default |
| `ORB` | A glowing orb, one of five GIFs (`orb01.gif` … `orb05.gif`), 32×32 units, with a blue light |
| `EXPLOSION` | A fireball sprite sheet (`assets/textures/effects/explosion.png`, 17 frames). Dormant until it is sent `Explode`, then dormant again |
| `CUSTOM` | Any animated GIF (`custom_gif`), looping or not |
| `PARTICLES` | The emitter alone, no flame. Width and height are the emitter's extent (default 32×8); it has no light unless it is given one, and it starts with the SMOKE emitter |

Emitter presets: `NONE`, `SMOKE`, `STEAM`, `SPARKS`, `SPLASH`, `MIST`. An emitter has up to 48 particles at **Rate** 1.0. Switching an Effect to EXPLOSION in the editor gives it SPARKS if it has no emitter.

### Properties

All of an Effect's controls are on its own panel in the Property editor.

| Key | Type | Default | Panel | Meaning |
| :--- | :--- | :--- | :--- | :--- |
| `effect_type` | string | `FIRE` | **Type** | One of the types above |
| `preview` | bool | `false` | **Preview** | Editor-only preview; play is unchanged |
| `fire_texture` | path | `fire01.gif` | **Fire** | FIRE variant |
| `orb_texture` | path | `orb01.gif` | **Orb** | ORB variant |
| `custom_gif` | path | `""` | **GIF** | The CUSTOM GIF |
| `custom_loop` | bool | `true` | **Loop** | Whether the CUSTOM GIF loops |
| `width`, `height` | float | `32.0`, `46.0` | sliders, 4–256 | Billboard size (ORB 32×32, PARTICLES 32×8) |
| `intensity` | float | `1.0` | **Intensity**, 0–3 | Brightness of the billboard |
| `colour` | `[r, g, b]` | `[255, 110, 25]` | **Colour** | Billboard colour |
| `light_enabled` | bool | `true` | **Enable intrinsic light** | The Effect lights the scene around it |
| `light_radius` | float | `128.0` | **Radius**, 16–512 | Light reach |
| `light_intensity` | float | `2.5` | **Brightness**, 0–8 | Light brightness |
| `light_colour` | `[r, g, b]` | `[255, 165, 70]` | **Light Colour** | An ORB's light is always `[74, 155, 255]` |
| `lifetime` | seconds | `0.5` | **Lifetime**, 0.05–3 | How long its explosion plays |
| `emitter` | string | `NONE` | **Emitter** | Particle preset |
| `emitter_rate` | 0–1 | `1.0` | **Rate** | Share of the emitter's particles alive at once |
| `emitter_scale` | 0.1–8 | `1.0` | **Particle Scale** | Scales particle size, speed and spread |
| `emitter_tint` | `[r, g, b]` | `[255, 255, 255]` | **Particle Tint** | Multiplies the particles' colour |
| `heat_haze` | bool | `true` | **Heat haze** (FIRE, EXPLOSION) | Hot air shimmers over the flame, or over and around the fireball |
| `return_after_explosion` | bool | `true` | **Burns again after exploding** (not on EXPLOSION) | After `Explode`, go back to its own type. Off, it becomes an EXPLOSION for good |
| `explosion_volume` | 0–1 | `1.0` | **Volume** (0–100 %) | How loud the explosion is; 0 is silent. A map's old `silent: true` reads as 0 |
| `explosion_shake` | 0–1 | `0.6` | **Shake** (0–100 %) | How hard the explosion shakes the screen at its centre |
| `explosion_damage` | int | `0` | **Blast → Damage** | Damage to everything in the radius the blast can see (walls stop it) |
| `explosion_radius` | units | `192.0` | **Blast → Radius** (eye button shows it in the 2D views) | Blast reach, from the middle of the fireball |
| `explosion_force` | float | `0.0` | **Blast → Push** | Push at the centre, falling to nothing at the radius |
| `effect_seed` | int | from the id | — | The particle seed; a duplicate gets a new one |

Blast values are clamped: damage to 1,000,000, radius to 4096, force to 20000 (a value that is not a finite number is the default). Force is the speed given to a body of the standard 20 kg mass; heavier bodies move less. An Effect does no damage and pushes nothing unless it is given some.

**▶ Play explosion** plays the explosion in the 3D view with its light, sound and particles. In the editor this is a preview (nothing changes and no outputs fire); in Play it sends `Explode`.

**Leaves flames behind** adds a LogicSpawner wired to the Effect's `OnExplode`, which scatters FIRE Effects around where it exploded; **Fires** chooses which fire variant, and **Select fire spawner** selects the spawner. Unticking removes the spawner and its connection.

### Inputs

| Input | Parameter | Effect |
| :--- | :--- | :--- |
| `SetType` | `FIRE` / `ORB` / `EXPLOSION` / `CUSTOM` / `PARTICLES` | Changes the type; fires `OnChanged` with it. PARTICLES with no emitter gets SMOKE |
| `SetFireTexture` | `1`–`5` | FIRE variant |
| `SetOrbTexture` | `1`–`5` | ORB variant |
| `SetCustomGif` | path | The CUSTOM GIF |
| `SetLoop` | bool | Whether the CUSTOM GIF loops |
| `SetEmitter` | `NONE` / `SMOKE` / `STEAM` / `SPARKS` / `SPLASH` / `MIST` | Particle preset; an unknown name is ignored |
| `Explode` | — | Plays its explosion once (see below) |
| `Hide` / `Show` / `ToggleVisibility` | — | Visibility |

Each `Set*` input fires `OnChanged` with the new value when it changes something.

### Outputs

| Output | Fired when |
| :--- | :--- |
| `OnChanged` | An authored control changes (value: the new value), including when `Explode` turns it into an EXPLOSION for good |
| `OnExplode` | It explodes |
| `OnExplodeFinished` | Its explosion has played (a returning Effect is its own type again) |

## Explosions

`Explode` (or the panel's play button in Play) does the same for every Effect, and is the only way anything explodes, barrels included:

1. The EXPLOSION plays over whatever the Effect is, for its `lifetime`. A FIRE goes back to burning afterwards unless `return_after_explosion` is off; its saved `effect_type` is not rewritten, so a playtest never leaves a FIRE saved as an EXPLOSION.
2. The explosion sound (`assets/sounds/explode.mp3`) plays from where it is, at `explosion_volume`.
3. The light flashes (up to three times `light_intensity`) and eases to nothing with the fireball.
4. The screen shakes: `explosion_shake` at the blast, fading with the player's distance to nothing at four blast radii (never closer than 768 units), lasting 0.35–0.9 s.
5. Monsters hear it, at twice the reach of gunfire.
6. `OnExplode` fires, and the blast, if it has damage or force, hurts and pushes what is in its radius: the player, monsters and explosive props (which may go off in turn), and pushes `prop_physics` bodies. Nothing is pushed while physics is off.

**Heat haze.** Where an explosion goes off and over every FIRE Effect near the camera (within 2400 units), the frame behind is bent a little. A frame with haze is copied once and drawn over in at most two instanced draws, in both renderers.

## Explosive props (barrels)

A [`prop_physics`](https://github.com/ViciousSquid/Fio/wiki/Prop) with **Explodes** ticked (on its Properties tab) is set off by shots, projectiles, other explosions and its `Damage` and `Explode` inputs. When it explodes its model is removed and an EXPLOSION Effect is spawned where it was with the prop's explosion settings; that Effect is the fireball, light, sound, sparks, shake and blast. The **Oil Barrel** preset is the usual explosive prop. The **Explosive** section (its heading and every row below) appears only while **Explodes** is ticked; ticking it writes its settings into the map with their defaults.

| Key | Default | Panel | Meaning |
| :--- | :--- | :--- | :--- |
| `explosive` | `false` | **Explodes** | Damage can set it off |
| `explosive_health` | `20` | **Health** | Total damage it takes before it goes |
| `explosion_damage`, `explosion_radius`, `explosion_force` | `60`, `192.0`, `400.0` | **Damage**, **Radius**, **Push** | Its explosion's blast |
| `explosion_volume`, `explosion_shake` | `1.0`, `0.6` | **Volume**, **Shake** | As an Effect's |
| `heat_haze` | `true` | **Heat haze** | As an Effect's |
| `burn_time` | `4.0` s | **Burn time** | Seconds it burns, a fire on top and the fire loop playing, before it explodes (`OnBurn` as it catches). 0 explodes at once |
| `fuse` | `damage` | **Fuse** (needs a burn time) | `damage` (**Damage speeds it up**): catches with three quarters of its health gone, each further hit shortens the burn, and one hit of its whole health sets it off at once. `fixed`: catches once its health is gone and burns the whole time |
| `wreck` | `pieces` | **Wreck** | `pieces`: breaks into shards and is gone. `husk` (**Husk stays**): a scorched shell is knocked over and skids. `launched` (**Husk launched**): the shell is thrown. A husk needs physics; without it the model goes |
| `husk_launch` | `420.0` u/s | **Launch strength** | How hard a launched husk is thrown |
| `husk_time` | `10.0` s | **Husk time** | How long a husk lies before it goes |
| `debris` | `6` | **Debris** (0–8) | Shards thrown out by a barrel that breaks; they settle and go after 6 s |
| `scorch` | `true` | **Scorches the floor** | A burn mark under it, fading as blood does |
| `impact_damage` | `true` | **Hard knocks damage it** | A knock from 450 units/s up to all its health at 950 units/s: a barrel dropped from high enough, or thrown into a wall by a blast, goes off |

The flame on a burning barrel burns the player or a monster standing in it (5 damage every 0.5 s), and nothing puts it out. A barrel the player set off counts as the player's: monsters it hurts turn on the player. **Leaves flames behind** works on an explosive prop as on an Effect.

Prop outputs `OnBurn` and `OnExplode` fire as it catches and as it explodes; inputs `Explode` and `Damage` (amount) set it off or hurt it. See [Prop](https://github.com/ViciousSquid/Fio/wiki/Prop).

## Shaker

A **Shaker** shakes the screen when its `Shake` input fires (from a trigger, a button, a timer). The camera view wobbles with a small rotation and offset (at full intensity 2.5° and 4 units) that die away over its duration. The player, aim, physics and the world are untouched. Shakes overlap and add up, to at most full intensity.

| Key | Type | Default | Panel | Meaning |
| :--- | :--- | :--- | :--- | :--- |
| `intensity` | 0–1 | `0.5` | **Intensity** (0–100 %) | How hard it shakes |
| `duration` | seconds | `1.0` | **Duration** | How long it lasts, clamped to 0.05–10 |

The **Shake** group also has a test button that shakes the 3D view now, as it will in a game.

| Input | Parameter | Effect |
| :--- | :--- | :--- |
| `Shake` | intensity 0–1, optional | Starts a shake at the parameter's intensity, else its own. A disabled Shaker does nothing |
| `Stop` | — | Stops every shake now |

| Output | Fired when |
| :--- | :--- |
| `OnShake` | Each time it shakes the screen |

## See also

[Entities (Things)](https://github.com/ViciousSquid/Fio/wiki/Entities-(Things)) · [Prop](https://github.com/ViciousSquid/Fio/wiki/Prop) · [Soma physics](https://github.com/ViciousSquid/Fio/wiki/Physics) · [Spawner](https://github.com/ViciousSquid/Fio/wiki/Spawner) · [Triggers & The I/O Logic System](https://github.com/ViciousSquid/Fio/wiki/Triggers-&-The-I-O-Logic-System)
