> Applies to Fio 3.6.0.0.

# HD Sky and Daylight

Each map sets its own sky and daylight for the [HD_High renderer](https://github.com/ViciousSquid/Fio/wiki/HD_High-Renderer): which sky lights it, where the sun is, the atmosphere, clouds and haze, and the finished look (exposure, bloom, grade). The settings live on the map's primary PlayerStart, in its **HD Sky** section, beside the **Sky image** row. Classic keeps them with the map and never reads them; it draws the sky image only.

Nothing here is saved in a save game: the look is part of the map.

## Where to find it

Select the primary PlayerStart and open its property page. The **HD Sky** section is there, expanded when the map has any HD sky value set. It shows only the fields the chosen sky uses, and the sun's fields only while **Sun** is ticked. Each colour field has a colour button and a **Default** button (**From atmosphere** for the sun's colour, which by default takes its colour from the atmosphere and shows "auto").

To see the result in the editor, choose HD_High in the bottom bar's **Renderer** box, keep **View > HD preview** on and the **Display** box on **Textured**. Play is always drawn in HD under HD_High.

## The three skies

| **Sky** (`hd_sky`) | What you get |
|---|---|
| **None (indoor)** (`none`) | No sky light and no sun. The map is lit by its lamps and ambient only. The default when the map has no sky image. |
| **Panorama (the sky image)** (`panorama`) | The PlayerStart's **Sky image** is the background, as in Classic, and also the daylight: it is measured when it loads and lights what lies under open sky. The sun is off by default, because a panorama has no known sun; tick **Sun** and aim it to match the picture. The default when the map has a sky image. A panorama sky without a sky image counts as None. |
| **Procedural (sun, atmosphere, clouds)** (`procedural`) | An analytic atmosphere (turbidity, Rayleigh and Mie scattering) under a moving cloud layer, with a sun on by default, cloud shadows on the ground and haze. No image is needed. |

Changing the sky also sets **Sun** to suit it (on for Procedural, off otherwise), unless you have set **Sun** yourself. With None the sun is always off.

## Every field

The property names are those stored in the map. Ranges are what the panel and the loader accept; a value outside the range is clamped, and a value that is not a number falls back to the default.

### Sun (Panorama and Procedural)

| Field | Property | Default | Range | Meaning |
|---|---|---|---|---|
| **Sun** | `hd_sun` | on for Procedural, off for Panorama | on/off | A directional sun with a shadow map. The other sun fields show only while it is on. |
| **Azimuth** | `hd_sun_azimuth` | 135 | 0–360 | Compass bearing in degrees: 0 is +Z, 90 is +X. |
| **Elevation** | `hd_sun_elevation` | 42 | 1–89.5 | Height above the horizon in degrees. |
| **Colour** | `hd_sun_color` | blank (from the atmosphere) | colour | The sunlight's colour. Blank takes it from the atmosphere. |
| **Intensity** | `hd_sun_intensity` | 3.4 | 0–10 | The sun's strength. A default lamp is a little under the default sun. |
| **Shadow strength** | `hd_shadow_strength` | 1.0 | 0–1 | How dark the sun's shadows are; 0 casts none. |

### Atmosphere (Procedural)

| Field | Property | Default | Range | Meaning |
|---|---|---|---|---|
| **Turbidity** | `hd_turbidity` | 3.5 | 1–20 | Haziness of the air; higher is milkier. |
| **Rayleigh** | `hd_rayleigh` | 1.4 | 0–4 | Strength of the scattering that makes the sky blue. |
| **Mie** | `hd_mie` | 0.005 | 0–0.1 | Strength of the scattering by haze and dust, the glow round the sun. |
| **Mie direction** | `hd_mie_g` | 0.8 | 0–0.999 | How strongly that glow is drawn towards the sun. |
| **Ground colour** | `hd_ground_color` | dark warm grey (linear 0.20, 0.19, 0.17) | colour | The ground's colour, for the light it bounces back up. |

### Clouds (Procedural)

| Field | Property | Default | Range | Meaning |
|---|---|---|---|---|
| **Cloud cover** | `hd_cloud_cover` | 0.42 | 0–1 | How much of the sky the clouds cover; 0 is clear. |
| **Cloud softness** | `hd_cloud_softness` | 0.22 | 0.01–1 | How soft the clouds' edges are. |
| **Wind X** | `hd_wind_x` | 26 | −200 to 200 | Cloud drift along X, world units a second. |
| **Wind Z** | `hd_wind_z` | 11 | −200 to 200 | Cloud drift along Z, world units a second. |
| **Cloud shadows** | `hd_cloud_shadows` | 0.55 | 0–1 | How dark the clouds' moving shadows are on the ground (needs the sun). |

### Haze (Panorama and Procedural)

| Field | Property | Default | Range | Meaning |
|---|---|---|---|---|
| **Haze density** | `hd_haze` | 0.00003 | 0–0.01 | Aerial perspective: extinction per world unit. A map with distance fog switched on uses its fog instead. |
| **Haze falloff** | `hd_haze_falloff` | 0.0008 | 0–0.05 | How fast the haze thins with height. |

### Look (every sky)

