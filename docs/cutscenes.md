# Cutscenes

A cutscene is a JSON file in the project's `cutscenes/` folder (or in a game
package's `cutscenes/`), authored in the **Cutscene Wizard**
(`editor/cutscene_wizard.py`) and played by a LogicCamera through
`engine/cutscene_runtime.py`, in the editor's game view and in the Android
player alike.

```json
{
  "version": 2,
  "name": "Intro",
  "actors": [],
  "camera": [{"time": 0.0, "pos": [0, 64, 0], "yaw": 0.0, "pitch": 0.0, "fov": 90.0}],
  "actor_tracks": {},
  "events": [
    {"time": 0.5, "type": "message", "line": "message", "text": "Somewhere north..."},
    {"time": 1.0, "type": "image", "image": "assets/cutscene/title.png",
     "duration": 4.0, "fade_in": 0.5, "fade_out": 1.0,
     "placement": "center", "size": 0.5}
  ],
  "settings": {"restore_actors": true}
}
```

## Timed events

| `type` | What it does |
| --- | --- |
| `message` | Shows `text` on HUD line `message`, `message2` or `message3`. |
| `io` | Fires an input on an entity (`target_name` + `input`), or a legacy output. |
| `fight` | Makes `attackers` fight `defenders` for `duration` seconds. |
| `image` | Shows an image over the view for `duration` seconds (below). |

A cutscene lasts until its last camera or actor keyframe, or the end of its
last event (`time + duration` for fights and images), whichever is later.

## Image events

| Field | Meaning | Default |
| --- | --- | --- |
| `time` | When the image appears, in seconds. | `0` |
| `image` | The image file: a project-relative `assets/...` path. | required |
| `duration` | How long it stays, in seconds (at least 0.05). | `3` |
| `fade_in`, `fade_out` | Seconds to fade in at the start and out at the end; scaled down together if they add up to more than `duration`. | `0` |
| `placement` | `fullscreen`, `center`, `top`, `bottom`, `left`, `right`, `top_left`, `top_right`, `bottom_left` or `bottom_right`. | `center` |
| `size` | Height as a fraction of the view's height (0.05–1.0); ignored for `fullscreen`. | `0.5` |

The image keeps its proportions. `fullscreen` fits it to the whole view with
black behind it; the other placements sit a small margin in from the edge
they name. Images are drawn over the scene and under the message lines.

In the wizard, the **Image** tab (beside Message and I/O Input) adds one:
choose the file with **Browse…**, set time, duration, fades, placement and
size, and press **Add image**. Double-click an image event in the list to
edit it.

### Images come from `assets/` only

An image must be a file inside the project's `assets/` folder: a loose file,
a member of a category archive (`assets/<category>.fiopak`), or an `assets/`
member of the game package being played. It is stored as the project-relative
path (`assets/cutscene/title.png`), with `/` separators. Supported types are
`.png`, `.jpg`, `.jpeg`, `.bmp` and `.tga`.

Refused, everywhere:

* an absolute path (`/home/me/title.png`, `C:\art\title.png`), another drive,
  or a network path (`\\server\share\...`);
* `..` anywhere in the path;
* a URL of any scheme (`https://`, `file://`, `data:`);
* a path that does not start with `assets/`;
* a symbolic link (of the file or a folder on the way) that leads out of
  `assets/`;
* any other file type, or a file that is not there.

The rule is one function, `engine.cutscene_images.validate_cutscene_image`,
and every layer asks it:

* **Wizard picker** – the file dialog opens at `assets/`; a file picked
  anywhere else is refused with a message, and a typed path is checked when
  the event is added or edited.
* **Wizard load and save** – image events that break the rule are dropped
  from a loaded file and never written, each with a warning in the debug
  console.
* **Runtime load** – `CutsceneRuntime` drops them from the cutscene file it
  loads (and from data handed to it directly), with a `Cutscene` warning.
* **Playback** – each image is checked again as it first shows, and again
  when the game view or the player opens the file
  (`cutscene_image_bytes`), so a file replaced after loading (by a link out
  of `assets/`, say) is not shown.
