# Graphics settings, what they cost, and who sets them

Fio has one renderer. How much it draws, and how finely, is one table of 49
rows (`fio-app/src/graphics.rs`, `ROWS`), and four levels of quality that fill
it in (`quality.rs`): Low, Medium, High and Ultra. High is what the renderer
drew before there was a choice, bit for bit. Low is the least each row can be.

* **Who sets it** names what else has a say. *Row* is a slider of Settings >
  Advanced, kept as `[Renderer] key` in settings.ini; the other names are the
  map's own settings, console commands and constants in the code.
* **Live**: every row changes while Fio runs; none needs a restart.
* **Cost** is measured where the tables below have it, else reasoned (*r*).

## The tab

Settings > Advanced (`settings_advanced.rs`).

1. **A banner that never scrolls away**: the level of quality as a slider,
   **Detect**, **Reset**, and what Fio takes this computer for, and why
   (`machine.rs`). Where the card cannot draw full lighting the banner says so.
2. **Window mode**, and the window's size.
3. **Every row as a slider**, in six boxes (`Place`, `PLACES`), with texture
   memory, Dynamic shadows and V-Sync among them. The right end is always the
   most work (`Row::work`). An on/off row is a slider of two stops. Under the
   textures and the lights a line tells what the open map uses.

* A slider shows the value in effect, whoever chose it. Moved, it is the user's; a double click on it or its name gives it back
  to the level. A number of the file's own between two stops is shown between them, and kept.
* **Detect** sets the level to what suits this computer and gives every row back to it. **Reset** gives every row back and leaves
  the level. Both have shadows on, and neither saves before OK.
* What only full lighting has is dimmed while the view is lit simply. It can still be set.

## How a row works

* It stands at **Automatic** (no key, or `auto`), which is what the level has, or at what the user picked, which counts at every
  level.
* **The level** is `[Renderer] quality` = `auto`, `low`, `medium`, `high` or `ultra`; also View > Quality, `r_quality`, `--quality`
  for one run, and a game's menu. `auto` is what suits the machine: Low for low-power graphics (Intel's HD and UHD, small boards, no
  graphics card), Medium for built-in graphics Fio does not know, High for the rest. Ultra is never chosen by Fio.
* Of older files `lowpower_mode = True` is Low, and `renderer` is not read any more. `--renderer Classic` and `--renderer Advanced`
  still work for a run: they are `--lighting simple` and `--lighting full`.
* **Low is the least there is** (owner, 2026-12-28: "as low as possible, no hyperbole"). A test holds every row to its slider's left
  end there. It is also the least of the texture memory, 256 MB.
* **Fio switches shadows off nowhere.** Low has them hard-edged, 256 pixels wide, from the nearest lamp and not from the sun.
* **What a player needs is never left out** by distance or size: monsters, and what can be taken or carried (`Kind::keep`).
* **Lighting** is a row like the others: Simple (what was the renderer Classic) or Full (what was Advanced). Where the card cannot
  draw Full it is Simple, whatever stands there. How the two share the code: ARCHITECTURE.md.
* A row takes away or limits. A map's own strength of bloom, fog, grain or occlusion is never replaced, and a map without clouds
  gets none.
* The rows are read when the settings are read or saved, into one array of numbers (`Graphics`). No frame reads settings.
* What is off is given back at once: its textures are freed, its passes not recorded, its pipelines left out of those made ahead of
  need (`Row::shaders`, `gfx_start.rs`). One that is switched on later is made when first drawn with.

**To add a row**, add one entry to `rows!` in `graphics.rs` and read `graphics.get(Knob::Name)` where the feature is drawn. The
window, the file, Reset, Detect, `--bench-rows` and the tests take it from there. (An on/off row: also a line in `LESS`,
`tests/bench/graphics_rows/measure.py`.)

## The rows

