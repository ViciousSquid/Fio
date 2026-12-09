"""Tests for the Surface Inspector panel itself.

These drive the real widget offscreen against a stand-in host, covering the
things the panel is responsible for rather than the transform maths (which
``test_face_texture`` covers): which faces a control reaches, and that a run of
edits is one undo step rather than one per click.
"""

import copy
import os
import sys

import pytest

sys.path.insert(0, os.path.abspath(os.path.join(os.path.dirname(__file__), "..", "..")))

pytest.importorskip("PyQt5", reason="Qt is not available in this environment")

from PyQt5.QtWidgets import QApplication, QWidget  # noqa: E402

from editor import face_texture as ft  # noqa: E402
from editor.main_window import MainWindow  # noqa: E402
from editor.surface_inspector import SurfaceInspector  # noqa: E402
from engine import brush_geometry as bg  # noqa: E402

# Qt tier: PyQt5 must be importable.  No display and no GPU - the suite runs
# against the offscreen platform plugin.
pytestmark = pytest.mark.qt



def make_box(pos=(0, 0, 0), size=(512, 128, 64)):
    return {
        'pos': list(pos),
        'size': list(size),
        'textures': {tag: 'tex_%s.png' % tag for tag in bg.FACE_TAGS},
    }


def _record_toasts(host):
    """Keep the text of every toast the real window shows, on ``host.toasts``."""
    host.toasts = []
    real = host.show_toast

    def show_toast(message, *args, **kwargs):
        host.toasts.append(str(message))
        return real(message, *args, **kwargs)

    host.show_toast = show_toast
    return host


def _select_shipped_texture(host):
    """Select a texture that ships in assets/textures; return its file name."""
    tab = host.asset_browser.tab_textures
    host.asset_browser.tabs.setCurrentWidget(tab)
    item = next(i for i in tab.items if i.file_path.lower().endswith('.png'))
    tab.select_item(item)
    return os.path.basename(item.file_path)


@pytest.fixture
def inspector(main_window):
    host = _record_toasts(main_window)
    brush = make_box()
    host.state.brushes.append(brush)
    # Its id now, as every brush the editor makes has one: the logic thread
    # stamps one onto an id-less brush whenever it rebuilds its caches
    # (engine/logic_world.py), at a moment of its own -- after a test has
    # taken its "before" copy of the brush, on a slow machine.
    host.state.ensure_entity_ids()
    host.set_selected_objects([brush])
    host.show_surface_inspector(brush, 'north')
    panel = host.surface_inspector
    return host, panel, brush


# ---------------------------------------------------------------------------
# Binding and display
# ---------------------------------------------------------------------------

def test_it_shows_the_bound_face(inspector):
    _, panel, _ = inspector
    assert panel.face_combo.currentData() == 'north'
    assert panel.face_combo.currentText() == 'north'
    assert panel.tex_label.text() == 'tex_north.png'
    assert not hasattr(panel, 'size_label')     # no "512 x 128" readout


def test_it_labels_a_cut_face_as_one(main_window):
    host = main_window
    host.show_surface_inspector()
    panel = host.surface_inspector
    brush = make_box(size=(128, 128, 128))
    assert bg.clip_brush(brush, [1.0, 1.0, 0.0], 0.0)
    key = next(k for k in ft.face_keys(brush) if k.startswith('#'))
    panel.set_target(brush, key)
    assert panel.face_combo.currentData() == key
    assert 'cut face' in panel.face_combo.currentText()


def test_it_reloads_the_values_of_whatever_face_it_is_pointed_at(inspector):
    host, panel, brush = inspector
    ft.set_transform(brush, 'east', scale=(3.0, 4.0), angle=90.0)
    panel.set_target(brush, 'east')
    assert panel.hstretch.value() == pytest.approx(3.0)
    assert panel.vstretch.value() == pytest.approx(4.0)
    assert panel.rotate.value() == pytest.approx(90.0)


# ---------------------------------------------------------------------------
# Scope
# ---------------------------------------------------------------------------

def test_face_scope_touches_only_the_bound_face(inspector):
    host, panel, brush = inspector
    panel.scope_face.setChecked(True)
    panel.fit_w.setValue(2.0)
    panel.fit_h.setValue(2.0)
    panel._apply_fit()
    assert ft.get_transform(brush, 'north')['scale'] == (2.0, 2.0)
    assert ft.get_transform(brush, 'east')['scale'] == (1.0, 1.0)


def test_brush_scope_touches_every_face(inspector):
    host, panel, brush = inspector
    panel.scope_brush.setChecked(True)
    panel.fit_w.setValue(2.0)
    panel.fit_h.setValue(3.0)
    panel._apply_fit()
    for key in ft.face_keys(brush):
        assert ft.get_transform(brush, key)['scale'] == (2.0, 3.0)


def test_brush_scope_spans_a_multi_selection(inspector):
    host, panel, brush = inspector
    other = make_box()
    host.state.brushes.append(other)
    host.state.selected_objects = [brush, other]
    panel.scope_brush.setChecked(True)
    panel._apply_fit()
    assert ft.get_transform(other, 'north')['scale'] == (1.0, 1.0)
    assert ft.get_transform(other, 'top')['scale'] == (1.0, 1.0)


def test_brush_scope_ignores_brushes_outside_the_selection(inspector):
    host, panel, brush = inspector
    stranger = make_box()
    host.state.brushes.append(stranger)          # present but not selected
    panel.scope_brush.setChecked(True)
    panel.fit_w.setValue(5.0)
    panel._apply_fit()
    assert ft.get_transform(stranger, 'north')['scale'] == (1.0, 1.0)


# ---------------------------------------------------------------------------
# Projection buttons
# ---------------------------------------------------------------------------

def test_fit_button_uses_the_repeat_spinners(inspector):
    _, panel, brush = inspector
    panel.fit_w.setValue(4.0)
    panel.fit_h.setValue(0.5)
    panel._apply_fit()
    assert ft.get_transform(brush, 'north')['scale'] == (4.0, 0.5)


def turn_natural_on(panel):
    panel.natural_btn.setChecked(True)
    panel._toggle_natural()


def test_natural_button_uses_the_real_texture_size(inspector):
    _, panel, brush = inspector
    # default.png ships at 512x512; a 512-wide face therefore repeats once.
    ft.set_transform(brush, 'north', texture='default.png')
    turn_natural_on(panel)
    scale = ft.get_transform(brush, 'north')['scale']
    assert scale[0] == pytest.approx(1.0)
    assert scale[1] == pytest.approx(0.25)


def test_an_unreadable_texture_falls_back_instead_of_failing(inspector):
    _, panel, brush = inspector
    ft.set_transform(brush, 'north', texture='does_not_exist.png')
    turn_natural_on(panel)
    expected = 512.0 / ft.DEFAULT_TEXTURE_SIZE[0]
    assert ft.get_transform(brush, 'north')['scale'][0] == pytest.approx(expected)


# ---------------------------------------------------------------------------
# Natural as a mode
# ---------------------------------------------------------------------------

def test_natural_survives_a_resize_at_a_constant_texel_size(inspector):
    """The whole point: resizing reveals more texture, it does not stretch it."""
    _, panel, brush = inspector
    ft.set_transform(brush, 'north', texture='default.png')
    turn_natural_on(panel)
    assert ft.is_natural(brush, 'north')

    brush['size'][0] = 1024.0          # the wall is now twice as wide
    live = ft.get_transform(brush, 'north', texture_size=(512, 512))
    assert live['scale'][0] == pytest.approx(2.0)     # twice the repeats
    assert live['natural'] is True


