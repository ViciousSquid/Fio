"""The bottom bar's boxes are as wide as their values need, no wider: they
were several times wider than "16" (Grid Size), wasting the bar."""

import pytest

pytest.importorskip("PyQt5")

pytestmark = pytest.mark.qt


def _boxes(window):
    return (window.world_size_spinbox,
            window.cull_dist_spinbox, window.display_mode_combobox,
            window.camera_mode_combobox, window.renderer_combobox)


def test_the_bottom_bar_boxes_are_snug(main_window):
    from PyQt5.QtWidgets import QComboBox
    for box in _boxes(main_window):
        metrics = box.fontMetrics()
        if isinstance(box, QComboBox):
            texts = [box.itemText(i) for i in range(box.count())]
        else:
            texts = [box.textFromValue(box.maximum())]
        widest = max(metrics.horizontalAdvance(t) for t in texts)
        # Room for the widest value and the arrows -- and not much more.
        assert widest + 30 <= box.width() <= widest + 70, (box, box.width(), widest)
        assert box.minimumWidth() == box.maximumWidth()        # fixed, not stretched


def test_every_option_fits_its_dropdown(main_window):
    combo = main_window.display_mode_combobox
    metrics = combo.fontMetrics()
    for i in range(combo.count()):
        assert metrics.horizontalAdvance(combo.itemText(i)) + 30 <= combo.width()


def _bar_labels(window):
    from PyQt5.QtWidgets import QLabel
    bar = window.world_size_spinbox.parentWidget()
    return [label.text() for label in bar.findChildren(QLabel) if label.isVisibleTo(bar)]


def test_the_bar_reads_grid_size_cam_and_renderer(main_window):
    labels = _bar_labels(main_window)
    for text in ("Grid Size:", "Cam:", "Renderer:"):
        assert labels.count(text) == 1, labels
    assert "World Size:" not in labels and "Camera:" not in labels
    # The snap step is off the bar but still kept (the [ and ] keys).
    assert not main_window.grid_size_spinbox.isVisibleTo(main_window.world_size_spinbox.parentWidget())
    order = [w for w in main_window.world_size_spinbox.parentWidget().children()
             if w in (main_window.camera_mode_combobox, main_window.renderer_combobox)]
    assert order == [main_window.camera_mode_combobox, main_window.renderer_combobox]


def test_the_renderer_box_and_settings_are_one_setting(main_window, monkeypatch):
    from engine import hd_graphics
    switched = []
    # Without a GL context the view has no renderer to swap: record that the
    # bar asks for the setting to be applied.
    monkeypatch.setattr(main_window, 'apply_renderer_setting',
                        lambda: switched.append(
                            hd_graphics.renderer_from(main_window.config)) or True)
    box = main_window.renderer_combobox
    assert [box.itemText(i) for i in range(box.count())] == ["Classic", "HD_High"]
    assert box.currentData() == hd_graphics.renderer_from(main_window.config)

    # Chosen on the bar: saved as the setting, kiosk follows, the view switches.
    box.setCurrentIndex(box.findData("HD_High"))
    assert main_window.config.get('Renderer', 'renderer') == "HD_High"
    assert main_window.config.getboolean('Kiosk', 'native_surface')
    assert switched == ["HD_High"]

    # Changed in Settings: the bar shows it, without counting as a choice.
    main_window.config.set('Renderer', 'renderer', 'Classic')
    count = len(switched)
    main_window.sync_renderer_combobox()
    assert box.currentData() == "Classic"
    assert len(switched) == count


def test_the_settings_window_shows_what_the_bar_chose(main_window, monkeypatch):
    from editor.SettingsWindow import SettingsWindow
    monkeypatch.setattr(main_window, 'apply_renderer_setting', lambda: True)
    box = main_window.renderer_combobox
    box.setCurrentIndex(box.findData("HD_High"))
    settings = SettingsWindow(main_window.config, main_window)
    try:
        assert settings.renderer_combo.currentData() == "HD_High"
    finally:
        settings.close()
