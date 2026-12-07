"""The icon over an alerted monster's head reaches the screen, drawn by the
host's post-scene pass (engine.view_debug_draw._render_alert_icons, one
Renderer.draw_billboards per icon shown) on both built-in renderers: the
matching icon over the flagged monster, nothing over the other one."""

import numpy as np
import pytest

from tests.helpers import gl as glh
from tests.helpers.worlds import make_thing

pytestmark = [pytest.mark.gl, pytest.mark.slow]

SIZE = 160
#: A distinct solid colour per icon, so the picture says which was drawn.
COLOURS = {1: (255, 255, 0), 2: (255, 0, 0), 3: (0, 255, 0), 4: (0, 0, 255)}


@pytest.fixture
def view_3d(main_window):
    """The real editor's game view: the owner of the alert-icon pass. Tests
    ask for it before ``context``, so the window's own GL context exists
    before the test's offscreen one is made current."""
    return main_window.view_3d


@pytest.fixture
def context():
    glh.reset_texture_cache()
    with glh.GLTestContext(SIZE, SIZE) as ctx:
        yield ctx
    glh.reset_texture_cache()


def _solid(rgb, size=16):
    import OpenGL.GL as gl
    image = np.zeros((size, size, 4), dtype=np.uint8)
    image[..., :3] = rgb
    image[..., 3] = 255
    tex = gl.glGenTextures(1)
    gl.glBindTexture(gl.GL_TEXTURE_2D, tex)
    gl.glTexImage2D(gl.GL_TEXTURE_2D, 0, gl.GL_RGBA8, size, size, 0,
                    gl.GL_RGBA, gl.GL_UNSIGNED_BYTE, image.tobytes())
    gl.glTexParameteri(gl.GL_TEXTURE_2D, gl.GL_TEXTURE_MIN_FILTER, gl.GL_LINEAR)
    gl.glTexParameteri(gl.GL_TEXTURE_2D, gl.GL_TEXTURE_MAG_FILTER, gl.GL_LINEAR)
    gl.glBindTexture(gl.GL_TEXTURE_2D, 0)
    return int(tex)


def _draw(name, context, icon, view_3d, monkeypatch):
    import OpenGL.GL as gl
    from editor.things import Monster

    renderer = glh.make_renderer(name=name)
    try:
        flagged = make_thing(Monster, "flagged", (-110.0, 48.0, 0.0), monster_type="human",
                             sprite_width=64, sprite_height=96, alert_icon=icon)
        calm = make_thing(Monster, "calm", (110.0, 48.0, 0.0), monster_type="human",
                          sprite_width=64, sprite_height=96)
        config = glh.render_config(all_brushes=[], all_things=[flagged, calm])
        config.update(play_mode=True, time=0.0)
        projection, view, eye = glh.camera_matrices(aspect=1.0)
        context.bind()
        gl.glClearColor(0.0, 0.0, 0.0, 1.0)
        renderer.render_scene(projection, view, eye, None, config,
                              brush_slots=np.empty(0, dtype=np.int32))
        # The real game view, drawing with this test's renderer and icons.
        textures = {'alert_icon_%d' % k: _solid(c) for k, c in COLOURS.items()}
        monkeypatch.setattr(view_3d, "play_mode", True)
        monkeypatch.setattr(view_3d, "renderer", renderer)
        monkeypatch.setattr(view_3d, "_render_config", config)
        monkeypatch.setattr(view_3d, "sprite_textures", textures)
        context.bind()
        drawn = view_3d.debug_draw._render_alert_icons(projection, view)
        gl.glFinish()
        return drawn, context.read_pixels()
    finally:
        renderer.cleanup()


def _share(pixels, rgb, left):
    half = pixels[:, :SIZE // 2] if left else pixels[:, SIZE // 2:]
    match = np.all(np.abs(half.astype(int) - np.array(rgb)) < 40, axis=-1)
    return int(match.sum())


@pytest.mark.parametrize("name", ["Forward", "HD_High"])
@pytest.mark.parametrize("icon", [1, 2, 3, 4])
def test_the_matching_icon_is_drawn_over_the_flagged_monster_only(view_3d, context, monkeypatch,
                                                                  name, icon):
    drawn, pixels = _draw(name, context, icon, view_3d, monkeypatch)
    assert drawn == 1
    assert _share(pixels, COLOURS[icon], left=True) > 20, "no icon over the flagged monster"
    for other, rgb in COLOURS.items():
        assert _share(pixels, rgb, left=False) == 0, "an icon over the calm monster"
        if other != icon:
            assert _share(pixels, rgb, left=True) == 0, "the wrong icon was drawn"


@pytest.mark.parametrize("name", ["Forward", "HD_High"])
def test_no_icon_no_draw(view_3d, context, monkeypatch, name):
    drawn, pixels = _draw(name, context, 0, view_3d, monkeypatch)
    assert drawn == 0
    for rgb in COLOURS.values():
        assert _share(pixels, rgb, left=True) == 0
