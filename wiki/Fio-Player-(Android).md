> Applies to Fio 3.6.0.0.

# Fio Player (Android)

The **Fio Player** (`player/`) plays exported [`.fiopak`](https://github.com/ViciousSquid/Fio/wiki/.fiopak-archive) worlds on Android. Authoring and export happen in desktop Fio; the player only plays. The APK and the `player` package are both version `3.6.0` (`player/buildozer.spec` and `player.__version__`).

## Requirements (from `player/README.md`)

| | |
| --- | --- |
| OS | Android 7.0 / API 24 or newer (the configured minimum); targets API 36 |
| CPU | 64-bit ARM, `arm64-v8a`. A separate x86_64 debug APK exists for the emulator. |
| Graphics | OpenGL ES 3.0 or newer |
| Display | Landscape, multitouch, fullscreen |
| Permissions | `INTERNET`, `ACCESS_NETWORK_STATE`, `ACCESS_WIFI_STATE`, `CHANGE_WIFI_MULTICAST_STATE` (LAN play); worlds are opened through the system document picker |

Python and its dependencies ship inside the APK.

## Shared engine

The player runs Fio's own simulation: `player/world.py: PlayerWorld` hosts a `LogicThread` without Qt and steps it at 60 Hz, with the monster AI stepped by the same owner so nothing ticks a paused app.

The APK is built from a **staged copy** of the checkout (`player/tools/stage_runtime.py`). Every `engine/**/*.py` is copied byte for byte; nothing is patched. What Android needs of the engine (analog movement axes, models read from a package, AI stepped on the logic thread, a level-change request) the engine provides to any host. The one thing staging arranges is where five runtime modules live: entities and their I/O are still in `editor/` on the desktop, so the modules in `RUNTIME_MODULES` (`editor/things.py` as `engine.entities`, and `io_system.py`, `io_handlers.py`, `state_values.py`, `portal_links.py`) are copied, also byte for byte, into `engine/`, with thin `editor.*` aliases.

Staging fails if the staged engine has a module the checkout does not, if a source changes while it is being staged, or if any staged engine file differs from the desktop's. It writes a build receipt, `player/runtime-build.json`, with the SHA-256 of every staged source and `"same_engine": true`. Desktop sources are never modified, and the player cannot be run from a plain checkout.

## Loading a world

- A world opens from the start page's **Open a world (.fiopak)** (the system file picker) or by tapping a `.fiopak` in another app, which offers Fio Player (`player/fiopak_intent_filters.xml`; `AndroidDocuments` takes the intent, at launch or while the player runs). Providers rarely give a path with the extension, so the player is also offered for files of no known type, and refuses one that is not a world.
- `engine/fiopak.py: FioPackage` reads the archive in place (the reader is shared with the desktop editor; `player.runtime.fiopak` is an alias of it). Limits: 128 MiB an asset entry, 512 MiB of cached assets, 64 MiB a map or JSON document; an import is copied to private storage with a 1 GiB limit. A package that contains plugin code is refused: plugins must be installed with the APK.
- Assets resolve exactly, with `assets/` added or removed, in the conventional sub-folders, then by basename. `member()` and `load_json()` answer the engine's own package calls (packaged cutscenes).
- Each brush record is brought to the engine's in-memory layout on load, as the desktop does: play state dropped, an angled face's material on its plane, planes moved into the brush's own frame (packages carry map version 4, with world-space planes), and old tool-texture names renamed.
- A map saved before masses were in kilograms has its masses converted as it is read (`engine.prop_entity.legacy_record_in_kg`). An entity type the player does not know refuses the world (`Unknown entity type`).
- A map's terrain paint, packaged beside it as `<map>.paint`, is laid over the map as it is loaded.
- A file the package does not hold (a sound, a world image, an asset entry, a map) is reported once to the [missing-file list](https://github.com/ViciousSquid/Fio/wiki/Missing-Files) and printed as `[Missing] ...`; a missing image is drawn as a magenta checker and a missing sound is skipped.
- Level changes resolve inside the package (`resolve_map`), carrying the loadout.

## Renderer

The player draws worlds with [Classic](https://github.com/ViciousSquid/Fio/wiki/Renderer-Technical-overview), the desktop's renderer (`engine/renderer/forward`), unmodified; there is no [HD_High](https://github.com/ViciousSquid/Fio/wiki/HD_High-Renderer) on Android, and the player has no world renderer of its own.

- `player/render/classic_view.py: ClassicView` draws a frame as the desktop's 3D view does in Play: the logic publishes the frame (`LogicThread.publish_frame_now`, as its thread does on desktop), Classic's `render_scene` draws it, then the host passes shared with desktop (`engine/play_passes.py`: GUI screens, bullet marks, projectiles, alert icons, players' glasses). The player start's sign is editor artwork and is hidden.
- On OpenGL ES, `player/render/classic_gles.py` is installed first: Classic's GLSL 3.30 shaders are compiled as GLSL ES 3.20, the few desktop-only calls are mapped to their ES equivalents or skipped (`glPolygonMode`, `glDrawBuffer`, seamless cube maps, ...), and texture formats ES does not accept are given ES ones. It needs an ES 3.2 context.
- Classic loads the engine's own assets (sprites, fonts, noise, water normals, blood decals) by their project paths; staging copies them into the APK (`stage_runtime.classic_assets`). A played package's assets are read in place (`engine.asset_archives.set_package`).
- `player/render/renderer.py: GLESRenderer` owns the frame: the world drawn into an offscreen target and blitted up (at native resolution by default; adaptive resolution where a quality asks for it), the HUD and pause menu painted with PIL into one texture, and the touch controls. A lost GL context makes a new Classic and rebuilds the rest.
- `player/messages.py: Messages` shows a world's message lines (`message`, `message2`, `message3` from logic_command entities, and cutscene messages) in the HUD, as the desktop's play view does; the player has no console, so other commands a world queues are reported once in the log and not run.
- Quality levels (`player/render/quality.py`): `reference` (Classic's defaults, a 4096-unit horizon) and `mobile` (Classic's low-power lighting with 48 lights, 512 shadow maps and a 256 sky cube map; the same 4096-unit horizon and native resolution, not adaptive: on a Pixel 8a frame time is the same at 50% and 100%).

## Input, menus, plugins

Touch controls (`player/input/touch.py`) and gamepads (`player/input/gamepad.py`) feed `InputState`; Android Back opens the pause menu or steps out of a plugin page.

**Gamepads.** A Bluetooth or USB pad works once Android has paired it, with nothing to set up. Pads are read through SDL's game-controller API, which names each button by its place on the pad, so the buttons are the same on every pad: left stick moves, right stick looks, **right trigger** fires, **left trigger** or a **left-stick click** sprints, **A** jumps, **B** crouches, **X** uses, **Y** changes weapon, **Start** pauses, **View/Select** holds the scoreboard, and **left shoulder** restarts a finished Deathmatch match. In the menus the D-pad or left stick picks an item (outlined in orange), **A** chooses it and **B** goes back. While the pad is in use the touch controls are hidden; touching the screen brings them back. Prompts name the button for what is in use: `[X] Open` on an Xbox-style pad, `[Square] Open` on a PlayStation pad, `[Use] Open` on touch (the engine's prompts say `[E]`, the desktop's key). The APK ships the same plugins as desktop -- [Deathmatch](https://github.com/ViciousSquid/Fio/wiki/Deathmatch-Plugin) (LAN included), [BigWorld](https://github.com/ViciousSquid/Fio/wiki/BigWorld-Plugin) and [Tidy](https://github.com/ViciousSquid/Fio/wiki/Tidy-Plugin) -- which run unchanged on the shared engine through `player/plugin_host.py`; their screens are drawn by `player/plugin_ui/` (lobby, arena, scoreboard, menus, BigWorld panel).

## Building and testing

`.github/workflows/android-build.yml`:

| Job | Proves |
| --- | --- |
| `validate` | Desktop export of a contract world, the showcase and `Wet_Decal_Test`; staging; `player/tests`; `verify_package` on each (reader, every referenced asset, a simulation step); `smoke_gles` in desktop-GL, GLES and mobile-quality modes under Mesa. |
| `apk` | Debug and release APKs with Buildozer (`player/buildozer.spec`, pinned recipes in `player/p4a-recipes/`), native libraries checked. |
| `emulator` | The x86_64 APK installed on an Android emulator; the showcase opened and moved through with touch input, and `Wet_Decal_Test.fiopak` opened too (`player/tools/test_device.py`). |

On a development host:

```bash
python -m player.tools.stage_runtime /tmp/fio-android
```

```bash
cd /tmp/fio-android && PYOPENGL_PLATFORM=egl SDL_AUDIODRIVER=dummy python -m pytest player/tests -q
```

`tools/package_e2e/` runs a world built in the editor through a pristine desktop install and this staged runtime and compares the engine's dense tables ([Testing and CI](https://github.com/ViciousSquid/Fio/wiki/Testing-and-CI)).
