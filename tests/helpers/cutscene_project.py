"""A small project on disk for cutscene image tests: an ``assets/`` folder
with a real image, and the things the assets rule must refuse next to it."""

import os
from pathlib import Path


def write_png(path, size=(8, 4), color=(255, 0, 0, 255)):
    from PIL import Image
    path = Path(path)
    path.parent.mkdir(parents=True, exist_ok=True)
    Image.new("RGBA", size, color).save(path)
    return path


def make_project(root):
    """*root* laid out as a project; returns a dict of what it made.

    * ``assets/cutscene/title.png``     -- a real image, allowed
    * ``outside.png``                   -- an image outside assets/
    * ``assets/notes.txt``              -- not an image type
    * ``assets/cutscene/escape.png``    -- a symbolic link to ``outside.png``
    * ``assets/linked/``                -- a symbolic link to a folder outside
    """
    root = Path(root)
    (root / "cutscenes").mkdir(parents=True, exist_ok=True)
    made = {
        "root": root,
        "title": write_png(root / "assets" / "cutscene" / "title.png"),
        "outside": write_png(root / "outside.png", color=(0, 0, 255, 255)),
        "symlinks": False,
    }
    (root / "assets" / "notes.txt").write_text("not an image", encoding="utf-8")
    elsewhere = root.parent / (root.name + "-elsewhere")
    write_png(elsewhere / "secret.png", color=(0, 255, 0, 255))
    try:
        os.symlink(made["outside"], root / "assets" / "cutscene" / "escape.png")
        os.symlink(elsewhere, root / "assets" / "linked", target_is_directory=True)
        made["symlinks"] = True
    except (OSError, NotImplementedError):
        pass
    return made
