# fio-ai

What monsters perceive, decide and do: seeing and hearing, chasing, shooting, patrolling, opening doors. It changes
monsters in the world directly and asks the simulation for everything else through one interface (`host.rs`).

## Modules in `src/`

- `ai.rs`: every monster's tick: chasing, attacking, falling, dying, and moving its shots.
- `alert.rs`: how a monster notices something, what it does about it, and the icon over its head.
- `blow.rs`: describes a hit: who struck, how and with what.
- `constants.rs`: distances, times, sizes and sounds of monsters.
- `crowd.rs`: where the monsters are, by the cell they stand in, to answer who is near a place.
- `debug.rs`: what the Monster Debug window watches: lines of sight and decisions.
- `doors.rs`: asking doors in the way to open, waiting for them, and finding the way back.
- `facing.rs`: the direction a monster faces, and the picture that belongs to it.
- `gravity.rs`: monsters inside gravity volumes, where down may be another way.
- `host.rs`: the interface through which the AI asks the game around it.
- `inventory.rs`: what a monster carries: weapons, keys, ammunition or anything a game names.
- `lib.rs`: lists the modules and what the crate offers.
- `nav.rs`: following a navigation mesh, through doors and portals and on movers.
- `nav/saved.rs`: keeps the ways monsters are on in a save game, and restores them.
- `nearest.rs`: finds the nearest enemy, of one monster or of all.
- `nodes.rs`: what a patrol needs of each PathNode, kept in rows.
- `pace.rs`: how often a monster thinks, by how far it is from the player on a streamed map.
- `patrol.rs`: walking along a chain of PathNodes.
- `portal_sight.rs`: which open portals a monster can see and shoot through, and where its target appears.
- `portals.rs`: monsters walking and shooting through portals.
- `projectile.rs`: the store of monsters' shots in flight.
- `props.rs`: reads a monster's settings from its properties.
- `rest.rs`: which monsters have nothing to do, and what wakes them.
- `rng.rs`: the seeded random number generators the AI draws from.
- `roll.rs`: the table of every monster and the settings the AI reads from it.
- `saved.rs`: a monster's AI state in a save game.
- `standing_tests.rs`: tests of these tables.
- `state.rs`: what the AI remembers of each monster between ticks.
- `supplies.rs`: limited ammunition, and going to fetch health or ammo.
- `table.rs`: where each monster is and how it stands, in columns, kept from tick to tick.
- `terrain.rs`: the terrain as ground under a monster.
- `walk.rs`: a monster walked by a game's code instead of its own AI.
