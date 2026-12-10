"""Settings > Advanced > Anisotropy: how much anisotropic filtering surface
textures ask for (``[Renderer] anisotropy`` in settings.ini).

Without it a floor or a long wall seen at a grazing angle drops to a blurred
mip level. Default leaves it to the renderer drawing: Classic, for
low-power hardware, has 2x (and never more than 4x, whatever is chosen);
HD_High has 8x (up to 16x). 2x is the least there is; the driver's own
limit still bounds it.
"""

from __future__ import annotations

#: 0: the renderer's own default (engine.renderer.core.resources).
DEFAULT_ANISOTROPY = 0
#: (value kept in settings.ini, label).
ANISOTROPY_CHOICES = ((DEFAULT_ANISOTROPY, "Default (Classic 2x, HD_High 8x)"),
                      (2, "2x"), (4, "4x"), (8, "8x"), (16, "16x"))


def read_anisotropy(config):
    """The anisotropy *config* asks for: one of :data:`ANISOTROPY_CHOICES`'
    values (an unknown or missing one is Default; 1 is 2x, the least)."""
    try:
        value = int(float(config.get('Renderer', 'anisotropy',
                                     fallback=str(DEFAULT_ANISOTROPY))))
    except (TypeError, ValueError, AttributeError):
        return DEFAULT_ANISOTROPY
    if value <= 0:
        return DEFAULT_ANISOTROPY
    allowed = [v for v, _label in ANISOTROPY_CHOICES if v]
    if value <= allowed[0]:
        return allowed[0]
    if value in allowed:
        return value
    return max(v for v in allowed if v <= value)
