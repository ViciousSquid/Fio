> Applies to Fio 4.0.

# System Monitor (SysMon)

**SysMon** is the overlay in the 3D view that shows what a frame costs. Toggle it with **F3** (`[Shortcuts] key_sysmon`) or **Debug > Sysmon (F3)**, which is ticked while it shows. **File > Settings… > Display > Always Show System Monitor (F3)** (`[Display] always_show_sysmon`) shows it at start-up; see [Settings Window](https://github.com/ViciousSquid/Fio/wiki/Settings-Window). Code: `sysmon.rs` and `sysmon_ui.rs` in `fio-rs/crates/fio-app/src`.

<img src="https://github.com/user-attachments/assets/7c23628b-561a-44d6-acc1-feb4114c7dcf" width="300">

*In 4.0* it is a quarter of the size it was in 3.6. Under the graph of the last 60 frame times, which stays when the panel is collapsed, are:

| Line | Meaning |
| --- | --- |
| `ms`, `FPS`, `TPS` | The frame time, frames per second and logic ticks per second (60 in Play when all is well), shown five times a second; `TPS` once a second |
| `Brushes` | Brushes in view / in the world |
| `Culled` | How many of the brushes are out of view |
| `Tris` | Triangles in view / in the scene |
| `Things` | Entities in the world |
| `Passes` | How many views were drawn in the last frame: portals and mirrors add theirs |
| `VRAM` | Graphics memory in use / reserved. Left out where the graphics driver does not say |

SysMon is one of Fio's floating windows, like the pause menu. **Edit > Colours…** sets their title bar colour (`[WindowColours] header`); the rest of their colours are fixed.

For the numbers behind the picture -- every column of the dense tables -- use [Debug Tables](https://github.com/ViciousSquid/Fio/wiki/Debug-Tables).
