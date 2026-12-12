"""Emit entity load/save fixtures for fio-rs/crates/fio-entities.

Run from the Python Fio repository root, with the editor importable:

    pytest fio-rs/diff/python/test_emit_entity_fixtures.py -q

Writes into fio-rs/diff/fixtures/entities/:

* ``maps/<map>.json`` -- for every map in ``maps/``, each ``things`` record
  through ``Thing.from_dict(record)`` then ``.to_dict()``:
  ``{"map": name, "records": [{"index": i, "output": dict | None}]}``.
  Naming counters, the LogicState store registry and the uuid sequence are
  reset before each map, so a record without a name or id gets the same
  ``<Class>_<n>`` / ``00000000-0000-4000-8000-<n:012d>`` the Rust
  ``SequentialIds`` and a fresh ``Namer`` produce.
* ``defaults.json`` -- ``{class_name: cls().to_dict()}`` for every class in
  ``ENTITY_TYPES`` plus ``Trigger``, each constructed with fresh counters and
  uuid sequence (so named ``<Class>_1`` with id ``...-000000000001``).

Plugins *are* registered: the repository's root ``conftest.py``
(``_plugins_loaded_before_isolation``, session-scoped, autouse) calls
``plugins.manager.load_plugins()`` before any test, so plugin records
(BigWorldSettings, Deathmatch*, Tidy*) resolve to their classes and appear in
``ENTITY_TYPES``. The Rust side mirrors this with ``Registry::core`` plus
``register_shipped_plugins``. Plugin-relative paths such as DeathmatchFlag's
``sprite_path`` come from ``Path(__file__).parent``. Fixture output rewrites
only the checkout-specific absolute prefix to ``$PROJECT_ROOT/``, preserving
the exact path beneath the project root while making fixtures portable across
machines.
"""

import json
import os
import uuid

import pytest

pytest.importorskip("PyQt5")

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", "..", ".."))
OUT = os.path.join(ROOT, "fio-rs", "diff", "fixtures", "entities")


class _Ids:
    def __init__(self):
        self.n = 0

    def __call__(self):
        self.n += 1
        return uuid.UUID("00000000-0000-4000-8000-%012d" % self.n)


@pytest.fixture
def fresh(monkeypatch):
    """Reset class-level naming counters, the store registry and uuid4."""
    from editor import things

    def reset():
        things.Thing._counters.clear()
        things.LogicState._persistent_registry.clear()
        monkeypatch.setattr(uuid, "uuid4", _Ids())

    reset()
    return reset


def _portable_paths(value, key=None):
    """Replace checkout-specific plugin sprite paths with a stable marker."""
    if isinstance(value, dict):
        return {name: _portable_paths(item, name) for name, item in value.items()}
    if isinstance(value, list):
        return [_portable_paths(item) for item in value]
    if key == "sprite_path" and isinstance(value, str):
        path = value.replace("\\", "/")
        root = os.path.realpath(ROOT).replace("\\", "/").rstrip("/")
        prefix = root + "/"
        if path.startswith(prefix):
            return "$PROJECT_ROOT/" + path[len(prefix):]
    return value


def _write(rel, data):
    path = os.path.join(OUT, rel)
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w", encoding="utf-8") as handle:
        json.dump(_portable_paths(data), handle, indent=1, ensure_ascii=False)
        handle.write("\n")


def _maps():
    folder = os.path.join(ROOT, "maps")
    return sorted(n for n in os.listdir(folder) if n.endswith(".json"))


def test_emit_map_round_trips(fresh):
    from editor.things import Thing

    count = 0
    for name in _maps():
        with open(os.path.join(ROOT, "maps", name), encoding="utf-8") as handle:
            level = json.load(handle)
        fresh()
        records = []
        for index, record in enumerate(level.get("things") or []):
            thing = Thing.from_dict(record)
            output = thing.to_dict() if thing is not None else None
            # Round-trip through json, as a save would (tuples become lists).
            output = json.loads(json.dumps(output))
            records.append({"index": index, "output": output})
            count += 1
        _write(os.path.join("maps", name), {"map": name, "records": records})
    assert count > 0


def test_emit_fresh_defaults(fresh):
    from editor import things
    import engine.prop_entity  # noqa: F401  (registers Prop, prop_physics)
    import engine.effect_entity  # noqa: F401  (registers Effect)
    from editor.things import ENTITY_TYPES, Trigger

    out = {}
    classes = dict(ENTITY_TYPES)
    classes.setdefault("Trigger", Trigger)
    for class_name, cls in classes.items():
        fresh()
        out[class_name] = json.loads(json.dumps(cls().to_dict()))
    _write("defaults.json", out)
    assert "Prop" in out and "prop_physics" in out and "Effect" in out
    assert things.Thing is not None
