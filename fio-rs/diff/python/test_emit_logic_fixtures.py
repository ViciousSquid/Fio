"""Emit differential fixtures for the Rust ``fio-logic`` crate.

Run from the Python Fio checkout's root::

    pytest fio-rs/diff/python/test_emit_logic_fixtures.py -q

Each fixture holds its own inputs next to the Python results, so the Rust
side (``crates/fio-logic/tests/fixtures_replay.rs``) replays exactly these
inputs and compares. Fixtures are written to ``fio-rs/diff/fixtures/logic/``.

Every Python value is written as a tagged object so that int / float / bool /
None survive JSON::

    {"t": "none"}
    {"t": "bool",  "v": true}
    {"t": "int",   "v": "<decimal digits, any size>"}
    {"t": "float", "v": "<repr(x)>"}            # 'nan', 'inf', '-0.0', ...
    {"t": "str",   "v": "..."}
    {"t": "tuple", "v": [tagged, ...]}
    {"t": "list",  "v": [tagged, ...]}
    {"t": "error", "v": "<ExceptionClassName>"}  # the call raised

* ``state_values.json`` -- ``{"cases": [{"fn", "args", "result"}]}``: a
  deterministic grid swept through ``editor/state_values.py`` (headless).
* ``state_io.json`` -- ``{"cases": [{"capacity", "steps", "after"}]}``: input
  sequences driven through the real I/O handlers on a real ``LogicState``
  (needs PyQt5 for ``editor.things``; skipped without it). ``after`` holds,
  per step, the outputs the store fired (``[name, payload|null]``) and its
  full runtime data (``[key, tagged]`` in dict order).
"""

import json
import os

import pytest

from editor import state_values as sv

OUT = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))),
                   "fixtures", "logic")


def _write(name, data):
    os.makedirs(OUT, exist_ok=True)
    with open(os.path.join(OUT, name), "w", encoding="utf-8") as fh:
        json.dump(data, fh, ensure_ascii=True, separators=(",", ":"))
        fh.write("\n")


# ---------------------------------------------------------------------------
# Value encoding
# ---------------------------------------------------------------------------

def enc(x):
    """*x* as a tagged JSON object (see the module docstring)."""
    if x is None:
        return {"t": "none"}
    if isinstance(x, bool):
        return {"t": "bool", "v": x}
    if isinstance(x, int):
        return {"t": "int", "v": str(x)}
    if isinstance(x, float):
        return {"t": "float", "v": repr(x)}
    if isinstance(x, str):
        return {"t": "str", "v": x}
    if isinstance(x, tuple):
        return {"t": "tuple", "v": [enc(v) for v in x]}
    if isinstance(x, list):
        return {"t": "list", "v": [enc(v) for v in x]}
    return {"t": "other", "v": repr(x)}


def call(fn, *args):
    try:
        result = enc(getattr(sv, fn)(*args))
    except Exception as exc:              # the type is part of the result
        result = {"t": "error", "v": type(exc).__name__}
    return {"fn": fn, "args": [enc(a) for a in args], "result": result}


# ---------------------------------------------------------------------------
# Inputs
# ---------------------------------------------------------------------------

UUID_TEXT = "550e8400-e29b-41d4-a716-446655440000"

TEXTS = [
    "", " ", "5", "-12", "+3", "007", "0", "-0", "1.5", ".5", "5.", "1e3",
    "1E-3", "-1.5e3", "1e308", "1e309", "1e999", "-1e999", "1_000", "1__0",
    "_1", "1_", "1_0.5", "0x10", "inf", "-inf", "Infinity", "nan", "NaN",
    "+nan", "true", "TRUE", " yes ", "on", "off", "no", "false", "null",
    "None", "none", "hello", "  spaced out  ", "a:b", "hp:int", "hp:INT ",
    "x:float", "k:uuid", "k:string", "key: bool", "hp>=5", "hp > 5", "a<b>=c",
    "==", "flag!=true", "a=b", UUID_TEXT,
    "550E8400-E29B-41D4-A716-44665544000Z",
    UUID_TEXT.upper(), " " + UUID_TEXT + " ",
    "9223372036854775807", "9223372036854775808", "-9223372036854775808",
    "-9223372036854775809", "9" * 19, "9" * 20, "9" * 40, "9" * 64, "9" * 65,
    "-" + "9" * 64, "+" + "0" * 63 + "1",
    "0" * 100 + "7", "0" * 70 + "1" + "0" * 18, "0" * 70 + "1" + "0" * 19,
    "-" + "0" * 80 + "9223372036854775808",
    # Unicode decimal digits (Arabic-Indic, Devanagari, fullwidth)
    chr(0x664) + chr(0x662),
    chr(0x966) + "." + chr(0x967),
    chr(0xFF11) + chr(0xFF12),
    "-" + chr(0xFF15),
    # whitespace variants
    chr(0xA0) + "5", chr(0x1C) + "5" + chr(0x1F), "\t5\n", chr(0x3000) + "7",
    chr(0x85) + "true" + chr(0x2028), chr(0x200B) + "5",
    # superscript two is a digit but not a decimal digit
    chr(0xB2), "1" + chr(0xB2),
    "1e", "e5", ".", "+", "-", "1.2.3", "12abc", "  -7  ", "3.14159265358979",
    "0.1", "1e-320", "2.5e-324", "1e+5", "1.e5", ".e5", "--5", "+-5",
    "5 5", "TrUe", "OFF", "nUlL", "Ninf", "infinity", "-Infinity",
    "1e-400", "-0.0", "0.0", "2e0", "10", "9", "apple", "banana",
    "@id/key", "a:b:int", "a:int:b", ":int", "int", "x:", ":",
    "a,b", "a,b,c", "a.b,c",
]

