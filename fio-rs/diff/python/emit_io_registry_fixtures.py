"""What the editor and the dispatcher know of every type's inputs and outputs,
and what "Validate All Connections" says of real maps, for `fio-app`'s
`io_ui::tests` (native Rust port).

    QT_QPA_PLATFORM=offscreen python3 fio-rs/diff/python/emit_io_registry_fixtures.py

Writes `diff/fixtures/io_registry.json`:

* `types`: `IO_REGISTRY` whole, in order: inputs and outputs with their
  descriptions and parameter types;
* `handlers`: the types and inputs a live `IOManager` has code for;
* `groups`: `group_input_names` of a group of each pair of types;
* `maps`: per map, `validate_all_scene_connections`' lines as
  `MainWindow.validate_io_connections` words them.
"""
import itertools
import json
import os
import sys

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), '..', '..', '..'))
sys.path.insert(0, ROOT)
os.chdir(ROOT)
os.environ.setdefault('QT_QPA_PLATFORM', 'offscreen')

from PyQt5.QtWidgets import QApplication, QMessageBox  # noqa: E402
from unittest import mock  # noqa: E402

app = QApplication.instance() or QApplication([])

from editor import io_system  # noqa: E402
from editor.editor_state import EditorState  # noqa: E402
from editor.main_window import MainWindow  # noqa: E402

MAPS = ['maps/' + n for n in sorted(os.listdir('maps')) if n.endswith('.json')]
MAPS.append('fio-rs/diff/maps/io_identity.json')


def defs(entries):
    return [[d.name, d.description, d.param_type] for d in entries]


class Window:
    """What `validate_io_connections` reads of the main window."""


def report(path):
    state = EditorState()
    with open(path, encoding='utf-8') as f:
        state.load_from_data(json.load(f), save_undo=False)
    window = Window()
    window.state = state
    with mock.patch.object(QMessageBox, 'warning') as warning:
        MainWindow.validate_io_connections(window)
    return warning.call_args[0][2]


def main():
    builtin = [t for t in io_system.IO_REGISTRY
               if not str(t).startswith('plugin')]
    manager = io_system.IOManager.__new__(io_system.IOManager)
    try:
        manager.__init__(None)
    except TypeError:
        manager = io_system.IOManager()
    from editor import io_handlers
    if not manager._input_handlers:
        io_handlers.register_all_input_handlers(manager)
    groups = {}
    things = {t: {'type': t} for t in builtin}
    with mock.patch.object(io_system, 'get_entity_type_for_io',
                           lambda e: e['type']):
        for a, b in itertools.combinations(builtin, 2):
            groups['%s+%s' % (a, b)] = list(
                io_system.group_input_names([things[a], things[b]]))
    out = {
        'types': [[t, defs(io_system.IO_REGISTRY[t]['inputs']),
                   defs(io_system.IO_REGISTRY[t]['outputs'])] for t in builtin],
        'aliases': io_system.IO_TYPE_ALIASES,
        'generic': sorted(io_system.IOManager.GENERIC_INPUTS),
        'solid_tools': sorted(io_system.SOLID_TOOL_TYPES),
        'handlers': sorted(list(k) for k in manager._input_handlers),
        'groups': groups,
        'maps': {p: report(p) for p in MAPS},
    }
    path = os.path.join('fio-rs', 'diff', 'fixtures', 'io_registry.json')
    with open(path, 'w', encoding='utf-8', newline='\n') as f:
        json.dump(out, f, indent=1, ensure_ascii=False)
        f.write('\n')
    print(path, len(out['types']), 'types', len(out['handlers']), 'handlers')


if __name__ == '__main__':
    main()
