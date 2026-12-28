# Graphics features, what they cost, and who sets them

Every feature and cost knob of the two renderers, and the rows of
Settings > Advanced (`fio-app/src/graphics.rs`, the table `ROWS`).

* **Who sets it today** names every place a value comes from, the strongest
  first. *Row* is a row of Settings > Advanced, kept as `[Renderer] key` in
  settings.ini; the other names are the map's own settings, console commands
  and constants in the code.
* **Live**: whether it can change while Fio runs. Every row can: none needs a
  restart.
* **Cost** is measured where the tables below have it, else reasoned (*r*).
* C is Classic, A is Advanced.

## The tab

1. **The renderer**, in a dark banner over the pane's whole width. Where the card cannot run Advanced
   (`renderers::advanced_here`) the banner says so and it cannot be picked.
2. What the tab had before the table: Texture Filtering, V-Sync, Window Mode, Renderer Performance.
3. **Quality**: drop-downs, two to a row. Closed, a box shows the value in effect alone; its list begins with "Automatic". Texture memory is the first of them, with a line of what the
   open map uses (`texture_budget.rs`; DATA_LAYOUT.md, "The textures' memory").
4. **Features**: checkboxes, three to a row, ticked as things are, whoever chose it.
5. **Reset All**: every row, shown or not, those of the file alone, Anisotropy, texture memory and Low-power Mode; and
   shadows on. The renderer stays as it is.

A row the renderer in the banner does not have is not shown, and what was set for it is kept.

## How a row works

* It stands at **Automatic** (no key, or `auto`) or at what the user picked.
* Automatic is Advanced's full quality on every machine. In Classic it is less on a low-power one. Full is always what Fio drew
  before there was a choice, bit for bit.
* What is picked by hand counts on every machine, in both directions.
* A row takes away or limits. A map's own strength of bloom, fog, grain or occlusion is never replaced, and a map without clouds
  gets none.
* A checkbox stands for a row that may have steps between (fog volumes: flat, half the steps, full): ticked by hand is the full
  value, unticked is 0, and the steps may be written in the file.
* Low-power Mode shows what `machine::low_power()` says until it is clicked. It chooses Classic's second column of Automatics,
  nothing else.
* Fio switches shadows off nowhere. No Automatic comes to "no shadow", and low power takes shadows from no lamp: its maps are
  smaller, its edges cheaper.
* The rows are read when the settings are read or saved (`Graphics::read`), into one array of numbers for each renderer. No frame
  reads settings; a switch of the renderer takes the other array.
* What is off is given back at once: its textures are freed, its passes not recorded, its pipelines left out of those made ahead of
  need (`Row::shaders`, `gfx_start.rs`). One that is switched on later is made when first drawn with.

**To add a row**, add one entry to `rows!` in `graphics.rs` and read `graphics.get(Knob::Name)` where the feature is drawn. The
window, the file, the reset button, `--bench-rows` and the tests take it from there. (A checkbox: also a line in `LESS`,
`tests/bench/graphics_rows/measure.py`.)

## The rows

