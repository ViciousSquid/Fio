"""A dolly zoom trigger widens the view in both renderers.

The widened angle is published with the frame (``render_state.view_fov``)
and QtGameView builds the frame's projection from it before handing the
frame to whichever renderer draws, so Classic and HD_High draw the same
wider lens. Walked east through Office_Corridor's Dolly_Trigger, each
renderer's frame is drawn with the projection of the widened angle.
"""

import configparser
import json

import glm
import pytest

from tests.helpers import settings_isolation
from tests.helpers.paths import repo_path

pytestmark = [pytest.mark.gl, pytest.mark.qt]


@pytest.mark.parametrize('renderer', ['Classic', 'HD_High'])
def test_the_dolly_widens_the_lens_each_renderer_draws_with(fio_session, renderer, tmp_path):
    from engine.qt_game_view import perspective_projection

    with open(repo_path('maps', 'Office_Corridor.json'), encoding='utf-8') as handle:
        level = json.load(handle)
    start = next(t for t in level['things'] if t['type'] == 'playerstart')
    start['pos'] = [-60.0, 96.0, -304.0]
    start['properties']['angle'] = 180.0                 # facing east
    settings = tmp_path / 'settings.ini'
    settings_isolation.fresh_copy(str(settings))
    config = configparser.ConfigParser()
    config.read(settings)
    if not config.has_section('Renderer'):
        config.add_section('Renderer')
    config.set('Renderer', 'renderer', renderer)
    config.set('Renderer', 'lowpower_mode', 'False')
    with open(settings, 'w') as handle:
        config.write(handle)
    settings_isolation.use(str(settings))

    session = fio_session(level, size=(160, 90))
    session.start_play()
    player = session.logic.player_runtime.player
    session.step(30)
    for _ in range(300):                                 # 5 s east at 120 a second
        player.pos = glm.vec3(player.pos.x + 2.0, player.pos.y, player.pos.z)
        session.step(1)
    session.paint()
    with session.render_state() as frame:
        widened = float(frame.view_fov)
    assert widened > 120.0
    assert session.view.camera.fov == pytest.approx(90.0)
    drawn = session.view.projection_matrix
    wanted = perspective_projection(widened, session.view._cached_aspect_ratio, 1.0, 10.0)
    assert drawn[0][0] == pytest.approx(wanted[0][0], rel=1e-4)
    assert drawn[1][1] == pytest.approx(wanted[1][1], rel=1e-4)
