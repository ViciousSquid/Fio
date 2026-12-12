"""Settings > Advanced > Anisotropy: Default is the renderer's own (Classic
2x, HD_High 8x); a chosen 2x-16x holds up to the renderer's ceiling
(Classic 4x, HD_High 16x), HD_High's own maps and terrain paint included."""

import pytest

pytestmark = pytest.mark.gl

pytest.importorskip("OpenGL")

from engine.renderer.core import resources
from engine.renderer.hd_high.environment import EnvironmentMixin


@pytest.fixture
def cap():
    kept = resources.SURFACE_ANISOTROPY, resources._anisotropy_limit
    yield
    resources.SURFACE_ANISOTROPY, resources._anisotropy_limit = kept


def _fake_gl(monkeypatch, calls, driver=16.0):
    class _GLDriver:
        GL_TEXTURE_2D = 0x0DE1
        GL_NO_ERROR = 0

        def glGetFloatv(self, _name):
            return driver

        def glGetError(self):
            return 0

        def glTexParameterf(self, target, name, value):
            calls.append((target, name, value))

    monkeypatch.setattr(resources, "gl", _GLDriver())
    monkeypatch.setattr(resources.gl_state, "glBindTexture", lambda *_a: None)
    resources._anisotropy_limit = None
    return _GLDriver


def _renderers():
    from engine.renderer.forward.renderer import ForwardRenderer
    from engine.renderer.hd_high.renderer import HDHighRenderer
    return ForwardRenderer, HDHighRenderer


def test_defaults_and_ceilings():
    classic, hd = _renderers()
    assert (classic.ANISOTROPY_DEFAULT, classic.ANISOTROPY_CEILING) == (2.0, 4.0)
    assert (hd.ANISOTROPY_DEFAULT, hd.ANISOTROPY_CEILING) == (8.0, 16.0)


@pytest.mark.parametrize("setting, classic_gets, hd_gets", [
    (0, 2.0, 8.0), (2, 2.0, 2.0), (4, 4.0, 4.0), (8, 4.0, 8.0), (16, 4.0, 16.0)])
def test_each_renderer_resolves_the_setting(cap, monkeypatch, setting, classic_gets, hd_gets):
    calls = []
    _fake_gl(monkeypatch, calls)
    for renderer, expected in zip(_renderers(), (classic_gets, hd_gets)):
        class R(resources.ResourcesMixin):
            ANISOTROPY_DEFAULT = renderer.ANISOTROPY_DEFAULT
            ANISOTROPY_CEILING = renderer.ANISOTROPY_CEILING
            texture_manager = {"a.png": 5}

        calls.clear()
        R().set_surface_anisotropy(setting)
        assert [v for _t, _n, v in calls] == [expected], renderer.__name__
        calls.clear()
        resources.apply_surface_anisotropy(R()._surface_anisotropy())
        assert [v for _t, _n, v in calls] == [expected], "textures loaded later too"


def test_the_driver_limit_still_bounds_it(cap, monkeypatch):
    calls = []
    _fake_gl(monkeypatch, calls, driver=4.0)

    class R(resources.ResourcesMixin):
        texture_manager = {"a.png": 5}
    R().set_surface_anisotropy(16)
    assert [v for _t, _n, v in calls] == [4.0]


class _Env(EnvironmentMixin, resources.ResourcesMixin):
    def __init__(self):
        self._env_anisotropy = 16.0        # what the driver allows
        self._material_maps = {1: (11, 12, 0, 0), 2: None}


@pytest.mark.parametrize("setting, expected", [(0, 8.0), (2, 2.0), (4, 4.0), (16, 16.0)])
def test_hd_material_maps_follow_the_setting(cap, monkeypatch, setting, expected):
    _fake_gl(monkeypatch, [])
    resources.set_surface_anisotropy_cap(setting)
    assert _Env()._env_max_anisotropy() == expected


def test_hd_material_maps_are_reset_when_the_setting_changes():
    names = list(_Env()._extra_anisotropic_textures())
    assert [n for _t, n, _v in names] == [11, 12]
    assert all(v is None for _t, _n, v in names), "they take the surfaces' amount"


def test_set_surface_anisotropy_resets_the_renderers_own_textures(cap, monkeypatch):
    calls = []
    _GLDriver = _fake_gl(monkeypatch, calls)

    class R(resources.ResourcesMixin):
        texture_manager = {"a.png": 5}

        def _extra_anisotropic_textures(self):
            yield _GLDriver.GL_TEXTURE_2D, 11, None

    R().set_surface_anisotropy(2)
    assert [v for _t, _n, v in calls] == [2.0, 2.0]


@pytest.mark.parametrize("setting, expected", [(0, 2.0), (2, 2.0), (16, 4.0)])
def test_classic_terrain_paint_follows_default_and_ceiling(cap, setting, expected):
    from engine.renderer.core.terrain_gl import TerrainGL
    classic, _hd = _renderers()
    resources.set_surface_anisotropy_cap(setting)

    class R:
        ANISOTROPY_DEFAULT = classic.ANISOTROPY_DEFAULT
        ANISOTROPY_CEILING = classic.ANISOTROPY_CEILING
        _terrain_gl_state = None
        shader_loader = None
        _cap_paint_anisotropy = classic._cap_paint_anisotropy

        def _more_terrain_gl(self):
            return self.__dict__.setdefault('_more', {})
    r = R()
    for terrain in (classic._terrain_gl(r, 'k'), classic._terrain_gl(r, 'j', first=False)):
        terrain._paint_anisotropy_limit = 16.0        # what the driver allows
        assert terrain._paint_anisotropy() == expected
    assert TerrainGL.PAINT_ANISOTROPY == 4.0, "the class default is unchanged"
