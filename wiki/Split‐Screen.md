> This page describes Fio 3.6 (Python). For 4.0 (Rust), read **In Fio 4.0** first.

## In Fio 4.0

**F9**, or `ss` in the console, brings a second player into Play or takes them out. The two are equals: each has half the view, with their own health, weapons, ammunition, keys and HUD, and sees the other. In [Multiplayer](https://github.com/ViciousSquid/Fio/wiki/Multiplayer) choose **Local** and **2 players here** instead: the two then play the match, with bots and with friends.

| | Keyboard | Gamepad |
|---|---|---|
| Walk | `Up`, `Down` | Left stick; press it to run |
| Turn, look | `Left`, `Right` | Right stick |
| Fire | Right `Shift` | Right trigger |
| Use, pick up, drop | `Enter` | X |
| Next, previous weapon | `Page Down`, `Page Up` | Right and left bumper |
| Jump | Right `Ctrl` | A |
| Crouch | `End` | B |

These are the second player's; the first keeps the usual keys. A gamepad can be plugged in at any time and takes over from the keyboard.

- **Pickups** belong to whoever touches them. A key opens doors only for the player who has it.
- **Monsters** go for the nearest player they can see, and turn on the other when that one dies.
- **Triggers** act on whoever set them off.
- **Explosions** hurt both. Players' shots do not hurt each other, unless **Players hurt each other** is ticked on the primary [Player Start](https://github.com/ViciousSquid/Fio/wiki/Player-Start).
- **Dying** ends the game for one half only, until both are dead.
- **Sounds** are heard from the player nearest to them.
- **Saved games** keep both players.
- **Settings > Appearance > Player 2 > Turn Sensitivity** is in degrees a second. Unset, or 30 and below, counts as 150.

---

# Split-Screen

Split-screen puts a second local player in the running game. In Play, press **F9** or run the console command `ss` (Play only). Example: enter Play (F5), F12 for full screen, then F9.

- Player 2 spawns 32 units beside the last Player Start, facing the same way (`QtGameView._toggle_splitscreen`), and is handed to the logic thread as `player_runtime.player2`. Toggling off removes them.
- Player 2 is controlled with the cursor arrow keys or an attached gamepad (through pygame). With no gamepad Fio prints `[Gamepad] No gamepad connected – using arrow keys for P2` to the terminal it was started from; nothing is shown in the editor.
- Turn sensitivity: **File > Settings… > Split Screen > Turn Sensitivity**, stored as `[Controls] p2_turn_sensitivity`. The Settings box allows 30-500 degrees/s. The value is read when Play starts; with no value in `settings.ini` the game uses 10. See [Settings Window](https://github.com/ViciousSquid/Fio/wiki/Settings-Window).

## Limits

- Collectables are shared.
- Each player sees the other as the character chosen for them in **Settings > Appearance**.
- Damage indicators are drawn for player 1 only, over the whole view.

_Thanks to StarlitWolf for suggesting this feature._
