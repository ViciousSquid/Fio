# Soma

![Soma](Soma.png)

Soma (Greek: *body*) is Fio's physics engine. It simulates bodies: the
`prop_physics` entities of a Fio world. It is core engine code, like the
spatial grid: a play session creates a `Soma` over its `SpatialGrid` and
drives it directly, and the rest of the engine (props, explosions, combat, the
renderer's interpolation) calls it directly too.

| File | What it is |
|------|------------|
| `soma.py` | Soma itself (`Soma`, `PhysicsBody`): bodies in and out, the fixed step, flags and tiers, events, the player, drawing between steps. |
| `rigid.py` | The rigid-body dynamics: shapes, contacts, impulses, separation and rest. Arrays in, arrays out; it knows the world only through the grid. |
| `rules.py` | The game's physics rules, shared with the player and monsters: `SV_GRAVITY`, the masses (`STANDARD_MASS`, `PLAYER_MASS`, `HEAVY_MASS`, `BOUNCE_MASS`, `MIN_MASS`, all kilograms, and `LEGACY_MASS_TO_KG`), `push_speed`, `CRUSH_DAMAGE`, `restitution`, `world_gravity`, and the events Soma reports, `PHYSICS_EVENTS`. Stdlib only. |
| `setting.py` | The Physics setting, Off or Soma (`PHYSICS_MODES`, `physics_mode_from`). Stdlib only. |

`engine.physics` exports all of it. Two rules hold throughout. First, **the
world belongs to the `SpatialGrid`**: Soma asks the grid for the world, live,
and keeps no copy. Second, **a moved body is handed back by assigning
`entity.pos`**, which is what journals the move.

## What it simulates: `prop_physics`

A **Prop** is scenery: a model or billboard in the world that collides --
Off, AABB or Mesh (the default) -- and does nothing else. It **never moves by
physics**, and is never carried, collected or blown up, so it has no physics
settings at all: no mass, gravity, friction, carrying, collecting or exploding
(`is_physics_setting`), and no Physics tab in the editor. A **`prop_physics`**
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
| `mass` | 20.0 | Kilograms (`STANDARD_MASS`). Scales pushes and bounce. At `HEAVY_MASS` (200 kg) or more, the player cannot push it and it pushes the player. Scaling the body in the editor scales its mass with its volume (twice the size, eight times the mass). |
| `gravity` | on | Falls by the world's gravity. |
| `friction` | 0.55 | Surface friction while grounded. |
| `linear_damping` | 0.08 | Velocity lost per second. |
| `bounciness` | 0.0 | Share of impact speed kept, faded by mass: whole at 20 kg (`BOUNCE_MASS`) or less, nothing at `HEAVY_MASS`. |
| `no_collision` | off | Off means solid. On, the body passes through walls and the player. |
| `collision_shape` | `aabb` | A cheap box from the model's bounds. `mesh` uses the model's triangles, for other bodies to rest on. |
| `rolls` | off | The body is a sphere: it rolls, like a ball. |
| `topples` | barrels | The body is an upright cylinder: knocked hard enough it falls over, lies on its side and rolls across its length. Picking it up stands it up again. |

Old maps that saved such Props as `prop` records -- with physics, or
carryable, collectible or explosive -- were migrated with
`tools/migrate_prop_physics.py`. That tool rewrites the type tokens, gives a
record that had no physics `physics_enabled` (and, if it collides with
nothing, `gravity` off, so it keeps still where it was put), takes every
physics setting off the records that stay scenery, and keeps the file's
layout; run it with `--check` in CI. A `prop` record that has not been
migrated still loads as a `prop_physics`, converted the same way.

**The I/O system treats the two alike.** `editor.io_system.IO_TYPE_ALIASES`
maps `prop_physics` to `prop` everywhere an entity is turned into an I/O type.
A `prop_physics` therefore has every input, output, handler and validation rule
a Prop has, and fields a plugin adds to Props appear on it too.

### A brush made `prop_physics`

Right-click a brush in a 2D view and choose **Convert to prop_physics** (or
tick *Is prop_physics* in its Behaviors): the brush becomes a physics object
and **stays a brush** -- moved, resized, clipped and textured like any other.
2D views draw it green (doors are orange, movers blue). On a brush, the menu
offers only the conversion, not a new `prop_physics`; **Convert back to brush**
undoes it. Triggers, movers, doors and locked brushes are not converted.
`engine/physics/brush_body.py` holds it all.

Its settings are on its **Physics** tab and saved on the brush under
`physics_` names. **Its mass is its volume times its density**: a 64-unit
cube of density 1 weighs 20 kg, a 32-unit one 2.5 kg, a 128-unit one 160 kg,
so a small physics brush behaves as a small box. Density is a ratio (1 is
the standard), so brushes store no mass. A clipped brush weighs what is left of
it. Setting the mass by hand sets the density that gives it, so the mass
keeps scaling when the brush is resized afterwards.

**Mass is kilograms everywhere**: maps, saves, the editor and Soma hold the
same number (`engine/physics/rules.py`). The 64-unit cube is a 20 kg crate
(`STANDARD_MASS`), the player weighs `PLAYER_MASS` (85 kg) and the push limit
(`HEAVY_MASS`) is 200 kg. The world is about 81.5 units to the metre
(`SV_GRAVITY` against 9.81 m/s²), so that cube is about 0.8 m across.
Speeds the engine gives bodies (a blast's `explosion_force`, a throw, a held
body's limits, rolling resistance) are given for a 20 kg body, so content
plays as it did when that crate weighed 1. Impulses (`impulse`,
`impulse_radial`, `SHOT_PUSH`) are kg × units a second.

Maps and saves written before kilograms held mass in a unit of its own (the
standard crate weighing 1). A map saved now carries `"mass_unit": "kg"`
(`engine.prop_entity.MASS_UNIT_KEY`); one without it has each stored `mass`
multiplied by `LEGACY_MASS_TO_KG` (20) as it loads (`EditorState.load_from_data`,
the Fio Player's `player/world.py`, every record of a streamed Big World), the
document itself untouched, so loading it twice never multiplies twice. Saves
carry the same top-level marker (`engine.savegame.migrate_masses`, run by
`read` and every restore).

Collision is **Mesh** by default: the brush's own shape. An unclipped brush is
its box either way; a clipped one is met by the player on its own faces,
turned with it. **AABB** makes it its box.

In play the brush is a Soma body like any `prop_physics` (falls, stacks,
topples, is thrown by blasts, crushes); Soma hands its pose to the brush as a
runtime transform, so the world, the shadows and collision draw it where its
body is. Nothing is written to `pos`: when play stops it is back where it was
built. The play-only keys (`brush_body.PLAY_KEYS`) are never saved.

`tools/physics_tower_trial.py` is the demonstration (`maps/physics_test.json`):
eight crate brushes of slightly different sizes stacked by an oil barrel,
which is set alight, burns, explodes and knocks the bottom of the tower out.
Run under Xvfb it takes screenshots:

```bash
xvfb-run -a python tools/physics_tower_trial.py out/
```

What it costs (offscreen, development container, physics step at 30 Hz,
median / worst). The barrel is a husk (it stays, whole: 9 bodies awake after
the blast), or with `run_trial(app, wreck='pieces')` one that breaks into six
shards (14). *Before* is before the substep work below, with a husk barrel
that still threw six shards (15 bodies):

| Phase | Before | Husk | Pieces |
|---|---:|---:|---:|
| Tower standing, barrel burning (all asleep) | 0.007 / 0.03 ms | 0.007 / 0.01 ms | 0.007 / 0.04 ms |
| First second after the blast | 9.7 / 15 ms | 2.7 / 3.4 ms | 3.0 / 7.0 ms |
| Seconds 1-4 (settling) | 3.5 / 11 ms | 1.7 / 3.7 ms | 2.3 / 3.6 ms |

Where it went: the shards are thin (2.4 units) and thrown at about 600 units
a second, so they wanted four substeps -- and every awake body in the world
took all four with them. Now **only the bodies that need substeps take
them**; the rest move once, a whole step, in the last substep. And a
**thin body near only thick ones** goes as far as the thinnest of them at
once (passing through takes going through the thinner of the two). A
blast's shards (`is_debris`), near no body at all, go a whole step: the
world's boxes are caught by the sweep, and only a clipped brush or a mesh
near them keeps them to their own size. Any other body near nothing keeps
its own-size substeps: they are how piles settle and barrels fall the way
they were pushed. Forcing NumPy for every small-N path was 10-50% slower
here: the loops below the crossovers win.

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

- **Rigid bodies.** Each body is one rigid shape with a mass, a diagonal
  inertia, a position, an orientation (a quaternion), a velocity and a spin.
  - **Shapes:** a box (the default, from the model's own bounds), an upright
    cylinder (`topples`: a barrel) or a sphere (`rolls`: a ball). The shape
    turns with the body: a box knocked onto its edge stands on its edge, a
    barrel on its side rolls on a true circle.
  - **No joints.** Contacts are the only constraints. Ragdolls, hinges and
    articulated bodies are not part of Soma.
- **Rows, not objects.** Body state is NumPy structure-of-arrays, gathered
  once a step for the awake rows only. Sleeping bodies cost nothing.
- **Contacts are points.** A box is its eight corners; a cylinder its two
  rims and the lowest point of each rim; a sphere fourteen points at its
  radius. A point inside a world brush, the terrain or another body is a
  contact: where, the normal out, and how deep.
  - **The world** comes from the grid: `box_pairs` for brushes, the column
    queries for slopes and terrain, each awake body's whole move once a step.
  - **Seams:** against a world box the face is the one the point came in
    through, so a body sliding over two floor brushes is not caught on the
    next one's side.
  - **Bodies against bodies:** a separating-axis test between the two shapes,
    the pairs from the grid's index of bodies. Nothing is all-pairs.
- **Impulses.** Every contact stops its point closing, or bounces it by the
  pair's restitution when it closed fast enough (`BOUNCE_MIN`). Friction slows
  its sliding, never by more than friction times the push. Both change
  velocity and spin, by mass and inertia, so a box pushed high tips and a
  barrel pushed low slides. `ITERATIONS` (20) Jacobi passes over all the
  contacts together, each body's share divided among its contacts.
- **Separation.** What is still inside is moved out of it, position only, so
  nothing is launched. A resting contact keeps `SLOP` (half a unit); a body
  meeting the floor unequally deep is turned toward level, and on going to
  sleep it is lifted by what depth is left, so it rests exactly on its floor.
- **Fast bodies** take a step in up to `MAX_SUBSTEPS` (4) substeps, so none
  moves more than its own smallest half-size at once and cannot cross a wall.
  Only they do: the others move once, in the last substep. A thin body near
  only thicker ones may go as far as the thinnest of them; a blast's shards
  near no body go a whole step (`rigid._need_near`).
- **Rest.** A body slow enough (`REST_SPEED`, `REST_SPIN`) for long enough
  (`REST_TIME`), held up by enough contacts (three for a box, two for a
  cylinder, one for a sphere), sleeps. Whatever moves wakes what rests on it,
  all the way up a stack.
- **The player.** Quake 2 movement, unchanged; Soma's bodies are more
  colliders to it.
  - **Standing and riding:** each body is a turned box the player's own
    collision meets (`player_colliders`); a ball is a ball (a many-faced
    solid within about 1.5% of its surface), moved but never turned, since a
    ball looks the same however it has rolled. The player stands on bodies,
    and one standing on a moving body is carried with it, turning with it --
    but not on a ball: round all over, it has nowhere on top to stand, and
    the player slides off it.
  - **Pushing:** walking into a light body pushes it as momentum says
    (`push_speed`): toward the player's speed times
    `PLAYER_MASS / (PLAYER_MASS + mass)` -- a 20 kg crate at 85/105 of it. A walk pushes low on it, so a barrel
    slides; a run pushes high, so it tips. A ball is pushed away from where
    the player touched it, by the player's speed that way: one met off its
    middle goes off to the side.
  - **Thrown or rolled into the player**, a light body is stopped by it, and
    one that bounces bounces off it as off a wall.
  - **Heavy bodies** (`HEAVY_MASS` or more), carried bodies and DISTANT ones
    are not pushed: they push the player. One moving into the player while
    the player is against a wall crushes (`CRUSH_DAMAGE`), and is stopped by
    the pinned player as by a wall: the player is never shoved into the
    wall. One coming down on a player on the ground (met within
    `FROM_ABOVE` of straight down, falling faster than `CRUSH_SPEED`)
    crushes too; one landing beside the player, or glancing off their head,
    does not.
- **Rolling resistance.** A round body rolling on what holds it up slows by
  `ROLLING_RESISTANCE` of gravity (speed and spin together, so it keeps
  rolling until it stops): a barrel rolling at 100 units a second stops in
  under two seconds. One still skidding is left to its friction.
- **A ball's grip on other bodies** is `BALL_GRIP` (0.1) of the pair's
  friction: round, it glances off what it hits, as billiard balls do, while
  it grips the ground it rolls on with its whole friction. At the pair's
  whole friction a rolling ball's topspin dragged the face of a barrel down
  as it hit, and the barrel stayed standing however hard it was hit. Now a
  ball rolled hard enough knocks one over: met above its middle (a ball 80
  across) from about 350 units a second, just under it (50 across) from
  about 500, and near its foot the barrel's base is kicked out and it falls
  back toward the ball.
- **Holding.** A body the player picks up (`hold`) stays a body in the
  hands, never put there.
  - **Steered:** each step its velocity becomes what follows the hands and
    closes the gap in `HOLD_TIME`, no faster than `HOLD_SPEED` and changing
    by at most `HOLD_ACCEL` a second, both for 20 kg or less and falling
    with the square root of its mass over that. Its turn follows the player's (stood up first, if it toppled)
    the same way. Gravity does not pull it.
  - **Still a body:** it lags a fast swing and catches up, a wall stops it,
    and it shoves light bodies. The player does not bump into it or stand
    on it.
  - **Slips:** kept `HOLD_BREAK` from the hands for `HOLD_BREAK_TIME`
    (`engine/prop_runtime.py`), it drops.
  - **Let go** (`let_go`), it keeps no more than `DROP_SPEED`. Fire throws
    it along the view with the same energy whatever its mass: at
    `THROW_SPEED` over the square root of its mass over 20 kg, so a heavier
    body goes less far (thrown up from level ground, 20 kg about 760 units,
    80 kg about 220, 180 kg about 115).
- **A fixed 30 Hz step.** `step()` is called once per 60 Hz logic tick.
  - **Fixed step:** it accumulates the time and simulates in whole `FIXED_DT`
    (1/30 s) steps, keeping the remainder.
  - **Bounded catch-up:** at most `MAX_CATCHUP_STEPS` (2) per call. Beyond
    that the time is dropped, so a stall slows the bodies rather than spiralling.
  - **Same result however the time arrives:** a ragged or uneven frame
    delivery gives bit-identical results to even ticks.
- **Drawing between steps.** `render_poses()` blends each body that moved in
  the last step between that step and the next, by `interpolation_alpha`:
  its centre linearly, its orientation along the shortest arc.
  - **Projection only:** the logic thread writes those poses into the
    renderer's entity table (`pos` and the model matrices), which nothing
    reads back. An entity's `pos` and the change journal stay the
    simulation's own.
  - **Put back:** a row returns to its entity's own pose once the body stops.
  - **Teleports:** a body that was teleported is drawn where it was put, not
    on its way there.
- **Rate-independent damping.** Damping is `exp(-damping · dt)`, for velocity
  and spin alike, so it comes out the same however the time is cut.
- **The Doom 3 barrel feel.** It comes from the dynamics, not from scripts:
  a blast's push lands at the point nearest the blast, so a barrel near the
  floor of an explosion is kicked over and spun; a shot nudges the body it
  hits along the shot, by `SHOT_PUSH` (`engine/logic_combat.py`) per point of
  damage over its mass: a shotgun blast moves a 20 kg barrel a few units,
  a 100 kg one barely. Explosions, damage, line of sight and chain
  reactions are Fio's explosion system (`engine/explosions.py`).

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
| `tests/physics/test_held_bodies.py` | Holding: brought to the hands and kept there, lag and catch-up, heavier follows slower, a wall stops it, drop speed, the throw, turning with the hands, a barrel stood up, the player ignores it, it shoves. |
| `tests/physics/test_bodies_meet_bodies.py`, `test_dynamic_bodies.py`, `test_barrels.py` and the rest | The sweep, support, sleep, toppling and rolling. |
| `tests/physics/test_physics_switch.py` | The setting: Off loads nothing; Soma is Soma; old settings files. |
| `tests/engine/test_prop_physics.py` | Prop and `prop_physics` (scenery and everything else), the loaders, the migrated maps, and the I/O audit. |
| `tests/console/test_phys_mode.py` | `phys_mode`. |
| `tests/physics/test_brush_body.py`, `tests/editor/test_physics_brush_editor.py`, `tests/e2e/test_physics_brushes.py` | Brushes made `prop_physics`: mass from size and by hand, Mesh and AABB, the menu, undo, the save, green; falling, thrown, put back after play; the tower trial. |

## Doom 3 (`idMoveable`, `idPhysics_RigidBody`, `idBarrel`) as reference

Doom 3 was used to understand behaviour; no code was taken from it. Soma is
written for Fio and is MIT licensed with the rest of it.

**Adopted**

- Rigid bodies: mass, inertia, orientation and spin, moved and turned by
  impulses at contact points.
- Impulse-based contacts: restitution along the normal, friction bounded by
  the normal impulse.
- Rest: a body at rest stops being simulated until something disturbs it, and
  a body that moves wakes whatever rests on it.
- A cheap collision shape separate from the rendered model.
- Generic movable physics kept separate from barrel and explosive gameplay.
- The moveable's spawn defaults for `prop_physics`: solid, gravity, a clip model.
- The player as a separate, kinematic mover (here Quake 2's) that pushes,
  stands on, rides and is crushed by bodies.

**Deliberately excluded**

- Constraints and articulated figures: no ragdolls, hinges or ropes.
- Arbitrary convex and per-triangle dynamic shapes. A body is a box, a
  cylinder or a sphere; Mesh collision is for the world and for resting on.
- Continuous collision. Substeps bound how far a body moves at once instead.

## Limitations

- **Three shapes.** A body is a box, a cylinder or a sphere, sized from the
  model's bounds. A body of another shape meets things as its box.
- **Jacobi contacts.** All contacts are solved together, a fixed number of
  passes. A tall stack holds and sleeps, but a pile pressed hard from the
  side takes a few steps to settle.
- **Cost of a crowded world.** A pile of 160 boxes all awake costs about
  15 ms a step on the development container. Bodies at rest cost nothing.
