"""With no world open the player explains itself before any file picker:
what it plays (.fiopak worlds from the Fio editor), then Open and Exit."""

from player.menu import TAPPABLE, hit_test, layout, root_page


def test_the_start_page_says_what_the_player_plays_before_open():
    page = root_page(False)
    keys = [item.key for item in page.items]
    labels = [item.label for item in page.items if item.style == 'label']
    assert any('.fiopak' in line for line in labels)
    assert any('Fio editor' in line for line in labels)
    first_tappable = next(i for i, item in enumerate(page.items) if item.style in TAPPABLE)
    assert all(item.style == 'label' for item in page.items[:first_tappable])
    assert keys[-2:] == ['open', 'exit']
    assert 'resume' not in keys


def test_tapping_the_text_does_nothing_and_open_opens():
    page = root_page(False)
    for key, _label, (x, y, w, h), style in layout(page, 2400, 1080):
        hit = hit_test((x + w / 2, y + h / 2), 2400, 1080, False, page)
        assert hit == (key if style in TAPPABLE else None)


def test_the_app_does_not_open_the_picker_by_itself():
    from player.app import FioPlayerApp

    class Documents:
        opened = 0

        def open_world(self):
            self.opened += 1

    class Host:
        width, height = 1280, 720

    app = FioPlayerApp(None)
    app.documents = Documents()

    class Renderer:
        adaptive = type('A', (), {'target_fps': 60})()

        def on_gl_ready(self):
            pass

        def resize(self, width, height):
            pass

    app.renderer = Renderer()
    app._on_gl_ready(Host())
    assert app.documents.opened == 0
    assert app._paused


def test_the_start_page_shows_the_fio_logo_above_its_title():
    from player.menu import LOGO_BAND
    from player.render.renderer import _logo_path
    page = root_page(False)
    assert page.logo and not root_page(True).logo
    first_top = layout(page, 2400, 1080)[0][2][1]
    assert 1080 * LOGO_BAND[1] < first_top
    assert _logo_path() is not None


def test_the_website_link_sits_under_the_first_line_and_opens(monkeypatch):
    from player import app as player_app
    from player.menu import WEBSITE
    page = root_page(False)
    assert [item.style for item in page.items[:2]] == ['label', 'link']
    assert page.items[1].key == 'website' and page.items[1].label == 'github.com/vicioussquid/fio'
    assert WEBSITE == 'https://github.com/ViciousSquid/Fio'
    opened = []
    monkeypatch.setattr(player_app, 'is_android', lambda: False)
    import webbrowser
    monkeypatch.setattr(webbrowser, 'open', opened.append)
    player_app.open_website()
    assert opened == [WEBSITE]
    from player.plugin_ui.menus import PluginMenus
    assert PluginMenus().activate('website', None) == 'website'


def test_the_menu_the_app_shows_keeps_the_start_page_logo():
    """The app's menus come through PluginMenus, which used to rebuild the
    root page and drop its logo, so the phone drew no logo."""
    from types import SimpleNamespace

    from player.plugin_ui.menus import PluginMenus

    menus = PluginMenus()
    menus.message = 'note'
    page = menus.current(SimpleNamespace(world=None))
    assert page.logo
    assert page.status == 'note'
    assert page.items == root_page(False).items
