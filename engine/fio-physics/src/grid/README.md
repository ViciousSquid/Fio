# grid

Parts of the collision grid in `../grid.rs`, which knows what is solid at any place.

## Modules

- `along.rs`: which brushes a shot, a projectile or an aim at a screen may meet on its way.
- `ray.rs`: what a line through the grid meets first, and where.
- `refile.rs`: brings the grid up to date when a few brushes move, hide or change in Play.
