"""The terrain brush lives on a bar across the top of the 3D view.

Sculpting starts from a terrain's right-click menu ("Sculpt/Stamp", in the
Scene Hierarchy) and stops with Esc, the same item again,
selecting something else or another tool. The bar (shown while it is on)
holds the mode (Sculpt / Stamp), the sculpt tool (Raise / Lower / Flatten / Smooth),
the stamp texture, the size / intensity / feather sliders and a "⋯" menu with
Clear Sculpt, Clear Texture Paint and the stamp file. The Terrain Editor no
longer has a Sculpt/Stamp tab, nor anything that starts sculpting.
"""

import pytest

pytest.importorskip("PyQt5", reason="the 3D view is editor-tier")

from PyQt5.QtCore import QEvent, QPoint, QPointF, Qt  # noqa: E402
from PyQt5.QtGui import QContextMenuEvent, QKeyEvent, QWheelEvent  # noqa: E402
from PyQt5.QtWidgets import (  # noqa: E402
    QMenu, QPushButton, QSlider, QToolButton, QWidget,
)

from editor import terrain_brush_actions  # noqa: E402

pytestmark = pytest.mark.qt


@pytest.fixture
def editor(main_window, qt_app):
    from engine.terrain import Terrain

    window = main_window
    window.terrain = Terrain(seed=42)
    window.state.terrain_data = window.terrain.to_dict()
    window._show_terrain_editor_panel()
    panel = window.terrain_editor_window
    window.view_3d.terrain_brush.set_tool('raise')
    yield window, panel, window.view_3d
    window.view_3d.terrain_edit.set_terrain_sculpt_active(False)


def _sculpt_on(panel, qt_app, tool=None):
    assert terrain_brush_actions.set_terrain_sculpt(panel.editor, True)
    if tool is not None:
        panel.editor.view_3d.terrain_brush.set_tool(tool)
    qt_app.processEvents()


@pytest.fixture
def choose(monkeypatch):
    """Answer the next context menu with the item called *text*, as a click
    on it would (its triggered handlers run); records the menus' items."""
    shown = []
    answer = {}

    def exec_(menu, *args, **kwargs):
        items = {a.text(): a for a in menu.actions() if not a.isSeparator()}
        shown.append({t: (a.isEnabled(), a.isCheckable() and a.isChecked())
                      for t, a in items.items()})
        action = items.get(answer.get('text'))
        if action is not None and action.isEnabled():
            action.trigger()
        return action

    monkeypatch.setattr(QMenu, 'exec_', exec_)

    def pick(text):
        answer['text'] = text
        return shown
    return pick


def _right_click_top_view(window, qt_app, world=(0.0, 0.0)):
    view = window.view_top
    pos = view.world_to_screen(QPointF(*world)).toPoint()
    view.contextMenuEvent(QContextMenuEvent(QContextMenuEvent.Mouse, pos))
    qt_app.processEvents()


def _right_click_hierarchy_terrain(window, qt_app, index=0):
    hierarchy = window.scene_hierarchy
    hierarchy.refresh_list()
    qt_app.processEvents()
    tree = hierarchy.tree
    rows = []
    stack = [tree.topLevelItem(i) for i in range(tree.topLevelItemCount())]
    while stack:
        item = stack.pop(0)
        if item.data(0, Qt.UserRole) == ('terrain', index):
            rows.append(item)
        stack.extend(item.child(i) for i in range(item.childCount()))
    assert rows, "no terrain row"
    tree.scrollToItem(rows[0])
    hierarchy.open_menu(tree.visualItemRect(rows[0]).center())
    qt_app.processEvents()


def _key(view, key, modifiers=Qt.NoModifier):
    view.keyPressEvent(QKeyEvent(QEvent.KeyPress, key, modifiers))


# -- turning the brush on and off ------------------------------------------