def test_the_button_shows_whether_the_face_is_natural(inspector):
    _, panel, brush = inspector
    assert not panel.natural_btn.isChecked()
    turn_natural_on(panel)
    panel.refresh_from_face()
    assert panel.natural_btn.isChecked()


def test_turning_natural_off_freezes_the_current_scale(inspector):
    _, panel, brush = inspector
    ft.set_transform(brush, 'north', texture='default.png')
    turn_natural_on(panel)
    frozen = ft.get_transform(brush, 'north', texture_size=(512, 512))['scale']

    panel.natural_btn.setChecked(False)
    panel._toggle_natural()

    assert not ft.is_natural(brush, 'north')
    assert ft.get_transform(brush, 'north')['scale'] == pytest.approx(frozen)
    # And it now stays put when the brush is resized.
    brush['size'][0] = 1024.0
    assert ft.get_transform(brush, 'north')['scale'] == pytest.approx(frozen)


def test_setting_a_scale_by_hand_switches_natural_off(inspector):
    _, panel, brush = inspector
    turn_natural_on(panel)
    panel.hstretch.setValue(3.0)
    assert not ft.is_natural(brush, 'north')
    assert ft.get_transform(brush, 'north')['scale'][0] == pytest.approx(3.0)


def test_nudging_the_shift_leaves_natural_alone(inspector):
    """A shift edit must not silently drop the mode."""
    _, panel, brush = inspector
    turn_natural_on(panel)
    panel.hshift.setValue(0.25)
    assert ft.is_natural(brush, 'north')
    assert ft.get_transform(brush, 'north')['shift'][0] == pytest.approx(0.25)


def test_rotating_leaves_natural_alone(inspector):
    _, panel, brush = inspector
    turn_natural_on(panel)
    panel.rotate.setValue(90.0)
    assert ft.is_natural(brush, 'north')
    assert ft.get_transform(brush, 'north')['angle'] == pytest.approx(90.0)


def test_fit_switches_natural_off(inspector):
    _, panel, brush = inspector
    turn_natural_on(panel)
    panel._apply_fit()
    assert not ft.is_natural(brush, 'north')


# ---------------------------------------------------------------------------
# Face Mode (its toggle is the Asset Browser's FACE button, beside INSPECT)
# ---------------------------------------------------------------------------

def test_pick_toggles_face_mode_like_face(inspector):
    host, panel, _ = inspector
    tab = host.asset_browser.tab_textures
    assert panel.pick_btn.text() == 'Pick' and panel.pick_btn.isCheckable()
    panel.pick_btn.click()
    assert host.view_3d.face_mode_active
    assert panel.pick_btn.isChecked() and tab.face_btn.isChecked()
    panel.pick_btn.click()
    assert not host.view_3d.face_mode_active
    assert not panel.pick_btn.isChecked() and not tab.face_btn.isChecked()


def test_pick_follows_face(inspector):
    host, panel, _ = inspector
    host.asset_browser.tab_textures.face_btn.click()
    assert panel.pick_btn.isChecked()
    host.toggle_face_mode(False)
    assert not panel.pick_btn.isChecked()


def test_pick_sits_right_of_the_face_list(inspector):
    _, panel, _ = inspector
    panel.show()
    combo, pick = panel.face_combo, panel.pick_btn
    assert pick.mapTo(panel, pick.rect().topLeft()).x() > \
        combo.mapTo(panel, combo.rect().topRight()).x()
    assert abs(pick.mapTo(panel, pick.rect().center()).y()
               - combo.mapTo(panel, combo.rect().center()).y()) <= 4


def test_gui_is_always_shown_but_ghosted_unless_tools_gui(inspector):
    from editor.surface_inspector import GUI_TEXTURE_BLUE
    host, panel, brush = inspector
    panel.show()
    gui = panel.gui_btn
    assert gui.isVisible() and not gui.isEnabled()      # tex_north.png
    assert GUI_TEXTURE_BLUE.lower() in gui.styleSheet().lower()
    ft.set_transform(brush, 'north', texture='tools/gui.png')
    panel.refresh_from_face()
    assert gui.isVisible() and gui.isEnabled()
    panel.set_target(brush, 'south')                    # another texture
    assert gui.isVisible() and not gui.isEnabled()
    panel.set_target(None, None)
    assert gui.isVisible() and not gui.isEnabled()


def test_gui_sits_beside_pick_and_opens_the_gui_editor(inspector, monkeypatch):
    host, panel, brush = inspector
    from editor import gui_editor
    opened = []
    monkeypatch.setattr(gui_editor, 'open_gui_editor',
                        lambda editor, b, face: opened.append((editor, b, face)))
    ft.set_transform(brush, 'north', texture='tools/gui.png')
    panel.refresh_from_face()
    panel.show()
    gui, pick = panel.gui_btn, panel.pick_btn
    assert gui.text() == 'GUI' and gui.isVisible() and gui.isEnabled()
    assert gui.mapTo(panel, gui.rect().topLeft()).x() > \
        pick.mapTo(panel, pick.rect().topRight()).x()
    gui.click()
    assert opened == [(host, brush, 'north')]


def test_apply_spans_pick_and_gui_underneath(inspector):
    _, panel, _ = inspector
    panel.show()
    apply_btn, pick, gui = panel.apply_tex_btn, panel.pick_btn, panel.gui_btn
    left = lambda w: w.mapTo(panel, w.rect().topLeft()).x()
    right = lambda w: w.mapTo(panel, w.rect().topRight()).x()
    top = lambda w: w.mapTo(panel, w.rect().topLeft()).y()
    assert top(apply_btn) > top(pick)
    assert abs(left(apply_btn) - left(pick)) <= 1
    assert abs(right(apply_btn) - right(gui)) <= 1
    brush_radio = panel.scope_brush
    assert abs(apply_btn.mapTo(panel, apply_btn.rect().center()).y()
               - brush_radio.mapTo(panel, brush_radio.rect().center()).y()) <= 6


def test_pick_stays_live_with_no_face(inspector):
    _, panel, _ = inspector
    panel.set_target(None, None)
    assert panel.pick_btn.isEnabled()


def test_the_panel_follows_face_mode_toggled_elsewhere(inspector):
    host, panel, _ = inspector
    host.toggle_face_mode(True)
    assert panel.face_mode_on
    host.toggle_face_mode(False)
    assert not panel.face_mode_on


def test_being_told_of_face_mode_does_not_re_enter_face_mode(inspector):
    host, panel, _ = inspector
    calls = []
    host.toggle_face_mode = calls.append
    panel.sync_face_mode(True)
    assert calls == []          # told, not asked to toggle


def test_axial_button_clears_a_locked_basis(inspector):
    _, panel, brush = inspector
    bg.box_to_geometry(brush)
    bg.rotate_brush(brush, 35.0, [0.0, 1.0, 0.0])
    panel.set_target(brush, 'north')
    assert ft.face_plane(brush, 'north').get('uv_u') is not None
    panel._apply_axial()
    assert ft.face_plane(brush, 'north').get('uv_u') is None


def test_flip_buttons_mirror_the_texture(inspector):
    _, panel, brush = inspector
    panel._flip(horizontal=True)
    assert ft.get_transform(brush, 'north')['scale'][0] == pytest.approx(-1.0)
    panel._flip(vertical=True)
    assert ft.get_transform(brush, 'north')['scale'][1] == pytest.approx(-1.0)


