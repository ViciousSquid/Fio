> Applies to Fio 4.0.

<img width="50" height="50" alt="Sprite" title="Default Pickup sprite" src="https://github.com/user-attachments/assets/3f8c7df3-b540-43a5-8a54-8c8bf73ae29b" />

# Pickup

**To place one:** right-click empty space in a 2D view, then **Pickup ›** **Pistol**, **Shotgun**, **Rocket launcher**, **Shot ammo**, **Rocket ammo**, **Sml Health** or **Lrg Health** (*new in 4.0*). It is ready to use. For anything else, tick **Collectible** on a Prop.

**There is no Pickup entity any more.** A collectable is a [`prop_physics`](https://github.com/ViciousSquid/Fio/wiki/Prop) with **Collectible** ticked (`collect_enabled`), and what it gives is described by `collect_type` (and, for items, an [item definition](https://github.com/ViciousSquid/Fio/wiki/Items)). Only a prop_physics can be collected: a `prop` record with `collect_enabled` set loads as a `prop_physics`.

Ticking **Collectible** switches the Prop's **Representation** to **Sprite** and gives it the pickup's sprite (the item's, the key's, the ammo box or the health sprite); unticking it switches back to **Model**.

A map from before 2.5.10 that still contains `pickup` entities loads them as preserved, inert unknown entities: they are kept in the file but do nothing. Re-author them as collectable `prop_physics`.

| Old pickup | prop_physics now |
| --- | --- |
| health | `collect_type: "health"`, `collect_value` |
| ammo | `collect_type: "ammo"` (default amount 8). *New in 4.0:* `"rockets"` is ammo for the rocket launcher |
| key | `collect_type: "key"`, `collect_key_name` (default `blue_key`) |
| `gun1` / `gun2` | `collect_type: "item"`, `collect_item: "gun1"` / `"gun2"` |

Maps that said `collect_type: "weapon"` with `collect_weapon` are migrated to `"item"` / `collect_item` on load. A collectable with any other `collect_type` (such as the old `custom`) is recognised by its sprite: an item's shipped sprite collects that item, a key's sprite that key, the ammo box ammo, and anything else health.

How they look -- spinning coins by default *in 4.0*, or neon tiles -- is set in **Settings > Appearance**: see [Items](https://github.com/ViciousSquid/Fio/wiki/Items#how-pickups-look).
