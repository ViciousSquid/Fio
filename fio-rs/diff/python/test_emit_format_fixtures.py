"""Emit differential fixtures for the Rust ``fio-format`` crate.

Run from the Python Fio checkout's root::

    pytest fio-rs/diff/python/test_emit_format_fixtures.py -q

Each fixture holds its own inputs next to the Python results, so the Rust
side (``crates/fio-format/tests/fixtures.rs``) replays exactly these inputs
and compares. Fixtures are written to ``fio-rs/diff/fixtures/format/``.

* ``validation.json`` -- ``validate_level`` / ``validate_snapshot`` /
  ``EditorState.validate_level_data``'s version refusal over a corpus of
  malformed documents: the exception type and message (or null).
* ``savegame_read.json`` -- ``savegame.read`` on save texts.
* ``fiopak.json`` -- ``FioPackage`` over small archives: names, maps, start
  map, title, plugins, asset resolution, ``member``, ``resolve_map``, the
  start map as loaded (paint laid over), and construction errors.
* ``terrain_stamp.json`` -- ``split_level`` and ``apply_stamp_delta``.
"""

import copy
import io
import json
import math
import os
import zipfile

import pytest

from engine import savegame, terrain_stamp
from engine.brush_placement import MAP_VERSION
from engine.fiopak import FioPackage, PackageError, _normalize
from engine.level_validation import validate_level, validate_snapshot

OUT = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))),
                   "fixtures", "format")


def _write(name, data):
    os.makedirs(OUT, exist_ok=True)
    with open(os.path.join(OUT, name), "w", encoding="utf-8") as fh:
        json.dump(data, fh, indent=1)


def _outcome(fn):
    try:
        fn()
    except Exception as exc:              # the type is part of the result
        return {"type": type(exc).__name__, "message": str(exc)}
    return None


def _validate_level_data(doc):
    """EditorState.validate_level_data without importing the editor (Qt)."""
    validate_level(doc)
    version = doc.get("version") if isinstance(doc, dict) else None
    if isinstance(version, int) and not isinstance(version, bool) and version > MAP_VERSION:
        raise ValueError(
            f"this map was saved by a newer version of Fio (map format "
            f"{version}; this build reads up to {MAP_VERSION})")


BRUSH = {"id": "b1", "name": "wall", "pos": [0, 0, 0], "size": [64, 64, 64],
         "textures": {"north": "brick.png"}}
THING = {"type": "prop", "pos": [0, 40, 0],
         "properties": {"type": "prop", "name": "crate", "id": "p1",
                        "_prop_home_pos": [0, 40, 0]}}
LEVEL = {"version": 3, "brushes": [BRUSH], "things": [THING]}
SAVE = {
    "fio_savegame": True, "save_version": 3, "save_mode": "full", "map": "m.json",
    "level": LEVEL,
    "player": {"pos": [1.0, 2.0, 3.0], "angle": 0.5, "pitch": 0.0,
               "velocity": [0.0, 0.0, 0.0], "camera_height": 40.0},
    "player2": None,
    "runtime": {"player_health": 80, "player_ammo": 3, "active_weapon": "gun1",
                "camera_mode": "First Person", "collected_keys": ["blue_key"],
                "door_states": {"0": {"progress": 0.5, "state": "opening",
                                      "direction": [0, 1, 0]}},
                "mover_path_states": {"1": {"lerp_t": 0.2, "wait_remaining": 0.0,
                                            "waiting": False, "current_node": "n0",
                                            "origin": [0, 0, 0]}}},
}
_DROP = object()


def _with(document, path, value):
    document = copy.deepcopy(document)
    node = document
    for key in path[:-1]:
        node = node[key]
    if value is _DROP:
        del node[path[-1]]
    else:
        node[path[-1]] = value
    return document