def test_the_2d_view_s_menu_has_no_sculpt_item(editor, qt_app, choose):
    """Sculpting starts from the Scene Hierarchy only: the 2D views' menu,
    on the terrain or off it, never offers it."""
    window, _panel, view = editor
    window.set_selected_objects([])
    shown = choose(None)
    _right_click_top_view(window, qt_app)
    (x0, x1), (z0, z1) = window.terrain.get_terrain_bounds()
    _right_click_top_view(window, qt_app, (x1 + 500.0, z1 + 500.0))
    assert shown, "the menu opened"
    for menu in shown:
        assert "Sculpt/Stamp" not in menu
    assert not view.terrain_sculpt_active


def test_a_locked_terrain_offers_it_disabled(editor, qt_app, choose):
    window, _panel, view = editor
    window.set_terrain_locked(True, window.terrain)
    shown = choose("Sculpt/Stamp")
    _right_click_hierarchy_terrain(window, qt_app)
    assert shown[-1]["Sculpt/Stamp"][0] is False
    assert not view.terrain_sculpt_active
    window.set_terrain_locked(False, window.terrain)


def test_the_scene_hierarchy_menu_starts_and_stops_sculpting(editor, qt_app, choose):
    window, _panel, view = editor
    shown = choose("Sculpt/Stamp")
    _right_click_hierarchy_terrain(window, qt_app)
    assert "Sculpt/Stamp" in shown[-1] and "Edit Terrain..." in shown[-1]
    assert shown[-1]["Sculpt/Stamp"] == (True, False)
    assert view.terrain_sculpt_active and view.terrain_brush_bar.isVisible()
    _right_click_hierarchy_terrain(window, qt_app)
    assert shown[-1]["Sculpt/Stamp"] == (True, True)
    assert not view.terrain_sculpt_active


def test_escape_in_the_view_turns_it_off(editor, qt_app):
    _window, panel, view = editor
    _sculpt_on(panel, qt_app)
    _key(view, Qt.Key_Escape)
    assert not view.terrain_sculpt_active
    assert not view.terrain_brush_bar.isVisible()


def test_selecting_something_else_or_another_tool_turns_it_off(editor, qt_app):
    window, panel, view = editor
    _sculpt_on(panel, qt_app)
    window.select_terrain(window.terrain)       # the terrain again: stays on
    assert view.terrain_sculpt_active
    brush = {'pos': [0, 64, 0], 'size': [32, 32, 32]}
    window.state.brushes.append(brush)
    window.set_selected_objects([brush])
    assert not view.terrain_sculpt_active

    window.set_selected_objects([])
    _sculpt_on(panel, qt_app)
    window.set_clip_mode(True)
    assert not view.terrain_sculpt_active
    window.set_clip_mode(False)
    _sculpt_on(panel, qt_app)
    window.set_tool_mode('brush')
    assert not view.terrain_sculpt_active


def test_the_terrain_editor_neither_starts_nor_stops_sculpting(editor, qt_app):
    window, panel, view = editor
    assert not view.terrain_sculpt_active, "opening it did not start sculpting"
    _sculpt_on(panel, qt_app)
    window.close_terrain_editor()
    qt_app.processEvents()
    assert view.terrain_sculpt_active
    window._show_terrain_editor_panel()
    qt_app.processEvents()
    assert view.terrain_sculpt_active


def test_the_sculpt_stamp_tab_is_gone(editor, qt_app):
    _window, panel, _view = editor
    tabs = panel._terrain_tabs
    names = [tabs.tabText(i) for i in range(tabs.count())]
    assert not any("Sculpt" in n or "Stamp" in n for n in names), names
    for name in ('_sculpt_stamp_tab_index', 'stamp_file_button', 'sculpt_info_label',
                 'stamp_texture_label', 'paint_tool_buttons', 'sculpt_mode_buttons',
                 'sculpt_radius_slider', 'sculpt_strength_slider', 'stamp_feather_slider',
                 'brush_toggle_btn'):
        assert not hasattr(panel, name), name
    texts = {b.text() for b in panel.findChildren(QPushButton)}
    assert not texts & {"Sculpt", "Stamp", "Sculpt / Stamp", "Raise", "Lower",
                        "Flatten", "Clear Sculpt", "Clear Texture Paint"}, texts


# -- the bar's controls ----------------------------------------------------


