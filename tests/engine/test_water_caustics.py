"""Water caustics: the lights water casts (engine/water_caustics.py)."""

import numpy as np
import pytest

from engine import water_caustics
from engine.water_caustics import caustic_colour, caustic_lights, mode_of


def _table(*waters):
    from engine.render_table import RenderTable
    from tests.helpers.worlds import box_brush
    brushes = []
    for k, (pos, size, extra) in enumerate(waters):
        b = box_brush(f"w{k}", pos, size)
        b.update(is_water=True, shader='Water')
        b.update(extra)
        brushes.append(b)
    table = RenderTable()
    table.begin_frame(brushes, 1)
    return table


def test_modes():
    assert water_caustics.CHOICES == ('off', 'top', 'side', 'both')
    assert mode_of({}) == 0
    assert mode_of({'water_caustics': 'top'}) == water_caustics.UP
    assert mode_of({'water_caustics': 'Side'}) == water_caustics.SIDES
    # The earlier names still read.
    assert mode_of({'water_caustics': 'up'}) == water_caustics.UP
    assert mode_of({'water_caustics': 'sides'}) == water_caustics.SIDES
    assert mode_of({'water_caustics': 'both'}) == water_caustics.UP | water_caustics.SIDES
    assert mode_of({'water_caustics': 'off'}) == 0
    assert mode_of({'water_caustics': 3}) == 0


def test_the_light_is_the_tint_at_full_brightness():
    blue = caustic_colour([0.05, 0.45, 0.55])
    assert blue.max() == pytest.approx(1.0) and np.argmax(blue) == 2
    green = caustic_colour([0.15, 0.6, 0.2])
    assert green.max() == pytest.approx(1.0) and np.argmax(green) == 1
    red = caustic_colour([0.6, 0.1, 0.1])
    assert np.argmax(red) == 0 and red[1] == pytest.approx(red[2])
    # A dark tint is still its hue; no tint at all, white.
    assert caustic_colour([0.0, 0.1, 0.2]).tolist() == pytest.approx(
        caustic_colour([0.0, 0.5, 1.0]).tolist())
    assert caustic_colour([0.0, 0.0, 0.0]).tolist() == [1.0, 1.0, 1.0]


def test_caustic_lights_follow_the_water_tint():
    table = _table(((0, -50, 0), (400, 100, 300),
                    {'water_caustics': 'top', 'water_tint': [0.1, 0.7, 0.2]}))
    positions, colours, params, on, sizes, caustic = caustic_lights(table)
    assert colours[0].tolist() == pytest.approx(caustic_colour([0.1, 0.7, 0.2]).tolist())
    assert caustic[0].tolist() == pytest.approx([water_caustics.UP, 200, 150, 50])
    # Just under the surface (top 0), over the middle of the water.
    assert positions[0].tolist() == pytest.approx([0, -water_caustics.UP_DEPTH, 0])


def test_no_caustic_water_no_lights():
    assert caustic_lights(_table(((0, -50, 0), (400, 100, 300), {}))) is None


def test_caustic_lights_cast_no_shadows():
    from engine.entity_table import EntityTable
    table = _table(((0, -50, 0), (400, 100, 300),
                    {'water_caustics': 'both', 'caustic_shadows': True}))
    lights = caustic_lights(table)
    assert int(lights[5][0, 0]) == water_caustics.UP | water_caustics.SIDES
    etable = EntityTable()
    etable.begin_frame([], epoch=1)
    etable.set_aux_lights(lights)
    assert not etable.light_casts_shadows[etable._aux_base]


def test_the_entity_table_says_whether_it_holds_a_caustic_light():
    from engine.entity_table import EntityTable
    etable = EntityTable()
    etable.begin_frame([], epoch=1)
    assert not etable.has_caustics
    etable.set_aux_lights(caustic_lights(_table(
        ((0, -50, 0), (400, 100, 300), {'water_caustics': 'top'}))))
    assert etable.has_caustics
    # An emissive brush's light is not a caustic.
    plain = (np.zeros((1, 3)), np.ones((1, 3), np.float32), np.array([[1.0, 300.0]], np.float32),
             np.ones(1, bool), np.zeros(1, np.float32))
    etable.set_aux_lights(plain)
    assert not etable.has_caustics
    etable.set_aux_lights(None)
    assert not etable.has_caustics
