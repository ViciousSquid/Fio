"""Water's "Caustics": Off, Top, Side or Both. Off leaves the brush exactly as
it was (no caustic key) and the lit shaders without caustics; Top, Side and
Both reach the frame as a caustic light of that mode."""

import copy

import pytest

pytest.importorskip("PyQt5")

pytestmark = [pytest.mark.qt, pytest.mark.gl, pytest.mark.integration]

MAP = "maps/_SHOWCASE.json"


CAUSTIC_KEYS = ('water_caustics', 'caustic_reach', 'caustic_strength')


def _water(session, authored=False):
    """The showcase's water brush.

    The shipped map has caustics on (Top). Unless ``authored`` is asked
    for, the caustic keys are cleared first so a test starts from Off.
    """
    brush = next(b for b in session.state.brushes if b.get('shader') == 'Water')
    if not authored:
        for key in CAUSTIC_KEYS:
            brush.pop(key, None)
    return brush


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


def test_the_panel_shows_the_shipped_showcase_caustics(fio_session):
    session = fio_session(MAP, size=(200, 160))
    brush = _water(session, authored=True)
    assert brush['water_caustics'] == 'top'
    assert _combo(session, brush).currentText() == 'Top'
    widgets = session.window.property_editor._widgets
    reach = widgets['water_caustic_reach_slider']
    strength = widgets['water_caustic_strength_slider']
    assert reach.value() == round(brush['caustic_reach']) and not reach.isHidden()
    assert strength.value() == round(brush['caustic_strength'] * 100)
    assert not strength.isHidden()


def test_the_panel_shows_the_brushes_choice(fio_session):
    session = fio_session(MAP, size=(200, 160))
    brush = _water(session)
    brush['water_caustics'] = 'side'
    assert _combo(session, brush).currentText() == 'Side'


def _reach(session, brush):
    window = session.window
    window.set_selected_objects([brush])
    session.app.processEvents()
    return window.property_editor._widgets['water_caustic_reach_slider']


def test_the_reach_slider_runs_16_to_4096_and_shows_only_with_caustics_on(fio_session):
    session = fio_session(MAP, size=(200, 160))
    brush = _water(session)
    combo, slider = _combo(session, brush), _reach(session, brush)
    assert (slider.minimum(), slider.maximum()) == (16, 4096)
    assert slider.value() == 384 and slider.isHidden()
    combo.setCurrentText('Top')
    assert not slider.isHidden()
    assert 'caustic_reach' not in brush                 # the default, unwritten
    slider.setValue(1500)
    assert brush['caustic_reach'] == 1500.0
    session.publish()
    session.publish()
    with session.render_state() as frame:
        params = frame.render_table.caustic_lights()[2]
    assert any(abs(r - 1500.0) < 2000.0 and r > 1500.0 for r in params[:, 1])
    combo.setCurrentText('Off')
    assert slider.isHidden()
    assert 'caustic_reach' not in brush and 'water_caustics' not in brush


def test_the_reach_reads_back_and_out_of_range_is_held_in_it(fio_session):
    from engine.water_caustics import reach_of
    assert reach_of({'caustic_reach': 1e9}) == 4096.0
    assert reach_of({'caustic_reach': 2}) == 16.0
    assert reach_of({'caustic_reach': 'far'}) == 384.0
    session = fio_session(MAP, size=(200, 160))
    brush = _water(session)
    brush.update(water_caustics='both', caustic_reach=900.0)
    slider = _reach(session, brush)
    assert slider.value() == 900 and not slider.isHidden()


def test_the_strength_slider_runs_0_to_8_and_shows_only_with_caustics_on(fio_session):
    from engine.water_caustics import strength_of
    assert strength_of({'caustic_strength': 20}) == 8.0
    assert strength_of({'caustic_strength': -1}) == 0.0
    assert strength_of({}) == 1.0
    session = fio_session(MAP, size=(200, 160))
    brush = _water(session)
    combo = _combo(session, brush)
    strength = session.window.property_editor._widgets['water_caustic_strength_slider']
    assert (strength.minimum(), strength.maximum()) == (0, 800)
    assert strength.value() == 100 and strength.isHidden()
    combo.setCurrentText('Both')
    assert not strength.isHidden() and 'caustic_strength' not in brush
    strength.setValue(250)
    assert brush['caustic_strength'] == 2.5
    session.publish()
    session.publish()
    with session.render_state() as frame:
        params = frame.render_table.caustic_lights()[2]
    assert 2.5 in [round(float(v), 2) for v in params[:, 0]]
    combo.setCurrentText('Off')
    assert strength.isHidden() and 'caustic_strength' not in brush
