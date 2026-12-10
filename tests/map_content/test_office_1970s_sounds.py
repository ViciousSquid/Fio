"""The 1970s office's sound (tools/make_70s_sounds.py,
tools/office_1970s_speakers.py): the packs load, every sound a speaker names
is there, the loops are seamless, and the speakers stay few enough that the
editor's eight mixer channels are never all taken by loops."""
import importlib.util
import io
import json
import sys
import wave
import zipfile
from pathlib import Path

import numpy as np
import pytest

ROOT = Path(__file__).resolve().parents[2]
MAP = ROOT / 'maps' / 'Office_1970s.json'
SOUND_PACK = ROOT / 'assets' / 'sounds_1970s.fiopak'
MODEL_PACK = ROOT / 'assets' / 'models_1970s_sounds.fiopak'
TOOLS = ROOT / 'tools'


def _load(name):
    if str(TOOLS) not in sys.path:
        sys.path.insert(0, str(TOOLS))
    spec = importlib.util.spec_from_file_location(name, TOOLS / (name + '.py'))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


@pytest.fixture(scope='module')
def placer():
    return _load('office_1970s_speakers')


@pytest.fixture(scope='module')
def shipped():
    with open(MAP) as handle:
        return json.load(handle)


def _samples(payload):
    with wave.open(io.BytesIO(payload)) as w:
        assert w.getnchannels() == 1 and w.getsampwidth() == 2
        assert w.getframerate() in (22050, 44100)
        return np.frombuffer(w.readframes(w.getnframes()), '<i2').astype(np.int32)


def _speakers(data):
    return [t for t in data['things'] if t['type'] == 'speaker']


def test_the_sound_pack_loads_through_the_engine():
    from engine.asset_archives import asset_bytes, prepare_asset_archives, user_pack_entries, user_packs
    prepare_asset_archives(str(ROOT))
    assert 'sounds_1970s.fiopak' in user_packs()
    with zipfile.ZipFile(SOUND_PACK) as pack:
        entries, skipped = user_pack_entries(pack)
        assert pack.testzip() is None
    assert skipped == 0 and len(entries) >= 12
    for name, _info in entries:
        assert name.startswith('assets/sounds/1970s/') and name.endswith('.wav')
        assert asset_bytes(str(ROOT / name)) is not None


def test_the_speaker_model_pack_loads():
    from engine.asset_archives import prepare_asset_archives, user_packs
    from engine.obj_loader import OBJLoader, _read_text
    prepare_asset_archives(str(ROOT))
    assert 'models_1970s_sounds.fiopak' in user_packs()
    placer = _load('office_1970s_speakers')
    for model in (placer.PA_MODEL, placer.HIFI_MODEL):
        path = str(ROOT / model)
        loader = OBJLoader()
        assert loader.load_text(_read_text(path), path) and loader.vertices, model


def test_the_set_is_small():
    assert SOUND_PACK.stat().st_size < 3.2 * 1024 * 1024


def test_every_loop_is_seamless():
    with zipfile.ZipFile(SOUND_PACK) as pack:
        for name in pack.namelist():
            x = _samples(pack.read(name))
            assert len(x) > 22050, name
            step = np.abs(np.diff(x))
            # The join is no bigger a step than the sound takes anyway,
            # and the first and last samples are both near silence.
            assert abs(int(x[0]) - int(x[-1])) <= max(64, int(np.percentile(step, 50))), name
            assert abs(int(x[0])) <= 64 and abs(int(x[-1])) <= 64, name
            assert np.abs(x).max() <= 0.6 * 32767, name             # soft, nothing harsh


def test_every_speaker_sound_exists(shipped):
    from engine.asset_archives import asset_exists, prepare_asset_archives
    from engine.speaker_audio import speaker_sound_path
    prepare_asset_archives(str(ROOT))
    speakers = _speakers(shipped)
    assert speakers
    for t in speakers:
        rel = speaker_sound_path(t['properties']['sound_file'])
        assert rel is not None, t['properties']['name']
        assert asset_exists(str(ROOT / rel)), rel


