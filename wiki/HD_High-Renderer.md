> Applies to Fio 4.0.

# Full lighting (HD_High in 3.6)

3.6 had two renderers to choose from, Classic and HD_High. 4.0 has one, with a level of **Quality**: see [Renderer and Quality](https://github.com/ViciousSquid/Fio/wiki/Renderer). What HD_High did is now its **full lighting**, which Medium, High and Ultra have. Low has **simple lighting**. This page says how full lighting draws a picture.

It is a sun with shadows, sky light, [material maps](https://github.com/ViciousSquid/Fio/wiki/Material-Maps) and high-range colour. Each map sets its look on the primary PlayerStart: [HD Sky and Daylight](https://github.com/ViciousSquid/Fio/wiki/HD-Sky-and-Daylight).

To see it in the editor, **View > Display** has to be **Textured** and **View > HD preview** ticked. Play always has it.

## The frame

1. **Sun shadow map**, when the map has a sun. The casters that stand still go in a depth map of their own, redrawn only when one of them, the sun or the map size changes; movers, doors and models are drawn over a copy of it. The map is 2048 texels square. In a world larger than the shadow range it follows the view in steps of an eighth of its width.
2. **Sky light volume**, when the map has a sky: how much daylight reaches each part of the map, spreading sideways through windows and doors, down stairwells and under overhangs ([HD Sky and Daylight](https://github.com/ViciousSquid/Fio/wiki/HD-Sky-and-Daylight#sky-light-through-openings)).
3. The frame is drawn into a **floating-point target**: colour, the shading normal and roughness, depth and stencil.
4. **Opaque world**, physically shaded: albedo in linear light, GGX specular and energy-conserving diffuse, roughness, metalness, ambient occlusion and emission from the material maps, normal mapping and parallax (the tangent frame comes from screen-space derivatives, so no mesh needs tangents), the sun with its shadow and cloud shadows, sky light, the map's lamps with their shadow cube maps, then haze or fog. A **depth prepass** goes first while it pays: it switches on when the measured overdraw rises above 1.3 and off when it falls below 1.15.
5. **Light grid.** The world is divided into 32 × 32 cells over the floor plan, 4 layers high, each knowing which lamps reach it, so a pixel only tests its own cell's lamps. The cells belong to the world, not the view, so they change only when lamps do. *In 4.0* up to 512 lamps give light at once, and simple lighting uses the same grid.
6. **Ambient occlusion** from the depth buffer, and **reflections**: the frame itself where a reflected ray finds it, otherwise the nearest [Reflection Probe](https://github.com/ViciousSquid/Fio/wiki/Reflection-Probe), else the sky, else the map's ambient.
7. **Blended things** (sprites, particles, effects, water, glass, decals) over the result. These are not physically shaded: each keeps the colour it has in simple lighting, converted so that the tone curve brings it back.
8. **Finishing**: bloom (five levels, from a quarter of the frame's size), sun shafts when there is a sun, exposure, tone mapping (an extended Reinhard curve that passes the shadows straight through, so a dim map stays as dark as it was lit), colour grade (tint, saturation, contrast), vignette, film grain and FXAA.

Portal views are shaded inside the HD frame. Reflection probes are captured with the classic shading and read as pictures.

## Light, by kind of map

| Sky (`hd_sky`) | What lights the map |
|---|---|
| **None (indoor)**, the default without a sky image | The map's lamps and ambient, nothing else. A lamp's level is decoded like a colour, so light falls off across a room as simple lighting shows it. |
| **Panorama (the sky image)**, the default with a sky image | The sky image is drawn as the background, and is also the light: it is measured when it loads and lights what lies under open sky as daylight. The sun is off unless you switch it on and aim it (a panorama has no known sun). |
| **Procedural (sun, atmosphere, clouds)** | An analytic atmosphere under a moving cloud layer, with a sun on by default, cloud shadows and haze. |

A map with **distance fog** switched on is fogged by it, and the sky's haze is left out. Terrain under a sky is shaded like any surface; without a sky, and in the stylised terrain looks, it is drawn as in simple lighting.

### Exposure

The exposure follows the view. Indoors it is worked out from the lamps, held within a factor of 1.25 either way of the value at which a fully lit texture shows at its own brightness, so the map keeps its mood. Outdoors it comes from the sky's and the sun's light, clamped between 0.15 and 6.0. Between the two it blends by how open the view point is to the sky, measured by rays against the shadow casters' boxes every fourth frame and eased over about 0.9 seconds. Nothing is read back from the GPU. The map's **Exposure (EV)** (`hd_exposure`) is added on top, in stops.

## Settings and console commands

Every graphics setting is a slider in [Settings > Advanced](https://github.com/ViciousSquid/Fio/wiki/Settings-Window#advanced-tab).

| Setting or command | What it does |
|---|---|
| `r_quality [level]` | The level of quality (`[Renderer] quality`) |
| `r_parallax`, `r_lodbias` | The strength of the relief on every surface, and how soon textures soften with distance. *New in 4.0.* |
| **View > HD preview** | Whether the editor's 3D view is drawn in HD. |
| `reflections [on\|off\|1\|0\|toggle]` | Every screen-space reflection (water, wet decals) on or off. |
| `decalfade [distance]` | How far from the camera wet decals reflect; `0` turns decal reflections off. |
| `r_presentation [reset]` | Frame timings of the 3D view. |


## Known limits

- The normal and metallic-roughness *textures* inside GLB materials are not read; a model's base-colour texture gets generated maps instead. GLB roughness and metalness factors, and an MTL's `Pr`, `Pm` and `Ke`, are used.
- Decals are drawn by the classic decal program (colours preserved), without material maps of their own.
- A model's untextured groups take the default roughness and metalness.
- The block-mesh terrain and the grass are not physically shaded.
- A surface draws flat until its material maps have loaded; at most two textures' maps are uploaded a frame, so maps coming into view never stall the frame.

## Mirrors, fog and distance

*New in 4.0*, in simple and full lighting: [mirrors](https://github.com/ViciousSquid/Fio/wiki/Mirrors), the volumetric look of a [fog brush](https://github.com/ViciousSquid/Fio/wiki/Fog), distance fog on everything the view shows, and a cull distance that is a true distance. A mirror's picture is shaded as the frame is, but leaves out reflections of its own and ambient occlusion.

## Cost

Full lighting does more work for each pixel than simple lighting: a floating-point frame, the sun's shadow map, ambient occlusion, reflections and the finishing passes. If a machine struggles, choose a lower quality: [what each costs](https://github.com/ViciousSquid/Fio/wiki/Renderer#what-it-costs).

## Source

In `app/fio-app/src`: `quality.rs` (the levels), `hd.rs` (the numbers of its look), `hd_env.rs` (sun, sky, exposure), `skylight.rs`, `lightgrid.rs`, `hd_material*.rs`, and `hd_post.rs` with `hd_ao.rs`, `hd_ssr.rs` and `hd_bloom.rs` (the finishing).

Technical detail: [Renderer Technical overview](https://github.com/ViciousSquid/Fio/wiki/Renderer-Technical-overview), section 20. Changing the renderer: [Renderer Development Guide](https://github.com/ViciousSquid/Fio/wiki/Renderer-Development-Guide). All settings: [settings.ini Reference](https://github.com/ViciousSquid/Fio/wiki/settings.ini-Reference) and [Settings Window](https://github.com/ViciousSquid/Fio/wiki/Settings-Window).
