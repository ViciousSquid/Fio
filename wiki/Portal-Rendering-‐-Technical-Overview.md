> This page describes Fio 3.6 (Python). For 4.0 (Rust), read **In Fio 4.0** first.

## In Fio 4.0

Portals are not drawn with the stencil. Each view through a portal is drawn into a picture of its own, from behind the partner portal and cut at its plane, and then laid over the opening. [Mirrors](https://github.com/ViciousSquid/Fio/wiki/Mirrors) work the same way. Which views are drawn, how far they fade and how many there may be are as in 3.6.

Code: `portal_views.rs` and `portal_gfx.rs` in `fio-rs/crates/fio-app/src`; walking through is in `fio-sim/src`.

---

# Portal Rendering - Technical Overview

Fio's [portals](https://github.com/ViciousSquid/Fio/wiki/Portal) are drawn with **stencil apertures**: the scene beyond a portal is rendered again from a transformed camera, clipped to the portal's opening by the stencil buffer. There is no BSP, no PVS and no pre-computation; a portal is an entity that can be moved, linked and switched at any time.

## The pieces

| Module | Role |
| --- | --- |
| `engine/portal_transform.py` | The one spatial transform, GL-free: a portal's frame (`basis_from_rotation` -> right, up, normal) and the mapping of points and directions from one portal to its partner (`map_point`, `map_direction`); `mirror_point` reflects a point across the source plane before mapping it (used to show the player's own glasses through a portal they face). Rendering and gameplay both use it. |
| `engine/logic_portals.py` | `LogicPortals` on the logic thread: link topology cache, fade state, player, body and projectile transit, safe exit, and the holes portals cut for the player. |
| `engine/portal_holes.py` | The hole an active, linked portal cuts in the wall it stands on, for the player's collision (GL-free). |
| `engine/entity_table.py` | The published portal columns: `portal_slots`, `portal_active`, `portal_basis`, `portal_width_height`, `portal_direction`, `portal_target`, `portal_target_slot`, `portal_color`, `portal_show_rim`, `portal_fade`, `portal_fade_distance`, `portal_shimmer`, `portal_shimmer_pulse`, `portal_glasses`. |
| `engine/renderer/forward/portals.py`, `engine/renderer/hd_high/portals.py` | `PortalsMixin` of Classic and of HD_High (the same code; HD_High's also hands a Rim shimmer's colour over in the HDR frame's terms): aperture masks, stencil levels, depth flattening, the virtual scene. |
| `engine/renderer/core/visibility.py` | portal candidates, fade distance and fade, aperture corners (shared by both renderers). |
| `engine/renderer/core/portal_shimmer.py` | the **Shimmer** pass, shared by both renderers. |
| `editor/portal_links.py` | Link groups and their shared active state. |

The renderer reads only the published table, never the Portal entities.

## Drawing one portal

`draw_portals` runs in Play only, after terrain and before the main view's opaque brushes. A portal is a candidate while it has a partner and is active or still fading out, and while the camera is within its **Fade Distance** (`fade_distance`, default 2048, at least 64; `PORTAL_RENDER_DISTANCE` 2048 when the column is 0). Each candidate gives one view per drawn side (`portal_direction`); a view named twice (two portals linked both ways) is drawn once. At most `MAX_PORTALS = 4` views are drawn a frame, and only a view actually drawn counts against that budget, so one behind the camera does not crowd out one in front of it. For each view:

1. **Screen rectangle.** The aperture's corners are projected; a portal with no area on screen is skipped (`_portal_screen_rect`).
2. **Mask.** The aperture quad, at its authored size (`PORTAL_APERTURE_INSET = 0`), is written to the stencil buffer at the next stencil level (`portal_mask` shaders).
3. **Depth flatten.** Depth inside the mask is reset so the virtual scene is not rejected by the wall the portal sits on (`_portal_flatten_depth`). Afterwards the virtual scene's depth is replaced with the aperture plane's, with a polygon offset (`PORTAL_FLATTEN_OFFSET`) that keeps a wall coplanar with the portal from z-fighting its image.
4. **Virtual scene.** The camera is mapped through the pair by the portal transform and the scene is drawn again, restricted to the masked pixels (`_draw_portal_scene`), with culling set up for the virtual view.
5. **Rim.** The coloured rim is drawn when `show_rim` is set (`portal_rim` shaders).
6. **Fade.** While a portal is fading in or out, and over the last quarter of its Fade Distance (`PORTAL_FADE_BAND = 0.25`), what was behind it is captured first and blended back by `portal_fade` (`_capture_behind_portal`, `_draw_behind_portal`).
7. **Shimmer note.** A portal whose `shimmer` is not `off` is noted; its edges are drawn later (below).

`portal_direction` decides which side(s) of the plane are apertures: forward, reverse or both.

## Details that matter

- **Near-plane straddle.** The aperture quads are drawn with depth clamping, so the camera's near plane cannot clip them in the last step before transit. Only an eye within `PORTAL_NEAR_STRADDLE = 0.05` units of the plane, where the quad has no area, gets a full-screen mask.
- **Shimmer.** Portals are drawn before the world's brushes, so when a view is drawn there is nothing around it to blend into. `portal_shimmer.draw_pending` runs after the opaque passes, before decals and anything blended: it copies the frame once and lays a quad over each noted aperture that mirrors what is just outside its nearest edge back across it, at opacity 1 on the edge falling to 0 inward. The quad is depth-tested at the aperture's plane, so anything in front of the portal still covers it. **Feather** (the default) is the fade alone; **Rim** adds a faint rim of the portal's `color`. With `shimmer_pulse` (default on) a Feather edge breathes and flickers; a Rim stays still. A portal without shimmer costs one boolean read.
- **Failures.** A view that raises is contained: the portals' GL state is put back, the failure is reported at most every 5 s (`PORTAL_FAILURE_REPORT_INTERVAL`), and after 30 failing frames in a row (`PORTAL_FAILURE_LIMIT`) portals are switched off for the session.
- **Recursion.** `MAX_PORTAL_RECURSION = 1`: a portal seen through a portal is not drawn again. Higher depths are wired (`_draw_nested_portals`) at the cost of a full scene pass per level.
- **Inside a portal scene** the sky is not drawn (its empty parts show the sky already on screen), and neither hook of [Cell Occlusion Culling](https://github.com/ViciousSquid/Fio/wiki/Cell-Occlusion-Culling) runs: its results belong to the main view, and a virtual view is a different camera.
- **Android.** The player does not implement portal virtual views ([Fio Player (Android)](https://github.com/ViciousSquid/Fio/wiki/Fio-Player-(Android))).

## Transit

Transit follows Portal 2's linked portals. `LogicPortals` moves the player when the middle of the hull crosses an active, linked aperture from its front to its back: position and view direction are mapped by the same transform the renderer used, so the view is continuous. There is no cooldown. The player comes out in front of the other portal, as far in front of it as they had gone past the first, moving away from it, so the same rule cannot take them straight back; walking back into it does, at once. The portal that was entered fires `OnTeleport` and `OnPlayerEnter`. A transit needs both ends active, which is why linked portals share one state.

- **Holes.** An active, linked portal cuts a hole in the wall it stands on for the player (`engine/portal_holes.py`): the aperture rectangle carried back behind the plane, cut out of the boxes the player collides with that tick, so a portal set on a wall can be walked into. Only the player gets the hole; props, monsters and projectiles see the wall as it is. Only an axis-aligned portal is cut, and only out of a box wall (a box brush, or a convex brush whose faces all lie along the world axes); movers, doors and physics brushes are never cut. A player left inside a wall when a hole goes is pushed back out in front of it.
- **Safe exit.** Where the player would come out, the hull is tested against the walls; if it does not fit, they come out just in front of the exit portal, then shifted along its up axis either way. If nothing fits they come out where the transit put them and a developer warning is printed.
- **Gravity.** In a world with [gravity volumes](https://github.com/ViciousSquid/Fio/wiki/Gravity-Volumes) the player takes the gravity of the volume at the exit at once.
- **Bodies and projectiles.** Physics props and physics brushes go through an open portal too, with their turn, velocity and spin carried through the pair; a body that does not fit in the aperture does not go through. Projectiles transit as well.
- **Around a transit.** Monsters that can hear hear it at both ends; a pair may play a `transit_sound` at both ends (none by default); a body in the way at the exit is pushed gently out of it, and a monster in the way is queued for the monster code (plugin event `portal_exit_push`); a portal with `auto_open` opens its group while the player is within `auto_open_distance`.

Tests: `tests/renderer/`, `tests/visual/`; example `maps/Portal_Test.json`.
