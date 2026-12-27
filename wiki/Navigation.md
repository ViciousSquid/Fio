# Navigation

*New in 4.0.*

A monster walks straight at what it wants. **Navigation** shows it the way when the straight way is blocked: round walls, through doors and portals, and up in lifts.

Open it with **Tools > Navigation**, or the **Navigation** tab beside **Properties** and **Console**. A map without any navigation plays exactly as it always did.

## Start here

The first time, the tab offers three steps:

1. **Walk the map.** Press **Record**. Play starts, and Fio draws a mesh behind you as you walk where monsters should go. Or send a [**Scout**](#send-a-scout), or draw it yourself with **Add node**.
2. **Fill the gaps.** Fio points out doors and gaps you could link.
3. **Try it.** With **Test route**, click two places to see the way a monster would take.

Tick **Don't show this again** to stop it opening by itself. **?** in the tab's title opens it at any time.

**Shrink** and **Expand** change the tab's size. Fio remembers which you chose, and the size you drag it to.

## What you see

| | Colour | Points |
|---|---|---|
| Meshes | Each its own | Round |
| Patrols | Amber | Diamonds |
| Mover paths | Teal | Squares |
| Portal links | Purple, dashed | |
| Suggestions | Yellow | |
| Trouble | Red | |

They look the same in the 2D views, the 3D view and Play.

## Meshes

A mesh is made of **nodes** (places) joined by **links** (ways between them). There are two kinds:

- **Walkers**: everybody who goes on foot.
- **Flyers**: everybody who flies.

A map only gets the kinds it needs: those of the monsters in it, and those you ask for. Example: a map with zombies and no flyers gets **Walkers** alone. Each mesh has a name, a colour, the size of the body it is for, and who uses it.

Maps made before still open. A mesh called **Humans** is shown as **Walkers**. A mesh for **Small creatures** that has nodes goes on working, but no new ones can be made.

The bar over the 3D view has the tools: **Record**, **Select**, **Add node**, **Add link**, **Delete**, **Test route** and **Scout**. They work in the 2D and the 3D views, and every change can be undone. Drag a node to move it; drag the middle of a chosen link to bend it.

A link can be:

- a **walk**, one way or both;
- a **drop** off a ledge, one way;
- through a **door**. A locked one needs its key;
- a ride on a **mover**: a lift, a platform or a train ([Lifts](#lifts-and-other-movers));
- through a **portal**. It follows the pair of portals. Click its dashed bow in a 2D view to choose it.

A monster uses the mesh its body fits. To choose another, or none, use **Navigation** on the monster's **AI** tab.

A mesh is a way to stay near, not a rail. A monster with **Strays from its route** walks freely over open floor, and comes back to the mesh when it is lost or stuck. Multiplayer's bots do.

### Flyers

A flyer's node is a **bubble** of open air. It is as big as the space round it, and two bubbles are joined where a body fits from one to the other. So a high hall needs a few nodes and not a hundred, and a flyer uses all its height. Example: a flyer on its way through a hall cuts the corner, and does not fly from node to node. **Open air** in the tab says how big a node's bubble is.

## Send a scout

**Scout** makes a mesh for you. Somebody of the mesh's size goes wherever their body fits, from every Player Start, monster and pickup, and leaves nodes and links behind. **Stop scout** keeps what it has found so far. It is one step to undo, and what you had stays.

A scout:

- goes along a wall it meets, sideways, until it is past it;
- goes round furniture. It keeps clear of the box round each model that is solid and stays where it is. Props that can be pushed are not in the way: they may be somewhere else tomorrow;
- opens doors, and goes through portals and down ledges;
- finds the floors a lift goes to, by following the wires of its buttons;
- walks on walls and ceilings where a gravity volume makes them the floor.

### Watch it go

The nodes and links are there as soon as the scout is done, often in less than a second. Then Fio shows you the way it went, in the 3D and the 2D views: a man in a hazmat suit for walkers, a flying monster for flyers. Example: you see it cross the ground floor, step into the lift, and go up with it.

- A lift that the scout rides moves with it, along its real way. This is only a picture: nothing in your map changes, and the lift is back in its place afterwards.
- It takes 25 seconds or so at most. In a large map the scout goes faster, and you may see only a part of its way.
- It does not walk far back over ground you have seen. It goes on where new ground begins.
- You need not wait for it. Press **Stop scout** or Esc, press Play, or change something in the map, and it ends at once.

### What it did not reach

Fio shades the floors the scout did not get to in red, and lists them in **Suggestions** with the reason. Example: *Floor 2: no way up found*. Click one to go there. Mend it (a stair, a wider door, a wire for the lift) and send the scout again, or add nodes there yourself.

Roofs and the tops of walls inside the map are in one line at the end: mostly nobody is to get there. Floors outside the map, for example the upper side of the roof over a closed room, are not listed. In a map without a roof Fio cannot tell, and lists them all.

### Maps without a mesh

You can press Play on any map. If it has monsters and no mesh for them, Fio sends a scout by itself while you play. When it is done, the monsters use what it found, and the console says so. Example: open an old map, press Play, and a few seconds later its zombies come round the walls.

- Play never waits for it. Until the mesh is there, monsters go straight for where they want to be.
- A map with no monsters gets nothing.
- A saved game has the mesh in it.
- Of a very large map only the part round the players is scouted, or nothing. The console says which.
- To switch it off: **Scout > Scout maps in Play**.

Such a mesh is not as good as one you make, but you can edit it later.

### Scouted meshes

A mesh made only by a scout is marked **Scouted**. When walls, doors or lifts of the map have changed, the next Play makes it anew.

**Promote** makes it an ordinary mesh, which no scout replaces. It is in the tab when the mesh is chosen, and in the right-click menu of the mesh in the Scene Hierarchy. Changing the mesh by hand promotes it too. Example: the scouted mesh is good but for one door. Promote it, and put the door right yourself.

If the map changes after that, the tab says so. **Scout again** then makes a second mesh beside yours, to compare. Yours stays as it is, and monsters go on using it.

## Lifts and other movers

Fio reads each mover from the map: where it stops, what calls it, and where to stand to press that. It follows wires through relays, timers and gates.

- A platform that **runs by itself** is ridden by every monster that has a mesh: it waits, steps on, and gets off.
- A lift that **has to be called** is for monsters with **Calls lifts** ticked (**AI** tab of the [Monster](https://github.com/ViciousSquid/Fio/wiki/Monster)). They go to the button, press it, wait, step in, choose the floor, ride, and get off. It is off by default, and on for the bots of Multiplayer.

If the lift has a trigger brush inside (one that starts it when somebody steps in), tick **Monsters** on that trigger beside **Player**, and make it reach at least 96 units above the floor: a trigger feels a monster's middle, not its feet.

If somebody is in the lift already, a monster waits and does not call it away. If the lift does not come, it gives up after 25 seconds and looks for another way.

Select a lift's link to see its **floors** and what it is **called by**. *Nothing calls this lift* means that no button, trigger or timer in the map sends it there.

## Gravity volumes

In a [gravity volume](https://github.com/ViciousSquid/Fio/wiki/Gravity-Volumes) the floor may be a wall or the ceiling. Each node remembers which way gravity pulled where it was made. Monsters only use the nodes that are right at that moment, so a volume that a wire can turn needs nodes for each way. A scout makes them all.

**Gravity** in the bar chooses which way you look at. The nodes for that way are in front, and the others are faint. Example: choose **Up** to see the ceiling's nodes alone. Click a node to bring its way to the front, or choose **All**. The same menu shows a volume as it is once a wire has turned it.

## Suggestions

Fio looks over the map and points at each spot, with a button to put it right: a door or gap to link, a link that a wall now blocks, a place where monsters got stuck in the last Play, a patrol stop that can't be reached.

## Patrols and mover paths

The tab also lists the map's patrols and mover paths, and the same tools edit them. They are still [PathNodes](https://github.com/ViciousSquid/Fio/wiki/PathNodes) in the map, with their own UUIDs and connections. A patrol says *where* a monster goes; the mesh shows it the way when a leg is blocked.

## In Play

| Key | |
|---|---|
| `N` | Shows or hides the navigation |
| `[` and `]` | Steps through each mesh, the patrols, the mover paths, and all of them |

While you record, `F9` pauses, `F10` takes back the last stretch and `F11` drops a node; split screen and changing the renderer wait until you finish.

The console's `nav_show` does the same, and `nav_record` records as you walk ([Console commands](https://github.com/ViciousSquid/Fio/wiki/Console-commands)). They work in Play from the editor, not in a finished game.

## Connections

A wire can **Enable**, **Disable** or **Toggle** a node or a link: give its UUID as the target. The change lasts for that Play, and is kept in its saves.

## The file

A map's navigation is in `navigation/<map name>.json`, beside the project's own `maps`. It is saved with the map, and an exported `.fiopak` includes it. The most it can hold is in [Map format](https://github.com/ViciousSquid/Fio/wiki/Map-format-(.json)#what-a-file-may-be).

## Limits

- Platforms that never stop, and turntables, are not ridden.
- What a scout did not reach is not told of terrain, nor of walls and ceilings under a gravity volume.
- Stairs may be as steep as 45°. A monster steps up at most 18 units at a time, so a higher step stops it.
- On a ramp a monster stands on the slope itself.
- Monsters go through portals in slanted and turned walls, too.
- Monsters can't jump, so the recorder leaves a jump unlinked and says so. Give them another way: stairs, a lift or a portal.
- Eight monsters at most look for a new way in one tick. The others wait a tick.
- On a mesh of 2,000 nodes or more, monsters may take up to half a second to notice a door or link that was switched, and a little longer to find a long way.
