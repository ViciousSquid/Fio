"""The world program's samplers each get a unit when it is built: OpenGL ES
refuses a draw with two sampler types on one unit (a Mali-G715 refused the
start page, drawn before any world, with diffuse and the cookie array both
on unit 0)."""

from player.render import renderer as module


class FakeGL:
    GL_TEXTURE0 = 0x84C0

    def __init__(self):
        self.units = {}
        self.names = {'diffuse': 1, 'shadowAtlas': 2, 'fioCookies': 3}

    def glUseProgram(self, program):
        pass

    def glGetUniformLocation(self, program, name):
        return self.names.get(name, -1)

    def glUniform1i(self, location, value):
        name = next(n for n, l in self.names.items() if l == location)
        self.units[name] = value

    def glActiveTexture(self, unit):
        pass


def test_every_sampler_type_has_its_own_unit_before_any_world(monkeypatch):
    from engine.shaders import COOKIE_TEXTURE_UNIT
    gl = FakeGL()
    monkeypatch.setattr(module, '_gl', lambda: gl)
    placeholders = []
    renderer = module.GLESRenderer.__new__(module.GLESRenderer)
    renderer.programs = {'world': 7}
    renderer.light_buffer = type('L', (), {'_bind_cookie_placeholder': lambda self: placeholders.append(1)})()
    renderer._assign_sampler_units()
    assert gl.units == {'diffuse': 0, 'shadowAtlas': 1, 'fioCookies': COOKIE_TEXTURE_UNIT}
    assert len(set(gl.units.values())) == 3
    assert placeholders == [1]
