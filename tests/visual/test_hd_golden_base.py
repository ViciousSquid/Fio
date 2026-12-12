"""``tools/hd_golden.py --base``: a difference from the other checkout is
accepted only when this checkout's stored set records it, and (on the driver
that stored it) this checkout draws exactly what it recorded."""

import json
import os

import numpy as np
from PIL import Image

from tools import hd_golden

DRIVER = "stored driver"


def _frame(value):
    return np.full((4, 4, 3), value, dtype=np.uint8)


def _capture(frames, sources, driver=DRIVER):
    return {key: _frame(v) for key, v in frames.items()}, dict(sources), driver


def _tree(root, name, frames, sources, driver=DRIVER):
    """A checkout at *root*/*name* whose stored set holds *frames*/*sources*."""
    directory = os.path.join(root, name, "tests", "visual", "golden")
    os.makedirs(directory)
    for key, value in frames.items():
        Image.fromarray(_frame(value)).save(
            os.path.join(directory, key.replace("/", "__") + ".png"))
    with open(os.path.join(directory, "shaders.json"), "w") as handle:
        json.dump(sources, handle)
    with open(os.path.join(directory, "manifest.json"), "w") as handle:
        json.dump({"driver": driver, "frames": sorted(frames)}, handle)
    return os.path.join(root, name)


def _trees(tmp_path):
    base = _tree(str(tmp_path), "base", {"m/a": 10, "m/b": 20}, {"lit": "old"})
    this = _tree(str(tmp_path), "this", {"m/a": 10, "m/b": 99}, {"lit": "old", "haze": "new"})
    return base, this


def test_a_recorded_change_is_listed_not_failed(tmp_path):
    base, this = _trees(tmp_path)
    problems, recorded = hd_golden.against_base(
        _capture({"m/a": 10, "m/b": 20}, {"lit": "old"}),
        _capture({"m/a": 10, "m/b": 99}, {"lit": "old", "haze": "new"}), base, this)
    assert problems == []
    assert len(recorded) == 2
    assert any("m/b" in line for line in recorded)
    assert any("haze" in line for line in recorded)


def test_a_change_the_checkout_did_not_record_still_fails(tmp_path):
    base, this = _trees(tmp_path)
    problems, recorded = hd_golden.against_base(
        _capture({"m/a": 10, "m/b": 20}, {"lit": "old"}),
        _capture({"m/a": 11, "m/b": 99}, {"lit": "changed", "haze": "new"}), base, this)
    assert sorted(line.split(":")[0] for line in problems) == ["frame m/a", "shader lit"]
    assert len(recorded) == 2


def test_on_the_stored_driver_a_recorded_frame_must_be_what_was_recorded(tmp_path):
    base, this = _trees(tmp_path)
    problems, recorded = hd_golden.against_base(
        _capture({"m/a": 10, "m/b": 20}, {"lit": "old"}),
        _capture({"m/a": 10, "m/b": 98}, {"lit": "old", "haze": "new"}), base, this)
    assert len(problems) == 1 and "m/b" in problems[0] and "not what" in problems[0]


def test_on_another_driver_the_record_is_taken_as_it_stands(tmp_path):
    base, this = _trees(tmp_path)
    problems, recorded = hd_golden.against_base(
        _capture({"m/a": 10, "m/b": 20}, {"lit": "old"}, driver="other"),
        _capture({"m/a": 10, "m/b": 98}, {"lit": "old", "haze": "rewritten"}, driver="other"),
        base, this)
    assert problems == []
    assert len(recorded) == 2


def test_without_a_stored_set_every_difference_fails(tmp_path):
    base = str(tmp_path / "base")
    this = str(tmp_path / "this")
    problems, recorded = hd_golden.against_base(
        _capture({"m/a": 10}, {}), _capture({"m/a": 11}, {}), base, this)
    assert len(problems) == 1 and recorded == []


def test_a_machine_that_rounds_otherwise_takes_the_record_as_it_stands(tmp_path):
    # The stored driver's name, but m/a -- which nothing changed -- is not
    # the stored frame here: this machine does not draw the stored set, so
    # the recorded m/b cannot be held to its stored pixels either.
    base, this = _trees(tmp_path)
    problems, recorded = hd_golden.against_base(
        _capture({"m/a": 12, "m/b": 21}, {"lit": "old"}),
        _capture({"m/a": 12, "m/b": 98}, {"lit": "old", "haze": "new"}), base, this)
    assert problems == []
    assert len(recorded) == 2


def test_there_a_change_the_checkout_did_not_record_still_fails(tmp_path):
    base = _tree(str(tmp_path), "base", {"m/a": 10, "m/b": 20, "m/c": 30}, {})
    this = _tree(str(tmp_path), "this", {"m/a": 10, "m/b": 99, "m/c": 30}, {})
    problems, recorded = hd_golden.against_base(
        _capture({"m/a": 12, "m/b": 21, "m/c": 31}, {}),
        _capture({"m/a": 13, "m/b": 98, "m/c": 31}, {}), base, this)
    assert [line.split(":")[0] for line in problems] == ["frame m/a"]
    assert len(recorded) == 1


def test_with_nothing_unchanged_to_judge_by_the_record_is_held(tmp_path):
    base, this = _trees(tmp_path)
    problems, recorded = hd_golden.against_base(
        _capture({"m/a": 12, "m/b": 21}, {"lit": "old"}),
        _capture({"m/a": 13, "m/b": 98}, {"lit": "old", "haze": "new"}), base, this)
    assert sorted(line.split(":")[0] for line in problems) == ["frame m/a", "frame m/b"]


def test_drawing_the_stored_set_is_judged_on_what_nothing_changed(tmp_path):
    stored = _capture({"m/a": 10, "m/b": 99, "m/c": 30}, {})
    assert hd_golden.draws_the_stored_set(
        stored, _capture({"m/a": 10, "m/b": 1, "m/c": 7}, {}),
        {("frame", "m/b")}, [("frame", "m/c", "")])
    assert not hd_golden.draws_the_stored_set(
        stored, _capture({"m/a": 11, "m/b": 99, "m/c": 30}, {}), {("frame", "m/b")}, [])
