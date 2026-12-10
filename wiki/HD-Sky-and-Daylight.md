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

## Sky cycle (time of day)

A map can let the time of day pass while it is played: its primary PlayerStart's `sky_cycle` property is a list of **keyframes**, each a moment of the day with its own sky panorama, HD look and lighting. In Play the map moves from each keyframe to the next, slowly and continuously, over `stage_seconds` of real time (210 by default: a new time of day every three and a half minutes), then holds at the last one, or goes round to the first again with `loop`. It runs only in Play, stops while the game is paused and is kept in a [save](https://github.com/ViciousSquid/Fio/wiki/Save-Games). Leaving Play puts every light back as authored. `maps/conference_room.json` goes from a bright day to the evening this way.

```json
"sky_cycle": {
  "stage_seconds": 210,
  "loop": false,
  "ease": "smooth",
  "keyframes": [
    {"name": "Day",
     "sky_image": "assets/backgrounds/city_day_panorama.webp",
     "hd": {"hd_tint": [246, 250, 255], "hd_exposure": 0.0, "hd_bloom": 0.10},
     "lights": [
       {"match": "Rooms/Conf_Daylight_*", "colour": [236, 243, 255], "intensity": 1.0},
       {"match": "Rooms/LED_Spill_*", "intensity": 1.0}]},
    {"name": "Evening",
     "sky_image": "assets/backgrounds/city_evening_panorama.webp",
     "seconds": 300,
     "hd": {"hd_tint": [214, 224, 255], "hd_exposure": -0.35, "hd_bloom": 0.32},
     "lights": [
       {"match": "Rooms/Conf_Daylight_*", "colour": [120, 140, 220], "intensity": 0.05},
       {"match": "Rooms/LED_Spill_*", "intensity": 2.2}]}
  ]
}
```

| Key | Default | Meaning |
| --- | --- | --- |
| `stage_seconds` | 210 | Real seconds from one keyframe to the next (at least 0.5). A keyframe's own `seconds` sets the change that follows it. |
| `loop` | `false` | After the last keyframe: hold there, or change back to the first and go round again. |
| `ease` | `"smooth"` | `"smooth"` eases each change in and out; `"linear"` is even. |
| `enabled` | `true` | `false` keeps the cycle with the map without running it. |
| keyframe `name` | | Shown by the `skycycle` console command and the editor. |
| keyframe `sky_image` | the one before | The panorama of this moment; a keyframe without one keeps the previous keyframe's (the first: the map's **Sky image**). |
| keyframe `hd` | | Any `hd_*` field above. Numbers and colours blend from keyframe to keyframe; a choice or a switch (`hd_sky`, `hd_sun`) changes half way. A field a keyframe leaves out has the map's own value there. |
| keyframe `classic` | none | `{"tint": [r, g, b], "strength": 0–1}`: Classic's grade for this moment. Classic multiplies its finished frame by the tint, `strength` of the way from white (1 by default), blending from keyframe to keyframe like the other values; a keyframe without one is untinted, and with no tint nothing extra is drawn, so the frame is exactly as before. HD_High ignores it (it has `hd`). |
| keyframe `lights` | | Entries `{"match": <name or pattern>, "colour": [r, g, b], "intensity": <multiplier>}` for the map's `light` and `light_volume` entities. `match` is an `fnmatch` pattern on the entity's name (case-sensitive; the first entry that matches is used). `colour` (0–255) replaces the light's colour, `intensity` multiplies its authored intensity. A light a keyframe does not match has its authored colour and intensity there. |

How it is drawn:

- **Both renderers** cross-fade the sky from one panorama to the next as the cycle moves (`set_background_blend`, `engine/renderer/core/sky_blend.py`). The coming panoramas are decoded on a worker thread and uploaded one a frame before they are needed, then held: nothing is loaded or uploaded again while a fade runs, and when it ends the held panorama becomes the sky.
- **Lights** change in both renderers: the cycle writes the matched lights' colour and intensity ten times a second (light volumes and lamps are lit live, nothing is baked).
- **Lights that follow a texture** (`colour_from_texture`, see [Light](https://github.com/ViciousSquid/Fio/wiki/Light#colour-from-a-texture)) keep their hue from the picture: for such a light the cycle's `colour` is the tint the picture's colour is multiplied by, and its `intensity` scales the light as for any other. The conference room's `Rooms/LED_Spill_*` lamps follow the LED wall this way, brightest in the evening.
- **HD_High** also blends the `hd` look (tint, saturation, contrast, exposure, bloom...) and lights the map from the panoramas as they blend: its environment map and sky light follow the fade. Its exposure is measured from the **first** keyframe's panorama for the whole cycle, so a darker evening sky makes a darker frame instead of being exposed back up to the day's; each keyframe's `hd_exposure` sets how much darker. Classic draws the panoramas and the lights and ignores `hd`; a keyframe's `classic` tint gives it a cheap grade of its own instead, one multiply over the finished frame (`engine/classic_tint_gl.py`), drawn only while a tint is set.

Editing: the primary PlayerStart's **Sky cycle** row shows the keyframes and the length of the cycle; **Edit...** opens the value as JSON, checked as you type (it cannot be stored while something is wrong), and **Clear** removes it. Making another start primary moves the cycle to it. In Play the `skycycle` console command previews it: `skycycle speed 60`, `skycycle stage 3`, `skycycle hold` (see [Console commands](https://github.com/ViciousSquid/Fio/wiki/Console-commands#rendering)). Panoramas a cycle names are listed by **Missing Files** and packed with the map like the sky image.

`tools/make_city_evening_panoramas.py` made the conference room's late-afternoon, golden-hour, dusk and evening panoramas from `assets/backgrounds/city_day_panorama.webp`: it separates the sky from the buildings, paints a new sky for each time, regrades the city, and lights windows, street lights and roof beacons as it gets dark. It is deterministic; run it again to remake them.

## How it works

- `engine/hd_graphics.py`: the fields (key, kind, default, label, range, which skies use it), how they are read from the PlayerStarts (`resolve_properties`, `sky_settings`) and how they reach the renderer (`apply`).
- `editor/hd_sky_panel.py`: the **HD Sky** section.
- `engine/renderer/hd_high/environment.py`: sun, sky, haze, exposure; `skylight.py`: the sky light volume.
- `engine/renderer/forward/renderer.py`: Classic's panorama (`set_background_image`, `_build_sky_cube`).
- `engine/sky_cycle.py`: the sky cycle (parsing, timing, blending, the Play runtime); `engine/renderer/core/sky_blend.py`: the panorama cross-fade both renderers share; `editor/sky_cycle_panel.py`: the **Sky cycle** row.

See also: [Material Maps](https://github.com/ViciousSquid/Fio/wiki/Material-Maps), [Renderer Technical overview](https://github.com/ViciousSquid/Fio/wiki/Renderer-Technical-overview), [settings.ini Reference](https://github.com/ViciousSquid/Fio/wiki/settings.ini-Reference).
