"""Water, glass and fog volumes are shaded from the eye, in both renderers.

In Play the renderer is handed the middle of the player's hull as
``camera_pos``: 40 units below a first-person eye, far below the overhead
camera. Wading waist-deep, that point was under the water while the eye was
over it, and the water was drawn as if seen from beneath (its reflections
lost); in the overhead camera the surface was seen edge-on from the player.
Whatever ``camera_pos`` a frame is handed, what the eye sees must not change.
"""

import numpy as np
import pytest

from tests.helpers import gl as glh

pytestmark = [pytest.mark.gl, pytest.mark.slow]

SIZE = 160
SURFACE = 0.0                    # the water's top


def _scene():
    from editor.things import Light
    from tests.helpers.worlds import box_brush, make_thing

    water = box_brush('water', (0, SURFACE - 130, 0), (5000, 260, 5000))
    water.update(shader='Water', is_water=True, water_tint=[0.05, 0.35, 0.45],
                 water_opacity=0.85, water_fresnel=0.6, water_wave_height=0.25,
                 water_wave_enabled=True)
    glass = box_brush('glass', (260, 60, -420), (240, 160, 16), shader='Glass')
    fog = box_brush('fog', (-300, 60, -500), (300, 160, 300), is_fog=True,
                    fog_color=[150, 160, 190], fog_density=2.0, fog_noise_scale=0.01)
    # No tall brush: HD_High's sky light and sun shadow follow the player
    # (as the distance fog and the culling do), and would light a top far
    # above them differently -- correctly, and not what is under test here.
    brushes = [box_brush('floor', (0, -300, 0), (6000, 64, 6000)), water, glass, fog]
    light = make_thing(Light, 'sun', (0.0, 3000.0, 1500.0), color=[255, 255, 255],
                       intensity=1.0, radius=20000.0, state='on', casts_shadows=False)
    return brushes, [light]


@pytest.fixture
def context():
    glh.reset_texture_cache()
    with glh.GLTestContext(SIZE, SIZE) as ctx:
        yield ctx
    glh.reset_texture_cache()


class _StoppedClock:
    """``time`` for HD_High's environment, its clock stopped at 3 s."""

    @staticmethod
    def perf_counter():
        return 3.0


@pytest.fixture(autouse=True)
def _hd_clock_stopped(monkeypatch):
    import engine.renderer.hd_high.environment as environment
    monkeypatch.setattr(environment, "time", _StoppedClock)


def _frames(context, name, eye, target, centres):
    """One frame of the scene from *eye*, for each ``camera_pos`` in *centres*."""
    import glm
    import OpenGL.GL as gl
    from engine.view_distance import ViewDistance

    renderer = glh.make_renderer(name=name)
    try:
        renderer.view_distance = ViewDistance(8000.0)
        if getattr(renderer, "hd", False):
            # HD_High's frame depends on timing (tools/verify_identical): its
            # clock, its depth prepass decision. Held still, a frame repeats.
            renderer.depth_prepass = "on"
        brushes, things = _scene()
        projection = glm.perspective(glm.radians(70.0), 1.0, 1.0,
                                     renderer.view_distance.far_plane)
        view = glm.lookAt(glm.vec3(*eye), glm.vec3(*target), glm.vec3(0, 1, 0))
        config = glh.render_config(all_brushes=brushes, all_things=things,
                                   all_lights=things, play_mode=True, time=3.0)
        frames = []
        for centre in centres:
            if getattr(renderer, "hd", False):
                renderer._env_started = 0.0
                renderer._env_openness = None
                renderer._env_openness_time = None
                renderer._env_openness_frame = 0
                renderer._env_map_age = 0
                renderer._env_map_key = None
                renderer._env_skylight_built = -1.0e9
            context.bind()
            gl.glClearColor(0.55, 0.7, 0.85, 1.0)
            with glh.no_gl_errors(f"{name} seen from the eye"):
                renderer.render_scene(projection, view, glm.vec3(*centre), None, config,
                                      brush_slots=config["all_brush_slots"])
                gl.glFinish()
            frames.append(context.read_pixels().astype(np.int16))
        return frames
    finally:
        renderer.cleanup()


def _differs(a, b):
    return int((np.abs(a - b).max(axis=2) > 3).sum())


#: Pixels HD_High may still differ by: its sky light and sun shadow follow the
#: player, as the distance fog and the culling do, and can light a pixel or
#: two differently. Shaded from the player instead of the eye, 14 000 to
#: 25 500 of the frame's 25 600 pixels changed.
ALLOWED = {"Forward": 0, "HD_High": 10}


@pytest.mark.parametrize("name", ["Forward", "HD_High"])
def test_wading_first_person_the_water_is_seen_from_above(context, name):
    # Eye 30 over the surface; the hull's middle 40 lower, 10 under it.
    eye = (0.0, SURFACE + 30.0, 600.0)
    hull_middle = (0.0, SURFACE - 10.0, 600.0)
    from_eye, from_player = _frames(context, name, eye, (100.0, SURFACE - 40.0, -300.0),
                                    [eye, hull_middle])
    assert _differs(from_eye, from_player) <= ALLOWED[name]


@pytest.mark.parametrize("name", ["Forward", "HD_High"])
def test_overhead_the_water_glass_and_fog_are_seen_from_the_camera(context, name):
    eye = (0.0, 1600.0, 900.0)
    player = (0.0, SURFACE + 20.0, 0.0)                 # standing in the shallows
    from_eye, from_player = _frames(context, name, eye, player, [eye, player])
    assert _differs(from_eye, from_player) <= ALLOWED[name]