| Setting | Key | Low | Medium | High | Ultra | Full lighting only | Who sets it | Cost |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| **Picture** | | | | | | | | |
| Lighting | `lighting` | Simple | Full | Full | Full |  | row; `--lighting` | the largest step of all but the render scale |
| Render scale | `render_scale` | 50% | 75% | 100% | 100% |  | row | every pixel's work, by the square |
| Sky quality | `sky_cubemap_size` | Lowest | Medium | High | Ultra |  | row (64 to 2048 in the file) | memory: 6 x n x n x 4 bytes |
| Frame rate limit | `frame_limit` | None | None | None | None |  | row; V-Sync beside it | none; saves power |
| Antialiasing | `antialiasing` | Off | Edge filter | Edge filter | 4 samples |  | row; console `antialiasing` (the same key); a map's command for its Play | the filter: one pass; samples: the opaque world's targets that many times (PARITY.md); not in the counts below |
| V-Sync | `[Display] vsync` | the user's | " | " | " | | the user alone; `r_vsync` | waits for the screen |
| **Shadows** | | | | | | | | |
| Dynamic shadows | `shadows_enabled` | On | On | On | On | | the user alone; `r_shadows` for the session, a map's command for its Play | all of the shadows' |
| Shadow quality | `shadow_map_size` | Low | Medium | High | Very High |  | light's own `shadow_map_size`; row (256 to 2048) | 24 n x n bytes a lamp, twice for one in whose light something moves; six faces when it moves |
| Shadowed lights | `shadow_lamps` | 1 | 2 | 2 | 2 |  | row; those whose light reaches into the picture first, and of them the nearest; two is the most there is (owner, 2026-12-28 and 30), the sun beside them | as above, a lamp |
| Sun shadows | `sun_shadows` | Off | On | On | On |  | row off; map `hd_shadow_strength` | 16 MB, twice while something moves; the casters that stand once, and what moves when it moves |
| Largest lamp shadow | `shadow_map_limit` | with Shadow quality | " | " | " |  | row | the largest is every lamp's layer size |
| Shadow edges | `shadow_edges` | with Shadow quality | " | " | " |  | row; softness: light's own `shadow_softness` | taps a pixel a lamp |
| Sun shadow size | `sun_shadow_size` | with Shadow quality | " | " | " |  | row | 4 n x n bytes |
| Cloud shadows | `cloud_shadows` | Off | On | On | On | yes | row; map `hd_cloud_shadows` | 2 reads a sunlit pixel (*r*) |
| Player shadows | `playershadows` | Off | Off | Off | Off |  | row; console `playershadows` | a box of pixels round each of the 12 nearest players and monsters within 1,800 units, every lamp near it |
| **Textures and surfaces** | | | | | | | | |
| Texture memory | `texture_memory` | 256 MB | by the machine | by the machine | by the machine | | row, in MB (DATA_LAYOUT.md, "The textures' memory") | the largest use of memory |
| Smallest texture | `texture_smallest` | 64 px | 256 px | 256 px | 256 px |  | row | what shrinking stops at |
| Anisotropy | `anisotropy` | 2x | 4x | 8x | 16x |  | row | texture reads at a slant |
| Surface depth | `parallax` | Off | Normal | Normal | Normal | yes | row; `r_parallax` (0 to 4); a map's command for its Play | up to 20 reads a near pixel |
| Surface relief | `material_maps` | Off | On | On | On | yes | row; textures' own maps, else generated | as much again as twice the textures |
| Texture sharpness | `lodbias` | Softest | Normal | Normal | Normal | yes | row; `r_lodbias` (-16 to 16) | memory read |
| **Distance and detail** | | | | | | | | |
| Object distance | `model_distance` | 25% | 100% | 100% | 100% |  | row; of `r_viewdistance` | triangles |
| Object detail | `model_detail` | 25% | 75% | 100% | 200% |  | row; the models' own coarser shapes (`passes/models.rs`) | triangles |
| Smallest object | `smallest_object` | 16 px | 1 px | All drawn | All drawn |  | row | triangles and draws of what is far off |
| Terrain detail | `terrain_detail` | 25% | 75% | 100% | 150% |  | row (`fio-sim` `Ground.less_detail`) | triangles |
| Screens drawn from | `gui_draw_distance` | 256 | 1024 | 1024 | 2048 |  | row | a baked picture a screen |
| Lights at once | `lights_at_once` | 32 | 512 | 512 | 512 |  | row; the nearest first; the card's own limit | a pixel pays only for lamps whose cell it is in |
| Grass | `grass` | Off | The near half | All | All |  | row; the terrain's own | blades; a view that never rests |
| Scorch marks | `decals` | Off | On | On | On |  | row; blood and what a map places are always drawn | their pixels |
| Bodies that stay | `bodies` | 100 | 250 | 250 | 250 |  | row; none with Corpses remain off | a sprite each |
| **Water, mirrors and reflections** | | | | | | | | |
| Water quality | `water_detail` | Low | Medium | High | High |  | row; console `waterquality`; brush `water_high_quality` | a copy of the picture; a march a pixel |
| Reflections | `reflections` | Low | Medium | High | Very High | yes | row | steps a shiny pixel |
| Mirror and portal size | `inner_view_scale` | 25% | 75% | 100% | 100% |  | row | every pixel of a mirror's or portal's view, by the square |
| Screen reflections | `screen_reflections` | Off | Off | On | On |  | row off; console `reflections`, map command | a chain of small copies; steps a shiny pixel |
| Reflection probes | `reflection_probes` | Off | On | On | On |  | row off; the map's probes | 0.5 MB each; six views, once |
| Mirrors | `mirrors` | Off | 4 | 8 | 8 |  | row; brush's own Fade Distance | the world once more, each |
| Water caustics | `water_caustics` | Off | On | On | On |  | row off; brush `water_caustics` | one lamp a water, its pattern worked out a pixel |
| Water ripples | `water_ripples` | Off | On | On | On |  | row off | 3 reads a pixel of water; its picture |
| Water on the lens | `lens_water` | Off | On | On | On |  | row off; Play | a pass and a copy while wet |
| Reflection probe size | `probe_size` | 32 | 128 | 128 | 256 |  | row | memory: 0.5 MB a probe at 128 |
| Water surface | `water_grid` | Coarse | Full | Full | Full |  | row | 8,192 triangles a water at 64 |
| **Light and effects** | | | | | | | | |
| Ambient occlusion | `ambient_occlusion` | Off | Coarse | Normal | Fine | yes | row; map `hd_ao` | 2 half-size passes |
| Bloom | `bloom` | Off | On | On | On | yes | row off; map `hd_bloom` | 9 small passes |
| Sun shafts | `sun_shafts` | Off | On | On | On | yes | row off; the sun on screen | 1 half-size pass |
| Light cookies | `light_cookies` | Off | On | On | On |  | row off; light's own `cookie_texture` | 1.3 MB a picture; one read a pixel |
| Fog volumes | `fog_volumes` | Off | Half the steps | Full | Full |  | row | 32 to 56 steps a pixel; 2 small 3D textures |
| Heat haze | `heat_haze` | Off | On | On | On |  | row off; effect's own `heat_haze` | a copy of the picture; all flyers' trails are one draw call, and those too far off to be seen none |
| Muzzle light | `muzzle_light` | Off | On | On | On |  | row off; nobody shoots; the place is lit already (by a lamp, or the sun shines near it) | up to three more lights without shadows while they shine; a look at the lamps and, once a place, for the sun per shot |
| Clouds | `clouds` | Off | On | On | On |  | row off; map `hd_clouds`, `hd_cloud_*` | one read a pixel of sky; 1.4 MB |
| Particles | `particles` | Off | All | All | All |  | row; effect's own rate | overdraw |
| Film grain | `film_grain` | Off | On | On | On | yes | row off; map `hd_grain` | one read a pixel (*r*) |
| Vignette | `vignette` | Off | On | On | On | yes | row off; map `hd_vignette` | arithmetic in the last pass (*r*) |
| Radiosity | `radiosity` | Off | as the map has it | as the map has it | as the map has it | yes | row, over the map's; console `radiosity`; the primary PlayerStart's `radiosity` | a thread's work when what stands still changes; one small texture, a read or more a pixel (*r*); not in the counts below |

