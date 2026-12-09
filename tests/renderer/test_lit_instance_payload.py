"""Colour and alpha for the lit pass's instance payload.

The per-brush path chose these with an if/elif chain; the instanced path
writes masks over one array, so the write order is what encodes the priority.
Getting that order wrong is invisible in most scenes -- a selected trigger is
an unusual thing to have on screen -- so it is pinned here rather than left to
the pixel tests.

Alpha in particular has no other coverage: the transparent pass enables
blending without ever setting a blend function, so a trigger's 0.3 does not
currently reach the image at all (GL's default GL_ONE/GL_ZERO ignores it).
That is pre-existing behaviour, and not something to change here -- but the
value still has to match what the per-brush path set, or fixing the blend
func later would silently change what triggers look like.
"""

import numpy as np
import pytest

pytest.importorskip("PyQt5", reason="renderer tests import editor Things")

from engine import render_table as rt
from engine.render_table import RenderTable
pytestmark = pytest.mark.qt

from engine.renderer.forward import ForwardRenderer
from engine.renderer.forward.instancing import (_TRIGGER_COLOR, _SELECTED_COLOR,
                               _SUBTRACT_COLOR)


def _brush(bid, **kw):
    b = {'id': bid, 'pos': [0.0, 0.0, 0.0], 'size': [64.0, 64.0, 64.0],
         'textures': {}}
    b.update(kw)
    return b


def _payload(brushes, selected=None):
    table = RenderTable()
    table.sync(brushes, 1)
    slots = np.arange(table.count, dtype=np.int32)
    chosen = -1 if selected is None else table.slot_of_id[selected]
    return ForwardRenderer.lit_instance_payload(table, slots, chosen)


def test_a_plain_brush_uses_its_own_colour_at_full_alpha():
    payload = _payload([_brush('a', tint=[255, 0, 0])])
    np.testing.assert_allclose(payload[0, 0:3], [1.0, 0.0, 0.0], atol=1e-6)
    assert payload[0, 3] == pytest.approx(1.0)


def test_a_trigger_is_cyan_and_partly_transparent():
    payload = _payload([_brush('t', is_trigger=True, tint=[255, 0, 0])])
    np.testing.assert_allclose(payload[0, 0:3], _TRIGGER_COLOR, atol=1e-6)
    assert payload[0, 3] == pytest.approx(0.3), (
        "a trigger's alpha is what the per-brush path uploaded; it must survive "
        "the move into instance data even while the pass's blend func does not "
        "yet let it show")


def test_a_subtract_brush_is_red():
    payload = _payload([_brush('s', operation='subtract', tint=[0, 255, 0])])
    np.testing.assert_allclose(payload[0, 0:3], _SUBTRACT_COLOR, atol=1e-6)


def test_the_selected_brush_is_yellow():
    brushes = [_brush('a'), _brush('b')]
    payload = _payload(brushes, selected='b')
    np.testing.assert_allclose(payload[1, 0:3], _SELECTED_COLOR, atol=1e-6)
    assert not np.allclose(payload[0, 0:3], _SELECTED_COLOR)


def test_a_selected_trigger_still_reads_as_a_trigger():
    """The if/elif chain tested is_trigger first, so it outranks selection."""
    brushes = [_brush('t', is_trigger=True)]
    payload = _payload(brushes, selected='t')
    np.testing.assert_allclose(payload[0, 0:3], _TRIGGER_COLOR, atol=1e-6)
    assert payload[0, 3] == pytest.approx(0.3)


def test_a_selected_subtract_brush_reads_as_selected():
    """Selection outranks subtract, which the chain tested last."""
    brushes = [_brush('s', operation='subtract')]
    payload = _payload(brushes, selected='s')
    np.testing.assert_allclose(payload[0, 0:3], _SELECTED_COLOR, atol=1e-6)


