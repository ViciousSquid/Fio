> Applies to Fio 3.6.0.0.

# Light Volumes and Cookies

Two ways to shape light beyond a plain point [Light](https://github.com/ViciousSquid/Fio/wiki/Light):

* A **Light Volume** lights exactly a box and nothing outside it, from a light source that can be anywhere. Use it to light a shaft from above without lighting the room beside it, or to light one side of a wall and stop at a doorway.
* A **light cookie** is an image a point Light projects onto everything around it, in every direction, like a lamp shade with a picture on it.

Both work in the classic renderer and in [HD_High](https://github.com/ViciousSquid/Fio/wiki/HD_High-Renderer).

## Light Volume

| | |
| :--- | :--- |
| Class | `editor/things.py: LightVolume` |
| `type` in the map | `light_volume` |
| Lighting | `engine/light_volumes.py`; the shaders' light hook (`LIGHT_VOLUME_GLSL` in `engine/shaders.py`) |
| 2D handles | `editor/light_volume_handles.py`; 3D view drawing `engine/view_light_volumes.py` |
| Make one | 2D view: right-click a selected brush → **Convert To:** → **Light Volume**, or tick **Light volume** in the brush's **Behaviours** |

A Light Volume is made from a brush. **Convert To → Light Volume** replaces the brush with a Light Volume filling its world box (an angled or turned brush included), its light source at the centre. The brush was only the sizing guide and is removed; one undo puts it back. A locked brush is refused.

It has no icon. In the 2D views it is its box with eight handles (four corners and the middle of each edge) and a marker for its light source. Dragging a handle moves those sides and keeps the opposite ones, as a brush's handles do; the light source stays where it is in the world while the box changes around it. Dragging the marker moves the source in the view's plane. Both snap while grid snap is on, and a whole drag is one undo step. No edge goes below 8 units. In the 3D view the box is dashed in the light's colour with a marker at the source; selected, the box is solid and a dotted line joins its centre to the source.

### How it lights

Light falls on each surface from the source: which way a surface faces it, and the shadows it casts, are the source's. How bright the light is depends only on where in the box the surface is. A surface leaning away from the source is dimmer, as from any lamp; raising the source lights a floor more evenly. The box is lit to its faces (a floor it rests on is inside it), and the light softens out over 16 units past them rather than stopping at a hard line. Two volumes set 16 units apart blend across the gap: one fades out as the other fades in, and together they light it as brightly as their insides, with no seam, in both renderers. So a long room or corridor can be tiled with flat volumes, each lit from above its own middle, for an even light.

The volume is a row of the frame's light list, like any Light, so it counts towards the same light budget. Its reach (the radius every light has) is the distance from the source to the box's farthest corner. A map without light volumes compiles none of their code into its shaders.

### Properties

| Key | Type | Default | Editor | Meaning |
| :--- | :--- | :--- | :--- | :--- |
| `volume_size` | `[x, y, z]`, units | `[256.0, 256.0, 256.0]` | **Volume Size** (X, Y, Z) | The box, centred on the entity's position. Each side at least 8 |
| `source_offset` | `[x, y, z]`, units | `[0.0, 0.0, 0.0]` | **Light Source** (X, Y, Z) | The light source relative to the box's centre. It may be outside the box |
| `falloff` | `round` / `flat` | `round` | **Falloff** | `round`: brightest at the centre, fading towards the corners (the middle of each face keeps about half), a point light stretched to the box. `flat`: even through the box |
| `colour` | `[r, g, b]`, 0–255 | `[255, 255, 255]` | | Light colour |
| `intensity` | float | `1.0` | **Intensity** | Brightness |
| `colour_from_texture`, `colour_region`, `colour_gain` | | absent | **Colour from texture**, **Texture region**, **Texture colour gain** | In Play, take the colour of a (usually animated) texture, frame by frame, in step with it on the brushes. As a Light's: see [Colour from a texture](https://github.com/ViciousSquid/Fio/wiki/Light#colour-from-a-texture) |
| `state` | `on` / `off` | `on` | **Enabled** checkbox | As a Light's |
| `casts_shadows` | bool | `false` | **Casts Shadows** | Depth cube-map shadows cast from the light source |
| `shadow_map_size` | int | `0` | **Shadow Map Size** (0 = **Default (settings)**) | As a Light's |
| `shadow_softness`, `shadow_bias` | float | `1.25`, `1.0` | **Shadow Softness**, **Shadow Bias** | As a Light's |
| `name`, `id`, `io_enabled` | | | | Common to all Things |

A Light Volume has no I/O inputs or outputs of its own.

```json
{
  "type": "light_volume",
  "pos": [0.0, 128.0, 0.0],
  "properties": {
    "type": "light_volume", "name": "LightVolume_1",
    "volume_size": [128.0, 256.0, 128.0], "source_offset": [0.0, 120.0, 0.0],
    "falloff": "round", "colour": [255, 255, 255], "intensity": 1.0,
    "state": "on", "casts_shadows": true
  }
}
```

## Light cookies

A point Light with **Project Image (Cookie)** ticked and a **Cookie Image** set projects that image's colours through 360 degrees (`engine/light_cookies.py`). The image is square and laid out as an octahedral direction map: every direction out of the light is one texel, so the picture stretches with distance as a projected picture does, and softens towards the light's radius.

Orientation (Y is up):

| Part of the image | Lands |
| :--- | :--- |
| Centre | Straight down: the floor under the light |
| Right (+u) | World +X |
| Top | World -Z |
| Edges | The walls, in a ring |
| Corners | Straight up: the ceiling, folded outwards |

So the floor under a light shows the picture the right way round in the editor's Top view.

| Key (on the Light) | Default | Editor | Meaning |
| :--- | :--- | :--- | :--- |
| `cookie_enabled` | `false` | **Project Image (Cookie)** | Turns the cookie on. Independent of **Casts Shadows** |
| `cookie_texture` | `""` | **Cookie Image** (**Browse...**, **Clear**) | A square `.png`, `.jpg`, `.jpeg`, `.bmp` or `.tga` inside the project's `assets` folder. Browse opens `assets/textures/cookies`, which ships `Galaxy.jpg`, `Galaxy2.jpeg`, `Spot.jpg`, `circuits.jpg` and `orientation_test.png` |
| `cookie_shadow_floor` | `0.15` | **Cookie Shadow Floor** (0–1) | With **Casts Shadows** on, how bright the image stays inside the light's own shadow: 0 erases it, 1 ignores the shadow. Other lights' shadows never affect it |

Without **Casts Shadows** a cookie light lights through walls, as any light without shadows does.

**Cost.** An ordinary light pays nothing. Each image is loaded once into one shared texture array (512×512 a layer on the desktop, 256×256 on low-power GPUs), up to 64 images; lights past that light without a cookie. There is no extra pass or draw call, and the shader samples the image only for a light that has one.

## See also

[Light](https://github.com/ViciousSquid/Fio/wiki/Light) · [Entities (Things)](https://github.com/ViciousSquid/Fio/wiki/Entities-(Things)) · [HD_High Renderer](https://github.com/ViciousSquid/Fio/wiki/HD_High-Renderer) · [Renderer Technical overview](https://github.com/ViciousSquid/Fio/wiki/Renderer-Technical-overview)
