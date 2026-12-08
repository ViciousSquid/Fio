> Applies to Fio 3.6.0.0.

# Property editor

The **Property editor** (side panel; `editor/property_editor.py`) shows and edits whatever is selected: a brush's type and behaviours, a curve's settings, or an entity's properties. Every edit is one undo step. **View > Properties/Console** (`P`) shows or hides the panel.

<img src="https://github.com/user-attachments/assets/e42d5cb6-54a7-46e7-a58f-348001df20a3" width="350">

## The top of the page

Brushes and entities share the same head:

- **Name**, used as an I/O target.
- **ID** shows or hides the object's read-only UUID ([Stable UUIDs](https://github.com/ViciousSquid/Fio/wiki/Stable-UUIDs)).
- **Targeted by:** lists the other objects whose connections point at this one.

## Brushes

### Clip, Nodraw and Collision box

A clip or nodraw brush gets a red box above the tabs that says what it is ([Collision and Tool Textures](https://github.com/ViciousSquid/Fio/wiki/Collision-and-Tool-Textures)):

- **Clip**: solid to what it blocks, unseen in Play. **Blocks:** has a checkbox each for player, props and monsters.
- **Nodraw**: solid to everything, and blocks bullets, sight and light. It is unseen in Play.
- **Collision**: a piece of a model's collision being edited has **Save**, **Discard** and **Select Model**.

### Tabs

| Tab | Shown when | Contents |
|---|---|---|
| **General** | always | The **Brush Type** group: a **Shader** combo (`<None>`, Glass, Glow, Water, Fog), **Lock**, and the **Behaviours** checkboxes Trigger, Mover, Door, Physics, Gravity and Light volume. |
| **Trigger** | the brush is a trigger | Trigger type, activation, poll interval, detection filters, action and save. |
| **Mover** | the brush is a mover | Direction, PathNode waypoint and path target, start moving immediately, rotate continuously. |
| **Door** | the brush is a door | Open direction and the door options. |
| **Physics** | the brush is a physics brush | Mass, density, collision shape, friction, bounciness, damping. |
| **Gravity** | the brush is a gravity volume | Direction, strength, blend time, affects ([Gravity Volumes](https://github.com/ViciousSquid/Fio/wiki/Gravity-Volumes)). |
| **Shader** | a shader is set, and the brush is not a trigger, a gravity volume or a curve | The glass or glow settings. |
| **Appearance** | not a trigger or gravity volume | **Brush Colour** and **Reset**. |
| **I/O** | a trigger, mover, door or gravity volume | The brush's [I/O connections](https://github.com/ViciousSquid/Fio/wiki/Triggers-&-The-I-O-Logic-System) (output, target, input, parameter, delay, fire once). |

Ticking a behaviour shows its tab and switches to it. Behaviours that cannot go together are greyed out (see [Brushes](https://github.com/ViciousSquid/Fio/wiki/Basic-concept:--Brushes)). Ticking **Light volume** replaces the brush with a LightVolume that fills its box; one undo puts the brush back ([Light Volumes and Cookies](https://github.com/ViciousSquid/Fio/wiki/Light-Volumes-and-Cookies)).

A group can hold only one mover or door. The panel refuses to make a second one ([Brush Groups](https://github.com/ViciousSquid/Fio/wiki/Brush-Groups)).

### Curves

A [curve](https://github.com/ViciousSquid/Fio/wiki/Curves) has only **Collision** (on: it collides as a rough mesh of its surface; off: it is only seen) and **Lock**.

## Entities

One panel per type, generated from the entity's properties: see each entity's page from [Entities (Things)](https://github.com/ViciousSquid/Fio/wiki/Entities-(Things)). The tabs are **Properties**, then the extra tabs a type has, **Advanced** where the type has advanced settings, **I/O** for types with inputs or outputs, and any tabs a plugin adds.

Some types have their own controls: a Monster's patrol mode (`loop`, `ping_pong`, `once`) and Customise dialog, a model Prop's Presets and Browse, a Light's colour and shadows, a Portal's partner (linked portals share one active state), a LogicState's typed values.

### Props

- A `prop_physics` has a **Physics** tab.
- Any other Prop has a **Collision** tab with a **Collision** choice of Off, AABB, Mesh or Simplified. **Show** draws the selected model's collision in the 2D and 3D views as Play builds it (`[Display] show_model_collision`).
- **Edit** puts the model's collision into the scene as clip brushes, to edit like any brush. Play collides with them while they are there. **Save** writes them to the model's collision file, which every Prop showing that model uses. **Discard** takes them out without writing anything.
- A Prop that shows a model has an **Animation** tab.

Plugins describe the properties of their own entities through the [Plugin API](https://github.com/ViciousSquid/Fio/wiki/Plugin-API), and their panels appear here like any other.

## Behaviour worth knowing

- The panel follows the selection. With several objects selected it shows the primary one, and an edit goes to every other selected object with the same property: brushes to brushes, entities to entities. Names, IDs, positions, group, I/O wiring and a brush's behaviour checkboxes stay per object.
- A run of edits to one property (a slider drag, say) is one undo step. It ends after 500 ms without another edit.
- Numeric fields are held to their ranges.
- Editing while Play is running changes the live world.
- Tooltips can be turned off in **File > Settings… > Editor > Tooltips** (`[Editor] property_editor_tooltips`); see [Settings Window](https://github.com/ViciousSquid/Fio/wiki/Settings-Window).
- The panel is rebuilt only when the selection or its kind changes; `tests/editor/test_property_editor_rebuilds.py` holds that.
