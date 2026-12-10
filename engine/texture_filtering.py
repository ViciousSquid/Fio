"""Settings > Advanced > Anisotropy: how much anisotropic filtering surface
textures ask for (``[Renderer] anisotropy`` in settings.ini).

Without it a floor or a long wall seen at a grazing angle drops to a blurred
mip level. 16x is the default (what Fio always asked for) and 2x the least;
the driver's own limit still bounds it.
"""

from __future__ import annotations

#: (value kept in settings.ini, label) -- 2x is the least there is.
ANISOTROPY_CHOICES = ((2, "2x"), (4, "4x"), (8, "8x"), (16, "16x"))
DEFAULT_ANISOTROPY = 16


def read_anisotropy(config):
    """The anisotropy *config* asks for: one of :data:`ANISOTROPY_CHOICES`'
    values (an unknown or missing one is the default; below 2x is 2x)."""
    try:
        value = int(float(config.get('Renderer', 'anisotropy',
                                     fallback=str(DEFAULT_ANISOTROPY))))
    except (TypeError, ValueError, AttributeError):
        return DEFAULT_ANISOTROPY
    allowed = [v for v, _label in ANISOTROPY_CHOICES]
    if value <= allowed[0]:
        return allowed[0]
    if value in allowed:
        return value
    return max([v for v in allowed if v <= value] or [DEFAULT_ANISOTROPY])
