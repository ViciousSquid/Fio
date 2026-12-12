"""tools/ohp_slides.py: the overhead projector's shared geometry, its
keystoned picture and the beam cookie that lets its light out."""
import math
import os
import sys

import numpy as np
import pytest

sys.path.insert(0, os.path.join(os.path.dirname(__file__), '..', '..', 'tools'))
ohp = pytest.importorskip('ohp_slides')


def _octahedral(d):
    """engine.shaders.LIGHT_COOKIE_GLSL's fioOctahedral, in numpy."""
    d = d / np.abs(d).sum()
    p = np.array([d[0], d[2]])
    if d[1] > 0:
        p = (1 - np.abs(p[::-1])) * np.where(p >= 0, 1.0, -1.0)
    return p * 0.5 + 0.5


def test_the_picture_is_keystoned_wider_at_the_top_and_centred():
    tl, tr, br, bl = ohp.picture_quad()
    assert tr[0] - tl[0] > br[0] - bl[0]          # the head tilts up
    assert tl[0] == pytest.approx(-tr[0]) and bl[0] == pytest.approx(-br[0])
    assert tl[1] == pytest.approx(tr[1]) and tl[1] > bl[1]
    assert (tl[1] + bl[1]) / 2 > ohp.LENS_Y          # aimed up the wall


@pytest.mark.parametrize('facing,turn', [('+z', lambda d: d),
                                         ('-x', lambda d: np.array([-d[2], d[1], d[0]]))])
def test_the_beam_cookie_lets_light_out_through_the_picture_only(facing, turn):
    cookie = np.asarray(ohp.beam_cookie(facing, size=256), dtype=np.float64) / 255.0
    k = math.tan(math.radians(ohp.HALF_FIELD))

    def at(d):
        u, v = _octahedral(d / np.linalg.norm(d))
        return cookie[min(255, int(v * 256)), min(255, int(u * 256)), 0]

    for ax in np.linspace(-0.8, 0.8, 5):
        for ay in np.linspace(-0.8, 0.8, 5):
            assert at(turn(ohp._dir(ohp.TILT, ax * k, ay * k))) > 0.5
    assert at(turn(np.array([0.0, 0.1, -1.0]))) == 0.0      # behind the lens
    assert at(turn(np.array([0.0, -1.0, 0.2]))) == 0.0      # the floor


def test_every_transparency_and_the_screen_frames():
    slides = ohp.transparencies()
    assert len(slides) >= 6 and all(s.size == (ohp.SLIDE, ohp.SLIDE) for s in slides)
    frames, durations = ohp.screen_frames()
    assert len(frames) == 2 * len(slides) == len(durations)
    first = np.asarray(frames[0].convert('RGB'))
    assert first.shape == (ohp.SCREEN_H, ohp.SCREEN_W, 3)
    assert first[2, 2].max() < 10                    # outside the keystone: dark
    assert first[ohp.SCREEN_H // 2, ohp.SCREEN_W // 2].max() > 100
