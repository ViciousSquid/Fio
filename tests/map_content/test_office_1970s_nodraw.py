"""tools/nodraw_outside.py on a copy of Office_1970s: the pass finds faces
turned to the void, and no ray from where a player can be meets one of
them first (inside_outside.audit)."""
import json
import os
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
sys.path.insert(0, os.path.join(ROOT, 'tools'))
MAP = os.path.join(ROOT, 'maps', 'Office_1970s.json')


def test_no_nodraw_face_in_sight():
    import inside_outside
    import nodraw_outside
    with open(MAP) as handle:
        data = json.load(handle)
    assert nodraw_outside.apply(data) > 1000
    found = inside_outside.audit(data, views=300, eyes=150, rays=200)
    assert found == {}, sorted(found.items(), key=lambda kv: -kv[1])[:20]
