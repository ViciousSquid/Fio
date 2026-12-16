"""Emit the Effect render-row fixtures for fio-diff: what the renderers read
of the Effects each frame, in Play sessions in which barrels explode, burn
and chain-react and Effects explode by their ``Explode`` input.

Run from the Python Fio repository root:

    PYTHONHASHSEED=0 QT_QPA_PLATFORM=offscreen \\
        python fio-rs/diff/python/emit_effect_render_fixtures.py

The sessions are the explosion fixtures' (``emit_explosion_fixtures.py``:
the same levels, scripts, pinned clock and seeded ``random``), so the Rust
side replays them with the explosions it already matches. After each tick's
publication (before the tick's scripted inputs, as the frame the renderer
borrows), from the published ``EntityTable`` at the tick's clock, this
records:

* per Effect row (slot order): its family, whether it is alive, its light
  (on, intensity, radius, colour: ``_advance_effects`` /
  ``_explosion_lights``, the flash) and its fire's flicker;
* the EXPLOSION instance rows (``renderer/forward/explosion_rows.py``,
  ``explosion_rows`` -- the HD renderer's module is the same file), sorted
  for a fixed camera;
* the particle emitter rows ``draw_particles_instanced`` builds (its column
  code, copied below: it is inside a GL draw);
* the fires' heat-haze rows (``core/heat_haze.haze_rows``);
* each FIRE's GIF frame (``draw_fire_effects_instanced``'s frame choice,
  copied below) of ``fire01.gif`` -- whose frame timings are recorded too.

Writes ``fio-rs/diff/fixtures/effect_render/<name>.json``.
"""
import json
import os
import random
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))
OUT = os.path.normpath(os.path.join(HERE, '..', 'fixtures', 'effect_render'))
sys.path.insert(0, HERE)

import emit_explosion_fixtures as ex  # noqa: E402

#: The camera the rows are sorted for (``camera_pos``).
CAMERA = (37.5, 40.0, 220.25)
#: Scenarios replayed (the explosion fixtures' names).
NAMES = ('barrel_chain', 'effect_explode', 'barrel_fuse', 'rocket')


def _f(v):
    return float(v)


def particle_rows(table, slots, now, origin, camera_pos):
    """``ForwardRenderer.draw_particles_instanced``'s rows (its column code,
    verbatim but for the GL calls)."""
    import numpy as np
    from engine import shaders
    from engine.effect_table import FAMILY_EXPLOSION, FAMILY_PARTICLES
    from engine.renderer.forward.passes import PassesMixin as P
    if not len(slots):
        return []
    slots = slots[table.effect_emitter[slots] != 0]
    if not len(slots):
        return []
    family = table.effect_type[slots]
    burst = family == FAMILY_EXPLOSION
    if burst.any():
        active = table.effect_active[slots]
        lives = P._PARTICLE_PRESET_LIVES[table.effect_emitter[slots]]
        since = now - table.effect_spawn_time[slots]
        playing = (active & (since >= 0.0)
                   & (since < lives * P.PARTICLE_BURST_WINDOW))
        burst_live = np.where(active, playing, table.effect_alive[slots])
        keep = np.where(burst, burst_live, table.effect_alive[slots])
    else:
        keep = table.effect_alive[slots]
    if not keep.all():
        slots, family, burst = slots[keep], family[keep], burst[keep]
    count = len(slots)
    if not count:
        return []
    if camera_pos is not None and count > 1:
        cx, _, cz = camera_pos
        dx = table.pos[slots, 0] - cx
        dz = table.pos[slots, 2] - cz
        order = np.argsort(-(dx * dx + dz * dz), kind='stable')
        slots, family, burst = slots[order], family[order], burst[order]
    data = np.zeros((count, 20), dtype=np.float32)
    params = table.effect_emitter_params[slots]
    wrap = shaders.PARTICLE_TIME_WRAP
    data[:, 0:3] = table.pos[slots]
    data[:, 3] = table.effect_seed[slots]
    data[:, 4] = table.effect_emitter[slots]
    data[:, 5] = np.rint(params[:, 0] * shaders.PARTICLES_PER_EMITTER)
    data[:, 6] = params[:, 1]
    data[:, 7] = np.where(
        burst,
        np.where(table.effect_preview[slots] & ~table.effect_active[slots],
                 2.0, 1.0),
        0.0)
    data[:, 8:10] = params[:, 2:4]
    data[:, 10] = np.mod(table.effect_spawn_time[slots] - origin, wrap)
    data[:, 11] = np.where(
        family == FAMILY_PARTICLES, 0.0,
        np.where(burst, P.PARTICLE_BURST_LIFT, P.PARTICLE_HOST_LIFT))
    data[:, 12:15] = table.effect_emitter_tint[slots]
    data[:, 15] = table.effect_light_enabled[slots]
    data[:, 16:19] = table.effect_light_color[slots]
    data[:, 19] = 0.0
    return [[_f(v) for v in row] for row in data.tolist()]


