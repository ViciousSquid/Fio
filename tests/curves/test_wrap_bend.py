"""The pipe bender (patch_tools.wrap_bend): a cylinder wraps round a circle
like copper tube round a tube bender's former, staying round, instead of
Radiant's hinge, which turns the rows about one point and pinches it."""
import math

import numpy as np
import pytest

from engine import patch_geometry as pg
from engine import patch_tools as pt

Z = (0.0, 0.0, 1.0)
R = 16.0                      # the pipe's radius
H = 256.0                     # its length, along +Y from y = 0
CENTRE = (-(R + 32.0), 128.0, 0.0)   # a circle of radius 32 touching the pipe
RB = R + 32.0                 # the radius the pipe's middle wraps at
SU, SV = 32, 16               # samples round each ring, along each section


def _pipe(height=H):
    return pg.cylinder(radius=R, height=height)


def _surface(grid):
    return pg.surface_points(pg.make_patch(grid), SU, SV)    # (rows, cols, 3)


def _ring_centres(surface):
    return surface[:, :-1].mean(axis=1)       # the seam once


def _widths(surface):
    """Distance across each ring between parameter-opposite points."""
    half = SU * 4 // 2                        # four sections round
    ring = surface[:, :-1]
    return np.linalg.norm(ring[:, :half] - ring[:, half:2 * half], axis=2)


def test_frame_of_a_cylinder():
    frame = pt.bend_frame(_pipe(), Z)
    assert frame['along'] == 'rows'
    assert np.allclose(frame['start'], 0.0, atol=1e-9)
    assert np.allclose(frame['dir'], (0, 1, 0))
    assert np.allclose(frame['side'], np.cross(Z, (0, 1, 0)))
    assert frame['length'] == pytest.approx(H)
    assert frame['radius'] == pytest.approx(R)


def test_frame_of_a_transposed_cylinder_runs_along_the_columns():
    frame = pt.bend_frame(np.swapaxes(_pipe(), 0, 1), Z)
    assert frame['along'] == 'columns'
    assert frame['length'] == pytest.approx(H)


def test_wrap_frame():
    wf = pt.wrap_frame(_pipe(), Z, CENTRE)
    assert np.allclose(wf['touch'], (0, 128, 0), atol=1e-9)
    assert np.allclose(wf['toward'], (1, 0, 0))
    assert wf['bend_radius'] == pytest.approx(RB)
    assert np.allclose(wf['base'], CENTRE, atol=1e-9)
    assert np.allclose(wf['axis'], Z)
    assert wf['along'] == 'rows' and wf['radius'] == pytest.approx(R)


def test_zero_angle_is_an_unchanged_copy():
    grid = _pipe()
    out = pt.wrap_bend(grid, Z, CENTRE, 0.0)
    assert out is not grid and np.array_equal(out, grid)


def _end_spine(angle_deg, height=H, sign=1.0):
    """Where the far end's spine should go: round the arc, then straight."""
    big = math.radians(abs(angle_deg))
    m, d = np.array([1.0, 0, 0]), sign * np.array([0, 1.0, 0])
    tail = (height - 128.0 if sign > 0 else 128.0) - RB * big
    return (np.asarray(CENTRE) + RB * (math.cos(big) * m + math.sin(big) * d) +
            tail * (-math.sin(big) * m + math.cos(big) * d))


def test_90_degrees():
    grid = _pipe()
    out = pt.wrap_bend(grid, Z, CENTRE, 90.0)
    assert out.shape == (9, 9, 3)
    assert pt.closed_columns(out)
    # Up to the touch point the pipe is as it was: same rings, same surface.
    assert np.allclose(out[0], grid[0])
    assert np.allclose(out[1], grid[0] + (0, 64, 0))
    assert np.allclose(out[2], grid[0] + (0, 128, 0))
    before = _surface(out)[:SV + 1]           # the first of four sections
    ring = _surface(grid)[0]
    assert np.allclose(before[:, :, [0, 2]], ring[None, :, [0, 2]], atol=1e-9)
    assert np.allclose(before[:, 0, 1], np.linspace(0.0, 128.0, SV + 1))
    # The end ring: its middle where the bend puts it, square to -toward.
    end = out[-1, :-1]
    assert np.allclose(end.mean(axis=0), _end_spine(90.0), atol=1e-6)
    assert np.ptp(end[:, 0]) < 1e-6
    # And still the same ring, turned.
    assert np.allclose(np.sort(np.linalg.norm(end - end.mean(axis=0), axis=1)),
                       np.sort(np.linalg.norm(grid[-1, :-1] - grid[-1, :-1].mean(axis=0), axis=1)))


