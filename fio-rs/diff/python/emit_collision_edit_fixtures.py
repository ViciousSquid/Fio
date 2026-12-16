"""Emit the collision-edit fixtures: a Prop's collision put into the scene
as brushes by ``editor.collision_edit.start``, one piece reshaped, and the
model's collision file ``collision_edit.save`` writes for them.

    PYTHONHASHSEED=0 QT_QPA_PLATFORM=offscreen \\
        python fio-rs/diff/python/emit_collision_edit_fixtures.py

The real ``start`` and ``save`` run against a stand-in for the main window
(the few calls they make: ``save_state``, ``_add_brushes``,
``set_selected_objects``, toasts); ``_start_pieces`` is patched to hand
them the case's model-space pieces (the editor's own come from the model's
collision runtime, which needs a model file). ``uuid.uuid4`` gives
``00000000-0000-4000-8000-<n:012>`` (``SequentialIds``).

For each case: the Prop (``level``, the map the Rust side loads), the
``pieces`` Edit starts from, the piece brushes ``start`` made (without
their ids), the ``reshape`` applied to one of them (a brush's new ``size``,
as a resize in a 2D view writes it), the toasts, and the ``text`` of the
collision file and its relative ``path``.

Writes ``fio-rs/diff/fixtures/collision_edit/cases.json``; read by
``fio-rs/crates/fio-editor/tests/collision_edit.rs``.
"""
import json
import os
import sys
import tempfile
import uuid

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))
OUT = os.path.join(REPO, 'fio-rs', 'diff', 'fixtures', 'collision_edit')
os.chdir(REPO)
sys.path.insert(0, REPO)

_ids = iter(range(1, 1 << 30))
uuid.uuid4 = lambda: uuid.UUID(f"00000000-0000-4000-8000-{next(_ids):012d}")

from editor import collision_edit  # noqa: E402
from engine import collision_file as cf  # noqa: E402


class Thing:
    def __init__(self, pos, properties):
        self.pos = list(pos)
        self.properties = properties
        self.name = properties.get('name', '')


class State:
    def __init__(self, things):
        self.brushes = []
        self.things = things
        self.checkpoints = 0

    def discard_last_checkpoint(self):
        self.checkpoints -= 1

    def mark_world_changed(self, *_):
        pass


class Window:
    """What ``collision_edit.start`` / ``save`` call on the main window."""

    def __init__(self, things):
        self.state = State(things)
        self.selected = []
        self.toasts = []
        self.view_3d = None
        self.components = self
        self.scene_hierarchy = self

    def show_toast(self, text, is_error=False, level=None):
        self.toasts.append([('error' if is_error else level or 'info'), text])

    def save_state(self):
        self.state.checkpoints += 1

    def set_selected_objects(self, objects):
        self.selected = list(objects)

    def update_views(self):
        pass

    def invalidate(self):
        pass

    def refresh_list(self):
        pass

    def mark_as_modified(self):
        pass

    def _add_brushes(self, brushes, select=None):
        for brush in brushes:
            brush.setdefault('id', str(uuid.uuid4()))
            self.state.brushes.append(brush)
        self.set_selected_objects(list(select if select is not None else brushes))


def cube(lo, hi):
    return [[hi[0] if b & 4 else lo[0], hi[1] if b & 2 else lo[1], hi[2] if b & 1 else lo[2]]
            for b in range(8)]


CASES = [
    {
        # A drum turned and scaled: a body box and a lid wedge.
        'name': 'drum_turned',
        'pos': [10, 0, -20],
        'properties': {'name': 'drum', 'model_path': 'fixture_drum.obj', 'collision_shape': 'aabb',
                       'no_collision': True, 'rotation': [0, 90, 0], 'scale': 2.0},
        'pieces': [cube([-8.0, 0.0, -8.0], [8.0, 20.0, 8.0]),
                   [[0.0, 20.0, 0.0], [4.0, 20.0, 0.0], [0.0, 24.0, 0.0], [0.0, 20.0, 4.0],
                    [4.0, 24.0, 0.0], [4.0, 20.0, 4.0]]],
        'reshape': [0, [40.0, 48.0, 24.0]],
    },
    {
        # Tilted on every axis, non-uniform scale, three boxes.
        'name': 'catwalk_tilted',
        'pos': [128.5, 64.25, -300.0],
        'properties': {'name': 'catwalk', 'id': 'prop-catwalk', 'model_path': 'props/fixture_catwalk.obj',
                       'collision_shape': 'simple', 'no_collision': False,
                       'rotation': [12.5, 37.0, -8.0], 'scale': [1.25, 0.8, 1.1]},
        'pieces': [cube([-80.0, -4.0, -32.0], [80.0, 0.0, 32.0]),
                   cube([-80.0, 0.0, 28.0], [80.0, 36.0, 32.0]),
                   cube([-80.0, 0.0, -32.0], [80.0, 36.0, -28.0])],
        'reshape': [1, [150.0, 30.0, 12.0]],
    },
]


def without_id(brush):
    # As a map saves it: no id (minted apart), no '_' caches.
    return {k: v for k, v in brush.items() if k != 'id' and not k.startswith('_')}


def run(case):
    thing = Thing(case['pos'], json.loads(json.dumps(case['properties'])))
    window = Window([thing])
    collision_edit._start_pieces = lambda editor, t: [list(map(list, p)) for p in case['pieces']]
    brushes = collision_edit.start(window, thing)
    made = [json.loads(json.dumps(without_id(b))) for b in brushes]
    index, size = case['reshape']
    brush = brushes[index]
    brush['size'] = list(size)
    reshaped = json.loads(json.dumps(without_id(brush)))
    with tempfile.TemporaryDirectory() as tmp:
        here = os.getcwd()
        os.chdir(tmp)
        try:
            path = collision_edit.save(window, thing)
            with open(path, encoding='utf-8') as handle:
                text = handle.read()
        finally:
            os.chdir(here)
    level = {'brushes': [], 'things': [{'type': 'prop', 'pos': case['pos'],
                                        'properties': case['properties']}]}
    return {
        'name': case['name'],
        'level': level,
        'pieces': case['pieces'],
        'brushes': made,
        'reshape': {'index': index, 'size': size, 'brush': reshaped},
        'props_after': thing.properties,
        'toasts': window.toasts,
        'path': path,
        'text': text,
    }


def main():
    os.makedirs(OUT, exist_ok=True)
    out = [run(case) for case in CASES]
    with open(os.path.join(OUT, 'cases.json'), 'w', encoding='utf-8') as handle:
        json.dump(out, handle, indent=1)
    print(f"wrote {len(out)} cases to {OUT}")


if __name__ == '__main__':
    main()
