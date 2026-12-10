# Fio 3.6.0.0
> _December 2026_

 [A world is a program, and its objects have verbs.](https://github.com/ViciousSquid/Fio/wiki/Algebra-and-Verbs)

Fio 3.6.0.0 introduces a **second renderer**. Alongside Classic, the new **HD_High** renderer brings physically based shading, sky light that comes in through windows and doors, Forward+ lighting, shadows and post-processing. Both draw the same world from the same tables and can be swapped live. This release also carries a deep efficiency pass through both renderers, the logic thread and the editor, a long list of editor and simulation fixes, and harder map validation. The changes from the 3.5.2 updates are included.

Physics is now **Soma**, a rigid-body engine in the core of Fio. The world also gains **curves**, **clip and nodraw brushes** with simplified model collision, **several terrains per map** that blend into each other, **GUI faces** with their own editor, **gravity volumes**, working **elevators**, portals that monsters and physics objects use, and monsters that notice and investigate. Saving now keeps user data out of the install folder and leaves a backup behind.

The underlying philosophy remains unchanged: **the map is the program, the editor is the engine, and the world is executable without a compile or bake stage.**

## TIME OF DAY: SKY CYCLES

- **Sky cycles.** A map's primary PlayerStart can hold a `sky_cycle`: keyframes of the time of day, each with a sky panorama, an HD look and the colour and intensity of named lights and light volumes. In Play the map moves slowly from one to the next (every three and a half minutes by default), then holds or loops. It pauses with the game and is kept in saves. Edit it with the **Sky cycle** row on the PlayerStart, and preview it in Play with `skycycle speed 60` or `skycycle stage 3`.
- **Sky cross-fades in both renderers.** Classic and HD_High fade one panorama into the next, with the next ones decoded on a worker thread and uploaded ahead of time, so nothing hitches. HD_High's sky lighting and look follow the fade, and its exposure stays anchored to the day, so the evening really is darker.
- **Lights that follow a texture.** A light or light volume with `colour_from_texture` takes the colour of that picture in Play, frame by frame, of all of it or of the part `colour_region` names, times `colour_gain`. Each frame's colour is measured once. The frame is picked by the same clock and frame times the renderer animates the picture by, so the light and the screen change together in both renderers. A sky cycle still sets how bright such a light is; the picture sets its hue. Set it in the light's properties; saves keep it.
- **The conference room's LED wall lights the room.** Four lamps in front of the wall each follow their own stretch of the picture, so the table, chairs, floor and ceiling take the screen's shifting blues and violets as the daylight goes. The linear pendant over the table now gives off its warm light too.
- **Classic's time-of-day tint.** A sky cycle keyframe can carry `"classic": {"tint": [r, g, b], "strength": s}`, a colour Classic multiplies its finished frame by, blending between keyframes like the rest. With no tint nothing extra is drawn, so maps without one look exactly as before. The conference room uses it for a warm amber golden hour, a rose dusk, a slightly cool night that keeps its lamps warm, and a cool pink-blue dawn.
- **The conference room's day.** `maps/conference_room.json` goes from cool daylight through late afternoon, golden hour and dusk to an evening lit by the room's LED wall, its warm ceiling fills and the city's lights. The four new city panoramas are made from the day one by `tools/make_city_evening_panoramas.py`.
- **The 1970s office building's halls.** `tools/office_1970s_halls.py` builds a deep terminal hall of steel columns, galleries and daylit windows, and a control hall with consoles, giant displays, a supervisor's office whose blast shutters, alarm and hall lights are worked from GUI panels; `tools/make_office_1970s_halls_test.py` writes `maps/Office_1970s_Halls_Test.json` to walk them.

See [HD Sky and Daylight](https://github.com/ViciousSquid/Fio/wiki/HD-Sky-and-Daylight#sky-cycle-time-of-day).

## TWO RENDERERS: CLASSIC AND HD_HIGH

- **Classic and HD_High.** Two separate renderers, chosen with `[Renderer] renderer = Classic | HD_High` in settings.ini, in the Settings window or with `r_renderer`. They can be swapped live, with no restart. **Classic remains the default.**
- **Classic is locked.** Classic does not import HD_High or derive anything from it. Golden frames, shader sources and source digests (`tools/hd_golden.py`) hold it to exactly what it draws. HD_High is its own package, reached only through the renderer registry and contract.
- **Physically based shading.** HD_High shades brushes, models and heightfield terrain physically, with normal, height, roughness, metalness, ambient occlusion and emission maps.
- **Material companion maps.** `engine/material_maps.py` derives a normal+height map (`_n`) and a material map (`_m`) from any diffuse texture, deterministically and tileably, with per-texture settings in `<name>.mat.json`. Maps for the stock textures are supplied, and missing maps are generated and cached by content: at startup for the stock textures and while a map loads for its own, named on the splash and the loading panel as each is made, or else on a worker thread when first drawn. **Tools > HD Readiness Report** lists where each texture in the open map gets its maps.
- **Sky and daylight.** Panorama and procedural skies, set in the PlayerStart's **HD Sky** section. Sky light is voxelised and spreads from open cells through windows and doorways, never through walls, so a room with large windows is lit and a closed room stays dark.
- **Exposure by location.** Exposure moves between indoor and outdoor values depending on how much sky is over the view, with an extended Reinhard tone curve suited to Fio's low-lit maps.
- **Forward+ lighting.** Lamps are binned into world-space clusters, so each fragment only loops over the lamps that can reach it.
- **Shadows.** A sun shadow map split into static and moving layers, plus point-light shadows in one depth array. All shadow programs fit OpenGL 3.3's 16-sampler limit, so HD_High links on macOS.
- **Post-processing.** Screen-space reflections on smooth surfaces, ambient occlusion, bloom, sun shafts, anti-aliasing in the tone-mapping pass, parallax mapping on hand-made height maps, cloud shadows and map fog.
- **Performance.** Repeated optimisation passes, including an adaptive depth prepass, 16-bit point shadows, a quarter-size bloom chain and cheaper occlusion, reflection and shadow filtering. Measured on the software rasteriser at 1280x720, HD_High's frame went from 263 ms to 148 ms on the showcase map.
- **Native surface.** Choosing HD_High turns on `[Kiosk] native_surface`, and choosing Classic turns it off. See [Native Kiosk Presentation](https://github.com/ViciousSquid/Fio/wiki/Native-Kiosk-Presentation).
- **Renderer box.** The bottom bar has a **Renderer** box beside Settings > Display > Renderer. Both list every renderer the registry holds, including any added later by a package in `engine/renderer` or a plugin's `register_renderer`, and are refilled each time they open.
- **Switching never breaks Fio.** A renderer that cannot start leaves the current one drawing. One that fails three frames in a row is given up, with a toast saying so: back to the renderer before it if it never drew a frame, otherwise to Classic.

See [HD_High Renderer](https://github.com/ViciousSquid/Fio/wiki/HD_High-Renderer), [HD Sky and Daylight](https://github.com/ViciousSquid/Fio/wiki/HD-Sky-and-Daylight) and [Material Maps](https://github.com/ViciousSquid/Fio/wiki/Material-Maps).

## RENDERER EFFICIENCY (BOTH RENDERERS)

- **Unchanged frames derive nothing.** The entity half of a frame is now derived by change, as the brush half already was: draw passes, camera rows, model plans, sprite batches, shadow casters, reflection probes and the editor's light selection are reused while their rows stand.
- **GL state tracking.** `core/gl_state` remembers program, texture, vertex-array, enable, depth, cull, blend and uniform state, so GL is never told what it already holds.
- **Native GL calls.** Matrix uploads, attribute pointers, indexed draws and buffer uploads bypass PyOpenGL's wrapper layers. On the showcase map in Play, Python calls per frame fell from 7,349 to roughly 4,500 for Classic and from 12,558 to roughly 7,900 for HD_High.
- **Prepared model plans.** The instanced model pass builds its draw plan once and reuses it until the rows, recipes, models or programs change. Classic on Reel_To_Reel_Test: 10,151 to 1,338 Python calls per frame.
- **Batched geometry.** HD_High draws angled brushes in the lit, glow and shadow passes as one multi-draw per page, and draws shadow-casting models instanced.
- **Material and light uploads.** Model materials and the light block are only sent when they change.
- **Occlusion culling.** The occlusion book is asked once a frame rather than once per cell (2.4 ms to 0.27 ms on the 3,604-brush streaming map).
- **Renderer contract.** The registry now validates every method signature, attribute type and value, and a declared contract version. The settings the editor reads from a renderer are declared and checked, and `r_clearcolor` now actually sets the background.
- **Sprites after water.** Sprites are drawn after water in both renderers, so a monster standing over a pool no longer loses its legs to the water behind it.
- **Bullet marks.** At most 128 marks, drawn in one call from a buffer that is only uploaded when a mark is made or expires. Their alpha is now always set, so marks no longer vanish when no other overlay has run.
- **Fewer GL queries.** The effect, particle, heat-haze, decal and lens passes answer active texture, depth mask and blend function from the tracked state instead of six `glGet*` calls each a frame.
- **Parented lights and portals.** They are written only when their mover moves, so a still mover no longer throws away the visible-entity, shadow and probe caches every frame.
- **Shader cache.** Default shaders in `assets/shaders` are written only when missing or different, and atomically, instead of on every launch.

## SOMA PHYSICS

- **Soma.** Fio's physics engine is now Soma, a rigid-body engine in the engine's core rather than a plugin. Bodies step at a fixed 30 Hz and are drawn smoothly between steps. Sleeping bodies cost nothing, and a world at rest costs nothing.
- **One setting.** Settings > Play Modes > **Physics** is **Off** or **Soma** (the default), saved as `[Settings] physics_mode`. The console's `phys_mode [off|soma]` sets the same thing from the next Play. Basic mode is gone.
- **Prop and prop_physics.** A **Prop** is scenery: it collides and does nothing else, and has no physics settings. A **`prop_physics`** is simulated and is the only kind that can be carried, collected or explode. Right-click a Prop or a brush in a 2D view and choose **Convert To: > Prop Physics**. A brush made `prop_physics` stays a brush to edit, and its mass follows its volume.
- **Shapes.** A body is a box, an upright cylinder that topples (`topples`, on for barrels) or a sphere that rolls (`rolls`). Balls meet balls as balls, and the player slides off them rather than standing on them.
- **Rolling and throwing.** Round bodies roll on slopes and slow by rolling resistance. A throw goes less far the heavier the body. A carried body is held in the player's hands.
- **Weight.** Heavy bodies (200 kg or more) push the player and crush from above. Masses are in kilograms everywhere (see the upgrade notes).
- **Barrels and explosions.** Doom 3-style barrel wrecks, a fuse that damage hurries along, upright flames that burn what touches them, and a fire that always ends in an explosion. Heat haze shimmers over fires and blasts, explosions shake the screen (`explosion_shake`) and shots jolt physics barrels. An exploding barrel no longer rebuilds the world: with 3,000 props, explosion plus one tick went from 584 ms to about 67 ms.
- **Monsters and bodies.** Monsters and physics bodies meet by momentum, as the player does: a body that hits a monster hurts it, a heavy one crushes it against a wall, and light ones are pushed about.
- **Bodies and curves.** Physics bodies collide with curves instead of passing through them.

See [Physics](https://github.com/ViciousSquid/Fio/wiki/Physics) and [Effects, Explosions and Shaker](https://github.com/ViciousSquid/Fio/wiki/Effects-Explosions-and-Shaker).

## CURVES

- **Curved surfaces.** Bézier patches in the manner of GtkRadiant, made from the **Curve** menu or the **Curves** panel on the tool strip. A selected brush can be turned into a **Cylinder**, **Bevel** or **Mesh** from its right-click menu.
- **Editing.** Add or remove rows and columns, space them evenly, Invert (`Ctrl+I`), Cap (`Shift+C`), Thicken (`Ctrl+T`) and Matrix > Transpose (`Ctrl+Shift+M`), each one undo step.
- **Bend.** **Bend Mode** (`B`) works as a pipe bender: drag the green handle of the circle in a 2D view and the curve wraps round it. The circle is a number of grid steps, and Enter keeps the bend.
- **Seams.** Curves that share an edge meet without a crack or a shading seam.
- **Corner textures.** A Bevel made in a corner takes the corner's texture, lined up, and **Match Corner Texture** (`Shift+6`) matches it again.
- **Collision.** A curve's Properties show only Collision and Lock. The player and physics bodies collide with curves that have Collision on.

See [Curves](https://github.com/ViciousSquid/Fio/wiki/Curves).

## COLLISION AND TOOL TEXTURES

- **Clip and nodraw brushes.** A brush with `tools/clip` on every face is a clip brush, solid to the actors ticked under **Blocks** (Player, Physics Props, Monsters) and transparent to bullets, sight and light. A brush with `tools/nodraw` on every face blocks everything. Both are invisible in Play, and their only inputs are **Hide** and **Show**. Nodraw on some faces hides just those faces.
- **Tool textures pack.** Clip, nodraw, trigger and the new gravity texture live under `tools/` in `assets/editor_tools.fiopak`. Trigger and gravity textures are applied automatically and are not listed in the Asset Browser.
- **Tool brush opacity.** Clip, trigger and gravity brushes are drawn see-through in the editor's 3D view in every display mode, at Settings > Display > **Tool Brush Opacity** (`[Display] ToolOpacity`, default 30).
- **Simplified model collision.** A Prop's **Collision** can now be **Simplified**: a few convex pieces from the model's `<model>.collision.json`, or generated from the model. New Props start Simplified; set `[Settings] simplified_collision = False` to make Mesh the default. A `prop_physics` always collides as its Simplified shape.
- **Seeing and editing collision.** **Show** on the Collision tab draws a model's collision as Play builds it. **Edit** turns the pieces into clip brushes to reshape, and **Save** writes them back to the collision file.
- **Component editing.** Deleting corners leaves the hull of those left, Ctrl+drag on an edge pulls out a new corner, and the 3D gizmo moves selected corners, edges or faces. This works on any brush.

See [Collision and Tool Textures](https://github.com/ViciousSquid/Fio/wiki/Collision-and-Tool-Textures).

## TERRAIN

- **Several terrains.** A map can hold up to 64 terrains. Add one from a terrain's right-click menu in the Scene Hierarchy (**Add Terrain Beside**), where each terrain can also be renamed, locked or deleted. Big World streams every terrain.
- **Biome blending.** Where terrains touch, height, colours, textures and grass cross-fade along a meandering line, over the Terrain Editor's **Blend Width**.
- **Terrain from a brush.** Right-click a brush and choose **Convert To: > Terrain** for a terrain covering its footprint.
- **Resize.** A selected terrain has resize handles in the 2D views. Its edges move by whole chunks across the ground. In the side views the top edge scales its heights and the bottom edge lifts it.
- **Terrain brush bar.** Sculpt and stamp settings sit on a bar across the top of the 3D view while sculpting. Its tool menu offers Raise, Lower, Flatten and Smooth. Sculpting starts from **Sculpt/Stamp** on the terrain's Scene Hierarchy menu.
- **Fixed Lighting.** Terrain is lit as brushes are in Classic unless the Terrain Editor's **Sky** option is on, which gives it its own sun and sky light. Maps saved before keep their old look.

## GUI SURFACES

- **GUI faces.** A face painted with `tools/gui` becomes an interactive, glowing screen in the manner of Doom 3: text, buttons, images and lists that the player uses by aiming and pressing Use or Fire. Buttons fire outputs on the brush, and text and conditions read [LogicState](https://github.com/ViciousSquid/Fio/wiki/LogicState) stores. The GUI is stored on the brush.
- **GUI Editor.** Opened from the Surface Inspector's **GUI** button. It lays out elements on a canvas, with Properties and Elements as tabs, and **Apply** offers to reshape the brush to the GUI's proportions.
- **GUI look and feel.** Modern buttons have square corners. A text element can sit on a strip (a banner), a button can have a corner cut off, and coming onto a usable button plays a gentle beep. In the GUI Editor, a bar under the tabs holds **+** and **−** (add and delete an element) and **Apply**.
- **GUI files.** **New GUI** starts a blank GUI on the face. `assets/gui` has fourteen example GUIs to start from: call, door and light panels, modern and retro keypads, a lock screen, signs, a paged menu, a green readout on an old monitor, and green and amber terminals with mail and notes.
- **Keypads.** A button's **Action** makes it a keypad key that types, clears or enters. The keypad checks the screen's `code` itself, shows what is typed and fires `OnCodeCorrect` or `OnCodeWrong`, so a keypad door needs one wire. **Save GUI As...** and **Load GUI...** keep a GUI as a `.fiogui` file in `assets/gui`, to use again on any face.
- **GUIs read the world.** `{Name.key}` reads any entity by name as well as LogicStates: whether a portal is open, how many a spawner has made and whether it is full, a door's state, a mover's node, a monster's health, any property. `{player.key}` reads the player's health, armour and keys. A screen shows and greys out by these with no LogicState written for it.
- **GUIs drive the world.** One panel can open portals, spawn things, change gravity and open doors through the existing I/O: `maps/gui_control_test.json` does all four. New GUI inputs `PressElement`, `ToggleElement`, `ToggleGui`, `SetListItems`, `AddListItem` and `ClearList`, and the output `OnGuiPress` on every press. `{value}` in a connection's parameter is replaced by the value the output fired with.
- **GUIs through portals.** A screen seen through an open portal is drawn there, in both renderers, and can be aimed at and used through it.
- **GUIs in save games.** A save keeps what I/O did to a screen: its page, parameters, texts, lists and what is shown, greyed out or blanked.
- **Split-flap boards.** A new GUI element, **Split-flap board**: a grid of split-flap cells like an old departures board. Setting its text (`SetGuiText <name>,<text>`, rows split by `|`) sends every cell round its drum to its new character, the flaps falling in 3D, the letters landing one by one and the board clattering as it turns (a recording of a real board). Colours, size, alignment and speed are set in the GUI Editor. `maps/splitflap_test.json` is a departures hall whose board a timer and a desk change in play.
- **An output per list row.** A GUI list with **Output per row** ticked gives each row an output of its own, `On<List><Row>` (`OnFloorsLobby`), fired with `On<List>Select`, so each row can do something different. The GUI Editor's **Actions** box chooses which output's connections to show and add.
- **GUIs on models.** A Prop whose OBJ model has a `tools/gui` material (`map_Kd tools/gui.png`) is a GUI screen: **Edit GUI...** in its Properties opens the GUI Editor on it, the screen's texture coordinates place the GUI, and it moves, turns and scales with the Prop. Its buttons fire outputs on the Prop, GUI inputs reach it, and it is aimed at, drawn through portals and saved as a brush face's GUI is. A model screen with no GUI is dark in Play. A GUI reads another screen's `{Name.gui_on}` and `{Name.gui_page}`.
- **Screen models.** The office pack has a beige **Retro CRT Monitor**, a black **Flat Panel Monitor** on a stand and a standing **Info Kiosk** the player's height with a portrait screen, each with a GUI screen. Also new: a **Retro CRT Keyboard**, a 1970s **swivel chair** and a steel **filing cabinet**.
- **Office and System/360 model packs.** The office furniture, chairs, keyboards and computer equipment are one user pack, `assets/models_office.fiopak`, in place of `models_furniture.fiopak`, `models_reel2reel.fiopak` and the loose files: the desk, swivel chair, filing cabinet, dining chairs, table and rubber plant, the CRT monitor and keyboard, the **IBM 1052 printer-keyboard** (floor-standing, and a desktop version without its pedestal), the flat panel and kiosk, the tape mainframes and reels, and a **tape library rack** full of reels (`tools/make_reel_rack.py`). Eight **IBM System/360-era machines** (mainframe and control cabinets, tape drive, line printer, card reader, disk storage unit, operator console and a detailed **system control console** with its lamp fields, dials, toggle banks and operator buttons, `tools/make_ibm360_console.py`) are a second pack, `assets/models_IBM360.fiopak`, under `assets/models/ibm360/`. `tools/make_office_pack.py` builds both. The CRT keyboard's keys, which were all stacked in the middle of the board, are laid out under their legends, and its case no longer runs on past the front row. Members keep their `assets/models/...` paths, so maps that named the loose files still find them.
- **Walnut texture.** `assets/textures/Walnut-512x512.png`, a dark walnut grain for brushes, with its HD material maps. The `e8_mtlwall2`, `e8_mtlwall3`, `e8crete03b`, `e8crete03c` and `ribbed` textures have their maps too.
- **Office_Floor has a ceiling.** Acoustic ceiling tiles (`assets/textures/ceiling_tile.png`, with HD maps) over every corridor, 160 units above the floor, about 64 units to each pair of tiles. The lights hang just beneath it.
- **Office_Floor carpet, and chairs at player scale.** A grey plaid twill carpet (`assets/textures/office_carpet.png`, made by `tools/make_office_carpet.py`, with HD maps) on the corridor floors, one plaid repeat to 64 units. The dining chairs are scaled to 0.7, about 46 units tall, so they sit right beside a 100-unit player, and line the south wall close together, 32 of them between the doors.
- **Models at the player's scale.** A model can say how big it is: `# fio:scale=0.5556` in an OBJ (beside `# fio:up=`), or `asset.extras.fio_scale` in a GLB, and loads at that size everywhere (drawn, collided, framed for GUIs) while its file keeps the coordinates it was modelled in. Every model in `models_office.fiopak` and `models_IBM360.fiopak` now carries one, so each stands right beside a 100-unit (1.8 m) player. The furniture was modelled in centimetres; each is scaled so it fits what it goes with: the swivel chair (0.52) slides under the desk (0.57) between its pedestals, a dining chair's seat (0.68) goes under the dining table's apron (0.95); the info kiosk and the rubber plant stay at the player's height. The System/360 machines are sized to the real units they stand for, from period photographs with people beside them: a tape unit about a person's height (168 cm, 93 units), a CPU frame 152 cm (85), the lamp-panel console 183 (102), a 1403 printer 127, a 2311 disk 97. The reel-to-reel machines, their reels and the reel rack take one factor (0.464), so the reels stay on their hubs. The scales live in `tools/make_office_pack.py` (`SCALES`); the model tools write them. `Office_Floor`, `Elevator_Test` (chairs pushed in under the tables and the desk) and `Reel_To_Reel_Test` (reels on the smaller hubs) follow.
- **Dolly zoom triggers.** A trigger brush can widen the player's view as they walk through it (**Dolly Zoom** in its properties, `engine/dolly_zoom.py`): the far wall holds its size while the walls spread, or, at a strength above 1, shrinks away so the corridor seems to grow longer. The player keeps control; the view eases back when they step out. `Office_Floor`'s long corridor has one, east of where the player starts.
- **Swinging doors.** The door brush has a **Mode**: `slide`, as before, or `swing`, where the leaf turns on a hinge at one end of its long side like a real door (`door_mode`, `door_hinge`, `door_swing_angle`, `door_swing_side`). It opens away from whoever opens it, or always one way; speed is its free edge's. It keeps everything else a door has, giving way to the player included, and **Preview Door** swings it. `Office_Floor`'s four south-wall doors are swinging doors, opened with Use, hung from the end away from their handles.
- **Door sounds.** A swinging door plays a latch-and-creak as it starts to open (`door_swing_open.wav`); a sliding door plays a short hiss each time it starts to open or to close (`door_slide.wav`). Both are heard from the door.
- **A dolly zoom's direction is the way in.** A dolly zoom trigger with a set direction counts only a player going that way: walked through the other way it plays nothing, fires nothing and does not use up a `Once` trigger. `Office_Floor`'s plays once, on the first walk east. Classic and HD_High both draw it.
- **Office_Floor's ceiling panels sit on the tile grid,** each filling two ceiling tiles.
- **Office_Floor's doorways have steel frames:** a casing round each on both faces of the wall, painted-steel jambs, head and threshold (`door_frame.png`, made by `tools/make_door_frame.py`), and a light volume of their own, so neither jamb is left unlit (a jamb faces along the wall, side on to the corridor's and the room's light). The rubber plant that stood in the walk in from the middle door is against the west wall.
- **Dolly zoom settings show only while Dolly Zoom is ticked** in a trigger's properties.
- **A dolly zoom follows the player's eyes, and has a set direction.** A dolly zoom trigger's new **Direction** (`dolly_direction`: east, west, north or south) says which way its walk runs, drawn as orange arrows on the brush in the 2D views; `auto` keeps the old guess. The effect is now full only while the player looks down that walk: it fades as they turn to a side door or the floor (gone by 70° off) and comes back when they look down the corridor again, eased so a glance does not pump the lens. The default widest view is 130° (was 140°); `Office_Floor`'s trigger runs east and stops at 130° (was 150°).
- **Once triggers fire once.** A `Once` trigger now fires on its first activation and never again: no `OnEndTouch` on later passes, `TouchTest` cannot fire it again, a Once `hurt` trigger deals one blow, and the fired set is saved with the game, so loading a save no longer re-arms it. The new `Reset` input re-arms one for one more firing (a `Multiple` trigger ignores it). A trigger saved without a type is Once at runtime too, as the editor always showed it; the two test maps that relied on the old reading say `Multiple`.
- **Many models in view no longer crash the model pass.** Each run of identical models drawn together has a vertex array of its own, kept for later frames; when the set of them was full it was emptied to start again, and that could happen while a frame's runs were being planned, so the runs planned before it named deleted arrays. HD_High stopped with a GL error and Classic could crash outright, walking into a room with enough different models (`Office_Floor`'s long corridor). The set now makes room before a frame's runs are planned, never during.
- **Dark brick texture.** `assets/textures/dark_brick.png`, made by `tools/make_dark_brick.py`, with HD maps: big, charred, near-black hand-made brick with rounded chipped arrises, pits, hairline cracks, ashy bloom and soot, fired copper clay showing in the chips, and deep black joints, lit from the upper left. The bond is irregular: each course has its own brick lengths, with odd short and long bricks, its joints kept clear of the courses above and below; course heights vary, and each brick sits a little high or low and tilted, so the mortar lines break up. It is square and tiles both ways without stretching a brick; at 64 units a tile a brick is about 21 x 8 units.
- **The System/360 room.** `Office_Floor` has a machine room behind the corridor's south wall, through its three middle doors (`tools/make_office_floor.py`). It follows 1960s machine-room photographs: a bright white room on a pale raised floor (`assets/textures/raised_floor.png`, made by `tools/make_raised_floor.py`, with HD maps), rows of fluorescent panels in a tiled ceiling, and tape units along the back wall with their reels turning, mostly white reels with a few orange and blue. The CPU's red frames stand on the west wall, the lamp-panel console faces the doors with its desk and operator's chair, and two 1052 printer-keyboards stand beside it. Card reader, line printer and disk drives are in the middle, work desks back to back by the doors, and a rack of reels and filing cabinets on the east wall. The room and the corridors are lit by light volumes, flat boxes tiling the floors, each lit from above its middle, for the photographs' even white light; the corridor's point lights are kept, switched off (`--lighting points` puts them back on).
- **Light volumes meet without a seam in HD_High.** HD_High decodes a lamp's colour to linear light, which also took a light volume's edge fade to the 2.2 power: two volumes side by side lit the gap between them at under half strength, a dark line. The fade is now undone first, so they add up to full strength as in Classic.
- **Office_Floor at player scale.** The office corridor map is a quarter of its old size, so its corridors, rooms and doors suit a player 100 units tall. Its twelve dining chairs keep their size and still line the corridor, in threes between the doors. Its doors show an office door (`assets/textures/office_door.png`) on the side that faces the corridor or room.
- **A conference room on its own: `maps/conference_room.json`.** A building's corner with glass from floor to ceiling on two sides, black mullions, and a city outside (`assets/backgrounds/city_day_panorama.webp`, a daytime skyline ray-cast by `tools/make_city_panorama.py`). It has dark brick walls, a black acoustic ceiling, a glossy black marble floor, and a giant LED wall curving round one corner with smoke drifting over it (`led_smoke.gif`). There is a boardroom table with high-backed chairs, black leather sofas and armchairs, and a marble coffee table. The furniture is procedural models in `models_office.fiopak` (`tools/make_conference_models.py`), along with a round meeting table and meeting chairs; the textures come from `tools/make_conference_textures.py`. `tools/make_conference_room_map.py` builds the map.
- **Animated GIFs can glow in HD_High.** A GIF with a `.mat.json` beside it gets material maps, made from its first frame, while its frames still play over them, so an emission map lights the animation. A GIF without a sidecar still has none.
- **Office_Corridor is now Office_Floor** (`maps/Office_Floor.json`, built by `tools/make_office_floor.py`), on its way to a whole late-1970s office floor.
- **1970s texture pack.** `assets/1970s.fiopak` holds `assets/textures/1970s/`: walnut panelling and doors, orange, hexagon and mustard carpets, cream plaster, white laminate, green steel, a perforated ceiling, prismatic light lenses, taupe partition fabric, brown brick, satin aluminium and bronze, each with HD maps, made by `tools/make_70s_textures.py`.
- **1970s break room and lounge models.** `tools/make_70s_breakroom.py` adds 50 period models to `assets/1970s.fiopak` under `assets/models/1970s/breakroom/`: a lime velour sofa (with a crochet throw) and armchair, coffee and cafe tables, stacking chairs, a kitchenette, fridges, a lit snack vending machine, a radio, toaster, wall phone, tea urn, rota board and other kit; vinyl and corduroy beanbags; walnut, teak, chrome-and-glass and lacquered cube bookshelves, bare and stocked with books, files, magazines and ornaments. Also oval wallpaper and maroon carpet textures in `assets/textures/1970s/`.
- **An overhead projector's show** (`tools/ohp_slides.py`): seven transparencies lettered in URW Gothic (`tools/fonts`), one of them thrown keystoned onto a screen (`1970s/ohp_screen.png`, emissive, and `ohp_screen_lit.png`, plain paint) and lying on the projector's glowing stage, the way the presenter lays it (`1970s/ohp_sheet.png`), and the projector light's cookies (`1970s/cookies/ohp_beam_*.png`), which let light out only through the projected square.
- **`maps/Projector_Test.json`: a dark room, two ways.** Two meeting rooms lit only by their overhead projectors (`tools/make_projector_test_map.py`). In one the screen glows by itself; in the other a shadow-casting cookie light at the lens lights it. Each has a thin fog brush cut to the beam's frustum, with dust drifting in it.
- **Projector rooms furnished from the 1970s meeting-room photo.** The overhead projector is now the `Overhead_Projector_70s` model (its head tilts with the projection), standing on the end of a boat table among tub swivel chairs. Cream walls, walnut skirting, a walnut cupboard wall, a wall clock, a whiteboard, a door with its light switch off, ceiling angle trim and pot plants. The ceiling has six surface-mounted 2' x 4' troffers whose lenses show the dead tubes behind them, and a row of cylinder downlights (`Downlight_70s`, new), all switched off.
- **The meeting rooms look used.** Air diffusers and a return grille in the ceiling; a corkboard crowded with memos, a month of the 1978 wall planner, a phone list and a postcard; two framed screen prints; sockets on the skirting with the projector's lead run to one; a yellow pad and a pencil at every place, memos, a water carafe, a waste bin heaped with paper and a coat stand with a hat on it. The whiteboard has the meeting's notes and the clock has a face. The pictures are drawn by `tools/office_paper.py`, for use through the building.
- **The Play hint is keys, at the top of the screen.** Play opens with an **ESC** keycap and "Pause", and an **F12** keycap and "Fullscreen", a wide gap apart, centred right at the top of the view (drawn by `engine/view_hud.py`, `PLAY_MODE_KEYS`), no longer as words just below the view's middle. The new settings.ini `[Display] prompt` puts it at the `top` (the default), the very `bottom`, or turns it `off`. The messages that sometimes take its place (Play stopping) show in the same place, at the bottom when it is off.
- **Spawner inputs.** `Toggle`, `SetSpawnType`, `SetSpawnCount`, `SetMaxSpawn` and `ResetCount`.
- **Plugins.** `register_gui_source` and `register_gui_entity_reader` let a plugin's values and entities be shown on screens; `gui_press`, `gui_input` and `gui_focus` work screens from a plugin.

See [GUI Editor](https://github.com/ViciousSquid/Fio/wiki/GUI-Editor).

## DOORS, MOVERS AND ELEVATORS

- **MoveToPathNode.** A new mover input that sends it to a named PathNode and stops it there, for elevator floors.
- **OnMoverArrived.** A PathNode fires it when a mover reaches it, so each floor of a lift can open its own door. A GUI reads a mover's `{Lift.node}` (where it last stopped) and `{Lift.target}` (where it is going).
- **Riding movers.** Use triggers in a mover's group are used where the mover has carried them, and decals can be attached to a mover (**Attach to Mover**, `parent_mover`) as lights and portals already could.
- **Doors give way.** A closing door that would enter the player opens again, and an opening one waits, instead of pushing the player through the floor.
- **Double doors.** Doors with the same **Linked Doors** name (`door_link`) give way together: when one leaf reopens for a player, the others reopen with it, so a double door's leaves stay in step.
- **Locked hint.** A locked door shows the Locked hint only when it takes a key.

See [Doors and Movers](https://github.com/ViciousSquid/Fio/wiki/Doors-and-Movers) and [Decals](https://github.com/ViciousSquid/Fio/wiki/Decals).

## GRAVITY VOLUMES

- **Gravity volumes.** Select brushes and choose **Convert To: > Gravity Volume**. Inside, the player, monsters and physics bodies fall along one of six directions at a set strength, zero-g included. A change of direction fades through zero over the blend time.
- **I/O.** Enable, Disable, Toggle, SetGravity, FlipGravity, SetStrength and SetBlendTime, with OnEnabled, OnDisabled, OnGravityChanged, OnPlayerEnter and OnPlayerLeave. The smallest volume holding a point wins.
- **Cost.** A map without gravity volumes pays nothing.

See [Gravity Volumes](https://github.com/ViciousSquid/Fio/wiki/Gravity-Volumes).

## PORTALS

- **Portal holes.** An active, linked portal cuts a hole for the player in the wall it stands on, so a portal set on a wall can be walked into.
- **Shimmer.** A portal's **Shimmer** (Off, Feather or Rim; Feather by default) feathers its aperture's edges into what is around it.
- **Through portals.** Monsters see, shoot and chase through a portal when it is the shorter way to their target. Physics bodies go through open portals with their turn, velocity and spin, and a player's transit is heard at both ends.
- **Safe exit.** A player or body that would not fit at the exit comes out just in front of the portal instead.
- **Carrying through portals.** A `prop_physics` the player is carrying goes through a portal with them, still in their hands. One wider or taller than the aperture is let go of when pushed up against it, and stays behind.

## MONSTERS

- **Alerts.** Monsters notice gunfire, explosions, splashes, portal transits, bodies, deaths, near misses and other monsters' shouts, then stop, walk to the spot, look around and return. A yellow or red `!` or `?` over a monster shows what it is doing. Sound does not travel through walls, but does through doors.
- **Doors.** Human type monsters open unlocked doors in their way and wait for them to open. A monster that goes through doors to investigate remembers them and goes back through them, reopening any that have shut, before it walks home or resumes its patrol. Only doors near a walking monster are looked at, through the spatial grid.
- **Gravity.** Monsters follow gravity volumes, walking on walls and ceilings.
- **Noises.** `debugsounds` draws each noise in Play as a fading disc, as far as monsters can hear it.
- **Non-hostile and Projectile Sprite work.** A **Non-hostile** monster never chases or attacks the player. A flying monster's **Projectile Sprite** is drawn for its shots. The AI's **Range** is now labelled **Hearing range**, which is what it sets.

See [Monster](https://github.com/ViciousSquid/Fio/wiki/Monster).

## DEATHMATCH

- **Fuzzy bots.** Bots choose between retreating, the objective, resupplying, attacking, chasing, investigating and roaming with a small fuzzy rule base, and hear as monsters do.
- **Fortress arena.** A large arena of two keeps for 8 to 16 players, playing Deathmatch, Team Deathmatch or CTF, from **Plugins > deathmatch > Load Fortress arena** or the LAN dialog.
- **Gravity volumes.** Bots, human fighters and flags respect gravity volumes, over LAN too.
- **pick reads bots.** The console's `pick` opens a panel with a bot's state and its fuzzy decisions.

See [Deathmatch Plugin](https://github.com/ViciousSquid/Fio/wiki/Deathmatch-Plugin).

## WORLD & RENDERING FEATURES

- **Terrain strata walls.** Where the terrain ends, its sides are drawn as a cliff cut through the ground: topsoil in the terrain's own colour, subsoil with roots, folded sedimentary beds with fossils and ore, a metamorphic band and a crystalline basement. Set in Terrain > Appearance > Strata.
- **Glow I/O.** `GlowOn`, `GlowOff` and `ToggleGlow` are inputs of brushes, doors and movers. A Glow brush switched off leaves the glow pass, gives no light and casts a shadow. Stop restores the authored state.
- **Water caustics.** Water brushes can cast moving caustic light: **Caustics** Off, Top, Side or Both, with **Caustic Reach** (16 to 4096) and **Caustic Strength**, in the light of the water's tint, on brushes and terrain, in both renderers.
- **Seamless water.** Touching water brushes meet without a seam and share one reflection probe chosen for the body of water they make.
- **Light volumes.** An idTech 4-style light that lights exactly a box from a source point that can be anywhere. Right-click a brush and choose **Convert To: > Light Volume**. See [Light Volumes and Cookies](https://github.com/ViciousSquid/Fio/wiki/Light-Volumes-and-Cookies).
- **Light budgets.** Low-power GPUs, and the Android player, keep 48 lights.
- **Pickup look.** Settings > Appearance > **Pickups** draws the weapon pickups as **Neon** tiles (the default) or the **Flat** badges, with **Rotates** for their spin. Collectible Props are lit by the world unless **Lit by world** is off.
- **Showcase map.** Updated showcase map.

## ENGINE & SIMULATION

- **Change journal.** Changes reach only the tables they concern, and a monster turning updates its heading without re-resolving its whole row.
- **Logic tick.** Doors and movers at rest, emissive-brush checks and dead-sink pruning cost nothing when nothing applies.
- **At rest, nothing is asked.** Physics and the mover publication return immediately when no body or mover has moved.
- **Entity table.** Moving many entities is no longer quadratic (2,000 moved rows: 54.6 ms to 1.6 ms), and monster headings no longer rebuild sprite candidates.
- **Monsters.** Fixed a wall-slide typo that stepped monsters into walls on the per-monster path, and the per-monster and batched AI paths now agree tick for tick.
- **Model collision.** A model file is read once per Play session, triangles are built in bulk with NumPy, and unmoved models keep their triangles. 40 chairs: Play-start sync 1,737 ms to 43 ms, so an explosion no longer freezes the game.
- **Player against meshes.** The player's mesh passes only walk triangles near the capsule (6.3 ms to 0.43 ms a tick against a 1,924-triangle model). A mesh contact over a floor box no longer throws the player to the floor's edge and into the void.
- **Rotate.** Rotations keep turning through cutscenes and death, are saved with the game, and a carried model's facing is restored after Stop.
- **Light paths.** A looping light path can no longer fire `OnPathNodeReached` 64 times a tick.
- **Monster thread timing.** The monster thread sleeps until its next tick is due, as the logic thread does, so monsters no longer judder from uneven updates.
- **Gameplay sounds.** The sounds the engine plays by itself (water, pain, death, hits, shots, explosions) are named in one place, `engine/gameplay_sounds.py`.

See [Change Journal](https://github.com/ViciousSquid/Fio/wiki/Change-Journal).

## EDITOR

- **Floating panels stay floating.** A floating panel now only docks while **Shift** is held. Its float button, a double click on its title bar, saved layouts and Reset Layout dock it as before.
- **macOS system menu bar.** On macOS, Fio's menus go in the system menu bar. Set `[Display] macos_native_menu_bar = False` to keep the in-window bar.
- **Play from the menu and console.** **Debug > PLAY** starts a Play and becomes STOP while one runs. The console gains `play` and `stop`.
- **Asset Browser.** FACE now sits beside INSPECT, and both wear the Play button's green. The toolbar no longer has a Rotate button (Shift+R remains).
- **Texturing lands on the right face.** Fixed three ways a texture edit could land on another face: Return applying the last texture, the mouse wheel changing the Inspector's face or values, and small Face Mode drags not counting as clicks.
- **Undo and redo.** A property edit of one object is now an undo step. A 2D drag, resize or drawn brush is one step, undone by the first Ctrl+Z. A click selects without editing. Console edits mark the map modified. Gestures and previews end cleanly on undo, redo, Play, a selection change or a level load. Locked objects can no longer be rotated.
- **Faster undo.** Undo, redo and checkpoints run with the garbage collector paused (BigWorld test map: about 114 ms to 60 ms), and a streamed map's checkpoint and restore copy the world once.
- **2D views.** Clicks and marquees only test brushes that may be under them (a marquee step: 10.6 ms to 0.35 ms). Things and I/O links are culled and cached, pens are made once per repaint, and the cull index is patched from the editor's journal instead of rebuilt on every edit.
- **Scene Hierarchy.** Renaming an object updates its row in place instead of rebuilding the tree.
- **Selection.** The selection's centre is computed with arrays (Select All on 3,604 brushes: 12.1 ms to 2.9 ms per paint).
- **Big World.** Unloading a cell copies only its changed records, and loading a Big World save no longer builds a base level it never reads.
- **Transform gizmo.** A Blender-style Move / Rotate / Scale gizmo in the 3D view.
- **pick.** In Play, the console's `pick` freezes the world; click a monster, Deathmatch bot, door or mover and act on it (kill, unkill, clone, debug, open, close or fire).
- **spawn playerstart.** The console's `spawn` can now place a PlayerStart, and a new PlayerStart never stands in the ground.
- **2D door and mover labels.** Labels turn with the brush, doors are tinted orange, and a small arrow shows a brush's travel.
- **Cutscene images.** The cutscene wizard has image events, taking images from the `assets/` folder only.
- **Asset Browser.** The Audio tab is a list of path, length and a play/stop button, and hides the sounds the engine plays by itself. Model tiles show a shaded, textured thumbnail, cached on disk (`[AssetBrowser] WireframePreviews = True` brings back the wireframes).
- **Play HUD prompts.** How-to prompts show once a session, the throw prompt is gone, and a use trigger's own **Use Label** always shows.
- **Settings that work.** **Autosave** on Settings > Editor is saved and loaded. **Highlight selected brushes**, **Click to select in 3D view**, **Show connection lines** (also remembered from `F1`) and **Invert Mouse Look** now do what they say. Show Caulk and Selection Transparency, which did nothing, are gone.
- **Console.** `r_renderer Classic` switches to Classic, as `r_renderer Forward` does. **Help > Keys** lists `F9` in Play as split-screen.

## FROM THE 3.5.2 UPDATES

- **Rotate.** Every model Prop can rotate, set on its **Animation** tab with three modes and a Preview, and driven by `StartRotate`, `StopRotate`, `ToggleRotate` and `ReverseRotate`.
- **Lights on paths.** A Light whose `path_target` names a PathNode travels along the chain during Play.
- **Reel-to-reel pack.** The bundled `assets/bundled_reel_to_reel.fiopak` model pack and the `Reel_To_Reel_Test` map.

## MAPS AND ASSETS

- **1970s desk props and photocopiers.** Thirty-eight procedural models in `assets/1970s.fiopak` under `assets/models/1970s/props/`, made by `tools/make_70s_props.py`: stoneware, glazed, flower-band, diner, smoked-glass and enamel mugs (some with black or milky coffee, one drunk down to a stain), a cup and saucer, a coffee ring stain and a coffee set on a tray; hardboard, plastic and aluminium clipboards with spring clips, printed forms, a carbon-copy set, a pencil and a biro; cut-glass, brass, copper, melamine, ceramic, spinning, beanbag and floor-standing ashtrays with butts, ash and a lit cigarette; a plain cigarette packet and a box of matches; a console photocopier (cover closed, lifted, and OUT OF ORDER with its fault lamp lit), a desktop copier on a steel stand, reams of paper, a torn ream wrapper and spoiled copies. Their materials are in `office_1970s_props.mtl` and their small printed pictures beside them; no makes or brands.
- **Green-screen email terminals.** The 1970s `Terminal_70s` now has a flat 4:3 GUI screen (`terminal_screen`, a `tools/gui` material) where its glass was, so each terminal can show its own green phosphor page. `tools/office_emails.py` writes those pages for an invented firm's late-1970s mail system: one company memo that every terminal shares, personal mail that no two terminals share, junk mail, mailbox listings, half-written replies and sign-on screens, all 80 columns by 24 rows in RFC 733 style. `maps/Email_Terminals_Test.json` (`tools/make_email_terminals_test_map.py`) is a room of forty desks to see them in.
- **Physics desk things.** Map generators place mugs, cups, clipboards and small ashtrays as carryable physics props, and the floor-standing pedestal ashtrays as props that a shove knocks over and that stand up again in your hands (`physics_of` in `tools/make_office_floor.py`). Chairs on castors are physics props too (`Things.physics_model`). The clipboard hung on a nail stays put.
- **Sharper floors at a glance.** Both renderers turn on anisotropic filtering (16x, where the driver allows it) for map and model textures, so carpet and tiles no longer smear into streaks toward the horizon. The 1970s carpets are re-woven with a fine heather and fleck instead of broad blotches.
- **All plants have a pack of their own: `assets/models_plants.fiopak`**, under `assets/models/plants/`: the twenty 1970s plants, the ficus and orange planters (once in `1970s.fiopak`) and the rubber plant (once in `models_office.fiopak`). Their materials are in `plants_1970s.mtl` beside them. The shipped maps point at the new paths (`assets/models/plants/Retro_Rubber_Plant.obj`, `assets/models/plants/Ficus_Planter.obj`); a map of your own that names an old path needs the same change.
- **1970s office plants.** Twenty potted plants in `assets/models_plants.fiopak` under `assets/models/plants/`, grown by `tools/make_70s_plants.py` from fixed seeds: rubber plants, snake plant, spider plants (one in a macrame hanger), yucca canes, a red-edged dragon tree, kentia and parlour palms, a split-leaf plant on a moss pole, a Boston fern on a walnut stand, an umbrella tree, trailing pothos, cacti, succulents, a cast-iron plant, a weeping fig and two planted troughs for office-landscape dividers, in glazed ceramic, terracotta, white fibreglass, orange lacquer, chrome, copper, wicker and walnut slats. They share `plants_1970s.mtl`.
- **button_test.** The red button is replaced by a keypad: type 1234 to open the locked door, and the lock screen beside it turns from LOCKED to UNLOCKED.
- **gui_screens_test.** GUIs on models: a CRT terminal reading mail, a flat panel that switches a lamp and the kiosk's screen, a spare panel with no GUI (dark in Play) and an information kiosk with pages.
- **gui_control_test.** One GUI panel opens portals, spawns props, flips gravity and opens a door through plain I/O, and shows what it has done without a LogicState.
- **Elevator_Test.** A three-floor building with a working cargo lift behind brushed-steel doors that part from the middle, worked only by GUIs: a CALL panel beside each shaft door and a tablet that rides in the car, both greyed out during a ride by reading a relay's state. Its logic is two relays. CALL where the lift waits opens its door, so the lift can be entered from the start and after its door has shut. Shaft doors close themselves and give way, and floor indicators show where the lift is.
- **gravity_test.** A gravity chamber whose walls can each be made the floor, with physics props, monsters and an upside-down portal exit.
- **portal_test_moving.** A portal riding a rotating turntable, linked to a fixed one.
- **physics_test.** A tower of crate brushes knocked down by a burning, exploding oil barrel.
- **Retro office desk.** A new bundled desk model with a walnut texture, at the dining chair's scale.

## SAVING AND USER DATA

- **Out of the install folder.** A built Fio always keeps settings.ini, autosaves, saves, logs and exported packages in the user folder, copying an earlier build's files across the first time. Save As starts in `Documents/Fio/maps`, and saving a shipped map makes a copy there. A source checkout is unchanged.
- **Backups.** An explicit save keeps the files it replaced as `<map>.json.bak` and `<map>.paint.bak`, and writes the paint file before the map.
- **Map logic's own save slots.** A map's `save`, `quicksave`, `load` and `quickload` use its own slots, `map-<map>-<name>.fiosave`, at most 16 per map, instead of the player's.
- **Autosave names.** Autosaves are named `<basename>-<path hash>_autosave.json`, so two maps with the same name, or two untitled maps, no longer share one.
- **Logic Graph Apply.** If the undo checkpoint fails, Fio asks before applying.

## RELIABILITY & DATA INTEGRITY

- **Map validation.** Values that crashed the editor or broke Play are refused on load: NaN, infinite or oversized numbers, null light colours, malformed Prop rotation, scale or model path, and brushes covering an unreasonable area. The standalone player now validates packages too.
- **3D view.** A frame that fails ends its painter cleanly, fixing a delayed crash.
- **2D paint safety.** Both 2D paint paths end their painter whatever happens.
- **Asset archives.** A backslash in an archive member name is now caught on Windows as well.
- **Wide lines.** Line widths above 1.0 are no longer requested in forward-compatible OpenGL contexts (macOS, Mesa), which refuse them.
- **Android player draws with Classic.** The player's own world renderer is gone: worlds on Android are drawn by Classic, the desktop's renderer, unchanged, on OpenGL ES 3.2. A world looks on a phone as it does in Play on the desktop. The phone uses Classic's low-power lighting with smaller shadow and sky maps. It draws at the screen's full resolution and as far as the desktop does (4096 units), so distant parts of a world no longer vanish into fog a short way off: on a Pixel 8a it holds 60 fps at full resolution.
- **Android player starts on a real phone.** Builds could link the Java bridge (pyjnius) to the wrong Android host, so the player quit as it started on a Pixel 8a while the emulator was fine. It is now pinned, and the APK check refuses such a build.
- **Android start page.** With no world open, the player shows the Fio logo, what it plays (worlds made in the Fio editor, as `.fiopak` files), a link to github.com/vicioussquid/fio, and **Open a world (.fiopak)**. The file picker opens only from that button.
- **Android player on Mali GPUs.** The menu and HUD failed to draw on Mali GPUs (such as the Pixel 8a's) with a GL error, because two kinds of texture shared one texture unit. Each kind now has its own unit.
- **Gamepads on Android.** Android numbers a pad's buttons differently from Windows, and the player read them in Windows' order: **Start** opened the scoreboard, a left-stick click paused and **Select** did nothing. Pads are now read by button name, so every button does what it should on any pad. While a pad is in use the touch controls are hidden (a touch brings them back), the menus work from the pad (D-pad or stick to pick, **A** to choose, **B** to go back), and prompts name the pad's button (`[X] Open`, `[Square] Open` on PlayStation) instead of the keyboard's `[E]`; on touch they say `[Use] Open`.
- **Messages on Android.** A world's on-screen messages (`message`, `message2` and `message3` from a logic_command, and a cutscene's message lines, such as `_SHOWCASE`'s "ViciousSquid presents..." and "Ride the platform...") were never shown by the Android player. They now appear, fading in and out and queueing as on the desktop, above the touch controls.
- **Open .fiopak files with a tap on Android.** Tapping a world in Files, Downloads or another app offers **Fio Player**, which opens it, as **Open a world** does; a world opened while the player runs replaces the one being played.
- **Quick taps on Android.** A tap short enough to start and end within one frame was lost, so Pause, Jump or Use could ignore it. That happened more often in heavy worlds. Such a tap now presses its button for one frame.
- **Missing files.** Every file Fio is asked for and cannot find goes into one list. The first report of each posts one warning to the Debug Console, maps and the engine's own assets are checked on load and when Play starts, and the console's `missing` lists them (`missing clear` forgets them). See [Missing Files](https://github.com/ViciousSquid/Fio/wiki/Missing-Files).
- **Untrusted maps and assets.** Terrain paint is limited to 4096 chunks per layer, a glTF reads each external buffer once within a size cap, OBJ files are capped at 6 million vertex records, map-chosen sprites and HUD images are size-checked before decoding, a corrupt package sound no longer ends the game, and an export only collects linked maps from `maps/`.
- **Read-only installs.** On Windows a folder's writability is tested by writing to it, so Program Files installs and Controlled Folder Access no longer break every settings save, autosave and crash log.
- **Settings saves.** A settings file that cannot be written is reported once per session instead of raising errors, and Apply & Restart stops if settings could not be saved.
- **Crash log first.** The crash log is installed before the PyQt5, NumPy and OpenGL imports, so a broken install no longer exits silently in windowed builds.
- **Exports.** Closing the editor waits for a package export to finish, and an export with warnings says "Exported with N warning(s)" and lists them.

## TESTING & QUALITY ASSURANCE

- **Golden frames.** Golden frames and shader sources for Classic, with a source lock that must be re-recorded deliberately.
- **Bit-identical checks.** `tools/verify_identical.py` compares every pixel and every Debug Tables column between two checkouts for both renderers. `tools/trace_play.py` digests 600 ticks of Play on eight maps, and `tools/frames_dump.py` keeps a renderer's frames for comparison.
- **Before / after on real hardware.** A new workflow compares a branch with its base on the macOS runner's GPU and on software GL.
- **CI coverage.** Tests that ran in no job now run, a GL tier without a context fails instead of skipping, Windows test jobs can fail the workflow, and the release build is gated on both the Linux and Windows suites.
- **Benchmarks.** `tools/bench_hd.py` and `tools/bench_entity_rows.py`, plus registered and benchmarked small-N crossovers.
- **Cross-platform UI parity.** The editor's layout is compared control by control on Windows, macOS, Linux X11 and Wayland.

## COMPATIBILITY AND UPGRADE NOTES

- **Masses in kilograms.** A map or save without `"mass_unit": "kg"` has each stored `mass` multiplied by 20 as it loads, so a standard crate weighs 20 kg. The file itself is untouched until it is saved again.
- **Tool texture names.** Old names for tool textures, such as `nodraw.jpg`, `textures/clip.jpg` or `/assets/textures/nodraw.jpg`, become the `tools/` names as a map loads, and a gravity volume's faces take `tools/gravity.jpg`. The next save writes the new names; the map version stays 5.
- **Prop and prop_physics.** A `prop` record with physics, or carryable, collectible or explosive, loads as a `prop_physics`. `tools/migrate_prop_physics.py` rewrites map files once (`--check` for CI). Trigger filters read `prop`, `prop_physics` and `physics` as physics props.
- **Physics setting.** Basic mode is gone: physics is Off or Soma.
- **Flying CTF.** Maps saved with `game_type` `fctf` load and play as `ctf`, and their `air` navigation nodes are ignored.
- **Several terrains and .paint files.** The first terrain is still `terrain_data`; the others are `additional_terrains`, and their paint goes in the map's `.paint` file under `terrains`, by terrain id. A build from before several terrains loads only the first terrain and keeps only that one when it saves.
- **Simplified collision.** New Props start with Simplified collision, and plain Props keep the collision their map saved. Every `prop_physics` collides as its Simplified shape, whatever its map saved.
- **Plugin API 3.0.0.** The API moves from 1.9.0 to 3.0.0. Version 2.0.0 exposes Soma, the player and LogicState to plugins without changing 1.9. Version 3.0.0 makes Soma core: `RuntimeAPI.physics` is the session's `Soma` itself, and `EditorAPI.register_physics`, `EditorAPI.select_physics` and the contract's `Physics`, `Body` and `PHYSICS_CONTRACT_VERSION` are removed. A plugin that used none of them loads as before. The `things_changed` and `physics.crossed_cell` events are new. See [Plugin API](https://github.com/ViciousSquid/Fio/wiki/Plugin-API).
- **Settings.** New settings.ini keys include `[Settings] physics_mode`, `[Settings] simplified_collision` and `[Display] ToolOpacity`. See [settings.ini Reference](https://github.com/ViciousSquid/Fio/wiki/settings.ini-Reference).

---

**Fio 3.6.0.0 — Two renderers, one world.**

---


## Fio 3.5.1.0
> _November 2026_

 [A world is a program, and its objects have verbs.](https://github.com/ViciousSquid/Fio/wiki/Algebra-and-Verbs)

Fio 3.5.1.0 is a substantial refinement of the 3.5 architecture. This release concentrates on renderer efficiency, editor responsiveness, simulation reliability, native presentation, asset handling and release hardening.

The underlying philosophy remains unchanged: **the map is the program, the editor is the engine, and the world is executable without a compile or bake stage.**

## RENDERER & GRAPHICS

- **Still-frame rendering optimisation.** Rendering now avoids unnecessary scene-row examination and shadow-caster scans when nothing has changed.
- **Shadow caster caching.** Reuses caster sets and per-light visibility information while relevant geometry and transforms remain unchanged.
- **Portal visibility improvements.** Off-screen portals are rejected, near-plane intersections are clipped correctly, and duplicate portal views are avoided.
- **Projected light cookies.** Adds textured light projections, allowing patterned illumination to be projected into the world.
- **Lens and water effects.** Expands the rendering pipeline with additional water and lens effects.
- **Decal improvements.** Extends decal rendering and introduces text-based decal support.
- **Explosion effects.** Adds a dedicated explosion system and associated rendering infrastructure.
- **Camera shake.** Introduces a dedicated shake implementation.
- **2D viewport optimisation.** Uses cached scene data and bounds-based culling rather than repeatedly constructing per-brush geometry objects.
- **HUD rendering.** Text is laid out once and font resources are reused rather than repeatedly constructed.
- **Render lifecycle improvements.** Reduces unnecessary work when the world is static and improves presentation-frame handling.

## NATIVE PRESENTATION & PLAY

- **Native Kiosk presentation.** Adds optional presentation in a separate native window, using the existing renderer rather than a separate rendering implementation.
- **Presentation fallback.** Falls back to the editor's 3D viewport when native presentation is unavailable.
- **Editor dormancy.** The editor avoids unnecessary work while native presentation is active.
- **Published-frame rendering.** Presentation frames are drawn when published, rather than continually repainting an unchanged world.
- **Presentation diagnostics.** Adds timing statistics and console controls for native presentation.
- **Play-mode stability.** Improves the relationship between editor rendering, simulation ticks and presentation.
- **HUD corrections.** Restores correctly centred prompts and improves text presentation.

## EDITOR

- **Asset Picker.** Introduces a searchable, filterable asset picker supporting loose files and asset packs.
- **Model placement.** Placement becomes camera-aware, stops short of walls and aligns models with floors.
- **Model wireframes.** Adds model wireframe representation to 2D editor views.
- **OBJ and GLB selection.** Improves model selection and placement workflows.
- **Multi-selection editing.** Property changes can be applied to compatible selected objects without overwriting unrelated object-specific values.
- **Property Editor.** Improves panel construction, shared styling, caching and responsiveness.
- **Lazy property construction.** Expensive property tabs, including Prop physics settings, are constructed when first needed.
- **Scene Hierarchy.** Selection changes update existing rows rather than unnecessarily rebuilding the hierarchy.
- **2D views.** Reduces redundant repainting, caches scene information and improves wireframe handling.
- **Undo/redo.** Introduces a byte-budgeted history with shared terrain-paint data, reducing duplicated checkpoint memory.
- **Terrain sculpting.** Sculpt strokes update the dense terrain representation incrementally rather than rebuilding the entire representation on every mouse movement.
- **Package export.** `.fiopak` export runs asynchronously on a worker thread, keeping the editor responsive.
- **Export consistency.** Exports use a scene snapshot taken when the operation begins.
- **Editor interaction.** Fixes multi-selection editing, grid behaviour, selection restoration and other interaction edge cases.

## ENGINE & SIMULATION

- **Physics organisation.** Reorganises physics into a dedicated package with separate API, registry, bookkeeping and implementation modules.
- **Simulation scheduling.** Improves tick scheduling, thread coordination and handling of delayed updates.
- **Collision visualisation.** Prevents debug rendering from unnecessarily rebuilding simulation state.
- **Projectile collision.** Projectiles and knockback now sweep their paths rather than relying solely on endpoint checks.
- **Trigger processing.** Uses ordered, staggered trigger polling to distribute simulation work.
- **Monster AI.** Improves path-node caching and recovery from stuck movement.
- **Explosion handling.** Validates and clamps invalid explosion parameters.
- **Logic and entity I/O.** Improves dispatch locking, thread ownership and event delivery.
- **Level transitions.** Improves level-changer queries and related simulation operations.
- **Deathmatch.** Strengthens multiplayer event handling and thread-safe kill processing.

## RELIABILITY & DATA INTEGRITY

- **Fault containment.** Rendering, logic, AI and plugin failures are handled without repeatedly destabilising the application.
- **Crash diagnostics.** Adds persistent crash logging, rotating crash logs and background-thread exception reporting.
- **Plugin isolation.** Failed plugin registration cleans up partial UI registrations. Disabled plugins cannot continue injecting UI or executing wrappers.
- **Logic thread recovery.** Faulted worlds are no longer repeatedly ticked while shutdown is pending.
- **Save integrity.** Rejects non-finite save data and improves save/load locking.
- **Terrain integrity.** Improves terrain validation, compressed sculpt persistence and handling of legacy paint data.
- **GLB validation.** Improves handling of invalid model materials, accessors and scene data.
- **OBJ processing.** Packs face data and improves export-companion parsing.
- **File safety.** Improves symlink handling, file permissions and read-only installation support.
- **Settings.** Improves autosave interval validation, writable save locations and application restart behaviour.
- **Console.** Bounds the logic-command queue and improves command handling.

## ASSET MANAGEMENT & PACKAGING

- **Asset archives.** Improves archive-backed asset access and indexed reads.
- **Asset Picker.** Supports discovery and selection across loose assets and asset packs.
- **Bundled furniture.** Adds a bundled furniture `.fiopak`.
- **Asset library.** Expands supplied textures, decals, backgrounds, sprites and supporting assets.
- **Font licensing.** Adds bundled font licence documentation.
- **Package export.** Improves dependency handling and asynchronous packaging.
- **Showcase.** Updates the showcase map and its supporting assets.

## PLATFORM SUPPORT & USER INTERFACE

- **Cross-platform fonts.** Improves application-font inheritance and editor font consistency across Windows, macOS and Linux.
- **macOS font sizing.** Preserves configured font sizes under Cocoa.
- **UI stylesheet.** Corrects generated stylesheet formatting and avoids redundant global font-change events.
- **Android overlays.** Improves handling of foreground prompts and stacked runtime overlays.
- **Windows ARM64.** Expands native platform test coverage.
- **Linux.** Improves native presentation and Wayland test infrastructure.
- **Native UI consistency.** Improves sizing, presentation and interaction behaviour across platforms.

## TESTING & QUALITY ASSURANCE

- Expanded regression coverage across renderer, simulation, editor, persistence, plugins and platform-specific behaviour.
- Native Kiosk presentation tests across Windows, macOS, Linux X11 and Wayland.
- Additional real-widget tests for editor and threading behaviour.
- Expanded hostile-input tests for LAN multiplayer.
- Regression coverage for terrain sculpting, save synchronisation and undo history.
- Tests for asynchronous package export and scene snapshot consistency.
- Improved test isolation, including independent settings files.
- Additional renderer diagnostics and performance instrumentation.

---

**Fio 3.5.1.0 — The same world, the same runtime, less unnecessary work.**

---


##  Fio 3.5.0.1511 
> _November 2026_

 [A world is a program, and its objects have verbs.](https://github.com/ViciousSquid/Fio/wiki/Algebra-and-Verbs)

Fio 3.5 is a substantial upgrade bringing **tables all the way to GL**, a unified brush model, Deathmatch and LAN multiplayer, projected decals and wet surfaces, a redesigned Asset Browser, and an updated Android player.

## Rendering and engine performance

- **Tables all the way to GL.** The renderer consumes published numerical tables, including terrain, resolved model draw groups and overlay vertex arrays. Terrain OpenGL resources and drawing now belong to the renderer.
- **Batched angled brushes.** Convex brushes share GPU vertex storage and keep their transforms on the GPU. Face textures and UVs are resolved when meshes are built, with compatible faces grouped for drawing.
- **Updates follow changes.** Render passes retain matrices and instance data, update changed rows, and coalesce uploads. Unchanged geometry avoids repeated rebuilding and uploading.
- **Incremental cell occlusion culling in Play.** Cached spatial-cell groups and asynchronous hardware queries can skip hidden geometry. A cost-aware probe governor reduces or parks probing when its overhead is not worthwhile, with constrained budgets for low-power hardware.
- **Cheaper mover processing.** Movers publish changes once, player collision gathers candidates through a dense broad phase, and parked movers sleep outside the simulated area while retaining live I/O and catching up when needed.
- **Indexed terrain rendering**, with height grids built in the background in the shipped editor.
- Map textures and FIRE/ORB animations load when needed, reducing unnecessary startup work.
- Improved logic-tick pacing; garbage collection is settled at loading and Play transitions rather than during normal play.
- The editor's 2D views refresh at 10 Hz during Play to reduce competing work.

## Decals, wet surfaces and visual effects

- **Placeable image and wet decals** on brushes, terrain and models. Open the Decal Tool through Tools or the button beside Tint in the Asset Browser, choose an image, and click a surface. Select, drag, nudge, resize and delete placed decals.
- Images with **wet** or **puddle** in their names act as wetness masks, darkening surfaces and adding screen-space reflections on desktop. Other images paint stains such as grime and scorch marks.
- Included puddle, damp, stain and other sample textures, plus a **Wet_Decal_Test** map.
- **Projected blood decals**, blood on wounded actor sprites, and configurable gore levels: Off, Normal, Heavy and Verhoeven.
- **Directional damage indicators** around the edge of the view, enabled by default.
- Water gains broader waves, a **Wave Spacing** control, and reflection of effects in high-quality mode.
- Water and wet reflections fade with distance. Added `reflections 0|1` and `decalfade <distance>` controls.
- Portals gain a configurable **Fade Distance**, fading over the final quarter of that range instead of disappearing abruptly.
- Decals use batched drawing, update changed placements, and cull invisible instances before drawing.

## Deathmatch and multiplayer

- Added the (experimental) **Deathmatch plugin**, supporting free-for-all, Team Deathmatch and Capture the Flag.
- Tactical bots with difficulty settings, weapon and pickup seeking, and waypoint navigation.
- Automatic waypoint links, **Ctrl-K** manual links, and routes using movers and doors.
- **LAN lobby discovery** and host-authoritative matches, with message validation, transport hardening and keepalives.
- Spectator controls and menu, visible team flags and flag lighting, bot diagnostics, and two included arenas.
- Deathmatch joins **BigWorld** and **Tidy** as the three shipped examples demonstrating nearly all of the plugin API.

## Monsters and debugging

- **Eight-direction monster sprites** with persistent facing and corrected framing.
- Monster placement, hit spheres, sight, shooting and crossfire now agree with the actor's actual height and feet position.
- **Monster Debug** window: press **F7** during Play or use `monsterdebug [on|off]`. Includes Perception, Combat and Patrol tabs, with sight-line and hitbox controls.
- Added `hitboxes 1|0` to show the actual monster hit spheres used by player attacks.

## Editor and Asset Browser

- **Metro-style Asset Browser tiles**, with wide and tall textures spanning two slots, overlaid filenames, tooltips and animation previews.
- The browser paints visible tiles and decodes thumbnails on worker threads. Small thumbnails are cached by file version within a **100 MB image budget**, replacing retained full-resolution images and repeated decoding on folder visits.
- **Edit → Colours** adds saved grid colours and window title-bar colours.
- **H** hides selected brushes and entities; **Shift+H** reveals hidden objects.
- Scene hierarchy gains tag, hidden and lock indicators, with a consistent 200 px width across platforms.
- Player Start uses a player-sized model and sign.
- Loading uses a small floating progress panel. SysMon is more compact and retains its frame-time graph when collapsed.
- The pause menu uses **Fio UI** styling, with clearer render-mode naming.
- **Show whole world** is available in the View menu.

## Terrain

- Terrain paint uses **256 texels per chunk**, with conversion of older paint maps.
- Stamp textures tile at a fixed world scale.
- Placing and dragging stamps does less rebuilding; dragging rebuilds the affected stamp.
- Grass no longer grows on painted ground.

## Assets, packaging and Android

- **User asset packs:** place your own `.fiopak` archives in `assets/` to make their textures, models, sounds, music and sprites available to the editor and package exporter.
- Asset archives and game packages are **read in place**, without temporary extraction.
- Editor artwork ships in **editor.fiopak**, including the Player Start sign. Archive loading tolerates Finder metadata files. Sounds ship as loose files in `assets/sounds/`.
- Desktop builds no longer include the separate player; shared package handling lives in the engine.
- **Android player updated for the reworked engine**, restoring terrain, packaged cutscenes, model collision, water shaders and correctly placed angled brushes.
- Android supports the shipped plugins, including Deathmatch LAN play, menus and scoreboard.
- Android draws placed image decals, wet decals and blood. **Wet decals darken surfaces without screen-space reflections**, matching the Android water implementation.

## Fixes and validation

- Fixed unlit angled brushes and water on macOS caused by mishandling uniform location zero.
- Fixed console `help`, `showcollision` and `bind` errors, including key-name normalisation and settings-writing issues.
- Fixed Debug → Position, F1 keyboard handling during Play, and side-panel changes when Play is refused for lack of a Player Start.
- Fixed stopping Play with a brush that is both a mover and a door, duplicate plugin context submenus, and Deathmatch actors appearing below the floor.
- SysMon queries GPU memory only when the driver advertises support.
- Expanded visual parity, brush semantics, change-tracking, package round-trip, Android GLES and native editor UI checks, plus performance and profiling tools.

## Compatibility and upgrade notes

- **Map format 5:** older 3.0 maps convert on load. Angled-brush planes are stored in the brush's local frame, with one material record per face. **Do not reopen newly saved version-5 maps in 3.0**, which does not understand their angled-brush placement.
- Exported `.fiopak` packages retain the **version-4 map layout**. This preserves geometry layout compatibility; new gameplay features still require an engine that supports them.
- **Plugin API 1.9.0:** brush `pos` remains the authored placement during Play. Plugins needing the current moving placement should use `engine.brush_placement.placement(brush)`. Renderer implementations must consume published terrain frames and vertex arrays for overlays. Review the API reference when updating affected plugins.
- **CPython 3.13 or newer is supported**, with the GIL enabled. Release builds use 3.14; free-threaded Python remains unsupported.

----

## 3.0.0.3010 (Milestone 12)

* Toolbar defaults to the right and scales to available space

* Toggle editor freelook with `Z`

* BigWorld now works in both `editor` and `play` modes

* NEW: Fio UI font family with normalised metrics intended to match across Windows and macOS.

* NEW: `LightStream` handles lights spatially instead of reconsidering every light every frame.

* Faster loading of large maps

* Scene Hierarchy collapses into an edge strip

* Asset Browser thumbnails have 3 size settings

* Native build correctness fixes for Android Player

* GitHub Actions workflow tests editor presentation on native Windows and macOS runners at different display scales

---

## 3.0.0.1810 (Milestone 11)

* Fio Player for Android ([see here](https://github.com/ViciousSquid/Fio/tree/3.0.0.1810/player))

Export standalone worlds as `.fiopak` files from desktop and play them on mobile (Tools > Export game package)

* Further optimisation passes over `engine` and `editor` - aggressively removed unnecessary Python work

* Fixed MacOS mouse sensitivity issues

* Terrain grass height can be adjusted

* NEW: Filters, Cordons and Visgroups

* NEW: Display modes; Solid Lit, true-edge Wireframe, Points and Overlay

* Fio can read directly from [`.fiopak`](https://github.com/ViciousSquid/Fio/wiki/.fiopak-archive) archives in the `assets` folder

* Full releases for Windows X64 and ARM64, MacOS, Linux and Android (player only)

## 3.0.0.1010

Fio 3.0 is a substantial engine and editor revision, not just a feature update. It preserves Fio's live-world workflow and dense numerical execution model while restructuring runtime ownership, establishing a renderer plugin boundary, adding gameplay and authoring systems, tightening input validation, and expanding automated coverage.
### Major changes
**Engine architecture and runtime**
- Split the monolithic logic loop into owned runtimes. Responsibilities such as player control, combat, collision, movers, portals, parenting, rendering, session lifecycle and world logic now live in separate runtime modules. LogicThread coordinates them instead of owning all those systems directly.
- Extend the dense data-oriented core. Add Effect and Projectile stores and supporting structure-of-arrays utilities. Existing dense tables and published render state remain central to the execution path.
- Unify world gravity. Player, monsters, dropped props and physics bodies read the live physics world's gravity rather than maintaining conflicting per-system values.
- Add runtime cutscenes. JSON-authored sequences run through a LogicCamera and support camera keyframes, temporary actors, timed I/O events and editor preview.
- Add map and save validation. Malformed input is rejected with field-specific feedback before it can leave the runtime in an invalid state.
Renderer architecture
- Replace the old renderer-core module layout with engine.renderer. The package separates common renderer facilities from the forward renderer and exposes a named renderer protocol/registry as the plugin boundary.
- Support live renderer switching in the editor and Play mode. r_renderer lists registered renderers and selects one by name; a renderer that fails to start leaves the current renderer running.
- Include a deferred-renderer example under docs/examples/deferred_renderer/ and document renderer development.
- Expand display modes. Points mode draws a distance-coloured point-cloud view; Overlay combines textured surfaces with brush-triangle edges; Wireframe draws true brush edges. The r_wireframe command is tied to the Display control.
- Add renderer-independent diagnostics. Debug Tables identifies the active renderer, can display renderer-published details and shadow-map draw counts, and exposes selected-object table rows.
- Improve rendering correctness and resource lifetime. Fix terrain shader compilation and repeated compilation attempts, terrain paint/height texture binding, portal fade opacity, Solid Lit/Wireframe behaviour, and GPU-resource cleanup when renderers are replaced.
Gameplay, physics and items
- Move player movement toward Quake II rules: walk at 200 units/s, sprint at 300, crouch at 100, Quake II-style acceleration and friction, air control, slope limits, crouch clearance and step handling. Gravity is unified across the simulation.
- Add sprint (hold Shift) and a revised jump impulse. Jump height is intentionally lower than in 2.5.10.
- Introduce data-driven item definitions. gun1, gun2, custom1 and custom2 are item definitions. The new Custom Items editor can define hitscan, projectile or melee weapons with configurable damage, range, cooldown, pellets, ammunition, sound, noise and sprites; it can also define health, ammo, armour, key and weapon pickups.
- Add weapon slots 1–4, HUD weapon feedback and weapon/ammunition carry-over through LevelChanger transitions.
- Add armour pickups and damage absorption before health is reduced.
- Add HUD styles and controls for opacity and damage fade, including hudstyle, hudopacity, hudfade and the hudtext alias.
- Improve spawn and level-transition authoring. PlayerStarts can be explicitly Primary; LevelChangers can name a destination PlayerStart in the target map. Missing destinations and missing target-map starts produce authoring/runtime feedback instead of silently spawning somewhere else.
- Make generated-level transitions reusable. A LevelChanger can generate another level with the same generator settings and a fresh seed.
- Add a pause menu opened with Esc in Play, with Resume, Save/Load Game, audio and display options, plugin-provided entries and Exit. Save games use version 3; version 2 saves remain loadable.
Editor and authoring workflow
- Add Visgroups & Cordon in a dedicated window: create and manage named groups, show/hide members, and limit the visible/editable area to a box. These authoring filters do not change Play simulation.
- Add editor view filters for brushes, movers, triggers, terrain, water, glass, fog, lights, path nodes, monsters, props, effects, portals, logic entities, speakers, PlayerStarts and other entity types. Filtering is applied consistently to 3D/2D views, picking and I/O lines.
- Add a Custom Items editor and improve property editing, item synchronisation and selection overlays.
- Expand the Asset Browser with an Audio tab for assets/sounds and assets/music, speaker assignment, animated GIF texture support and texture type/dimension information on hover.
- Add a large-level load indicator that remains animated while the editor is occupied parsing/building a level and is terminated with the editor.
- Improve terrain tools with persistent axis-aligned-box CSG subtraction, texture stamping and related authoring fixes.
- Improve 2D interaction. Shift-click selects a brush; a plain click with the Brush tool starts drawing, matching the empty-space workflow. The Q shortcut now cycles through the complete tool sequence.
- Improve unsaved-change protection. Replacing a level through Recent Files, console commands or procedural generation prompts before discarding edits. A level change requested during Play saves the edited world where required by the restore-world setting.
Audio, textures, models and packaging
- Support animated GIF textures on brushes/faces in Play, with pause-aware animation and optional renderer animation hooks. Editor previews and asset-browser thumbnails remain safe to display.
- Add music playback from assets/music, independently controlled from sound volume. Speakers are restricted to the supported sound/music asset folders.
- Correct OBJ orientation and parsing. Detect Z-up models and orient them upright by default, with # fio:up=y / # fio:up=z overrides. Correct material-group index ranges and tolerate non-numeric OBJ/MTL coordinates as zero.
- Fix GLB loading with NumPy 2, including indexed models, and decode accessors, interleaved vertices and triangle lists in bulk. The engineering audit reports a 200,000-vertex model parsing in about 13 ms versus about 490 ms before the bulk-decoding change.
- Improve game-package export. Include cutscenes and assets required by actors they spawn; resolve package map transitions against the package's own map set. Package builds no longer accidentally depend on the developer's local maps/cutscenes.
- Add a native Windows ARM64 build workflow and update the standalone/Android player's GLES shader handling and packaging support.
Reliability, security and performance
- Validate maps and save games when loading, and reject malformed files before they corrupt the live session.
- Bound .fiopak extraction by the player's asset-size budget; reject manifests/maps over 64 MiB before inflation.
- Restrict GLB external buffers to relative paths to regular files, cap model size, and discard primitives with invalid indices/offsets. Bound OBJ/MTL reads to regular files up to 256 MiB.
- Write settings.ini atomically. Prevent map logic from invoking VSync settings writes and prevent the map fps toggle from mutating the settings file.
- Fix Play lifecycle handling so a failed logic tick uses the normal Stop/restore path.
- Fix GL resource cleanup across renderer swaps, map-replacement edge cases, notifications, console history, cutscene export, terrain bounds, portal fades and several editor/Qt object-lifetime issues.
- Improve performance in measured hot paths, including shadow-sampler caching, empty mover groups, terrain chunk-uniform calculation and bulk GLB decoding.
- Expand end-to-end testing across real editor/runtime paths: input-to-render state, edit/undo/save/reload, Play/Stop cycles, renderer hot-swapping and GL resource lifetime.
- Update CI so the Qt/offscreen tier runs on pushes and the GL job requires the reference shader compiler instead of silently skipping that check. CI workflows default to a read-only GitHub token; only the release job needs repository write access.
AUDIT_3.0.md records a same-interpreter, same-dependency comparison against 2.5.10. In the audit snapshot, the non-GL suite reached 4,327 passed, 0 failed, and the Mesa llvmpipe GL tier reached 161 passed. The audit notes that no physical GPU was available, so those GL results verify real contexts, shader compilation and draws under software rendering, not all hardware-driver behaviour. These are audit-snapshot figures, not a claim that this document has independently re-run CI for the current branch head.
Breaking changes and upgrade notes
- Python: CPython 3.14 or newer with the GIL enabled is required. Free-threaded Python is refused at startup; Python 3.10–3.12 is no longer the supported baseline.
- Jumping: jump impulse changes from 355 to 270 units/s. Ledges previously reachable in the roughly 64–79 unit range may no longer be reachable.
- Cosmetic weapons: cig is renamed custom1; custom2 is added. Update map pickups and asset references using the old name/path.
- PathNodes: patrol_speed is no longer migrated to speed; author the speed key.
- Settings: [Renderer] arm_mode is no longer read; use lowpower_mode.
- Legacy pickups: pre-2.5.10 pickup entities load as preserved inert unknown entities. Re-author them as collectible Props.
- Renderer plugins: the renderer API is now 1.6.0. Renderer implementations using the old 1.3–1.5 factory/forward-renderer interface are not compatible; there is no compatibility shim. Ordinary plugins that do not implement a renderer and do not depend on removed internals are less affected.
- LogicThread internals: code that accessed moved LogicThread attributes directly must use the runtime that now owns that responsibility.
- Console toggles: r_fog, r_water, r_glass, r_lighting, r_deferred and their unprefixed aliases are removed because they toggled attributes no renderer consumed.
- Items and saves: weapon pickups now use collect_type: "item" and collect_item; legacy map fields are migrated on load. The old gun2_obtained runtime field and weapon constant tables are removed in favour of combat_runtime.weapons and item definitions. Version 2 saves still load; new saves use version 3.
- OBJ orientation: Z-up models may now load upright automatically. Remove any map-authored X rotation that was only compensating for a Z-up export; use the model's fio:up comment to override detection.
- 2D Brush tool: a plain click on a brush begins drawing rather than selecting it; use Shift-click to select.
- Esc in Play: Esc opens the pause menu rather than leaving Play, except when the player is dead.

---

## 2.5.10.110 (Milestone 10)

* **Dense execution:** Major performance and architecture pass across the pipeline, making table updates change-driven rather than rescanning scene objects every frame. Journalled rows are refreshed in place, table references and visibility masks are retained between reconciliations, and unnecessary per-frame allocations and object walks were removed.
* **Render publication:** Hardened `ThreadedGameState` frame publication and borrowing so published render state remains consistent across the renderer, UI, Debug Tables, and simulation threads. Buffer ownership and lifetime rules were tightened against concurrent access and alternating-buffer hazards.
* **Large-map performance:** Reduced frame-preparation overhead substantially on large stress maps. A 23,928-brush / 3,595-entity profile reduced solo prepare time from **4.3 ms to 1.7 ms** and CPU-only editor paint from **25 ms to 8 ms**, while a 4,393-brush stress case reduced prepare from **26 ms to 0.7 ms** in the editor. Journal overflow, visibility parking, peer-buffer adoption, and redundant reconciliation work were also eliminated or reduced.
* **Loads, undo & invalidation:** Optimised row resolution, checkpoints, undo, restore, and global invalidation. Tables can adopt already-valid data from their peer buffer instead of rebuilding everything, reducing second-buffer post-load work from **1.8 s to 22 ms**. Editor checkpoints avoid unnecessary deep copies and UUID generation, while large-world stop/restore paths avoid repeated table reconstruction.
* **Movers & doors:** Added a dense `MoverTable` so mover and door state advances as vectorised columns rather than through a per-row Python loop. Rendering consumes published mover positions directly, while I/O sequencing, save/load behaviour, riders, paths, twin movers, easing, and state restoration remain regression-tested.
* **Renderer performance:** Enabled back-face culling for the main view's opaque filled passes, eliminating large amounts of away-facing geometry submission while leaving transparent, wireframe, vertex, and portal-specific behaviour intact. Mesa llvmpipe measurements showed lower depth-passing fragment counts and significant reductions in several opaque-view timings. A grid-assisted frustum-culling experiment was also profiled and removed after failing to provide a worthwhile gain.
* **Frustum & render-state efficiency:** Consolidated brush bounds into contiguous numerical storage, removed unused position buffers, reduced attribute-wrapper overhead in instanced rendering, cached visibility masks, and moved light uploads to a single per-frame buffer update. Debug Tables exposes preparation, paint, per-pass, publication, and table-read timings for direct inspection of the runtime pipeline.
* **Renderer cache correctness:** Hardened alternating-buffer caches for sprites, models, movers, convex geometry, and other render resources. Convex mesh reuse now tracks actual geometry signatures and invalidates correctly when structural or texture-transform edits change the generated mesh.
* **Threading & simulation stability:** Serialised logic ticks with play-mode transitions and save/load snapshots, hardened AI thread startup and shutdown, ensured AI failures do not silently terminate monster updates, and fixed cross-thread publication and session-lifetime hazards. Long-running pipeline tests cover concurrent entity churn and published-frame consistency.
* **Lifecycle & session cleanup:** Audited runtime ownership across Play/Stop, restore-on-stop, map loading, entity deletion, BigWorld parking, MonsterAI, LogicThread, I/O queues, collision state, renderer caches, and plugins. Session-owned objects and queued connections are now released correctly so terminated maps cannot remain reachable through runtime caches.
* **Persistence & save/load:** Hardened full saves, delta saves, quicksave/quickload, map restoration, mover/door transforms, monster state, and in-session restores. Delta loads now correctly reset entities and properties absent from the saved delta instead of accidentally retaining live-session state. Full and delta save/load oracles were exercised across all shipped maps and large monster populations.
* **Persistence & package safety:** Hardened map loading, saving, `.fiopak` export/import, and level transitions. Malformed maps are validated before replacing the current scene, saves are atomic, package exports are assembled safely before replacement, project-boundary checks prevent path traversal, and map-originated console commands can no longer persist key bindings into the user's settings.
* **`.fiopak` architecture:** Completed removal of obsolete bundled-plugin execution paths and unused resource/audio managers, tightened package rejection and import behaviour, and fixed plugin lifecycle and ownership edge cases. Package handling now has clearer separation between portable world data and installed plugin code.
* **BigWorld:** Hardened visibility parking and restoration for large worlds, including warm refresh paths that avoid rebuilding cold table columns for parked rows. Runtime row sets, monster caches, and visibility state are reconciled correctly when entities are spawned, deleted, hidden, shown, or moved between world states.
* **I/O & entity lifecycle:** Fixed console connection handling, I/O reverse-index invalidation, portal-link cache refresh, entity deletion/spawn cache consistency, monster revival, and stale monster state. Undo checkpoints now occur before mutations so console operations correctly participate in undo/redo.
* **Gameplay & Props:** Completed the Pickup-to-Prop migration fixes, removed the obsolete `custom` collection type, repaired the showcase `gun2` pickup, and preserved the player's active weapon, secondary weapon state, and ammunition across level changes. Property-editor lifetime handling was hardened against deleted Qt layouts and stale transient widgets.
* **HUD & presentation:** Refined the health/ammo HUD position and behaviour, including independent health opacity timing, faster fade-in, darker low-health tinting, corrected colour/opacity ramps, and bottom-edge alignment for the main and split-screen views. Transient message positioning and startup/version presentation were also cleaned up.
* **Fog & water:** Fixed fog volumes so their bottom faces correctly fog the floor when viewed from inside the volume, with visual regression coverage. Completed removal of obsolete planar water-reflection machinery while retaining compatibility with maps containing the old saved property.
* **Audio:** Prevented repeated audio-device probing from stalling the UI whenever a sound was played without a working audio device. Failed initialisation is now backed off and retried periodically instead of blocking on every sound request.
* **Editor & correctness hardening:** Removed unreachable renderer/editor APIs, invalid attribute probes, dead culling toggles, duplicate renderer methods, overly broad exception handlers, and other stale paths uncovered by the audit. Fixed save-version validation, entity property type preservation, transactional level changes, duplicate entity IDs in shipped maps, stale collision/spatial state, and several latent play-mode lifecycle bugs.
* **Debug Tables & verification:** Strengthened Debug Tables into an independent dense-state correctness oracle. Fresh tables rebuilt from authoritative world state can now be compared against live tables column-by-column, catching stale or missing journal updates that ordinary behavioural tests can miss.
* **Fuzzing & stress testing:** Added real console-command fuzzing across editor and Play modes, exercising thousands of command combinations while pumping the actual Qt event loop. Large-world, monster, persistence, lifecycle, renderer, and concurrent mutation stress tests exercise the threaded runtime rather than only isolated units.
* **Testing & regression coverage:** Expanded regression, visual-equivalence, performance, persistence, threading, mover/I/O equivalence, audio, HUD, fog, Prop, lifecycle, cache, and renderer tests. The hardening pass found and fixed numerous latent bugs that were not exposed by the previous unit-test suite.
* **Release validation:** The release build was tested on the target **Snapdragon SQ3** hardware across all shipped maps, validating the complete packaged runtime on the low-power ARM target. Fio 2.5.10.2909 continues to deliver roughly **35–40 FPS average** on the SQ3 in representative gameplay workloads.
* **Release polish:** Finalised the **2.5.10.2909** version presentation, including non-clickable startup version/help text, corrected console handling of version numbers, fixed version-banner formatting and escaping, and added regression coverage for the release banner.

2.5.10.3009 is a major performance, hardening, correctness, and architectural consolidation release, bringing the 2.5 data-oriented runtime, renderer, simulation, persistence, and editor pipeline together into a thoroughly exercised release-quality system.


---

## 2.5.7.2709

* **Dense execution & rendering:** Major expansion of the dense [`EntityTable`](https://github.com/ViciousSquid/Fio/wiki/EntityTable) / [`RenderTable`](https://github.com/ViciousSquid/Fio/wiki/RenderTable) architecture, moving more renderer state and entity data into contiguous numerical tables and reducing reliance on per-object rendering paths.
* **Render stability:** Improved frame snapshots, stable dense references, live table appends, render-state handling, geometry handles, instance payloads, and concurrent modification behaviour.
* **[Renderer](https://github.com/ViciousSquid/Fio/wiki/Renderer-Technical-overview):** Substantial renderer and shader refactoring, with improvements to batching, instancing, lighting, water reflections, terrain, fog, and render-state management.
* **Effects:** Added the new `Effect` primitive with animated GIF effects, fire/orb variants, custom effects, visibility and looping controls, numeric I/O variants, sprites, and associated sounds.
* **Terrain:** Expanded terrain editing and rendering capabilities, including improved editor interaction and water-reflection support.
* **Benchmarking:** Major overhaul of the optional Benchmark plugin with dedicated stress tests, live SysMon measurements, monster and brush workloads, controlled benchmark sessions, and improved result reporting.
* **Benchmark reports:** Added one-click HTML benchmark report export and improved completion/status presentation and metric definitions.
* **Debugging & observability:** Added the [**Debug Tables** tool](https://github.com/ViciousSquid/Fio/wiki/Debug-Tables) for directly inspecting `EntityTable` and `RenderTable` contents, dense rows, keys, and render data from the editor.
* **Console messages:** Added timed `message` and `message2` commands, queued view messages, separate message lines, expiry ordering, and improved 3D-view positioning.
* **Editor:** Continued improvements to the property editor, terrain editor, 2D view, toolbar, settings, and editor UI.
* **[I/O system](https://github.com/ViciousSquid/Fio/wiki/Triggers-&-The-I-O-Logic-System):** Expanded I/O handling and reverse-index support, including additional entity inputs and outputs for effects and gameplay systems.
* **Logic & gameplay:** Improved movers, speakers, trigger filtering, pickups, monster behaviour, and related logic tests.
* **Testing:** Added substantial regression coverage for dense tables, renderer snapshots, effects, pickups, terrain, water reflections, messages, I/O, and performance-sensitive paths.
* **CI & builds:** Hardened the test and Nuitka build workflows, improved release automation, and fixed release/build validation issues.
* **Documentation:** Updated engine/editor architecture documentation and documented dense execution observability and related debugging facilities.

**2.5.7.2709** is a substantial continuation of the 2.5 architecture, with particular emphasis on **dense data execution, renderer observability, effects, benchmarking, and making the engine's numerical state directly inspectable.**


---

### v2.5.6.2509

### Renderer & Numerical Core
- Continued migration from authored `Thing`/`Brush` objects to dense NumPy render tables.
- Expanded [`RenderTable`](https://github.com/ViciousSquid/Fio/wiki/RenderTable) / [`EntityTable`](https://github.com/ViciousSquid/Fio/wiki/EntityTable) usage across rendering and batching.
- Added packed render keys and contiguous render-run sorting.
- Moved convex geometry to dense `geometry_id` records, removing the `RenderTable → Brush` geometry lookup.
- Expanded GPU instancing and dense light/shadow data paths.
- Removed legacy object-based rendering paths for sprites, brushes, lights, water, glass, fog, and glow.
- Tightened the renderer toward an **arrays → batching → OpenGL** pipeline.

### World & Runtime
- Continued separation of authored/editor state from runtime numerical state.
- Expanded Prop/physics/runtime synchronization and spatial processing.
- Continued portal, BigWorld, visibility, and world-streaming work.
- Improved procedural world-generation and runtime infrastructure.

### Editor & Tools
- Continued EditorState, hierarchy/property editing, procedural authoring, and I/O tooling improvements.
- Expanded plugin infrastructure and moved benchmarking into the optional benchmark plugin.
- Continued `.fiopak` packaging, import/export, and persistence work.

### Testing & Cleanup
- Added regression coverage for render tables, render keys, geometry IDs, instanced payloads, lights, persistence, physics, and editor/runtime behaviour.
- Removed obsolete compatibility, bridge, and duplicate runtime paths where the new architecture superseded them.
- Updated renderer, engine, plugin, and API documentation alongside the architectural changes.

---

### v2.5.5.2209 | Milestone 10

**ENGINE / ARCHITECTURE**
- **NEW:** Dense numerical runtime architecture for world state, simulation data, and render-facing state, using persistent NumPy arrays and bulk operations where workloads are naturally data-parallel.
- **IMPROVED:** Engine hot paths increasingly operate on contiguous dense batches rather than repeatedly traversing Python objects and dictionaries.
- **IMPROVED:** Persistent dense projections reduce repeated extraction, classification, lookup, and reconstruction of derived runtime state during ticks and rendering.
- **IMPROVED:** Runtime systems distinguish between dense workloads suited to vectorised processing and genuinely sparse or small workloads where scalar processing remains more efficient.
- **IMPROVED:** Dense runtime data now forms explicit boundaries between world state, simulation, culling, batching, and rendering, allowing each stage to operate on numerical data without repeatedly crossing back into object-level representations.
- **PERFORMANCE:** Continued optimisation for low-power CPUs, including ARM-based systems, with substantial reductions in Python-level per-item work across simulation and rendering paths.

**WORLD SIMULATION**
- **NEW:** Expanded vectorised distance and visibility processing for large numbers of entities.
- **IMPROVED:** Entity distance culling uses batched NumPy X/Z calculations rather than entity-by-entity Python distance checks.
- **IMPROVED:** Simulation, visibility and spatial systems increasingly operate from cached numerical representations of the world.
- **IMPROVED:** Physics, movers, doors and other periodic simulation work can run at lower update frequencies where 60 Hz provides no meaningful benefit.
- **IMPROVED:** Runtime work is increasingly separated into appropriate update rates rather than forcing every system to execute at the same frequency.

**LOGIC / I/O**
- **IMPROVED:** Entity I/O now carries the original activator through event chains, allowing downstream entities to identify what initiated an event.
- **NEW:** Per-entity `IO enabled` control allows individual entities to participate in or opt out of the I/O system.
- **IMPROVED:** Logic primitives continue to compose through the existing event-driven I/O model without introducing a separate scripting runtime.
- **IMPROVED:** LogicState and I/O remain part of the live world simulation rather than a separate scripting layer.

**ENTITIES**
- **NEW:** First-class `Prop` engine primitive — a generic physical world object that can be picked up and carried.
- **IMPROVED:** Prop configuration supports models or sprites, optional mass/collision behaviour and explicit I/O participation.
- **IMPROVED:** Trigger filtering and runtime containment handling provide more precise control over which entities interact with trigger volumes.

**BIGWORLD / STREAMING**
- **IMPROVED:** BigWorld streaming integrates with the numerical runtime and simulation-distance architecture.
- **IMPROVED:** World entities retain stable UUID identity across streaming, persistence and simulation.
- **IMPROVED:** Dormant entities remain represented by persistent world state while expensive runtime work is avoided outside the active simulation range.
- **PERFORMANCE:** Distance-based streaming and visibility decisions increasingly use batched numerical operations.

**RENDERING / CULLING**
- **PERFORMANCE:** Batched distance culling reduces Python overhead when processing large entity populations.
- **IMPROVED:** Far-plane and distance culling prevent unnecessary render preparation for distant world objects.
- **IMPROVED:** Renderer and simulation visibility systems share configured world-distance limits.
- **IMPROVED:** Fog and far-plane behaviour reduce unnecessary work beyond the playable/renderable world range.

**EDITOR**
- **NEW:** `Show AABB` property on trigger entities displays the actual runtime containment box.
- **IMPROVED:** Validate Connections reports I/O contract and connection problems more clearly.
- **IMPROVED:** Asset Browser layout is now width-aware.
- **IMPROVED:** Thing sprites have been refined in both 2D and 3D editor views.
- **IMPROVED:** Property Editor uses explicit property groupings for clearer entity configuration.
- **IMPROVED:** Empty or irrelevant property sections are suppressed to reduce inspector noise.
- **IMPROVED:** PlayerStart angle configuration is exposed directly with the primary entity properties.

**LOGIC GRAPH**
- **IMPROVED:** Logic Graph remains a graphical representation and editor for the underlying I/O connection model.
- **IMPROVED:** Graph editing does not introduce a second runtime or independent programming system.
- **IMPROVED:** Existing connections, parameters and runtime semantics remain authoritative in the underlying world model.

**QUALITY / TESTING**
- **NEW:** Expanded regression coverage for vectorised distance processing and numerical runtime paths.
- **NEW:** Regression coverage for Prop lifecycle, persistence and I/O behaviour.
- **NEW:** Regression coverage for trigger AABBs and containment behaviour.
- **NEW:** Regression coverage for I/O activator propagation and per-entity I/O enablement.
- **IMPROVED:** Performance benchmarks exercise production runtime paths rather than separate benchmark-only implementations.
- **IMPROVED:** Continued cross-system regression testing of editor, runtime, persistence, BigWorld, rendering, spatial and I/O behaviour.

**DIRECTION**
- **ARCHITECTURE:** Fio is evolving from a traditional level-editor architecture toward a unified real-time world editor and simulation engine.
- **ARCHITECTURE:** The editor and runtime operate on the same live world model with no compile or bake stage.
- **ARCHITECTURE:** World state, entity behaviour and I/O remain directly executable in the editor.
- **PERFORMANCE:** The engine is increasingly designed around transforming world data in bulk rather than repeatedly performing identical work in Python for individual entities.
- **DESIGN:** Fio remains focused on first-person and top-down interactive worlds, including large persistent environments.

---

### v2.4.2.1709

- NEW: I/O now carries the original activator
- NEW: `IO enabled` per-entity - toggles participation in I/O
- NEW: first-class engine primitive: `Prop` - a generic object that can be picked up and carried
- Entity distance culling now does X/Z distance via NumPy batch instead of entity-by-entity in Python
- NEW: `Show AABB` property on triggers displays the actual runtime containment box.
- Improved "Validate connections" tool
- asset browser is now width aware
- improved thing sprites in 2d and 3d views
- property editor explicit groupings


---

### v**2.4.1.1609** | Milestone 9

**LOGIC / I/O**
- **NEW:** `LogicState` — typed persistent world state supporting `string`, `int`, `float`, `bool`, `null` and `uuid` values.
- **NEW:** Parameterised state operations including `SetValue`, `GetValue`, `Compare`, `Exists`, `Missing`, `Increment`, `Decrement`, `Add`, `Subtract`, `Multiply`, `Divide`, `Min`, `Max`, `Clamp`, `Toggle` and value copying.
- **NEW:** State-derived events including value-set, value-changed, value-read, comparison and key-missing/cleared outputs.
- **NEW:** UUID-keyed object-local state.
- **IMPROVED:** I/O parameters can carry values between connected entities, allowing LogicState to act as a reusable state primitive rather than a collection of fixed-purpose counters.
- **IMPROVED:** I/O source/activator propagation through multi-hop event chains.
- **IMPROVED:** Delayed events and timer state are persistent, UUID-addressed and restored correctly.
- **IMPROVED:** Generic I/O writes to `hidden`/`disabled` preserve authored state while entities are BigWorld-dormant.
- **FIXED:** LogicRelay `fire_once` behaviour and reset/re-arm handling.
- **FIXED:** LogicGate input counting, UUID identity and repeated Trigger behaviour.
- **FIXED:** LogicTimer state previously keyed by Python object identity rather than persistent entity UUID.
- **IMPROVED:** Door and mover `Stop` / `Reverse` and motion interruption behaviour.
- **NEW:** Additional Monster inputs including `Sleep`, `SetHealth` and `Respawn`.
- **NEW:** I/O conformance auditing verifies that declared inputs have real implementations and that emitted outputs are actually declared.
- **NEW:** Scene connection validation reports missing targets, unknown inputs and unknown outputs.
- **FIXED:** Multiple previously silent I/O contract failures, including an undeclared `LogicCommand.Trigger` input.

**LOGIC GRAPH**
- **IMPROVED:** Logic Graph now acts as a view/editor over the existing I/O connection model rather than a second programming system.
- **IMPROVED:** Graph Apply no longer destroys connections it cannot represent.
- **IMPROVED:** Connections on unnamed entities and connections to missing targets survive graph round-trips.
- **IMPROVED:** Logic Graph node positions are now persisted correctly.
- **NEW:** Wire labels display connection parameters, delays and `fire_once` state.
- **NEW:** Wire tooltips expose complete connection information.
- **NEW:** Name-addressed legacy connections are visually distinguished from UUID-addressed connections.
- **IMPROVED:** Only connected pins are shown by default, dramatically reducing oversized nodes such as `LogicState`; all pins remain available when expanded or during connection.
- **NEW:** Find, frame-selection, fit and automatic left-to-right graph arrangement tools.
- **IMPROVED:** Graph Apply participates correctly in undo/redo and invalidates the I/O reverse index.
- **FIXED:** Graph wire labels were clipped and therefore invisible.
- **FIXED:** Graph node headers and variable-pin indicators could overlap.
- **FIXED:** Automatic graph layout now accounts for actual node heights rather than assuming a fixed node size.

**PERSISTENCE**
- **NEW:** Comprehensive Logic persistence regression coverage covering typed state, UUID targets, legacy name targets, parameters, delays, `fire_once`, object-local state and graph positions.
- **NEW:** Save/load round-trip validation for complex logic scenes.
- **NEW:** Deterministic round-trip testing at approximately 120 entities and 600 connections.
- **FIXED:** Logic Graph Apply could silently lose connections during a save/edit cycle.
- **FIXED:** Delays and `fire_once` values being at risk of changing type during persistence.
- **FIXED:** Restore-time visibility changes now invalidate the appropriate renderer/collision caches after the restored state has actually been applied.

**BIGWORLD / STREAMING**
- **FIXED:** Restored `hidden` and `disabled` state on dormant entities could previously be overwritten when the entity was unparked.
- **FIXED:** Entities that moved between BigWorld cells could remain registered with their original cell and be parked incorrectly.
- **NEW:** Shared BigWorld configuration schema used by runtime defaults, editor properties and configuration conversion.
- **IMPROVED:** Streaming visibility invalidation distinguishes cheap drawable-set changes from expensive authored collision-state changes.
- **IMPROVED:** BigWorld save/restore handling now preserves authored state independently of temporary streaming state.
- **IMPROVED:** BigWorld tier/cell behaviour and persistence regression coverage.
- **QUALITY:** Added regression guards for plugin lifecycle ownership and previously reported BigWorld architectural failure modes that were verified not to exist in the current tree.

**VIEW DISTANCE / FOG**
- **NEW:** Shared view-distance system controlling camera draw distance, broad-phase visibility, projection limits and runtime logic visibility.
- **NEW:** Distance fog controls including start/end distance, density, colour and ambient contribution.
- **IMPROVED:** Automatic fog placement derives from the configured view distance and ends before the far plane.
- **NEW:** Console/editor controls for view-distance configuration.
- **QUALITY:** Dedicated view-distance and distance-fog regression coverage.

**EDITOR / SCENE**
- **NEW:** Scene Hierarchy search with partial matching by entity name and type.
- **NEW:** Search results select matching objects in the 2D and 3D views.
- **NEW:** Scene Hierarchy **Focus on** command frames selected objects in both views while preserving the 3D camera orientation.
- **NEW:** Tools → Project Overview report.
- **IMPROVED:** Project Overview reports doors as movers, and includes dynamic lights and portals.
- **NEW:** Map creation and last-modified information in Project Overview.
- **IMPROVED:** Asset Browser inspector/add-to-scene layout.
- **IMPROVED:** Logic State property panel removes redundant headings and captions.

**CONSOLE / TOOLS**
- **IMPROVED:** Console command handling and integration with the event-driven I/O system.
- **IMPROVED:** Runtime/editor tooling around state, I/O and world inspection.

**RENDERING / ENGINE**
- **IMPROVED:** Renderer and culling caches are explicitly invalidated when streaming changes the drawable world.
- **IMPROVED:** Authored visibility changes rebuild collision data only when necessary.
- **IMPROVED:** View-distance integration across renderer, culling and terrain systems.
- **IMPROVED:** Distance/fog shader integration.
- **QUALITY:** Expanded renderer regression coverage for distance limits and fog behaviour.

**QUALITY / TESTING**
- **NEW:** Full I/O contract tests exercise declared inputs through the real dispatcher rather than merely comparing registry tables.
- **NEW:** Output declarations are checked against actual emission sites.
- **NEW:** Logic composition tests covering event-driven chains between primitives.
- **NEW:** LogicState and state-value test suites.
- **NEW:** Persistence round-trip tests for complex logic scenes.
- **NEW:** BigWorld cell-membership, configuration, save/restore and tier tests.
- **NEW:** View-distance and distance-fog test suites.
- **NEW:** Regression coverage for plugin lifecycle ownership and restore invalidation.
- **FIXED:** Test isolation leaks involving the process-wide I/O registry and related singletons.
- **QUALITY:** The I/O conformance probe was corrected to supply parameters by **entity type and input**, rather than assuming identically named inputs have identical semantics.
- **QUALITY:** 133 of 176 declared inputs visibly mutate a fresh entity under the conformance probe; the remaining inputs were verified as implemented but have no observable effect on an otherwise pristine test entity.

---

### v**2.4**.0.0 | Milestone 8

**ARCHITECTURE / ENGINE**
- **NEW:** Unified, UUID-aware spatial and world-state infrastructure underpinning editor, runtime, persistence and BigWorld systems.
- **NEW:** BigWorld simulation tiers and persistent cell residency infrastructure integrated into the core engine/plugin boundary.
- **NEW:** Stable UUID-based identity is carried through spatial, I/O, persistence and runtime systems.
- **NEW:** Expanded automated test architecture covering editor, geometry, I/O, logic, persistence, rendering, spatial systems, plugins, threading and undo/redo.
- **IMPROVED:** Editor and runtime state share the same live world model without introducing a compile/bake stage.
- **IMPROVED:** BigWorld remains an opt-in extension while its engine-facing infrastructure stays isolated from ordinary maps.

**EDITOR**
- **IMPROVED:** GtkRadiant-style component editing for faces, edges and vertices.
- **IMPROVED:** Selection, dragging, cloning, splitting and rotation workflows.
- **NEW:** Help → Keys window with dynamically generated keyboard shortcuts.
- **IMPROVED:** Editor tooltips and interaction feedback.
- **IMPROVED:** Default editor layout and workspace behaviour.
- **IMPROVED:** Editor state/history handling and object lifetime safety.
- **NEW:** Expanded regression coverage for component identity, selection modes, view interaction and undo/redo.

**INSPECTORS / UI**
- **IMPROVED:** Property Editor caching and rebuild performance.
- **IMPROVED:** Surface Inspector selection and editing workflow.
- **IMPROVED:** Debug Console lifecycle, sizing and scrolling.
- **IMPROVED:** Dark-theme consistency across editor tools.
- **IMPROVED:** Floating editor-window lifetime and Qt object ownership.
- **IMPROVED:** Settings and workspace management.

**GEOMETRY**
- **IMPROVED:** Convex brush geometry and derived-geometry caching.
- **IMPROVED:** Component editing reliability across clipping, splitting, cloning and undo/redo.
- **IMPROVED:** Geometry invariants and transform handling.
- **FIXED:** Stale component, property and I/O references after undo/redo and object replacement.
- **NEW:** Property-based and invariant-driven geometry regression coverage.

**I/O**
- **IMPROVED:** Target/source lookup with cached reverse indexing.
- **IMPROVED:** UUID-based target identity with name-based fallback for legacy maps.
- **FIXED:** I/O cache invalidation after rename, deletion, duplication and undo/redo.
- **NEW:** Connection validation and I/O regression coverage.

**SPATIAL / BIGWORLD**
- **NEW:** Spatial-grid infrastructure integrated with the engine.
- **NEW:** BigWorld cell streaming and simulation-distance tier model.
- **IMPROVED:** BigWorld runtime/cell management and engine integration.
- **IMPROVED:** Persistent-world handling and streaming-aware entity management.
- **NEW:** BigWorld engine-integration and tier regression tests.

**RENDERING / PHYSICS**
- **IMPROVED:** Renderer state management and culling architecture.
- **IMPROVED:** Brush geometry and spatial queries.
- **IMPROVED:** Renderer line/light limits and rendering-state correctness.
- **IMPROVED:** Physics and AABB handling.
- **NEW:** Expanded rendering, physics and spatial regression suites.

**MONSTER AI**
- **IMPROVED:** Monster AI architecture and integration with the unified runtime.
- **IMPROVED:** AI behaviour, patrol and threading coverage.
- **NEW:** Dedicated regression coverage for monster behaviour and AI-thread lifecycle.

**PERFORMANCE**
- **PERFORMANCE:** Reduced unnecessary geometry reconstruction and Qt/UI work.
- **PERFORMANCE:** Expanded hot-path regression and integrity tests.
- **PERFORMANCE:** Preserved NumPy-based architecture and low-power CPU focus.
- **PERFORMANCE:** Added benchmark coverage for renderer and engine hot paths.

**QUALITY**
- **NEW:** Comprehensive automated regression suite and CI test infrastructure.
- **NEW:** Tests covering editor state, component identity, geometry, I/O, logic dispatch, persistence, plugins, rendering, spatial systems, threading and undo/redo.
- **FIXED:** Multiple cross-system lifecycle, caching and state-consistency defects identified through regression testing.

---

### v**2.3**.0.0709

- **Updated Wiki** (40 pages including technical overviews of [logic thread](https://github.com/ViciousSquid/Fio/wiki/Logic-Thread) and [portal renderer](https://github.com/ViciousSquid/Fio/wiki/Portal-Rendering-%E2%80%90-Technical-Overview))

**ENGINE / PERFORMANCE**
- PERFORMANCE: Added cached brush AABBs, eliminating repeated bounding-box calculations across physics, collision and visibility systems.
- PERFORMANCE: Optimized spatial-grid queries with fast paths for single-cell lookups.
- PERFORMANCE: Inlined ray/AABB intersection in line-of-sight checks, substantially reducing temporary allocations and Python call overhead.
- PERFORMANCE: Replaced per-tick NumPy allocations in door and mover interpolation with scalar arithmetic.
- PERFORMANCE: Added lightweight XZ distance culling for the main camera render path.
- PERFORMANCE: Cached renderer matrix uniform pointers within textured batches.
- PERFORMANCE: Optimized terrain lighting by selecting the nearest lights supported by the terrain shader.
- PERFORMANCE: Reduced property-editor rebuild overhead through deferred Qt updates and lazy plugin-tab construction.

**EDITOR**
- NEW: Collapsible property-editor sections for improved inspector organisation.
- NEW: Advanced property tab for less frequently used/dynamic properties.
- NEW: Editable KeyValue defaults in the property editor.
- NEW: Property grouping support for plugin-defined properties.
- NEW: Generic floating-window infrastructure for editor and diagnostic tools.
- NEW: Plugin entity-wizard hooks for custom entity creation workflows.
- NEW: Singleton entity support for plugin-defined entity types.
- IMPROVED: Entity type lookup can now use an explicit `map_type`, decoupling map serialization from Python class names.
- IMPROVED: Asset browser failures are isolated to individual assets instead of aborting an entire scan.

**PLUGIN SYSTEM**
- NEW: Expanded plugin API with property groups, entity wizards and singleton entity types.
- IMPROVED: Plugin custom-property tabs are constructed lazily, reducing unnecessary editor initialization work.
- IMPROVED: Plugin registration infrastructure now supports additional built-in extension layers while remaining backwards-compatible with existing plugins.

**AUDIO**
- FIXED: Speaker `looping` property was not being honoured by game-view audio playback.
- FIXED: `StopSound` now correctly stops active speaker channels.
- IMPROVED: Per-entity audio channel tracking prevents duplicate looping channels when sounds are retriggered.

**ROBUSTNESS**
- FIXED: Logic-thread exceptions are now logged with full tracebacks instead of silently terminating the update loop.
- FIXED: Terrain shader setup no longer reports misleading failures when invoked before a valid OpenGL context exists.
- FIXED: Terrain lighting no longer attempts to address more light uniforms than are declared by the terrain shader.
- IMPROVED: GLB thumbnail generation reports failures without destabilising the asset browser.
- IMPROVED: Runtime-only renderer caches are excluded from map serialization and undo state.

**RENDERING**
- IMPROVED: Main-camera rendering can discard distant objects before expensive render preparation while leaving lights, portals and shadow/portal source collections unaffected.
- IMPROVED: Reduced repeated uniform-pointer lookup during textured brush rendering.

**QUALITY**
- NEW: Extensive regression and equivalence tests covering AABB caching, physics fast paths, ray intersection, mover interpolation, rendering culling, audio, floating windows and plugin infrastructure.
- FIXED: Multiple edge cases identified through cross-codebase regression testing.

---

### v2.2.0.2408a

* **PERFORMANCE:** Gated some unnecessary lookups in monster vision system
* Backported IO widget from [MiniWind](https://github.com/ViciousSquid/MiniWind)


---

### v2.2.0.2408

* Fixes and improvements:
   * FIXED: Property editor crash with integers >32 bits (backported from `miniwind` branch)
   * Textures can now be applied to angled brush faces via the FACE button


---


### v2.2.0.2108 | MILESTONE 7

* **Everything needed to make & distribute First person, Top-Down and Open-World games**
* **NEW:** [`LogicCommand`](https://github.com/ViciousSquid/Fio/wiki/LogicCommand) — Executes a console command when triggered.
* Added native Play-mode load/save functionality to console and API
* **FIXED:** ad-hoc signing to macOS release build _(Thanks Carson)_

---

### v2.2.0.1908

* UI fixes and performance enhancements
* **NEW:** [`BigWorld`](https://github.com/ViciousSquid/Fio/tree/2.2.0.1908_Latest/plugins/bigworld) Plugin for massive worlds; streams only the area around the player.

---

### v2.2.0.1508

* Improved random level generator
* Property editor now exposes UUIDs and the I/O system can reference them
* **NEW:** `Topdown` camera mode and assets (work in progress)
* **FIXED:** Keyboard nudging was re-serialising the entire scene every keypress
* **PERFORMANCE:** Persistent play-mode cull cache (`_build_cull_cache`). Built once at play-start:
   - _(N,3) NumPy arrays of brush AABB centers and half-sizes_
   - _an object array of per-brush render refs_
   - _the list of mover/door row indices (the only brushes that move)_
   - Per frame, the fast path now does **almost no Python!**

---

### v2.1.0.0 | MILESTONE 6

* **NEW:** **Plugin** API v1.3 provides primitives and extension points ([Documented here](https://github.com/ViciousSquid/Fio/wiki/Plugin-API)) 
* **NEW:** [`Tidy`](https://github.com/ViciousSquid/Fio/tree/2.2.0.1908_Latest/plugins/tidy) Plugin for building "put everything away" games
* **FIXED:** Improved package map discovery and ensured plugin metadata is not treated as playable maps.
* ****I/O System:****
  * **FIXED:** Added missing inputs/outputs in IO manager
  * **FIXED:** Console commands `fire` and `ent_fire` were broken
  * **FIXED:** `levelchanger.OnUse` was broken

---


### v2.0.1.0

* **NEW:** [Fio Player for Android](https://github.com/ViciousSquid/Fio/tree/2.2.0.1908_Latest/player) - (under development)
* No changes to `editor` or `engine`

---

### v2.0.0.0 | MILESTONE 5

* **NEW:** Convex polyhedra brushes
* **NEW:** Scissor (clip) tool - Shortcut `X`
* **NEW:** Per-face surface inspector
* **NEW:** `cig` pickup entity
* **FIXED:** Portal rendering pipeline bug
* **PERFORMANCE:** Hot code paths aggressively optimized across core rendering and spatial subsystems

---

### v1.3.2.0 | MILESTONE 4

* **NEW:** Dynamic lights cast real-time cubemap shadows
* **NEW:** Water volume physics
* **PERFORMANCE:** Improved terrain generation speed via NumPy batching
* **PERFORMANCE:** Portals now utilize frustum culling for significant FPS gains
* **AI:** NPCs now hear nearby sounds and actively investigate source locations
* **FIXED:** OpenGL crash when loading/generating large terrain
* **FIXED:** Linked portal yaw/pitch/roll orientation calculations

---

### v1.3.1.0

* **NEW:** [LogicKeyValueStore](https://github.com/ViciousSquid/Fio/wiki/LogicKeyValueStore) — persists up to 25 key/value pairs across map transitions

**Optimizations:**
* Vectorized brush frustum culling with NumPy (replaced per-brush Python loop)
* Cached collision-brush lists instead of rebuilding every tick
* Precomputed trigger, pickup, level-changer, and monster entity lists
* Cached mover/door brush lists and normalized direction vectors once at load time
* AI now iterates a precomputed monster list/ID-map instead of rescanning all entities
* Batched spatial-grid and monster-ray debug visualizers into a single draw call
* Memoized monster sprite texture-key strings to eliminate per-frame allocations

---

### v1.3.0.0

* **NEW:** [Autocaulk](https://github.com/ViciousSquid/Fio/wiki/Autocaulk) tool for automated face optimization
* **NEW:** Added GLB model support
* **NEW:** Added "Save layout", "Restore layout", and "Reset layout" workspace controls
* **NEW:** Taskbar and Dock icons for packaged Mac/Windows binaries
* **ENGINE:** PyGame integrated for audio spatialization and gamepad support
* **AI:** Monster AI offloaded to a dedicated background thread; increased monster hitboxes
* **UI/UX:**
  * Improved Asset and Model Browsing via `☰` menu
  * Faster Property Editor response times
  * Enhanced [Scene Hierarchy](https://github.com/ViciousSquid/Fio/wiki/Scene-Hierarchy) overview
  * Improved 2D view wireframes with clearer labelling
* **PERFORMANCE:** Optimized renderer batching to reduce draw calls
* **FIXED:** Selecting `<None>` shader type now properly reverts brush properties
* **FIXED:** Issue where the Play button could display an incorrect state
* **FIXED:** CSG subtraction failures on complex geometries

---

### v1.2.6.51 | MILESTONE 3

* **NEW:** [`Fiopak`](https://github.com/ViciousSquid/Fio/wiki/.fiopak-archive) archive import/export system fully operational
* **UI/UX:** Added dedicated Tools menu and enhanced Property Editor performance
* **ASSETS:** Updated Asset Browser with distinct `Maps` and `Packages` views
* **IMPROVEMENTS:** Upgraded OBJ loader and general code refactoring

---

### v1.2.6.31

* **NEW:** [Procedural Liminal map generator](https://github.com/ViciousSquid/Fio/wiki/Procedural-level-generator) in Tools Menu — automatically generates playable maps in one click

---

### v1.2.6.30

* **NEW:** [Split-screen](https://github.com/ViciousSquid/Fio/wiki/Split%E2%80%90Screen) support in Play Mode (`ss` console command or `F9`) — Player 2 maps to arrow keys or connected gamepad

---

### v1.2.6.2

* **FIXED:** Corruption issue when exporting certain `.fiopak` archives
* **ENGINE:** Initial work on split-screen viewport architecture

---

### v1.2.6.1

* **FIXED:** `LogicSpawner` failing to instantiate Monster entities
* **MAPS:** Added `Spawner_Test` map for I/O validation

---

### v1.2.6.0 | MILESTONE 2

* **NEW (BETA):** **World [Portal](https://github.com/ViciousSquid/Fio/wiki/Portal)** entity for seamless non-Euclidean level design
* **NEW:** `.fiopak` archive packaging format and "Play Game Package" launcher
* **NEW:** Fullscreen toggle (`F12` during Play mode)
* **TOOLS:** `tools/fio_to_map.py` exporter converts Fio JSON maps to Quake/Valve 220 format
* **EDITOR:** Arrow key nudging for selected entities (`Shift` for 5x multiplier)
* **EDITOR:** Real-time 2D view camera tracking during Play mode
* **FIXED:** Adreno GPU flickering issues on multi-monitor configurations
* **FIXED:** Mover distances decreasing by 'lip' value on repeated cycles
* **FIXED:** Monster hit registration accuracy

---

### v1.2.5.5 | MILESTONE 1

* **NEW:** [Camera](https://github.com/ViciousSquid/Fio/wiki/Camera) and [Spawner](https://github.com/ViciousSquid/Fio/wiki/Spawner) entities
* **NEW:** Teleporter brush mechanics fully functional
* **MOVERS:** Movers can now interpolate along sequential [PathNodes](https://github.com/ViciousSquid/Fio/wiki/PathNodes)
* **FIXED:** `Preview Movement` toggle for doors and movers

---

### v1.2.5.1 – v1.2.5.3

* **NEW:** Native macOS build and precompiled binary release
* **FIXED:** Qt GUI crashes on macOS *(special thanks to zc1036)*
* **FIXED:** `Monster.get_sprite_path` performing redundant filesystem queries every frame
* **FIXED:** Missing overlay draw calls in Face Mode
* **CLEANUP:** Removed redundant `obj_loader.py` module

---

### v1.2.5.0

* **NEW:** [`PathNode`](https://github.com/ViciousSquid/Fio/wiki/PathNodes) entity for monsters, movers, and teleporters
* **NEW:** [`SpatialGrid`](https://github.com/ViciousSquid/Fio/wiki/Spatial-Grid) partition visualization (`sg` console command)
* **NEW:** Real-time 2D viewport rendering during Play Mode
* **NEW:** `notarget` console command (makes player invisible to AI)
* **ENGINE:** Dedicated `engine/monster_ai.py` logic core

---

### v1.2.4.0

* **NEW:** Monster AI behaviors and console debugging suite
* **NEW:** Dynamic moving light sources (see `maps/dLight_Test.json`)
* **NEW:** Mouse sculpting mode for terrain generation
* **WEAPONS:** Added secondary weapon type (Shotgun)
* **I/O:** Named brushes can now be toggled via I/O events (visibility, collision, color). *Hidden brushes bypass render calls entirely.*
* **FIXED:** Broken I/O import references and glow brush rendering

---

### v1.2.0.0 (Stable)

* **NEW:** Visual [Logic Graph Editor](https://github.com/ViciousSquid/Fio/wiki/Logic-Entities) (`CTRL+L`) and Logic Wizard (`CTRL+SHIFT+W`) with 25 pre-built templates
* **NEW:** Initial Monster entity implementation
* **MAP FORMAT:** Upgraded to Map Format v3 with UUID-based entity identifiers (preserves I/O connections through renames)
* **TERRAIN:** Heightmap loading and mouse sculpting support
* **FIXED:** YZ viewport dragging direction flipped
* **FIXED:** Frame-pacing race condition causing visual flickering

---

### v1.1.0.0

* **NEW:** [`LevelChanger`](https://github.com/ViciousSquid/Fio/wiki/LevelChanger) entity for inter-map transitions
* **ENGINE:** Refactored level loading pipeline utilizing Qt signals for safe state changes
* **CONSOLE:** Expanded rendering engine console commands
* **FIXED:** Edge cases in [Logic Gate](https://github.com/ViciousSquid/Fio/wiki/Logic-Entities) evaluation

---

### v1.0.17.0

* **SHADERS:** Implemented explicit mixed-precision shader qualifiers (`highp` for vertex positions, `mediump` for lighting and color calculations)
* **CONSOLE:** Added interactive `help` command and expanded runtime triggers

---

### v1.0.16.0

* **NEW:** In-engine [Debug Console](https://github.com/ViciousSquid/Fio/wiki/Debug-console) (toggle with `~`)
* **ARCHITECTURE:** Refactored and summarized module structure across `/editor` and `/engine` directories

---

### v1.0.15.0

* **SHADERS:** Shader optimizations in preparation for deferred rendering pipeline
* **DISPLAY:** High-DPI display scaling support

---

### v1.0.14.0

* **PERFORMANCE:** CPU path optimizations specifically targeted for ARM processors
* **SHADERS:** Upgraded shaders to `#version 330 core`

---

### v1.0.13.0

* **NEW:** Source/Half-Life 2 style Entity I/O event system with real-time debugger
* **NEW:** Logic Entities (timers, gates, and switches)
* **NEW:** Per-face texture application
* **SYSTEM:** Auto-saving and recent file history

---

### v1.0.12.5

* **TERRAIN:** Expanded procedural terrain generation limits by 16x
* **VISUALS:** Enhanced untextured lo-fi geometry rendering modes

---

### v1.0.12.0 | *Verdant_Meadow*

* **NEW:** Terrain generator tool and UI
* **ENGINE:** Expanded core rendering pipeline

---

### v1.0.11.0 | *Delicious-Toast*

* **NEW:** Initial non-beta public release
* **UI:** Added Toast notification system to the editor UI

---

> "Fio was born from a simple frustration: waiting hours for BSP, VIS and RAD just to test a level. Every design decision follows one principle—edit, press Play, and iterate instantly."