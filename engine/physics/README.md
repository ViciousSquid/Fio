# Soma

![Soma](Soma.png)

Soma (Greek: *body*) is Fio's physics engine. It simulates bodies: the
`prop_physics` entities of a Fio world. It is core engine code, like the
spatial grid: a play session creates a `Soma` over its `SpatialGrid` and
drives it directly, and the rest of the engine (props, explosions, combat, the
renderer's interpolation) calls it directly too.

| File | What it is |
|------|------------|
| `soma.py` | Soma itself (`Soma`, `PhysicsBody`): the step, then the contacts, recovery and fixed step section. |
| `rules.py` | The game's physics rules, shared with the player and monsters: `SV_GRAVITY`, `HEAVY_MASS`, `PUSH_SCALE`, `CRUSH_DAMAGE`, `restitution`, `world_gravity`, and the events Soma reports, `PHYSICS_EVENTS`. Stdlib only. |
| `setting.py` | The Physics setting, Off or Soma (`PHYSICS_MODES`, `physics_mode_from`). Stdlib only. |

`engine.physics` exports all of it. Two rules hold throughout. First, **the
world belongs to the `SpatialGrid`**: Soma asks the grid for the world, live,
and keeps no copy. Second, **a moved body is handed back by assigning
`entity.pos`**, which is what journals the move.

## What it simulates: `prop_physics`

A **Prop** is scenery: a model or billboard in the world that collides --
Off, AABB or Mesh (the default) -- and does nothing else. It **never moves by
physics**, and is never carried, collected or blown up. A **`prop_physics`**
is everything else: the Prop that is simulated, and the only one that can be
carried, collected or explode. It is a Prop in every other way
(`isinstance(x, Prop)`) and maps save it as `prop_physics`. Both classes live
in `engine/prop_entity.py`. A model added from the Asset Browser is always a
plain Prop.

A newly placed `prop_physics` starts out like Doom 3's `idMoveable`: a solid,
carryable box that the world's gravity pulls. Its material is read from its
properties:

| Property | Default | |
|---|---|---|
| `mass` | 1.0 | Scales pushes and bounce. At `HEAVY_MASS` (10) or more, the player cannot push it and it pushes the player. |
| `gravity` | on | Falls by the world's gravity. |
| `friction` | 0.55 | Surface friction while grounded. |
| `linear_damping` | 0.08 | Velocity lost per second. |
| `bounciness` | 0.0 | Share of impact speed kept, faded by mass. |
| `no_collision` | off | Off means solid. On, the body passes through walls and the player. |
| `collision_shape` | `aabb` | A cheap box from the model's bounds. `mesh` uses the model's triangles, for other bodies to rest on. |
| `rolls` | off | Turns by the distance it travels, like a ball. |
| `topples` | barrels | Falls over when knocked, lies on its side and rolls across its length. Picking it up stands it up again. |

Old maps that saved such Props as `prop` records -- with physics, or
carryable, collectible or explosive -- were migrated with
`tools/migrate_prop_physics.py`. That tool rewrites the type tokens, gives a
record that had no physics `physics_enabled` (and, if it collides with
nothing, `gravity` off, so it keeps still where it was put), and keeps the
file's layout; run it with `--check` in CI. A `prop` record that has not been
migrated still loads as a `prop_physics`, converted the same way.

**The I/O system treats the two alike.** `editor.io_system.IO_TYPE_ALIASES`
maps `prop_physics` to `prop` everywhere an entity is turned into an I/O type.
A `prop_physics` therefore has every input, output, handler and validation rule
a Prop has, and fields a plugin adds to Props appear on it too.

## Hidden, disabled, simulation tiers and streaming

A body that is `hidden` or `disabled`, or whose simulation tier
(`engine.spatial.SIM_TIER_KEY`) is DISTANT or DORMANT, is **held**: not
integrated, not woken, kept exactly where it is with the velocity it had. It
carries on from there when the flag clears or its tier comes back to NEAR or
ACTIVE, which Soma hears of through the change journal alone. A held body is
never moved by another: a DISTANT one is solid and immovable to the bodies
that run into it, and a `hidden` or `disabled` one is out of play, so they
pass through it. A world with no streaming layer stamps no
tier, and every body reads NEAR.

That is how Big World's parking and tiers reach Soma: parking a cell sets
`hidden` and `disabled` on its entities and stamps them DORMANT, and the tier
classifier stamps the resident ones. Parked brushes stay solid -- the spatial
grid builds collision from a brush's *authored* `hidden` -- so a body never
falls through a parked floor.

Bodies move on their own, and a streaming layer files entities by cell. After
each step the engine asks Soma which bodies crossed a cell boundary
(`entities_that_changed_cell()`), re-files them in the Prop index, and emits
them to plugins as `physics.crossed_cell` (`entities`). Big World re-files the
same bodies: one that rolls out of the live region is parked at its edge, and
one that rolls into another resident cell takes that cell's tier. See
`plugins/bigworld/README.md`.

## The Physics setting

*Settings > Play Modes > Physics* turns Soma on or off:

| Setting | |
|---|---|
| **Off** | No physics at all. Soma is not imported, no bodies are built, and nothing costs anything. A `prop_physics` is scenery. |
| **Soma** | The default. Bodies are simulated at a fixed 30 Hz step and drawn smoothly between steps. |

The console's `phys_mode [off|soma]` is the same setting, and it is saved. It
takes effect from the next Play.

## How Soma works

- **Rows, not objects.** Body state is NumPy structure-of-arrays, gathered
  once a step for the awake rows only. Sleeping bodies cost nothing.
- **One broad phase.** Each awake body's whole move is paired once a step with
  the grid's brushes (`box_pairs`) and with nearby bodies from Soma's own
  cell-sorted body index. Nothing is all-pairs.
- **A swept move, axis by axis.** A body stops at the first face it reaches,
  `CONTACT_SKIN` short of it, so a fast body cannot step over a thin wall.
  Slopes and terrain come from the grid's column queries.
- **Bodies meet bodies.** A body that is run into is knocked on with the
  momentum the two share, and its bounciness parts them again. A heavy body
  barely notices a light one.
- **Floors, support and sleep.** Five support points per body; another body's
  top is a floor. When a body moves, whatever rests on it wakes. A body at rest
  on something that is itself at rest goes to sleep.
- **Toppling and rolling.** Toppling is a decision rather than a simulation:
  the box swaps two dimensions and plays a quarter turn. A lying barrel rolls
  across its length and slides along it.
- **Contact solver.** After each step, the bodies that were awake (or were just
  placed) are paired, through the body index, with the solid bodies near them.
  - **Each pair once, in a fixed order:** smaller row first, sorted, so a pair
    is never answered twice.
  - **Separation:** along the axis the boxes overlap least, split by inverse
    mass.
  - **What never moves:**
    - Carried (kinematic) bodies.
    - A body that a correction would push into a wall.
    - A grounded body is never pushed down into its floor.
  - **A pair still closing:** gets one impulse, `(1 + e)` times the closing
    speed over the summed inverse masses, where `e` is the larger restitution.
    It also gets a tangential friction impulse no larger than that.
  - **Passes:** `SOLVER_ITERATIONS` (4) Jacobi passes, averaged per body.
  - **No jitter:** corrections under `MIN_CORRECTION` are dropped, so a body
    is never woken by nudges too small to move it.
- **Overlap recovery.** A body that was registered, teleported
  (`sync_entity_position`) or put down is remembered until the solver finds it
  clear.
  - **Never launched:** separation changes position only and adds no velocity.
  - **Bounded:** at most `RECOVERY_SPEED` (240 units a second), and given up
    after `RECOVERY_STEPS` (90). Bodies wedged between walls stop trying, then
    sleep.
  - **Bodies at one origin** part along a fixed direction: the lower row
    toward minus and the higher toward plus, along the axis they overlap least.
    Nothing is random.
- **A fixed 30 Hz step.** `step()` is called once per 60 Hz logic tick.
  - **Fixed step:** it accumulates the time and simulates in whole `FIXED_DT`
    (1/30 s) steps, keeping the remainder.
  - **Bounded catch-up:** at most `MAX_CATCHUP_STEPS` (2) per call. Beyond
    that the time is dropped, so a stall slows the bodies rather than spiralling.
  - **Same result however the time arrives:** a ragged or uneven frame
    delivery gives bit-identical results to even ticks.
  - **The player between steps:** on ticks between steps, a body the player
    walks into is pushed out of the player where it has room, and given the
    push. Otherwise the player is stopped at it.
- **Drawing between steps.** `render_positions()` blends each body that moved in
  the last step between that step and the next, by `interpolation_alpha`.
  - **Projection only:** the logic thread writes those positions into the
    renderer's entity table, which nothing reads back. An entity's `pos` and
    the change journal stay the simulation's own.
  - **Put back:** a row returns to its entity's position once the body stops.
  - **Teleports:** a body that was teleported is drawn where it was put, not
    on its way there.
- **Rate-independent damping and rolling.** Damping is `exp(-damping · dt)`,
  and a rolling body turns by the distance it actually travelled (angle =
  distance / radius). Both come out the same however the time is cut into
  steps.
- **The Doom 3 barrel feel.**
  - **Blasts:** a hard enough push (`impulse` or `impulse_radial` past
    `TOPPLE_SPEED`) knocks an upright barrel over at once, in the air, so it
    lands on its side and rolls away.
  - **Shots:** a shot jolts the `prop_physics` it hits, along the shot.
  - **Gameplay unchanged:** explosions, damage, line of sight and chain
    reactions are still Fio's explosion system (`engine/explosions.py`).

## Performance

From `tools/bench_physics.py`: a floor with 1500 pillars and N bodies sliding
among them, with sleep disabled for the `awake` rows. *Step* is the median step,
and *per second* is that times the 30 steps in a second. These are microseconds
on the development container, measured while the test suite ran alongside.
Compare the ratios, not the absolute numbers.

| Scenario | Bodies | Step | Per second |
|---|---:|---:|---:|
| awake | 1 | 291 | 8723 |
| awake | 4 | 433 | 13002 |
| awake | 10 | 618 | 18552 |
| awake | 16 | 785 | 23536 |
| awake | 64 | 1020 | 30602 |
| awake | 100 | 1122 | 33653 |
| awake | 256 | 1936 | 58068 |
| awake | 1024 | 6177 | 185310 |
| awake | 4096 | 37766 | 1132995 |
| asleep | 4096 | 14 | 429 |
| asleep+player | 4096 | 21 | 642 |
| one-awake | 4096 | 453 | 13597 |
| pile | 100 | 2609 | 78283 |
| recovery | 100 | 2680 | 80397 |

How to read it:

- **At rest costs nothing.** 4096 bodies asleep cost 14 µs a step.
- **With bodies awake** each step pays for the contact solver, a second,
  contact-sized pass; the 30 Hz step halves how often it is paid.
- **The pile and recovery rows are the solver at work:** bodies pressing on
  one another, and bodies placed overlapping being parted.

To reproduce:

```bash
python tools/bench_physics.py
```

## Tests

| File | What it pins |
|---|---|
| `tests/physics/test_soma_solver.py` | Soma as play sees it: <ul><li>collisions stop at contact, momentum is shared, heavy and carried bodies hold, bounce, stacking, piles</li><li>recovery: one origin, never launched, spawn, teleport and put-down, never into a wall</li><li>no tunnelling at 30 Hz; sleeping, dormant and carried states; the player between steps</li><li>barrels slide, topple, roll by distance and stand up</li><li>the clock: delivery-independent, bounded catch-up; drawing between steps; the Doom 3 feel</li></ul> |
| `tests/physics/test_bodies_meet_bodies.py`, `test_dynamic_bodies.py`, `test_barrels.py` and the rest | The sweep, support, sleep, toppling and rolling. |
| `tests/physics/test_physics_switch.py` | The setting: Off loads nothing; Soma is Soma; old settings files. |
| `tests/engine/test_prop_physics.py` | Prop and `prop_physics` (scenery and everything else), the loaders, the migrated maps, and the I/O audit. |
| `tests/console/test_phys_mode.py` | `phys_mode`. |

## Doom 3 (`idMoveable`, `idPhysics_RigidBody`, `idBarrel`) as reference

Doom 3 was used to understand behaviour; no code was taken from it.

**Adopted**

- Impulse-based response: an impulse along the contact normal from the
  closing speed, inverse masses and restitution, with friction bounded by the
  normal impulse.
- Rest: a body at rest stops being simulated until something disturbs it, and
  a body that moves wakes whatever rests on it.
- A cheap collision model separate from the rendered model (the AABB).
- Generic movable physics kept separate from barrel and explosive gameplay.
- The moveable's spawn defaults for `prop_physics`: solid, gravity, a clip model.
- Barrels that topple from a hard push, roll on their side, and jolt when shot.

**Deliberately excluded**

- Full six-degree-of-freedom rigid-body dynamics, inertia tensors and contact
  manifolds. Ordinary props do not need them, and they cost Python a great deal.
  Toppling and rolling stay decisions plus animation.
- Per-triangle dynamic collision. Mesh is for resting on and against, not
  between moving bodies.
- Collision damage, `minDamageVelocity` and `maxDamageVelocity`, broken models,
  debris, burning barrels, initial splines and the `notPushable` and `nodrop`
  keys. These are gameplay, and are candidates for later work in the explosion
  system rather than in Soma.

## Limitations

- **Boxes only.** Bodies meet each other as axis-aligned boxes: a lying barrel
  is a box, and a ball is a box that rolls. Mesh bodies are met by their
  surface while they stand as made.
- **Stack convergence.** The solver is four Jacobi passes. A tall stack pressed
  from the side may take a few steps to settle rather than one.
- **Player push between steps.** On ticks between 30 Hz steps, a push only
  moves the body out of the player and sets its velocity. The body travels at
  the next step, at most 1/30 s later.
- **Cost of a crowded world.** A step with many bodies awake pays for the
  solver's second, contact-sized pass; at 4096 awake bodies that is about
  38 ms a step.
