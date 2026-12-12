"""GUI screens are drawn in portal views too (engine.play_passes.GuiScreens,
the renderers' ``portal_scene_overlay``), without the portal's pass making
the main view's pass bake its screens again every frame."""

import pytest

pytestmark = pytest.mark.gl

from engine import gui_surface as gs
from engine import gui_surface_gl
from engine import play_passes
from engine import render_table as rt
from tests.helpers.worlds import box_brush


class _Bag:
    pass


def _render_state(brushes):
    table = rt.RenderTable()
    table.sync(brushes, 1)
    state = _Bag()
    state.render_table = table
    state.render_refs = list(brushes)
    state.gui_focus = None
    return state


def _panel(name='Panel'):
    brush = box_brush(name, pos=(0, 48, 0), size=(48, 64, 8), id=name)
    brush.setdefault('textures', {})['south'] = gs.GUI_TEXTURE
    gs.set_layout(brush, 'south', gs.new_layout([384, 512]))
    return brush


def test_attach_hands_the_renderer_an_overlay_only_when_there_are_screens():
    screens = play_passes.GuiScreens()
    renderer = _Bag()
    screens.attach_portals(renderer, _render_state([box_brush('Wall')]), ())
    assert renderer.portal_scene_overlay is None
    screens.attach_portals(renderer, _render_state([_panel()]), ())
    assert callable(renderer.portal_scene_overlay)


def test_the_overlay_draws_the_screens_facing_the_portals_camera(monkeypatch):
    screens = play_passes.GuiScreens()
    drawn = []

    class _Fake:
        def draw(self, projection, view, faces, lookup=None, focus=None, seconds=None,
                 forget=True, keep=()):
            drawn.append(([f.key for f in faces], forget))

    screens._renderer = _Fake()
    renderer = _Bag()
    state = _render_state([_panel()])
    screens.attach_portals(renderer, state, ())
    renderer.portal_scene_overlay(None, None, (0.0, 48.0, -100.0))   # in front
    renderer.portal_scene_overlay(None, None, (0.0, 48.0, 100.0))    # behind it
    assert drawn == [([('Panel', 'south')], False)]
    screens.draw(state, None, None, (0.0, 48.0, -100.0), ())
    assert drawn[-1] == ([('Panel', 'south')], True)


def test_a_failing_overlay_is_dropped_not_the_portal():
    from engine.renderer.core import portal_overlay
    calls = []

    def overlay(projection, view, eye):
        calls.append(eye)
        raise RuntimeError('no context')

    renderer = _Bag()
    renderer.portal_scene_overlay = overlay
    renderer._current_shader = 7
    portal_overlay.draw(renderer, None, None, (1, 2, 3))
    assert calls == [(1, 2, 3)] and renderer.portal_scene_overlay is None
    assert renderer._current_shader is None
    portal_overlay.draw(renderer, None, None, (1, 2, 3))      # nothing to run
    assert calls == [(1, 2, 3)]
    # A portal pass that has no overlay at all (a bare mixin) is fine.
    portal_overlay.draw(object(), None, None, (1, 2, 3))


def test_screens_seen_only_through_a_portal_keep_their_pictures():
    renderer = gui_surface_gl.GuiSurfaceRenderer()
    forgotten = []
    renderer._ok = True
    renderer._gl = object()
    renderer.forget = lambda keep=(): forgotten.append(sorted(keep))
    # Drawing itself is not what is tested: every GL call is a no-op.
    renderer._draw_face = lambda *args, **kwargs: None

    class _GL:
        def __getattr__(self, name):
            return 0 if name.startswith('GL_') else (lambda *a, **k: None)

    renderer._gl = _GL()
    renderer._prog = 0
    renderer._vao = 0
    renderer._loc = {'mvp': 0, 'tex': 0}
    import engine.renderer.core.gl_state as gl_state
    patched = {}
    for name in ('glUseProgram', 'glActiveTexture', 'glUniform1i', 'glEnable',
                 'glDepthFunc', 'glDepthMask', 'glDisable', 'glBlendFunc',
                 'glBindVertexArray'):
        patched[name] = getattr(gl_state, name)
        setattr(gl_state, name, lambda *a, **k: None)
    try:
        import glm
        mat = glm.mat4(1.0)
        seen_through = gui_surface_gl.GuiFace(('Far', 'south'), None, 'south', {}, None)
        face_to_face = gui_surface_gl.GuiFace(('Near', 'south'), None, 'south', {}, None)
        renderer.draw(mat, mat, [seen_through], forget=False)     # a portal's view
        assert forgotten == []
        renderer.draw(mat, mat, [face_to_face])                   # the main view's
        assert forgotten == [[('Far', 'south'), ('Near', 'south')]]
        renderer.draw(mat, mat, [face_to_face])                   # next frame, no portal
        assert forgotten[-1] == [('Near', 'south')]
    finally:
        for name, value in patched.items():
            setattr(gl_state, name, value)