TYPED = [
    None, True, False, 0, 1, -1, 5, 7, 2 ** 53, 2 ** 53 + 1, 2 ** 62,
    2 ** 63 - 1, -(2 ** 63), 0.0, -0.0, 0.5, 1.5, 2.0, -2.5, 3.5, 1e308,
    1.7e308, float("inf"), float("-inf"), float("nan"), 1e-300,
]

OPERATORS = [">=", "<=", "==", "!=", ">", "<", " >= ", "=~", ""]

ARITH_OPS = ["add", "subtract", "multiply", "divide", "min", "max", " ADD ",
             "pow"]

TYPE_NAMES = ["string", "int", "float", "bool", "null", "uuid", " Int ",
              "FLOAT", "sparkly", "", None]

COMPARE_VALUES = [
    "10", "9", "true", "apple", "banana", "", " 5 ", "1e3", "nan", "5.0",
    UUID_TEXT, None, True, False, 0, 1, 5, 10, -1, 2 ** 53 + 1, 0.5, 5.0,
    -0.0, float("nan"), float("inf"), float("-inf"),
]

ARITH_VALUES = [
    None, True, "abc", "5", "1.5", "1e999", "9" * 30, " 7 ", "", 0, 1, -1, 7,
    2 ** 62, 2 ** 63 - 1, -(2 ** 63), 0.0, -0.0, 2.5, 1e308, float("inf"),
    float("nan"),
]

CLAMP_VALUES = [
    None, "abc", 0, 5, -5, 2.5, "1e999", "-1e999", float("nan"), 2 ** 63 - 1,
    "9" * 30,
]


def state_values_cases():
    cases = []
    everything = TEXTS + TYPED
    for v in everything:
        cases.append(call("parse", v))
    for v in everything:
        for name in TYPE_NAMES:
            cases.append(call("coerce", v, name))
    for v in everything:
        cases.append(call("format_value", v))
    for t in TEXTS:
        cases.append(call("split_typed_key", t))
        cases.append(call("split_comparison", t))
        cases.append(call("out_of_range", t))
        cases.append(call("type_of", t))
        cases.append(call("is_uuid", t))
    for v in TYPED:
        cases.append(call("storable", v))
        cases.append(call("out_of_range", v))
        cases.append(call("type_of", v))
    for v in everything:
        cases.append(call("toggled", v))
    for v in everything:
        for default in (0, 1):
            cases.append(call("to_number", v, default))
    for a in COMPARE_VALUES:
        for b in COMPARE_VALUES:
            for op in OPERATORS:
                cases.append(call("compare", a, b, op))
    for a in ARITH_VALUES:
        for op in ARITH_OPS:
            for b in ARITH_VALUES:
                cases.append(call("arithmetic", a, op, b))
    for v in CLAMP_VALUES:
        for lo in CLAMP_VALUES:
            for hi in CLAMP_VALUES:
                cases.append(call("clamp", v, lo, hi))
    return cases


def test_emit_state_values():
    cases = state_values_cases()
    assert len(cases) > 10000
    _write("state_values.json", {"cases": cases})


# ---------------------------------------------------------------------------
# state_io: the real handlers on a real LogicState
# ---------------------------------------------------------------------------

SEEDS = ["n=5", "n=1.5", "n=true", "n=abc", "n=9223372036854775806",
         "n:string=007", None]

ARITH_INPUTS = ["Increment", "Decrement", "Add", "Subtract", "Multiply",
                "Divide", "Min", "Max"]

ARITH_PARAMS = [
    "n", " n ", "n,2", "n,-3", "n,0", "n,1.5", "n,abc", "n,1e999",
    "n," + "9" * 30, "n,9223372036854775807", "n,-9223372036854775808",
    "n, 2 ", "missing,4", "", ",5", "n,nan", "n,inf", "n,-0.0", "n,1_000",
    "n," + chr(0x664) + chr(0x662), "n,2,3", "n,true",
]

