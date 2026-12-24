# soma

The parts of Soma (`../soma.rs`), which keeps the physics bodies of a game, steps them with `../rigid/` and deals with
players, monsters and gravity volumes.

## Modules

- `aboard.rs`: finds the bodies on and against a mover that moved.
- `after.rs`: what is done to the bodies around a step, and what the game is told of it.
- `api.rs`: adding and removing bodies, placing them, pushing them, and the world's controls.
- `beneath.rs`: finds the body another one stands on.
- `cells.rs`: files the bodies by where they are, to find those near a place.
- `control.rs`: holding, waking, pushing and placing single bodies.
- `debug_rows.rs`: the bodies as columns for the Debug Tables window.
- `fixed.rs`: the physics clock and its fixed step.
- `gravity.rs`: bodies in gravity volumes.
- `gravity/rng.rs`: the random numbers for the spin and drift of released bodies.
- `monsters.rs`: bodies against monsters.
- `player.rs`: bodies against the player: pushing, standing on them, being crushed.
- `query.rs`: which bodies are in a box, near a place or on a line.
- `stow.rs`: sets bodies aside while they are hidden or far away, and brings them back.
