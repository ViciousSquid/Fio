"""Water's "Caustics": Off, Top, Side or Both. Off leaves the brush exactly as
it was (no caustic key) and the lit shaders without caustics; Top, Side and
Both reach the frame as a caustic light of that mode."""

import copy

import pytest

pytest.importorskip("PyQt5")

pytestmark = [pytest.mark.qt, pytest.mark.gl, pytest.mark.integration]

MAP = "maps/_SHOWCASE.json"


def _water(session):
    return next(b for b in session.state.brushes if b.get('shader') == 'Water')


def _combo(session, brush):
    window = session.window
    window.set_selected_objects([brush])
    session.app.processEvents()
    return window.property_editor._widgets['water_caustics_combo']


def _modes(session):
    session.publish()
    session.publish()
    with session.render_state() as frame:
        lights = frame.render_table.caustic_lights()
        return [] if lights is None else sorted(int(m) for m in lights[5][:, 0])


def test_the_choices_and_off_restores_the_brush(fio_session):
    from engine import water_caustics
    session = fio_session(MAP, size=(200, 160))
    brush = _water(session)
    before = copy.deepcopy(brush)
    combo = _combo(session, brush)
    assert [combo.itemText(i) for i in range(combo.count())] == ['Off', 'Top', 'Side', 'Both']
    assert combo.currentText() == 'Off'
    assert _modes(session) == []

    for text, value, mode in (('Top', 'top', water_caustics.UP),
                              ('Side', 'side', water_caustics.SIDES),
                              ('Both', 'both', water_caustics.UP | water_caustics.SIDES)):
        combo.setCurrentText(text)
        assert brush['water_caustics'] == value
        assert mode in _modes(session)

    combo.setCurrentText('Off')
    assert 'water_caustics' not in brush
    assert brush == before
    assert _modes(session) == []


def test_the_panel_shows_the_brushes_choice(fio_session):
    session = fio_session(MAP, size=(200, 160))
    brush = _water(session)
    brush['water_caustics'] = 'side'
    assert _combo(session, brush).currentText() == 'Side'
