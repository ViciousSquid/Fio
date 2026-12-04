"""A barrel exploding does work bounded by what it adds, not by the world.

An explosion puts a fire, a fireball and its debris into the running world and
later takes them out again. Each of those used to rebuild everything:

* the logic's entity indexes (``LogicWorld.build_entity_caches``), a pass over
  every brush and thing, once per debris piece;
* every model's collision proxy, mesh bounds included
  (``LogicCollision.sync_bodies``), two or three times;
* the render side's entity table, which reconciled every row of the world.

On a map of 3,000 props that was over half a second for one barrel. Now only
the things that came or went are indexed, given collision and resolved. These
count that work (see test_hot_path_integrity.py); what the player sees is held
by tests/e2e/test_explosive_barrels.py and tests/e2e/test_barrel_wrecks.py.
"""
import time

import pytest

pytest.importorskip("PyQt5")

from editor.things import PlayerStart                                  # noqa: E402
from engine.prop_entity import Prop                                    # noqa: E402
from engine import entity_table as etm                                 # noqa: E402
from engine.entity_table import EntityTable                            # noqa: E402
from tests.helpers.table_oracle import CLOCK_COLUMNS, diff_columns     # noqa: E402
from tests.helpers.worlds import level_data, make_thing, room          # noqa: E402

pytestmark = [pytest.mark.perf, pytest.mark.qt]

TICK = 1.0 / 60.0
PROPS = 300
DEBRIS = 8


@pytest.fixture
def clock(monkeypatch):
    import engine.entity_table as et
    now = [et._CLOCK_ORIGIN + 1000.0]
    monkeypatch.setattr(time, "perf_counter", lambda: now[0])
    return now


def _step(session, ticks=1):
    for _ in range(ticks):
        session.clock[0] += TICK
        session.step(1)


@pytest.fixture
def session(fio_session, clock):
    things = [make_thing(PlayerStart, "spawn", (500.0, 40.0, 500.0))]
    for i in range(PROPS):
        things.append(make_thing(Prop, f"p{i}", ((i % 20) * 40.0 - 400.0, 0.0,
                                                 (i // 20) * 40.0 - 400.0),
                                 model_path="Oil_Drum.obj"))
    things.append(make_thing(Prop, "barrel", (0.0, 0.0, 600.0), model_path="Oil_Drum.obj",
                             explosive=True, explosive_health=20, wreck="pieces",
                             debris=DEBRIS, debris_time=1.0, scorch=False,
                             impact_damage=False, burn_time=0.0))
    session = fio_session(level_data(brushes=room(size=1600.0), things=things)).start_play()
    session.clock = clock
    _step(session, 3)
    return session


def _count(monkeypatch, owner, name):
    calls = []
    real = getattr(owner, name)

    def counted(*args, **kwargs):
        calls.append(1)
        return real(*args, **kwargs)

    monkeypatch.setattr(owner, name, counted)
    return calls


def test_an_explosion_never_rebuilds_the_world(session, monkeypatch):
    logic = session.logic
    rebuilds = _count(monkeypatch, logic.world_runtime, "build_entity_caches")
    full_syncs = _count(monkeypatch, logic.collision_runtime, "sync_bodies")
    built = []
    real_build = logic.collision_runtime.build_model_collision_brushes

    def counted_build(things=None):
        built.append(len(logic.editor_state.things) if things is None else len(list(things)))
        return real_build(things)

    monkeypatch.setattr(logic.collision_runtime, "build_model_collision_brushes", counted_build)

    barrel = next(t for t in session.state.things if t.properties.get("name") == "barrel")
    logic.explosion_runtime.explode_prop(barrel)
    _step(session)
    debris = [piece for piece, _when in logic.explosion_runtime.debris]
    assert len(debris) == DEBRIS
    physics = logic.session_runtime.physics_world
    assert all(physics.get_body(piece) is not None for piece in debris)

    # The debris is cleared again.
    session.clock[0] += 60.0
    _step(session, 2)
    assert not logic.explosion_runtime.debris
    assert not any(piece in session.state.things for piece in debris)
    assert all(physics.get_body(piece) is None for piece in debris)

    assert rebuilds == []
    assert full_syncs == []
    # Collision proxies were built for the barrel and its debris only.
    assert sum(built) <= DEBRIS + 2


#: Effect columns a live table takes from the shared EffectStore. A table
#: built from scratch has no store, so they can only match on a live one.
STORE_COLUMNS = {"effect_store_index", "effect_spawn_time", "effect_phase",
                 "effect_active"}


def _matches_a_fresh_build(frame):
    fresh = EntityTable()
    fresh.sync(list(frame.entity_table.things))
    return diff_columns(frame.entity_table, fresh, etm._COLUMNS,
                        CLOCK_COLUMNS | STORE_COLUMNS)


def test_the_entity_table_resolves_only_the_new_rows(session):
    logic = session.logic
    game_state = session.game_state
    tables = (game_state._read_state.entity_table, game_state._write_state.entity_table)
    before = [table.full_reconciles for table in tables]

    barrel = next(t for t in session.state.things if t.properties.get("name") == "barrel")
    logic.explosion_runtime.explode_prop(barrel)
    for tick in range(2):           # both tables of the double buffer
        _step(session)
        with session.render_state() as frame:
            table = frame.entity_table
            assert table.count == len(session.state.things)
            # The fireball, the debris and the drums the blast pushed, not
            # the world's 300 props.
            assert table.rows_read < PROPS // 6
            if tick == 0:
                # Later frames are a tick behind debris still in flight, so
                # positions are compared only before anything has moved.
                assert _matches_a_fresh_build(frame) == []
    session.clock[0] += 60.0
    for _ in range(2):
        _step(session)
        with session.render_state() as frame:
            assert frame.entity_table.count == len(session.state.things)
            assert frame.entity_table.rows_read < PROPS // 6
            assert _matches_a_fresh_build(frame) == []
    # Every change was resolved as an edit at the end of the table.
    assert [table.full_reconciles for table in tables] == before
