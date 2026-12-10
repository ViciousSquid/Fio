"""Visual tier: a second sky panorama fading in over the first
(engine/renderer/core/sky_blend.py), in both renderers.

A red panorama is the base and a blue one fades in: the sky is red with no
fade, blue at its end and both half way. The blue one is uploaded once and
held; making it the base takes the held textures instead of loading the
file again, and cleanup deletes every texture held.
"""

import configparser

import numpy as np
import pytest

pytest.importorskip("PyQt5", reason="renderer tests need the production Qt/OpenGL runtime")
pytest.importorskip("OpenGL")

from tests.helpers import gl as glh      # noqa: E402

pytestmark = [pytest.mark.gl, pytest.mark.slow]

SIZE = 32


def _config():
    config = configparser.ConfigParser()
    config.add_section("Renderer")
    config.set("Renderer", "lowpower_mode", "False")
    return config


def _panorama(tmp_path, name, colour):
    from PIL import Image
    path = tmp_path / name
    Image.new("RGB", (256, 128), colour).save(path)
    return str(path)


@pytest.fixture(params=["Forward", "HD_High"])
def renderer_name(request):
    return request.param


def test_a_panorama_fades_in_over_the_sky(tmp_path, renderer_name, monkeypatch):
    import glm
    import OpenGL.GL as gl
    from engine.renderer.core.sky_blend import SkyBlendMixin

    monkeypatch.setattr(SkyBlendMixin, "SKY_DECODE_THREAD", False)
    red = _panorama(tmp_path, "red.png", (200, 30, 30))
    blue = _panorama(tmp_path, "blue.png", (30, 30, 200))
    glh.reset_texture_cache()
    with glh.GLTestContext(SIZE, SIZE) as context:
        renderer = glh.make_renderer(_config(), name=renderer_name)
        try:
            projection = glm.perspective(glm.radians(90.0), 1.0, 1.0, 8000.0)
            view = glm.lookAt(glm.vec3(0.0), glm.vec3(0.0, 0.2, -1.0), glm.vec3(0, 1, 0))
            config = glh.render_config(all_brushes=[], all_things=[], play_mode=True)

            def frame(blend, base=red):
                renderer.set_background_image(base)
                renderer.set_background_blend(blue if base != blue else "", blend,
                                              (blue,), red)
                context.bind()
                with glh.no_gl_errors("%s sky blend %s" % (renderer_name, blend)):
                    renderer.render_scene(projection, view, glm.vec3(0.0), None, config,
                                          brush_slots=config["all_brush_slots"])
                pixels = context.read_pixels().astype(np.float64)
                return pixels[..., 0].mean(), pixels[..., 2].mean()

            r0, b0 = frame(0.0)
            assert r0 > b0 + 40, (r0, b0)
            frame(0.5)                                  # decoded and uploaded here
            held = renderer._sky_held[blue]
            r_half, b_half = frame(0.5)
            assert b0 + 10 < b_half and r_half < r0 - 10, (r0, b0, r_half, b_half)
            r1, b1 = frame(1.0)
            assert b1 > r1 + 40, (r1, b1)
            assert renderer._sky_held[blue] is held, "the fade uploaded the panorama again"

            # The fade is over: blue becomes the base, from the held textures.
            texture = held.texture
            r2, b2 = frame(0.0, base=blue)
            assert renderer._background_image_texture == texture
            assert b2 > r2 + 40
            names = [texture, held.cube]
        finally:
            renderer.cleanup()
        for name in names:
            assert not gl.glIsTexture(name)
    glh.reset_texture_cache()
