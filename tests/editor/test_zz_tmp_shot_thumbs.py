"""TEMPORARY screenshot script (deleted after use)."""
import os
import pytest

pytestmark = pytest.mark.qt

OUT = '/tmp/claude-0/s/200680811572/scratchpad/thumbs'
FOLDER = OUT + '/assets/models'


@pytest.mark.parametrize('wire', [False, True])
def test_shot(main_window, qt_app, wire, monkeypatch, tmp_path):
    monkeypatch.setenv('FIO_THUMBNAIL_CACHE', str(tmp_path / 'cache'))
    w = main_window
    w.resize(1280, 720)
    qt_app.processEvents()
    browser = w.asset_browser
    browser.set_thumbnail_size('medium')
    browser.set_wireframe_previews(wire, save=False)
    # A taller asset browser so two rows show.
    try:
        w.resizeDocks([w.asset_browser_dock], [330], 2)
    except Exception:
        pass
    browser.tabs.setCurrentWidget(browser.tab_models)
    tab = browser.tab_models
    tab.load_directory(FOLDER)
    qt_app.processEvents()
    tab.finish_thumbnails(30)
    tab.select_item(tab.items[2])
    tab.finish_thumbnails(30)
    names = [i.name_text for i in tab.items]
    print(names)
    w.grab().save(os.path.join(OUT, 'wireframe.png' if wire else 'rendered.png'))
    browser.grab().save(os.path.join(OUT, ('wireframe' if wire else 'rendered') + '_browser.png'))
