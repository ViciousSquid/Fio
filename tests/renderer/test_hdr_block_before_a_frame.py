"""An HD renderer's classic programs read the ``FioHdr`` uniform block
(engine/renderer/hd_high/hdr.py). Before its first frame -- a clip face, an
overlay or a sprite drawn as soon as the renderer exists -- a buffer must
already be bound at the block's binding point, saying "not an HD frame":
reading a block with no buffer behind it is undefined, and Apple's software
renderer crashed on it (tests/renderer/test_clip_pass_gl.py on macOS).
"""

import configparser

import numpy as np
import pytest

pytest.importorskip("PyQt5", reason="renderer tests need the production Qt/OpenGL runtime")
pytest.importorskip("OpenGL")

from tests.helpers import gl as glh      # noqa: E402

pytestmark = pytest.mark.gl


def _config():
    config = configparser.ConfigParser()
    config.add_section("Renderer")
    config.set("Renderer", "lowpower_mode", "False")
    return config


def test_the_hdr_block_has_a_buffer_before_the_first_frame():
    import OpenGL.GL as gl
    from engine.renderer.hd_high import hdr
    glh.reset_texture_cache()
    with glh.GLTestContext(16, 16):
        renderer = glh.make_renderer(_config(), name="HD_High")
        try:
            assert renderer._hd_programs, "no classic program reads the block"
            name = int(np.ravel(gl.glGetIntegeri_v(gl.GL_UNIFORM_BUFFER_BINDING,
                                                   hdr.HDR_BLOCK_BINDING))[0])
            assert name, "no buffer behind FioHdr before the first frame"
            gl.glBindBuffer(gl.GL_UNIFORM_BUFFER, name)
            held = np.frombuffer(gl.glGetBufferSubData(gl.GL_UNIFORM_BUFFER, 0, 16),
                                 dtype=np.float32)
            gl.glBindBuffer(gl.GL_UNIFORM_BUFFER, 0)
            assert held[0] == 0.0, "the block says an HD frame is under way"
        finally:
            renderer.cleanup()
            glh.reset_texture_cache()
