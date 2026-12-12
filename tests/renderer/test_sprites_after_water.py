"""Sprites are drawn after water, in both renderers.

Water is blended and writes no depth, and sprites write none either, so
whichever of the two is drawn second covers the other whatever their
distances. Drawn first, a monster standing over a pool lost its legs to the
water behind it, and high-quality water refracted the sprite it had copied
with the scene. Glass and fog stay after the sprites: a sprite behind a
window is still seen through it.
"""

import inspect

import pytest

from engine.renderer.forward import renderer as classic
from engine.renderer.hd_high import renderer as hd_high

pytestmark = pytest.mark.qt     # the renderer modules import PyOpenGL


@pytest.mark.parametrize('module', [classic, hd_high], ids=['Classic', 'HD_High'])
def test_the_frame_draws_water_then_sprites_then_glass_and_fog(module):
    source = inspect.getsource(module)
    start = source.index('def draw_sprites():')
    frame = source[start:source.index('self._occlusion_end_of_frame(', start)]
    order = [frame.index(call) for call in (
        'self.draw_water_brushes(', 'draw_sprites()\n            self.draw_glass_brushes(',
        'self.draw_glass_brushes(', 'self.draw_fog_volumes(')]
    assert order == sorted(order)
    # A frame with no water pass (Solid Lit, the other render modes) still
    # draws its sprites, once.
    assert 'draw_sprites()          # a frame with no water pass' in frame
    assert 'if not sprites_drawn and len(sprite_slots):' in frame
    # Nothing draws them ahead of the water any more.
    before_water = frame[:frame.index('self.draw_water_brushes(')]
    assert before_water.count('self.draw_sprites_instanced(') == 1      # the closure's own
    assert 'draw_sprites()' not in before_water.split('sprites_drawn.append(True)')[1]
