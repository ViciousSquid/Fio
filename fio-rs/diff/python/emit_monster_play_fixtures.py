"""Emit whole Play sessions of monsters at work, every monster after each
tick: seeing, shooting and walking through open portal pairs
(`engine/portal_sight.py` and what `engine/monster_ai.py` does with it),
crossfire and infighting, flyers, knockback.

    PYTHONHASHSEED=0 QT_QPA_PLATFORM=offscreen \
        python fio-rs/diff/python/emit_monster_play_fixtures.py [names...]

Writes the scenario maps to `fio-rs/diff/maps/<name>.json` and, per map, a
fixture `fio-rs/diff/fixtures/monster_play/<name>.json`: after each tick
(`FioTestSession.step`: the logic tick, then the monster AI every other tick)
each monster (a list, `COLUMNS`: its AI state and `MonsterTable` row too),
the projectiles in flight, the player's place and health, the plugin events
of the portals, `portal_route_checks`; and the `ops` before each tick:
`input` (an I/O input), `knock` (`MonsterAI.knock_back`), `notarget`,
`set` (a property of a monster), `heal` (the player's health).

Scenes are listed at `scenarios`. Read by
`fio-rs/crates/fio-diff/tests/monster_play.rs`.
"""
import os, sys, json
HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))
os.chdir(REPO); sys.path.insert(0, REPO); sys.path.insert(0, os.path.join(REPO, 'tools'))

MAPS_OUT = os.path.join('fio-rs', 'diff', 'maps')
FIX_OUT = os.path.join('fio-rs', 'diff', 'fixtures', 'monster_play')
EVENTS = ('portal_transit', 'portal_exit_push', 'portal_monster_transit')
FACES = ('north', 'south', 'east', 'west', 'top', 'down')
COLUMNS = ('thing', 'x', 'y', 'z', 'angle', 'health', 'dead', 'awake', 'is_shooting', 'aggro',
           'icon', 'shoot_timer', 'patrol node', 'blocked', 'via', 'target', 'detour')
SPAWN = (5000.0, 40.0, 5000.0)


class Level:
    """A map being written: ids counted as things are added."""

    def __init__(self, name, start=SPAWN, angle=0, ticks=360, floor=True):
        self.name, self.ticks, self.n = name, ticks, 0
        self.brushes, self.script = [], {}
        self.things = [{'type': 'playerstart', 'pos': list(start), 'properties': {
            'type': 'playerstart', 'name': 'PlayerStart', 'primary': True, 'angle': angle,
            'id': '10000000-0000-4000-8000-000000000001'}, 'io_connections': []}]
        if floor:
            self.brush('floor', (0, -8, 0), (4096, 16, 4096))
            self.brush('floor2', (5000, -8, 5000), (512, 16, 512))

    def _id(self):
        self.n += 1
        return '20000000-0000-4000-8000-%012d' % self.n

    def _thing(self, kind, name, pos, props, over):
        p = dict({'type': kind, 'name': name, 'id': self._id(), 'io_enabled': True}, **props)
        p.update(over)
        t = {'type': kind, 'pos': list(pos), 'properties': p, 'io_connections': []}
        self.things.append(t)
        return t

    def brush(self, name, pos, size, **extra):
        b = {'name': name, 'pos': list(pos), 'size': list(size), 'id': self._id(),
             'textures': {f: 'Dev/512.jpg' for f in FACES}, 'is_trigger': False}
        b.update(extra)
        self.brushes.append(b)

    def monster(self, name, pos, team='', **over):
        return self._thing('monster', name, pos, {
            'monster_type': 'human', 'health': 300, 'damage': 5, 'triggered': False,
            'wake_on_sight': False, 'awake': True, 'sprite_width': 128, 'sprite_height': 192,
            'sight': 1024, 'non_hostile': False, 'patrol': False, 'variant': 'variant1',
            'angle': 0.0, 'team': team}, over)

    def flyer(self, name, pos, team='', **over):
        return self.monster(name, pos, team, **dict(
            {'monster_type': 'flying', 'sprite_height': 128}, **over))

    def portal(self, name, pos, target, yaw=0.0, pitch=0.0, width=200, height=256, **over):
        return self._thing('portal', name, pos, {
            'portal_target': target, 'width': width, 'height': height,
            'rotation': [yaw, pitch, 0], 'angle': yaw, 'active': True, 'color': [255, 255, 255],
            'show_rim': False, 'parent_mover': '', 'parent_offset': [0, 0, 0],
            'parent_local_pos': None, 'parent_local_yaw': 0, 'portal_direction': 'both',
            'shimmer': 'feather', 'shimmer_pulse': True, 'glasses': False,
            'fade_distance': 2048.0, 'transit_sound': '', 'auto_open': False,
            'auto_open_distance': 512.0}, over)

    def node(self, name, pos, next_node='', **over):
        return self._thing('path_node', name, pos, {
            'radius': 48.0, 'show_radius': False, 'affects_type': 'both',
            'next_node': next_node, 'wait_time': 0.0, 'speed': 1.0}, over)

    def at(self, tick, *op):
        self.script.setdefault(tick, []).append(list(op))

    def doc(self):
        return {'version': 5, 'brushes': self.brushes, 'things': self.things}


