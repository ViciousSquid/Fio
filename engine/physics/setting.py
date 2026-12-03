"""The Physics setting (Settings > Play Modes > Physics): Off or Soma.

Off, a play session has no physics world at all and a ``prop_physics`` is
scenery. Stdlib only: the editor reads the setting without Soma.
"""


#: The Physics setting (Settings > Play Modes > Physics), as saved: no
#: physics at all, or Soma.
PHYSICS_MODES = ('off', 'soma')
#: What the setting's dropdown shows for each.
PHYSICS_MODE_LABELS = {'off': 'Off', 'soma': 'Soma'}
#: A fresh install's setting.
DEFAULT_PHYSICS_MODE = 'soma'


def default_physics_mode():
    """The setting a fresh install has: :data:`DEFAULT_PHYSICS_MODE`."""
    return DEFAULT_PHYSICS_MODE


def normalise_physics_mode(value):
    """*value* as one of :data:`PHYSICS_MODES`: a mode, a dropdown label, or
    the old on/off switch's boolean (on is Soma); anything else is the
    default (:func:`default_physics_mode`)."""
    default = default_physics_mode()
    if isinstance(value, bool):
        return default if value else 'off'
    text = str(value or '').strip().lower()
    for mode, label in PHYSICS_MODE_LABELS.items():
        if text in (mode, label.lower()):
            return mode
    if text in ('false', 'no', '0', 'none'):
        return 'off'
    return default


def physics_mode_from(config):
    """The Physics setting from a ``configparser`` *config*: ``physics_mode``
    in ``[Settings]``, or -- in a settings file written before the dropdown --
    the old ``physics`` switch (on: Soma, off: Off). The old switch set off
    is Off whatever the mode says. With neither, the default
    (:func:`default_physics_mode`)."""
    try:
        legacy = (normalise_physics_mode(config.get('Settings', 'physics'))
                  if config.has_option('Settings', 'physics') else None)
        if legacy == 'off':
            # The old switch, off, is off: the dropdown writes it off only
            # with Off, so anything else that turns it off means it.
            return 'off'
        if config.has_option('Settings', 'physics_mode'):
            return normalise_physics_mode(config.get('Settings', 'physics_mode'))
        if legacy is not None:
            return legacy
    except Exception:
        pass
    return default_physics_mode()
