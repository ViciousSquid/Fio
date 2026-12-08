> Applies to Fio 3.6.0.0.

# Decals

A **Decal** is an image painted onto whatever surfaces its box meets: a wall, the floor under it and the corner between them, terrain and models, under water and glass. It can carry words (a sign, a floor number, a door plate), glow like a screen, mark a surface as wet, and ride a mover. Decals are entities saved with the map; blood and scorch marks use the same table and the same render pass.

| | |
| :--- | :--- |
| Class | `editor/things.py: Decal` |
| `type` in the map | `decal` |
| Place it | The **Decal tool**: the Asset Browser's **DECAL** button (Textures tab) |
| Images | `assets/textures/decals` (`.png`, `.jpg`, `.jpeg`) |
| Runtime table | `engine/decal_table.py: DecalTable` (placed decals are rows beside blood) |
| Text | `engine/decal_text.py` |
| Mover parenting | `engine/logic_parenting.py` |
| Input handlers | `editor/io_handlers.py` (`decal_*`) |
| 2D handles | `editor/decal_handles.py` |

## The Decal tool

The Decal tool works in the 3D view, the way terrain stamps do (`editor/decal_tool.py`).

| Action | Effect |
| :--- | :--- |
| **DECAL** button (Asset Browser, Textures tab) | Turns the tool on and shows `textures/decals`. Clicking it again goes back to the folder you were in |
| Left-click a surface | Places the image selected in the Asset Browser on the brush, terrain or model under the cursor, facing it. The new decal is selected |
| `Shift`+click a decal | Selects it (again to deselect; on nothing, clears the selection). Selected decals are drawn tinted |
| Press a selected decal and drag | Moves the selection across surfaces; the decal under the cursor turns to face each surface it crosses. One drag is one undo step |
| Arrow keys | Nudge the selection one grid step (`Shift`: five). On a floor along X/Z (`Up` is -Z), on a wall along it and up/down. A run of key repeats is one undo step |
| `Delete` / `Backspace` | Removes the selection |
| `Escape` | Clears the selection, then leaves the tool |

Choosing an image while the tool is on sets the size new decals get from the image's pixel size (a 512×64 banner is 512 by 64 units). The tool's **Decal** panel holds what new decals get, and changing a value also changes the selected decals:

| Panel field | Range | Property |
| :--- | :--- | :--- |
| **Width**, **Height** | 8–16384 units | `width`, `height` |
| **Keep aspect ratio** | on by default | Width and height change together, here and with the 2D handles |
| **Depth** | 4–1024 units | `depth` |
| **Rotation** | -360–360° | `roll` |
| **Opacity / wetness** | 0–1 | `opacity` |

In the 2D views a decal is marked with the DECAL button's icon (`assets/decal_button.png`). A selected decal shows its face outline with a handle on each edge of its width and height (only on the axes the view does not see end-on). Dragging a handle moves that edge and keeps the opposite one; it snaps to the grid, and with **Keep aspect ratio** the other side scales about the decal's centre line.

## Image, wet and text decals

What a decal is follows from its image, not from a setting:

