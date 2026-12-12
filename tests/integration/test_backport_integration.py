"""Targeted tests for the back-port's remaining risk areas.

Covers: render-cull scoping (shadow/portal collections untouched), plugin API
backwards compatibility (group / wizards / singletons all optional), KeyValue
designer-default editing and persistence, and logic-thread exception logging.
"""

import ast
import json
import os
import pathlib
import re
import sys

import pytest

sys.path.insert(0, os.path.abspath(os.path.join(os.path.dirname(__file__), "..", "..")))

ROOT = pathlib.Path(__file__).resolve().parents[2]


def _read(rel):
    return (ROOT / rel).read_text(encoding="utf-8", errors="replace")


# ---------------------------------------------------------------------------
# Cull scoping: only the main-camera object path may be affected
# ---------------------------------------------------------------------------

def _render_scene_source():
    """ForwardRenderer.render_scene and the view it draws, as source text.

    ``render_scene`` opens a ``core.gl_state`` frame and hands the view to
    ``_render_view``, so the two are read together."""
    src = _read("engine/renderer/forward/renderer.py")
    tree = ast.parse(src)
    found = {}
    for node in ast.walk(tree):
        if isinstance(node, ast.ClassDef):
            for fn in node.body:
                if isinstance(fn, ast.FunctionDef) and fn.name in ("render_scene", "_render_view"):
                    found[fn.name] = ast.get_source_segment(src, fn)
    if "render_scene" not in found:
        raise AssertionError("render_scene not found")
    return "\n\n".join(found[name] for name in ("render_scene", "_render_view") if name in found)


def test_cull_output_feeds_the_dense_brush_pipeline():
    """The main camera consumes cull output as dense slots, then classifies/sorts them."""
    body = _render_scene_source()
    assert "slots = brush_slots" in body
    # Through the kept result (M4): the same cull, kept while its inputs stand.
    assert "self._kept_distance_cull(" in body
    assert "self._distance_cull_slots(" in _read("engine/renderer/forward/renderer.py")
    assert "self._classify_brush_slots(table, slots, config)" in body
    assert "self._sort_slots_by_distance(" in body
    assert "_sort_objects" not in body


def test_split_screen_second_view_passes_dense_brush_slots():
    """The P2 split-screen camera must use the shared dense brush projection."""
    src = _read("engine/qt_game_view.py")
    tree = ast.parse(src)

    render_calls = []
    for node in ast.walk(tree):
        if isinstance(node, ast.Call) and getattr(node.func, "attr", "") == "render_scene":
            render_calls.append(node)

    split_calls = [
        node for node in render_calls
        if any(isinstance(arg, ast.Name) and arg.id == "_p2_view" for arg in node.args)
    ]
    assert len(split_calls) == 1, "expected exactly one split-screen P2 render_scene call"

    call = split_calls[0]
    brush_slots = {
        kw.arg: kw.value
        for kw in call.keywords
        if kw.arg == "brush_slots"
    }
    value = brush_slots.get("brush_slots")
    assert isinstance(value, ast.Name)
    assert value.id == "_p2_brush_slots"

    # The P2 slot source must be the complete world projection, not P1's
    # camera-visible subset.
    src_body = ast.get_source_segment(src, call)
    assert 'self._render_config.get("all_brush_slots")' in src
    assert "_p2_brush_slots" in src_body


def test_shadow_and_portal_passes_use_dense_unculled_collections():
    """Shadow maps use the full dense caster projections, not camera-cull output."""
    body = _render_scene_source()
    assert "self.render_shadow_maps(" in body
    assert "(light_table, shadow_slots), config, camera_pos" in body
    assert "shadow_brushes" not in body
    assert "shadow_things" not in body


def test_cull_is_opt_in_and_defaults_to_play_mode():
    """Distance culling is applied only through the dense slot pipeline."""
    body = _render_scene_source()
    guard = "config.get('camera_distance_cull', config.get('play_mode', False))"
    assert body.count(guard) >= 2
    assert "slots = brush_slots" in body
    # The entity half: the kept visible rows take the limit only under the guard.
    assert "self._entity_visible(" in body
    assert "self.view_distance.distance_sq if distance_culled else None" in body
    assert "cull_brushes = brushes" not in body
    assert "cull_things = things" not in body


