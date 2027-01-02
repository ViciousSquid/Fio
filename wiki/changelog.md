# Fio 4.0.1.0
> _January 2027_

Fio 4.0 is Fio rewritten in Rust. It opens and saves the same maps as 3.6 and plays them the same way. It needs no Python, and draws through Vulkan, Metal or Direct3D 12 instead of OpenGL.

## NEW

- **You can smoke the cigarette.** Hold attack with it in hand: it comes up to your mouth, crackles and glows for as long as you hold, and the smoke comes out with a breath when you let go. The longer you hold, the bigger the cloud and the longer the breath, up to about six seconds. Smoke again and again and a cloud hangs in the air where you stood, and clears in about a minute. You can see through thin smoke, but not through thick smoke, and neither can monsters or bots. Everybody in a match sees the same cloud, and two clouds close together become one. It hurts nobody. No map has the cigarette in it. Example: type `give !player custom1` in the console and press 4
- **Fio asks what you want to do.** Start it and a small window offers **Start Editor**; **More options** adds **Start Multiplayer**, which plays full screen without the editor, and closes Fio when you quit. A map or package you open with Fio goes straight in
- **Double-click a `.fiopak` to play it**, on Windows, macOS and Linux. Right-click it for **Edit in Fio** (Windows), or **Open With** (Linux). On Windows and Linux, start Fio once first. Packages have their own icon. If another program already opens `.fiopak` files, Fio leaves that alone
- **New map: DM_Space.** Open it and press **Play** for a match against bots. Deathmatch on two decks of a space station where plants are grown: a farm hall under high windows, small laboratories behind glass, and the Earth outside. Tall rooms for flyers
- **A camera flight through each DM and CTF map**, in `cutscenes/`. Example: open DM_Space, give a LogicCamera the cutscene `cutscenes/DM_Space_showcase.json`, connect the Player Start's `OnPlayerSpawn` to the camera's `Start`, and press Play
- **Arenas are easy to find.** Multiplayer's **ARENA** list has only maps called `DM_...` or `CTF_...`, yours too, with **DM Space** and **DM Overgrown** among the first. Capture the Flag lists the CTF maps alone. The mouse wheel scrolls the list, and the two buttons beside it have their arrows
- **The mouse wheel for your own menus.** A GUI on the player's screen fires `OnGuiScroll` with how many notches the wheel was turned. Example: page through a shop
- **You no longer catch on corners.** Where two walls are cut to meet at a corner, or a railing ends at a wall, you and the bots could be held while sliding along. Now you go past
- **Bots are never stronger or faster than you.** In Multiplayer every bot does the same damage as you with the same weapon, and runs at your speed, on Easy, Normal and Hard alike. Hard bots did 40 % more damage and ran faster. Skill is now only how well they aim, react and think
- **Bots jump.** In Multiplayer they jump as high as you, and always on the run: in a fight, now and then on their way, and to get free when they are stuck. They look first: never under a low ceiling, nor off into a pit. For your own monsters: the new Monster setting **Jumps**. Example: 40. Off (0) by default
- **Autocaulk: "Analyse again" looks at the whole map again**, not only at the wall you moved since
- **Bots with the flag keep moving.** In Capture the Flag a bot that is home with your flag, while its own is gone, goes about near its base. It stood on the spot
- **Barrels no longer hang in the wall.** A barrel, or anything else heavy, pushed into a slanting wall built of low pieces was lifted up through it and stayed there. It comes out again where it went in
- **Whoever joins says who they are.** Before Fio connects you with a friend's game, it asks for your name and your character
- **Sections.** A part of a map that comes and goes as one. Draw a box brush round it, then **View > Visibility > Sections > New from Selection**. Example: a cellar that is only there while somebody is in it. [Sections](https://github.com/ViciousSquid/Fio/wiki/Sections)
- **Pickups ready to use.** Right-click empty space in a 2D view > **Pickup**: Pistol, Shotgun, Rocket launcher, Shot ammo, Rocket ammo, Sml Health, Lrg Health. Each is there to be walked over, and comes back. In every map, with or without Multiplayer
- **Monsters that can be fooled.** Five new settings on a Monster, tab **AI**, under **Behaviours**, all off to begin with. **Fooled by the dark**: players can hide in shadows. **Remembers**: it cannot see through walls, and looks where it last saw or heard you. **Flees when weak**: it runs for health or cover, and comes back. **Hunts**: it searches the places you may have gone to. **Skill**: 0 easy to 100 hard. Example: a guard with the first two walks past you in an unlit corner. [Monster Behaviours](https://github.com/ViciousSquid/Fio/wiki/Monster-Behaviours)
- **You can hide from bots in the dark** in Multiplayer. A shot gives you away
- **How light is it?** Ask a LogicState for `light`: 0 is dark, 1 is well lit. Example: `light < 0.2` on a Compare, and a door opens only to who comes in the dark
- **Play your map in Multiplayer, from the editor.** Call a map `DM_...` or `CTF_...`, press **Play**, and a match with 7 bots begins on it, unsaved changes and all. Stop brings the editor back as it was. **Play with**, on the primary Player Start, chooses another kind of match, another number of bots, or none of it. **Play without Multiplayer** is beside Play. Any game package can offer this
- **Everybody has the same map, or it does not start.** Networking compares the host's map and game package with those of whoever comes, and again before Play. Who has another version reads "Your copy of 'DM_Overgrown' differs from the Host's and was refused", and the host reads who it was. [Networking](https://github.com/ViciousSquid/Fio/wiki/Networking#the-same-map-for-all)
- **A Prop can fade by where each player stands**: near or far, from below, above or in front. Everybody sees their own. Example: a sign in a hole that only who stands under it sees. Tick **Fade by where the player stands** on a Prop
- **Festoon lights.** Set a cable's **Appearance** to **Festoon** and glowing bulbs hang from it: warm white, coloured, or any one colour you pick. Tick **Gives light** and they light the place too. A whole string is drawn at once, and one soft light stands for about eleven bulbs, so long strings are cheap
- **Fog no longer covers who stands before it.** Monsters, players, pickups and spit in front of a fog volume, or in it, get only the fog that is between you and them
- **Blood and spit turn and travel with what they are on**: a fan's blade, a door, a lift. They stayed where they had landed
- **Multiplayer:** you hear it when somebody takes Haste: the sound comes from them and goes along with them
- **Rage on your screen:** in Multiplayer embers writhe round the edges of your screen as long as you have Rage. They come in 1 second and go in 2. Any game can do it with the new console command `overlay`
- **Health is not wasted on the healthy:** Med health is left lying while you have all your health. If you need any, you take it, and what is too much is lost
- **Sml health** has a small round shadow, which shrinks as it rises
- **You hear who collects something:** a weapon, a power-up, health or ammo. The sound comes from the player, monster or bot who took it, up to 768 units away, so you can track them by it. Monsters hear players do it, and Multiplayer's bots hear everybody. A weapon has a sound of its own. What you walk over and cannot use makes no sound
- **You hear what comes back:** a weapon, a power-up, health, ammo or a barrel, a player or a monster that returns, and what a LogicSpawner makes, sound from where they appear
- **Sml health**, something new to pick up: a green hexagon that gives 5 health. It can take you over 100, up to 120; then you lose 1 a second until you are back at 100. The health there was is now called **Med health** and is otherwise the same, in old maps too. Several near each other do a Mexican wave, from the back to the front, and one alone bobs gently. In the editor: a Prop, **Collect as** > **Sml health**. [Med health and Sml health](https://github.com/ViciousSquid/Fio/wiki/Entities-(Things)#med-health-and-sml-health)
- **Bots no longer stand about.** In Multiplayer every bot stood still for as long as you were dead: now the match goes on, in any game with code of its own. Flyers do not come back with their feet in the floor any more and get out of what a fight has pressed them into, ramps too, and guards make their rounds. Nobody stands and waits where health was taken: they go on, and come back when it does. A saved game also keeps whether a dead player was blown to pieces. And loose objects move on from exactly where they were in their step, so a loaded game goes on just like the one that was saved. [Bots](https://github.com/ViciousSquid/Fio/wiki/Bots#it-does-not-stand-about)
- **Brightness, exposure, contrast and ambient light for each map**, under **Picture** on the primary Player Start. The 3D view shows each change at once. Example: Brightness 1.3 for a map that is too dark, or Ambient strength 0 so that what no lamp reaches is black. Exposure and contrast need full lighting. The console has `r_brightness`, `r_exposure` and `r_contrast` too, for a LogicCommand to run. [Player Start](https://github.com/ViciousSquid/Fio/wiki/Player-Start#picture)
- **Autocaulk: everything to choose is on its first page**, and each can be done without the others. Example: untick **Hide faces nobody can see** and tick **Add collision clip brushes**, and it only adds clip brushes. Untick **Only the selected brushes** and it does the whole map though something is selected
- **Autocaulk: same light with less overlap.** Tick it, and lamps get a smaller Radius and a higher Intensity, so that fewer of them reach one place while every surface stays as bright as it was. `--lamps` on the command line
- **Two lamps at most cast shadows at once**, the nearest, at every level of quality; Low has one. The sun's shadows come on top. It was eight. Every other lamp still gives light
- **The sun's shadows cost far less while anything moves.** What stands still is drawn into the sun's shadow map once and kept; only what moves is drawn again. One bot walking used to have the whole map drawn again in every frame: in a big map, over a million triangles each time. The picture is the same
- **A fan no longer makes a lamp's shadows costly.** In CTF_Tunnel and DM_Fan the fan's blades turn in a lamp's light, and every frame the lamp's shadow map drew every wall and model behind them again: 14,000 to 38,000 triangles. It keeps what stands still now and draws only the blades: a few hundred. The picture is the same.
- **Multiplayer stutters less.** One tick in a hundred took up to 27 ms, on CTF_Tunnel, and takes under 7 now in every arena
- **Networking finds your friend code.** Fio asked for your address on the Internet in the wrong place, so no code came up
- **Music in Multiplayer.** A match begins with one of nine songs, all equally loud, picked at random. Its intro is heard once, then the song goes on until the match is over, and then comes its ending. The Music volume in the pause menu is its volume
- **Lift music has the stage to itself.** The game's song comes to its end as the doors of a lift with music open before you, and begins again, intro and all, 1.5 seconds after you have left. A lift that is about to go with you in it makes sure: whatever is still heard of the song dies away at once. There is never more than one song at a time. Only for you: a bot in a lift stops nothing. Outside, you hear the lift's music only near it and with its doors open. These are **Stops other music** and **Walls and doors block it** on a Speaker. DM_Retro's lift has them
- **An area can be free of the map's music.** Where you hear a Speaker with **Stops other music** ticked that is not on a lift, the game's song now fades out over two seconds instead of being cut off. It stays away as long as you are there, and fades in again 1.5 seconds after you have left. Turn back before it has gone and the same song simply swells again.
- **An announcer** in Multiplayer counts 3, 2, 1 before a match and before its time is up, calls out flags, points and winners, and says when 10 minutes, 5 minutes and 1 minute are left. Choose a male or a female voice in Settings. A klaxon begins the match and a buzzer ends it
- **`music`** plays a song in any map, over and over. Example: `music "Track 01.ogg" 0.4`. Put `Track 01 Intro.ogg` and `Track 01 Ending.ogg` beside it, and they are heard first and last
- **Multiplayer's menu is clearer.** The chosen arena fills the right side, with its picture, its name and what it is. **PLAY** is there too, for whoever plays alone. Over a match the first page has **RESUME**, **NEW MATCH**, **ADD BOT**, **REMOVE BOT**, **SPECTATE**, **RESTART**, **SETTINGS** and **EXIT**
- **More settings in Multiplayer's menu**: gore, corpses, mouse speed and invert mouse, beside the keys. Mouse speed is in Settings (Mouse) as well, for every game. With teams, friendly fire can be on or off
- **The scores are in columns** in Multiplayer, with the teams' colours and your own line marked. Both teams' captures and flags are beside the clock
- **Everybody has a soft round shadow under them**: players, bots and monsters. It is fainter and larger the higher they are above the floor
- **Bots cry out when they are hurt and when they die** in Multiplayer, with the same sounds as players
- **Blood hits the camera's lens** when somebody is blown to pieces close to it: the closer, the more. It looks and runs as water on the lens does, in wine red, and is gone in 6 seconds
- **New map: CTF_Hexagon**, in Fio and in Multiplayer. Capture the Flag among basalt hexagons: black stone for Orange, pale stone for Avocado, and three routes between the bases, most of them through a crystal cave
- **DM_Fan has the sound of a wind tunnel**, everywhere in the map
- **Whoever is blown to pieces swells up and bursts**, with a new sound. Everybody else who dies sinks down into a body, as before
- **Flyers played by people are as big as the flying bots** in Multiplayer: 160 by 160, and as easy to hit. They were 110
- **An alarm sounds when a flag is taken from its own place** in Multiplayer. Picking up a dropped flag makes no sound
- **A captured flag is announced** in Multiplayer: everybody hears it, and reads for example "Orange team captured the flag!"
- **Human bots are as big as human players** in Multiplayer: 110 tall. They were 192, and easier to hit
- **Flags are giant coins**: an orange and an avocado one, nearly as tall as a player, that turn as every pickup does
- **CTF Fortress is new**: two nests in space, a planet shaped like a ring that turns between them, and storms that form over its seas and fade before land. Only for Flying CTF. The Courtyard arena is gone
- **Only flyers in the flying modes.** Flying Deathmatch and Flying CTF offer the Flyer and the Angel, and nobody else
- **Monsters understand curves.** They see, walk and fly round a curve's own surface. Before, they took the whole box about it for solid, so a monster inside a curved room stood still. That goes for those that follow a navigation mesh too
- **Rage**, a red power-up for Multiplayer: for 8 seconds three times the damage, and whoever has it screams until it is over. They glow red, and it goes together with Haste. Put a Prop called `Rage` in your map
- **Blown to pieces.** In Multiplayer a hit that far exceeds what would have killed leaves no body: pieces fly, there is a lot of blood and the view shakes. Example: a rocket's direct hit
- **Spawn effect**: whoever begins at a Player Start fades in while rings of light and fire rise round them, and is heard to come. In every map. Its colour is chosen on the Player Start (white unless you do), and a tick turns it off; a team's own is always in the team's colour. The console's `arrive` plays it round anybody. Example: `arrive Goblin 255 125 8`
- **Somebody can glow, have a voice or burst**: the console's `glow`, `voice` and `gib`. Example: `glow Goblin 255 31 26` makes the Goblin light up the room in red
- **Sounds that loop can have a beginning and an end.** Mark the loop in a WAV with a sound editor. Fio plays the beginning once, repeats the middle, and plays the end when it stops. Example: an engine that starts, runs and dies away
- The rocket launcher's icon is white
- **One renderer that scales.** Classic and Advanced are gone. Fio has one renderer with four levels of **Quality**: Low, Medium, High and Ultra. It starts at the one that suits your computer. Change it in **View > Quality**, in **Settings > Advanced** or with `r_quality`. Example: Intel UHD Graphics start at Low
- **Low is as low as it goes**: half the pixels each way, simple lighting, hard shadows from the nearest lamp alone, and no scorch marks, particles, fog brushes, mirrors or clouds. At most 100 dead bodies lie about, not 250. Blood, signs, monsters and what you can pick up are always drawn. Switch on what you miss
- **Settings > Advanced has a slider for every graphics setting**, more to the right. **Detect** sets them all to what suits your computer, and **Reset** gives them back to the level of quality. A double click gives back one
- **Settings has a tiny cog wheel** beside its name: in the **File** menu, and on a Mac in the **Fio** menu along the top of the screen
- **More to scale:** how far off models and the ground keep their detail, the smallest thing that is drawn, the size of what you see in mirrors and through portals, how many lights shine at once, and more. Example: **Object detail** at 50% simplifies models at half the distance
- **LogicSwap swaps things of your map for others**: models, textures, cables or whole groups. Say what may change and what it may become, and how often. It picks as Play starts, and at any signal during Play. Example: the bunting in the atrium is fairy lights in one game, and a button turns it back. [LogicSwap](https://github.com/ViciousSquid/Fio/wiki/LogicSwap)
- **Pick targets**: click things in the 3D view to add them to a LogicSwap, or select them, right-click and choose **Swap these...**. Its page guides you step by step: it asks what each thing should become, and makes groups that take turns. The page opens wide, over the Asset Browser, as Navigation does. ◀ ▶ show each look in the 3D view, and **Roll** shows what Play may begin with
- **Only when nobody's looking**: a LogicSwap can wait until no player sees the things that change
- LogicDice has a new icon
- **Cables and bunting are easy to see while editing**, also in a dark room: bunting in its full colours, dark cables in light grey. In Play they are lit as before
- Either **X** closes Navigation at once, the one on its panel or the one in the toolbar over the 3D view. Before, it took both
- **LogicState can be Persistent.** Tick the box and its values are still there the next time Fio runs, in every world that has a store of that name. They are kept in the folder `persistence`, and saved games take them along. Example: the player takes the left door, and next week the office remembers. In the editor, switch off **Restore the world when leaving Play** to try it. [LogicState](https://github.com/ViciousSquid/Fio/wiki/LogicState)
- **Every entity's icon shows in the 3D view.** LogicState, LogicDice, Shake, Goal and Receptacle had none there, only their handles. The 2D and 3D views now take their icons from one list
- **LogicStates with the same store name stay in step.** What one writes, the others have at once. Before, each kept a copy from when Play began, and could write old values over new ones. Ticking **Persistent** on one ticks it on all of that name, at once
- What a game's bots remember moved from the saves to `persistence`, by itself. Nothing is forgotten
- **Autocaulk's command line is explained**: hide faces and add clip brushes in many maps at once. [Autocaulk](https://github.com/ViciousSquid/Fio/wiki/Autocaulk#from-the-command-line)
- **Multiplayer's teams are Orange and Avocado**, Fio's own colours, no longer Red and Blue: uniforms, flyers and their trails, flags, scores, signs, lights and the boring machine in CTF Tunnel. Maps and saved games that say `red` and `blue` work as before
- **DM Fan is in Multiplayer**: a building site on two floors over a pit full of fog, before a giant fan. Whoever falls in is gone
- **Bottomless pits.** Tick **Deletes what falls in** on a trigger, and physics objects that fall into it are gone until you stop playing. The dead leave no body there. Barrels and pickups that respawn still come back
- **Monsters look where they run.** Walkers no longer run off an edge into something that hurts them, such as a pit with a `hurt` trigger, to get at an enemy on the other side
- **Reverse works on movers that turn**, such as a fan or a wheel. Example: a LogicSwap whose `OnSwapped_2` is wired to a fan's `Reverse` makes it turn the other way in some Plays
- **Cables sway.** Set **Sway** on a path node's cable or bunting and the air moves it in Play. Loose ones swing slowly and far, tight ones fast and little, and no two in step. Example: `0.4` beside a large fan
- **Textures can scroll**, on solid and on see-through surfaces. Put `"scroll": [right, down]` in the texture's `.mat.json`, in pictures a second. It moves in Play. Example: `"scroll": [0, 0.5]` runs a waterfall down once in two seconds
- **CTF_Tunnel's north cave is new.** A low rock vault with a narrow hole full of blinding light, a shaft of sun that turns slowly, and hanging green. The crane and its tower are gone, and stones from the floor and the roof stand where the fence was: see and shoot between them, but not walk through. The boring machine is closed in by rock, every pickup has a lamp on the wall pointing at it, and one health and one ammo pickup float high up for flyers
- **Blood and spit lie on every surface.** On slopes, curves, models and loose Props the mark now lies flat where it is seen. Example: spit at an oil drum wraps round the drum. A mark stays where it was made when a loose Prop is moved away
- **Shots stop at the true shape of things.** Bullets, rockets and spit used to stop at the box round a slope, a curve or a Mesh or Simplified model. Example: a rocket now flies through under a curved arch. Clip brushes stop only players, monsters and Props, as before
- CTF_Tunnel: natural sunlight falls into the northern cave, the portals light the south, and away from them it is very dark; an avocado, a black and an explosive barrel in Avocado's flag room
- CTF_Tunnel: the boring machine stops shots. Before, they flew through it
- **Saved games keep shots in the air.** A rocket or a flyer's ball that was on its way when you saved flies on when you load. Before, it was gone. Glows switched off stay off, loose Props that lie still also stay exactly where they were, and monsters shoot on at the same pace
- The asset browser's pictures of very long, thin models show a piece of them instead of a hair-thin line. Example: a hoist's chain
- Scouts go round solid curved surfaces, as players do. Before, a flying scout went straight through a curved ceiling
- CTF_Tunnel: the invisible "Clip roof" brushes that hung far below the ceilings are gone, so flyers can use the whole height
- **Bodies, shots and signs are drawn in the right order.** What is nearer covers what is behind it, however many bodies lie about. Example: a body at the far end of a corridor no longer shows in front of the bot before you.
- **The level generator makes multiplayer arenas.** **Tools > Procedural Map Generator** has a **Multiplayer** tab: roll arenas with several floors for Free for All or Capture the Flag, see a picture of each, and accept the one you like. Then drag its sections, which snap together where their openings match, or add prefabs. Example: a small Capture the Flag arena with two floors. [Procedural level generator](https://github.com/ViciousSquid/Fio/wiki/Procedural-level-generator)
- **Multiplayer's menu is clearer.** The map is chosen from a list with a picture of each. **BACK** is always at the bottom left and the page's main button at the right. Every map can be played in every mode. Example: choose CTF Tunnel for a Deathmatch. The bots are **Mixed** at first: half of them fly.
- **Who killed you.** In Multiplayer the camera follows your killer when you die, and says who did it with what. Example: "Killed by Gooch with Rocket Launcher". Turn the view with the mouse; the left button brings you back.
- **Damage over heads.** In Multiplayer a hit shows its damage in red over who was hit, such as -14, for two seconds.
- **Rocket jumps.** A rocket at your feet throws you up, and costs you health. Bots do it to reach a ledge. A strong **gravity volume** that pulls down stops them, as it stops you: put one under a drop, and it is one way.
- **Bots clear their way.** A bot that a Prop stands in the way of goes round it, or picks it up and throws it aside. One with 20 health or less looks for a health pickup first.
- **New Oil Barrels.** Photographs of real drums, in Blue, Orange, Avocado, Black and White. White takes any colour. A barrel that explodes is always red, and no other is. **Variant** is a row of the Prop's properties. A drum is 70 units tall, and a full one weighs 190 kg unless you set another mass.
- **Fio's logo covers a game package while it starts**, until the game's own menu is up.
- **An Image on a GUI can change in Play.** `SetGuiText` with `picture,maps/DM_Retro` shows the picture of that map.
- A map can have things in more than one way, told by a die at each Play: an object's `variations` names a die and what is otherwise on each of its sides, or what several objects hand round among themselves (see the wiki page Variations). A side can also repaint a brush's faces or change the time of day. Example: DM_Retro is an orange office in one game and an avocado one in the next. Nothing changes in a map without it, Stop puts everything back, and all who play together see the same throw.
- **Autocaulk finds the inside of your map.** **Tools > Autocaulk...** has a button, **Analyse map**, that draws the map's shape as it works it out, the inside green and the outside orange, and then says what it would hide. It does angled brushes and every face that looks out into the void, holes in the map do not matter, and it checks that no hidden face can be seen. Example: a closed room of six slabs keeps 6 of its 36 faces. Faces that were hidden by mistake get a texture back. If you tick it, small brushes that stand together get one plain collision clip brush. [Autocaulk](https://github.com/ViciousSquid/Fio/wiki/Autocaulk)
- **Navigation.** Monsters find their way round walls, through doors and portals, and up in lifts. Walk the map and Fio draws the mesh behind you. `N`, `[` and `]` show it in Play. [Navigation](https://github.com/ViciousSquid/Fio/wiki/Navigation)
- **Scouts read the whole map.** A scout goes round furniture, finds every floor a lift goes to, and shows in red which floors it did not reach and why. Floors outside the map are left out. Example: *Floor 2: no way up found*. [Send a scout](https://github.com/ViciousSquid/Fio/wiki/Navigation#send-a-scout)
- **Watch a scout at work.** When a scout is done, Fio shows the way it went, and the lifts it rides move with it in the 3D and 2D views. Your map stays as it is, and you can go on working at once. One who walks is drawn as the man in the hazmat suit, one who flies as the charcoal flying monster; the Top view shows them from above. Example: send one over a tower and see the lift go from floor to floor. [Watch it go](https://github.com/ViciousSquid/Fio/wiki/Navigation#watch-it-go)
- **Any map works at once.** Press Play on a map with monsters and no navigation, and a scout goes over it while you play. The mesh stays with the map: edit it later, or **Promote** it to keep it as it is. [Maps without a mesh](https://github.com/ViciousSquid/Fio/wiki/Navigation#maps-without-a-mesh)
- **Calls lifts**, a new Monster setting: it presses the buttons of a lift as a player does. Example: a guard that follows you from floor to floor. Off by default. [Lifts](https://github.com/ViciousSquid/Fio/wiki/Navigation#lifts-and-other-movers)
- **Walkers and Flyers.** Navigation has these two kinds, and a map gets only those it has monsters for. Flyers have a mesh of open air, so they use the height of a hall. [Navigation](https://github.com/ViciousSquid/Fio/wiki/Navigation#flyers)
- **Gravity in the Navigation bar** shows the nodes for one way at a time. Example: choose **Up** for those on the ceiling. [Gravity volumes](https://github.com/ViciousSquid/Fio/wiki/Navigation#gravity-volumes)
- **A game's own menu in the pause menu.** Tick **In the pause menu** on a GUI that is on the player's screen, and the pause menu has a button for it, by the game's name. In Multiplayer, **Escape** opens Fio's pause menu, and its **Multiplayer** button the match's menu. There you add or remove a bot while the match goes on, spectate, change the settings and your character (tabs: Video, Sound, Game, Character), or exit to the first screen. The two are never up together. [GUI Editor](https://github.com/ViciousSquid/Fio/wiki/GUI-Editor#a-gui-on-the-players-screen)
- **Fio's pause menu names the game.** While a game with a menu of its own is played, the pause menu has a button with its name that opens that menu. Example: **Multiplayer**.
- **Bot Brains.** The console command `botbrains` shows what a game's bots have learned, as charts, as a map of the arena and as JSON. [Bots](https://github.com/ViciousSquid/Fio/wiki/Bots#look-inside-bot-brains)
- **NavMesh in the Scene Hierarchy.** Each navigation mesh of the map has a row there. Double click one to edit it. [Navigation](https://github.com/ViciousSquid/Fio/wiki/Navigation)
- **Strays from its route**, a new Monster setting: how much it wanders off its navigation route. Example: 50 for a guard that should not walk like a train. Off (0) by default.
- **A held prop goes with you to the next map.** It is the same object, with the same UUID, still in your hands. Example: carry a battery from one map to a machine in the next. The map you took it from has it only once, also when you bring it back.
- **Careful with rockets**, a new Monster setting: it shoots with something else while a rocket would hit a friend. Off by default.
- **`!activator` of a pickup's `OnCollected`** is now whoever took it. Example: `OnCollected > LogicCommand.RunCommand` with `speed !activator 1.5` makes the player who took it faster.
- **Games that remember.** A game's code can keep a text from one play to the next, and a package keeps the heat maps of its levels.
- **Menu Stand**, a new preset of a Prop: a clear plastic stand with a **Picture** of your choice. It is the stand a Player Start is shown by. Example: Preset **Menu Stand**, Picture `poster.png`. [Entities](https://github.com/ViciousSquid/Fio/wiki/Entities-(Things))
- **Rockets are ammunition of their own.** The pistol never runs out, the shotgun has its shells (**Collect as** > **Shotgun ammo**), and the rocket launcher has rockets (**Rocket ammo**), three in a box unless its **Amount** says otherwise. Monsters count both too. In the Custom Items editor a weapon says which it **Uses**. A map or save from before keeps what it had.
- **Big models get simpler with distance.** Fio draws every model with fewer triangles the farther away it is, without a setting. Now the big ones do so from nearer by, and it depends on how high your picture is, so you do not see it happen. Example: a machine of 33,000 triangles has 23,000 from the other end of a hall.
- **The pistol takes six shots** to kill somebody with 100 health, in every Fio game. Each does 17; it was 25, which took four. A flyer's mouth does as much. A monster that carries a pistol does less with it too. Example: an explosive barrel, which bursts after 20, now takes two shots.
- **Bots shoot at a person's pace.** They waited 1.5 seconds between two shots, with any weapon. Now they click as fast as a quick person with the pistol or their mouth, four times a second or so, and never quite the same twice. The shotgun and the rocket launcher take them 0.4 seconds, as they do you. Your own monsters can do it too: **Shoots every**, in the property editor. Example: `0.5`.
- **Flying bots spit as others shoot.** They flew right up to an enemy and only bit. Now each learns by practice from how far it does best, near or far, and a bite no longer stops it from spitting. Your own flying monsters can stay off too: **Keeps off**, in the property editor. Example: `250`. At 0, where it starts, they come close as before.
- **Player shadows** (on trial, off by default): type `playershadows` in the console, or put `playershadows = True` under `[Renderer]` in `settings.ini`. Players and monsters then throw shadows.
- **Players and monsters are lit like walls**: a lamp lights the side that faces it and nothing else, and its shadows fall on them. Whoever stands in the dark is hidden.
- **Spit gives off green light**: the ball as it flies, and the splat for 4 seconds before its glow fades over 3 more.
- **Blood stays red** on dark walls, where it looked black.
- **Spit splats**: the ball a flying monster or a flyer spits leaves a large neon-green splat on what it hits, bumpy and full of bubbles, round corners too. It stays 10 seconds, then eats itself away in 3.
- **Mended (macOS): the View menu had wrong names.** Display was called Scene Hierarchy, and Save Layout and Restore Layout were there twice.
- **Flying bots aim ahead** of who runs, and learn how often their spit hits from how far. Your own flying monsters can aim ahead too: **Aims ahead**, in the property editor. Example: `100` hits who runs straight on.
- **Mended: bots shot only every 1.5 seconds**, whatever their skill, as a game's code could not set **Shoots every**. Now it can.
- **Fog has one look**, Volumetric. The choice **Appearance** is gone, and fog in older maps is drawn that way too. With the graphics setting for fog on its lowest step it is drawn flat, for speed.
- **A flyer's bite is milder.** A player who flies bites for 15, once a second, and so do Multiplayer's flying bots. It was 80, which killed in two bites. People on foot cannot bite. Every flying monster bites the same way now, whatever its **Damage**; it was twice that.
- **The shotgun and the rocket launcher fire faster**: 0.4 seconds from one shot to the next instead of 1 and 0.8.
- **The shotgun spreads.** It fires 7 pellets of 11 damage in a cone, up to 5.6 degrees to each side, and no two shots make the same pattern. Close up all of them hit, 77 in all (it was 75); the farther away, the fewer. Monsters with a shotgun hurt less from afar in the same way.
- **What you pick up goes into you.** A weapon, ammunition or health you take shrinks quickly into you, or into the monster that takes it.
- **Portals without a seam.** No flash of sky as you step through one, and in full lighting the far side is as light or as dark before you step through as after.
- **Cameras as views.** Place a LogicCamera and the map is seen from it before play begins, by whoever only watches, and when it ends. The arenas of Multiplayer have one each. [LogicCamera](https://github.com/ViciousSquid/Fio/wiki/Logic-Entities#a-camera-that-stands-still)
- **Aim a camera by hand.** Hold Shift and drag an arrow out of a LogicCamera, in a 2D view or the 3D view: it looks along the arrow. Its eye button shows in the 3D view what it sees.
- **Heat maps.** Tick **Heat map** on a navigation mesh and Fio learns the busy ways of a map while it is played, by monsters and players. Busy links turn yellow, then red. [LogicState](https://github.com/ViciousSquid/Fio/wiki/LogicState)
- **Game code.** A game can bring code of its own in its `.fiopak`. Fio runs it in a sandbox: it can't read your files, use the internet or run other programs. [Game Code](https://github.com/ViciousSquid/Fio/wiki/Game-Code)
- **Networking.** Tools > Networking connects up to 8 machines by a friend code, an address or your own network. Then you play the same match. [Networking](https://github.com/ViciousSquid/Fio/wiki/Networking)
- **BigWorld** is the name of the entity in the right-click menu of a 2D view, where it is the first.
- **Asset Browser:** the pack `theme_1970s` is unticked until you tick it.
- **Asset Browser, Maps tab:** a button above the list switches between your maps and your game packages: **Switch to package view** and **Switch to map view**.
- **Whose a Player Start is.** **Team** on a Player Start says which side begins there: **Orange**, **Avocado** or anybody. Its stand in the editor shows an orange, avocado or black figure. [Player Start](https://github.com/ViciousSquid/Fio/wiki/Player-Start#teams)
- **Pickups say when they are back.** While a pickup that comes back is away, its place counts down the seconds. Untick **Show countdown** to have one come back unannounced. [Entities](https://github.com/ViciousSquid/Fio/wiki/Entities-(Things)#when-will-it-be-back)
- **Light on everybody.** Players and monsters are lit by the world as they move: they darken when they walk into a shadow, and a beam's shadow passes over them. Untick a monster's **Lit by world** for one that is always bright, such as a ghost.
- **Monsters wait for a lift at its door.** On a scouted map they no longer wait behind the shaft's wall, and one that is put somewhere else on its way to a lift looks for its way from there. A lift's trigger brush must have **Monsters** ticked and reach up to a monster's middle, 96 units above the floor. [Navigation](https://github.com/ViciousSquid/Fio/wiki/Navigation)
- **Blood that looks like blood**: wet, dark where it is deep, with fine edges and spatter. It is the same amount in the same places as before, without the fountains.
- **The dead sink into their remains**, instead of changing from one picture to the next at once.
- **Multiplayer**, the first official extension, comes with Fio: Deathmatch, Team Deathmatch and Capture the Flag against bots, in six arenas, with a menu. The bots know only what they see and hear. Each learns for itself, as a player does: its way about, where the pickups are, where it wins, to aim, and who has it coming. They remember it the next time. [Bots](https://github.com/ViciousSquid/Fio/wiki/Bots) It takes the place of 3.6's Deathmatch plugin. **To play it:** double click **Multiplayer.fiopak** in the Asset Browser's **Packages** list, or choose it in **Tools > Play Game Package...**. The game is in Fio's `packages` folder, its sources in `sdk/examples/multiplayer`.
- **Your own maps in Multiplayer.** The menu's **ARENA** list goes on from the arenas to every map in your maps folders called `DM_...` or `CTF_...`. The map needs a Player Start; its own monsters take no part, and with only one Player Start the bots find more places to come in.
- **Multiplayer has no Save Game and Load Game.** A match is played, not kept: the pause menu leaves both out while Multiplayer is played
- **Characters.** A map or its game can say who the players are: the marine or the hazmat suit in any colour, the brute, or a flying monster in any colour that really flies. [Player Start](https://github.com/ViciousSquid/Fio/wiki/Player-Start#characters)
- **Haste**, a power-up in Multiplayer: for 10 seconds you walk, fly and shoot twice as fast, leave a trail, and carry the seconds left above your head and its icon on your HUD. Its place counts down from 60 until it is back. The bots know what it is worth. [Bots](https://github.com/ViciousSquid/Fio/wiki/Bots#haste)
- **Portals of light.** A portal's rim can light the room, light can come through it from the other side, or it can be a **Door of light**: nothing but light from afar, clear as you come near. All off by default. [Portal](https://github.com/ViciousSquid/Fio/wiki/Portal#light)
- **TouchTest knows Monsters and props.** A trigger's **TouchTest** input now also fires for a Monster or a prop that stands in it, when its Detection Filters say so. Example: a lift that goes on with a monster that is already inside. Before, it asked only for the player.
- **Triggers that hurt Monsters too.** A trigger with the action `hurt` now also hurts Monsters when **Monsters** is ticked in its Detection Filters. Example: spikes on a cave roof hurt whoever flies into them. [Triggers](https://github.com/ViciousSquid/Fio/wiki/Triggers-&-The-I-O-Logic-System)
- **Barrels that come back.** **Comes back after**, a new setting of a Prop that explodes: the seconds until it stands there again. Example: 20. Off (0) by default. [Entities](https://github.com/ViciousSquid/Fio/wiki/Entities-(Things)#barrels-that-come-back)
- **Easy, Normal and Hard bots.** Normal is the start: each bot has its own skill. On Easy they have a handicap. [Bots](https://github.com/ViciousSquid/Fio/wiki/Bots#skill)
- **Bots on foot and in the air in one match**: **BOTS ARE: MIXED** in Multiplayer's menu.
- **Spectate through a player's eyes.** Left click shows what a player sees, with their health, weapon and ammunition on the HUD; left click again: the next. Right click follows one from behind: turn the camera about them with the mouse, and five seconds after it goes back behind by itself. Space flies free. Flying free, Space goes up, C goes down and W goes where you look. Whoever you follow is seen from the side the camera is on. Through a flyer's eyes there is a HUD as through anybody's. The HUD of a flyer shows the weapon it has taken up, as everybody's does. The controls show for a few seconds and fade.
- **Everybody runs in Multiplayer.** Players run, and walk with Shift held; bots run too (they walked), and walk only now and then, with nobody about. Haste is twice a run. In every game Shift is now heard on a Mac also where the system tells of it only as a modifier.
- **All arenas are in Multiplayer's menu at once**, in a list with a picture of each.
- **Rockets blast as barrels do**: 300 units far (it was 160) and with half as much push again. Example: one that lands beside somebody throws them.
- Console: `spectate` and `always_run`.
- Fio is grey for less than two seconds as it opens (it was six).
- **You hear a rocket coming.** Its engine rumbles as it flies, louder the nearer it is, from the side it is on. Example: you hear one pass before you see it.
- **The dead stay where they fell.** Whoever comes back to life leaves their body behind. 250 lie about at most: one more, and the oldest goes. An Angel leaves nothing, and a body on a lift rides along. **Settings > Play Modes > Corpses remain** switches it off; choosing the gore level Verhoeven switches it on. Example: after ten minutes you see where a match was fought.
- **Everybody begins with a pistol** in Multiplayer, those who fly with their mouth. The shotgun and the rocket launcher are for the map to have.
- **The Angel**, a second flying monster, for monsters, players and bots, in any colour. Choose it in a flying monster's **Variant**, in Settings > Appearance, or in Multiplayer. [Player Start](https://github.com/ViciousSquid/Fio/wiki/Player-Start#characters)
- **An Angel leaves nothing behind.** When it dies its wings are drawn into its eye, and it goes out like a light.
- **Things for one kind of match only** in Multiplayer. Example: a fence that stands only when you play for the flags. [Bots](https://github.com/ViciousSquid/Fio/wiki/Bots#to-make-them-good-in-an-arena-of-your-own)
- **Flyers bend the air behind them** as they go: waves in the flyer's own colour that begin on its back. All flyers in view have it, half as strong as Haste's trail. It is part of **Heat haze** in Settings > Graphics.
- **Gunfire lights up the dark.** A shot in a dark place lights what is near for a moment, a player's and a monster's alike. Where it is light already nothing is added. **Muzzle light** in Settings > Graphics, on by default.
- **A pickup that does what you say.** *Collect as* **Event only** gives nothing by itself: wire its `OnCollected`. It can turn as a coin and count down until it is back. [Entities](https://github.com/ViciousSquid/Fio/wiki/Entities-(Things)#a-pickup-of-your-own)
- **`firing`, `trail` and `above`**, commands for power-ups of your own. Example: `firing !activator 2`. [Console commands](https://github.com/ViciousSquid/Fio/wiki/Console-commands#firing-trail-and-above)
- **Flying monsters in any colour.** A flying monster has a **Colour**, and a new one is charcoal. Those in older maps stay red or blue. Example: a purple one that guards the exit.
- **The hazmat suit in any colour**, for monsters (**Suit Colour**), for players in **Settings > Appearance**, and in the team's colour in Multiplayer.
- **Be a flyer.** Settings > Appearance has the flying monster to choose, charcoal until you give it a colour. In Multiplayer's **Choose your fighter** it is there as well.
- **Flying monsters bite** whom they touch, players and other monsters, for 15, once a second. It draws blood, as much as **Gore level** allows, and sounds like paper torn. Before, they stopped just out of reach.
- **Multiplayer has a new menu**, over the whole screen and all by mouse: click what you want, drag the sliders for bots, score and time, and pick a fighter and a colour. Behind it is a picture of the arena. [GUI Editor](https://github.com/ViciousSquid/Fio/wiki/GUI-Editor#a-picture-of-each-map)
- **Sliders and groups of buttons** in the GUI Editor. Example: a volume to drag, or Easy, Normal and Hard of which one is lit. [GUI Editor](https://github.com/ViciousSquid/Fio/wiki/GUI-Editor#sliders)
- **A picture for each map.** Put `maps/fortress.png` beside `maps/fortress.json` and a game's menu can show it. [GUI Editor](https://github.com/ViciousSquid/Fio/wiki/GUI-Editor#a-picture-of-each-map)
- **Fio's menu is a tab** on a game's own menu, and the game's is one on Fio's pause menu. Example: in Multiplayer's menu, click **Fio** to save or to change the sound.
- **Flyers shoot from their mouth.** A player who is a flying monster has its slow ball as a weapon that never runs out (17 damage, as fast as you click, like the pistol), bites whom it touches by itself (15, one a second), and can take up the other weapons too. [Player Start](https://github.com/ViciousSquid/Fio/wiki/Player-Start#characters)
- **Flying Deathmatch and Flying CTF** in Multiplayer. Everybody is a flying monster, shoots from the mouth and picks up weapons. They are the last two modes in the menu's **MODE** row. [Bots](https://github.com/ViciousSquid/Fio/wiki/Bots#in-the-flying-modes)
- **Better bots.** What Multiplayer's bots weigh with was trained by letting them play each other. The new ones beat the old in every mode on foot, and in Flying Deathmatch. [Bots](https://github.com/ViciousSquid/Fio/wiki/Bots#how-its-numbers-were-found)
- **Flying monsters can use weapons**, as those that walk can. Example: give one a shotgun, and it shoots with that when you are near and from its mouth when it is empty.
- **Characters, settings and highlights on a GUI**: pictures to choose a character by, buttons for the player's own renderer, resolution, fullscreen, shadows and volumes, and a value that lights up when it is changed. [GUI Editor](https://github.com/ViciousSquid/Fio/wiki/GUI-Editor#characters)
- **Players can hurt each other** in split screen, if the Player Start says so. [Player Start](https://github.com/ViciousSquid/Fio/wiki/Player-Start)
- **A GUI on the player's screen**, for a timer, a scoreboard, an inventory or a conversation. [GUI Editor](https://github.com/ViciousSquid/Fio/wiki/GUI-Editor#a-gui-on-the-players-screen)
- **Dice.** LogicDice rolls dice, random numbers and odds for a map, and shows them tumbling: over the game, in the console, in a window or on a GUI. [LogicDice](https://github.com/ViciousSquid/Fio/wiki/LogicDice)
- **A sun that moves costs less.** Its shadows are drawn again once in six frames at most, however fast the day goes. A light that **Follows the sun** has its shadows drawn a few at a time, and in split screen in a very large map neither player's sun shadows are drawn again while the sun stands still.
- **One sun, not two.** A light that **Follows the sun** is the sun for simple lighting. In full lighting it is now off while the map's own sun shines: both were added together before. If a map looks too dark or too bright after this, change the **Intensity** of the sun in the Player Start's **HD Sky**.
- **A sun in simple lighting.** The Player Start's HD Sky has a new row, **Sun in simple lighting**: above 0, simple lighting has the map's sun with its shadows, in place of the big light that stood in for it, and draws faster than with that light. It is off unless you set it. [Player Start](https://github.com/ViciousSquid/Fio/wiki/Player-Start#sun-in-simple-lighting)
- **The sun's shadows cost much less in a furnished map**, in full lighting too: small and distant things are drawn into them with simpler shapes. In the 1970s office that is 4 million triangles instead of 30.
- **Bars** in the GUI Editor, for health or progress. [GUI Editor](https://github.com/ViciousSquid/Fio/wiki/GUI-Editor#bars)
- **The death screen** can have your own words, or be turned off for one of your own. [Player Start](https://github.com/ViciousSquid/Fio/wiki/Player-Start#the-death-screen)
- **Cutscenes show the player** when the camera looks at them. [Cutscenes](https://github.com/ViciousSquid/Fio/wiki/Cutscenes)
- **Game keys.** Player Start can give its game keys of its own, with an output for each. [Player Start](https://github.com/ViciousSquid/Fio/wiki/Player-Start#game-keys)
- **Who did it.** `OnDeath`, `OnDamaged` and `OnPlayerDeath` say who, as `{value}`. [Monster](https://github.com/ViciousSquid/Fio/wiki/Monster)
- **Monsters stand on terrain**, and walk up and down it. [Terrain](https://github.com/ViciousSquid/Fio/wiki/Terrain)
- **Mirrors.** Any flat face with the `tools/mirror.jpg` texture reflects the world, and the player. [Mirrors](https://github.com/ViciousSquid/Fio/wiki/Mirrors)
- **Fog** drifts, and lamps glow in it. **Opaque Distance** sets how far one sees into it. [Fog](https://github.com/ViciousSquid/Fio/wiki/Fog)
- **Texture Lock.** The padlock in the Asset Browser: off, textures stay where they are while a brush is moved or resized. [Surface Inspector and Texturing](https://github.com/ViciousSquid/Fio/wiki/Surface-Inspector-and-Texturing#texture-lock)
- **Surface Inspector** has a button on the toolbar.
- **The toolbar** is in coloured groups, with new buttons: **Rotate 90°**, **Drop to Floor**, **Merge**, **Snap to grid** and **Isolate**. Terrain and the level generator have a button each. [Getting started](https://github.com/ViciousSquid/Fio/wiki/Getting-started--&-Basic-Navigation)
- **Your unsaved work is kept** before a game that brings code of its own is played.
- **Links out of a project.** `assets`, `maps`, `cutscenes` or `navigation` may be a link to another folder or disk. Any other link that leads out of the project is not followed.
- **LogicState holds 100 keys** by default (it was 25). Its Capacity can still be set from 1 to 4096.
- **Monsters' AI tab.** What a monster hears, its team, patrol, supplies and inventory have a tab of their own in the Property Editor.
- **A simpler Terrain Editor.** Four tabs (Shape, Look, Grass, Place) in place of seven, with sections that fold and only the settings that do something. [Terrain](https://github.com/ViciousSquid/Fio/wiki/Terrain#editor-panel)
- **Strata walls for Blocks terrain.** The rock layers at a terrain's edge now have a blocky version: whole blocks of sandstone, shale and chalk, with fossils and gold. Switch it on under *Look > Strata*; `Terrain_Test_medium` shows it. In both kinds the top layer is now the ground's own grass, sand or snow, fading into the rock below. [Terrain](https://github.com/ViciousSquid/Fio/wiki/Terrain)
- **Terrain on top of terrain.** Right-click a terrain in the Scene Hierarchy > **Add Terrain on Top** for a raised plateau with cliffs. `Terrain_Stacked_Test` shows one, with ramps and cut steps up to it. [Terrain](https://github.com/ViciousSquid/Fio/wiki/Terrain#terrains-in-a-map)
- **Vertex, Edge and Face tools work on terrain.** Select a terrain, press `3`, `4` or `5`, and drag a point, an edge or a square up or down. [Terrain](https://github.com/ViciousSquid/Fio/wiki/Terrain#vertices-edges-and-faces)
- **Export a heightmap** from the Terrain Editor: a 16-bit greyscale picture of the ground, black lowest and white highest. Loading one keeps all its shades. [Terrain](https://github.com/ViciousSquid/Fio/wiki/Terrain#heightmap-overlay)
- **The 1970s are one pack.** `assets/theme_1970s.fiopak` holds the 1970s maps with all their models, textures and sounds. Take the file away and they are gone; everything else works as before. [Packs](https://github.com/ViciousSquid/Fio/wiki/.fiopak-archive#theme-packs)
- **Maps in packs.** A `.fiopak` in `assets/` can hold maps as well.
- **Choose which packs you see.** Each pack in the Asset Browser's folder panel has a checkbox, with **Show only this** and **Show all packs** on a right-click, and what is in a pack is named in bold italics; textures in packs have a thin orange border. This takes the place of **.fiopak textures on Home** in Settings. [Asset Browser](https://github.com/ViciousSquid/Fio/wiki/Asset-Browser)
- **Ogg sounds** with three to eight channels are mixed down to two. [Speaker](https://github.com/ViciousSquid/Fio/wiki/Speaker)
- **Your own fonts** can be used in GUI screens, as in text decals. [GUI Editor](https://github.com/ViciousSquid/Fio/wiki/GUI-Editor)
- **Strata walls are solid.** They stop the player, monsters, props and shots. You used to be lifted straight to the top.
- **Terrain is see-through from below.** Its underside and the insides of its walls are not drawn.
- **Panels on a second monitor.** Drag a panel by its title past the edge of the window and it gets a window of its own. [Getting started](https://github.com/ViciousSquid/Fio/wiki/Getting-started--&-Basic-Navigation)
- **Snap to Grid.** The magnet, **Ctrl+G** and **Edit > Snap to Grid** move what is selected onto the grid.
- **Settings.** **OK** puts every change in force at once. The Apply & Restart button is gone.
- **The Curves panel** is a tab beside Properties, off the 2D views, with a **Pipe Bender** button. [Curves](https://github.com/ViciousSquid/Fio/wiki/Curves)
- **Packages carry a whole world.** Exported `.fiopak` files now include GUI pictures, files named in connections, texture maps, worlds reached by a `map` command, and assets imported in an installed Fio; and they look right in a Fio that has other files of the same names.
- **"Level" is now "world"** throughout the editor: Load World, Save World As, World generator, **WorldChanger** (was LevelChanger). Maps keep the old names inside (`levelchanger`, `ChangeLevel`), so old maps and Fio 3.6 are unaffected. `spawn levelchanger` still works.
- **Fio opens with no map.** **Play** then asks which map to open.
- **Fio opens in grey**, with only **Play** in colour. The colour fades in after three seconds, or as soon as you open a map or play.
- **Right-click the toolbar** to choose which buttons it has, and where it is.
- **The Plugins menu** is gone. Big World is switched on by its own entity, in the right-click menu of a 2D view, and Tidy by a map that uses it.
- **A strip over the 3D view** has the buttons for the tool or object in hand: move, rotate, scale, vertex, edge, face, Room, Hollow, and the Clip tool's choices.
- **Hidden objects** leave no icon behind in the 3D view.
- **Cull distance.** A true distance: nothing past it is drawn, in the editor or in Play. Distance fog covers GUI screens too.
- **Third-person camera.** `cam 2` in the console shows the player from behind; `cam 1` is first person and `cam 3` overhead. [Camera](https://github.com/ViciousSquid/Fio/wiki/Camera) From above, every monster is the size of the player.
- **GUI screens** can need a key and show a lock screen, show pictures and GIFs, be told to show or hide a picture (`ShowGuiImage`, `HideGuiImage`), and go dark with `GuiOff`. [GUI Editor](https://github.com/ViciousSquid/Fio/wiki/GUI-Editor)
- **Big World** streams the world from disk in Play, and is part of Fio, not a plugin. [Big World](https://github.com/ViciousSquid/Fio/wiki/BigWorld-Plugin)
- **Gore levels** in Settings. [Monster](https://github.com/ViciousSquid/Fio/wiki/Monster)
- **Carryable brushes.** The player can pick up a physics brush. [Physics](https://github.com/ViciousSquid/Fio/wiki/Physics)
- **Water** that touches is one surface, round corners too. [Water](https://github.com/ViciousSquid/Fio/wiki/Water)
- **Scene Hierarchy** is a tree, and tags can be given to several rows at once. [Scene Hierarchy](https://github.com/ViciousSquid/Fio/wiki/Scene-Hierarchy)
- **Pickups** are spinning coins unless you choose neon tiles. [Items](https://github.com/ViciousSquid/Fio/wiki/Items)
- **Split-screen** gives the second player everything the first has: weapons, pickups, keys, a HUD, and monsters after them. [Split-Screen](https://github.com/ViciousSquid/Fio/wiki/Split‐Screen)
- **Generated levels** start the player facing the longest open view, never a wall. [Procedural level generator](https://github.com/ViciousSquid/Fio/wiki/Procedural-level-generator)
- **Terrain:** every change can be undone, and dragging sculpts. [Terrain](https://github.com/ViciousSquid/Fio/wiki/Terrain)
- **Renderer**, **Display** and **Camera** are now submenus at the top of the View menu, no longer boxes on the bottom bar.
- **Play** fills the bottom right of the window, no longer on the toolbar. The messages that were there are in the Debug Console, which comes to the front when something fails.
- **Tool windows** open beside the 3D view, not over it.
- **Human monsters** come in a hazmat suit, or a suit of any colour you pick, and each can wear a helmet, a hazmat hood or neither. [Monster](https://github.com/ViciousSquid/Fio/wiki/Monster)
- **Monsters and pickups.** A monster can have limited ammo, collect health and ammo, and go looking for them when it runs low. All off by default. A pickup that respawns comes back where it was placed. [Monster](https://github.com/ViciousSquid/Fio/wiki/Monster)
- **Monsters carry things.** An inventory, off by default: weapons they pick up and switch between, keys that open doors, and anything else you name, given, taken and asked for by I/O. [Monster](https://github.com/ViciousSquid/Fio/wiki/Monster)
- **Your character** is one of them, chosen in Settings > Appearance, for each player. It replaces the glasses. Marine wears no backpack as a player; as a monster he does. [Settings Window](https://github.com/ViciousSquid/Fio/wiki/Settings-Window)
- **Loading:** the splash, and the panel shown while a map opens, say what is being loaded. A map's pictures and models are ready before it can be played. Turn that off in Settings > Editor > Cache to open very large maps at once.
- **Hollow** is on a brush's right-click menu too.
- **Tinted textures.** A brush's colour tints its textures. [Brushes](https://github.com/ViciousSquid/Fio/wiki/Basic-concept:--Brushes)
- **Every object has a UUID of its own, for good.** Nothing can change one, two objects can never share one, and a hand-written map with other text there is given real ones as it opens, its connections, visgroups and Logic Graph following.
- **I/O goes by UUID everywhere.** Two relays or two gates that share a name no longer disturb each other, a cut brush's pieces stay in its visgroup, a LogicState made by a LogicSpawner works, and generated levels have real UUIDs. On big maps, firing at a group and spawning are far quicker.
- **Colours** are picked the same way everywhere: a wide button of the colour, which opens the picker.
- **The console** shows each output's value, who set it off, and why an input did nothing. [Debug console](https://github.com/ViciousSquid/Fio/wiki/Debug-console)
- **macOS** has its menus along the top of the screen.
- **The window** says which map is open, with a `*` when it has unsaved changes, and comes back at the size and place you left it. [Docking, layouts and menus](https://github.com/ViciousSquid/Fio/wiki/Docking-Layouts-and-Menus)
- **Help > Keys** has a search box.
- **Pin the console** and it stays under the game in Play, with Properties beside it, live. [Debug console](https://github.com/ViciousSquid/Fio/wiki/Debug-console)
- **Procedural sky:** its clouds drift in Play, and so do their shadows. [HD Sky and Daylight](https://github.com/ViciousSquid/Fio/wiki/HD-Sky-and-Daylight)

## CHANGED

- Fio 4.0 is a clean break from 3.6: its tests compare it with nothing but itself. Old maps and save games still open.
- **Keys:** `F1` is kiosk mode, `F6` model collision, `F11` the next level of quality and `F12` the connection links. [Getting started](https://github.com/ViciousSquid/Fio/wiki/Getting-started--&-Basic-Navigation)
- **Full lighting:** a lamp behind a wall no longer draws thin bright lines along the grooves of its surface.
- The bottom bar's Fog box and `r_fogvolumetric` are gone: the look belongs to each fog brush.
- Kiosk mode uses Fio's own window; `r_nativekiosk` has no effect.

## NOT IN 4.0 YET

- Plugins of your own
- The Android player, which is still 3.6's

# Fio 3.6.0.0
> _December 2026_

 [A world is a program, and its objects have verbs.](https://github.com/ViciousSquid/Fio/wiki/Algebra-and-Verbs)

Fio 3.6.0.0 introduces a **second renderer**. Alongside Classic, the new **HD_High** renderer brings physically based shading, sky light that comes in through windows and doors, Forward+ lighting, shadows and post-processing. Both draw the same world from the same tables and can be swapped live. This release also carries a deep efficiency pass through both renderers, the logic thread and the editor, a long list of editor and simulation fixes, and harder map validation. The changes from the 3.5.2 updates are included.

Physics is now **Soma**, a rigid-body engine in the core of Fio. The world also gains **curves**, **clip and nodraw brushes** with simplified model collision, **several terrains per map** that blend into each other, **GUI faces** with their own editor, **gravity volumes**, working **elevators**, portals that monsters and physics objects use, and monsters that notice and investigate. Saving now keeps user data out of the install folder and leaves a backup behind.

The underlying philosophy remains unchanged: **the map is the program, the editor is the engine, and the world is executable without a compile or bake stage.**

## TWO RENDERERS: CLASSIC AND HD_HIGH

- **Classic and HD_High.** Two separate renderers, chosen with `[Renderer] renderer = Classic | HD_High` in settings.ini, in the Settings window or with `r_renderer`. They can be swapped live, with no restart. **Classic remains the default.**
- **Classic is locked.** Classic does not import HD_High or derive anything from it. Golden frames, shader sources and source digests (`tools/hd_golden.py`) hold it to exactly what it draws. HD_High is its own package, reached only through the renderer registry and contract.
- **Physically based shading.** HD_High shades brushes, models and heightfield terrain physically, with normal, height, roughness, metalness, ambient occlusion and emission maps.
- **Material companion maps.** `engine/material_maps.py` derives a normal+height map (`_n`) and a material map (`_m`) from any diffuse texture, deterministically and tileably, with per-texture settings in `<name>.mat.json`. Maps for the stock textures are supplied, and missing maps are generated on a worker thread and cached by content. **Tools > HD Readiness Report** lists where each texture in the open map gets its maps.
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

- **GUI faces.** A face painted with `tools/gui` becomes an interactive, glowing screen in the manner of Doom 3: text, buttons, images and lists that the player uses by aiming and pressing Use or Fire. Buttons fire outputs on the brush, and text and conditions read [LogicState](https://github.com/ViciousSquid/Fio/wiki/LogicState) stores. The GUI is stored on the brush, with no separate files.
- **GUI Editor.** Opened from the Surface Inspector's **Edit GUI...** button. It lays out elements on a canvas, with Properties and Elements as tabs, and **Apply** offers to reshape the brush to the GUI's proportions.

See [GUI Editor](https://github.com/ViciousSquid/Fio/wiki/GUI-Editor).

## DOORS, MOVERS AND ELEVATORS

- **MoveToPathNode.** A new mover input that sends it to a named PathNode and stops it there, for elevator floors.
- **Riding movers.** Use triggers in a mover's group are used where the mover has carried them, and decals can be attached to a mover (**Attach to Mover**, `parent_mover`) as lights and portals already could.
- **Doors give way.** A closing door that would enter the player opens again, and an opening one waits, instead of pushing the player through the floor.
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

## MONSTERS

- **Alerts.** Monsters notice gunfire, explosions, splashes, portal transits, bodies, deaths, near misses and other monsters' shouts, then stop, walk to the spot, look around and return. A yellow or red `!` or `?` over a monster shows what it is doing. Sound does not travel through walls.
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
- **Light budgets.** Low-power GPUs keep 48 lights and the Android player 32.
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
- **Toolbar Zoom.** The toolbar's icons swell under the cursor, as the macOS Dock does (Settings > Display > Toolbar Zoom, or the `ToolbarZoom` console command).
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

- **Elevator_Test.** A three-floor building with a working lift: call buttons, car buttons, shaft doors that close themselves and give way, and floor indicators.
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
- **Android player.** The strata-wall shader is built by the player's own GLES compiler.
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
* **NEW:** [`BigWorld`](https://github.com/ViciousSquid/Fio/tree/v2.2.0.1908/plugins/bigworld) Plugin for massive worlds; streams only the area around the player.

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
* **NEW:** [`Tidy`](https://github.com/ViciousSquid/Fio/tree/v2.2.0.1908/plugins/tidy) Plugin for building "put everything away" games
* **FIXED:** Improved package map discovery and ensured plugin metadata is not treated as playable maps.
* ****I/O System:****
  * **FIXED:** Added missing inputs/outputs in IO manager
  * **FIXED:** Console commands `fire` and `ent_fire` were broken
  * **FIXED:** `levelchanger.OnUse` was broken

---


### v2.0.1.0

* **NEW:** [Fio Player for Android](https://github.com/ViciousSquid/Fio/tree/v2.2.0.1908/player) - (under development)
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

* **NEW:** [LogicKeyValueStore](https://github.com/ViciousSquid/Fio/wiki/LogicState) (LogicState since 4.0) — persists up to 25 key/value pairs across map transitions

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