def scenarios():
    """* `portal_monsters_chase`: a wall between the player and three
      hunters (walker, flyer, one with a named target); a pair standing in
      the wall. Hunters shoot through its two legs, walk through and go on;
      the pair is closed and opened by I/O.
    * `portal_monsters_blocked`: the exit leg is walled, the target in plain
      sight: straight shots, while they walk at the entrance.
    * `portal_monsters_turned`: a pair whose portals face different ways
      (and a slab across one side of its mouth); two teams
      shooting and walking through it, a bystander in the line of fire.
    * `portal_monsters_refused`: an aperture too low for walkers: they hold
      at it; others are knocked through a good pair (flung through turned).
    * `portal_monsters_patrol`: portal-aware walkers and a flyer to
      PathNodes behind walls; two pairs, one closed and opened, one carried
      by a mover; one monster not portal-aware beside them.
    * `portal_monsters_gravity`: a pair in a room pulled to its ceiling and
      one pulled east.
    * `portal_monsters_notarget`: `notarget` on and off by a pair.
    * `monsters_crossfire`: 12 monsters between each other and the player
      (the scalar walk), then infighting, deaths.
    * `monsters_crossfire_crowd`: 48, over the table's row query's count.
    * `monsters_flyers`: flyers over steps, under a low ceiling, against
      pillars, biting, dying in the air, in two teams.
    * `monsters_knockback`: knocks into walls, corners, off a ledge, fast,
      twice, on sleeping, hidden, dead monsters and flyers over a step.
    """
    out = []

    lv = Level('portal_monsters_chase', start=(700.0, 40.0, 150.0), ticks=600)
    lv.brush('behind', (300, 200, -16), (1400, 400, 32))
    lv.brush('between', (340, 200, 500), (32, 400, 1000))
    lv.portal('A', (0, 128, 0), 'B')
    lv.portal('B', (700, 128, 0), 'A')
    lv.monster('Hunter', (-20, 96, 300))
    lv.flyer('Flyer', (60, 230, 330))
    lv.monster('Late', (-260, 96, 640), wake_on_sight=True, awake=False)
    lv.monster('Named', (40, 96, 560), target_name='Mark')
    lv.monster('Bystander', (690, 96, 260), non_hostile=True, health=12)
    lv.node('Mark', (720, 64, 200))
    lv.at(150, 'input', 'A', 'Disable', '')
    lv.at(210, 'input', 'A', 'Enable', '')
    lv.at(200, 'heal', 100)
    lv.at(400, 'heal', 100)
    out.append(lv)

    lv = Level('portal_monsters_blocked', start=(600.0, 40.0, 300.0), ticks=300)
    lv.brush('exit', (600, 150, 150), (100, 300, 16))
    lv.portal('A', (0, 128, 0), 'B')
    lv.portal('B', (600, 128, 0), 'A')
    lv.monster('Walker', (0, 96, 200))
    lv.flyer('Flyer', (30, 140, 260))
    lv.monster('Scalar', (-60, 96, 260), target_name='Mark')
    lv.node('Mark', (600, 64, 300))
    out.append(lv)

    lv = Level('portal_monsters_turned', ticks=600)
    lv.brush('wall', (0, 200, -16), (1600, 400, 32))
    lv.brush('far', (-516, 200, -700), (32, 400, 1300))
    lv.brush('slab', (120, 60, 90), (60, 120, 40))
    lv.portal('In', (0, 140, 0), 'Out', yaw=0.0)
    lv.portal('Out', (-500, 140, -500), 'In', yaw=90.0)
    lv.monster('Red1', (0, 96, 380), 'red')
    lv.monster('Red2', (110, 96, 520), 'red', damage=40)
    lv.monster('Grey', (0, 96, 230), health=60, non_hostile=True)
    lv.monster('Blue1', (-200, 96, -500), 'blue')
    lv.flyer('Blue2', (-60, 180, -470), 'blue', health=20)
    lv.flyer('Red3', (-60, 260, 440), 'red')
    out.append(lv)

    lv = Level('portal_monsters_refused', start=(1200.0, 40.0, 500.0), ticks=480)
    lv.brush('wall', (700, 300, -16), (2600, 600, 32))
    lv.brush('between', (900, 300, 700), (32, 600, 1400))
    lv.portal('Low', (0, 50, 0), 'LowOut', width=160, height=100)
    lv.portal('LowOut', (1200, 50, 0), 'Low', width=160, height=100)
    lv.portal('Good', (500, 128, 0), 'GoodOut', width=220)
    lv.portal('GoodOut', (1700, 128, 900), 'Good', yaw=200.0, width=220)
    lv.monster('Holder', (10, 96, 300))
    lv.monster('Holder2', (-70, 96, 420), target_name='Mark')
    lv.node('Mark', (1190, 64, 400))
    lv.monster('Flung', (500, 96, 260), non_hostile=True)
    lv.flyer('Flung2', (540, 110, 330), non_hostile=True)
    lv.at(30, 'knock', 'Flung', 0.1, -1.0, 2100.0)
    lv.at(60, 'knock', 'Flung2', 0.0, -1.0, 2700.0)
    lv.at(200, 'heal', 100)
    lv.at(300, 'input', 'Low', 'Disable', '')
    out.append(lv)

    lv = Level('portal_monsters_patrol', ticks=900)
    lv.brush('wall', (0, 200, 0), (2400, 400, 32))
    lv.portal('A', (-600, 128, 17), 'B')
    lv.portal('B', (-600, 128, -500), 'A', yaw=180.0)
    lv.portal('C', (700, 128, 17), 'D')
    lv.portal('D', (900, 160, -600), 'C', yaw=180.0, parent_mover='Carrier')
    lv.brush('Carrier', (900, 160, -580), (240, 320, 16), is_mover=True, start_on=True,
             speed=40.0, distance=150.0, direction=[1, 0, 0], io_enabled=True)
    lv.node('N1', (-500, 96, -900), 'N2', wait_time=0.4)
    lv.node('N2', (-560, 96, 700), 'N1')
    lv.node('N3', (860, 96, -1000), 'N4', radius=80.0)
    lv.node('N4', (700, 96, 800), 'N3')
    lv.node('Near', (-200, 96, 500))
    lv.monster('Aware', (-640, 96, 500), patrol=True, patrol_target='N1', portal_aware=True)
    lv.monster('Beside', (-350, 96, 200), patrol=True, patrol_target='N1', portal_aware=True)
    lv.monster('Plain', (-900, 96, 400), patrol=True, patrol_target='N1')
    lv.flyer('AwareFly', (640, 260, 600), patrol=True, patrol_target='N3', portal_aware=True)
    lv.monster('Carried', (760, 96, 500), patrol=True, patrol_target='N3', portal_aware=True)
    lv.at(100, 'input', 'B', 'Disable', '')
    lv.at(220, 'input', 'B', 'Enable', '')
    lv.at(700, 'set', 'Aware', 'portal_aware', False)
    out.append(lv)

    lv = Level('portal_monsters_gravity', ticks=480)
    for k, (x, way) in enumerate(((-900, 'up'), (900, 'east'))):
        lv.brush('roof%d' % k, (x, 716, 600), (1400, 32, 1400))
        lv.brush('back%d' % k, (x, 350, -16), (1400, 700, 32))
        lv.brush('east%d' % k, (x + 640, 350, 600), (32, 700, 1200))
        lv.brush('west%d' % k, (x - 640, 350, 600), (32, 700, 1200))
        lv.brush('mid%d' % k, (x, 350, 560), (32, 700, 900))
        lv.brush('Pull%d' % k, (x, 350, 600), (1240, 700, 1200), is_gravity_volume=True,
                 gravity_direction=way, gravity_strength=1.0, gravity_enabled=True,
                 gravity_blend_time=0.4, gravity_reorient=True, io_enabled=True)
        y = 560 if way == 'up' else 300
        lv.portal('A%d' % k, (x - 300, y, 0), 'B%d' % k, width=260, height=300)
        lv.portal('B%d' % k, (x + 300, y, 0), 'A%d' % k, width=260, height=300)
        lv.monster('Red%d' % k, (x - 300, 400, 170), 'red%d' % k)
        lv.monster('Blue%d' % k, (x + 300, 380, 150), 'blue%d' % k)
        lv.flyer('Fly%d' % k, (x - 260, 420, 210), 'red%d' % k)
    out.append(lv)

    lv = Level('portal_monsters_notarget', start=(700.0, 40.0, 150.0), ticks=360)
    lv.brush('behind', (300, 200, -16), (1400, 400, 32))
    lv.brush('between', (340, 200, 500), (32, 400, 1000))
    lv.portal('A', (0, 128, 0), 'B')
    lv.portal('B', (700, 128, 0), 'A')
    lv.monster('Hunter', (-20, 96, 300), patrol=True, patrol_target='N1', portal_aware=True)
    lv.flyer('Flyer', (60, 230, 330))
    lv.node('N1', (650, 96, 700))
    lv.at(60, 'notarget', True)
    lv.at(200, 'notarget', False)
    out.append(lv)

    lv = Level('monsters_crossfire', start=(0.0, 40.0, -300.0), ticks=600)
    for k in range(12):
        lv.monster('M%d' % k, (-280 + 70 * (k % 4) + 13 * (k // 4), 96, 60 + 150 * (k // 4)),
                   ('', 'a', '', 'b')[k % 4] if k % 3 else '',
                   health=30 + 7 * k, damage=9 + k)
    lv.at(100, 'set', 'M3', 'hidden', True)
    lv.at(200, 'set', 'M3', 'hidden', False)
    for t in range(60, 600, 60):
        lv.at(t, 'heal', 100)
    out.append(lv)

    lv = Level('monsters_crossfire_crowd', start=(0.0, 40.0, -300.0), ticks=420)
    for k in range(48):
        lv.monster('M%d' % k, (-430 + 120 * (k % 8), 96, 40 + 110 * (k // 8)),
                   ('', 'a', '', 'b', 'c')[k % 5], health=20 + 3 * k, damage=4 + k % 7,
                   monster_type='flying' if k % 11 == 5 else 'human')
    for t in range(20, 420, 20):
        lv.at(t, 'heal', 100)
    out.append(lv)

    lv = Level('monsters_flyers', start=(0.0, 40.0, -300.0), ticks=600)
    lv.brush('step1', (-300, 30, 200), (200, 60, 200))
    lv.brush('step2', (-300, 70, 0), (200, 140, 160))
    lv.brush('lid', (300, 230, 150), (400, 20, 500))
    lv.brush('pillar', (0, 200, 60), (60, 400, 60))
    lv.brush('sill', (700, 90, 0), (40, 180, 500))
    lv.flyer('Low', (-300, 140, 420))
    lv.flyer('Lid', (300, 120, 520))
    lv.flyer('Pillar', (0, 150, 400))
    lv.flyer('Sill', (980, 90, 20))
    lv.flyer('High', (-520, 700, 200), sprite_height=96)
    lv.flyer('Biter', (40, 90, -230), damage=3)
    lv.flyer('Sprite', (-120, 300, 260), projectile_sprite='assets/sprites/x.png')
    lv.flyer('Dying', (520, 500, 420), 'r', health=20)
    lv.monster('Foe', (700, 96, 480), 'b', damage=30)
    lv.flyer('Asleep', (-900, 200, 700), awake=False, wake_on_sight=True)
    for t in range(60, 600, 60):
        lv.at(t, 'heal', 100)
    out.append(lv)

    lv = Level('monsters_knockback', ticks=360)
    lv.brush('wall', (0, 150, -16), (1200, 300, 32))
    lv.brush('side', (616, 150, 300), (32, 300, 664))
    lv.brush('ledge', (-900, 50, 400), (400, 100, 400))
    lv.monster('Wall', (-300, 96, 300), non_hostile=True)
    lv.monster('Corner', (400, 96, 300), non_hostile=True)
    lv.monster('Slide', (0, 96, 220), non_hostile=True)
    lv.monster('Ledge', (-900, 196, 400), non_hostile=True)
    lv.monster('Fast', (-300, 96, 900), non_hostile=True)
    lv.monster('Twice', (300, 96, 900), non_hostile=True)
    lv.monster('Sleeper', (0, 96, 1300), awake=False, triggered=True)
    lv.monster('Hidden', (300, 96, 1300), hidden=True)
    lv.monster('Dead', (600, 96, 1300))
    lv.at(23, 'set', 'Dead', 'dead', True)
    lv.flyer('Fly', (-600, 80, 400), non_hostile=True)
    lv.monster('Hit', (900, 96, 900), 'x')
    lv.monster('Hitter', (900, 96, 1400), 'y')
    for t, name, dx, dz, speed in (
            (10, 'Wall', 0.0, -1.0, 700.0), (10, 'Corner', 1.0, -1.0, 900.0),
            (12, 'Slide', 1.0, -0.5, 600.0), (14, 'Ledge', 1.0, 0.2, 800.0),
            (15, 'Fast', 0.0, -1.0, 9000.0), (16, 'Twice', 1.0, 0.0, 300.0),
            (22, 'Twice', -1.0, 1.0, 500.0), (24, 'Sleeper', 1.0, 0.0, 400.0),
            (24, 'Hidden', 1.0, 0.0, 400.0), (24, 'Dead', 1.0, 0.0, 400.0),
            (30, 'Fly', -1.0, 0.0, 900.0), (40, 'Hit', 0.3, -1.0, 500.0),
            (90, 'Fly', 1.0, 0.0, 50.0), (90, 'Wall', 0.0, 0.0, 500.0),
            (92, 'Wall', 1.0, 0.0, -5.0), (100, 'Corner', -1.0, 0.1, 15.0)):
        lv.at(t, 'knock', name, dx, dz, speed)
    out.append(lv)
    return out


def apply(session, ops):
    logic = session.logic
    named = {t.properties.get('name'): t for t in session.state.things}
    for op in ops:
        kind = op[0]
        if kind == 'input':
            logic.io_manager._execute_input(op[1], op[2], op[3], 'console')
        elif kind == 'knock':
            logic.monster_ai.knock_back(named[op[1]], *op[2:])
        elif kind == 'notarget':
            logic.player_runtime.notarget = op[1]
        elif kind == 'set':
            named[op[1]].properties[op[2]] = op[3]
        elif kind == 'heal':
            logic.player_runtime.player_health = op[1]


def snapshot(session, things, events):
    logic = session.logic
    ai, player = logic.monster_ai, logic.player_runtime
    t = ai.table
    rows = []
    for k, m in enumerate(things):
        p = m.properties
        if p.get('type') != 'monster':
            continue
        st = ai.monster_states.get(id(m)) or {}
        row = t.row_of.get(id(m))
        seen = row is not None and row < t.count
        rows.append([
            k, *(float(v) for v in m.pos), float(p.get('angle', 0.0)), p.get('health'),
            *(int(bool(p.get(f))) for f in ('dead', 'awake', 'is_shooting', '_aggro_target')),
            p.get('alert_icon'), st.get('shoot_timer'), st.get('patrol_chain_idx', 0),
            st.get('patrol_blocked_count', 0),
            int(t.portal_via[row]) if seen else -1, int(t.target[row]) if seen else -2,
            st.get('detour_node') or '',
        ])
    shots = logic.combat_runtime._monster_projectiles
    n = shots.count
    pos = player.player.pos
    return {
        'monsters': rows,
        'shots': [[float(v) for v in (*shots.pos[i], *shots.vel[i], shots.damage[i],
                                      shots.lifetime[i])] for i in range(n)],
        'player': [float(pos.x), float(pos.y), float(pos.z)],
        'health': float(player.player_health), 'dead': bool(player.player_dead),
        'routes': ai.portal_route_checks, 'events': events,
    }


def main():
    from PyQt5.QtWidgets import QApplication
    from tests.helpers.session import FioTestSession
    app = QApplication.instance() or QApplication([])
    os.makedirs(MAPS_OUT, exist_ok=True)
    os.makedirs(FIX_OUT, exist_ok=True)
    only = sys.argv[1:]
    for lv in scenarios():
        if only and lv.name not in only:
            continue
        path = os.path.join(MAPS_OUT, lv.name + '.json')
        with open(path, 'w') as f:
            json.dump(lv.doc(), f, indent=1)
        session = FioTestSession(app, path, size=(160, 120))
        session.publish()
        things = session.state.things
        session.logic.threaded_ai = False
        session.start_play()
        seen = []

        def listener(kind):
            def on(ev):
                got = [kind]
                for key in ('monster', 'portal_from', 'portal_to', 'portal'):
                    if key in ev.data:
                        got.append(things.index(ev.data[key]))
                seen.append(got)
            return on
        for kind in EVENTS:
            session.logic.plugins.events.on(kind, listener(kind))
        ticks = [snapshot(session, things, [])]
        ops = []
        for tick in range(lv.ticks):
            now = lv.script.get(tick, [])
            ops.append(now)
            apply(session, now)
            seen.clear()
            session.step(1)
            ticks.append(snapshot(session, things, list(seen)))
        with open(os.path.join(FIX_OUT, lv.name + '.json'), 'w') as f:
            json.dump({'level': path, 'columns': COLUMNS, 'ops': ops, 'ticks': ticks}, f, separators=(',', ':'))
        name_of = lambda k: things[k].properties.get('name')
        print(lv.name, 'shots', sum(len(t['shots']) for t in ticks),
              'routes', ticks[-1]['routes'], 'player', ticks[-1]['health'], ticks[-1]['dead'],
              'via ticks', sum(m[14] >= 0 for t in ticks for m in t['monsters']))
        for t, tick in enumerate(ticks):
            for e in tick['events']:
                print('   ', t, e[0], [name_of(k) for k in e[1:]])
        for m in ticks[-1]['monsters'][:14]:
            print('   ', name_of(m[0]), 'health', m[5], m[6:10], [round(v, 1) for v in m[1:4]],
                  'chain', m[12], 'blocked', m[13])
        session.stop_play()
        session.close()


main()
sys.stdout.flush()
os._exit(0)
