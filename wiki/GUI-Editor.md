> Applies to Fio 4.0.

# GUI Editor

<img src="images/gui-editor/gui-face-terminal-green.png" width="600" alt="A green terminal GUI on a brush face, seen in the game, with the button under the cursor in inverse video">

A **GUI face** is a brush face that works as an interactive screen, in the manner of Doom 3's in-world GUIs. It shows text, buttons, images and lists, glows with its own light, and the player uses it by aiming at it and pressing **Use** or **Fire**. Its buttons fire [I/O](https://github.com/ViciousSquid/Fio/wiki/Triggers-&-The-I-O-Logic-System) outputs on the brush, and its text and conditions read [LogicState](https://github.com/ViciousSquid/Fio/wiki/LogicState) stores, so a screen can drive the world and show what the world is doing.

The map is the program here, as everywhere in Fio: there are no GUI files and no new entity type. The GUI is part of the brush. Paint a face with the `tools/gui` texture, open the **GUI Editor** for it, lay the screen out, and wire its buttons with I/O as you would any other output.

| | |
| :--- | :--- |
| Stored in the map | `gui_faces` on the brush, or in a Prop's `properties`: one layout per face or screen |
| Open it | Property editor → **General** → **Edit GUI...**, or **Tools → GUI Editor** |
| Code | `gui.rs`, `gui_runtime.rs`, `gui_edit.rs` in `engine/fio-sim/src`; `gui_editor_ui.rs`, `gui_screens.rs` in `app/fio-app/src` |

**On a model.** A Prop whose OBJ model has a flat `tools/gui` material is a GUI screen too. Its Property page has a **GUI Screen** row with **Edit GUI...**, and it takes the same inputs and fires the same outputs as a brush.

## Putting a GUI on a face

