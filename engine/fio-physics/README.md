# fio-physics

What is solid and how things move: the collision grid that answers "what is here?", the player's movement, gravity
volumes, and Soma, the physics of loose bodies. `rigid` does the arithmetic of a physics step; `soma` keeps the bodies and
deals with the game around them.

## Modules in `src/`

- `brush_body.rs`: a brush that is a physics object: its settings and its mass.
- `classify.rs`: what a brush is to collision: a wall, water, a mover, or nothing.
- `collision_file.rs`: a model's own collision file, and its pieces.
- `collision_simplify.rs`: makes a few boxes that follow a model's shape.
- `constants.rs`: the player's speeds, sizes and accelerations.
- `gravity_frame.rs`: turns the world so that the player's down is always down.
- `gravity_volumes.rs`: the state of gravity volumes in Play: on or off, direction, strength.
- `grid.rs`: the collision grid: every solid brush, found by place.
- `grid/`: parts of the collision grid; see its README.
- `grid_prep.rs`: each brush's part of the grid, kept from one Play to the next.
- `inputs.rs`: what the simulation must supply: where movers are, and the terrain.
- `lib.rs`: lists the modules and explains their use.
- `mesh.rs`: solids made of triangles, such as curves and models.
- `mesh_columns.rs`: between which heights a triangle mesh is solid over a point.
- `model_mesh.rs`: reads a model file's triangles for collision.
- `num.rs`: arithmetic with a fixed order of rounding.
- `obj.rs`: reads an OBJ model's text, once for drawing, collision and bounds.
- `player.rs`: the player's movement: walking, jumping, steps, water, crouching.
- `player/`: parts of the player's movement; see its README.
- `portal_holes.rs`: the hole an open portal makes in its wall.
- `rigid/`: the arithmetic of a physics step; see its README.
- `rules.rs`: numbers shared by bodies, players and monsters, such as damage by impact.
- `setting.rs`: the Physics setting: Off or Soma.
- `soma.rs`: Soma: the bodies, and placing them when Play starts.
- `soma/`: the parts of Soma; see its README.
- `travel.rs`: all the places a mover or door can get to.

`examples/grid_bench.rs` measures how fast the grid answers.
