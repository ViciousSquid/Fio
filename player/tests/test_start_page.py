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
