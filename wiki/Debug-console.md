> Applies to Fio 4.0.

# Debug console

The Debug Console is Fio's log viewer and command line. It shows every message of the engine, the I/O system and the AI, and it accepts the commands listed on the [Console commands](https://github.com/ViciousSquid/Fio/wiki/Console-commands) page. It is a tab down the edge of the Properties dock in the editor and a one-line overlay at the bottom of the 3D view during Play.

<img src="https://github.com/user-attachments/assets/86e1932d-bbda-49bc-b342-ecf08d436d15" width="800">

## Using it

### Opening the console

| Where | How | What opens |
| --- | --- | --- |
| Editor | The console key, or click the **Console** tab | The **Console** tab of the Properties dock. The dock is made visible if it was closed. Pressing the console key again switches back to the **Properties** tab. |
| Play | The console key | A command line across the bottom of the 3D view, with the mouse cursor released. *In 4.0* the newest messages show above it. Enter runs the command and closes it; Esc or the console key closes it without running anything. |

Entering Play switches the dock to the Console tab, and leaving it goes back to the tab you were on. The console is always there: 3.6's **Always Show IO Debug Console** setting is gone.

### Pinning it in Play

*New in 4.0.* The pin at the left of the console's top row keeps the console in view while you play. The game's picture is made shorter, and the console sits under it, with its **Properties** and **Console** tabs. Drag the edge between them to choose the height. The pin and the height are remembered. The pin is upright on orange when it is on, and a leaning outline when it is off.

