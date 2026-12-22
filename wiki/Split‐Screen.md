> This page describes Fio 3.6 (Python). For 4.0 (Rust), read **In Fio 4.0** first.

## In Fio 4.0

*Not in 4.0 yet.* `ss` and **F9** do nothing, and the setting for player 2's turn speed is saved but not read.

---

# Split-Screen

Split-screen puts a second local player in the running game. In Play, press **F9** or run the console command `ss` (Play only). Example: enter Play (F5), F12 for full screen, then F9.

- Player 2 spawns 32 units beside the last Player Start, facing the same way (`QtGameView._toggle_splitscreen`), and is handed to the logic thread as `player_runtime.player2`. Toggling off removes them.
- Player 2 is controlled with the cursor arrow keys or an attached gamepad (through pygame). With no gamepad Fio prints `[Gamepad] No gamepad connected – using arrow keys for P2` to the terminal it was started from; nothing is shown in the editor.
- Turn sensitivity: **File > Settings… > Split Screen > Turn Sensitivity**, stored as `[Controls] p2_turn_sensitivity`. The Settings box allows 30-500 degrees/s. The value is read when Play starts; with no value in `settings.ini` the game uses 10. See [Settings Window](https://github.com/ViciousSquid/Fio/wiki/Settings-Window).

## Limits

- Collectables are shared.
- Monsters target player 1 only.
- With **Show glasses** on (**File > Settings… > Play Modes**), each player sees the other's glasses. Player 2 always wears the default glasses; player 1 wears the style chosen in **Settings > Appearance**.
- Damage indicators are drawn for player 1 only, over the whole view.

_Thanks to StarlitWolf for suggesting this feature._