* **Image decal**: any image. It tints the surface rather than covering it (mid grey leaves the surface alone), so the surface keeps its own light and shadow.
* **Wet decal**: an image with `wet` or `puddle` in its file name (any case). The image is a mask of where the surface is wet: darkened and reflecting the scene, faded out with distance. Scale one up over a whole floor with a solid mask (such as `wet_full.png`) to make all of it wet. The `reflections 0` console command turns the reflections off, with the other screen-space reflections. The Asset Browser marks wet decal images with a green accent.
* **Text decal**: any decal with `text`. The words are drawn over the image, centred; with no image (`texture` empty) the words are painted alone. Each different text (image, words, font, colour, size, offset and the box's proportions) becomes a layer of its own, drawn once when it first appears, never per frame. The text is drawn with Pillow, so a sign reads the same in the desktop renderer and the Android player.

Fonts are listed by name: Fio UI (the default), Fio UI Bold, Rushford Clean, O.K. Retro, Hornet Display and LCD AT&T Phone Time/Date, plus any other `.ttf` or `.otf` put in `assets/fonts`, under its own name. Words are Black or White; white lettering doubles the surface's brightness (white on a mid-tone wall, a lighter tone on a dark one).

## Properties

| Key | Type | Default | Editor | Meaning |
| :--- | :--- | :--- | :--- | :--- |
| `texture` | file name | the first decal image that is not blood or wet | Decal tool | Image in `assets/textures/decals`. Empty for text alone |
| `width`, `height` | float, units | `128.0`, `128.0` | spin boxes | Across the image, and up it |
| `depth` | float, units | `32.0` | spin box | Along the throw: how far into the surface the box reaches |
| `yaw` | degrees | `0.0` | | Direction it is thrown: 0 along +X, 90 along -Z |
| `pitch` | degrees | `-90.0` | | -90 straight down (a floor), 0 level (a wall) |
| `roll` | degrees | `0.0` | | The image's rotation about the throw |
| `mirrored` | bool | `false` | checkbox | Flip the image left to right |
| `opacity` | 0–1 | `1.0` | | How strongly it paints; for a wet decal, how wet |
| `tint` | `[r, g, b]`, 0–1 | `[1.0, 1.0, 1.0]` | **Tint** button | Multiplies the image. White leaves it as it is. A wet decal's tint colours the wet surface |
| `text` | string | `""` | **Text** | Words to paint. Type `\n` for a new line |
| `font` | name | `Fio UI` | **Font** list | Font for the words |
| `text_colour` | `Black` / `White` | `Black` | **Text Colour** | Colour of the words |
| `text_scale` | 0.1–1.0 | `1.0` | **Text Size** slider (10–100 %) | 1.0 fills as much of the box as the words can; smaller fits them inside an image |
| `text_offset_x`, `text_offset_y` | -0.5–0.5 | `0.0` | **Text Offset X / Y** sliders | Moves the words right and up by up to half the box, into a plate's panel |
| `emissive` | bool | `false` | **Emissive** | The decal glows: painted in its own colours whatever light falls on it, and its face emits light into the room in front of it (not onto the wall it is on), in the main colour of its image times its tint. Off, it is not a light and costs nothing |
| `emissive_intensity`, `emissive_radius` | float | `1.0`, `256.0` | **Light Intensity**, **Light Radius** | How bright the light is and how far it reaches, as a Light's. Read only while emissive |
| `parent_mover` | string | absent | **Attach to Mover** | A mover's name: in Play the decal rides it rigidly, slid with it and turned with its spin |
| `name`, `id`, `io_enabled` | | | | Common to all Things |

A map's old `decal_type` key is dropped on load: wet or image is the image's name.

## Inputs

A decal has no outputs.

| Input | Parameter | Effect |
| :--- | :--- | :--- |
| `SetText` | string | Paints these words (`\n` starts a new line) |
| `ClearText` | — | Removes the words |
| `SetFont` | font name, any case | Draws the words in this font |
| `SetTextColor` | `Black` / `White` | Colour of the words (any case; anything else is black) |
| `SetTint` | `r g b` (0–255 or 0–1) or `#rrggbb` | Tints the decal. Blank or anything unreadable is white (no tint) |
| `Hide` / `Show` / `ToggleVisibility` | — | Hides or shows the decal |

Inputs change the properties; the decal table redraws the row next tick. When Play stops the authored values come back with the rest of the world.

## Riding a mover

With **Attach to Mover** ticked, a decal's place and frame are fixed in its mover's own space at Play start, and each tick it is placed and turned with the mover (a sign on a lift's wall, a mark on a turning door). This happens in the logic tick before the cutscene update. `maps/Elevator_Test.json` puts glowing floor-number decals on the lift car's button panel this way, and changes the floor indicators above each door with `SetText`. See [Doors and Movers](https://github.com/ViciousSquid/Fio/wiki/Doors-and-Movers).

## In the map file

From `maps/Elevator_Test.json`:

```json
{
  "type": "decal",
  "pos": [0.0, 210.0, 189.0],
  "properties": {
    "type": "decal", "name": "F1_Indicator",
    "texture": "", "text": "1", "font": "Fio UI Bold", "text_colour": "White",
    "width": 60.0, "height": 26.0, "depth": 6.0, "yaw": -90.0, "pitch": 0.0,
    "emissive": true, "emissive_intensity": 0.4, "emissive_radius": 64.0
  },
  "io_connections": []
}
```

## See also

[Entities (Things)](https://github.com/ViciousSquid/Fio/wiki/Entities-(Things)) · [Asset Browser](https://github.com/ViciousSquid/Fio/wiki/Asset-Browser) · [Triggers & The I/O Logic System](https://github.com/ViciousSquid/Fio/wiki/Triggers-&-The-I-O-Logic-System) · [Material Maps](https://github.com/ViciousSquid/Fio/wiki/Material-Maps)
