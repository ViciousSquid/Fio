"""Browse buttons choose from Fio's filesystem, packed assets included.

The model Browse button used the system file dialog, which cannot see inside
a mounted ``.fiopak``: a model packed in one could be placed from the Asset
Browser but never chosen again. editor/asset_dialog.py lists loose and packed
files together.
"""

import os
import zipfile

import pytest

pytestmark = pytest.mark.qt

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))


def test_the_filter_names_the_suffixes():
    from editor.asset_dialog import suffixes_from_filter
    assert suffixes_from_filter("Model Files (*.obj *.glb)") == ('.obj', '.glb')
    assert suffixes_from_filter("") == ()


@pytest.fixture
def packed_model(tmp_path, monkeypatch):
    """A project whose only model is packed in a user .fiopak."""
    from engine import asset_archives
    (tmp_path / "assets" / "models").mkdir(parents=True)
    (tmp_path / "assets" / "models" / "loose.obj").write_text("v 0 0 0\n")
    with zipfile.ZipFile(tmp_path / "assets" / "extra_pack.fiopak", "w") as pack:
        pack.writestr("models/packed_chair.obj", "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n")
    monkeypatch.chdir(tmp_path)
    asset_archives.prepare_asset_archives(str(tmp_path))
    yield tmp_path
    monkeypatch.chdir(ROOT)
    asset_archives.prepare_asset_archives(ROOT)


def _files(dialog):
    out = {}
    stack = [dialog.tree.topLevelItem(0)]
    while stack:
        item = stack.pop()
        for i in range(item.childCount()):
            child = item.child(i)
            stack.append(child)
            if not child.data(0, dialog_dir_role()):
                out[child.data(0, dialog_path_role())] = child.text(0)
    return out


def dialog_dir_role():
    from editor.asset_dialog import _DIR_ROLE
    return _DIR_ROLE


def dialog_path_role():
    from editor.asset_dialog import _PATH_ROLE
    return _PATH_ROLE


def test_a_packed_model_is_listed_and_marked_with_its_pack(qt_app, packed_model):
    from editor.asset_dialog import AssetFileDialog
    dialog = AssetFileDialog(None, "Select Model", "assets/models",
                             "Model Files (*.obj *.glb)")
    files = _files(dialog)
    assert "assets/models/packed_chair.obj" in files
    assert "extra_pack.fiopak" in files["assets/models/packed_chair.obj"]
    assert files["assets/models/loose.obj"] == "loose.obj"
    # The tree opens on the folder asked for.
    assert dialog.tree.currentItem().data(0, dialog_path_role()) == "assets/models"

    dialog.select_path("assets/models/packed_chair.obj")
    assert dialog.selected_path == "assets/models/packed_chair.obj"
    dialog.deleteLater()


def test_files_of_other_kinds_are_left_out(qt_app, packed_model):
    (packed_model / "assets" / "models" / "notes.txt").write_text("x")
    from editor.asset_dialog import AssetFileDialog
    dialog = AssetFileDialog(None, "Select Model", "assets/models",
                             "Model Files (*.obj *.glb)")
    assert "assets/models/notes.txt" not in _files(dialog)
    dialog.deleteLater()


# -- the preview pane -------------------------------------------------------

def test_preview_kinds():
    from editor.asset_dialog import preview_kind
    assert preview_kind("assets/models/a.OBJ") == "model"
    assert preview_kind("assets/models/a.glb") == "model"
    assert preview_kind("assets/textures/a.png") == "image"
    assert preview_kind("assets/sounds/a.wav") is None
    assert preview_kind("") is None


def _wait(qt_app, condition, seconds=20.0):
    import time
    end = time.time() + seconds
    while time.time() < end and not condition():
        qt_app.processEvents()
        time.sleep(0.02)
    return condition()


def test_choosing_a_model_shows_its_picture(qt_app, packed_model, tmp_path, monkeypatch):
    monkeypatch.setenv("FIO_THUMBNAIL_CACHE", str(tmp_path / "thumbs"))
    from editor.asset_dialog import PREVIEW_EDGE, AssetFileDialog, set_preview_default
    set_preview_default(True)
    dialog = AssetFileDialog(None, "Select Model", "assets/models", "Model Files (*.obj *.glb)")
    root = dialog.tree.currentItem()
    loose = next(root.child(i) for i in range(root.childCount())
                 if root.child(i).data(0, dialog_path_role()).endswith("loose.obj"))
    packed = [p for p in _files(dialog) if p.endswith("packed_chair.obj")][0]
    dialog.tree.setCurrentItem(loose)
    assert dialog.preview_name.text() == "loose.obj"
    # One vertex draws nothing: said so, not left blank.
    assert _wait(qt_app, lambda: dialog.preview_label.text() == "Cannot draw this file")
    dialog._show_preview(packed)
    assert _wait(qt_app, lambda: dialog.preview_label.pixmap() is not None
                 and not dialog.preview_label.pixmap().isNull())
    pixmap = dialog.preview_label.pixmap()
    assert (pixmap.width(), pixmap.height()) == (PREVIEW_EDGE, PREVIEW_EDGE)
    dialog.tree.setCurrentItem(root)
    assert dialog.preview_label.pixmap() is None or dialog.preview_label.pixmap().isNull()
    dialog.deleteLater()


def test_the_preview_collapses_and_restores_and_is_remembered(qt_app, packed_model):
    from editor.asset_dialog import PREVIEW_EDGE, AssetFileDialog, set_preview_default
    set_preview_default(True)
    dialog = AssetFileDialog(None, "Select Model", "assets/models", "Model Files (*.obj *.glb)")
    assert dialog.preview_open and dialog.preview_pane.width() >= PREVIEW_EDGE
    dialog.preview_toggle.click()
    assert not dialog.preview_open
    assert dialog.preview_pane.maximumWidth() < 60, "collapsed to its restore button"
    again = AssetFileDialog(None, "Select Model", "assets/models", "Model Files (*.obj *.glb)")
    assert not again.preview_open, "the next dialog opens as it was left"
    again.preview_toggle.click()
    assert again.preview_open and again.preview_pane.maximumWidth() >= PREVIEW_EDGE
    dialog.deleteLater()
    again.deleteLater()
