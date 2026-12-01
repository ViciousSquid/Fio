"""What a frame costs in the entity half of the engine: the render
publication (logic thread) and the entity passes (renderer).

    xvfb-run -a python tools/bench_entity_rows.py [--tree PATH] [--json OUT]
    python tools/bench_entity_rows.py --compare BEFORE.json AFTER.json

Measures, on whichever checkout ``--tree`` names (this one by default), so
two checkouts can be compared on the same machine:

**publish** -- ``LogicRender.prepare_render_state`` + the buffer swap, the
two render buffers' tables taking turns, in milliseconds a frame:

* ``editor still``: a world of brushes and entities, nothing changing;
* ``editor, filters``: the same with a filter group and a visgroup hidden;
* ``editor, cordon``: the same under a cordon;
* ``editor, neon``: with emissive Glow brushes (lights that are not entities);
* ``play still``: Play, nothing moving;
* ``play, collected``: Play with some Props collected;
* ``play, decals``: Play with blood decals on the walls;
* ``play, monsters move``: every monster moves every frame (the work that
  has to be done: nothing here may get slower).

**render** -- ``render_scene`` (Classic unless ``--renderer``), the two
tables taking turns, into a small target; ``glFinish`` is called outside the
timed part. **render, engine only** is the same frames with the time spent
inside the GL draw calls themselves taken out: on a software rasteriser
(Mesa llvmpipe, under xvfb) a draw call runs the vertex shader on the CPU
before it returns, which a GPU does not, so this is the figure that says
what the engine's own work costs:

* ``still``: nothing changes;
* ``camera``: the camera turns every frame;
* ``one moves``: one monster moves every frame;
* ``all move``: every monster moves every frame.

**lights** -- ``LightStream.select`` with two tables taking turns, in
microseconds a call.

Each figure is the median of the frames after a warm-up; ``min`` is the
fastest. Run the two checkouts alternately and compare the JSON files.
"""
import argparse
import json
import math
import os
import statistics
import sys
import time


def _args():
    parser = argparse.ArgumentParser(description=__doc__.split('\n')[0])
    parser.add_argument('--tree', default=None, help='checkout to measure')
    parser.add_argument('--json', default=None, help='write the figures here')
    parser.add_argument('--compare', nargs=2, metavar=('BEFORE', 'AFTER'))
    parser.add_argument('--renderer', default='Forward')
    parser.add_argument('--monsters', type=int, default=2000)
    parser.add_argument('--props', type=int, default=200)
    parser.add_argument('--lights', type=int, default=400)
    parser.add_argument('--brushes', type=int, default=2000)
    parser.add_argument('--frames', type=int, default=120)
    parser.add_argument('--skip-render', action='store_true')
    return parser.parse_args()


def _compare(before_path, after_path):
    with open(before_path) as handle:
        before = json.load(handle)
    with open(after_path) as handle:
        after = json.load(handle)
    print("%-34s %10s %10s %9s" % ("", "before", "after", "speed-up"))
    for section in before['figures']:
        unit = before['units'][section]
        print("%s (%s, median)" % (section, unit))
        for name, was in before['figures'][section].items():
            now = after['figures'].get(section, {}).get(name)
            if now is None:
                continue
            ratio = was['p50'] / now['p50'] if now['p50'] > 0 else float('inf')
            print("  %-32s %10.3f %10.3f %8.1fx" % (name, was['p50'], now['p50'], ratio))
    print("world: %s" % json.dumps(before['world']))


def _summary(samples):
    return {'p50': statistics.median(samples), 'min': min(samples)}


# -- the world ---------------------------------------------------------------------

REEL = 'assets/models/tape_reel_blue.glb'
DRUM = 'assets/models/Oil_Drum.obj'


