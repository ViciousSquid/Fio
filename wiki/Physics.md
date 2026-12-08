> Applies to Fio 3.6.0.0.

<img width="192" height="164" alt="image" src="https://github.com/user-attachments/assets/255a1fa5-cb92-4d44-8d2e-0e14ce0bca88" />

# Soma

Soma is Fio's physics engine. *Soma* is Greek for "body", and that is the whole of its job: **Soma simulates bodies** — the `prop_physics` entities of a world, and brushes made `prop_physics`. They fall, slide, tip over, roll, bounce, stack, knock each other about, rest on slopes and terrain, and are pushed, carried and thrown by the player.

Soma is a **rigid-body** engine: every body has an orientation and a spin as well as a position, so a box knocked onto its edge stands on its edge and a barrel on its side rolls on a true circle. It is core engine code, like the spatial grid: a play session creates a `Soma` over its `SpatialGrid` and drives it directly.

| | |
| :--- | :--- |
| What is a body | A `prop_physics`, or a brush made `prop_physics`. A plain [Prop](https://github.com/ViciousSquid/Fio/wiki/Prop) is scenery and never moves by physics |
| Where it lives | `engine/physics/`: `soma.py` (Soma and `PhysicsBody`), `rigid.py` (the dynamics), `rules.py` (the game's physics rules), `brush_body.py` (physics brushes), `setting.py` (the Off/Soma setting). The full design notes are `engine/physics/README.md` |
| The world it stands in | `engine/spatial_grid.py: SpatialGrid`, the single source of truth for where the world is. Soma asks it live and keeps no copy. See [Spatial Grid](https://github.com/ViciousSquid/Fio/wiki/Spatial-Grid) |
| The rules | `engine/physics/rules.py`: gravity, the masses (kilograms), `push_speed`, `impact_damage`, `restitution`, the events |
| Switch it off | **Settings → Play Modes → Physics: Off** (or `phys_mode off`). Off, Soma is not imported, no bodies are built, and a `prop_physics` is scenery |
| Console | `phys_mode`, `phys_gravity`, `phys_timescale`, `phys_friction`, `phys_damping`, `phys_sleep`, `phys_info`, `phys_reset` |
| Plugins | [Plugin API 3.0](https://github.com/ViciousSquid/Fio/wiki/Plugin-API): `api.physics`, `api.impulse`, `api.explode`, `api.body`, the `physics.*` events |
| Demo | `tools/physics_tower_trial.py` (`maps/physics_test.json`) |
| Benchmark | `tools/bench_physics.py` |
| Tests | `tests/physics/` |

## Prop and prop_physics

A **Prop** is scenery: a model or billboard that collides (Off, AABB, Mesh or Simplified; see [Collision and Tool Textures](https://github.com/ViciousSquid/Fio/wiki/Collision-and-Tool-Textures)) and does nothing else. It has no physics settings and no Physics tab, and is never carried, collected or blown up. A model added from the Asset Browser is always a plain Prop.

A **`prop_physics`** is everything else: the Prop that is simulated, and the only one that can be carried, collected or explode. It is a Prop in every other way, has every I/O input, output and handler a Prop has, and maps save it as `prop_physics`.

A newly placed `prop_physics` starts out like Doom 3's `idMoveable`: a solid, carryable box that gravity pulls.

To turn Props into `prop_physics` (or back), select them, right-click in a 2D view and choose **Convert To > Prop Physics** (or **Convert To > Prop**). The model, look, name and connections are kept; going back to a Prop drops the physics, carrying, collecting and exploding settings.

| Key | Type | Default | Meaning |
| :--- | :--- | :--- | :--- |
| `mass` | float, kg | `20.0` | Kilograms (`STANDARD_MASS`). Scales pushes and bounce. 200 kg (`HEAVY_MASS`) or more is **heavy** (see below). The lightest a body can be is 0.2 kg. Scaling the body in the editor scales its mass with its volume: twice the size, eight times the mass |
| `gravity` | bool | `true` | Falls by the world's gravity |
| `friction` | float | `0.55` | Grip on what it rests on |
| `linear_damping` | float | `0.08` | Share of velocity lost per second |
| `angular_damping` | float | `0.12` | Share of spin lost per second |
| `bounciness` | float 0–1 | `0.0` | Share of impact speed kept, faded by mass: all of it at 20 kg or less, none at 200 kg |
| `no_collision` | bool | `false` | On, the body passes through walls and the player |
| `collision_shape` | `simple` | `simple` | Always **Simplified**: a few convex pieces fitted to the model (its collision file's, else generated). Every `prop_physics` is held to it, whether new, converted or loaded, whatever the map, a preset or a plugin asks for (`engine/prop_entity.py: physics_collision_shape`). The Physics tab shows the **Collision Shape** row disabled at Simplified; **Show** and **Edit** still work. A brush made `prop_physics` and an explosion's shards keep their own shapes |
| `rolls` | bool | `false` | The body is a **sphere**: it rolls like a ball |
| `topples` | bool | barrels: `true` | The body is an upright **cylinder**: knocked hard enough it falls over, lies on its side and rolls across its length. Picking it up stands it up again |
| `carry_enabled` | bool | `true` | The player can pick it up |
| `hidden`, `disabled` | bool | `false` | While set, the body is held (see [Held bodies](#held-bodies-and-big-world)) |

The **Ball** preset is a `prop_physics` that rolls and bounces (`rolls`, `bounciness` 0.5). The **Oil Barrel** topples, and burns and explodes when it is made explosive (see [Barrels](#barrels)).

Old maps that saved simulated Props as `prop` records are migrated with `tools/migrate_prop_physics.py` (`--check` in CI). A `prop` record that has not been migrated still loads as a `prop_physics`.

### Mass is kilograms

Mass is kilograms everywhere: maps, saves, the editor and Soma hold the same number. The world is about 81.5 units to the metre (800 units/s² against 9.81 m/s²), so the standard body, a 64-unit cube about 0.8 m across, is a 20 kg crate.

| Constant (`rules.py`) | Value | Meaning |
| :--- | ---: | :--- |
| `STANDARD_MASS` | 20 kg | A `prop_physics`' default, and the mass at which the engine's speeds are given: a blast's force, a shot's jolt and a throw are the speed they give a 20 kg body |
| `PLAYER_MASS` | 85 kg | What the player weighs |
| `MONSTER_MASS` | 85 kg | A walking monster. A monster's mass comes from its type; it is not a property |
| `FLYER_MASS` | 45 kg | A flying monster |
| `HEAVY_MASS` | 200 kg | At or above this a body cannot be pushed or carried, pushes the player, and does not bounce |
| `BOUNCE_MASS` | 20 kg | At or below this a body bounces by its whole `bounciness` |
| `MIN_MASS` | 0.2 kg | The lightest a body is |

A map saved now carries `"mass_unit": "kg"`. Maps and saves written before mass was kilograms have no marker, and stored the standard crate as 1: each stored `mass` is multiplied by 20 (`LEGACY_MASS_TO_KG`) as they load. The file itself is not changed until it is saved again.

## Brushes made prop_physics

Right-click a brush in a 2D view and choose **Convert To > Prop Physics** (or tick **Physics** in its Behaviours). The brush becomes a physics object and **stays a brush**: it is moved, resized, clipped and textured like any other, and 2D views draw it green. **Convert back to brush** undoes it. Triggers, movers, doors and locked brushes cannot be converted.

| Key (on the brush) | Default | Meaning |
| :--- | :--- | :--- |
| `physics_density` | `1.0` | **Mass is volume times density**: a 64-unit cube of density 1 weighs 20 kg, a 32-unit one 2.5 kg, a 128-unit one 160 kg. Density is a ratio, so brushes store no mass. A clipped brush weighs what is left of it. Setting the mass by hand sets the density that gives it, so the mass keeps scaling when the brush is resized |
| `physics_collision` | `mesh` | `mesh`: the brush's own shape, so a clipped brush is met on its own faces, turned with it. `aabb`: its box. An unclipped brush is its box either way |
| `physics_solid`, `physics_gravity` | `true` | |
| `physics_friction`, `physics_bounciness` | `0.55`, `0.0` | |
| `physics_linear_damping`, `physics_angular_damping` | `0.08`, `0.12` | |
| `physics_rolls`, `physics_topples` | `false` | |

In play the brush is a Soma body like any `prop_physics`: it falls, stacks, topples, is thrown by blasts and crushes. Soma hands its pose to the brush as a runtime transform, so rendering, shadows and collision follow the body. Nothing is written to its position: when play stops, the brush is back where it was built.

`tools/physics_tower_trial.py` builds the demonstration map `maps/physics_test.json`: eight crate brushes stacked beside an oil barrel, which is set alight, burns, explodes and knocks the bottom out of the tower. Run under Xvfb it takes screenshots:

```bash
xvfb-run -a python tools/physics_tower_trial.py out/
```

## What a body does

| | |
| :--- | :--- |
| **Falls and lands** | By the world's gravity (800 units/s², Quake 2's). Inside a [gravity volume](https://github.com/ViciousSquid/Fio/wiki/Gravity-Volumes) a body falls the way the volume says, and "down", "lying" and "standing up" are taken along its own gravity |
| **Has a shape** | A box (the default, from the model's bounds), an upright cylinder (`topples`) or a sphere (`rolls`). The shape turns with the body |
| **Meets the world** | Brushes, slopes, [curves](https://github.com/ViciousSquid/Fio/wiki/Curves) and terrain come from the grid. A body sliding over two floor brushes is not caught on the seam between them, and an angled brush is its true surface, not the box around it. A curve is a surface with no thickness: a body is kept on the side of it that it was on. A clip brush stops a body only when its **Blocks** includes Physics Props (`clip_filters`; see [Collision and Tool Textures](https://github.com/ViciousSquid/Fio/wiki/Collision-and-Tool-Textures)) |
| **Meets other bodies** | Bodies stack, block each other and share momentum, by mass and inertia: a box pushed high tips, a barrel pushed low slides. What rests on a body wakes and falls when that body is knocked away |
| **Rolls** | A round body rolls down slopes and slows by rolling resistance: a barrel rolling at 100 units/s stops in under two seconds. A ball glances off the bodies it hits, as billiard balls do, but grips the ground it rolls on |
| **Is fast** | A fast body takes a step in up to four substeps, so it never moves more than its own half-size at once and cannot pass through a wall. Only the bodies that need substeps take them |
| **Sleeps** | A body slow enough for long enough, held up by enough contacts, stops being simulated until something disturbs it. A sleeping world costs almost nothing |

Bodies placed overlapping in the map are parted gently, never launched.

## The player and bodies

The player keeps Quake 2 movement; bodies are more things for it to collide with.

| | |
| :--- | :--- |
| **Standing and riding** | The player stands on bodies, and is carried with a body that moves under them. Not on a ball: round all over, it has nowhere on top to stand, and the player slides off |
| **Pushing** | Walking into a light body pushes it as momentum says (`push_speed`): at the player's speed times 85 / (85 + mass), so a 20 kg crate goes at 85/105 of it. A walk pushes low on it, so a barrel slides; a run pushes high, so it tips. A ball is pushed away from where the player touched it, so one met off its middle goes off to the side |
| **Heavy bodies** | A body of 200 kg or more cannot be pushed or carried: it pushes the player. One that pins the player against a wall crushes them, and so does one that comes down on them from above. One landing beside the player, or glancing off their head, does not |
| **Carrying** | A carried body stays a body in the hands: it lags a fast swing and catches up, a wall stops it, and it shoves light bodies. A heavier one follows more slowly. Held too far from the hands for too long, it drops. A toppled barrel stands up when picked up |
| **Throwing** | Fire throws a carried body along the view with the same energy whatever its mass, so a heavier body goes less far. Thrown up from level ground: 20 kg about 760 units, 80 kg about 220, 180 kg about 115 |
| **Shooting** | A shot nudges the body it hits along the shot, by its damage over the body's mass: a shotgun blast moves a 20 kg barrel a few units, a 100 kg one barely |

## Monsters and bodies

Monsters and bodies meet by momentum, as the player and bodies do (`engine/monster_physics.py`, run right after each Soma step).

| | |
| :--- | :--- |
| **Hurt by bodies** | A body that runs into a monster hurts it by its momentum, mass times closing speed, once as it comes into contact. Up to 6,000 kg·units/s it does nothing (a 20 kg crate at 300 units/s); past that, 1 damage per 200 (`impact_damage`). A 20 kg crate dropped 1 m does about 7; a 200 kg body dropped 3 m kills |
| **Crushed** | A heavy body closing fast on a monster with a wall, floor or ceiling behind it crushes it, as it crushes the player |
| **Pushing** | A light body and a monster share momentum. A monster walking into a light body pushes it at `push_speed` with the monster's mass; a heavy body shoves the monster out of its way |
| **Blame** | If the player carried, threw, dropped or pushed the body, the player is to blame for the hurt; otherwise nobody is, and a monster that lives goes to look where it came from |

## Barrels

The oil barrel is the Doom 3-style moveable: it topples and rolls, and an explosive one burns and explodes. The feel comes from the dynamics, not scripts: a blast pushes each body at the point nearest the blast, so a barrel near the floor of an explosion is kicked over and spun, and explosive barrels set each other off.

| Key | Default | Meaning |
| :--- | :--- | :--- |
| `explosive` | `false` | The **Explodes** checkbox (the Explosive section shows only while it is ticked). Damage sets it alight; it burns for `burn_time` (4 s), then explodes. A barrel on fire always explodes |
| `wreck` | `pieces` | What is left. `pieces`: the barrel goes and shards of its wall are thrown out as debris. `husk`: the barrel stays, scorched and whole, knocked over and skidding. `launched`: the husk is thrown into the air |
| `husk_time` | `10` s | How long a husk lies before it goes |
| `debris` | `6` | Shards thrown out by a barrel that breaks (`pieces`). A husk stays whole |
| `impact_damage` | `true` | A hard knock damages it: a barrel dropped from high enough, or hurled into a wall by a blast, goes off |
| `heat_haze` | `true` | Its explosion bends the air where it goes off (the flame of a burning barrel shimmers as any fire does) |

Explosions, damage, line of sight and chain reactions belong to Fio's explosion system (`engine/explosions.py`). Older maps' `leaves_husk: true` reads as `wreck: launched`, `false` as `pieces`.

## Held bodies and Big World

A body that is `hidden` or `disabled`, or whose simulation tier is DISTANT or DORMANT, is **held**: kept exactly where it is with the velocity it had, and carried on from there when the flag clears or the tier comes back. Soma hears of these changes through the engine's change journal and nowhere else, so a plugin changes them with `set_flag` / `clear_flag`, not by writing to `entity.properties`.

A DISTANT body is solid and immovable to bodies that run into it; a hidden or disabled one is out of play, so bodies pass through it. With [Big World](https://github.com/ViciousSquid/Fio/wiki/BigWorld-Plugin), parking a cell holds its bodies, and a body that rolls across a cell boundary is re-filed in that cell (`physics.crossed_cell`). Parked brushes stay solid, so a body never falls through a parked floor.

## Timing

Soma steps at a fixed **30 Hz**, called from the 60 Hz logic tick, with at most two catch-up steps per call: a stall slows bodies down rather than spiralling. The result is identical however unevenly the frames arrive. Between steps the renderer draws each moving body blended between its last two poses (position linearly, orientation along the shortest arc), so motion is smooth at any frame rate without changing the simulation.

## Measuring

`python tools/bench_physics.py`: a floor with 1,500 pillars and N bodies sliding among them, never allowed to sleep. Median step in microseconds on the development container. The machine moves the numbers; compare the ratios.

| Scenario | Bodies | Step (µs) |
| :--- | ---: | ---: |
| awake | 1 | 291 |
| awake | 16 | 785 |
| awake | 64 | 1,020 |
| awake | 256 | 1,936 |
| awake | 1,024 | 6,177 |
| awake | 4,096 | 37,766 |
| asleep | 4,096 | 14 |
| asleep, with the player | 4,096 | 21 |
| one awake among | 4,096 | 453 |
| pile | 100 | 2,609 |

In the physics tower trial, with the barrel left as a husk, the first second after the blast costs 2.7 ms a step (median) and the tower standing costs 0.007 ms.

## For plugins

A plugin talks to Soma through [plugin API 3.0](https://github.com/ViciousSquid/Fio/wiki/Plugin-API):

```python
def connect(self, host):
    host.on("physics.contact", self.on_contact)       # recorded only while subscribed

def on_contact(self, event):
    if event.data["speed"] > 400.0:
        self.api.explode(event.data["entity"].pos, 300.0, 600.0)
```

| | |
| :--- | :--- |
| `api.physics` | This session's `Soma`. World controls (`gravity`, `time_scale`, `friction_scale`, `damping_scale`, `sleep_enabled`), `wake`, `set_kinematic`, `sync_entity_position`, `on_rest`, `topple`, `stand`. `api.soma` is the same object |
| `api.impulse(entity, vector)`, `api.explode(centre, radius, strength)` | Push one body, or every body near a point |
| `api.bodies_near(point, radius)`, `api.bodies_in_box(lo, hi)`, `api.raycast_bodies(origin, direction, reach)` | Find bodies |
| `api.body(entity)` | One body, live: `velocity`, `angular_velocity`, `position`, `orientation`, `shape`, `mass`, `friction`, `awake`, `grounded`, `resting_on`, `toppled`, `kinematic` |
| `api.spatial_grid` | The world the physics asks: brushes, movers and doors where they are now, water |
| Events | `physics.rest`, `physics.landed`, `physics.contact`, `physics.toppled`, `physics.crossed_cell` |

A `prop_physics` created with `api.spawn` during play gets a body.

**With physics switched off** (or outside Play) nothing a plugin asks fails: `api.physics` is a stand-in that does nothing (a query finds no bodies, a push pushes nothing, a control is accepted and forgotten), and the helpers above answer `False`, `[]` or `None`. `if api.physics:` and `api.physics_enabled` say whether Soma is running. Fetch `api.physics` when you use it rather than keeping it: each play session has its own.

Soma is not swappable: there is no `register_physics`, `select_physics` or `phys_engine`. The Physics setting is Off or Soma (`[Settings] physics_mode`; an older `physics` on/off key is still read).

## Limitations

| | |
| :--- | :--- |
| **Three shapes** | A body moves as a box, a cylinder or a sphere, sized from its model's bounds. Its Simplified pieces are the collision the world builds for it; a body of another shape still moves as its box |
| **No joints** | Contacts are the only constraints: no ragdolls, hinges or ropes |
| **No continuous collision** | Substeps bound how far a body moves at once instead |
| **Crowded piles** | All contacts are solved together in a fixed number of passes. A tall stack holds and sleeps, but a pile pressed hard from the side takes a few steps to settle, and 160 boxes all awake cost about 15 ms a step |

Doom 3's `idMoveable`, `idPhysics_RigidBody` and `idBarrel` were used to understand the behaviour; no code was taken from them. Soma is written for Fio and is MIT licensed with the rest of it.