def test_match_grid_snaps_to_the_step_fields(inspector):
    _, panel, brush = inspector
    panel.hshift.setValue(0.31)
    panel.hshift_step.setValue(0.125)
    panel._match_grid()
    assert ft.get_transform(brush, 'north')['shift'][0] == pytest.approx(0.25)


def test_match_grid_snaps_the_rotation_to_its_own_step(inspector):
    """Rotate has no Step field; the spin box's own increment stands in."""
    _, panel, brush = inspector
    assert panel.rotate.singleStep() == pytest.approx(panel.ROTATE_STEP)

    panel.rotate.setValue(43.0)
    panel._match_grid()

    assert ft.get_transform(brush, 'north')['angle'] == pytest.approx(45.0)


def test_applying_the_browser_texture(inspector):
    host, panel, brush = inspector
    name = _select_shipped_texture(host)
    panel._apply_selected_texture()
    assert ft.get_transform(brush, 'north')['texture'] == name


def test_whole_brush_scope_textures_every_face_of_the_brush(inspector):
    host, panel, brush = inspector
    name = _select_shipped_texture(host)
    panel.scope_brush.setChecked(True)

    panel._apply_selected_texture()

    faces = ft.face_keys(brush)
    assert len(faces) == 6
    assert {key: ft.get_transform(brush, key)['texture'] for key in faces} == {
        key: name for key in faces}
    assert set(brush['textures'].values()) == {name}, brush['textures']


def test_whole_brush_scope_textures_every_selected_brush(inspector):
    host, panel, brush = inspector
    other, outsider = make_box(pos=(1000, 0, 0)), make_box(pos=(2000, 0, 0))
    host.state.brushes.extend([other, outsider])
    host.set_selected_objects([brush, other])
    name = _select_shipped_texture(host)
    panel.scope_brush.setChecked(True)

    panel._apply_selected_texture()

    for box in (brush, other):
        assert {ft.get_transform(box, key)['texture']
                for key in ft.face_keys(box)} == {name}
    assert name not in outsider['textures'].values()


def test_applying_with_no_texture_selected_says_so(inspector):
    host, panel, brush = inspector
    for tab in (host.asset_browser.tab_textures,):
        tab.selected_item = None
    host.asset_browser.tabs.setCurrentWidget(host.asset_browser.tab_textures)
    panel._apply_selected_texture()
    assert any('texture' in t.lower() for t in host.toasts)
    assert ft.get_transform(brush, 'north')['texture'] == 'tex_north.png'


# ---------------------------------------------------------------------------
# Undo coalescing
# ---------------------------------------------------------------------------

def test_a_run_of_edits_is_one_undo_step(inspector):
    host, panel, _ = inspector
    before = len(host.state.undo_stack)
    for value in (0.125, 0.25, 0.375, 0.5):
        panel.hshift.setValue(value)
    panel.rotate.setValue(45.0)
    panel._apply_fit()
    assert len(host.state.undo_stack) == before + 1


def test_a_new_run_after_a_pause_is_a_fresh_undo_step(inspector):
    host, panel, _ = inspector
    before = len(host.state.undo_stack)
    panel.hshift.setValue(0.25)
    assert len(host.state.undo_stack) == before + 1
    panel._close_undo_burst()          # what the idle timer does
    panel.hshift.setValue(0.5)
    assert len(host.state.undo_stack) == before + 2


def test_editing_marks_the_map_dirty_and_repaints(inspector):
    host, panel, brush = inspector
    before = host.state.world_epoch
    panel.hshift.setValue(0.25)
    assert host.unsaved_changes
    assert host.state.world_epoch > before
    assert brush in host.state.brushes


def test_loading_the_panel_does_not_count_as_an_edit(inspector):
    host, panel, brush = inspector
    before = len(host.state.undo_stack)
    panel.set_target(brush, 'east')    # repopulates every spin box
    assert len(host.state.undo_stack) == before


# ---------------------------------------------------------------------------
# The Asset Browser's route into the panel
# ---------------------------------------------------------------------------

def test_the_asset_browser_has_an_inspector_button(qt_app, tmp_path):
    from editor.asset_browser import AssetBrowserTab

    calls = []

    class _Editor:
        def toggle_surface_inspector(self):
            calls.append(True)

    tab = AssetBrowserTab(str(tmp_path), ['.png'], editor=_Editor())
    assert tab.inspector_btn is not None
    assert tab.inspector_btn.text() == ''
    assert not tab.inspector_btn.icon().isNull()      # the magnifying glass
    # on a dark button, as the rest of the action bar is -- and Tint with it
    assert '#3A3A3A' in tab.inspector_btn.styleSheet()
    assert tab.tint_btn.styleSheet() == tab.inspector_btn.styleSheet()
    tab.on_inspector_clicked()
    assert calls == [True]


def test_the_inspector_button_is_an_orange_magnifying_glass(qt_app):
    from editor.asset_browser import magnifier_icon
    from editor.loading_overlay import FIO_ORANGE

    for size in (24, 38):
        image = magnifier_icon().pixmap(size, size).toImage()
        opaque = [image.pixelColor(x, y)
                  for x in range(image.width()) for y in range(image.height())
                  if image.pixelColor(x, y).alpha() == 255]
        assert opaque
        assert all(abs(c.hue() - FIO_ORANGE.hue()) <= 2 for c in opaque)


def test_every_action_bar_button_shares_one_height(qt_app, tmp_path):
    from PyQt5.QtWidgets import QPushButton

    from editor.asset_browser import AssetBrowserTab

    tab = AssetBrowserTab(str(tmp_path), ['.png'], editor=None)
    tab.resize(900, 400)
    tab.show()
    for size in ('small', 'large', 'small'):
        tab.apply_side_button_size(size)
        qt_app.processEvents()
        heights = {b.height() for b in tab.action_bar.findChildren(QPushButton)}
        assert heights == {tab.tint_btn.height()}, size
    tab.close()

    for kwargs in ({'is_model_tab': True},
                   {'audio_folders': {'sounds': str(tmp_path), 'music': str(tmp_path)}}):
        other = AssetBrowserTab(str(tmp_path), ['.png'], editor=None, **kwargs)
        heights = {b.height() for b in other.action_bar.findChildren(QPushButton)
                   if not b.isHidden()}
        assert len(heights) == 1, kwargs


def test_the_fit_button_runs_the_editors_fit(qt_app, tmp_path):
    from editor.asset_browser import AssetBrowserTab

    calls, toasts = [], []

    class _Editor:
        fitted = True

        def fit_textures(self):
            calls.append(True)
            return self.fitted

        def show_toast(self, message, *args, **kwargs):
            toasts.append(message)

    editor = _Editor()
    tab = AssetBrowserTab(str(tmp_path), ['.png'], editor=editor)
    assert tab.fit_btn.text() == 'FIT'
    tab.fit_btn.click()
    assert calls == [True] and toasts == []
    editor.fitted = False                    # nothing selected: say so
    tab.fit_btn.click()
    assert len(calls) == 2 and len(toasts) == 1


def test_the_fit_button_fits_the_picked_face(inspector):
    host, panel, brush = inspector
    panel.fit_w.setValue(4.0)
    panel.fit_h.setValue(0.5)
    host.asset_browser.tab_textures.fit_btn.click()
    assert ft.get_transform(brush, 'north')['scale'] == (4.0, 0.5)


