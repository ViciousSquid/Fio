> Applies to Fio 4.0.

# LogicState

<img width="45" height="45" alt="LogicState" title="LogicState" src="https://github.com/user-attachments/assets/fec15fb9-afa8-4b7b-8bd2-b3bf3e7e723f" />

`LogicState` is Fio's state primitive: a named store of typed key/value pairs that is read, written, compared and modified only through [I/O](https://github.com/ViciousSquid/Fio/wiki/Triggers-&-The-I-O-Logic-System) inputs, and that reports every write and every test as an output. It is never evaluated per frame. Stores are identified by `store_name`; all `LogicState` entities with the same store name, in any world, are views of one store: what one writes, the others have at once. A store is kept for as long as Fio runs, and for good if it is **Persistent**.

| | |
| :--- | :--- |
| `type` in the map | `logic_state` |
| Place it | 2D view right-click → Logic Entities → **State Store** |

## Properties

| Key | Type | Default | Meaning |
| :--- | :--- | :--- | :--- |
| `store_name` | string | the entity's name when it was created | Which store this entity is a view of. Not updated when the entity is renamed |
| `initial_data` | object | `{}` | Designer defaults: `{key: value}` with JSON-native values. Used only when no store of this name exists yet (see *Persistence*) |
| `persistent` | bool | absent | **Persistent**: the store is kept in a file and is there again the next time Fio runs (see *Persistence*). Goes for every LogicState of the same store name. *New in 4.0* |
| `capacity` | int | absent → 100 | Maximum number of keys; never below 1. (Before 4.0 the default was 25.) The editor's spin box allows 1–4096 |
| `name`, `id`, `io_enabled` | | | Common to all Things |

