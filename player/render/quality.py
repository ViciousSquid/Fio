"""The player's quality levels: resolution, horizon and Classic's settings.

Classic (``engine.renderer.forward``) draws the world at every level; a
level picks the resolution it draws at, how far the world is simulated and
drawn, and the ``[Renderer]`` settings Classic is made with (desktop's
settings.ini section; anything unset takes Classic's own default).
"""
from dataclasses import dataclass


@dataclass(frozen=True)
class RenderQuality:
    name: str = 'reference'
    render_scale: float = 1.0
    adaptive: bool = False
    view_distance: float = 4096.0
    #: ``(key, value)`` pairs of Classic's ``[Renderer]`` settings.
    classic_settings: tuple = ()


#: Classic's low-power lighting, and smaller shadow and sky maps.
MOBILE_CLASSIC = (
    ('lowpower_mode', 'True'),
    ('shadows_enabled', 'True'),
    ('shadow_map_size', '512'),
    ('sky_cubemap_size', '256'),
)

REFERENCE = RenderQuality()
#: Native resolution and the desktop's 4096-unit horizon. On a Pixel 8a the
#: frame time is the same at 0.5x and 1x (it is held by the 60 Hz display, and
#: its spikes are CPU), so adapting the scale only blurred the picture.
MOBILE = RenderQuality(name='mobile', classic_settings=MOBILE_CLASSIC)


def resolve(name='reference'):
    return {'reference': REFERENCE, 'mobile': MOBILE}[name]
