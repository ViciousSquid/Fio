"""Every model in a Fio world is a Prop.

There is no separate ``Model`` entity. A model placed from the Asset Browser
or the 2D view is a Prop with ``render_mode='model'`` and a Prop's defaults
(neither solid nor carryable); a map written when the ``model`` type still
existed loads its models as Props that keep what they were -- solid scenery
the player does not pick up.
"""

import json
import os

import pytest

pytest.importorskip("PyQt5", reason="Qt is not available in this environment")

from editor.things import ENTITY_CATEGORIES, ENTITY_TYPES, Prop, Thing  # noqa: E402

pytestmark = pytest.mark.qt

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
DRUM = "assets/models/Oil_Drum.obj"


def _legacy_record(**props):
    return {"type": "model", "pos": [1, 2, 3],
            "properties": {"type": "model", "name": "drum",
                           "model_path": DRUM, **props}}


def test_there_is_no_model_entity_type():
    assert "Model" not in ENTITY_TYPES
    assert all("Model" not in names for names in ENTITY_CATEGORIES.values())


def test_a_legacy_model_record_loads_as_a_solid_scenery_prop():
    thing = Thing.from_dict(_legacy_record())
    assert type(thing) is Prop
    props = thing.properties
    assert props["type"] == "prop"
    assert props["render_mode"] == "model"
    assert props["model_path"] == DRUM
    # What the Model entity was: it collided, and it was not carryable.
    assert props["no_collision"] is False
    assert "carry_enabled" not in props          # scenery has no carry setting
    assert thing.pos == [1, 2, 3]
    # And it saves as a Prop.
    assert thing.to_dict()["type"] == "prop"


def test_a_legacy_record_keeps_what_it_authored():
    thing = Thing.from_dict(_legacy_record(no_collision=True,
                                           scale=[2, 2, 2]))
    assert thing.properties["no_collision"] is True
    assert thing.properties["scale"] == [2, 2, 2]


def test_the_player_tier_reads_a_legacy_model_as_the_same_prop():
    """Without PyQt5 (the standalone player) the fallback base resolves it too."""
    import subprocess
    import sys

    code = (
        "import sys\n"
        "class Block:\n"
        "    def find_spec(self, name, path=None, target=None):\n"
        "        if name.split('.')[0] in ('PyQt5', 'OpenGL'):\n"
        "            raise ModuleNotFoundError(name)\n"
        "sys.meta_path.insert(0, Block())\n"
        "import plugins.entitybase as eb\n"
        "from engine.prop_entity import Prop, EDITOR_TIER\n"
        "t = eb.Thing.from_dict({'type': 'model', 'pos': [0, 0, 0],"
        " 'properties': {'type': 'model', 'model_path': 'm.obj'}})\n"
        "print(EDITOR_TIER, type(t) is Prop, t.properties['render_mode'],"
        " t.properties.get('carry_enabled'), t.properties['no_collision'])"
    )
    result = subprocess.run([sys.executable, "-c", code], cwd=ROOT,
                            capture_output=True, text=True, timeout=120)
    assert result.returncode == 0, result.stderr[-2000:]
    assert result.stdout.strip().splitlines()[-1] == \
        "False True model None False"


# The legacy ``model`` record DevTest.json shipped with before it was re-saved
# for 3.6.0.0. Kept verbatim so the migration it went through stays pinned.
DEVTEST_LEGACY_TREE = {
    "type": "model", "pos": [-64.0, -16.0, -64.0],
    "properties": {"type": "model", "name": "LowPoly_Tree_v1",
                   "model_path": "assets/models/LowPoly_Tree_v1.obj",
                   "rotation": [0.0, 0, 0], "scale": [1, 1, 1],
                   "id": "58eae7f7-9a62-413b-b422-b30f802b282f",
                   "io_enabled": True, "collision_shape": "auto",
                   "no_collision": True},
    "io_connections": [],
}


def _shipped_maps():
    folder = os.path.join(ROOT, "maps")
    return sorted(n for n in os.listdir(folder) if n.endswith(".json"))


@pytest.mark.parametrize("name", _shipped_maps())
def test_shipped_maps_load_their_models_as_props(name):
    """Any legacy model record still in a shipped map loads as a Prop."""
    with open(os.path.join(ROOT, "maps", name), encoding="utf-8") as handle:
        data = json.load(handle)
    legacy = [t for t in data.get("things", [])
              if str(t.get("type", "")).lower() == "model"]
    for record in legacy:
        thing = Thing.from_dict(record)
        assert type(thing) is Prop
        assert thing.properties["render_mode"] == "model"
        assert thing.properties["model_path"] == \
            record["properties"].get("model_path")