CLAMP_PARAMS = [
    "n,0,10", "n,10,0", "n,-1e999,1e999", "n,abc,3", "n,1,2", "n,0", "n", "",
    "n,2.5,3.5", "n,nan,4", "missing,3,5", "n,6,9", " n , 0 , 1 ",
    "n,9223372036854775807,9223372036854775807", "n,0,0,0",
]

COMPARE_PARAMS = [
    "n>=5", "n > 4", "n==5", "n!=5", "n<abc", "n<=1.5", "n==true", "n==null",
    "n==", "missing>=1", "n", "", "n=~5", "n==5.0", "n==007", "n==abc",
    "n>9223372036854775805", "n<" + "9" * 30, "n==1e999", "n == nan",
    " n >= 1.5 ", "n<true",
]

KEY_PARAMS = ["n", " n ", "missing", ""]

COPY_PARAMS = ["n,m", "n , m ", "missing,m", "n", "n,", ",m", "world.n,m",
               "other.n,m", "n,n", " world . n ,m", "world.missing,m", ".n,m"]

TOGGLE_SEEDS = SEEDS + ["n=0", "n=off", "n=0.0", "n=null", "n=yes", "n=",
                        "n:string=  ", "n:string=TRUE"]


def _setvalue_params():
    params = []
    for t in TEXTS:
        params.append("n=" + t)
    subset = [
        "5", "007", "1.5", "1e999", "nan", "inf", "-0", "true", "off", "null",
        "abc", "", " 7 ", "9" * 30, "9223372036854775808", "1e3", "1_000",
        UUID_TEXT, " " + UUID_TEXT, chr(0x664) + chr(0x662), "0x10",
    ]
    for type_name in ["int", "float", "string", "bool", "uuid", "null",
                      "INT ", "sparkly"]:
        for v in subset:
            params.append("x:%s=%s" % (type_name, v))
    params += [
        "flag", " flag ", "", " ", "=5", " x = 5 ", "hp:int", "k:INT = 7",
        "a:b=c", "x=1=2", "x:int=1e999", "x:float=nan", "code:string=007",
        "x:float=1e999", "x:string=1e999", "x:int=" + "9" * 30,
        "x:int=  ", "@obj/key=1", ":int=5", "x:=5",
    ]
    return params


def state_io_cases():
    """``(capacity, [[input, param], ...])`` for every case."""
    cases = []
    for p in _setvalue_params():
        cases.append((None, [["SetValue", "n=5"], ["SetValue", p]]))
    for inp in ARITH_INPUTS:
        for seed in SEEDS:
            for p in ARITH_PARAMS:
                steps = [["SetValue", seed]] if seed else []
                cases.append((None, steps + [[inp, p]]))
    for seed in SEEDS:
        for p in CLAMP_PARAMS:
            steps = [["SetValue", seed]] if seed else []
            cases.append((None, steps + [["Clamp", p]]))
        for inp in ["Compare", "TestValue"]:
            for p in COMPARE_PARAMS:
                steps = [["SetValue", seed]] if seed else []
                cases.append((None, steps + [[inp, p]]))
        for inp in ["GetValue", "Exists", "Missing", "ClearKey", "ClearAll"]:
            for p in KEY_PARAMS:
                steps = [["SetValue", seed]] if seed else []
                cases.append((None, steps + [[inp, p]]))
        for p in COPY_PARAMS:
            steps = [["SetValue", seed]] if seed else []
            cases.append((None, steps + [["CopyValue", p]]))
    for seed in TOGGLE_SEEDS:
        for p in KEY_PARAMS:
            steps = [["SetValue", seed]] if seed else []
            cases.append((None, steps + [["Toggle", p], ["Toggle", p]]))

    # Change detection: the same value written twice, and look-alikes.
    pairs = [
        ("n=5", "n=5"), ("n=5", "n=5.0"), ("n=5.0", "n=5"), ("n=true", "n=1"),
        ("n=1", "n=true"), ("n=abc", "n=abc"), ("n=abc", "n= abc "),
        ("n:string=5", "n=5"), ("n=null", "n=none"), ("n=-0.0", "n=0.0"),
        ("n=0", "n=-0"), ("n=", "n"), ("n", "n=1"), ("n=1e3", "n=1000"),
        ("n=" + UUID_TEXT, "n:uuid=" + UUID_TEXT),
    ]
    for a, b in pairs:
        cases.append((None, [["SetValue", a], ["SetValue", b], ["GetValue", "n"]]))

    # Longer sequences.
    cases.append((None, [["Increment", "c"]] * 5 + [["Compare", "c>=5"]]))
    cases.append((None, [["SetValue", "n=9223372036854775806"],
                         ["Increment", "n"], ["Increment", "n"],
                         ["Decrement", "n,-1"], ["GetValue", "n"]]))
    cases.append((None, [["SetValue", "n=-9223372036854775807"],
                         ["Decrement", "n"], ["Decrement", "n"],
                         ["Multiply", "n,-1"], ["Subtract", "n,1"]]))
    cases.append((None, [["SetValue", "n=7"], ["Divide", "n,2"],
                         ["Multiply", "n,1e308"], ["Multiply", "n,10"],
                         ["Divide", "n,0"], ["Divide", "n,0.0"]]))
    cases.append((None, [["SetValue", "a=1"], ["SetValue", "b=2"],
                         ["CopyValue", "a,c"], ["CopyValue", "world.b,d"],
                         ["ClearKey", "a"], ["CopyValue", "a,e"],
                         ["ClearAll", ""], ["GetValue", "b"]]))
    cases.append((None, [["SetValue", "n:string=5"], ["CopyValue", "n,m"],
                         ["Compare", "m==5"], ["Compare", "n==5"],
                         ["Increment", "n"]]))

    # Capacity groups.
    cap_seqs = [
        [["SetValue", "a=1"], ["SetValue", "b=2"], ["SetValue", "a=3"],
         ["SetValue", "c=3"], ["GetValue", "a"], ["GetValue", "b"]],
        [["Increment", "a"], ["Increment", "b"], ["Increment", "a"],
         ["Toggle", "c"], ["Toggle", "a"]],
        [["SetValue", "a=1"], ["CopyValue", "a,b"], ["CopyValue", "a,c"],
         ["CopyValue", "a,a"], ["ClearKey", "a"], ["CopyValue", "b,d"]],
        [["SetValue", "a=1"], ["SetValue", "b=1"], ["ClearKey", "a"],
         ["SetValue", "c=1"], ["SetValue", "d=1"], ["ClearAll", ""],
         ["SetValue", "e=1"], ["SetValue", "f=1"], ["SetValue", "g=1"]],
        [["Clamp", "a,1,2"], ["Clamp", "b,1,2"], ["Clamp", "c,1,2"],
         ["Min", "a,0"], ["Max", "d,5"]],
        [["SetValue", "x:int=1"], ["SetValue", "y:int=abc"],
         ["SetValue", "y:float=2"], ["SetValue", "z:string=007"]],
    ]
    for cap in (1, 2, 0, -3):
        for seq in cap_seqs:
            cases.append((cap, seq))
    return cases