def test_an_unselected_scene_touches_no_colours_it_should_not():
    brushes = [_brush('a', tint=[10, 20, 30]), _brush('b', tint=[40, 50, 60])]
    payload = _payload(brushes)
    table = RenderTable()
    table.sync(brushes, 1)
    np.testing.assert_allclose(payload[:, 0:3], table.colour[:2], atol=1e-6)
    np.testing.assert_allclose(payload[:, 3], 1.0)


def test_an_empty_slot_array_yields_an_empty_payload():
    table = RenderTable()
    table.sync([_brush('a')], 1)
    payload = ForwardRenderer.lit_instance_payload(
        table, np.empty(0, dtype=np.int32), -1)
    assert payload.shape == (0, 4)


def test_selecting_on_a_kept_payload_matches_a_payload_made_selected():
    """M3.1: the lit pass keeps its payload across selection changes and
    applies the selection as it draws (``lit_payload_selecting``); that must
    read exactly as the payload made with the selection, whatever is
    selected -- a plain brush, a subtract brush, a trigger (which stays a
    trigger), nothing, or a brush not in the rows."""
    brushes = [_brush('a', tint=[255, 0, 0]), _brush('s', operation='subtract'),
               _brush('t', is_trigger=True), _brush('b', tint=[0, 0, 255])]
    table = RenderTable()
    table.sync(brushes, 1)
    slots = np.array([3, 0, 2, 1], dtype=np.int32)
    kept = ForwardRenderer.lit_instance_payload(table, slots)
    for selected in (-1, 0, 1, 2, 3):
        for rows in (slots, slots[:2]):
            got = ForwardRenderer.lit_payload_selecting(
                table, rows, kept[:len(rows)], selected)
            want = ForwardRenderer.lit_instance_payload(table, rows, selected)
            assert np.array_equal(got, want), (selected, rows)
    # The kept payload itself is never written.
    assert np.array_equal(kept, ForwardRenderer.lit_instance_payload(table, slots))


@pytest.mark.parametrize('renderer_module', ['forward', 'hd_high'])
def test_trigger_and_gravity_take_the_editor_s_tool_opacity(renderer_module):
    """settings.ini [Display] ToolOpacity reaches the trigger and gravity
    rows (the render config's ``tool_opacity``); other rows stay opaque."""
    import importlib
    instancing = importlib.import_module(f'engine.renderer.{renderer_module}.instancing')
    table = RenderTable()
    table.sync([_brush('t', is_trigger=True), _brush('g', is_gravity_volume=True),
                _brush('p')], 1)
    slots = np.arange(table.count, dtype=np.int32)
    payload = instancing.InstancingMixin.lit_instance_payload(table, slots, -1,
                                                          trigger_alpha=0.65)
    alpha = {bid: payload[table.slot_of_id[bid], 3] for bid in ('t', 'g', 'p')}
    assert alpha == pytest.approx({'t': 0.65, 'g': 0.65, 'p': 1.0})
    assert instancing.TRIGGER_ALPHA == pytest.approx(0.3)


def test_tool_opacity_in_settings_round_trips(main_window):
    """Settings > 3D View's Tool Brush Opacity slider shows and writes
    [Display] ToolOpacity, which the 3D view reads (tool_textures.opacity)."""
    from editor.SettingsWindow import SettingsWindow
    from engine import tool_textures
    config = main_window.config
    if not config.has_section('Display'):
        config.add_section('Display')
    config.set('Display', 'ToolOpacity', '45')
    dialog = SettingsWindow(config, main_window)
    try:
        assert dialog.tool_opacity_slider.value() == 45
        dialog.tool_opacity_slider.setValue(65)
        dialog._save_settings()
        assert config.get('Display', 'ToolOpacity') == '65'
        assert tool_textures.opacity(config) == pytest.approx(0.65)
    finally:
        dialog.deleteLater()
    assert 0.0 <= main_window.view_3d.tool_opacity <= 1.0