def test_the_bar_shows_the_active_mode_s_controls(editor, qt_app):
    _window, panel, view = editor
    bar = view.terrain_brush_bar
    _sculpt_on(panel, qt_app, 'flatten')
    assert bar.tool_text() == "Sculpt · Flatten"
    assert bar.mode_button.text() == "Sculpt"
    assert bar.tool_button.text() == "Flatten ▾"
    assert bar.tool_button.isVisibleTo(bar)
    assert not bar.stamp_thumb.isVisibleTo(bar)
    assert bar.size_slider.isVisibleTo(bar)
    assert bar.strength_slider.isVisibleTo(bar)
    assert not bar.feather_slider.isVisibleTo(bar)

    view.terrain_brush.set_tool('stamp')
    assert bar.mode_button.text() == "Stamp"
    assert not bar.tool_button.isVisibleTo(bar), "stamping has no Raise/Lower/Flatten"
    assert bar.stamp_thumb.isVisibleTo(bar)
    assert bar.size_slider.isVisibleTo(bar)
    assert bar.opacity_slider.isVisibleTo(bar)
    assert bar.feather_slider.isVisibleTo(bar)
    assert not bar.strength_slider.isVisibleTo(bar)


def test_clicking_the_mode_switches_sculpt_and_stamp(editor, qt_app):
    _window, panel, view = editor
    bar = view.terrain_brush_bar
    _sculpt_on(panel, qt_app, 'lower')
    assert bar.mode_button.toolTip() == "Switch to Stamp"
    bar.mode_button.click()
    assert view.terrain_sculpt_mode == 'stamp'
    assert bar.mode_button.toolTip() == "Switch to Sculpt"
    assert bar.feather_slider.isVisibleTo(bar)
    bar.mode_button.click()
    assert view.terrain_sculpt_mode == 'lower', "back to the sculpt tool used last"
    assert bar.strength_slider.isVisibleTo(bar)


def test_leaving_stamp_lets_go_of_the_selected_stamps(editor, qt_app):
    window, panel, view = editor
    _sculpt_on(panel, qt_app, 'stamp')
    window.terrain.selected_stamp_ids = {'a'}
    cleared = []
    window.terrain.set_selected_stamps = lambda ids: cleared.append(tuple(ids))
    view.terrain_brush_bar.mode_button.click()
    assert cleared == [()]


def test_slider_changes_reach_what_the_sculpt_code_reads(editor, qt_app):
    _window, panel, view = editor
    bar = view.terrain_brush_bar
    _sculpt_on(panel, qt_app)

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
    _sculpt_on(panel, qt_app, 'stamp')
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


def test_a_stamp_texture_on_another_drive_is_kept_by_its_full_path(
        editor, qt_app, monkeypatch):
    """On Windows a texture on another drive than Fio has no relative path
    (os.path.relpath raises); the stamp keeps its absolute path instead."""
    import os
    from engine import view_terrain_edit
    window, panel, view = editor
    _sculpt_on(panel, qt_app, 'stamp')
    placed = []
    texture = os.path.abspath('elsewhere/cobblestone.jpg')
    monkeypatch.setattr(view.terrain_edit, 'raycast_terrain', lambda mx, my: (5.0, 0.0, 7.0))
    monkeypatch.setattr(window.asset_browser, 'get_selected_filepath', lambda: texture)
    monkeypatch.setattr(window.terrain, 'add_paint_stamp',
                        lambda *a, **kw: placed.append((a, kw)) or None)

    def other_drive(path, start=None):
        raise ValueError("path is on mount 'C:', start on mount 'D:'")
    monkeypatch.setattr(view_terrain_edit.os.path, 'relpath', other_drive)
    view.terrain_edit._apply_sculpt_at_mouse(10, 10)
    (args, _kwargs), = placed
    assert args[3] == texture.replace(os.sep, '/')