def test_the_bend_stays_round():
    grid = _pipe()
    out = pt.wrap_bend(grid, Z, CENTRE, 90.0)
    surf = _surface(out)
    straight = _surface(grid)
    centres = _ring_centres(surf)
    base = np.asarray(CENTRE)
    arc = centres[SV:3 * SV + 1]              # the second and third sections
    assert np.all(np.abs(np.linalg.norm(arc - base, axis=1) / RB - 1.0) < 0.01)
    assert np.allclose(arc[:, 2], 0.0, atol=1e-9)
    # The tube is as wide everywhere as the straight one round each ring
    # (the hinge pinches it to nothing on the inside of the bend).
    ref = _widths(straight)[0]
    assert np.all(np.abs(_widths(surf) / ref - 1.0) < 0.02)


def test_hinge_bend_pinches_where_wrap_does_not():
    """The point of the pipe bender, against the old Bend."""
    grid = _pipe()
    hinge = pt.bend(grid, 'row', 1, 4, True, 90.0, Z)
    widths = _widths(_surface(hinge)) / _widths(_surface(grid))[0]
    assert widths.min() < 0.9


def test_negative_angle_bends_the_other_end():
    grid = _pipe()
    out = pt.wrap_bend(grid, Z, CENTRE, -90.0)
    assert out.shape == (9, 9, 3)
    assert np.allclose(out[-1], grid[-1])
    assert np.allclose(out[-3], grid[0] + (0, 128, 0))
    start = out[0, :-1]
    assert np.allclose(start.mean(axis=0), _end_spine(-90.0, sign=-1.0), atol=1e-6)
    assert np.ptp(start[:, 0]) < 1e-6


def test_small_angle_adds_one_arc_span():
    out = pt.wrap_bend(_pipe(), Z, CENTRE, 10.0)
    assert out.shape == (7, 9, 3)          # start, touch, arc end, far end
    assert np.allclose(out[-1, :-1].mean(axis=0), _end_spine(10.0), atol=1e-6)


def test_180_degrees_brings_the_pipe_back():
    out = pt.wrap_bend(_pipe(512.0), Z, CENTRE, 180.0)
    assert out.shape == (13, 9, 3)          # four arc spans
    end = out[-1, :-1].mean(axis=0)
    assert np.allclose(end, _end_spine(180.0, height=512.0), atol=1e-6)
    assert end[0] == pytest.approx(CENTRE[0] - RB)
    centres = _ring_centres(_surface(out))
    arc = centres[SV:5 * SV + 1]
    assert np.all(np.abs(np.linalg.norm(arc - np.asarray(CENTRE), axis=1) / RB - 1.0) < 0.01)


def test_arc_past_the_end_of_the_pipe_stops_at_the_end():
    out = pt.wrap_bend(_pipe(), Z, CENTRE, 180.0)    # 128 left, arc 151 long
    assert out.shape == (11, 9, 3)
    end = out[-1, :-1].mean(axis=0) - np.asarray(CENTRE)
    assert np.linalg.norm(end) == pytest.approx(RB)
    assert math.degrees(math.atan2(end[1], end[0])) == pytest.approx(math.degrees(128.0 / RB))


def test_too_many_rows():
    with pytest.raises(pt.PatchError, match="too many rows"):
        pt.wrap_bend(_pipe(8192.0), Z, CENTRE, 720.0)


def test_circle_on_the_pipes_axis():
    with pytest.raises(pt.PatchError, match="axis"):
        pt.wrap_bend(_pipe(), Z, (0.0, 128.0, 40.0), 90.0)


def test_pipe_pointing_into_the_view():
    with pytest.raises(pt.PatchError, match="points into this view"):
        pt.bend_frame(_pipe(), (0.0, 1.0, 0.0))
    with pytest.raises(pt.PatchError):
        pt.wrap_bend(_pipe(), (0.0, 1.0, 0.0), CENTRE, 90.0)


def test_columns_way_round_matches_rows():
    grid = _pipe()
    rows = pt.wrap_bend(grid, Z, CENTRE, 90.0)
    cols = pt.wrap_bend(np.swapaxes(grid, 0, 1), Z, CENTRE, 90.0)
    assert np.allclose(np.swapaxes(cols, 0, 1), rows)