def _level_cases():
    b = ("brushes", 0)
    t = ("things", 0)
    tp = ("things", 0, "properties")
    big = 10 ** 400
    cases = {
        "ok": LEVEL,
        "not an object": [1],
        "brushes a string": dict(LEVEL, brushes="x"),
        "brushes falsy dict": dict(LEVEL, brushes={}),
        "things zero": dict(LEVEL, things=0),
        "brush missing size": _with(LEVEL, b + ("size",), _DROP),
        "brush missing pos": _with(LEVEL, b + ("pos",), _DROP),
        "brush pos None": _with(LEVEL, b + ("pos",), None),
        "brush pos NaN": _with(LEVEL, b + ("pos",), [0, float("nan"), 0]),
        "brush pos big int": _with(LEVEL, b + ("pos",), [0, big, 0]),
        "brush pos bool": _with(LEVEL, b + ("pos",), [0, True, 0]),
        "brush pos far": _with(LEVEL, b + ("pos",), [1e308, 0, 0]),
        "brush size huge footprint": _with(LEVEL, b + ("size",), [400000, 1, 400000]),
        "brush textures str": _with(LEVEL, b + ("textures",), "brick.png"),
        "brush uv list": _with(LEVEL, b + ("uv_scale",), [1, 1]),
        "brush geometry number": _with(LEVEL, b + ("geometry",), 3),
        "brush planes not list": _with(LEVEL, b + ("geometry",), {"planes": 5}),
        "brush plane not object": _with(LEVEL, b + ("geometry",), {"planes": [1]}),
        "brush plane zero normal": _with(LEVEL, b + ("geometry",), {"planes": [{"n": [0, 0, 0], "d": 1}]}),
        "brush plane far d": _with(LEVEL, b + ("geometry",), {"planes": [{"n": [0, 1, 0], "d": 5e7}]}),
        "brush planes only": {"brushes": [{"pos": [0, 0, 0], "geometry": {"planes": [{"n": [0, 1, 0], "d": 8}]}}]},
        "brush speed bool": _with(LEVEL, b + ("speed",), True),
        "brush door_distance list": _with(LEVEL, b + ("door_distance",), [128]),
        "brush direction empty": _with(LEVEL, b + ("direction",), []),
        "brush original_pos short": _with(LEVEL, b + ("original_pos",), [0, 0]),
        "brush name list": _with(LEVEL, b + ("name",), ["wall"]),
        "brush name number": _with(LEVEL, b + ("name",), 7),
        "brush id dict": _with(LEVEL, b + ("id",), {"a": 1}),
        "brush connections strings": _with(LEVEL, b + ("io_connections",), ["OnTrigger"]),
        "brush connections None": _with(LEVEL, b + ("io_connections",), None),
        "brush inf prop": _with(LEVEL, b + ("light_radius",), float("inf")),
        "brush big prop": _with(LEVEL, b + ("light_radius",), big),
        "brush big in list": _with(LEVEL, b + ("tint",), [1, big]),
        "thing not object": _with(LEVEL, t, 5),
        "thing pos string": _with(LEVEL, t + ("pos",), "0,0,0"),
        "thing no pos": _with(LEVEL, t + ("pos",), _DROP),
        "thing properties list": _with(LEVEL, t + ("properties",), []),
        "thing home pos number": _with(LEVEL, tp + ("_prop_home_pos",), 3.0),
        "thing id object": _with(LEVEL, tp + ("id",), {"id": "p1"}),
        "thing connections strings": _with(LEVEL, t + ("io_connections",), ["OnUse"]),
        "thing colour dict": _with(LEVEL, tp + ("colour",), {"r": 255}),
        "thing colour short": _with(LEVEL, tp + ("colour",), [255, 0]),
        "thing color strings": _with(LEVEL, tp + ("color",), ["a", "b", "c", 4]),
        "prop rotation far": _with(LEVEL, tp + ("rotation",), [0, 1e9, 0]),
        "prop collision huge": _with(LEVEL, tp + ("collision_size",), [9e6, 1, 9e6]),
        "prop scale bool": _with(LEVEL, tp + ("scale",), True),
        "prop scale vector": _with(LEVEL, tp + ("scale",), [1, 2, 3]),
        "prop model_path None": _with(LEVEL, tp + ("model_path",), None),
        "prop type None": _with(LEVEL, t + ("type",), None),
        "playerstart primary int": {"things": [{"type": "PlayerStart", "properties": {"primary": 1}}]},
        "playerstart index float": {"things": [{"type": "PlayerStart", "properties": {"creation_index": 1.0}}]},
        "playerstart index bool": {"things": [{"type": "playerstart", "properties": {"creation_index": True}}]},
        "levelchanger spawn int": {"things": [{"type": "LevelChanger", "properties": {"destination_spawn": 3}}]},
        "items list": dict(LEVEL, items=[]),
        "items builtin": dict(LEVEL, items={"gun1": {}}),
        "items unknown": dict(LEVEL, items={"knife": {}}),
        "items not object": dict(LEVEL, items={"custom1": 3}),
        "items ok": dict(LEVEL, items={"custom2": {"kind": "pickup"}}),
        "terrain list": dict(LEVEL, terrain_data=[1]),
        "terrain empty": dict(LEVEL, terrain_data={}),
        "terrain seed str": dict(LEVEL, terrain_data={"seed": "abc"}),
        "terrain seed float": dict(LEVEL, terrain_data={"seed": 1.5}),
        "terrain seed huge": dict(LEVEL, terrain_data={"seed": 10 ** 30}),
        "terrain seed max": dict(LEVEL, terrain_data={"seed": 2 ** 32 - 1 - 2000}),
        "terrain number null": dict(LEVEL, terrain_data={"offset_y": None}),
        "terrain biome list": dict(LEVEL, terrain_data={"biome": [1]}),
        "terrain custom biome bad": dict(LEVEL, terrain_data={"custom_biome": {"hills_scale": float("inf")}}),
        "terrain sculpt nan": dict(LEVEL, terrain_data={"sculpt_offsets": [[0, 0, 1.0], [1, 1, float("nan")]]}),
        "terrain sculpt bools": dict(LEVEL, terrain_data={"sculpt_offsets": [[True, False, True]]}),
        "terrain sculpt mixed bool": dict(LEVEL, terrain_data={"sculpt_offsets": [[1, True, 2.5]]}),
        "terrain sculpt short": dict(LEVEL, terrain_data={"sculpt_offsets": [[0, 0]]}),
        "terrain csg inf": dict(LEVEL, terrain_data={"csg_subtractions": [[0, 0, 0, float("inf"), 1, 1]]}),
        "terrain csg far": dict(LEVEL, terrain_data={"csg_subtractions": [[0, 0, 0, 1e8, 1, 1]]}),
        "additional not list": dict(LEVEL, additional_terrains={"a": 1}),
        "additional too many": dict(LEVEL, additional_terrains=[{}] * 64),
        "additional id int": dict(LEVEL, additional_terrains=[{"id": 7}]),
        "additional bad seed": dict(LEVEL, additional_terrains=[{"seed": "x"}]),
        "version newer": dict(LEVEL, version=MAP_VERSION + 1),
        "version newer float": dict(LEVEL, version=float(MAP_VERSION + 1)),
        "version huge": dict(LEVEL, version=10 ** 20),
    }
    out = []
    for name, doc in cases.items():
        out.append({"name": name, "kind": "level_data", "doc": doc,
                    "error": _outcome(lambda d=doc: _validate_level_data(d))})
        if isinstance(doc, dict):
            out.append({"name": name + " (partial)", "kind": "level", "doc": doc,
                        "partial": True, "where": "save's delta",
                        "error": _outcome(lambda d=doc: validate_level(
                            d, partial=True, where="save's delta"))})
    return out


