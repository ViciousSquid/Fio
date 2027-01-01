> Applies to Fio 4.0.

# Asset Browser

The **Asset Browser** is the dock under the 3D view where textures, models, maps and sounds are picked. It has four tabs: **Textures**, **Models**, **Maps** and **Audio**. **View > Asset Browser** shows or hides it.

*In 4.0* each tab's buttons stand in a narrow strip down the left edge of the dock, instead of a bar above the tiles; point at one for its name. Every tab except Maps has a **☰** button, left of the tabs, that opens a folder panel. It lists the tab's folders, then each `.fiopak` pack that holds files of the tab's kind, named after the pack, with its own folders under it. Fio's own [1970s pack](https://github.com/ViciousSquid/Fio/wiki/.fiopak-archive#theme-packs) is there as **theme_1970s**. Packs are read in place, never extracted.

***Bold italics*** mark what is in a pack: the pack's own name in the folder panel and in the lists of maps and sounds, and a tile's name. A texture in a pack has a thin orange border as well. Point at a tile or a row for the pack's file. Anything in plain letters is a file of its own.

**Each pack has a checkbox** in the folder panel, ticked to begin with. Untick it, and nothing in that pack is shown in the Asset Browser: not its textures, models or sounds, nor its maps in the Maps tab. Tick it to have them back. Right-click a pack for **Show only this**, which unticks every other pack (files of their own stay), and **Show all packs**. **editor_tools**, with Clip, NoDraw and the like, has no checkbox: it is always shown. Fio remembers the choice. Only the browser is affected: what is in the world already stays as it is.

**Thumbnail size** is Medium, Small or Smallest (the default). Choose it from **View > Thumbnail Size**. The choice is saved as `[AssetBrowser] thumbnail_size`.

## Textures

Click a texture to select it. The strip holds:

| Control | What it does |
| --- | --- |
| **Texture Lock** (a padlock) | On (shut, orange): textures go with their brush, and stretch as it is resized. Off (open): they stay where they are while the brush is moved or resized. See [Surface Inspector and Texturing](https://github.com/ViciousSquid/Fio/wiki/Surface-Inspector-and-Texturing#texture-lock) |
| **FACE** (a cube) | Turns Face Mode on and off (also **F**). In Face Mode, click a face in the 3D view to put the selected texture on it and open the Surface Inspector on that face. **Esc** leaves Face Mode |
| **FIT** (four arrows) | Fits the texture to the face, or to the selected brush's faces |
| **Tint** | Opens the colour picker for the selected brush. The brush takes the colour as you let go of the mouse. On a textured brush it tints the textures |
| **DECAL** | The Decal tool: the grid shows `textures/decals`; pick an image, then click a surface in the 3D view to place it. Click the button again to go back to the folder you were in ([Decals](https://github.com/ViciousSquid/Fio/wiki/Decals)) |

*New in 4.0:*

- **Middle-click** a face in the 3D view to pick it without Face Mode; the next texture you click goes on it.
- **Drag** a texture from its tile onto a face in the 3D view.

Shift, scale, rotation, Fit, Natural and Axial mapping, and texturing every face of a brush at once, are all in the Surface Inspector: see [Surface Inspector and Texturing](https://github.com/ViciousSquid/Fio/wiki/Surface-Inspector-and-Texturing).

<img src="https://github.com/user-attachments/assets/fd4ea706-55bb-4122-a020-b0554e5a3bc3" width="350">

- The top level of the tab leaves out the `decals`, `effects`, `cookies` and `terrain` folders: images the engine and its tools use, not brush textures. Each still shows when its folder is opened.
- The `tools` folder holds the tool textures (`tools/nodraw.jpg`, `tools/clip.jpg`, `tools/gui.png` and, *new in 4.0*, `tools/mirror.jpg`, which makes a face a [mirror](https://github.com/ViciousSquid/Fio/wiki/Mirrors)). A `nodraw` face is never drawn ([Autocaulk](https://github.com/ViciousSquid/Fio/wiki/Autocaulk) applies it to hidden faces); see [Collision and Tool Textures](https://github.com/ViciousSquid/Fio/wiki/Collision-and-Tool-Textures). The trigger and gravity textures are never listed: a brush gets them from its checkbox.
- An animated GIF plays when its tile is clicked and stops when it is clicked again.
- Texture folders dropped into `assets/textures` appear in the folder panel. A map's textures are loaded with the map, not all at start-up.

## Models

Browses the OBJ and GLB models in `assets/models`. Each tile is a shaded, textured render of the model; set `[AssetBrowser] WireframePreviews = True` in `settings.ini` for wireframe previews instead. A tile's border tells the file type: orange for GLB, green for OBJ.

Select a model and press **+** to add it as a model [Prop](https://github.com/ViciousSquid/Fio/wiki/Prop) just ahead of the editor camera. *In 4.0* a double-click does the same, and you can drag a model from its tile into a view. Models reached only through a Prop preset (the oil barrel and its variants) or used only by the engine are not listed.

A Z-up OBJ is turned Y-up when it loads; `# fio:up=y` (or `=z`) in the file overrides the guess.

<img src="https://github.com/user-attachments/assets/3ecabc99-2b3f-46ac-b06e-3d3ff670db81" width="350">

## Maps

Lists the maps in `maps/`, and *in 4.0* those in [packs](https://github.com/ViciousSquid/Fio/wiki/.fiopak-archive#theme-packs); double-click loads one. **Switch to package view**, above the list, shows your game packages ([`.fiopak`](https://github.com/ViciousSquid/Fio/wiki/.fiopak-archive)) instead: double-click plays one. **Switch to map view** goes back.

## Audio

Lists the sounds a [Speaker](https://github.com/ViciousSquid/Fio/wiki/Speaker) can play, as a list of name, length and a play button. The strip switches between **Sounds** (`assets/sounds`) and **Music** (`assets/music`); Speakers play only from those two folders.

- The play button previews the sound, and becomes a stop button while it plays.
- **Give to Speaker** sets the selected sound as the `sound_file` of every selected Speaker, as one undo step.
- **+** (*new in 4.0*) adds a new Speaker with the selected sound ahead of the editor camera.
- Sounds the engine plays by itself in normal gameplay (gunshots, splashes, pain cries) are not listed: a mapper does not place them.