def test_the_inspector_fit_button_fits_the_picked_face(inspector):
    host, panel, brush = inspector
    panel.fit_w.setValue(4.0)
    panel.fit_h.setValue(0.5)
    panel.fit_btn.click()
    assert ft.get_transform(brush, 'north')['scale'] == (4.0, 0.5)


def test_every_action_bar_button_is_dark_grey_with_orange_highlights(qt_app, tmp_path):
    from PyQt5.QtWidgets import QPushButton

    from editor.asset_browser import (ACTION_BUTTON_STYLE, ACTION_TEXT_BUTTON_STYLE,
                                      ADD_BUTTON_STYLE, AssetBrowserTab)

    assert '#3A3A3A' in ACTION_BUTTON_STYLE and '#F08000' in ACTION_BUTTON_STYLE
    assert 'border-radius: 0px' in ACTION_BUTTON_STYLE
    for kwargs in ({}, {'is_model_tab': True},
                   {'audio_folders': {'sounds': str(tmp_path), 'music': str(tmp_path)}}):
        tab = AssetBrowserTab(str(tmp_path), ['.png'], editor=None, **kwargs)
        for button in tab.action_bar.findChildren(QPushButton):
            assert button.styleSheet() in (ACTION_BUTTON_STYLE, ACTION_TEXT_BUTTON_STYLE,
                                           ADD_BUTTON_STYLE), button.text()
            # The Models tab's +: the same grey, its highlights green.
            if button.styleSheet() == ADD_BUTTON_STYLE:
                assert button is tab.add_btn and kwargs.get('is_model_tab')


def test_the_decal_button_stays_lit_while_its_window_is_open(main_window):
    host = main_window
    tab = host.asset_browser.tab_textures
    tool = host.view_3d.decal_tool
    tab.decal_btn.click()
    assert tool.active and tool.panel().isVisible() and tab.decal_btn.isChecked()
    tool.panel().close()
    assert not tool.active and not tab.decal_btn.isChecked()


def test_the_asset_browser_owns_the_face_toggle(main_window):
    host = main_window
    tab = host.asset_browser.tab_textures
    assert tab.face_btn.isCheckable() and not tab.face_btn.isChecked()

    tab.face_btn.click()
    assert host.view_3d.face_mode_active and tab.face_btn.isChecked()
    tab.face_btn.click()
    assert not host.view_3d.face_mode_active and not tab.face_btn.isChecked()


def test_the_face_button_follows_face_mode_toggled_elsewhere(main_window):
    host = main_window
    tab = host.asset_browser.tab_textures
    host.toggle_face_mode(True)
    assert tab.face_btn.isChecked()
    host.toggle_face_mode(False)
    assert not tab.face_btn.isChecked()


def test_closing_the_inspector_unchecks_the_face_button(main_window):
    host = main_window
    tab = host.asset_browser.tab_textures
    host.show_surface_inspector()
    tab.face_btn.click()
    assert host.view_3d.face_mode_active
    host.surface_inspector.close()
    assert not host.view_3d.face_mode_active and not tab.face_btn.isChecked()


def test_syncing_the_face_button_does_not_re_enter_face_mode(qt_app, tmp_path):
    from types import SimpleNamespace

    from editor.asset_browser import AssetBrowserTab

    calls = []
    tab = AssetBrowserTab(str(tmp_path), ['.png'],
                          editor=SimpleNamespace(toggle_face_mode=calls.append))
    tab.sync_face_button(True)
    assert tab.face_btn.isChecked() and calls == []     # the signal was blocked


def test_only_the_textures_tab_has_a_face_button(main_window):
    browser = main_window.asset_browser
    assert browser.tab_textures.face_btn is not None
    assert browser.tab_models.face_btn is None
    assert browser.tab_audio.face_btn is None


def test_the_asset_browser_owns_no_texture_controls(qt_app, tmp_path):
    """FIT and TILE duplicated the Inspector's Fit and Natural.

    TILE baked the very scale Natural keeps live, and FIT cleared it — the
    same two projections, reached a second way and a worse one, since a baked
    scale stretches when the brush is resized.  Texturing is the Inspector's
    job now; the only button left here opens it.
    """
    from editor.asset_browser import AssetBrowserTab

    tab = AssetBrowserTab(str(tmp_path), ['.png'], editor=None)

    for gone in ('tile_btn', 'perform_main_action', 'apply_texture'):
        assert not hasattr(tab, gone), "%s should have moved to the Inspector" % gone


def test_the_asset_browser_action_bar_keeps_only_the_expected_buttons(qt_app, tmp_path):
    """The hamburger folder toggle, FACE, FIT, and the Inspector, Tint and
    Decal icon buttons are the action bar (all but FACE and FIT are icons)."""
    from PyQt5.QtWidgets import QPushButton

    from editor.asset_browser import AssetBrowserTab

    tab = AssetBrowserTab(str(tmp_path), ['.png'], editor=None)
    buttons = tab.action_bar.findChildren(QPushButton)
    labels = [b.text() for b in buttons]

    assert sorted(labels) == sorted(['FACE', 'FIT', '', '', '', ''])
    assert ({b for b in buttons if not b.text()}
            == {tab.tree_toggle_btn, tab.inspector_btn, tab.tint_btn, tab.decal_btn})


def test_face_and_fit_sit_left_and_the_inspector_right(qt_app, tmp_path):
    from editor.asset_browser import AssetBrowserTab

    tab = AssetBrowserTab(str(tmp_path), ['.png'], editor=None)
    tab.resize(900, 400)
    tab.show()
    qt_app.processEvents()
    bar = tab.action_bar

    def left(button):
        return button.mapTo(bar, button.rect().topLeft()).x()

    def right(button):
        return button.mapTo(bar, button.rect().topRight()).x()

    assert (left(tab.tree_toggle_btn) < left(tab.face_btn) < left(tab.fit_btn)
            < left(tab.inspector_btn) < left(tab.tint_btn) < left(tab.decal_btn))
    # FACE and FIT at the left, just after the folder toggle, side by side.
    assert 0 <= left(tab.face_btn) - right(tab.tree_toggle_btn) < 40
    assert 0 <= left(tab.fit_btn) - right(tab.face_btn) < 30
    assert right(tab.fit_btn) < bar.width() / 2
    # The Inspector, Tint and Decal together at the right edge.
    assert left(tab.inspector_btn) > bar.width() / 2
    assert left(tab.tint_btn) - right(tab.inspector_btn) < 30
    assert bar.width() - right(tab.decal_btn) < 30
    assert (tab.face_btn.height() == tab.fit_btn.height()
            == tab.inspector_btn.height() == tab.tint_btn.height())
    tab.close()


def test_the_inspector_button_needs_no_texture_selected(qt_app, tmp_path):
    """FIT and TILE were disabled until a texture was picked; this is not."""
    from editor.asset_browser import AssetBrowserTab

    tab = AssetBrowserTab(str(tmp_path), ['.png'], editor=None)

    assert tab.selected_item is None
    assert tab.inspector_btn.isEnabled()
    tab.update_buttons_enabled()
    assert tab.inspector_btn.isEnabled()


