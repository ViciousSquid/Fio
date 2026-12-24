"""HD_High's sky openness: the fast test gives the reference's value.

``openness.sky_share`` tests the openness rays only against the boxes one
of them could enter, from float64 columns kept between frames;
``openness.sky_share_reference`` is the test it replaced -- every ray
against every caster. The share decides the frame's exposure, so the two
must agree value for value, not nearly.
"""

import json
import os

import numpy as np
import pytest

from tests.helpers.paths import REPO_ROOT

pytestmark = [pytest.mark.qt]       # the package imports PyOpenGL


class _Openness:
    """engine.renderer.hd_high.openness, imported when first used."""

    def __getattr__(self, name):
        from engine.renderer.hd_high import openness
        return getattr(openness, name)


env = _Openness()


def _both(centre, half, origin):
    centre64 = np.asarray(centre).astype(np.float64)
    half64 = np.asarray(half).astype(np.float64)
    origin = np.asarray(origin, dtype=np.float64)
    fast = env.sky_share(centre64, half64, centre64 - half64, centre64 + half64, origin)
    return fast, env.sky_share_reference(centre, half, origin)


def _map_boxes(name):
    with open(os.path.join(REPO_ROOT, "maps", name + ".json")) as handle:
        brushes = json.load(handle)["brushes"]
    centre = np.array([b["pos"] for b in brushes], dtype=np.float32)
    half = np.array([b["size"] for b in brushes], dtype=np.float32) * 0.5
    return centre, half


def test_the_rays_all_climb_within_the_spread_the_filter_allows():
    rays = env.OPENNESS_RAYS
    assert (rays[:, 1] > 0.0).all() and (rays[:, 1] <= 1.0).all()
    run_over_rise = np.hypot(rays[:, 0], rays[:, 2]) / rays[:, 1]
    assert run_over_rise.max() * 1.02 < env._OPENNESS_SPREAD


@pytest.mark.parametrize("seed", range(40))
def test_random_boxes_give_the_reference_share(seed):
    rng = np.random.default_rng(seed)
    count = int(rng.integers(1, 400))
    spread = float(rng.choice([8.0, 200.0, 4000.0]))
    centre = (rng.normal(0.0, spread, (count, 3))).astype(np.float32)
    half = np.abs(rng.normal(0.0, spread * rng.choice([0.02, 0.3, 2.0]),
                             (count, 3))).astype(np.float32)
    if seed % 5 == 0:
        half[rng.integers(0, count, max(1, count // 6)), rng.integers(0, 3)] = 0.0
    for _ in range(25):
        origin = rng.normal(0.0, spread, 3)
        fast, reference = _both(centre, half, origin)
        assert fast == reference


def test_boxes_whose_faces_and_edges_the_rays_graze_give_the_reference_share():
    """The cases where rounding decides: a box whose face, edge or corner
    lies exactly on a ray, at every scale, and the view point on a face."""
    rng = np.random.default_rng(7)
    for ray in env.OPENNESS_RAYS:
        for distance in (1e-3, 1.0, 64.0, 5000.0, 3e6):
            for size in (1e-3, 1.0, 37.0, 900.0):
                point = ray * distance
                for corner in ((1, 1, 1), (-1, 1, 1), (1, -1, -1), (-1, -1, -1),
                               (1, 0, 0), (0, 1, 0), (0, 0, 1), (0, 0, 0)):
                    centre = (point + np.array(corner) * size).astype(np.float32)[None, :]
                    half = np.full((1, 3), size, dtype=np.float32)
                    for origin in (np.zeros(3), rng.normal(0.0, 1e-4, 3),
                                   np.array([0.0, float(centre[0, 1] - size), 0.0])):
                        fast, reference = _both(centre, half, origin)
                        assert fast == reference


@pytest.mark.parametrize("name", ["_SHOWCASE", "Office_Floor", "MonsterTest",
                                  "../fio-rs/diff/fixtures/maps/BigWorld_streaming_test"])
def test_stock_maps_give_the_reference_share_from_many_view_points(name):
    centre, half = _map_boxes(name)
    rng = np.random.default_rng(11)
    low, high = (centre - half).min(axis=0), (centre + half).max(axis=0)
    shares = set()
    for index in range(300):
        if index % 3 == 0:
            # On and about a brush: standing on it, under it, inside it.
            pick = int(rng.integers(0, len(centre)))
            origin = centre[pick] + rng.uniform(-1.5, 1.5, 3) * half[pick]
        else:
            origin = rng.uniform(low - 200.0, high + 200.0)
        fast, reference = _both(centre, half, origin)
        assert fast == reference
        shares.add(fast)
    assert len(shares) > 1          # the view points were not all in the open


def test_non_finite_bounds_give_the_reference_share():
    centre = np.array([[0, 100, 0], [np.nan, 50, 0], [0, np.inf, 0], [30, 40, 5]],
                      dtype=np.float32)
    half = np.array([[50, 10, 50], [10, 10, 10], [5, 5, 5], [np.inf, 3, 3]],
                    dtype=np.float32)
    for origin in ((0.0, 0.0, 0.0), (0.0, 200.0, 0.0), (29.0, 0.0, 4.0)):
        with np.errstate(invalid="ignore"):
            fast, reference = _both(centre, half, origin)
        assert fast == reference or (fast != fast and reference != reference)
