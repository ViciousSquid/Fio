"""Emit view-filter group fixtures for fio-rs/crates/fio-app (Filter menu).

Run from the Python Fio repository root:

    QT_QPA_PLATFORM=offscreen pytest fio-rs/diff/python/test_emit_filter_fixtures.py -q

Writes ``fio-rs/diff/fixtures/filters/groups.json``:
``{"keys": [...], "maps": {name: {"brushes": "aab..", "things": "lq.."}}}``
-- each object one letter, ``chr(ord('a') + KEYS.index(group))`` (``-`` for a
thing that does not load) -- for every map in ``maps/``, the ``engine.view_filters`` group of each
brush record (``brush_group(_brush_class_bits(brush))``) and of each thing
(``entity_group(Thing.from_dict(record))``), in file order.
"""

import json
import os

import pytest

pytest.importorskip("PyQt5")

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", "..", ".."))
OUT = os.path.join(ROOT, "fio-rs", "diff", "fixtures", "filters")


def test_emit_filter_groups():
    from editor import things
    from engine import render_table as rt
    from engine import view_filters as vf

    maps_dir = os.path.join(ROOT, "maps")
    out = {"keys": list(vf.KEYS), "maps": {}}
    for name in sorted(os.listdir(maps_dir)):
        if not name.endswith(".json"):
            continue
        with open(os.path.join(maps_dir, name), encoding="utf-8") as f:
            level = json.load(f)
        letter = lambda g: chr(ord("a") + vf.KEYS.index(g))
        brushes = "".join(letter(vf.brush_group(rt._brush_class_bits(b)))
                          for b in level.get("brushes") or [])
        groups = ""
        for rec in level.get("things") or []:
            thing = things.Thing.from_dict(rec)
            groups += letter(vf.entity_group(thing)) if thing is not None else "-"
        out["maps"][name] = {"brushes": brushes, "things": groups}
    os.makedirs(OUT, exist_ok=True)
    with open(os.path.join(OUT, "groups.json"), "w", encoding="utf-8") as f:
        json.dump(out, f, indent=1, sort_keys=True)
