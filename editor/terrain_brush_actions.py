"""Terrain sculpt/stamp actions that need no Terrain Editor open.

Sculpting starts from the terrain's right-click menu ("Sculpt/Stamp", in the
2D views and the Scene Hierarchy) and its controls are on the brush bar at
the top of the 3D view, so what used to live on the Terrain Editor's
Sculpt/Stamp tab -- Clear Sculpt, Clear Texture Paint, the stamp file's
Import / Export -- lives here; the brush bar's "⋯" menu and the Terrain
Editor both call it.
"""

import os

from PyQt5.QtCore import Qt
from PyQt5.QtWidgets import QFileDialog, QMessageBox, QProgressDialog

from engine import terrain_stamp

#: The right-click menu entry.
SCULPT_ACTION_TEXT = "Sculpt/Stamp"
SCULPT_ACTION_TIP = (
    "Sculpt or stamp this terrain in the 3D view: the brush bar at the top "
    "of the 3D view has the tool, size, intensity and feather. Esc, choosing "
    "this again or selecting something else stops.")


# -- turning sculpting on and off --------------------------------------------


def sculpt_active(editor):
    view = getattr(editor, 'view_3d', None)
    return bool(view is not None and view.terrain_sculpt_active)


def set_terrain_sculpt(editor, on, terrain=None):
    """Start (select *terrain*, default the edited one, and turn the 3D view's
    terrain brush on) or stop sculpting / stamping. Returns whether it is on."""
    view = getattr(editor, 'view_3d', None)
    if view is None or getattr(view, 'play_mode', False):
        return False
    if not on:
        view.set_terrain_sculpt_active(False)
        return False
    if terrain is None:
        terrain = getattr(editor, 'terrain', None)
    if terrain is None:
        return False
    locked = getattr(editor, 'terrain_locked', None)
    if locked is not None and locked(terrain):
        editor.show_toast("The terrain is locked. Unlock it to edit it.", is_error=True)
        return False
    editor.select_terrain(terrain)
    view.set_terrain_sculpt_active(True)
    view.setFocus()
    return True


def toggle_terrain_sculpt(editor, terrain=None):
    return set_terrain_sculpt(editor, not sculpt_active(editor), terrain)


def add_sculpt_action(menu, editor, terrain=None):
    """Add the checkable "Sculpt/Stamp" entry for *terrain* to *menu*;
    choosing it starts (or, checked, stops) sculpting. Returns the action."""
    action = menu.addAction(SCULPT_ACTION_TEXT)
    action.setCheckable(True)
    action.setChecked(sculpt_active(editor))
    action.setToolTip(SCULPT_ACTION_TIP)
    action.setData('terrain_sculpt')
    action.triggered.connect(
        lambda checked: set_terrain_sculpt(editor, checked, terrain))
    return action


# -- Clear Sculpt / Clear Texture Paint / the stamp file ---------------------


def _notify(editor, changed):
    if changed is not None:
        changed()
    elif editor is not None and hasattr(editor, 'on_terrain_changed'):
        editor.on_terrain_changed()


def _toast(editor, *args, **kwargs):
    if editor is not None and getattr(editor, 'show_toast', None):
        editor.show_toast(*args, **kwargs)


def clear_sculpt(editor, terrain, changed=None):
    """Remove all of *terrain*'s sculpt deformations."""
    terrain.clear_sculpt()
    _notify(editor, changed)
    _toast(editor, "Sculpt data cleared")


def clear_texture_paint(editor, terrain, changed=None):
    """Remove every texture baked into *terrain* (one undo step)."""
    if not terrain.texture_paint_maps:
        return
    if editor:
        editor.state.terrain_data = terrain.to_dict()
        editor.save_state()
    terrain.clear_texture_paint()
    if editor:
        editor.state.terrain_data = terrain.to_dict()
    _notify(editor, changed)
    _toast(editor, "Terrain texture paint cleared")


def default_stamp_path(editor):
    map_path = getattr(editor, 'file_path', None) if editor else None
    fallback = ''
    if editor is not None and getattr(editor, 'root_dir', None):
        fallback = os.path.join(editor.root_dir, 'maps')
        if not os.path.isdir(fallback):
            fallback = editor.root_dir
    return terrain_stamp.default_stamp_path(map_path, fallback)


def export_stamp(editor, terrain, parent=None):
    """Save *terrain*'s paint and placed stamps to a .paint file."""
    if not terrain.paint_stamps:
        QMessageBox.information(
            parent, "Export Stamp", "This terrain has no placed stamps to export.")
        return
    path, _ = QFileDialog.getSaveFileName(
        parent, "Export Stamp", default_stamp_path(editor),
        "Terrain Paint (*.paint);;All Files (*)")
    if not path:
        return
    if not os.path.splitext(path)[1]:
        path += terrain_stamp.STAMP_EXTENSION
    try:
        terrain_stamp.save_stamp_file(terrain, path)
    except OSError as exc:
        QMessageBox.warning(parent, "Export Stamp", f"Could not save stamp:\n{exc}")
        return
    _toast(editor, f"Stamp exported to {os.path.basename(path)}", level='success')


def import_stamp(editor, terrain, parent=None, changed=None):
    """Merge a .paint file's stamps into *terrain* (one undo step)."""
    default = default_stamp_path(editor)
    start = default if os.path.exists(default) else os.path.dirname(default)
    path, _ = QFileDialog.getOpenFileName(
        parent, "Import Stamp", start,
        "Terrain Paint (*.paint *.terrainstamps *.stamp);;All Files (*)")
    if not path:
        return
    try:
        stamp = terrain_stamp.load_stamp_file(path)
    except terrain_stamp.StampError as exc:
        QMessageBox.warning(parent, "Import Stamp", str(exc))
        return

    if editor:
        editor.state.terrain_data = terrain.to_dict()
        editor.save_state()
    progress = QProgressDialog("Applying stamp…", None, 0, 0, parent)
    progress.setWindowTitle("Please Wait")
    progress.setWindowModality(Qt.WindowModal)
    progress.setMinimumDuration(0)
    progress.show()
    try:
        count = terrain_stamp.apply_stamp(terrain, stamp)
    finally:
        progress.close()
        progress.deleteLater()

    if not count:
        if editor:
            editor.state.discard_last_checkpoint()
        _toast(editor, "Stamp already applied — nothing changed")
        return
    if editor:
        editor.state.terrain_data = terrain.to_dict()
    _notify(editor, changed)
    _toast(editor, f"{os.path.basename(path)}: {count} stamp(s) placed")
