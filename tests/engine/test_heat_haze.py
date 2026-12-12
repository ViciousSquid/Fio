"""Heat haze: what the entity table and the row builder hand the renderer.

A FIRE Effect has hot air shimmering over it (``heat_haze``, on unless
turned off); an EXPLOSION leaves the same haze over and around its fireball,
as does the explosion an explosive Prop spawns, unless turned off. The renderers draw every fire's haze in one instanced
draw from :func:`haze_rows`, the explosions' from their own rows
(engine/renderer/core/heat_haze.py); the pictures are checked in
tests/visual/test_heat_haze_gl.py.
"""

import numpy as np
import pytest

pytest.importorskip("PyQt5", reason="Effect is an editor Thing")
pytest.importorskip("OpenGL")
pytestmark = pytest.mark.qt

from editor.things import Effect                                    # noqa: E402
from engine import shaders                                          # noqa: E402
from engine.entity_table import EntityTable, _CLOCK_ORIGIN          # noqa: E402
from engine.renderer.core import heat_haze                          # noqa: E402
from engine.renderer.forward import explosion_rows as er            # noqa: E402


def _table(things):
    table = EntityTable()
    table.begin_frame(list(things), epoch=1)
    return table, np.asarray(table.effect_slots, dtype=np.int32)


def _effect(kind, pos=(0.0, 0.0, 0.0), **props):
    props.setdefault("effect_type", kind)
    return Effect(pos=pos, properties=props)


def test_a_fire_has_heat_haze_unless_it_is_turned_off():
    table, slots = _table([_effect("FIRE"), _effect("FIRE", heat_haze=False),
                           _effect("FIRE", heat_haze="no"), _effect("ORB"),
                           _effect("EXPLOSION")])
    assert list(table.effect_haze[slots]) == [True, False, False, False, True]


def test_an_explosion_has_heat_haze_unless_it_is_turned_off():
    table, slots = _table([_effect("EXPLOSION"), _effect("EXPLOSION", heat_haze=False),
                           _effect("EXPLOSION", heat_haze="off")])
    assert list(table.effect_haze[slots]) == [True, False, False]


def test_an_explosions_haze_rides_in_its_row():
    table, slots = _table([_effect("EXPLOSION", (1.0, 0.0, 0.0), heat_haze=False),
                           _effect("EXPLOSION", (2.0, 0.0, 0.0))])
    for rows in (er._rows_loop(table, slots, None, _CLOCK_ORIGIN),
                 er._rows_table(table, slots, None, _CLOCK_ORIGIN)):
        rows = er.as_float32(rows)
        haze = {float(r[shaders.EXPLOSION_COLUMNS['x']]): float(r[shaders.EXPLOSION_COLUMNS['haze']])
                for r in rows}
        assert haze == {1.0: 0.0, 2.0: 1.0}
        assert er.any_haze(rows)
    quiet, quiet_slots = _table([_effect("EXPLOSION", heat_haze=False)])
    assert not er.any_haze(er._rows_loop(quiet, quiet_slots, None, _CLOCK_ORIGIN))
    assert not er.any_haze(er._rows_table(quiet, quiet_slots, None, _CLOCK_ORIGIN))


def test_an_explosions_haze_has_no_ring():
    # Where an explosion goes off the air shimmers, strongest in the middle
    # and fading to nothing at the rim; no front sweeps outward.
    vert = shaders.DEFAULT_SHADERS["explosion_haze.vert"]
    frag = shaders.DEFAULT_SHADERS["explosion_haze.frag"]
    assert "float fall = 1.0 - r2;" in frag and "amount = fall * fall" in frag
    assert "band" not in frag and "outward" not in frag
    assert "reach" not in vert
    assert "blast_wave.vert" not in shaders.DEFAULT_SHADERS


def test_haze_rows_are_the_fires_with_haze_each_with_its_place_seed_and_size():
    table, slots = _table([
        _effect("FIRE", (10.0, 20.0, 30.0), width=52.0, height=80.0),
        _effect("FIRE", (40.0, 0.0, 0.0), heat_haze=False),
        _effect("EXPLOSION", (0.0, 0.0, 0.0)),
        _effect("FIRE", (-5.0, 1.0, 2.0), width=20.0, height=30.0)])
    rows = heat_haze.haze_rows(table, slots)
    assert rows.dtype == np.float32 and rows.shape == (2, shaders.HEAT_HAZE_FLOATS)
    assert rows[0].tolist()[:3] == [10.0, 20.0, 30.0]
    assert rows[0].tolist()[4:] == [52.0, 80.0]
    assert rows[1].tolist()[4:] == [20.0, 30.0]
    fire = slots[0]
    assert rows[0, 3] == np.float32(table.effect_seed[fire])


def test_fires_out_of_reach_have_no_haze_and_none_at_all_is_none():
    near = _effect("FIRE", (100.0, 0.0, 0.0))
    far = _effect("FIRE", (heat_haze.HAZE_DISTANCE + 50.0, 0.0, 0.0))
    table, slots = _table([near, far])
    rows = heat_haze.haze_rows(table, slots, camera_xz=(0.0, 0.0))
    assert rows[:, 0].tolist() == [100.0]
    assert heat_haze.haze_rows(table, slots, camera_xz=(1e6, 1e6)) is None
    assert heat_haze.haze_rows(table, slots[:0]) is None
    quiet, quiet_slots = _table([_effect("FIRE", heat_haze=False), _effect("ORB")])
    assert heat_haze.haze_rows(quiet, quiet_slots) is None


def test_a_thousand_fires_are_one_row_block_built_without_a_python_loop():
    fires = [_effect("FIRE", (float(i), 0.0, 0.0)) for i in range(1000)]
    table, slots = _table(fires)
    rows = heat_haze.haze_rows(table, slots, camera_xz=(0.0, 0.0))
    assert rows.shape == (1000, shaders.HEAT_HAZE_FLOATS)
    assert rows.flags.c_contiguous


@pytest.mark.parametrize("name", ["heat_haze", "explosion_haze"])
def test_the_haze_reads_the_frame_through_scene_color(name):
    # The HD renderer turns reads of a sampler named sceneColor from its
    # scene light back into display colour; under any other name the copy
    # would be converted twice and show as a lighter, tinted shape.
    frag = shaders.DEFAULT_SHADERS[name + ".frag"]
    assert "uniform sampler2D sceneColor;" in frag
    assert "texture(sceneColor," in frag


def test_a_barrel_hands_its_heat_haze_to_the_explosion_it_spawns():
    from engine.explosions import BURN_FIRE_LOOK, barrel_effect
    from engine.prop_entity import Prop
    plain = Prop(properties={"name": "b", "explosive": True, "explosion_radius": 200.0})
    clear = Prop(properties={"name": "b", "explosive": True, "explosion_radius": 200.0,
                             "heat_haze": False})
    assert barrel_effect(plain, (0.0, 0.0, 0.0)).properties["heat_haze"] is True
    table, slots = _table([barrel_effect(plain, (0.0, 0.0, 0.0)),
                           barrel_effect(clear, (0.0, 0.0, 0.0))])
    assert list(table.effect_haze[slots]) == [True, False]
    # The flame a burning barrel carries is a plain FIRE: haze and all.
    burning, burn_slots = _table([_effect("FIRE", **{k: v for k, v in BURN_FIRE_LOOK.items()
                                                     if k != "effect_type"})])
    assert burning.effect_haze[burn_slots[0]]
