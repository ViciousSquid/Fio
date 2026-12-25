# fio-sim

Plays a map. A session takes the live world, runs it at 60 ticks a second (players, monsters, movers, triggers, physics,
effects) and puts everything back when it stops. It has no window: whoever runs it gives it input and reads the result.
Good places to start are `session.rs` and `gameplay.rs`.

## Modules in `src/`

### The session

- `base64.rs`: turns large blocks of bytes into text and back.
- `gameplay.rs`: runs movers, doors, connections, timers and triggers in each tick.
- `index.rs`: finds the objects of a playing map by id, name or type.
- `input.rs`: what a player wants to do, whether from keys, a gamepad or code.
- `kept_lists.rs`: tests that the lists kept during Play agree with a look at everything in the map.
- `lib.rs`: lists the modules.
- `loop_cost.rs`: measures searches over large maps with many monsters; run by hand.
- `reach.rs`: which doors and level changers a player may reach from where they stand.
- `runner.rs`: runs the world on a thread of its own, beside the drawing.
- `session.rs`: the session: starting, ticking and stopping Play.
- `goals.rs`: goals: how much of something the player is to do, and how much is done.
- `receptacles.rs`: Props put away into receptacles.
- `watch.rs`: tells each stage of the tick which of its things have changed.
- `writes.rs`: notes what Play changed in the map, so that Stop can put it back.

### Players and weapons

- `combat.rs`: the players' weapons: switching, shooting, bullet marks and projectiles.
- `hits.rs`: asks a game's code about a hit before it lands.
- `hud.rs`: what the player's display shows: health, ammo, keys, death and level complete.
- `interact.rs`: using doors and level changers, and the hints about them.
- `items.rs`: what each weapon and pickup is and gives, a map's own items included.
- `pickups.rs`: collecting, carrying, dropping and respawning.
- `play_camera.rs`: first person, third person and overhead views.
- `players.rs`: the list of players, and all that belongs to each.
- `ride_spin.rs`: turns a player with the thing they stand on.
- `targets.rs`: what a shot or an aim needs to know of each monster, laid out in rows.

### Monsters and cutscenes

- `cutscene.rs`: plays a cutscene: its camera, actors and events.
- `cutscene/fights.rs`: the fights between monsters in a cutscene.
- `cutscene_images.rs`: which images a cutscene shows, when and where on the screen.
- `monster_arms.rs`: monsters with the player's weapons.
- `monster_physics.rs`: monsters and physics bodies running into each other.
- `monsters.rs`: connects the monster AI with the session, and damages the player.
- `monsters/walk.rs`: a monster walked by a game's code.
- `nav.rs`: a map's navigation while it is played.

### Movers, connections and portals

- `body_transit.rs`: connects the portals with the physics bodies.
- `groups.rs`: brush groups that ride on a mover or door.
- `io_host.rs`: carries out what connections and triggers ask of the playing world.
- `io_sounds.rs`: the Speaker's inputs.
- `io_world_inputs.rs`: the inputs of portals, gravity volumes, spawners, effects, props and decals.
- `light_paths.rs`: lights that travel along a path.
- `live_values.rs`: values worked out when a map asks for them, such as a distance.
- `model_rotate.rs`: props that turn by themselves.
- `movers.rs`: movers and doors: their paths, speeds and states.
- `parenting.rs`: lights and decals fixed to a mover.
- `portals.rs`: portals: where each leads, and carrying the player through.
- `portals/bodies.rs`: carries physics bodies through portals.

### Physics bodies and explosions

- `brush_bodies.rs`: brushes that are physics objects while a map is played.
- `explosions/`: barrels, blasts and what they leave; see its README.
- `phys_console.rs`: the console's physics commands.
- `pick.rs`: the physics object a console `pick` is on, and holding it still.
- `props.rs`: which props are physics bodies, and moving them as the physics says.

### A game's own code and saves

- `game_host.rs`: answers what a game's own code asks, and calls it at the right moments.
- `game_host/`: parts of that; see its README.
- `game_host_tests.rs`: tests with small games written in Rust.
- `game_keys.rs`: the extra keys a map gives its game.
- `map_edits.rs`: objects deleted or connected from the console during Play.
- `plugin_events.rs`: events that listeners can ask to be told of, such as a body passing a portal.
- `savegame.rs`: takes a save of a running session and puts it back.
- `savegame_bodies.rs`: puts physics bodies where a save has them.

### Large maps and terrain

- `approach.rs`: makes the collision and other details of distant things on a Big World map as the players come near.
- `sections.rs`: parts of any map that are switched off and on as one, by triggers, by where the players are, or in the editor.
- `sections/`: `play.rs`, what a playing session does with them.
- `streaming.rs`: keeps only the part of a large map near the players live.
- `streaming/`: parts of that; see its README.
- `terrain.rs`: the height of the ground at any place.
- `terrain/`: the rest of the terrain; see its README.

### Models, pictures and files

- `assets.rs`: finds a project's files, loose or in packs, and the project's folder itself.
- `model_bounds.rs`: the bounds of a binary glTF model.
- `model_cache.rs`: collision data of models, read once and shared by the editor and Play.
- `model_collision.rs`: the collision shapes of the models in a playing map.
- `model_file.rs`: opens a model file once for all who need it: drawing, collision and bounds.
- `obj_bounds.rs`: the bounds of a model file.
- `pictures.rs`: reads picture files, with limits for harmful ones.
- `pil_resize.rs`: scales pictures.
- `placed_cache.rs`: models' triangles where they stand in the map, kept from one Play to the next.

### Screens in the world

- `gui.rs`: screens on faces and models: their layout, values and buttons.
- `gui_edit.rs`: changes the GUI Editor makes to a layout, and `.fiogui` files.
- `gui_models.rs`: finds the screens on a prop's model.
- `gui_on_screen.rs`: screens shown flat over the player's view.
- `gui_runtime.rs`: aiming at a screen, pressing its buttons, and zooming to it.
- `splitflap.rs`: the moving letters of split-flap boards.

### What is drawn and heard

- `brush_table.rs`: where each brush is drawn, as the simulation has it.
- `debug_tables.rs`: copies the simulation's tables for the Debug Tables window and its export.
- `decal_text.rs`: a decal's font, lettering colours and tint.
- `dolly_zoom.rs`: the view effect of a dolly zoom trigger.
- `effect_render.rs`: what the renderer needs of fires, explosions, particles and haze.
- `entity_rows.rs`: works out how one entity is drawn: its picture, model, size and tint.
- `entity_table.rs`: the table of all entities that the renderer draws from.
- `hd_sky.rs`: the sky and look settings of the Advanced renderer, as a map gives them.
- `motion.rs`: where moving things are drawn between two ticks, so that they move smoothly.
- `publish.rs`: the tables of a frame, for whoever looks at them.
- `sky_cycle.rs`: the time of day passing.
- `sounds.rs`: the list of sounds a session asks for.
- `texture_light.rs`: lights that take their colour from a picture.
- `colour_fades.rs`: lights set to another colour, on their way into it as they are drawn.
