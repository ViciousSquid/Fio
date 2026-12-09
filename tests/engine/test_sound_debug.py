"""``debugsounds``' reach polygon (engine.sound_debug): rays fanned around a
noise, each cut where line of sight's own test meets a wall
(``SpatialGrid.ray_hit_distances``), and the overlay's cache of one polygon
per noise event."""

import math

import glm
import numpy as np
import pytest

from engine.monster_constants import MONSTER_SIGHT_RANGE
from engine.sound_debug import (
    SOUND_DEBUG_COLORS, SOUND_DEBUG_FLOOR_LIFT, SOUND_DEBUG_MAX_AGE, SOUND_DEBUG_RAYS,
    SoundReachOverlay, noise_reach, ray_directions, sound_reach_polygon,
)
from engine.spatial_grid import SpatialGrid
from tests.helpers.worlds import box_brush, room

EAR = 60.0


def _grid(brushes):
    grid = SpatialGrid()
    grid.populate(brushes)
    return grid


def _radii(points, origin):
    d = np.asarray(points) - np.asarray(origin)
    return np.hypot(d[:, 0], d[:, 2])


def test_in_an_open_room_the_polygon_is_the_whole_circle():
    grid = _grid(room(size=6000.0, height=400.0))
    origin = (100.0, EAR, -50.0)
    reach = noise_reach(1.0)
    assert reach == MONSTER_SIGHT_RANGE
    points = sound_reach_polygon(origin, reach, grid.ray_hit_distances)
    assert points.shape == (SOUND_DEBUG_RAYS, 3)
    np.testing.assert_allclose(_radii(points, origin), reach)
    np.testing.assert_allclose(points[:, 1], EAR)


def test_a_wall_cuts_the_rays_behind_it_at_the_wall():
    # A wall face at x = 300 spanning z in [-400, 400], noise at the origin.
    wall = box_brush("wall", (332.0, 200.0, 0.0), (64.0, 400.0, 800.0))
    grid = _grid(room(size=6000.0, height=400.0) + [wall])
    origin = (0.0, EAR, 0.0)
    reach = 1024.0
    n = 128
    points = sound_reach_polygon(origin, reach, grid.ray_hit_distances, n)
    radii = _radii(points, origin)
    angles = np.arange(n) * (2.0 * math.pi / n)
    cos, sin = np.cos(angles), np.sin(angles)
    with np.errstate(divide="ignore"):
        to_face = 300.0 / cos
    blocked = (cos > 0) & (np.abs(sin * to_face) <= 400.0) & (to_face < reach)
    assert blocked.sum() > 10 and (~blocked).sum() > 10
    np.testing.assert_allclose(points[blocked, 0], 300.0, atol=1e-6)
    np.testing.assert_allclose(radii[blocked], to_face[blocked], rtol=1e-9)
    np.testing.assert_allclose(radii[~blocked], reach)


def test_the_cut_is_where_line_of_sight_flips():
    """Hearing will ask has_line_of_sight: a point just inside the rim has a
    clear line to the noise, one just past a wall-cut rim does not."""
    rng = np.random.default_rng(5)
    brushes = room(size=3000.0, height=400.0)
    for i in range(25):
        x, z = rng.uniform(-1300, 1300, 2)
        sx, sz = rng.uniform(32, 300, 2)
        brushes.append(box_brush("b%d" % i, (x, 200.0, z), (sx, 400.0, sz),
                                 is_mover=bool(i % 7 == 0)))
    grid = _grid(brushes)
    dirs = ray_directions(SOUND_DEBUG_RAYS)
    checked = 0
    for _ in range(6):
        o = np.array([rng.uniform(-1300, 1300), EAR, rng.uniform(-1300, 1300)])
        if not grid.has_line_of_sight(glm.vec3(*o), glm.vec3(*(o + 0.01))):
            continue
        hit = grid.ray_hit_distances(o, dirs, 1024.0)
        start = glm.vec3(*o)
        for d, h in zip(dirs, hit):
            if h > 1.0:
                assert grid.has_line_of_sight(start, glm.vec3(*(o + d * (h - 0.5))))
            if h < 1024.0 - 1.0:
                assert not grid.has_line_of_sight(start, glm.vec3(*(o + d * (h + 0.5))))
                checked += 1
    assert checked > 50


