# fio-inside

Tells the inside of a map from the void around it. The map does not have to be closed: the inside spreads from the
players and the void from outside, the widest opening first, so they meet where it is narrowest.

Autocaulk uses it to find the faces that nobody sees. Navigation uses it to leave out floors outside the map, such as the
top of a roof, when it lists what a scout did not reach.

## Modules in `src/`

- `lib.rs`: `flood`, which does all of it, and `Inside`, which says of a point whether it is inside.
- `cells.rs`: the space between the walls cut into convex cells, and the openings between them.
- `ball.rs`: what is outside for certain, found by rolling a large ball round the map.
