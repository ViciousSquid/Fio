"""Visual tier: a light that follows an animated texture (engine.texture_light)
chooses its frame from the same frame times as each renderer's animation of
that texture on the brushes, so at any clock both show the same frame."""

import configparser

import pytest

pytest.importorskip("PyQt5", reason="renderer tests need the production Qt/OpenGL runtime")
pytest.importorskip("OpenGL")

from tests.helpers import gl as glh      # noqa: E402

pytestmark = [pytest.mark.gl]

LED = "led_smoke.gif"


def _config():
    config = configparser.ConfigParser()
    config.add_section("Renderer")
    config.set("Renderer", "lowpower_mode", "False")
    return config


@pytest.mark.parametrize("name", ["Forward", "HD_High"])
def test_the_light_and_the_renderer_show_the_same_frame(name):
    from engine import texture_light
    from engine.animated_texture import frame_at
    texture_light.clear_cache()
    colours = texture_light.frame_colours(LED)
    glh.reset_texture_cache()
    with glh.GLTestContext(8, 8):
        renderer = glh.make_renderer(_config(), name=name)
        try:
            tex = int(renderer.load_texture(LED, "textures"))
            anim = renderer._animated_texture_table[tex]
            assert anim["ends"] == pytest.approx(colours.ends)
            for step in range(200):
                clock = step * 0.0371
                renderer.animate_textures(clock)
                assert anim["shown"] == frame_at(anim["ends"], clock) == colours.index_at(clock)
        finally:
            renderer.cleanup()
    glh.reset_texture_cache()
