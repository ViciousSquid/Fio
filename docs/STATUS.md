# Fio status

A subsystem is **done** only when it compiles and has meaningful tests.

**Nothing is compared with Python any more (owner, 2026-12-26).** Fio 4.0 is a clean break. The recordings of Python Fio
(`tests/diff/fixtures`), the tests that read them and the `platform-libm` feature are deleted; what is said of them below is how
things were when it was written. The tests hold Fio to what is written in them, or to recordings Fio made of itself
(`tests/diff/README.md`).

**This file is a diary, newest first in each part. An older line saying something is missing or not ported may have been
overtaken since: PARITY.md has where each part stands.**

**What is taken is heard, and Rage is seen at the edges of the screen (owner, 2026-12-29), Rust only:** `Pickups::taken` plays
`collect.ogg` or `collect_weapon.ogg` from whoever took it, and a player's is a noise for monsters (`pickup`, as loud as a splash);
`itemspawn.ogg` sounds where a pickup, barrel, player or monster comes back and where a LogicSpawner makes something. Who looks on
(noclip and `notarget`) collects nothing. Tests: `engine/fio-sim/tests/pickup_sounds.rs`. The console's `overlay` puts writhing embers
round the edges of somebody's screen (`fio-app/src/overlay.rs`, painted over the view with egui, no part of the renderer; saved with the
player, a monster's is its property).

**Players' own shadows (on trial, off), Rust only:** `playershadows` (row "Player shadows", Off at every level): the 12 nearest players
and monsters within 1,800 units throw their picture as a shadow, away from each lamp and the sun (`passes/sprites.rs`, `shade_fs`,
`MOST_SHADES`). It takes away light that is there already, so it shows most where one lamp is much the brightest, and hardly at all where
many light the same place, or none does. Measured in `DM_Retro` (M5, 1920x1080, full lighting): one fighter near the camera costs 1.1 to
1.6 ms a frame, eight together 10.5 to 12.8 ms, on top of about 10. The round shadow under everybody's feet is another thing and is always there (`sprites.rs`, `blob`).

**Blood and spit go along with the brush they are on (2026-12-29), Rust only:** `combat.rs`, `LiesOn`: a mark keeps the brush and
where that was when it was made, and is drawn carried from there. Test: `a_mark_goes_along_with_its_brush`.

**Sml health (owner, 2026-12-29), Rust only:** `collect_type` `sml_health`, shown as Sml health; `health` is shown as Med health
and is what it was. 5 health, up to 1.2 times the maximum (`players::OVER_MAX`), and over the maximum 1 a second goes, from 1 s
after the last (`Vitals::run_down`; of monsters `Pickups::over`, those that collect health). Saved: `over_left` of each player,
`over_health` of monsters. It is no hit: no damage number. Those within 160 of each other do a Mexican wave towards
the viewer (`fio-app/src/health_wave.rs`, `PickupRow::waves`), one alone bobs: the picture only. Med health is left while one has the maximum or more (owner, 2026-12-29). Multiplayer's bots
take it in passing (`Kind::Small`). Tests: `engine/fio-sim/tests/sml_health.rs`. No map has any yet.

**Play with: a map of one's own that is always played in a package's game (owner, 2026-12-29), Rust only:** `play_with` on the primary
Player Start (`fio-app/src/play_with.rs`). Absent: Automatic, by the map's name. A package offers itself with the data file
`game/data/own_maps.txt` (kit, rules file, choices, names); Fio knows no package by name. The Play button and F5 (`App::play_own`)
read the editor's `level_data` as a `Guest` that is `of_editor`, put the kit in, set the editor's document aside whole (`Parked`: the
`Editor` itself, camera, 2D views, windows) and play; `own_match_over`, called where Play stops, puts it back. While the match goes on in
another world of the package (`stop_to_go_to`) it stays aside. What is chosen is said at the end of the rules file for that Play
(`say_own_match`). A map with all of the kit's LogicStates gets no kit (`guest_map::made_for`). Everything else that starts Play
(`toggle_play`: `--play`, the console's `play`, recording navigation) plays the map by itself; `--match` is the button. What bots learn of
the map's navigation in a match is not put into the document. Multiplayer's menu knows such maps by the same names, not by what a map file
says: it is not read for that. Tests: `play_with_tests.rs`.

**Everybody has the same map (owner, 2026-12-29), Rust only:** `fio-app/src/net_same.rs` marks what the host plays, `fio-net`'s party asks for
the same (`Same`, `Played`, `Do::Ask`, `Event::Asked`; `ANSWER_BY` 20 s). The mark of a map is the SHA-256 of its level as the
editor holds it once it was read, keys in order, numbers by value, ids by which object they are (a map without ids gets others at
each opening), without `created`, `visgroups`, `cordon`, `logic_graph`. A package's is that of its file, and its own maps are marked by it.
Marks are worked out on a thread (`fio-mark`) and kept: of a file by its size and time, of the editor's map by document and revision.
`App::net_lets(Go)` is before every start of Play and `App::load` for Play: with nobody in it does nothing; else what was wanted waits
for the answers. A map name from another machine is looked for by `App::maps_called` only. Not covered: navigation files (bots walk by the
host's or their own), and textures. A client that says it has the mark it was told is believed: this keeps friends from playing
different maps, not cheats out. Tests: `party::tests`, `net_same_tests.rs`.

**The folders were moved (2026-12-24).** What was in `fio-rs/` is at the top of the repository now: `fio-rs/crates/*` in
`engine/`, `editor/`, `app/` and `tests/`, `fio-rs/diff` and `fio-rs/bench` in `tests/`, these documents in `docs/`.
Files deleted before that (`diff/python/`, `tools/`, `bench/run.py`) are named as they were: look for them under `fio-rs/`
in `5c9c59b3`.

**Python Fio was deleted from this branch (2026-12-24).** The scripts and `.py` files named below are in `5c9c59b3`.

**Multiplayer has six arenas (2026-12-30):** `DM_Retro`, `DM_Fan`, `CTF_Tunnel`, `CTF_Hexagon`, `CTF_Fortress` and `crossfire`
(`game/data/arenas.txt`). `CTF_Fortress` and `crossfire` are in the package alone, the others in `maps/` too. What follows is of the day the
first two came.

**Multiplayer's two new arenas (owner, 2026-12-27), Rust only:** `CTF_Tunnel` and `DM_Retro` are in `maps/` and, frozen, in
`sdk/examples/multiplayer/maps`. Both have been through Autocaulk's check and through one by the renderer: every hidden face
drawn magenta, 270 views from the navigation's places, nothing wider than the seam between two brushes. A match on each was
watched bot by bot (who stands still, where, with what order) and what held them was mended: empty pickups waited for, a lift
waited for behind its shaft, a lift boarded after a respawn elsewhere, `TouchTest` that knew only the player, two slots
in the map. The bots practised 32 matches there. In DM_Retro, four matches of 15 minutes, four bots with what they
had learned against four without, both ways round: 549 kills to 283. The same day DM_Retro got other items (the launcher alone
in its area, four shotguns, rockets apart from shells), both portals of CTF_Tunnel became doors of light, and the sky's light is
worked out for the whole of a big map once instead of around the camera: that window was what made a step through a portal flash. Any map of the maps folders is played too
(`app/fio-app/src/guest_map.rs`: `map <file> with <kit>`).

**Frozen for the owner's audit (2026-12-23):** `AUDIT.md` says what is new since the build frozen before, how older maps
were shown to play the same, what was attacked and mended, and what is not tested. Navigation (`fio-nav`), a game's own
code (`fio-game`, `sdk/`) and the example Deathmatch are built; PARITY.md has a section on each.

**After the freeze (owner, 2026-12-23), Rust only:** (1) the primary PlayerStart's `death_screen`, `death_title` and
`death_line` (`fio_sim::hud::DeathScreen`): with it off Escape pauses, and a GUI on the screen may take a dead player's
pointer (`GuiHand::when_dead`); with it on nothing is different from before. (2) A cutscene's camera sees the players where they
stand (`play_camera`, the marine Third Person draws), unless the LogicCamera's `show_player` is off: **maps made before show
the player too**. (3) The GUI element `bar` (`gui::BAR`): its value is `text`, so bindings, parameters and `SetGuiText` are
as for a text; `ElementView::level` is in thousandths, so a smaller change makes no new picture.

**Goals, receptacles, achievements; no plugins (owner, 2026-12-25), Rust only:** the Tidy plugin became two entities of
Fio's own, Goal and Receptacle (`fio-sim/src/goals.rs`, `receptacles.rs`). A goal counts what its inputs say, or the Props
put away; it may give an achievement, shown on a card and kept (`fio-app/src/achievements.rs`). Maps of the plugin are
converted as they load. The Deathmatch plugin, the Plugins menu's code, `fio-plugin` and the `plugins` folder are gone;
older entries below name them. PARITY.md, "Goals and receptacles".

**Antialiasing (owner, 2026-12-24), Rust only:** the console's `antialiasing 0|1|2|4|8|default` (`aa`): PARITY.md,
"Antialiasing". 2 and 8 samples a pixel have not been drawn yet: the software renderer they were made on has only 4.

**Moving things drawn smoothly (owner, 2026-12-24; Rust only):** "moving objects look wrong and weirdly juddery". Monsters
went 30 times a second, loose bodies in 60ths, movers by the tick and held Props by the hands' tick, under a camera that
glides. All of it is drawn at the camera's moment now (`fio_sim::motion`; PARITY.md, "Drawn between ticks"; DATA_LAYOUT.md for
its cost). `fio-sim/tests/smooth_motion.rs` drives uneven frames at 60, 75, 120 and 144 Hz over each kind at a constant speed:
a frame's step was off by up to 1.6 ticks of the thing's movement, and is by less than 0.02. `fio-app/tests/
smooth_scene.rs` holds each pass to it. The passes that follow what changed look at what is drawn elsewhere than the frame before
(`drawn_runtime().moved_since`) and at no other brush; `frame_rows.rs` counts it with things moving. Found on the way and **not** changed, being the simulation: a body that falls asleep on a
rising mover is not woken by it, and the mover goes up through it; a body put somewhere (`setpos`) in a tick in which Soma
steps it is put back.

**Office_1970s has wide corridors that turn (owner, 2026-12-24).** 224 units, as in Office_Floor (the main ones were 116), with
72 by 140 doorways or wider; what stood in the way of a corridor or a doorway was moved. **Nothing past the streaming radius
(2,048, `bigworldsettings`) can be seen**, and no fire doors are needed for it: upstairs the long corridors step aside through
90 degree bends with their corners cut at 45, and the entrance hall has screens before them. **The basement's main feature is
one wide curved corridor**, 352 across and 5,977 long, that hides its own end; it is made of the textures and models the pack
had. Longest lines of sight, counted on a grid of standing places: 2,032 on the ground floor, 2,000 in the gallery and in the
basement, 2,008 through any open door (before: 2,971 places that saw past 2,048). Python's recordings are of the map as it was,
kept in `tests/diff/fixtures/assets/recorded_maps.fiopak` (`fio_diff::map_file`). A door's `door_speed` is the way its free edge
goes in a second, not degrees. In a map of version 5 a brush's `geometry.planes` are measured from its own `pos`.

**The lights drawn are the nearest, not the first (2026-12-24).** (The shader takes 512 since 2026-12-25, or 256 or 128 on a card
that binds no more: "512 lights at once" below. What follows is as true of those.) The shader takes 128 (`MAX_LIGHTS`), and got the first 128 in
the map's order: with more than that live, as in most of Office_1970s (up to 284), some corridors by the player were dark while
lights far off were on the card. Now, when they do not all fit, the nearest are packed: by the way to where they shine, one on another
floor or out of sight counting four times as far (`LightTable::choose`, `fio-app::light_table`). A map with fewer lights than
that pays two compares a frame; else the choice is made again only when the player has come 128 units further or turned by 15
degrees, or a light has changed. Python packs the first 128: a deviation, by the owner's word on engine faults.

**Nothing that moves puts the player into a wall or through the floor (2026-12-24).** A door that swung or slid shut against
the player squeezed them into the jamb, and the pass that lands them on floors then threw them the shorter way up or down:
through the floor, or onto the top of what they stood beside. Now only what a tick's fall, a step or a lift explains is
settled upwards or downwards; anything deeper came from the side and is left by the side, never into something else
(`Player::leave_box`, `fio-physics::player`). What comes down on the player no longer pushes them into the floor. A leaf that
swings is stopped by a player it would touch as it is turned, not by one in the box round it, so doors open that used to
stand still in front of them (`movers::leaf_into`). `fio-sim/tests/never_in_walls.rs` plays 829 meetings: before, 452 of the
576 with swinging doors and 12 of the 60 with sliding ones put the player through the floor; now none, and everybody gets through every
swinging door. The recordings of Python are compared under its own rules (`fio_diff::rules_of_python`).

**One parse of a model (2026-12-24):** a model file is opened and parsed once for drawing, bounds and collision
(`fio_sim::model_file`, `fio_physics::obj`), not two or three times. Office_1970s is open and playing sooner, for
a third less processor time; every bound, triangle and drawn vertex is the same bits. THREADING.md has the numbers.

**Save As, to a Quake-type `.map` (owner, 2026-12-24), Rust only:** picking Quake, Half-Life, Quake 3 or Doom 3 as the
kind in Save As opens a small window that asks only for the type and writes `<map>_Qconverted.map` (`_HLconverted`,
`_Q3converted`, `_D3converted`) into the maps folder (`fio-app::quake_map`, `convert_ui.rs`). Brushes, point lights and
PlayerStarts go in; curves for Quake 3 alone, light volumes for Doom 3 alone; everything else is left out. Textures lie as
Fio draws them (exactly in Half-Life and Doom 3; on slopes without shear in the other two), under names of their own: the
pictures are not converted. Not yet opened in the games' own editors.

**Light from portals (owner, 2026-12-25), Rust only:** two options of a portal, off by default: "Rim gives light" and "Light
comes through", with strength, reach and inputs, in Classic and Advanced (`fio-app/src/portal_lights.rs`; PARITY.md).

**A sun that moves (owner, 2026-12-25), Rust only:** where a sky cycle's keyframes put the sun in different places, it goes
from one to the next in Play, and its shadows and its bounced light with it. A lamp that stands in for the sun goes along when
"Follows the sun" is ticked on it ("Shines at" is the point it goes round). The sun's shadow map is drawn again each
0.07 degrees, no oftener (`the_shadows_go_with_the_sun`).
**Paid for by the picture (2026-12-26):** the sun's steps come by the game's time, so a slow frame, or a fast day, had the maps
drawn again in most pictures. While a game is played a map now lasts at least 6 pictures (`SUN_PICTURES`), and once the sun
stands it is drawn for where it stands. A lamp that follows the sun has its next map drawn beside the one it shows, 2 faces a
picture, and changes over when it is whole; one wider than 2048 has no second map and is drawn in one go, also every 6 pictures
at most. In split screen in a world over 18,000 units wide each player has a sun map of their own: one map for both was drawn
twice in every picture, even under a sun that stood still. How the sun moves in the game is as it was, at any frame rate
(tests in `advanced_tests.rs`).
**One sun, not two (owner, 2026-12-26):** a lamp that follows the sun is Classic's sun, and Advanced added it to its own, with
its shadow maps, and made the exposure darker for it. Where Advanced's sun shines, such a lamp is now out in it, has no maps
and does not count for the exposure (`Gfx::own_sun`, `there_is_one_sun_not_two`); a map whose brightness was set with both needs the sun's Intensity (HD Sky) or the exposure looked at.
**The map's picture (owner, 2026-12-28), Rust only:** the Player Start's `hd_brightness` (1), `hd_ambient_color` (white) and
`hd_ambient` (0.1, the shaders' own) beside `hd_exposure` and `hd_contrast`, as its "Picture" rows. No shader was changed:
Advanced has the brightness in the compose pass's tint (`Look::compose_tint`); Classic darkens the finished frame with the sky
cycle's tint pass, and above 1 its lamps, sun, ambient light and fog are scaled (`Look::classic_gain`), which leaves the sky image
and terrain's own sunlight alone. Exposure and contrast stay Advanced's: maps have both set, and their Classic picture may not
change. The console's `r_brightness`, `r_contrast`, `r_exposure` (`Scene::picture`) and `ambient` go before the map's; from a
map they end with its Play (`view_hold.rs`).
**A sun in Classic (owner, 2026-12-26: "add if faster"), Rust only:** the Player Start's `hd_sun_classic` (0, as ever: none) is
how bright the HD sky's sun is in Classic, in display units (`hd::classic_sun`); lamps that follow the sun are then out there too.
It is Advanced's sun map (`passes/sun_map.rs`), read by brushes, models, terrain, grass and fog. Never without its shadows: with
them off, or on a card of fewer than 17 textures at once (`card::Classic::sun`), the lamps shine instead
(`classic_has_a_sun_where_the_map_asks`). Measured here on the processor alone (llvmpipe; no card yet), 640 x 400: a plain
room 10.0 ms a picture against 12.8 with the lamp, 14.5 against 32.4 with the maps drawn again; the office, which is nearly all
triangles, the same while the sun stands (1,025 and 1,024) and 1,414 against 1,926 with the maps drawn again.
**The sun's map draws what shows (2026-12-26):** it drew every model whole, 30.5 million triangles for the office. A model is now
drawn with the shape whose cells are within a texel (`models.rs` `FAR`, `COARSE`), and not at all under one: 4.3 million, in
Advanced as in Classic. Of three pictures of the office at most 0.2% of the pixels differ by more than 8 of 255.

**Shadow maps that fit (2026-12-25), Rust only:** all lamps' shadow maps are one texture, each as wide as the widest lamp
asks for. Six lamps of 4096 at once are more than the 2 GB many drivers allow, and the 3D view then stayed black. Now the
maps get narrower by quarters until they fit (`passes/shadows.rs`, `fitting`).

**Renderer names (owner, 2026-12-15).** (Overtaken on 2026-12-28: "One renderer, that scales" below. What entries call Classic is
simple lighting now, and Advanced full lighting.) Python's HD_High renderer is called
**Advanced** in Rust Fio: the bottom bar, F11, Settings, `--renderer` and
`[Renderer] renderer` all say Advanced. Settings that say `HD_High` (Python's,
or written before the rename) still load as Advanced. Older entries below
keep the old name.

**Classic is independent of Advanced (owner, 2026-12-24).** (So it still is with the two ways of lighting.) Advanced is made when it is picked, on a card that meets
its needs, and any failure of it leaves Classic drawing with one message (`fio-app/src/advanced.rs`, `card.rs`; the rule
is in ARCHITECTURE.md). Tried on the software driver alone, and on it held to the limits of smaller cards: **no real
weak card has run this**, nor one whose own driver refuses a shader.

**Looks, colours and loading (owner, 2026-12-22):** human monsters and the
players are Default (any colour), Brute or Hazmat, with a helmet to
choose (`monster_looks.rs`; eight looks); glasses are gone. One colour picker
everywhere. Pictures and models are loaded behind the splash or the Loading
panel, which say what they are loading (`Scene::waiting`, `Sprites::precache`).

**Tint, question marks, IDs (owner, 2026-12-22):** a brush's colour tints its
textures; a picture still loading is a question mark; Hollow on the brush
menu; the Name row is a banner; `[Editor] preload_assets`; an ID that is not a
UUID is given one as the map opens. **UUIDs are the backbone of I/O: read
`fio-world/src/ids.rs` and wiki `Stable-UUIDs.md` before touching anything that
makes, copies or edits an object.** The default human is the suit of any colour,
green at first, with the old soldier's backpack (Brute and Hazmat have none);
`custom` is gone. The placeholder is the pickup question mark.

**Edge cases mended (2026-12-22):** twelve faults a dedicated agent found in
saving, undo, very large maps, `settings.ini`, tiny windows, Play freezes and
Subtract, each with its test (PARITY.md, "Edge cases mended"). Pictures asked
for before the renderer's first upload were white boxes; they are not now.

**Monsters and pickups (Rust-only):** limited ammo, health and ammo taken and
looked for, all off by default; respawning pickups return to their place
(PARITY.md, "Monsters and pickups"). An inventory, with weapons and keys, off
by default too ("Monsters' inventories and weapons").

**The night of 2026-12-22:** many lanes merged; the details are in
PARITY.md's sections, in short:

* **Curves:** drawn in every view, the Curve menu and panel, control points,
  Bend. **Water:** touching water brushes are one surface; caustics, lens
  water. **Renderer:** reflection probes, procedural sky and cloud shadows,
  GIFs on faces, made material maps, Display modes (Wireframe, Solid Lit).
* **Lights** of emissive brushes, GUI screens and pictures, in Classic too;
  a screen on a turning or falling Prop goes with it.
* **I/O:** every input of every class played in both versions and compared
  (PARITY.md, "The I/O system, proved against Python"); Validate All
  Connections; the inputs Play did not run.
* **Editor:** the hierarchy as a tree with tags on several rows, sprites and
  links in the 2D views, Overview, Readiness, Colours, Custom Items, HD Sky,
  every property panel, previews, the settings that did nothing; the
  Procedural Map Generator's window, its levels facing the longest open view.
* **Play:** level changes keep the weapons, cutscene images, lights on paths,
  parents, dolly zoom, F1 / F6 / F11, `spawn` and `pick clone / save`, the
  scan for missing files; pickup badges are spinning coins by default.
* **Terrain paint was lost:** a map's `.paint` file was written and never
  read back, so opening and saving a painted map blanked it. Read now, and
  kept as `.paint.bak` (`fio-editor/tests/paint_file.rs`).
* A bug found by the suite after the merges: `Portals::flush` took another
  writer's change as read, so a portal's Disable did nothing while any
  portal rode a mover (`monster_play`, tick 101).

**Placed meshes kept between Play sessions (owner, 2026-12-21):** a
Mesh / Simplified Prop's placed triangles (a body's `MeshColumns`, a
scenery proxy's `MeshShape`) are worked out once per model, position and
basis (`fio_sim::placed_cache`), on every core when missing, and found
again by the next F5; `MeshProxy` shares its triangles (`Arc<MeshShape>`).
Office_1970s' props stage at a later F5: 40 -> 15-20 ms. Play start's
stages are named for the profiler; the "4 threads slower than 1" warm F5
was this container's noise (THREADING.md).

**One model cache for the editor and Play (owner, 2026-12-21):**
`fio_sim::model_cache` keeps every model's bounds, triangles and simplified
collision for the whole process, per version of its files (`Assets::stamp`),
as Python's `_MODEL_BOUNDS` / `_MODEL_MESHES` / `_SIMPLE_MESHES` do but with
no size limit. Play reads ahead what its map needs on every core; the editor
reads it ahead in the background when a map opens (`warm_level_collision`).
Office_1970s F5 after the read-ahead: 0.17-0.28 s (was 0.6-1.1 s); Lift: 0.02
s. The editor's simplified collision now falls back to the model when a
collision file's pieces make no mesh, as Python does. THREADING.md has the
numbers and what is left.

**Collision grid kept between edits and Play (owner, 2026-12-21):** what the
grid derives from each brush record (filing, passes, collider, angled
bakes) is kept in `fio_physics::grid_prep::BrushPrep`, current by the brush
journal. The editor keeps it (`Editor::grid_prep`, refreshed on the owner
thread), F5 lends it to Play (`PlaySession::start_prepared`), Stop gives it
back. Filing Office_1970s from it: 2-4 ms instead of 10. Guarded by
`fio-physics/tests/grid_prep.rs` (random edits, kept grid equals a fresh
one, field by field) and a debug-build check of every kept entry. Journal
cursors now name their journal; Stop unsubscribes the session grid's and
the props' cursors (they used to stay on the editor's World). New owner
rule in ARCHITECTURE.md: nothing loaded twice. THREADING.md has the numbers.

**Threading audit (2026-12-21):** THREADING.md: what runs where, measured
costs (Soma at 50-1,000 moving props: `fio-diff/tests/soma_cost.rs`; F5 by
thread count: `fio-app/tests/load_cost.rs` `play_big_map`), and the proposed
order: F5's model preparation on the pool and kept between sessions, Soma's
broad phase then a helper core above a threshold, save in the background, map
open, monster movement. Soma's step now has profiler spans (world contacts,
body pairs, solve, separate, rest, after step).

**Same simulation on every machine (owner, 2026-12-21):** Fio ships on
Windows, macOS and Linux, and the platform libms round `sin`, `cos`, `exp`,
... differently in the last bit. The simulation crates (fio-physics, fio-sim,
fio-ai, fio-geometry, fio-logic, fio-editor) now call `fio_math::det`, which is
correctly rounded (pxfm, a pure-Rust port of CORE-MATH): one answer per
argument, on any OS or CPU. `fio-physics/src/rigid/svml.rs` reproduces Intel's
`vrcp14pd` / `vrsqrt14pd` from tables (checked against the instructions on
every entry), so NumPy's SVML kernels no longer depend on the CPU, and
`FIO_FORCE_LIBM` is gone. Python's fixtures carry glibc's rounding (not always
correct: `sin` 0.15% of arguments, `log10` 3%, `tanh` 11%), so 9 parity tests
differ in the last bit with the portable maths; they run bit-exact with
`--features fio-diff/platform-libm` (glibc, as Python) and are skipped
without it. Guards: `fio-math/tests/portable_calls.rs` (no platform
transcendental in the simulation crates) and `fio-diff/tests/portable.rs`
(digests of 7 Play sessions, `tests/diff/portable_digests.json`; CI runs it on
Linux, macOS and Windows). Linux CI runs the parity suite with glibc maths and
the rigid fixtures are no longer regenerated on the runner. Not yet seen on
a real macOS or Windows machine: CI has not run (owner's instruction).
(Since then Fio has been built, tested and drawn on the owner's own Mac: `.github/workflows/draw.yml`, `fio-build.yml`.)

**GLB models (2026-12-21):** `fio-format::gltf` ports `glb_loader.py`'s
`GLBLoader` (GLB and `.gltf`, accessors, `fio_scale`, decode budget) and is
the one parser for drawing (`fio-app::model_glb`, both renderers, loaded in the
background with OBJ in `models.rs`), collision (`fio-physics::model_mesh`) and
Asset Browser thumbnails (`asset_thumbs::load_glb_mesh`, `glb_wireframe`).
Reel_To_Reel_Test and Office_Floor's reel props now draw. Tests:
`cargo test -p fio-app --test glb_models` (draw groups of the 5 shipped GLBs
bit-exact, thumbnails pixel-identical, fixtures by
`diff/python/emit_glb_render_fixtures.py`), `fio-diff` `collision`, and unit
tests in `gltf.rs` and `model_glb.rs`. Deviations (textures drawn and
upright, strips / fans / points / lines by their mode, `.gltf` drawn) in
PARITY.md's Models row.

**Asset browser (2026-12-16):** the Asset Browser dock (bottom, under the 3D
view) with Textures, Models, Maps and Audio tabs, folder tree and `.fiopak`
packs, background thumbnails (the Python model rasteriser ported), FACE / FIT /
Tint / DECAL, middle-click face pick and apply (undoable), Models `+` (Prop as
`add_model_to_scene`), map opening, and audio preview wired to `GameAudio`'s
`AudioView` preview. Tests: `cargo test -p fio-app --test asset_browser` (5,
against `tests/diff/fixtures/asset_browser/`). Gaps in PARITY.md's row (Surface
Inspector, Decal tool). Also: the sprites shader declared
`PI` twice after the lane merges and the app panicked at start; the second
one is gone.

**Monsters meet Soma bodies (2026-12-15):** `fio-sim::monster_physics`
(`engine/monster_physics.py`) runs after each Soma step when the map has
monsters: impact damage, crushing, shoves, shared momentum, pushes and the
player's blame. Exact on `fio-diff` test `monster_physics` (two scenario
maps, 360 ticks). Gravity-volume monsters too (2026-12-21, with monster
gravity below); plugin actors not ported.

**Monster gravity (2026-12-21):** `fio-ai::gravity` ports
`engine/monster_gravity.py` and its hooks in `monster_ai.py`,
`monster_alerts.py`, `monster_patrol.py`, `monster_doors.py` and
`monster_physics.py`: monsters in a gravity volume that pulls them fall,
walk, see, aim and are shoved along the volume's up (zero-g drift, weak
volumes, nested and smallest volumes, grace, the standing cache), and a
turned monster's `_sprite_up` reaches the entity table's fixed-yaw column as
Python's code (`fio-app`'s sprite pass already turns it). The `g_*` columns
are one `table::GRow` per row, carried by `_reconcile`. Bit-exact on new
`fio-diff` test `monster_gravity` (`diff/python/emit_monster_gravity_fixtures.py`:
ceiling, east-wall, zero-g, weak and I/O-flipped volumes, 360 ticks each;
monster pos / health / `_sprite_up` / `g_*`, bodies). `soma_step` now runs
the monster AI after each tick as `FioTestSession.step` does, and
gravity_test is exact there (its `KNOWN` list is empty); the portable
digest of gravity_test was re-blessed for the Flyer now under the chamber's
gravity. Edits outside `fio-ai`: `fio-sim` `monsters.rs` (host: `find_entity`,
`gravity_volumes`, the player's up), `monster_physics.rs` (gravity
branches), `entity_table.rs` (`_sprite_up` code). Deviations: portal mouths
do not unblock a step under gravity; Stop reverts `_sprite_up` through the
write log. Not ported: registered actors under gravity, savegame
`gravity_vel` reload.

**Owner rule (2026-12-15): Python is the implementation guide and the
oracle.** Sensible optimisations over a 1:1 port are welcome, but any that
would change results are proposed to the owner and approved first; ones
with identical results (Python's NumPy small-n workarounds, rebuild-everything
paths, per-frame re-reads) may simply be done the data-oriented Rust way.

**Soma steps in Play (2026-12-15):** `fio-sim::props::PropPhysics::step`
runs Soma's clock and `_fixed_step` (`fio-physics::soma::fixed`) every tick, in
Python's order, with the player's push and crush; bodies are drawn between
steps at Python's blended poses (`EntityTable::overlay_bodies`). Bit-exact on
`soma_step` (drop, roll, topple, barrel on its side, a stack and a pile of
drums), `soma_api`, `rigid_step`; trace parity unchanged. Owner rule: drums
meet bodies as cylinders (and balls as spheres), never as mesh. Known gaps:
one ulp of SVML `arccos`/`sin` in a held spin (monsters meeting bodies:
since ported, see above).

**Brushes made prop_physics are Soma bodies in Play (2026-12-15):**
`fio-sim::brush_bodies` (`prepare_physics_brushes`, `brush_body.prepare`,
`_shape_of`, `_publish`): left out of the session's `SpatialGrid`, registered
after the models in brush order, drawn at their bodies' published poses (the
brush table's runtime source is now the movers plus `BrushPoses`). Exact on
`soma_step`'s `physics_test`, `soma_brushes`, `soma_brush_chamber`
(and gravity_test, whose Flyer meets Drum_3 and the brush Crate_1, since
monster gravity landed). The 3D view now draws every dynamic brush (movers, doors,
brush bodies) at its runtime transform (`Scene::sync_brush_poses`, driven by
the runtime generation). Editor: Convert To > Prop Physics / Prop on Props
(`convert_prop`, mass scaled with volume) and on brushes, with undo; masses
rescale with `scale` in the property editor (no scale gizmo in Rust yet).

**Collision meshes and scenery models (2026-12-16):**
`fio-physics::{collision_simplify, collision_file, model_mesh}` read OBJ/GLB
models, simplify them and read/write `<model>.collision.json` bit-exactly
(fixture `collision`, 339 models). Mesh / Simplified `prop_physics` are Soma
mesh bodies (drums and balls excluded), exact on `soma_step` `soma_mesh`.
Scenery models (not bodies) collide in Play (`fio-sim::model_collision::scenery`):
AABB proxies are grid rows after the brushes (`SpatialGrid::set_scenery`),
Mesh / Simplified proxies are `MeshWorld` entries after the curves; the
proxies are exact against Python on fixture `scenery` (3,331 proxies, 38
maps), and the test map `scenery_props` (a Prop of each kind round the
start, the path changed by them from tick 54) traces exactly for 600 ticks.
The trace ratchet moved: Angled_Brush, Elevator, Projector, conference_room,
gravity_test now all `same` for the player; Lift, Office, Email_Terminals
further. One later column regressed downstream: Email_Terminals
`sprite_fixed_yaw` 183 (after the player pushes a chair at tick 60, lane
A's). Soma's Play start now packs its rows (`_pack`), so bodies placed
inside each other are parted on the first step as in Python. Not yet: mesh
proxies as grid rows (Soma, sight), carried / turning models, Big World's
deferred models, exploded Props, things spawned or despawned mid-session.

**The player meets Soma bodies in Play (2026-12-15):** each tick the bodies
near the player (`Soma::body_colliders` = `player_colliders` + each proxy as
a collider: an unturned box on the AABB passes, a turned box's six planes, a
ball's 128 faces that hold nobody up) are gathered after the grid's
colliders (`Extras::bodies`); standing on one gives `Ground::Body(serial)`,
whose row (`Soma::ground_row`) Soma's `_player_clear` / `_player_after`
now get (riding). A player with physics off (noclip) gets no bodies and
`Soma.step` gets no player. Bit-exact per tick (player pos/vel/push
velocity/ground/health, every body) on `fio-diff/tests/soma_play.rs`: 10 of
11 Play fixtures (`soma_player_*` walk, run, heavy, drop, stand, held,
wall; `soma_play_climb`, `_jump`, `_noclip`); `soma_player_crowd` is known
(Mesh bodies' `_standing_meshes` not ported; exact with it switched off).
The monster AI's death check now also runs with no monsters (a crushing
body kills).

**Soma at the portals, events, streaming, console (2026-12-15):** bodies
whose leading face crosses an open aperture go through once per Soma step
(`fio-sim/src/portals/bodies.rs`, `_update_bodies` in Python's order:
broad phase, crossings, safe exit, turn, `teleport_body` with `_placed`,
`_recover_rows` and `_publish` as Python's, `gravity_moved`), bodies in the
player's way at an exit are pushed out of it; Soma's events are recorded
only while a Play host listens (`PlaySession::plugin_events`) and
`physics.*`, `physics.crossed_cell`, `portal_body_transit` go out in
Python's order -- exact on fixture `soma_portal` (4 maps: drop, loop, roll,
push; the push scene is compared to tick 62, after which the player meets
the drum, the player-vs-bodies lane). Streaming re-files the crossed bodies
at once (`Streaming::refile_things`). Console `phys_*` (`fio-sim::phys_console`);
`pick`'s physics side (`fio-sim::pick`); a teleport trigger's and a
cutscene track's moved things synced into Soma (`sync_entity_position`,
`wake=True`); the savegame overlay's physics call
(`PlaySession::restore_saved_placements`); a held body carried through a
portal with the player (Portals under Known deviations). Not yet: a plugin
host draining the stream, the app's `pick` command, `phys_mode`.

**Advanced: material maps and parallax (2026-12-16):** brush textures with
companion maps (`_n` normal + height, `_m` ORM, `.mat.json`) are shaded with
tangent-space normal mapping, parallax occlusion mapping and the ORM values
in Advanced (`fio-app::hd_material`, `hd_material_gpu`, `fs_hd`), resolved
as Python's `_material_for` does (oracle fixture `tests/diff/fixtures/materials`),
decoded once in the background, uploaded once. Faces carry their texture's
axes (from the UVs they are drawn with). Owner additions: `r_parallax` and
`r_lodbias` / `image_lodbias` (live, saved in `[Renderer]`). Not yet: maps
generated for textures without any, models' and terrain's maps.

| Crate | State | Evidence |
|---|---|---|
| `fio-json` | done | 13 tests; corpus: all 38 shipped maps (20 MB) parse and re-serialise byte-identically |
| `fio-math` | foundation | 4 unit tests; grows as consumers need |
| `fio-world` | in progress (lead) | `spatial` (cell convention, `CellIndex`, `cells_within` both paths vs brute force), `journal` (change tracking with overflow), `slots` (generational handles over packed rows), `store`/`world` (authored records + hot SoA columns, id index, single write path): 17 tests; every shipped map loads into `World` and re-exports to an identical document; `load::load_map` runs the full editor pipeline (format validation/migration → geometry load steps → entity classes → canonical document) and all 37 maps are a load→save fixed point. Not yet: play overlays, render/entity table publication |
| `fio-format` | done (document layer) | 94 tests: validation (exact Python messages), `.fiopak` ZIP reader/writer (own ZIP + CRC32, `miniz_oxide` for deflate; all 14 shipped archives read with valid CRCs), `Level`, load/save key order, mass migration, id dedupe, `.fiosave` schema, atomic writer. All 37 maps validate and round-trip. Deferred: geometry migrations (hook `BrushMigrator`), savegame capture/restore, package asset discovery, bzip2/LZMA members |
| `fio-entities` | done (load/save) | 39 tests: the entity classes as a data-driven registry; Python-literal healing; corpus over 14,170 entities (no loss, save→load→save fixed point). **Differential (verified 2026-12-11):** `tests/diff_fixtures.rs` passes both tests (exact compact-JSON equality, nothing relaxed): every `things` record of every shipped map vs Python `Thing.from_dict(...).to_dict()`, and fresh `cls().to_dict()` for all 30 classes in `defaults.json` (core + plugin + `Trigger`). Regression tests in `tests/plugin_parity.rs`. Deferred: world-level post-load steps (portal groups, primary PlayerStart, item sync) |
| `fio-geometry` | done (brush core) | 184 tests: windings/convex kernel, planes, clipping, hulls, transforms, face materials (`CANONICAL_MAP_VERSION=4`), placement (`MAP_VERSION=5`), kinds, tool textures, load-time migration pipeline; all of `tests/geometry/*` ported; corpus: 68 angled + 16,473 box brushes are sound convex solids (Euler V−E+F=2). Deferred: patch tessellation/seams/presets, mover-table caches, `BulkBoxes`. Parity risk: BLAS summation order (≤ a few ulps) until fixtures run |
| `fio-logic` | done (logic core) | 174 tests: `state_values` exact port (Python int/float/str parsing quirks incl. underscores and Unicode digits), LogicState stores, `OutputConnection`, I/O registry (all 211 Python type/input pairs), `IoManager` dispatcher (delay queue, depth-64 loop guard), relays/gates/timers/light fades, trigger state machine; world-touching inputs routed through `IoHost`/`TriggerHost` traits. Python quirks ported and flagged (e.g. same-`update()` events fire in queue order, not due order). **Parity risk:** Python's simultaneous trigger enter/exit order depends on set hashing — not reproducible; Rust fixes it (player, props, monsters, by x) |
| `fio-physics` | grid + player done for the brush world; rigid bodies deferred | 86 tests. `grid::SpatialGrid`: populate / add_static / `sync` through the brush journal (flag writes refresh live bits, placement or shape edits refile), movers filed for their travel and re-derived from `MoverRuntime`, off-range, get_potential_colliders, get_nearby_brushes, overlaps_wall(_batch), raycast_down(_batch), box_pairs, columns, line of sight/sound (scalar walk, DDA traversal), ray_hit_distances, doors_near, gravity volumes, `Terrain` hook — ports of tests/spatial/* and the grid/LOS parts of tests/physics/*. `player::Player`: Quake-2 movement, AABB passes, step-up, duck + view easing, jump lockout, water/swim/waterjump, zero-g, convex capsule depenetration, final ground state, terrain, void, `_Reach` mover broad phase — ports of test_player_collision.py / test_quake2_movement.py. Scenario: every shipped map with a PlayerStart, 300 ticks of play, never inside a solid box. `rules`/`setting`/`brush_body`. Precision mirrors PyGLM per value (f32 storage, f64 component arithmetic); `tests/fixtures.rs` compares **exactly** against `diff/python/test_emit_physics_fixtures.py` (not yet generated). Solid curves' collision meshes (`mesh::MeshWorld`, the player's model-mesh passes in `player/mesh_passes.rs`) and portal holes (`portal_holes`, `Extras`) are ported and bit-exact on Portal_Test. Gravity volumes (`gravity_volumes.rs`, read from the grid's filed volumes and gravity index) and the player's gravity frames (`gravity_frame.rs`: turned collider copies, reorientation, roll, `view_basis`) are ported; 33 tests in `tests/gravity.rs`, three Play fixtures exact (`fio-diff/tests/gravity.rs`). Scenery Props collide (boxes as grid rows, Mesh / Simplified triangles in `MeshWorld`). Deferred: carried / turning models' collision, Soma bodies as player colliders, editor-preview movers, `rigid.py`, `soma.py`; Soma bodies are player colliders (`Extras::bodies`, `Ground::Body`; see the Soma note above); Deferred: Prop models' triangle meshes as player colliders (only curve meshes are built), editor-preview movers |
| `fio-sim` | Play simulation at trace parity | Owns `PlaySession` and the full `_tick_play_mode` schedule: movers/doors, Rotate animations, Entity I/O + timers + triggers, cutscenes, player, use-key interaction, pickups, Soma start settling, core world streaming + terrain, portals, combat, monster AI host; publishes the brush and entity tables. **All eight `tools/trace_play.py` maps reproduce the Python digest bit for bit for 600 ticks** (`fio-diff`). Not yet: `rigid.step` (stepped rigid bodies), explosions, brush groups/parenting, sounds — see the sections below (GUI screens: aim and presses at parity, `fio-diff --test gui_screens`) |
| `fio-ai` | integrated | MonsterTable + monster AI (dense pass, chase, patrol, alert, doors), MT19937 parity; verified end to end on MonsterTest, BigWorld and the armed combat fixture. Ported but untraced: investigations beyond the BigWorld case, crossfire, flyers, knockback |
| `fio-render` (data side) | in progress | 4 tests; typed column, interning and Python compatibility helpers are compiled and tested; render-table publication and GPU backends are not implemented |
| `fio-render` | planned (wave 3) | contract first, then Classic, then Advanced |
| `fio-editor` | in progress (editor model at parity on 8 scenarios) | Editor model over the one `World`, GPU/UI-free: checkpoint undo/redo (49 steps, selection restore by id then row, no empty steps), selection gestures (click, Shift toggle, Alt cycle, marquee/enclose with Python's strict intersect), Brush draw, drag (one step), nudge (per-view key map, snap), clone/copy/paste/delete, entity placement (Python `pos_3d` + `place_thing_clear`), PlayerStart settling + sky ownership, inspector defaults (`show_in_panel`), save with backup. 6 unit + 12 operation tests; **differential**: `tests/editor_fixtures.rs` replays 8 scenarios (90 steps) recorded from the real Qt editor driven headless (`diff/python/test_emit_editor_fixtures.py`) — saved level text and selection identical at every step. Gaps below |
| `fio-app` | in progress (editor UI working) | egui (always dark) + wgpu 30 desktop editor on `fio-editor`: menus, toolbar, outliner, inspector, 3D + Top/Front/Side views, right-click add-entity menu, shortcuts, Open/Save As, Play/Stop in place on the same World (`fio-sim`). Tabbed (Python) or three-pane layout (File > Settings > View). Journal-driven GPU pools for 3D and the 2D views (`scene.rs`, 2 tests: every pool equals a full rebuild after draw/nudge/select/undo/redo, idle frames upload and render nothing); Debug > Debug Tables. Verified under Xvfb + lavapipe with real X input (xdotool): draw → Ctrl+S → saved map has the new brush; Ctrl+Z reverts. Android remains planned |
| `fio-diff` | done (harness) | Replays `tests/diff/fixtures/trace` (itemised `tools/trace_play.py`, emitted by `diff/python/emit_trace_fixtures.py`) through `fio-sim`; per-component first-divergence report (`cargo run -p fio-diff`); ratchet `tests/diff/trace_parity.json`; extra exact fixtures for movers, Soma start, streaming far-walk, terrain, armed combat |

**Local result (2026-12-14):** `cargo test --workspace --exclude fio-app`: **830 passed, 0 failed** (includes fio-editor); `cargo test -p fio-app`: 4 passed. The app was run under Xvfb + lavapipe (`mesa-vulkan-drivers`) and screenshotted from its own frame readback.

**Integration debt**: consolidated — `OutputConnection` (lossless: non-string authored field values are kept for `to_dict`) and `StoreRegistry` live only in `fio-logic`, the mass migration only in `fio-format`; `fio-entities` depends on both and re-exports. Remaining: `drop_play_state` in both `fio-format` and `fio-geometry` (idempotent, so the load pipeline is correct, just redundant; differences on malformed `original_pos` documented in `fio-format/src/level.rs`). `fio-physics::grid::sync` should switch to the new `journal::SHAPE` flag instead of recomputing bounds to detect shape edits. Process-global state is limited to three monotonic atomic counters (staleness stamps / id seeds), safe across multiple worlds.

## Known deviations from Python (to fix)

* `fio-logic` dispatcher treats a text target id `"0"` as an id; Python's
  `if target_id:` would fall back to the name only for a *falsy* held value.
* `fio-format` `int()` emulation treats U+001C–U+001F as whitespace; CPython
  does not (`float()` already fixed).
* `drop_play_state`: a string `original_pos` such as `"123"` is indexed by
  character in Python (`[1.0, 2.0, 3.0]`); Rust leaves `pos` alone.
* Simultaneous trigger enter/exit order is hash-dependent in Python and
  fixed (player, props, monsters, by x) in Rust.

* Gravity volumes in Play (`fio_physics::gravity_volumes`,
  `fio_physics::gravity_frame`; ports of `engine/gravity_volumes.py`,
  `engine/gravity_frame.py` and the player's gravity tick in
  `logic_player.py`). `GravityVolumes::sync` re-reads the volumes the
  `SpatialGrid` filed only when `gravity_epoch` moves (keeping live state);
  point and box lookups go through the grid's gravity index; blend phases,
  grace, `version`/`changed`, the player's enter/leave outputs, I/O inputs.
  `PlaySession::start` syncs before spawn I/O; the tick updates the volumes
  after `io_manager.update`; the player steps on the world's path when no
  volume is in play (a map without volumes costs one bool test) and through
  `step_player` (turned collider copies cached per frame) otherwise. The
  Play camera takes `view_basis` (`Eye::basis`, `Camera::view`), so the view
  rolls. Exact against Python on three fixtures
  (`diff/python/emit_gravity_fixtures.py`: gui_control_test's
  Gravity_Zone, an east-wall room, zero-g); the only allowance is `-0.0 ==
  0.0`. Monster gravity is `fio_ai::gravity` (see "Monster gravity" above);
  Soma bodies' pull is `fio_physics::soma::gravity`, fed the session's
  field by `PropPhysics::step`. Not ported: savegame `reload`, Player 2, the NumPy batched path of `gravity_boxes`
  (the per-point path gives the same answers), shots
  and noise from the rolled eye (combat still aims by angle/pitch), the GUI
  zoom tween from a rolled view (starts level). The portal frame carry is done (Portals below).

* Portals (`fio-sim/src/portals.rs`, 2026-12-21): the event drain, view
  carry, projectiles and the held body are ported and exact on six
  differential cases (`diff/python/emit_portal_cases.py` ->
  `tests/diff/fixtures/portals/cases/*.json`, `fio-diff/tests/portal_cases.rs`:
  rolled pair, floor exit, gravity exit, outputs + monster push + noise,
  projectiles, held drum; every tick's position, velocity, view, frame,
  view-up, actives, fired outputs, plugin events, noise, projectiles,
  monsters, bodies and held body). Transit calls
  `gravity_frame.carry_view_through` under `_map_player_view`'s condition,
  `take_player` at the exit and the frame-aware half for the exit push;
  `PortalEvent`s are drained by `PlaySession::dispatch_portal_events`
  (outputs through the I/O manager, sounds, two monster noises, bodies' and
  monsters' exit push -- the latter queued, 32 kept, and knocked back in the
  monster AI's update -- and the held body carried through or dropped);
  projectiles pass in `combat::update_projectiles` with Python's float32
  segment test; the held body is reached through the portal
  (`pickups::hands_through_portal`) and taken through it
  (`take_held_through`). `gravity_exit` matches to the last ulp only with
  `platform-libm` (glibc trig in `carry_view_through`); the other five
  cases are exact with the portable maths. Deviations: projectiles take the
  scalar transit path only (Python's NumPy batched path for more than a few
  projectiles gives the same answers in float32); the portal noise does not
  emit a plugin event (no host listens). Not ported: `PortalSight` for the
  monster AI (monsters do not see, hear or path through portals).
* `normalize_portal_groups` runs at Play start rather than at map load
  (idempotent; a map whose pair disagrees is therefore not normalised while
  only edited).

* **Intentional (owner decision): the streaming switch entity is `BigWorld`,
  not `BigWorldSettings`.** Rust registers it as a core class with type
  `bigworld`; a record saved by Python (`"type": "BigWorldSettings"`) is
  migrated on load and saved back as `bigworld`, and a fresh one is
  auto-named `BigWorld_N`. Fields, defaults, order and every other byte of
  the record are unchanged. The differential tests normalise this one name
  and nothing else (`fio-entities/tests/diff_fixtures.rs::rename_streaming_switch`,
  `tests/corpus.rs`, `fio-diff/tests/entity_classes.rs`).
* World streaming (`fio-sim/src/streaming.rs`), not ported: the overhead
  camera fit and visual-horizon widening (headless Python keeps the authored
  radii, which is what the traces exercise), deferred model collision, `sync_world`
  for objects created during Play, the debug overlay, and terrain chunk
  streaming. (Python's aliasing of duplicate ids has nothing to do here: no
  two objects share one.) The streaming tick runs after
  the portal update inside `PlaySession::step`; Python runs it between
  triggers and portals. No trace distinguishes the two yet.
* Terrain (`fio-sim/src/terrain.rs` and `terrain/`) is what Python's
  collision asks in a head-less Play: the height function, scalar and
  batch, with terraces, heightmap blobs, sculpt tiles and several terrains
  (`TerrainSet`: first-wins, welded where they touch, Big World's fill with
  holes). See "Terrain in Play" below. Deviation: collision is always the
  height function; Python's GUI collides with a chunk's built grid once a
  renderer has built it (camera-, LOD- and frame-budget-dependent).

## Portals and curve collision (Portal_Test)

`maps/Portal_Test.json`: `player_pos` / `player_angle` are `same` for all 600
ticks. The tick-204 divergence was not a portal transit: the scripted player
never goes through an aperture; it runs into the collision mesh of a solid
curve (bevel patch) and Python's model-mesh passes were not ported. Both
are now: curve meshes in `fio-physics/src/mesh.rs`, the passes in
`fio-physics/src/player/mesh_passes.rs`, wall holes in
`fio-physics/src/portal_holes.rs`, the runtime in `fio-sim/src/portals.rs`.
Transit itself is held against the oracle by `fio-diff/tests/portal_transit.rs`
on two extra traces (`tests/diff/fixtures/portals`, emitted by
`diff/python/emit_portal_transit.py`): through `Portal_2`, backwards out of
`Portal_1` again, and through at an angle while turning -- position and view
angle bit-identical on every tick. Curve tessellation is compared bit for
bit in `fio-physics/tests/curve_mesh.rs` (`tests/diff/fixtures/curves`).

### Portal views drawn (owner request, 2026-12-21)

Portals were invisible in the Rust game; Play now draws the view through
every open portal in Classic and Advanced
(`fio-app/src/portal_views.rs`: rows, candidates, distance fade, direction,
the 4-view budget, virtual camera, screen rectangle, straddle -- unit
tested; `portal_gfx.rs`: the aperture quad, rim, shimmer;
`Gfx::draw_portal_views`; `Camera::clip`: Lengyel's oblique near plane in
0..1 depth, tested in `portal_gfx::tests`).

* How: each view is drawn whole, every stage, into a target of its own
  (slots 4..7, the 3D view's size and uniform layout) from the virtual
  camera with the destination's plane as its near plane; each view's
  command buffer is submitted before the next view writes the buffers the
  views share (culling planes, the passes' per-view uniforms). At the end
  of the 3D view's opaque stage one quad per aperture copies its view's
  pixels (`textureLoad` at its own pixel), depth-tested with
  `glPolygonOffset(-1, -4)`'s bias and writing depth, depth-clamped where
  the adapter has `DEPTH_CLIP_CONTROL`; a straddled aperture covers the
  screen. The shimmer reads the frame copy before the decals
  (`Read::COLOUR`). Advanced: the view's HDR light, never resolved or
  finished, graded with the 3D view's frame.
* Checked under Xvfb (lavapipe) against Python captures
  (`diff/python/capture_view.py --play`; Qt needed `libxcb-icccm4` and
  friends installed): Portal_Test from its start, aperture mean abs diff
  1.2 (Classic) / 1.4 (Advanced) against 19.9 with the portal invisible;
  walking through Portal_2 (`--walk`, ticks 64-120) the picture is
  continuous across the transit; Disable fades it smoothly into the wall;
  portal_test_moving's carried portal and rims.
* Deviations (better; pre-approved): no stencil (same picture); a fading
  portal blends over the wall behind it and its shimmered edge meets the
  wall at any opacity (Python faded to what was drawn before the brushes,
  with a seam); the rim drawn over the shimmer (Python's was dashed); the
  distance fade measured from the eye; Advanced views without their own
  occlusion/reflections (their oblique depth); the 3D view is redrawn each
  frame while a pulsing shimmer is in Play.
* Missing: player glasses through portals (no player glasses in Rust
  yet); the aperture planes' narrower culling of a view
  (`_portal_aperture_planes`); portals inside portals (none in Python
  either: recursion 1). Cost: each view is a full scene pass, as in Python.

## World streaming and terrain (BigWorld_streaming_test)

(The map is no longer shipped: `Office_1970s`, in the 1970s pack, is the Big
World demonstration (owner, 2026-12-24). Python's recordings of the old one,
of terrain, cell saves and a long walk, are still what those parts are tested
by, so it is kept with them in `tests/diff/fixtures/maps/`; `fio_diff::map_file`
finds it.)

Design: `ARCHITECTURE.md`, "World streaming is core; BigWorld is the switch".

`maps/BigWorld_streaming_test.json`, 600 ticks: `player_pos`, `player_angle`,
`thing_pos`, `counts`, `brush_bounds`, `brush_rot`, `brush_hidden`, `pos`,
`hidden`, `class_bits`, `sprite_size`, `model_base_matrix`, `render_alpha`,
`sprite_fixed_yaw` and `model_recipe_id` are `same`. Three things were
missing: the Edit-mode frame shows only the resident records (276 of 3604
brushes, 8 of 44 things), Play parks and activates cells, and from tick 11
the player stands on procedural terrain.

Since the pickups and combat work (below) every component is `same` for the
600 ticks, `digest` included: all eight trace maps are at full parity.

Further checks: `fio-diff/tests/streaming.rs` holds a 900-tick walk across
cell borders (`tests/diff/fixtures/streaming/BigWorld_far_walk.json`, emitted
by `diff/python/emit_portal_transit.py`) to the same columns, and checks the
legacy-name load / save / fixed point on the shipped map.
`fio-sim/tests/terrain_fixtures.rs` compares the Perlin permutation tables
with NumPy's and the height function with Python's bit for bit over 20
terrain configurations (`tests/diff/fixtures/terrain`, emitted by
`diff/python/emit_terrain_fixtures.py`).

## Terrain in Play (all terrain features collision sees)

`fio-sim::terrain` ports, for collision: `TerrainAppearance`'s Shape fields
and `sanitize` (`style.rs`; `terrace_heights`, `block_cell_centres`,
`_get_height_scalar`, `_get_heights_batch`, blocks read at the block's
centre in both queries); heightmap blobs (`heightmap.rs`:
`_decode_heightmap_blob`, `_sample_heightmap_scalar/_batch`, `_bilinear_*`;
a `float32` heightmap makes the scalar query `float32` from the sample to the
cutters, as NumPy 2's weak scalars do); sculpt tiles (`sculpt.rs`:
`_decode_sculpt_tile`, zlib via `miniz_oxide`); several terrains (`set.rs`:
`build_terrains` with the chunk budget and id de-duplication,
`weld_terrains`, `touching_side`, `TerrainSet.get_height(s)_at_safe`, Big
World's `_setup_terrain` fill and holes); welds (`weld.rs`: `_weld_batch`,
weights, jitter waves from NumPy's `SeedSequence` + `PCG64`, sculpt reach);
and the kill height's terrain term (`_layer_height_range()[0]`, 48 x 48
`linspace` grid, `PlaySession` adds it before Big World's fill, as the
player's is measured).

Proof: `fio-diff/tests/terrain_features.rs` against
`tests/diff/fixtures/terrain/features.json`
(`diff/python/emit_terrain_feature_fixtures.py`): the six shipped terrain
maps and 29 records using each feature, ~21000 points, scalar and batch
heights and the kill low, bit-exact with `--features platform-libm`
(portable maths: a few scalar heights within 4 ulps). Trace parity:
Terrain_Test_medium, Terrain_Test_medium2 (sharp and blocks terraces) and
Terrain_Test_small2 are now `same` for all 600 ticks (were tick 1, 7, 509).

Deviations (owner-approved class: Rust deterministic where Python is not):
collision always reads the height function, never a renderer's built chunk
grid (Python's GUI does once a chunk is built: measured gap mean 0.02-1.1,
max 14 units on Terrain_Test_medium2's sharp risers); a record without a
usable or unique id gets a fixed id (Python a random uuid4, which reseeds
its weld jitter every run); a truncated sculpt-tile stream is dropped
(Python keeps the cells inflated so far). Not loaded at all: big-endian,
`float16` or Fortran-order heightmaps (`TerrainSet::from_level` is `None`).
The kill height's terrain term is measured once over the authored bounds;
Python re-measures for falling props over Big World's filled extent once
its collision list changes after 0.5 s.

## Differential testing

Python reference generators live in `diff/python/` (pytest modules).
Fixtures are present under `tests/diff/fixtures/{entities,format,geometry,logic,physics}`.
To regenerate, from the Python checkout root:

```bash
python -m pytest fio-rs/diff/python -q
```

Rust tests that consume `tests/diff/fixtures/**` skip when the fixtures are absent.

Python's fixtures carry glibc's rounding of the transcendental functions.
Run the full parity suite with the simulation rounding as glibc does:

```bash
cargo test --workspace --all-targets --features fio-diff/platform-libm
```

Without the feature (the shipped, portable maths) the tests that depend on
glibc's last bit are skipped (`ignore` says why).

### Fixture environment: plugins were loaded

(2026-12-25: there are no plugins here any more. Big World's class is a core
one, `tests/diff_fixtures.rs` leaves out Deathmatch's and Tidy's, and no path
is made absolute.)

The repository's root `conftest.py` (`_plugins_loaded_before_isolation`,
session-scoped, autouse) calls `plugins.manager.load_plugins()` before any
test. Every fixture is therefore emitted with **all shipped plugins
registered**, and Rust differential tests must compare against
`Registry::core` + `register_shipped_plugins`, not `Registry::core` alone.

The entity diff test used to compare against a core-only registry. That made
plugin records (e.g. `BigWorldSettings` in `BigWorld_streaming_test.json`,
`Office_1970s*.json`) come out as `UnresolvedThing`s, which caused all three
reported symptoms:

* **int vs float `pos`** — `UnresolvedThing.to_dict` writes
  `[float(v) for v in self.pos]` (`editor/things.py:527-529`), while a resolved
  `Thing` keeps `pos` exactly as authored (`[0, 32, 0]`). Rust already
  mirrors both paths; the test was simply on the wrong one.
* **missing `editor_streaming=true` / `terrain_stream=false`** — an
  unresolved record is verbatim; the resolved class `setdefault`s every
  `plugins/bigworld/config.py::FIELDS` default, appending fields an older
  saved record lacks. The Rust BigWorldSettings class already had all 11
  fields with the correct defaults and order.
* **`fresh_defaults_match_python`** — plugin classes appear in Python's
  `ENTITY_TYPES` and could not be constructed by a core-only registry.

Fixing the registry then showed one real Rust bug, now fixed:
DeathmatchFlag's `sprite_path` is `str(Path(__file__).parent / 'sprites' / f)`
in Python, an absolute, resolved path. `EntityEnv::from_project_root` now sets
`plugin_dir` to the canonical `<root>/plugins` (native separators, Windows
`\\?\` prefix stripped). `EntityEnv::default()` keeps the relative
`plugins`. The fixture generator records checkout-specific plugin sprite paths as
`$PROJECT_ROOT/plugins/...`, and the Rust differential test applies the same
normalisation. This preserves exact path parity beneath the project root
without embedding a developer machine's absolute checkout path.

## Milestone 2A — Play session ownership

* `fio-sim::session::PlaySession` owns the first-person player, collision grid, session entity index, input latch, fixed-step accumulator and reversible runtime-write log. The native app imports it directly; `fio-app::play` remains a compatibility re-export.
* Start initialises the entity index and LogicState stores, resets per-session connection fired flags and rejects nested sessions. Stop clears latched input, restores logged runtime writes according to `StopPolicy`, then returns the world to Edit.
* Held keys are sampled for every tick; mouse deltas accumulate until consumed; use/shot/weapon-slot edges are consumed once and retained via `drain_actions` for the upcoming gameplay schedule. Catch-up is bounded at eight ticks per rendered frame.
* Tests cover authored-world restoration, nested-session rejection, deterministic 360-tick results under two frame partitions, bounded catch-up, one-shot input consumption and the existing angle/movement contracts.
* Scope is intentionally limited: this does not yet implement the full Python gameplay tick order, I/O handlers, movers/doors, combat, monster AI or render-table publication.

## fio-app (MVP window)

* `app/fio-app`: winit 0.30 window + wgpu 31 surface, clears to a dark background each frame; handles resize (surface reconfigure, zero-size ignored) and close; `--frames N` renders N frames then exits.
* Verified: `cargo check --workspace --all-targets`, `cargo test --workspace` pass; `cargo run -p fio-app -- --frames 5` printed "rendered 5 frames". Visual output was not inspected by eye.
* Not done: map loading / map info (fio-world is a dependency but unused), the Classic palette (no Classic colour exists in the Rust crates, so `CLASSIC_BG` in `gfx.rs` is a placeholder dark colour), HD_High, Android, plugins, editor.

## fio-app map viewer (verified)

* `fio-app` loads a shipped map via `fio_world::load::load_map` (core registry + shipped plugins) into the authoritative `World`, solves each brush with `fio_geometry::brush::get_shape`, and fan-triangulates face rings into one vertex/index buffer (pos, normal, hash-of-texture colour; no real textures). Skipped: hidden/disabled/trigger/water/fog/gravity/clip brushes, clip/trigger/gravity faces (nodraw faces are kept, tagged, and dropped by the renderer in Play), curves/patches (not drawn yet).
* Perspective camera (60 deg, Y up), Depth32Float depth buffer, one directional light plus ambient, no back-face culling. WASD + Space/Shift move, mouse-look after left click, Esc releases the cursor. Resize recreates the depth buffer. Camera starts at the first PlayerStart, else from map bounds.
* Run from the top folder: `cargo run -p fio-app -- [--map maps/X.json] [--frames N]` (default `maps/Simple_Map_Test.json`). With `--frames`, the last frame is read back and colour stats are printed.
* Results: `Simple_Map_Test.json`: 9 brushes (8 drawn), 3 things, 192 vertices, 288 indices; readback 6 unique colours, 89.5% of pixels differ from the corner pixel. `Office_1970s.json`: 9406 brushes (9185 drawn), 220440 vertices, 330660 indices; 32 colours, 54.6%.
* `cargo check --workspace --all-targets` and `cargo test --workspace` pass.
* Not verified: appearance (no screenshot inspected, only pixel statistics), winding/orientation visually, interactive input (WASD/mouse not exercised), eye height relative to PlayerStart. Background is still a placeholder dark colour, not a real Classic value. No textures, patches, entities or map lighting.

## fio-editor + native editor UI (verified 2026-12-14)

* `editor/fio-editor`: the editor model (see the table). Every scene change is a
  recorded `Change` (insert / remove / edit of a whole record at a row), so undo
  is exact and the World stays the only scene representation.
* Oracle: `QT_QPA_PLATFORM=offscreen python -m pytest diff/python/test_emit_editor_fixtures.py`
  drives the real Python editor (Qt mouse/key/context-menu events, sequential
  uuids) and writes `tests/diff/fixtures/editor/*.json`; `cargo test -p fio-editor --test editor_fixtures`
  replays the same gestures. Scenarios: draw_and_undo, drag_nudge,
  clone_copy_paste_delete, place_entities, selection_gestures, primary_start_sky,
  place_in_solid, office_floor_edit.
* `app/fio-app`: run from the repo root, `target/debug/fio-app --map maps/X.json`.
  Flags: `--frames N --screenshot out.ppm` (frame readback), `--select-brush ROW`,
  `--play`, `--walk`, `--ticks N` (headless Play).
* Settings (File > Settings...): a port of the Python `SettingsWindow`
  (`settings_ui.rs`, the tables in `fio_app::settings`): the same six tabs,
  groups, fields, keys and `settings.ini` spellings, OK / Cancel /
  Apply & Restart, cache housekeeping and the ARM low-power auto-detect, plus
  one addition, the **Layout** group in the Editor tab (two thumbnails, saved
  as `[View] layout_2d = radiant | hammer`; the old spellings `tabbed` and
  `three_panes` still load): **Radiant-inspired** (default, the Python
  editor's: the 3D view beside the "2D Views" tabs Top (XZ) / Side (YZ) /
  Front (XY), Ctrl+Tab cycles, the inspector under them at 600:300) or
  **Hammer-inspired** (Top, Side and Front each their own dock: tabs of the
  2D area until one is dragged out into its own window).
* Docks (`fio_app::docks`, 7 tests; drawn by `dock_ui.rs`), as `ui.py` and
  `dock_floating.py`: Scene | 3D View | 2D Views over Properties (50:50,
  600:300), each with a title bar (float and close buttons; the Scene
  dock's 28 px header folds it to a strip); docks sharing an area are tabs
  (north). Dragging a title or tab floats the dock in its own window
  (moved by its title, resized from its corner); with Shift held it docks
  into the area under the pointer (outlined while dragging); a double
  click floats a docked dock or puts a floating one back. Separators drag
  to resize. View lists every dock and Reset Layout (Ctrl+Shift+R, asks
  first); P toggles Properties; Ctrl+Tab cycles the 2D tabs (Hammer: the 2D
  docks). A hidden or closed view is not rendered. Verified with xdotool:
  float, Shift-dock as a tab, double-click float and re-dock, close + P,
  fold, Hammer with Side floated beside Top, Ctrl+Tab. Saved on quit (and
  before Apply & Restart) in settings.ini `[Layout]`: Python's own
  `scene_hierarchy_collapsed` / `scene_hierarchy_width`, plus `docks` (the
  native arrangement; Python's Qt `state` is left alone); restored at start
  (8 dock tests, incl. the ini round trip).
* Filter menu (`fio_app::filters`, as `engine/view_filters.py`): the 18
  GtkRadiant-style groups (plus two of the native editor's own, below), ticked while shown, and Show All. A group is
  derived once per object per edit (brushes from the `_brush_class_bits`
  precedence, entities from `class_of` + `class_bits`); the scene item
  caches it, so a filter change only re-tests cached groups and rewrites
  the objects that flip: nothing is re-solved ("rebuilt 0/68" on
  conference_room). Filtered objects are left out of the 3D view, the 2D
  views and picking (the pick functions take a skip test, so an object
  behind a filtered one is still found); the selection is kept, as in
  Python. Edit only: Play shows everything. Oracle fixture
  `tests/diff/fixtures/filters/groups.json`: the group of every brush and thing
  in all 37 maps (25k+ objects) matches Python's. Not yet: the Terrain
  group (no terrain in the editor yet).
* In-world GUI screens (merged from a swarm agent): `fio-sim` `gui.rs`,
  `gui_models.rs`, `gui_runtime.rs` (layouts, bindings, conditions, hit
  tests, presses, GUI I/O, the aim, focus, E / Fire presses through the write
  log so Stop restores) and `fio-app` `gui_bake.rs`, `gui_flap.rs`,
  `gui_screens.rs` (journal-driven screen table), `gui_gfx.rs` (the GUI pass,
  Classic and HD_High), `gui_zoom.rs`. Owner request **Zoom**: a per-layout
  toggle (default off, `"zoom": true`), set from the brush's General tab
  "GUI Screens" group or a Prop's "GUI Screen:" row (one undo step); in Play
  a use prompt, E eases the camera onto the screen, the mouse moves the
  cursor, Tab leaves (Escape keeps its own meaning). Tests: the runtime in
  fio-sim, the screens of the shipped GUI maps against Python's counts, and
  the pass offscreen. GUI-checked: gui_control_test's panel draws in Play
  with its four buttons. Not yet GUI-checked: aiming, pressing and Zoom in
  Play (mouse turning through xdotool is unreliable in grabbed Play here).
  The merge keeps the sky cycle's tint pass beside the GUI pass, and the
  scene derives the GUI screens before the look and uploads both.
  Owner request: every button of gui_control_test works. The I/O host now
  runs the inputs it had been dropping (`fio-sim` `io_world_inputs.rs`):
  - **Portals** Enable / Disable / Toggle over the linked group, SetColor,
    SetTarget (the runtime relinks before its next update), ShowRim /
    HideRim, SetWidth / SetHeight, with OnEnabled / OnDisabled / OnToggled.
  - **Gravity volumes** Enable / Disable / Toggle, SetGravity, FlipGravity,
    SetStrength, SetBlendTime, written back to the brush with
    OnEnabled / OnDisabled / OnGravityChanged fired by the live volume
    runtime (`GameState::gravity`, `fio_physics::GravityVolumes::handle_input`)
    at Python's times, the blend respected, then written back through the
    session's write log. A brush that is no volume keeps the setting
    (`_edit_brush`). Direction parsing is shared with the 2D labels
    (`fio_geometry::gravity`). See "Gravity volumes in Play" below.
  - **LogicSpawner** Spawn (target node or the spawner, max_spawn and
    `_spawn_count`, OnMaxReached, the class by name ignoring case,
    spawn_properties, a random monster, spawn_count scattered within
    spawn_radius, OnSpawn) and SetSpawnType. Spawned things are session
    things, removed at Stop; the count goes through the write log. Their
    classes come from a registry the session builds on the first spawn.
    A spawned Prop is in the world, the index and the scene; the physics
    world does not take on new bodies mid-session yet.
  - Every write goes through the write log, so Stop restores the map.
  Tests: `every_button_of_gui_control_test_works` (aims at and presses
  each button of the shipped map, then checks the panel's readouts, the
  world and the restore at Stop) and three in `io_world_inputs`.
* Visibility (`visgroups_ui.rs`, `fio_app::filters`,
  `fio_app::brush_groups`; after `editor/visgroups_window.py` and
  `engine/view_filters.py`), opened by the toolbar's eye and View >
  Visibility (both ticked while open). Four tabs:
  - **User**: visgroups by member UUID, with a visibility box, a name
    (double-click to rename; blank keeps the old), live member count and the
    group id as tooltip; New from Selection ("Visgroup N"), Add / Remove
    Selection, Select Members, Delete, enabled as Python's `_update_buttons`.
  - **Groups**: the brush groups (`brush_group` on brushes and entities) in
    Python's palette colours with their members; double-click a member to
    select it, a group to rename it (a name in use merges), Select Members,
    Ungroup (each an undo step). Group Selection... and Edit... wait for the
    group dialog.
  - **Auto**: the Filter menu's groups, and Show All.
  - **Cordon**: on/off, Min/Max X/Y/Z (step 16, ordered), Set from Selection
    ("Select something to cordon off").
  The padlock keeps the window above the editor's other windows
  (`[Visgroups] always_on_top`). The scene hides a hidden visgroup's members
  and whatever lies wholly outside the cordon by re-testing cached items
  only (`Scene::set_filters`, keyed on the filters' version). Visgroups and
  the cordon are map data: a change is written into the World's top-level
  `visgroups` / `cordon` at once (not an undo step, as in Python, but the
  map is modified), only while used, without ids of deleted objects; loaded
  with the map (`load_level_data`). Tests: `filters` round trip, `scene`
  `visgroups_and_the_cordon_hide_by_id_and_place`, `brush_groups`. Checked
  under Xvfb on DevTest: New from Selection, hide (floor gone from 2D and
  3D), Ctrl+S writes Python's `to_data` shape, reopen restores the hidden
  group, Set from Selection fits Brush 0 and hides the rest.
  **Design decision (owner):** this window is the pattern for the editor's
  tool windows. The Terrain Editor and the Procedural Map Generator are to
  look and behave as it does when they are ported: a floating window, the
  `qt` tab bar with the padlock (always on top, saved in settings.ini)
  beside it, lists with a header row over full-width rows of `qt` buttons
  enabled by what is chosen, `qt` checks and spins, edits applied live.
  Two filters are the native editor's own (asked for by the owner), after
  World brushes. **Tool brushes**: would-be world brushes with clip,
  trigger or GUI on any face, or nodraw on every face; a trigger, mover,
  water, glass or fog brush keeps its own group. Python has no such group,
  so the oracle test counts them as world. **Nodraw**, a face filter: off,
  the 3D view drops every nodraw face whatever brush it is on, and a brush
  with nothing but nodraw faces is hidden in every view and from picking.
  The renderer does it as Python's does (`RUN_NODRAW`): nodraw faces are in
  the one brush mesh, tagged per vertex (`mapview::FACE_NODRAW`), drawn
  while editing and dropped by a uniform in Play or when the filter is off,
  so neither rewrites the mesh. (Before this the 3D view left nodraw faces
  out while editing, which Python does not.) Checked on a test room
  (nodraw walls with a Dev top): the faces go and come back pixel-identical;
  Play shows only the tops. Scene test over _SHOWCASE and MonsterTest.
* Select > Select Touching / Inside / Partial Tall / Complete Tall
  (`fio_editor::area`, Radiant's area selections as
  `component_edit.select_*`): the one selected brush is the region (its
  record `pos` ± `size` / 2); Inside and the Tall pair consume it (one undo
  step), Touching keeps it selected; the Tall pair work in the shown 2D tab
  (Hammer: the 2D view last under the pointer). `[Display]
  locked_not_selectable_2d` (fallback False, as Python reads it) now keeps
  locked objects out of 2D clicks, the marquee and the area selections.
  Diff fixtures `area_select` (16 steps) and `locked_2d` (11 steps) match.
* Tool strip and status bar as Python's (`toolbar.rs`, `create_tool_toolbar`,
  `create_status_bar`): the vertical strip on the right (Select, Brush,
  Vertex/Edge/Face, Room, Hollow, Clone, Subtract, Scissor, Cutscenes,
  Procedural Tools, Curves, Visgroups, 3D Grid), icons decoded once from `assets/` / `editor.fiopak`, 26 px (40 px
  with Large Toolbar Buttons). One look: a toggled tool's strip is the
  accent, the others neutral. Tools not ported yet are dimmed with a
  tooltip. The bottom bar is Python's: Grid Size and Cull Dist (Display, Camera
  and Renderer are View submenus), then the message (now in the Debug Console). The
  frame counters moved to Debug Tables.
* The tool strip moves, as Python's `QToolBar` does (allowed areas Top,
  Bottom, Right; floatable): drag its dotted grip; an accent outline shows
  where it will land (within 48 px of the right, top or bottom edge of the
  dock area it docks there, otherwise it floats). Docked at the top or
  bottom it runs horizontally. **Rust only** (owner): Play is not on it, but
  in the bottom bar (`play_button`), which is always there. The place is kept in
  `[Layout] toolbar` (`right`, `top`, `bottom` or `float,x,y,v|h`), saved
  with the layout and on quit; Reset Layout puts it back on the right
  (`docks::ToolbarPlace`, unit-tested). Owner request: right-clicking the
  grip opens a menu (the 2D menu's look, its orange strip) with **Top** and
  **Right**, the current one marked; a choice moves the strip there at once.
  GUI-checked: Right to Top and back.
* Owner request: every dialog (each `egui::Window` and `egui::Modal`: Settings,
  Visibility, Delete all, Unsaved Changes, the I/O dialogs, Keys,
  About...) has a thin orange strip (3 px, the 2D menu's `MENU_STRIP`) along
  the top of its title bar, through one `qt::ShowDialog::show_dialog`.
  GUI-checked on Visibility and Delete all. Visibility now
  opens centred instead of over the menu bar. Owner request: a child window
  of a stripped dialog (one it opens over itself) has a green strip instead
  (`show_child_dialog`, the submenu's `SUBMENU_STRIP`): the Settings
  prompts (Auto-Detect offer, info and restart) and the I/O connection
  dialog's validation message. GUI-checked: Settings (orange) with its
  Auto-Detect prompt (green) open over it.
* The 2D views' brush descriptions and outline looks, as
  `View2D.draw_brushes` (`fio_app::type_labels`, `scene.rs`, `ui.rs`
  `type_labels_2d`, the 2D shader):
  - **Descriptions**: TRIGGER / MOVER / DOOR / PHYSICS / GRAVITY DOWN
    (ZERO-G, "(OFF)") / CLIP / NODRAW / COLLISION inside the brush, joined
    with " / ", centred, turned along its long side and kept upright,
    shrunk from 10 to 6 points to fit and left off when it cannot; white
    at 180. A mover's or door's tiny arrow beside it shows which way it
    travels in that view (none along the view's depth), and is the first
    thing left off when the brush is short. The text and motion are derived
    with the brush; each frame the view only projects the labelled brushes'
    outlines (the list is gathered again only when the scene changes).
  - **Mover door**: filled half mover blue, half door orange, split on a
    diagonal through its centre at 45 degrees to its long side.
  - **Dashed pens**: a trigger's, fog's or gravity volume's outline is
    dashed while unselected (Qt's DashLine, 4 on 2 off; a negative segment
    width tells the shader), solid and highlighted when selected.
  Tests port `test_view2d_type_labels.py` (angles, fitting and the arrow,
  every motion case, the mover door's halves) plus labels and gravity
  names. GUI-checked on gui_control_test: GRAVITY DOWN and a dashed outline
  on the gravity zone, DOOR in Top, DOOR with its up arrow in Side. Not yet:
  the gravity volume's and dolly trigger's direction arrows/crosses, the
  flash look, and labels following a mover preview.
* Play hides the editor's entity marker cubes for what Play draws through no
  pass (a PlayerStart, lights, logic entities: `render_kind` with Play's
  rules gives nothing). They are tagged `FACE_EDITOR_MARKER` and dropped by
  the renderer while playing, so the mesh is not rebuilt. Before, the
  PlayerStart's green cube sat under the Play camera and filled the lower
  half of the view on gui_control_test (it was there before the GUI screens
  merge too).
* Textured worlds: the one renderer (editor 3D view and Play) draws brushes
  as Classic's textured pass does (`textures.rs`, `mapview::brush_mesh`,
  `gfx.rs`). Textures load from `assets/textures` (loose or `.fiopak`;
  PNG, JPEG, WebP) once per name per session. A map's textures are read
  from the open archives (each `.fiopak` is opened and indexed once, not
  per read) and decoded, scaled and mip-mapped on every core before its
  brushes are built (Office_1970s opened in 15 s before, 6.3 s after, in
  a debug build on 4 cores). Each goes into the texture array of its size
  class (64 to 2048 px, the power of two nearest its larger side: most
  shipped textures are stored as they are, a 1024 px one keeps its
  detail), with mips, repeat wrap, trilinear and 16x anisotropic
  filtering; the vertex carries bucket and layer, so the world is still
  one draw call. An array is made when its first texture arrives, grows by
  doubling (GPU copy) and each layer is uploaded once (CPU copy dropped).
  A texture that does not load is white, as Python's fallback. UVs are
  Python's: a box face's fixed cube coordinates (the X faces' Z-by-Y extent
  quirk kept), an angled face's projection fitted to its own extent
  (`uv_u`/`uv_v` or `render_uv_axes`), natural faces one repeat per texture
  pixel size, then `textured.vert`'s turn about the face centre, scale and
  shift: affine in the face coordinates, so worked out per vertex when the
  mesh is built (the shader's result exactly). A brush that is not
  `CLASS_TEXTURED` is its colour (`tint`, `colour`, 0.8 grey) on white, as
  the lit pass draws it; caulk faces are not drawn; Glow brushes are their
  glow colour; glass is left out until its pass is ported. Lighting is
  `textured.frag`'s: `(0.1 + ambient) * base` plus each light in range,
  `diff * colour * intensity * (1 - d / r)^2`; Light and LightVolume rows
  (`scene::light_of`, journalled: repacked only when one changes; the first
  128 in slot order, the nearest when there are more), a volume lit from its
  source with Python's box falloff (round / flat, 16-unit edge); then
  distance fog (0.60..0.92 of 4096, colour (0.10, 0.10, 0.15), also the
  clear colour) and the far plane at the view distance. Back faces are
  culled (test: every brush and marker triangle winds counter-clockwise
  from outside). The editor camera starts as Python's: exactly at the
  player start facing its angle, level, 90 degree field of view, 0.1 near
  plane. Compared with Python captures of conference_room and Office_1970s:
  same framing, textures and light. Not yet: emissive decals and effect
  lights, cookies, caustics, shadows, sky, models, map fog / ambient
  settings, Display modes.
* Light grid (`lightgrid.rs`): HD_High's Forward+ grid, world-space cells
  (32 x 32 over the lights' floor plan, 4 layers high), each a 128-bit
  mask of the lights that reach it; a fragment walks its cell's bits,
  lowest first. Built from the packed light rows when the lights change
  (`lights_version`), never when the camera moves: a frame with standing
  lights does no light work on the CPU. A light a cell leaves out adds
  exactly zero there, so Classic's pixels are unchanged (bench frames
  byte-identical with and without the grid). `fio-app --bench N
  [--bench-size WxH] [--screenshot P]` renders the 3D view N times
  offscreen along a turning camera and prints min / median / p95 / mean
  frame times (on this container's llvmpipe, 1280x720, release:
  Office_1970s, 226k triangles, 128 lights, 238 ms -> 61 ms median;
  conference_room, 20 lights, 36 ms either way).
* GPU culling (`cull.rs`): the triangle table is cut into 192-vertex
  chunks, each with a box re-derived only from the pool's own dirty ranges
  (an edit re-derives the chunks it wrote; an idle frame nothing). When the
  3D view is redrawn a compute pass tests every box against the frustum
  and writes each chunk's indirect draw; one `multi_draw_indirect` draws
  the kept chunks in pool order. No per-chunk CPU work in a frame; pixels
  byte-identical. Office_1970s 61 ms -> 40 ms median at 1280x720 (its
  geometry alone, at 64x36: 28.5 ms -> 8.4 ms).
* Anisotropic filtering as Classic's (`settings::classic_anisotropy`):
  Settings > Advanced > Anisotropy (`[Renderer] anisotropy`, read as
  `texture_filtering.read_anisotropy`), Default 2x, never more than 4x
  (`ForwardRenderer.ANISOTROPY_DEFAULT` / `_CEILING`); applied on Save
  (a new sampler, nothing else rebuilt). It was 16x, HD_High's ceiling.
  HD_High takes 8x by default, up to 16x (`settings::hd_anisotropy`).
  (No speed change on llvmpipe; a parity fix.)
* Built binaries (`.github/workflows/fio-build.yml`): Windows x64,
  Windows ARM64 (native runner), macOS (universal `Fio.app` in a DMG,
  ad-hoc signed) and Linux x64 (tar.gz, built on Ubuntu 22.04 for glibc
  2.35+); on a manual run and a push touching the code. The release is made by
  FULL BUILD ALL PLATFORMS (`full-build-all-platforms.yml`, by hand): every
  test, these packages, one GitHub release named by `version.txt`. Each package carries assets,
  maps, cutscenes and the default
  settings.ini beside the executable (macOS: `Contents/Resources`); each
  job checks the architecture and runs the unpacked package from another
  folder (`--ticks 60`; Linux also draws the editor on lavapipe). A
  packaged build (`--features fio-app/packaged`): `default_project_root`
  finds the install first (`project_root_from`, tested), settings live in
  the per-user folder seeded from the shipped file
  (`user_paths::settings_path`, as `editor/user_paths.py`, tested), no
  console window on Windows, the Fio icon in Fio.exe. Checked here: the
  Linux package unpacked elsewhere plays the map, draws the textured
  editor and writes `~/.local/share/Fio/settings.ini`, nothing in the
  install. Not yet: saving a map shipped inside the install (Python offers
  `Documents/Fio/maps`).
* Play input and the pause menu (`pause_menu.rs` ports
  `engine/pause_menu.py`; `play_ui.rs` ports `view_pause.py` and
  `pause_menu_window.py`): F5 takes the mouse at once (raw motion; without
  it, the cursor is re-centred as Python's poll), `[Controls] invert_mouse`
  honoured; focus loss frees it, focus back takes it again. Esc opens the
  menu: the world waits (no time banked), the mouse is freed, the frame on
  screen becomes the backdrop (read back once, 16x block means, smoothed
  to a quarter, drawn stretched; fades 1 s in and out, dimmed 110/170).
  Python's pages (Paused / Save Game / Load Game / Options / Video), keys
  (Up/W, Down/S, Left/A, Right/D, Enter/Space/E, Esc back or close),
  mouse (hover selects, click runs, press and drag on a slider), window
  (title bar drags, arrow collapses, [X] resumes, position kept) and
  metrics/colours. Exit to Editor stops Play; a dead player's Esc leaves
  Play. Sliders write `[Audio]`, Video writes `[Kiosk] window_mode`. Save
  and Load slots are shown disabled with a notice: no session
  capture/restore yet. Checked under Xvfb with xdotool (look without a
  click, menu, Options, sliders, Esc back/close/reopen, Exit).
* Editor mouse look (`set_editor_freelook`, `LogicEditor`): Z latches it
  (no modifiers, not on auto-repeat, not while a text field has the
  keyboard), a right drag in the 3D view holds it until release; Esc or Z
  ends it. 0.15 deg a pixel (pitch within 89 deg), W/S along the ground,
  A/D across, Space up, C down, 300 units/s, Shift x2.5. While it is on,
  the drive keys (alone or with Shift) never reach egui shortcuts; other
  keys still do. (The old right-drag used 0.005 rad/px, E/Q and the map's
  fly speed.) Checked with xdotool. The wheel still dollies; Python's
  changes the FOV.
* Renderer switching (`renderers.rs`, as `editor/renderers.py`): Classic and
  HD_High. View > Renderer (a box on the bottom bar in Python; its tooltip) and F11 (the
  next one; presses within 0.5 s ignored) switch the 3D view at once and
  save `[Renderer] renderer`; the banner of Settings > Advanced is the same
  setting and applies on OK; Low-power Mode leaves the renderer alone (since 2026-12-24). `fio-app --renderer
  NAME` draws with NAME for one run without touching settings.ini. A
  switch re-picks the pipeline and sampler only: the tables, light grid and
  culling are shared, nothing is rebuilt.
* HD_High, slice 1 (`hd.rs` ports `hd_graphics` / `hdr`; `fs_hd` and
  `POST_SHADER` in `gfx.rs` port `surface.py` and the compose / FXAA
  passes): the scene is drawn into an Rgba16Float target with `fioShade`
  (lamp radiance `to_lin(colour) * (intensity * att)^2.2 * 3`, volumes'
  gamma-corrected box falloff, GGX at the default roughness 0.82 /
  metalness 0, ambient `to_lin(0.1 + ambient)`, the indoor ground
  reflection on rough surfaces, fog towards the scene-linear fog colour);
  the indoor exposure (`indoor_exposure`, clamped to Classic's within
  1.25x, `hd::tests::matches_python` checks it against Python's numbers)
  is recomputed only when the lights change. Compose: exposure, extended
  Reinhard, gamma, contrast 1.05, saturation 1.04, vignette 0.22, grain
  0.012, luma in alpha; then FXAA. Office_1970s at 1280x720 on llvmpipe:
  HD_High 65 ms median, Classic 42 ms. Compared by eye with a Python
  HD_High capture of conference_room: same brightness and tone on the
  brick and floor. Not yet: material maps (`_n` / `_m` / `.mat.json`,
  normal and parallax mapping), sky, sun and shadows, generated material
  maps. Bloom, AO, SSR, sun shafts and the exact grain: "Advanced post"
  below.
* Light walk (both renderers): where it went (Office_1970s, Classic): of
  ~41 ms, ~7 ms geometry, ~21 ms the light loop (~10 ms of it the loop's
  own loads, ~10 ms the maths); 97% of the lights a pixel walks are light
  volumes (16.7 a pixel, a quarter of them adding nothing). Now: each
  light's shader rows carry what the shaders derived per pixel
  (`gpu_light_row`: the box half size floored at 1, the radius squared;
  HD_High's decoded colour times the gain and a volume's constant level),
  a volume is skipped as soon as its box fade is zero, and with subgroups
  (Vulkan, DX12, Metal) the lanes of a subgroup walk the union of their
  cells' lights, so each light is one uniform load for all and the loop
  never diverges. A light outside a pixel's cell adds exactly nothing and
  the order stays lowest first: Classic's pixels are byte-identical.
  HD_High: GGX's per-pixel terms are taken once outside the loop and a
  lamp costs one `pow` (was up to five).
* HD_High finish: the float target holds linear light (Python stores
  `encode()` and its compose pass decodes it first: a pow pair a pixel
  for nothing); compose and FXAA load exact pixels (`textureLoad`)
  instead of filtering. Same picture to rounding (FXAA edge decisions
  flip on a 1-level change: 248 of 921,600 pixels moved by more than 2).
  The grain does not move between frames (Python's moves with
  `_env_time`, which redraws every frame): an unchanged HD view is not
  redrawn at all, finish passes included.
* Result (llvmpipe, release, 1280x720, Office_1970s, 60-frame medians):
  Classic 41 -> 34 ms, HD_High 65 -> 47 ms; conference_room Classic
  ~30 ms.
* Advanced post (lane R4; `hd_post.rs` with `hd_bloom.rs`, `hd_ao.rs`,
  `hd_ssr.rs`, `hd_noise.rs`; ports `postfx.py`): Python's order. The
  opaque world is drawn with a second target (`fs_hd` writes `hd_data`:
  packed normal, sky light, roughness), the other opaque and sky passes
  after it; then the resolve (SAO, its 9-tap blur, the reflection colour
  chain and the SSR trace with Python's fallbacks: probe-less env, indoor
  ground colour, sky light), the blended passes onto the resolved target,
  then bloom (5 levels, threshold of the exposed picture, firefly damping,
  tent up-chain added One/One), sun shafts (when the sky has a sun on
  screen), compose and FXAA. Python filters gamma-encoded values; where it
  does, the Rust passes encode the four texels before blending, so the
  linear-light target gives the same filtered values. Settings as Python's
  `hd_graphics.apply`: map/look bloom and AO times the preset, shafts 0.35
  times the preset with a sun, `ao_taps`, `ssr_steps`, `fxaa`;
  `--hd-preset key=value,...` changes HD_HIGH (`hd::HdPreset`). Grain:
  NumPy's `default_rng(20261123).integers(0, 256, (256, 256, 4), uint8)`
  bit for bit (SeedSequence + PCG64, `hd_noise::tests::matches_numpy`),
  sampled with Python's offset of `time % 64`; time advances only on
  frames that are drawn (an unchanged view is still not redrawn).
  Textures and bind groups are made per view size, uniforms written per
  drawn frame. Checked against Python captures of conference_room and
  Office_1970s with each effect off; SSR checked with every surface at
  roughness 0.3 in both (stock maps have none smoother than 0.82 until
  material maps land). Office_1970s 1280x720 on llvmpipe with other
  lanes building (60-frame medians, two runs each): all effects ~210 ms,
  none ~130 ms.
  Not the same: bloom is stored as Rgba16Float (Python R11G11B10F); the
  reflection chain's odd-size mips are box-filtered, not GL's
  `generateMipmap`. Models and other `Stage::Opaque` passes write no
  `hd_data` (not traced, no AO normal) until they add the second target.
* Tried and measured, not kept (llvmpipe, 1280x720, Office_1970s): a depth
  pre-pass with an equal-depth, first-fragment stencil colour pass
  (pixel-identical, but 40 -> 90 ms: back-face culling leaves little
  overdraw); Morton-ordered triangle table (no gain, changes depth-tie
  pixels); finer light grids, 64x64x8 and 128x128x16 (within noise);
  dropping the alpha-test `discard` (only ~2 ms: little hidden-surface
  shading); culling chunks of 48 / 96 / 768 / 3072 vertices instead of
  192 (geometry at 64x36: 8.9 / 6.5 / 8.2 / 19.7 ms against 7.4; no
  change at 1280x720, and 96 doubles the draws on a real GPU); a compact
  vertex format (exact compression saves 4 of 52 bytes; compressing
  normals and colours ends byte-identical Classic, for about a
  millisecond here).
* Look: the native editor has exactly one look, the same on every platform
  (`qt.rs`, one `PALETTE` table): fills instead of outlines, square corners,
  one accent (Fio's orange #E87A00) on slate panels (#1b212b on a #11151c
  backdrop), the bundled Fio UI font at the user's `font_size`. This replaces
  the Python editor's stylesheet colours by decision; the layout, widgets and
  behaviour stay the Python editor's. The 2D grid keeps the Python steps on
  the slate background (#1b212b / #29313e / #3a4455, green origin).
* Drawing follows the Python editor's shape — a thin driver over dense tables —
  with the tables on the GPU (`fio_app::scene`, `gfx.rs`): the 3D triangles and,
  per 2D view, brush silhouette fills, outline/marker segments and a selection
  overlay are dense pools, each object in its own span. Only the objects the
  World's change journals name are re-derived (a selection flip only re-tints
  in place), only their sub-ranges are uploaded, and a view is rendered again
  only when its camera, size or the scene generation changed: an idle frame
  re-derives, uploads and renders nothing (Debug > Debug Tables shows the pool
  sizes and the last frame's work). The 2D views follow `View2D.draw_brushes` /
  `draw_grid`: `_BRUSH_STYLE_COLOURS` pens and fills by the same precedence,
  convex silhouettes (`ConvexGeometry::silhouette`), the yellow 2px highlighted
  pen, the grid colours above, no
  grid under 4px spacing, QPainter's aliased pixel convention and square caps.
  What the outliner shows of an object is read again on its STATE journal
  entries, and the tree is built again only when that is another (adds,
  removes, kinds, groups) or a filter changed; a new name is written into it.
* fio-editor indices: `BoundsIndex` (journal-driven per-brush bounds and
  per-plane 512-unit cell grids) serves click picking, the 2D candidate list and
  marquee (`pick::*_indexed`, equal to the brute force over random points, rects
  and rays through edits: `tests/indexed.rs`), and the surface a ray meets
  (`decal_edit::brush_surface_indexed`); undo keeps field deltas
  (`delta::Patch`), verified by replay in both directions, not whole records.
* Verified by eye (screenshots) on conference_room: both layouts, selection
  highlight in all views and 3D, inspector, outliner, Debug Tables (idle: 0
  bytes uploaded, 0 views rendered); xdotool: Brush tool drag in the Top view
  creates a brush (status "Draw brush", undo 1), Ctrl+S writes 69 brushes,
  Ctrl+Z → 68 / redo 1. `--play --walk` walks from the start into a wall with
  zero penetration; the UI disables editing while playing. `tests/scene.rs`:
  after draw, nudge, selection, undo, redo, delete, every pool equals a fresh
  build, an idle sync uploads nothing, a drawn box uploads exactly its 36
  triangle vertices and 3 x (6 + 4 + 4) 2D elements.
* Gaps (editor): BigWorld editor streaming (Python edits a resident window;
  since done otherwise: `fio-sim::streaming::editor`);
  brush groups (`movable_with_mates`, `regroup_copies`); `sync_item_props`;
  terrain in placement; the history byte budget; resize handles, group
  scale/rotate, vertex/face editing, texture browser, I/O editor; clone
  placement follows the cursor in Python (finalised immediately here); Python
  removes by equality, Rust by identity. Inspector edits commit on drag end /
  focus loss (no live preview); typed property widgets (`PropertySpec`) not used.
* Gaps (app, toward pixel parity with the Python editor; reference captures:
  `diff/python/capture_editor.py`): Classic is started (textured brushes,
  point lights and light volumes, fog; see "Textured worlds"); not yet its
  sky, glass/water/fog passes, decals, shadows, translucent
  triggers and clip brushes, the 3D overlay icons and wireframes, Solid Lit
  / Wireframe modes; models are drawn (see "Model pass"); the remaining
  entity markers (path nodes, effects, portals) are still boxes; no
  HD_High beyond slice 1 (above); 2D: entity icons, model
  wireframes, labels, type labels, dashed pens, resize handles, curve wires,
  light volumes, I/O links not drawn (entities are square markers); no asset
  browser, tool strip, debug console or status-bar combos; egui fonts and
  widgets, not Qt's; no plugin UI.

## Worker pool (`engine/fio-par`) — 2026-12-15

* One persistent pool (rayon underneath; reason in its `Cargo.toml`) for
  every data-parallel stage. Only order-preserving operations are exposed
  (`map`, `map_owned`, `map_range`, `for_each_mut`); no reductions, so a
  stage's result is fixed by its input order, not by the scheduling.
* Each stage names a size below which it runs inline (no hand-off), so
  tick-rate stages cost nothing until there is enough work.
* `with_threads(n, ..)` runs a stage on an n-thread pool: tests compare
  1 thread and 4 bit for bit (`fio-par` own tests; `fio-app/tests/scene.rs`
  `the_scene_build_does_not_depend_on_the_core_count`).
* Loading (textures, brushes, sprites) uses it; `fio_app::par` (threads
  spawned per call) is gone.

## Monster AI on the cores (`fio-ai`, `fio-sim`) — 2026-12-15

Shipped maps have at most a handful of monsters (AI step ≤ 0.008 ms), so
every parallel path is gated by size and runs inline below it. The work is
proven on crowds: `fio-diff/tests/ai_crowd.rs` builds MonsterTest with n
monsters on two teams.

* **Nearest enemy** (`nearest_enemy_rows`, O(n²), 71% of an AI step at
  1,024 monsters): packed per-team enemy lists (or one list with the own
  team masked, past 8 teams), searched in 8 lanes that each keep their own
  first minimum, merged by (distance, row): exactly the Python argmin,
  ties and NaN included. Rows split across cores from 512. Kernel alone,
  this container: 1,024 rows 0.71 → 0.27 ms on one core, 0.15 ms on four;
  4,096 rows 20.3 → 4.4 ms on one core, 1.3 ms on four.
* **Write log of the AI** (`Monsters::log_writes`): one positional pass
  when a record's keys kept their order, position-hinted lookups when
  `is_shooting` came and went, unchanged values moved rather than copied
  into the shadow. The comparison runs across cores from 512 monsters; the
  log is written in monster order.
* **Hashing**: the AI's maps, the collision grid, the cell index and
  streaming use Fx instead of SipHash (iteration order never reached a
  result: it was random per run before).
* **Table and signature**: `MonsterTable::gather` reads each record in one
  pass (ten `get`s each scanned it); the nearest-enemy cache signature keeps
  team codes, not a String per monster, and is compared in place.
* **Ground rays** (`raycast_down_batch`): one ray per query, split across
  cores from 512.
* Proof: `nearest_enemy_matches_the_reference_on_any_layout_and_thread_count`
  (60 random layouts with ties, NaN, 1–40 teams; 1 and 4 threads against
  the original loop); `crowd_is_the_same_on_any_number_of_threads` (200
  monsters, 120 ticks, positions as bits); `record_against_logs_what_the_general_path_logs`
  (4,800 random record pairs); every `trace_play.py` map still bit-identical.
* Not parallel yet: the per-monster movement pass (`update_dense`'s chase
  and step), which writes the world in row order as Python does.

### Monster arenas: teams fighting to the last

`diff/python/make_monster_arena.py` writes `tests/diff/maps/Monster_Arena_TxN.json`:
a sealed room with T teams of N monsters each (4x12, 4x64, 8x64, 8x128),
standing in blocks around a ring, all awake, every one in sight of every
other. The player is walled off in a side box, so only the teams fight.

* `tests/monster_arena.rs` `teams_fight_until_one_is_left` (4x12): every
  team takes damage, the living count only falls, one team is left by 21 s
  (yellow), and the player is never touched.
  `a_big_battle_is_the_same_on_any_number_of_threads` (8x64, 600 ticks):
  per-second team totals, every monster record and every position (as bits)
  are equal on 1 and 4 threads.
* Against Python: fixtures from `emit_trace_fixtures.py` for 4x12 (the whole
  battle, 1,320 ticks) and 4x64 (600 ticks) are bit-identical in every trace
  component, ratcheted in `trace_parity.json`.
* `bench/run.py --arenas 4x12 8x64 8x128` runs the suite on them (copied into
  `maps/` for the run, then removed). This container, Classic, 120 frames,
  median Play tick: 48 monsters Python 1.51 ms / Rust 0.079 ms (19x); 512
  monsters 4.6 / 0.74 ms (6.2x); 1,024 monsters 9.31 / 1.61 ms (5.8x).
  Map loading is 20–30x faster, peak memory 1.56x lower. The lead narrows
  with the crowd because Python's AI step is numpy-vectorised and Rust's
  per-monster movement pass is still serial: that pass is the next target.

## Render thread (`fio-app/src/render_thread.rs`) — 2026-12-15

* Frames are recorded, submitted and presented on `fio-render`. The `Gfx`
  moves there with the frame's jobs (views, egui primitives, texture
  changes, target sizes) and comes back when the UI thread next needs the
  GPU: after it has handled input, run the simulation hand-off, built and
  tessellated the next egui frame. Pipelined one frame deep; nothing is
  locked.
* The UI no longer touches the renderer while it builds a frame: each view
  target's egui texture id is made at start-up (`Gfx::view_ids`), the UI
  records the size it wants, and the render thread resizes the target
  before drawing. The bottom bar reads `App::renderer`; settings, F11,
  resizes and the pause backdrop take the renderer home first
  (`App::gfx_home`).
* A panicking frame is caught there; the renderer comes back and the status
  bar says so. `--frames`/`--screenshot` collect the last frame at once:
  screenshots byte-identical to before (MonsterTest, conference_room);
  `--play --walk --frames 90` ends at the same tick and position.
* Measured (Xvfb, software GPU, ms per frame): recording a frame is
  0.05–0.1; the UI thread's own work is 1.2 (editor) to 2.2 (Play); the
  rest of its frame is waiting for the previous frame's GPU work, which on
  this machine is the rasteriser itself (7 ms editor, 26 ms Play at
  1280x800). Debug > work shows "render (ms, own thread)".

## Textures load in the background (`fio-app/src/textures.rs`) — 2026-12-15

* Brushes and sprites name a **logical texture id**; `Textures::map[id]`
  says which array layer it draws, and the GPU reads that through a storage
  buffer (`tex_map`, group 1 binding 9) in `vs` and `sprite_vs`. Uploading a
  texture changes one map entry, never a vertex: no brush or sprite is
  rebuilt when pixels arrive.
* `preload` (the map's textures) and `preload_paths` (its sprite images)
  read the files in turn, then inflate and parse only the image headers on
  every core. Each name has its id and pixel size (what UVs need) when they
  return; the pixels decode on `fio_par::background`, a separate pool of
  cores-1 threads, so the editor's own stages never queue behind a decode.
  Until its layer is uploaded a brush texture draws white (id 0) and a
  sprite draws nothing (id 1, transparent).
* `gfx::apply` polls finished decodes, `TexArray::sync` uploads them and
  rewrites the id map only when `map_version` moved. Opening another map
  cancels decodes still queued for the old one.
* `--frames`, `--bench` and `--screenshot` wait for every decode, so their
  output does not depend on timing: MonsterTest and conference_room
  screenshots are byte-identical to the synchronous loader's.
* Office_1970s scene build 1047 ms (serial) → 155–165 ms; sprites
  (`ents` in `load_cost`): MonsterTest 213 → ~60 ms, gravity 280 → ~70 ms.
  Interactive: the window paints about 2.3 s after launch, with textures
  already there.
* Tests: `textures` `preload_matches_lazy_loading`,
  `a_texture_draws_white_until_its_layer_is_uploaded`; `fio-par`
  `background_work_does_not_hold_up_stages`.

## Where Play and loading spend their time, and the cores (2026-12-15)

Rust-only profiles (not comparisons with Python), kept as ignored tests:
`fio-diff/tests/tick_cost.rs` (per-map tick cost, 600 ticks walking) and
`fio-app/tests/load_cost.rs` (open, scene build, entity table + sprites, F5).

* **Ticks are microseconds.** Mean tick 0.0003-0.1 ms on every shipped map;
  the monster AI step at most 0.008 ms. Splitting a tick across cores would
  cost more in hand-offs (tens of microseconds) than it could save, so the
  tick stays on the one simulation thread; row-parallel AI waits for maps
  with hundreds of awake monsters.
* **The one hitch: BigWorld streaming on Office_1970s.** Crossing a cell
  edge parks or unparks ~1,700 objects in one tick: 19-21 ms. Two causes,
  both in `WriteLog`, both fixed: `record_change` scanned the session's
  whole first-write list (`order.contains`) on every write (quadratic over
  a session), and the first write of an object copied its record twice
  more than needed. Then 7-9 ms. Streaming now writes through
  `WriteLog::write_keys`: only the 3-6 keys it parks with are copied and
  compared, not the whole record (a brush's geometry), and the write log's
  maps hash with `fio_world::fasthash` (Fx) instead of SipHash. Worst tick
  now 3.2 ms (`tick_cost`). `fio-diff/tests/write_keys.rs` checks the keyed
  path records, journals and restores exactly as the whole-record path.
* **F5 on Office_1970s: 250 -> 162 ms.** Profiled (callgrind): props'
  model bounds (32 OBJ files, 16 MB of text, read and parsed one by one)
  and streaming's 20,000 parks at start. Props now find every model first,
  then `ModelBounds::read_asked` inflates and parses them on every core
  (55 -> 20 ms; `models_read_together_match_one_at_a_time` compares 1 and
  4 threads with the serial bits); streaming's start 120 -> 75 ms with the
  keyed writes. Commits no longer copy an object's id and name unless they
  changed. Left: the entity index (20 ms), the spatial grid (10 ms), Soma's
  first `prepare` (~13 ms in the tail).
* **Opening Office_1970s: ~560 -> ~335 ms** (`load_cost` `open_big_map`,
  profiled with callgrind). The parsed document's records were copied three
  times on the way into the World (`load_level_data`, each thing's
  `from_dict`, `World::from_level`) and every copy dropped again; opening a
  file now moves them (`Editor::load_doc_owned` -> `load_map_owned` ->
  `load_level_data_owned` -> `World::from_level_owned`; the borrowing
  versions clone once and call these, so there is one code path). Legacy
  string healing and `Thing::base_to_dict` work in place instead of
  rebuilding each property map with quadratic inserts, and
  `is_physics_setting` no longer builds the 22 physics defaults for every
  key of every Prop. Left: JSON parsing (~25% of the rest, serial).
* **Loading uses every core** (`fio_par`, results in input order, so
  the output is identical whatever the core count):
  * textures: archive members are read in turn and then inflated,
    CRC-checked, decoded and mip-mapped on every core (`RawMember::finish`,
    `Assets::bytes_deferred`; inflating used to be in the serial read);
  * brushes: each brush's mesh and 2D outlines are derived on every core,
    then written to the pools in row order (scene tests compare against the
    serial whole-map mesh);
  * sprites: every new recipe's first image is decoded together
    (`Sprites::pending_images`, `Textures::preload_paths`): MonsterTest
    213 -> 67 ms, _SHOWCASE 298 -> 76 ms, Simple_Map_Test_Extended
    289 -> 71 ms, gravity_test 280 -> 80 ms.
* Texture decoding (Office_1970s: 132 textures, 213 MB of mips, ~800 ms
  on 4 cores) is off the UI thread now: see "Textures load in the
  background".

## Shared object keys (`fio-json::Key`) — 2026-12-15

* Object keys are `Key`s: one interned copy of each name (keys up to 48
  bytes, at most 65536 distinct; past either a key holds its own copy, and
  the two kinds compare, hash and order alike). The parser looks a key
  without escapes up straight from the source; copying a record copies
  pointers for its keys. Office_1970s has 480k keys and 207 distinct ones.
* Opening Office_1970s: resident memory +133.8 -> +104.1 MB; copying every
  record ~34-47 -> ~24-37 ms; `to_level` ~51-67 -> ~36-48 ms (ignored test
  `load_cost::big_map_records_memory`). Workspace tests: 906 passed.

## Comparative benchmark suite (`tests/bench/`) — 2026-12-15

* `bench/run.py` runs Python Fio and Rust Fio on the same maps, each run a
  fresh process on the same machine, under Classic and HD_High
  (`--renderers`), and writes `report.md` / `report.json`. Definitions and
  caveats: `bench/README.md`. It covers map loading, map saving, the editor
  frame (wall and UI-thread CPU), 2D drawing (three 640x480 views), the
  Play tick, the render frame (640x360), CPU by thread and memory.
* Stepped suites (same work every run): `bench/python_fio.py` (through
  `MainWindow`, logic thread stopped) and `fio-app --bench-suite OUT
  [--suite-frames N]` (`fio-app/src/bench_suite.rs`). As-shipped audits:
  `tools/audit_play.py --loop` and `fio-app --play-audit SECONDS
  --audit-json OUT` (60 Hz paced, per-thread CPU from `/proc`, RSS). The
  scripted input is `bench_compare._script` (`script_matches_python` test).
* Smoke-tested on MonsterTest under both renderers: all four runs give
  results, every result records the renderer it ran with, and
  `settings.ini` and `maps/` are left unchanged. No comparison is quoted
  before parity (PARITY.md gate 4).
* Runs on macOS: thread CPU and memory from Mach there (`probe` in
  `bench_suite.rs`, `tools/proc_stats.py`); the Python tools set Fio's GL
  3.3 core format before the QApplication as `main.py` does
  (`bench_compare.make_app`; without it macOS gives a legacy context),
  print message boxes instead of waiting on them, and a stalled phase dumps
  every thread's stack and exits (`faulthandler`). A failed run exits non-
  zero at once (it used to keep the process alive on the editor's threads).
  `run.py` streams each run's output and keeps it in a log.
* Play's left click now queues a shot (it was only scripted before):
  checked under Xvfb with a pistol start, three clicks gave three shots.

## Property editor (`fio-app/src/props.rs`, `props_ui.rs`) — 2026-12-15

A port of Python's property editor (`editor/property_editor.py`), slice 1. It
replaces the old raw key/value inspector in the dock's Properties tab.

- **Header.** Python's purple Name field, the ID button that shows the
  object's UUID under it (read-only, selectable), and "Targeted by:" in green.
  - Targeted by lists every object whose I/O output names this one, as
    `Name (I/O: Output)`. It reads `fio-logic`'s `TargetIndex`, built once per
    World change, not per frame. Test: `props_targets` (LogicCommand_1 on
    MonsterTest is targeted by PlayerStart_1's OnPlayerSpawn).
- **Brushes.** Python's tabs, shown by its rules: General, Trigger, Mover,
  Door, Physics, Gravity, Shader, Appearance, I/O.
  - General: the Brush Type group (Shader combo, Lock), and "Behaviours"
    with Trigger, Mover, Door, Physics, Gravity and Light Volume.
  - A behaviour goes through `fio-geometry::kinds` (Python's
    `brush_kinds`), so the kinds exclude each other as Python's do. A mover
    and a door replace each other, and gravity is refused on a locked brush.
    Light Volume says it is not in this version of Fio yet.
  - A shader brings Python's defaults (`on_shader_changed`); `<None>` clears
    them.
  - A curve shows Collision and Lock instead.
  - Each change is one undoable command (`SetBrushRecord`), named in Edit's
    Undo.
- **Things.** A Properties tab with the kind's rows in Python's order
  (`primary_properties`, taken from Python's per-class lists), an "Other"
  section for the rest, and an I/O tab (below).
- **I/O tab** (`io_ui.rs`, from `io_editor_widget.py`; `fio-editor::io_edit`):
  - Entities get the I/O Enabled box (off: grey headers, "Disabled",
    buttons off); trigger, mover, door and gravity brushes have the tab
    without it.
  - Output Connections table in Python's colours. Targets resolve by UUID
    first, so a renamed target shows its new name with "Resolved by ID (was
    '...')"; a missing target is red, an input or output its type lacks is
    orange with the `validate_connection` message.
  - Add / Edit / Remove / Copy, double-click, the right-click menu, Remove's
    confirmation; Available Inputs pills.
  - The modal Add/Edit Output Connection dialog: outputs and inputs from the
    registry, the Target completer and its menu (door/mover brushes,
    entities, groups), Python's validation; it stores `target_id` (the
    UUID) by `_resolve_target`'s rules, and an unnamed picked target is
    named and given a UUID in the same step.
  - Every edit is one undo step (`EditConnections`; the console's
    `SetConnections` is the same edit). A brush with no connections left
    loses the key, as Python writes it.
  - Tests: fio-editor `io_edit` (8), `io_ui` (7). Checked under Xvfb on
    MonsterTest: PlayerStart_1's row, double-click Edit to a 1.50s delay and
    Ctrl+Z back, LogicCommand_1 renamed "Cmd" (the row shows Cmd, "Resolved
    by ID (was 'LogicCommand_1')"), Add with Mover01 picked from the menu
    (Open chosen), and Ctrl+S saved Mover01's UUID as the link's `target_id`.
  - Not yet: a GUI surface's own I/O (button outputs) in the lists;
    arrow keys in the completer.
  - Each row follows Python's widget choice: the 8-way angle combo, check
    boxes for flags ("Enabled" for a light's state), integer and decimal
    spin boxes with Python's ranges, and text.
  - Python's skip rules (`_iterate_thing_properties`) hide the keys it hides.
  - An edit to a key that is not per-object (`PER_OBJECT_KEYS`) goes to
    every selected object of the same kind, as Python's does.
- **Brush kind tabs** (`fio_app::forms`, drawn by `forms_ui.rs`). Trigger,
  Mover, Door, Physics, Gravity, the four shader groups (Glass, Glow, Water,
  Fog) and Appearance are Python's controls, as data: each tab is a list of
  fields in Python's order with its labels, ranges, defaults and tooltips,
  and rows shown or greyed by Python's conditions.
  - Trigger: Show AABB, type, activation (Use Label for "use"), poll
    interval, the Detection Filters group, action, save, Target Node for
    teleport, the Damage group (greyed while physics props are detected),
    Dolly Zoom and its settings.
  - Mover: speed, distance, direction (greyed while rotating), PathNode
    Waypoint, Options (start on, rotate, the rotation axis).
  - Door: Slide or Swing and their rows, Linked Doors, Door Options and the
    key name.
  - Physics: Mass (sets the density, as `brush_body.set_mass`), density,
    collision shape, the switches and the four numbers.
  - Gravity: direction, strength, enabled, blend time, reorient, and what
    it affects.
  - Shader: Glass (tint, opacity, distortion, refraction in hundredths,
    Fresnel), Glow (the brush colour, intensity, Glowing, Emissive), Water
    (quality, top only, tint, opacity, Emissive, Caustics with Reach and
    Strength, distortion, Surface, Direction and Flow Speed), Fog.
  - Appearance: Brush Colour and Reset.
  - What Python's handlers do besides is in `forms::set`: Hurt ticks "Hurts
    on contact" (and amount 10), leaving Hurt unticks it, detecting props
    turns damage off, a key door gets `blue_key`, rotating zeroes a mover's
    direction, a colour drops a console tint and is refused on a trigger.
    Caustics Off and Direction off take their keys off.
  - Controls write a working copy of the brush; once the mouse is up and no
    field is being typed in, what changed is sent: one key as a property
    edit (shared with the selection, as `update_object_prop`), more as one
    record edit. A slider drag is one undo step.
  - 6 unit tests in `forms.rs`. Checked under Xvfb: Brush 0 made a trigger,
    Action hurt ticks Hurts on contact, Monsters ticked then undone alone,
    Dolly Zoom's rows appear; Brush 1 Water (all groups, Direction on, an
    Opacity drag undone as one step); Brush 2 Physics (Mass 690 kg).
- **Entity groups** (`forms::thing_groups`), under the Properties rows as
  Python lays them: Monster (Monster Type and Variant first; the AI group
  with hearing range, gunfire, Team, Projectile Sprite for flyers, Patrol,
  its node and mode; Behaviour Flags), Path Node (radius, show radius,
  affects type, Next Node, wait, speed), Cinematic Camera (cutscene file
  from `cutscenes/`, path target, speed, FOV, look ahead, LookAt return),
  Shake (intensity in per cent, duration) and Spawner (type, target node,
  max, per spawn, scatter).
  - A monster's type brings its sprite size and no variant, in one undo
    step (`SetThingProps`, new in fio-editor); turning Patrol off clears its
    target. The patrol list greys nodes that want the other type, as
    Python's.
  - Their keys are the ones Python's skip rules take off the rows, so none
    shows twice (`every_group_key_is_one_the_skip_rules_take_off_the_rows`);
    a class whose groups are all ported no longer shows "Other Properties".
  - Fixed on the way: the path node lists compared the World's type token
    with `path_node`, but the World stores Python's `pathnode`, so the
    Trigger, Mover and patrol node lists were empty. Test:
    `a_monster_page_lists_the_maps_path_nodes`.
  - Checked under Xvfb on MonsterTest: Monster_1 (Target Node PathNode_2;
    human to flying gave 160 x 160, `<None>` and the Projectile Sprite row,
    and the 3D sprite changed; one Ctrl+Z put it all back), PathNode_1.
- **Light rows** (`forms::thing_before`, `row_fields`), drawn where Python
  builds them: above the primary rows a Light's Colour swatch (0..255
  ints), Attach to Mover, Follow Path and the colour-from-texture rows (a
  Light Volume has those last ones too; a Decal has Attach to Mover); the
  Cookie Image picker in place of the `cookie_texture` row.
  - Attach to Mover and Follow Path are checkboxes that only show their
    rows (kept while the page shows the same object); unticking clears
    `parent_mover` and `parent_offset`, or `path_target`. A mover chosen
    sets the offset from it; a missing one keeps the offset. Follow Path's
    rows are greyed while the light rides a mover.
  - Browse... lists the pictures under the start folder (`assets/textures`
    for the texture colour, stored relative to it; `assets/textures/cookies`
    for the cookie, stored relative to the project) in a popup, not Qt's
    asset dialog. Region boxes store `""` for the whole picture
    (`texture_light.region_of`); a spin box's value has its decimals.
  - The page's grids share one label width, so the dedicated rows line up
    with the generic ones as in Python's single form.
  - 5 unit tests in `forms.rs`. Checked under Xvfb on MonsterTest's
    Light_00: Mover01 listed and chosen (Follow Path greyed), unticked,
    PathNode_3 chosen, black.jpeg picked (region and gain enabled) and
    undone alone, Galaxy.jpg as the cookie.
- **Portal rows**: Attach to Mover, a gap and Portal Target (the other
  portals, and "Select ->", which selects the linked one) above the rows;
  Shimmer in place of the `shimmer` row, with Pulse and flicker under
  Feather and the Rim Colour (0..255) under Rim or Show Rim; `color` and
  `shimmer_pulse` are skipped as Python skips them.
  - Linked portals share one active state (`editor/portal_links.py`): a
    new Portal Target (`sync_group_to`) or Active (`set_group_active`) sets
    the rest of the group in the same undo step, through the new
    `Command::Together` (several commands, one `begin`/`commit`). Edits
    shared with the selection use it too, so they are one step as Python's
    one `save_state`. Tests: `commands_together_are_one_step`,
    `a_portal_group_follows_links_either_way_and_the_edit_about_to_be_made`,
    `shimmer_reads_as_python_does`.
  - Checked under Xvfb on Portal_Test: Portal_1 unticked Active and Portal_2
    went inactive with it; Select -> moved to Portal_2; one Ctrl+Z put both
    back; Shimmer Rim showed Rim Colour and hid Pulse.
- **Decal rows** in place of their keys: Attach to Mover above; Text (as
  typed), Font (`decal_text.font_names`: Python's six, then the other font
  files under `assets/fonts` by the name they give themselves, read with
  ttf-parser once per project), Text Colour, Text Size (10..100 %), Text
  Offset X/Y (-50..+50 %), Tint (0..1 with Reset), and Emissive with its
  Light Intensity and Light Radius (`_add_emissive_rows`). Tests:
  `decal_fonts_are_pythons_then_the_others_by_their_own_names`,
  `a_decal_draws_its_text_and_glow_rows_in_place`. Checked under Xvfb on
  Elevator_Test's F1_Sign (VT323 listed and chosen; Emissive shows its
  rows).
- **PlayerStart rows** under its Angle: Start: Primary (greyed on the
  primary; ticking it on another is `Command::MakePrimaryStart`, one step:
  the one `primary` flag moves, the sky cycle moves when the new start has
  none, and the sky image and HD sky (`hd_graphics.KEYS`, recovered and
  canonicalised as `canonicalize_hd_sky_ownership`) go to it), Starting
  Weapon, and on the primary only Sky image (None, Cloudy sky, Space or a
  custom panorama from `assets/backgrounds`, Clear for a custom one) and
  Sky cycle (its summary, Clear, and Edit... as a JSON dialog that will not
  store text with a problem).
  - Tests: `making_a_start_primary_moves_the_sky_with_it_in_one_step`,
    `a_sky_cycle_reads_as_the_panel_summarises_it`. Checked under Xvfb on
    Elevator_Test: Clouds set, the start cloned (no sky rows on the copy),
    the copy made primary (Clouds now on it), a cycle stored from the
    template ("Day > Evening (3.5 min, then holds)").
  - Not yet: Browse imports from outside the project.
- **Sky cycle** (`fio-sim/src/sky_cycle.rs`, `hd_sky.rs`; after
  `engine/sky_cycle.py`, `hd_graphics.sky_settings`): parse, problems,
  time, HD/Classic/light blends, `fnmatchcase`, `SkyCycleRuntime`.
  PlaySession starts it with the primary start and updates it after the
  light fades; the lights it drives are written through the WriteLog
  (journalled, restored at Stop) at most 10 times a second. Exact against
  Python (`diff/python/emit_sky_cycle_fixtures.py`): conference_room run by
  a PlaySession for 3900 ticks (frame and 20 lights at 301 samples), a
  synthetic map with a preview, and the maths fixture; trace parity
  unchanged. The renderers get it through `Scene::sync_look` (`hd::Look`,
  re-made only when the cycle's look version or a PlayerStart changes):
  HD_High's compose pass takes the look's EV, white balance, saturation,
  contrast, vignette and grain (the map's own `hd_*` values in Edit too);
  Classic multiplies the frame by the cycle's tint. `skycycle` console
  command. The editor's cycle check has the `classic` and light-entry
  checks. Not yet: panoramas and their cross-fade (no sky pass), bloom, AO
  and sun from the HD sky, texture-following lights, savegame wiring.
  Checked under Xvfb on conference_room in Play (Classic): by 27 s the
  frame has gone amber (mean colour 48,99,57 to 52,88,44). That check found
  an older fault: in Play with the mouse grabbed the scene's uploads never
  ran (the World is on the owner thread at the frame's upload point), so
  Play's changes reached the GPU only by chance; `App::upload_scene` now
  uploads whenever the renderer is home.
- **Spawner**: the Fire row (a FIRE Effect spawner's variant, in
  `spawn_properties.fire_texture`) and the Monster Spawn Settings group
  while it spawns monsters (type and variant greyed under "Spawn random
  type & variant each time"; unticking stores what they show). A spawner
  turned to anything else drops its monster settings. Python's page also
  blanks a monster spawner's `variant` each time it is shown (its
  on_random runs before the variant list is filled); that is not copied.
  Test: `a_spawner_keeps_monster_settings_only_while_it_spawns_monsters`;
  checked under Xvfb on Spawner_Test.
- **LogicState**: Python's key-value table in a titleless teal group:
  Refresh Live Values, Store and Capacity rows, Key / Type / Value /
  State columns from `initial_data` (and live values while playing),
  Add Key (`new_key` = "value", numbered when taken), Remove Selected
  (clicking a row's State selects it) and the "n / 100 designer keys"
  count. Edits write the whole table back to `initial_data` as Python's
  `_kv_write_back` does: values parsed with `state_values` rules, blank
  keys skipped, one undo step. Test:
  `a_logic_states_table_writes_back_as_python_does`; checked under Xvfb
  (Add Key, value edit, Remove Selected).
- **Prop**: Python's dedicated Prop page in place of flat rows (as
  Python, no primary rows). General: Representation (Model / Sprite;
  Model with no mesh takes the whole Oil Barrel preset, Sprite restores
  its sprite, a collectible's own, at 32 x 32), Presets (Oil Barrel, Ball,
  or the model's file name) with Browse... over `assets/models` (*.obj,
  *.glb; a model's settings come with it, `model_settings`), the Oil
  Barrel's Variant, Scale and Rotation as three bare boxes (typing one
  changes only that element on the rest of a selection, as
  `update_object_prop(component=)`), Tint, Sprite Path ("...") and Sprite
  Size, and the I/O note. A Collision tab (Off / AABB / Mesh / Simplified,
  one undo step) for a plain Prop, and an Animation tab while it shows a
  model: Rotate, Mode, Axis, Speed, Swing arc or Turn angle, Ease,
  Rotating at start, greyed until Rotate is ticked, with the physics
  warning. `update_object_prop`'s rules come with it: a Prop's physics is
  not a setting, a plain Prop takes no physics setting (the Ball on a
  plain Prop is its look only), a prop_physics always collides as
  Simplified and its mass goes with its scale (`rescale_mass`). Tests:
  `a_props_representation_collision_and_model_follow_python`,
  `models_bring_their_settings_as_python_lists_them`,
  `a_physics_props_mass_goes_with_its_volume`; checked under Xvfb on
  DevTest (tabs, Rotate and Mode, Sprite then one Ctrl+Z). Not yet: GUI
  Screen (no `gui_models`), the Collision tab's Show, status line and
  Edit / Save / Discard (`collision_edit`), the Rotate Preview, and a
  prop_physics' own groups below.
- **prop_physics**: Python's page. General: Interaction (Carryable,
  Collectible) and Collection above Representation, shown while
  Collectible: Collect as, Item (the map's item names), Key and Collect on,
  or Amount and Sprite (Choose... / Clear) for health, then Respawn after n
  sec and Lit by world. A collectible shows its kind's sprite and switches
  to Sprite; the Sprite Path row hides while a collection type owns the
  sprite. After the I/O note, Explodes: ticking writes out
  `EXPLOSIVE_DEFAULTS`, and the Explosive section shows Health, Damage,
  Radius, Push, Volume, Shake, Heat haze, Wreck, Launch strength, Husk
  time, Debris, Burn time, Fuse, Scorch and Hard knocks, greyed as
  `_barrel_wreck_rows` does. A Physics tab in place of Collision: Solid,
  Mass, Gravity, damping, Friction, Rolls, Falls over (ticks Solid),
  Bounciness, Collision Shape (Simplified, greyed) and Collision Size (all
  zero takes it off). `update_object_prop`'s selection rules: a plain
  Prop takes no physics or collection edit, a prop_physics stays
  Simplified and rescales its own mass, a float stays a float; multi-key
  Prop edits reach the rest of the selection. No "Other Properties" on any
  page now. Tests: `a_physics_props_*`,
  `a_selections_plain_props_take_no_physics_or_collection_edit`,
  `explodes_writes_its_settings_and_the_wreck_rows_follow`,
  `collect_kind_is_what_normalise_collect_type_makes_it` (collection and
  explosion helpers checked against Python's on the same inputs). Checked
  under Xvfb on DevTest's grey barrel: tabs and rows, Explodes and its
  defaults then one Ctrl+Z, Collectible (Pistol sprite, no Sprite Path)
  and back to the model, the Physics tab, Falls over ticking Solid. Not
  yet: Leaves flames behind / Select fire spawner / Fires (an entity plus
  its I/O in one step), the Radius eye (2D blast preview), the collision
  Show / status / Edit rows (so the section counts 11 where Python's
  counts 14).
- **One "Properties".** An entity's first tab is titled General, not
  Python's "Properties", so the dock's name never shows twice (by
  decision; a brush's first tab was already General).
- **Play.** The page is read-only while playing.
- **Tests.** 4 unit tests in `props.rs` (titles, row choice, behaviours
  excluding each other, shader defaults) and `props_targets`. Checked under
  Xvfb on MonsterTest: Monster_1, LogicCommand_1 (Targeted by), the ID
  button, the I/O tab; Brush 0's General tab, Trigger on (Trigger and I/O
  tabs appear), Ctrl+Z.
- **Not yet ported.**
  - Python's dedicated groups still to come: the monster's sight preview
    and Customise Sprites, the path node's radius toggle button and the
    Shake's Test.
  - Mover and Door preview buttons; the door's
    key link label and "Select Key Prop"; water High quality's reflection
    probe; colour buttons use egui's picker, not Qt's dialog.
  - Light-volume conversion, a group's second-mover refusal, the clip tool
    section, plugin tabs.
  - A list edited as text keeps its list shape; Python stores the string.

## Debug console (`fio-app/src/console*.rs`) — 2026-12-15

A port of Python's Debug Console (`editor/debug_console.py`) and its
commands (`editor/console_commands.py`), slice 1.

- **Where it is.** The Properties dock has Python's two tabs, "Properties" and
  "Console" (the chosen one the page tabs' green, the other dark
  grey: not orange, which pulled the eye from the page), standing vertically down the dock's
  left edge and reading bottom to top (`qt::vertical_tab_bar`; by decision,
  approved: Python's run across the top). Every tab is sized for its bold
  title, so none moves when another is chosen. The console has "Filter:" with
  "All" and the 14 categories, Clear (the message count in its tooltip), the
  log, and the command line ("Enter Command (or type help)").
  - The log uses Python's background (#1a1a1a) and the Fio Mono font, now
    egui's monospace.
  - Each message is in its category's colour. A typed command shows as
    orange `] cmd` with a blank line above it.
  - The log keeps the last 1,000 messages and is laid out once per change,
    not per frame.
  - Up/Down walk the command history.
- **The console key.** The key below Escape (Backquote; on a Mac's ISO
  keyboard, the Section key; any key that types `` ` ~ § ±``) is taken before
  egui, so it is never typed into a field.
  - Editing: it shows the console tab, or the properties again.
  - Play: it opens Python's overlay at the foot of the 3D view: one command
    line over `rgba(10,10,10,220)` with a 2 px orange line above it. Enter
    runs the line and closes it; Esc closes it.
  - The overlay frees the mouse and takes it back on close.
  - Play fills the window, so the latest 8 messages (at most 12 lines) show
    above the overlay while it is open. This is an addition; Python shows
    them in the dock.
  - Entering Play shows the console tab, and leaving Play restores the
    earlier tab (`_store_and_switch_to_debug_console`).
- **Commands** (Python's text throughout):
  - help, clear, condump [N] (to `logs/console.txt`, never overwritten);
  - play, stop, quit, map (inside `maps/` only);
  - list/ents/ls/entities, ent/info, connections;
  - get/getprop, set/setprop (true/false become a bool on a flag);
  - fire/ent_fire, send, toggle, trigger;
  - hide, show;
  - monster_kill (OnDeath fired in Play), monster_revive, monster_revive_all
    (AI state dropped);
  - god, buddha, notarget (Play only; god and buddha exclude each other);
  - setpos/teleport;
  - tint (set or clear); outputs, inputs; connect (the link carries its
    target's UUID), disconnect (case-insensitive filters); connections (every
    link, with a total);
  - spawn prop|light|levelchanger|playerstart; delete/kill, and delete all
    <type> after a "Delete all" Yes/No;
  - portal_list/create/link/color/enable/disable/delete (linked portals share
    one active state);
  - noclip, physics (Play); saves/listsaves; skycycle (Play);
  - r_renderer, r_list, r_info (full text); the view distance and far-plane
    fog: r_viewdistance and its aliases, r_distancefog, r_fogdistance,
    r_fogstart, r_fogend, r_fogdensity, r_fogcolor/r_clearcolor, ambient
    (`fio_app::view_distance`, after `engine/view_distance.py`: the 3D
    view's far plane, fog band and colour, which is also the clear colour,
    and ambient; copied to the renderer only when a command changes them).

  86 of Python's 141 command names (skycycle and r_skycycle from the sky cycle port). Tests: `console_tests.rs` (9, a
  window-less app checking the exact log lines), `view_distance` (2),
  fio-editor `operations` (2).

  A command Python has that is not ported yet says so ("'x' is not in this
  version of Fio yet"). Anything else is "Unknown command".
- **Edits are commands.** While editing, every change is one undoable
  editor command (`SetConnections`, `RemoveObjects`, `AddEntities` among
  them). In Play, property writes go through the session's write log, so
  Stop restores them. spawn, delete, connect/disconnect and
  portal_create/delete need the editor ("stop Play first"); Python also runs
  them in Play.
- **`ent_fire` delivers by UUID.** The name finds the object, then the input
  goes to that object's UUID (`target_id`), so two objects sharing a name
  are told apart. Test: `io_by_id::ent_fire_reaches_only_the_object_whose_uuid_it_carries`.
- **Map logic's commands.** A `logic_command`'s `RunCommand` is queued by the
  logic, and the app runs it at the next Play frame with the World home.
  - The user-only commands (bind, r_renderer, quit, condump, play, stop,
    pick, …) are refused: "'x' cannot be run by map logic."
  - The logic's `debug_log` lines (I/O, triggers, errors) go to the console
    too.
  - On MonsterTest, Play start logs "Notarget set to ON".
- **`notarget` is real.** `Combat::notarget` feeds the AI's `PlayerView`,
  which already honoured it. Tests in `console_cheats`: MonsterTest's map
  queues `notarget`; awake monsters beside the player hurt it without the
  cheat and never with it.
- **Verified** under Xvfb with xdotool:
  - typed help, list, get/set, notarget (Edit: refused), r_renderer (list,
    switch, unknown), an unknown command, a Python-only command, info,
    ent_fire in Edit, hide, monster_kill/revive, setpos in Edit, and condump
    (file read back);
  - in Play: the overlay, god, notarget, buddha, help, setpos (the player
    moved), monster_kill;
  - after the console port's second slice, on DevTest: r_fogcolor 200 40 40
    (the 3D view's background went red), r_viewdistance 600, connections,
    delete all light (the "Delete all" Yes/No, both lights gone, one Ctrl+Z
    brought both back).
- **Not yet:**
  - Python's toasts, entity links and the filter panel (Hide: …), font size
    buttons, "Filter Empty";
  - bind, pick, botdebug/monsterdebug, debugsounds, missing, pos, ss,
    showglasses, the HUD and message commands, cam, phys_* and phys_mode,
    vsync, fps, save/load/quicksave/quickload, r_wireframe,
    r_waterquality, reflections, decalfade, hitboxes, sg, showcollision,
    r_presentation, r_nativekiosk (each needs a subsystem the port lacks);
  - status-bar messages are not mirrored into the console.

## Collision view and editing (`fio-editor::collision_edit`, `fio-app/src/collision*.rs`) — 2026-12-16

A Prop's (and prop_physics') Collision rows: Show (`[Display] show_model_collision`,
saved, views redrawn), the status line, Edit / Select Pieces, Save, Discard with
Python's tips and enabled states. Edit turns the model's collision into
`collision_of` piece brushes (one undo step; the Prop gets an id, `simple`, and
collision on); they are ordinary brushes: move them, Size them in the panel,
Clone (Shift+Space) to add a piece, Delete to remove one; Save writes
`<model>.collision.json` beside the model and takes the pieces out (one step);
Discard takes them out. A selected piece's page has Python's clip section
(`_add_solid_tool_section`: the clip line, Blocks filter, and whose piece it
is with Save / Discard / Select Model). With Show on, the selected Props'
collision is drawn in 2D and 3D (green Simplified outlines, yellow AABB, cyan
Mesh; `passes/collision.rs`, 2 px instanced lines at the overlay stage);
`showcollision [on|off|mesh|aabb|all|toggle]` draws every Prop's. A Prop's
records and lines are built again only when its revision or position moved;
model meshes and simplified collision are cached by file stamp.
Evidence: `fio-editor/tests/collision_edit.rs` (7, incl. Python fixture
`tests/diff/fixtures/collision_edit`: piece brushes to 1e-9, saved file byte-exact on
`drum_turned`, equal up to signed zeros on `catwalk_tilted`; clone / delete /
resize of pieces then Save), unit tests in `collision.rs` and
`model_collision.rs`; checked in the app under Xvfb (conference_room's table:
Show in AABB and Simplified, 2D and 3D; Edit made 9 pieces; one nudged and
cloned; Save wrote 10 pieces, which Python's `collision_file.load_pieces` reads). Gaps: no 2D resize handles or vertex tools in the
port yet (reshape by Size / move); Play builds no static collision for plain
Props yet (`collision_edit::edited_props` is ready for it); a failed Edit
leaves the Prop untouched where Python keeps its new id/shape.

## The World's owner in Edit: the editor acts by commands — 2026-12-15

* `fio_editor::Command` is every edit the app makes: selection, 2D press /
  move / release (draw, drag, marquee), 3D click, nudge, delete, hide,
  unhide, clone, copy, paste, place entity, inspector writes, area select,
  property-panel defaults, grid, undo, redo, Save, Save As.
  `Editor::apply` is the only entry; each returns an `Outcome` (count,
  objects made, step label, placed handle, saved path, or the error) that
  the app turns into its status line. The app no longer calls an editor
  operation itself.
* `fio_sim::runner::Owner<S, W, R>`: the thread that owns the World, the
  simulation thread generalised (panics caught; `SimThread` is Play's use
  of it, its API unchanged). `fio-app/src/owner.rs` gives it the editor and
  Play's session: in Edit, the frame's commands go there after the UI and
  are applied while the UI thread tessellates and waits for the renderer;
  the editor is home again before the scene sync, so an edit is drawn in
  the frame that made it. In Play, the same thread runs the ticks. Anything
  outside the hand-off (menus, Save, Open, F5, quit) takes the state home
  first and applies the queue there, in order; Save and the property
  panel's defaults apply at once (`edit_now`) because what follows reads
  them. A panicking edit is caught and reported; the map is not lost.
* Tests (`fio-diff/tests/editor_commands.rs`): a 31-command session on
  Simple_Map_Test applied as commands leaves the same saved text,
  selection, history and grid as the same operations called; the same
  commands in uneven frame-sized batches through the owner thread equal
  applying them all here (map, selection, history, every outcome).
* Checked under Xvfb: outliner select, Delete ("Deleted 1"), Ctrl+Z
  ("Undo Delete"), a drag in the Top view ("Move"; the brush moves in the
  3D view that frame), F5 Play and walk, the pause menu.
  `--play --walk --frames 90` ends where `--ticks 90 --walk` does, 89 ticks
  on the owner thread.
* Still direct, by design: Play's start and stop (the session's own
  lifecycle), opening a map (replaces the editor), the benchmark harness,
  and the view settings the app pushes into the editor (filters, locked
  objects). Journal draining for the scene and the outliner is publishing,
  done while the World is home.

## Simulation thread (`fio-sim/src/runner.rs`) — 2026-12-15

* Play's ticks run on their own thread (`fio-sim`). Ownership moves, nothing
  is shared: each frame takes the World and the PlaySession back
  (`SimThread::collect`, normally already finished), publishes from them
  (journals, entity table, sprites; HUD values and the camera), then hands
  them over with this frame's time and input (`send`) and builds its UI and
  GPU frame while the ticks run. No locks; two channel hand-offs a frame.
* Only while the mouse is captured and the pause menu is closed: then no UI
  input can reach the World. With the mouse free, menus and dialogs may act,
  so the ticks run in the frame as before. Every path that reads or edits
  the World outside the hand-off (menu actions, Save, Open, F5, quit) calls
  `sim_home` first.
* The frame shows the World as of the last hand-off (one frame behind, as
  Python's `ThreadedGameState` readers); the look is never behind: the
  camera includes all mouse motion so far.
* A panicking tick is caught on the thread; the World and session come back
  and Play ends, restoring the authored world, instead of the app aborting.
* Test `fio-diff/tests/sim_thread.rs`: 240 uneven frames (catch-up ticks,
  frames with no tick, changing keys and mouse) on MonsterTest, inline and
  through the thread, give the same ticks, eye, health and every thing's
  record. `--play --walk --frames 90` ends where `--ticks 90 --walk` does,
  with 89 of the 90 ticks on the thread (the first frame precedes the
  mouse capture). Checked interactively under Xvfb: look, walk, pause,
  resume, F5 restores the authored world.
* `IoManager` custom handlers are `Arc<dyn Fn + Send + Sync>` (were `Rc`),
  so a session can move between threads.

## Sprite pass (`fio-app/src/sprites.rs`, `gfx.rs` `sprite_*`) — 2026-12-15

* The Scene keeps an `EntityTable` and refreshes it from the things
  journal: `begin_frame_changes` reads only the slots the journal named
  (test `a_journalled_change_reads_only_its_rows`: 0 rows read on a quiet
  frame, 1 for one changed thing). A structural change (thing added,
  removed, slot reused) or a journal overflow reads the whole table once.
  Play adds no per-frame read: a moving monster writes the World and is
  journalled; only state outside the World (a Rotate animation turning, a
  Prop fading or being carried) re-runs the runtime rows, and only while
  it lasts (`runtime_pending`).
* `Sprites::update` re-splits rows (`render_kind`, a port of
  `_render_kind_words`; fixture `tests/diff/fixtures/entities/render_kind.json`
  over all 65536 cases) that the table wrote, and takes each out of the
  sorted instance list and puts it back; the whole list is made again when
  the eye moves or Play changes.
  Recipes are resolved once per recipe id (Python's candidate order;
  `assets/<subfolder>/<name>`), monsters pick one of 8 rotations by view.
* Only the instances that changed are written to the GPU buffer; the
  pass draws one instanced strip after the opaque world (Classic: `fog_col`;
  HD_High: `display_to_scene` and `hd_fog`).
* Checked under Xvfb on MonsterTest: editor shows Light, LogicCommand and
  Monster sprites upright and unmirrored; Play hides the editor-only ones
  and shows the monster and weapon pickup; HD_High draws them too.
* Things drawn as sprites lose their marker box (Effects too, drawn by
  the Effects pass); models, path nodes and portals keep boxes until
  their passes are ported.

## Sky, glass and water passes (`fio-app/src/{sky,see_through}.rs`, `passes/{sky,glass,water}.rs`) — 2026-12-16

* Sky (`Stage::Sky`): the PlayerStart panorama, or in Play the sky
  cycle's, faded as `sky_fade.py` fades it (1.5 s, at most 1/30 s a
  call); decoded in the background, drawn into a 6-face cube
  (`[Renderer] sky_cubemap_size`, 384) once per panorama and blended by
  the cycle's opacity. Classic and Advanced (`display_to_scene`).
  Panorama irradiance as Python measures it (Pillow bicubic to 64x32,
  NumPy pairwise sums; fixture `tests/diff/fixtures/sky/panoramas.json`).
  Scripted runs (`--frames`, `--bench`) show the sky at once (see
  owner list).
* The frame copy (`_capture_glass_scene`, `_capture_scene_depth`): a pass
  that reads the frame names the stage (`ScenePass::reads_scene`); gfx
  ends the view's pass there, copies colour (and depth) into the target's
  copy, and goes on with `LoadOp::Load`. No copy, and depth not stored,
  when nothing reads it. Passes bind the copy in their own group 3.
* Glass (`Stage::Translucent`, after sprites): `glass.frag` ported
  (refraction offset, blur by roughness, tint, Fresnel, glint, fog),
  sorted back to front; the Glass tab's opacity, distortion, refraction,
  roughness, fresnel and colour. Box glass shows its far faces as
  Python's clockwise unit cube does with back-face culling (deliberate).
* Water (`Stage::Blended`, before sprites, Python's order):
  `water.vert/.frag` ported -- Gerstner waves, ripples from
  `water_normal.png` (each renderer's anisotropy), refraction, depth
  absorption, caustics, shore foam, SSR, the sun,
  the panorama or procedural sky reflection, underwater backside look,
  emissive water, fog. No lamp light: Python's water program never gets
  its lights (`light_ubo_source` misses `lights[MAX_LIGHTS]`; checked on
  the running editor), so none is drawn. Walls plus a 64x64 surface grid per brush
  (`water_plane`: grid only), back to front by XZ distance.
* `SeeThrough` keeps the glass and water panes from the brush journal
  (only named slots re-derived); passes rebuild their buffers only when
  its version, the view filters or the panorama change. Water writes its
  16-byte clock each frame while there is water.
* Underwater: Play's `_draw_underwater_overlay` gradient over the view.
* Checked against Python captures (960x540, start camera):
  conference_room Classic sky through glass identical at sampled points
  (Advanced within 3/255); Glass_Test Classic identical; DevTest Classic
  water within 2/255. Advanced's blended glass and water come out
  brighter over dark backgrounds (Glass_Test 78 vs 57, DevTest water
  ~115 vs ~101 blue): Rust's HD frame holds linear light and blends
  there, Python's holds gamma-encoded values and blends those.
* Not ported: lens water drops (`lens_water*.py`), water joins, convex
  water, effect reflections, reflection probes, caustic lights, the
  Advanced sky's lighting (panorama ambient, skylight, env reflections),
  translucent trigger and clip brushes.

## Volumetric fog (`fio-app/src/fog_field.rs`, `passes/volumetric_fog.rs`) — 2026-12-16

**Superseded 2026-12-22** (last section): removed; Volumetric is now a fog
volume's look.

* Rust Fio's own (Python has fog brushes only): `r_fogvolumetric [on|off]`
  and the bottom bar's Fog box (Distance / Volumetric checks), off by
  default and for the session, like the distance fog. Off, the scene holds
  no field and the pass no texture; the 3D view is pixel-identical to the
  previous build (Fog_Test editor Classic, _SHOWCASE Play Classic and
  Advanced: only the bottom bar's new box differs).
* The field: 64x32x64 bytes over the map's bounds (a 4096x2048x4096 window
  following the eye on larger maps, snapped to cells, faded at inner
  faces), height falloff x two octaves of seeded value noise drifting on
  the wind, made on the worker pool at 20 Hz (`STEP_HZ`); `version` moves
  per step and the pass re-uploads the `R8Unorm` 3D texture only then; the
  pass's `key()` is that version, so the view redraws at 20 Hz, not per
  display frame.
* The pass: `ScenePass::reads_depth` splits the view's render pass after
  the decals (depth stored and sampleable only while a pass asks), a
  half-resolution march (48 steps from an interleaved-gradient jitter,
  `alpha = 1 - exp(-sigma_t rho ds)`, front to back, early out at T < 0.01,
  stopped at the depth buffer's world distance), then a depth-aware 2x
  upsample blending `colour * T + light` into the scene target (Classic) or
  the HDR target before tone mapping (Advanced). Light: fog colour +
  ambient, plus each point light of the sample's light-grid cell with the
  surfaces' fall-off and a Henyey-Greenstein phase (g 0.55). Classic,
  having no tone curve, rolls the in-scattered light off above 0.6
  (smoothly to 1) so a lamp in thick fog never clips to a flat disc.
* The field's step is separable: per axis, each octave's lattice index and
  smoothed weight are made once per column/row/slice and the lattice
  values once per corner, so a cell is two trilinear blends of table
  values; bit-identical to `density()` at every cell centre (test
  `the_fast_field_is_density_at_every_cell_centre`), 2.2x faster than
  evaluating `density()` per cell.
* Cost, measured on a 4-core container at load average ~50 (other lanes'
  builds), so absolute numbers are inflated: field step 13 ms on one
  thread (was 29 ms); GPU via llvmpipe (a CPU rasteriser), 1280x720,
  _SHOWCASE, median frame: Classic 302 -> 2092 ms, Advanced 516 -> 2614 ms.
* Lamps baked into the field (owner's choice, 2026-12-16: faster, a little
  less forward glow). A bake pass draws two `Rgba16Float` 3D textures the
  field's size, slice by slice: each cell's lamps (light-grid cell, the
  surfaces' fall-off, the lamp gains) summed, and their luminance-weighted
  mean direction. It runs again only when the scene's or the Effects' light
  versions, the field's box or the renderer change. The march reads the two
  textures a step instead of walking the lamps, with one Henyey-Greenstein
  lobe about the mean direction, `g` scaled by its length
  (`fog_field::{bake_lamps, baked_scatter}`; tests: one lamp glows exactly as
  before, opposite lamps give an even glow, the light over all view
  directions is kept, a shared cell's peak glow is lower). Fog_Test renders
  as before in both renderers. Measured on llvmpipe, _SHOWCASE (16 lights),
  default view, median frame with fog on (off: Classic 63 ms, Advanced
  101 ms): Classic 209 -> 147 ms (the fog's own cost 146 -> 84 ms, 1.7x),
  Advanced 242 -> 235 ms (little change: its fog cost is elsewhere than the
  lamps); Fog_Test (2 lamps): no gain. A real GPU is unmeasured.

## Brush render table (`fio-sim/src/brush_table.rs`)

* Since 2026-12-24 a typed `Row` a brush; `fio_diff::numpy` makes Python's byte columns of it for the oracle (DATA_LAYOUT.md).
* Publishes `Frame::brush_count` and `brush_bounds` / `brush_rot` / `brush_hidden` (`RenderTable.bounds/rot/hidden[:count]`) from the live `World` plus a `fio_physics::MoverRuntime`; incremental (per-row `(handle, revision)` keys + the runtime generation; unchanged frames write and allocate nothing). `cargo run -p fio-diff --example brush_rows -- MAP [TICKS]` prints the rows.
* `fio-geometry/src/kernel.rs` now reproduces NumPy's BLAS dot products in `compute_windings` (`dot_ddot`, `dot_gemv_row`: fused multiply-adds, as OpenBLAS computes `a @ b` and `verts @ n` on an FMA x86-64). **The oracle itself is machine-dependent here**: the forms are checked by `diff/python/blas_dot_model.py` and hold for the NumPy/OpenBLAS build the fixtures were generated with; other `@` sites in the port still use the plain sequential `dot`.
* Done since: `PlaySession::publish` passes the session's `MoverTable` (below) as the runtime source. Was open: `PlaySession::publish` passed `&Still` as the runtime source until the mover/door table implemented `MoverRuntime` (maps with an auto-started mover diverge in `brush_bounds` from tick 1-2; Office_Floor from the first door at tick 123). BigWorld: Python's editor holds only the records resident around the PlayerStart (`plugins/bigworld/editor_streaming.py::EditorCellStream.local_data`, 276 of 3604 brushes, file order) before Play, and in Play parks the rest through `hidden`; neither is ported, so that map differs from frame 0 (bounds/rot of all 3604 rows do match at tick 1).

## Entity-table publication (`fio-sim::entity_table`)

* Since 2026-12-24 the table is Rust's own: typed columns and one 32-byte row
  a sprite. The columns named below are Python's, made of it by
  `fio_diff::numpy` where the oracle's digests need them (DATA_LAYOUT.md).
* `fio-sim/src/entity_table.rs` + `entity_rows.rs`: the `EntityTable` columns
  `tools/trace_play.py` digests (`pos`, `hidden`, `class_bits`,
  `sprite_key_id`, `sprite_size`, `monster_angle`, `model_base_matrix`,
  `render_alpha`, `sprite_fixed_yaw`, `model_recipe_id`), the visible slots
  and `Frame::entity_count`, published from `PlaySession::publish` in Edit
  and in Play. The table lives in the `Frame` (Python: the `RenderState`'s
  persistent table). `model_rotate.rs` ports the Rotate animation
  (`engine/model_rotate.py::RotateMotion`, `PropSession.update_rotations`),
  stepped in the tick; `model_bounds.rs` reads a `.glb`'s vertex bounds (loose
  or from `assets/*.fiopak`) for its `auto` axis.
* Trace parity (600 ticks): every entity column and `visible` are `same` on
  Key_Test, Office_Floor, Portal_Test, Simple_Map_Test_Extended and
  Spawner_Test. MonsterTest: `pos`/`monster_angle` from tick 2,
  `sprite_key_id` from tick 234 (monster AI not ported). _SHOWCASE: `pos`,
  `hidden`, `model_base_matrix` from tick 1 (rigid bodies, I/O). BigWorld:
  `sprite_key_id` from tick 372 and `visible` from tick 1 (combat, pickups);
  the Edit-mode frame is the resident-cell view (`streaming::edit_view`).
* Incremental: a row is re-resolved only when its thing's
  `ThingStore::revision` moves (so every in-place property write must be
  followed by `World::commit_thing`), `pos` alone on a bare move; a column
  is handed to the `Frame` only when a byte of it changed.
* Interning: sprite and model recipe ids are per table, assigned in resolve
  order. Python has two tables (double buffering) per editor window; both
  hold identical intern tables on all eight trace maps and nothing is carried
  between maps, so one table is modelled.
* **Order the harness must keep when the monster AI lands:** Python projects
  the frame inside `_step_frame`, *before* `FioTestSession.step` runs the
  every-other-tick `monster_ai.update`, and `_publish_frame` only swaps
  buffers. The table of tick *t* therefore shows monsters as the AI left
  them at tick *t - 1* (the oracle's `thing_pos` moves at tick 1, its `pos`
  column at tick 2): `PlaySession::publish` must run after the tick and
  before the AI step.
* Not ported (runtime state of other systems; the columns hold their at-rest
  values): `Prop._respawn_fade_alpha` (`render_alpha`), `_carry_sprite_yaw`
  and a monster's `_sprite_up` (`sprite_fixed_yaw`), Soma's blended body
  poses over `pos`/`model_base_matrix` (`overlay_body_positions`), the Rotate
  I/O inputs and `OnRotateStopped`, `.obj` bounds for the `auto` rotate axis
  (falls back to Z), `Prop.reset_collection` at Play start (a
  `collect_collected` authored into the map is treated as un-collected).
## Start cutscene and Soma (rigid props) — `_SHOWCASE`

**Ported, verified.** `fio-sim/src/cutscene.rs` (`engine/cutscene_runtime.py`: JSON
and PathNode camera cutscenes, the tick's early return while one runs),
`fio-physics/src/soma.rs` + `rigid/` (`engine/physics/soma.py`, `rigid.py`: body
rows, shapes, registration, the settle onto floors at Play start, `_sync`,
`prepare`'s floating-body wake, `_points`, `world_contacts`), `fio-sim/src/props.rs`,
`model_bounds.rs`, `assets.rs`. `_SHOWCASE` `player_pos` / `player_angle` /
`thing_pos` are `same` over the committed 600 ticks and over a private 2400-tick
trace up to the first monster divergence (tick 1891, not this area).
`tests/fio-diff/tests/soma_start.rs` compares the bodies after Play start and
`world_contacts` at 2646 lattice points (686 touching) with Python, bit for bit
(`diff/python/emit_soma_fixtures.py` -> `tests/diff/fixtures/soma/`). Only the box path
of `world_contacts` is covered by that fixture; `tests/fio-diff/tests/rigid_world.rs`
(`diff/python/emit_rigid_world_fixtures.py`) covers the rest bit for bit on six maps,
on the Play session's own grid: shaped columns, solid angled brushes baked to Mesh
collision at Play start (`SpatialGrid::bake_angled`, `mesh_columns`), curves
(`PlaySession` sets the grid's curve rows) and the terrain (shared with the grid as
Python's `set_terrain`, asked through the batch query: NumPy `float32` arithmetic,
SVML's `powf` emulated in `fio-sim::terrain::svml`), plus Mesh bodies meeting others
(`rigid::pairs::pair_contacts_meshed`, `mesh_meet`, `MeshBodies::stand`). Soma does
not yet fill `Bodies::meshes` (models' triangles at `register_body`).

**Not ported.** `rigid.step` and all under it (body contacts, solver, separation,
rest, substeps), so `Soma::step` keeps the 30 Hz clock and moves nothing: a body
that wakes diverges from its first fixed step. No committed trace steps physics
(the showcase cutscene holds the tick for 1200 ticks; the other seven maps have no
bodies). Also: `_recover`, the player's push/clearance/crush, holding and throwing
and the rest of `engine/prop_runtime.py`, gravity volumes and own-gravity bodies,
tiers' stowing, brushes made `prop_physics`, Mesh bodies' model triangles (their
contacts are ported), scenery-model collision boxes in the grid, `.glb`
bounds. Cutscene: spawned actors, `fight` and `image` events, packaged cutscenes.

**Stand-ins replaced.** The session owns an `fio_logic::IoManager` (`gameplay.rs`): PlayerStart's
`OnPlayerSpawn` outputs go through it, LogicCamera inputs reach `CutsceneRuntime::handle_input`
via `io_host::Host`, the cinematic's own outputs and `io` events go back through
`io_host::CutsceneBridge`, and `PropPhysics::refresh_flags` runs after an input wrote a thing
(`Ball.Hide` at spawn). `PlaySession::tick` / `advance` (`&World`, the fio-app path) run neither
the gameplay schedule, the cutscene nor physics; only `step(&mut World)` does.

**Reproducibility of the reference itself.** On the reference machine (AVX-512,
NumPy 2.5) NumPy's array `exp`, `arcsin`, `arccos`, `arctan2` differ in the last
bit from libm for 2-9 % of arguments (`sin`/`cos` agree). `rigid.step` damps with
`np.exp` and a tilted cylinder's rim phase uses `np.arctan2`, so Python's own
stepped physics depends on the CPU's SIMD level; a bit-exact `step` must pick one
(emulate NumPy's AVX-512 kernels) and say so. `np.linalg.norm` of one 3-vector
equals `sqrt(fma(z,z,fma(y,y,x*x)))` there (BLAS `dnrm2`-dependent); the cutscene's
`norm3` uses that order.

## Movers, doors, interaction and I/O (`fio-sim/src/{movers,io_host,interact,gameplay}.rs`)

* `movers.rs` ports `engine/mover_table.py` + `engine/logic_movers.py` as the per-row walk the vectorised plan is documented to equal (`_one`, list order, synchronous I/O): linear movers (bounce, move-once, spin), path followers (PathNodes, waits, `MoveToPathNode` stops), sliding and swinging doors, `give_way` (a door never moves into the player; linked leaves turn back together), monster door requests, riding (the player is carried by what they stand on). `MoverTable` implements `fio_physics::MoverRuntime`: a moving brush's current centre / spin live in its row (`movers[r].pos`, `rot_axis`, `rot_angle`; `doors[r].pos`, `swing_now`) and are handed out by `runtime(handle)`; the brush record is never written, so Stop has nothing to restore. `generation()` moves only when a transform really changed.
* `io_host.rs` is the session's `IoHost` / `TriggerHost` for `fio-logic`'s `IoManager` (door, mover, trigger-teleport and levelchanger inputs; record writes go through `WriteLog` and `World`'s commit path). `interact.rs` ports `engine/logic_interaction.py` (door reach test, locked / needs-key prompts, one-showing hints, LevelChanger facing + level-complete freeze). `gameplay.rs` runs them at `_tick_play_mode`'s positions: movers, doors, `io.update`, logic timers, light fades **before** the player; interaction and triggers **after**.
* Parity: `maps/Office_Floor.json` `player_pos` is `same` for 600 ticks (was tick 123), and `brush_bounds` / `brush_rot` are `same` on every non-BigWorld trace map. `tests/fio-diff/tests/movers.rs` compares every mover / door row (position, progress, state code, timers, swing), the HUD prompt, keys and ground brush per tick, bit for bit, with `tests/diff/fixtures/movers/*.json` (`diff/python/emit_mover_fixtures.py`): all rows `same` on all eight maps.
* Numerics found on the way: `np.linalg.norm` of a 3-vector is the fused dot (`sqrt(fma(z,z,fma(y,y,x*x)))`), the ease uses libm `pow(x, 3)` (not `x*x*x`), and a swing door that shut from its negative side publishes angle `-0.0` in `brush_rot`. `fio-physics/src/travel.rs` still has the plain-sum norm and `SWING_ANGLE_RANGE` 179 where Python has 180 (not on any traced path).
* Performance: only started movers and non-closed doors are walked (sorted live lists); the walk allocates nothing; an unchanged transform is not republished; brush parameter edits reach the rows through the world's brush journal; door reach boxes and the LevelChanger table are cached at Play start; the I/O debug log (a `format!` per output) is off.
* Not ported / deviations: BigWorld parked rows (streaming); door and mover sounds; brush-group and `parent_mover` followers (`engine/logic_groups.py`, `logic_parenting.py`); GUI screens (the level-complete screen only freezes the player; `ChangeLevel` is recorded in `GameState::level_change`, not performed); trigger damage is queued in `GameState::pending_player_damage` and applied to `Monsters::combat` after the trigger pass (Python applies it inside the pass; the player-dead freeze is not in `step` yet); key pickup is the props lane's (`GameState::collected_keys` is the set doors read); host inputs outside the lane (portal, gravity and spawner inputs now run: `io_world_inputs.rs`) are counted in `GameState::unported_inputs`; pickup HUD messages ("Collected Pistol") are not written. `PlaySession::tick` / `advance` (`&World`, used by `fio-app`) still run the player only: the gameplay schedule runs through `PlaySession::step(&mut World)`. Trigger polls rebuild their actor lists (`Host::actors`) per poll.

## Monsters and combat (fio-ai + fio-sim/monsters.rs)

* `PlaySession::step_monster_ai` runs `MonsterAi::update(2/60)` every other
  tick, after the frame is published (as `tests/helpers/session.py::step`).
  Play start does `reset_all_monsters`; `player_health()` is the real value
  (`_apply_player_damage`: armour, buddha, one `random.choice` per pain cry).
* Observed parity on MonsterTest: `player_health` same for 600 ticks;
  `thing_pos` / entity `pos` exact to tick 240, `monsters` / `monster_angle`
  to tick 270, `sprite_key_id` same. **The divergence at tick 241 is the
  mover**: the monster walks onto `Mover01`, which in Python has risen (its
  box is live in the grid, `raycast_down` returns its top) and in Rust still
  sits at its authored place because movers do not move yet. Nothing in the
  monster code is known to differ there; it cannot be confirmed past that
  tick until movers land.
* BigWorld's monster columns depend on the BigWorld plugin (parking, tiers)
  and are unchanged by this work.
* Not ported / stubbed (a session without them takes exactly the ported
  paths): portal sight and transit for monsters, monster gravity, BigWorld
  tiers and overhead rectangle, `monster_physics` (rigid bodies meeting
  monsters), the F7 debug view and `debug_log` lines. In `fio-sim` the host
  drops monster/PathNode I/O outputs and sounds, answers no door table
  (`MonsterHost::door` -> `None`: a door is a wall), never lets a barrel
  take a shot, and stores but does not fly a flyer's projectile
  (`_update_monster_projectiles`, player shooting, noise events are not
  ported). `PathNode` lookups use the session name index.
* Only the paths MonsterTest exercises are verified against the oracle
  (patrol, sight gain, dense chase with stuck/sidestep, LOS, hitscan
  damage). Investigations, infighting/crossfire, flyers, knockback, dead
  fall and the `notarget` per-monster path are ported from the source but
  have no oracle trace yet.
* Python bug kept visible: a patrol whose detour node vanished reads an
  unbound `speed_mult` (raises); Rust uses the patrol node's speed.
* `random` is seeded with the trace harness's 1234 in
  `fio_sim::monsters::Combat::rng`; other consumers of Python's `random`
  must share that generator to keep draw order.
* Performance: per-monster work is allocation-free for idle monsters
  (shadow-compare write logging, scratch columns for batch queries, handles
  instead of names); still allocating per AI tick: about 25 small column
  `Vec`s in `update_dense`/`chase`, the grid batch queries' result `Vec`s,
  and one `Vec` inside `WriteLog::record_change` per changed monster.
  Nearest-enemy search is O(n^2) over living team monsters, as in Python.
* After the monsters merge: the AI's host reads doors from `MoverTable` (`MonsterHost::door`, `request_monster_open`) and fires monster / PathNode outputs synchronously through the session's `IoManager` (`Gameplay::fire_thing_output`). All seven non-BigWorld trace maps are `same` in every component, digest included.

## Pickups and the player's combat (`fio-sim/src/{items,pickups,combat}.rs`)

* `items.rs` is `engine/items.py` (the five slots, shipped definitions, the
  map's `items` redefining the custom slots, `compile_definition`'s checks).
  `pickups.rs` is `PropSession.tick` and what it calls: walk-over and
  use-activated collection (health, ammo, keys, items: weapons and custom
  pickups incl. armour), "Collected <name>" on the HUD, `OnCollected`,
  `reset_collection` at Play start, respawn timers and the two-second fade
  (`render_alpha`), carrying a non-physics Prop (follow, turn with the
  player, drop hint, drop, fall to the floor, `OnRest`/`OnCarried`/
  `OnDropped`) and the locked sprite yaw (`sprite_fixed_yaw`). `combat.rs`
  is `LogicCombat`: weapon state and the lower/raise switch, slot keys,
  `starting_weapon`, `shot_ready`, hitscan and melee (`_fire_rays`: brushes
  and curve meshes, then one snapshot of the monsters' hit spheres),
  wounds, damage / death with `alerts.hurt` / `died` / `shot_landed`,
  bullet marks and their 20 s fade, the gunfire noise monsters hear and its
  3 s pruning, projectile launch and flight (`_update_monster_projectiles`
  scalar path with the sweep; flyers' shots now fly and hit).
* Tick order is `_tick_play_mode`'s: `prop_runtime.tick` right after
  `interaction_runtime.handle`; after the portals `advance_switch`,
  `advance_gui_lower`, slot keys, the shot, marks, noise pruning,
  projectiles. A dead player freezes the tick as the cinematic does.
* Parity: `BigWorld_streaming_test` is fully `same` (it was `visible` /
  `digest` from tick 1 and `monsters` from 521). The other seven stay
  `same`; the oracle collects nothing and fires nothing on them, so none of
  that was a coincidence. `fio-diff/tests/combat.rs` replays
  `tests/diff/fixtures/combat/MonsterTest_armed.json`
  (`diff/python/emit_combat_fixtures.py`: MonsterTest with a starting
  pistol, a shotgun pickup, a respawning custom armour pickup and a
  200-health monster; the script aims at the monster, fires every 14 ticks
  and presses slot keys): every trace component and the digest are `same`
  for 600 ticks, and so is the per-tick combat state the fixture carries
  (weapon, switch phase and offset, ammo, armour, marks, noises,
  collected Props, HUD line, the monster's health / wounds / death -- two
  shotgun hits, then the kill at tick 322).
* The tick-521 monster difference on BigWorld was in `fio-ai`
  (`alert.rs::walk`): a blocked step returned `None` ("waiting at a door")
  where Python returns `False`, so a blocked investigation never counted as
  stuck and never looked around. One-line fix there.
* **The session clock** (`session::CLOCK_START`). Python's pinned clock is
  `perf_counter() + 1000` plus 1/60 per tick, summed in floating point. An
  age of exactly N ticks against a threshold of N/60 s (shotgun cooldown at
  +60, noise heard at +120, noise pruned at +180) compares either way
  depending on the binade of that base: 1/60 rounds down on the grid of
  [1024, 2048), [4096, 32768), ... and up on [2048, 4096), [32768, 65536),
  ... -- observed in this work as the same script pruning a noise at 180
  ticks in one oracle run and 181 in a later one, and the shotgun firing 60
  or 72 ticks after its last shot. The Rust clock is now that same sum from
  base 1024 (it was `ticks * TICK_DT`, which matches no Python run), so it
  is bit-identical to any oracle run in a round-down binade and differs
  from a round-up run only at such exact boundaries. Verified both ways: a
  12-tick fire cadence (boundary hit at +60) emitted at base ~4389 replays
  fully `same`. The committed combat fixture uses a 14-tick cadence, which
  never lands on a boundary, so it re-emits identically on any machine. The
  eight committed traces are `same` under both clocks.
* **Physics Props held as bodies** (`prop_physics`, Soma simulated):
  `PropSession._carry_in_view` / `_carry` / `_hold` / `throw` / `_let_go` /
  `drop_held` / `_put_down`'s body path and `sync_physics_positions`
  (`PropPhysics::changed_cell` = `entities_that_changed_cell`), over
  `fio_physics::soma::control` (`Soma.hold`, `let_go`, `hold_gap`,
  `_steer_held`, `set_kinematic`, `impulse`, `wake`, `_wake_dependents`,
  `_tipped`, `_upright`; Doom 3's `idPhysics_RigidBody::ApplyImpulse` /
  `SetMaster` are the counterparts). Session test
  `a_physics_body_is_held_thrown_and_put_down`; the scripted Soma fixture
  `soma_hold` (held into a wall, shoving a light drum, thrown, taken again,
  put down; an impulse topples a third) waits on the stepped Soma, as the
  other `soma_step` fixtures do. Own gravity in the hands (`_hold_up`) asks
  `Soma::own_up`, which says the world's until bodies' gravity is wired.
* Not ported (each a named gap, none reached by a committed trace):
  carrying through a
  portal (`_hands_through_portal`); a dropped Prop inside a gravity volume
  (`_fall_along`); a rocket's light (`projectile_light_*`; its blast is
  ported, see Explosions below); projectiles through portals; blood
  decals and sounds (render / audio only); model collision proxies in the
  hitscan world (`build_model_collision_brushes`: a shot passes through a
  solid model Prop); the `sprite_wound` column (it folds `id(thing)`, not
  in the traced columns); a GUI screen taking the click or the use key.
  A projectile's damage reaches `apply_monster_damage` as an integer
  (Python keeps the float). `Prop._carry_before_collect` cannot be restored
  (the loader drops it).
* Performance: Props are filed in 512-unit cells (CPython's set iteration
  order reproduced so the same Prop wins a tie); a tick with nothing in
  reach reads one bucket and allocates nothing. Weapon state is plain
  fields; a shot allocates one small ray list; the monster snapshot,
  hits and landed points reuse scratch columns. Projectile flight is
  O(projectiles x brushes) as Python's scalar path is.


## Explosions (`fio-sim/src/explosions/`) — 2026-12-15

A port of `engine/explosions.py` with `effect_table.py`'s `EffectStore`
(`effects.rs`) and `shake.py` (`feedback.rs`), wired into `PlaySession`
and `combat.rs` / `monsters.rs` where Python calls it.

* Done: explosive Props (barrels) take damage from the player's hitscan
  (traced against the barrels' boxes, turned as they lie), a monster's
  hitscan (`_shot_hits_barrel`), a projectile's hit and the Prop `Damage`
  input; the damage fuse and the fixed fuse (`burn_time`, hurried by more
  damage), the fire Effect on top, its loop sound, `OnBurn`, scalding;
  `explode_prop` (blast, chain with `CHAIN_DELAY` and the near-side sight
  test, hide, wreck -- husk tint and debris pieces as session things --
  scorch decal, fireball Effect, sound, shake, noise, `OnExplode`); the
  blast on the player (damage, f32 velocity push and lift) and monsters
  (hit spheres, `int(round())` damage with falloff, knock-back, blame and
  anger); Effect explosions (`explode_effect`, `finish_explosions` with
  `OnExplodeFinished`, `preview_explosion`, returning Effects);
  `explode_at` for rockets (`_spend_armed`, `_set_off_blasts`); the saved
  game's `explosions` record (`capture` / `restore`, by id); Stop restores
  every authored write and removes the session things.
* Bit-exact: `fio-diff/tests/explosions.rs` replays five scenarios from
  `diff/python/emit_explosion_fixtures.py` (`tests/diff/fixtures/explosions/`:
  barrel_shot, barrel_chain, effect_explode, rocket, barrel_fuse) and
  compares every tick exactly: the shared generator's next draw, the
  player's health / armour / position / velocity, each monster's health
  and position, each barrel's damage / fuse / fire / exploded / hidden, the
  pending explosions, every Effect row (family, spawn time, phase,
  lifetime, position, return), the shakes, the session things, the
  noises, the sounds, outputs and scorch marks, and the saved record. Unit
  tests in `explosions/tests.rs` (8).
* Physics: every push of a body (the blast's on `prop_physics`, a shot's
  `_jolt`, a husk's throw, debris) goes through one seam,
  `explosions/seam.rs` (`trait BlastPush`, `impl BlastPush for
  PropPhysics`): it reads bodies, and its `impulse` / `wake` /
  `blame_player` / `sync_bodies` are stubs marked `SEAM` until Soma steps
  (`Soma::impulse`, `impulse_radial`). The fixtures are emitted with
  Python's `Soma.step` a no-op to match (the impulses are given; no body
  moves), so the body push itself is not held to Python yet.
* Not ported: impact damage (Soma reports no impacts; `Explosions::impact`
  is ready for the caller), brushes made `prop_physics`, a `.glb` model's
  bounds (the 64-unit fallback box), `runtime.damage_source` (the HUD's hurt
  direction), the rocket's light. Two orderings differ from Python's with
  the same numbers: a barrel a monster's shot sets burning catches fire
  after the AI step, and one the player's shot sets burning after the
  shot's rays.
* For the renderer: the fireball and fire are `EffectStore` rows
  (`Explosions::effects`: family, spawn time, lifetime, phase, the
  Effect's `explosion_skip` / `heat_haze` / `light_radius` /
  `light_intensity` for the flash); scorch decals in
  `Explosions::scorches`; `shake.wobble(now)` each frame (it also prunes
  spent shakes); `Explosions::sounds` is a queue of plays and stops to
  drain.

## Cardboard boxes are brushes (owner request, 2026-12-16)

"Cardboard boxes should be a Fio staple": they are brushes, not models (owner
decision), textured from four original textures in `assets/textures/`,
`Cardboard` (plain board, a box's bottom), `Cardboard_Side` (the "this way
up" arrows and a barcode), `Cardboard_End` (packing tape down the middle) and
`Cardboard_Top` (two flaps at a seam, taped along it), each with its normal
map (height in alpha), material map and a hand-made `.mat.json` (no
`generated` block, so `tools/make_material_maps.py` leaves them alone;
`parallax` 0.6 for the Advanced renderer's relief). Made procedurally from
fixed seeds by `fio-rs/tools/make_cardboard_textures.py`; each is fitted to its
face (the default UV mode), so any box size works, arrows up. No lettering:
two of a box's walls show the texture mirrored. Demo:
`tests/diff/demo/cardboard_demo.json` (`make_cardboard_demo.py`), nine
box brushes, `is_physics` with `physics_collision: aabb`. Note: a
PlayerStart's `angle` 90 faces -z.

## Work in flight (handoff, 2026-12-16 ~04:00 UTC)

**All lanes merged into branch `RUST` (owner's request, 2026-12-16).** Order: A, B, C,
D, R1, H, R3, F, R2, R4, volumetric fog (approved by the owner), G, on top of the
main branch's 5694b72. Wiring made while merging: C's brush bodies take E's `mesh`
field as `None` (a clipped brush with Mesh collision still meets bodies as its box:
its triangles are not built yet); D's plugin events sit with A's player-physics
switch and B's monster meet; the view's pass breaks for all three mid-frame reads in
one stage loop (F's `Copies`: opaque depth before the decals, frame before the haze;
R2's `reads_scene`: frame and depth before the stage that reads them; the fog's
`reads_depth` / `resolve`: after its stage), in Classic and in R4's own Advanced
path (`draw_hd`, which also binds H's material maps and writes H's mapped normal
into the surface data); stage order Opaque, Sky, Decals, Effects, Haze, Blended,
Sprites, Translucent, Overlay; the depth buffer is always copyable and sampleable;
lights cull by H's mapped normal and R3's shadow bias goes by the face normal.
Workspace tests on `RUST` before the fog bake: 124 binaries, 1290 passed, 0 failed.
Smoke renders (Glass_Test, Office_1970s, Fog_Test; Classic and Advanced): no
validation errors. (The three mid-frame copy kinds are now one mechanism: see "Frame reads unified".) Still open from the lanes: `gravity_test` in soma_step's KNOWN (not rechecked).

The owner made the renderers the priority ("Prioritise the renderers"; "dont stop the
existing work"). Helper lanes run in git worktrees under `.claude/worktrees/`, each on
its own LOCAL branch (not pushed; only `claude/fervent-wright-w73sxj` is pushed). Shared
briefs: scratchpad `briefs/common.md`, `briefs/R_common.md`, `briefs/A.md`..`F.md`.
State when this was written (commits ahead of the main branch):

| Lane | Branch | State |
|---|---|---|
| E collision meshes + Soma mesh bodies + scenery Props collide in Play | `worktree-agent-a2c2020199f96b8a4` | **merged** (cd767a7); see the Collision row in PARITY |
| A player vs Soma bodies | `worktree-agent-ab9c936e8feee9d98` | **done, not merged**: 1d9a73e (on 8de5a86). The player collides with, stands and rides on, and is pushed by bodies (`Soma::body_colliders` into `Player::update` via `Extras::bodies`: unturned box, turned box as 6 planes, ball as 128 faces, rebuilt only on a transform change); balls hold nobody up; `Ground::Body(serial)` and `Soma::ground_row` feed stand-on / riding; noclip gets no bodies. Out of lane: `Monsters::step` now runs the death check on maps with no monsters (`OnPlayerDeath` still not fired there). Fixture `soma_play` (new emitter `emit_soma_play_fixtures.py`): 10 of 11 sessions bit-exact (walk, run, held, wall, drop, heavy, stand, climb, jump, noclip); `soma_player_crowd` KNOWN: Python's `_standing_meshes` (mesh bodies meet each other as meshes) is not ported. fio-physics/sim/diff 424 tests pass on the branch, trace ratchet passes. Brings its own PARITY/STATUS text. Merge notes: `Ground` gained a variant and `Extras` a field (it fixed `movers.rs` and `portals.rs`' builders with `bodies: &[]` — lane D's portal code must get the same); `Proxy.serial`; `proxy_cache`. Identical-result optimisations proposed: serial-to-row index, one ball plane list per radius, colliders by reference; 1 checkpoint (a59799a), running |
| B combat + monsters vs bodies | `worktree-agent-a016f8bc5d9ff36ef` | **done, not merged**: 5c7f363 (on fcd3a78). `fio-sim::monster_physics` ports `MonsterPhysics.after_step` (impact and crush damage, heavy bodies shove walkers/flyers, monsters push light bodies, blame, counters), run after `props.step` when the map has monsters; fixtures `monster_physics` (2 maps, 360 ticks) bit-exact; fio-diff/fio-sim/fio-ai/fio-physics pass on the branch. Brings its own PARITY rows ("Monsters meet bodies", Combat). Merge conflicts expected in `session.rs` (one block after the crush) and `props.rs` (one impl block) with lane E. Missing: monsters under gravity volumes, plugin bots, hitscan vs model collision boxes (shots pass through drums and scenery props). Identical-result optimisations proposed: skip `Monsters::log_writes` when the pass wrote nothing; file monster boxes in the grid; 1 checkpoint (3d8fd4d), running |
| C is_physics brush bodies (BOX primary) + convert_prop + gizmo mass | `lane-c-brush-bodies` | **done, not merged**: 34b4fc7 (on 8de5a86). `fio-sim::brush_bodies` picks Python's brushes (is_physics, not hidden, no other kind) as `brush_body` / `_shape_of` bodies, BOX first (a clipped Mesh brush keeps its baked bounds), out of the static grid (`SpatialGrid::set_physics_bodies`), registered after the models; `physics_test`'s 8 stacked crates, a new `soma_brushes` scene and `soma_brush_chamber` (gravity_test without monsters) bit-exact. `gravity_test` stays KNOWN until lane B's `monster_physics` is merged (the Flyer meets Drum_3 at tick 41 and Crate_1 at 45-57). `Scene::sync_brush_poses` draws movers, doors and brush bodies at their runtime transforms (scene test; not watched in the app). Mass: `convert_prop`, `scaled_mass`, `py_round4`, `set_physics` (fixture `mass`); Convert To > Prop Physics / Prop and Convert back to brush in the 2D menu, one undo step each. 518 tests pass on the branch (57 binaries), trace not blessed. Brings its own PARITY/STATUS text. Missing: a scale gizmo (should call `scaled_mass` as `view_gizmo.py`), clipped Mesh brushes as mesh bodies (lane E has mesh bodies now), Python's physics-off switch; uncommitted work, running |
| D portals, events, saves, picking, console | `worktree-agent-a38bb37033e47168c` | **done, not merged**: 2fad711 + 3890a78 (merge of the main branch at a424f17). Bodies through open portal pairs (`fio-sim::portals::bodies`, `body_transit`: exit push 150 x mass), plugin `physics.*` events and `physics.crossed_cell` (queued only when a plugin listens), streaming refiles bodies that crossed a cell, `phys_*` console (`phys_console`), `physics_body_at` pick + freeze, savegame `restore_saved_placements`; fixtures `soma_portal` drop / loop / roll exact, push exact to tick 62 (the player meeting bodies is lane A's). Soma changes (as Python): `teleport_body` marks placed, queues recovery, publishes; `phys_*` wake-all clears `gravity_known`; cutscene actors / trigger-teleported bodies synced with wake (once after the cutscene update: same end state, known ordering difference). Tests on the branch: fio-physics/sim/diff 44 binaries, fio-app all pass. Brings its own PARITY rows. Missing: held body carried through a portal, plugin host draining `PluginEvents`, `pick` command, `phys_mode`, runtime Soma save/load call, `PortalEvents` never drained (grows), Python's NumPy path for 16+ bodies near a portal (Rust is scalar: exact below 16); 2 commits, running |
| G collision visualise / EDIT in the editor | `lane-g-collision-edit` | **done, not merged**: 0926ff2 (on be5a102). A Prop's / prop_physics' Collision rows as Python's (Show, saved to `[Display] show_model_collision`; status line; Edit / Select Pieces; Save / Discard): Edit puts the collision in the scene as clip brushes tagged `collision_of` (one undo step), reshaped by nudge / Size, added by Clone, removed by Delete; Save writes `<model>.collision.json` (Python reads it back); overlay in 2D and 3D (green Simplified, yellow AABB, cyan Mesh) and console `showcollision`; Python's clip/nodraw section (`_add_solid_tool_section`). Tests: fio-app 146, fio-editor 50 (`collision_edit` with the Python fixture: pieces to 1e-9, saved file byte-exact / equal but for signed zeros), fio-physics 206, trace. Screenshots: scratchpad `collision/03..10_*.png`. Brings its own PARITY/STATUS text. Missing: 2D resize handles / vertex tools, plain Props' static collision in Play, a failed Edit keeping Python's new id, clip pieces drawn in 3D while editing; uncommitted work, running |
| F effects rendering (fireball, fire, particles, haze, scorch, shake) | `lane-f-effects` | **done, not merged**: 45fe25d + 6642e9f (on ec04b5d). `fio-sim::effect_render` rows exact against Python (fixture `effect_render`: barrel_chain, effect_explode, barrel_fuse, rocket; journal-driven table == full read every tick); `fio-app::effects` + `passes/effects.rs` draw FIRE/ORB/CUSTOM GIF billboards, the EXPLOSION sprite-sheet fireball, particles, heat haze over a frame copy, scorch decals (90 s life, 20 s fade), Effect lights (flash, flicker) and the Shake, Classic and Advanced; fix in `EffectTable::sync` (a blast's fireball was missed). Demo `tests/diff/demo/effects_demo.json`; screenshots scratchpad `effects/`, `render/lane-f/`. Brings its own PARITY row. Documented deviation: Advanced blends in linear HDR (Python in its gamma-encoded frame: darker smoke). Missing: effect depth for water reflections, decal kinds other than scorch, `visible_decals` culling. Result-changing proposals: a per-emitter `effect_seed` (Python's is always 1.0), gamma-encoded blending in Advanced, mipmaps for scorch / sprite sheets. Merge conflicts likely in `passes.rs` (new Stages, Copies, View fields — with volumetric fog's `reads_depth` / `resolve`) and `gfx.rs`; 1 commit (45fe25d: effect render rows, exact), running |
| H Advanced material maps, normal + parallax occlusion mapping, `r_parallax`, `r_lodbias`/`image_lodbias` (owner-requested Rust additions) | `lane-h-parallax` | **done, not merged**: 9e9e3e0 (on fcd3a78). `fio-app::hd_material` / `hd_material_gpu`: Python's `_material_for` lookup (fixture `materials`, all 806 images), maps decoded once in the background, uploaded two a frame; tangent-space normals, steep parallax with linear refinement and the 600..1100 fade, ORM into GGX, map emission; tangent frame per face from its UVs. `r_parallax [0..4]` and `r_lodbias` / `image_lodbias [-16..16]` live, saved as `[Renderer] parallax` / `lodbias`; flags `--parallax`, `--lodbias`, `--cam`. Demo `tests/diff/demo/parallax_demo.json`; screenshots scratchpad `parallax/` (montages, Python vs Rust). fio-app 150 tests pass. Brings its own PARITY rows. Missing: generated maps for textures without any, maps on models and terrain, the 128-a-size-class cap; parallax looks weaker than Python's (mean change 0.2-1.2 vs 0.65-1.6; partly Python's AO and bloom): follow up. Result-changing, awaiting the owner's OK: tangent axes from face UVs (Python: per-pixel derivatives), stored as 16-bit floats |
| Volumetric fog toggle (3D density texture, raymarched; owner approves screenshots before merge) | `worktree-agent-ae007265321a5286d` | **done, awaiting the owner's approval of the screenshots** (scratchpad `volfog/`): fbd9584. 64x32x64 R8 3D density field (height falloff x drifting value noise, 20 Hz on the worker pool, uploaded only when its version moves; a window follows the eye on big maps); half-resolution march, 48 jittered steps, alpha = 1 - exp(-sigma_t rho ds) front to back, light-grid lamps with Henyey-Greenstein phase, depth-aware upsample; Classic and Advanced (before tone mapping). New ScenePass hooks `reads_depth` / `resolve`. Console `r_fogvolumetric` / `fogvolumetric`, a bottom-bar Fog box; new app flags `--console`, `--camera`. Off: no cost, pixel-identical. On llvmpipe under load ~+2 s a frame (a real GPU should be ms; unmeasured). fio-app 147 tests pass. Result-changing speed-ups proposed for the owner: lamps baked into the field, froxel grid, steps by ray length, temporal accumulation, quarter resolution; same-result: field generation on the sim thread. Next: light shafts with shadow maps, sun, fog brushes as density sources, per-map settings |
| R1 models and props drawn in both renderers | `lane-r1-render` | **done (OBJ/MTL), not merged**: 307a884 (on a424f17). `fio-app::model_obj` (port of `obj_loader.py`: `fio:up` / `fio:scale`, Z-up turn, origin repair, material groups, Kd/Ke/Pr/Pm/d/Tr/map_Kd/map_Ka with Python's lookup, `.fiopak`), `models` (`ModelCache` loads in the background, uploads once; draw plan as `forward/instancing.py`: opaque runs, clear groups blended, editor models, fading props), `passes/models.rs` (instanced; Classic lamps/volumes/fog, alpha cut 0.1; Advanced through `fioShade`; a marked hook for lane H's maps). `EntityTable::changes_since` change log: idle frames read and upload nothing. Matches Python captures on physics_test, physics_demo, conference_room, Office_Floor, Office_1970s (Classic and HD_High; scratchpad `render/r1/`). fio-app and fio-sim tests pass; trace passes. Brings its own PARITY rows. Missing: GLB models (`glb_loader.py`; Reel_To_Reel_Test, one Office_Floor prop draw nothing), `_discover_base_color_texture`, Play's model distance cull, model shadows (R3 uses marker boxes meanwhile), Solid Lit / Wireframe for models, model material maps. Result-changing (minor), for the owner: a model's opaque groups in one draw (Python sorts by material: only coplanar ties can differ) |
| R2 sky/backgrounds, glass, water | `lane-r2-render` | **done (sky, glass, water), not merged**: fb861e6, 236874f, 01dfde3 (on a424f17; only the last was built and tested). Sky pass: PlayerStart / sky-cycle panorama decoded in the background, drawn once into a 6x384 cube, cross-faded as `sky_fade.py`; sky light measured as Python (Pillow bicubic port, byte-exact on all 9 panoramas). Glass: `glass.frag` port, back to front, Glass tab properties; new `ScenePass::reads_scene` mid-frame colour+depth copy (only when a pass asks) and a Blended stage; `SeeThrough` panes from the brush journal. Water: full `water.vert/.frag` port (Gerstner waves, ripples, refraction, absorption, caustics, foam, SSR, sun / sky reflection, backside, emissive, fog) and Play's underwater overlay. Matches Python captures on conference_room, Glass_Test, DevTest (Classic identical / within 2/255; screenshots scratchpad `render/r2/`). fio-app 147 tests pass. Brings its own PARITY/STATUS text. Python bug found: water gets no lamp light (`light_ubo_source` only matches a literal array size; Rust copies it). For the owner: Advanced blends glass/water/sprites in linear HDR (brighter over dark than Python's gamma-encoded frame; same as lane F's smoke: one frame-format decision covers all), scripted runs show the sky at once (no fade), the water normal map's anisotropy is fixed at the renderer default. Missing: translucent trigger and clip brushes, fog volumes, lens water drops, water joins / convex water / effect reflections / probes / caustic lights, Advanced sky lighting (panorama ambient, skylight, environment reflections). Merge conflicts likely with lane F's `Copies` / pass split and volumetric fog's `reads_depth` / `resolve` (three ways to end the pass mid-frame: unify them) |
| R3 shadows (lamp cube maps, Advanced sun) | `lane-r3-render` | **done (point lights), not merged**: 28db80e (on a424f17). Up to 8 `casts_shadows` lights (nearest the camera), one depth array with 6 layers a light, Python's map sizes / softness / bias; casters are drawn brushes (minus triggers, fog, water, glass, Glow, subtract, clip) and models; maps redrawn only when the light or a caster in reach changes, only the touched faces; Classic samples as `calcPointShadow`, Advanced as `POINT_SHADOW_GLSL`; `[Renderer] shadows_enabled` / `shadow_map_size`, console `r_shadows`. Matches Python captures on Light_Test and dLight_Test (Classic and HD_High); Play demo `tests/diff/demo/shadow_demo.json`. Screenshots scratchpad `render/r3/`. Brings its own PARITY rows. Missing: the sun's shadow (needs sun lighting), cookie shadows, terrain receivers; models cast their marker box until R1 lands; movers' shadows wait for drawn mover transforms. Result-changing choices awaiting the owner's OK: 32-bit float depth (Python 24/16), marker boxes as model casters meanwhile, exact positions in the caster signature (Python rounds to 3 decimals: more redraws, same picture), the light position from the f32 row. fio-app full suite not rerun after its last test fix (6 shadow tests pass) |
| R4 Advanced post: bloom, AO, SSR, exact grain | `lane-r4-render` | **done, not merged**: 654c0e5 + 8b653b9 (on 27b435d). `hd_noise` (NumPy `default_rng(20261123)` grain, byte-exact), `hd::HdPreset` / `Effects` (`--hd-preset`, as `hd_graphics.apply`), `hd_post` / `hd_bloom` / `hd_ao` / `hd_ssr`: a data target from the opaque world (normal, sky light, roughness), the resolve (SAO half size 12 taps + depth-aware blur; SSR depth march + bisection over the encoded mip chain with Python's fallbacks) between opaque and blended passes, bloom (5 levels, soft knee), sun shafts (28-step march), compose with grain, FXAA; Python's gamma-space filtering reproduced. fio-app tests pass; trace passes. Screenshots scratchpad `render/r4/`. Brings its own PARITY text. Needs at merge: lane H's normal / roughness into `hd_data` in `shade_hd` (until then SSR shows nothing on stock maps), R1's model pass and other Opaque passes to write the second target, R2's sky into the environment map / sky light. Result-changing, for the owner: bloom in Rgba16Float (Python R11G11B10F), approximate mips at odd sizes, the indoor ground colour from the map's ambient (was 0), grain moves only on drawn frames. Conflicts: `gfx.rs` (`fs_hd` wraps `shade_hd` with two targets, `pipeline_hd`, `draw_hd`); 2 commits, done |

Pushed to GitHub (owner's OK, 2026-12-16), one branch a lane: `claude/lane-a-player-bodies` (1d9a73e), `claude/lane-b-monster-physics` (5c7f363), `claude/lane-c-brush-bodies` (34b4fc7), `claude/lane-d-portals-events-saves` (3890a78), `claude/lane-f-effects` (6642e9f), `claude/lane-g-collision-edit` (0926ff2), `claude/lane-h-material-maps-parallax` (9e9e3e0), `claude/lane-r1-models` (307a884), `claude/lane-r2-sky-glass-water` (01dfde3), `claude/lane-r3-shadows` (28db80e), `claude/lane-r4-advanced-post` (8b653b9), `claude/lane-volumetric-fog` (fbd9584). The local branch names in the table above are this container's only. Volumetric fog: the owner was asked to approve it, with Advanced's default density turned down; not yet answered.

Suggested merge order (each then `cargo test --release -p fio-physics -p fio-sim -p fio-diff -p fio-app`): simulation first, A, B (then remove `gravity_test` from soma_step KNOWN once C is in), C, D (portals' `Extras` builders need `bodies: &[]` from A); then renderers R1, H, R3, F, R2, R4, volumetric fog (after the owner approves it), G last. While merging F, R2 and the fog, unify their three mid-frame pass splits (`Copies`, `reads_scene`, `reads_depth` / `resolve`) into one. Then record the physics demo video (Xvfb + ffmpeg x11grab) on `maps/physics_test.json` and `tests/diff/demo/physics_demo.json`.

Proposed identical-result optimisations from lane E (may simply be done): keep read
models across Play sessions; build scenery box colliders straight from centre/size;
cache generated simplified meshes on disk. Big World deferral of far Props' collision
(changes only when they are built) needs the owner's OK. Earlier proposal still open:
`svml::acos` (exact, ~100 ns) vs libm (~15 ns) per held body per step.

## Model pass (`fio-app/src/{model_obj,models}.rs`, `passes/models.rs`) — 2026-12-16
* Every row Python draws as a model (props, prop_physics, editor models,
  drums, balls, `.fiopak` model packs) is drawn from its OBJ/MTL in Classic
  and Advanced; marker boxes stay only for what Python does not draw as a
  model or sprite. `model_obj.rs` ports `obj_loader.py` (tags, Z-up turn,
  origin repair, groups, MTL, texture lookup). `ModelCache` loads models by
  path on a background thread (files read, parsed on the cores, textures
  resolved), uploaded once; `--frames` / bench runs wait for them.
* Draw order as `forward/instancing.py`: opaque models in recipe runs
  (opaque groups, then clear groups blended), editor models after them (not
  from inside their box), fading props (render_alpha < 1) blended without
  depth writes after the opaque world and before sprites. Double-sided.
  Classic shades as `lit.frag`/`textured.frag` (same lamps, volumes, fog);
  Advanced through `fioShade` (MTL Pr/Pm, Ke emission). Lane H's material
  maps for models: hook in `model_hd`.
* Journal: `EntityTable::changes_since(version)` lists the rows written
  since; the pass rewrites only those rows' instances, and lays out again
  only the runs a row left or joined (an idle
  frame reads no row and uploads nothing; test
  `idle_frames_do_nothing_and_a_move_rewrites_one_instance`).
* Compared with Python captures (`diff/python/capture_editor.py`-style, both
  renderers, Edit and Play) of `tests/diff/model_views/*.json` (physics_test and
  physics_demo with the start aimed at their props), conference_room,
  Office_Floor and Office_1970s: same models, placement and shading.
* Not yet: GLB models, `_discover_base_color_texture`, Play's model
  distance cull (the far plane clips at the view distance instead), model
  shadows.

## Point-light shadows (`fio-app/src/shadow_maps.rs`, `passes/shadows.rs`) — 2026-12-16
* Both renderers, as Python: lights with `casts_shadows` (8 at most, the
  nearest to the camera when more, slots kept while picked; since 2026-12-30
  two at most in a picture, see "Shadowed lights" in `docs/GRAPHICS.md`: the
  8 of `MAX_SHADOW_LIGHTS` are only what there is room for), one depth-map
  array (6 layers a light, each map at its own size in its layer's
  corner), drawn as `depth_cube`. Classic samples as `calcPointShadow`,
  Advanced as `POINT_SHADOW_GLSL`; light volumes look up with the true
  vector. `[Renderer] shadows_enabled` / `shadow_map_size` from Settings,
  console `r_shadows` (session only, as Python).
* Casters (brushes by `brush_drawn` and Python's class filter, model things
  by the entity mask) live in two pooled vertex buffers; a light's map is
  redrawn only when the light, its size or a caster in its reach changed,
  and then only the cube faces a changed caster reaches. Quiet frames draw
  and upload nothing; the pass key changes only when the maps do.
* Checked under Xvfb: Light_Test / dLight_Test against Python Classic and
  HD_High captures, shadows-off A/B, and Play on
  `tests/diff/demo/shadow_demo.json` (a falling ball's shadow follows it).
* Not yet: the sun's shadow (Advanced), cookie shadows (Projector lights),
  models as meshes (they cast their marker box), terrain receivers.

## Effects pass (`fio-sim::effect_render`, `fio-app::effects`, `passes/effects.rs`) — 2026-12-16
* `EffectTable` holds the entity table's Effect columns: resolved from the
  World where the things journal names an Effect, the execution state copied from `EffectStore` when its
  generation moves, `advance(now)` per frame (alive, flash, flicker). Its
  instance rows (`explosion_rows`, `particle_rows`, `haze_rows`) and
  lights are exact against Python (fio-diff `effect_render`, 4 explosion
  scenarios, every tick; the journal path equals a full read).
* `fio_app::effects::Effects` (in `Scene`, synced by `Scene::sync_effects`
  after the entities) makes the GPU rows only when the table's versions,
  the eye or (while an emitter is there) the clock change them; GIFs are
  decoded once per path with Pillow's timings; scorch rows (box matrix and
  its f64 inverse) only when one is made or while one fades.
* `passes/effects.rs`: scorch decals (Stage::Decals), fires and fireballs
  (Stage::Effects), explosion/fire heat haze and particles (Stage::Haze),
  Classic and Advanced. A pass can ask for copies (`ScenePass::copies`):
  the view's pass is then split after the sky (opaque depth copied: soft
  edges, decals) and after the effects (frame copied: haze); with no
  Effect the view is one pass as before.
* Effect lights join the light list in slot order; the light grid is made
  again only when a light's reach changes (a flickering fire changes its
  intensity alone); Advanced's exposure takes the Effects' lamps under
  Python's `_env_lamps` key. Play's camera takes the Shake's wobble.
* Checked under Xvfb: `tests/diff/demo/effects_demo.json` (fires, smoke, orb,
  an explosion preview) against Python's editor, Classic and Advanced;
  the physics demo's barrel blast in Play (fireball, sparks, scorch).

## Debug Tables as the oracle (`fio-sim::debug_tables`, `fio-diff::tables`) — 2026-12-16

Python's Debug > Debug Tables export (`fio-debug-tables-v1`) is now produced
by both programs, headless, and compared column by column.

* **Python side**: `diff/python/export_debug_tables.py --map M --ticks N
  --out Z [--select-*] [--camera]` starts the real editor
  (`tests/helpers/session.py`, `trace_play`'s clock, seeds and scripted
  input), opens `DebugTablesWindow` and runs its own `export_snapshot` with
  the save dialog answered; it appends `row_ids.json` (each table's id per
  live row). No Python source is changed.
* **Rust side**: `fio_format::npy` (NumPy `.npy`, header bytes as `np.save`
  writes them); `fio_sim::debug_tables::Snapshot::capture` copies the tables
  from the published `Frame`, the World and the session (RenderTable,
  EntityTable, MonsterTable, SomaRows via `Soma::debug_columns`,
  GravityVolumes, PortalSight); `export_zip` writes Python's layout;
  `scripted` runs `trace_play`'s input as `session.py::step` orders it.
  `fio-app --debug-tables-export Z [--play-ticks N]` (headless, exits) or
  with `--frames N` (the app's own state after its last frame);
  `fio-diff export-tables MAP Z --ticks N`.
* **Window**: Debug > Debug Tables has Python's tabs, the followed row
  highlighted and scrolled to, SELECTION dump, MEMORY map, Export to a path;
  the old pool stats and work counters are in PIPELINE. It copies at most
  every 250 ms and only while open (nothing added to closed-window frames).
  Checked under Xvfb by mouse (Debug > Debug Tables, ENTITYTABLE with a
  monster selected).
* **Comparison**: `fio-diff tables PY.zip RS.zip` — rows matched by id
  (anonymous rows by order), live rows only, `atol`/`rtol` 1e-6, slot lists
  whole; exit 1 on a difference. `tests/debug_tables.rs` replays 4 committed
  Python exports (`tests/diff/fixtures/debug_tables`) and ratchets
  `tests/diff/debug_tables_parity.json`.
* **Results** (`tests/diff/DEBUG_TABLES.md` has the mapping and details):
  conference_room, Portal_Test, MonsterTest agree on every shared column in
  Edit and after 120 and 600 ticks; physics_test only on Soma's `_hold_*`
  rest values (NaN/identity vs zeros). Findings for other lanes:
  gravity_test's monster in the gravity volume (Python: on the ceiling,
  skipped, upside-down sprite code; Rust: on the floor, scalar — monster
  gravity `g_*` not ported) and one up-falling body's velocity (3e-4 at 600
  ticks); Office_1970s Edit resident set under BigWorld editor streaming
  differs (Python 5595 things / 4484 brushes, Rust 4905 / 3975), and in Play
  332 entity positions (settled bodies), `sprite_key_id` (239 rows) and
  `model_recipe_id` (intern order) differ.
* **Gaps**: TerrainTable, the RenderTable cold columns and the
  light/portal/effect/pickup EntityTable columns have no Rust table to
  export; `visible_brush_slots` / key microscope are absent by design (GPU
  chunk culling); `pipeline.json` timings are the app's own (zero headless).


## Weapons and HUD (`fio-app::{hud, hud_text, view_messages, sprites}`, `fio-sim::hud`) — 2026-12-16

* **Built**: Play's HUD as an egui overlay drawn identically over Classic
  and Advanced (readouts in the four HUD styles, fonts with Qt's 96-dpi
  metrics, opacity / fade, switch flash, item icons, keys, damage marks,
  death and level-complete screens, screen timer, FPS, toasts, console
  HUD commands), slot keys 1-5, the first-person weapon, crosshair; weapon
  pickups' Neon / Flat look, spin and world light; rockets, projectiles,
  rocket lights and bullet marks. The sim publishes HUD state only on a
  change; the sprite pass re-uploads only when a list changed.
* **Player death**: the spawn start fires `OnPlayerDeath` once; Esc leaves
  Play, clicks do nothing, the death screen is drawn over the live view.
  **Owner decision (deviation, 2026-12-16)**: the world keeps ticking after
  the player dies, so they keep seeing things happen. Python returns from
  the tick on death (Rust did too until this change, which left only the
  tick counter moving); now only the dead player stops (no movement, look,
  use, shots or weapon switches; what they held is dropped; no collecting)
  while movers, monsters, bodies, triggers, I/O, portals and effects carry
  on (`PlaySession::run_tick`, `Pickups::tick`). The monsters' own thinking
  stops all the same while every player is dead, as Python's, but not where a
  game's code runs (`Monsters::goes_on`, 2026-12-29).
* **Checked**: layout maths and pickup look against Python-computed values
  (unit tests); `fio-sim` + `fio-logic` tests pass (384); a Play capture
  shows the HUD. Not yet: pixel comparison with Python's Play under Xvfb.
* **Gaps**: split-screen HUD, F3 Sprites label, console pick label,
  `destination_spawn`, hitscan vs model collision boxes.
## Play: dynamic brushes drawn where they are (glass, shadows) — 2026-12-16
Owner report: doors and movers collide where they are but are drawn where authored. Checked in the
app under Xvfb (scripted `--play --frames N --view-shot`, and interactive with the sim thread):
opaque movers and doors already followed (`Scene::sync_brush_poses`) in Classic and Advanced
(Simple_Map_Test_Extended's Mover01). What did not follow: **glass** doors/movers (drawn by the
glass and water passes from `SeeThrough`, built from the authored records: the Office_1970s atrium
doors, the first doors seen from its PlayerStart, stayed shut on screen while open in collision)
and every dynamic brush's **shadow caster** (`Scene::shadow_casters`, authored). Fix: `see_through::Pose`
(`centre + R (p - home)`, one helper for all three); `SeeThrough` keeps an authored copy of each
dynamic pane and `pose` re-places it per runtime generation; a posed brush gets a posed `Caster`
(new `Arc`, so the shadow pool places it again); Stop puts all back. Water movers move by centre
only (a turned water box is not turned). Test `glass_and_shadows_follow_the_runtime_transform`
(fio-app/tests/scene.rs). New scripted flag `--play-console <line>` (console lines after Play
starts, e.g. `ent_fire <door> Open`). Also fixed on RUST: `passes/sprites.rs` redefined `PI`
(the sprites shader failed to compile, the app panicked at start).
Still missing (not this fix): brush groups (`engine/logic_groups.py`: a lift car's walls, a door's
glass carried by the group's leader) are not ported: followers neither move nor collide, so the
Office lifts' cars stay put while their floors ride. Python Play pixel capture not compared (its
capture is time-based, not tick-aligned).

## Frame reads unified (2026-12-16, lane U)

* One mechanism replaces F's `Copies`, R2's `reads_scene` / `scene_copy` and the
  fog's `reads_depth` / `resolve`: `ScenePass::reads(&mut Reads)` asks, before a
  stage, for `Read::COLOUR` (a copy of the frame so far), `Read::DEPTH` (the opaque
  depth) and/or `Read::HOOK` (`ScenePass::hook`, outside the view's pass).
  `passes::Plan` merges a frame's reads into the fewest splits: one split serves
  every later depth read; a colour copy is taken again only when the held one is
  stale (something drew or a hook ran since); hooks run before the copy. No reader:
  one pass, depth not stored, nothing copied. API and rules in `passes.rs`'s module doc.
* No depth copies: nothing writes depth after `Stage::Opaque`, so after the first
  split the view's pass holds its depth read-only and the same texture is sampled.
  Readers use the light group (group 2) bindings `frame_colour`, `frame_depth`,
  `frame_samp` (1x1 stand-ins until the split); passes' own groups no longer hold
  copies. Classic and Advanced share `Gfx::draw_stages`; Advanced's resolve
  (occlusion, reflections) is the first hook before the decals, so a non-resolving
  Advanced frame has no break there. Advanced's depth is now kept when its shafts
  read it at the finish (it was discarded when nothing split).
* Tools: `--view-shot FILE.ppm` (the 3D target, no UI), `ViewWork` counters printed
  by `--frames` ("render passes, draws, colour copies, depth copies, hooks"), scripted
  render clocks (`fio_app::clock`; Advanced's frame clock read on the main thread)
  so captures repeat exactly.
* Checked (Xvfb, lavapipe; `mesa-vulkan-drivers` had to be installed): before vs
  after pixel-identical, Classic and Advanced, on Glass_Test, DevTest (water),
  Fog_Test + `r_fogvolumetric 1`, effects_demo (explosion preview: decals, haze),
  conference_room, a combined map with water + glass + effects (+ fog), and
  Simple_Map_Test (no reader), plus Advanced without resolve. Per frame
  (passes / colour copies / depth copies), before -> after: glass, water,
  conference: Classic 2/1/1 -> 2/1/0, Advanced 4/1/1 -> 4/1/0; effects: Classic
  3/1/1 -> 3/1/0, Advanced 5/1/1 -> 4/1/0; fog: unchanged (2/0/0, 4/0/0);
  combined: Classic 5/3/3 -> 5/3/0, Advanced 7/3/3 -> 6/3/0; with fog 6/3/3 -> 6/3/0,
  8/3/3 -> 7/3/0; no reader: Classic 1 -> 1, Advanced without resolve 3 -> 2 passes.
* Gaps: copies merge only when the stages between draw nothing (each stage has a
  pass listed, so in practice every colour reader still gets its own copy).

## Brush groups in Play (`fio-sim/src/groups.rs`) — 2026-12-16

Port of `engine/logic_groups.py` (`attach`, `carried_entities`, `LogicGroups.update`). At Play start,
before the physics brushes, the grid and the mover rows, each grouped brush that does not move gets
`_follower_values` (is_mover, no travel, `group_follower`) as session-internal writes (Stop puts
them back); each tick after the doors, a leader that moved places its followers at its carried
offset and spin (`MoverTable::restore_placement`; a player standing on a follower is carried) and
its grouped things (position). Rendering needs nothing new: followers are dynamic brushes, so the
3D view, glass/water panes and shadows follow (`Scene::sync_brush_poses`). Checked against Python:
`diff/python/emit_group_fixtures.py` -> `tests/diff/fixtures/groups/{brush_groups,Elevator_Test,Lift_1970s_Test}.json`
(per tick: every grouped brush's centre and spin, grouped things, the player and its ground; inputs
fired by name as `ent_fire`); `fio-diff/tests/groups.rs` matches all three bit for bit over 600
ticks and checks the world after Stop is the authored one (fails at tick 1 / 65 without groups).
New test map `tests/diff/maps/brush_groups.json`.

Left-over pieces (same day): `CarriedModels` -- the collision proxy of a grouped or Rotate solid
model (aabb, sized or Mesh) is filed in the grid as a mover (`_carried_travel`, by its scenery
handle; `MoverTable::set_carried`) or its Mesh proxy rebuilt, placed each tick where the model is
drawn, carrying a standing player (`groups::CarriedModels::follow`, after the movers and after the
Rotate step). The fixture map gains grouped and turning models and a case with the player riding a
turning desk; every proxy's runtime and the rider match Python bit for bit (this found the grid
looking carried proxies up by box index instead of scenery index). `_group_home` is written (when
absent) and read at attach as Python does; a saved game's capture of it waits for a savegame
runtime. Editor: `Editor::with_mates` / `movable` (`movable_with_mates`) make a 2D drag and a nudge
carry the group mates, one undo step (`fio-editor/tests/operations.rs`); the group dialog
(`fio_app::brush_groups::GroupDialog`, drawn in `visgroups_ui.rs`, 340 x 380 as Qt) opens from the
Visgroups Groups tab. No selection rotation exists in the native editor yet, so "rotate with mates"
has no host; nor does the Scene Hierarchy have a context menu for Add to Group....

**Owner deviation (2026-12-16): riders turn with what they stand on.** Python's movers, doors and
group followers carry a standing player by the translation of the brush's centre only (a turning
model's proxy also orbits them, `_carry_rider`, but never turns the view). At the owner's request
`fio-sim/src/ride_spin.rs` does more, once a tick after the movers, doors, groups, Rotate and the
carried models: when the brush the player stands on turned (its `MoverTable::runtime` angle at the
head of the tick vs now), the player's position orbits its centre by the change and their yaw
(`Player::angle`) turns by the angle times the axis' vertical component (a tilted axis never rolls
or pitches the view; a model proxy's rider was already orbited, so only the yaw turns). The
bit-exact fixtures are unaffected (none has a player riding a turning brush except
`brush_groups_turner`, a model proxy, whose position Python already orbits; yaw is not compared).
`fio-diff/tests/ride_spin.rs`: a player on a turntable for 120 ticks stays on the same spot of it and
the yaw advances by the spin (fails with the carry off).

## Advanced vs Python HD_High brightness (lane R6, 2026-12-16)

The owner saw Rust Advanced much darker than Rust Classic in Lift_1970s_Test. Measured against the
oracle (Python editor under Xvfb, `diff/python/capture_hd_materials.py --renderer HD_High|Classic`,
960x540, the same `--cam`), mean luma / std dev, Python HD_High vs Rust Advanced:
Lift inside (0,76,-64 yaw 90) 42.3/38.6 vs 41.4/37.2; inside facing back (yaw -90) 33.8/31.4 vs
33.7/31.2; outside (0,90,150 yaw -90) 49.2/27.2 vs 49.3/27.4; Elevator_Test (40,60,-170 yaw 90)
20.6/18.6 vs 19.4/18.5, (0,100,300 yaw -90 pitch -10) 35.1/39.1 vs 33.9/36.7. Percentiles match to
a level or two. Python's own HD_High is that much darker than its Classic (lift 42 vs 69), so in
closed rooms nothing in the lighting model was wrong and no ambient, exposure or gain was changed.
Where Rust is darker than Python, it is the missing sky light: Python's editor shows the default
panorama (`assets/backgrounds/city_day_panorama.webp`, sky mode `panorama` even for maps with no sky
of their own), so a room with windows gets sky light through the skylight volume, a panorama
environment map and an exposure eased by openness. conference_room (windows): 76.9 vs 75.0 and 68.4
vs 60.6; its black leather and lacquer models 2x darker in Rust. That is the rest of lane R6.
* Fixed (a real difference): Advanced's models now draw their opaque groups in the world's own pass
  with the surfaces' data (normal, sky light, roughness) and, when smooth (roughness < 0.5), alpha =
  their reflectance, as Python's surface programs do, so the resolve reflects them; before, a smooth
  model took neither the environment term nor a reflection. New `ScenePass::draw_surfaces` (default
  nothing), called in gfx.rs's "hd opaque" pass; their clear groups stay at `Stage::Opaque`.
  Classic pixel-identical; Advanced changes only on smooth models.

## Advanced: sky light, the sun, cookies (lane R6, 2026-12-16)

Python HD_High is the oracle (captures by `diff/python/capture_hd_materials.py`,
now with `--hide triggers` so the editor's trigger volumes do not tint the
picture). Luma mean / std at 960x540, Rust vs Python:

* conference_room (panorama sky light): cr1 78.7/51.9 vs 76.9/53.1 (before
  sky light: 75.0); cr2 65.9/42.6 vs 68.4/48.3 (before 60.6). Percentiles
  5..75 within 1-3 levels; the top end is the glass (linear blending, an
  open deviation). Closed rooms (Lift, Elevator) unchanged; Classic
  pixel-identical.
* Glow brushes were drawn unlit and clamped white in both renderers; Python
  lights them in their overbright colour (`draw_glow_brushes`). Fixed: the
  conference room's pendant 196/185/160 vs Python 196/185/160 (Advanced),
  152/144/128 vs 154/146/130 (Classic); the brown floor squares are its
  downlights' reflections.
* The sun on Office_1970s (azimuth 235, elevation 30, 3.2): sunlit floor
  103.6 vs Python 107.1 (no sun: 100.8), shadowed floor 40.9 vs 41.2; a0
  median 36 vs 39, a270 42 vs 43. Python's `out` view shows the BigWorld
  cell-debug grid over the panorama city (an editor overlay), not shadow.
* Projector_Test (cookie, both renderers): Classic 42.5 vs 41.8, Advanced
  28.1 vs 27.0; only the projected square lights the screen.
* Volumetric fog (Rust's own) scatters Advanced's sun through its map.

Not done: reflection probes (no map has one); cloud shadows and the
procedural sky (lit as none until it is drawn).

## Shift+R free rotate (`fio-editor`, 2026-12-16)

Port of `view_2d.py`'s free-rotate gesture (begin / update / commit / cancel),
`apply_rotation_to_selection` and `selection_centre`: the selection, with its brush
group mates, turns about its centre in the 2D view as one undo step. Esc puts the
selection back exactly from the open step (Rust choice; Python rotates back and keeps
the rounding). Plane turns round as NumPy does. Rotating on group bounding-box handles
waits for those handles. After the rounding change, `cargo test --release -p fio-geometry
-p fio-editor -p fio-diff` passes: 303 tests, 0 failed (62 test binaries).

## Scene Hierarchy right-click menu (`fio-app`, 2026-12-16)

`SceneHierarchy.open_menu` on the outliner: Qt-free entries in
`fio_app::hierarchy_menu` (in Python's order, separators and enabled rules),
drawn and run by `hierarchy_ui`. Right-click selects the row if it is not
selected (Python selects it in the tree only, with signals blocked). Working:
Select Group (visgroups by id, then brush groups), the Visgroup submenu (New
from Selection opens Visibility renaming it; Add to / Remove from;
Manage), Add to Group... / Edit Group... (the group dialog), Ungroup, Show/Hide
Group, Lock All / Unlock All / Hide All / Show All, Lock / Hide, Tag (checkable,
`color`), Properties. Shown disabled: the curve actions (one curve), Focus on,
Inspect. The Tag colours have no icons: Python's `circ_*.png` files are not in
the repository. Test: `hierarchy_menu::tests` (menus and edits).
Screenshots: `scratchpad/pb/hier_1.png` (menu), `hier_2.png` (Tag), `hier_3.png`
(Add to Group... opened the dialog).

## GUI screens ride their lifts (`fio-app/src/gui_screens.rs`, 2026-12-16)

A GUI face on a moving brush (a lift's car panel, a follower of a mover or
door) was drawn where it was authored while the brush moved, so the moving
face showed its `tools/GUI` placeholder and the panel worked invisibly. The
brush carriers' screens are now placed with Play's mover runtime (Python's
`face_frame`), again whenever a mover moves; Edit and Stop place them as
authored. Test: `gui_screens::tests::a_screen_on_a_moving_brush_is_drawn_where_the_brush_is`.
Checked on Lift_1970s_Test riding to floor 2, both renderers
(`scratchpad/pb/lift_grid.png`: ticks 30, 120 mid-travel, 600 at floor 2).
Not covered: a Prop screen turned by a Rotate entity (the editor's turn is used).

## GUI screens take the aim and the clicks in Play (`fio-sim/src/gui_runtime.rs`, 2026-12-21)

The old "Known deviations" entry (a click aimed at a screen fired the
weapon) was stale: `GuiRuntime::tick` / `press` / `published_focus` port
`LogicGui`, the session hands the use key and the fire button to a focused
screen before doors, throws and the weapon (`_tick_play_mode`'s order),
and `fio-app` draws the hover, the pressed shade and the cursor from
`PlaySession::gui_focus`. Now proven against Python tick by tick:
`diff/python/emit_gui_fixtures.py` scripts the aim (mouse deltas onto a
point of a face, worked out from Python's player and recorded) and Use /
fire presses on three sessions, recording `published_focus()`, every
`fire_output` and the sounds per tick; `fio-diff --test gui_screens`
replays them:
- `panel`: buttons, a greyed-out button, a cut corner, list rows with
  row outputs and a row that turns the page, a keypad (`OnCodeCorrect`,
  `OnCodeWrong`), focus moving between screens (`OnGuiBlur` then
  `OnGuiFocus`), a pillar in the way, a screen blanked until `GuiOn`,
  `GuiOff` / `GuiOn` while aimed at, walking out of `USE_REACH`, the beep;
- `armed`: a pistol in hand, the fire button on a screen presses it with
  no shot (no sound, no ammunition), the lowered weapon not firing on the
  tick it leaves the screen, a shot once it is back up;
- `control`: `maps/gui_control_test.json` from beside the panel, every
  button by Use and by fire, with the portals, spawner, gravity zone and
  door outputs they set off.
Focus, hit, pressed (`PRESS_SHOW` runs out on the same tick), outputs,
sounds and ammunition are exact; `u`, `v` are bit-exact on these fixtures
(the test allows 1e-9 for another libm). For the trace, `GameState::outputs`
(`Some` to record) is filled by the I/O host's `on_output`.
Unit tests: `the_fire_button_on_a_screen_presses_it_and_fires_no_shot`,
`a_wall_in_front_of_the_screen_blocks_the_aim_in_a_small_map`.
Deviation (Rust better): Python's `_blocked` reads `collision_rows()`,
which is None in a map of fewer than 16 collision brushes
(`DENSE_WALK_MIN_BRUSHES`); its `except`/`None` paths then let the aim
through any wall, so in a small map a screen behind a wall is focused and
pressed. Rust tests every blocking brush in every map (the `panel`
fixture carries six crates so Python's rows exist). Not ported still: the
split-flap clatter (`_tick_boards`); Prop bodies other than brushes and
curve meshes do not block the aim. Observed, outside this lane: Python's
view queues a click only when a screen is focused or the weapon in hand
is `shot_ready`, so unarmed it never queues one (and never throws a held
body by click); Rust's app always hands the click to the tick. (Settled in the next section.)

## When a left click reaches the Play tick (`PlaySession::click`, 2026-12-21)

Python (`QtGameView.mousePressEvent`, Play, left button) decides on the view
thread, against the latest published frame: console open or player dead,
nothing; `gui_focus` not None, `queue_shot()`; `active_weapon` set, queue only
if `shot_ready` (weapon fires, no switch, `gui_lower == 0`, cooldown over,
ammunition); otherwise nothing is queued. The tick (`_tick_play_mode`) then
gives a queued shot to `gui_runtime.press()`, else `prop_runtime.throw()`,
else `_handle_shooting()`. Holding a body lowers the weapon
(`advance_gui_lower(..., held is not None)`), so armed it is never
`shot_ready`, and unarmed there is no weapon: Python's view queues no click
while a body is held, and `throw()` is never reached by a click (only on the
tick a screen loses the aim, or on a use+click tick while armed and ready).
The right button and the use key are separate (use picks up and puts down).

Rust: the gate is ported into `fio-sim` as `PlaySession::click()` (so
tests and scripted runs can use it as the app does); `fio-app` calls it
where it called `queue_shot()`, with the session as its last tick left it
(Python's published frame: `gui.focus`, `arms.shot_ready(clock)`).
`queue_shot()` / `TickInput::shoot` stay the tick's own `queue_shot` (the
fixtures feed Python's tick the same way). `session.rs` change: the
`click` method only (the tick is unchanged).

Deviation (Rust better, owner rule 2026-12-21): `click` also queues while a
body is held (a Soma row), so the click throws it, armed or not, with no
shot -- what Python's tick, its "Attack throws, unprompted" HUD and
`test_fire_throws_a_held_body...` mean; a Zoom screen holding the player
also takes clicks (Rust-only Zoom). Everything else is Python's gate: an
unarmed click with no screen and nothing held does nothing and is not
queued; clicks during a cooldown, a switch or a lowered weapon are dropped,
not latched for later; a use+click tick while unarmed does not throw the body
just taken.

Deviation (owner, 2026-12-21): the throw is slower and falls with the mass
over every mass that can be held: `pickups::throw_speed` is `450 *
sqrt(8 kg / mass)`, at most 700 (no mass, or not a number: the standard 20
kg, as the body), plus the player's velocity. 2 kg and lighter: 700; 8 kg:
450; 12 kg: 367; 20 kg: 285; 50 kg: 180; 199 kg: 90. Python throws
`750 / sqrt(max(1, mass / 20))`, the same speed for everything up to 20 kg
(every shipped Prop). In `soma_play_throw` a 2 kg drum lands 568 units out,
a 12 kg one 200. The fixture is emitted with Python's `PropSession.throw`
replaced by the same speed (`rust_throw_speed` in the emitter), so the
throw is still compared tick by tick.

Proof: `emit_soma_play_fixtures.py` gains `soma_play_throw` (keys may carry
`E`, the use key, and `F`, `queue_shot`; each tick records
`prop_runtime.held`): unarmed, a drum taken off a shelf, carried back,
thrown (Rust's speed for its mass), a click with nothing held, a heavier drum taken,
put down, taken again and thrown; `fio-diff --test soma_play` replays it bit for bit with what is
held compared each tick (same for all 300 ticks). Unit tests:
`pickups::tests::an_unarmed_click_goes_in_only_to_throw_a_held_body`,
`an_armed_click_goes_in_when_shot_ready_or_to_throw` (gun2: queued when
ready, not during the 1 s cooldown, queued to throw while the held body has
the weapon down, not while it comes back up),
`gui_runtime::play_tests::an_unarmed_click_on_a_focused_screen_presses_it`.

## "No mass" toast in the Debug Console (2026-12-21)

Rust-only (owner's request): a physics model (a `prop_physics` drawn as a
model, a Soma body) whose map record has no usable `mass` (absent, null,
not a finite number) is given the standard 20 kg by its class, as in
Python, and the console now says so with a warning toast:
`Soma: Object <name> has no mass (defaulting to 20KG)` (name, else id,
else type; `fio_entities::prop::no_mass_notice`).

* Load: `fio_world::load::LoadReport::massless` lists them (the class's
  `setdefault` fills the mass in, so Play never sees it missing);
  `Editor::load_notices` holds the toasts until the app drains them
  (`App::drain_load_notices`, each editor frame and each Play frame).
  Saving writes the 20 kg, so a saved map does not toast again.
* Play: a body registered with a mass that became unusable since (a
  console `set`) is reported once per thing per session
  (`PropPhysics::take_notices`, drained by `run_map_commands`).
* Console toasts (`fio-app::console`): `Entry::Toast`, `ToastLevel` with
  Python's `TOAST_STYLES` colours and icons, drawn as a tinted card line;
  shown under All, "Toasts" and their category ("Soma" is a new filter
  category); a repeat within 2 s counts on the card (`×N`). Not yet: the
  fade to faint, the copy and close buttons.
* Tests: `load::tests::physics_models_without_mass_are_reported`,
  `props::tests::a_body_without_mass_is_reported_once`,
  `console::tests::a_toast_shows_under_toasts_and_its_category_and_counts_repeats`.
  Checked in the app (editor Console tab and Play's overlay). No shipped
  map has such a prop.

## Carryable physics brushes (`fio-sim::pickups`, Rust-only, 2026-12-21)

Owner: "physics brushes need a 'carryable' flag the same as physics props
have - i don't want them to be considered differently: (a prop_physics is a
prop_physics)", and "the player should not be able to throw a 20kg barrel
as far as a 2kg physics brush". Python has no equivalent: its brush bodies
(`brush_body.py`) are never carried (`prop_runtime` looks at Props only).

Settings: a physics brush has a prop_physics's carry settings, the same
names, values and meaning, on its record (saved as any brush key):
`carry_enabled`, `carry_reach` (110), `carry_distance` (55), `carry_offset`
([0, -6, 0]), `drop_velocity` (0), `drop_angular_velocity` ([0, 0, 0])
(`fio_geometry::kinds::CARRY_KEYS`, `fio_physics::brush_body::carry_defaults`).
A brush made prop_physics (`brush_body::make`: the editor's "Convert To Prop
Physics" and the General tab's Physics box) gets them with `carry_enabled`
true, as a newly placed prop_physics (`PROP_PHYSICS_DEFAULTS`); settings
already set are kept. Made a plain brush again (`unmake`, `kinds::
unmake_physics`), they go. A brush without them -- every map saved before --
is not carryable, as a Prop without `carry_enabled` is not
(`get('carry_enabled', False)`), so old maps play as before; tick the box to
carry one.

Play: what the hands take is an `ObjectRef` (`Pickups::held`; `held_thing()`
for the Prop held), a Prop or a physics brush, and one code path takes both:
`_carry_in_view` (the Props in reach by cell, then the physics brushes in
body order, nearest wins) with the same tests (`disabled`, `carry_enabled`,
`collect_collected`, `_too_heavy`, `carry_reach`, the 0.86 view cone) at the
brush body's origin; `_too_heavy` and `throw_speed` read the brush body's
mass (volume times density, as registered: `soma.mass`, not worked out
again); a brush is always held as a body (`_holds`: its `BrushBody` has
physics on) through `Soma.hold` with `carry_distance` past its half-width,
slips at `HOLD_BREAK`, shows "[RMB] Drop", lowers the weapon, is thrown by
a click (`PlaySession::click` queues while any body is held) and put down by
use (`_let_go`: no faster than `DROP_SPEED`, then `drop_velocity` upward);
its body drops with its `drop_angular_velocity` spin
(`brush_bodies::body_of`). `PropPhysics::row_of_brush` / `row_of_body`.

Prop-only, and why: the I/O outputs `OnCarried` / `OnDropped` (a physics
brush has no I/O tab or outputs); a billboard's locked facing and a model's
carried turn (`_carry_sprite_yaw`, `_turn_with_player`: a body held as one
turns with the hold); carrying through a portal: brush bodies do not go
through portals yet (the portals' body world is keyed by thing), so the
hands do not reach through a portal with a brush and a player who goes
through one holding a brush lets go of it (`carry_held_through`); the
non-physics carry and fall (`put_down`, `_update_falling`): a brush body is
never carried kinematic.

Editor: the brush Physics tab ends with an Interaction heading, Carryable
(the prop_physics's box, its tip) and the five settings a prop_physics's
Advanced tab lists, labelled as those rows are (`forms::BRUSH_CARRY`).

Proof: `pickups::tests::a_carryable_physics_brush_is_carried_and_thrown_as_a_prop_physics`
(a 2 kg brush taken with use, held by Soma, "[RMB] Drop", thrown by a click
at `throw_speed(2 kg)` = 700 along the view; thrown the same way as a solid
20 kg drum it comes down 275 units out, the drum 124),
`a_brush_not_carryable_or_too_heavy_is_not_picked_up` (unticked, no key,
200 kg and 250 kg not taken, 199 kg taken), `a_held_brush_is_put_down_with_use`
(no faster than `DROP_SPEED`, `drop_velocity` added, falls to the floor, taken
again), `brush_bodies::tests::a_brush_drops_with_its_drop_spin`,
`brush_body::tests::make_and_unmake_round_trip`, and fio-app
`forms::tests::a_physics_brush_shows_the_carry_controls_of_a_prop_physics`
(the keys, labels and defaults of a prop_physics's Carryable and Advanced
rows). The fixtures are unchanged (none of their brushes is carryable).

## F5's serial stages and Stop (2026-12-21)

Handoff candidate 1. Streaming's start, the entity index, the scenery stage
and the grid's reading of what streaming parked now read each record on every
core and merge in row order; `.fiopak` indexes are shared by the process; Stop
moves records back instead of copying them. Office_1970s warm F5 175 -> 119 ms
and Stop 91 -> 47 ms (4 threads, quickest of three runs). What Play does is
unchanged. Design, tests and tables: THREADING.md, "Done: F5's serial stages,
and Stop". New tests:
`streaming::tests::start_writes_all_at_once_what_python_writes_one_by_one`,
`writes::record_against_tests::restored_records_are_those_copied_key_by_key`,
`assets::tests::archive_indexes_are_shared_until_the_file_changes`.
`load_cost play_big_map` prints Stop's median too. Checked: 1436 tests with
portable maths, the 10 differential tests with platform libm, and
the app in Play for 40 frames on BigWorld_streaming_test and Lift_1970s_Test: the
3D view is pixel-identical to the previous commit's build.

## Soma on several cores (2026-12-21)

Handoff candidate 2. A broad phase that does not slow down in piles (same
pairs, same order), fewer axes for pairs that are apart, and constants no
longer worked out per contact; then, from 500 awake bodies, the pairs, world
contacts and solver passes shared with one helper core that stays awake for
the step (`fio_par::team`); below that, one core (owner's choice). Poses and
contacts are the bits they were, on any number of cores. Design, thresholds and timings: THREADING.md, "Done:
Soma on several cores". New tests: `fio-physics/tests/soma_threads.rs` (2)
and three in `fio-par`. `soma_cost` takes `FIO_PROPS` and `FIO_TICKS`, and
prints wall time where a stage runs on several cores. Checked: 1441 tests
with portable maths, and the 10 differential tests with platform libm.

## The Debug Console: buttons, links, filters, commands (2026-12-21)

**Shown** (`console_text.rs`, `console_ui.rs`): each message is laid out once
and only those in sight are drawn. Toasts fade into the console after they
have been read and rise under the pointer; the pointed-at card has a close
button, an error a copy button. The names of entities the map wires together,
and web addresses, are links; an entity's filters the log by it. The green
button opens the column of things to hide; Filter Empty hides the lines about
0 connections. An idle window wakes for the next step of a fade and otherwise
sleeps. What makes cards now: missing files, bodies given the standard mass,
a renderer taking over, a frame that failed (the one error card so far, so
the one with a copy button).

**Commands** (`console_tools.rs`): the list was worked out by comparing the
registered names: Python has 141, Rust had 110 of them (HANDOFF said 51 were
missing; it was 31, by 21 handlers). 12 names were added:

* `missing [clear]` (`missing.rs`): the texture, model and sound loaders and
  the sprites note a file where they already found it absent; the app adds
  who names it. The first report is a warning toast, a repeat a count.
* `bind` (`key_bindings.rs`): Qt's key names (checked against `QKeySequence`),
  Python's `[KeyBindings]` format, its dialog and its question before
  replacing. Fio's own keys come first.
* `pos`, `r_presentation` (`present_stats.rs`), `r_vsync`, `r_waterquality`,
  `reflections`.
* `sg`, `hitboxes`, `debugsounds` (`debug_draw.rs`, `passes/debug_draw.rs`):
  nothing is built, uploaded or drawn while all three are off.

`pick` takes kill, unkill, open, close, fire, freeze and unfreeze; they happen
when the console closes. Esc in the console now closes it as the console key
does, instead of dropping the pick. A frozen Prop is out of the hands' reach
(`Pickups::frozen`).

The 19 names left need parts Rust Fio does not have. They say so, with the
reason, from one table (`console::UNAVAILABLE`) that a test holds against
Python's list. PARITY.md lists them and every deviation.

Found on the way: egui's textures were destroyed before the frame that still
drew them was submitted, so Exit to Editor from the pause menu lost a frame
("A render frame failed"). They are freed after the submit now (`gfx.rs`).
Of the shipped maps only Portal_Test names a file that is not there
(`door012.png`), and `missing` says so.

Tests: the whole workspace 1466 passed, 0 failed (21 ignored); the Python
differential 10 passed, 0 failed.

## 2026-12-21: savegames

A running Play is saved to a `.fiosave` and brought back: `save`, `load`,
`quicksave`, `quickload` (and `savegame`, `loadgame`, `qs`, `ql`), and the
pause menu's Save Game and Load Game slots. Full, delta and both; versions 1
to 3; exact, related and incompatible base maps with Python's question. What
is not kept and every deviation: PARITY.md, "Savegames in detail".

**How it is split.** `PlaySession::capture_save` makes the whole document on
the World's thread, between ticks. `fio_format::savegame::with_mode` makes a
delta of it, `write` replaces the file atomically. `read` and `plan` check a
file and decide what of it to restore before anything is touched;
`restore_save` applies it, through the session's write log, so Stop still
gives the authored map back. The app (`savegame_ui.rs`) runs all but the
capture and the restore on a thread of its own. Measured in release:

| Map | Capture | Write (aside) | Read (aside) | Restore |
| --- | --- | --- | --- | --- |
| Office_1970s (the largest) | 29 ms | 242 ms | 329 ms | 149 ms |
| BigWorld_streaming_test | 3 ms | 30 ms | 24 ms | 10 ms |
| Email_Terminals_Test | 1 ms | 6 ms | 5 ms | 2 ms |

**Against Python** (15 maps, `emit_savegame_fixtures.py`): Rust's save after
151 ticks is Python's, value for value; Rust loads Python's save and Python
loads Rust's, and the 120 ticks after each agree (two maps are compared for
less: PARITY.md). What Python does not keep but Rust can is in
`runtime.rust`, which Python ignores.

**In the app**, driven by xdotool: saved to Slot 1 in Office_Floor, walked
off, loaded; the view is the same but for the spinning pickup. Python's
`savegame.read` accepts that file. The Windows build was type-checked, not
run (`local_time.rs` asks each system for the local time).

Not done: Big World's per-cell saves (refused with a message).

Tests: the whole workspace 1494 passed, 0 failed (22 ignored); the Python
differential, now with `savegame`, 22 passed, 0 failed.

## Terrain drawn in both renderers (2026-12-21)

The map's terrains are drawn in Classic and Advanced, in the editor's 3D view
and in Play. The Terrain Editor is not part of this.

**Data** (`fio-sim/src/terrain/`, no GPU): `look` (style, biome colours,
layers, grass settings), `mesh` (a chunk's bordered height grid, the Blocks
look's columns, which edges have walls), `grass`, `paint`, `frame` (ranges,
walls, the weld's looks) and `table` (which chunks exist, at what detail, what
is due, what an edit makes stale). All read collision's one height function.
`Ground::adopt` compares the terrains it is given with those it holds: a
sculpted cell marks the chunks whose samples can read it, a painted tile that
tile's grass, a look only the shader reads marks nothing.

**View** (`fio-app/src/terrain.rs`): chunks are built by a worker on the
background pool, nearest and in sight first; a scripted run builds in place,
so its frames repeat. The editor and Play share one parsed `TerrainSet`; F5
and Stop build and upload nothing (`fio-app/tests/terrain.rs`).

**Pass** (`passes/terrain.rs`, `terrain.wgsl`): grids are drawn indexed from a
height buffer, normals and colours worked out in the shader as Python does.
The same groups 0 and 1 as every surface give it lamps, volumes, sun, fog,
cookies and shadows; it is an opaque surface to water, reflections, occlusion
and portal views. Filter > Terrain hides it, and Debug Tables lists its chunks.

**Compared with Python**, 960x540, mean absolute difference of 255 (Python's
FPS box and entity icons included, its ground grid left out):

| Map | Classic | Advanced |
|---|---|---|
| Terrain_Test_medium (Blocks) | 0.22 | 0.81 |
| Terrain_Test_medium2 (sharp) | 0.29 | 0.93 |
| Topdown_example | 0.34 | 2.50 (walls, see below) |
| BigWorld_streaming_test (filled) | 0.56 | 0.85 |
| Terrain_Test_small2 (paint, grass) | 3.0 | 3.5 |
| three welded terrains (scratch map) | 0.80 | not measured |

What is left on small2 is grass: it sways by the clock, so no two captures
hold the same blades. Scratch maps with a shadowed lamp, a sun with a brush's
shadow, and a cookie gave the same shadows and patches. Advanced's walls are
brighter than Python's because Python forgets to convert them
(`HDTerrainGL` has no `_ensure_skirt_program`); here they match Classic's.
Python draws no terrain through portals; Rust does.

**Maps without terrain**: every shipped one, in both renderers, drawn by this
build and by 3f832228 with `--frames 6 --view-shot`: 63 of 64 pictures the
same byte for byte. Blood_Decal_Demo in Advanced differed that once; repeated,
both builds mostly give the same picture and each now and then another
(3f832228 against itself too, up to 10 levels), so it is that map's timing.

**Fixtures**: `emit_terrain_mesh_fixtures.py` writes `terrain/mesh.json`;
`fio-diff/tests/terrain_mesh.rs` holds grids, Blocks, blades, walls, welds,
gradients and the build queue to it, and the Rust side to itself (1 and 4
threads equal; an edit rebuilds its chunks, to what a fresh build gives; the
same terrain again builds nothing; a build overtaken by an edit is dropped).

**Times** (release, 4 cores, best of 5):
`terrain_mesh build_times -- --ignored --nocapture`. Topdown_example, the
largest shipped (121 chunks): 94 ms on 1 thread, 46 ms on 4. Terrain_Test_small2
with its grass 50 and 26 ms. F5 is as it was
(1.4 ms on Topdown_example): the parsed terrain is shared, the chunks are the
view's.

**Capturing Python**: `capture_view.py` takes `--camera x,y,z,yaw,pitch` and
`--no-grid`. PyQt5 under xvfb needs libxcb-icccm4, -image0, -keysyms1,
-render-util0, -xinerama0, -xkb1 and libxkbcommon-x11-0. Advanced's exposure
eases by the clock, at 3 frames a second here: use `--settle 45` or more.
fio-app's `--bench` grain follows the wall clock; compare builds with
`--frames N --view-shot`.

Tests: 1484 passed, 0 failed, 22 ignored (1471 before); platform-libm 10 passed.

## Cull Dist, and fog volumes in two looks (2026-12-22)

By the owner's word:

* **Cull Dist** on the bottom bar works, live, and is the console's
  `r_viewdistance`. It is a true distance: nothing is drawn past it, at any
  angle, in the editor or in Play. Brush chunks (`cull.rs`, in the compute
  pass), models (`near_runs`) and terrain chunks wholly past it are skipped;
  what straddles it is cut per pixel (`beyond` in the 3D shader). The distance
  fog is opaque at 92% of it. Big World's activation radius is a `limit` on it
  while Play runs, so the fog hides where the loaded cells end.
* The bottom bar's **Fog box, `r_fogvolumetric` and the level-wide field are
  gone** (`fog_field.rs`, `passes/volumetric_fog.rs`). `r_distancefog` stays.
* **Fog brushes are drawn** (they were not), after the glass, in the look
  their Appearance names. **Standard is Quake 3's fog**, not Python's haze.
  Python's was ported first and matched its captures (mean difference 0.7 to
  2.1 on Fog_Test, _SHOWCASE and Projector_Test, both renderers), then
  replaced. **Volumetric** marches the same volume with drifting patches and
  the lamps' glow. Existing maps are Standard: Projector_Test's beams are now
  flat and clean-edged.
* **Opaque Distance** (`fog_distance`) is Quake 3's fog distance in world
  units; 0 takes it from Density and the brush's size. For a brush round a
  whole level set it: it does not change with the size.
* A **whole level in one brush**: the lamps' bake covers at most 4096 x 1024 x
  4096 about the camera, in cells of 64, moved in steps of 256, the glow
  fading over the last 384. The same lamp, in fog of the same Opaque
  Distance, glows alike in a 640-unit and an 8000-unit brush. Tall volumes
  hardly thin with height.

With a sky panorama the last strip before the cull distance is fog-coloured
against the sky, as in Python. Seen on a software GPU only; frame times on a
real one are not measured. Office_1970s with fog round all of it was too slow
to capture here.

Advanced first scattered the lamps' scene light, which crushed their glow
beside Classic's; at the owner's word both renderers now light the fog the
same way, in display colours, and Advanced turns the sum into scene light.

## 2026-12-22: Big World streams from the disk, and saves per cell

**Per-cell saves** both ways with Python; **disk streaming on by default** in
Play. What leaves memory, what stays and every deviation: PARITY.md, "Disk
streaming in detail" and "Savegames in detail".

**How.** `streaming/paging.rs` decides what may go and when it must be back;
`streaming/page_store.rs` keeps it: a thread (`fio-paging`) and one file in the
user's cache folder (`user_paths::user_cache_dir`; `~/.cache/Fio`), unlinked as
soon as it is open (deleted on close on Windows), checksummed, compacted when
mostly dead. Rows, handles and order never change, so `World` gained
`page_out_*` / `page_in_*` and `is_away(row)`: a debug build stops at any write
to, or whole-map read of, a record that is away. After a tick, up to 512
parked objects go; reading is asked for 512 units ahead of the largest radius,
and a second ahead along a fast player's way; the places a player may be put
(a respawn, a portal's far side, a teleport trigger's node) are read ahead too
(`Paging::know`). `Paging::bring` waits if an
object is needed before it has come, so the disk's speed can cost time but
never change a result. Code that reads records outside the tick calls
`App::whole_world` (console commands, edits in Play, picking, the export) or
`PlaySession::changes_here` (a save).

If no file can be made, or the disk fills, the world is kept in memory and the
console says so once.

**Measured** (`fio-diff/examples/world_memory.rs`, release, 4 shared cores;
memory mode / disk): the tour is 1,200 units a second over a square of up to
10,000 units a side.

| | BigWorld_streaming_test (3.6k brushes) | Office_1970s (9.4k, 10k things) | generated (101k brushes, 6k things) |
| --- | --- | --- | --- |
| Heap in Play | 11.6 / 7.5 MB | 123 / 116 MB | 299 / 157 MB |
| Process (RSS) in Play | 27 / 34 MB | 247 / 171-261 MB | 547 / 254-290 MB |
| F5, added by disk streaming | 0.8 ms | 12 ms | 13 ms of about 530 |
| Crossing a cell, mean | 0.39 / 0.44 ms | 3.3 / 4.3 ms | 1.1 / 1.4 ms |
| Crossing a cell, worst | 1.9 / 0.8 ms | 10.9 / 16.5 ms | 3.5 / 6.5 ms |
| Tick, worst on the tour | 3.1 / 1.6 ms | 20 / 18 ms | 7.3 / 7.7 ms |
| Save, Play held | 14 / 3 ms | 115 / 122 ms | 338 / 55 ms |
| Load | 14 / 22 ms | 295 / 211 ms | 628 / 785 ms |
| Stop | 6 / 16 ms | 77 / 80 ms | 153 / 404 ms |

No crossing waited for the disk. The gain is on big worlds of plain brushes; on
a small map it is a few megabytes, and none of it reaches the system; Office's
weight is props, which stay. Freed memory is handed back to Linux
once (`malloc_trim`) when paging has been quiet for half a second: on the
101k map one tick of 22-33 ms about four seconds into Play. A console command
that may name anything brings the whole world back for a moment.

Tests: the whole workspace 1513 passed, 0 failed (23 ignored); the
Python differential 26 passed, 0 failed.

Merged with the terrain and the fog: 1528 passed, 0 failed; the Python
differential passes.

## No seams in terrain (2026-12-22)

By the owner's word; Python shows all of these.

* A biome's colours were spread over each chunk's own lowest and highest
  ground, so neighbours differed along their border (BigWorld_streaming_test).
  They now go by the whole terrain's range, as textures and palettes did, and
  untextured grass with them. A map in biome colours looks a little different
  from Python's: colours follow true height.
* Python darkens a chunk's triangles by their row, up to 10 levels of 255,
  starting again at the next chunk. Now an even tone.
* Chunks at different details (past 4608 units) left pinholes along their
  border. Each now draws that side through the points both have
  (`side_step`, `grid_point`). Seen with the detail distances shortened for a
  test: 10 background pixels before, none after.

The figures against Python under "Terrain drawn in both renderers" are from
before this; maps in biome colours differ more now, on purpose.

Tests: 1529 passed, 0 failed.

## Third Person and Overhead cameras (2026-12-22)

By the owner's word: a Third Person camera beside the existing two. Rust had
only First Person (the Cam box was a dead label), so Overhead was ported with it.
What each does and how it differs: PARITY.md, "Play's cameras".

The view is worked out once a frame (`PlaySession::place_camera`), with the
World home and before the scene is brought up to date; drawing, sprites' views,
terrain detail and GUI screens go by it (`PlaySession::view`). The simulation
reads one thing from it: Overhead's level aim (`Player::aim_level`).

Seen in the app: Third Person in Classic (Terrain_Test_small2, Office_1970s) and
Advanced (Topdown_example), Overhead in Classic (Topdown_example's own `cam
topdown`). Not checked against captures of Python's Overhead.

The soldiers walk (PARITY.md, "Walking soldiers"): the player in Third Person
and the `human` monsters. `--film FILE` and `--turn N` (`main.rs`) are how the
video of it was made.

Tests: the cameras 1537 passed, 0 failed.

## Portals for monsters and physics brushes, cutscene fights (2026-12-22)

* **Monsters through portals** (`fio-ai::{portal_sight, portals}`): they see,
  aim, shoot (both legs of the shot tested), chase, are knocked and patrol
  through open pairs as `engine/monster_ai.py` does. `Portals::update_sight`
  gives the AI its table when a pair changes; a map with no open pair does
  nothing. Counted by monster x open pair, as Python.
* **Physics brushes through portals**: a body is an `ObjectRef` everywhere the
  portals and the physics plugin events name one. Until now `physics.rest`,
  `landed`, `contact` and `toppled` named no entity for a brush, and
  `crossed_cell` left brushes out.
* **A held body was left behind a portal** when the player walked through: the
  body leads the hands by up to a step, and Python's test (its centre still in
  front of the plane) had already failed. It is taken until it is wholly
  behind. The same rule in Python has not been changed.
* **Cutscenes**: `fight` events and actors spawned from their definition.
* **Crossfire, flyers, knockback**: traced, no difference found.

Fixtures: `monster_play` (12 maps, `emit_monster_play_fixtures.py`, cutscene
files in `tests/diff/cutscenes/`) and the scene `soma_portal_brushes`. Not looked at
in the app: simulation only.

Tests: fio-ai, fio-sim, fio-world, fio-math, fio-diff and fio-app 721 passed,
0 failed, 24 ignored; the platform-libm run 28 passed, 0 failed.

## Mirrors, and monsters from above (2026-12-22)

`tools/mirror.jpg` on a face makes it a mirror, with a Fade Distance (PARITY.md,
"Mirrors"). Seen in both renderers, with two mirrors facing each other. In
Overhead the monsters have pictures from above, and soldiers walk as they shoot
(PARITY.md, "Monsters from above", "Walking soldiers").

Tests: 1,568 passed, 0 failed, with the portals, the blood and the Surface Inspector merged.

## Blood round corners, too big for a portal (2026-12-22)

Blood folds where a wall meets the floor (PARITY.md, "Blood round corners"),
seen in both renderers. What is held that does not fit a portal holds the
player back (PARITY.md, "Too big for a portal").

## Surface Inspector, Decal tool, placed decals (2026-12-22)

What works, differs and is missing: PARITY.md, "Face texture / surface
inspector, decals".

`Command::Burst { run, label, commands }` is how a run of edits is one undo
step: bursts with the same `run`, one after another, join. `surface_inspector_ui::Run`
hands the numbers out (a new one after a pause, or for each drag).

Found on the way: a texture put on one face stripped the brush's colour, door
and trigger settings, whatever the texture was (`asset_browser::with_texture`).
Only a brush now clip or nodraw on every face loses them, as in Python.

Checked in the app (Classic): a face textured, moved, scaled and turned; a decal
placed on a floor, resized by a handle, dragged onto a wall; each undone.
Placed decals looked at in both renderers in `_SHOWCASE`, `Wet_Decal_Test` and
`Elevator_Test`; no comparison with captures of Python.

Tests: fio-editor and fio-app 381 passed, 0 failed, 4 ignored; fio-diff `editor_commands`
2 passed, `groups` 2 passed and 2 ignored (they need `platform-libm`); fio-math
`portable_calls` passed. The other crates were not run.

## The GUI Editor, and split-flap boards that turn (2026-12-22)

What works and how it differs: PARITY.md, "GUI editor" and "GUI screens".

* `fio-sim::gui_edit` holds the design and every edit, without a window; the
  oracle test drives it through the steps Python's window was put through.
* Edits reach the level as `Command::EditGui`. One drag, or one run of typing
  or nudging, carries a `burst` number and folds into a single undo step.
* `gui_canvas::CanvasBaker` draws the canvas on its own thread, the newest
  design first, with Play's `gui_bake::Baker`.
* `--gui-editor FACE[:ELEMENT]` opens it on `--select-brush` / `--select-thing`.
* A turning board is baked again each frame, so the baker keeps its flaps and
  copies opaque rows: 2.3 to 3.9 ms a bake for splitflap_test's 1600x600 board
  once its flaps are held (optimised build, one machine, few runs); about
  7 ms before the row copies. While flaps are first met, up to 21 ms.

Found by hand: a plain click on an element off the grid used to snap it; only a
mouse that moves does now, as in Python.

## The Terrain Editor (2026-12-22)

Tools > Terrain Generator…, the toolbar's Procedural Tools, or a terrain's row
in the hierarchy. What it does, how it differs from Python and what is missing:
PARITY.md, "Terrain editor".

* What an edit makes of a terrain's saved record is `fio-sim::terrain::edit`,
  `sculpt` and `stamps`: equal to Python's bit for bit
  (`emit_terrain_edit_fixtures.py`, `terrain_edit`).
* A stroke changes the drawn ground only (`Terrain::touch`); on release it
  becomes the map's as one undo step, kept as the difference of the level value
  (`fio-editor::level_delta`), not as copies of the terrain.
* The ground chunks a stroke touches are rebuilt in the frame that moved it, all
  of them together, so that no chunk is a step ahead of its neighbour (a seam).
  Grass follows from the worker. A stroke leaves the same floats as a fresh
  build, on one core or four (`terrain_mesh`).
* Release build, 4 cores, Terrain_Test_small2: a frame of a stroke 4.0 ms in the
  middle and 8.2 ms at worst for 4 builds, ground and grass (`stroke_times`).
  Without the upload and the drawing.

Seen in the app (Classic only, software renderer): sculpt and paint strokes,
undo and redo, moving and nudging a stamp, a heightmap, a terrain beside,
Convert To > Terrain, Play. Not tried in the app: stamp import and export,
smooth, flatten and lower, Advanced.

Tests (`fio-sim`, `fio-editor`, `fio-app`, `fio-diff`, `fio-math`): 736 passed,
0 failed, 24 ignored.

## Logic Graph, Logic Wizard and Cutscene Wizard (2026-12-22)

Tools > Logic Graph… (Ctrl+L) and Logic Wizard… (Ctrl+Shift+W), and the
graph's own Wizard… button. What differs from Python: PARITY.md, "Logic graph,
logic wizard" and "Cutscene wizard".

The graph's model (`logic_graph.rs`) has no window in it and is compared with
Python's scene step by step. A node is its entity's UUID; a connection it
cannot draw is kept and written back by Apply untouched, as is the record of
one it draws and nobody edits. Apply is one undo step.

The wizard holds what it makes until its last page (`Command::AddRecords`),
so Cancel leaves the map alone and one undo takes all of it back.

The interface font falls back to the console's for arrows and marks it has
not got.

Tools > Cutscenes... (Ctrl+Shift+C, and the strip's camera button) opens the
Cutscene Wizard. Its actors are ordinary entities marked
`_cutscene_temporary`: `Editor::level_data` leaves them out, and
`Editor::remove_temporary` takes them out of the map and rewrites the undo and
redo steps as if they had never been. The preview writes poses with
`Editor::show_thing`, which logs nothing, and `App::stop_cutscene_preview`
puts the records and the camera back; it runs before any menu command, so a
save never catches a pose.

Play spawns a cutscene's own actors and runs its fights (see "Portals for
monsters and physics brushes, cutscene fights"). Still to do in Play:
on-screen images.

## GUI keys, window places, Verhoeven (2026-12-22)

A GUI face can need a key; tool windows open beside the 3D view; gore level 3
throws blood everywhere (all three in PARITY.md, at the end). Marks upon marks
no longer go black.

Tests: 1,617 passed, 0 failed, with the GUI Editor, the Terrain Editor, the Logic
Graph and the wizards merged.

## Levels, lights and the hierarchy tree (2026-12-22)

The generator's window and level changes (`procedural_ui.rs`,
`level_change.rs`); the hierarchy as a tree; tags in the 2D views; lights of
glowing brushes and screens (`aux_lights.rs`, measured on a thread of their
own); lights coloured by a texture in Play.
Fixtures: `tests/diff/fixtures/{aux_lights,texture_light,editor_windows}`.

## 2026-12-22: the last port branches are in

The Plugins menu, Tidy in Play, Inspect, `pick`'s wires; GUI elements that
move in Play, Big World's comings and goings, clipped Mesh brushes; depth
worked out from the eye in every 3D pass, lamp shadows on maps with Effects,
Advanced's sky light that follows the view. Whole workspace: 167 test
programs, 1815 tests, none failing (Ubuntu, 4 cores). Left: see HANDOFF.md
"Next candidates" and the "partial" rows of PARITY.md; frame times are to be
measured on a real GPU.

## The toolbar in groups, the 3D view's strip (2026-12-22)

Six coloured groups, with Rotate 90°, Drop to Floor, Merge, Snap and Isolate
(`toolbar.rs`, `tool_icons.rs`, `fio-editor::arrange`, tests
`fio-editor/tests/arrange.rs`); the tool's own buttons along the top of the 3D
view (`view_strip.rs`); Play fills the bottom bar. What is hidden no longer
leaves its icon in the 3D view (`tests/scene.rs`).

## Wires that reach any object (Rust-only, 2026-12-23)

`fio-sim::live_values` answers LogicState's live keys; the collision grid is in
`io_host::{Host, Parts}` for it. `fio-ai::patrol::walk_as_told` walks a monster
to its `walk_to`. The words `!activator` and `!player` are
`fio_logic::{ACTIVATOR_TOKEN, PLAYER_TOKEN, player_word}`. What each does:
PARITY.md, the section of the same name. Tests: `live_values.rs` and
`fio-app/src/console_tests.rs` (`setprop_takes_a_uuid_and_keeps_numbers`,
`setpos_moves_any_entity`, `walkto_sends_a_monster`,
`a_maps_command_knows_who_set_it_off`, and those of `give`, `take`,
`hurt`, `angle`, `push`, `respawn`, `clone`, `speed`, `sound`, `pause` and `each`: `console_each.rs`). A hand-written test map must give each
object's `type` in its `properties` too: I/O goes by that one.

## The pinned console (2026-12-23)

The owner chose the layout from mockups: under the game. `Docks::play_split` divides Play's window (`[Layout] console_pinned`,
`console_height`) and `App::pinned_console` draws the Properties and Console tabs there. `console_overlay` means "the console
has the keyboard", pinned or not. The property page is disabled in Play and reads the live values each frame; it fetches the
world home first (`sim_home`), so with Properties on show a tick is waited for, not drawn beside. Tests:
`main_window_tests.rs` (`a_pinned_console_stays_in_view_in_play`, `the_pinned_panel_shows_a_logicstates_live_values`). Split
screen with it pinned was looked at.

**The player's back (owner, 2026-12-23):** a player who looks like the Default human wears no backpack; the monster keeps his.
`Look::picture` asks for `human/no_pack/...` in views 4 to 6, read from `human/custom/no_pack` (`monster_looks.rs`).

**White characters (owner, 2026-12-26):** `human/hazmat/white` and `flying/white` are marked for a colour by alpha 254, as `human/custom` is;
the flyer's paler lips by 253 down to 246, each step a tenth less of the colour (`monster_looks::marks_of`). `flying/` and
`flying/variant1/` are still the names the renderer asks for; their files are Python's and not read here.

**Menu tabs (owner, 2026-12-26):** gone since 2026-12-30: see "Escape and a game's own menu".

**The Default human's pictures (owner, 2026-12-23):** in `human/custom`: the hood (`helmet_variant2`) redrawn as part of the suit,
in the body's pixels; gloves to the forearm and clean arms, made again from the Brute's; no white rim on the muzzle flash; the
player's back (`no_pack`) without the blotches. The overhead pictures are as they were. The Brute (when he is given
it) and Hazmat have the same hood in their own cloth, and Hazmat whole gloves.

**Panels in windows of their own (owner, 2026-12-23):** `fio-app::panel_windows`. Each is a viewport of the one egui context and a
surface of the one renderer, drawn after Fio's window with every frame, without waiting for its own screen. Each window takes its
own changes to the letters' picture in turn, since egui may draw it anew between two of them; the console's kept words are laid
out again then (`LogCache::watch_letters`; they could show wrong letters before, in one window too). Tried on X11 only, with
openbox: out, back in, Shift to dock, restart, Play, the 3D view's look. On Wayland the desktop moves the window, so dropping it
back in is by its Dock button. The title keeps the map's name in Play. Hazmat's hood cannot be taken off.

## Terrains on top of others, and solid walls (2026-12-23)

`fio-sim::terrain::stack`: the walls of every solid terrain with drawn strata (or on top of another) as `Side`s, asked by the
player, props, monsters' steps and shots through `fio_physics::Terrain`'s `side_at` / `side_met`. Tests:
`fio-diff/tests/terrain_stack.rs`, a player walked with W: stopped at both cliffs, through them when the terrain isn't solid,
off an edge and down, and from the lower foot to the upper top by ramp brushes and by Subtract's steps, in blocks and smooth,
on `maps/Terrain_Stacked_Test.json` too. Not done: the navigation mesh doesn't know that smooth walls lean out past the edge;
the sides of a hole cut *within* a terrain are still ground, so a player is lifted up them, as in Python.

**Terrain's vertices, edges and faces, and heightmap export (owner, 2026-12-23).** `fio-sim::terrain::parts` (a grid of points no
finer than a block or a 48th of a chunk; what is written is sculpt) and `fio-app::terrain_parts` (3D, Front and Side drag; Top
chooses). Only the selection matters, not whether the Terrain Editor is open. `terrain::export::height_image`: a pixel for each
sculpt cell, 4097 a side at most; loaded again with Replace and the Strength told, it is the same ground
(`an_exported_heightmap_loads_as_the_same_ground`). Both tried on screen, smooth and in blocks.

Tests that compare play with Python (`rigid_world`, `savegame`) switch strata walls off (`terrain::stack::open_edges`), which
Python has not: the player of `Topdown_example` walks off its edge and now slides down the leaning cliff.

## The 1970s in one pack (owner, 2026-12-23)

`assets/theme_1970s.fiopak`, made by `fio-rs/tools/make_theme_pack.py FOLDER OUT`. GitHub refuses a file of 100 MiB, so pictures
are packed again without loss, relief maps rounded, and the rest deflated with zopfli. To change it, unzip it, edit, run the tool.
Tests and tools that name `maps/Office_1970s.json` and the like read it through `fio_format::pack_maps`; do the same for new
ones, never `std::fs`. Without the pack those tests fail, Fio does not (`files_tests.rs`, `a_theme_packs_maps_come_and_go_with_it`).
Python's fixture emitters (`diff/python`) need the maps as files: unzip `maps/` first. The owner kept out of it: `models_plants`,
the white and orange chairs, the filing cabinet, the desk and the rest of `models_office`.

## Data layout, and monsters by tier (2026-12-24)

`DATA_LAYOUT.md` is the audit: what each store holds, who reads it, what was changed and what was turned down, and what is left in
order of worth. Its rule is Fio's own: do less work, rather than the same work faster. Figures: `PERFORMANCE.md`, "Kept changes".

**Monsters by tier (owner):** `fio-ai::pace`. Parked monsters are not read, active ones step every second AI step and distant ones
every sixth, with the time they are owed (`PARITY.md`, "Monsters by tier"). `strides` says how much time a row's last step
covered. Tests: in
`pace.rs`, and `fio-sim/tests/monster_pace.rs` (walkers of each tier get equally far). With every tier's step set to one, play is
the same to the last bit as with the parked ones read (3 scripts, 1 and 8 workers).

**Counted in steps:** what the AI counts in steps (how long it is stuck, how
long it goes round) counts a long step as the steps it covers (`Pace::steps`),
and the meeting of monsters and bodies asks the table which moved.

**A brush an input hides**, or one that stops being a solid, leaves the collision grid when the tick ends, as in Python; before, it stayed solid to loose bodies until
a thing came or went.

## The monsters' table stands (2026-12-24)

No loop goes over every monster each tick. `fio-ai`: `roll.rs` (who there is, and each record as numbers, by the journal), `crowd.rs`
(who is near, by cells), `pace.rs` (whose step it is, by lists), `rest.rs` (who has nothing to do, and what wakes them), `table.rs` (the
columns, written when a monster changed). `DATA_LAYOUT.md`, "The monsters", has the design, the writers and the loops that remain.

To know when changing the AI:

* Read a monster with `MonsterAi::fact`, not its record; a new property the tick needs goes into `Fact`. Write what `Fact` holds
  through `set_key` and its kind (`wakes`, `dies`, `shoots`, `faces`), or it is read back; a plain write to the World is right too, and dearer.
* `sync` before asking the crowd. `refresh` (which may renumber the rows) only between steps.
* Move a row with `MonsterTable::put`: bodies ask which moved.
* A new reason for a monster to act must reach the ones at rest (`MonsterAi::stir`). `check_rest`, in debug builds, finds one that does not.
* Tests: `standing_tests.rs`, `pace.rs`, `nearest.rs`, `crowd.rs` in `fio-ai`; `fio-sim/tests/monster_rest.rs`; `monster_scale`'s hashes.

**Things come and go (2026-12-24):** the entity table's rows keep their place. One that goes leaves a gap, one that comes takes a
new row after the others, and the gaps are squeezed out when they are many (`DATA_LAYOUT.md`, "Rows that keep their place"). So a
table's row is **not** a row of `world.things`: go from one to the other with `EntityTable::row`, `handle` and `rank`. Only a table
read whole (`begin_frame`, as `PlaySession::publish` does for the debug tables and the oracle) has the World's rows.
**A fault mended on the way:** when a thing went, every walking soldier after it in the map took over another's step (drawn only).

## The System Monitor measures (owner, 2026-12-24)

What each figure is, where it is counted and what it costs: ARCHITECTURE.md, "The figures Fio shows". Every render pass and draw goes
through `fio_app::drawn` (`begin_counted`, `draw_list`, ...); a new one that does not fails `drawn::tests::every_pass_and_draw_is_counted`.
`frame_figures.rs` keeps them by view and reads the culling's answer back; `sysmon.rs` (`Monitor`) says which frame is measured and what
is shown. Tests: `figures_tests.rs` (scenes counted by hand, both renderers, no window), `cull.rs`, `sysmon.rs`, `present_stats.rs`.
Checked besides in Play (Xvfb, lavapipe): passes, draws and triangles against a Vulkan layer that counted the same frames at the driver,
the triangles by its pipeline statistics: 255 measured frames on DevTest, Portal_Test and _SHOWCASE, all equal but for the passes of the first one or two of a run, in which wgpu
clears new textures with passes of its own.

**More of it (owner, 2026-12-24):** lines for Lights and Shadows, Things without the lights, the FPS in one place only, and GPU memory
on Metal (it said "N/A" on an Apple M5: wgpu has no allocator report there). Chosen where it was open: a shadow is a light in view with a
map and an object in its reach, and the sun's are all that its map draws; only Light and LightVolume things are Lights; Apple's memory is
shown without a total, marked "shared". Read safely: `MTLCopyAllDevices`, the device of wgpu's adapter name, `currentAllocatedSize`; no
`unsafe`, no new crate (objc2-metal 0.3.2 was in the lock). It compiles for aarch64-apple-darwin; it has **not been run on a Mac**. To look
at there: the line reads "GPU mem N MB shared" and not "Textures N MB" (then the device was not found, or said 0), N grows with a
larger map or window or in Advanced, and is near what Metal's HUD (`MTL_HUD_ENABLED=1`) says.

## What rests on a mover goes with it (2026-12-24)

A body asleep on a lift was not woken by it and the lift went up through it. `fio_physics::soma::aboard` now asks, before each step of the
bodies, what the movers that moved have on them and against them, and nothing else; `rigid::carry` is their part of the step, `soma::cells`
the grid of the bodies' boxes that finds them. `Soma::board` must be called before every `fixed_step` (`PropPhysics::board` does). What plays
otherwise than in Python, and the two recordings in which bodies ride (`play_inputs`, `io_table`, listed there with where they have to be):
`PARITY.md`, "What rests on a brush that moves goes with it". `Soma::went_with` names the bodies that went with a mover in the last step, for
whoever draws them. Figures and the loops it brought: `DATA_LAYOUT.md`.

## A light's colour fades (owner, 2026-12-24)

`SetColor` on a Light: it shines from the colour it had into the new one over 0.3 seconds (18 ticks), in both renderers.
Only the drawing fades (`fio-sim::colour_fades`, a row for each light on its way; `Scene::place_lights`). Set again on its
way, it goes on from where it has come. On, off and brightness are as they were. Test: `smooth_scene.rs`.

## Radiosity (owner, 2026-12-24)

Console command `radiosity [1|0]`: Advanced's sky light goes on from the surfaces it meets, in their colours, up to 5 times
(`radiosity::BOUNCES`; the number is not to be chosen). Off as Fio starts. The command is never saved (as `reflections`); a map may run it, and what it set goes
with its Play. The primary PlayerStart's `radiosity` (`Scene::sync_radiosity`) has the map loaded
with it on. `fio_app::radiosity`, made with the sky light volume (`hd_env.rs`), read by `bounced` in gfx.rs.

* **Light sent through the volume** along 26 directions, on cells of twice the size: first the sky's (and the sun's on what it
  reaches), then what the surfaces give back, bounce by bounce, at the surfaces only; what they give together goes out once more to
  every cell. It stops when no more of a bounce can be seen.
* **Six ways a cell** in one small texture of its own (`Rg11b10Ufloat`): what falls on a surface facing each. So a box has red on
  the side of a red wall and green on the other. A brush's flat side reads it once a pixel, a slanted or curved one two or three
  times. Its size and its reads are the same however many bounces.
* **What is there stays.** The sky light volume and its light are as before; that lets more grey light into a room than truly gets
  there, so the bounces are added to it with the hue all the true light would have (`shown`).
* **Against the true answer**: `radiosity_truth.rs` follows rays in two scenes of boxes and holds the volume to them. At 15 places
  the hue is off by 5 to 12 %, and the bounces add as much light within a tenth (0.39 for 0.39, 0.64 for 0.65, .. of the sky's).
* **Relative to the sky's light**, so a sky cycle remakes nothing. The sun is held against the sky the exposure goes by.
* **Brushes only** give light back: terrain, models and what moves are lit by it and give none (they are not in the volume). A
  brush's side has the mean colour of the texture most of it has, times its tint. Lamps do not bounce.
* **The window on a large map** moves with the view: of a street grid, one place in a hundred changes by up to 0.03 of the sky's light.

Tests: `radiosity_truth.rs`, `radiosity_tests.rs`, `skylight.rs`. Figures: `PERFORMANCE.md`.

## What a frame looks at (2026-12-24)

`fio-app/src/frame_count_tests.rs` counts every stage of a frame (`fio_prof::tally`), in Play and in the editor with its 2D views, on
`Office_1970s` and on a map with the office twice. What still looks at more on the larger is in its `UNMENDED`, each with a limit and
a reason. The loops that remain, their cost and what would remove them: `DATA_LAYOUT.md`, "Loops that remain in a frame".

A still frame of Play on the office map takes the processor some 390 us where it took 720 (the renderer's recording left out): the GUI
screens' records are opened only when they may be others, and near. In the editor a thing that moves has only itself filed by the
streaming. Pictures are the same (8 maps, both renderers, edited and walked through).

**A deadlock was found on the way** (mended by agent/batch7 as well): a job of the background pool must end by itself, for whoever
waits for the pool runs whatever is queued.

## Advanced graphics settings (owner, 2026-12-24)

Settings > Advanced: the renderer in a dark banner, the rows the tab always had, then Quality (drop-downs, two to a row), Features
(checkboxes, three to a row) and Reset All. A row stands at Automatic, which is what Fio drew before, or at what the
user set, which then counts on every machine; a box shows the value in effect alone, whoever chose it, and a drop-down's list begins with "Automatic". What the renderer in
the banner does not have is not shown and keeps its value. Automatic is Advanced's full quality on every machine; in Classic, Low-power
Mode chooses the lesser ones, and it overrules nothing. Fio switches shadows off nowhere.

`GRAPHICS.md` is the table of all features (those without a row too), what they cost by count and by time, and how a row is added: one
entry in `fio-app/src/graphics.rs`. The values are worked out once for each renderer when the settings are read or change
(`Settings::graphics`); a switch of the renderer takes the other set. `tests/bench/graphics_rows/measure.py` counts passes, textures and
pipelines from outside Fio, and fails if a feature that is off costs any.

**Radiosity** is a checkbox of Features in Advanced, kept as `[Renderer] radiosity`. Never touched, it follows the map's or the
console's; set by hand it wins over the map's, its commands too, and the console's own word counts for the session. **Antialiasing** is a drop-down of Quality, the same key as the console's command. Whether the card can run Advanced is
asked of `renderers::advanced_here`, which has the reason when it cannot.

## Sections (2026-12-24)

Parts of a map that are switched off and on as one (PARITY.md, "Sections"). `fio_sim::sections::Sections` holds each section's box and
members; the World has a second reason to be parked beside the streaming's, in flags of its own, so neither undoes the other's, and a
thing's tier is the streaming's again when it is back. Play and the editor use the same type. A switch looks at that section's members
and at nothing else, a tick at the boxes of the automatic ones only, and a map without sections at none of it
(`fio-sim/tests/no_reaching_back.rs`, `fio-sim/tests/sections.rs`, `fio-world/tests/park_reasons.rs`).

## Portals nobody notices (owner, 2026-12-25)

A pair of portals without a rim joins two places that are far from each other, or on top of one another, as if they
were one (the 1970s office: the hall's stairs and the basement).

* What is live in a Big World is live round where the player would stand on the far side too, of the four nearest open
  portals: the floor is there when they arrive (`portals.rs` `far_sides`, `streaming/play.rs`). A map's own sections
  are the map's: whoever comes through needs a trigger that turns the far side's on.
* The eye is drawn between where it was before the pair and where it is behind it, in the tick that passes through it.
* The lamps seen through a portal are among those a view draws (`light_table.rs`).
* `--path "x,z;x,z,r;..."` with `--path-log FILE`: a player who walks by itself, for proofs like
  `the_drawn_eye_goes_through_a_portal_without_a_jump`.

## A brush that is only seen (2026-12-25)

"Collision" beside "Lock" on a brush's General tab (`no_collision`, as models have it). Off: the player, monsters,
bots, physics objects and shots go through it, and it is not filed for any of them. A mover, a door and a physics brush
have settings of their own. No shipped map had the key on a brush; Python ignored it there.

What the performance audit has to know of 25 December: [ENGINE_CHANGES_2026-12-25.md](ENGINE_CHANGES_2026-12-25.md).

## Streaming and renderer audit on the unfinished office (2026-12-25)

`maps/Office_1970s_unfinished.json` of `agent/audit-everything`. Begun on its earlier file (15,568 brushes) at `b66151d`, carried
over to `6675cab` and its new file (24,702 brushes, 5,233 things), where the figures were taken again, and from there onto
`4.0-RUST-REWRITE` at `e700460`: PERFORMANCE.md, "The unfinished office". Rust only:
PARITY.md, "Streaming and far models".

* **A frame drew 54 million triangles (45 on the earlier file), all but some 2 of them into lamps' shadow maps.** A lamp's map is drawn again whenever a caster in its
  reach moves, with every model in reach, whole. The map has 57 lamps that cast; `Garden_Sun` reaches 5,700 units. Models are now
  drawn with a far shape where they are far off (`passes/models.rs`, `FAR`, `far_of`): from the eye in a view, from the lamp in its
  map. `FIO_FAR_MODELS=0` draws them whole, to compare.
* **A brush the streaming shows or hides is not solved again**: `smooth_brushes::Smooth` keeps the revision it read; a pane's flags
  are looked at before its record; `Solve` keeps the shape its thread solved last, so the four or five things made of one brush in
  a row solve it once; a cache finds a shape by the planes where they lie (`Solver::solve_stored`) and keeps one copy of them.
* **Play's sections ask the session's solver**, which has every brush solved by then, where they solved each again at F5.
* **A light volume is filed by its box**, as a light by its radius (`streaming::light_radius`). What Python recorded of its editor
  (`resident_rows`) keeps Python's filing, and so does a Play held against Python's recordings (`World::light_volumes_as_python`,
  set by `fio_diff::replay`): the traces' ratchet and the portable digests stand as they were, so nothing else here moves the
  simulation.
* The four files of `fio-geometry` that were changed are rustfmt's now, whole: the workflow asks it of every changed file.

Found, not mended (counted on the earlier file): the shader takes 128 lights (96 beside glowing brushes and screens) where 267 to 294
are live round the player, so in the worst direction 9 to 38 lights within the view are dark from 1,300 to 1,900 units out. (A lamp's map drawn
again whole when one caster in it moves: mended, below.) The whole suite at `e700460` in this container (2 cores, Linux), with and without
this work: 11 tests fail either way (`fio-app` `sections::tests::a_frame_looks_at_what_was_edited_alone`, `asset_browser`
`tabs_list_as_python`, `aux_lights` `shipped_maps_are_lit_as_pythons`; `fio-diff` `approach` and two of `disk_streaming`;
`fio-format` `shipped`; `fio-logic` `io_graph`; `fio-math` `powi_is_square_and_multiply` and `portable_calls`; `fio-prof`'s
doc test), and none fails with it that passed without.

## Lamps' shadow maps, drawn in parts (2026-12-25)

What had every map drawn again each frame in the unfinished office, traced: two models of some 2,700 in reach. A physics prop at
rest whose place moved by 0.003 units a tick, and a beacon that turns. Four lamps took them for changes, three of them reaching
5,200 to 5,700 units with maps 3,072 wide. `passes/shadows.rs`, `shadow_maps.rs` (`face_rect`, `face_near`), `passes/models.rs`:

* **A part of a face is drawn again, not the face** (`Stale`, `Part`): where a caster that came, went or moved shows in the map is
  wiped and drawn with what else shows there. More than 8 parts of a face, or more than half of it, are the face.
* **The lamps hear of a model when it has gone further than 0.05 units** (`STILL`), or turned.
* **A face no eye is near enough to see anything by waits** (`face_near`: its pyramid against the view distance round the player's
  eye and the view's own), and is drawn when one is. One never drawn for its light does not wait once it is near.
* **Two whole faces a frame** (`WHOLE_FACES_A_FRAME`) of maps that have been drawn before; the rest the frame after.
* **A model under a texel across in a lamp's map is not drawn into it** (`speck`).
* **A lamp whose light ends more than 512 units from the player has a map half as wide, more than 1,536 a quarter** (`smaller`),
  changing 96 units past a step.

`FIO_SHADOW_WHOLE=1` draws the maps as before (but for `STILL`), to compare. At the office's start and after 90 frames walked the
picture is the same to the byte either way.

Found, not mended: that body is never still (Soma); `Garden_Sun` and its like are point lamps of 5,200 to 5,700 units doing a sun's
work, six faces each; shadows of what stands could be worked out when a map is saved.

## What a pixel pays for, on the owner's Mac (2026-12-25)

Measured on the M5 MacBook Air (2,840 x 1,687 of 3D view), the unfinished office in Play at its start. The program uses 0.44 of
one core in Classic (`--play-audit`): a frame is the graphics chip's work for each pixel, not the processor's. `--bench 20
--bench-rows all` there, Classic 26.7 ms a frame: Render scale 50 % is 9.6 ms; shadows off 13.9 ms; the soft edge's 20 taps
against 4 are 26.7 against 16.9; 8 shadowed lamps against 1 are 26.7 against 17.4; nothing else is over 7 %. Advanced, 31.3 ms:
shadows off 25.1, material maps off 27.4, 4 samples 36.3. Paints a second in Play there were 35.9 before the audit and 48 after
(Classic), 13.1 and 38 (Advanced); those numbers are paced by the ticks and step with V-Sync, so frames are compared off the
screen, one after another (`--bench 60 --bench-size 2840x1687`), old and new turn about.

* **The light grid is sized by where the lights are** (`lightgrid.rs`, `WIDE`): a light that reaches more than 1,024 units from
  its middle does not say how large the grid is. It is listed in the cells it reaches as before, and a fragment beyond the grid
  looks in the cell at its edge, so no pixel changes. 48 cells by 8 layers (32 by 4 before). Six lamps of 2,000 to 9,000 units had
  the office's cells 586 units across and 4,500 high, every floor in one layer; a script over the map's lights put a pixel at
  some 33 lights walked for 10 that reach it. Three pictures the same to the byte. On the Mac, median of 60 frames, three
  turns: Classic 39.6, 42.1, 42.7 ms before and 28.5, 32.0, 34.1 after; Advanced 46.2, 47.1, 47.0 and 38.2, 38.8, 41.4.
  `FIO_LIGHT_GRID=old` is the grid as it was.
* **Classic's soft shadow reads its last twelve taps only where the first eight disagree** (`point_shadow`): the eight are the
  corners of the filter's cube, which the others lie between. Where they do not agree, all twenty and the same sum. Of four
  pictures three are the same to the byte and one differs in 18 pixels of 1,024,000, by 16 of 255 at most. On the Mac, median of
  60 frames, three turns: 37.0, 38.1, 36.6 ms with all twenty and 28.7, 29.2, 28.1 with this; with the grid as it was too, 46.9,
  45.6, 47.9. `FIO_SHADOW_TAPS=all` reads all twenty everywhere.
* **A lamp's shadow is not looked up where the lamp sends no light** (`shade_classic`, `shade_hd`, the models' and the terrain's):
  beside a spot's cone a lamp adds exactly nothing, and its shadow was read all the same, 8 to 20 taps. All eight shadowed lamps at
  the office's start are spots, three of them reaching 5,200 to 5,700 units. The picture is the same to the byte (Classic, three
  views; Advanced, one). On the Mac, median of 60 frames, three turns: Classic 25.1, 25.0, 26.3 ms with the lookups and 20.0,
  21.5, 20.7 without; Advanced 37.0, 37.6, 39.5 and 35.0, 32.1, 33.1. `FIO_SHADOW_UNLIT=1` looks them up as before.
* **What the lamps' shadows cost after these three** (`--bench 40 --bench-rows shadow_edges,shadows_enabled,shadow_lamps,
  shadow_map_size` on the Mac): Classic 14.5 ms a frame, 13.4 with shadows off, 13.9 with one tap, 13.6 with one shadowed lamp;
  Advanced 26.5, and 23.9 with shadows off. A lamp's map size makes no difference to a frame (15.1 at Low and at Very High). So a
  shadow baked into the surfaces, which would stand in for those taps, has 8 % of a Classic frame to win here and 10 % of an
  Advanced one. Making a lamp's map afresh, which a bake of it would cost once: all eight lamps' six faces every frame are 109
  ms a frame against 22 (`FIO_SHADOW_WHOLE=1 FIO_SHADOW_REDRAW=1`), some 11 ms a lamp.
* **A Spotlight is listed in the grid's cells by its cone** (`lightgrid.rs`, `Reach::Cone`, `Shape::cone`), not by the ball round
  it: beside its cone `spot_lit` is exactly zero, and every cell within its radius listed it, so a fragment read its row and worked
  its cone out to add nothing. The cells are found by halving blocks of them until a block is clear of the cone or wholly in it; a
  cell at the grid's edge is also all that lies beyond it, as far as the lamp reaches. The office's 26 Spotlights: 116,443 listings
  in 18,432 cells by their balls, 39,256 by their cones (in Play on the Mac). The picture is the same to the byte (Classic, three
  views; Advanced, one). On the Mac, median of 60 frames, three turns: Classic 19.7, 20.1, 20.3 ms by balls and 16.5, 17.1, 17.3
  by cones; Advanced 82.6, 83.2, 84.3 and 69.3, 69.9, 70.9. A grid costs more to make (1.0 ms against 0.15 on the Mac), so each
  Spotlight's cells are remembered from one grid to the next (`Memory`) while it and the grid's cells stand: a lamp that moves has
  the grid made again in 0.09 ms. `FIO_LIGHT_GRID=round` bins them as before; `FIO_LIGHT_GRID_TELL=1` says what a grid lists.
* **What the lights cost after that** (`FIO_LIGHT_GRID=none`: no cell lists a light, so no light is walked and no shadow read):
  Classic 12.2, 12.4, 12.5 ms against 16.5, 17.1, 17.3, so the lamps and their shadows are 28 % of a Classic frame (39 % by
  balls); Advanced 45.0, 45.5, 45.8 against 69.3, 69.9, 70.9, 35 %. The rest is what a pixel costs with no lamp on it.
* **Two changes of 2026-12-25 cost more than the audit won; both are undone** (found on the Mac: eight commits built and a
  frame of each timed, then the head `609c057b` built with each suspect undone; median of 60 frames, three turns, the office's
  start; `bench-patches/` on the branch `agent/bench-m5` has what was undone):
  * *The relief's finer following* (`46dff9da`, `fio_parallax` and its call in `hd_surface`): Advanced 106.8, 106.2, 106.3 ms a
    frame at the head and 50.6, 50.6, 50.7 with that shader text as it was before. It is not the loop's bound: with 130 put back to
    20 and nothing else, 107.5, 105.2, 104.5. This map has no astroturf, so no surface asked for more than 20 steps; which of the
    other lines it was (`close`, `flattest`, `shift`, the `fine` halving) was not found. Classic has no relief and is the same.
    **Taken out** at the owner's word the same day (below, "A relief as fine as its sidecar asks").
  * *Which lamps get a shadow map* (`cfa35f58`, `shadow_maps.rs` `ShadowLight::apart`: by how far the camera is outside the
    lamp's light, where it was by how far off the lamp is): Classic 37.1, 37.0, 37.1 ms at the head and 18.6, 18.8, 18.6 with the
    choice as it was; Advanced 106 and 82.0, 81.0, 80.1. The office has lamps of 2,000 to 9,000 units of reach, which went
    before every lamp near the player. A frame's quickest was 13 ms either way, so it is likely those lamps' maps drawn again
    most frames and not their lookups; not looked into. **Put back** at the owner's word the same day: the eight nearest the
    camera get a map, as Python's. What it was for comes back with that: a sun far off that lights a whole room loses its map to
    eight lamps nearer by, and shines through the walls.
  * With both undone (and the two below): Advanced 33.8, 35.0, 32.8; Classic 18.8, 18.8, 18.6.
  * No difference: the light table's ranking by how far a light shines (`46dff9da`: 105.9, 109.2, 104.4) and frosted glass
    (`39d7916d`, `34cf9abd`: 107.1, 105.2, 105.2; Classic 36.7, 36.9, 36.9).
  * Spotlights by their balls at that head (`FIO_LIGHT_GRID=round`): Advanced 117.8, 118.6, 117.7; Classic 40.7, 40.4, 40.6.
* **Fewer shadowed lights** (`--bench-rows shadow_lamps,shadows_enabled` on the Mac at `10c6eb19`, with a choice of 6 added on
  the bench's branch only; best of three medians). Nothing moving, so no map drawn again: Classic 12.5 ms with 8, 13.9 with 6,
  12.7 with 4, 12.6 with 1, 12.4 with shadows off (a second go: 12.9, 14.2, 13.2, 12.6, 12.7; a value's goes are up to 16 % apart,
  so these are one number); Advanced 28.3, 28.0, 26.6, 26.7 and 25.4. Every lamp's whole map drawn again every frame, the other
  end (`FIO_SHADOW_WHOLE=1 FIO_SHADOW_REDRAW=1`): Classic 70.8 with 8, 68.8 with 6, 47.7 with 4, 36.3 with 2, 26.9 with 1, 14.3
  off; Advanced 91.9, 84.1, 63.0, 49.3, 42.1 and 28.1. So at the office's start the fifth and sixth nearest lamps are the dear ones
  to draw (some 10 ms each) and the last two cost 1 ms each. Walking, which lies between the two ends, was not timed. The default
  stays 8.
* **One set of shadowed lamps for a whole picture** (`shadow_maps.rs` `pick_by`, `Picked::update_by`; `passes/shadows.rs`
  `draw_maps`; owner 2026-12-25: "stop shadow maps being redrawn"). Each view of a picture picked the eight lamps nearest its own
  camera, so with more than eight lamps that cast (the office: 78) a portal's view took the slots of lamps near where the player
  stands to it, had their maps drawn, and the player's own view took them back and drew its own again: every frame a portal was
  on the screen, standing still. At the office's start two stair portals are, and one slot went to and fro between a lamp of
  5,700 units' reach (a 3,072 map, four faces) and one of 3,000 (six faces). Now the picture has one set: the eight nearest the
  player's eye or where the player stands to what each portal on the screen shows (as the light table ranks them, `through`),
  kept while none of those eyes goes far. A reflection probe's picture, made once, still picks its own; with fewer than eight
  shadowed lights set, the player's alone as before. Standing at the start, the last six of nine frames: 3 to 4 whole faces
  drawn each frame before, none now (`FIO_SHADOW_TELL=1`, which says what touched each lamp's map); on the software renderer
  here a frame's median 2,675 ms before and 1,809 now. A lamp near a portal's far side can now take a
  slot from the eighth nearest the player while that portal is on the screen. `FIO_SHADOW_LAMPS=own` picks as before.
  Test: `one_set_of_lamps_for_all_the_eyes_of_a_picture`.
* **On the Mac** (run `51850738211`, 60 frames, three turns, each pair one after the other; the Mac was in use, and a turn's
  numbers drift, so only neighbours compare). One set of lamps against each view's own, standing at the start: Classic 12.3 and
  16.3 ms, 12.9 and 17.6, 19.6 and 24.1; Advanced 39.2 and 43.3, 39.0 and 37.7, 29.2 and 34.4. No portal views
  (`FIO_PORTAL_VIEWS=0`): Classic the same (12.1, 13.0, 19.2); Advanced 35.3, 31.3, 27.8. View distance 1,536 and 1,024
  (`--console "r_viewdistance N"`): Classic 11.8 and 10.9, 15.3 and 18.7, 16.5 and 17.1 (not told apart); Advanced 36.0 and
  33.0, 31.2 and 26.1, 27.7 and 26.3.
* **What a walk draws again** (`--play-audit 15` with `FIO_SHADOW_TELL=1` on the Mac, tallied by `bench-tools/tally.py` on the
  bench's branch; 803 views in 15 seconds, something of a map drawn again in 719 of them):
  * Three lamps doing a sun's work, each with a 3,072 map and 5,200 to 5,700 units of reach (`Rooms/Garden_Sun`,
    `Long_E_Sun_0`, `Long_W_Sun_0`), had a part of a face drawn again in some 700 views each, because one model moved in their
    light that frame (`models-moved(2)`, 1,999 times). The lamps of 520 to 1,200 units were touched 8 to 23 times each.
  * `Rooms/Garden_Sun` follows the sky's sun (`follows_sun`), which moves it a step of 0.2 degrees 3.5 times a second here:
    each step is another light to its map, and four whole faces of 3,072 were drawn 53 times.
  * Lamps newly picked as the player went: 12 times, 63 whole faces. Brushes that moved: 46 times.
  * The walk's own times do not say what this costs: a paint's median was 13.1 ms with the telling on and 33.6 without, in runs
    minutes apart with the same settings, and 11.3 to 15.4 with shadows off. A paint waits for the screen, so 17 ms shows as 33.
* **The view distance does cull** (`FIO_CULL_TELL=1`, which says what a view's culling leaves): in Play the office's is 2,226
  (fog whole at 2,048, the streaming radius), nothing is loaded further than 3,072 from the player, and of 162,594 loaded
  triangles the player's view draws 40,716; at 1,536 it would draw 37,029, at 1,024 28,368, at 512 16,131. A portal's view is
  a view of its own from an eye elsewhere (2,650 and 5,860 units off at the start), each some 300 triangles there. What a
  shorter distance or no portal views (`FIO_PORTAL_VIEWS=0`) save of a frame: above.
* **A Spotlight's shadow map holds only what its cone reads** (`shadow_maps.rs` `ShadowLight::lit`, `lights`, `lit_rects`;
  `passes/shadows.rs` `draw_maps`; owner 2026-12-25: "cone confined shadow maps"). Beside its cone a Spotlight sends no light,
  and since `858eae2b` its shadow is not looked up there, so that part of its map is read by nothing; yet every face was drawn
  with every caster within its radius. Now:
  * of a face, only the part the cone falls on is drawn (found by looking at the face as 48 squares a side), and a face it
    does not fall on never is;
  * only the brushes and models in the cone are held, so one that moves beside it draws nothing again;
  * the cone is taken wider than the lamp lights by what the widest filter's taps reach (8 softness texels) and a degree.
  A lamp that is no Spotlight (or one over 166 degrees across, a cookie's, a portal's, a light volume's) is as before.
  All eight shadowed lamps at the office's start are Spotlights, two of 14 degrees. Making their eight maps: 3,105,688
  triangles, 8,857 models and 191 million texels before; 207,506, 2,336 and 10.2 million now. The picture is the same to the
  byte (Classic, three views; Advanced, one). Every map drawn again every frame in Play (`FIO_SHADOW_REDRAW=1`) on the
  software renderer here: a frame's median 11,159 ms before, 3,965 now. Not yet timed on the Mac. `FIO_SHADOW_CONES=0` draws
  them all round as before. Test: `a_spotlights_map_is_kept_where_its_cone_reads_it`.
* **Leaving no pixel out** (`FIO_NO_DISCARD=1`, a measurement: holes are drawn black): Classic 24.4 ms against 22.0, three turns.
  A pass of depth alone before the picture has at most that tenth to win on this chip.
* `FIO_INDIRECT_VALIDATION=0` leaves out wgpu's own check of indirect draws (a release build has it on): 47.5 paints a second
  against 48.0 with it in Classic, which is nothing that can be told from the spread.

The bench is a workflow on the branch `agent/bench-m5` (never to be merged: it has no other workflow), which runs on a push there.

## Frosted glass (owner, 2026-12-25)

Glass's Roughness (`glass_roughness`, 0 clear to 1 frosted) makes frosted glass. Python's, and Rust's until now, took four samples
at most 4 pixels away and let the sharp picture show through the pane as well, so that no setting looked frosted.

* `passes/glass.rs` `glass_colour`: what is behind the pane is spread over a disc of 20 samples, up to 4.5% of the picture's height
  wide, and the pane turns milky by its colour. From Roughness 0.3 up the pane covers what is behind it wholly, and is
  in the depth: lit panels and flap boards, which are drawn after the glass, do not show through it (nor are they in its blur). At Roughness 0 none
  of it runs and the pixels are those of before.
* The blur is over the picture, so it does not know how far behind the pane a thing stands, and a thing standing before the pane can
  tint its edge a little.
* `frosted_glass_tests.rs`: bars behind a pane, Classic and Advanced: sharp through clear glass, gone through frosted, and the same
  beside it.

## Curved glass (owner, 2026-12-25)

A curve may be shader Glass, and then it is drawn as glass: the winter garden of the unfinished office has its east wall and the
roof over it as one sweep of glass from the ridge to the floor.

* `kinds.rs`: Glass is the one shader a curve keeps (`CURVE_SHADER`): `refusal` lets it be set, `conflicts` and `strip_from_curve`
  leave it, so a map that says so is read as it is written. Any other shader, and every behaviour, is taken off a curve as before.
  The Shader tab shows for a curve of glass (`props.rs` `brush_tabs`).
* `see_through.rs` `pane`: a glass curve's pane is its own tessellation (`patch_mesh::mesh_of`) in the world, with the normals the
  curve is drawn with, so what is seen through it bends as the glass turns. A curve is one sheet, so the pane has both its sides
  and the glass pass's culling shows the one towards the eye. Water and fog are volumes; a curve of either makes no pane, as before.
* It stops the player like any curve whose Collision is on (`patch.solid`, `fio-physics` `mesh.rs`): nothing new.

Tests: `fio-app/tests/see_through.rs` `a_curve_of_glass_is_a_pane_of_its_surface`, `fio-geometry/tests/hardening.rs`
`a_curve_may_be_glass_and_nothing_else`. Seen in the 3D view from both sides in Classic, in `--no-window` pictures of the garden.
Not done: a curve cannot be made glass from the General tab's shader box where that box is not shown for curves, and Advanced was
not looked at.

## 512 lights at once (2026-12-25)

The unfinished office has 267 to 294 lights live round the player and the shaders took 128: in the worst direction 9 to 38 lights in
view and within the streaming's 2,048 units were dark, from 1,300 to 1,900 units off. Both renderers now take 512 (`gfx::MAX_LIGHTS`).
On the file as it is now (24,702 brushes, 550 lights) the Big World panel says 498 live at the PlayerStart, so 512 is not room to
grow by: the nearest are still chosen (`LightTable::choose`), and past 512 the table no longer fits one uniform buffer of wgpu's
default 65,536 bytes, at 96 a light. More than that is a storage buffer, or a smaller row.

* **A card takes what it binds** (`gfx::light_rows`): 512 lights are one uniform buffer of 49,152 bytes, and a card of the least kind
  binds 16,384. So 512 are tried, then 256 (24,576 bytes), then 128 (12,288), by `max_uniform_buffer_binding_size`; the shader text
  is made for that count (`LIGHT_ROWS_N` in `whole_shader`), the buffer is that long and `LightTable::choose` packs the nearest that
  many. A card of wgpu's defaults (65,536) takes 512. Classic and Advanced alike: a fragment walks the lights of its own cell of the
  grid and no others, so the count that may be packed costs a fragment nothing where they are not, and Classic is the renderer the
  office is mostly seen in.
* **The grid's cell is a row of `cells` for each 128 lights** (`lightgrid::WORDS`, `Cell` in the shader): four rows on a card that
  takes 512, and a card that takes fewer is sent the first of each cell's.
* **Settings > Advanced tells it**, under Quality: "Lights at once: 512. In the scene now: 294.", and on a card that takes fewer
  that it binds no more (`settings_advanced.rs` `LightUse`). `--bench` counts by the same number.
* The shadow block's slot table is 512 long (`passes/shadows.rs` `PACKED`).

Tests: `gfx::tests::a_card_takes_the_lights_it_can_bind`, the three shader validations at 128, 256 and 512,
`settings_advanced the_lights_a_card_takes_are_told`, and `gfx::advanced::tests` on cards of the least kind (which is where the
16 KB was met: all three failed while the buffer was 512 lights whatever the card).

`FIO_LIGHTS=256` or `128` takes no more than that on any card, to compare by. At the office's start in Classic (frame 40, 1,280 x
800) the picture with 512 is the picture with 256 to the byte, and 1.46 % of its pixels differ from the one with 128 (0.26 % by more
than 24 of 255): two lit surfaces that were dark. Passes, draws and triangles are the same at all three. Advanced draws at 512 and
256 here with no error.

Not measured: what 512 cost on a graphics card. The software one here says nothing of it.

**What lights a tall front goes before small lamps as far (2026-12-25).** With more than 512 lights in a map (the office's 576) the
farthest are left out, and one overhead was counted four times as far, however large: the light boxes that light the raised front of
the atrium went first and it stood dark. A light's distance is now weighed by how much it lights (`light_table.rs`, `away`: over the
box's diagonal). Test: `what_lights_a_tall_front_goes_before_small_lamps_as_far`.

**Bodies brought back as Play starts are filed anew (2026-12-25).** Showing a hidden Prop from `OnPlayerSpawn` (a die that picks a
tree) in a Big World brought every parked body back (`PropPhysics::bring_all`) without `renumbered()`, and the next look for one read
past the end. Test: `a_prop_shown_at_the_start_of_a_big_world_leaves_every_body_found`.

**A relief as fine as its sidecar asks: taken out again (owner, 2026-12-25).** `parallax_steps` in a `.mat.json` had a relief
followed in up to 128 steps close to, for `astroturf` (a texture of Fio's own, still the first in the asset browser, with its relief
at the 20 steps every relief has). The shader that did it cost every relief on the owner's Mac, asked for or not: the unfinished
office, which has no astroturf, 106 ms a frame in Advanced against 51 without ("What a pixel pays for"). `fio_parallax`,
`hd_surface` and the materials' row are as they were before `46dff9da`; a `parallax_steps` in a sidecar is read by nothing.

## Cables between path nodes (2026-12-25, Rust only, the owner's)

A PathNode with a Next Node has a **Link**: Path, or Cable, which hangs one between the two (Half-Life's `env_rope` without an entity
of its own). `cable_tension` from 0.1 to 1, 1 a straight line; `cable_thickness`, `cable_colour`, `cable_texture`. What follows
`next_node` is not changed by it.

* **How it hangs** (`fio-app::cables`): a parabola whose middle is `0.5 ((1 - tension) / 0.9)^2` of the ground between the nodes below
  the straight line; 1 to 32 pieces, as many as it takes for no piece to turn by more than about eight degrees or lie a third of a
  unit off; three sides up to 2.5 units thick, five up to 8, then eight. A telephone wire of 800 units is 56 triangles.
* **What draws it**: the scene's own tables, as a brush's triangles (`Scene::string`), so its light, fog, texture, reflections,
  portals and mirrors are a brush's in both renderers with no pass of its own, and its shadow the lamps' and the sun's
  (`scene::CABLE_CASTER`). It keeps no sky out (`gfx::sync_env`).
* **Deletes what falls in** (`trigger_deletes`, default off; 2026-12-28): `fio_sim::swallow`. Moving physics bodies whose middle is in the trigger's box are removed as the console's delete does (Stop and saves know of it); respawning barrels are away for their time, respawning pickups go home; sprites draw no dead there
* **Sway** (`cable_sway` 0 to 1, default 0; 2026-12-28): in Play a cable swings as a pendulum about the straight line between its ends
  (`cables::Swing`), at the pace its depth gives it (`sqrt(800 / 0.8 deep)` radians a second, up to 8 % off by its node's id), up to
  17 degrees at 1, under one slow gust for all. `Scene::sway_cables` writes the rows of its transform, as for a mover: no corner is
  written again. Its shadow stays where it hangs at rest, so no lamp draws its shadows again.
* **Bunting** (`cable_look`: `bunting`; `cable_bunting`: `orange_green`, the default, or `vintage`): `cables::banner` hangs one
  banner along the string with the picture of its flags on it (`assets/textures/bunting_*.png`, a brush texture with holes, so its
  shadow is the flags'), cut where a flag ends. The sag that the picture has is taken out in the UVs, so the flags follow the string
  at any tension; one flag to about 39 units of string, four triangles each, both sides together. It has no cable colour, thickness or
  texture: the cord is in the picture.
* **Festoon** (`cable_look`: `festoon`; `cable_festoon`: `warm`, the default, `coloured`, or `one` with `cable_festoon_colour`; `cable_light`, `cable_light_strength`; 2026-12-29):
  `cables::bulbs` adds a bulb to every 40 units to the cable's own mesh, so a string has no draw call of its own. The glass is a brush
  texture whose material map is all emission (`festoon_glass.png`, a column a colour; for one colour `festoon_colours.png`, hue across and saturation down: a mesh has one colour
  and white, and the cable has that one). Light: `cables::light`, one box-shaped light
  without shadows for every 450 units (`aux_lights::shape`'s light volume), not one a bulb. It hangs still when the cable sways.
* **An end moved in the editor** (`fio-editor::cable`; owner 2026-12-25: "behave like a real cable"): the cable stays as long as it was
  and its other end where it is. Nearer together, it hangs deeper; pulled apart, it straightens, and past that it pays out. The drag
  looks for the cables with one end in it once, at the press, and writes `cable_tension` with each step (all one undo step).
  Hanging deeper than the loosest tension does, it keeps its `cable_length` too (`fio_geometry::cable`: hidden, taken for no more
  than it adds to tension 0.1). In the 3D view the end itself can be pressed and dragged, the node need not be selected
  (`view3d_tools::cable_end_3d`, `Command::PressCable`): not one behind something, and the gizmo goes first. Both ends moved
  together keep the tension. Flags are now spaced along the string, not along the ground.
* **When it is made**: `cables::Cables` files each by its node, by the name it wants and by the node that has it; an entity the journal
  names is looked up in those three, and nothing is walked. One whose nodes are where they were is not made again. Big World hides it
  when both its nodes are parked.
* Not done: it does not move in the wind, nor is it drawn between two ticks when a node moves in Play (it steps with the tick). One
  far off is thinner than a pixel and breaks into dashes: 2 units do from some 600 units away at 900 pixels across. Make it thicker,
  or put antialiasing on.

Tests: `cables::tests` (its ends are the nodes to the bit, it hangs as deep as said, the tube is closed and faces out),
`fio-app/tests/cables.rs` (made again only when a node changed, counted; renamed, removed, undone, saved and read; `Hide` and `Show` in
Play; parked; visgroups).

## DiceRoll.fiopak, and brushes out of reach (2026-12-25)

- The dice are the engine's own code (`engine/fio-dice`, `dice_draw.rs`); their pictures and LogicDice's icon are in
  `assets/DiceRoll.fiopak` (the owner), under the paths they had.
- What the hands can take is sought among the physics brushes within `carry_reach` (`Props::brush_rows`), not by a
  search of every body for each of them on every tick.

## Multiplayer, the Deathmatch plugin's modes as a package (2026-12-25)

- `sdk/examples/multiplayer`: Deathmatch, Team Deathmatch and Capture the Flag in Courtyard, Crossfire and Fortress, all of it a map,
  navigation, tables and game code. The maps are 3.6's, converted; their navigation is new (`fio-nav`), and Fortress has shallower stairs and
  shorter upper floors than it had, so that bots get up and down. Flags, spawning and the bots' brain are written anew from
  what the README and the wiki say they do: the plugin's files marked GPL-2.0-or-later were not read for them.
- For it the engine has: `friendly_fire` on the primary Player Start (off by default; `PlaySession::players_hurt_each_other`), so
  that two players can fight; a monster that is `non_hostile` and has a `walk_to` goes there, and no longer stops at a body and
  then follows a player it sees from there for ever; `notarget` keeps monsters from the player only, so those with another
  monster to fight still fight it (in Python they stop as well).
- Not in it: play over a network (3.6 had a LAN).

Tests: `fio-app/src/multiplayer_tests.rs` (every arena and mode played by bots; flags taken, dropped, returned and captured; the menu
by its buttons; from arena to arena; two players; watching; a saved match goes on the same on 1 and 8 workers; every
place can be reached by the navigation), `fio-sim/tests/players.rs`, and `cargo test` in the example.

## The bots have a mind each (2026-12-26)

Owner: no prescience, each bot its own knowledge as items, better with practice, grudges, revenge by the dice, careful with rockets, and
the brains open to look at. `wiki/Bots.md` has all of it for users; this is what is behind it. It takes the place of what the section below
says of what is learned together. Ideas from Quake III's bots only from a paper about them; its source was not opened.

- `mind.rs` is one bot's: `sense` (every 15 ticks) asks `Fio::sees`, which walls stop, and keeps what is before its eyes, walks within 250
  units or shoots. All the brain gets comes from there (`Case`: a bot, the supplies and busy places *it* knows, whom *it* sees).
- Fio's monsters notice all round them, so a bot is `non_hostile` until it has seen or heard a foe itself.
- `brain.rs`: `must` (the tree), `odds` (`fio_dice::probability::at_least`, a race of hits), then the scores as before.
- `lessons.rs`: items. In a match they are in the bot's inventory (given back 8 ticks after a respawn: the console's `respawn` is done after
  the tick), and every five seconds what the inventory has is what it knows. The book is JSON, `{"about", "minds"}`.
- What a team shares is in the LogicStates `Red knows` and `Blue knows` (`thief`, `friend`, `own`, `theirs`: `x y z tick`).
- Practice: `before_hit` lets a share of the shots meet, and none before it has reacted; `pace` and `strays` do the rest.
- **Bot Brains** (the console's `botbrains`; no longer in the menu since 2026-12-29, owner; `minds.rs` reads, `minds_ui.rs` draws): any game whose `remember`ed text has `minds`. `persistence` keeps such a text.
- Measured, ten minutes an arena: 47 to 111 deaths against 110 to 199 before. They no longer know where everybody is, so they meet less.
  In ten minutes of Crossfire the side that had 100 hours of practice won 113 to 52.
- Found on the way: a pickup's `OnCollected` named the pickup as activator when a player took it (PARITY.md, "Monsters and pickups").
- In the engine for every monster, off by default: `strays`, `careful_fire`. To ask the owner: grudges, keeping a distance that suits the
  weapon, and monsters' shots that make a noise.

Tests: the example's own (`cargo test` there), `multiplayer_tests::{a_bot_knows_only_what_it_sees_and_hears, a_bot_carries_what_it_knows,
a_bot_may_want_revenge_for_what_was_stolen, bots_that_have_played_for_long_are_better, bots_learn_where_an_arena_is_busy,
a_bot_fetches_what_it_lacks, the_bots_brains_are_open_to_look_at}`, `minds_ui_tests`, `fio-sim/tests/{navigation,monster_inventory}.rs`.

## The teams are Orange and Avocado (2026-12-28)

- Owner: no more red and blue. `TEAMS` in `sdk/examples/multiplayer/src/lib.rs` has a team's `id` (`Red`, `Blue`: what maps, saves, files
  and LogicStates say, for good), `title` (what is read) and `colour`: `#be4812`, `#a4ac48`. A flyer of a team is `Flyer, #be4812`, no
  longer `Red flyer`; its trail takes the tint. Avocado is lighter by 21 L* (deuteranopia 18, protanopia 28).
- Art recoloured by hue in place, same file names (`red_flag.webp` is orange). Decals' tints are the colours over 0.8, as their paint is;
  lights as bright as the hue goes. DM_Fan's lockers stay blue: CTF_Tunnel has `dn_locker_avocado`.

## Flying modes, and the bots' numbers trained (2026-12-26)

- Owner: "flying deathmatch and flying CTF modes - all players are the flying kind of monster, can shoot mouth projectiles and collect weapons."
  `Mode::{Flying, FlyingFlags}` (`flying`, `flying_flags`): `line_up` makes every bot a flying monster (red and blue by turns, or its
  side's), the characters to choose from are the two flyers (`CASTS`), nobody begins with a pistol. Back on foot all is as it was.
- Each arena has a mesh "Flyers" and a lid of clip over the walls. Lost flyers look round at 0, 75 and 150 over a place (`aloft`), else they
  kept to the floor. A dropped flag falls to the floor in every mode.
- The brain knows the mouth: a slow ball, worth a pistol and more from near and little from afar (`brain::mouth`).
- Found on the way, all in the engine: a flyer under a thin ceiling was put on top of it (`floor_under`); a player who flies left no heat; `busiest` and
  `heat` took the nearest mesh, whosever it was, so that those on foot were sent up to the flyers' (cold) nodes; no crosshair for the mouth.
- `brain.txt` was trained (`multiplayer_training.rs`, seven generations; the run ended at its time limit) and compared with the hand-set numbers on
  new luck, 60 rounds: +0.084 +-0.012 in all; Courtyard free +0.100, teams +0.140, Crossfire free +0.114, flags +0.040, Fortress flags +0.024 (each +-0.02 to 0.03).
  In the air as well, though none of the training was there: +0.064 +-0.023 over 20 rounds (Fortress flags even). `practice.json` is new, with a third of it in the air.
  Captures in five minutes, eight bots, 12 matches each: Crossfire 6.9 against 4.9, Fortress 0.8 against 0.5; in the air 7.3 and 7.3, 1.3 and 1.1.
- Gravity volumes: bots go by the nodes that are right for gravity at that moment (PARITY.md, Navigation).

Tests: `multiplayer_tests::{everybody_flies_in_the_flying_modes, bots_can_get_everywhere_in_every_arena, a_character_is_chosen_for_each_player}`,
`fio-sim/tests/navigation.rs` (`a_flyer_stays_below_a_ceiling`), `fio-nav` `heat::tests`, the example's own.

## Multiplayer is shipped in `packages` (2026-12-26)

- Owner: `Multiplayer.fiopak` lives in `packages`, not in `assets`. `assets/*.fiopak` are packs of assets, mounted for every map; `packages/` has games, which
  are played from there as they are. The Asset Browser's Packages list and Play Game Package look there (the latter has **Fio's packages** and
  **My packages** at its side now).
- The built Fio did not have that folder: `fio-build.yml` copies it beside the executable (in Resources on macOS), and is run when it changes.
- Owner: it is the first official extension and tests refer to it. Whatever a test of `multiplayer_tests` does not need other rules for is played from the file
  that is shipped; `it_plays_from_the_packages_folder` double clicks it in the Packages list; `package_edges::every_pack_fio_ships_is_of_its_version` looks at `packages` too.
- Owner: by default no frag limit, 15 minutes, 10 captures.
- Owner (2026-12-30): a match is not saved or loaded. `play_ui::NOT_SAVED` leaves Save Game and Load Game out of the pause menu; the slot of its own is gone. The console's
  `save` and `load` still work, and a match over the network still begins from the host's state.
- Owner: the bots' memory must not grow without end. It is totals only (`lessons::Book`); 16 grudges a bot, and past 128 KB the arena played least is forgotten.
- Two faults of the monsters' own found by its tests, both older: a save now has what a monster is off to fetch and when it looks round again (`errands`; it looked
  at another moment after a load), and a monster hurt by another for the first time knows in that same tick what it began with (it took its hurt health for all
  of it, and did not go for health until the next).

## What is held goes to the next map (2026-12-26)

- Owner: "if i am holding a prop and i change map, i should still be holding the same object with the same uuid". `PlaySession::in_hands` and `puts_in_hand`
  (`fio-sim/src/carried_over.rs`), called by `App::go_to_level`; every player's hands. Differences and limits: PARITY, "Going from level to level in Play".
- A map gone back to is read from its file, as before, so a Prop left in another map lies where that file has it again.
- Test: `level_change_tests::what_is_held_goes_along`, with and without physics: there, back, there, put down, saved and loaded, stopped.

## NavMesh in the Scene Hierarchy (2026-12-26)

- Owner: each navigation mesh has a row; a double click opens the Navigation tab with that mesh to edit and brings its nodes into view.
- All the meshes of the open map are listed, as the tab has them, also those with no nodes yet. A hidden one has the hidden mark. None is a map object, so a
  click on one clears the selection. Tests: `hierarchy_tree`, `nav_ui_tests::the_scene_hierarchy_has_the_meshes_and_opens_them`.

## The bots learn their arena (2026-12-26)

- The bots walk by the arena's Humans mesh, as monsters with a `walk_to` do: in Fortress about three quarters of their ticks were on its
  links and the rest straight where the way was clear; none were without a way.
- `fio-nav/src/heat.rs` keeps the mesh's heat map (PARITY.md, Navigation). `brain.rs` weighs it with the rest: who sees nobody goes to a busy
  place (`Want::Prowl`), the surest to the hottest, one to a place, on to the next when there; the hurt and timid fetch supplies where few
  pass. At first nothing is known and they look for the leader, as they always did.
- `lessons.rs`: who won and lost near each busy place, and a draw from what that allows (Thompson sampling), so that places that pay
  are gone to more and none is given up. The idea is from the README of taiyungwang/hl2_goap_bot; its code has no licence and none of it is here.
- Where the supplies are is learned too: only one that some bot has seen (800 units, in sight) is on their minds.
- **From one play to the next:** the sandbox has `remember` and `remembered` (a text, 256 KB), and `app::persistence` keeps it with the heat of
  a package's maps (since 2026-12-28; "Persistence" below). Loading a save unlearns nothing.
- **Weapons:** Fio's Monster chooses with which to shoot (`monster_arms`); `brain.rs` knows which it has, what each is worth at a distance, and
  what it lacks. Each arena has a rocket launcher. They do not keep a distance: a Monster closes to 85 units (a setting to ask the owner about).
- When both flags are carried the whole side goes after the thief (`Task::Break`): with more to fetch they had stopped capturing in Crossfire.
- They hear (`can_hear`) and fetch what they need by the monster's own habit (`seeks_pickups`) unless they run an errand of the match's.
- Measured over ten minutes an arena: they die as often as before (110 to 199 against 110 to 186), captures vary both ways (Crossfire 15 against 10, Fortress 7 against 8). All of
  them learn the same, so none gains on another. A monster's own shots make no noise, so they hear players only.

Tests: `fio-nav` `heat::tests`, `fio-sim/tests/navigation.rs` (the last three), `nav_ui_tests::play_leaves_its_heat_in_a_mesh_that_learns`,
`multiplayer_tests::bots_learn_where_an_arena_is_busy` (with a restart) and `a_bot_fetches_what_it_lacks`, `persistence`, and the example's own.

## Escape and a game's own menu (2026-12-26)

- **2026-12-30, owner:** Escape opens Fio's pause menu, and the game's menu is a button on it by the game's name; never both at once. The GUI's
  tick (`escape_opens`) is now called **In the pause menu**; `gui_over::GuiOver::paused` keeps it undrawn under the pause menu; no tabs. What
  follows is how it was.

- Owner: Escape hid Multiplayer's menu, and from then on opened Fio's pause menu only. A GUI on the player's screen has `escape_opens` (off by
  default): Escape shows it when no GUI has the pointer. Its buttons reach Fio's pause menu by the option `pause`; Shift+Escape always does.
- Fio's pause menu has a row with the package's name while such a GUI is there (`pause_menu.rs`): it opens the game's menu.
- So GUIs (the game's) and windows (Fio's) stay two things, each a way to the other. Tests: `fio-sim/tests/gui_on_screen.rs`,
  `multiplayer_tests::escape_never_loses_the_menu`.

## Characters, and Multiplayer's menu (2026-12-25)

- `fio_sim::character`: who a player is by the primary Player Start's `character` / `character_2` (a name, then what differs), read every
  tick as `friendly_fire` is, so a game sets it with `set_property` and a saved game keeps it. The two flyers are the flying monster's
  pictures (`Look::flies`); `fio_physics::Player::flies` is their way of moving: no gravity, the walls and water as ever. Dead, they fall.
- `look_tile.rs` draws a character to choose by, for Settings > Appearance and for a GUI's buttons alike. `Slides` lets one glide to
  the button it is on now: that is all there is to a carousel. It is only drawn; the simulation knows nothing of it.
- A GUI's button with an `option` changes a setting of the player's own (`player_options.rs`). The session only notes the press of the
  pointer (`GuiHand::options_pressed`); `PressElement` and game code cannot, so what is the user's alone stays so. `{options.x}` is
  shown from what the app told; do not put it in a condition, for it is not the same on every machine.
- `HighlightElement` keeps a count beside the colour; the 2 seconds and the fade are the drawing's.
- Multiplayer: a first page of START and JOIN with a cog for the settings, the match, then the fighters. (Since 2026-12-26 the owner's
  design B, over the whole screen: see "The menu by mouse" below.)

Tests: `fio-sim/tests/characters.rs`, `look_tile::tests`, `player_options::tests`, `gui::tests::one_character_of_a_page_is_chosen`,
and in `multiplayer_tests.rs` the choosing for each player and the settings page.

## Networking (2026-12-25)

- `engine/fio-net` is the party: friend codes, UDP, STUN, UPnP, looking on the own network. `fio-app/src/net_ui.rs` is its window, the
  question before a package may use it, and `[Network]` in `settings.ini`.
- A game asks by a button's `option` only (`networking`, `host local`, `host internet`, `join`): the player's own press. Its code sees
  no address and no connection.
- **Not built: one match together.** `Do::Send` and `Event::Message` carry bytes both ways, and nothing uses them yet. The way to
  go is shared inputs: each machine runs the same session, which is deterministic, and sends its player's `PlayerInput` for each tick;
  who joins starts from a saved state; a digest now and then tells whether they still agree.
- Tried with two processes on one machine, by code, with a stand-in for the STUN server. Not tried through real routers.

## The menu by mouse (2026-12-26)

- Owner: Multiplayer's menu is to be first class and take the mouse. It fills the view (`screen_anchor` `fill`, 1600x900), and its rows
  are buttons in groups (`Mode1`, `Mode2`, ...) and sliders (`Bots`, `Limit`, `Time`). `Settings::rows` says which rows mean something and
  what each can be; the game lays them out with `MoveElement`, so that none leaves a gap.
- New in every GUI: a bar may be a slider (`dragged`, `step`, output `On<Name>Change`), buttons may be a `group` with one `chosen`,
  and `MoveElement`. A GUI that takes the pointer has the system's own (`gui_pointer.rs`): the mouse is not caught while one is up.
  A gamepad still moves the pointer that Fio draws.
- A slider with the player's `option` asks for its number (`music 40`) as a button asks for a step; as with a button, only the player's hand does.
- A map's picture is `maps/<name>.png` (`package::MAP_PICTURES`), beside the map. A package has it as a member of that name, which
  `asset_archive` serves as it does `assets/`. A GUI's background `maps/<name>` shows it, cut to fit.

Tests: `gui::tests`, `gui_on_screen::tests`, `multiplayer_tests::a_match_is_set_up_in_the_menu` and the settings page's.

## One renderer, that scales (2026-12-28)

- Owner: no more Classic and Advanced to choose between, but one renderer that finds out what the graphics can do and scales up or down.
  `quality.rs` has the levels and what suits a machine, `graphics.rs` the table of all that scales. Both ways of lighting stay in the code;
  they are the row Lighting. What was `renderers.rs` is gone.
- New rows: Object detail and Smallest object (`passes/models.rs`), Terrain detail (`terrain/table.rs`), Mirror and portal size, Lights at
  once, Reflection probe size, Water surface, Screens drawn from.
- **Low is as low as it goes**: every row at its least. So Low has no fog volumes, decals, particles or sun, and one lamp with shadows. The
  owner's earlier word that low power takes shadows from no lamp gave way to it; that shadows are never switched off stays.
- The Advanced tab: every row a slider, Detect and Reset. Its rows come from the table, so a new one needs nothing there.
- `"scroll": [right, down]` in a `.mat.json` has a texture go by in Play. Not for pictures inside a GLB, which have no such file; and the
  shadow of a texture with holes stands still.
- A terrain's shader reads four storage buffers, no more five: the least any card promises.
- **Not built:** upscaling by motion (DLSS, FSR 2 and later) and frames made between frames. The renderer has no motion vectors and does not
  jitter the camera, and wgpu offers neither.

Tests: `quality::tests`, `graphics::tests`, `settings_ui_tests`, `scaling_tests`.

## Persistence (owner, 2026-12-28)

`app/fio-app/src/persistence.rs`: everything that outlasts a session is a store in a file of the folder `persistence` (`user_paths::persistence_dir`),
one way for all of it. `game_memory.rs` is gone: what a game remembers is such a store too, under a UUID of its own (`REMEMBERED`), and its
old file in the saves is moved the first time the game is played.

- **LogicState: Persistent** (`persistent`). The file is named by the UUID of the LogicState that made it and holds its store's name, by which the
  others find it, in other worlds too. A game's files are in `persistence/game-<title>-<hash>`: two games may each have a `Score`.
- `props::same_store` and `props::joins_store` keep the box the same for all of one name; in Play one that is ticked speaks for all, and one
  world's cleared box (`false`, not absent) keeps that world out of it.
- Read as Play begins (into `next_stores`), written on Stop, on the way to another world, at a save and at close, only where something
  changed. In the editor not at all while `restore_world_on_stop` is on; a package always; who has joined somebody's game never.
- **A save** takes the whole folder along (`runtime` / `rust` / `persistence`), read by the thread that writes it. Loading puts LogicStates back,
  the files of other worlds' stores too. A game's own memory is only put back where there is none.
- **Stores of one name are one store now.** Each LogicState had a copy, taken as Play began, and its next write put that over what others
  had written. `EntityIndex::logic_state` takes the registry's when somebody else wrote (`StoreRegistry::written`), and `logic_data` reads it there.
  The `CopyFrom` its own store that maps used to get round this does no harm.

Tests: `persistence::tests`, `persistence_tests`, `props_ui::tests::logic_states_of_one_store_are_persistent_together`,
`game_host_tests::logic_states_of_one_name_stay_in_step`.

## LogicSwap (owner, 2026-12-28)

An entity that swaps things of a map for others: `fio-logic/src/swap.rs` (its list, and how a look is picked), `fio-sim/src/swaps.rs` (what it does to
the world in Play), `unseen.rs` (whether a player sees a target), `fio-editor/src/swap_edit.rs`, and in the app `swap_ui.rs` (its page and the preview),
`swap_guide.rs` (Start here and what is most useful next, drawn as Navigation's: `nav_guide::guide_step`) and `swap_pick.rs` (Pick targets).

- Owner: it owns its list, made in the editor; entering Play and any signal set it off; no script, no timers, no place for what it remembers but the save.
- Several LogicSwaps act in the order of the map. Conditions read LogicStates as Play begins, before any wire.
- While it waits for nobody to look, all its changed targets are asked every sixth tick, and only then.
- The looks' files are loaded ahead (`Scene::precache_swaps`), looked for by the scan for missing files and packed; Autocaulk takes what they can uncover.

Tests: `fio-logic` `swap`, `fio-sim` `swaps`, `fio-editor` `swap_edit` and `autocaulk`, `swap_ui::tests`, `swap_guide::tests`.

## Shadows and Multiplayer audited: the sun's standing map, a tick in the arenas (2026-12-29)

Owner: an audit of speed and soundness after the renderer's changes and Multiplayer; then "shadowmaps hurt my M5 mac more than they
should, and I am running on Low/Medium with big maps".

**What the shadow maps drew** (`FIO_SHADOW_TELL=1`, a walk of 240 frames in Play on the software renderer here; it counts what is drawn, not
what that costs on a chip):

- **Low** has no sun map and one lamp of 256. In the office its map was touched in 18 of 480 views, some 270 triangles a view. That is
  nothing.
- **Medium** has the sun's map of 1,024. It was one map, cleared and drawn whole whenever anything in it moved. In the office, from the
  PlayerStart, that was every one of 240 frames: 296,349 triangles of brushes and 904,578 of models in 284 draws, **1.2 million triangles
  a frame** for one model that moved somewhere. By the owner's own measure on the Mac (a million triangles of a lamp's map are some 10 ms)
  that is most of a frame. The Atrium: 80 of 240 frames, 131,864 each.
- The lamps' maps in the arenas with a fan (CTF_Tunnel, DM_Fan): a part of a face every frame, 14,000 to 38,000 triangles and 20 to 33
  models, because the fan's blades turn in the nearest lamp's light. Mended after the sun's (owner: "this is now priority"): below.

**The sun's map is its standing map and what moves** (`passes/sun_map.rs`, `passes/models.rs`, `gfx.rs` `draw_3d`; Python's
`_env_split_casters` kept the standing casters apart too, and PARITY.md listed the one map as a deviation):

- What has never moved is drawn once into a map of its own (`Still`). A brush or a model that moves is *restless* from then on and is
  left out of it. A frame in which something moved copies the standing map (one triangle, depth for depth) and draws the restless over
  the copy. So a bot, a pickup that spins or a fan costs its own triangles.
- The standing map is drawn again when something moves for the first time, when the sun or its frame moves, and when a standing thing
  is gone (a pickup taken: its row is restless from then on, so that happens once).
- It is told by what is drawn, not by the kind of thing: a model's row and a number made of its model and its matrix (`drawn_as`).
- With more than 64 restless models (256 brushes), those that have lain still for 600 frames stand again the next time the standing map
  is drawn anyway: a crate knocked over once, a brush dragged in the editor.
- Not in split screen where each view has its own map (`SunMap::for_view`), which is drawn whole as before.
- Memory: a second depth map of the sun's size while anything is restless (4 MB at 1,024, 64 MB at 4,096).
- `FIO_SUN_WHOLE=1` draws the one map whole as before, to compare. `FIO_SHADOW_TELL=1` says which it did and how many triangles.

The office, Medium, the same walk: 218 of 240 frames now draw **18,206 triangles** in 44 draws (the median; 21,615 at most) where each drew
1,200,927 in 284; the other 22 are the standing map drawn again (15 while the world streams in at the start, 6 for a thing that moved for
the first time). The walk's last picture is the same file to the byte, old program and new. The Atrium: 60 of its 80 frames draw 4,040,
and its last picture is the same too.
Not timed on the Mac. Test: `what_moves_is_drawn_over_the_suns_standing_map` (30 pictures the same to the byte with
`FIO_SUN_WHOLE` and without, a fan that turns and a drum that falls).

**A lamp's map has a standing map too** (`passes/shadows.rs` `Still` and `Kind`, `shadow_maps.rs` `Drawn::follow_each`,
`LampCaster::restless`; owner, of the fan arenas' 14,000 to 38,000 triangles a frame: "this is now priority"):

- A part of a face was drawn again with *all* that shows there: the fan's blades, and every brush and model behind them. Now a lamp in
  whose light something has moved has a standing map of its own, with all it holds but the restless. A part of a face is that map's copy
  (the same triangle as the sun's, depth for depth) with the restless drawn over it: the fan costs its blades.
- A lamp gets its standing map when something moves in its reach and its map holds something restless. It is made a face at a time,
  when a part of that face is first drawn again, within the two whole faces a frame that lamps may draw. Until a face has its own, its
  parts are drawn with all that shows, as before.
- The standing map is drawn again, in parts, where a thing moves for the first time, comes or goes. A brush that has moved is restless
  for good (the sun's map forgets after 600 frames; here one that rests costs its own triangles only when something else moves by it).
  A model is restless as it is for the sun (`sun_restless`: it is kept with or without a sun).
- Not for a lamp that follows the sun, nor one whose map is being made, nor a map wider than 2,048, nor with `FIO_SHADOW_WHOLE=1`.
- Memory: six faces more for that lamp, as long as it has the slot: 1.6 MB at 256, 6 MB at 512, 25 MB at 1,024, 100 MB at 2,048. A lamp
  in whose light nothing moves has none.
- `FIO_SHADOW_SPLIT=0` draws as before, to compare. `FIO_SHADOW_TELL=1` says how many parts were of each kind.

The same walks of 240 views, triangles and models drawn into the lamps' maps in a view that drew any (the median; `FIO_SHADOW_SPLIT=0` is
before):

| | Before | Now |
|---|---|---|
| CTF_Tunnel, Low | 19,175 and 28 models | 274 and none |
| CTF_Tunnel, Medium | 20,030 and 33 models | 262 and none |
| DM_Fan, Low | 38,667 and 24 models | 504 and none |
| DM_Fan, Medium | 37,467 and 20 models | 504 and none |

Over all 240 views, with the standing maps' own drawing counted in: CTF_Tunnel 14,067 a view to 549 (Low) and 19,922 to 653 (Medium),
DM_Fan 38,670 to 831 (Low) and 37,484 to 816 (Medium). A standing map was drawn in 5 views of CTF_Tunnel's walk and 3 of DM_Fan's. The last picture of each walk
is the same file to the byte, with the switch and without. The texels touched are as many as before (a copy where there was a wipe).
Not timed on the Mac. Test: `what_moves_is_drawn_over_a_lamps_standing_map` (40 pictures the same to the byte with `FIO_SHADOW_SPLIT=0`
and without, a fan that turns and a drum that falls; a third of the triangles at most).

**A tick in the arenas** (`multiplayer_cost_tests.rs` `what_a_match_costs`, ignored: `FIO_COST_MAPS`, `FIO_COST_SECONDS`, `FIO_COST_BOTS`;
a match of 60 seconds with 8 bots, the release profile, at `b3c72a77`; ms, a tick has 16.7):

| Arena | Median before | now | 99th before | now |
|---|---|---|---|---|
| crossfire | 0.069 | 0.067 | 1.90 | 1.84 |
| DM_Retro | 0.226 | 0.185 | 5.62 | 3.61 |
| DM_Fan | 0.293 | 0.245 | 8.51 | 4.79 |
| CTF_Tunnel | 0.162 | 0.139 | 27.38 | 4.44 |
| CTF_Causeway (the old map, before CTF_Hexagon took its place) | 0.480 | 0.370 | 15.69 | 6.65 |
| CTF_Fortress | 0.608 | 0.530 | 11.42 | 5.83 |

The same deaths in each arena before and after, and no recording changed. What was mended:

- **What falls out of the world** (`fio-sim` `swallow.rs`): a rocket, a gib or a dropped weapon that fell into a pit had the whole world
  filed again (`remove_objects`), CTF_Tunnel's 27 ms. What this Play made itself is now taken out alone (`only_of_this_play`,
  `drop_own`). Test: `what_a_play_made_itself_goes_without_the_world_being_filed_again`.
- **Where a bot can climb** (`fio-nav` `body.rs` `Block::climbs`, `Live::each`): only the sides that cut the bot's box are looked at, and a
  shape's sides in the world are worked out once and kept with it (`fio-physics` `Shape::in_world`), no more for every bot every tick.
  Test: `fio-nav/tests/climbs.rs`, against the old code kept there.
- **Curves** (`fio-physics` `rigid/curves.rs`): each triangle's box is kept (`CurveRow::slab`), so one that is nowhere near is passed by
  before its planes are made. It was over half of CTF_Fortress's tick in a profile.
- `grid.rs` `furthest` stops at the first side that shuts the ray out.

The worst tick of a match is 47 to 60 ms in every arena, once, as the match begins. Not looked into.

**Networking: the friend code** (`fio-net` `stun.rs`): the server asked for this machine's address on the Internet was `127.0.0.1:34780`,
a test's stand-in, so no code was ever found outside a test. It is `stun.l.google.com:19302`, as the wiki says; tests ask their own
(`fio_net::ask_for_addresses`).

**Found, not mended:**

- *The lamps' restless brushes are never forgotten* (`Shadows::restless`): a brush dragged once in the editor is drawn over the copy
  whenever something else moves by it. Its own triangles; the list is emptied with the program.
- *Two players on one screen* (read, not run): each view sets `shadows.eye` and picks its own lamps, so with more lamps than slots the
  two views may take each other's maps every frame (`gfx.rs`, `Picked::update_by`).
- *The light grid* (1.18 MB) is made and sent again in every frame in which a light's reach changes (`gfx.rs`, `build_again`).
- *Saves*: `Arms::shots` (which turn a weapon's pellets are at) and a monster's `leaps`, `leap_rest`, `lifting` and `blocks` are not in a
  save, so a loaded game may go on a little otherwise. A bot can stay `lifting` for good.
- *Networking*: too many wrong codes shut everybody out for ten seconds, whoever sent them, and that is asked before the code
  (`party.rs` `admit`); a piece that comes early is kept at any length (`udp.rs`); UPnP waits on the network thread and is not renewed;
  a hello does not prove the address it came from; the thread wakes every millisecond.
- *Smaller*: `explosions.scorches`, `LightTable.changes` and `caster_changes` are never trimmed; an uncaptured graphics error in simple
  lighting ends the program (`gfx.rs` `on_uncaptured_error`); the surface is set up again on every frame that could not be had; the
  decals' table is made again every frame of a fade; a game's `remember` is written only when Play ends.

Tests: `fio-app` `advanced_tests` (the sun's), `fio-sim` `swallow`, `fio-nav` `climbs`, `fio-net`.
