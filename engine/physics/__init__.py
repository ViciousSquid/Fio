"""Soma, Fio's physics engine: core engine code, like the spatial grid.

* :class:`Soma` and :class:`PhysicsBody` -- the simulation (``soma``)
* the game's rules it shares with the rest of the engine: :data:`SV_GRAVITY`,
  :data:`HEAVY_MASS`, :data:`PLAYER_MASS`, :data:`STANDARD_MASS`
  (mass is kilograms), :data:`CRUSH_DAMAGE`, :func:`push_speed`,
  :func:`restitution`, :func:`world_gravity`, and the events it reports,
  :data:`PHYSICS_EVENTS` (``rules``)
* the Physics setting, Off or Soma: :data:`PHYSICS_MODES` and
  :func:`physics_mode_from` (``setting``)

A play session creates a :class:`Soma` over its
:class:`engine.spatial_grid.SpatialGrid` and drives it directly. See
``README.md`` beside this file.
"""

from .rules import (CROSSED_CELL_EVENT, CRUSH_DAMAGE, HEAVY_MASS, PHYSICS_EVENTS, PLAYER_MASS,
                    STANDARD_MASS, SV_GRAVITY, push_speed, restitution, world_gravity)
from .setting import (DEFAULT_PHYSICS_MODE, PHYSICS_MODE_LABELS, PHYSICS_MODES,
                      default_physics_mode, normalise_physics_mode,
                      physics_mode_from)
from .soma import PhysicsBody, Soma

__all__ = [
    'Soma', 'PhysicsBody',
    'SV_GRAVITY', 'HEAVY_MASS', 'PLAYER_MASS', 'STANDARD_MASS', 'CRUSH_DAMAGE',
    'push_speed', 'restitution',
    'world_gravity', 'PHYSICS_EVENTS', 'CROSSED_CELL_EVENT',
    'PHYSICS_MODES', 'PHYSICS_MODE_LABELS', 'DEFAULT_PHYSICS_MODE',
    'default_physics_mode', 'normalise_physics_mode', 'physics_mode_from',
]