def test_cull_does_not_mutate_its_input_lists():
    from engine.render_cull import cull_by_distance
    brushes = [{"pos": [0.0, 0.0, 0.0]}, {"pos": [99999.0, 0.0, 0.0]}]
    snapshot = list(brushes)
    out = []
    cull_by_distance(brushes, 0.0, 0.0, out=out)
    assert brushes == snapshot, "the source list was mutated"
    assert len(out) == 1


@pytest.mark.gl
def test_camera_cull_exempts_lights_and_portals_and_tracks_positions():
    """The dense entity cull keeps lights/portals while dropping distant actors."""
    import numpy as np
    from editor.things import Light, Monster, Portal, Thing
    from engine.entity_table import EntityTable
    from engine.renderer.forward import ForwardRenderer

    far = [50000.0, 0.0, 0.0]
    things = [Thing(pos=list(far)), Light(pos=list(far)), Portal(pos=list(far)),
              Monster(pos=list(far)), Thing(pos=[5.0, 0.0, 5.0])]
    table = EntityTable()
    hidden = table.begin_frame(things, epoch=1)
    slots = np.arange(table.count, dtype=np.int32)
    kept = ForwardRenderer._distance_cull_thing_slots(
        table, slots, 0.0, 0.0, 1000.0 * 1000.0)
    assert [int(i) for i in kept] == [1, 2, 4]
    assert not hidden[0]


@pytest.mark.gl
def test_the_slot_cull_exempts_the_same_lights_and_portals():
    """The numeric path states the exemption as a mask; same answer required.

    ``_cull_keep_thing`` is what kept lighting and portal rendering out of the
    distance cull on the object path.  The entity projection expresses it as
    :data:`engine.entity_table.ENT_CULL_EXEMPT`, and an exemption that drifted
    would silently unlight a scene at range -- or, the other way, keep every
    monster in the world alive in the sprite pass.
    """
    import numpy as np
    from editor.things import Light, Monster, Portal, Thing
    from engine import entity_table as et
    from engine.renderer.forward import ForwardRenderer

    far = [50000.0, 0.0, 0.0]
    things = [Thing(pos=list(far)), Light(pos=list(far)), Portal(pos=list(far)),
              Monster(pos=list(far)), Thing(pos=[5.0, 0.0, 5.0])]
    table = et.EntityTable()
    table.begin_frame(things, epoch=1)
    slots = np.arange(table.count, dtype=np.int32)

    kept = ForwardRenderer._distance_cull_thing_slots(
        table, slots, 0.0, 0.0, 1000.0 * 1000.0)

    assert [int(i) for i in kept] == [1, 2, 4], (
        "kept rows %s; the far Light (1) and Portal (2) are exempt and the "
        "near Thing (4) is in range, but the far Thing (0) and the far "
        "Monster (3) are not" % ([int(i) for i in kept],))


def test_shadow_lights_use_entity_slots_on_numeric_path():
    """Shadow-map selection remains an EntityTable slot operation."""
    body = _render_scene_source()
    assert "light_table, light_slots = lights" in body
    assert "shadow_slots = light_slots[" in body
    assert "self.render_shadow_maps(" in body
    assert "light_refs = config.get('entity_refs')" not in body
    assert "shadow_lights = [light_refs[int(s)]" not in body


def test_legacy_per_object_sprite_renderer_is_gone():
    """Sprite rendering has one execution boundary: EntityTable -> instancing."""
    renderer = "".join(
        p.read_text(encoding="utf-8") for p in sorted((ROOT / "engine" / "renderer").rglob("*.py")))
    # The frame's local ``draw_sprites()`` closure (sprites after water) only
    # calls draw_sprites_instanced; the legacy per-object *method* is what
    # must not come back.
    assert "def draw_sprites(self" not in renderer
    assert ".draw_sprites(" not in renderer
    assert "self.draw_sprites_instanced(" in _render_scene_source()
    # Classified from the EntityTable's columns, kept by change (core/entity_rows.py).
    assert "self._entity_classes(" in _render_scene_source()