* **To type**, press the console key. The mouse is freed, and the console keeps the keyboard from one command to the next. Esc, the console key or a click in the game goes back to playing.
* **To change tab**, pause the game (Esc) or press the console key, then click the tab.
* **Properties** shows the object that was selected when you pressed Play, as it is now: a [LogicState](https://github.com/ViciousSquid/Fio/wiki/LogicState)'s values change as the game changes them. Nothing on it can be edited in Play.
* [Kiosk mode](https://github.com/ViciousSquid/Fio/wiki/Native-Kiosk-Presentation) gives the game the whole window, pinned or not.

### The console key

The console key is the physical key below Escape, whatever character the keyboard layout prints on it. It toggles the console even while a text field or the pause menu has focus, and never types a character.

`[Shortcuts] key_console` in `settings.ini` names another key for the console during Play (default `` ` ``). The key below Escape opens it too.

### Entering commands

* Type a command at the `]` prompt (the empty line reads "Enter Command (or type help)") and press Enter. Empty lines are ignored.
* The command is echoed into the log as `] command` in bold orange, so the reply below it can be read against it.
* **Up / Down** walk the command history. Down past the newest entry clears the line.
* History is one list, shared by the console tab and the in-play command line, so a command typed in one can be recalled in the other. A command identical to the previous entry is not added again. History is held in memory only and is not saved between sessions.
* There is no tab completion. `help` prints the command summary.
* `condump` writes the console history to a text file ([Console commands](https://github.com/ViciousSquid/Fio/wiki/Console-commands)).

### Reading the output

Every message has a category, shown as a `[Category]` prefix and used for colour and filtering:

| Category | Colour | Typical source |
| --- | --- | --- |
| `IO` | light blue | I/O dispatch: outputs fired, inputs executed. See [Following the I/O](#following-the-io) |
| `Speaker` | light green | Speaker entities |
| `Trigger` | orange | Trigger brushes |
| `Door` | purple | Door brushes |
| `Timer` | pink | Logic timers |
| `MonsterAI` | deep orange | Monster combat, sight and attack decisions |
| `Pathfinding` | teal | Monster patrol and navigation |
| `Plugins` | blue | What the built-in plugins report |
| `Cutscene` | green; red when the message starts with `[CUTSCENE] FAILED:` | Cutscene loading |
| `Error` | red | Errors, including unhandled exceptions |
| `Warning` | yellow | Warnings |
| `Info` | white | Command replies and general messages |
| `Toasts` | orange | Every toast the editor shows (loads, saves, warnings, missing files), drawn as a card |
| `Renderer` | lavender | Changes of quality, and failures of the renderer; these are toasts, so they also show under `Toasts` |
| `Diceroll:` | gold | *New in 4.0.* Every roll and random number, as it happens: `[Diceroll:] Rolled a D9`, and its result unless that is to be silent. `dice 2d6 console` lets the dice fall here; see [LogicDice](https://github.com/ViciousSquid/Fio/wiki/LogicDice) |
| `Soma` | pale teal | *New in 4.0.* The physics world's messages, such as a body given a default mass |

A message logged under any other category name is shown in white and appears only under the **All** filter.

Other things you see in the log:

* **The start-up banner** (Fio's version, the website and the lines that go with them) is drawn in one frame and stays pinned at the top for 5 seconds after start-up. Then the console follows the newest line again.
* **Toasts** are cards in their level's colour (red errors, green successes and so on): a tinted body with an accent bar. The same toast again within 2 seconds adds a `×N` count to its card instead of a new card. An error card has a copy button that puts its text on the clipboard.
* **File names** in a message are drawn bold; the folders in front of them are not. Links are bold too, and nothing else is.
* **Groups**: the `missing` command's listing is drawn as one group in an outline.

### Following the I/O

During Play the console says what set off what. Choose **IO** in **Filter** to see nothing else. *New in 4.0:* each line also gives the value that was sent and who set it off, and an input that did nothing says why.

| Line | Meaning |
| --- | --- |
| `Trigger_1 entered by the player` | Something walked into a trigger (`left by` when it goes) |
| `button.OnTrigger -> door.Fire = 5 by walker` | An output reached its target: the input, its value, and who began it |
| `lamp.OnTurnedOff -> bell.PlaySound (delay 2s)` | The same, to happen in two seconds. A `[Delayed]` line follows when it does |
| `door.OnOpened (no connections)` | The output fired, and nothing is wired to it. **Filter Empty** hides these |
| `door.Opne: nothing done, a door has no such input` | The wire names an input that type does not have |
| `relay.OnTrigger: nothing sent, its I/O is switched off` | The entity's I/O is disabled |

Toolbar controls:

| Control | Behaviour |
| --- | --- |
| **Filter** | `All` or one category from the table above. Selecting an `Entity: <name>` entry (added by clicking an entity name) shows only messages containing that name. |
| **Filter Empty** | Hide messages containing `(0 connections)` or `(no connections` (on by default). |
| **Clear** | Empties the view and the logger's buffer. Same as the `clear` command. *In 4.0* the text size follows **Settings > Display > UI Font Size**. |
| **☰** | Shows or hides the **Hide** column on the right: Movers, Triggers, Doors, Monsters, Pathfinding, Cutscenes, Plugins. |

The Hide checkboxes work as follows. **Monsters**, **Pathfinding**, **Cutscenes** and **Plugins** hide the `MonsterAI`, `Pathfinding`, `Cutscene` and `Plugins` categories. **Movers**, **Triggers** and **Doors** hide `[IO]` lines whose source entity name starts with `Mover`, `Trigger` or `Door`; **Triggers** also hides `[IO]` lines from an unnamed source.

Entity names in a message (`Name.Input`, `Name (type=...)`, `'Name'`) are rendered as links. Clicking one filters the console to that entity; clicking it again returns to `All`. `http(s)://` and `github.com/...` URLs open in the system browser.

## Limits

The console keeps the last 1000 messages. A filter applies to them all, and the counter shows how many it lets through.

## Source

In `fio-rs/crates/fio-app/src`: `console.rs` (messages, categories, the command list and help), `console_ui.rs` (the tab and Play's command line), `console_text.rs` (colours, links and cards), and `console_cmds.rs`, `console_io.rs`, `console_view.rs` and `console_tools.rs` (the commands).
