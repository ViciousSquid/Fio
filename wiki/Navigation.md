# Navigation

*New in 4.0.*

A monster walks straight at what it wants. **Navigation** shows it the way when the straight way is blocked: round walls, through doors and portals, and up in lifts.

Open it with **Tools > Navigation**, or the **Navigation** tab beside **Properties** and **Console**. A map without any navigation plays exactly as it always did.

## Start here

The first time, the tab offers three steps:

1. **Walk the map.** Press **Record**. Play starts, and Fio draws a mesh behind you as you walk where monsters should go. Or draw it yourself with **Add node**.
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

A mesh is made of **nodes** (places) joined by **links** (ways between them). A map starts with three: **People**, **Small creatures** and **Flyers**. Each has a name, a colour, the size of the body it is for, and who uses it.

The bar over the 3D view has the tools: **Record**, **Select**, **Add node**, **Add link**, **Delete** and **Test route**. They work in the 2D and the 3D views, and every change can be undone. Drag a node to move it; drag the middle of a chosen link to bend it.

A link can be:

- a **walk**, one way or both;
- a **drop** off a ledge, one way;
- through a **door**. A locked one needs its key;
- a ride on a **mover**: a lift, a platform or a train. The monster waits for it, rides, and gets off;
- through a **portal**. It follows the pair of portals. Click its dashed bow in a 2D view to choose it.

A monster uses the mesh its body fits. To choose another, or none, use **Navigation** on the monster's **AI** tab.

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

- Under a gravity volume monsters go as they did before, without the mesh.
- Monsters can't jump, so the recorder leaves a jump unlinked and says so. Give them another way: stairs, a lift or a portal.
- Eight monsters at most look for a new way in one tick. The others wait a tick.
- On a mesh of 2,000 nodes or more, monsters may take up to half a second to notice a door or link that was switched, and a little longer to find a long way.
