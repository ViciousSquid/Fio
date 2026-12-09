"""A wired world for a Debug Console under test.

The console links only the names of the loaded world's wired brushes and
entities (a name and I/O). A console made on its own has no world, so these
build one: real brush dicts, as a map holds them, each with an output wired
to the next, read through :func:`editor.io_system.linked_entity_names` as the
main window's source does.
"""
from editor.io_system import linked_entity_names


def wire_world(console, *names):
    """Give *console* a world in which every name in *names* is a wired brush."""
    brushes = []
    for i, name in enumerate(names):
        target = names[(i + 1) % len(names)]
        brushes.append({'name': name, 'is_trigger': True,
                        '_io_connections': [{'output': 'OnTrigger', 'target_name': target,
                                             'input': 'Trigger'}]})
    things = []
    console.set_link_names_source(lambda: linked_entity_names(brushes, things, 0))
    return brushes
