"""Fio's physics boundary.

The engine (the logic thread and everything on it) depends only on what this
package exports:

* :class:`Physics` and :class:`Body` -- the contract every physics implements
  (``api``), with what crosses it: :data:`BODY_BRUSH`, :data:`BODY_PROPERTIES`
  and :data:`WORLD_QUERIES`
* the game's rules a physics honours: :data:`SV_GRAVITY`, :data:`HEAVY_MASS`,
  :data:`CRUSH_DAMAGE`, :data:`PUSH_SCALE`, :func:`restitution`,
  :func:`world_gravity`, and :data:`GAME_RULES` / :func:`physics_rules`
* bookkeeping for a solver that does not keep it: :class:`SupportGraph`,
  :class:`CellTracker`
* what a physics may have and need not: :data:`OPTIONAL_MEMBERS` (its
  modes, a position to draw a body at), and :func:`apply_physics_mode`
* the contract's own version, :data:`PHYSICS_CONTRACT_VERSION`, and the
  checks the registry makes of what a factory returns:
  :func:`missing_members`, :func:`contract_compatible`
* the registry: :func:`register_physics`, :func:`create_physics`,
  :func:`select_physics`, :func:`available_physics`, :data:`DEFAULT_PHYSICS`
* the Physics setting: :data:`PHYSICS_MODES` (off, Soma Basic, Soma
  Advanced) and :func:`physics_mode_from`

Implementations are reached through the registry: ``"Soma"`` is Fio's
built-in physics, Soma, with two modes -- Basic, for low-power hardware, and
Advanced -- which the Physics setting chooses between, or no physics at all
(:data:`PHYSICS_MODES`). The world is not physics' to hold: where its brushes, movers,
doors and water are is :class:`engine.spatial_grid.SpatialGrid`'s to say --
engine core, which a physics is created with and asks. Importing this package needs neither NumPy nor PyGLM.

This package exports the boundary only. ``SpatialGrid`` is imported from
:mod:`engine.spatial_grid`; Soma's own classes (``Soma``, ``PhysicsBody``)
and helpers from :mod:`engine.physics.soma`.
"""

from .api import (
    BODY_BRUSH, BODY_PROPERTIES, CRUSH_DAMAGE, GAME_RULES, HEAVY_MASS,
    NO_PHYSICS, OPTIONAL_MEMBERS, PHYSICS_EVENTS, PUSH_SCALE, SV_GRAVITY, WORLD_QUERIES, Body,
    NoPhysics, Physics, PHYSICS_CONTRACT_VERSION, PHYSICS_CONTRACT_VERSION_INFO,
    apply_physics_mode, contract_compatible, missing_members, physics_rules,
    restitution, world_gravity)
from .bookkeeping import CellTracker, SupportGraph
from .registry import (
    PhysicsContractError, PhysicsInitError, DEFAULT_PHYSICS, available_physics, create_physics, physics_factory,
    register_physics, select_physics, selected_physics, unload_physics,
    DEFAULT_PHYSICS_MODE, PHYSICS_MODES, PHYSICS_MODE_LABELS,
    default_physics_mode, normalise_physics_mode, physics_mode_from)

__all__ = [
    'Physics', 'Body', 'BODY_BRUSH', 'BODY_PROPERTIES', 'WORLD_QUERIES',
    'PHYSICS_EVENTS', 'NoPhysics', 'NO_PHYSICS', 'OPTIONAL_MEMBERS',
    'apply_physics_mode',
    'SV_GRAVITY', 'HEAVY_MASS', 'CRUSH_DAMAGE', 'world_gravity',
    'PUSH_SCALE', 'restitution', 'GAME_RULES', 'physics_rules',
    'SupportGraph', 'CellTracker',
    'PHYSICS_CONTRACT_VERSION', 'PHYSICS_CONTRACT_VERSION_INFO',
    'missing_members', 'contract_compatible',
    'PhysicsContractError', 'PhysicsInitError',
    'DEFAULT_PHYSICS', 'register_physics', 'create_physics', 'select_physics',
    'selected_physics', 'available_physics', 'physics_factory',
    'unload_physics',
    'PHYSICS_MODES', 'PHYSICS_MODE_LABELS', 'DEFAULT_PHYSICS_MODE',
    'default_physics_mode', 'normalise_physics_mode', 'physics_mode_from',
]
