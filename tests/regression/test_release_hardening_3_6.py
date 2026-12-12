"""Release hardening for 3.6: hostile input stays bounded, failures are reported.

Each section is one defect found by the 3.6 release audit:

* terrain paint restored any number of chunks from a map (thousands of tiny
  zlib payloads inflated to tens of gigabytes);
* a glTF whose buffers all name one external file read it once per buffer;
* an OBJ of nothing but ``v`` lines was not bounded by the triangle cap;
* a package's undecodable sound ended the player's game;
* a downloaded map's ``target_map`` could pack any project JSON into an
  export;
* on Windows a read-only install folder counted as writable;
* parented lights and portals re-journalled every tick with the mover still.
"""

import base64
import json
import os
import sys
import types
import zlib

import pytest


# ---------------------------------------------------------------------------
# Terrain paint
# ---------------------------------------------------------------------------

def _chunk_payload(res):
    return base64.b64encode(zlib.compress(bytes(res * res * 4))).decode()


def test_terrain_paint_restores_at_most_max_paint_chunks():
    from engine.terrain import Terrain

    terrain = Terrain()
    terrain.MAX_PAINT_CHUNKS = 3
    payload = _chunk_payload(terrain.TERRAIN_PAINT_RESOLUTION)
    entries = [{'coord': [i, 0], 'data': payload} for i in range(10)]
    maps = terrain._decode_texture_paint(entries)
    assert sorted(maps) == [(0, 0), (1, 0), (2, 0)]


def test_terrain_paint_repeating_a_coord_does_not_count_twice():
    from engine.terrain import Terrain

    terrain = Terrain()
    terrain.MAX_PAINT_CHUNKS = 2
    payload = _chunk_payload(terrain.TERRAIN_PAINT_RESOLUTION)
    entries = [{'coord': [0, 0], 'data': payload}] * 5 + [{'coord': [1, 1], 'data': payload}]
    assert sorted(terrain._decode_texture_paint(entries)) == [(0, 0), (1, 1)]


@pytest.mark.parametrize('coord', [[float('nan'), 0], [1e30, 0], [True, 0], ['a', 0], [0.5, 0]])
def test_terrain_paint_with_a_bad_coord_is_skipped(coord):
    from engine.terrain import Terrain

    terrain = Terrain()
    payload = _chunk_payload(terrain.TERRAIN_PAINT_RESOLUTION)
    assert terrain._decode_texture_paint([{'coord': coord, 'data': payload}]) == {}


# ---------------------------------------------------------------------------
# Model loaders
# ---------------------------------------------------------------------------

@pytest.mark.qt          # engine.glb_loader imports PyOpenGL: the Qt tier has it
def test_gltf_buffers_naming_one_file_read_it_once():
    from engine import glb_loader

    reads = []

    def reader(path):
        reads.append(path)
        return bytes(36)

    document = {
        'asset': {'version': '2.0'},
        'buffers': [{'uri': 'big.bin', 'byteLength': 36}] * 40,
    }
    loader = glb_loader.GLBLoader()
    loader.load_bytes(json.dumps(document).encode(), 'assets/models/m.gltf',
                      read_asset=reader)
    assert len(reads) == 1
    assert len(loader.buffers) == 40


@pytest.mark.qt
def test_gltf_external_buffers_are_capped_in_total(monkeypatch):
    from engine import glb_loader

    monkeypatch.setattr(glb_loader, 'MAX_GLB_FILE_BYTES', 100)
    document = {
        'asset': {'version': '2.0'},
        'buffers': [{'uri': f'part{i}.bin', 'byteLength': 60} for i in range(3)],
    }
    loader = glb_loader.GLBLoader()
    assert not loader.load_bytes(json.dumps(document).encode(),
                                 'assets/models/m.gltf',
                                 read_asset=lambda path: bytes(60))


def test_an_obj_with_too_many_vertex_records_is_not_loaded(monkeypatch):
    from engine import obj_loader

    monkeypatch.setattr(obj_loader, 'MAX_OBJ_VERTEX_RECORDS', 100)
    loader = obj_loader.OBJLoader()
    assert loader.load_text("v 0 0 0\n" * 101, "bomb.obj") is False
    assert loader.vertices == []

    ok = obj_loader.OBJLoader()
    assert ok.load_text("v 0 0 0\r\nv 1 0 0\rv 0 1 0\nf 1 2 3\n", "tri.obj")
    assert len(ok.vertices) == 3 and len(ok.faces) == 1


# ---------------------------------------------------------------------------
# Player audio
# ---------------------------------------------------------------------------