def test_the_editor_no_longer_carries_the_duplicate_apply_paths(qt_app):
    """The apply-texture entry points the Inspector replaced.

    ``apply_texture_to_brush`` was FIT/TILE's implementation and only theirs.
    ``apply_texture_to_selected_face`` had already lost its caller before
    that, and warned through a modal box the Inspector answers inline.
    """
    from editor.main_window import MainWindow

    assert not hasattr(MainWindow, 'apply_texture_to_brush')
    assert not hasattr(MainWindow, 'apply_texture_to_selected_face')
    # The face-level apply the 3D view uses in Face Mode stays.
    assert hasattr(MainWindow, 'apply_texture_to_specific_face')


def test_closing_the_panel_leaves_face_mode(inspector):
    """Face Mode picks the face the panel edits: it goes when the panel does."""
    host, panel, _ = inspector
    calls = []
    host.toggle_face_mode = calls.append

    panel.show()
    panel.sync_face_mode(True)

    panel.close()
    assert calls == [False]
    assert not panel.face_mode_on


def test_hiding_the_panel_also_leaves_face_mode(inspector):
    host, panel, _ = inspector
    calls = []
    host.toggle_face_mode = calls.append

    panel.show()
    panel.sync_face_mode(True)
    panel.hide()

    assert calls[-1] is False


def test_hiding_with_face_mode_off_changes_nothing(inspector):
    host, panel, _ = inspector
    calls = []
    host.toggle_face_mode = calls.append
    panel.show()
    panel.hide()
    assert calls == []


# ────────────────────────────
# Escape
# ────────────────────────────

def _escape(panel):
    from PyQt5.QtCore import QEvent, Qt
    from PyQt5.QtGui import QKeyEvent
    event = QKeyEvent(QEvent.KeyPress, Qt.Key_Escape, Qt.NoModifier)
    panel.keyPressEvent(event)
    return event


def test_escape_backs_out_of_the_mode_without_closing_the_panel(inspector):
    """A QDialog rejects itself on Escape; this one must not.

    Pressing Escape to leave Face Mode used to shut the window, and since the
    panel holds the only FACE toggle, the mode and the way out of it went at
    the same time.
    """
    host, panel, brush = inspector
    escapes = []
    host.handle_escape = lambda: (escapes.append(True), True)[1]
    panel.show()

    _escape(panel)

    assert escapes == [True]
    assert panel.isVisible()


def test_escape_is_accepted_so_the_dialog_never_sees_it(inspector):
    host, panel, brush = inspector
    host.handle_escape = lambda: False

    event = _escape(panel)

    assert event.isAccepted()


def test_escape_is_handled_by_the_editor_host(main_window):
    """Escape is routed through the real MainWindow cancellation machinery."""
    from editor.main_window import MainWindow

    host = main_window
    brush = make_box()
    host.state.brushes.append(brush)
    # Its id now, as every brush the editor makes has one: the logic thread
    # stamps one onto an id-less brush whenever it rebuilds its caches
    # (engine/logic_world.py), at a moment of its own -- after a test has
    # taken its "before" copy of the brush, on a slow machine.
    host.state.ensure_entity_ids()
    host.set_selected_objects([brush])
    host.show_surface_inspector(brush, 'north')
    panel = host.surface_inspector
    panel.set_target(brush, 'north')
    panel.show()
    try:
        assert host.primary_selection() is brush
        _escape(panel)
        assert host.primary_selection() is None
        assert panel.isVisible()
    finally:
        panel.hide()


def test_other_keys_still_reach_the_dialog(inspector):
    """Only Escape is intercepted."""
    from PyQt5.QtCore import QEvent, Qt
    from PyQt5.QtGui import QKeyEvent

    host, panel, brush = inspector
    host.handle_escape = lambda: pytest.fail("Tab must not be routed to escape")

    panel.keyPressEvent(QKeyEvent(QEvent.KeyPress, Qt.Key_Tab, Qt.NoModifier))


# ────────────────────────────
# The face picker
# ────────────────────────────

def test_the_picker_lists_every_face_of_the_brush(inspector):
    host, panel, brush = inspector

    listed = [panel.face_combo.itemData(i)
              for i in range(panel.face_combo.count())]

    assert listed == list(ft.face_keys(brush))


def test_picking_a_face_rebinds_the_controls(inspector):
    """Choosing a face here must work like clicking it in the 3D view."""
    host, panel, brush = inspector
    ft.set_transform(brush, 'east', scale=(3.0, 4.0), angle=90.0)

    panel.face_combo.setCurrentIndex(panel.face_combo.findData('east'))

    assert panel.target == (brush, 'east')
    assert panel.hstretch.value() == pytest.approx(3.0)
    assert panel.vstretch.value() == pytest.approx(4.0)
    assert panel.rotate.value() == pytest.approx(90.0)


def test_picking_a_face_makes_it_the_editor_s_current_one(inspector):
    """Page Up/Down and a reopened panel should follow the picker."""
    host, panel, brush = inspector
    assert host.face_texture_target is None

    panel.face_combo.setCurrentIndex(panel.face_combo.findData('top'))

    assert host.face_texture_target == (brush, 'top')


def test_picking_a_face_edits_nothing(inspector):
    """Switching faces is navigation, so it must not push an undo state."""
    host, panel, brush = inspector
    before = dict(brush)
    saves = len(host.state.undo_stack)

    panel.face_combo.setCurrentIndex(panel.face_combo.findData('west'))

    assert len(host.state.undo_stack) == saves
    assert brush == before


def test_the_picker_follows_a_target_set_from_the_3d_view(inspector):
    host, panel, brush = inspector

    panel.set_target(brush, 'down')

    assert panel.face_combo.currentData() == 'down'


def test_the_picker_relists_when_the_brush_changes(main_window):
    """A clipped brush grows a cut face; the picker has to pick it up."""
    host = main_window
    host.show_surface_inspector()
    panel = host.surface_inspector
    brush = make_box(size=(128, 128, 128))
    panel.set_target(brush, 'north')
    before = panel.face_combo.count()

    assert bg.clip_brush(brush, [1.0, 1.0, 0.0], 0.0)
    key = next(k for k in ft.face_keys(brush) if k.startswith('#'))
    panel.set_target(brush, key)

    listed = [panel.face_combo.itemData(i)
              for i in range(panel.face_combo.count())]
    assert key in listed
    assert panel.face_combo.count() != before or listed == list(ft.face_keys(brush))


def test_a_face_the_brush_no_longer_has_is_still_shown(main_window):
    """Never silently retarget: an orphaned face stays selected, and visible."""
    host = main_window
    host.show_surface_inspector()
    panel = host.surface_inspector
    brush = make_box()
    panel.set_target(brush, '#99')          # a cut face this brush lacks

    assert panel.face_combo.currentData() == '#99'
    assert panel.target == (brush, '#99')


# ────────────────────────────
# Faces are independent
# ────────────────────────────

def test_one_face_can_be_natural_while_another_is_fit(inspector):
    """The whole point of the picker: per-face projections."""
    host, panel, brush = inspector

    panel.face_combo.setCurrentIndex(panel.face_combo.findData('north'))
    panel.natural_btn.setChecked(True)
    panel._toggle_natural()

    panel.face_combo.setCurrentIndex(panel.face_combo.findData('south'))
    panel._apply_fit()

    assert ft.is_natural(brush, 'north')
    assert not ft.is_natural(brush, 'south')


