"""The missing-file list (engine.missing_files): one console line per file a
loader asked for and did not find, with what it is and who wanted it.

Headless: the list is GL- and Qt-free, and its lines are collected here
through its sink, the hook a tool uses in place of the Debug Console.
"""

import os
import threading

import pytest

from engine import missing_files
from engine.missing_files import (clear_missing, kind_for_path, missing_files as recorded,
                                  model_report_path, normalise, register_engine_asset,
                                  report_missing, sound_report_path)


@pytest.fixture
def lines():
    said = []
    missing_files.set_sink(lambda category, line: said.append((category, line)))
    yield said
    missing_files.set_sink(None)


def test_a_miss_is_said_once_in_the_missing_category(lines):
    assert report_missing('assets/textures/gone.png', 'texture', "brush 'floor'") is True
    assert lines == [('Missing', "texture assets/textures/gone.png (wanted by: brush 'floor')")]
    for _ in range(100):
        assert report_missing('assets/textures/gone.png', 'texture', "brush 'floor'") is False
    assert len(lines) == 1
    (record,) = recorded()
    assert record.as_tuple() == ('texture', 'assets/textures/gone.png', ("brush 'floor'",), 101)


def test_spellings_of_one_path_are_one_file(lines):
    report_missing('assets/sounds/x.wav', 'sound')
    report_missing('./assets/sounds/../sounds/x.wav', 'sound')
    report_missing('assets\\sounds\\x.wav', 'sound')
    report_missing(os.path.join(os.getcwd(), 'assets', 'sounds', 'x.wav'), 'sound', 'a speaker')
    assert len(lines) == 1
    (record,) = recorded()
    assert record.path == 'assets/sounds/x.wav'
    assert record.count == 4
    assert record.wanted_by == ['a speaker']        # a later requester is kept, silently


def test_requesters_are_kept_without_repeats_and_bounded(lines):
    for index in range(20):
        report_missing('assets/sprites/gone.png', 'sprite', f'monster {index % 12}')
    (record,) = recorded()
    assert record.wanted_by == [f'monster {i}' for i in range(missing_files.MAX_REQUESTERS)]
    assert len(lines) == 1


def test_the_list_is_sorted_by_kind_then_path_and_clear_forgets_it(lines):
    report_missing('assets/textures/b.png', 'texture')
    report_missing('assets/sounds/z.wav', 'sound')
    report_missing('assets/textures/a.png', 'texture')
    assert [(r.kind, r.path) for r in recorded()] == [
        ('sound', 'assets/sounds/z.wav'),
        ('texture', 'assets/textures/a.png'),
        ('texture', 'assets/textures/b.png')]
    assert clear_missing() == 3
    assert recorded() == []
    assert report_missing('assets/textures/a.png', 'texture') is True   # said again
    assert len(lines) == 4


def test_threads_reporting_the_same_files_say_each_once(lines):
    paths = [f'assets/textures/t{i}.png' for i in range(50)]
    start = threading.Barrier(16)

    def worker():
        start.wait()
        for _ in range(20):
            for path in paths:
                report_missing(path, 'texture', threading.current_thread().name)

    threads = [threading.Thread(target=worker, name=f'w{i}') for i in range(16)]
    for thread in threads:
        thread.start()
    for thread in threads:
        thread.join()
    assert sorted(line for _category, line in lines) == sorted(
        {line for _category, line in lines})
    assert len(lines) == 50
    records = recorded()
    assert len(records) == 50
    # Every report is counted, give or take the unlocked fast path's races.
    assert 0.9 * 16 * 20 * 50 <= sum(r.count for r in records) <= 16 * 20 * 50


def test_nothing_is_said_for_no_path(lines):
    assert report_missing(None) is False
    assert report_missing('') is False
    assert lines == [] and recorded() == []


@pytest.mark.parametrize('path, kind', [
    ('assets/sounds/shot.wav', 'sound'),
    ('assets/music/theme.ogg', 'music'),
    ('assets/sprites/gun1HUD.png', 'sprite'),
    ('assets/textures/Dev/256.jpg', 'texture'),
    ('assets/textures/decals/grime.png', 'decal image'),
    ('assets/models/chair.obj', 'model'),
    ('assets/models/chair.mtl', 'material library'),
    ('assets/fonts/Hornet.ttf', 'font'),
    ('maps/next.json', 'map'),
    ('cutscenes/intro.json', 'cutscene'),
    ('assets/whatever.bin', 'file'),
])
def test_a_kind_is_worked_out_when_a_loader_gives_none(path, kind):
    assert kind_for_path(path) == kind


def test_report_paths_are_where_the_loaders_look():
    assert sound_report_path('weaponswitch.mp3') == 'assets/sounds/weaponswitch.mp3'
    assert sound_report_path('music/theme.ogg') == 'assets/music/theme.ogg'
    assert normalise(model_report_path('chair.obj')) == 'assets/models/chair.obj'
    assert normalise(model_report_path('assets/models/a/chair.obj')) == 'assets/models/a/chair.obj'


def test_engine_assets_are_registered_for_the_scan():
    register_engine_asset('assets/sounds/test_only_registered.wav', 'sound', 'TEST_SOUND')
    try:
        assert missing_files.engine_assets()['assets/sounds/test_only_registered.wav'] == (
            'sound', 'TEST_SOUND')
    finally:
        missing_files._engine_assets.pop('assets/sounds/test_only_registered.wav')


def test_the_scan_reads_every_engine_sound_constant():
    from engine import gameplay_sounds
    from engine.missing_scan import engine_sound_constants
    found = engine_sound_constants()
    names = {name for _owner, name in found}
    assert gameplay_sounds.DEATH_SOUND in names
    assert set(gameplay_sounds.PAIN_SOUNDS) <= names
    # Any *_SOUND constant: one added there is checked with no list to edit.
    owners = {owner for owner, _name in found}
    assert {owner for owner in vars(gameplay_sounds)
            if owner.endswith('_SOUND') and isinstance(getattr(gameplay_sounds, owner), str)} <= owners