def test_devtest_legacy_model_migrated_to_the_prop_it_now_ships_as():
    """DevTest's old tree loads as the Prop the re-saved map now stores."""
    with open(os.path.join(ROOT, "maps", "DevTest.json"),
              encoding="utf-8") as handle:
        data = json.load(handle)
    tree_id = DEVTEST_LEGACY_TREE["properties"]["id"]
    shipped = next(t for t in data["things"]
                   if t.get("properties", {}).get("id") == tree_id)
    assert shipped["type"] == "prop"

    thing = Thing.from_dict(DEVTEST_LEGACY_TREE)
    assert type(thing) is Prop
    assert thing.pos == shipped["pos"]
    for key in ("type", "render_mode", "model_path", "name", "no_collision"):
        assert thing.properties[key] == shipped["properties"][key], key
    assert "carry_enabled" not in thing.properties


def test_the_asset_browser_places_a_model_as_a_prop(main_window):
    host = main_window
    host.add_model_to_scene(os.path.join(ROOT, DRUM),
                            [0, 90, 0], [1, 1, 1])
    assert len(host.state.things) == 1
    prop = host.state.things[0]
    assert type(prop) is Prop
    assert prop.properties["render_mode"] == "model"
    assert prop.properties["model_path"] == DRUM
    assert prop.properties["rotation"] == [0, 90, 0]
    assert prop.properties["name"] == "Oil_Drum"
    # A placed model is solid scenery: Solid on, and no physics at all.
    assert prop.properties["no_collision"] is False
    for key in ("physics_enabled", "gravity", "carry_enabled", "mass"):
        assert key not in prop.properties, key


def test_the_asset_browser_places_a_model_ahead_of_the_camera(main_window):
    """Not at the world origin: on the floor just ahead of where the user is."""
    host = main_window
    host.state.brushes.append({'pos': [0, -32, 0], 'size': [8192, 64, 8192],
                               'id': 'floor'})
    host.view_3d.set_editor_camera((640.0, 200.0, -320.0), yaw=0.0, pitch=-10.0)
    host.add_model_to_scene(os.path.join(ROOT, DRUM), [0, 0, 0], [1, 1, 1])
    prop = host.state.things[-1]
    from editor.placement import PLACE_AHEAD
    assert abs(prop.pos[0] - (640.0 + PLACE_AHEAD)) <= host.view_3d.grid_size
    assert abs(prop.pos[2] - (-320.0)) <= host.view_3d.grid_size
    assert prop.pos[1] == 0.0           # set down on the floor's top


def test_prop_for_model_is_the_one_model_factory():
    prop = Prop.for_model("assets\\models\\x.obj", pos=(4, 5, 6))
    assert prop.properties["model_path"] == "assets/models/x.obj"
    assert prop.pos == [4, 5, 6]
    assert prop.properties["render_mode"] == "model"


def test_resetting_collection_restores_the_authored_carry_setting():
    """Starting play used to force every Prop carryable, scenery included."""
    scenery = Prop.for_model(DRUM)
    scenery.reset_collection()
    assert "carry_enabled" not in scenery.properties     # scenery has none

    collected = Prop(properties={"collect_enabled": True,
                                 "collect_collected": True,
                                 "carry_enabled": True})
    assert collected.properties["carry_enabled"] is False
    collected.reset_collection()
    assert collected.properties["collect_collected"] is False
    assert collected.properties["carry_enabled"] is True


def test_io_written_against_a_model_still_shows_and_hides_it():
    """A Model's Enable/Disable hid and showed it; a Prop's do not, so the
    connections are re-aimed at Show/Hide when the old map loads."""
    from editor.editor_state import EditorState
    from editor.io_system import get_connections

    data = {
        "brushes": [],
        "things": [
            _legacy_record(id="drum-id"),
            {"type": "logic_relay", "pos": [0, 0, 0],
             "properties": {"type": "logic_relay", "name": "relay"},
             "io_connections": [
                 {"output": "OnTrigger", "target": "drum",
                  "target_id": "drum-id", "input": "Disable"},
                 {"output": "OnTrigger", "target": "drum", "input": "Enable"},
                 {"output": "OnTrigger", "target": "drum",
                  "input": "SetSkin", "parameter": "2"},
             ]},
        ],
    }
    state = EditorState()
    state.load_from_data(data, save_undo=False)
    relay = next(t for t in state.things if t.properties["name"] == "relay")
    inputs = [c.input_name for c in get_connections(relay)]
    assert inputs == ["Hide", "Show", "SetSkin"]
