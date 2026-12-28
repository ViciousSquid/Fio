# Procedural level generator

**Tools > Procedural Map Generator** puts a bar over the 3D view. It has two tabs:

- **Rooms** makes a single player map from rooms and corridors.
- **Multiplayer** makes an arena as a blockout, with several floors.

The generator only makes ordinary brushes and entities. Close it and you edit them like any others.

## Make an arena

1. Choose the settings.
2. Press **Roll**. A picture of the arena comes up. Your map is not touched.
3. Press **Accept** to build it, or **Roll again** for another.

| Setting | What it does | Example |
|---|---|---|
| Mode | **Free for All** is never symmetrical. **Capture the Flag** has the same half for each team, with a flag, starts and weapons. | Capture the Flag for a map like CTF_Tunnel |
| Size | How wide the arena may be. | Tiny for two to four players |
| Floors | How many floors, with ramps, bridges and galleries between them. | 2 |
| Open spaces / Tight corridors | Left makes big open rooms. Right makes more corridors. No way is less than 200 wide. | All the way right for a maze of corridors |
| Joins | **Doorways**, **Open** (the whole wall is left out) or both. | Open for one flowing space |
| Portals | Pairs of linked portals. | 1 |
| Look | Dev textures, 1970s office or Basement. | Blockout |

Each arena has starts, one Haste, weapons, ammo, health and lights. In a free for all, no two rocket launchers are in one area.

## Move the sections

While the **Multiplayer** tab is open, each section of the arena has a box round what it holds, in all four views.

| To | Do this |
|---|---|
| Move a section | Drag its box. It moves in steps of 512, a cell of Fio's spatial grid. |
| Move it a floor up or down | Hold Shift and drag in the 3D view, or drag in a side view |
| Turn it | Click it, then press `R` |
| Take it away | Click it, then press `Delete` |
| Let go without moving it | `Esc` |

- **Green** means it fits. **Red** means something is in the way, and it goes back where it was.
- Near an opening that matches one of its own, the section snaps to it. The box flashes and says **Snaps here**.
- Two sections join only where they meet. The rest of their walls stay as they are.
- Lights, pickups and brushes of your own inside a section go with it.
- In a Capture the Flag arena the other team's section moves too, so both halves stay the same.
- Each of these is one step for Undo.

The boxes belong to the arena you accepted. When you open another map, or open this one again later, it has no boxes: it is ordinary brushes and entities.

## Prefabs

**Prefabs** in the bar opens the library: atriums, halls, vaults, bays, middle sections, corners, stairs and corridors. Each has a picture, and most have variants.

1. Click a section to put the prefab beside it. With none chosen, Fio finds a place.
2. Choose the **variant**.
3. Press **Add**.

It is turned so that its opening meets a free one. A corner has two open sides, a middle section is open on all four, and a vault has none until you join it to something.
