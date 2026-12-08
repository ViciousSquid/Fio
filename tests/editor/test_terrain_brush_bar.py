"""The terrain brush's size, intensity and feather are on a bar across the top
of the 3D view, shown while a sculpt/stamp tool is active; the Terrain Editor
only picks the tool."""

import pytest

pytest.importorskip("PyQt5", reason="the 3D view is editor-tier")

from PyQt5.QtCore import QEvent, Qt  # noqa: E402
from PyQt5.QtGui import QKeyEvent  # noqa: E402
from PyQt5.QtWidgets import QSlider, QWidget  # noqa: E402

pytestmark = pytest.mark.qt


@pytest.fixture
def editor(main_window, qt_app):
    from engine.terrain import Terrain

    window = main_window
    window.terrain = Terrain(seed=42)
    window.state.terrain_data = window.terrain.to_dict()
    window._show_terrain_editor_panel()
    panel = window.terrain_editor_window
    yield window, panel, window.view_3d
    window.view_3d.terrain_edit.set_terrain_sculpt_active(False)


def _open_sculpt_tab(panel, qt_app):
    panel._terrain_tabs.setCurrentIndex(panel._sculpt_stamp_tab_index)
    qt_app.processEvents()


def _key(view, key, modifiers=Qt.NoModifier):
    view.keyPressEvent(QKeyEvent(QEvent.KeyPress, key, modifiers))


def test_the_bar_is_hidden_until_a_terrain_tool_is_active(editor, qt_app):
    _window, panel, view = editor
    bar = view.terrain_brush_bar
    assert bar.parent() is view
    assert not bar.isVisible()
    _open_sculpt_tab(panel, qt_app)
    assert view.terrain_sculpt_active
    assert bar.isVisible()
    assert bar.geometry().top() < 40, "the bar sits at the top of the view"
    assert view.rect().contains(bar.geometry())

    panel._terrain_tabs.setCurrentIndex(0)
    qt_app.processEvents()
    assert not view.terrain_sculpt_active
    assert not bar.isVisible()


def test_the_bar_shows_the_active_tool_s_controls(editor, qt_app):
    _window, panel, view = editor
    bar = view.terrain_brush_bar
    _open_sculpt_tab(panel, qt_app)

    panel.set_paint_tool_mode('sculpt')
    panel.set_sculpt_mode('flatten')
    assert bar.tool_label.text() == "Sculpt · Flatten"
    assert bar.size_slider.isVisibleTo(bar)
    assert bar.strength_slider.isVisibleTo(bar)
    assert not bar.feather_slider.isVisibleTo(bar)

    panel.set_paint_tool_mode('stamp')
    assert bar.tool_label.text() == "Stamp"
    assert bar.size_slider.isVisibleTo(bar)
    assert bar.opacity_slider.isVisibleTo(bar)
    assert bar.feather_slider.isVisibleTo(bar)
    assert not bar.strength_slider.isVisibleTo(bar)


def test_slider_changes_reach_what_the_sculpt_code_reads(editor, qt_app):
    _window, panel, view = editor
    bar = view.terrain_brush_bar
    _open_sculpt_tab(panel, qt_app)

    bar.size_slider.slider.setValue(200)
    assert view.terrain_brush.size == 200
    assert view.terrain_sculpt_radius == 100.0
    bar.strength_slider.slider.setValue(75)
    assert view.terrain_sculpt_strength == 75.0
    bar.feather_slider.slider.setValue(60)
    assert view.terrain_sculpt_feather == pytest.approx(0.6)
    bar.opacity_slider.slider.setValue(40)
    assert view.terrain_brush.opacity == pytest.approx(0.4)
    assert bar.size_slider.value.text() == "200"
    assert bar.feather_slider.value.text() == "60%"


def test_a_stamp_uses_the_bar_s_size_feather_and_intensity(editor, qt_app, monkeypatch):
    window, panel, view = editor
    _open_sculpt_tab(panel, qt_app)
    panel.set_paint_tool_mode('stamp')
    bar = view.terrain_brush_bar
    bar.size_slider.slider.setValue(120)
    bar.feather_slider.slider.setValue(50)
    bar.opacity_slider.slider.setValue(30)
    placed = []
    monkeypatch.setattr(view.terrain_edit, 'raycast_terrain', lambda mx, my: (5.0, 0.0, 7.0))
    monkeypatch.setattr(window.asset_browser, 'get_selected_filepath',
                        lambda: 'assets/textures/cobblestone.jpg')
    monkeypatch.setattr(window.terrain, 'add_paint_stamp',
                        lambda *a, **kw: placed.append((a, kw)) or None)
    view.terrain_edit._apply_sculpt_at_mouse(10, 10)
    (args, kwargs), = placed
    assert args[2] == 60.0
    assert kwargs['feather'] == pytest.approx(0.5)
    assert kwargs['opacity'] == pytest.approx(0.3)


