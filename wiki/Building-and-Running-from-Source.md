> This page describes Fio 3.6 (Python). For 4.0 (Rust), read **In Fio 4.0** first.

## In Fio 4.0

4.0 is written in Rust, in the `fio-rs` folder. It needs Rust 1.80 or newer, and on Linux the `libasound2-dev` package. Python is not needed.

```bash
cd fio-rs
cargo run --release -p fio-app
cargo run --release -p fio-app -- --map ../maps/Simple_Map_Test.json
```

| Option | What it does |
|---|---|
| `--map FILE` | Opens a map |
| `--play` | Starts Play |
| `--kiosk` | Starts Play filling the window |
| `--renderer Classic` or `Advanced` | Chooses the renderer |
| `--console "command"` | Runs a console command |
| `--frames N --screenshot out.ppm` | Draws N frames, saves the last one and ends |

When something goes wrong, Fio leaves `fio_crash.log`, or `fio_fault.log` when it was the graphics driver or another library that failed, on Windows too.

The parts are listed in `fio-rs/ARCHITECTURE.md`. There are no release builds of 4.0 yet.

---

# Building and Running from Source

## Requirements

- **CPython 3.13 or newer, with the GIL.** `python_runtime.require_supported_python()` stops start-up on anything older, and refuses free-threaded builds (3.13t, 3.14t) explicitly. Releases and most CI jobs use 3.14; the fast test tier also runs on 3.13.
- **OpenGL 3.3 core** (the surface format `main.py` makes the application default, `engine/gl_format.py`), 24-bit depth, 8-bit stencil.
- The pinned dependencies in `requirements.txt`:

```
PyQt5==5.15.11            (PyQt5-WinARM64==5.15.11.post1 on Windows ARM64)
numpy==2.5.3
Pillow==11.3.0
PyOpenGL==3.1.10
pygame-ce==2.5.8
PyGLM==2.8.3
```

```bash
python -m pip install -r requirements.txt
```

```bash
python main.py
```

On Linux the Qt/XCB and Mesa runtime libraries are needed; the list CI installs is in `.github/workflows/tests.yml`.

## What `main.py` sets up

In order:

- Clears `QT_PLUGIN_PATH` and `QT_QPA_PLATFORM_PLUGIN_PATH`.
- Sets `PYOPENGL_ERROR_CHECKING=0` unless `FIO_GL_DEBUG=1` (PyOpenGL otherwise calls `glGetError` after every GL call).
- Sets the thread switch interval to 1 ms: the UI/renderer, the logic thread and the monster AI are Python threads.
- Checks the interpreter (`python_runtime.require_supported_python()`).
- With `ANDROID_ARGUMENT` or `FIO_PLAYER` set it starts the standalone player instead of the editor; that needs the staged Android runtime ([Fio Player (Android)](https://github.com/ViciousSquid/Fio/wiki/Fio-Player-(Android))), not a plain checkout, and a desktop build says the player is not part of it.
- Replaces a `None` `sys.stdout` / `sys.stderr` (a windowed build) with `os.devnull`, so the first `print` cannot raise.
- Changes to its own directory (the executable's folder in a built Fio): `assets/`, `maps/` and `cutscenes/` are resolved against it.
- Installs the crash log before anything that can fail, including the PyQt5, NumPy and OpenGL imports: unhandled exceptions are appended to `fio_crash.log` and native crashes (a segfault in a GL driver or Qt) write every thread's stack to `fio_fault.log`, both beside the `settings.ini` in use.
- Turns on background terrain builds (`Terrain.BACKGROUND_BUILDS`).
- Indexes the `.fiopak` asset archives before Qt asks for the splash or icons (`prepare_asset_archives`, see [.fiopak archive](https://github.com/ViciousSquid/Fio/wiki/.fiopak-archive)).
- On macOS, when run from source, names the process "Fio" so the menu bar does not say "Python" (`macos_app.set_process_app_name`; a built `Fio.app` is named by its `Info.plist`).
- Reads `settings.ini` (a damaged file falls back to the defaults), makes Fio's GL format the application default with V-Sync from `[Display] vsync`, and applies `[Display] ui_scale`.
- Prepares Qt (`editor/desktop_style.prepare_qt`: high-DPI scaling, and on macOS the menus in the system menu bar unless `[Display] macos_native_menu_bar = False`), creates the `QApplication`, installs the editor style and font size.
- Installs an exception hook so an error in a Qt callback is reported in the Debug Console instead of ending the process.
- Shows the splash screen and builds the `MainWindow`.

## `settings.ini`

Fio's settings live in `settings.ini`. A source checkout uses the file in its own folder while that folder can be written; a built Fio (and a read-only checkout) always uses a per-user copy, seeded from the install's file the first time: `~/Library/Application Support/Fio`, `%APPDATA%\Fio`, or `$XDG_DATA_HOME/Fio` (normally `~/.local/share/Fio`). Autosaves, saves, exported packages and logs follow the same rule, and maps saved from a built Fio go to `Documents/Fio/maps` by default (`editor/user_paths.py`).

Most settings are set in **File > Settings...**; the file is written atomically, and a file that cannot be parsed is moved aside as `settings.ini.corrupt` and the defaults used. Every section and key, with its shipped value, default and where it is set, is listed in the [settings.ini Reference](https://github.com/ViciousSquid/Fio/wiki/settings.ini-Reference).

## Repository layout

| Path | Contents |
| --- | --- |
| `main.py`, `python_runtime.py` | Entry point; interpreter check. |
| `editor/` | The PyQt5 editor: main window, views, property editor, console, I/O system, packaging. |
| `engine/` | The runtime: logic thread and its runtimes, physics, tables, terrain, and `engine/renderer/`. |
| `plugins/` | The plugin API and the shipped plugins (`deathmatch`, `bigworld`, `tidy`). |
| `player/` | The standalone player (Android). |
| `macos_app.py`, `editor_styles.py` | macOS fit-ups (menu-bar app name, relative mouse look); the editor's control stylesheet. |
| `assets/`, `maps/`, `cutscenes/` | Stock content. |
| `packages/` | Where a source checkout exports game packages (made on the first export; not tracked). |
| `tests/` | The test suite ([Testing and CI](https://github.com/ViciousSquid/Fio/wiki/Testing-and-CI)). |
| `tools/` | Debug Tables, benchmarks, oracles, checkout comparisons, map generators, `pack_assets.py`, `package_e2e/`. |
| `docs/` | Design records and audits. |
| `wiki/` | The pages of this wiki, kept with the code. |

## Docker

`Dockerfile` builds an Ubuntu image with Python, Mesa, SDL2 and the XCB libraries; `docker-compose.yml` runs it against the host X server with `/dev/dri`. The compose file says so itself: it uses the host network and the host X11 socket and is **not** an isolation boundary.

## Release builds

`.github/workflows/build.yml` builds Windows x64, Windows ARM64 (on a native ARM64 runner, with the `PyQt5-WinARM64` wheel), macOS and Linux with **Nuitka 4.2.2** in `--standalone` mode (`--output-filename=Fio`), including the `engine`, `editor`, `plugins` and `PIL` packages and the `assets`, `maps`, `cutscenes` and `tools` folders, `assets/noise_3d.bin` (named explicitly), `settings.ini` and `editor/version.txt`. The standalone player is deliberately left out of desktop builds (`--nofollow-import-to=player`); the package reader and export asset collector the editor needs are in the engine (`engine/fiopak.py`, `engine/package_assets.py`).

- **macOS**: Nuitka makes the app bundle (`--macos-create-app-bundle`, `--macos-app-name=Fio`); it is ad-hoc signed, zipped with `ditto`, and also packed into a disk image with `dmgbuild` using `.github/macos-dmg/` (`dmg_settings.py`, `make_background.py`). `build.yml` releases the zip, `full-build-all-platforms.yml` the `.dmg`. `macos_app.py` is not a build step: it handles the menu-bar app name and relative mouse look at run time.
- **Release gate**: the `release` job needs `tests.yml` and `tests-windows.yml` to pass on the build commit, and all four builds, and must run from a branch named `X.X.X.XXXX_Latest` whose version matches `editor/version.txt`. See [Testing and CI](https://github.com/ViciousSquid/Fio/wiki/Testing-and-CI).
- `build-windows-arm64.yml` is a separate native Windows ARM64 build that compiles Qt and PyQt5 from source; `nuitka-build-console.yml` builds Windows x64 with a console.
- The Android APK is built by `android-build.yml` with Buildozer.

`clean.py` removes Python caches.
