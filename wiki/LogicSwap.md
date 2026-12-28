> Applies to Fio 4.0.

<img width="50" height="50" alt="LogicSwap" title="LogicSwap" src="https://raw.githubusercontent.com/ViciousSquid/Fio/4.0-RUST-REWRITE/wiki/images/logic_swap.png" />

# LogicSwap

`LogicSwap` is a [logic entity](https://github.com/ViciousSquid/Fio/wiki/Logic-Entities) that swaps things of a map for others: models, textures, cables or whole groups. It holds the whole list of what may change and into what. You make that list in the editor and it is saved with the map; Play only reads it, and Stop puts everything back as you made it.

It swaps as Play starts, and whenever a trigger, a button or any other output says so.

| | |
| :--- | :--- |
| `type` in the map | `logic_swap` |
| Editor icon | `assets/sprites/logic_swap.png` |
| Place it | 2D view right-click → Logic Entities → **LogicSwap**, or select things, right-click → **Swap these...** |

## In four steps

A new LogicSwap shows **Start here** at the top of its page, with a button for the step you are at. After that the same place says what is most useful next, or what is wrong. **?** opens the guide again.

The page also takes the room of the Asset Browser, so that the guide, the targets and the looks stand side by side. The Asset Browser is back when you select something else. **Shrink** and **Expand** in the title bar change that, for [Navigation](https://github.com/ViciousSquid/Fio/wiki/Navigation) too, and Fio remembers it.

1. **Choose what can change.** Press **Pick targets**, on its page or in the toolbar over the 3D view, and click things in the 3D view or a 2D view. Targets have a green tick. Another click takes one off. Esc, a right click or the button ends it. Targets can be Props, physics Props, brushes, [decals](https://github.com/ViciousSquid/Fio/wiki/Decals), the path nodes of a [cable](https://github.com/ViciousSquid/Fio/wiki/Entities-(Things)) and [VisGroups](https://github.com/ViciousSquid/Fio/wiki/View-Filters-and-VisGroups)
2. **Say what it becomes.** The guide asks it of each model, texture and cable you picked: *Oil_Drum becomes...* Leave out what should stay. The answers are a **look**, beside one that is the map as you made it. **Another look** asks again for the next one
3. **Say when.** Leave **Swap as Play starts** ticked, or wire something to the input `Swap`, or both
4. **See it.** ◀ and ▶ show each look in the 3D view. Your map stays as it is

### Groups that take turns

Some things come and go together: one set of flags in one Play, another set in the next. Pick the first set and press **Make it a group**, then pick the next one and press it again. Only one group is there at a time. For a time when none is there, press **The other time, nothing is there**. The groups are ordinary [VisGroups](https://github.com/ViciousSquid/Fio/wiki/View-Filters-and-VisGroups).

## Looks

A look has a name and any number of rows:

| Row | Replaces | With |
| :--- | :--- | :--- |
| **Model** | a model that targets have | another model. A cardboard box can become a filing cabinet |
| **Texture** | a texture on targets: of a Prop, on the faces of a brush, or a decal's picture | another |
| **Cable** | a cable of this style | another style, and a colour. Fairy lights can become bunting |
| **Group** | | shows this VisGroup, and hides the others that rows name |

* Leave the left side at **Any** to replace whatever is there.
* A look without rows is the map as you made it. Keep one if that should come up too.
* **Chance** is a weight. Example: 1, 1 and 2 are 25%, 25% and 50%. A look of chance 0 is never picked, but `SwapTo` still gives it.
* **Only when** is a condition on a [LogicState](https://github.com/ViciousSquid/Fio/wiki/LogicState): `Story.visits >= 1`. While one or more conditions hold, the pick is among those looks alone. Otherwise it is among the looks without a condition. A key that is not there yet never holds.

**Looks go to them** says how targets share them:

| Choice | What happens |
| :--- | :--- |
| **One for all** | one look is picked, and all targets have it |
| **Each its own** | every target gets a pick of its own |
| **Deal out** | the looks are dealt like cards, as many of each as its chance says. Example: 60 chairs with three looks of chance 1 are always 20 of each |

## Trying it out

**Roll** picks looks by chance as Play does, and the 3D view shows them. **Lock** keeps that roll: the next Play begins with the same, until you unlock it. **Stop** shows the map as it is again.

## Properties

| Key | Type | Default | Editor | Meaning |
| :--- | :--- | :--- | :--- | :--- |
| `targets` | list | empty | **Targets** | The UUIDs of what may change |
| `looks` | list | empty | **Looks** | `name`, `chance`, `when`, and `rows` of `what`, `from`, `to`, `colour` |
| `pick` | string | `one` | **Looks go to them** | `one`, `each` or `deal` |
| `on_play` | bool | `true` | **Swap as Play starts** | |
| `no_repeat` | bool | `false` | **Never the same twice running** | `Swap` picks another look than the one there is |
| `unseen` | bool | `false` | **Only when nobody's looking** | The change waits until no player sees any of it. See [below](#only-when-nobodys-looking) |
| `disabled` | bool | `false` | **Disabled** | Swaps nothing until `Enable` |
| `name`, `id`, `io_enabled` | | | | Common to all Things |

## Inputs

| Input | Parameter | Effect |
| :--- | :--- | :--- |
| `Swap` | | Picks a look by chance |
| `SwapTo` | a look's name, or its number from 1 | Gives this look, whatever its chance or condition |
| `Next` | | The look after the one there is |
| `Restore` | | Everything as it was made |
| `Enable` / `Disable` | | Whether it swaps |

## Outputs

| Output | Value | Fired when |
| :--- | :--- | :--- |
| `OnSwapped` | the look's name | the targets have been given a look |
| `OnSwapped_1`, `OnSwapped_2` … | the look's name | that look was given: the first, the second ... |

## Examples

**The office you come back to.** A LogicState called `Story` is **Persistent** and counts visits. The office's LogicSwap has a look *Later* with **Only when** `Story.visits >= 1`: the plants have grown and the calendar shows another month.

```text
PlayerStart.OnPlayerSpawn → Story.Increment   "visits"   (after 1 second)
```

The LogicSwap reads the store as Play starts, before the wire counts this visit.

**Something moved behind you.** Tick **Only when nobody's looking**, and wire a trigger in the corridor:

```text
Trigger.OnTrigger → Office.Next
```

**A button that repaints the hall:**

```text
Button.OnTrigger → Hall.SwapTo   "Orange"
Hall.OnSwapped   → Speaker.PlaySound
```

**By dice.** A [LogicDice](https://github.com/ViciousSquid/Fio/wiki/LogicDice) can pick the look by its total: `Dice.OnRoll → Hall.SwapTo`, with the parameter `{value}`.

## Only when nobody's looking

The look is picked when the signal comes. It is given at the first moment when no target that changes is in a player's view: behind them, or behind a solid wall. All targets change together. Another signal before that replaces the choice, and `Disable` drops it. A target seen in a mirror or through a portal counts as unseen.

## Good to know

* A Prop that was moved in Play changes where it is now. A physics Prop gets the new model's shape, and keeps its own mass.
* A new model that would stand in a wall or in somebody is not put there: that Prop stays as it is.
* A Prop that a player carries, or that turns, keeps the shape it had for collisions.
* [Saved games](https://github.com/ViciousSquid/Fio/wiki/Save-Games) keep what was swapped.
* Looks are loaded when Play begins, so a swap does not make the game stop for a moment. Between swaps a LogicSwap costs nothing.
* [Autocaulk](https://github.com/ViciousSquid/Fio/wiki/Autocaulk) hides no face that a look could uncover.
* Fio tells you at load of a file that is missing from any look, also from one that is seldom picked.
* A game package holds the files of every look.
* When you play with friends, everybody sees the host's pick.
* Copy a LogicSwap together with its targets, and the copy swaps the copies.

## In the map file

```json
{
  "type": "logic_swap",
  "pos": [0.0, 0.0, 0.0],
  "properties": {
    "type": "logic_swap", "io_enabled": true,
    "name": "Hall", "id": "0b9f3a52-5f0e-4d0f-8f5e-0d6b7a1c2e44",
    "targets": ["6a1c...", "91fe..."],
    "looks": [
      {"name": "As made", "chance": 1, "when": "", "rows": []},
      {"name": "Orange", "chance": 2, "when": "", "rows": [
        {"what": "texture", "from": "carpet_green.webp", "to": "carpet_orange.webp"}
      ]}
    ],
    "pick": "one", "on_play": true, "no_repeat": false,
    "unseen": false, "disabled": false
  }
}
```

## Source

`engine/fio-logic/src/swap.rs` (what the list says and how a look is picked), `engine/fio-sim/src/swaps.rs` (what it does in Play), `app/fio-app/src/swap_ui.rs`, `swap_guide.rs` and `swap_pick.rs` (its page).

## See also

[Logic Entities](https://github.com/ViciousSquid/Fio/wiki/Logic-Entities) · [LogicState](https://github.com/ViciousSquid/Fio/wiki/LogicState) · [LogicDice](https://github.com/ViciousSquid/Fio/wiki/LogicDice) · [Variations](https://github.com/ViciousSquid/Fio/wiki/Variations) · [Triggers & The I/O Logic System](https://github.com/ViciousSquid/Fio/wiki/Triggers-&-The-I-O-Logic-System) · [VisGroups](https://github.com/ViciousSquid/Fio/wiki/View-Filters-and-VisGroups)
