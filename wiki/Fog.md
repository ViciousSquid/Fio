> Applies to Fio 4.0.

# Fog

Fio has two kinds of fog. A **fog brush** fills a place: a pit, a corridor, a whole world. **Distance fog** hides the far end of the view.

## Fog brushes

1. Select a brush.
2. In the [Property editor](https://github.com/ViciousSquid/Fio/wiki/Property-editor), **General** tab, set **Shader** to **Fog**.
3. Set it up on the **Fog** tab.

The brush is no longer solid: the player walks through it. A fog brush can be any convex shape, and one brush can hold a whole world.

| Setting | Key in the map | What it does |
|---|---|---|
| **Fog Colour** | `fog_color` | The colour of the fog |
| **Density** | `fog_density` | How thick it is. A new fog brush has 2 |
| **Opaque Distance** | `fog_distance` | *New in 4.0.* How far one sees into the fog, in units, whatever the brush's size. 0 works it out from Density and the size |
| **Appearance** | `fog_style` | *New in 4.0.* **Standard** or **Volumetric** |

### Appearance

| | Standard | Volumetric |
|---|---|---|
| Look | One flat colour, thicker the further you see through it | Drifts in patches, and thins towards the top |
| Lamps | Do not light it | Glow in it |
| Sun ([full lighting](https://github.com/ViciousSquid/Fio/wiki/Renderer#simple-and-full-lighting)) | Does not light it | Lights it, with shadows |

Maps made in 3.6 show as Standard. *In 4.0* that look is plainer than 3.6's hazy noise, and `fog_noise_scale` is no longer read. Lamps do not cast shadows in the fog, and [light volumes](https://github.com/ViciousSquid/Fio/wiki/Light-Volumes-and-Cookies) do not light it.

Without an Opaque Distance, the fog is opaque after 3 × the side of a cube of the same volume ÷ Density. A 400-unit cube at Density 2 is opaque after 600 units.

## Distance fog

Distance fog thickens towards the edge of the view, so the world does not end in a hard line. It works at every level of quality, in the editor and in Play. *In 4.0* it also covers GUI screens and fog brushes in the distance.

| Where | What |
|---|---|
| **Cull Dist** on the bottom bar | How far one sees: 500 to 20000 units, in steps of 250 |
| `r_viewdistance` in the [console](https://github.com/ViciousSquid/Fio/wiki/Console-commands) | The same setting |
| `r_distancefog`, `r_fogdistance`, `r_fogdensity`, `r_fogcolor` | The fog itself |

*In 4.0* the cull distance is a true distance, the same in every direction, and nothing past it is drawn, in the editor or in Play. In Play on a [Big World](https://github.com/ViciousSquid/Fio/wiki/BigWorld-Plugin) map the activation radius limits it.

## Source

In `app/fio-app/src`: `fog_volume.rs` and `passes/fog_volumes.rs` (fog brushes), `view_distance.rs` and `cull.rs` (distance).
