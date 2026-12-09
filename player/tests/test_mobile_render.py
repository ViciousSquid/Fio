"""Quality levels: resolution, horizon and the settings Classic is made with."""
from dataclasses import replace

from player.render.quality import MOBILE, REFERENCE
from player.platform.adaptive import AdaptiveResolution
from player.main import parse_args


def test_capped_frame_cadence_can_recover_resolution_and_slower_cadence_reduces_it():
    controller = AdaptiveResolution(scale=.6)
    for _ in range(130):
        controller.submit_frame(1000/60)
    assert controller.scale > .6
    for _ in range(130):
        controller.submit_frame(1000/30)
    assert controller.scale == .5


def test_android_automatically_enables_mobile_quality():
    from types import SimpleNamespace
    from unittest.mock import patch
    from player.app import FioPlayerApp
    for android, expected in ((True,MOBILE),(False,REFERENCE)):
        with patch('player.app.is_android',return_value=android):
            with patch('player.render.renderer.GLESRenderer') as renderer:
                app = FioPlayerApp()
                app._on_gl_ready(SimpleNamespace(width=128,height=128))
                assert renderer.call_args.kwargs['quality'] == expected


def test_phase_shifted_gifs_decode_sequentially_and_keep_bounded_caches():
    import io
    from unittest.mock import patch
    from PIL import Image, GifImagePlugin
    from player.render.assets import GifFrames
    raw = io.BytesIO()
    images = [Image.new('RGB',(4,4),(20*i,0,0)) for i in range(12)]
    images[0].save(raw,format='GIF',save_all=True,append_images=images[1:],duration=100,loop=0)
    frames = GifFrames(raw.getvalue())
    original = GifImagePlugin.GifImageFile._seek
    seeks = []
    def counted(source, frame, *args, **kwargs):
        seeks.append(frame)
        return original(source,frame,*args,**kwargs)
    with patch.object(GifImagePlugin.GifImageFile,'_seek',counted):
        for index in range(6):
            for phase, offset in ((0.,0),(.5,6)):
                image = frames.get_frame(index+offset,phase)
                assert image.getpixel((0,0)) == (20*(index+offset),0,0,255)
    assert len(seeks) < 30, 'Phase-shifted instances repeatedly rewound the GIF'
    assert len(frames.recent) <= 4
    for index in range(20):
        frames.get_frame(index%12,index/21)
    assert len(frames.cursors) <= 8


def test_quality_levels_and_explicit_fixed_resolution_cli():
    """Mobile draws at native resolution, without adapting, to the
    desktop's horizon: it differs from reference only in Classic's settings."""
    assert MOBILE.render_scale == REFERENCE.render_scale == 1.0
    assert not MOBILE.adaptive
    assert MOBILE.view_distance == REFERENCE.view_distance == 4096.0
    assert MOBILE.classic_settings and not REFERENCE.classic_settings
    assert parse_args(['--quality','mobile','--render-scale','.5']).render_scale == .5
    assert replace(MOBILE, adaptive=True).render_scale == 1.0


def test_classic_is_made_with_the_level_s_settings():
    """Mobile: Classic's low-power lighting and small maps; reference:
    Classic's own defaults (nothing set), as on desktop."""
    from player.render.classic_view import settings
    from player.render.renderer import GLESRenderer
    mobile = settings(GLESRenderer(quality=MOBILE).classic.renderer_settings)
    assert mobile.getboolean('Renderer', 'lowpower_mode')
    assert mobile.getint('Renderer', 'shadow_map_size') == 512
    assert dict(settings(GLESRenderer(quality=REFERENCE).classic.renderer_settings)['Renderer']) == {}


def test_each_level_s_horizon_is_set_on_every_world_it_plays():
    """Every level loaded (a replacement world included) is simulated and
    drawn to the quality's horizon; ViewDistance derives the far plane."""
    from types import SimpleNamespace
    from engine.logic_render import LogicRender
    from player.render.renderer import GLESRenderer
    for quality, horizon in ((MOBILE, 4096.), (REFERENCE, 4096.)):
        renderer = GLESRenderer(quality=quality)
        renderer.classic.use_package = lambda package: None
        for _ in range(2):
            runtime = LogicRender(None)
            renderer.load_scene({}, world=SimpleNamespace(logic=SimpleNamespace(render_runtime=runtime)))
            assert runtime.view_distance.far_plane == horizon


def test_a_world_is_always_drawn_offscreen_even_at_full_resolution():
    """Classic copies the scene with glCopyTexSubImage2D (water, glass),
    which a Mali-G715 refuses from the window surface: the world is drawn
    into the offscreen target at every scale, as the desktop draws it into
    a framebuffer object. With no world, nothing is drawn offscreen."""
    from types import SimpleNamespace
    from unittest.mock import MagicMock, patch
    from player.render.renderer import GLESRenderer
    renderer = GLESRenderer(quality=REFERENCE)          # 1.0, not adaptive
    renderer.classic = MagicMock()
    renderer._target = MagicMock()
    renderer.panel_width, renderer.panel_height = 2400, 1080
    with patch('player.render.renderer._gl', return_value=MagicMock()):
        renderer.render()
        renderer._target.begin.assert_not_called()
        renderer._scene = {'world': SimpleNamespace()}
        renderer.render({'fov': 70})
    renderer._target.begin.assert_called_once_with(2400, 1080)
    renderer._target.present.assert_called_once_with(2400, 1080)
    renderer.classic.render.assert_called_once()
