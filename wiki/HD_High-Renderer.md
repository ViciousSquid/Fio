> Applies to Fio 4.0.

# Advanced Renderer (HD_High)

*In 4.0* the renderer 3.6 called HD_High is called **Advanced**. A settings file that says `HD_High` still means it.

Fio has two renderers. **Classic** is the original one and the default. **Advanced** is a separate, physically based renderer: a sun with shadows, sky light, material maps and HDR post-processing. It draws everything Classic draws (brushes, models, sprites, effects, water, glass, fog, decals, terrain, portals) and changes how surfaces are lit and how the frame is finished.

What a map looks like under Advanced is set per map, on the primary PlayerStart: see [HD Sky and Daylight](https://github.com/ViciousSquid/Fio/wiki/HD-Sky-and-Daylight). Where each texture's normal and material maps come from: see [Material Maps](https://github.com/ViciousSquid/Fio/wiki/Material-Maps). Classic keeps the HD settings with the map and never reads them, so a map made for Advanced still opens and plays under Classic.

## Choosing a renderer

| Where | What it does |
|---|---|
| **Renderer** box on the bottom bar | Classic or Advanced. Changes at once and saves the choice as `[Renderer] renderer`. |
| **Settings > Advanced > Default renderer** | The same choice. |
| **F11** | The next renderer (`[Shortcuts] key_cycle_renderer`), in the editor or in Play. |
| `r_renderer [name]` (console) | With no name, lists the renderers. With one, swaps live, for this session only. User-only: map logic cannot run it. |

The swap happens while Fio runs; nothing needs a restart. With **Low-power Mode (reduced shaders)** on, Fio always draws with Classic, whatever the setting says.

## When the editor shows HD

Advanced draws an HD frame when all of these hold:

- the bottom bar's **Display** box is **Textured** (Wireframe, Solid Lit and Overlay are drawn with the classic shading Advanced still carries);
- the view is Play, or **View > HD preview** is on (it is on by default, and enabled only while the renderer is Advanced);
- the frame is not a reflection-probe capture.

Play is always drawn in HD. In Play only the Wireframe and Overlay display modes carry over from the editor; anything else is drawn as Textured.

## The frame

1. **Sun shadow map**, when the map has a sun. The casters that stand still go in a depth map of their own, redrawn only when one of them, the sun or the map size changes; movers, doors and models are drawn over a copy of it. The map is 2048 texels square. In a world larger than the shadow range it follows the view in steps of an eighth of its width.
2. **Sky light volume**, when the map has a sky: how much daylight reaches each part of the map, spreading sideways through windows and doors, down stairwells and under overhangs ([HD Sky and Daylight](https://github.com/ViciousSquid/Fio/wiki/HD-Sky-and-Daylight#sky-light-through-openings)).
3. The frame is drawn into a **floating-point target**: colour, the shading normal and roughness, depth and stencil.
4. **Opaque world**, physically shaded: albedo in linear light, GGX specular and energy-conserving diffuse, roughness, metalness, ambient occlusion and emission from the material maps, normal mapping and parallax (the tangent frame comes from screen-space derivatives, so no mesh needs tangents), the sun with its shadow and cloud shadows, sky light, the map's lamps with their shadow cube maps, then haze or fog. A **depth prepass** goes first while it pays: it switches on when the measured overdraw rises above 1.3 and off when it falls below 1.15.
5. **Light grid.** The world is divided into 32 × 32 cells over the floor plan, 4 layers high, each knowing which lamps reach it, so a pixel only tests its own cell's lamps. The cells belong to the world, not the view, so they change only when lamps do. *In 4.0* a cell may list all 128 lamps, and Classic uses the same grid.
6. **Ambient occlusion** from the depth buffer, and **reflections**: the frame itself where a reflected ray finds it, otherwise the nearest [Reflection Probe](https://github.com/ViciousSquid/Fio/wiki/Reflection-Probe), else the sky, else the map's ambient.
7. **Blended things** (sprites, particles, effects, water, glass, decals) over the result. These are not physically shaded: each keeps the colour it has in Classic, converted so that the tone curve brings it back.
8. **Finishing**: bloom (five levels, from a quarter of the frame's size), sun shafts when there is a sun, exposure, tone mapping (an extended Reinhard curve that passes the shadows straight through, so a dim map stays as dark as it was lit), colour grade (tint, saturation, contrast), vignette, film grain and FXAA.

Portal views are shaded inside the HD frame. Reflection probes are captured with the classic shading and read as pictures.

## Light, by kind of map

| Sky (`hd_sky`) | What lights the map |
|---|---|
| **None (indoor)**, the default without a sky image | The map's lamps and ambient, nothing else. A lamp's level is decoded like a colour, so light falls off across a room as Classic shows it. |
| **Panorama (the sky image)**, the default with a sky image | The sky image is drawn as the background, as in Classic, and is also the light: it is measured when it loads and lights what lies under open sky as daylight. The sun is off unless you switch it on and aim it (a panorama has no known sun). |
| **Procedural (sun, atmosphere, clouds)** | An analytic atmosphere under a moving cloud layer, with a sun on by default, cloud shadows and haze. |

A map with **distance fog** switched on is fogged by it, and the sky's haze is left out. Terrain under a sky is shaded like any surface; without a sky, and in the stylised terrain looks, it is drawn as Classic draws it.

### Exposure

The exposure follows the view. Indoors it is worked out from the lamps, held within a factor of 1.25 either way of the value at which a fully lit texture shows at its own brightness, so the map keeps its mood. Outdoors it comes from the sky's and the sun's light, clamped between 0.15 and 6.0. Between the two it blends by how open the view point is to the sky, measured by rays against the shadow casters' boxes every fourth frame and eased over about 0.9 seconds. Nothing is read back from the GPU. The map's **Exposure (EV)** (`hd_exposure`) is added on top, in stops.

## Settings and console commands

| Setting or command | Effect on Advanced |
|---|---|
| `[Renderer] renderer` | `Classic` (shipped) or `Advanced`; the bottom bar's Renderer box and Settings write it. Also accepts `HD_High` and `Forward`. |
| **Enable Dynamic Shadows** (`[Renderer] shadows_enabled`) | The lamps' shadow cube maps and the sun's shadow map. |
| `[Renderer] shadow_map_size` | Lamps' shadow cube maps, as in Classic. The sun's map size is fixed by Advanced (2048). |
| `[Renderer] anisotropy` | How sharp textures stay at a slant: 8x by default. *New in 4.0.* |
| `r_parallax`, `r_lodbias` | The strength of the relief on every surface, and how soon textures soften with distance. *New in 4.0.* |
| **View > HD preview** | Whether the editor's 3D view is drawn in HD. |
| `reflections [on\|off\|1\|0\|toggle]` | Every screen-space reflection (water, wet decals) on or off. |
| `decalfade [distance]` | How far from the camera wet decals reflect; `0` turns decal reflections off. |
| `r_renderer [name]` | List or swap renderers (above). |
| `r_presentation [reset]` | Frame timings of the 3D view. |

Advanced has one configuration, not quality tiers: the sun's shadow map size, the ambient-occlusion and reflection sample counts, and which effects are on. Everything else about the look is per map, in the **HD Sky** section.

## Known limits

- The normal and metallic-roughness *textures* inside GLB materials are not read; a model's base-colour texture gets generated maps instead. GLB roughness and metalness factors, and an MTL's `Pr`, `Pm` and `Ke`, are used.
- Decals are drawn by the classic decal program (colours preserved), without material maps of their own.
- A model's untextured groups take the default roughness and metalness.
- The block-mesh terrain and the grass are drawn as Classic draws them.
- A surface draws flat until its material maps have loaded; at most two textures' maps are uploaded a frame, so maps coming into view never stall the frame.

## Mirrors, fog and distance

*New in 4.0*, in both renderers: [mirrors](https://github.com/ViciousSquid/Fio/wiki/Mirrors), the volumetric look of a [fog brush](https://github.com/ViciousSquid/Fio/wiki/Fog), distance fog on everything the view shows, and a cull distance that is a true distance. A mirror's picture is shaded as the frame is, but leaves out reflections of its own and ambient occlusion.

## Cost

Advanced does more work per pixel than Classic: a floating-point frame, the sun's shadow map, ambient occlusion, reflections and the finishing passes. If a machine struggles, choose Classic; Low-power Mode does so by itself.

## Source

In `fio-rs/crates/fio-app/src`: `renderers.rs` (names), `hd.rs` (the numbers of its look), `hd_env.rs` (sun, sky, exposure), `skylight.rs`, `lightgrid.rs`, `hd_material*.rs`, and `hd_post.rs` with `hd_ao.rs`, `hd_ssr.rs` and `hd_bloom.rs` (the finishing).

Technical detail: [Renderer Technical overview](https://github.com/ViciousSquid/Fio/wiki/Renderer-Technical-overview), section 20. Writing or changing a renderer: [Renderer Development Guide](https://github.com/ViciousSquid/Fio/wiki/Renderer-Development-Guide). All settings: [settings.ini Reference](https://github.com/ViciousSquid/Fio/wiki/settings.ini-Reference) and [Settings Window](https://github.com/ViciousSquid/Fio/wiki/Settings-Window).