def _snapshot_cases():
    cases = {
        "ok": SAVE,
        "player pos string": _with(SAVE, ("player", "pos"), "here"),
        "player angle list": _with(SAVE, ("player", "angle"), [0.5]),
        "player not object": _with(SAVE, ("player",), 3),
        "player2 velocity short": _with(SAVE, ("player2",), {"velocity": [0, 0]}),
        "health string": _with(SAVE, ("runtime", "player_health"), "full"),
        "weapon number": _with(SAVE, ("runtime", "active_weapon"), 1),
        "weapons mixed": _with(SAVE, ("runtime", "weapons"), ["gun1", 2]),
        "keys numbers": _with(SAVE, ("runtime", "collected_keys"), [1, 2]),
        "door state number": _with(SAVE, ("runtime", "door_states", "0"), 0.5),
        "door progress string": _with(SAVE, ("runtime", "door_states", "0", "progress"), "x"),
        "door states list": _with(SAVE, ("runtime", "door_states"), []),
        "path missing node": _with(SAVE, ("runtime", "mover_path_states", "1", "current_node"), _DROP),
        "path missing two": _with(_with(SAVE, ("runtime", "mover_path_states", "1", "current_node"), _DROP),
                                  ("runtime", "mover_path_states", "1", "origin"), _DROP),
        "path lerp string": _with(SAVE, ("runtime", "mover_path_states", "1", "lerp_t"), "x"),
        "quoted key": _with(SAVE, ("runtime", "timer_states"), {"it's": []}),
        "monster bool": _with(SAVE, ("runtime", "monster_states"), {"m": {"in_sight": 1}}),
        "runtime list": _with(SAVE, ("runtime",), [1]),
        "delta list": dict(SAVE, delta=[1]),
        "delta partial ok": dict(SAVE, delta={"level": {"brushes": [{"id": "b1", "hidden": True}]}}),
        "cells not object": dict(SAVE, cell_deltas=[1]),
        "cell bad": dict(SAVE, cell_deltas={"3_4": 5}),
        "cell bad brush": dict(SAVE, cell_deltas={"3_4": {"brushes": [5]}}),
        "embedded level malformed": _with(SAVE, ("level", "brushes", 0, "pos"), None),
        "angle huge int": _with(SAVE, ("player", "angle"), 10 ** 400),
    }
    return [{"name": name, "kind": "snapshot", "doc": doc,
             "error": _outcome(lambda d=doc: validate_snapshot(d))}
            for name, doc in cases.items()]