def test_the_natural_button_reflects_the_face_that_is_picked(inspector):
    """Switching faces must not leave the button showing the last one's mode."""
    host, panel, brush = inspector

    panel.face_combo.setCurrentIndex(panel.face_combo.findData('north'))
    panel.natural_btn.setChecked(True)
    panel._toggle_natural()
    assert panel.natural_btn.isChecked()

    panel.face_combo.setCurrentIndex(panel.face_combo.findData('south'))
    assert not panel.natural_btn.isChecked()

    panel.face_combo.setCurrentIndex(panel.face_combo.findData('north'))
    assert panel.natural_btn.isChecked()


def test_natural_on_one_face_survives_a_resize_while_fit_stretches(inspector):
    """The difference the two projections exist for, side by side."""
    host, panel, brush = inspector
    size = (512, 512)

    ft.apply_natural(brush, 'north', size)
    ft.apply_fit(brush, 'south', (1.0, 1.0))
    brush['size'][0] *= 2

    natural = ft.get_transform(brush, 'north', texture_size=size)['scale']
    fitted = ft.get_transform(brush, 'south', texture_size=size)['scale']

    assert natural[0] == pytest.approx(brush['size'][0] / size[0])
    assert fitted == pytest.approx((1.0, 1.0))


# ────────────────────────────
# Chrome
# ────────────────────────────

def test_apply_is_short_and_green(inspector):
    """The old "Apply selected" overran its column."""
    from editor.surface_inspector import APPLY_BUTTON_STYLE

    host, panel, brush = inspector

    assert panel.apply_tex_btn.text() == 'Apply'
    assert panel.apply_tex_btn.styleSheet() == APPLY_BUTTON_STYLE
    assert '#2E7D32' in APPLY_BUTTON_STYLE


def test_the_apply_button_still_applies(inspector):
    """Renaming it must not have cost it its job."""
    host, panel, brush = inspector
    name = _select_shipped_texture(host)

    panel.apply_tex_btn.click()

    assert ft.get_transform(brush, 'north')['texture'] == name


def test_the_panel_carries_no_shortcut_blurb(inspector):
    from PyQt5.QtWidgets import QLabel

    host, panel, brush = inspector
    texts = [w.text() for w in panel.findChildren(QLabel)]

    assert not any('reopens this panel' in t for t in texts)


def test_fit_writes_a_scale_so_it_beats_the_legacy_tiling_flag(inspector):
    """Old maps can carry a brush-wide ``texture_tiling``.

    Both renderers check the face's own ``uv_scale`` before falling back to
    that flag, so Fit only stays per-face as long as it writes one.
    """
    host, panel, brush = inspector
    brush['texture_tiling'] = True          # as a legacy map would have it

    ft.apply_fit(brush, 'north', (1.0, 1.0))

    assert brush.get('uv_scale', {}).get('north') is not None
    assert not ft.is_natural(brush, 'north')


# ────────────────────────────
# Rotation is one field
# ────────────────────────────

def test_rotate_has_no_step_field(inspector):
    host, panel, brush = inspector

    assert not hasattr(panel, 'rotate_step')
    assert panel.rotate.suffix() == '°'


def test_the_rotate_field_spans_the_step_column(inspector):
    """A single control, not a value sitting beside an empty cell."""
    from PyQt5.QtWidgets import QGridLayout

    host, panel, brush = inspector
    grid = next(g for g in panel.findChildren(QGridLayout)
                if g.indexOf(panel.rotate) != -1)
    _, _, row_span, col_span = grid.getItemPosition(grid.indexOf(panel.rotate))

    assert (row_span, col_span) == (1, 3)
    # The rows that kept their Step still occupy one column.
    _, _, _, shift_span = grid.getItemPosition(grid.indexOf(panel.hshift))
    assert shift_span == 1


def test_rotation_applies_to_one_face_in_this_face_scope(inspector):
    host, panel, brush = inspector
    panel.scope_face.setChecked(True)

    panel.rotate.setValue(90.0)

    assert ft.get_transform(brush, 'north')['angle'] == pytest.approx(90.0)
    assert ft.get_transform(brush, 'south')['angle'] == pytest.approx(0.0)


def test_rotation_applies_to_every_face_in_whole_brush_scope(inspector):
    host, panel, brush = inspector
    panel.scope_brush.setChecked(True)

    panel.rotate.setValue(90.0)

    for key in ft.face_keys(brush):
        assert ft.get_transform(brush, key)['angle'] == pytest.approx(90.0)


def test_two_faces_keep_different_rotations_when_another_value_is_nudged(inspector):
    """The panel shows one face's numbers. In Whole brush scope a nudge of
    the shift wrote this face's rotation (and scale) to every face as well,
    so two faces could not be given different rotations."""
    host, panel, brush = inspector
    ft.set_transform(brush, 'north', angle=45.0)
    ft.set_transform(brush, 'east', angle=90.0, scale=(2.0, 3.0))
    panel.refresh_from_face()                       # bound to north

    panel.scope_brush.setChecked(True)
    panel.hshift.setValue(0.5)

    assert ft.get_transform(brush, 'north')['angle'] == pytest.approx(45.0)
    assert ft.get_transform(brush, 'east')['angle'] == pytest.approx(90.0), (
        "nudging the shift overwrote another face's rotation")
    assert ft.get_transform(brush, 'east')['scale'] == pytest.approx((2.0, 3.0)), (
        "nudging the shift overwrote another face's scale")
    for key in ft.face_keys(brush):
        assert ft.get_transform(brush, key)['shift'][0] == pytest.approx(0.5)


def test_page_up_turns_the_inspector_s_face_alone_outside_face_mode(inspector):
    """With the panel open on one face, that face is what is being worked
    on: Page Up/Down outside face mode turned all six together."""
    host, panel, brush = inspector
    host.view_3d.face_mode_active = False
    panel.scope_face.setChecked(True)

    host.rotate_textures(1)                         # bound to north
    panel.face_combo.setCurrentIndex(panel.face_combo.findData('east'))
    host.rotate_textures(1)
    host.rotate_textures(1)

    angles = {key: ft.get_transform(brush, key)['angle'] for key in ft.face_keys(brush)}
    assert angles['north'] == pytest.approx(90.0)
    assert angles['east'] == pytest.approx(180.0)
    assert all(angles[key] == pytest.approx(0.0)
               for key in angles if key not in ('north', 'east')), angles
    assert panel.rotate.value() == pytest.approx(180.0), "the panel did not follow"


def test_page_up_still_turns_the_whole_brush_in_whole_brush_scope(inspector):
    host, panel, brush = inspector
    host.view_3d.face_mode_active = False
    panel.scope_brush.setChecked(True)

    host.rotate_textures(1)

    for key in ft.face_keys(brush):
        assert ft.get_transform(brush, key)['angle'] == pytest.approx(90.0)


def test_the_rotate_field_shows_the_picked_face_s_rotation(inspector):
    host, panel, brush = inspector
    ft.set_transform(brush, 'east', angle=30.0)

    panel.face_combo.setCurrentIndex(panel.face_combo.findData('east'))

    assert panel.rotate.value() == pytest.approx(30.0)


def test_rotating_does_not_drop_natural(inspector):
    """Rotation is not a scale, so it must not switch the mode off."""
    host, panel, brush = inspector
    ft.apply_natural(brush, 'north', (512, 512))
    panel.refresh_from_face()

    panel.rotate.setValue(45.0)

    assert ft.is_natural(brush, 'north')
    assert ft.get_transform(brush, 'north')['angle'] == pytest.approx(45.0)


def test_the_rotate_field_wraps(inspector):
    """Past 360 it comes round rather than sticking at the end."""
    host, panel, brush = inspector

    assert panel.rotate.wrapping()