1. **Make the screen's brush.** Any brush works: a thin box on a wall is the usual choice, and an angled brush's face works too. The screen covers the **whole face**, so size the face to the screen you want.
2. **Paint the face with `tools/gui`.** In the [Asset Browser](https://github.com/ViciousSquid/Fio/wiki/Asset-Browser)'s Textures tab, open the `tools` folder and select `gui`: the light blue texture with a white border and **GUI** written on it. Press **FACE** to switch on Face Mode, click the face in the 3D view, and apply the texture to it.
   - The texture only marks the face as a screen. A GUI ignores the face's texture mapping, so there is no need to **FIT** it.
   - The other faces of the brush keep their own textures. A brush can carry a GUI on several faces, each with its own layout.
3. **Open the GUI Editor.** Select the brush. Its **General** tab in the Property editor has a **GUI Screens** group with an **Edit GUI...** button for each `tools/gui` face. Press it. The first time, the editor gives the face an empty GUI whose canvas has the face's proportions.
4. **Lay the screen out** (see [The GUI Editor](#the-gui-editor) below). The 3D view shows every change as you make it.
5. **Wire its buttons.** Select a button. Its **Actions** box, at the bottom of the Properties tab, names the output it fires (`On<Name>`) and adds connections with the I/O editor's own dialog. The brush's I/O tab lists the same outputs.
6. **Press Apply.** If the face is a different shape from the GUI, the editor offers to resize the brush (see [The shape of the face](#the-shape-of-the-face)). Then it closes.
7. **Play**, walk up to the screen, aim at a button and press **Use** or **Fire**.

## The GUI Editor

<img src="images/gui-editor/gui-editor-modern.png" width="900" alt="The GUI Editor with an elevator panel: the canvas on the left, the Properties tab on the right">

The GUI Editor is a window of its own. There is one per face: opening a face whose editor is already open brings that window forward. Every edit goes straight onto the brush, so the 3D view shows it as it is made. Each burst of edits, ended by a pause of 0.6 seconds, is one undo step.

**It is WYSIWYG.** The canvas shows the very image the game draws on the face , with animations moving and LogicState values and parameters filled in. The selection is drawn over it.

### Toolbar

| Control | What it does |
| :--- | :--- |
| **+** / **-** (at the foot) | Adds a Text, Button, Image, Dice, List, Split-flap board or Bar element, or deletes the selected one. A new element goes in the middle of the canvas, on the page being viewed |
| **Ctrl+D** / **Delete** | Duplicates or deletes the selected element |
| **Up** / **Down** arrows | Draws the element later (over the others) or sooner (under them) |
| **Grid** | Snap to grid, show the grid, and the grid step (2, 4, 8, 16 or 32 GUI pixels) |
| Page list | The page being viewed (see [Pages](#pages)) |
| **Page** | Add, rename or delete a page |
| **Preview** | Hover and press as the player will. The status line says which outputs a press fires. A button that goes to a page shows that page; this changes only what the editor shows, not the page the map starts on |
| **GUI** | **New GUI** starts again with an empty one. **Copy GUI** and **Paste GUI** carry this GUI to another face (see [One GUI, many screens](#one-gui-many-screens)). **Save GUI As...** and **Load GUI...** keep GUIs as files (see [Ready-made GUIs](#ready-made-guis)) |
| Panel button (right) | Shows or hides the right-hand column. Dragging the divider does the same |

### Canvas

- **Click** an element to select it. **Drag** it to move it, or drag its orange handles to resize it.
- **Arrow keys** nudge it 1 pixel; **Shift+arrows** nudge it a grid step.
- **Double-click** an element to edit its text.
- Click empty canvas to show the **screen settings**.

### The right-hand column

The column has two tabs.

- **Properties**: the selected element's settings, or the screen's when nothing is selected. A click on the canvas always shows this tab.
- **Elements**: every element, top of the list drawn last. Each row shows the element's name, type, page (`@Page`) and output (`-> OnName`); `~` marks an animated element. Click a row to select the element; double-click it to also open its Properties. **Screen settings** opens the screen's properties.

<img src="images/gui-editor/gui-editor-elements-tab.png" width="700" alt="The Elements tab listing every element of a terminal GUI">

### Apply

**Apply**, the green button at the bottom right, finishes editing. Every edit is already on the brush, so Apply only checks the face's shape and closes the editor. Closing the window makes the same check.

## Elements

| Element | Shows | Used by the player |
| :--- | :--- | :--- |
| **Text** | Text, with `{store.key}` and `{param.name}` filled in. `\n` starts a new line | No |
| **Button** | A labelled button. Greyed out while it is disabled | Fires `On<Name>` on the brush; may go to a page |
| **Image** | A texture (a path under `assets/textures`) or one of Fio's symbols | No |
| **List** | Rows of text; the selected row is lit | Choosing a row selects it and fires `On<Name>Select`, with the row's text as the value; a row may go to a page. **Output per row** gives each row an output of its own as well |
| **Split-flap board** | Rows of letters on turning flaps, like an old departures board. `SetGuiText` turns every cell round to its new letter, with a clatter | Yes |
| **Dice** | *New in 4.0.* An Image of `@dice`: the rolls of a LogicDice fall here. See [LogicDice](https://github.com/ViciousSquid/Fio/wiki/LogicDice) | No |
| **Character** | *New in 4.0.* A button that shows a character. See [Characters](#characters) | As a button |
| **Bar** | *New in 4.0.* A number as a length: health, ammunition, progress. See [Bars](#bars) | No |

*New in 4.0:* an image or a background may be an animated **GIF**, which plays on the screen. An image whose file is missing shows the dark screen's picture in its place.

Fio's symbols are drawn rather than loaded: `@arrow_up`, `@arrow_down`, `@arrow_left`, `@arrow_right`, `@chevron_up`, `@chevron_down`, `@dot` and `@block` (a solid block, for a terminal cursor). **Repeat** draws a symbol several times along its direction.

Every element has a **Name**. It names the button's or list's output and is how the GUI inputs find the element. Every element also has a position and size (**X Y**, **W H**) in GUI pixels from the canvas's top left.

### Bars

*New in 4.0.* A bar is as long as its value: health, armour, a countdown, a lift's progress.

| Field | Meaning |
| :--- | :--- |
| **Value** | The number shown: `{player.health}`, `{player.armor}`, a LogicState's `{store.key}`, a parameter, or a plain number. Anything that is not a number is an empty bar |
| **Full at** | The value at which the bar is full: a number, or a value such as `{player.max_health}` (default 100) |
| **Fills to the** | `right`, `left`, `up` or `down` |
| **Parts** | 0 is one smooth length. Otherwise the bar is that many blocks, and a block is lit as soon as it is begun |
| **Low at** | At this percentage and under, a modern bar takes the **Bar when low** colour. 0: only when it is empty |
| **Bar**, **Bar when low**, **Behind it**, **Border** | Its colours. On a terminal, only **Brightness** |

`SetGuiText` sets the value from a wire: `Health,50`. In the editor, a bar whose value is known only in Play is drawn part full.

### Sliders

*New in 4.0.* Tick **The player drags it** and the bar is a slider: a number of bots, a volume, the power of a machine.

- It is set with the mouse, by dragging or by a press anywhere along it. With the pointer on it, the arrow keys move it a step.
- **In steps of** is the least it moves: 1 for whole numbers, 0 for no steps.
- Its brush fires `On<Name>Change` as it moves, with the number as the value. Example: a slider called `Power` that goes to 10 fires `OnPowerChange`, wired to `Pump.SetSpeed` with `{value}`.
- `SetGuiText` or `PressElement` with `Power,7` sets it from a wire.

### One of a group

*New in 4.0.* Give several buttons the same **One of a group** name and only one of them is chosen at a time, such as Easy, Normal and Hard. Pressing one chooses it. **Fill when chosen** and **Text when chosen** are its colours then, and **Chosen at the start** says which one the map begins with. `ChooseCharacter` chooses one from a wire.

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

*New in 4.0:* the name of a [LogicDice](https://github.com/ViciousSquid/Fio/wiki/LogicDice) works like a store: `{Lock.total}` is what it rolled last, `{Lock.faces}` each die, and `{Lock.success}` whether that was enough.

### Animation

| Animation | Effect | Speed |
| :--- | :--- | :--- |
| `scroll_up`, `scroll_down`, `scroll_left`, `scroll_right` | The element's picture scrolls inside its box and wraps round | GUI pixels per second |
| `blink` | The element flashes on and off | Times per second |

Scrolling `@arrow_up` arrows with **Visible if** `lift.busy == true` make a lift's "moving" indicator.

## Ready-made GUIs

**GUI > Load GUI...** puts a finished screen on the face, with a picture of each to choose by. Fio comes with these, in `assets/gui`:

| For | Files |
| :--- | :--- |
| Doors and codes | `door_control`, `keypad`, `keypad_retro`, `lock_screen`, `confirm` |
| Lifts and switches | `lift_tablet`, `call_button`, `light_switch`, `counter` |
| Terminals | `menu`, `terminal_mail`, `terminal_notes`, `crt_status` |
| Signs | `info_sign`, `warning_sign` |

**GUI > Save GUI As...** saves your own there, as a `.fiogui` file: a GUI without its connections. Change its [parameters](#one-gui-many-screens) (`title`, `text`) for each face.

### Keypads

A keypad is a GUI whose buttons have an **Action**: `type` adds the button's **Value** to what has been typed, `clear` empties it, and `enter` compares it with the code.

1. Load `keypad` or `keypad_retro`.
2. In the screen settings' **Parameters**, set `code=0451`. `mask=yes` shows stars instead of digits. `correct_message` and `wrong_message` are what it says.
3. Wire `OnCodeCorrect` to the door's `Open`, and `OnCodeWrong` to a Speaker, say.

`SetGuiParam` with `code=1979` changes the code in Play.

## Characters

*New in 4.0.* A button with **Shows character** set is a picture to choose by, as in **Settings > Appearance**: the chosen one is framed and walks, the others are faint. Pressing one takes the frame from the others on its page. The names are those of a [Player Start](https://github.com/ViciousSquid/Fio/wiki/Player-Start#characters), and `Player` or `Player 2`: as in Settings.

A row of buttons with characters need not be as many as the map has: `HideElement` those too many, and `MoveElement` the rest to the middle.

A character that is moved to another button slides there and changes to its size. So a row of buttons, the middle one the largest, is a carousel: on each press, tell every button its next character with `SetGuiCharacter`.

## The player's own settings

*New in 4.0.* A game's menu can have the player's settings on it. Give a button a **Player's option**, and show the value in a text:

| Player's option | Text | |
| :--- | :--- | :--- |
| `resolution less`, `resolution more` | `{options.resolution}` | The window's size, when Fullscreen is off |
| `quality less`, `quality more` | `{options.quality}` | Automatic, Low, Medium, High or Ultra |
| `fullscreen more` | `{options.fullscreen}` | On or Off |
| `shadows more` | `{options.shadows}` | Dynamic shadows |
| `music less`, `music more` | `{options.music}` | In steps of 5 % |
| `sound less`, `sound more` | `{options.sound}` | In steps of 5 % |
| `announcer more` | `{options.announcer}` | Male or Female: the voice of a game's announcer |
| `gore less`, `gore more` | `{options.gore}` | How much blood and gore, as in Settings |
| `corpses more` | `{options.corpses}` | Whether corpses remain: On or Off |
| `mouse less`, `mouse more` | `{options.mouse}` | How fast the mouse looks round, 10 to 200 %, in steps of 10 %. `mouse` alone goes on a slider |
| `invert more` | `{options.invert}` | Mouse look turned up for down |
| `music` or `sound` on a [slider](#sliders) | `{options.music}`, `{options.sound}` as its **Value** | The slider sets the volume |
| `networking` | | Opens the [Networking](https://github.com/ViciousSquid/Fio/wiki/Networking) window |
| `host local`, `host internet` | | Hosts this game, on the player's own network or over the Internet |
| `join` | | Opens the page to join a friend |
| `pause` | | Opens Fio's pause menu: Save, Load, Options and the way out |

They are saved as if changed in Settings. Only the player's own press changes one: `PressElement`, the console and game code do not.

## Pages

A GUI can have several pages: screens to move between, such as a menu, a log list and a log entry. **Page** → **Add page...** adds one. The first time, it also turns the GUI so far into a page called **Main**.

- Each element's **Page** is the page it is on, or **(every page)**: a header or a frame that stays on all of them. New elements go on the page being viewed.
- A button's **Go to page** shows that page when the button is pressed (after firing its output).
- A list row written `text => Page` shows `text` and, when chosen, goes to `Page`. For example: `Read log 0451 => Log0451`.
- **Start page** (screen settings) is the page the map starts on.
- Input `SetGuiPage` shows a page from I/O. Output `OnGuiPage` fires when the page changes, with its name as the value.

Renaming a page updates every element, button and list row that names it. Deleting a page deletes the elements only on it.

## Zoom

Tick **Zoom** in the screen settings (or beside **Edit GUI...**) and the player must first use the screen. The camera then moves square onto it, so that it fills the view, and the mouse moves the screen's cursor. **Tab** leaves it.

## A screen that needs a key

*New in 4.0.* Tick **Requires key** in the screen settings and choose the **Key** (`needs_key` and `key_name` in the layout: `blue_key`, `red_key`, `yellow_key` or a name of your own).

- In Play the screen shows a lock screen with the key's picture, and nothing on it can be pressed, until the player uses it while holding that key.
- `OnUnlocked` fires when it is opened, and `OnLockedUse` when it is used without the key.
- The editor always shows the GUI itself.

## An image over the whole screen

*New in 4.0.* The input **`ShowGuiImage`** (parameter: a texture, such as `effects/fire01.gif`) fills the screen from edge to edge with an image or a GIF, over everything on it: a lock screen, border and terminal look too. A GIF starts at its first frame each time. Nothing can be pressed until **`HideGuiImage`**, or `ShowGuiImage` with no parameter, brings the GUI back.

## A dark screen

*New in 4.0.* A screen that is off (`GuiOff`, `ToggleGui`), or too far away to be drawn, shows `assets/textures/gui_dark.png`. So does a `tools/gui` face with no GUI on it, in Play. (3.6 filled a blanked screen with one colour.)

## A picture of each map

*New in 4.0.* Put a picture beside a map with the same name, and a game's menu can show it: `maps/fortress.json` and `maps/fortress.png`. It may be a `.png`, `.jpg`, `.jpeg` or `.webp`. 1600 by 900 is a good size. Any other is cut to fit.

- A GUI shows it with `maps/fortress` as its **Background image**, or by the input `SetGuiBackground`.
- **Tools > Export Game Package** packs it with the map.
- Without one, the menu's background colour is there, and the world behind it as far as **Background** lets it through.

## A GUI on the player's screen

*New in 4.0.* A GUI can be shown flat on the player's screen, over the view: a timer, a scoreboard, an inventory, a conversation. It is made in the GUI Editor like any other, on a brush's face or a Prop, and has the same elements, `{store.key}` values, inputs and outputs. Tick **On screen** for the face in the Property editor. Its face in the world is then dark in Play, so the brush can be anywhere, out of sight.

| Setting | What it does | In the layout |
| :--- | :--- | :--- |
| **On screen** | On the player's screen, not in the world | `on_screen` |
| **Place** | Top left, Top, Top right, Left, Centre, Right, Bottom left, Bottom, Bottom right, or Fill the view | `screen_anchor` |
| **Height** | Its height, in percent of the view's: the same at any resolution, and in each half of a split screen | `screen_size` (0 to 1) |
| **Background** | How much its background hides what is behind it: 0 is clear, 100 solid | `background_opacity` (0 to 1) |
| **Order** | Of several, the one with the higher number is over the others | `screen_order` |
| **Seen by** | **Every player**, or **Who showed it**: only the player who set off the wire that showed it | `seen_by` |
| **Shown at the start** | Off: it waits for `GuiOn` | `enabled` |
| **Takes the pointer** | The mouse moves a pointer over the GUI and presses its buttons. The player does not look, walk or shoot meanwhile, and Escape hides it | `takes_pointer` |
| **In the pause menu** | It is the game's own menu: the pause menu, which **Escape** opens, gets a button for it, by the game's name | `escape_opens` |

`GuiOn`, `GuiOff` and `ToggleGui` show and hide it. `OnGuiShown` and `OnGuiHidden` fire as it comes and goes. Saved games keep which are shown.

- The brush that carries it may be hidden.
- A game with a menu of its own, such as a title screen, ticks **In the pause menu**. **Escape** in Play then opens Fio's pause menu, which has a button by the game's name, such as **Multiplayer**, for that menu. Only one of the two is up at a time. You can also give a button of it the [Player's option](#the-players-own-settings) `pause`: it opens Fio's pause menu, with Save, Load and the way out. **Shift+Escape** opens that even while the game's menu is up.
- With **Takes the pointer**, the GUI is used with the mouse, as a window is: the pointer is the system's own, and leaves the view when it goes to another window. A gamepad moves a pointer that Fio draws.
- With **Takes the pointer**, use **Seen by: Who showed it** for conversations and inventories. If every player sees it, one player's Escape hides it for all. In split screen each player has a pointer, and the second player closes theirs with crouch.
- It is not drawn during a cutscene, over a finished world or behind the pause menu.
- For health or progress, use a [bar](#bars).
- A dead player can press its buttons only if the primary Player Start's [Death screen](https://github.com/ViciousSquid/Fio/wiki/Player-Start#the-death-screen) is off.

## Styles

<img src="images/gui-editor/gui-editor-terminal.png" width="900" alt="The GUI Editor with a green terminal GUI">

The screen settings' **Style** chooses how the whole screen looks.

### Modern

Colours, fonts and rounded buttons as set on each element. *In 4.0* the lists of fonts have yours too: any `.ttf` or `.otf` in `assets/fonts`. An exported package takes them along.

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
| `OnGuiFocus` | The player starts aiming at the screen | — |
| `OnGuiBlur` | The player stops aiming at it | — |
| `OnGuiPage` | The screen shows another page | The page's name |
| `OnGuiPress` | Any button is pressed or row chosen | The element's name |
| `OnGuiScroll` | The mouse wheel is turned over a [GUI on the player's screen](#a-gui-on-the-players-screen) that takes the pointer | How many notches down; less than 0 for up |
| `OnCodeCorrect` / `OnCodeWrong` | The Enter key of a keypad is pressed with the right / a wrong code | What was typed |
| `OnGuiShown` / `OnGuiHidden` | *New in 4.0.* A [GUI on the player's screen](#a-gui-on-the-players-screen) comes up / goes | — |
| `OnUnlocked` / `OnLockedUse` | *New in 4.0.* A screen that needs a key is opened / used without the key | — |

### Inputs

| Input | Parameter | Effect |
| :--- | :--- | :--- |
| `SetGuiText` | `element,text` | Sets an element's text (`\n`: a new line), or a bar's value |
| `ShowElement` / `HideElement` | element name | Shows or hides it |
| `EnableElement` / `DisableElement` | element name | Lets a button or list be used, or greys it out |
| `SetGuiBackground` | a texture, `maps/<name>`, or empty | The screen's background image. *New in 4.0:* `maps/fortress` is the [picture of that map](#a-picture-of-each-map) |
| `SelectListItem` | `list,row` | Selects a row, by number from 0 or by its text |
| `SetGuiCharacter` | `button,character` | *New in 4.0.* Has a button show a character: `Left,Marine, #c62828` |
| `ChooseCharacter` | `button` | *New in 4.0.* Makes a button the chosen one of its [group](#one-of-a-group), or its character that of its page. With a minus before the name, none of them is chosen |
| `MoveElement` | `element,x,y` or `element,x,y,width,height` | *New in 4.0.* Puts an element elsewhere on the GUI, in GUI pixels |
| `HighlightElement` | `element,#rrggbb` | *New in 4.0.* Shows an element's text in another colour. It fades back when 2 seconds go by without another: for a value that is being changed |
| `SetGuiParam` | `name=value` | Sets a parameter |
| `SetGuiPage` | page name | Shows that page |
| `ShowGuiImage` | a texture | *New in 4.0.* Fills the screen with an image or GIF |
| `HideGuiImage` | — | *New in 4.0.* Shows the GUI again |
| `ToggleElement` | element name | Shows it if hidden, hides it if shown |
| `PressElement` | `element`, `list,row` or `slider,value` | Presses it as the player would: its outputs fire |
| `SetListItems` | `list,row\|row\|row` | Replaces a list's rows |
| `AddListItem` / `ClearList` | `list,text` / list name | Adds a row at the end / removes every row |
| `GuiOn` / `GuiOff` / `ToggleGui` | — | Shows the screen, blanks it (dark and not usable), or switches |
| `GuiFor` | players | *New in 4.0.* Keeps a [GUI on the player's screen](#a-gui-on-the-players-screen) to these players, such as `!player !player2`: the others do not see it, and their Escape does not open it. Empty: everyone |

*New in 4.0.* On a GUI on the player's screen, `SetGuiText`, `ShowElement`, `HideElement`, `ToggleElement` and `MoveElement` may begin with `@` and a player: `@!player2 status,You have the flag` is read by the second player alone. The same said without it, later, holds for everybody again.

*In 4.0* Stop puts every screen back as it was authored.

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

## In play

<img src="images/gui-editor/gui-face-modern.png" width="400" alt="A modern GUI in the 3D view, with the cursor on the Floor 3 button">

- A screen is **focused** while the player aims at it from within 128 units and nothing solid is in the way. Only the front of the face can be used.
- The **cursor** follows the aim, and the button or list row under it is highlighted: lightened on a modern screen, in inverse video on a terminal.
- **Use** (**E** or the right mouse button) or **Fire** presses what is under the cursor. The press is the screen's alone: a door or use-trigger behind the screen does not also open, and no shot is fired. A greyed-out button takes the press and fires nothing.
- A blanked screen (`GuiOff`) cannot be focused.

## One GUI, many screens

GUIs are made to be reused across a map.

- **Parameters.** Screen settings → **Parameters** holds `name=value` lines, one per line, which a text shows as `{param.name}`. Make the GUI once with `{param.title}` in its header, then give each face its own title.
- **Copy GUI / Paste GUI** (the **GUI** menu) carries a whole GUI from one face to another, ready to have its parameters changed.
- **SetGuiParam** changes a parameter from I/O.

A brush that is a mover carries its screens with it: a panel inside a lift car moves and turns with the car.

## The shape of the face

The `tools/gui` texture is square, but a GUI can be any shape. A GUI drawn on a face of another shape is stretched to fit. When you press **Apply** (or close the editor) and the face's proportions differ from the GUI's by more than 2%, the editor asks whether to **resize the brush**:

- the face keeps its width, and the brush keeps its depth: only the face's height changes;
- a wall keeps its **bottom edge**, so it grows or shrinks upward and never sinks into the floor;
- a floor or ceiling keeps its **centre**.

The resize is one undo step. Answer **No** to leave the brush alone; the editor will not ask again until the GUI or the face changes shape. An angled brush is not reshaped: **Match the face's shape** in the screen settings fits the GUI to the face instead.

## How it works

- **Stored in the map.** Each face's layout is a small JSON object in the brush's `gui_faces` key, saved with the map and included in undo. A GUI is a description, not a picture: the elevator panel above is about 2 KB. Background images are saved by path, like face textures.
- **Drawn when it changes.** A screen's picture is made from the layout when it is first seen, and again only when the layout or a value it shows changes. It is never saved.
- **At every level of [quality](https://github.com/ViciousSquid/Fio/wiki/Renderer)**, in mirrors' and portals' views too. Distance fog and the cull distance apply to screens as to the rest of the world. A lit screen also throws its own light on the room.