def test_emit_state_io():
    pytest.importorskip("PyQt5")
    from editor.io_system import IOManager
    from editor.io_handlers import register_all_input_handlers
    from editor.things import LogicState

    class Bench:
        """tests/logic/test_logic_state.py's Bench, trimmed."""

        def __init__(self, **props):
            self.manager = IOManager()
            self.manager.set_logic_thread(self)
            self.io_manager = self.manager
            self.brushes = []
            self.things = []
            self.gate_inputs = {}
            self.timer_states = {}
            self.fired = []
            props.setdefault("store_name", "world")
            self.store = LogicState(pos=[0, 0, 0], properties=dict(props))
            self.things.append(self.store)
            self.manager.set_entity_finder(self._by_name)
            self.manager.set_entity_finder_by_id(self._by_id)
            register_all_input_handlers(self.manager)
            real_fire = self.manager.fire_output

            def _recording_fire(entity, output_name, value=None, *a, **kw):
                if entity is self.store:
                    self.fired.append((output_name, value))
                return real_fire(entity, output_name, value, *a, **kw)

            self.manager.fire_output = _recording_fire

        def _by_name(self, name):
            for t in self.things:
                if t.properties.get("name") == name:
                    return t
            return None

        def _by_id(self, entity_id):
            for t in self.things:
                if t.properties.get("id") == entity_id:
                    return t
            return None

        def send(self, input_name, parameter):
            self.fired.clear()
            name = self.store.properties["name"]
            self.manager._execute_input(
                name, input_name, parameter, name,
                target_id=self.store.properties["id"],
                source_entity=self.store,
                source_id=self.store.properties.get("id", ""))

    out = []
    try:
        for capacity, steps in state_io_cases():
            LogicState._persistent_registry.clear()
            props = {} if capacity is None else {"capacity": capacity}
            bench = Bench(**props)
            after = []
            for input_name, param in steps:
                record = {}
                try:
                    bench.send(input_name, param)
                except Exception as exc:
                    record["error"] = type(exc).__name__
                record["fired"] = [
                    [name, value if value is None or isinstance(value, str)
                     else str(value)]
                    for name, value in bench.fired]
                record["data"] = [[k, enc(v)]
                                  for k, v in bench.store._runtime_data.items()]
                after.append(record)
            out.append({"capacity": capacity, "steps": steps, "after": after})
    finally:
        LogicState._persistent_registry.clear()
    assert len(out) > 500
    _write("state_io.json", {"cases": out})
