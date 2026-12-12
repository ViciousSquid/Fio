"""Stage 0: every shipped map's brushes behave exactly as recorded.

``tests/helpers/brush_semantics`` states what a brush dict means today --
its encoding, the faces the renderer draws (world-space polygon and
resolved material), the bound the bound-readers use -- and what its two
readings disagree on. ``semantics_snapshot.json`` records that for every
shipped map in ``maps/``: a digest of the drawn faces and bounds, and the
exact inventory of inconsistencies per brush. Generated integration-test
worlds are not shipped maps and are created under pytest's temporary
directory by their generator tools.

The unified brush model (``docs/brush-model-proposal.md``) changes how
brushes are stored, not what they draw. A stage that changes the meaning of
a shipped map must say so: it regenerates the snapshot in the same commit
(``python tools/brush_semantics_snapshot.py --write``) and names the change.
Nothing here is GL: it runs in the headless tier.
"""

import copy
import json

import numpy as np
import pytest

from tests.helpers import brush_semantics as bs
from tests.helpers.paths import REPO_ROOT, repo_path

with open(repo_path('tests', 'brush_model', 'semantics_snapshot.json')) as _handle:
    RECORDED = json.load(_handle)

MAPS = bs.shipped_maps(REPO_ROOT)

#: The two _SHOWCASE brushes whose authored per-tag scale Stage 1 draws.
SHOWCASE_QUARTER = '5b10b49b-9b6c-45d9-91ee-0b6f06970590'
SHOWCASE_TEN_BY_EIGHT = '8c04e483-4d44-4217-a03d-32844a727043'

REGENERATE = ("if this change is deliberate, regenerate with "
              "`python tools/brush_semantics_snapshot.py --write` and name it "
              "in docs/brush-model-proposal.md")


def test_every_shipped_map_is_recorded():
    assert sorted(MAPS) == sorted(RECORDED), REGENERATE


@pytest.mark.parametrize("name", sorted(RECORDED))
def test_a_shipped_map_draws_what_was_recorded(name):
    recorded = RECORDED[name]
    current = bs.map_snapshot(MAPS[name])
    assert current['encodings'] == recorded['encodings'], REGENERATE
    assert current['inconsistencies'] == recorded['inconsistencies'], REGENERATE
    if recorded['digest'] is not None:
        assert current['digest'] == recorded['digest'], (
            "%s: the drawn faces, materials or bounds changed; %s"
            % (name, REGENERATE))


def test_the_recorded_inventory_is_the_known_one():
    """The inventory in words, so a reader need not decode the fixture.

    * Bounds: two legacy convex brushes whose ``pos``/``size`` copies
      differ from their planes' AABB by more than float noise -- 4.85e-5
      in ``Angled_Brush_Test`` and 128 units in ``Topdown_example``.
      ``Terrain_Test_small`` is now version 5 and has canonical bounds.
    * Material (Stage 1): two convex brushes in ``_SHOWCASE`` whose authored
      per-tag ``uv_scale`` -- what the Surface Inspector showed -- is not on
      their planes. By the precedence rule it is their one record and is now
      drawn: 0.25 on four faces of one brush, 10 x 8 on six faces of the
      other. (Two more carry a per-tag scale of 1.0, which draws as their
      planes' missing scale did: no change.)
    * Runtime keys: three maps save a mover's ``original_pos``. The rotating
      mover in ``dLight2_Test`` deliberately also saves ``rotation_yaw``;
      this is required runtime state, not accidental snapshot drift.
      ``MonsterTest`` and ``Simple_Map_Test_Extended``
      were re-saved as version 5 for 3.6.0.0 and no longer carry it, nor
      does ``button_test`` (rebuilt by tools/make_button_test_map.py).
    """
    kinds = {}
    for name, entry in RECORDED.items():
        for found in entry['inconsistencies'].values():
            for kind in found:
                kinds.setdefault(kind, set()).add(name)
    assert kinds == {
        'bound_drift': {'Angled_Brush_Test.json', 'Topdown_example.json'},
        'runtime_keys': {'Key_Test.json', 'dLight2_Test.json', 'dLight_Test.json'},
    }
    assert RECORDED['_SHOWCASE.json']['inconsistencies'] == {}
    # The rotating mover's yaw is deliberate runtime state and must remain
    # part of the dLight2 baseline alongside its original position.
    assert RECORDED['dLight2_Test.json']['inconsistencies'] == {
        'ed4058d9-bf5e-4d23-8802-dbeb919b451a': {
            'runtime_keys': ['original_pos', 'rotation_yaw'],
        },
    }
    drifts = sorted(f['bound_drift'] for e in RECORDED.values()
                    for f in e['inconsistencies'].values() if 'bound_drift' in f)
    assert drifts == [4.85e-05, 128.0]



def test_version5_showcase_uses_local_canonical_convex_records():
    """Version 5 stores convex planes locally and keeps one record per face."""
    brushes = MAPS['_SHOWCASE.json']
    assert len(brushes) == 105
    encodings = {}
    for brush in brushes:
        kind = bs.encoding(brush)
        encodings[kind] = encodings.get(kind, 0) + 1
        if kind != 'convex':
            continue
        assert not brush.get(bs.WORLD_PLANES)
        tags = {plane.get('face') for plane in brush['geometry']['planes']
                if plane.get('face')}
        for key, _field in bs.TAG_FIELDS:
            assert not tags & set(brush.get(key) or {}), (brush['id'], key)
        assert not any(brush.get(key) is not None for key in bs.RUNTIME_KEYS)
        assert bs.inconsistencies(brush).get('bound_drift', 0.0) <= bs.DRIFT_NOISE
        local_centre, local_size = bs.local_rest(brush)
        assert np.allclose(local_centre, (0.0, 0.0, 0.0), atol=1e-8), brush['id']
        assert np.allclose(local_size, brush['size'], atol=1e-9), brush['id']
    assert encodings == {'box': 78, 'convex': 27}

def test_the_digest_sees_a_visible_change_and_not_float_noise():
    """The oracle's own resolution: 1e-3 of a unit is a change, 1e-9 is not."""
    brushes = copy.deepcopy(MAPS['_SHOWCASE.json'])
    base = bs.digest(brushes)
    box = next(b for b in brushes if bs.encoding(b) == 'box')
    box['pos'] = [box['pos'][0] + 1e-9] + list(box['pos'][1:])
    assert bs.digest(brushes) == base
    box['pos'] = [box['pos'][0] + 1e-3] + list(box['pos'][1:])
    assert bs.digest(brushes) != base
    box['pos'] = [box['pos'][0] - 1e-3] + list(box['pos'][1:])
    textures = box.setdefault('textures', {})
    textures['top'] = 'Dev/elsewhere.jpg'
    assert bs.digest(brushes) != base
