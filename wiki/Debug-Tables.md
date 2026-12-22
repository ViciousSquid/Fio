> Applies to Fio 4.0.

<img src="https://github.com/user-attachments/assets/23a671e6-624c-4900-95ae-b5cc8426c701" width="700">

Debug Tables is a read-only instrument window that shows the numbers Fio draws and simulates from: the render and entity tables, the monsters', the terrain's, Soma's physics rows, the gravity volumes and the portals. (The picture is 3.6's window.)

Open it with **Debug > Debug Tables**.

## How it samples

The window copies the tables at most four times a second, and only while it is open. Closed, it costs nothing. Nothing is written to the world.

## Window controls

| Control | Effect |
|---|---|
| **FOLLOW SELECTION** | Traces the editor's selection through the tables: its row is highlighted in each |
| **Refresh** | Sample now |
| **Export** | Writes the snapshot to a file: `fio_debug_tables_<time>.zip` in Fio's folder, unless you name another |

## Tabs

| Tab | What it shows |
|---|---|
| **PIPELINE** | Rows, sizes and timings of everything below, then 4.0's own GPU pools and work counters |
| **RENDERTABLE** | Brushes, as they are drawn |
| **ENTITYTABLE** | Entities, as they are drawn |
| **MONSTERTABLE** | The monster AI's rows, in Play |
| **TERRAINTABLE** | The terrain's chunks |
| **SOMA** | The physics bodies' rows, in Play |
| **GRAVITY** | One row per gravity volume |
| **PORTALS** | Portals and their partners |
| **KEY MICROSCOPE** | Not filled in 4.0: brushes are sorted on the graphics card, so there are no render keys to show |
| **MEMORY** | The size of every column |
| **SELECTION** | The selected object's row in every table |

Each table tab is a grid with a list of its columns to choose from. A table that is absent on this map, or that 4.0 does not have, says so.

## The export

A ZIP in the same layout as 3.6's (`fio-debug-tables-v1`), so the same tools read both:

| Member | Content |
|---|---|
| `manifest.json` | What the file holds |
| `pipeline.json`, `pipeline.txt` | The PIPELINE tab |
| `<Table>/<column>.npy` | One NumPy array per column |
| `memory.json`, `memory.txt` | The MEMORY tab |
| `key_microscope.json`, `key_microscope.txt` | The KEY MICROSCOPE tab |
| `follow_selection.txt` | The followed selection |
| `row_ids.json` | Each row's object id. *New in 4.0* |

`fio-rs/diff/DEBUG_TABLES.md` lists which columns match 3.6's. The Python scripts `tools/oracle_capture.py` and `tools/oracle_diff.py`, which compared two versions of 3.6, do not run against 4.0.

## Source

`fio-rs/crates/fio-sim/src/debug_tables.rs` (the copy and the export), `fio-rs/crates/fio-app/src/debug_tables_ui.rs` (the window).

## See also

[System Monitor (SysMon)](https://github.com/ViciousSquid/Fio/wiki/System-Monitor-(SysMon)) · [Debug console](https://github.com/ViciousSquid/Fio/wiki/Debug-console)