| Field | Property | Default | Range | Meaning |
|---|---|---|---|---|
| **Exposure (EV)** | `hd_exposure` | 0 | −4 to 4 | Exposure compensation in stops, on top of the exposure Fio works out from the map's sky and lights. |
| **Bloom** | `hd_bloom` | 0.10 | 0–1 | Strength of the glow round bright light. |
| **Ambient occlusion** | `hd_ao` | 1.0 | 0–2 | Strength of the darkening in corners and creases. |
| **Tint** | `hd_tint` | white | colour | White balance: a colour multiplied in before tone mapping. |
| **Saturation** | `hd_saturation` | 1.04 | 0–2 | Colour saturation; 1 is unchanged. |
| **Contrast** | `hd_contrast` | 1.05 | 0.5–2 | Contrast; 1 is unchanged. |
| **Vignette** | `hd_vignette` | 0.22 | 0–1 | Darkening towards the frame's corners. |
| **Film grain** | `hd_grain` | 0.012 | 0–0.2 | Strength of the grain. |

### How the values are stored

- A field left at its default is not stored: the map keeps only what its author set. Setting a field back to its default removes it.
- Colours are stored as `[r, g, b]` with each channel 0–255; `#rrggbb` is also read. Defaults that are given in linear light (the ground colour) are shown after gamma, as 0–255.
- The values belong to the primary PlayerStart, as the sky image does. When the map is read, the primary's value wins; a value left on another PlayerStart (by an older map) is still used if the primary has none; and the first edit moves every value onto the primary and clears the others.

## Sky light through openings

Under a Panorama or Procedural sky, HD_High works out how much daylight reaches each part of the map (`engine/renderer/hd_high/skylight.py`). The map's standing shadow casters (not movers and doors) are turned into a grid of cells. Every open cell with nothing above it gets the sky's full light, and the light then spreads from open cell to open cell: sideways through a window or a door, down a stairwell, under an overhang. It weakens with distance, to about a half in 150 units and a tenth in 500 (it falls to 1/e over 220 units), and never passes through a solid cell. A wall always makes at least one closed layer of cells, so daylight reaches a room only through its openings.

| Detail | Value |
|---|---|
| Cell size | 16, 24 or 32 units: the finest whose grid has at most 1,400,000 cells |
| Larger maps | a window 160 cells across and at most 48 high that follows the view in steps of 8 cells; outside it a point counts as under open sky |
| Open margin round the casters | 3 cells, so light can flow round a building |
| Spreading passes | at most 6; it stops early when a pass changes nothing |
| Rebuilt | when a standing caster changes; while you edit, at most every 0.25 seconds |

The sun is separate: it lights through its own shadow map, so direct sunlight through a window is sharp, and the sky light round it is soft. A map with no sky (None) has no sky light volume.

Tips:

- An opening narrower than a cell may close. Make windows meant to let daylight in at least 32 units wide.
- A dark interior under a sky usually means it has no opening to the sky, or the opening is far from where you look; add lamps, or raise **Exposure (EV)**.
- Indoors the exposure follows the lamps, so walking from outside into a room brightens the view gradually over about a second.

## Classic's panorama sky

Classic draws the sky from the same **Sky image** on the primary PlayerStart (`sky_image`), and nothing else:

- **Sky image** offers **None**, **Clouds** and **Space**, or **Browse...** for any 360-degree picture (png, jpg, jpeg, bmp, tga, tif, tiff, webp). A picked file is copied into `assets/backgrounds/` if it is not there already; **Clear** removes a custom one.
- The picture is an equirectangular panorama. When it loads, the renderer draws it once into a cube map of `[Renderer] sky_cubemap_size` texels a face (clamped to 64–2048; 384 when the setting is absent; the shipped `settings.ini` sets 512), and the sky pass reads that cube map. The panorama itself stays loaded, and water reflects it.
- The sky is drawn behind the opaque world, or first, over the whole frame, when the frame may draw portal views or in wireframe looks. It is not drawn inside a portal's view: the sky already on screen shows through.
- A network (UNC) path or a URL is refused. A file that cannot be found is reported once as missing ([Missing Files](https://github.com/ViciousSquid/Fio/wiki/Missing-Files)) and the map draws without a sky.

HD_High draws a panorama the same way, and under **Panorama** also lights the map with it.

## How it works

- `engine/hd_graphics.py`: the fields (key, kind, default, label, range, which skies use it), how they are read from the PlayerStarts (`resolve_properties`, `sky_settings`) and how they reach the renderer (`apply`).
- `editor/hd_sky_panel.py`: the **HD Sky** section.
- `engine/renderer/hd_high/environment.py`: sun, sky, haze, exposure; `skylight.py`: the sky light volume.
- `engine/renderer/forward/renderer.py`: Classic's panorama (`set_background_image`, `_build_sky_cube`).

See also: [Material Maps](https://github.com/ViciousSquid/Fio/wiki/Material-Maps), [Renderer Technical overview](https://github.com/ViciousSquid/Fio/wiki/Renderer-Technical-overview), [settings.ini Reference](https://github.com/ViciousSquid/Fio/wiki/settings.ini-Reference).