def _grid(n, spacing, y, offset=0.0):
    side = int(math.ceil(math.sqrt(max(n, 1))))
    return [((i % side) * spacing + offset, y, (i // side) * spacing + offset)
            for i in range(n)]


def _world(args, neon=0):
    from editor.things import Light, Monster
    from engine.prop_entity import Prop
    from tests.helpers.worlds import box_brush, make_thing
    brushes = [box_brush("b%d" % i, pos, (40.0, 40.0, 40.0))
               for i, pos in enumerate(_grid(args.brushes, 96.0, 20.0))]
    brushes += [box_brush("neon%d" % i, pos, (16.0, 128.0, 16.0), shader='Glow',
                          emissive=True)
                for i, pos in enumerate(_grid(neon, 400.0, 200.0, 48.0))]
    monsters = [make_thing(Monster, "m%d" % i, pos)
                for i, pos in enumerate(_grid(args.monsters, 70.0, 60.0, 24.0))]
    lights = [make_thing(Light, "l%d" % i, pos)
              for i, pos in enumerate(_grid(args.lights, 300.0, 180.0, 10.0))]
    props = [Prop.for_model(REEL if i % 2 else DRUM, pos=list(pos),
                            properties={'scale': [1.5] * 3, 'collect_enabled': True})
             for i, pos in enumerate(_grid(args.props, 200.0, 70.0, 60.0))]
    return brushes, monsters, lights, props


# -- publish -----------------------------------------------------------------------

def _logic(brushes, things):
    from editor.editor_state import EditorState
    from engine.logic_thread import LogicThread
    from engine.threaded_game_state import ThreadedGameState
    state = EditorState()
    state.brushes = list(brushes)
    state.things = list(things)
    return LogicThread(ThreadedGameState(), state)


def _publish_frames(thread, frames, each=None):
    samples = []
    for frame in range(frames + 12):
        if each is not None:
            each(frame)
        started = time.perf_counter()
        thread.render_runtime.prepare_render_state()
        thread.game_state.request_swap()
        if frame >= 12:
            samples.append((time.perf_counter() - started) * 1000.0)
    return _summary(samples)


def _bench_publish(args):
    figures = {}
    brushes, monsters, lights, props = _world(args)
    things = monsters + lights + props

    thread = _logic(brushes, things)
    try:
        figures['editor still'] = _publish_frames(thread, args.frames)
        filters = thread.editor_state.view_filters
        filters.set_shown('water', False)
        group = filters.add_visgroup('bench', brushes[:50] + monsters[:50])
        filters.set_visgroup_visible(group, False)
        figures['editor, filters'] = _publish_frames(thread, args.frames)
        filters.set_visgroup_visible(group, True)
        filters.set_shown('water', True)
        filters.set_cordon(enabled=True, lo=(-100.0, -1000.0, -100.0),
                           hi=(3000.0, 1000.0, 3000.0))
        figures['editor, cordon'] = _publish_frames(thread, args.frames)
        filters.set_cordon(enabled=False)
    finally:
        thread.stop()

    neon_brushes, *_ = _world(args, neon=64)
    thread = _logic(neon_brushes, things)
    try:
        figures['editor, neon'] = _publish_frames(thread, args.frames)
    finally:
        thread.stop()

    thread = _logic(brushes, things)
    thread.session_runtime.apply_play_mode(True)
    try:
        figures['play still'] = _publish_frames(thread, args.frames)
        for prop in props[:20]:
            prop.properties['collect_collected'] = True
            thread.prop_runtime.collected_ids.add(id(prop))
        figures['play, collected'] = _publish_frames(thread, args.frames)
        for prop in props[:20]:
            prop.properties['collect_collected'] = False
            thread.prop_runtime.collected_ids.discard(id(prop))
        blood = thread.combat_runtime.blood
        now = time.perf_counter()
        for i in range(200):
            blood.add((float(i * 30), 50.0, 0.0), (0.0, 0.0, 1.0), 32.0, 8.0,
                      i % 4, now=now)
        figures['play, decals'] = _publish_frames(thread, args.frames)
        blood.clear()

        def move(frame):
            shift = 0.5 if frame % 2 else -0.5
            for monster in monsters:
                pos = monster.pos
                monster.pos = [pos[0] + shift, pos[1], pos[2]]
        figures['play, monsters move'] = _publish_frames(thread, args.frames, move)
    finally:
        thread.session_runtime.apply_play_mode(False)
        thread.stop()
    return figures


# -- render ------------------------------------------------------------------------

def _time_draw_calls():
    """Wrap every GL draw entry point the renderers call; returns a one-item
    list holding the seconds spent inside them."""
    import OpenGL.GL as gl
    from engine.renderer.core import raw_calls
    spent = [0.0]

    depth = [0]

    def timed(real):
        def call(*args, **kwargs):
            # Only the outermost wrapper counts: a raw helper that falls back
            # to the PyOpenGL entry point is inside one interval, not two.
            if depth[0]:
                return real(*args, **kwargs)
            depth[0] += 1
            started = time.perf_counter()
            try:
                return real(*args, **kwargs)
            finally:
                spent[0] += time.perf_counter() - started
                depth[0] -= 1
        return call

    wrapped = {}
    for name in dir(raw_calls):
        if name.startswith('draw_') and callable(getattr(raw_calls, name)):
            wrapped[getattr(raw_calls, name)] = timed(getattr(raw_calls, name))
    for module in list(sys.modules.values()):
        if not getattr(module, '__name__', '').startswith('engine.renderer'):
            continue
        for name, value in list(vars(module).items()):
            try:
                replacement = wrapped.get(value)
            except TypeError:
                continue
            if replacement is not None:
                setattr(module, name, replacement)
    for name in dir(gl):
        if name.startswith(('glDrawArrays', 'glDrawElements', 'glMultiDraw')):
            setattr(gl, name, timed(getattr(gl, name)))
    return spent


def _bench_render(args):
    import glm
    import numpy as np
    import OpenGL.GL as gl
    from engine.entity_table import EntityTable
    from engine.logic_render import LogicRender
    from engine.render_table import RenderTable
    from engine.row_list import RowList
    from tests.helpers import gl as glh

    brushes, monsters, lights, props = _world(args)
    things = RowList(monsters + lights + props)
    rows = RowList(brushes)
    figures = {}
    engine_only = {}
    culler = LogicRender.__new__(LogicRender)
    with glh.GLTestContext(96, 96) as context:
        renderer = glh.make_renderer(name=args.renderer)
        draws = _time_draw_calls()
        try:
            tables = [RenderTable(), RenderTable()]
            etables = [EntityTable(), EntityTable()]
            centre = 96.0 * math.sqrt(args.brushes) * 0.5
            projection = glm.perspective(glm.radians(70.0), 1.0, 1.0, 20000.0)
            state = {'frame': 0, 'angle': 0.0}

            def frame(turn=False):
                index = state['frame'] % 2
                state['frame'] += 1
                if turn:
                    state['angle'] += 0.01
                eye = glm.vec3(centre - 900.0, 700.0, centre - 900.0)
                target = glm.vec3(centre + 400.0 * math.sin(state['angle']), 0.0,
                                  centre + 400.0 * math.cos(state['angle']))
                view = glm.lookAt(eye, target, glm.vec3(0.0, 1.0, 0.0))
                table, etable = tables[index], etables[index]
                table.begin_frame(rows, 1)
                keep, shown = table.shown()
                visible = culler.cull_brushes(
                    table, culler.extract_frustum_planes(projection * view), keep)
                hidden = etable.begin_frame(things, 1)
                config = glh.render_config(
                    all_brushes=brushes, render_table=table, all_brush_slots=shown,
                    entity_table=etable, visible_thing_slots=etable.all_slots,
                    thing_hidden=hidden, brush_display_mode="Solid")
                context.bind()
                draws[0] = 0.0
                started = time.perf_counter()
                renderer.render_scene(projection, view, eye, None, config,
                                      brush_slots=visible)
                elapsed = (time.perf_counter() - started) * 1000.0
                gl.glFinish()
                return elapsed, elapsed - draws[0] * 1000.0

            def run(name, each=None, turn=False):
                for _ in range(10):
                    if each is not None:
                        each()
                    frame(turn)
                samples = []
                for _ in range(args.frames):
                    if each is not None:
                        each()
                    samples.append(frame(turn))
                figures[name] = _summary([total for total, _ in samples])
                engine_only[name] = _summary([engine for _, engine in samples])

            def move_one():
                pos = monsters[0].pos
                shift = 0.5 if state['frame'] % 2 else -0.5
                monsters[0].pos = [pos[0] + shift, pos[1], pos[2]]

            def move_all():
                shift = 0.5 if state['frame'] % 2 else -0.5
                for monster in monsters:
                    pos = monster.pos
                    monster.pos = [pos[0] + shift, pos[1], pos[2]]

            run('still')
            run('camera', turn=True)
            run('one moves', move_one)
            run('all move', move_all)
            image = context.read_pixels()
            assert int(np.asarray(image).max()) > 0, "the benchmark drew nothing"
        finally:
            renderer.cleanup()
    return figures, engine_only


# -- lights ------------------------------------------------------------------------

def _bench_lights(args):
    from editor.things import Light
    from engine.entity_table import EntityTable
    from engine.renderer.core.light_stream import LightStream
    from tests.helpers.worlds import make_thing
    lamps = [make_thing(Light, "s%d" % i, pos)
             for i, pos in enumerate(_grid(5000, 300.0, 100.0))]
    tables = []
    for _ in range(2):
        table = EntityTable()
        table.sync(lamps, epoch=1)
        tables.append(table)
    stream = LightStream()
    focus = (3000.0, 100.0, 3000.0)
    samples = []
    for frame in range(args.frames * 4 + 20):
        table = tables[frame % 2]
        started = time.perf_counter()
        stream.select(table, table.light_slots, focus)
        if frame >= 20:
            samples.append((time.perf_counter() - started) * 1e6)
    return {'two tables taking turns (5000 lights)': _summary(samples)}


def main():
    args = _args()
    if args.compare:
        _compare(*args.compare)
        return 0
    tree = os.path.abspath(args.tree or os.path.join(os.path.dirname(__file__), '..'))
    os.chdir(tree)
    sys.path.insert(0, tree)
    from PyQt5.QtWidgets import QApplication
    app = QApplication.instance() or QApplication([])      # noqa: F841
    figures = {'publish': _bench_publish(args), 'lights': _bench_lights(args)}
    units = {'publish': 'ms a frame', 'lights': 'us a call', 'render': 'ms a frame',
             'render, engine only': 'ms a frame'}
    if not args.skip_render:
        figures['render'], figures['render, engine only'] = _bench_render(args)
    result = {'tree': tree, 'units': units, 'figures': figures,
              'world': {'brushes': args.brushes, 'monsters': args.monsters,
                        'props': args.props, 'lights': args.lights,
                        'renderer': args.renderer}}
    for section, rows in figures.items():
        print("%s (%s)" % (section, units[section]))
        for name, value in rows.items():
            print("  %-40s p50 %9.3f   min %9.3f" % (name, value['p50'], value['min']))
    if args.json:
        with open(args.json, 'w') as handle:
            json.dump(result, handle, indent=1)
    return 0


if __name__ == '__main__':
    code = main()
    sys.stdout.flush()
    os._exit(code)