def fire_frames(table, slots, now, cumulative):
    """``draw_fire_effects_instanced``'s frame of each FIRE (kind 0) of
    variant 0 among *slots*: ``(slot, frame)``."""
    import numpy as np
    out = []
    effect_types = table.effect_type[slots]
    alive = table.effect_alive[slots]
    fire = slots[(effect_types == 0) & alive & (table.effect_fire_variant[slots] == 0)]
    if not len(fire):
        return out
    elapsed = np.maximum(now - table.effect_spawn_time[fire], 0.0).astype(np.float32, copy=False)
    local = np.mod(elapsed + table.effect_phase[fire] * cumulative[-1], cumulative[-1])
    index = np.searchsorted(cumulative, local, side='right')
    index = np.minimum(index, len(cumulative) - 1)
    return [[int(s), int(i)] for s, i in zip(fire.tolist(), index.tolist())]


def gif_cumulative(path):
    """``_load_fire_gif``'s frame timings (float32 cumulative)."""
    import numpy as np
    from PIL import Image, ImageSequence
    durations = []
    with Image.open(path) as gif:
        for frame in ImageSequence.Iterator(gif):
            try:
                durations.append(max(float(frame.info.get("duration", 100)) / 1000.0, 0.01))
            except (TypeError, ValueError):
                durations.append(0.1)
    return np.cumsum(np.asarray(durations, dtype=np.float32), dtype=np.float32)


def record(session, now, cumulative):
    import numpy as np
    from engine.renderer.forward.explosion_rows import as_float32, explosion_rows
    from engine.renderer.core.heat_haze import haze_rows
    from engine.effect_table import FAMILY_EXPLOSION
    with session.render_state() as frame:
        table = frame.entity_table
        slots = np.asarray(table.effect_slots, dtype=np.int32)
        things = session.logic.editor_state.things
        effects = []
        for slot in slots.tolist():
            effects.append({
                'name': str(things[slot].properties.get('name', '')),
                'family': int(table.effect_type[slot]),
                'alive': bool(table.effect_alive[slot]),
                'light_on': bool(table.light_enabled[slot]),
                'light': [_f(v) for v in table.light_params[slot, :2].tolist()],
                'light_colour': [_f(v) for v in table.light_color[slot].tolist()],
                'pos': [_f(v) for v in table.pos[slot].tolist()],
            })
        explosion = table.effect_type[slots] == FAMILY_EXPLOSION
        live = slots[explosion & table.effect_alive[slots]]
        rows = []
        if len(live):
            rows = as_float32(explosion_rows(
                table, live, (CAMERA[0], CAMERA[2]), ex.CLOCK_START)).tolist()
        haze = haze_rows(table, slots, (CAMERA[0], CAMERA[2]))
        return {
            'effects': effects,
            'explosions': [[_f(v) for v in row] for row in rows],
            'particles': particle_rows(table, slots, now, ex.CLOCK_START, CAMERA),
            'haze': [] if haze is None else [[_f(v) for v in r] for r in haze.tolist()],
            'fire_frames': fire_frames(table, slots, now, cumulative),
        }


