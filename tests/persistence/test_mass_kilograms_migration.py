"""Masses are kilograms in maps and saves. One written before has no
``mass_unit`` marker: its masses are the old unit (the standard body weighed
1) and are multiplied by 20 as it is read -- once, however often it is read.
Saved again, it carries the marker."""

import copy
import json

import pytest

from engine import savegame
from engine.physics.rules import LEGACY_MASS_TO_KG
from engine.prop_entity import (MASS_UNIT_KEY, MASS_UNIT_KG, masses_are_kg,
                                migrate_legacy_mass, prop_physics)


def _crate_record(mass, ident="crate-1"):
    record = prop_physics(pos=[0.0, 0.0, 0.0],
                          properties={"name": "crate", "id": ident, "mass": mass}).to_dict()
    return json.loads(json.dumps(record))


def _map(mass, marked):
    level = {"version": 5, "brushes": [], "things": [_crate_record(mass)]}
    if marked:
        level[MASS_UNIT_KEY] = MASS_UNIT_KG
    return level


def _state():
    pytest.importorskip("PyQt5")
    from editor.editor_state import EditorState
    return EditorState()


def _mass(state):
    return next(t for t in state.things if t.properties.get("name") == "crate").properties["mass"]


def test_the_factor_is_the_standard_bodys_weight():
    assert LEGACY_MASS_TO_KG == 20.0
    assert MASS_UNIT_KEY == "mass_unit" and MASS_UNIT_KG == "kg"


def test_an_old_map_s_prop_mass_2_loads_as_40_kg():
    old = _map(2.0, marked=False)
    untouched = copy.deepcopy(old)
    state = _state()
    state.load_from_data(old)
    assert _mass(state) == pytest.approx(40.0)
    assert old == untouched                         # the document is not changed


def test_a_map_with_the_marker_keeps_its_kilograms():
    state = _state()
    state.load_from_data(_map(40.0, marked=True))
    assert _mass(state) == pytest.approx(40.0)


def test_loading_twice_never_multiplies_twice():
    old = _map(2.0, marked=False)
    state = _state()
    state.load_from_data(old)
    state.load_from_data(old)                       # the same document again
    assert _mass(state) == pytest.approx(40.0)
    # Saved and loaded again: marked, so left as it is.
    saved = json.loads(json.dumps(state.get_level_data()))
    again = _state()
    again.load_from_data(saved)
    again.load_from_data(saved)
    assert _mass(again) == pytest.approx(40.0)


def test_a_save_load_round_trip_keeps_40_kg_and_writes_the_marker(tmp_path):
    state = _state()
    state.load_from_data(_map(2.0, marked=False))
    saved = state.get_level_data()
    assert saved[MASS_UNIT_KEY] == MASS_UNIT_KG and masses_are_kg(saved)
    path = tmp_path / "map.json"
    path.write_text(json.dumps(saved), encoding="utf-8")
    loaded = json.loads(path.read_text(encoding="utf-8"))
    crate = next(t for t in loaded["things"] if t["properties"].get("name") == "crate")
    assert crate["properties"]["mass"] == pytest.approx(40.0)
    again = _state()
    again.load_from_data(loaded)
    assert _mass(again) == pytest.approx(40.0)
    assert again.get_level_data()[MASS_UNIT_KEY] == MASS_UNIT_KG


def test_a_thing_without_a_stored_mass_takes_the_kilogram_default():
    record = _crate_record(1.0)
    del record["properties"]["mass"]
    state = _state()
    state.load_from_data({"version": 5, "brushes": [], "things": [record]})
    assert _mass(state) == pytest.approx(20.0)


def test_only_numbers_are_migrated():
    for value in ("heavy", None, True, float("nan")):
        props = {"mass": value}
        assert not migrate_legacy_mass(props)
        assert props["mass"] is value or (value != value and props["mass"] != props["mass"])
    assert not migrate_legacy_mass({})
    props = {"mass": "1.5"}
    assert migrate_legacy_mass(props) and props["mass"] == pytest.approx(30.0)


# -- saves --------------------------------------------------------------------

