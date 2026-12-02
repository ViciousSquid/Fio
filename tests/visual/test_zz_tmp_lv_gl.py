import numpy as np, pytest
from PIL import Image
from tests.helpers import gl as glh
pytestmark = [pytest.mark.gl]
OUT = '/tmp/claude-0/-workspace-Fio/18b61208-a20f-51e7-9f16-af07e3e72dad/scratchpad/lv'
W, H = 400, 260

class _Clock:
    @staticmethod
    def perf_counter(): return 3.0

@pytest.fixture(autouse=True)
def _clock(monkeypatch):
    import engine.renderer.hd_high.environment as e
    monkeypatch.setattr(e, "time", _Clock)

def world(falloff=None, source=(0.0, 0.0, 0.0)):
    from editor.things import LightVolume, Light
    from tests.helpers.worlds import box_brush, make_thing
    b = [box_brush('floor', (0, -16, 0), (2000, 32, 2000)),
         box_brush('back', (0, 200, -400), (2000, 400, 32)),
         box_brush('pillar', (-150, 100, -100), (60, 200, 60))]
    things = []
    if falloff:
        v = LightVolume.from_bounds((-400, 0, -400), (100, 300, 200), falloff=falloff,
                                    intensity=1.5, colour=[255, 200, 140],
                                    source_offset=list(source))
        things.append(v)
    return b, things

def frame(ctx, r, w):
    import glm, OpenGL.GL as gl
    from engine.view_distance import ViewDistance
    r.view_distance = ViewDistance(6000.0)
    if getattr(r, 'hd', False): r.depth_prepass = 'on'
    eye = glm.vec3(300, 500, 900)
    proj = glm.perspective(glm.radians(60.0), W / H, 1.0, 6000.0)
    view = glm.lookAt(eye, glm.vec3(-100, 50, -100), glm.vec3(0, 1, 0))
    brushes, things = w
    cfg = glh.render_config(all_brushes=brushes, all_things=things, all_lights=things,
                            play_mode=True, time=3.0)
    ctx.bind(); gl.glClearColor(0, 0, 0, 1)
    with glh.no_gl_errors('lv'):
        r.render_scene(proj, view, eye, None, cfg, brush_slots=cfg['all_brush_slots'])
        gl.glFinish()
    return ctx.read_pixels()

@pytest.mark.parametrize('name', ['Forward', 'HD_High'])
def test_shot(name):
    glh.reset_texture_cache()
    with glh.GLTestContext(W, H) as ctx:
        r = glh.make_renderer(name=name)
        try:
            imgs = [frame(ctx, r, world(f, src)) for f, src in
                    ((None, (0, 0, 0)), ('round', (0, 0, 0)), ('flat', (0, 0, 0)), ('flat', (150, 100, 200)))]
            print(name, 'volumes', r.shader_loader.volumes)
        finally:
            r.cleanup()
    Image.fromarray(np.concatenate([np.concatenate(imgs[:2], 1), np.concatenate(imgs[2:], 1)], 0)).save(f'{OUT}/smoke-{name}.png')