What goes with Shadow quality, unless the file says otherwise:

| Shadow quality | A lamp's map | Lamps' own sizes, at most | Edges | The sun's map |
| --- | --- | --- | --- | --- |
| Low | 256 | 512 | hard | 1024 |
| Medium | 512 | 1024 | less soft | 1024 |
| High | 1024 | as the map says | soft | 2048 |
| Very High | 2048 | as the map says | soft | 4096 |

Medium water and "flat" fog use the look the map could have chosen for that brush.

## Features without a row

| Feature | Simple | Full | Who sets it | Cost | Live | Why no row |
| --- | --- | --- | --- | --- | --- | --- |
| View distance and distance fog | yes | yes | map, `r_viewdistance`, `r_fog*` | everything drawn (*r*) | yes | the author's look; Object distance is the user's part |
| Haze (aerial) | - | yes | map `hd_haze` | arithmetic a pixel (*r*) | yes | the author's look, no pass of its own |
| Exposure, tint, contrast | - | yes | map `hd_*` | arithmetic in the last pass (*r*) | yes | the author's look, nothing to gain |
| Sky light volume, openness | - | yes | constant (`skylight.rs`) | a thread's work when what stands still changes; one read a pixel (*r*) | - | without it rooms are lit as the open |
| Shadow faces a frame | yes | yes | only faces something moved in (`Drawn::follow`) | the casters in reach | yes | putting faces off would show stale shadows |
| Portal views | yes | yes | `portal_views::MAX_PORTALS`, one deep | the world once more, each | no | a game's rooms are seen through them |
| Glass | yes | yes | the brush | a copy of the picture | yes | without it one cannot see that there is a pane |
| Fires, explosions | yes | yes | the effect | overdraw | yes | the player must see them |
| Chunk culling | yes | yes | always on | one compute pass | - | off only costs (`occlusion_culling` in older files is Python's and is not read) |

## The levels' times

`--no-window --bench 20 --bench-size 1920x1080 --bench-rows quality`, 2026-12-28, a release build on an Apple M5, milliseconds a picture
(the fewer the faster).

| Map | Low | Medium | High | Ultra |
| --- | --- | --- | --- | --- |
| _SHOWCASE | 1.2 | 3.4 | 5.9 | 6.8 |
| CTF_Tunnel | 1.0 | 3.6 | 6.3 | 7.3 |

## Counts: what is off costs nothing

These counts and the times after them were taken on 2026-12-22 to 24, when the two ways of lighting were still two renderers with
an Automatic each. "Automatic" in them is what High has now, with the lighting named.

Read from outside Fio, by a Vulkan layer (`tests/bench/graphics_rows/count_layer.c`), on a map with something of
everything (`make_map.py`): passes and copies of one picture, images alive and their memory, pipelines made by
then. In brackets, against all Automatic. `python3 tests/bench/graphics_rows/measure.py target/debug/fio-app out.md`, which fails if a
checkbox of Features that is off leaves behind what it should not (`LESS`), or adds anything. Water ripples are counted by their picture; the vignette
has nothing to count: off, the last pass does not work it out.

**Simple lighting**

| Setting | passes | copies | images | image MB | pipelines |
| --- | --- | --- | --- | --- | --- |
| all Automatic | 76 | 6 | 83 | 564 | 130 |
| render_scale 50 | 76 | 6 | 83 | 560 (-4) | 130 |
| sky_cubemap_size 128 | 76 | 6 | 83 | 561 (-3) | 130 |
| shadows_enabled False | 76 | 6 | 83 | 372 (-192) | 130 |
| shadow_map_size 256 | 76 | 6 | 83 | 384 (-180) | 130 |
| shadow_map_limit 512 | 76 | 6 | 83 | 420 (-144) | 130 |
| shadow_lamps 1 | 76 | 6 | 83 | 468 (-96) | 130 |
| light_cookies False | 76 | 6 | 83 | 563 (-1) | 130 |
| screen_reflections False | 76 | 6 | 83 | 564 | 128 (-2) |
| mirrors 0 | 71 (-5) | 3 (-3) | 80 (-3) | 562 (-3) | 130 |
| reflection_probes False | 76 | 6 | 78 (-5) | 563 (-1) | 129 (-1) |
| clouds False | 76 | 6 | 83 | 563 (-1) | 128 (-2) |
| water_detail 0 | 74 (-2) | 4 (-2) | 83 | 564 | 130 |
| water_ripples False | 76 | 6 | 83 | 563 (-1) | 130 |
| fog_volumes 1 | 12 (-64) | 6 | 81 (-2) | 563 (-1) | 130 |
| fog_volumes 0 | 12 (-64) | 6 | 81 (-2) | 563 (-1) | 125 (-5) |
| heat_haze False | 74 (-2) | 4 (-2) | 83 | 564 | 126 (-4) |
| particles 0 | 76 | 6 | 83 | 564 | 128 (-2) |
| decals False | 74 (-2) | 4 (-2) | 82 (-1) | 554 (-11) | 120 (-10) |

No change in number: `anisotropy 16`, `anisotropy 2`, `shadow_edges 0`, `water_detail 1`, `water_caustics False`, `lens_water False`, `fog_volumes 2`, `model_distance 25`. (Those are work in each pixel, nothing in a picture like this one, or sizes the map outbids; the times below have them.)

**Full lighting**

| Setting | passes | copies | images | image MB | pipelines |
| --- | --- | --- | --- | --- | --- |
| all Automatic | 99 | 6 | 112 | 605 | 134 |
| render_scale 50 | 99 | 6 | 112 | 589 (-16) | 134 |
| sky_cubemap_size 128 | 99 | 6 | 112 | 602 (-3) | 134 |
| shadows_enabled False | 99 | 6 | 111 (-1) | 397 (-208) | 134 |
| shadow_map_size 256 | 99 | 6 | 112 | 413 (-192) | 134 |
| shadow_map_limit 512 | 99 | 6 | 112 | 461 (-144) | 134 |
| shadow_lamps 1 | 99 | 6 | 112 | 509 (-96) | 134 |
| sun_shadows False | 99 | 6 | 111 (-1) | 589 (-16) | 134 |
| light_cookies False | 99 | 6 | 112 | 603 (-1) | 134 |
| screen_reflections False | 93 (-6) | 6 | 112 | 603 (-1) | 132 (-2) |
| mirrors 0 | 93 (-6) | 3 (-3) | 96 (-16) | 594 (-11) | 134 |
| reflection_probes False | 99 | 6 | 105 (-7) | 603 (-1) | 133 (-1) |
| ambient_occlusion 0 | 97 (-2) | 6 | 112 | 604 (-1) | 132 (-2) |
| bloom False | 90 (-9) | 6 | 104 (-8) | 604 | 131 (-3) |
| sun_shafts False | 98 (-1) | 6 | 112 | 604 | 133 (-1) |
| clouds False | 99 | 6 | 112 | 603 (-1) | 132 (-2) |
| water_detail 0 | 97 (-2) | 4 (-2) | 112 | 605 | 134 |
| water_ripples False | 99 | 6 | 112 | 603 (-1) | 134 |
| fog_volumes 1 | 35 (-64) | 6 | 110 (-2) | 604 (-1) | 134 |
| fog_volumes 0 | 35 (-64) | 6 | 110 (-2) | 604 (-1) | 129 (-5) |
| heat_haze False | 97 (-2) | 4 (-2) | 112 | 605 | 130 (-4) |
| material_maps False | 99 | 6 | 111 (-1) | 599 (-5) | 134 |
| particles 0 | 99 | 6 | 112 | 605 | 132 (-2) |
| decals False | 97 (-2) | 4 (-2) | 111 (-1) | 594 (-11) | 124 (-10) |

No change in number: `anisotropy 16`, `anisotropy 2`, `film_grain False`, `shadow_edges 0`, `reflections 8`, `cloud_shadows False`, `water_detail 1`, `water_caustics False`, `vignette False`, `lens_water False`, `fog_volumes 2`, `parallax 0`, `lodbias 2`, `model_distance 25`. (Those are work in each pixel, nothing in a picture like this one, or sizes the map outbids; the times below have them.)

## Times

`fio-app --map all.json --bench 3 --bench-size 960x600 --bench-rows all`, one run at a time on an otherwise idle
machine: each value's best of three rounds. The rows were these but for the names and the four new switches; they were not timed anew when the tab was
laid out again: `reflections Off` is Screen reflections, `sun_shadow_size` Off is Sun shadows, `shadow_map_size` alone did not yet bring the edges.
**Measured on a software driver (Mesa llvmpipe, four processor cores), not on a real
graphics card** (for an Apple M5's figures see PERFORMANCE.md, "On a real graphics card"): there, what is work in each pixel weighs less and what is memory or passes weighs more. Differences under
about 10 % are noise here (single pictures of one value were up to 19 % apart); the frame rate limit's rows, which draw the same,
came out at up to 6 %, and simple lighting's bloom, which it does not have, at 9 %.

**From the player's start**

| Row | Value | Simple lighting | Full lighting |
| --- | --- | --- | --- |
| Automatic |  | 49.2 ms | 80.5 ms |
| render_scale | 50% | 16.6 ms (-66 %) | 28.4 ms (-65 %) |
| render_scale | 67% | 24.2 ms (-51 %) | 42.9 ms (-47 %) |
| render_scale | 75% | 29.8 ms (-39 %) | 47.9 ms (-40 %) |
| render_scale | 150% (finer) | 99.6 ms (+103 %) | 172.7 ms (+115 %) |
| render_scale | 200% (finest) | 175.1 ms (+256 %) | 289.7 ms (+260 %) |
| shadow_lamps | The nearest 1 | 33.8 ms (-31 %) | 81.4 ms (+1 %) |
| shadow_edges | Less soft | 28.3 ms (-42 %) | 81.5 ms (+1 %) |
| shadow_edges | Hard | 23.3 ms (-53 %) | 80.8 ms (+0 %) |
| reflections | Off | 45.6 ms (-7 %) | 58.9 ms (-27 %) |
| reflections | Long | 47.5 ms (-3 %) | 88.9 ms (+10 %) |
| mirrors | Off | 43.3 ms (-12 %) | 78.0 ms (-3 %) |
| bloom | Off | 45.0 ms (-9 %) | 79.5 ms (-1 %) |
| water_detail | Plain | 44.6 ms (-9 %) | 77.5 ms (-4 %) |
| material_maps | Off | 46.7 ms (-5 %) | 62.9 ms (-22 %) |
| decals | Off | 44.4 ms (-10 %) | 81.2 ms (+1 %) |
| shadows_enabled | Off | 21.2 ms (-57 %) | 75.0 ms (-7 %) |
| lowpower_mode (what Low was then) | On | 15.2 ms (-69 %) | 23.3 ms (-71 %) |

Within the noise from there: `frame_limit`, `anisotropy`, `sky_cubemap_size`, `film_grain`, `shadow_map_size`, `shadow_map_limit`, `sun_shadow_size`, `light_cookies`, `reflection_probes`, `ambient_occlusion`, `sun_shafts`, `clouds`, `cloud_shadows`, `water_caustics`, `fog_volumes`, `heat_haze`, `lens_water`, `parallax`, `lodbias`, `model_distance`, `grass`, `particles`; and the values of the rows above that are not listed.

**Looking through a volumetric fog**

| Row | Value | Simple lighting | Full lighting |
| --- | --- | --- | --- |
| Automatic |  | 84.7 ms | 135.6 ms |
| fog_volumes | Half the steps | 60.5 ms (-29 %) | 102.8 ms (-24 %) |
| fog_volumes | Flat | 36.2 ms (-57 %) | 74.2 ms (-45 %) |
| fog_volumes | Off | 35.2 ms (-59 %) | 74.4 ms (-45 %) |

**Looking down on water**

| Row | Value | Simple lighting | Full lighting |
| --- | --- | --- | --- |
| Automatic |  | 48.9 ms | 86.6 ms |
| reflections | Off | 44.6 ms (-9 %) | 61.6 ms (-29 %) |
| reflections | Short | 49.1 ms (+0 %) | 82.0 ms (-5 %) |
| reflections | Long | 48.9 ms (-0 %) | 89.6 ms (+3 %) |
| water_detail | Simple | 44.4 ms (-9 %) | 80.9 ms (-7 %) |
| water_detail | Plain | 42.5 ms (-13 %) | 79.3 ms (-8 %) |
| water_caustics | Off | 45.0 ms (-8 %) | 82.0 ms (-5 %) |

**Before a mirror**

| Row | Value | Simple lighting | Full lighting |
| --- | --- | --- | --- |
| Automatic |  | 53.1 ms | 84.1 ms |
| mirrors | Off | 45.8 ms (-14 %) | 77.6 ms (-8 %) |
| mirrors | 1 | 53.1 ms (-0 %) | 83.2 ms (-1 %) |
| mirrors | 2 | 53.5 ms (+1 %) | 86.2 ms (+3 %) |
| mirrors | 4 | 52.1 ms (-2 %) | 84.1 ms (+0 %) |

**Before a fire**

| Row | Value | Simple lighting | Full lighting |
| --- | --- | --- | --- |
| Automatic |  | 50.1 ms | 80.9 ms |
| heat_haze | Off | 50.6 ms (+1 %) | 81.0 ms (+0 %) |
| particles | Half | 50.0 ms (-0 %) | 81.0 ms (+0 %) |
| particles | A quarter | 50.5 ms (+1 %) | 80.9 ms (+0 %) |
| particles | Off | 49.9 ms (-0 %) | 84.4 ms (+4 %) |