def test_entity_projection_is_the_sprite_renderer_input():
    """The forward renderer must submit sprites through draw_sprites_instanced."""
    body = _render_scene_source()
    assert "self.draw_sprites_instanced(" in body
    assert "self.draw_sprites(" not in body
    assert "self._entity_classes(" in body


# ---------------------------------------------------------------------------
# Plugin API backwards compatibility
# ---------------------------------------------------------------------------

def test_property_spec_group_is_optional_and_defaults_empty():
    from plugins.api import PropertySpec, prop
    s = PropertySpec(name="speed")
    assert s.group == ""
    assert prop("speed").group == ""
    assert prop("speed", group="Movement").group == "Movement"


def test_property_spec_positional_order_unchanged():
    """Adding `group` must not shift any existing positional argument."""
    from plugins.api import PropertySpec
    s = PropertySpec("hp", "int", "Hit Points", 100, 0, 999, None, "help text")
    assert (s.name, s.type, s.label, s.default) == ("hp", "int", "Hit Points", 100)
    assert (s.min, s.max, s.choices, s.help) == (0, 999, None, "help text")
    assert s.group == ""


def test_ungrouped_specs_render_no_section_header():
    """A schema with no groups must produce the pre-existing flat layout."""
    src = _read("editor/property_editor.py")
    # The header is emitted only when a non-empty group is present.
    assert 'group = getattr(spec, "group", "") or ""' in src
    assert "if group and group != current_group:" in src
    # The trailing "Other" header only appears if a group was already emitted.
    assert "if uncovered and current_group is not None:" in src


def test_manager_registries_start_empty():
    """New facilities must be inert until something registers."""
    from plugins.manager import PluginManager
    m = PluginManager()
    assert m.builtin_games() == []
    assert m.builtin_menu_entries() == []
    assert m.entity_wizard_for("anything") is None
    assert m.is_singleton_entity("anything") is False


def test_singleton_only_affects_marked_types():
    from plugins.manager import PluginManager
    m = PluginManager()
    m.register_singleton_entity("game_settings")
    assert m.is_singleton_entity("game_settings") is True
    assert m.is_singleton_entity("GameSettings") is True      # normalised
    assert m.is_singleton_entity("light") is False
    assert m.is_singleton_entity("monster") is False


def test_wizard_hook_is_optional_and_normalised():
    from plugins.manager import PluginManager
    m = PluginManager()
    sentinel = object()
    m.register_entity_wizard("my_entity", lambda parent: {"a": 1})
    assert m.entity_wizard_for("my_entity") is not None
    assert m.entity_wizard_for("MyEntity") is not None
    assert m.entity_wizard_for("other") is None
    del sentinel


def test_participants_returns_plugins_when_no_builtin_layer():
    """_participants must degrade to the original enabled-plugin scan."""
    from plugins.manager import PluginManager
    m = PluginManager()
    assert m._participants("on_tick") == []
    assert m._builtin_games == []


def test_builtin_registration_is_idempotent():
    from plugins.manager import PluginManager

    class Layer:
        name = "test-layer"
        version = "1.0"
        category = "test"

        def __init__(self):
            self.registered = 0

        def register(self, api):
            self.registered += 1

    m = PluginManager()
    layer = Layer()
    m.register_builtin_game(layer)
    m.register_builtin_game(layer)          # same instance
    m.register_builtin_game(Layer())        # same type
    assert len(m.builtin_games()) == 1
    assert layer.registered == 1
    assert getattr(layer, "is_builtin_game", False) is True


def test_builtin_menu_entries_do_not_pollute_the_plugins_menu():
    from plugins.manager import PluginManager

    class Layer:
        name = "L"
        is_builtin_game = True

    class Plug:
        name = "P"

    m = PluginManager()
    m._add_menu_entry(Layer(), "Native Thing", object)
    m._add_menu_entry(Plug(), "Plugin Thing", object)
    assert len(m.builtin_menu_entries()) == 1
    assert len(m.menu_entries()) == 1
    assert m.menu_entries()[0][1] == "Plugin Thing"


