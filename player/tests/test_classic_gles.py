"""The layer that runs Classic on OpenGL ES 3.2 (player/render/classic_gles.py):
its shader translation and texture-format table, without a GL context."""

from player.render.classic_gles import (FRAGMENT, GEOMETRY, VERTEX, es_format,
                                        es_renderbuffer_format, translate)

DESKTOP_FRAGMENT = """#version 330 core
uniform sampler2D diffuse;
uniform samplerCube shadowCube;
uniform sampler2DArray layers;
uniform samplerBuffer rows;
in vec2 uv;
out vec4 colour;
void main() { colour = texture(diffuse, uv); }
"""


def test_a_fragment_shader_becomes_es_320_with_every_precision_it_needs():
    es = translate(DESKTOP_FRAGMENT, FRAGMENT)
    lines = es.splitlines()
    assert lines[0] == '#version 320 es'
    assert '#version 330 core' not in es
    for declaration in ('precision highp float;', 'precision highp int;',
                        'precision highp sampler2D;', 'precision highp samplerCube;',
                        'precision highp sampler2DArray;', 'precision highp samplerBuffer;'):
        assert declaration in lines
    assert 'colour = texture(diffuse, uv);' in es


def test_vertex_and_geometry_stages_keep_their_float_default():
    for stage in (VERTEX, GEOMETRY):
        es = translate('#version 330 core\nvoid main() { gl_Position = vec4(0.0); }\n', stage)
        assert es.startswith('#version 320 es\n')
        assert 'precision highp float;' not in es


def test_a_precision_the_shader_sets_is_not_repeated():
    source = '#version 330 core\nprecision mediump float;\nout vec4 c;\nvoid main() { c = vec4(1.0); }\n'
    es = translate(source, FRAGMENT)
    assert es.count('precision') == 2            # its own float, and int
    assert 'precision mediump float;' in es


def test_es_source_is_left_alone():
    source = '#version 300 es\nprecision highp float;\nout vec4 c;\nvoid main() { c = vec4(1.0); }\n'
    assert translate(source, FRAGMENT) == source


GL_FLOAT, GL_UNSIGNED_INT, GL_UNSIGNED_BYTE = 0x1406, 0x1405, 0x1401
GL_DEPTH_COMPONENT, GL_DEPTH_COMPONENT24, GL_DEPTH_COMPONENT32F = 0x1902, 0x81A6, 0x8CAC
GL_RED, GL_RGB, GL_RGBA, GL_R8, GL_RGBA8 = 0x1903, 0x1907, 0x1908, 0x8229, 0x8058
GL_RGBA16F, GL_RGB16F, GL_R16F = 0x881A, 0x881B, 0x822D


def test_depth_textures_get_a_type_es_pairs_with_them():
    # Classic's scene depth copy: DEPTH_COMPONENT24 with GL_FLOAT is desktop-only.
    assert es_format(GL_DEPTH_COMPONENT24, GL_DEPTH_COMPONENT, GL_FLOAT) == (GL_DEPTH_COMPONENT24, GL_UNSIGNED_INT)
    assert es_format(GL_DEPTH_COMPONENT, GL_DEPTH_COMPONENT, GL_FLOAT) == (GL_DEPTH_COMPONENT32F, GL_FLOAT)
    assert es_format(GL_DEPTH_COMPONENT, GL_DEPTH_COMPONENT, GL_UNSIGNED_INT) == (GL_DEPTH_COMPONENT24, GL_UNSIGNED_INT)


def test_unsized_float_and_red_formats_are_sized():
    assert es_format(GL_RGBA, GL_RGBA, GL_FLOAT) == (GL_RGBA16F, GL_FLOAT)
    assert es_format(GL_RGB, GL_RGB, GL_FLOAT) == (GL_RGB16F, GL_FLOAT)
    assert es_format(GL_RED, GL_RED, GL_FLOAT) == (GL_R16F, GL_FLOAT)
    assert es_format(GL_RED, GL_RED, GL_UNSIGNED_BYTE) == (GL_R8, GL_UNSIGNED_BYTE)


def test_formats_es_already_accepts_are_unchanged():
    assert es_format(GL_RGBA, GL_RGBA, GL_UNSIGNED_BYTE) == (GL_RGBA, GL_UNSIGNED_BYTE)
    assert es_format(GL_RGBA16F, GL_RGBA, GL_FLOAT) == (GL_RGBA16F, GL_FLOAT)
    assert es_format(GL_RGBA8, GL_RGBA, GL_UNSIGNED_BYTE) == (GL_RGBA8, GL_UNSIGNED_BYTE)


def test_renderbuffers_are_sized():
    assert es_renderbuffer_format(GL_DEPTH_COMPONENT) == GL_DEPTH_COMPONENT24
    assert es_renderbuffer_format(GL_RGBA) == GL_RGBA8
    assert es_renderbuffer_format(GL_DEPTH_COMPONENT24) == GL_DEPTH_COMPONENT24


def test_staged_sprites_match_play_passes():
    """The staging hook reads the sprite lists from the sources (its Python
    has no numpy); they must be the ones Classic's passes load."""
    from pathlib import Path
    from engine.play_passes import sprite_files
    from player.tools.stage_runtime import classic_assets, classic_sprite_files
    project = Path(__file__).resolve().parents[2]
    assert classic_sprite_files(project) == sprite_files()
    for relative in classic_assets(project):
        assert (project / relative).is_file(), relative


def test_a_played_world_hides_the_editor_s_models_only():
    """The player start's sign is editor artwork: hidden in a played game,
    and nothing else is hidden by it."""
    import numpy as np
    from types import SimpleNamespace
    from engine.entity_table import ENT_EDITOR_MODEL
    from player.render.classic_view import play_hidden
    bits = np.array([0, ENT_EDITOR_MODEL, 0, 0], dtype=np.uint32)
    table = SimpleNamespace(count=3, class_bits=bits)
    assert play_hidden(table, None).tolist() == [False, True, False, False]
    hidden = np.array([True, False, False, False])
    assert play_hidden(table, hidden).tolist() == [True, True, False, False]
    assert hidden.tolist() == [True, False, False, False], 'the world\'s own mask is not changed'
    plain = SimpleNamespace(count=3, class_bits=np.zeros(4, dtype=np.uint32))
    assert play_hidden(plain, hidden) is hidden