# ────────────────────────────
# Opening with nothing selected
# ────────────────────────────

def test_it_opens_with_no_target_at_all(main_window):
    """A tool should open when it is asked for, selection or not."""
    host = main_window
    host.show_surface_inspector()
    panel = host.surface_inspector

    panel.set_target(None, None)

    assert panel.isVisible()
    assert panel.target is None


def test_an_untargeted_panel_greys_out_what_needs_a_face(main_window):
    host = main_window
    host.show_surface_inspector()
    panel = host.surface_inspector

    panel.set_target(None, None)

    for widget in (panel.apply_tex_btn, panel.face_combo, panel.fit_w,
                   panel.natural_btn, panel.axial_btn, panel.match_grid_btn,
                   panel.flip_h_btn, panel.flip_v_btn, panel.hshift,
                   panel.rotate, panel.scope_face, panel.scope_brush):
        assert not widget.isEnabled()


def test_face_mode_stays_available_with_no_target(main_window):
    """Turning Face Mode on is how you go and pick a face to edit."""
    host = main_window
    host.show_surface_inspector()
    panel = host.surface_inspector

    panel.set_target(None, None)

    # The way to go and pick one is the Asset Browser's FACE button.
    assert host.asset_browser.tab_textures.face_btn.isEnabled()


def test_an_untargeted_panel_shows_no_stale_values(inspector):
    """It must not keep showing the last face's numbers as though live."""
    host, panel, brush = inspector
    ft.set_transform(brush, 'north', scale=(7.0, 9.0), angle=30.0)
    panel.set_target(brush, 'north')

    panel.set_target(None, None)

    assert panel.tex_label.text() == '(none)'
    assert panel.face_combo.count() == 0
    assert panel.hstretch.value() == pytest.approx(1.0)
    assert panel.rotate.value() == pytest.approx(0.0)


def test_the_controls_do_nothing_with_no_target(inspector):
    """Every action guards on the target; this proves none slipped through."""
    host, panel, brush = inspector
    panel.set_target(None, None)
    before = copy.deepcopy(brush)
    saves = len(host.state.undo_stack)

    panel._apply_fit()
    panel._apply_axial()
    panel._toggle_natural()
    panel._match_grid()
    panel._flip(horizontal=True)
    panel._apply_selected_texture()
    panel._on_value_changed('scale')

    assert brush == before
    assert len(host.state.undo_stack) == saves


def test_binding_a_face_enables_the_controls_again(inspector):
    host, panel, brush = inspector

    panel.set_target(None, None)
    panel.set_target(brush, 'north')

    assert panel.fit_w.isEnabled()
    assert panel.face_combo.isEnabled()
    assert panel.face_combo.currentData() == 'north'


def test_re_binding_can_leave_the_focus_alone(inspector):
    """The editor re-binds on selection changes; it must not grab focus."""
    host, panel, brush = inspector

    panel.set_target(brush, 'east', raise_window=False)

    assert panel.target == (brush, 'east')
    assert panel.isVisible()


def test_the_surface_inspector_action_uses_window_shortcut_scope(qt_app):
    from pathlib import Path
    import editor.ui as ui_module

    source = Path(ui_module.__file__).read_text(encoding='utf-8')
    assert "MainWindow.surface_inspector_action.setShortcutContext(" in source
    assert "Qt.WindowShortcut" in source


# ────────────────────────────
# The editor opening and re-binding it
# ────────────────────────────

def test_surface_inspector_shortcut_is_ignored_during_play_mode(main_window):
    host = main_window
    host.view_3d.play_mode = True

    host.toggle_surface_inspector()

    assert host.surface_inspector is None


def test_the_shortcut_opens_the_panel_with_nothing_selected(main_window):
    """It used to refuse with "Select a brush or a face first"."""
    host = _record_toasts(main_window)

    host.toggle_surface_inspector()

    assert host.surface_inspector is not None
    assert host.surface_inspector.isVisible()
    assert host.toasts == []


def test_opening_it_empty_binds_nothing(main_window):
    host = main_window

    host.toggle_surface_inspector()

    assert host.surface_inspector.target is None


def test_the_shortcut_still_closes_it(main_window):
    host = main_window
    host.toggle_surface_inspector()

    host.toggle_surface_inspector()

    assert not host.surface_inspector.isVisible()


def test_an_open_empty_panel_binds_when_a_brush_is_selected(main_window):
    """Otherwise opening it first would leave it useless."""
    host = main_window
    host.toggle_surface_inspector()
    brush = make_box()

    host.state.selected_objects = [brush]
    host.sync_surface_inspector()

    assert host.surface_inspector.target[0] is brush


def test_a_panel_already_in_the_selection_is_left_alone(main_window):
    """Re-binding on every click would undo a face picked from the dropdown."""
    host = main_window
    brush = make_box()
    host.state.selected_objects = [brush]
    host.toggle_surface_inspector()
    host.surface_inspector.set_target(brush, 'east')

    host.sync_surface_inspector()

    assert host.surface_inspector.target == (brush, 'east')


def test_the_selected_face_stays_when_the_selection_moves_to_another_brush(main_window):
    """The inspector's face is changed by clicking another face or picking
    one from its list, and released by closing it -- never by the selection,
    so adjustments keep going to the face that was chosen."""
    host = main_window
    one, two = make_box(), make_box(pos=(256, 0, 0))
    host.state.selected_objects = [one]
    host.toggle_surface_inspector()
    assert host.surface_inspector.target[0] is one

    host.state.selected_objects = [two]
    host.sync_surface_inspector()

    assert host.surface_inspector.target[0] is one


def test_an_unbound_panel_binds_to_the_selection(main_window):
    host = main_window
    host.toggle_surface_inspector()
    assert host.surface_inspector.target is None
    brush = make_box()
    host.state.selected_objects = [brush]
    host.sync_surface_inspector()
    assert host.surface_inspector.target[0] is brush


def test_deselecting_does_not_blank_a_panel_being_worked_in(main_window):
    host = main_window
    brush = make_box()
    host.state.selected_objects = [brush]
    host.toggle_surface_inspector()

    host.state.selected_objects = []
    host.sync_surface_inspector()

    assert host.surface_inspector.target[0] is brush


def test_a_closed_panel_is_not_woken_by_a_selection(main_window):
    host = main_window

    host.state.selected_objects = [make_box()]
    host.sync_surface_inspector()

    assert host.surface_inspector is None


def test_closing_releases_the_face_and_undo_does_not_reopen_it(inspector):
    """Closing the panel releases its face (reopened, it binds to whatever
    is chosen then). Closing is not an undoable action: undo neither
    re-opens the panel nor binds it again."""
    from editor.main_window import MainWindow

    host, panel, brush = inspector
    brush['id'] = 'box-1'
    panel.hide()
    assert not panel.isVisible()
    assert panel.target is None
    assert host.selected_face_target() is None

    rebuilt = dict(brush)
    host.state.brushes[:] = [rebuilt]
    host.face_texture_target = None
    MainWindow._rebind_face_targets(host)

    assert not panel.isVisible(), "undo re-opened the closed Surface Inspector"
    assert panel.target is None


def test_undo_keeps_an_open_inspector_open(inspector):
    from editor.main_window import MainWindow

    host, panel, brush = inspector
    brush['id'] = 'box-1'
    panel.show()
    rebuilt = dict(brush)
    host.state.brushes[:] = [rebuilt]
    host.surface_inspector = panel
    host.face_texture_target = None
    MainWindow._rebind_face_targets(host)
    assert panel.isVisible()
    assert panel.target[0] is rebuilt


