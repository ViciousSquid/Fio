> Applies to Fio 4.0.

# Kiosk Mode and Native Presentation

Kiosk mode is Play in the game window, with all the editor's panels hidden.

| | |
|---|---|
| Enter and leave | **F1** in Play (3.6: `F12`, which now turns the connection links on and off) |
| From the command line | `--kiosk` with `--map` and `--play` |
| Window mode | Fullscreen, borderless or a window of `[Kiosk] res_width` × `res_height`: **Settings**, or the pause menu's **Options > Video**. A change shows at once |
| Leaving the game | **Quit** in the pause menu asks first, and so does closing the window |

Kiosk mode stays on through a level change. What the game does to the world is there in the editor when it ends.

## Native presentation

3.6 could draw kiosk mode on a native window of its own (`[Kiosk] native_surface`, the console's `r_nativekiosk`), to save a copy of every frame. *In 4.0* Fio always draws straight to its own window, so the setting is kept but changes nothing.

`r_presentation` in the [console](https://github.com/ViciousSquid/Fio/wiki/Console-commands) prints frame timings.

## Source

`kiosk.rs` in `fio-rs/crates/fio-app/src`.
