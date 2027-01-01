> Applies to Fio 4.0.

# Sections

*New in 4.0.* A section is a part of a map that comes and goes as one. It is a brush that is only a box: everything the box touches belongs to it. Switch the section off and all of it is gone: not seen, not solid, and at rest. Switch it on and it is back, as it was.

Example: a house with a cellar. Draw a box brush round the cellar, make it a section, and tick **Only while a player is inside**. Nobody pays for the cellar until someone goes down the stairs.

## Making one

1. Draw a box brush round a part of the map and select it.
2. **View > Visibility > Sections > New from Selection.**
3. Name it. The name is written over its box in the 3D view.

## Its settings

On the section's own tab of the [Property editor](https://github.com/ViciousSquid/Fio/wiki/Property-editor), and under the list on the Sections tab:

| Setting | Key | What it does |
| :--- | :--- | :--- |
| **On at start** | `section_on` (`true`) | Whether it is there when Play starts. Off, it waits for `TurnOn` or `Toggle` |
| **Only while a player is inside** | `section_auto` (`false`) | A player inside turns it on; with nobody inside it is off. With friends, all players count, and so does a cutscene's camera |

## Switching it in Play

Wire anything to it: see [Triggers & The I/O Logic System](https://github.com/ViciousSquid/Fio/wiki/Triggers-&-The-I-O-Logic-System).

| Input | Output |
| :--- | :--- |
| `TurnOn`, `TurnOff`, `Toggle` | `OnTurnedOn`, `OnTurnedOff` |

Example: a trigger in the lift, `OnTrigger` → `Upstairs` `TurnOn`, and → `Downstairs` `TurnOff`.

## What belongs to it

- A brush, when its box overlaps the section's; a door or mover by all of its way.
- A thing, by where it stands. One that moves belongs to the section it is in now: a monster that walks into one that is off waits there.
- Where sections overlap, a thing stays as long as any one of them is on.
- Logic, player starts, path nodes, and a trigger wired to a section always stay: otherwise nobody could switch it on again.

## The Sections tab

**View > Visibility > Sections** lists the map's sections, with how many brushes and things each holds. Double-click a name to change it.

| Button | What it does |
| :--- | :--- |
| The tick | Shows or hides the section in the editor only. Nothing is saved, and it is no undo step |
| **New from Selection** | Makes the selected box brush a section |
| **Select** | Selects the section's box |
| **Select Members** | Selects all that belongs to it |
| **Make Plain Brush** | It is no section any more. What belonged to it stays |
| **Show All** | Shows every section again |

## Good to know

- Stop puts everything back. A [saved game](https://github.com/ViciousSquid/Fio/wiki/Save-Games) remembers which sections are on.
- They work on any map. On a [Big World](https://github.com/ViciousSquid/Fio/wiki/BigWorld-Plugin) map the streaming goes on as it does.
- In the map file a section is a brush with `is_section: true`.

Code: `sections.rs` in `engine/fio-sim/src` and in `app/fio-app/src`.
