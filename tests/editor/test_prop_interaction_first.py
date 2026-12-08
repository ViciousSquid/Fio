"""A prop_physics's Properties tab opens with Interaction; Collection, while
the Prop is Collectible, sits right under it, and Representation after."""

import os

import pytest

pytest.importorskip("PyQt5", reason="the property panel is editor-tier")

from PyQt5.QtWidgets import QFormLayout, QLabel      # noqa: E402

from editor.main_window import MainWindow               # noqa: E402
from editor.property_editor import PropertyEditor      # noqa: E402
from engine.prop_entity import prop_physics            # noqa: E402

pytestmark = pytest.mark.qt

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))


@pytest.fixture
def panel(qt_app):
    editor = MainWindow(ROOT)
    widget = PropertyEditor(editor)
    widget.resize(420, 900)
    widget.show()
    yield widget
    widget.close()
    widget.deleteLater()
    editor.unsaved_changes = False
    editor.close()
    editor.deleteLater()
    qt_app.processEvents()


def _rows(form):
    """``(row, text)`` of each shown row: a heading's text, else its label's."""
    out = []
    for row in range(form.rowCount()):
        for role in (QFormLayout.SpanningRole, QFormLayout.LabelRole,
                     QFormLayout.FieldRole):
            item = form.itemAt(row, role)
            widget = item.widget() if item is not None else None
            if widget is None or widget.isHidden():
                continue
            if isinstance(widget, QLabel) and widget.text():
                out.append(widget.text().rstrip(':'))
                break
    return out


def _page(panel, qt_app, collectible):
    thing = prop_physics(pos=[0, 0, 0], properties={'collect_enabled': collectible})
    panel.current_object = thing
    panel.populate_for_thing(thing)
    qt_app.processEvents()
    form = panel._find_prop_collection_form()
    assert form is not None
    return thing, form


def test_interaction_is_first_and_collection_hidden_until_collectible(panel, qt_app):
    thing, form = _page(panel, qt_app, False)
    rows = _rows(form)
    assert rows[0] == 'Interaction', rows
    assert 'Collection' not in rows and 'Collect as' not in rows
    assert rows.index('Representation') > rows.index('Interaction')

    panel._prop_collectible_cb.setChecked(True)
    qt_app.processEvents()
    rows = _rows(form)
    assert thing.properties['collect_enabled'] is True
    assert rows[:3] == ['Interaction', 'Collection', 'Collect as'], rows
    assert rows.index('Representation') > rows.index('Collect as')

    panel._prop_collectible_cb.setChecked(False)
    qt_app.processEvents()
    rows = _rows(form)
    assert 'Collection' not in rows and rows[0] == 'Interaction'


def test_a_collectible_prop_opens_with_its_collection_under_interaction(panel, qt_app):
    _, form = _page(panel, qt_app, True)
    rows = _rows(form)
    assert rows[:3] == ['Interaction', 'Collection', 'Collect as'], rows
    assert rows.index('Representation') > rows.index('Collection')
