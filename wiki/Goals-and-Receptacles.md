> Applies to Fio 4.0.

# Goals and Receptacles

*New in 4.0.* A **Goal** counts how much of something the player has done, and says so on the screen: lamps lit, books put away, laps run. A **Receptacle** is a shelf, a box or a bin that Props can be put into. They took the place of 3.6's [Tidy plugin](https://github.com/ViciousSquid/Fio/wiki/Tidy-Plugin).

Place both with a right-click on empty space in a 2D view: **Goal**, **Receptacle**. To see them at work, open `maps/Receptacle_Test.json` and press **Play**.

## Example: light ten lamps

1. Place a **Goal**. **Target**: `10`. **Words**: `Lamps`.
2. Wire each lamp's switch to it: `OnTrigger` → the Goal → `Add`.
3. Wire the Goal's `OnComplete` to a door → `Open`.

The screen says `Lamps: 3 / 10`, and at ten the door opens.

## Example: put the books away

1. Give each book, a **Prop Physics** that can be carried, the **Category** `book`.
2. Place a **Receptacle** just over the shelf. **Accepts category**: `book`.
3. Place a **Goal**. **Counts**: **Props put away**. **Target**: `all`. **Category**: `book`.

Pick up a book with **E**, look at the shelf and press **E** again. The books line up by themselves.

## Goal

| Setting | Key | Default | What it does |
| :--- | :--- | :--- | :--- |
| **Counts** | `counts` | Its inputs | **Its inputs** (`inputs`): what `Add`, `Subtract` and `SetCount` say. **Props put away** (`put_away`): the Props of its category that are in Receptacles |
| **Target** | `target` | `10` | How many. `all`: every Prop of its category that there is |
| **Category** | `category` | `any` | Which Props it counts |
| **Words** | `label` | none | The words before the numbers |
| **Show progress** | `show_hud` | on | The line on the screen. Several goals stand side by side; a finished one leaves after six seconds |
| **Achievement**: **Name**, **Text** | `achievement`, `achievement_text` | none | An achievement, given as the goal is reached |

| Input | What it does |
| :--- | :--- |
| `Add`, `Subtract` | So many more or fewer; 1 when nothing is said |
| `SetCount`, `SetTarget` | Sets the count, or how many it takes |
| `Reset` | From the start. It can be reached again |
| `Enable`, `Disable` | Off, it neither counts nor fires |

| Output | When |
| :--- | :--- |
| `OnProgress` | The count changed. Value: `3/10` |
| `OnComplete` | The goal is reached. Once, until `Reset` |

### Achievements

A goal with an achievement shows a card at the top of the screen when it is reached, once in each game. They are kept in `achievements.json`, beside [`settings.ini`](https://github.com/ViciousSquid/Fio/wiki/settings.ini-Reference). The console command `achievements` lists them, and `achievements clear` forgets those of this game.

## Receptacle

| Setting | Key | Default | What it does |
| :--- | :--- | :--- | :--- |
| **Accepts category** | `accepts` | `any` | Which category goes in. Capitals do not matter |
| **Capacity** | `capacity` | `24` | How many it holds |
| **Slots per row** | `slot_cols` | `6` | How many side by side |
| **Slot spacing** | `slot_spacing` | `28, 40, 0` | How far apart: across, up, and each row in front of the last |
| **Slot offset** | `slot_offset` | `0, 0, 0` | Where the middle of the first row is, from the Receptacle |
| **Rotation** | `rotation` | `0, 0, 0` | Turns the rows and what is put in them, in degrees. The middle number turns it about the upright |
| **Placement reach** | `reach` | `140` | How near the player's eyes have to be |
| **Disabled** | `disabled` | off | Takes nothing until its input `Enable` |

| Input | What it does |
| :--- | :--- |
| `Reset` | Sends every Prop in it back to where it was |
| `Enable`, `Disable` | Off, it takes nothing |

| Output | When |
| :--- | :--- |
| `OnObjectPlaced` | Something was put in. Value: how many are in it now |
| `OnFull` | It is full |

A Prop that is put away fires `OnPutAway`. Its input `Reset` puts it back where it was when Play began.

What is put away, and what a goal has counted, is kept in a [saved game](https://github.com/ViciousSquid/Fio/wiki/Save-Games).

## See also

[Prop](https://github.com/ViciousSquid/Fio/wiki/Prop) · [Entities (Things)](https://github.com/ViciousSquid/Fio/wiki/Entities-(Things)) · [Triggers & The I/O Logic System](https://github.com/ViciousSquid/Fio/wiki/Triggers-&-The-I-O-Logic-System)