def test_setting_the_view_s_values_moves_the_bar(editor, qt_app):
    _window, panel, view = editor
    bar = view.terrain_brush_bar
    _open_sculpt_tab(panel, qt_app)
    view.terrain_sculpt_radius = 40.0
    view.terrain_sculpt_strength = 5.0
    assert bar.size_slider.slider.value() == 80
    assert bar.strength_slider.slider.value() == 5


def test_brackets_size_the_brush_and_the_bar_follows(editor, qt_app):
    window, panel, view = editor
    bar = view.terrain_brush_bar
    _open_sculpt_tab(panel, qt_app)
    panel.set_paint_tool_mode('sculpt')
    grid = view.grid_size
    view.terrain_brush.set_size(100)
    view.terrain_brush.set_strength(20)

    _key(view, Qt.Key_BracketRight)
    assert view.terrain_brush.size == 125
    assert bar.size_slider.slider.value() == 125
    _key(view, Qt.Key_BracketLeft)
    _key(view, Qt.Key_BracketLeft)
    assert view.terrain_brush.size == 80
    assert bar.size_slider.value.text() == "80"

    _key(view, Qt.Key_BraceRight, Qt.ShiftModifier)
    assert view.terrain_brush.strength == 25
    assert bar.strength_slider.slider.value() == 25
    _key(view, Qt.Key_BracketLeft, Qt.ShiftModifier)
    assert view.terrain_brush.strength == 20
    assert view.grid_size == grid, "[ ] size the brush, not the grid, while sculpting"

    # The main window's own [ ] (focus elsewhere) sizes the brush too.
    window.keyPressEvent(QKeyEvent(QEvent.KeyPress, Qt.Key_BracketRight, Qt.NoModifier))
    assert view.terrain_brush.size == 100
    assert view.grid_size == grid


def test_brackets_still_size_the_grid_when_not_sculpting(editor, qt_app):
    window, _panel, view = editor
    assert not view.terrain_sculpt_active
    size = view.terrain_brush.size
    view.grid_size = 16
    _key(view, Qt.Key_BracketRight)
    assert view.terrain_brush.size == size
    assert view.grid_size == 32


def test_the_bar_never_takes_the_keyboard_focus(editor, qt_app):
    _window, panel, view = editor
    _open_sculpt_tab(panel, qt_app)
    bar = view.terrain_brush_bar
    for widget in [bar, *bar.findChildren(QWidget)]:
        assert widget.focusPolicy() == Qt.NoFocus, widget
    assert bar.testAttribute(Qt.WA_NoMousePropagation)


def test_the_panel_no_longer_has_the_brush_sliders(editor, qt_app):
    _window, panel, view = editor
    _open_sculpt_tab(panel, qt_app)
    for name in ('sculpt_radius_slider', 'sculpt_strength_slider',
                 'stamp_feather_slider', 'sculpt_radius_value',
                 'sculpt_strength_value', 'stamp_feather_value'):
        assert not hasattr(panel, name), name
    sculpt_page = panel._terrain_tabs.widget(panel._sculpt_stamp_tab_index)
    assert sculpt_page.findChildren(QSlider) == []
    # The tool choice stays in the panel.
    assert set(panel.paint_tool_buttons) == {'sculpt', 'stamp'}
    assert set(panel.sculpt_mode_buttons) == {'raise', 'lower', 'flatten'}


def test_brush_values_outlive_the_panel(editor, qt_app):
    window, panel, view = editor
    _open_sculpt_tab(panel, qt_app)
    view.terrain_brush_bar.size_slider.slider.setValue(300)
    window.close_terrain_editor()
    qt_app.processEvents()
    assert not view.terrain_brush_bar.isVisible()
    window._show_terrain_editor_panel()
    panel = window.terrain_editor_window
    _open_sculpt_tab(panel, qt_app)
    assert view.terrain_brush.size == 300
    assert view.terrain_brush_bar.size_slider.slider.value() == 300
