"""Write ``fio-rs/diff/fixtures/view_marks/icons.json``: the picture Python's
2D views draw for every entity class, the plugins' included
(``Thing.get_icon_pixmap``), as the file it was loaded from and its shape.

    QT_QPA_PLATFORM=offscreen PYTHONHASHSEED=0 python3 fio-rs/diff/python/emit_view_icon_fixtures.py
"""
import json
import os
import sys

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), '..', '..', '..'))
sys.path.insert(0, ROOT)
os.chdir(ROOT)

from PyQt5.QtCore import Qt  # noqa: E402
from PyQt5.QtGui import QImage, QPixmap  # noqa: E402
from PyQt5.QtWidgets import QApplication  # noqa: E402

app = QApplication([])

from editor import things  # noqa: E402

import engine.prop_entity  # noqa: E402,F401
import plugins.bigworld.entities  # noqa: E402,F401
import plugins.deathmatch.entities  # noqa: E402,F401
import plugins.tidy.entities  # noqa: E402,F401

OUT = os.path.join(ROOT, 'fio-rs', 'diff', 'fixtures', 'view_marks', 'icons.json')


def pixels(pix):
    img = pix.toImage().convertToFormat(QImage.Format_RGBA8888)
    return img.width(), img.height(), img.constBits().asstring(img.byteCount())


def files():
    """Every picture a class could show, by its pixels, whole and at 60."""
    out = {}
    for top in ('assets/sprites', 'plugins'):
        for folder, _, names in sorted(os.walk(os.path.join(ROOT, top))):
            out_names = [os.path.join(folder, n) for n in sorted(names) if n.endswith('.png')]
            for path in out_names:
                add(out, path)
    # (In a pack: things.py's import has them mounted.)
    from editor.things import load_pixmap
    icon = things.Decal.ICON_PATH
    pix = load_pixmap(os.path.join(ROOT, icon))
    for p in (pix, pix.scaled(60, 60, Qt.KeepAspectRatio, Qt.SmoothTransformation)):
        out.setdefault(pixels(p), []).append(icon)
    return out


def add(out, path):
    pix = QPixmap(path)
    if pix.isNull():
        return
    name = os.path.relpath(path, ROOT)
    for p in (pix, pix.scaled(60, 60, Qt.KeepAspectRatio, Qt.SmoothTransformation)):
        out.setdefault(pixels(p), []).append(name)


def classes(base):
    for c in base.__subclasses__():
        yield c
        yield from classes(c)


def main():
    known = files()
    cases = []
    extra = {
        'LogicGate': [{'logic_type': t} for t in ('OR', 'xor', 'NAND', 'NOR', 'not', 'xnor')],
        'Prop': [{'sprite_path': 'assets/sprites/speaker.png'}],
    }
    done = set()
    for cls in sorted(set(classes(things.Thing)), key=lambda c: c.__name__):
        if cls.__name__ in done or cls.__module__.startswith('test'):
            continue
        done.add(cls.__name__)
        for props in [{}] + extra.get(cls.__name__, []):
            try:
                thing = cls([0.0, 0.0, 0.0])
            except TypeError:
                thing = cls()
            thing.properties.update(props)
            pix = thing.get_icon_pixmap()
            found = [] if pix is None or pix.isNull() else sorted(set(known.get(pixels(pix), ['?'])))
            keep = {k: thing.properties[k] for k in ('logic_type', 'sprite_path') if k in thing.properties
                    and not os.path.isabs(thing.properties[k])}
            cases.append({'class': cls.__name__, 'props': keep, 'files': found})
            print(cls.__name__, keep, found)
    os.makedirs(os.path.dirname(OUT), exist_ok=True)
    with open(OUT, 'w') as f:
        json.dump(cases, f, indent=1)
        f.write('\n')


if __name__ == '__main__':
    main()