def _old_save():
    """A save written before kilograms: full level, delta and Big World cells."""
    return {
        "fio_savegame": True,
        "save_version": 3,
        "save_mode": "both",
        "map": "m.json",
        "level": {"version": 5, "brushes": [], "things": [_crate_record(2.0)]},
        "delta": {"level": {"brushes": [], "things": [_crate_record(3.0, "crate-2")]}},
        "cell_deltas": {"0_0": {"brushes": [], "things": [_crate_record(0.5, "crate-3")]}},
        "player": None, "player2": None, "runtime": {},
    }


def _masses(data):
    return [data["level"]["things"][0]["properties"]["mass"],
            data["delta"]["level"]["things"][0]["properties"]["mass"],
            data["cell_deltas"]["0_0"]["things"][0]["properties"]["mass"]]


def test_an_old_save_s_masses_become_kilograms_once():
    data = _old_save()
    savegame.migrate_masses(data)
    assert _masses(data) == pytest.approx([40.0, 60.0, 10.0])
    assert data[MASS_UNIT_KEY] == MASS_UNIT_KG
    assert data["level"][MASS_UNIT_KEY] == MASS_UNIT_KG
    savegame.migrate_masses(data)                   # again: nothing changes
    assert _masses(data) == pytest.approx([40.0, 60.0, 10.0])


def test_a_save_with_the_marker_is_left_as_it_is():
    data = _old_save()
    data[MASS_UNIT_KEY] = MASS_UNIT_KG
    savegame.migrate_masses(data)
    assert _masses(data) == pytest.approx([2.0, 3.0, 0.5])


def test_reading_an_old_save_file_gives_kilograms_and_reading_twice_does_not_double(tmp_path):
    path = tmp_path / "old.fiosave"
    path.write_text(json.dumps(_old_save()), encoding="utf-8")
    first = savegame.read(str(path))
    second = savegame.read(str(path))
    assert _masses(first) == _masses(second) == pytest.approx([40.0, 60.0, 10.0])
    # Written back (as a new build writes it), it is read as kilograms.
    savegame.write(str(path), first)
    assert _masses(savegame.read(str(path))) == pytest.approx([40.0, 60.0, 10.0])


def test_restoring_an_in_memory_old_save_migrates_it_first():
    data = _old_save()
    with pytest.raises(Exception):
        savegame.restore_auto(None, data)           # no live session to restore onto
    assert _masses(data) == pytest.approx([40.0, 60.0, 10.0])


def test_a_streamed_big_world_s_masses_are_migrated_resident_or_not():
    """Every record of an old streamed world is brought to kilograms, the far
    cells' included, so the next save writes kilograms throughout."""
    pytest.importorskip("plugins.bigworld.editor_streaming")
    near, far = _crate_record(2.0, "near-crate"), _crate_record(0.5, "far-crate")
    near["pos"], far["pos"] = [0.0, 0.0, 0.0], [8192.0, 0.0, 0.0]
    level = {
        "version": 5,
        "brushes": [],
        "things": [
            {"type": "bigworldsettings", "pos": [0, 0, 0], "properties": {
                "id": "settings", "type": "bigworldsettings", "activation_radius": 512,
                "deactivation_radius": 768}},
            {"type": "playerstart", "pos": [0, 40, 0], "properties": {"id": "start"}},
            near, far,
        ],
    }
    untouched = copy.deepcopy(level)
    state = _state()
    state.load_from_data(level, stream_editor=True)
    state.load_from_data(level, stream_editor=True)            # twice
    assert state.editor_stream is not None
    live = {t.properties["id"]: t for t in state.things}
    assert "far-crate" not in live                              # not resident
    assert live["near-crate"].properties["mass"] == pytest.approx(40.0)
    saved = state.get_level_data()
    masses = {t["properties"]["id"]: t["properties"].get("mass") for t in saved["things"]}
    assert masses["near-crate"] == pytest.approx(40.0)
    assert masses["far-crate"] == pytest.approx(10.0)
    assert saved[MASS_UNIT_KEY] == MASS_UNIT_KG
    assert level == untouched
