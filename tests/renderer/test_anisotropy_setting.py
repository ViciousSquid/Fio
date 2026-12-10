"""Settings > Advanced > Anisotropy (2x to 16x) reaches HD_High's own maps too."""

import pytest

pytest.importorskip("OpenGL")

from engine.renderer.core import resources
from engine.renderer.hd_high.environment import EnvironmentMixin


@pytest.fixture
def cap():
    kept = resources.SURFACE_ANISOTROPY, resources._anisotropy_limit
    yield
    resources.SURFACE_ANISOTROPY, resources._anisotropy_limit = kept


class _Env(EnvironmentMixin):
    def __init__(self):
        self._env_anisotropy = 16.0        # what the driver allows
        self._material_maps = {1: (11, 12, 0, 0), 2: None}


@pytest.mark.parametrize("setting, expected", [(0, 2.0), (2, 2.0), (4, 4.0), (16, 16.0)])
def test_hd_material_maps_follow_the_setting(cap, setting, expected):
    resources.set_surface_anisotropy_cap(setting)
    assert _Env()._env_max_anisotropy() == expected


def test_hd_material_maps_are_reset_when_the_setting_changes():
    names = [(t, n, v) for t, n, v in _Env()._extra_anisotropic_textures()]
    assert [n for _t, n, _v in names] == [11, 12]
    assert all(v is None for _t, _n, v in names), "they take the surfaces' amount"


def test_set_surface_anisotropy_resets_the_renderers_own_textures(cap, monkeypatch):
    calls = []

    class FakeGL:
        GL_TEXTURE_2D = 0x0DE1
        GL_NO_ERROR = 0

        def glGetFloatv(self, _name):
            return 16.0

        def glGetError(self):
            return 0

        def glTexParameterf(self, target, name, value):
            calls.append((target, name, value))

    monkeypatch.setattr(resources, "gl", FakeGL())
    monkeypatch.setattr(resources.gl_state, "glBindTexture", lambda *_a: None)

    class R(resources.ResourcesMixin):
        texture_manager = {"a.png": 5}

        def _extra_anisotropic_textures(self):
            yield FakeGL.GL_TEXTURE_2D, 11, None

    R().set_surface_anisotropy(0)
    assert calls and all(v == 2.0 for _t, _n, v in calls), "2x is the least"
    assert len(calls) == 2