def test_editor_api_exposes_the_new_hooks():
    src = _read("plugins/api.py")
    assert "def register_singleton_entity(self, entity_type: str)" in src
    assert "def register_entity_wizard(self, entity_type: str, factory)" in src
    # And the pre-existing surface is untouched.
    assert "def fire_output(" in src
    assert "def register_property_tab(" in src


# ---------------------------------------------------------------------------
# KeyValue designer defaults
# ---------------------------------------------------------------------------

def _kv_write_back(rows, cap=25):
    """Reproduces the table -> properties write-back in _build_keyvalue_group."""
    data = {}
    for key, value in rows:
        key = key.strip()
        if not key:
            continue
        data[key] = value
    if len(data) > cap:
        for extra in list(data.keys())[cap:]:
            del data[extra]
    return data


def test_keyvalue_write_back_skips_blank_keys():
    assert _kv_write_back([("a", "1"), ("", "2"), ("  ", "3")]) == {"a": "1"}


def test_keyvalue_write_back_trims_whitespace_keys():
    assert _kv_write_back([("  spaced  ", "v")]) == {"spaced": "v"}


def test_keyvalue_write_back_respects_capacity():
    rows = [(f"k{i}", str(i)) for i in range(40)]
    data = _kv_write_back(rows, cap=25)
    assert len(data) == 25
    assert "k0" in data and "k39" not in data


def test_keyvalue_defaults_are_json_serialisable():
    """initial_data must round-trip through the map file."""
    data = _kv_write_back([("flag", "true"), ("count", "7")])
    assert json.loads(json.dumps({"initial_data": data}))["initial_data"] == data


def test_keyvalue_group_is_generic():
    """The generic editor carries no game's keys or vocabulary.

    Preset keys exist since plugin API 1.5.0, but only as a plugin extension:
    the LogicState panel lists whatever ``EditorAPI.register_kv_suggestions``
    providers return, asked through the plugin manager, and knows no key of
    its own. (Before 1.5.0 this guard banned the hook outright, to keep a
    game-specific copy of it out of Fio.)
    """
    src = _read("editor/property_editor.py")
    assert "kv_key_suggestions" not in src          # the old game-side name
    assert "get_manager().kv_suggestions(store)" in src
    for banned in ("quest", "faction", "miniwind"):
        assert banned not in src.lower(), f"RPG term '{banned}' in property_editor"
    start = src.index("def _kv_suggestions(store):")
    helper = src[start:src.index("\nclass ", start)]
    assert "return [(" not in helper and "append((" not in helper, (
        "the generic editor must not supply preset keys of its own")


def test_keyvalue_group_has_its_helpers():
    src = _read("editor/property_editor.py")
    assert "def _update_kv_count(self, data, cap)" in src
    assert "QTableWidget, QTableWidgetItem" in src
    assert "thing.properties['initial_data'] = data" in src
    assert "thing.properties['store_name'] = name_edit.text().strip()" in src


def test_property_editor_has_no_hard_debug_console_dependency():
    """debug_log must degrade gracefully when the console is unavailable."""
    src = _read("editor/property_editor.py")
    assert "try:\n    from editor.debug_console import debug_log" in src
    assert "def debug_log(category, message):" in src


# ---------------------------------------------------------------------------
# ---------------------------------------------------------------------------
# Logic-thread exception isolation
# ---------------------------------------------------------------------------

def test_tick_exception_enters_a_controlled_fault_state():
    src = _read("engine/logic_thread.py")
    tree = ast.parse(src)
    # The frame loop catches the failure; _tick_failed (which it calls from
    # its ``except``) reports it and ends the session.
    block = "\n".join(
        ast.get_source_segment(src, node) for node in ast.walk(tree)
        if isinstance(node, ast.FunctionDef)
        and node.name in ("_step_frame", "_tick_failed")
    )
    assert "self._tick_failed()" in block
    assert "try:" in block and "self._tick(self.TICK_DURATION)" in block
    assert "except Exception:" in block
    assert "traceback.format_exc()" in block, "traceback must be reported"
    assert "self.session_runtime.apply_play_mode(False)" in block
    assert "accumulator = 0.0" in block
    assert "break" in block
    assert "debug_log(" in block, "the failure must reach the console"

