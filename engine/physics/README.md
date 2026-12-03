# Soma

![Soma](Soma.png)

Soma (Greek: *body*) is Fio's physics engine. It simulates bodies: the
`prop_physics` entities of a Fio world. It is developed alongside Fio, behind a
contract of its own. Fio reaches it only through that contract and never
through Soma's internals.

| File | What it is |
|------|------------|
| `api.py` | **The contract.** `Physics` and `Body` protocols, what crosses them (`BODY_BRUSH`, `BODY_PROPERTIES`, `WORLD_QUERIES`), the optional members (`OPTIONAL_MEMBERS`), the game's rules (`HEAVY_MASS`, `PUSH_SCALE`, `CRUSH_DAMAGE`, `restitution`) and its version, `PHYSICS_CONTRACT_VERSION`. Stdlib only. |
| `registry.py` | Name → factory (`"Soma"` is built in), and the Physics setting (`PHYSICS_MODES`, `physics_mode_from`). |
| `bookkeeping.py` | Support graph and cell tracking, for a solver that does not keep its own. |
| `soma.py` | Soma itself: Basic, then the Advanced mode section. |

Two rules of the boundary. First, **the world belongs to the
`SpatialGrid`**: Soma asks the grid for the world and keeps no copy. Second, **a
moved body is handed back by assigning `entity.pos`**, which is what journals
the move.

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
properties (`BODY_PROPERTIES`):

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

## Two modes: Basic and Advanced

Soma is one engine with two modes. *Settings > Play Modes > Physics* chooses
between them, or turns physics off:

| Setting | |
|---|---|
| **Off** | No physics at all. Soma is not imported, no bodies are built, and nothing costs anything. A `prop_physics` is scenery. |
| **Soma Basic** | Light, for low-power hardware, and the default there. One step every 60 Hz logic tick. |
| **Soma Advanced** | For better hardware, and the default elsewhere. Basic, plus the contact solver, overlap recovery and a fixed 30 Hz step drawn smoothly between steps. |

The console's `phys_mode [off|basic|advanced]` is the same setting, and it is
saved. Switching between Basic and Advanced takes effect immediately; Off, or
turning physics back on from Off, takes effect from the next Play. Fio hands the
mode to the physics through the contract (`apply_physics_mode`). A physics
registered by a plugin that has no modes runs as it is.

### Basic

The light mode, unchanged in behaviour from Soma before modes existed:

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

What Basic does not do is take two bodies *out* of each other. A body inside
another has no face of it to stop at, so overlapping bodies stay overlapping.

### Advanced

Advanced is the same rows, broad phase, sweep, sleep and toppling as Basic, with
these additions:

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
- **A fixed 30 Hz step.** `step()` is still called once per 60 Hz logic tick.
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

## The contract's optional members

None of these are required, and `missing_members` never asks for them
(`OPTIONAL_MEMBERS` in `api.py`, contract 0.9.1):

| Member | |
|---|---|
| `modes` | The modes a physics can run in: Soma's are `('basic', 'advanced')`. |
| `mode` | Assignable: the mode it runs in. |
| `render_position(entity)` / `render_positions()` | Where a body is drawn, which may be between steps. Never written to the entity. |

## Performance

From `tools/bench_physics.py`: a floor with 1500 pillars and N bodies sliding
among them, with sleep disabled for the `awake` rows. *Step* is the median step,
and *per second* is that times the steps in a second (Basic runs 60, Advanced
30). These are microseconds on the development container, measured while the
test suite ran alongside. Compare the ratios, not the absolute numbers.

| Scenario | Bodies | Before: step | Basic: step | Advanced: step | Before: per second | Basic: per second | Advanced: per second |
|---|---:|---:|---:|---:|---:|---:|---:|
| awake | 1 | 239 | 253 | 291 | 14359 | 15171 | 8723 |
| awake | 4 | 515 | 380 | 433 | 30910 | 22790 | 13002 |
| awake | 10 | 464 | 562 | 618 | 27818 | 33745 | 18552 |
| awake | 16 | 577 | 625 | 785 | 34629 | 37488 | 23536 |
| awake | 64 | 725 | 756 | 1020 | 43512 | 45347 | 30602 |
| awake | 100 | 817 | 784 | 1122 | 49005 | 47067 | 33653 |
| awake | 256 | 1444 | 1453 | 1936 | 86642 | 87187 | 58068 |
| awake | 1024 | 3683 | 3549 | 6177 | 220967 | 212967 | 185310 |
| awake | 4096 | 17128 | 16837 | 37766 | 1027663 | 1010204 | 1132995 |
| asleep | 4096 | 8 | 8 | 14 | 506 | 478 | 429 |
| asleep+player | 4096 | 15 | 15 | 21 | 900 | 902 | 642 |
| one-awake | 4096 | 298 | 243 | 453 | 17852 | 14597 | 13597 |
| pile | 100 | 1289 | 1095 | 2609 | 77336 | 65692 | 78283 |
| recovery | 100 | 7 | 7 | 2680 | 401 | 437 | 80397 |

How to read it:

- **Basic is Soma as it was.** Its column matches *Before* within noise.
- **Advanced at rest costs nothing.** 4096 bodies asleep cost 14 µs a step,
  under half of Basic's cost per second.
- **Advanced with bodies awake:** each step costs more, because the contact
  solver is a second, contact-sized pass. At half the steps a second it is
  still cheaper per second, by 13–40%, up to about a thousand awake bodies. At
  4096 awake bodies it is about 12% dearer.
- **The pile and recovery rows are Advanced at work.** Basic leaves bodies
  placed overlapping where they are (asleep and costless) rather than parting
  them.

To reproduce:

```bash
python tools/bench_physics.py --mode basic
```

```bash
python tools/bench_physics.py --mode advanced
```

## Tests

| File | What it pins |
|---|---|
| `tests/physics/test_soma_advanced.py` | Advanced, as play sees it: <ul><li>collisions stop at contact, momentum is shared, heavy and carried bodies hold, bounce, stacking, piles</li><li>recovery: one origin, never launched, spawn, teleport and put-down, never into a wall</li><li>no tunnelling at 30 Hz; sleeping, dormant and carried states; the player between steps</li><li>barrels slide, topple, roll by distance and stand up</li><li>the clock: delivery-independent, bounded catch-up; drawing between steps; the Doom 3 feel</li></ul> |
| `tests/physics/test_bodies_meet_bodies.py`, `test_dynamic_bodies.py`, `test_barrels.py` and the rest | Basic, unchanged. |
| `tests/physics/test_physics_switch.py` | The setting: Off loads nothing; Basic and Advanced are Soma in each mode; old settings files; low-power default; the mode crosses only the contract. |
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
- **Cost of a crowded world.** A step of Advanced with many bodies awake costs
  more than a step of Basic, because the solver adds a second, contact-sized
  pass. Per second, Advanced is cheaper up to about a thousand awake bodies,
  and about 12% dearer at 4096. Basic remains the choice for weak hardware.
