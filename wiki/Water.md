> Applies to Fio 4.0.

# Water

A water brush is a brush the player swims in, drawn with moving waves, a tinted and refracted view of what lies under it, and reflections. Each water brush is either **high quality** (the default) or **cheap**. Both reflect the map's sky when it has one; water inside a [Reflection Probe](https://github.com/ViciousSquid/Fio/wiki/Reflection-Probe)'s radius reflects the probe's snapshot of the room instead.

| | |
| :--- | :--- |
| What makes a brush water | `is_water: true`, or `shader: "Water"`, or any face textured with a water texture |
| Make one | Select a brush → [Property editor](https://github.com/ViciousSquid/Fio/wiki/Property-editor) → **Shader: Water**. Its settings appear under **Water Properties**, filled with the defaults below |
| Worked examples | `maps/DevTest.json`, `maps/MonsterTest.json`, `maps/_SHOWCASE.json` (one water brush each) |

## Properties

| Key | Type | Default | Editor | Meaning |
| :--- | :--- | :--- | :--- | :--- |
| `water_high_quality` | bool | `true` | *High quality* checkbox | See *High quality and cheap*. This brush only. Switching it **on** also places a [Reflection Probe](https://github.com/ViciousSquid/Fio/wiki/Reflection-Probe) above the water; switching it **off** deletes that probe (see below) |
| `water_plane` | bool | `false` | *Draw top surface only* checkbox | Draw the top surface alone, for water whose sides are buried in the floor and walls. Off, the four sides are drawn too |
| `water_tint` | RGB 0–1 | `[0.0, 0.4, 0.6]` | *Water Tint* colour button | Colour of the body of water |
| `water_opacity` | float 0–1 | `0.5` | *Opacity* slider | How much the water's own colour covers the view through it |
| `water_distortion` | float 0–1 | `0.5` | *Warp Strength* slider | How much the waves warp the view through the water |
| `water_refraction` | float 1.00–2.50 | `1.333` | *Refraction* slider | Index of refraction: 1.00 air, 1.333 water, 1.50 glass |
| `water_roughness` | float 0–1 | `0.0` | *Roughness* slider | 0 is clear. Higher values blur the reflection of the world towards the sky |
| `water_wave_enabled` | bool | `true` | *Enable Waves* checkbox | Off leaves a gentle 1.2-unit ripple, not a dead-flat surface |
| `water_wave_height` | float 0–1 | `0.5` | *Wave Height* slider | Wave amplitude: `height × 30` units, never more than 30 units or 45 % of the brush's own height. Values above 2 (older maps) are read as percentages |
| `water_wave_spread` | float 0–1 | `1.0` | *Wave Spacing* slider | Left: tight, choppy water. Right: a broad, calm swell |
| `water_flow` | `N` / `S` / `E` / `W` | absent (still water) | **Direction** checkbox + direction list (in **Surface**) | The way the surface flows: north is +Z, east is +X. Waves, ripples, foam and caustics drift with it. Unticking **Direction** removes `water_flow` and `water_flow_speed` |
| `water_flow_speed` | float, units/s | `40` | **Flow Speed** slider (1–256) | How fast flowing water moves. Shown while **Direction** is ticked |
| `water_caustics` | `off` / `top` / `side` / `both` | absent (`off`) | **Caustics** list | Moving light the water casts in its Water Tint: `top` on what is above it (a ceiling, a bridge's underside) and its own bed; `side` out through its sides, on the walls beside it (water behind glass); `both`. **Off** removes the three caustic keys |
| `caustic_reach` | float, world units | `384` | **Caustic Reach** slider (16–4096) | How far the caustics reach from the water: full strength to half this, gone at it. Shown while caustics are on |
| `caustic_strength` | float 0–8 | `1.0` | **Caustic Strength** slider | How bright the caustics are; raise it for bright water in a dark room |
| `emissive` | bool | `false` | **Emissive** checkbox | The water glows in its Water Tint and lights its surroundings from its surface (lava, toxic waste, a lit pool) |
| `emissive_intensity`, `emissive_radius` | float | `1.0`, `256.0` | **Light Intensity** (0–100), **Light Radius** (0–100000) | The emitted light's intensity and reach. Shown while **Emissive** is ticked |
| `water_fresnel` | float 0–1 | `0.65` | set when the shader is chosen; not on the panel | How strongly the surface reflects, most at grazing angles. `water_reflectivity` is the older name, read when `water_fresnel` is absent |

## High quality and cheap

| | High quality | Cheap |
| :--- | :---: | :---: |
| Waves, refraction of what is under the surface, tint | ✓ | ✓ |
| The sky (or a [Reflection Probe](https://github.com/ViciousSquid/Fio/wiki/Reflection-Probe)'s snapshot) reflected | ✓ | ✓ |
| Depth-based colour: deeper water reads darker and more tinted | ✓ | |
| Shoreline foam where the water meets geometry | ✓ | |
| Caustics on what is under the surface | ✓ | |
| Caustics cast on the surroundings (`water_caustics`) | ✓ | ✓ |
| Reflections of the world — walls, props, monsters, the player | ✓ | |
| Fires and other effects above the water reflected | ✓ | |

High quality copies the frame's depth once per frame (when any high-quality water is drawn) and traces a reflection ray per pixel of the top surface; cheap water does neither. Quality is chosen per brush, so a map can mix both — a decorative fountain cheap, the main pool high quality.

Caustics cast on the surroundings are a light standing in the water, one per body of water (touching brushes count as one), so it lights every surface that faces it. They cast no shadows. Water with caustics off costs nothing for them.

### The probe that comes with High quality

Ticking *High quality* on a water brush that did not have it places a [Reflection Probe](https://github.com/ViciousSquid/Fio/wiki/Reflection-Probe) over the water: centred above the brush, 100 units (the standing player's collision hull height) above its top surface, its radius covering the brush (at least 512). The probe's `water_brush` property is the brush's `id`. Unticking it deletes that probe — only that one: a probe you placed yourself has no `water_brush` and is never touched. The flag and the probe are one undo step, and ticking it again never makes a second probe. The probe is an ordinary entity afterwards: move it or change its radius as you like.

Water whose *High quality* was already on (the default for new water) gets no probe until the box is switched off and on again; place one by hand where it is wanted (2D view right-click → **Reflection Probe**).

*New in 4.0:* the level of [quality](https://github.com/ViciousSquid/Fio/wiki/Renderer) has a say too. **Water quality** in **Settings > Advanced** is High at High and Ultra (each water as its map made it), Medium at Medium (none reflects what is on the screen) and Low at Low (nor does it bend what is behind it).

Two [console commands](https://github.com/ViciousSquid/Fio/wiki/Console-commands) override it for the session:

| Command | Effect |
| :--- | :--- |
| `r_waterquality cheap` (`waterquality`) | Every water brush is drawn cheap. `expensive` gives the choice back to each brush; no argument toggles |
| `reflections 0` | Screen-space reflections off — water and wet decals. `reflections 1` turns them back on |

## Touching water brushes

Box water brushes placed side by side, with their tops at the same height, join without a seam. *In 4.0* the whole body of touching water is one surface: waves, foam and height run through it, blending each brush's wave height, spacing and flow, also round L and T shapes and where several brushes meet at a corner. No shore foam is drawn between them and the walls between them are left out. Only axis-aligned, unrotated box water joins.

## Drops on the lens

When the player's eye leaves the water (surfacing from deep water, or standing up after crouching under), the camera lens is left covered in drops that run down and off it, leaving trails of beads; turning quickly pushes them back across the glass. Everything is gone within 6 seconds of surfacing. Waist-deep water with the eye above the surface keeps putting drops on the bottom half of the lens, each gone within 3 seconds. Shallow water, below the waist, leaves the lens dry.

## What the water reflects

For each pixel, in this order:

1. **The world** (high quality, top surface only). The reflected ray is traced through this frame's depth; where it lands on something on screen, that is what the water shows — live, so a door that opens or a monster walking past is reflected as it happens. Nothing is baked and nothing has to be placed.
2. **Everywhere else, the sky behind it:**
   1. inside a [Reflection Probe](https://github.com/ViciousSquid/Fio/wiki/Reflection-Probe)'s radius: the probe's snapshot of its surroundings;
   2. otherwise the map's sky image (see *The sky*);
   3. otherwise the built-in procedural sky.

The world reflection can show only what is on screen. Whatever is behind the camera, or above the top edge of the view, cannot be reflected, and the water shows the sky there instead. Outdoors that is what you expect. **Indoors, in a map with a sky, a pool can show sky where the ceiling should be** — place a [Reflection Probe](https://github.com/ViciousSquid/Fio/wiki/Reflection-Probe) in the room.

### Why Fio needs no cubemap above every pool

Source places `env_cubemap` entities so its compiler can photograph each spot (`buildcubemaps`), because shiny surfaces and cheap water there reflect the nearest photograph. Fio does not need one by default:

- **The sky needs no placement.** It is infinitely far away, so it looks the same from everywhere in the map; one sky image is right for all water. The texel each water vertex reflects is worked out per vertex, with the same mapping the sky pass uses (`panoramaUV`), so a pixel reads one texel with no trigonometry and the reflection lines up with the sky. Custom skies work the same way.
- **Nearby things come from the frame itself** (step 1 above), with no bake to go stale.

A probe covers the one case neither handles: water under a roof.

## The sky

The map's sky is the **Sky image** of the primary [Player Start](https://github.com/ViciousSquid/Fio/wiki/Player-Start) (`sky_image`): any equirectangular image (PNG, JPEG, WebP, …). Fio ships `assets/backgrounds/cloudy-sky-panorama.webp` and `assets/backgrounds/void-panorama-q80.webp`; a map without one shows the clear colour behind the world, and its water reflects the procedural sky.

The sky behind the world is drawn from a cube map made once when the image loads — a single texture read per pixel — with 64 to 2048 texels a side: **Settings > Advanced > Sky quality** (`[Renderer] sky_cubemap_size`). See [settings.ini Reference](https://github.com/ViciousSquid/Fio/wiki/settings.ini-Reference). It is drawn after the opaque world, depth-tested at the far plane, so pixels the world covers never shade it. The water reads the original image, not the cube.

## Performance

- High-quality box water does not shade the side-wall pixels its own top surface hides (39 % of the water's fragments looking down into DevTest's pool). They write alpha 0 rather than `discard`, so the water keeps early depth testing.
- Caustics and foam are worked out on the top surface only, where they show.
- The sky reflection, and a probe's, cost one texture read per pixel.
- Choose cheap for water the player never looks at closely; it skips the depth copy and the reflection trace.

## In the map file

From `maps/DevTest.json` (texture keys trimmed):

```json
{
  "id": "554437a8-e828-4992-8fed-993fcbb506fe",
  "pos": [0.0, 96.0, -360.0],
  "size": [768.0, 320.0, 208.0],
  "shader": "Water",
  "water_opacity": 0.5,
  "water_reflectivity": 0.5,
  "water_tint": [0.0, 0.4, 0.6],
  "water_wave_enabled": true,
  "water_wave_height": 0.6,
  "water_plane": false
}
```

Keys left out take the defaults in the table above; `water_high_quality` absent means on.

## Source

`passes/water.rs`, `water_joins.rs`, `water_caustics.rs` and `lens_water.rs` in `app/fio-app/src`.

## See also

[Reflection Probe](https://github.com/ViciousSquid/Fio/wiki/Reflection-Probe) · [Basic concept: Brushes](https://github.com/ViciousSquid/Fio/wiki/Basic-concept:--Brushes) · [Player Start](https://github.com/ViciousSquid/Fio/wiki/Player-Start) · [Renderer Technical overview](https://github.com/ViciousSquid/Fio/wiki/Renderer-Technical-overview) · [Console commands](https://github.com/ViciousSquid/Fio/wiki/Console-commands) · [Physics](https://github.com/ViciousSquid/Fio/wiki/Physics) · [HD_High Renderer](https://github.com/ViciousSquid/Fio/wiki/HD_High-Renderer)
