# Fio Android Player

Create a world in desktop Fio, export a self-contained `.fiopak`, and open it in
the Android player. A world can contain one level or linked levels. The [archive
format](https://github.com/ViciousSquid/Fio/wiki/.fiopak-archive) is shared with the existing Windows x64/ARM64, macOS and Linux desktop
releases; Android reads its assets directly from the ZIP archive.

- [Installable ARM64 debug APK](fio-player-arm64-debug.apk)
- [Desktop-exported `_SHOWCASE.fiopak`](./_SHOWCASE.fiopak)
- [Validation results and outstanding checks](VALIDATION.md)

The committed APK is a signed **debug/test build**. `_SHOWCASE.fiopak` is a
separate download and is excluded from the APK. Worlds are drawn by Classic,
the desktop's renderer, on OpenGL ES 3.2.

## Android system requirements

| Component | Requirement |
| --- | --- |
| Operating system | Android 7.0 / API 24 or newer: the configured minimum, not a tested certification for every Android version |
| Processor | 64-bit ARM with the `arm64-v8a` ABI for the phone APK; 32-bit ARM is not included |
| Graphics | OpenGL ES 3.0 or newer and a working device GLES driver |
| Display and input | Landscape display with multitouch; the app runs fullscreen |
| Storage | Space for the installed app, original archives and up to two private copies of a world during replacement/import |
| Memory | Depends on world geometry, decoded textures, models and effects; no fixed RAM minimum has been benchmarked |
| Package access | Android's system document picker must be available; broad storage permission is unnecessary |

A recent ARM64 device with **4 GB or more RAM and at least 1 GB free storage**
is a practical starting recommendation, not a measured minimum or a performance
guarantee. Large worlds require more. The current phone APK is about 33 MiB
before Android installs and unpacks its runtime.

The separate **x86_64 debug APK** is for Android emulator testing. The phone APK
does not run on an x86_64 emulator. All packaged native libraries are checked
for 16 KiB page compatibility. That packaging check does not certify a phone's
graphics driver or performance.

Android 16 / API 36 has been exercised on the cloud's x86_64 software emulator.
Android 7.0 is the build minimum; the owner's Pixel 8a / Android 17 remains an
outstanding acceptance target. The app targets API 36. Python and its runtime
dependencies ship inside the APK; users do not install Python, Qt or ADB to play.

## Install and open a world

1. Download the ARM64 debug APK to the phone and open it. If Android asks,
   allow the browser or Files app to install from that source.
2. Copy `_SHOWCASE.fiopak`, or your own exported world, to the phone or another
   location accessible through Android's document picker.
3. Launch Fio Player, choose **Open world**, and select the `.fiopak`.
4. Wait for import and loading to finish. `_SHOWCASE` begins with a cutscene;
   movement becomes available when gameplay resumes.

Imports are copied to the app's private storage, with a **1 GiB package-size
limit**. Required assets are then read from ZIP entries; they are not unpacked
as a loose asset tree. The imported copy remains available to the running app
after the picker closes. Uninstalling the app removes its private files, so
keep the original world archive somewhere outside the app.

The Android player provides playback; authoring and package export take place
in desktop Fio. Playing a self-contained, transferred world does not require
an internet connection or USB debugging.

## Export portable worlds from desktop Fio

1. Save the starting level and any linked levels in the project.
2. Choose **Export Game Package...** in desktop Fio.
3. Resolve missing-map, cutscene or asset warnings before distributing the
   resulting `.fiopak`.
4. Transfer the same archive to the Android player or an existing desktop Fio
   release. No Android-specific texture conversion is required.

The exporter preserves linked-map paths, reads loose files and category archives
(loose files take precedence), follows OBJ/MTL and glTF companions, and includes
implicit stock gameplay sprites, effects and audio. Android has no installed
stock-world-asset fallback to conceal missing package content.

Required Python plugins must already be installed with the APK. Worlds cannot
carry executable Python plugins. The Android reader currently limits a single
asset entry to **128 MiB**, cumulative cached asset bytes to **512 MiB**, and a
map/JSON document to **64 MiB**. These are reader limits, not RAM budgets:
decoded images, meshes, simulation state and GPU allocations consume additional
memory.

## Shipped plugins: Deathmatch, Bigworld and Tidy

A `.fiopak` may not contain plugins, so the APK ships the same plugins as
desktop Fio: **Deathmatch** (multiplayer), **Bigworld** and **Tidy**. They run
unchanged on the player's shared engine and auto-enable for worlds that use
them. Images and models a plugin keeps in its own folder (CTF flags, Tidy's
book model and covers) are read from the installed plugin, never from a world.

To play a plugin's demo map, load it in desktop Fio (for example **Plugins →
deathmatch → Load Demo map** or **Load CTF map**), export it with **Export
Game Package...**, and open the `.fiopak` on the phone.

