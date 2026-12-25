> Applies to Fio 4.0.

<img width="50" height="50" alt="LogicDice" title="LogicDice" src="https://raw.githubusercontent.com/ViciousSquid/Fio/4.0-RUST-REWRITE/wiki/images/logic_dice.png" />

# LogicDice

`LogicDice` is a [logic entity](https://github.com/ViciousSquid/Fio/wiki/Logic-Entities) that answers questions of chance. An input asks it for a roll, a random number or the odds; an output comes back with the number. It remembers its last 50 results, and it can show each roll as small dice that tumble and land.

The dice themselves are part of the engine, so the same rolls can be made from the [console](#from-the-console), from the [command line](#without-a-window) and shown on a [GUI](#on-a-gui).

| | |
| :--- | :--- |
| `type` in the map | `logic_dice` |
| Editor icon | `assets/sprites/logic_dice.png`, in `assets/DiceRoll.fiopak` |
| Place it | 2D view right-click → Logic Entities → **LogicDice** |

![Every kind of die, as Fio draws them](images/dice.png)

## Dice in words

| Text | Rolls |
| :--- | :--- |
| `1d20` | one die of 20 sides |
| `2d6+3` | two dice of six, and 3 more |
| `1d20+1d4-1` | any dice and numbers, added or taken away |
| `1d20 14` | the same, with a **target**: 14 or more is a success |
| `1d20 14 advantage` | rolled twice, the better counts (`disadvantage`: the worse) |

After the dice, in any order, a roll takes any of these. They work alike in the console, on the command line and in the parameter of the input `Roll`:

| Word | Effect |
| :--- | :--- |
| `times 3` | that many rolls, 1 to 50 |
| `for the strong door` | what the roll is for; shown over the dice |
| `seed 7` | roll from this [seed](#seeds), this once |
| `silent` | keep the result quiet. The console still says that dice were rolled |
| `text` | the result as a line in the console |
| `console` | the dice fall in the [console](https://github.com/ViciousSquid/Fio/wiki/Debug-console), and the line follows |
| `window` | the dice fall in the **Dice** window |
| `view` (or `window view`) | the dice fall in a box over the game |
| `window Scoreboard` | the dice fall on the [GUI](#on-a-gui) of the object called *Scoreboard* |
| `scale 2` | dice and box twice as large (0.1 to 10) |
| `size 400x200` | the box this wide and high; the dice fill it, unless a scale is given |
| `speed 0.5` | the dice fall at half speed (0.1 to 10) |
| `hold 10` | the box stays this many seconds |

Nothing is ever rolled without a word. Each roll and each random number is announced in the console, and its result follows unless it is `silent`:

```text
[Diceroll:] Rolled a D9
[Diceroll:] Rolled 2D6+3 for the strong door
[Diceroll:] Result 13 (2d6+3: 4, 6)
```

A name of several words may stand in quotes: `window "Score Board"`. `--scale=2` means the same as `scale 2`.

## Properties

| Key | Type | Default | Editor | Meaning |
| :--- | :--- | :--- | :--- | :--- |
| `dice` | string | `1d20` | **Dice** | What `Roll` rolls |
| `target` | string | empty | **Target** | What a roll must reach for `OnSuccess`. Empty: neither success nor failure |
| `twice` | string | `no` | **Rolled** | `no`, `advantage` or `disadvantage` |
| `seed` | string | empty | **Own seed** | Its own [seed](#seeds), a number or a word. Empty: the map's |
| `disabled` | bool | `false` | **Disabled** | Rolls nothing until `Enable` |
| `show` | bool | `true` | **Show the roll** | The dice fall in a box over the game, and the console says the result. Off: the console says only that they were rolled |
| `label` | string | empty | **Words** | What the roll is for, over the dice |
| `box_scale` | string | `1` | **Scale** | How large the dice and their box are |
| `box_size` | string | empty | **Box** | The box's own size, as in `400x200` |
| `name`, `id`, `io_enabled` | | | | Common to all Things |

## Inputs

| Input | Parameter | Effect |
| :--- | :--- | :--- |
| `Roll` | empty, or [dice in words](#dice-in-words) | Rolls its own dice, or others this once |
| `Check` | a chance, `0` to `1` or `35%` | Rolls a d20 that succeeds this often, to the nearest twentieth |
| `RandomNumber` | `low,high` | Answers with a number from low to high: a whole one if both are whole |
| `Odds` | empty, a target, or `dice,target` | Answers how likely the target is, `0` to `1`, without rolling |
| `GetResult` | empty, `2` to `50`, or `highest`, `lowest`, `sum`, `average`, `count` | Answers with its last result, one further back, or that of all it has |
| `ClearResults` | | Forgets its results |
| `SetDice` | dice | Changes its dice |
| `SetTarget` | a number, or empty | Changes its target |
| `SetSeed` | a seed, or empty | Begins its random numbers at this seed; empty: back to the map's |
| `Enable` / `Disable` | | Whether it rolls |

## Outputs

`{value}` in a connection's parameter becomes the number. An empty parameter passes it on too; see [Triggers & The I/O Logic System](https://github.com/ViciousSquid/Fio/wiki/Triggers-&-The-I-O-Logic-System).

| Output | Value | Fired when |
| :--- | :--- | :--- |
| `OnRoll` | the total | at every roll, first of all |
| `OnRoll_1`, `OnRoll_2` … | the total | the roll came to that total. The dice's own totals have one each, if there are 20 at most |
| `OnSuccess` | the total | a roll reached the target |
| `OnFailure` | the total | a roll fell short of it |
| `OnResult` | the number | the answer to `RandomNumber`, `Odds` or `GetResult` |
| `OnNoResult` | | `GetResult` asked for a result there is not |

## Keeping results in a LogicState

A [LogicState](https://github.com/ViciousSquid/Fio/wiki/LogicState) can ask a LogicDice by name, without a wire from the dice. It reads these like keys of its own:

| Key | What it reads |
| :--- | :--- |
| `dice:Lock` | the last result of the LogicDice called *Lock* |
| `dice:Lock:5` | the fifth last |
| `dice:Lock:highest` | also `lowest`, `sum`, `average`, `count` |

```text
Button.OnTrigger → State.CopyValue   "dice:Lock,last_try"      keep the last result
Button.OnTrigger → State.CopyValue   "dice:Lock:sum,all_tries" keep the sum of them
Button.OnTrigger → State.Compare     "dice:Lock >= 14"         OnTrue or OnFalse
Button.OnTrigger → State.GetValue    "dice:Lock:highest"       OnValueRead
```

`CopyValue` stores the number, so it is still there after `ClearResults`, and goes along to the next world with the store. If there is no such dice or no result yet, `OnKeyNotFound` fires.

## On a GUI

In the [GUI Editor](https://github.com/ViciousSquid/Fio/wiki/GUI-Editor), **+** → **Dice** puts dice on a screen. It is an Image whose picture is `@dice`.

| Row | Meaning |
| :--- | :--- |
| **Whose rolls** | The name of the LogicDice whose rolls fall here. Empty: whoever rolled last, unless it was `silent` |
| **Words** | Whether the total and what it was for are written under the dice |

The dice are drawn by the same code as in the console, in the Dice window and over the game, so a roll looks the same on all of them. Three of them side by side make a slot machine.

A text on a GUI can say the result as well: `{Lock.total}`, `{Lock.faces}` and `{Lock.success}`, for the LogicDice called *Lock*.

## From the console

In the [Debug console](https://github.com/ViciousSquid/Fio/wiki/Debug-console) (all are in [Console commands](https://github.com/ViciousSquid/Fio/wiki/Console-commands#dice-and-random-numbers)):

| Command | Effect |
| :--- | :--- |
| `dice` | Opens or closes the Dice window |
| `dice 2d6+3 10 console` | Rolls, with any of the [words above](#dice-in-words) |
| `dice odds 2d6+3 10` | Says how likely that is |
| `dice results` | Lists the last 50 rolls |
| `dice clear` | Forgets them |
| `random 1 100` | A random number |
| `seed` | Says what the random numbers come from; `seed 1234` fixes it, `seed new` begins a new one at every Play |

A map can run these through a [LogicCommand](https://github.com/ViciousSquid/Fio/wiki/LogicCommand).

## Without a window

`fio-app` rolls without opening the editor, prints the result and ends:

```text
fio-app --roll "2d6+3 10" --times 3 --seed 1234
fio-app --odds "2d6+3 10"
fio-app --random "1 100"
```

## Seeds

Random numbers come from a **seed**. The same seed gives the same numbers in the same order.

* A Play you start in the editor has a new seed each time, so a map can look different every time.
* **Random seed** on the primary [Player Start](https://github.com/ViciousSquid/Fio/wiki/Player-Start) gives the map a seed of its own: every Play then rolls the same.
* A Play started by a script or a test has the seed `1234`.
* A LogicDice with a seed of its own rolls the same whatever else the map rolls.
* A [saved game](https://github.com/ViciousSquid/Fio/wiki/Save-Games) goes on where the numbers were, so loading it again does not change the next roll.

## Example: a room that changes at every Play

Nine looks from one die: three sets of flags, and three of lights. Each set is a [VisGroup](https://github.com/ViciousSquid/Fio/wiki/View-Filters-and-VisGroups), and all begin hidden. The dice are `1d9`, with **Show the roll** off.

```text
PlayerStart.OnPlayerSpawn → Look.Roll
Look.OnRoll   → every set        Hide
Look.OnRoll_1 → Flags 1, Lights 1  Show
Look.OnRoll_2 → Flags 1, Lights 2  Show
…
Look.OnRoll_9 → Flags 3, Lights 3  Show
```

`OnRoll` comes before `OnRoll_N`, so the old look is gone before the new one shows.

## In the map file

```json
{
  "type": "logic_dice",
  "pos": [0.0, 0.0, 0.0],
  "properties": {
    "type": "logic_dice", "io_enabled": true,
    "name": "Lock", "id": "5d1c6f0e-7f3a-4b7e-9f53-0a1f6f0c2b11",
    "dice": "1d20", "target": "14", "twice": "no", "label": "the lock",
    "show": true, "box_scale": "1", "box_size": "", "seed": "", "disabled": false
  },
  "io_connections": [
    {"output": "OnSuccess", "target": "Door", "input": "Open",
     "parameter": "", "delay": 1.5, "fire_once": false}
  ]
}
```

## Source

`engine/fio-dice` (random numbers, probability, dice), `engine/fio-logic/src/dice.rs` (the entity's inputs and outputs), `app/fio-app/src/dice_draw.rs` (how a roll is drawn) and `dice_ui.rs` (the window and the console).

## See also

[Logic Entities](https://github.com/ViciousSquid/Fio/wiki/Logic-Entities) · [LogicState](https://github.com/ViciousSquid/Fio/wiki/LogicState) · [LogicTimer](https://github.com/ViciousSquid/Fio/wiki/LogicTimer) · [LogicCommand](https://github.com/ViciousSquid/Fio/wiki/LogicCommand) · [Triggers & The I/O Logic System](https://github.com/ViciousSquid/Fio/wiki/Triggers-&-The-I-O-Logic-System) · [GUI Editor](https://github.com/ViciousSquid/Fio/wiki/GUI-Editor) · [Console commands](https://github.com/ViciousSquid/Fio/wiki/Console-commands)