# ---------------------------------------------------------------------------
# The selected face: locked, and edited from the keyboard
# ---------------------------------------------------------------------------

def _key(host, key, shift=False, text=""):
    """A key press as the editor's event filter receives it."""
    from PyQt5.QtCore import QEvent, Qt
    from PyQt5.QtGui import QKeyEvent
    modifiers = (Qt.ShiftModifier if shift else Qt.NoModifier) | Qt.KeypadModifier
    event = QKeyEvent(QEvent.KeyPress, key, modifiers, text)
    return host.eventFilter(host, event)


def _angle(brush, face):
    return ft.get_transform(brush, face)['angle']


def test_page_up_turns_the_selected_face_not_the_hovered_one(inspector):
    """Reported: a texture rotated on one side of a pillar, then the same
    texture put on another side; rotating that turned the first side again.
    In Face Mode Page Up turned the face last under the cursor -- the first
    side, crossed on the way to the panel -- not the face being edited."""
    host, panel, brush = inspector
    other = make_box(pos=(600, 0, 0))
    host.state.brushes.append(other)
    host.view_3d.face_mode_active = True
    host.show_surface_inspector(brush, 'east')
    host.view_3d.face_under_cursor = lambda pos=None: (brush, 'north')
    host.rotate_textures(1)
    assert _angle(brush, 'east') == 90.0
    assert _angle(brush, 'north') == 0.0
    host.view_3d.face_under_cursor = lambda pos=None: (other, 'top')
    host.rotate_textures(1)
    assert _angle(brush, 'east') == 180.0 and _angle(other, 'top') == 0.0


def test_the_selected_face_is_what_the_view_highlights(inspector):
    host, panel, brush = inspector
    assert host.selected_face_target() == (brush, 'north')
    panel.hide()
    assert host.selected_face_target() is None


def test_shift_arrows_rotate_the_selected_face(inspector):
    from PyQt5.QtCore import Qt
    host, panel, brush = inspector
    assert _key(host, Qt.Key_Right, shift=True)
    assert _angle(brush, 'north') == 90.0
    assert _key(host, Qt.Key_Up, shift=True)
    assert _angle(brush, 'north') == 180.0
    assert _key(host, Qt.Key_Left, shift=True)
    assert _key(host, Qt.Key_Down, shift=True)
    assert _angle(brush, 'north') == 0.0
    assert brush['pos'] == [0, 0, 0]                 # the brush did not move
    assert _angle(brush, 'south') == 0.0


def test_arrows_nudge_the_selected_face_by_its_step(inspector):
    from PyQt5.QtCore import Qt
    host, panel, brush = inspector
    panel.hshift_step.setValue(0.25)
    panel.vshift_step.setValue(0.5)
    assert _key(host, Qt.Key_Right)
    assert _key(host, Qt.Key_Right)
    assert _key(host, Qt.Key_Down)
    shift = ft.get_transform(brush, 'north')['shift']
    assert shift == pytest.approx((0.5, -0.5))
    assert brush['pos'] == [0, 0, 0]                 # not a brush nudge
    assert ft.get_transform(brush, 'south')['shift'] == (0.0, 0.0)


def test_arrows_nudge_the_brush_when_no_face_is_selected(inspector):
    from PyQt5.QtCore import Qt
    host, panel, brush = inspector
    panel.hide()
    _key(host, Qt.Key_Right)
    assert ft.get_transform(brush, 'north')['shift'] == (0.0, 0.0)


def test_shift_5_fits_the_selected_face_and_keeps_its_texture(inspector):
    from PyQt5.QtCore import Qt
    host, panel, brush = inspector
    ft.set_transform(brush, 'north', shift=(0.3, 0.1), scale=(3.0, 2.0), angle=90.0)
    ft.set_transform(brush, 'south', scale=(4.0, 4.0))
    panel.refresh_from_face()
    assert _key(host, Qt.Key_Percent, shift=True, text="%")
    north = ft.get_transform(brush, 'north')
    assert north['scale'] == (1.0, 1.0) and north['shift'] == (0.0, 0.0)
    assert north['texture'] == 'tex_north.png'
    assert ft.get_transform(brush, 'south')['scale'] == (4.0, 4.0)   # only that face


def test_shift_5_fits_every_face_of_the_selected_brushes(main_window):
    from PyQt5.QtCore import Qt
    host = main_window
    one, two = make_box(), make_box(pos=(600, 0, 0))
    host.state.brushes[:] = [one, two]
    for brush in (one, two):
        for face in ft.face_keys(brush):
            ft.set_transform(brush, face, scale=(5.0, 3.0), shift=(0.2, 0.2))
    host.set_selected_objects([one, two])
    assert host.selected_face_target() is None
    assert _key(host, Qt.Key_5, shift=True, text="%")
    for brush in (one, two):
        for face in ft.face_keys(brush):
            mapping = ft.get_transform(brush, face)
            assert mapping['scale'] == (1.0, 1.0) and mapping['shift'] == (0.0, 0.0)
            assert mapping['texture'] == 'tex_%s.png' % face
    host.undo()
    assert ft.get_transform(host.state.brushes[0], 'east')['scale'] == (5.0, 3.0)


def test_fit_sits_under_match_grid_right_of_flip_v_and_fits(inspector, monkeypatch):
    host, panel, brush = inspector
    panel.show()
    fit, grid, flip_v = panel.fit_btn, panel.match_grid_btn, panel.flip_v_btn
    left = lambda w: w.mapTo(panel, w.rect().topLeft()).x()
    top = lambda w: w.mapTo(panel, w.rect().topLeft()).y()
    assert fit.text() == 'FIT'
    assert abs(left(fit) - left(grid)) <= 1 and top(fit) > top(grid)
    assert left(fit) > left(flip_v) and abs(top(fit) - top(flip_v)) <= 1
    calls = []
    monkeypatch.setattr(host, 'fit_textures', lambda: calls.append(1) or True)
    fit.click()
    assert calls == [1]


def test_fit_with_nothing_to_fit_says_so(inspector, monkeypatch):
    host, panel, _ = inspector
    monkeypatch.setattr(host, 'fit_textures', lambda: False)
    host.toasts.clear()
    panel.fit_btn.click()
    assert any('Fit: select a brush or pick a face first' in t for t in host.toasts)


def test_gui_opens_the_real_gui_editor_on_a_fresh_face(inspector):
    """The first time: the face has no GUI yet, so the editor makes an
    empty one -- before its window (and canvas) exist."""
    from editor import gui_editor
    from engine import gui_surface as gs
    host, panel, brush = inspector
    ft.set_transform(brush, 'north', texture='tools/gui.png')
    panel.refresh_from_face()
    assert gs.layout_for(brush, 'north') is None
    opened = []
    real = gui_editor.GuiEditorWindow

    class Recording(real):
        def __init__(self, *args, **kwargs):
            super().__init__(*args, **kwargs)
            opened.append(self)

    gui_editor.GuiEditorWindow = Recording
    try:
        panel.gui_btn.click()
    finally:
        gui_editor.GuiEditorWindow = real
    assert opened, 'the GUI Editor did not open'
    assert gs.layout_for(brush, 'north') is not None
    for window in opened:
        window.close()
        window.deleteLater()