### Deathmatch (multiplayer)

| Desktop | Android player |
| --- | --- |
| Scoreboard overlay, Tab for the full table | Top-left leaders; hold **Scores** for the full table |
| Number keys 1/2 | **Weapon** cycles owned weapons (gamepad Y) |
| R after a match | **Restart** button after a match (gamepad left shoulder) |
| Console `addbot`, `removebot`, `fraglimit`, `dflaglight`; Restart Deathmatch | **Pause → Match…** (runs the same plugin commands) |
| Spectator dialog, `spectate` | **Pause → Spectator…**: free camera, previous/next, watch a player, join |
| LAN Multiplayer dialog | **Pause → LAN multiplayer…** |

Free-camera spectating uses the move stick to fly, **Jump** to rise, **Crouch**
to descend and **Sprint** to go faster. Other spectators appear as their
chosen glasses.

**LAN play** uses the plugin's own protocol, so phones, tablets and desktop
Fio join each other's games on the same Wi-Fi network (discovery UDP 27960,
game TCP 27961; up to eight players). To host, open the arena world, choose
**LAN multiplayer… → Host this world** after picking the game type and limit.
To join, open **the same world exported from desktop Fio** (its assets draw
the host's map), then tap a discovered game or enter the host's address. The
lobby shows this device's address for others to type. Match controls stay with
the host. Opening the pause menu while hosting pauses the match for everyone,
as on desktop; leave with **Leave LAN game**.

The APK requests `INTERNET`, `ACCESS_NETWORK_STATE`, `ACCESS_WIFI_STATE` and
`CHANGE_WIFI_MULTICAST_STATE` for LAN play only, and holds a Wi-Fi multicast
lock just while a lobby or LAN game is active.

### Bigworld and Tidy

Bigworld streams cells around the player exactly as on desktop. When a map
enables `show_cell_debug`, the cell statistics panel and minimap appear on the
HUD. Tidy plays as on desktop; its "Load demo map" menu action is an editor
command, so export its demo from desktop as above.

## Current playback and rendering

The player uses the existing engine's movement/collision, combat, AI, entity I/O,
moving brushes, cutscenes and linked-level simulation. Fixed simulation ticks and
AI run on the app thread. Playback includes audio, weapon and muzzle-flash HUD,
health/ammo display, touch controls, pause menus and GL context recreation.

Worlds are drawn by **Classic**, the desktop's renderer
(`engine/renderer/forward`), unmodified, on **OpenGL ES 3.2**
(`player/render/classic_view.py`). The player has no world renderer of its
own: what a world looks like on desktop in Play -- brushes, models, sprites,
effects, lights and shadows, fog, water, glass, decals, terrain, portals, GUI
screens -- is what it looks like here. `player/render/classic_gles.py` compiles
Classic's GLSL 3.30 shaders as GLSL ES 3.20 and maps its few desktop-only GL
calls and texture formats to ES ones; it is installed only on an ES context.
The player start's sign, editor artwork, is hidden.

Classic loads the engine's own assets (sprites, fonts, noise, the water normal
map, blood decals) by their project paths; staging copies them into the APK.
A played package's assets are read in place.

### Mobile performance

Android automatically selects `mobile` quality. It draws the world at
**native resolution**, into an offscreen target, then draws the HUD and touch
controls over it. It does not adapt the resolution: on a Pixel 8a the frame
time is the same (about 17 ms, held by the 60 Hz display) at 0.5× and 1×, and
its occasional spikes are CPU, so adapting only blurred the picture.
`--render-scale` still picks a lower fixed scale. Simulation
remains at the existing 60 Hz fixed timestep.

Mobile quality makes Classic with its **low-power lighting** (48 lights in the
main brush shaders), **512-pixel shadow maps** and a **256-pixel sky cube map**
(`player/render/quality.py`), and the desktop's **4096-unit** horizon; reference quality
uses Classic's defaults.

Compare presets in the staged development harness:

```sh
python -m player.main world.fiopak --quality mobile
python -m player.main world.fiopak --quality reference
python -m player.main world.fiopak --quality mobile --render-scale .5
```

`--render-scale` fixes the scale between 0.5 and 1; `--no-adaptive-resolution`
keeps a preset's starting scale. `HostConfig` exposes the same overrides for
Android builds. The existing validation intent reports frame interval, CPU
simulation/submission time, internal resolution, and Classic's draw calls,
shadow draws, visible triangles and per-pass CPU milliseconds. Submission time
does not measure GPU completion.

## Build APKs with GitHub Actions