def test_emit_validation_fixtures():
    _write("validation.json", _level_cases() + _snapshot_cases())


def test_emit_savegame_read_fixtures(tmp_path):
    texts = {
        "not a save": json.dumps({"a": 1}),
        "list": "[1]",
        "version string": json.dumps({"fio_savegame": True, "save_version": "3"}),
        "version bool": json.dumps({"fio_savegame": True, "save_version": True}),
        "version newer": json.dumps({"fio_savegame": True, "save_version": 4}),
        "version newer float": json.dumps({"fio_savegame": True, "save_version": 3.5}),
        "runtime number": json.dumps({"fio_savegame": True, "runtime": 5}),
        "old masses": json.dumps(dict(SAVE, level={"version": 5, "brushes": [], "things": [
            {"type": "prop_physics", "properties": {"id": "c", "mass": 2.0}}]})),
        "marked masses": json.dumps(dict(SAVE, mass_unit="kg")),
        "ok": json.dumps(SAVE),
    }
    out = []
    for name, text in texts.items():
        path = tmp_path / "slot.fiosave"
        path.write_text(text, encoding="utf-8")
        try:
            result = {"data": savegame.read(str(path))}
        except Exception as exc:
            result = {"error": {"type": type(exc).__name__,
                                "message": str(exc).replace(str(path), "<path>")}}
        out.append(dict({"name": name, "text": text}, **result))
    _write("savegame_read.json", out)


def _zip(entries):
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w", zipfile.ZIP_DEFLATED) as zf:
        for name, text in entries:
            zf.writestr(name, text)
    return buf.getvalue()


_MAP = json.dumps({"version": 3, "brushes": [], "things": []})
PACKAGES = {
    "minimal": [["metadata.json", json.dumps({"title": "T", "author": "a", "map_path": "maps/level.json"})],
                ["maps/level.json", _MAP],
                ["assets/textures/floor.png", "png"],
                ["assets/sounds/beep.wav", "wav"],
                ["tex/x.png", "x"]],
    "legacy manifest": [["manifest.json", json.dumps({"title": "L", "start_map": "maps/m.json"})],
                        ["maps/m.json", _MAP]],
    "stale start": [["metadata.json", json.dumps({"map_path": "wrong/level.json"})],
                    ["maps/a.json", _MAP], ["maps/sub/level.json", _MAP]],
    "no manifest": [["maps/z.json", _MAP], ["maps/a.json", _MAP], ["cutscenes/c.json", "{}"],
                    ["assets/data.json", "{}"]],
    "no map": [["metadata.json", json.dumps({"title": "empty"})]],
    "numeric title": [["metadata.json", json.dumps({"title": 5, "plugins": ["p", 3], "main_map": 7})],
                      ["maps/7.json", _MAP]],
    "plugin": [["metadata.json", "{}"], ["Plugins/x/__init__.py", "x"]],
    "plugin dotdot": [["metadata.json", "{}"], ["maps/../plugins/x.py", "x"]],
    "plugin backslash": [["metadata.json", "{}"], ["plugins\\x\\p.py", "x"]],
    "plugins named map": [["maps/plugins_showcase.json", _MAP]],
    "corrupt manifest": [["metadata.json", "{nope"], ["maps/a.json", _MAP]],
    "manifest not object": [["metadata.json", "[1]"], ["maps/a.json", _MAP]],
    "corrupt map": [["maps/a.json", "{nope"]],
    "map not object": [["maps/a.json", "[1, 2]"]],
    "painted": [["maps/m.json", json.dumps({"version": 5, "terrain_data": {"id": "t", "paint_file": True},
                                            "additional_terrains": [{"id": "u"}]})],
                ["maps/m.paint", json.dumps({"format": "terrain_paint", "version": 1,
                                             "stamps": [{"id": "s"}, 3],
                                             "paint": {"texture_paint": ["p"]},
                                             "terrains": {"u": {"stamps": [{"id": "s2"}]}}})]],
    "unpainted": [["maps/m.json", json.dumps({"terrain_data": {"paint_file": True}})]],
    "bad paint": [["maps/m.json", json.dumps({"terrain_data": {}})], ["maps/m.paint", "{nope"]],
    "ambiguous": [["maps/x/c.json", _MAP], ["maps/y/c.json", _MAP], ["maps/sub/b.json", _MAP]],
}
QUERIES = ["floor.png", "assets/textures/floor.png", "textures/floor.png", "beep.wav",
           "assets/sound/beep.wav", "x.png", "tex/x.png", "assets/tex/x.png", "/maps/level.json",
           "./maps/level.json", "..\\maps\\level.json", "missing.png", "c.json", "data.json",
           "maps/m.paint", "m.paint", "level.json", "s/u/b.json"]
