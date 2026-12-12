"""Visual tier: GL state an HD frame knows is not asked of GL.

A glGet costs a few microseconds and, on a threaded driver, waits for the GL
thread. Inside a frame the renderer answers these from what it knows:

* ``gl_state.cull_face`` / ``front_face`` / ``current_program``: what the
  frame set through ``gl_state``, asked once otherwise and always outside a
  frame;
* the HDR target's framebuffer and viewport, which the shadow passes put back
  and the colour copies read (``_postfx_bound``);
* the clear colour the view set (``clear_colour``), as GL holds it.

The oracle checks each answer against GL while frames with sun and point
shadows, a glass copy and decals are drawn; the frames are the frames drawn
asking.
"""

import numpy as np
import OpenGL.GL as gl
import pytest

from tests.helpers import gl as glh
from tests.helpers.worlds import box_brush, make_thing

pytestmark = [pytest.mark.gl]


class _Counting:
    """OpenGL.GL's glGet functions, counting what each is asked."""

    def __init__(self, monkeypatch):
        self.asked = []
        for name in ('glGetIntegerv', 'glGetFloatv'):
            real = getattr(gl, name)

            def counted(pname, *args, _real=real):
                self.asked.append(int(pname))
                return _real(pname, *args)
            monkeypatch.setattr(gl, name, counted)

    def count(self, pname):
        return self.asked.count(int(pname))


def test_gl_state_answers_what_the_frame_set(monkeypatch):
    from engine.renderer.core import gl_state
    with glh.GLTestContext(32, 32) as context:
        context.bind()
        program = glh.make_renderer(None, name="HD_High").shaders['simple']
        asked = _Counting(monkeypatch)
        gl_state.begin_frame(gl_state.UniformStore())
        try:
            assert gl_state.cull_face() == int(gl.GL_BACK)      # asked once
            gl_state.glCullFace(gl.GL_FRONT)
            gl_state.glFrontFace(gl.GL_CW)
            gl_state.glUseProgram(program)
            before = len(asked.asked)
            assert gl_state.cull_face() == int(gl.GL_FRONT)
            assert gl_state.front_face() == int(gl.GL_CW)
            assert gl_state.current_program() == int(program)
            assert len(asked.asked) == before                   # none asked
            assert int(gl.glGetIntegerv(gl.GL_CULL_FACE_MODE)) == gl.GL_FRONT
            assert int(gl.glGetIntegerv(gl.GL_FRONT_FACE)) == gl.GL_CW
            assert int(gl.glGetIntegerv(gl.GL_CURRENT_PROGRAM)) == int(program)
            gl_state.glDeleteProgram(0)                         # forgets the program
            gl_state.current_program()
            assert asked.count(gl.GL_CURRENT_PROGRAM) == 2
        finally:
            gl_state.glFrontFace(gl.GL_CCW)
            gl_state.glCullFace(gl.GL_BACK)
            gl_state.glUseProgram(0)
            gl_state.end_frame()
        before = asked.count(gl.GL_FRONT_FACE)
        assert gl_state.front_face() == int(gl.GL_CCW)          # outside: asked
        assert asked.count(gl.GL_FRONT_FACE) == before + 1


def _scene():
    import glm
    from editor.things import Light
    from engine.decal_table import placed_row
    brushes = [box_brush('floor', (0, -16, 0), (3000, 32, 3000)),
               box_brush('wall', (0, 200, -400), (1200, 400, 32)),
               box_brush('pillar', (-300, 150, 0), (100, 300, 100)),
               box_brush('glass', (150, 100, 200), (300, 200, 16), shader='Glass')]
    lamp = make_thing(Light, 'lamp', (100.0, 300.0, 100.0), radius=1500.0,
                      intensity=2.0, state='on', casts_shadows=True)
    model, params = placed_row((0.0, 200.0, -383.0),
                               dict(width=200.0, height=200.0, depth=64.0,
                                    yaw=0.0, pitch=0.0, mirrored=False), 0)
    decals = (np.asarray([model], dtype=np.float32), np.asarray([params], dtype=np.float32))
    eye = glm.vec3(200.0, 260.0, 900.0)
    projection = glm.perspective(glm.radians(65.0), 4 / 3, 1.0, 8000.0)
    view = glm.lookAt(eye, glm.vec3(0.0, 100.0, -200.0), glm.vec3(0, 1, 0))
    return brushes, [lamp], decals, (projection, view, eye)


def _frames(monkeypatch, clear_given, oracle, know=True):
    from engine import change_detection, hd_graphics
    from engine.renderer.hd_high import environment, passes, portals
    from tests.visual.test_hd_water_depth_reuse import _FixedClock
    import time
    for module in (environment, passes, portals):
        monkeypatch.setattr(module, 'time', _FixedClock(time))
    monkeypatch.setattr(change_detection, 'ORACLE', oracle)
    monkeypatch.setattr(change_detection, 'RAISE', True)
    brushes, lights, decals, (projection, view, eye) = _scene()
    clear = (0.21, 0.37, 0.58, 1.0)
    glh.reset_texture_cache()
    with glh.GLTestContext(160, 120) as context:
        renderer = glh.make_renderer(None, name="HD_High")
        try:
            renderer.set_hd_sky(hd_graphics.sky_settings({"hd_sky": "procedural"}, ""))
            config = glh.render_config(all_brushes=brushes, all_things=lights,
                                       all_lights=lights, play_mode=True, time=2.0,
                                       decals=decals)
            if clear_given:
                config['clear_colour'] = clear
            if not know:                        # every answer asked of GL
                renderer._postfx_bound = lambda: None
            captures = []
            capture = renderer._capture_glass_scene
            renderer._capture_glass_scene = lambda *a: captures.append(1) or capture(*a)
            asked = _Counting(monkeypatch)
            for step in range(3):
                context.bind()
                gl.glClearColor(*clear)
                with glh.no_gl_errors("frame %d" % step):
                    renderer.render_scene(projection, view, eye, None, config,
                                          brush_slots=config["all_brush_slots"])
                gl.glFinish()
            assert captures and renderer.sun_shadow_stats['dynamic']
            return context.read_pixels().astype(np.int32), asked
        finally:
            renderer.cleanup()
            glh.reset_texture_cache()


def test_an_hd_frame_answers_what_it_knows_and_draws_the_same(monkeypatch):
    asking, asked_all = _frames(monkeypatch, clear_given=False, oracle=False, know=False)
    knowing, asked_known = _frames(monkeypatch, clear_given=True, oracle=False)
    assert knowing.std() > 0.0
    assert np.array_equal(knowing, asking)
    assert asked_all.count(gl.GL_COLOR_CLEAR_VALUE) == 3
    assert asked_known.count(gl.GL_COLOR_CLEAR_VALUE) == 0
    for pname in (gl.GL_VIEWPORT, gl.GL_FRAMEBUFFER_BINDING,
                  gl.GL_READ_FRAMEBUFFER_BINDING, gl.GL_READ_BUFFER):
        assert asked_known.count(pname) < asked_all.count(pname), pname


def test_the_oracle_finds_every_answer_true(monkeypatch):
    # Raises MissedChange where a kept answer is not what GL holds.
    image, _asked = _frames(monkeypatch, clear_given=True, oracle=True)
    assert image.std() > 0.0
