> Applies to Fio 4.0.

# Mirrors

*New in 4.0.* Any flat brush face can be a mirror. It works in both renderers, in the editor and in Play.

## Making one

1. Select a face of a brush.
2. Give it the texture `tools/mirror.jpg`, which is with the other [tool textures](https://github.com/ViciousSquid/Fio/wiki/Collision-and-Tool-Textures) in the [Asset Browser](https://github.com/ViciousSquid/Fio/wiki/Asset-Browser).

Faces that lie in one plane are one mirror, so a mirror can be made of many brushes. A [curve](https://github.com/ViciousSquid/Fio/wiki/Curves) cannot be a mirror. In 3.6 the same face shows a plain picture.

## Fade Distance

**Properties > General > Mirror > Fade Distance** (`mirror_fade_distance`) sets how far away a mirror still reflects. Over the last quarter of that distance the reflection fades to plain glass. Without it, the view's [cull distance](https://github.com/ViciousSquid/Fio/wiki/Fog#distance-fog) is used; with it, whichever is lower.

A mirror costs about as much as drawing what it shows a second time. A short Fade Distance keeps a map with many mirrors fast.

## What shows

| | |
|---|---|
| Shows | Everything drawn in the world: monsters, props, pickups, water, glass, fire, explosions, blood. The player too, whatever the camera |
| Does not show | The held weapon, the HUD, and the view through a [portal](https://github.com/ViciousSquid/Fio/wiki/Portal) |
| Left out in the Advanced renderer | The reflection's own reflections and ambient occlusion |

A sprite is seen from the mirror's side: a soldier's face shows in a mirror behind him.

Mirrors show in mirrors. At most 8 reflections are drawn a frame, the nearest first; past that, and for a mirror seen through a portal, the glass is plain and dark.

## Source

`mirror_views.rs` and `mirror_gfx.rs` in `fio-rs/crates/fio-app/src`.
