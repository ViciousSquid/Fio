<img src="https://github.com/user-attachments/assets/65cb6de0-45ba-4e96-b9e7-2e9a92aa910f" width="300">

#### Latest release is [3.6.0.0](https://github.com/ViciousSquid/Fio/releases/tag/3.6.0.0) for Windows, macOS, Linux and Android | [changelog](https://github.com/ViciousSquid/Fio/wiki/changelog)


**These pages describe Fio 4.0**, the version now being rewritten in Rust. It opens the same maps as 3.6. Deathmatch, plugins of your own and the Android player are *not in 4.0 yet*. Pages about 3.6's Python code say so at the top. What is new: see the [changelog](https://github.com/ViciousSquid/Fio/wiki/changelog).

## Start here

- [Fio Algebra and Verbs](https://github.com/ViciousSquid/Fio/wiki/Algebra-and-Verbs) - A world is a program, and its objects have verbs
- [Getting started & Basic Navigation](https://github.com/ViciousSquid/Fio/wiki/Getting-started--&-Basic-Navigation) — the editor, the views, Play
- [Basic concept: Brushes](https://github.com/ViciousSquid/Fio/wiki/Basic-concept:--Brushes) — boxes, angled brushes, faces, brush entities
- [Entities (Things)](https://github.com/ViciousSquid/Fio/wiki/Entities-(Things)) — the index of every entity type
- [Triggers & The I/O Logic System](https://github.com/ViciousSquid/Fio/wiki/Triggers-&-The-I-O-Logic-System) — making things happen
- [Building and Running from Source](https://github.com/ViciousSquid/Fio/wiki/Building-and-Running-from-Source) — building 4.0 with Rust, and 3.6 with Python
- [Testing and CI](https://github.com/ViciousSquid/Fio/wiki/Testing-and-CI) — testing 4.0, and 3.6's test tiers and workflows

## Editor

- [Property editor](https://github.com/ViciousSquid/Fio/wiki/Property-editor) · [Scene Hierarchy](https://github.com/ViciousSquid/Fio/wiki/Scene-Hierarchy) · [Asset Browser](https://github.com/ViciousSquid/Fio/wiki/Asset-Browser)
- [Logic Graph Editor](https://github.com/ViciousSquid/Fio/wiki/Logic-Graph-Editor) · [View Filters and VisGroups](https://github.com/ViciousSquid/Fio/wiki/View-Filters-and-VisGroups)
- [Terrain](https://github.com/ViciousSquid/Fio/wiki/Terrain) · [Cutscenes](https://github.com/ViciousSquid/Fio/wiki/Cutscenes) · [Autocaulk](https://github.com/ViciousSquid/Fio/wiki/Autocaulk)
- [Procedural level generator](https://github.com/ViciousSquid/Fio/wiki/Procedural-level-generator)
- [GUI Editor](https://github.com/ViciousSquid/Fio/wiki/GUI-Editor)
- [Surface Inspector and Texturing](https://github.com/ViciousSquid/Fio/wiki/Surface-Inspector-and-Texturing) · [Curves](https://github.com/ViciousSquid/Fio/wiki/Curves) · [Brush Groups](https://github.com/ViciousSquid/Fio/wiki/Brush-Groups)
- [Settings Window](https://github.com/ViciousSquid/Fio/wiki/Settings-Window) · [Docking, Layouts and Menus](https://github.com/ViciousSquid/Fio/wiki/Docking-Layouts-and-Menus) · [Missing Files](https://github.com/ViciousSquid/Fio/wiki/Missing-Files)
- [Debug console](https://github.com/ViciousSquid/Fio/wiki/Debug-console) · [Console commands](https://github.com/ViciousSquid/Fio/wiki/Console-commands)
- [System Monitor (SysMon)](https://github.com/ViciousSquid/Fio/wiki/System-Monitor-(SysMon)) · [Debug Tables](https://github.com/ViciousSquid/Fio/wiki/Debug-Tables)

## Entities

- [Player Start](https://github.com/ViciousSquid/Fio/wiki/Player-Start) · [LevelChanger](https://github.com/ViciousSquid/Fio/wiki/LevelChanger) · [Light](https://github.com/ViciousSquid/Fio/wiki/Light) · [Speaker](https://github.com/ViciousSquid/Fio/wiki/Speaker)
- [Monster](https://github.com/ViciousSquid/Fio/wiki/Monster) · [Navigation](https://github.com/ViciousSquid/Fio/wiki/Navigation) · [PathNodes](https://github.com/ViciousSquid/Fio/wiki/PathNodes) · [Spawner](https://github.com/ViciousSquid/Fio/wiki/Spawner)
- [Prop](https://github.com/ViciousSquid/Fio/wiki/Prop) · [Items](https://github.com/ViciousSquid/Fio/wiki/Items) · [Pickup](https://github.com/ViciousSquid/Fio/wiki/Pickup) (legacy)
- [Portal](https://github.com/ViciousSquid/Fio/wiki/Portal) · [Camera](https://github.com/ViciousSquid/Fio/wiki/Camera)
- [Doors and Movers](https://github.com/ViciousSquid/Fio/wiki/Doors-and-Movers) · [Gravity Volumes](https://github.com/ViciousSquid/Fio/wiki/Gravity-Volumes) · [Water](https://github.com/ViciousSquid/Fio/wiki/Water) · [Fog](https://github.com/ViciousSquid/Fio/wiki/Fog)
- [Mirrors](https://github.com/ViciousSquid/Fio/wiki/Mirrors) · [Decals](https://github.com/ViciousSquid/Fio/wiki/Decals) · [Effects, Explosions and Shaker](https://github.com/ViciousSquid/Fio/wiki/Effects-Explosions-and-Shaker) · [Light Volumes and Cookies](https://github.com/ViciousSquid/Fio/wiki/Light-Volumes-and-Cookies) · [Reflection Probe](https://github.com/ViciousSquid/Fio/wiki/Reflection-Probe)
- [Logic Entities](https://github.com/ViciousSquid/Fio/wiki/Logic-Entities) · [LogicState](https://github.com/ViciousSquid/Fio/wiki/LogicState) · [LogicTimer](https://github.com/ViciousSquid/Fio/wiki/LogicTimer) · [LogicDice](https://github.com/ViciousSquid/Fio/wiki/LogicDice) · [LogicSwap](https://github.com/ViciousSquid/Fio/wiki/LogicSwap) · [LogicCommand](https://github.com/ViciousSquid/Fio/wiki/LogicCommand)

## Engine

- [Fio Runtime Architecture](https://github.com/ViciousSquid/Fio/wiki/Fio-Runtime-Architecture) — one world, edited and run
- [Logic Thread](https://github.com/ViciousSquid/Fio/wiki/Logic-Thread) · [Monster AI Thread](https://github.com/ViciousSquid/Fio/wiki/Monster-AI-Thread) · [Physics](https://github.com/ViciousSquid/Fio/wiki/Physics)
- [Stable UUIDs](https://github.com/ViciousSquid/Fio/wiki/Stable-UUIDs) · [Spatial Grid](https://github.com/ViciousSquid/Fio/wiki/Spatial-Grid) · [Save Games](https://github.com/ViciousSquid/Fio/wiki/Save-Games)
- [Split‐Screen](https://github.com/ViciousSquid/Fio/wiki/Split%E2%80%90Screen) · [Multiplayer](https://github.com/ViciousSquid/Fio/wiki/Multiplayer) · [Networking](https://github.com/ViciousSquid/Fio/wiki/Networking)
- [Collision and Tool Textures](https://github.com/ViciousSquid/Fio/wiki/Collision-and-Tool-Textures) · [Change Journal](https://github.com/ViciousSquid/Fio/wiki/Change-Journal)

## Renderer

- [HD_High Renderer (3.6)](https://github.com/ViciousSquid/Fio/wiki/HD_High-Renderer) · [HD Sky and Daylight](https://github.com/ViciousSquid/Fio/wiki/HD-Sky-and-Daylight) · [Material Maps](https://github.com/ViciousSquid/Fio/wiki/Material-Maps)
- [Kiosk Mode and Native Presentation](https://github.com/ViciousSquid/Fio/wiki/Native-Kiosk-Presentation)
- [Renderer Technical overview](https://github.com/ViciousSquid/Fio/wiki/Renderer-Technical-overview) · [Renderer Development Guide](https://github.com/ViciousSquid/Fio/wiki/Renderer-Development-Guide)
- [RenderTable](https://github.com/ViciousSquid/Fio/wiki/RenderTable) · [EntityTable](https://github.com/ViciousSquid/Fio/wiki/EntityTable)
- [Cell Occlusion Culling](https://github.com/ViciousSquid/Fio/wiki/Cell-Occlusion-Culling)
- [Portal Rendering ‐ Technical Overview](https://github.com/ViciousSquid/Fio/wiki/Portal-Rendering-%E2%80%90-Technical-Overview)

## Formats

- [Map format (.json)](https://github.com/ViciousSquid/Fio/wiki/Map-format-(.json)) — map version 5
- [Game Code](https://github.com/ViciousSquid/Fio/wiki/Game-Code) — a game's own code, in a sandbox
- [`.fiopak` archive](https://github.com/ViciousSquid/Fio/wiki/.fiopak-archive) — portable worlds
- [settings.ini Reference](https://github.com/ViciousSquid/Fio/wiki/settings.ini-Reference) — every setting Fio reads

## Plugins and the player

- [Plugin API](https://github.com/ViciousSquid/Fio/wiki/Plugin-API) — 3.6's API; *not in 4.0 yet*
- [Deathmatch Plugin](https://github.com/ViciousSquid/Fio/wiki/Deathmatch-Plugin) · [BigWorld Plugin](https://github.com/ViciousSquid/Fio/wiki/BigWorld-Plugin) · [Tidy Plugin](https://github.com/ViciousSquid/Fio/wiki/Tidy-Plugin)
- [Fio Player (Android)](https://github.com/ViciousSquid/Fio/wiki/Fio-Player-(Android))