| Row | Key | C | A | Automatic | Automatic, Classic on low power | Who sets it | Cost |
| --- | --- | --- | --- | --- | --- | --- | --- |
| **Above the groups** | | | | | | | |
| Anisotropy | `anisotropy` | to 4x | to 16x | 2x / 8x | 2x | row | texture reads at a slant |
| Enable Dynamic Shadows | `shadows_enabled` | yes | yes | on | on | the user's checkbox; `r_shadows` for the session, a map's command for its Play | all of the shadows' |
| **Quality** | | | | | | | |
| Texture memory | `texture_memory` | yes | yes | by the machine | at most 4 GB | row, in MB | the largest use of memory |
| Smallest texture | `texture_smallest` | yes | yes | 256 px | 256 px | row | what shrinking stops at |
| Render scale | `render_scale` | yes | yes | 100% | 75% | row | every pixel's work, by the square |
| Shadow quality | `shadow_map_size` | yes | yes | High (1024) | Medium (512) | light's own `shadow_map_size`; row (256 to 2048) | 24 n x n bytes a lamp; six faces when it moves |
| Shadowed lights | `shadow_lamps` | yes | yes | 8 | 8 | row; the nearest first | as above, a lamp |
| Water quality | `water_detail` | yes | yes | High | Medium | row; console `waterquality`; brush `water_high_quality` | a copy of the picture; a march a pixel |
| Reflections | `reflections` | - | yes | High (32 steps) | | row | steps a shiny pixel |
| Sky quality | `sky_cubemap_size` | yes | yes | High (384) | Medium (256) | row (64 to 2048 in the file) | memory: 6 x n x n x 4 bytes |
| Object distance | `model_distance` | yes | yes | 100% | 75% | row; of `r_viewdistance` | triangles |
| Frame rate limit | `frame_limit` | yes | yes | none | none | row; V-Sync beside it | none; saves power |
| Antialiasing | `antialiasing` | yes | yes | Off / edge filter | Off | row; console `antialiasing` (the same key); a map's command for its Play | the filter: one pass; samples: the opaque world's targets that many times (PARITY.md); not in the counts below |
| **Features** | | | | | | | |
| Ambient occlusion | `ambient_occlusion` | - | yes | 12 taps | | row; map `hd_ao` | 2 half-size passes |
| Bloom | `bloom` | - | yes | on | | row off; map `hd_bloom` | 9 small passes |
| Sun shafts | `sun_shafts` | - | yes | on | | row off; the sun on screen | 1 half-size pass |
| Sun shadows | `sun_shadows` | where the map's `hd_sun_classic` is above 0; off, no sun | yes | on | | row off; map `hd_shadow_strength` | 16 MB; the casters once when one moves |
| Screen reflections | `screen_reflections` | water, wet decals | also floors | on | off | row off; console `reflections`, map command | a chain of small copies; steps a shiny pixel |
| Reflection probes | `reflection_probes` | water | water, shiny things | on | on | row off; the map's probes | 0.5 MB each; six views, once |
| Mirrors | `mirrors` | yes | yes | 8 at once | 2 | row; brush's own Fade Distance | the world once more, each |
| Surface depth | `parallax` | - | yes | 1 | | row; `r_parallax` (0 to 4); a map's command for its Play | up to 20 reads a near pixel |
| Light cookies | `light_cookies` | yes | yes | on | on | row off; light's own `cookie_texture` | 1.3 MB a picture; one read a pixel |
| Fog volumes | `fog_volumes` | yes | yes | full | half the steps | row; brush `fog_style` | 32 to 56 steps a pixel; 2 small 3D textures |
| Heat haze, and the air flyers bend behind them | `heat_haze` | yes | yes | on | off | row off; effect's own `heat_haze` | a copy of the picture; all flyers' trails are one draw call, and those too far off to be seen none |
| Muzzle light: a shot lights what is near for 0.07 s where it is dark | `muzzle_light` | yes | yes | on | on | row off; nobody shoots; the place is lit already (by a lamp, or the sun shines near it) | up to three more lights without shadows while they shine; a look at the lamps and, once a place, for the sun per shot |
| Clouds | `clouds` | yes | yes | on | on | row off; map `hd_clouds`, `hd_cloud_*` | one read a pixel of sky; 1.4 MB |
| Water caustics | `water_caustics` | yes | yes | on | off | row off; brush `water_caustics` | one lamp a water, its pattern worked out a pixel |
| Water ripples | `water_ripples` | yes | yes | on | on | row off | 3 reads a pixel of water; its picture |
| Water on the lens | `lens_water` | yes | yes | on | off | row off; Play | a pass and a copy while wet |
| Particles | `particles` | yes | yes | all 48 an emitter | 24 | row; effect's own rate | overdraw |
| Film grain | `film_grain` | - | yes | on | | row off; map `hd_grain` | one read a pixel (*r*) |
| Vignette | `vignette` | - | yes | on | | row off; map `hd_vignette` | arithmetic in the last pass (*r*) |
| Radiosity | `radiosity` | - | yes | as the map or the console has it | | row, over the map's; console `radiosity`; the primary PlayerStart's `radiosity` | a thread's work when what stands still changes; one small texture, a read or more a pixel (*r*); not in the counts below |
| **In the file alone** | | | | | | | |
| Lamps' own shadow sizes, at most | `shadow_map_limit` | yes | yes | with Shadow quality | | file | the largest is every lamp's layer size |
| Shadow edges | `shadow_edges` | 20 taps | 9 taps | with Shadow quality | | file; softness: light's own `shadow_softness` | taps a pixel a lamp |
| Sun shadow size | `sun_shadow_size` | yes | yes | with Shadow quality | | file | 4 n x n bytes |
| Cloud shadows | `cloud_shadows` | - | yes | on | | file; map `hd_cloud_shadows` | 2 reads a sunlit pixel (*r*) |
| Surface relief | `material_maps` | - | yes | on | | file; textures' own maps, else generated | as much again as twice the textures |
| Texture sharpness | `lodbias` | - | yes | 0 | | file; `r_lodbias` (-16 to 16) | memory read |
| Grass | `grass` | yes | yes | all | near half | file; the terrain's own | blades; a view that never rests |
| Decals | `decals` | yes | yes | on | on | file; the map's | their pixels; their pictures' memory |
| Player shadows | `playershadows` | yes | yes | off | off | file; console `playershadows` | a box of pixels round each player or monster, every lamp near it |

