"""Visual tier: HD_High's shadow maps, redrawn only where a caster moved.

What stands still is kept in a depth map of its own; the movers, doors and
models go over a copy of it. These pin down what that copy may skip:

* only the texels a changed mover covers (where it was and where it is) are
  copied and drawn again, and the map is then the map a whole redraw makes;
* an Environment change that leaves the sun where it was (sky, exposure)
  redraws neither layer;
* making the layers' framebuffers leaves the frame's own bound;
* a point light's cube-map redraws only the faces a moved caster reaches,
  and is then the cube-map a whole redraw makes.
"""

import math

import numpy as np
import OpenGL.GL as gl
import pytest

from tests.helpers import gl as glh
from tests.helpers.worlds import box_brush

pytestmark = [pytest.mark.gl]

DRUM = "assets/models/Oil_Drum.obj"


def _prop(name, pos):
    from editor.things import Thing
    return Thing.from_dict({"type": "prop_physics", "pos": list(pos), "properties": {
        "type": "prop_physics", "name": name, "id": name, "model_path": DRUM,
        "render_mode": "model", "collect_enabled": False}})


def _world():
    brushes = [box_brush("floor", (0, -16, 0), (4096, 32, 4096))]
    for i in range(9):
        brushes.append(box_brush("b%d" % i, ((i % 3 - 1) * 400.0, 96.0, (i // 3 - 1) * 400.0),
                                 (120.0, 192.0, 120.0)))
    door = box_brush("door", (-700.0, 80.0, -700.0), (40.0, 160.0, 200.0), is_door=True)
    brushes.append(door)
    things = [_prop("d%d" % i, ((i % 4 - 2) * 500.0 + 60, 0.0, (i // 4 - 2) * 500.0 + 60))
              for i in range(12)]
    return brushes, door, things


def _sun_depth(renderer):
    size = renderer._env_shadow_size
    previous = gl.glGetIntegerv(gl.GL_READ_FRAMEBUFFER_BINDING)
    gl.glBindFramebuffer(gl.GL_READ_FRAMEBUFFER, renderer._env_shadow_fbo)
    depth = gl.glReadPixels(0, 0, size, size, gl.GL_DEPTH_COMPONENT, gl.GL_UNSIGNED_INT)
    gl.glBindFramebuffer(gl.GL_READ_FRAMEBUFFER, int(previous))
    return np.frombuffer(bytes(depth), dtype=np.uint32).copy()


def test_the_moving_layer_redraws_only_what_moved_and_matches_a_whole_redraw():
    from engine import hd_graphics
    brushes, door, things = _world()
    with glh.GLTestContext(160, 90) as context:
        renderer = glh.make_renderer(None, name="HD_High")
        try:
            renderer.set_hd_sky(hd_graphics.sky_settings({"hd_sky": "procedural"}, ""))
            matrices = glh.camera_matrices(aspect=16 / 9, eye=(0.0, 600.0, 1600.0))
            frame = glh.render_config(all_brushes=brushes, all_things=things, play_mode=True)
            regions = []
            draw = renderer._env_draw_shadow_map

            def spy(*args):
                regions.append((args[-2], args[-1]))
                return draw(*args)
            renderer._env_draw_shadow_map = spy

            def render(step):
                context.bind()
                with glh.no_gl_errors("frame %d" % step):
                    renderer.render_scene(*matrices, None, frame,
                                          brush_slots=frame["all_brush_slots"])
                gl.glFinish()

            for step in range(4):                   # meshes in, layers drawn whole
                render(step)
            assert renderer._env_shadow_ready
            for step in range(4, 17):
                things[1].pos = [things[1].pos[0] + 40.0, 0.0, things[1].pos[2]]
                if step % 3 == 1:                   # the door too, on the last frame
                    door["pos"] = [-700.0, 80.0, -700.0 + 12.0 * step]
                    frame["render_table"].begin_frame(brushes, epoch=2 + step,
                                                      dirty_objects={id(door)})
                frame["entity_table"].begin_frame(things, epoch=2 + step)
                render(step)
            kept = _sun_depth(renderer)
            size = renderer._env_shadow_size
            # Every moving frame took the scissored copy: a few texels each.
            moved = regions[-13:]
            assert all(not redraw and region is not None for redraw, region in moved), regions
            assert all((r[2] - r[0]) * (r[3] - r[1]) < size * size // 50
                       for _redraw, r in moved), regions
            # The same frame again, both layers drawn whole.
            renderer._env_shadow_static_sig = None
            renderer._env_shadow_moved = None
            render(17)
            assert regions[-1][0]
            assert np.array_equal(_sun_depth(renderer), kept)
        finally:
            renderer.cleanup()
    glh.reset_texture_cache()


def test_a_sky_change_keeps_the_sun_map_and_its_framebuffer_binding():
    from engine import hd_graphics
    brushes, _door, things = _world()
    with glh.GLTestContext(160, 90) as context:
        renderer = glh.make_renderer(None, name="HD_High")
        try:
            renderer.set_hd_sky(hd_graphics.sky_settings({"hd_sky": "procedural"}, ""))
            matrices = glh.camera_matrices(aspect=16 / 9, eye=(0.0, 600.0, 1600.0))
            frame = glh.render_config(all_brushes=brushes, all_things=things, play_mode=True)

            def render():
                context.bind()
                renderer.render_scene(*matrices, None, frame,
                                      brush_slots=frame["all_brush_slots"])
                gl.glFinish()

            for _ in range(3):
                render()
            drawn = dict(renderer.sun_shadow_stats)
            renderer.environment.turbidity += 0.3
            renderer.environment.exposure = 1.3
            render()
            assert renderer.sun_shadow_stats["static"] == drawn["static"]
            assert renderer.sun_shadow_stats["dynamic"] == drawn["dynamic"]
            renderer.environment.sun_elevation += 4.0
            render()
            assert renderer.sun_shadow_stats["static"] == drawn["static"] + 1

            # Making the layers' framebuffers binds each: the frame's own is
            # bound again after.
            context.bind()
            bound = int(gl.glGetIntegerv(gl.GL_DRAW_FRAMEBUFFER_BINDING))
            renderer._env_shadow_size = 0
            renderer._env_shadow_target(1024)
            assert int(gl.glGetIntegerv(gl.GL_DRAW_FRAMEBUFFER_BINDING)) == bound
            assert int(gl.glGetIntegerv(gl.GL_READ_FRAMEBUFFER_BINDING)) == bound
        finally:
            renderer.cleanup()
    glh.reset_texture_cache()


def _cube_layers(renderer):
    gl.glBindTexture(gl.GL_TEXTURE_2D_ARRAY, renderer._shadow_cubemaps[0])
    data = gl.glGetTexImage(gl.GL_TEXTURE_2D_ARRAY, 0, gl.GL_DEPTH_COMPONENT, gl.GL_FLOAT)
    gl.glBindTexture(gl.GL_TEXTURE_2D_ARRAY, 0)
    return np.frombuffer(bytes(data), dtype=np.float32).copy()


def test_a_cube_map_redraws_only_the_faces_a_moved_caster_reaches():
    from editor.things import Thing
    brushes, _door, things = _world()
    lamp = Thing.from_dict({"type": "light", "pos": [-300.0, 200.0, -800.0], "properties": {
        "type": "light", "name": "lamp", "id": "lamp", "casts_shadows": True,
        "radius": 900.0, "intensity": 2.0}})
    things.append(lamp)
    with glh.GLTestContext(160, 90) as context:
        renderer = glh.make_renderer(None, name="HD_High")
        try:
            matrices = glh.camera_matrices(aspect=16 / 9, eye=(0.0, 600.0, 1600.0))
            frame = glh.render_config(all_brushes=brushes, all_things=things, play_mode=True)
            touched = []
            faces = renderer._cube_faces_touched

            def spy(*args):
                found = faces(*args)
                touched.append(list(found))
                return found
            renderer._cube_faces_touched = spy

            def render(step):
                context.bind()
                with glh.no_gl_errors("frame %d" % step):
                    renderer.render_scene(*matrices, None, frame,
                                          brush_slots=frame["all_brush_slots"])
                gl.glFinish()

            for step in range(4):
                render(step)
            for step in range(4, 14):               # a drum below the lamp, rolling
                things[1].pos = [things[1].pos[0] + 25.0, 0.0, things[1].pos[2]]
                frame["entity_table"].begin_frame(things, epoch=2 + step)
                render(step)
            assert len(touched) == 10, touched
            assert all(0 < len(found) < 6 for found in touched), touched
            kept = _cube_layers(renderer)
            renderer._shadow_slot_sig = [None] * renderer.MAX_SHADOW_LIGHTS
            render(14)
            assert len(touched) == 10               # drawn whole, not asked
            assert np.array_equal(_cube_layers(renderer), kept)
        finally:
            renderer.cleanup()
    glh.reset_texture_cache()
