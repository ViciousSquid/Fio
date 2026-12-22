"""Emit how much of a cutscene's image shows and where (``image_opacity``,
``image_rect`` and ``normalise_image_event`` of ``engine/cutscene_images.py``)
for fio-diff's ``cutscene_images`` test.

Run from the Python Fio repository root:

    python fio-rs/diff/python/emit_cutscene_image_fixtures.py

Writes ``fio-rs/diff/fixtures/cutscene_images.json``: ``rects`` [placement,
size, iw, ih, vw, vh, x, y, w, h], ``opacity`` [event, elapsed, value],
``events`` [event, canonical event or null (refused)].
"""
import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))
OUT = os.path.normpath(os.path.join(HERE, '..', 'fixtures', 'cutscene_images.json'))


def main():
    os.chdir(REPO)
    sys.path.insert(0, REPO)
    from engine import cutscene_images as ci
    out = {'rects': [], 'opacity': [], 'events': []}
    for placement in ci.PLACEMENTS + ('odd',):
        for size in (0.05, 0.333, 0.5, 1.0):
            for iw, ih in ((640, 480), (3, 1001), (1001, 3), (1, 1), (0, 5)):
                for vw, vh in ((1280, 720), (801, 599), (333, 777)):
                    out['rects'].append([placement, size, iw, ih, vw, vh,
                                         *ci.image_rect(placement, size, iw, ih, vw, vh)])
    for event in ({'time': 1.0, 'duration': 4.0, 'fade_in': 0.5, 'fade_out': 1.5},
                  {'time': 0.0, 'duration': 1.0},
                  {'time': 0.25, 'duration': 1.0, 'fade_in': 0.7, 'fade_out': 0.7}):
        for k in range(0, 60):
            out['opacity'].append([event, k / 10.0, ci.image_opacity(event, k / 10.0)])
    good = 'assets/sprites/light.png'
    for event in (
            {'image': good}, {'image': ' assets\\sprites\\.\\light.png '},
            {'image': good, 'time': -3, 'duration': 0, 'size': 9, 'placement': ' Top_Left '},
            {'image': good, 'time': '2', 'duration': 1, 'fade_in': 2, 'fade_out': 1,
             'placement': 'middle', 'size': 'x'},
            {'image': 'assets/sprites/none.png'}, {'image': '/etc/x.png'}, {'image': 'C:/x.png'},
            {'image': 'http://x/y.png'}, {'image': '//host/x.png'}, {'image': 7}, {},
            {'image': 'assets/../assets/sprites/light.png'}, {'image': 'maps/light.png'},
            {'image': 'assets/sounds/hit.mp3'}, {'image': 'assets/sprites/li\nght.png'}):
        try:
            made = ci.normalise_image_event(event, REPO)
        except ci.CutsceneImageError:
            made = None
        out['events'].append([event, made])
    with open(OUT, 'w', encoding='utf-8', newline='\n') as handle:
        json.dump(out, handle, separators=(',', ':'))
        handle.write('\n')
    return 0


if __name__ == '__main__':
    sys.exit(main())