The Properties tab shows a **Store** field, a **Persistent** checkbox, a **Capacity** spin box and a table with columns *Key*, *Type* (inferred, read-only), *Value* and *State*. Editing the table writes `initial_data` only; live values are displayed, not edited. *State* is `default` (a designer default nothing has written), `set` (written, equal to the default), `changed` (written, different from the default) or `runtime` (created at run time, no default). To watch them in Play, [pin the console](https://github.com/ViciousSquid/Fio/wiki/Debug-console) and choose its Properties tab. **Refresh Live Values** redraws the table, **Add Key** appends `new_key` (`new_key_2`, …), **Remove Selected** deletes a row, and a **Preset key** row appears when a plugin suggests keys for the store.

## Value types

Six types:

| Type | Stored as | Written in a parameter as |
| :--- | :--- | :--- |
| `int` | integer | an integer literal: `5`, `-12`, `+3` |
| `float` | float | a float literal: `2.5`, `.5`, `1e3` |
| `bool` | bool | `true` / `false`, `yes` / `no`, `on` / `off` (case-insensitive) |
| `null` | null | `null` or `none` (case-insensitive) |
| `uuid` | the canonical string | `8-4-4-4-12` hex digits; a string that matches this pattern *is* a `uuid` |
| `string` | the text, unchanged | anything else |

I/O parameters are text, so the type is inferred in this order: bool words, null words, integer literal, float literal, otherwise string. Matching ignores surrounding whitespace, but a value that matches nothing is stored exactly as given. To prevent inference, name the type in the key: `door_code:string=007`. An explicit type that the text cannot be converted to (`hp:int=abc`, `flag:bool=maybe`, `ref:uuid=xyz`) refuses the write.

As an output's value: booleans are `true` / `false`, null is `null`, floats always show a decimal point (`2.0`, `3.5`), integers and strings are themselves.

Values loaded from a file are never re-typed. A legacy store holding the string `"10"` keeps the string; comparison and arithmetic understand numeric strings.

## Inputs

Parameters are split on the **first** `=` or `,`. An empty parameter makes every input except `ClearAll`, `GetValue`, `GetObjectValue` and `ClearObjectState` do nothing.

| Input | Parameter | Effect and outputs |
| :--- | :--- | :--- |
| `SetValue` | `key=value`, `key:type=value`, or bare `key` (stores integer `1`) | Writes the value. Outputs: *write outputs* (below) |
| `GetValue` | `key` | `OnValueRead` with the value, or `OnKeyNotFound` (payload: the key; none when the parameter is blank) |
| `ClearKey` | `key` | Removes the key. If it existed: `OnValueCleared`, then `OnKeyCleared` (payload: the key). Otherwise nothing |
| `ClearAll` | — | Removes every key. Fires nothing |
| `CopyFrom` | store name | Copies every pair of another store from the registry, stopping at the first new key that would exceed capacity. Fires `OnValueSet` with no payload if that store exists; nothing otherwise |
| `CopyValue` | `from,to` or `store.from,to` | Copies one value to key `to`, optionally from another store. Source missing: `OnKeyNotFound` (payload: source key). Otherwise *write outputs* for `to`. A `.` in the source is always read as the store separator. *New in 4.0:* a source such as `dice:Lock` or `dice:Lock:highest` stores a result of the [LogicDice](https://github.com/ViciousSquid/Fio/wiki/LogicDice) called *Lock* |
| `Increment` | `key` or `key,amount` (default 1) | Adds. *Write outputs* |
| `Decrement` | `key` or `key,amount` (default 1) | Subtracts. *Write outputs* |
| `Add` | `key,amount` (default 1) | Adds. *Write outputs* |
| `Subtract` | `key,amount` (default 1) | Subtracts. *Write outputs* |
| `Multiply` | `key,factor` (default 1) | Multiplies. *Write outputs* |
| `Divide` | `key,divisor` (default 1) | Divides; the result is always a float. Division by zero leaves the value unchanged and fires `OnStoreFull` |
| `Min` | `key,value` (default 0) | Stores the smaller of the current value and the operand. *Write outputs* |
| `Max` | `key,value` (default 0) | Stores the larger. *Write outputs* |
| `Clamp` | `key,low,high` | Confines the value to the range (reversed bounds are swapped). Fewer than three fields: ignored. *Write outputs* |
| `Toggle` | `key` | Inverts the value as a boolean and stores a `bool`. *Write outputs* |
| `Compare` | `key<op>value`, op one of `>=` `<=` `==` `!=` `>` `<` | Tests the key. Missing key: `OnKeyNotFound` (payload: key). Otherwise the *branch outputs* with the **stored** value as payload. No operator in the parameter: an error is logged and nothing fires |
| `TestValue` | as `Compare` | Legacy name for `Compare` (same handler) |
| `Exists` | `key` | *Branch outputs*: true if the key is present (payload: the key) |
| `Missing` | `key` | *Branch outputs*: true if the key is absent (payload: the key) |
| `SetObjectValue` | `key=value` (same forms as `SetValue`) | Writes to the object-local key of the firing entity. *Write outputs*, whose payload names the full object key. No firing entity: an error is logged |
| `GetObjectValue` | `key` | `OnValueRead`, or `OnKeyNotFound` (payload: the full object key; none when the parameter or the firing entity is missing) |
| `ClearObjectState` | — | Removes every object-local key of the firing entity. If any existed: `OnValueCleared`, then `OnKeyCleared` (payload: the entity's UUID) |

**Write outputs.** A refused write fires `OnStoreFull` (payload: the key). An accepted write fires `OnValueSet` (payload `key=value`), then, only if the stored value actually changed, `OnValueChanged` (same payload). A write is refused when the key is blank, when it would add a new key to a store already at capacity, when an explicit type does not fit, when the arithmetic is undefined (division by zero), or when the value is a number no store can hold (see *Value limits*). A full store still accepts writes to keys it already holds.

**Branch outputs.** True fires `OnTrue` then `OnCompareTrue`; false fires `OnFalse` then `OnCompareFalse`.

Arithmetic rules:

* A missing key, or a current value that is not numeric, counts as `0`; so `Increment` on a fresh key stores `1`. A non-numeric operand counts as `0` (as `1` for `Decrement`).
* Numeric strings are read as numbers, so a legacy `"4"` incremented becomes the integer `5`. Booleans count as `0` / `1`.
* Integer operands give integer results for everything except `Divide`.
* `Toggle`: a missing key or `null` becomes `true`; a bool is inverted; a number becomes `false` if non-zero, `true` if zero; the words `true/yes/on` become `false` and `false/no/off` become `true`; any other non-empty string becomes `false`.

## Outputs

| Output | Payload | Fired when |
| :--- | :--- | :--- |
| `OnValueSet` | `key=value` (none for `CopyFrom`) | Every accepted write |
| `OnValueChanged` | `key=value` | An accepted write changed the stored value or its type |
| `OnValueRead` | the value | `GetValue` / `GetObjectValue` found the key |
| `OnValueCleared` | key (or entity UUID) | A key was removed by `ClearKey` / `ClearObjectState` |
| `OnKeyCleared` | same | Legacy name; always fired immediately after `OnValueCleared` |
| `OnStoreFull` | key | A write was refused (see *Write outputs*) |
| `OnKeyNotFound` | key, when known | A read, comparison or copy targeted a missing key |
| `OnTrue` | stored value (`Compare`) or key (`Exists`, `Missing`) | A test passed |
| `OnFalse` | same | A test failed |
| `OnCompareTrue` / `OnCompareFalse` | same | Legacy names; fired immediately after `OnTrue` / `OnFalse` |

Payloads reach a connection only when its own parameter is blank (parameter pass-through). `OnValueRead → LogicCommand.RunCommand` with a blank parameter, for example, runs the stored string as a console command.

Change detection compares type as well as value: writing integer `1` over boolean `true` is a change, and so is `5` over `5.0`.

## Comparison semantics

The expected side is typed with the same rules as a stored value.

1. If either side is `null`: `==` is true only when both are null, `!=` is its negation, and every ordered operator is false.
2. If **both** sides are numeric — a number, a bool, or a string that is an integer or float literal — the comparison is numeric (`"10" >= 9` is true; `true == 1` is true).
3. Otherwise both sides are compared as text: case-sensitive equality, and lexicographic ordering for `>`, `<`, `>=`, `<=`.

The parameter is scanned for operators in the order `>=`, `<=`, `==`, `!=`, `>`, `<`, splitting at the first one found; a single `=` is not an operator.

## Live values

*New in 4.0.* These keys are never stored. `Compare`, `TestValue` and `GetValue` work them out at the moment they are asked, about the chain's **activator** (the player, when the player began it):

| Key | Value |
| :--- | :--- |
| `sees:<who>` | `true` when nothing solid is between the two pairs of eyes. It does not look at which way anyone faces, or how far |
| `distance:<who>` | How far apart they are, in units |
| `ground` | The height of the floor or terrain below |
| `fits:<who>` | `true` when a body of the activator's height has room at that place |
| `nearest:<kind>` | The UUID of the nearest entity of that kind (`monster`, `light`, `path_node`…), leaving out itself and any that are dead, hidden or disabled |
| `light` | How light it is where it stands, from 0 (dark) to 1 (well lit). Lamps, light volumes, fires and the sun or moon count, and walls stop them |
| `heat` | How busy the navigation is where it stands, from 0 (nobody passes) to 1 (the busiest place there is) |
| `busiest:<n>` | The busiest place (`busiest:1`), the next (`busiest:2`) and so on, as `x y z`. `heat:<n>` is how busy that one is |
| `prop:<key>` | One of the activator's own properties; for the player, `health` or `armour` |
| `dice:<name>` | The last result of the [LogicDice](https://github.com/ViciousSquid/Fio/wiki/LogicDice) of that name. `dice:<name>:5` is the fifth last; `highest`, `lowest`, `sum`, `average` and `count` work too |

`heat` and `busiest` need a navigation mesh with **Heat map** ticked (**Tools > Navigation**, the mesh's rows). Fio then counts how often monsters and players go along each link while you play. A flying monster is told of the flyers' meshes, a walking one of the others. Example: read `busiest:1` with `GetValue` and pass it on as `setprop guard walk_to {value}`, and the guard goes to stand where most people pass.

`<who>` is `player`, an entity's name or its UUID.

```text
Monster.OnHurt → State.Compare   (parameter: "distance:player < 200")
Monster.OnHurt → State.Compare   (parameter: "prop:health <= 25")
Monster.OnHurt → State.GetValue  (parameter: "nearest:path_node")
Button.OnTrigger → State.CopyValue (parameter: "dice:Lock,last_try")
```

A stored key of the same name wins, so no existing map changes. If there is no answer (nobody of that name, no such property), `OnKeyNotFound` fires. `Exists` and `Missing` look at stored keys only.

## Object-local state

`SetObjectValue`, `GetObjectValue` and `ClearObjectState` address keys namespaced by an entity's UUID: `@<uuid>/<key>`. The UUID is the chain's **activator**, falling back to the immediate source — so a monster's `OnDeath` routed through a LogicRelay still records against the monster. These are ordinary keys in the same store: they count towards capacity, appear in the editor table, and are read by `GetValue` with the full key.

## Value limits

A store holds only numbers it can save. Integers must lie in the signed 64-bit range (-2^63 to 2^63 - 1) and floats must be finite. A write whose value or arithmetic result would be `nan`, infinite or an integer outside that range (`SetValue x=1e999`, an `Increment` past the top) is refused and reported through `OnStoreFull`, like any other refused write. A value the parameter types explicitly as a string (`key:string=…`) is text and is not checked.

## Persistence

* **The store** outlives its world: when Play goes on in another world, every store goes along, and one that world has no LogicState for is kept until Play is back where there is one. With **Restore the world when leaving Play** on, each Play you start begins with the authored values; with it off, Stop leaves the stores as they are and the next Play of the open world goes on from there. Opening a world in the editor clears them. That is how state crosses a [WorldChanger](https://github.com/ViciousSquid/Fio/wiki/LevelChanger): the next world's LogicState of the same store name adopts it.
* **At the start** of a world, a store that already exists is used as it is, even one that `ClearAll` left empty; otherwise `initial_data` is copied. An entity with an empty `store_name` keeps its values to itself.
* **Loading a save game** puts each store's saved values back, exactly as they were.

### Persistent stores

Tick **Persistent** and the store outlasts Fio itself. Example: a player who took the left door last week finds the office changed today.

* **All of one name, or none.** Ticking or clearing the box does the same to every LogicState in the world with that store name, in one undo step. One that takes the name of a persistent store is ticked too.
* **In other worlds too.** A LogicState with the same store name in another world of the same game reads and writes the same file, without the box being ticked there. To keep it out of it, tick its box and clear it again. Worlds that belong to no game share their stores with each other in the same way.
* **An empty store name** keeps the values to that one LogicState.
* **In the editor** nothing is read or written while **Settings > Restore the world when leaving Play** is on: every Play begins as authored. Switch it off to try out persistent stores. A game package that is played always keeps them.
* **When.** The files are read as Play begins, and written when Play ends, when it goes on in another world, when a game is saved and when Fio closes.
* **Saved games** take all the persistence files of their game along. Loading one puts the stores back to what they were when it was saved, and brings back files that are missing. What a game's bots have learned since is kept.
* **In a networked game** the host's files count.
* Once there is a file, `initial_data` is no longer used. Example: add a key to it later, and those who have played before do not get it.

**The files** are in the folder `persistence`, beside `saves`. Each is called by the UUID of the LogicState that made it, such as `persistence/0b7e….json`, and says inside which store it is. A game's are in a folder of its own there, such as `persistence/game-Lost_Hills-1a2b3c4d`. To have a store begin again, delete its file while the world is not being played, or send it `ClearAll`. What the bots of a game remember is kept there in the same way.

```json
{
  "type": "logic_state",
  "pos": [0, 0, 0],
  "properties": {
    "name": "World", "id": "…", "type": "logic_state", "io_enabled": true,
    "store_name": "World",
    "initial_data": {"killed": 0}
  },
  "io_connections": [],
  "runtime_data": {"door": true, "killed": 0}
}
```

## Example

```text
Monster.OnDeath      → World.Increment   "killed"
World.OnValueChanged → World.Compare     "killed>=5"
World.OnTrue         → BossDoor.Open                 (fire once)
```

`OnValueChanged` carries `killed=<n>`, but the `Compare` connection has its own parameter, which takes precedence. `OnTrue` fires on the fifth kill and on every kill after it, so the door connection is marked fire-once.

## Source

`fio-rs/crates/fio-logic/src/store.rs` (the stores) and `values.rs` (types, comparison, arithmetic).

## See also

[Logic Entities](https://github.com/ViciousSquid/Fio/wiki/Logic-Entities) · [LogicDice](https://github.com/ViciousSquid/Fio/wiki/LogicDice) · [Triggers & The I/O Logic System](https://github.com/ViciousSquid/Fio/wiki/Triggers-&-The-I-O-Logic-System) · [Save Games](https://github.com/ViciousSquid/Fio/wiki/Save-Games)
