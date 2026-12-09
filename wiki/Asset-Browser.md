> Applies to Fio 3.6.0.0.

# Asset Browser

The **Asset Browser** (`editor/asset_browser.py`) is the dock under the 3D view where textures, models, maps and sounds are picked. It has four tabs: **Textures**, **Models**, **Maps** and **Audio**. **View > Asset Browser** shows or hides it.

Every tab except Maps has a **☰** button that opens a folder panel on the left. It lists the tab's folders, then each `.fiopak` pack that holds files of the tab's kind, named after the pack, with its own folders under it. Packs are read in place, never extracted.

**Thumbnail size** is Medium, Small or Smallest (the default). Choose it by right-clicking blank space between the tiles, or from **View > Thumbnail Size**. The choice is saved as `[AssetBrowser] thumbnail_size`.

## Textures

Click a texture to select it. The bar above the tiles holds:

| Control | What it does |
| --- | --- |
| **FACE** | Turns Face Mode on and off. In Face Mode, click a face in the 3D view to put the selected texture on it and open the Surface Inspector on that face; drag a face to move its plane (Ctrl-drag shears it). **Esc** leaves Face Mode |
| **INSPECT** | Opens or closes the Surface Inspector (also **T**) |
| Tint button | Tints the selected brush |
| Decal button | The Decal tool: the grid shows `textures/decals`; pick an image, then click a surface in the 3D view to place it. Click the button again to go back to the folder you were in ([Decals](https://github.com/ViciousSquid/Fio/wiki/Decals)) |

Right-click the empty space beside the Tint and Decal buttons to make them small or large.

Shift, scale, rotation, Fit, Natural and Axial mapping, and texturing every face of a brush at once, are all in the Surface Inspector: see [Surface Inspector and Texturing](https://github.com/ViciousSquid/Fio/wiki/Surface-Inspector-and-Texturing).

<img src="https://github.com/user-attachments/assets/fd4ea706-55bb-4122-a020-b0554e5a3bc3" width="350">

- The top level of the tab leaves out the `decals`, `effects`, `cookies` and `terrain` folders: images the engine and its tools use, not brush textures. Each still shows when its folder is opened.
- The `tools` folder holds the tool textures (`tools/nodraw.jpg`, `tools/clip.jpg`, `tools/gui.png`). A `nodraw` face is never drawn ([Autocaulk](https://github.com/ViciousSquid/Fio/wiki/Autocaulk) applies it to hidden faces); see [Collision and Tool Textures](https://github.com/ViciousSquid/Fio/wiki/Collision-and-Tool-Textures). The trigger and gravity textures are never listed: a brush gets them from its checkbox.
- An animated GIF plays when its tile is clicked and stops when it is clicked again.
- Texture folders dropped into `assets/textures` appear in the folder panel. A map's textures are loaded with the map, not all at start-up.

## Models

Browses the OBJ and GLB models in `assets/models`. Each tile is a shaded, textured render of the model; set `[AssetBrowser] WireframePreviews = True` in `settings.ini` for wireframe previews instead. A tile's border tells the file type: orange for GLB, green for OBJ.

Select a model and press **Add to Scene** to add it as a model [Prop](https://github.com/ViciousSquid/Fio/wiki/Prop) just ahead of the editor camera. Models reached only through a Prop preset (the oil barrel and its variants) or used only by the engine are not listed.

A Z-up OBJ is turned Y-up when it loads; `# fio:up=y` (or `=z`) in the file overrides the guess.

A model made in other units says how big it is: `# fio:scale=0.5556` in an OBJ (a model made in centimetres: the player is 100 units, 1.8 m), or `"asset": {"extras": {"fio_scale": 0.5556}}` in a GLB. It loads at that size everywhere, drawn, collided and framed for GUIs, and its file keeps the coordinates it was modelled in. Every model in the shipped packs carries one, set in `tools/make_office_pack.py` (`SCALES`).

<img src="https://github.com/user-attachments/assets/3ecabc99-2b3f-46ac-b06e-3d3ff670db81" width="350">

## Maps

Lists the maps in `maps/`; double-click loads one. Click the **Showing:** link to switch the tab to **Packages**, where double-click plays a [`.fiopak`](https://github.com/ViciousSquid/Fio/wiki/.fiopak-archive).

## Audio

Lists the sounds a [Speaker](https://github.com/ViciousSquid/Fio/wiki/Speaker) can play, as a list of name, length and a play button. Click the **Showing:** link to switch between **Sounds** (`assets/sounds`) and **Music** (`assets/music`); Speakers play only from those two folders.

- The play button previews the sound, and becomes a stop button while it plays.
- **Give to Speaker** sets the selected sound as the `sound_file` of every selected Speaker, as one undo step. Double-clicking a sound does the same.
- Sounds the engine plays by itself in normal gameplay (gunshots, splashes, pain cries) are not listed: a mapper does not place them.