The [Android Player Build workflow](../.github/workflows/android-build.yml) is
configured to validate desktop package compatibility, export worlds, test the
private Android runtime, run GLES/Core pixel checks, build ARM64 debug/release
APKs, and build/test an x86_64 APK with real `_SHOWCASE` picker and touch input.
Cloud-local checks and configured CI jobs are distinct; a workflow definition
does not establish that a GitHub run succeeded.

Matching pushes to `CANARY` trigger the workflow automatically. Open **Actions →
Android Player Build**, select the latest `CANARY` run and inspect its jobs. After
adding signing secrets, **Re-run all jobs** on that run builds with the current
secret values.

The current default branch, `3.0.0.1010`, does not contain this workflow. GitHub
requires a workflow on the default branch for manual `workflow_dispatch`.
Once it is available there, **Run workflow → CANARY**, or this CLI command,
can start a new manual run:

```sh
gh workflow run android-build.yml --repo ViciousSquid/Fio --ref CANARY
```

Relevant artifacts are `fio-player-debug-apk`,
`fio-player-release-signed-apk` or `fio-player-release-unsigned-apk`,
`fio-player-emulator-debug-apk`, `desktop-showcase-world`, and
`android-showcase-device-evidence`.

Debug APKs are signed automatically and installable without release secrets.
The ARM64 debug artifact contains `fio-player-arm64-debug.apk` and its SHA-256
file. Before publishing that artifact, CI verifies the signature, 16 KiB native
alignment and packaged player source hashes, then replaces the checkout's
`player/fio-player-arm64-debug.apk`. This replacement is local to the runner;
the workflow does not commit binaries back to GitHub.
An **unsigned release APK must be signed before installation**. Production
signing needs `FIO_ANDROID_KEYSTORE_BASE64`, `FIO_ANDROID_KEY_ALIAS`,
`FIO_ANDROID_KEYSTORE_PASSWORD` and `FIO_ANDROID_KEY_PASSWORD`.
Their presence and validity have not been verified from this cloud environment.
Follow [SIGNING.md](SIGNING.md) to create or reuse a permanent key, configure
secrets, sign locally, and verify the result. Keep the same signing identity for
future updates. A release signature cannot replace an installed debug build
signed with a different key.

**APK is the direct-download distribution format.** Google Play normally
requires an AAB; the current workflow produces APKs.

### Build locally on Linux

Install JDK 17 or newer, build-essential, autoconf, automake, libtool, libltdl-dev, pkg-config,
cmake, ninja, ccache, gettext/autopoint, patch, zip/unzip, and development headers
for zlib, libffi and OpenSSL. Use a host Python 3.12 virtual environment for the
CI-equivalent Buildozer toolchain.

On Ubuntu, `libltdl-dev` supplies the `LT_SYS_SYMBOL_USCORE` Autotools macro
required when python-for-android builds libffi. `libffi-dev` alone does not
supply it.

Install the Python build tools and build from `player/`:

```sh
python -m pip install buildozer==1.6.0 legacy-cgi setuptools 'cython==0.29.37'
cd player
APP_ANDROID_ACCEPT_SDK_LICENSE=True buildozer -v android debug
APP_ANDROID_ACCEPT_SDK_LICENSE=True buildozer -v android release
```

Build an emulator APK separately with
`APP_ANDROID_ARCHS=x86_64 APP_ANDROID_ACCEPT_SDK_LICENSE=True buildozer -v android debug`.
Do not run builds sharing the same private staging tree concurrently.

Outputs appear in `player/bin/`. The spec pins python-for-android, Android API
36 and NDK 29. It supplies Android CPython 3.14, pygame-ce 2.5.8, PyGLM 2.8.3
and the C++ runtime through the pinned/local recipes. First builds download
several GB; subsequent builds reuse native dependencies.

The local FreeType recipe uses the upstream 2.14.1 GitHub tag archive and its
exact pinned `dlg` submodule revision, then generates the configure files that
release source archives normally include. The OpenSSL recipe retains upstream
p4a's 3.3.1 version and build flags while downloading its official GitHub release
asset. All three archives have pinned SHA-256 checksums. This avoids additional
GNU/OpenSSL download hosts in restricted cloud environments.

## Development and verification

Use a normal-GIL CPython 3.14 environment with `requirements.txt` and pytest for
host runtime checks. From the repository root:

```sh
python -m player.tools.contract_fixture /tmp/universal.fiopak
python -m player.tools.export_playback_fixture /tmp/_ANDROID_PLAYBACK.fiopak
QT_QPA_PLATFORM=offscreen python -m player.tools.export_showcase /tmp/_SHOWCASE.fiopak
python -m player.tools.stage_runtime /tmp/fio-android-runtime
```