def test_the_stamp_thumbnail_shows_the_asset_browser_texture(editor, qt_app, monkeypatch):
    window, panel, view = editor
    bar = view.terrain_brush_bar
    path = [None]
    monkeypatch.setattr(window.asset_browser, 'get_selected_filepath', lambda: path[0])
    _sculpt_on(panel, qt_app, 'stamp')
    assert bar.stamp_thumb.text() == "?"
    assert "No stamp texture" in bar.stamp_thumb.toolTip()

    import os
    path[0] = os.path.join(window.root_dir, 'assets', 'textures', 'cobblestone.jpg')
    bar.refresh_stamp_thumb()
    assert not bar.stamp_thumb.icon().isNull()
    assert "cobblestone.jpg" in bar.stamp_thumb.toolTip()

    # A click shows where stamp textures are picked: the Asset Browser.
    browser = window.asset_browser
    browser.tabs.setCurrentWidget(browser.tab_models)
    bar.stamp_thumb.click()
    assert browser.tabs.currentWidget() is browser.tab_textures


def test_setting_the_view_s_values_moves_the_bar(editor, qt_app):
    _window, panel, view = editor
    bar = view.terrain_brush_bar
    _sculpt_on(panel, qt_app)
    view.terrain_sculpt_radius = 40.0
    view.terrain_sculpt_strength = 5.0
    assert bar.size_slider.slider.value() == 80
    assert bar.strength_slider.slider.value() == 5


# -- the sculpt tool menu --------------------------------------------------


def test_the_tool_menu_switches_the_sculpt_tool(editor, qt_app):
    _window, panel, view = editor
    bar = view.terrain_brush_bar
    _sculpt_on(panel, qt_app, 'raise')
    assert [a.text() for a in bar.tool_menu.actions()] == ["Raise", "Lower", "Flatten", "Smooth"]
    assert bar.tool_actions['raise'].isChecked()

    bar.tool_actions['lower'].trigger()
    assert view.terrain_sculpt_mode == 'lower'
    assert bar.tool_button.text() == "Lower ▾"
    assert bar.tool_actions['lower'].isChecked()
    assert not bar.tool_actions['raise'].isChecked()

    view.terrain_sculpt_mode = 'flatten'          # set anywhere: the bar follows
    assert bar.tool_button.text() == "Flatten ▾"
    assert bar.tool_actions['flatten'].isChecked()


def test_the_wheel_over_the_tool_cycles_it(editor, qt_app):
    _window, panel, view = editor
    bar = view.terrain_brush_bar
    _sculpt_on(panel, qt_app, 'raise')

    def wheel(dy):
        pos = QPointF(bar.tool_button.rect().center())
        event = QWheelEvent(pos, pos, QPoint(0, 0), QPoint(0, dy), Qt.NoButton,
                            Qt.NoModifier, Qt.NoScrollPhase, False)
        bar.tool_button.wheelEvent(event)

    wheel(-120)
    assert view.terrain_sculpt_mode == 'lower'
    wheel(-120)
    assert view.terrain_sculpt_mode == 'flatten'
    wheel(-120)
    assert view.terrain_sculpt_mode == 'smooth'
    wheel(-120)
    assert view.terrain_sculpt_mode == 'raise', "it wraps"
    wheel(120)
    assert view.terrain_sculpt_mode == 'smooth'


def test_the_bar_s_buttons_show_they_can_be_clicked(editor, qt_app):
    _window, _panel, view = editor
    bar = view.terrain_brush_bar
    assert bar.tool_button.toolTip() == "Sculpt tool: Raise, Lower, Flatten or Smooth"
    for button in (bar.mode_button, bar.tool_button, bar.stamp_thumb, bar.more_button):
        assert button.cursor().shape() == Qt.PointingHandCursor, button.objectName()
        assert button.focusPolicy() == Qt.NoFocus
        assert button.property("brushLink") is True, button.objectName()
    style = bar.styleSheet()
    selector = 'QToolButton[brushLink="true"]'
    hover = style.split(selector + ":hover", 1)[1].split("}", 1)[0]
    assert "underline" in hover and "background" in hover
    assert selector + ":pressed" in style


# -- the overflow menu -----------------------------------------------------


