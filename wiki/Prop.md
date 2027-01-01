> Applies to Fio 4.0.

# Prop

A **Prop** is a world object drawn as a model or a camera-facing sprite. There are two kinds:

* **Prop** (`type: "prop"`) is scenery. It collides (Off, AABB, Mesh or Simplified) and does nothing else: it is never simulated, carried, collected or blown up. Every model added from the Asset Browser is a plain Prop.
* **`prop_physics`** (`type: "prop_physics"`) is the Prop that does: it is simulated by [Soma](https://github.com/ViciousSquid/Fio/wiki/Physics), and only it can be carried, collected or explode. It is a Prop in every other way and has every I/O input, output and handler a Prop has.

| | |
| :--- | :--- |
| Place one | 2D view right-click on empty space → **Prop** or **Prop Physics**; or a model from the [Asset Browser](https://github.com/ViciousSquid/Fio/wiki/Asset-Browser) (a plain Prop) |
| Convert | Right-click a Prop (or select several) → **Convert To:** → **Prop Physics** or **Prop** |
| Property editor tabs | **Properties**; **Collision** (Prop) or **Physics** (prop_physics); **Animation** (models only); **Advanced** (prop_physics carry settings); **I/O** |
| Editor icon | `assets/sprites/pickup.png` |

## Prop and prop_physics

**Convert To → Prop Physics** keeps the Prop's model, look, name and connections and adds a prop_physics's defaults: solid, pulled by gravity, carryable. **Convert To → Prop** makes a prop_physics still scenery that only collides; its physics, carrying, collecting and exploding settings are dropped. A selection with both kinds offers both, each converting the Props it applies to.

A plain Prop has none of the prop_physics settings: loading a `prop` record strips them. A `prop` record that asks for anything only a prop_physics does (`physics_enabled`, `carry_enabled`, `collect_enabled` or `explosive`) loads as a `prop_physics`. A record of the old `model` entity type loads as a plain Prop, solid with AABB collision, as it was saved.

## Representation

| Key | Type | Default | Editor | Meaning |
| :--- | :--- | :--- | :--- | :--- |
| `render_mode` | `model` / `billboard` | from what it has: `model` with a `model_path`, else `billboard` | **Representation** (**Model** / **Sprite**) | How it is drawn |
| `model_path` | string | `""` (a model Prop with none gets `assets/models/Oil_Drum.obj`) | **Presets** (Oil Barrel, Ball) and **Browse...**; **Variant** for the Oil Barrel (None, Grey) | OBJ or GLB model |
| `scale`, `rotation` | `[x, y, z]` | `[1, 1, 1]`, `[0, 0, 0]` | X/Y/Z fields | Model transform |
| `tint` | colour | absent | **Tint** | Multiplies the model's colour (colours the white Ball) |
| `sprite_path` | string | `assets/sprites/pickup.png` | path + **...** | Sprite image |
| `sprite_size` | `[w, h]` | `[32, 32]` | | Sprite size in world units |
| `disabled` | bool | `false` | checkbox | Inactive |

Choosing a preset model applies its settings too. The **Oil Barrel** (and its Grey variant) collides as its box and, as a prop_physics, topples. The **Ball** rolls and bounces (`rolls`, `bounciness` 0.5) and is carryable; it is a physics object only as a prop_physics, since a model added as a plain Prop never brings physics, carrying, collecting or exploding with it.

## Collision

A plain Prop chooses its collision on its **Collision** tab:

| Choice | Saves | Meaning |
| :--- | :--- | :--- |
| **Off** | `no_collision: true` | Not solid |
| **AABB** | `collision_shape: "aabb"` | A box from the model's bounds. Cheap |
| **Mesh** | `collision_shape: "mesh"` | The model's actual triangles. Costs more with more triangles |
| **Simplified** | `collision_shape: "simple"` | A few convex pieces fitted to the model: close to Mesh, far cheaper |

A plain Prop with no collision set is solid as **Mesh**. A model newly placed from the editor starts as **Simplified** while `settings.ini` `[Settings] simplified_collision` is `True` (the shipped value), else **Mesh**; the presets keep their AABB. `collision_size` (`[0, 0, 0]`: derive from the model) overrides the box.

**Every prop_physics collides as its Simplified shape**, whether new, converted or loaded, whatever the map asks for. Its **Collision Shape** row shows **Simplified** and cannot be changed. Only bodies the engine makes keep their own shapes: a brush made prop_physics, and an explosion's shards.

Simplified pieces come from the model's collision file, `<model>.collision.json` beside the model, when it has one, and are generated otherwise. **Show** draws them and **Edit** puts them in the scene as clip brushes to edit with every brush tool; **Save** writes the file, **Discard** writes nothing. The file belongs to the model, so every Prop showing it collides the same way. See [Collision and Tool Textures](https://github.com/ViciousSquid/Fio/wiki/Collision-and-Tool-Textures).

## prop_physics settings

A prop_physics's **Properties** tab starts with **Interaction**: **Carryable** and **Collectible**. Ticking **Collectible** switches **Representation** to **Sprite** (the pickup's sprite); unticking it switches back to **Model**. The **Collection** section shows only while it is Collectible, and the **Explosive** section only while **Explodes** is ticked.

| Key | Default | Meaning |
| :--- | :--- | :--- |
| `carry_enabled` | `true` for a newly placed prop_physics | The player can pick it up, if it weighs under 200 kg |
| `carry_reach`, `carry_distance` | `110`, `55` | Pick-up reach; holding distance (Advanced tab) |
| `carry_offset` | `[0, -6, 0]` | Held offset (Advanced) |
| `drop_velocity`, `drop_angular_velocity` | `0`, zeros | Motion given on dropping (Advanced) |
| `collect_enabled` | `false` | **Collectible** |
| `collect_type` | `item` | `health`, `ammo`, `rockets`, `item` or `key` |
| `collect_item` | `gun1` | The [item](https://github.com/ViciousSquid/Fio/wiki/Items) given for `item` |
| `collect_value` | `25` (ammo: `8`) | Amount |
| `collect_key_name` | `blue_key` | Key given for `key`: `blue_key`, `red_key`, `yellow_key` |
| `collect_activation` | `walk_over` | `walk_over` or `use` |
| `collect_by` | `everyone` | **Who can collect?**: `everyone`, `players` or `monsters`. Monsters take health, ammo, keys and weapons, and only those set to [collect them](https://github.com/ViciousSquid/Fio/wiki/Monster). *New in 4.0* |
| `collect_respawns`, `collect_respawn_time` | `false`, `20` s | Whether and when it comes back. It comes back where it was placed, wherever it was taken (one attached to a mover stays with it) |
| `collect_custom_sprite` | `""` | Sprite override (health pickups only) |
| `collect_lit` | `true` | The pickup's sprite is shaded by the lights around it (see [Items](https://github.com/ViciousSquid/Fio/wiki/Items)) |
| `collect_collected` | `false` | Runtime state, saved in save games |
| `mass` | `20.0` kg | Kilograms. 200 kg or more is heavy: the player cannot push or carry it |
| `gravity` | `true` | Falls by the world's gravity |
| `friction`, `linear_damping`, `angular_damping` | `0.55`, `0.08`, `0.12` | Material |
| `bounciness`, `rolls`, `topples` | `0.0`, `false`, barrels `true` | Material; see [Soma physics](https://github.com/ViciousSquid/Fio/wiki/Physics) |
| `explosive` and the `explosion_*`, `burn_time`, `fuse`, `wreck` settings | `false` | See [Effects, Explosions and Shaker](https://github.com/ViciousSquid/Fio/wiki/Effects-Explosions-and-Shaker#explosive-props-barrels) |

*New in 4.0:* a brush made prop_physics can be carried too. **Carryable** is on its **Physics** tab, with the same reach, distance, offset and drop settings.

Mass is kilograms everywhere. A map or save without the top-level `mass_unit: "kg"` marker was written in the old unit (the standard body weighing 1): each stored mass is multiplied by 20 once as it is read, and the file carries the marker when saved again.

## Animation: Rotate

A model Prop (either kind) can rotate about one of its own axes, set on the **Animation** tab and previewed there. The angle is runtime state, never saved: leaving Play puts every model back as it was placed. A solid model's collision turns with it.

| Key | Default | Meaning |
| :--- | :--- | :--- |
| `rotate_enabled` | `false` | **Rotate** |
| `rotate_mode` | `continuous` | `continuous` (a fan, a wheel: spins up and coasts down), `swing` (a CCTV camera, a pendulum: back and forth across an arc), `turn` (a valve, a lever: to an angle and back) |
| `rotate_axis` | `auto` | `auto` (its thinnest dimension), `x`, `y`, `z` |
| `rotate_speed` | `90.0` °/s | Continuous: full speed, negative the other way. Swing and Turn: how fast. Up to 36000 |
| `rotate_angle` | `90.0` ° | Swing: the whole arc. Turn: how far (negative: the other way). Up to 3600 |
| `rotate_ease` | `0.6` s | Continuous and Swing: time to get up to speed and to come to rest. Up to 60 |
| `rotate_autostart` | `false` | Rotating from the start of Play (Turn: already turned) |
| `rotate_beats` | `0` | **Beats per turn**: how many times a full turn `OnRotateBeat` fires, up to 60. Example: 6 for a fan with six blades, wired to a Speaker's `PlaySound`: a whoosh in step with it at any speed |

## Inputs

| Input | Parameter | Effect |
| :--- | :--- | :--- |
| `Enable` / `Disable` | — | Enables / disables it |
| `Collect` | — | Collects it |
| `Respawn` | — | Brings a collected Prop back |
| `SetValue` | int | Collection value |
| `Drop` | — | Releases it if it is being carried |
| `Wake` | — | Resumes physics simulation |
| `Hide` / `Show` / `ToggleVisibility` | — | Visibility |
| `Explode` | — | Blows it up now, if it is explosive |
| `Damage` | int | Damages it; an explosive prop explodes once it has taken its health |
| `StartRotate` | — | Starts rotating; a Turn model turns to its angle |
| `StopRotate` | — | Stops: Continuous coasts down, Swing eases to rest, Turn turns back |
| `ToggleRotate` | — | Starts or stops rotating |
| `ReverseRotate` | — | Rotates the other way (a Turn model turns back, or on again) |
| `SetRotateSpeed` | float, °/s | Rotate speed for this Play (Continuous: negative is the other way) |

## Outputs

| Output | Fired when |
| :--- | :--- |
| `OnCarried` / `OnDropped` | The player picks it up / lets go |
| `OnRest` | A physics body comes to rest |
| `OnCollected` | It is collected. The activator is the player, or the monster that took it |
| `OnRespawn` | A collected Prop returns |
| `OnBurn` | An explosive prop catches fire |
| `OnExplode` | An explosive prop explodes |
| `OnRotateStarted` / `OnRotateStopped` | A model starts rotating / comes to rest (a Turn model: at either end) |
| `OnRotateBeat` | A rotating model passes one of its **Beats per turn** |
| `OnPutAway` | It is put into a [Receptacle](https://github.com/ViciousSquid/Fio/wiki/Goals-and-Receptacles) |
| `OnTidied` | The Prop was put away in a Tidy Receptacle ([Tidy](https://github.com/ViciousSquid/Fio/wiki/Tidy-Plugin)) |

## In the map file

```json
{"type": "prop_physics", "pos": [60, 16, 40],
 "properties": {"name": "Shotgun", "collect_enabled": true,
                "collect_type": "item", "collect_item": "gun2"}}
```

Code: `props.rs`, `pickups.rs` and `model_rotate.rs` in `engine/fio-sim/src`.

## See also

[Entities (Things)](https://github.com/ViciousSquid/Fio/wiki/Entities-(Things)) · [Soma physics](https://github.com/ViciousSquid/Fio/wiki/Physics) · [Pickup](https://github.com/ViciousSquid/Fio/wiki/Pickup) · [Items](https://github.com/ViciousSquid/Fio/wiki/Items) · [Effects, Explosions and Shaker](https://github.com/ViciousSquid/Fio/wiki/Effects-Explosions-and-Shaker)
