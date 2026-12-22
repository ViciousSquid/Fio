"""Emit what the load/Play scan for missing files (``engine/missing_scan.py``)
says of maps: fio-diff's ``missing_scan`` test.

Run from the Python Fio repository root:

    QT_QPA_PLATFORM=offscreen python fio-rs/diff/python/emit_missing_scan_fixtures.py

Writes ``fio-rs/diff/fixtures/missing_scan.json``: ``{"maps": {<map path or
"made">: [[kind, path, [who, ...]], ...]}, "made": <level>}`` -- *made* is a
level that names a missing file of every kind the scan knows.
"""
import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))
OUT = os.path.normpath(os.path.join(HERE, '..', 'fixtures', 'missing_scan.json'))
MAPS = ('maps/_SHOWCASE.json', 'fio-rs/diff/maps/brush_groups.json',
        'fio-rs/diff/fixtures/play_inputs/maps/looks.json')


def made():
    from editor.things import (Decal, LevelChanger, Light, LogicCamera, LogicGate, Monster,
                               PlayerStart, Portal, Speaker)
    from engine.effect_entity import Effect
    from engine.prop_entity import Prop
    from tests.helpers.worlds import box_brush, level_data, make_thing
    boxes = [box_brush('wall', (0, 0, 0), textures={
        'north': 'gone/a.jpg', 'south': 'gone/a.jpg', 'east': 'caulk.jpg', 'top': '../../x.png'}),
        box_brush('', (0, 0, 0), textures={'north': 'gone/a.jpg', 'west': 'gone/b.jpg'})]
    sky = {'keyframes': [{'name': 'a', 'sky_image': 'assets/backgrounds/no_day.webp'},
                         {'name': 'b', 'sky_image': '//host/x.webp'}, {'name': 'c'}]}
    things = [
        make_thing(PlayerStart, 'spawn', sky_image='assets/backgrounds/none.webp', sky_cycle=sky),
        make_thing(Monster, 'imp', monster_type='nobody'),
        make_thing(Monster, 'odd', monster_type='human', variant='nosuch',
                   custom_dead='assets/sprites/monsters/lost.png'),
        make_thing(Monster, 'plain'),
        make_thing(Prop, 'crate', render_mode='model', model_path='assets/models/nope.obj'),
        make_thing(Prop, 'bare', render_mode='model', model_path='nope_too.glb'),
        make_thing(Prop, 'painted', render_mode='model', model_path='Oil_Drum.obj',
                   texture='no_paint.png'),
        make_thing(Prop, 'flat', render_mode='billboard', sprite_path='assets/sprites/none.png'),
        make_thing(Speaker, 'horn', sound_file='nothing.wav'),
        make_thing(Speaker, 'band', sound_file='music/nothing.ogg'),
        make_thing(Speaker, 'bad', sound_file='../secret.wav'),
        make_thing(Portal, 'door', transit_sound='whoosh_none.wav'),
        make_thing(Decal, 'sign', texture='no_sign.png', text='hi', font='O.K. Retro'),
        make_thing(Effect, 'fire', effect_type='FIRE'),
        make_thing(Effect, 'gif', effect_type='CUSTOM', custom_gif='assets/effects/none.gif'),
        make_thing(Light, 'lamp', cookie_enabled=True, cookie_texture='assets/cookies/none.png'),
        make_thing(Light, 'lamp2', cookie_enabled='no', cookie_texture='assets/cookies/none2.png'),
        make_thing(Light, 'follow', colour_from_texture=' gone/colours.png '),
        make_thing(LevelChanger, 'exit', target_map='nowhere'),
        make_thing(LevelChanger, 'climb', target_map='../nowhere'),
        make_thing(LogicCamera, 'film', cutscene_file='cutscenes/none.json'),
        make_thing(LogicCamera, 'out', cutscene_file='maps/none.json'),
        make_thing(LogicGate, 'gate', logic_type='nand'),
    ]
    items = {'custom1': {'name': 'Zap', 'kind': 'weapon', 'world_sprite': 'assets/sprites/zap.png',
                         'hud_sprite': 'assets/sprites/zap_hud.png'}}
    return level_data(brushes=boxes, things=things, items=items)


def main():
    os.chdir(REPO)
    sys.path.insert(0, REPO)
    from PyQt5.QtWidgets import QApplication
    app = QApplication.instance() or QApplication([])     # noqa: F841
    from editor.editor_state import EditorState
    from engine import missing_files, missing_scan
    missing_files.set_sink(lambda category, line: None)
    level = json.loads(json.dumps(made()))
    out = {'made': level, 'maps': {}}
    for name in ('made',) + MAPS:
        state = EditorState()
        data = level
        if name != 'made':
            with open(name, encoding='utf-8') as handle:
                data = json.load(handle)
        state.load_from_data(data) if hasattr(state, 'load_from_data') else state.load_level_data(data)
        missing_files.clear_missing()
        missing_scan.scan_world(state)
        out['maps'][name] = [[r.kind, r.path, r.wanted_by] for r in missing_files.missing_files()]
        print(name, len(out['maps'][name]))
    with open(OUT, 'w', encoding='utf-8', newline='\n') as handle:
        json.dump(out, handle, indent=1)
        handle.write('\n')
    return 0


if __name__ == '__main__':
    code = main()
    sys.stdout.flush()
    os._exit(code)
