> Applies to Fio 4.0.

# Items

An **item** is something the player holds or collects. Fio has five stable item slots whose ids never change; maps refer to them (`collect_item` on a collectable [prop_physics](https://github.com/ViciousSquid/Fio/wiki/Prop)) and the loadout carries them. Maps, saved games and network messages name an item by id, never by slot number: the slot is only its number key and the order weapons cycle in. Edit the two custom ones with **Tools > Custom Items…**.

| Slot (key) | Id | Default definition |
| --- | --- | --- |
| 1 | `gun1` | Pistol: hitscan, 17 damage, never runs out |
| 2 | `gun2` | Shotgun: 7 pellets of 11 damage each, 0.4 s between shots, 8 shells on first pickup, 1 a shot |
| 3 | `gun3` | Rocket Launcher: rockets at 950 units/s that carry a light and explode where they stop; 50 damage and up to 100 more from the blast, 0.4 s between shots, 10 rockets, 1 a shot |
| 4 | `custom1` | Cigarette: held and shown, never fires. It can be [smoked](#the-cigarette) |
| 5 | `custom2` | Wine Glass: held and shown, never fires |

`gun1`, `gun2` and `gun3` are built in. `custom1` and `custom2` can be redefined per map (name, world and HUD sprites, and whether each is a weapon or a pickup); their definitions are saved in the map's top-level `items`.

## The cigarette

*New in 4.0.* No map has one. To try it, type `give !player custom1` in the console and press **4**.

- **Hold attack** and it comes up to your mouth and glows. The smoke comes out as you let go: the longer you held, up to about six seconds, the bigger the cloud.
- **Smoke again on the same spot** and the cloud grows thicker. Two clouds close together become one, and there are eight at most.
- **Thin smoke can be seen through, thick smoke cannot**, neither by you nor by monsters and bots. It hurts nobody.
- After a minute most of it is gone.
- Everybody in a match sees the same cloud.

Example: two people smoke side by side in a doorway, and nobody sees who crosses the hall behind them.

## What an item is made of

A definition that is not valid is left out, and never stands in for another item.

`Item`: `id`, `name`, `kind` (`weapon` or `pickup`), `world_sprite`, `hud_sprite`, `hud_align` (`right`, `center`, `left`), `hud_height` (on a 600-pixel-tall view, default 200), and one of:

| `WeaponSpec` field | Default | Meaning |
| --- | --- | --- |
| `mode` | `none` | `none` (held, never fires), `hitscan`, `projectile`, `melee` |
| `damage` | `0` | Whole hit points |
| `range` | `10000.0` | Reach |
| `cooldown` | `0.0` | Seconds between shots |
| `pellets`, `spread` | `1`, `0.0` | Pellets per shot; cone half-angle in degrees |
| `ammo` | `0` | Ammunition granted the first time it is picked up |
| `ammo_per_shot` | `0` | Ammunition each shot spends; 0 never runs out |
| `ammo_type` | shells | *New in 4.0.* What it spends: shells or rockets (**Uses** in the Custom Items window) |
| `sound` | `""` | Sound each shot plays |
| `noise` | `0.0` | How loud monsters hear a shot (0 is silent; the built-in guns are 1) |
| `muzzle_flash` | `""` | HUD sprite drawn over the item while it fires |
| `projectile_speed` | `900.0` | Units a second for `projectile` mode (at most 100000) |

The built-in slots also have these, which custom slots cannot set; their defaults are no blast and no light:

| Built-in only | `gun3` | Meaning |
| --- | --- | --- |
| `splash_damage` | `100` | Damage at the centre of the blast a projectile sets off where it stops, falling to nothing at the radius |
| `splash_radius` | `300.0` | Blast reach (0: no blast; at most 4096) |
| `splash_force` | `750.0` | The blast's push at its centre |
| `light_radius`, `light_intensity`, `light_colour` | `400.0`, `3.0`, `[255, 170, 80]` | A light carried by each projectile in flight (radius 0: none) |

A rocket's blast hurts whoever is in it, the one who fired it included.

| `PickupSpec` field | Default | Meaning |
| --- | --- | --- |
| `activation` | `walk_over` | `walk_over` or `use` |
| `effect` | `health` | `health`, `ammo`, `rockets`, `armor`, `weapon`, `key` |
| `amount` | `25` | How much |
| `item_id` | `""` | The weapon an `effect: weapon` pickup gives |
| `key_name` | `blue_key` | The key an `effect: key` pickup gives |
| `respawns`, `respawn_time` | `false`, `20.0` | Whether and when it returns |

## Giving items

A collectable `prop_physics` with `collect_type: "item"` and `collect_item: "<id>"` gives the item ([Pickup](https://github.com/ViciousSquid/Fio/wiki/Pickup)). Number keys 1-5 select by slot. All pellets of one hitscan shot trace the same instant of the world and their hits are applied afterwards.

## How pickups look

**Settings → Appearance → Pickups** chooses how the built-in weapons' pickups (`gun1`, `gun2`, `gun3`) are drawn (`settings.ini` `[Appearance] pickup_style`, `pickup_rotates`):

| Setting | Default | Meaning |
| --- | --- | --- |
| Style **Coins** / **Neon** | Coins (*in 4.0*; Neon in 3.6) | Coins (`flat` in the file): the round badges (`assets/sprites/gun1.png` …), spinning as coins. Neon (`neon`): square tiles, a dark plate with a glowing outline of the weapon and a coloured border, spinning like a thick plate. A settings file that already says one keeps it |
| **Rotates** | on | Turns the spin on or off. Coins with Rotates off is the plain sprite |

Every collectable also has **Lit by world** (`collect_lit`, on unless a map says otherwise): its sprite is shaded by the lights around it rather than drawn full bright, so a pickup in a dark corner is dark.

Code: `items.rs` and `pickups.rs` in `engine/fio-sim/src`, `custom_items.rs` in `app/fio-app/src`.
