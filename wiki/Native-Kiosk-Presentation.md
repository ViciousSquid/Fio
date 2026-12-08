> Applies to Fio 3.6.0.0.

# Native Kiosk Presentation

Kiosk mode is Play in the game window, with all the editor's chrome hidden: `F12` in Play enters and leaves it, and a played [`.fiopak`](https://github.com/ViciousSquid/Fio/wiki/.fiopak-archive) starts in it. By default kiosk mode presents its frames through the editor's 3D view, a `QOpenGLWidget`: Fio renders into the widget's framebuffer and Qt then composites that image into the window on every frame, which costs an extra full-screen pass, a copy and a frame of latency.

With **native presentation** (`[Kiosk] native_surface = True`) kiosk mode draws on a native window of its own instead: Fio renders straight into that window's back buffer and swaps, with no composition step. It changes only the surface the frames are presented on. There is no second renderer, GL context, logic thread or copy of the world; what the game does to the world is there in the editor when kiosk mode ends.

| | |
| :--- | :--- |
| Setting | `[Kiosk] native_surface` in [settings.ini](https://github.com/ViciousSquid/Fio/wiki/settings.ini-Reference), `False` in the shipped file |
| Settings window | **Settings > Play Modes > Present the game on its own window (experimental)** |
| Console | `r_nativekiosk [on\|off\|toggle]`, `r_presentation [reset]` |
| Follows | The renderer choice: choosing HD_High turns it on, choosing another renderer turns it off |
| Fallback | If the native window cannot be used, kiosk mode carries on in the 3D view and the reason goes to the Debug Console |
| Code | `engine/kiosk_surface.py` (`NativeKioskSurface`, `PresentationStats`), `engine/qt_game_view.py` ("presentation target"), `editor/main_window.py` (`_begin_native_kiosk`, `set_kiosk_native_surface`, `kiosk_native_presentation_failed`) |
| Design notes | `docs/NATIVE_KIOSK_PRESENTATION.md` |
| Tests | `tests/visual/test_native_kiosk_presentation.py` (16 tests), run on every platform by `.github/workflows/play-click-native.yml` |
| Benchmark | `tools/bench_kiosk_presentation.py` |

## Turning it on and off

| Where | Effect |
| :--- | :--- |
| **Settings > Play Modes > Present the game on its own window** | Saved when the Settings window is closed with **OK**; used the next time kiosk mode starts |
| Console `r_nativekiosk on` / `off` / `toggle` | Saved at once. In kiosk mode the game switches presentation immediately. With no argument it reports the setting and, in kiosk mode, which surface is presenting. It is a user-only command: map logic (a `LogicCommand`) cannot run it |
| `settings.ini` | `[Kiosk] native_surface = True` or `False` |

### Coupling with HD_High

The setting follows the renderer choice, so a machine running [HD_High](https://github.com/ViciousSquid/Fio/wiki/HD_High-Renderer) presents kiosk mode natively without a second step:

| Where the renderer is changed | What happens to `native_surface` |
| :--- | :--- |
| **Settings > Display > Renderer** | The **Present the game on its own window** box is ticked when HD_High is chosen and cleared for any other renderer. The box can still be changed afterwards, before **OK** |
| The bottom bar's **Renderer** box | Set to `True` for HD_High, `False` otherwise, and saved |
| Console `r_renderer <name>` | When the active renderer changes: `True` for HD_High, `False` otherwise, and saved (the console prints `[Kiosk] native_surface = ...`) |
| A renderer that cannot start | The renderer setting goes back to the one drawing, and `native_surface` follows it |

Opening the Settings window shows the saved value, not a value derived from the renderer.

## Window modes

The native window takes the same game window mode as the editor window does in kiosk mode (**Settings > Play Modes > Display Mode**, or the pause menu's **Options > Video**):

| `[Kiosk] window_mode` | Native window |
| :--- | :--- |
| `Fullscreen` | Full screen |
| `Borderless` | A frameless window covering the whole screen |
| `Windowed` | `res_width` × `res_height`, limited to the screen's available area, centred |

While the native window presents, the editor window is hidden. Leaving kiosk mode destroys the native window and shows the editor again; the editor resumes at once, with no renderer recreated and no world reloaded.

## How it works

**One context, two surfaces.** The native window is a `QWindow` that owns no GL objects. Each frame the 3D view's own `QOpenGLContext` is made current on the window, framebuffer 0 is bound with the viewport set to the window's pixel size, the view's own `paintGL` draws the newest published frame (the HUD's `QPainter` draws on a `QOpenGLPaintDevice`), and the buffers are swapped. A second, shared context was rejected because VAOs and FBOs are per context.

**Presentation target.** While the native window presents, the 3D view's geometry (`width`, `height`, `rect`, `devicePixelRatioF`, `mapToGlobal`), focus, mouse capture and repaint requests answer for the window, so the paint path, HUD, picking and mouse look follow it unchanged. With no native window every one of these is the widget's own.

**Scheduling.** A frame is presented on the event loop's next turn after the logic thread publishes it, through one coalesced callback (not `QWindow.requestUpdate()`, which Qt delivers on a refresh-rate timer and which doubled frames).

**Input.** Key, mouse and wheel events the window receives are sent to the 3D view with `QApplication.sendEvent`, so they reach the editor's key handling and the same event filters. The play console's input line is shown as a frameless window over the game window.

**Entry.** Native kiosk mode starts only if each step succeeds:

1. The 3D view's context shares with its editor window's. `main.py` makes Fio's GL format the application default (`engine/gl_format.py`) so that it does; where a platform refuses to share, native kiosk mode is refused.
2. The window is created.
3. The context's and window's pixel formats match (renderable type, colour, depth, stencil, samples).
4. The window is shown in the kiosk window mode.
5. The context can be made current on it.

A failure at any step, or a present that fails during the game, leaves kiosk mode on the 3D view.

**Exit.** The context is made current on the widget again before the window is destroyed, and the widget's framebuffer, viewport and scissor are restored explicitly, so GL work done outside a paint (the decal tool, a renderer switch, uploads) does not inherit the native window's viewport.

## Measuring it

Both paths record the same timings for every presented frame (`PresentationStats`):

| Measure | Meaning |
| :--- | :--- |
| Interval | Time since the previous presented frame (p50, p95, p99; frames over 1.5 × the median count as doubled) |
| Render | `paintGL` CPU time |
| Present | Widget: Qt's composition and swap. Native: `swapBuffers` alone |
| Duplicates | Frames that showed the same publication as the frame before |
| Skipped | Publications superseded before any frame showed them |
| Latency | From the logic thread preparing the frame to its presentation returning |

`r_presentation` prints one line per path (`widget`, `native`) from the frames recorded so far (up to 1200 per path); `r_presentation reset` clears them. A short swap does not mean the frame reached the display sooner, since a driver may queue it and block later: judge by the interval, duplicates, skipped publications and latency.

For a controlled comparison, `tools/bench_kiosk_presentation.py` runs each path in a fresh Fio process, alternating widget and native, on the same map, window mode, size and scripted walk:

```bash
python tools/bench_kiosk_presentation.py --map maps/_SHOWCASE.json --seconds 30 --repeats 3 --mode Fullscreen --vsync on --json result.json
```

Options: `--map`, `--seconds`, `--warmup`, `--repeats`, `--mode Fullscreen|Borderless|Windowed`, `--size WxH` (windowed), `--vsync on|off`, `--json`.

## Platforms

`tests/visual/test_native_kiosk_presentation.py` passes in CI on Linux X11 (GLX and EGL, Mesa), Linux Wayland (sway), Windows (Mesa llvmpipe) and macOS. Native presentation has not yet been measured on a Snapdragon (Windows on ARM) device, which is the hardware it is meant to help; the widget path stays the default until it is. Where a platform cannot make the context current on a second window, kiosk mode uses the widget.
