# Wiki pages for Fio 4.0

Full replacements for the pages of the [Fio wiki](https://github.com/ViciousSquid/Fio/wiki). Every page changed, because each one names the version it applies to; no page is unchanged.

What 4.0 cannot do yet is marked. To find the marks once more features are in:

```bash
grep -n -i "not in 4.0 yet" *.md .fiopak-archive.md
```

## Uploading

In the Terminal, on a Mac or Linux:

```bash
cd ~/Desktop
git clone --depth 1 --filter=blob:none --sparse -b 4.0-RUST-REWRITE https://github.com/ViciousSquid/Fio.git fio-pages
git -C fio-pages sparse-checkout set wiki
git clone https://github.com/ViciousSquid/Fio.wiki.git
cd Fio.wiki
cp -R ../fio-pages/wiki/. .
rm README.md
mv Basic-concept--Brushes.md 'Basic-concept:--Brushes.md'
git add -A
git commit -m "Pages for Fio 4.0"
git push
```

`README.md` is not a wiki page: leave it out. The brushes page is called `Basic-concept:--Brushes.md` in the wiki; Windows allows no colon in a file's name, so it has none here. The `mv` puts it back; on Windows, paste that page's text into the wiki's own editor instead. The pictures in the wiki's `images` folder stay as they are.

## Pages

| Page | What changed |
|---|---|
| `.fiopak-archive.md` | replaced: what 4.0 does with packs and packages |
| `_Footer.md` | replaced: version line |
| `_Sidebar.md` | replaced: Fog and Mirrors added, Advanced renamed |
| `Algebra-and-Verbs.md` | replaced: version line only; the text still holds |
| `Asset-Browser.md` | replaced: 4.0 browser, mirror texture |
| `Autocaulk.md` | replaced: checked against 4.0, source files |
| `Basic-concept--Brushes.md` | replaced: mirrors, fog, carryable brushes; what cannot be edited yet |
| `BigWorld-Plugin.md` | replaced: part of Fio, streams from disk, cull distance |
| `Brush-Groups.md` | replaced: checked against 4.0, tree |
| `Building-and-Running-from-Source.md` | replaced: "In Fio 4.0" added at the top; the 3.6 text below is as it was |
| `Camera.md` | replaced: third person, `cam 1|2|3` |
| `Cell-Occlusion-Culling.md` | replaced: "In Fio 4.0" added at the top; the 3.6 text below is as it was |
| `Change-Journal.md` | replaced: "In Fio 4.0" added at the top; the 3.6 text below is as it was |
| `changelog.md` | replaced: a 4.0 entry at the top; the rest is as it was |
| `Collision-and-Tool-Textures.md` | replaced: mirror texture, source files, corner editing not yet |
| `Console-commands.md` | replaced: every command checked; new, removed and unavailable ones marked |
| `Curves.md` | replaced: 4.0 tools, no mirrors on curves |
| `Cutscenes.md` | replaced: image events, HUD fade |
| `Deathmatch-Plugin.md` | replaced: "In Fio 4.0" added at the top; the 3.6 text below is as it was |
| `Debug-console.md` | replaced: 4.0 console; Python developer part removed |
| `Debug-Tables.md` | replaced: rewritten for 4.0's window and export |
| `Decals.md` | replaced: checked against 4.0 |
| `Docking-Layouts-and-Menus.md` | replaced: menus as in 4.0, tool windows, dimmed items |
| `Doors-and-Movers.md` | replaced: checked against 4.0 |
| `Effects-Explosions-and-Shaker.md` | replaced: source files |
| `Entities-(Things).md` | replaced: index and links for 4.0 |
| `EntityTable.md` | replaced: "In Fio 4.0" added at the top; the 3.6 text below is as it was |
| `Fio-Player-(Android).md` | replaced: "In Fio 4.0" added at the top; the 3.6 text below is as it was |
| `Fio-Runtime-Architecture.md` | replaced: "In Fio 4.0" added at the top; the 3.6 text below is as it was |
| `Fog.md` | new: fog brushes and distance fog |
| `Game-Code.md` | new: a game's own code, the sandbox, the SDK |
| `Getting-started--&-Basic-Navigation.md` | replaced: keys, bottom bar, layout, what is missing |
| `Gravity-Volumes.md` | replaced: checked against 4.0 |
| `GUI-Editor.md` | replaced: keys and lock screens, pictures and GIFs, dark screens |
| `HD-Sky-and-Daylight.md` | replaced: drifting clouds, picking a panorama |
| `HD_High-Renderer.md` | replaced: renamed Advanced; choosing it, settings, light grid |
| `Home.md` | replaced: 4.0 note, Fog and Mirrors, renamed pages |
| `Items.md` | replaced: coins by default, checked against 4.0 |
| `LevelChanger.md` | replaced: checked against 4.0 |
| `Light.md` | replaced: limits and shadows |
| `Light-Volumes-and-Cookies.md` | replaced: checked against 4.0 |
| `Logic-Entities.md` | replaced: inputs and outputs |
| `Logic-Graph-Editor.md` | replaced: follows the map |
| `Logic-Thread.md` | replaced: "In Fio 4.0" added at the top; the 3.6 text below is as it was |
| `LogicCommand.md` | replaced: allowed commands |
| `LogicState.md` | replaced: checked against 4.0 |
| `LogicTimer.md` | replaced: inputs added |
| `Map-format-(.json).md` | replaced: new keys in 4.0 |
| `Material-Maps.md` | replaced: how 4.0 makes maps, limit, `r_parallax` |
| `Mirrors.md` | new: mirrors, how to make them, what shows |
| `Missing-Files.md` | replaced: no scan at load yet |
| `Monster.md` | replaced: gore levels |
| `Monster-AI-Thread.md` | replaced: "In Fio 4.0" added at the top; the 3.6 text below is as it was |
| `Native-Kiosk-Presentation.md` | replaced: rewritten: F1, one window, setting without effect |
| `Navigation.md` | new: meshes, patrols and mover paths, showing them in Play |
| `PathNodes.md` | replaced: inputs added |
| `Physics.md` | replaced: carryable brushes, throw and mass rules; Python tools removed |
| `Pickup.md` | replaced: coins |
| `Player-Start.md` | replaced: checked against 4.0 |
| `Plugin-API.md` | replaced: "In Fio 4.0" added at the top; the 3.6 text below is as it was |
| `Portal.md` | replaced: checked against 4.0, mirrors |
| `Portal-Rendering-‐-Technical-Overview.md` | replaced: "In Fio 4.0" added at the top; the 3.6 text below is as it was |
| `Procedural-level-generator.md` | replaced: window beside the view, open-view start |
| `Prop.md` | replaced: carrying, throwing |
| `Property-editor.md` | replaced: tabs and fields as in 4.0 |
| `Reflection-Probe.md` | replaced: how 4.0 takes the picture |
| `Renderer-Development-Guide.md` | replaced: "In Fio 4.0" added at the top; the 3.6 text below is as it was |
| `Renderer-Technical-overview.md` | replaced: "In Fio 4.0" added at the top; the 3.6 text below is as it was |
| `RenderTable.md` | replaced: "In Fio 4.0" added at the top; the 3.6 text below is as it was |
| `Save-Games.md` | replaced: checked against 4.0 |
| `Scene-Hierarchy.md` | replaced: tree, tags on several rows |
| `Settings-Window.md` | replaced: every setting, and which are not read yet |
| `settings.ini-Reference.md` | replaced: every key, and which are not read |
| `Spatial-Grid.md` | replaced: "In Fio 4.0" added at the top; the 3.6 text below is as it was |
| `Spawner.md` | replaced: inputs added |
| `Speaker.md` | replaced: heard from the camera |
| `Split‐Screen.md` | replaced: "In Fio 4.0" added at the top; the 3.6 text below is as it was |
| `Stable-UUIDs.md` | replaced: Python parts removed |
| `Surface-Inspector-and-Texturing.md` | replaced: 4.0 tools, what is missing |
| `System-Monitor-(SysMon).md` | replaced: 4.0's lines |
| `Terrain.md` | replaced: the four tabs, strata and solid walls, terrains stacked on one another, the Vertex, Edge and Face tools, heightmap export |
| `Testing-and-CI.md` | replaced: "In Fio 4.0" added at the top; the 3.6 text below is as it was |
| `Tidy-Plugin.md` | replaced: "In Fio 4.0" added at the top; the 3.6 text below is as it was |
| `Triggers-&-The-I-O-Logic-System.md` | replaced: inputs and outputs filled in, validation |
| `View-Filters-and-VisGroups.md` | replaced: checked against 4.0 |
| `Water.md` | replaced: joined water, source files |
