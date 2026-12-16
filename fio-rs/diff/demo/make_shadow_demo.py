"""Writes fio-rs/diff/demo/shadow_demo.json: physics_demo.json with both of
its lights casting shadows (the key light's map at 2048, the fill's at the
renderer's size, a softer filter), for watching point-light shadows follow
the bodies in Play: a post in front of the player start (a brush caster)
and one more ball dropped between the key light and the floor in view, so
its shadow runs across the floor as it falls.

Run: python3 fio-rs/diff/demo/make_shadow_demo.py
"""
import json
import os
import uuid

HERE = os.path.dirname(os.path.abspath(__file__))
NS = uuid.UUID('6f1c2a6e-0000-5000-8000-00000000f10d')
FACES = ('east', 'west', 'top', 'down', 'north', 'south')


def main():
    with open(os.path.join(HERE, 'physics_demo.json')) as f:
        level = json.load(f)
    for thing in level['things']:
        props = thing.get('properties', {})
        if thing.get('type') != 'light':
            continue
        props['casts_shadows'] = True
        if props.get('name') == 'key':
            props['shadow_map_size'] = 2048
        else:
            props['shadow_softness'] = 2.5
    level['brushes'].append({
        'id': str(uuid.uuid5(NS, 'shadow_post')),
        'name': 'post',
        'pos': [-450.0, 100.0, -1300.0],
        'size': [48.0, 200.0, 48.0],
        'textures': {face: 'Dev/512.jpg' for face in FACES},
        'is_trigger': False,
    })
    ball = next(t for t in level['things'] if t['properties'].get('name') == 'ball0')
    drop = json.loads(json.dumps(ball))
    drop['pos'] = [-500.0, 300.0, -1000.0]
    drop['properties']['name'] = 'shadow_ball'
    drop['properties']['id'] = str(uuid.uuid5(NS, 'shadow_ball'))
    level['things'].append(drop)
    with open(os.path.join(HERE, 'shadow_demo.json'), 'w') as f:
        json.dump(level, f, indent=1)
        f.write('\n')


if __name__ == '__main__':
    main()
