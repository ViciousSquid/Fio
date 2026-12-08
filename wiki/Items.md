> Applies to Fio 3.6.0.0.

# Items

An **item** is something the player holds or collects. Fio has five stable item slots whose ids never change; maps refer to them (`collect_item` on a collectable [prop_physics](https://github.com/ViciousSquid/Fio/wiki/Prop)) and the loadout carries them. Maps, saved games and network messages name an item by id, never by slot number: the slot is only its number key and the order weapons cycle in. Module: `engine/items.py` (no GL, no Qt); editor: `editor/item_editor.py`.

| Slot (key) | Id | Default definition |
| --- | --- | --- |
| 1 | `gun1` | Pistol: hitscan, 25 damage, infinite ammo |
| 2 | `gun2` | Shotgun: hitscan, 75 damage, 1 s cooldown, 8 ammo on first pickup, 1 ammo a shot |
| 3 | `gun3` | Rocket Launcher: rockets at 950 units/s that carry a light and explode where they stop; 50 damage, 0.8 s cooldown, 10 ammo, 1 ammo a shot |
| 4 | `custom1` | Cigarette: held and shown, never fires |
| 5 | `custom2` | Wine Glass: held and shown, never fires |

`gun1`, `gun2` and `gun3` are built in. `custom1` and `custom2` can be redefined per map (name, world and HUD sprites, and whether each is a weapon or a pickup); their definitions are saved in the map's top-level `items`.

## Two forms

- **Authoring**: plain dicts (`DEFAULT_DEFINITIONS`), held by `ItemDefinitions` on the editor state and saved with the map.
- **Runtime**: frozen `Item` objects compiled once by `compile_definition` and looked up through `ItemRegistry` (`combat_runtime.items.resolve(id)`). Nothing reads the authoring dicts during play. A definition that does not validate does not compile: its id resolves to `None`, the error is kept on the registry, and it never stands in for another item.

## Schema

`Item`: `id`, `name`, `kind` (`weapon` or `pickup`), `world_sprite`, `hud_sprite`, `hud_align` (`right`, `center`, `left`), `hud_height` (on a 600-pixel-tall view, default 200), and one of:

| `WeaponSpec` field | Default | Meaning |
| --- | --- | --- |
| `mode` | `none` | `none` (held, never fires), `hitscan`, `projectile`, `melee` |
| `damage` | `0` | Whole hit points |
| `range` | `10000.0` | Reach |
| `cooldown` | `0.0` | Seconds between shots |
| `pellets`, `spread` | `1`, `0.0` | Pellets per shot; cone half-angle in degrees |
| `ammo` | `0` | Ammunition (the player's one pool) granted the first time it is picked up |
| `ammo_per_shot` | `0` | Ammunition each shot spends; 0 never runs out |
| `sound` | `""` | Sound each shot plays |
| `noise` | `0.0` | How loud monsters hear a shot (0 is silent; the built-in guns are 1) |
| `muzzle_flash` | `""` | HUD sprite drawn over the item while it fires |
| `projectile_speed` | `900.0` | Units a second for `projectile` mode (at most 100000) |

The built-in slots also have these, which custom slots cannot set; their defaults are no blast and no light:

| Built-in only | `gun3` | Meaning |
| --- | --- | --- |
| `splash_damage` | `100` | Damage at the centre of the blast a projectile sets off where it stops, falling to nothing at the radius |
| `splash_radius` | `160.0` | Blast reach (0: no blast; at most 4096) |
| `splash_force` | `500.0` | The blast's push at its centre |
| `light_radius`, `light_intensity`, `light_colour` | `400.0`, `3.0`, `[255, 170, 80]` | A light carried by each projectile in flight (radius 0: none) |

A rocket's blast hurts whoever is in it, the one who fired it included.

| `PickupSpec` field | Default | Meaning |
| --- | --- | --- |
| `activation` | `walk_over` | `walk_over` or `use` |
| `effect` | `health` | `health`, `ammo`, `armor`, `weapon`, `key` |
| `amount` | `25` | How much |
| `item_id` | `""` | The weapon an `effect: weapon` pickup gives |
| `key_name` | `blue_key` | The key an `effect: key` pickup gives |
| `respawns`, `respawn_time` | `false`, `20.0` | Whether and when it returns |

## Giving items

A collectable `prop_physics` with `collect_type: "item"` and `collect_item: "<id>"` gives the item ([Pickup](https://github.com/ViciousSquid/Fio/wiki/Pickup)). `combat_runtime.weapons` is the set of weapons the player has; number keys 1-5 select by slot. All pellets of one hitscan shot trace the same instant of the world and their hits are applied afterwards.

## How pickups look

**Settings → Appearance → Pickups** chooses how the built-in weapons' pickups (`gun1`, `gun2`, `gun3`) are drawn (`engine/pickup_look.py`; `settings.ini` `[Appearance] pickup_style`, `pickup_rotates`):

| Setting | Default | Meaning |
| --- | --- | --- |
| Style **Neon** / **Flat** | Neon | Neon: square tiles, a dark plate with a glowing outline of the weapon and a coloured border, spinning like a thick plate. Flat: the round badges (`assets/sprites/gun1.png` …), spinning as coins |
| **Rotates** | on | Turns the spin on or off. Flat with Rotates off is the plain sprite |

Every collectable also has **Lit by world** (`collect_lit`, on unless a map says otherwise): its sprite is shaded by the lights around it rather than drawn full bright, so a pickup in a dark corner is dark.

Tests: `tests/e2e/test_custom_items.py`.