Choose a fresh staging directory for each revision. Run tests in that private
tree, which is the layout the app runs (the engine itself is the checkout's):

```sh
cd /tmp/fio-android-runtime
python -m pytest player/tests -q
python -m player.tools.verify_package /tmp/universal.fiopak
python -m player.tools.verify_package /tmp/_SHOWCASE.fiopak
PYOPENGL_PLATFORM=egl EGL_PLATFORM=surfaceless python -m player.tools.smoke_gles --fixture /tmp/universal.fiopak --evidence /tmp/fio-gles-images
PYOPENGL_PLATFORM=egl EGL_PLATFORM=surfaceless python -m player.tools.smoke_gles --quality mobile --fixture /tmp/universal.fiopak --evidence /tmp/fio-mobile-images
PYOPENGL_PLATFORM=egl EGL_PLATFORM=surfaceless python -m player.tools.smoke_gles --desktop --fixture /tmp/universal.fiopak
python -m player.main /tmp/_SHOWCASE.fiopak
```

For repeatable off-device workload counts, run from the staged tree:

```sh
PYOPENGL_PLATFORM=egl EGL_PLATFORM=surfaceless SDL_AUDIODRIVER=dummy python -m player.tools.profile_render /tmp/_SHOWCASE.fiopak --quality mobile --frames 120 --output /tmp/fio-mobile-profile.json
```

The JSON records Classic's draw calls, shadow draws and per-pass CPU time,
CPU simulation/submission time and render completion percentiles. Its completion
fence is benchmark-only. Software Mesa timings are not Pixel FPS; use on-device
traces to assess the same camera route and sustained frame-time percentiles.

Mesa EGL/GLES is required for the graphics checks. The Core harness is a
development check and does not replace desktop Fio. `smoke_gles` checks pixels
of Classic's frame (a package's texture, lit), a lost and recreated context,
the HUD, pause menu and touch controls, a packaged OBJ and a level change;
Classic's own rendering is covered by the desktop's renderer tests and goldens. The showcase exporter automation uses the real desktop editor,
loader and export dialog; it automates the destination chooser.

**Android runs the same Fio engine the desktop does.** `android_hooks.py`
stages every `engine/**/*.py` into Buildozer's private tree byte for byte, and
nothing is patched: what Android needs of the engine (analog movement axes,
models read from a package, AI stepped on the logic thread, a level-change
request) the engine provides to any host, and `player/world.py` sets the few
attributes that select it. Staging verifies each staged engine file against
the checkout and records its hash in `runtime-build.json` (`same_engine`), so
an APK whose engine differs from the checkout it claims is rejected.

The one arrangement staging makes is an address: entities and their I/O
(`things`, `io_system`, `io_handlers`, `state_values`, `portal_links`) still
live in `editor/` on the desktop, and the player ships no editor, so each is
copied -- unmodified -- into `engine/` and `editor.<name>` aliases it. The legacy
desktop reader `player/fiopak.py` is unchanged; Android uses
`player/runtime/fiopak.py`.

For a deliberate single-world developer build, `player/game.fiopak` or a
development `FIO_PACKAGE` path can supply a starting package. The committed
universal player instead uses the system picker.

## Phone testing and troubleshooting

Connecting USB to your computer does not expose the phone to this cloud
workspace. Install Android Platform Tools locally, enable USB debugging,
unlock the phone and accept the computer's debugging key. From the repository
root, with the APK and desktop export available:

```sh
adb devices
python -m player.tools.test_device player/fio-player-arm64-debug.apk player/_SHOWCASE.fiopak --output pixel-validation
```

Use `--serial SERIAL` for multiple devices or `--adb PATH` for a specific ADB
executable. The script installs without clearing data, opens the real picker,
waits for a stable spawn after the cutscene, sends forward/reverse touch
gestures, and saves screenshots, Fio logcat, the imported-world hash and JSON
results. It does not uninstall the app to bypass a signing-key conflict.
Validation logging requires an explicit test intent and a debuggable APK;
release builds ignore that flag.

For weapon pickup/HUD, effect and point-blank combat checks, run this separate
desktop-exported diagnostic world from the repository root:

```sh
python -m player.tools.test_playback player/fio-player-arm64-debug.apk /tmp/_ANDROID_PLAYBACK.fiopak --output fio-playback-results
```

Inspect screenshots alongside the JSON results. Python failures can offer a
native report-export dialog. For launch failures before Python starts, capture
`adb logcat -b crash -d` and a full `adb logcat -d` immediately after reproducing
the failure. Keep the APK/version, Android version and device model with the
report. Missing assets should be resolved in the desktop export, and signature
conflicts require the correct original signing key. See
[VALIDATION.md](VALIDATION.md) for known defects, completed checks and remaining
Pixel acceptance work.
