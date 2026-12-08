> Applies to Fio 3.6.0.0 and later (plugin API 3.0).

<img width="192" height="164" alt="image" src="https://github.com/user-attachments/assets/255a1fa5-cb92-4d44-8d2e-0e14ce0bca88" />

# Soma

Soma is Fio's physics engine. *Soma* is Greek for "body", and that is the whole of its job: **Soma simulates bodies** — the `prop_physics` entities of a world, and brushes made `prop_physics`. They fall, slide, tip over, roll, bounce, stack, knock each other about, rest on slopes and terrain, and are pushed, carried and thrown by the player.

Since 3.6 Soma is a **rigid-body** engine: every body has an orientation and a spin as well as a position, so a box knocked onto its edge stands on its edge and a barrel on its side rolls on a true circle. It is core engine code, like the spatial grid: a play session creates a `Soma` over its `SpatialGrid` and drives it directly.

| | |
| :--- | :--- |
| What is a body | A `prop_physics`, or a brush made `prop_physics`. A plain [Prop](https://github.com/ViciousSquid/Fio/wiki/Prop) is scenery and never moves by physics |
| Where it lives | `engine/physics/`: `soma.py` (Soma and `PhysicsBody`), `rigid.py` (the dynamics), `rules.py` (the game's physics rules), `brush_body.py` (physics brushes), `setting.py` (the Off/Soma setting). The full design notes are `engine/physics/README.md` |
| The world it stands in | `engine/spatial_grid.py: SpatialGrid`, the single source of truth for where the world is. Soma asks it live and keeps no copy |
| Switch it off | **Settings → Play Modes → Physics: Off** (or `phys_mode off`). Off, Soma is not imported, no bodies are built, and a `prop_physics` is scenery |
| Console | `phys_mode`, `phys_gravity`, `phys_timescale`, `phys_friction`, `phys_damping`, `phys_sleep`, `phys_info`, `phys_reset` |
| Plugins | [Plugin API 3.0](https://github.com/ViciousSquid/Fio/wiki/Plugin-API): `api.physics`, `api.impulse`, `api.explode`, `api.body`, the `physics.*` events |
| Demo | `tools/physics_tower_trial.py` (`maps/physics_test.json`) |
| Benchmark | `tools/bench_physics.py` |
| Tests | `tests/physics/` |

## Prop and prop_physics

A **Prop** is scenery: a model or billboard that collides (Off, AABB or Mesh) and does nothing else. It has no physics settings and no Physics tab, and is never carried, collected or blown up. A model added from the Asset Browser is always a plain Prop.

A **`prop_physics`** is everything else: the Prop that is simulated, and the only one that can be carried, collected or explode. It is a Prop in every other way, has every I/O input, output and handler a Prop has, and maps save it as `prop_physics`.

A newly placed `prop_physics` starts out like Doom 3's `idMoveable`: a solid, carryable box that gravity pulls.

| Key | Type | Default | Meaning |
| :--- | :--- | :--- | :--- |
| `mass` | float | `1.0` | Scales pushes and bounce. 10 or more is **heavy** (see below). Scaling the body in the editor scales its mass with its volume: twice the size, eight times the mass |
| `gravity` | bool | `true` | Falls by the world's gravity |
| `friction` | float | `0.55` | Grip on what it rests on |
| `linear_damping` | float | `0.08` | Share of velocity lost per second |
| `angular_damping` | float | `0.12` | Share of spin lost per second |
| `bounciness` | float 0–1 | `0.0` | Share of impact speed kept, faded by mass |
| `no_collision` | bool | `false` | On, the body passes through walls and the player |
| `collision_shape` | `aabb` / `mesh` | `aabb` | `aabb` is a cheap box from the model's bounds. `mesh` uses the model's triangles, for other bodies to rest on |
| `rolls` | bool | `false` | The body is a **sphere**: it rolls like a ball |
| `topples` | bool | barrels: `true` | The body is an upright **cylinder**: knocked hard enough it falls over, lies on its side and rolls across its length. Picking it up stands it up again |
| `carry_enabled` | bool | `true` | The player can pick it up |
| `hidden`, `disabled` | bool | `false` | While set, the body is held (see [Held bodies](#held-bodies-and-big-world)) |

The **Ball** preset is a `prop_physics` that rolls and bounces (`rolls`, `bounciness` 0.5). The **Oil Barrel** topples, and burns and explodes when it is made explosive (see [Barrels](#barrels)).

Old maps that saved simulated Props as `prop` records are migrated with `tools/migrate_prop_physics.py` (`--check` in CI). A `prop` record that has not been migrated still loads as a `prop_physics`.

## Brushes made prop_physics

Right-click a brush in a 2D view and choose **Convert to prop_physics** (or tick *Is prop_physics* in its Behaviors). The brush becomes a physics object and **stays a brush**: it is moved, resized, clipped and textured like any other, and 2D views draw it green. **Convert back to brush** undoes it. Triggers, movers, doors and locked brushes cannot be converted.

| Key (on the brush) | Default | Meaning |
| :--- | :--- | :--- |
| `physics_density` | `1.0` | **Mass is volume times density**: a 64-unit cube of density 1 weighs 1, a 32-unit one 1/8, a 128-unit one 8. A clipped brush weighs what is left of it. Setting the mass by hand sets the density that gives it, so the mass keeps scaling when the brush is resized |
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
| **Falls and lands** | By the world's gravity (800 units/s², Quake 2's) |
| **Has a shape** | A box (the default, from the model's bounds), an upright cylinder (`topples`) or a sphere (`rolls`). The shape turns with the body |
| **Meets the world** | Brushes, slopes and terrain come from the grid. A body sliding over two floor brushes is not caught on the seam between them, and an angled brush is its true surface, not the box around it |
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
| **Pushing** | Walking into a light body pushes it. A walk pushes low on it, so a barrel slides; a run pushes high, so it tips. A ball is pushed away from where the player touched it, so one met off its middle goes off to the side |
| **Heavy bodies** | A body of mass 10 or more cannot be pushed or carried: it pushes the player. One that pins the player against a wall crushes them, and so does one that comes down on them from above. One landing beside the player, or glancing off their head, does not |
| **Carrying** | A carried body stays a body in the hands: it lags a fast swing and catches up, a wall stops it, and it shoves light bodies. A heavier one follows more slowly. Held too far from the hands for too long, it drops. A toppled barrel stands up when picked up |
| **Throwing** | Fire throws a carried body along the view with the same energy whatever its mass, so a heavier body goes less far. Thrown up from level ground: mass 1 about 760 units, mass 4 about 220, mass 9 about 115 |
| **Shooting** | A shot nudges the body it hits along the shot, by its damage over the body's mass: a shotgun blast moves a barrel of mass 1 a few units, one of mass 5 barely |

## Barrels

The oil barrel is the Doom 3-style moveable: it topples and rolls, and an explosive one burns and explodes. The feel comes from the dynamics, not scripts: a blast pushes each body at the point nearest the blast, so a barrel near the floor of an explosion is kicked over and spun, and explosive barrels set each other off.

| Key | Default | Meaning |
| :--- | :--- | :--- |
| `explosive` | `false` | Damage sets it alight; it burns for `burn_time` (4 s), then explodes. A barrel on fire always explodes |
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

> **Changed in 3.6:** Soma is no longer swappable. `register_physics`, `select_physics` and `phys_engine` are gone, and `engine/physics/api.py` and `registry.py` with them. The Physics setting is Off or Soma.

## Limitations

| | |
| :--- | :--- |
| **Three shapes** | A body is a box, a cylinder or a sphere, sized from its model's bounds. Mesh collision is for the world and for other bodies to rest on; a body of another shape moves as its box |
| **No joints** | Contacts are the only constraints: no ragdolls, hinges or ropes |
| **No continuous collision** | Substeps bound how far a body moves at once instead |
| **Crowded piles** | All contacts are solved together in a fixed number of passes. A tall stack holds and sleeps, but a pile pressed hard from the side takes a few steps to settle, and 160 boxes all awake cost about 15 ms a step |

Doom 3's `idMoveable`, `idPhysics_RigidBody` and `idBarrel` were used to understand the behaviour; no code was taken from them. Soma is written for Fio and is MIT licensed with the rest of it.