def test_the_overflow_menu_clears_sculpt_and_paint(editor, qt_app, monkeypatch):
    window, panel, view = editor
    bar = view.terrain_brush_bar
    _sculpt_on(panel, qt_app)
    labels = [a.text() for a in bar.more_menu.actions() if not a.isSeparator()]
    assert labels[2:] == ["Import Stamp…", "Export Stamp…"]

    window.terrain.sculpt_offsets.clear()
    bar.refresh_more_menu()
    assert not bar.clear_sculpt_action.isEnabled()
    assert bar.clear_sculpt_action.text() == "Clear Sculpt (no sculpt deformations)"

    window.terrain.apply_sculpt_at(0.0, 0.0, 64.0, 10.0)
    bar.refresh_more_menu()
    assert bar.clear_sculpt_action.isEnabled()
    assert "points" in bar.clear_sculpt_action.text()
    bar.clear_sculpt_action.trigger()
    assert not window.terrain.sculpt_offsets
    assert not bar.clear_sculpt_action.isEnabled()

    calls = []
    for name in ('clear_texture_paint', 'import_stamp', 'export_stamp'):
        monkeypatch.setattr(terrain_brush_actions, name,
                            lambda editor, terrain, *a, n=name: calls.append((n, terrain)))
    window.terrain.texture_paint_maps = {'x': object()}
    bar.refresh_more_menu()
    assert bar.clear_paint_action.isEnabled()
    bar.clear_paint_action.trigger()
    bar.import_stamp_action.trigger()
    bar.export_stamp_action.trigger()
    assert calls == [(n, window.terrain) for n in
                     ('clear_texture_paint', 'import_stamp', 'export_stamp')]


def test_the_overflow_menu_works_with_the_terrain_editor_closed(editor, qt_app):
    window, panel, view = editor
    window.close_terrain_editor()
    _sculpt_on(panel, qt_app)
    bar = view.terrain_brush_bar
    window.terrain.apply_sculpt_at(0.0, 0.0, 64.0, 10.0)
    bar.refresh_more_menu()
    assert bar.clear_sculpt_action.isEnabled()
    assert bar.import_stamp_action.isEnabled()
    bar.clear_sculpt_action.trigger()
    assert not window.terrain.sculpt_offsets


# -- shortcuts, focus, lifetime --------------------------------------------


def test_brackets_size_the_brush_and_the_bar_follows(editor, qt_app):
    window, panel, view = editor
    bar = view.terrain_brush_bar
    _sculpt_on(panel, qt_app, 'raise')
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
    _window, _panel, view = editor
    assert not view.terrain_sculpt_active
    size = view.terrain_brush.size
    view.grid_size = 16
    _key(view, Qt.Key_BracketRight)
    assert view.terrain_brush.size == size
    assert view.grid_size == 32


def test_the_bar_never_takes_the_keyboard_focus(editor, qt_app):
    _window, panel, view = editor
    _sculpt_on(panel, qt_app)
    bar = view.terrain_brush_bar
    for widget in [bar, *bar.findChildren(QWidget)]:
        assert widget.focusPolicy() == Qt.NoFocus, widget
    assert bar.testAttribute(Qt.WA_NoMousePropagation)
    assert all(isinstance(b, QToolButton) for b in
               (bar.mode_button, bar.tool_button, bar.stamp_thumb, bar.more_button))


def test_the_panel_has_no_brush_sliders(editor, qt_app):
    _window, panel, _view = editor
    tabs = panel._terrain_tabs
    for i in range(tabs.count()):
        page = tabs.widget(i)
        names = {s.toolTip() for s in page.findChildren(QSlider)}
        assert not any("brush" in n.lower() for n in names), names


def test_brush_values_outlive_the_panel(editor, qt_app):
    window, panel, view = editor
    _sculpt_on(panel, qt_app)
    view.terrain_brush_bar.size_slider.slider.setValue(300)
    view.set_terrain_sculpt_active(False)
    window.close_terrain_editor()
    qt_app.processEvents()
    assert not view.terrain_brush_bar.isVisible()
    window._show_terrain_editor_panel()
    panel = window.terrain_editor_window
    _sculpt_on(panel, qt_app)
    assert view.terrain_brush.size == 300
    assert view.terrain_brush_bar.size_slider.slider.value() == 300