def run(app, name, level, ticks, script, cumulative):
    import time
    import numpy as np
    import engine.entity_table as entity_table
    import engine.renderer.forward.passes as forward_passes
    import engine.renderer.core.heat_haze as heat_haze
    from tests.helpers.session import FioTestSession
    session = FioTestSession(app, level, size=(160, 120))
    real_clocks = time.perf_counter, time.monotonic
    clock = [ex.CLOCK_START]
    shots = set(script.get('shoot', ()))
    frames = []
    # The render clock's origin: Play's clock start (Rust's
    # `CLOCK_START`), so an Effect with no playback start animates from it.
    saved_origins = (entity_table._CLOCK_ORIGIN, forward_passes._CLOCK_ORIGIN,
                     heat_haze._CLOCK_ORIGIN)
    entity_table._CLOCK_ORIGIN = ex.CLOCK_START
    forward_passes._CLOCK_ORIGIN = ex.CLOCK_START
    heat_haze._CLOCK_ORIGIN = ex.CLOCK_START
    try:
        time.perf_counter = time.monotonic = lambda: clock[0]
        session.publish()
        random.seed(1234)
        np.random.seed(1234)
        session.start_play()
        logic = session.logic
        for tick in range(1, ticks + 1):
            clock[0] += ex.TICK
            shoot = tick in shots
            session.step(1, shoot=shoot)
            frame = {'t': tick, 'in': {'keys': '', 'mouse': [0.0, 0.0],
                                       'shoot': shoot, 'use': False}}
            frame['render'] = record(session, clock[0], cumulative)
            done = []
            for action in script.get(tick, ()):
                if action[0] == 'input':
                    _kind, target, input_name, parameter = action
                    logic.io_manager._execute_input(target, input_name, parameter, 'console')
                    done.append([target, input_name, parameter])
            if done:
                frame['io'] = done
            frames.append(frame)
    finally:
        time.perf_counter, time.monotonic = real_clocks
        (entity_table._CLOCK_ORIGIN, forward_passes._CLOCK_ORIGIN,
         heat_haze._CLOCK_ORIGIN) = saved_origins
        try:
            session.close()
        except AssertionError:
            pass
    return {'map': level, 'name': name, 'ticks': ticks, 'camera': list(CAMERA),
            'origin': ex.CLOCK_START, 'fire01': [_f(v) for v in cumulative.tolist()],
            'frames': frames}


def main():
    os.chdir(REPO)
    sys.path.insert(0, REPO)
    from PyQt5.QtWidgets import QApplication
    app = QApplication.instance() or QApplication([])
    ex.drums_as_cylinders()
    os.makedirs(OUT, exist_ok=True)
    cumulative = gif_cumulative('assets/textures/effects/fire01.gif')
    only = set(sys.argv[1:])
    for name, _brushes, _things, ticks, script in ex.scenarios():
        if name not in NAMES or (only and name not in only):
            continue
        # The explosion fixtures' own level (written by their emitter).
        level = 'fio-rs/diff/fixtures/explosions/maps/%s.json' % name
        result = run(app, name, level, ticks, script, cumulative)
        path = os.path.join(OUT, name + '.json')
        with open(path, 'w', encoding='utf-8', newline='\n') as handle:
            json.dump(result, handle, separators=(',', ':'))
            handle.write('\n')
        frames = result['frames']
        print("%-16s %4d ticks  explosion rows %d  particle rows %d  haze rows %d" % (
            name, ticks, sum(len(f['render']['explosions']) for f in frames),
            sum(len(f['render']['particles']) for f in frames),
            sum(len(f['render']['haze']) for f in frames)))
    return 0


if __name__ == '__main__':
    code = main()
    sys.stdout.flush()
    os._exit(code)
