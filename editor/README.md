# editor

What only editing needs: selecting, changing, undoing. It works on the same world that Play runs on, so nothing is converted
in between. There are no windows here; the panels, menus and views that the user sees are in `app/fio-app`, and send their
commands to this folder.

## Components

| Component | What it does |
|---|---|
| `fio-editor/` | The editor without its windows: the selection, undo, the clipboard and every editing operation. |
| `fio-plugin/` | Lets plugins written in Rust add entities, menu items, console commands and generators. No other crate uses it at present. |

## Where to begin

`fio-editor/src/command.rs` lists everything the program can ask of the editor, and is the way in for every change.
`fio-editor/src/editor.rs` holds the editor itself and the steps that undo is made of. `fio-editor/src/gesture.rs` shows how
a mouse drag in a view becomes an edit.