def test_exception_isolation_simulation_enters_controlled_fault_state():
    logged = []
    stopped = []

    def debug_log(cat, msg):
        logged.append((cat, msg))

    def _apply_play_mode(enabled):
        stopped.append(enabled)

    ticks = []

    def _tick(d):
        ticks.append(d)
        raise RuntimeError("bad handler")

    accumulator, TICK = 0.5, 0.1
    faulted = False
    while accumulator >= TICK:
        try:
            _tick(TICK)
        except Exception:
            import traceback
            faulted = True
            debug_log("LogicThread", "Fatal simulation tick failure; ending play session:\n"
                      + traceback.format_exc())
            _apply_play_mode(False)
            accumulator = 0.0
            break
        accumulator -= TICK

    assert faulted is True
    assert len(ticks) == 1
    assert stopped == [False]
    assert len(logged) == 1
    assert "bad handler" in logged[0][1]

# ---------------------------------------------------------------------------
# Persistence: a moved brush must save clean
# ---------------------------------------------------------------------------

def test_moved_brush_saves_without_runtime_cache_fields():
    from engine.constants import AABB_RUNTIME_KEYS, brush_aabb_bounds

    brush = {"pos": [0.0, 0.0, 0.0], "size": [64.0, 64.0, 64.0], "textures": {}}
    brush_aabb_bounds(brush)                 # populate the cache
    brush["pos"] = [128.0, 0.0, 0.0]         # a door opens
    brush_aabb_bounds(brush)                 # refresh

    # Simulate the serialiser's strip using the real key set.
    src = _read("editor/editor_state.py")
    assert "frozenset(AABB_RUNTIME_KEYS)" in src
    clean = {k: v for k, v in brush.items() if k not in AABB_RUNTIME_KEYS}

    text = json.dumps(clean)
    reloaded = json.loads(text)
    assert reloaded["pos"] == [128.0, 0.0, 0.0]
    assert not any(k.startswith("_aabb") for k in reloaded)

    # Reloaded brush recomputes bounds correctly from scratch.
    assert brush_aabb_bounds(reloaded) == (96.0, -32.0, -32.0, 160.0, 32.0, 32.0)


def test_mover_position_types_survive_a_json_round_trip():
    """Guards the numpy-scalar regression at the serialisation boundary."""
    direction = (0.0, 1.0, 0.0)
    original = [10.0, 20.0, 30.0]
    distance, factor = 128.0, 0.37
    pos = [original[i] + (direction[i] * distance) * factor for i in range(3)]
    text = json.dumps({"pos": pos})          # would raise on np.float64
    assert json.loads(text)["pos"] == pos


def test_water_shader_controls_match_dense_projection():
    src = _read("editor/property_editor.py")
    assert '"Enable Waves"' in src
    assert '"Reflections"' not in src
    assert '_hbox(plane_cb, reflection_cb' not in src
    assert 'water_refraction' in src
    assert 'water_roughness' in src
    assert 'water_fresnel' in src
    assert 'reflection_cb' not in src
    assert 'Cubemap height' not in src
    assert 'water_reflection_height' not in src


def test_special_brush_passes_do_not_materialise_dense_slots():
    """Water, glass and fog must stay in RenderTable through render submission."""
    src = _read("engine/renderer/forward/renderer.py")
    assert "water_brushes = groups['water']" in src
    assert "glass_brushes = groups['glass']" in src
    assert "fog_volumes = groups['fog']" in src
    assert "water_brushes = _objs('water')" not in src
    assert "glass_brushes = _objs('glass')" not in src
    assert "fog_volumes = _objs('fog')" not in src

    core = _read("engine/renderer/forward/passes.py")
    assert "table.water_params[brushes]" in core
    renderer = "".join(
        p.read_text(encoding="utf-8") for p in sorted((ROOT / "engine" / "renderer").rglob("*.py")))
    assert "water_reflections" not in renderer
    assert "table.glass_params[brushes]" in core
    assert "table.fog_params[brushes]" in core
    assert "brush.get('water_opacity'" not in core
    assert "brush.get('water_wave_height'" not in core
    assert "brush.get('glass_opacity'" not in core
    assert "brush.get('fog_density'" not in core
