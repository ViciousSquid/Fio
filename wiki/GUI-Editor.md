> Applies to Fio 3.6.0.0.

# GUI Editor

<img src="images/gui-editor/gui-face-terminal-green.png" width="600" alt="A green terminal GUI on a brush face, seen in the game, with the button under the cursor in inverse video">

A **GUI face** is a brush face that works as an interactive screen, in the manner of Doom 3's in-world GUIs. It shows text, buttons, images and lists, glows with its own light, and the player uses it by aiming at it and pressing **Use** or **Fire**. Its buttons fire [I/O](https://github.com/ViciousSquid/Fio/wiki/Triggers-&-The-I-O-Logic-System) outputs on the brush, and its text and conditions read [LogicState](https://github.com/ViciousSquid/Fio/wiki/LogicState) stores, so a screen can drive the world and show what the world is doing.

The map is the program here, as everywhere in Fio: there are no GUI files and no new entity type. The GUI is part of the brush. Paint a face with the `tools/gui` texture, open the **GUI Editor** for it, lay the screen out, and wire its buttons with I/O as you would any other output.

| | |
| :--- | :--- |
| Layout model, bindings, baking | `engine/gui_surface.py` (no Qt, no GL) |
| Drawing the screens in the 3D view | `engine/gui_surface_gl.py` |
| Aiming and pressing in play | `engine/logic_gui.py` (`LogicGui`, run by the [Logic Thread](https://github.com/ViciousSquid/Fio/wiki/Logic-Thread)) |
| The GUI Editor window | `editor/gui_editor.py` |
| The brush's GUI inputs and outputs | `editor/io_system.py` (entity I/O providers) |
| Stored in the map | `brush['gui_faces'][face]`: one layout per face (a Prop's in `properties['gui_faces'][material]`) |
| Open it | Surface Inspector → **GUI** (beside **Pick**, on a `tools/gui` face); a Prop's Properties → **Edit GUI...** for a [model's screen](#guis-on-models) |
| Screens on models | `engine/gui_models.py` |

## Putting a GUI on a face

1. **Make the screen's brush.** Any brush works: a thin box on a wall is the usual choice, and an angled brush's face works too. The screen covers the **whole face**, so size the face to the screen you want.
2. **Paint the face with `tools/gui`.** In the [Asset Browser](https://github.com/ViciousSquid/Fio/wiki/Asset-Browser)'s Textures tab, open the `tools` folder and select `gui`: the light blue texture with a white border and **GUI** written on it. Press **FACE** to switch on Face Mode, click the face in the 3D view, and apply the texture to it.
   - The texture only marks the face as a screen. A GUI ignores the face's texture mapping, so there is no need to **FIT** it.
   - The other faces of the brush keep their own textures. A brush can carry a GUI on several faces, each with its own layout.
3. **Open the GUI Editor.** Press **INSPECT** (or **T**) to open the Surface Inspector for the face. Its **GUI** button, beside **Pick**, is ghosted on other faces and turns light blue on a `tools/gui` face. Press it. The first time, the editor gives the face an empty GUI whose canvas has the face's proportions.
4. **Lay the screen out** (see [The GUI Editor](#the-gui-editor) below). The 3D view shows every change as you make it.
5. **Wire its buttons.** Select a button. Its **Actions** box, at the bottom of the Properties tab, names the output it fires (`On<Name>`) and adds connections with the I/O editor's own dialog. The brush's I/O tab lists the same outputs.
6. **Press Apply.** If the face is a different shape from the GUI, the editor offers to resize the brush (see [The shape of the face](#the-shape-of-the-face)). Then it closes.
7. **Play**, walk up to the screen, aim at a button and press **Use** or **Fire**.

## GUIs on models

A model can carry a screen too. A [Prop](https://github.com/ViciousSquid/Fio/wiki/Prop) whose OBJ model has a material drawn with the GUI texture is a GUI screen, exactly as a `tools/gui` brush face is (`engine/gui_models.py`).

<img src="images/gui-editor/gui-screen-models.png" width="600" alt="The three screen models: a beige CRT with a brown bezel, a black flat panel on a stand and a standing information kiosk">

Three ship in the office models pack, `assets/models_office.fiopak` (the Asset Browser lists them under Models like loose files), ready to place (front +Z, at scale `[1, 1, 1]`):

| Model | Looks like | Screen |
| :--- | :--- | :--- |
| `Retro_CRT_Monitor.obj` | A low-poly beige desk CRT with a bezel round the screen, on a stand | 4:3, 30 x 22.5 |
| `Flat_Panel_Monitor.obj` | A black flat panel on a metal stand (built by `tools/make_gui_screen_models.py`, which writes it into the pack) | 16:9, 53.2 x 29.9 |
| `Info_Kiosk.obj` | A low-poly black standing information display, the player's height, on a pedestal | 9:16 portrait, 34 x 60.4, at eye level, leaning back a little |

To use one, place it (Asset Browser → Models, or a Prop's **Model** row), then press **Edit GUI...** on the **GUI Screen** row of its Properties. The GUI Editor opens on the screen, with a new GUI whose canvas is the screen's shape, and everything else is as for a face: its buttons fire `On<Name>` on the **Prop**, the Prop's I/O tab lists them, the GUI inputs (`SetGuiText`, `GuiOff`, `ToggleGui`...) reach it, and it is aimed at, used through portals and kept by save games in the same way.

**No second bezel.** The model is the monitor, with its own bezel round the screen, so a GUI put on a model's screen (new, pasted or loaded) has the terminal style's bezel switched off: the glass reaches the model's bezel. The screen settings' **Bezel** box puts it back for a model with none.

**A screen with no GUI is dark in Play.** Leave a model's screen without a GUI and it shows the `tools/gui` texture while you edit, and a dark, switched-off screen in Play. A GUI switched off with `GuiOff` looks the same.

**Making your own.** Give the screen its own material in the MTL with the GUI texture, white so the GUI shows as it is:

```
newmtl screen
Kd 1.00 1.00 1.00
map_Kd tools/gui.png
```

(A material *named* `tools/gui` works too.) Then:

- **Map the whole texture onto the screen**: texture (0, 1) at the screen's top left, (1, 0) at its bottom right. The texture coordinates place the GUI, so the GUI reads the right way up however the model is turned; mapping only part of the texture shows only that part of the GUI.
- **Keep the screen flat.** The GUI is drawn on the screen's plane; its outline is the outline of its texture coordinates. Model a curved CRT's glass as a flat screen set into the bezel.
- **Face it the way it is seen.** The screen's front is the side its triangles wind counter-clockwise, as for any model face; only the front can be used.

The screen moves, turns and scales with the Prop (its `rotation`, `scale` and a [Rotate](https://github.com/ViciousSquid/Fio/wiki/Prop) animation's turn), and the Prop's own collision never hides its screen from the player's aim. OBJ models only; a model can have several screens, each its own material, and **Edit GUI...** then offers a list of them.

`maps/gui_screens_test.json` has all three, and a fourth screen left without a GUI.

## The GUI Editor

<img src="images/gui-editor/gui-editor-modern.png" width="900" alt="The GUI Editor with an elevator panel: the canvas on the left, the Properties tab on the right">

The GUI Editor is a window of its own. There is one per face: opening a face whose editor is already open brings that window forward. Every edit goes straight onto the brush, so the 3D view shows it as it is made. Each burst of edits, ended by a pause of 0.6 seconds, is one undo step.

**It is WYSIWYG.** The canvas shows the very image the game draws on the face (`gui_surface.bake`), with animations moving and LogicState values and parameters filled in. The selection is drawn over it.

### Toolbar

| Control | What it does |
| :--- | :--- |
| **Dup** | Duplicates the selected element (**Ctrl+D**) |
| **Up** / **Down** arrows | Draws the element later (over the others) or sooner (under them) |
| **Grid** | Snap to grid, show the grid, and the grid step (2, 4, 8, 16 or 32 GUI pixels) |
| Page list | The page being viewed (see [Pages](#pages)) |
| **Page** | Add, rename or delete a page |
| **Preview** | Hover and press as the player will. The status line says which outputs a press fires. A button that goes to a page shows that page; this changes only what the editor shows, not the page the map starts on |
| **GUI** | **New GUI**: replace this face's GUI with a blank one shaped like the face (one undo step). **Copy GUI** and **Paste GUI**: carry this GUI to another face. **Save GUI As...** and **Load GUI...**: keep it as a `.fiogui` file in `assets/gui` and put it on any face, in any map (see [One GUI, many screens](#one-gui-many-screens)) |
| Panel button (right) | Shows or hides the right-hand column. Dragging the divider does the same |

### Canvas

- **Click** an element to select it. **Drag** it to move it, or drag its orange handles to resize it.
- **Arrow keys** nudge it 1 pixel; **Shift+arrows** nudge it a grid step.
- **Double-click** an element to edit its text.
- Click empty canvas to show the **screen settings**.

### The right-hand column

The column has two tabs.

- **Properties**: the selected element's settings, or the screen's when nothing is selected. A click on the canvas always shows this tab.
- **Elements**: every element, top of the list drawn last. Each row shows the element's name, type, page (`@Page`) and output (`-> OnName`); `~` marks an animated element. Click a row to select the element; double-click it to also open its Properties.

Under both tabs is a bar:

| Button | What it does |
| :--- | :--- |
| **+** (green, left) | Adds a Text, Button, Image or List element in the middle of the canvas, on the page being viewed |
| **−** (red, left) | Deletes the selected element (also **Delete**) |
| **Apply** (orange, right) | Finishes editing (see [Apply](#apply)) |

<img src="images/gui-editor/gui-editor-elements-tab.png" width="700" alt="The Elements tab listing every element of a terminal GUI">

### Apply

**Apply**, the orange button at the right of the bar under the tabs, finishes editing. Every edit is already on the brush, so Apply only checks the face's shape and closes the editor. Closing the window makes the same check.

## Elements

| Element | Shows | Used by the player |
| :--- | :--- | :--- |
| **Text** | Text, with `{store.key}` and `{param.name}` filled in. `\n` starts a new line. **Strip behind it** puts it on a solid strip of its own colour, the size of the element: a banner across the top, white on black | No |
| **Button** | A labelled button. Darkened while it is disabled, so it plainly cannot be pressed. **Cut corner** cuts one corner off at 45 degrees and squares the other three; the cut-off corner is neither lit nor pressed. **Action** makes it a keypad key (see [Keypads](#keypads)) | Fires `On<Name>` on the brush; may go to a page; a keypad key types, clears or enters |
| **Image** | A texture (a path under `assets/textures`) or one of Fio's symbols | No |
| **List** | Rows of text; the selected row is lit | Choosing a row selects it and fires `On<Name>Select`, with the row's text as the value; a row may go to a page. With **Output per row** ticked, each row also fires an output of its own (see below) |
| **Split-flap board** | A grid of split-flap cells, like an old airport departures board, showing its **Board text** (see [Split-flap boards](#split-flap-boards)) | No |

Fio's symbols are drawn rather than loaded: `@arrow_up`, `@arrow_down`, `@arrow_left`, `@arrow_right`, `@chevron_up`, `@chevron_down`, `@dot` and `@block` (a solid block, for a terminal cursor). **Repeat** draws a symbol several times along its direction.

Text, buttons and lists on a modern screen pick their **Font** from the fonts decals use: Fio UI, Fio UI Bold, Rushford Clean, O.K. Retro, Hornet Display, LCD AT&T Phone Time/Date, VT323, and any other font put in `assets/fonts`. A terminal draws everything in its own font.

Every element has a **Name**. It names the button's or list's output and is how the GUI inputs find the element. Every element also has a position and size (**X Y**, **W H**) in GUI pixels from the canvas's top left.

### When: showing and greying out

| Field | Meaning |
| :--- | :--- |
| **Visible** | Off hides the element. `ShowElement` / `HideElement` set it |
| **Visible if** | A condition: the element is drawn only while it holds |
| **Enabled** (buttons, lists) | Off greys the element out: a press fires nothing. `EnableElement` / `DisableElement` set it |
| **Enabled if** (buttons, lists) | A condition: the element can be used only while it holds |

A condition reads one LogicState key:

| Condition | Holds when |
| :--- | :--- |
| `lift.busy` | the key's value is true: not `false`, `0`, `no`, `off`, `null` or empty |
| `!lift.busy` | the key's value is false |
| `lift.floor == 3` | the comparison is true. Operators: `==` `!=` `>` `<` `>=` `<=` |

A condition that reads a key nobody has set does not hold. An empty condition always holds.

### Showing values

`{store.key}` anywhere in a text, a button's label or a list row shows that key of a LogicState store, and updates when the value changes. `FLOOR {lift.floor}` shows `FLOOR 2` while the `lift` store's `floor` is 2. In the editor, values come from the LogicState's designer defaults (`initial_data`); in play, from the running store.

Two more stores are built in:

- `{param.name}`: one of this face's own [parameters](#one-gui-many-screens).
- `{gui.page}`: the page the GUI is showing.

### Reading the world

A store name that is no LogicState reads the map itself, so a screen can show and grey out by anything without a LogicState written for it (`engine/gui_bindings.py`). `store` is looked for in this order:

1. `param` and `gui`: the face's own parameters and page.
2. A **LogicState** of that name.
3. **`player`**, or a source a plugin adds ([Plugin API](https://github.com/ViciousSquid/Fio/wiki/Plugin-API)).
4. An **entity** of that name: any Thing or brush.

In play the entity is the live one; in the editor, the authored one, so the GUI Editor shows what the map starts with.

| Entity | Keys |
| :--- | :--- |
| Any | `name`, `type`, `enabled` / `disabled`, `hidden` / `visible`, `x` `y` `z`, and any of its properties (`{Gravity_Zone.gravity_direction}`) |
| Portal | `active` (also `open`, `enabled`), `target` |
| Spawner | `spawned` (also `count`), `max`, `remaining` (missing when unlimited), `full`, `spawn_type` |
| Door | `state` (`open`, `closed`, `opening`, `closing`), `open`, `closed`, `moving` |
| Mover | `node` (the PathNode it last reached), `target` (the one it is heading for, while it moves), `waiting`, `moving` |
| Monster | `health`, `dead`, `alive` |
| A brush or Prop with GUIs | `gui_on` (its screen is switched on), `gui_page` (the page it shows) |
| `player` | `health`, `max_health`, `armor`, `dead`, `alive`, `keys`, `key_count`, `has_<key>`, `x` `y` `z` |

So **Enabled if** `!Spawner.full` greys out a SPAWN button once the spawner has made its last, and a text `PORTALS {Portal_A.active}` follows the portal however it is opened.

### Animation

| Animation | Effect | Speed |
| :--- | :--- | :--- |
| `scroll_up`, `scroll_down`, `scroll_left`, `scroll_right` | The element's picture scrolls inside its box and wraps round | GUI pixels per second |
| `blink` | The element flashes on and off | Times per second |

Animations are drawn by the view's shader and never re-bake the screen. Scrolling `@arrow_up` arrows with **Visible if** `lift.busy == true` make a lift's "moving" indicator.

### Split-flap boards

A **Split-flap board** is a grid of cells (**Rows** x **Columns**), each a drum of flaps on an axle. Give it new text and every cell turns, one flap at a time and always the same way round, through `space A-Z 0-9 . , - : / ' ! ? + &` until it reaches its new character. The whole board starts together, and the letters land one by one: a cell close to its letter stops first, one with far to go (a digit) last. The flaps fall in 3D: each one tips out of the screen, catches the light as it turns and lands on the flap below with a small bounce. As it turns the board clatters from where it hangs, louder the more flaps are falling (**Clatter as it turns**; the sound is `assets/sounds/splitflap_*.wav`).

* **Board text**: one line per row in the editor, stored with `|` between rows. Lower case is shown in capitals, and a character not on the drum is a blank. `{store.key}` and `{param.name}` are filled in, so a board can show live values.
* **Align**: left, centre or right in each row.
* **Flaps a second**: how fast each cell turns (10 by default; each cell's motor differs a little).
* **Flaps**, **Letters** and **Case**: the colours of the flaps, their characters and the board's case.

**Changing it in play.** `SetGuiText` with `<name>,<text>` sends a board new text, rows split by `|`: a trigger's `OnTrigger` to the board's brush, input `SetGuiText`, parameter `Flaps,LONDON  14:05|PARIS  14:20`. A new text sent while the board is still turning carries on from what it shows. Any output can do it: a timer, a button or list row on another screen, a plugin.

`maps/splitflap_test.json` (built by `tools/make_splitflap_test_map.py`) is a departures hall: its board starts blank, a timer sends it the morning's departures a moment in, and the desk's list (one output per row) sends it other schedules.

## Pages

A GUI can have several pages: screens to move between, such as a menu, a log list and a log entry. **Page** → **Add page...** adds one. The first time, it also turns the GUI so far into a page called **Main**.

- Each element's **Page** is the page it is on, or **(every page)**: a header or a frame that stays on all of them. New elements go on the page being viewed.
- A button's **Go to page** shows that page when the button is pressed (after firing its output).
- A list row written `text => Page` shows `text` and, when chosen, goes to `Page`. For example: `Read log 0451 => Log0451`.
- **Start page** (screen settings) is the page the map starts on.
- Input `SetGuiPage` shows a page from I/O. Output `OnGuiPage` fires when the page changes, with its name as the value.

Renaming a page updates every element, button and list row that names it. Deleting a page deletes the elements only on it.

## Styles

<img src="images/gui-editor/gui-editor-terminal.png" width="900" alt="The GUI Editor with a green terminal GUI">

The screen settings' **Style** chooses how the whole screen looks.

### Modern

Colours, fonts and rounded buttons as set on each element.

| Screen setting | Meaning |
| :--- | :--- |
| **Width**, **Height** | The canvas in GUI pixels. **Match the face's shape** sets them to the face's proportions |
| **Background**, **Background image** | A colour, and a texture drawn over it like a decal |
| **Border**, **Border width** | A frame round the screen |
| **Rotation** | 0, 90, 180 or 270 degrees: which way is up on the face |
| **Show a cursor while aimed at** | The dot that follows the player's aim |

On a wall, the GUI's up is the world's up; on a floor or ceiling it is north (+Z). **Rotation** turns it.

### Terminal

An old CRT terminal, after the screens in *Alien* (1979):

- one phosphor colour, **green** or **amber**, on dark glass;
- one monospaced face, [VT323](https://fonts.google.com/specimen/VT323) by default, after the DEC VT320's characters;
- thin line boxes, and inverse video for the selected list row and the button under the cursor;
- glow, grain and scanlines;
- a vintage plastic **bezel** round the glass.

<img src="images/gui-editor/gui-face-terminal-amber.png" width="600" alt="The same terminal in amber">

| Screen setting | Meaning |
| :--- | :--- |
| **Phosphor** | `green` or `amber` |
| **Columns** | Characters across the canvas: the text size follows (default 48) |
| **Font** | The terminal's typeface (default VT323) |
| **Vintage bezel round the glass**, **Bezel colour** | The plastic surround. Elements under it are hidden by it |

On a terminal, an element's colour sets only how bright it is, from a third to full. Text has three more options: **Line box round it**, **Inverse video** (a lit bar with dark text, for a title strip) and **Double size**. Lists have **Line box round it**. Long text wraps to its box; a single line sits in the middle of its box.

## Wiring a GUI with I/O

A brush with a GUI face gets these outputs and inputs in the I/O editor and the [Logic Graph Editor](https://github.com/ViciousSquid/Fio/wiki/Logic-Graph-Editor), besides those it already has.

### Outputs

| Output | Fired when | Value |
| :--- | :--- | :--- |
| `On<Name>` | Button *Name* is pressed (a name already starting with `On` is kept as it is) | — |
| `On<Name>Select` | A row of list *Name* is chosen | The row's text |
| `On<Name><Row>` | Row *Row* of list *Name* is chosen (with **Output per row** ticked) | The row's text |
| `OnGuiFocus` | The player starts aiming at the screen | — |
| `OnGuiBlur` | The player stops aiming at it | — |
| `OnGuiPage` | The screen shows another page | The page's name |
| `OnGuiPress` | Any button is pressed or list row chosen | The element's name |

### Inputs

| Input | Parameter | Effect |
| :--- | :--- | :--- |
| `SetGuiText` | `element,text` | Sets an element's text (`\n`: a new line) |
| `ShowElement` / `HideElement` | element name | Shows or hides it |
| `EnableElement` / `DisableElement` | element name | Lets a button or list be used, or greys it out |
| `SetGuiBackground` | a texture, or empty | The screen's background image |
| `SelectListItem` | `list,row` | Selects a row, by number from 0 or by its text |
| `SetGuiParam` | `name=value` | Sets a parameter |
| `SetGuiPage` | page name | Shows that page |
| `GuiOn` / `GuiOff` / `ToggleGui` | — | Shows the screen, or blanks it (drawn dark and not usable) |
| `ToggleElement` | element name | Shows it if hidden, hides it if shown |
| `PressElement` | element name, or `list,row` | Presses the button, or chooses the row, as the player would: its outputs fire |
| `SetListItems` | `list,row\|row\|row` | Replaces a list's rows |
| `AddListItem` | `list,row` | Adds a row at the end |
| `ClearList` | list name | Empties the list |

**An output per row.** Tick **Output per row** in a list's properties and each row fires an output of its own as well as `On<Name>Select`, so each row can be wired to something different without testing the value. A row's output is named from its text's letters and digits: in list `Floors`, row `Lobby` fires `OnFloorsLobby` and row `Floor 2` fires `OnFloorsFloor2`. A row with no letters or digits, or with the same name as a row above it, fires `On<Name>Row<n>`, counting from 1. The **Actions** box then has a chooser: pick the list's own output or a row's to see and add its connections. Renaming a row renames its output, so wire it once the rows are settled.

A parameter can carry the value of the output that fires it: `{value}` in it is replaced by that value. `OnLogsSelect` → `SetGuiText` with `Status,You chose {value}` shows the row chosen.

Changes made through I/O stay after Stop, as Fio's other I/O writes do.

### Example: a three-floor lift

A `Lift` mover with PathNodes `Floor1` to `Floor3`, and a LogicState `lift` with keys `floor` and `busy`. The panel's GUI:

- Text **FLOOR {lift.floor}**.
- Image `@arrow_up`, animation `scroll_up`, **Visible if** `lift.busy == true`.
- Buttons `Floor1`, `Floor2` and `Floor3`, each **Enabled if** `lift.busy == false`.

The wiring:

| Source | Output | Target | Input | Parameter |
| :--- | :--- | :--- | :--- | :--- |
| panel brush | `OnFloor2` | `lift` (LogicState) | `SetValue` | `busy=true` |
| panel brush | `OnFloor2` | `lift` (LogicState) | `SetValue` | `floor=2` |
| panel brush | `OnFloor2` | `Lift` | `MoveToPathNode` | `Floor2` |
| `Lift` (mover) | `OnPathNodeReached` | `lift` (LogicState) | `SetValue` | `busy=false` |

`Floor1` and `Floor3` are wired the same way. While the lift moves, the buttons grey out, the arrows scroll and the panel shows the floor it is going to. When it arrives, the buttons can be used again.

### Example: a control room

`maps/gui_control_test.json` (built by `tools/make_gui_control_test_map.py`) has one panel, `Control_Panel`, that works the room with plain I/O, and shows what it has done by [reading the world](#reading-the-world):

| Button | Output | Target | Input | The panel shows |
| :--- | :--- | :--- | :--- | :--- |
| PORTALS | `OnPortals` | `Portal_A` | `Toggle` | OPEN or CLOSED, by `Portal_A.active` |
| SPAWN | `OnSpawn` | `Spawner` | `Spawn` | `{Spawner.spawned} / {Spawner.max}`; greyed out by `!Spawner.full` |
| GRAVITY | `OnGravity` | `Gravity_Zone` | `FlipGravity` | `PULL {Gravity_Zone.gravity_direction}` |
| DOOR | `OnDoor` | `door` | `Toggle` | `{door.state}` |

No LogicState is needed. Any input of any entity can be wired this way: a portal's `Enable`, a spawner's `SetSpawnType`, a gravity volume's `SetGravity`, a light's or a mover's inputs.

## In play

<img src="images/gui-editor/gui-face-modern.png" width="400" alt="A modern GUI in the 3D view, with the cursor on the Floor 3 button">

- A screen is **focused** while the player aims at it from within 128 units (`gui_surface.USE_REACH`) and nothing solid is in the way. Only the front of the face can be used.
- The **cursor** follows the aim, and the button or list row under it is highlighted: lightened on a modern screen, in inverse video on a terminal. Coming onto a button that can be pressed plays a gentle beep (`assets/sounds/gui_beep.wav`); a greyed-out one stays silent.
- **Use** or **Fire** presses what is under the cursor. The press is the screen's alone: a door or use-trigger behind the screen does not also open, and no shot is fired. A greyed-out button takes the press and fires nothing.
- A blanked screen (`GuiOff`) cannot be focused.
- **Through portals.** A screen seen through an open portal is drawn there, and can be aimed at and used through it; the reach counts the way to the portal and on from its partner.
- **Save games** keep what I/O did to a screen: its page, parameters, texts, lists, what is shown and greyed out, and whether it is on.

## One GUI, many screens

GUIs are made to be reused across a map.

- **Parameters.** The screen's settings (click an empty part of the canvas) → **Parameters** holds `name=value` lines, one per line, which a text shows as `{param.name}`. Make the GUI once with `{param.title}` in its header, then give each face its own title.
- **Copy GUI / Paste GUI** (the **GUI** menu) carries a whole GUI from one face to another, ready to have its parameters changed.
- **Save GUI As... / Load GUI...** (the **GUI** menu) keeps a GUI as a `.fiogui` file, offered in `assets/gui`, and puts it on another face, in this map or any other. Loading is one undo step. The face keeps its own copy, so the map never needs the file, and changing one does not change the other. `assets/gui/lift_tablet.fiogui` is the tablet from `Elevator_Test`.
- **SetGuiParam** changes a parameter from I/O.

A brush that is a mover carries its screens with it: a panel inside a lift car moves and turns with the car.

### Example GUIs

`assets/gui` comes with ready-made screens to load (**GUI > Load GUI...**) and wire up. They are rebuilt by `tools/make_example_guis.py`.

<img src="images/gui-editor/example-guis.png" width="900" alt="The example GUIs: call button, door control, light switch, confirm, keypads, a lock screen, counter, information and warning signs, a menu with pages, a green monitor readout and green and amber terminals">

| File | What it is | Outputs | Change with |
| :--- | :--- | :--- | :--- |
| `call_button` | One big CALL button | `OnCall` | |
| `door_control` | OPEN and CLOSE under a banner | `OnOpen`, `OnClose` | `{param.title}`; `SetGuiText "Status,..."` |
| `light_switch` | ON and OFF | `OnLightsOn`, `OnLightsOff` | `{param.title}` |
| `confirm` | A question with YES and NO | `OnYes`, `OnNo` | `{param.message}` |
| `keypad` | A door keypad: keys 0-9, CLR and OK under the code typed so far. It checks the code itself (see [Keypads](#keypads)) | `OnCodeCorrect`, `OnCodeWrong` (and each key's `OnKey0` … `OnKey9`, `OnClear`, `OnEnter`) | `{param.code}` (1234); `mask=yes` shows stars |
| `keypad_retro` | The same keypad in green on an old monitor (`decals/compscreen01`) | as `keypad` | as `keypad` |
| `lock_screen` | A door sign: LOCK, SECURITY DOOR, the zone, RESTRICTED ACCESS and a red LOCKED strip | | `{param.title}`, `{param.zone}`, `{param.notice}`; `HideElement Locked` + `ShowElement Unlocked` turn it green |
| `counter` | A number between - and + | `OnDecrease`, `OnIncrease` | `{param.label}`; `SetGuiText "Value,..."` |
| `info_sign` | A banner and a paragraph | | `{param.title}`, `{param.text}` (`\n` for a new line) |
| `warning_sign` | A blinking WARNING banner | | `{param.text}` |
| `menu` | Pages: STATUS and LOGS from a main page, each with BACK | `OnLogsSelect` (the row's text) | `{param.title}`; `SetGuiText "Status,..."`; `SetListItems "Logs,..."`, `AddListItem "Logs,..."` |
| `crt_status` | A green systems readout on the old monitor, with ACK | `OnAcknowledge` | `{param.title}`, `{param.status}` |
| `terminal_mail` | A green terminal: an inbox, each message on its own page | `OnItemsSelect` | Edit the rows and pages in the GUI Editor |
| `terminal_notes` | An amber terminal: notes, the same way | `OnItemsSelect` | Edit the rows and pages in the GUI Editor |

`lift_tablet` is the tablet from `Elevator_Test`: buttons `Floor1`-`Floor3` (`OnFloor1`-`OnFloor3`) under a `Floor` banner and a `Status` line. Its buttons' **Enabled if** is `!Lift_Ride.enabled`, so they grey out while that map's `Lift_Ride` relay is on; change it to your own relay, or leave it, and on a map with no `Lift_Ride` the buttons are always usable.

The old monitor (`decals/compscreen01`) is only used for green screens, and only for some: `terminal_mail` keeps the terminal look. Everything on it stays inside the monitor's glass.

### Keypads

A button's **Action** makes it a keypad key: **type** adds its **Value** to what has been typed, **clear** empties it and **enter** checks it against the screen's parameter `code`. Enter fires `OnCodeCorrect` or `OnCodeWrong` on the brush (the value: what was typed) and shows `ACCESS GRANTED` or `WRONG CODE` (the parameters `correct_message` and `wrong_message` change them). The keypad writes the parameters `entry` (what to show: stars while `mask` is yes), `typed` and `message`, so a text `{param.entry}` shows the code as it is typed. A keypad takes no more keys than its code is long.

So a keypad door needs one wire. In `maps/button_test.json` (built by `tools/make_button_test_map.py`), the keypad's `OnCodeCorrect` opens the locked `door` and turns the lock screen from LOCKED to UNLOCKED. The code is 1234.

Leaving **Preview** in the GUI Editor forgets what was typed.

## The shape of the face

The `tools/gui` texture is square, but a GUI can be any shape. A GUI drawn on a face of another shape is stretched to fit. When you press **Apply** (or close the editor) and the face's proportions differ from the GUI's by more than 2%, the editor asks whether to **resize the brush**:

- the face keeps its width, and the brush keeps its depth: only the face's height changes;
- a wall keeps its **bottom edge**, so it grows or shrinks upward and never sinks into the floor;
- a floor or ceiling keeps its **centre**.

The resize is one undo step. Answer **No** to leave the brush alone; the editor will not ask again until the GUI or the face changes shape. An angled brush is not reshaped: **Match the face's shape** in the screen settings fits the GUI to the face instead.

## How it works

- **Stored in the map.** Each face's layout is a small JSON object in the brush's `gui_faces` key, saved with the map and included in undo. A GUI is a description, not a picture: the elevator panel above is about 2 KB. Background images are saved by path, like face textures.
- **Baked at load.** The screen's picture is drawn in memory from the layout (`gui_surface.bake`, Pillow) when the map loads, and drawn again only when the layout or a value it shows changes. It is never saved.
- **Drawn after the scene.** `GuiSurfaceRenderer` draws each GUI face facing the camera just over its brush face, after the scene, depth-tested against it. It runs in both renderers and changes neither (Classic's shaders are locked). The hover highlight, the cursor, the scanlines and the animations are drawn by its shader, so aiming at a screen and animating it cost no bake.
- **Aiming in the logic thread.** Each play tick, before the use key reaches doors and triggers, `LogicGui` tests the view ray against the GUI faces in reach, checks that no brush is nearer, and publishes the focused face, cursor and highlight in the render state.
- **Screens on models.** A model's screens are read once per model file (`gui_models.screens`): the `tools/gui` material's triangles, fitted to their texture coordinates. Each frame the screen is placed with the Prop's model matrix, and the GUI pass draws it over the model's own screen triangles, as over a brush face.
- **I/O through the brush.** A GUI brush's inputs and outputs come from an *entity I/O provider*, so they appear wherever the brush's I/O does. They are not declared per entity type.