What goes with Shadow quality, unless the file says otherwise:

| Shadow quality | A lamp's map | Lamps' own sizes, at most | Edges | The sun's map |
| --- | --- | --- | --- | --- |
| Low | 256 | 512 | hard | 1024 |
| Medium | 512 | 1024 | less soft | 1024 |
| High | 1024 | as the map says | soft | 2048 |
| Very High | 2048 | as the map says | soft | 4096 |

"Half the steps" and "24 an emitter" thin what is drawn; Medium water and "flat" fog use the look the map could have chosen for that
brush.

## Features without a row

| Feature | C | A | Who sets it | Cost | Live | Why no row |
| --- | --- | --- | --- | --- | --- | --- |
| View distance and distance fog | yes | yes | map, `r_viewdistance`, `r_fog*` | everything drawn (*r*) | yes | the author's look; Object distance is the user's part |
| Haze (aerial) | - | yes | map `hd_haze` | arithmetic a pixel (*r*) | yes | the author's look, no pass of its own |
| Exposure, tint, contrast | - | yes | map `hd_*` | arithmetic in the last pass (*r*) | yes | the author's look, nothing to gain |
| Sky light volume, openness | - | yes | constant (`skylight.rs`) | a thread's work when what stands still changes; one read a pixel (*r*) | - | without it rooms are lit as the open |
| Lamps drawn at once | 128 | 128 | constant (`gfx::MAX_LIGHTS`) | a pixel pays only for lamps whose cell it is in | no | the grid already bounds it |
| Shadow faces a frame | yes | yes | only faces something moved in (`Drawn::follow`) | the casters in reach | yes | putting faces off would show stale shadows |
| Portal views | yes | yes | `portal_views::MAX_PORTALS`, one deep | the world once more, each | no | a game's rooms are seen through them |
| Glass | yes | yes | the brush | a copy of the picture | yes | without it one cannot see that there is a pane |
| Fires, explosions | yes | yes | the effect | overdraw | yes | the player must see them |
| Model detail (coarser far models) | - | - | no code | - | - | nothing to switch |
| Terrain detail | yes | yes | constants (`terrain/table.rs`, 48 to 8 across) | triangles | no | its bands also decide how the chunks' edges join |
| Chunk culling | yes | yes | always on | one compute pass | - | off only costs (`occlusion_culling` in older files is Python's and is not read) |
| V-Sync, window mode, size | yes | yes | Settings > Advanced, above the groups; `r_vsync` | V-Sync waits for the screen | yes | already there |

## Counts: what is off costs nothing

Read from outside Fio, by a Vulkan layer (`tests/bench/graphics_rows/count_layer.c`), on a map with something of
everything (`make_map.py`): passes and copies of one picture, images alive and their memory, pipelines made by
then. In brackets, against all Automatic. `python3 tests/bench/graphics_rows/measure.py target/debug/fio-app out.md`, which fails if a
checkbox of Features that is off leaves behind what it should not (`LESS`), or adds anything. Water ripples are counted by their picture; the vignette
has nothing to count: off, the last pass does not work it out.

**Classic**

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

**Advanced**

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
came out at up to 6 %, and Classic's bloom, which it does not have, at 9 %.

**From the player's start**

| Row | Value | Classic | Advanced |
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
| lowpower_mode | On | 15.2 ms (-69 %) | 23.3 ms (-71 %) |

Within the noise from there: `frame_limit`, `anisotropy`, `sky_cubemap_size`, `film_grain`, `shadow_map_size`, `shadow_map_limit`, `sun_shadow_size`, `light_cookies`, `reflection_probes`, `ambient_occlusion`, `sun_shafts`, `clouds`, `cloud_shadows`, `water_caustics`, `fog_volumes`, `heat_haze`, `lens_water`, `parallax`, `lodbias`, `model_distance`, `grass`, `particles`; and the values of the rows above that are not listed.

**Looking through a volumetric fog**

| Row | Value | Classic | Advanced |
| --- | --- | --- | --- |
| Automatic |  | 84.7 ms | 135.6 ms |
| fog_volumes | Half the steps | 60.5 ms (-29 %) | 102.8 ms (-24 %) |
| fog_volumes | Flat | 36.2 ms (-57 %) | 74.2 ms (-45 %) |
| fog_volumes | Off | 35.2 ms (-59 %) | 74.4 ms (-45 %) |

**Looking down on water**

| Row | Value | Classic | Advanced |
| --- | --- | --- | --- |
| Automatic |  | 48.9 ms | 86.6 ms |
| reflections | Off | 44.6 ms (-9 %) | 61.6 ms (-29 %) |
| reflections | Short | 49.1 ms (+0 %) | 82.0 ms (-5 %) |
| reflections | Long | 48.9 ms (-0 %) | 89.6 ms (+3 %) |
| water_detail | Simple | 44.4 ms (-9 %) | 80.9 ms (-7 %) |
| water_detail | Plain | 42.5 ms (-13 %) | 79.3 ms (-8 %) |
| water_caustics | Off | 45.0 ms (-8 %) | 82.0 ms (-5 %) |

**Before a mirror**

| Row | Value | Classic | Advanced |
| --- | --- | --- | --- |
| Automatic |  | 53.1 ms | 84.1 ms |
| mirrors | Off | 45.8 ms (-14 %) | 77.6 ms (-8 %) |
| mirrors | 1 | 53.1 ms (-0 %) | 83.2 ms (-1 %) |
| mirrors | 2 | 53.5 ms (+1 %) | 86.2 ms (+3 %) |
| mirrors | 4 | 52.1 ms (-2 %) | 84.1 ms (+0 %) |

**Before a fire**

| Row | Value | Classic | Advanced |
| --- | --- | --- | --- |
| Automatic |  | 50.1 ms | 80.9 ms |
| heat_haze | Off | 50.6 ms (+1 %) | 81.0 ms (+0 %) |
| particles | Half | 50.0 ms (-0 %) | 81.0 ms (+0 %) |
| particles | A quarter | 50.5 ms (+1 %) | 80.9 ms (+0 %) |
| particles | Off | 49.9 ms (-0 %) | 84.4 ms (+4 %) |
