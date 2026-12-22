"""Emit what Big World does with entities that come and go during Play, for
fio-diff's ``streaming_spawns`` test.

    PYTHONHASHSEED=0 QT_QPA_PLATFORM=offscreen \
        python fio-rs/diff/python/emit_streaming_spawn_fixtures.py

The oracle is a real ``BigWorldSession`` (``sync_world`` on what is added and
removed, then ``tick``). The fixture (``diff/fixtures/streaming/spawned.json``):
the map, and per step what is added (records) and removed (ids), where the
player and others now stand, and every thing's streaming keys after it.
"""
import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))
OUT = os.path.normpath(os.path.join(HERE, '..', 'fixtures', 'streaming', 'spawned.json'))
sys.path.insert(0, REPO)
os.chdir(REPO)
os.environ.setdefault('QT_QPA_PLATFORM', 'offscreen')

from editor.editor_state import EditorState  # noqa: E402
from editor.things import Thing  # noqa: E402
from engine.logic_thread import LogicThread  # noqa: E402
from engine.player import Player  # noqa: E402
from engine.threaded_game_state import ThreadedGameState  # noqa: E402
from plugins.bigworld.runtime import BigWorldSession  # noqa: E402

KEYS = ('hidden', 'disabled', 'bw_active', '_sim_tier', '_bw_parked_hidden', '_bw_parked_disabled')


def rec(kind, uid, x, z, **props):
    return {'type': kind, 'pos': [float(x), 0.0, float(z)],
            'properties': {'type': kind, 'id': uid, 'name': uid, **props}}


def thing(r):
    return Thing(pos=list(r['pos']), properties=json.loads(json.dumps(r['properties'])))


START = [rec('bigworld', 'switch', 0, 0, activation_radius=1024.0, deactivation_radius=1152.0,
             sim_near_radius=512.0),
         rec('prop', 'near', 100, 100), rec('prop', 'mid', 900, 100), rec('prop', 'far', 5000, 0)]
BRUSHES = [{'id': 'slab', 'pos': [0.0, 0.0, 0.0], 'size': [64.0, 64.0, 64.0]},
           {'id': 'away', 'pos': [6000.0, 0.0, 0.0], 'size': [64.0, 64.0, 64.0]}]
STEPS = [
    # Beside the player, in a resident cell, in an empty cell in reach, far
    # away; a light that reaches a live cell, one that does not; a global.
    {'add': [rec('prop', 'a', 60, 60), rec('monster', 'b', 950, 120), rec('prop', 'c', -700, -700),
             rec('monster', 'd', 5100, 40, hidden=True), rec('light', 'e', 1500, 0, radius=600.0),
             rec('light', 'f', 5200, 0, radius=300.0), rec('logic_relay', 'g', 9000, 0),
             rec('prop', 'h', 7000, 700, disabled=True)]},
    {},
    {'remove': ['c', 'f', 'near']},
    # The far ones are brought in, the near ones parked.
    {'player': [5000.0, 0.0]},
    {'move': {'d': [6100.0, 0.0]}},
    {'player': [5600.0, 0.0], 'add': [rec('prop', 'i', 5600, 10), rec('prop', 'j', 0, 0)]},
    {'remove': ['d', 'g', 'e', 'j']},
    {'player': [0.0, 0.0]},
    {'player': [7000.0, 600.0]},
]

state = EditorState()
state.brushes = json.loads(json.dumps(BRUSHES))
state.things = [thing(r) for r in START]
logic = LogicThread(ThreadedGameState(), state)
if logic.player_runtime.player is None:
    logic.player_runtime.player = Player(0.0, 0.0)
logic.player_runtime.player.pos = [0.0, 0.0, 0.0]
logic.world_runtime.build_entity_caches()
session = BigWorldSession(logic, activation_radius=1024.0, deactivation_radius=1152.0,
                          sim_near_radius=512.0)
session.start()


def seen():
    return {t.properties['id']: {k: t.properties[k] for k in KEYS if k in t.properties}
            for t in state.things if t.properties['id'] != 'switch'}


out = [{'keys': seen(), 'brushes': [bool(b.get('hidden')) for b in state.brushes]}]
for step in STEPS:
    added = [thing(r) for r in step.get('add', ())]
    gone = [t for t in state.things if t.properties['id'] in step.get('remove', ())]
    for t in state.things:
        at = step.get('move', {}).get(t.properties['id'])
        if at:
            t.pos = [at[0], 0.0, at[1]]
    state.things = [t for t in state.things if t not in gone] + added
    if 'player' in step:
        x, z = step['player']
        logic.player_runtime.player.pos = [x, 0.0, z]
    if added or gone:
        session.sync_world(added=added, removed=gone)
    session.tick()
    out.append({**step, 'keys': seen(), 'brushes': [bool(b.get('hidden')) for b in state.brushes]})

with open(OUT, 'w', encoding='utf-8') as f:
    json.dump({'brushes': BRUSHES, 'things': START, 'steps': out}, f, indent=1)
    f.write('\n')
print(OUT, os.path.getsize(OUT))