MEMBERS = ["maps/level.json", "maps\\level.json", "maps/./level.json", "level.json", "",
           "/maps/level.json", "C:/maps/level.json", "../maps/level.json",
           "maps/../maps/level.json", " maps/level.json ", "cutscenes/c.json"]
MAP_REFS = [["level", ""], ["a", ""], ["b", ""], ["b.json", "maps/sub/x.json"], ["c", ""],
            ["x/c", ""], ["zzz", ""], ["maps/a", ""], ["7", ""], ["level.JSON", ""]]


def _call(fn):
    try:
        return {"ok": fn()}
    except (PackageError, ValueError, KeyError) as exc:
        return {"error": str(exc) if not isinstance(exc, KeyError) else repr(exc)}


def test_emit_fiopak_fixtures():
    out = []
    for name, entries in PACKAGES.items():
        record = {"name": name, "entries": entries}
        try:
            pak = FioPackage.from_bytes(_zip(entries))
        except PackageError as exc:
            record["open_error"] = str(exc)
            out.append(record)
            continue
        with pak:
            record.update({
                "namelist": pak.namelist(),
                "list_maps": pak.list_maps(),
                "title": pak.title,
                "metadata": pak.metadata,
                "required_plugins": pak.required_plugins,
                "start_map": _call(pak.start_map_path),
                "load_start_map": _call(pak.load_start_map),
                "resolve": {q: pak._resolve(_normalize(q)) for q in QUERIES},
                "has_asset": {q: pak.has_asset(q) for q in QUERIES},
                "read_asset": {q: (lambda d: None if d is None else d.decode("latin-1"))(
                    pak.read_asset(q)) for q in QUERIES},
                "member": {m: pak.member(m) for m in MEMBERS},
                "resolve_map": [[r, c, _call(lambda r=r, c=c: pak.resolve_map(r, c))]
                                for r, c in MAP_REFS],
            })
        out.append(record)
    _write("fiopak.json", out)


def test_emit_terrain_stamp_fixtures():
    levels = [
        {"version": 5},
        {"terrain_data": {"id": "a", "seed": 1}},
        {"terrain_data": {"id": "a", "texture_paint": ["b"], "texture_paint_resolution": 512,
                          "paint_stamps": [{"id": "s"}], "paint_file": False}},
        {"terrain_data": {"id": "a", "paint_file": True}},
        {"terrain_data": {"id": "a"},
         "additional_terrains": [{"id": "b", "paint_stamps": [{"id": "s"}]}, {"id": 3}, 5, {"id": "c"}]},
    ]
    deltas = [
        None, 5, {"format": "other"},
        {"format": "terrain_paint", "stamps": 7},
        {"format": "terrain_stamp", "stamps": [{"id": "x"}, 1], "paint": {"texture_paint": ["p"], "texture_paint_base": []}},
        {"format": "terrain_paint", "terrains": {"b": {"stamps": [{"id": "y"}]}, "c": {"paint": {"texture_paint": ["q"]}}}},
    ]
    out = []
    for level in levels:
        kept, paint = terrain_stamp.split_level(copy.deepcopy(level))
        out.append({"op": "split", "level": level, "map": kept, "paint": paint})
        for delta in deltas:
            out.append({"op": "apply", "level": level, "delta": delta,
                        "result": terrain_stamp.apply_stamp_delta(copy.deepcopy(level), delta)})
    _write("terrain_stamp.json", out)