def test_the_player_skips_an_undecodable_package_sound():
    from player.audio import PlayerAudio

    decodes = []

    class Mixer:
        def get_init(self):
            return True

        def set_num_channels(self, n):
            pass

        def Sound(self, file):
            decodes.append(file)
            raise RuntimeError("Unrecognized audio format")

        def find_channel(self):
            raise AssertionError("an undecodable sound is never played")

    package = types.SimpleNamespace(open_asset=lambda name: object())
    audio = PlayerAudio(package, mixer=Mixer())
    request = {'entity_id': 1, 'file': 'sounds/bad.wav'}
    audio.process([request], (0, 0, 0), 0.0)
    audio.process([request], (0, 0, 0), 0.0)
    assert len(decodes) == 1


# ---------------------------------------------------------------------------
# Package export
# ---------------------------------------------------------------------------

@pytest.mark.qt          # editor.package_exporter is reached through the editor package
def test_export_collects_linked_maps_only_from_the_maps_folder(tmp_path):
    from editor.package_exporter import PackageExporter

    (tmp_path / 'maps').mkdir()
    (tmp_path / 'logs').mkdir()
    (tmp_path / 'logs' / 'secret.json').write_text('{"things": [], "brushes": []}')
    (tmp_path / 'maps' / 'next.json').write_text('{"things": [], "brushes": []}')
    start = tmp_path / 'maps' / 'start.json'
    start.write_text(json.dumps({'brushes': [], 'things': [
        {'properties': {'target_map': 'logs/secret'}},
        {'properties': {'target_map': 'next'}},
    ]}))
    exporter = PackageExporter(None, str(tmp_path))
    collected = exporter._collect_map_dependencies(str(start), set())
    names = {os.path.basename(p) for p in collected}
    assert 'next.json' in names
    assert 'secret.json' not in names


# ---------------------------------------------------------------------------
# Read-only installs
# ---------------------------------------------------------------------------

@pytest.mark.qt          # importing the editor package loads PyQt5
def test_windows_folder_writability_is_probed_not_assumed(tmp_path, monkeypatch):
    from editor import user_paths

    monkeypatch.setattr(sys, 'platform', 'win32')
    assert user_paths._can_write(str(tmp_path)) is True
    assert list(tmp_path.iterdir()) == []         # the probe is removed

    def refuse(*args, **kwargs):
        raise PermissionError("Access is denied")
    monkeypatch.setattr('tempfile.mkstemp', refuse)
    assert user_paths._can_write(str(tmp_path)) is False


# ---------------------------------------------------------------------------
# Parenting
# ---------------------------------------------------------------------------

class _Tracked:
    """A light whose pos writes are counted, as each one journals a change."""

    def __init__(self):
        self._pos = [0.0, 0.0, 0.0]
        self.writes = 0
        self.properties = {}

    @property
    def pos(self):
        return self._pos

    @pos.setter
    def pos(self, value):
        self.writes += 1
        self._pos = list(value)


def test_a_parented_light_is_written_only_when_its_mover_moves(monkeypatch):
    from engine import logic_parenting

    centre = [10.0, 0.0, 0.0]
    monkeypatch.setattr(logic_parenting, '_mover_centre', lambda brush: list(centre))
    runtime = logic_parenting.LogicParenting(logic=None)
    light = _Tracked()
    runtime._parented_lights = [(light, object(), [1.0, 2.0, 3.0])]

    for _ in range(5):
        runtime._update_parented_lights()
    assert light.writes == 1
    assert light.pos == [11.0, 2.0, 3.0]

    centre[0] = 20.0
    runtime._update_parented_lights()
    assert light.writes == 2 and light.pos == [21.0, 2.0, 3.0]

    # Moved by something else: put back on the mover next tick.
    light.pos = [0.0, 0.0, 0.0]
    runtime._update_parented_lights()
    assert light.pos == [21.0, 2.0, 3.0]


# ---------------------------------------------------------------------------
# Shader defaults
# ---------------------------------------------------------------------------

@pytest.mark.qt          # the renderer's resources import PyOpenGL and PyQt5
def test_shader_defaults_are_written_only_when_missing_or_changed(tmp_path, monkeypatch):
    from engine.renderer.core import resources
    from engine.shaders import DEFAULT_SHADERS

    written = []
    real = resources.write_text_atomic

    def counted(path, text, encoding="utf-8"):
        written.append(os.path.basename(path))
        return real(path, text, encoding=encoding)

    monkeypatch.setattr(resources, 'write_text_atomic', counted)
    folder = tmp_path / 'shaders'
    resources.ShaderLoader(shader_dir=str(folder))
    assert sorted(written) == sorted(DEFAULT_SHADERS)

    written.clear()
    resources.ShaderLoader(shader_dir=str(folder))
    assert written == [], "an unchanged cache is not rewritten on every launch"

    name = sorted(DEFAULT_SHADERS)[0]
    (folder / name).write_text("// edited\n")
    resources.ShaderLoader(shader_dir=str(folder))
    assert written == [name]
    assert (folder / name).read_text() == DEFAULT_SHADERS[name]
    assert not [p for p in folder.iterdir() if p.name.endswith('.tmp')]
