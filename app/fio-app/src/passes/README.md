# passes

The steps in which the 3D view is drawn, besides the plain surfaces of the world. Each step takes what changed in the
scene, and draws at its own stage of the frame. The list and what a step must offer are in `../passes.rs`.

## Modules

- `aids.rs`: the editor's grid, outlines and link lines.
- `atmosphere.rs`: the Advanced renderer's sky with its sun, and the clouds of every sky.
- `collision.rs`: the collision shapes of models, as lines.
- `debug_draw.rs`: the console's debug drawing.
- `effects.rs`: fires, explosions, particles, heat haze and scorch marks.
- `fog_volumes.rs`: fog volumes.
- `glass.rs`: glass, bending and blurring what is behind it.
- `models.rs`: models.
- `placed_decals.rs`: the map's decals, wet patches included.
- `shadows.rs`: the shadows of lamps.
- `shapes.rs`: trigger and gravity volumes, clip brushes and the wireframe display.
- `sky.rs`: the sky picture behind everything, with clouds over it.
- `sprites.rs`: sprites, such as monsters and pickups.
- `sun_map.rs`: the sun's shadows.
- `terrain.rs`: the ground, its side walls and its grass.
- `terrain.wgsl`: the shader for the ground.
- `water.rs`: water and its waves.