def test_the_speakers_are_capped_and_switched_by_their_zones(shipped, placer):
    speakers = [t for t in _speakers(shipped) if t['properties']['name'].startswith(placer.PREFIX)]
    assert 20 <= len(speakers) <= placer.MAX_SPEAKERS
    ids = {t['properties']['id'] for t in speakers}
    zones = [b for b in shipped['brushes'] if b.get('name', '').startswith(placer.PREFIX)]
    assert len(zones) == len(speakers)
    for t in speakers:
        props = t['properties']
        assert props['looping'] and not props['play_on_start']
        assert 0.0 < props['volume'] <= 0.3 and 0.0 < props['radius'] <= 600.0
    for b in zones:
        assert b['is_trigger'] and b['trigger_type'] == 'Multiple'
        links = {(c['output'], c['input']) for c in b['io_connections']}
        assert links == {('OnStartTouch', 'PlaySound'), ('OnEndTouch', 'StopSound')}
        assert all(c['target_id'] in ids for c in b['io_connections'])
    # Every speaker's zone holds everywhere it can be heard on its storey.
    by_id = {t['properties']['id']: t for t in speakers}
    for b in zones:
        sp = by_id[b['io_connections'][0]['target_id']]
        r = sp['properties']['radius']
        for i in (0, 2):
            assert b['pos'][i] - b['size'][i] / 2 <= sp['pos'][i] - r
            assert b['pos'][i] + b['size'][i] / 2 >= sp['pos'][i] + r


def test_no_spot_hears_more_loops_than_the_mixer_has_channels(shipped, placer):
    zones = [b for b in shipped['brushes'] if b.get('name', '').startswith(placer.PREFIX)]
    boxes = [([b['pos'][i] - b['size'][i] / 2 for i in range(3)],
              [b['pos'][i] + b['size'][i] / 2 for i in range(3)]) for b in zones]
    others = [t for t in _speakers(shipped) if t['properties'].get('looping')
              and t['properties'].get('play_on_start')]
    worst, _mean, _where = placer._concurrency(boxes, placer.rooms(shipped))
    assert worst + len(others) <= placer.MAX_CONCURRENT


def test_no_sound_suggests_people(shipped):
    for t in _speakers(shipped):
        name = t['properties']['sound_file'].lower()
        assert not any(w in name for w in ('typ', 'phone', 'ring', 'murmur', 'voice', 'keyboard')), name


def test_the_visible_speakers_are_placed(shipped, placer):
    models = [t['properties'].get('model_path') for t in shipped['things'] if t['type'] == 'prop']
    assert models.count(placer.PA_MODEL) >= 6
    assert models.count(placer.HIFI_MODEL) == 2


def test_add_places_from_any_layout(placer):
    """A made-up building: one room with tubes, a clock and a radio."""
    def prop(name, model, pos, yaw=0.0):
        return {'type': 'prop', 'pos': pos, 'properties': {
            'name': name, 'model_path': 'assets/models/1970s/%s.obj' % model, 'rotation': [0, yaw, 0]}}
    data = {'brushes': [
        {'name': 'Rooms/Hall_Floor', 'pos': [0, 8, 0], 'size': [1200, 16, 800]},
        {'name': 'Rooms/Hall_Ceiling', 'pos': [0, 208, 0], 'size': [1200, 16, 800]},
        {'name': 'Rooms/Corridor_Floor', 'pos': [0, 8, 600], 'size': [1200, 16, 120]}],
        'things': [prop('T1', 'Fluorescent_Wrap_70s', [-100, 199, 0]),
                   prop('T2', 'Fluorescent_Wrap_70s', [100, 199, 0]),
                   prop('Clock', 'Wall_Clock_70s', [0, 120, -390]),
                   prop('Radio', 'breakroom/Radio_70s', [300, 50, 200]),
                   prop('Rack', 'breakroom/Record_Rack_70s', [0, 16, 380], 180.0)]}
    summary = placer.add(data)
    kinds = summary['kinds']
    assert kinds.get('hum') == 1 and kinds.get('clock') == 1 and kinds.get('radio') == 1
    assert summary['visible'] >= 3                     # PA grilles and the hi-fi pair
    assert placer.add(data)['speakers'] == 0           # adding twice adds nothing