def test_a_mover_is_read_where_it_is_now():
    lift = box_brush("lift", (300.0, 200.0, 0.0), (64.0, 400.0, 400.0), is_mover=True)
    grid = _grid(room(size=6000.0, height=400.0) + [lift])
    east = np.array([[1.0, 0.0, 0.0]])
    assert grid.ray_hit_distances((0.0, EAR, 0.0), east, 1024.0)[0] == pytest.approx(268.0)
    lift["pos"] = [300.0, 2000.0, 0.0]
    assert grid.ray_hit_distances((0.0, EAR, 0.0), east, 1024.0)[0] == 1024.0


class _Counting:
    """A ray function that records its calls and answers from a real grid."""

    def __init__(self, grid):
        self.grid = grid
        self.calls = 0

    def __call__(self, origin, dirs, reach):
        self.calls += 1
        return self.grid.ray_hit_distances(origin, dirs, reach)


def _event(t, source="gunfire", pos=(0.0, EAR, 0.0), loudness=1.0):
    return {"pos": list(pos), "time": t, "source": source, "loudness": loudness}


def test_the_overlay_computes_each_event_once_and_drops_it_when_it_ages_out():
    grid = _grid(room(size=6000.0, height=400.0))
    rays = _Counting(grid)
    overlay = SoundReachOverlay(rays, grid.raycast_down)
    shot = _event(10.0)
    assert overlay.sync([shot])
    for _ in range(5):                       # frames: nothing new to compute
        assert not overlay.sync([shot])
    assert rays.calls == overlay.computed == 1
    blast = _event(10.5, "explosion", (200.0, EAR, 0.0), 2.0)
    assert overlay.sync([shot, blast])
    assert rays.calls == 2
    (first_a, count, colour_a, fill_a, _), (first_b, _, colour_b, fill_b, _) = overlay.draws(11.0)
    assert colour_a == SOUND_DEBUG_COLORS["gunfire"]
    assert colour_b == SOUND_DEBUG_COLORS["explosion"]
    assert fill_a < fill_b                   # older is fainter
    fan_b = overlay.vertices[first_b:first_b + count]
    np.testing.assert_allclose(fan_b[0], (200.0, SOUND_DEBUG_FLOOR_LIFT, 0.0))   # on the floor
    np.testing.assert_allclose(_radii(fan_b[1:], fan_b[0]), noise_reach(2.0), rtol=1e-5)
    assert overlay.sync([blast])             # the shot aged out
    assert list(overlay.events) == [SoundReachOverlay.key(blast)]
    assert rays.calls == 2
    assert overlay.draws(10.5 + SOUND_DEBUG_MAX_AGE) == []
    assert overlay.sync([])
    assert len(overlay.vertices) == 0 and overlay.draws(0.0) == []


def test_a_floor_level_noise_is_drawn_as_monsters_hear_it():
    """A splash at the player's feet lies on the floor's top face. Hearing
    (engine.monster_alert.sound_reaches) starts its line SOUND_RISE above the
    noise, so a listener across an open room hears it; the overlay starts its
    rays there too, so it draws the whole circle, not an empty disc."""
    from engine.monster_alert import sound_reaches

    grid = _grid(room(size=6000.0, height=400.0))
    noise = (0.0, 0.0, 0.0)                              # on the floor's top face
    reach = noise_reach(1.0)
    listener = (reach * 0.5, EAR, 0.0)
    assert sound_reaches(grid.has_line_of_sight, noise, listener)
    overlay = SoundReachOverlay(grid.ray_hit_distances, grid.raycast_down)
    overlay.sync([{'pos': noise, 'time': 1.0, 'source': 'water_enter', 'loudness': 1.0}])
    fan = overlay._fans[(1.0, 'water_enter')]
    np.testing.assert_allclose(_radii(fan[1:-1], noise), reach, rtol=1e-6)
