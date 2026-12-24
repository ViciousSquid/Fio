# rigid

The arithmetic of one step of the moving bodies: find where they touch, stop them passing through each other, and let them
come to rest. The same input gives the same bits on every processor.

## Modules

- `bodies.rs`: the bodies in columns, and the contacts of a step.
- `carry.rs`: what movers do to bodies: carrying those that rest on them, and pushing the others.
- `curves.rs`: contacts with curved surfaces.
- `edges.rs`: contacts where an edge of the world runs through a body.
- `ledges.rs`: contacts where a body hangs over an edge.
- `mod.rs`: rotations, inertia and other basics.
- `pairs.rs`: which bodies may touch each other, and where they do.
- `rcp14.bin`: a table of approximate reciprocals, read by `svml.rs`.
- `rest.rs`: when a body is at rest, and settling it there.
- `roll.rs`: rolling and what slows it.
- `rsqrt14.bin`: a table of approximate reciprocal square roots, read by `svml.rs`.
- `solve.rs`: the impulses at the contacts, and pushing overlapping bodies apart.
- `step.rs`: one whole step, in order.
- `svml.rs`: exponential and arc functions with the same bits on every processor.
- `sweep.rs`: stops fast bodies from passing through thin walls.
- `tangent.rs`: where a round body touches a surface.
- `world.rs`: contacts with the world: boxes, angled brushes and terrain.
