"""A Portal's Rim Colour shows while it is used: Rim chosen, or the outline
drawn (Show Rim). Ticking Show Rim with Feather chosen used to leave it hidden."""
import pytest

pytest.importorskip("PyQt5")

from editor.things import Portal                    # noqa: E402

pytestmark = pytest.mark.qt


def _panel(window, portal):
    window.state.clear_scene()
    window.state.things.append(portal)
    window.set_selected_objects([portal])
    editor = window.property_editor
    editor.set_object(portal, force=True)
    return editor


def test_show_rim_shows_and_hides_the_rim_colour(main_window):
    portal = Portal(pos=[0.0, 0.0, 0.0], properties={
        'name': 'P', 'width': 128.0, 'height': 256.0, 'shimmer': 'feather',
        'show_rim': False})
    editor = _panel(main_window, portal)
    colour = editor._widgets['portal_rim_colour']
    from PyQt5.QtWidgets import QCheckBox
    show_rim = next(b for b in editor.findChildren(QCheckBox) if b.text() == "Show Rim")
    assert colour.isHidden()
    show_rim.setChecked(True)
    assert portal.properties['show_rim'] is True
    assert not colour.isHidden()
    show_rim.setChecked(False)
    assert colour.isHidden()
    editor._widgets['portal_shimmer_combo'].setCurrentText("Rim")
    assert not colour.isHidden()                       # Rim uses it without the outline
    main_window.unsaved_changes = False
