> Applies to Fio 4.0.

# System Monitor (SysMon)

**SysMon** is the overlay in the 3D view that shows what a frame costs. Toggle it with **F3** (`[Shortcuts] key_sysmon`) or **Debug > Sysmon (F3)**, which is ticked while it shows. **File > Settings… > Display > Always Show System Monitor (F3)** (`[Display] always_show_sysmon`) shows it at start-up; see [Settings Window](https://github.com/ViciousSquid/Fio/wiki/Settings-Window). Code: `sysmon.rs` and `sysmon_ui.rs` in `fio-rs/crates/fio-app/src`.

<img src="https://github.com/user-attachments/assets/7c23628b-561a-44d6-acc1-feb4114c7dcf" width="300">

*In 4.0* its lines are:

| Line | Meaning |
| --- | --- |
| `Frame` / `FPS` | The frame time in ms and frames per second, smoothed and shown five times a second |
| `TPS` | Logic ticks per second (60 in Play when all is well) |
| `Brushes` | Brushes in the world |
| `Things` | Entities in the world |
| `Tris` | Triangles in the scene |
| `Views` | How many views were drawn in the last frame: portals and mirrors add theirs |
| `Scene` | How much memory the scene takes on the graphics card |

3.6's visible, culled, draw-call and driver memory figures are not shown. Below the lines is a graph of the last 60 frame times, which stays visible when the panel is collapsed.

SysMon is one of Fio's floating windows, like the pause menu. **Edit > Colours…** sets their title bar colour (`[WindowColours] header`); the rest of their colours are fixed.

For the numbers behind the picture -- every column of the dense tables -- use [Debug Tables](https://github.com/ViciousSquid/Fio/wiki/Debug-Tables).
