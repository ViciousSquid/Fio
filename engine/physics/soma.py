"""Soma (Greek: "body"), Fio's physics engine, simulates bodies.

Walls, floors, slopes and the terrain are asked of the
:class:`engine.spatial_grid.SpatialGrid` it is created with, live, and it
keeps no copy of them. What is heavy and what crushing costs are the game's
rules (:mod:`engine.physics.rules`), shared with the player and monsters.
Soma holds the bodies -- their state as NumPy rows -- and moves the awake
ones with :mod:`engine.physics.rigid`: each is a rigid box, cylinder (a
barrel) or sphere (a ball) that falls, slides, tumbles, rolls, stacks and
comes to rest. A play session creates one and drives it directly.

The player keeps Quake 2's movement. Soma meets it at three places:

* each solid body near the player is handed to the player's collision as a
  turned box -- a ball as a ball, never turned (:meth:`Soma.player_colliders`)
  -- so the player cannot walk through a body, stands on one, and rides it as
  it moves and turns (all but a ball, which they slide off);
* walking into a light body pushes it, at the point where the player meets
  it: at a walk low enough to slide it, at a run high enough to knock a
  barrel over; a ball away from where it was touched;
* a body that moves into the player is stopped by the player (and bounces
  off it, if it bounces), unless it is
  heavy (:data:`engine.physics.HEAVY_MASS`): a heavy one shoves the player
  aside, and crushes a player it pins against a wall.

Gravity volumes (:mod:`engine.gravity_volumes`): the logic hands Soma its
volumes as :attr:`Soma.gravity_field`. While any is active, each awake
falling body asks it for its gravity (``gravity_many``, once a step) and
keeps it in its row (``_rows.gravity``; NaN is the world's), with the same
grace on leaving a volume the player has; and what "down", "under",
"lying" and "standing up" mean is taken along each body's own. A volume's
change wakes the bodies in it. With no field, or one with no volume, none
of this is looked at: the code path is the one it always was.
"""
import math

import numpy as np

from .. import brush_placement, change_detection, mesh_columns
from ..actor_filters import PASS_MONSTERS, PASS_PLAYER, PASS_PROPS
from ..change_journal import (JOURNAL, OVERFLOW, STATE, VISIBILITY, moved, set_positions,
                              set_turns, touch)
from ..spatial import SIM_TIER_KEY, TIER_DISTANT, TIER_DORMANT, TIER_NEAR, cells_of_points
from . import rigid, rules
from .rigid import BOX, CYLINDER, SPHERE
from .rules import SV_GRAVITY
from ..gravity_volumes import AFFECTS_PHYSICS, GRACE_TIME


# -- orientation <-> Fio's rotation ---------------------------------------------

def _axis_quat(axis, radians):
    q = np.zeros((radians.shape[0], 4), dtype=np.float64)
    q[:, 0] = np.cos(radians * 0.5)
    q[:, 1 + axis] = np.sin(radians * 0.5)
    return q


def quat_from_rotation(rotation):
    """Quaternions for Fio ``rotation`` rows ``[x, y, z]`` in degrees.

    Fio draws a model with ``Ry(y) * Rx(x) * Rz(z)`` (see
    ``engine.entity_table._model_transform_columns``); this is that product.
    """
    r = np.radians(np.asarray(rotation, dtype=np.float64).reshape(-1, 3))
    return rigid.qmul(rigid.qmul(_axis_quat(1, r[:, 1]), _axis_quat(0, r[:, 0])),
                      _axis_quat(2, r[:, 2]))


#: Bodies from which :meth:`Soma._sync` finds their origins and ``rotation``
#: angles with NumPy; below it, a loop (:meth:`Soma._placed_small`). Both give
#: the same placements (tests/physics/test_soma_small_n.py). The whole of
#: ``_sync`` on the development container, microseconds (re-measure with
#: SYNC_VECTOR_FROM at 0 and at 1 << 30 around ``_sync`` in a running world)::
#:
#:     bodies   loop   NumPy
#:          1   10.2    36.5
#:          8   27.2    55.8
#:         32   85.5   111.2
#:         48  107.4   113.8
#:         64  143.2   132.7
#:         96  208.3   177.4
SYNC_VECTOR_FROM = 56

#: Bodies from which :meth:`Soma._overlap_player` meets the player with
#: NumPy; below it, a loop (:meth:`Soma._overlap_player_small`). It runs a
#: few times a tick while the player leans on something, almost always on
#: one or two bodies, for which NumPy's fixed cost was most of the tick's
#: player-and-bodies work. Both give the same normals and depths
#: (tests/physics/test_soma_small_n.py). Measured on the development
#: container, balls in reach of the player, microseconds a call (the boxes
#: among them go to :func:`rigid.overlap_box`, with its own crossover)::
#:
#:     bodies   loop   NumPy
#:          1      8      41
#:          4     18      60
#:          8     20      52
#:         16     30      52
#:         24     72      57
#:         32     80      66
PLAYER_VECTOR_FROM = 20

#: How nearly straight down (the contact normal's downward part) a heavy
#: body must meet the player to come down on them rather than shove them.
FROM_ABOVE = 0.7
#: How far a body's origin moves (world units) and how far it turns (degrees
#: on any angle) before _sync writes its entity again. An awake body that has
#: all but stopped creeps by far less every step; writing and journalling
#: that creep re-sent it to the render tables for nothing. The entity is never
#: further than this from where physics has it.
SYNC_MOVE = 1e-3
SYNC_TURN = 1e-4

#: When a gravity volume's pull turns (SetGravity, FlipGravity, enabled or
#: disabled), what rested in it is let go of as nothing real is: perfectly
#: evenly, square, so it would fall straight and land just where it lay. A
#: real crate's weight is a little off centre and an edge leaves first; so
#: each body the turn lets go of is given a small spin (radians a second,
#: between these) and a drift across the new pull (world units a second, up
#: to this) -- enough that what falls tumbles and lands somewhere of its own.
#: Seeded by the step, so the same map and the same inputs land the same.
RELEASE_SPIN = (0.6, 2.0)
RELEASE_DRIFT = 30.0


def rotation_from_quat(q):
    """Fio ``rotation`` rows (Y-X-Z Euler degrees) for (N, 4) quaternions."""
    q = np.asarray(q, dtype=np.float64).reshape(-1, 4)
    w, x, y, z = q[:, 0], q[:, 1], q[:, 2], q[:, 3]
    r12 = 2.0 * (y * z - w * x)
    pitch = np.arcsin(np.clip(-r12, -1.0, 1.0))
    yaw = np.arctan2(2.0 * (x * z + w * y), 1.0 - 2.0 * (x * x + y * y))
    roll = np.arctan2(2.0 * (x * y + w * z), 1.0 - 2.0 * (x * x + z * z))
    # Looking straight up or down, the Y and Z turns are one turn: all yaw.
    locked = np.abs(r12) > 0.999999
    if np.any(locked):
        yaw[locked] = np.arctan2(-2.0 * (x * z - w * y)[locked],
                                 (1.0 - 2.0 * (y * y + z * z))[locked])
        roll[locked] = 0.0
    return np.degrees(np.stack((pitch, yaw, roll), axis=1))


def _rotation_of(entity):
    props = getattr(entity, 'properties', None)
    rotation = props.get('rotation') if isinstance(props, dict) else None
    try:
        q = quat_from_rotation(rotation)[0]
    except (TypeError, ValueError):
        return np.array([1.0, 0.0, 0.0, 0.0])
    return q if np.isfinite(q).all() else np.array([1.0, 0.0, 0.0, 0.0])


def _origin_of(entity):
    pos = getattr(entity, 'pos', None)
    try:
        return np.array([float(pos[0]), float(pos[1]), float(pos[2])])
    except (TypeError, ValueError, IndexError):
        return np.zeros(3)


def _parked(entity):
    props = getattr(entity, 'properties', None)
    if not isinstance(props, dict):
        return False
    return (bool(props.get('disabled') or props.get('hidden'))
            and (props.get(SIM_TIER_KEY) or TIER_NEAR) >= TIER_DORMANT)


def _float(value, default):
    try:
        return float(value)
    except (TypeError, ValueError):
        return default


def _round(props):
    """Whether a Prop that topples is round, a barrel: one showing a barrel
    model, or no model at all. Anything else that topples (a chair) is its
    box, and goes over as a box does."""
    from ..prop_entity import TOPPLING_MODELS, _model_key
    path = props.get('model_path')
    return not path or _model_key(path) in TOPPLING_MODELS


def _capped(v, limit):
    """The vectors *v* (n, 3), each no longer than *limit* (scalar or (n,))."""
    length = np.linalg.norm(v, axis=1)
    scale = np.minimum(1.0, np.asarray(limit) / np.maximum(length, 1e-12))
    return v * scale[:, None]


def _upright(q, up=None):
    """*q* with only its turn about the vertical kept: stood up. With *up*
    (a unit vector, or None: the world's), stood up along that: its own y
    turned onto *up*, its turn about it kept."""
    if up is None or up[1] > 0.999:
        yaw = math.radians(float(rotation_from_quat(q)[0][1]))
        return np.array([math.cos(yaw * 0.5), 0.0, math.sin(yaw * 0.5), 0.0])
    up = np.asarray(up, dtype=np.float64)
    if up[1] < -0.999:                       # half a turn about x
        to_up = np.array([0.0, 1.0, 0.0, 0.0])
    else:
        axis = np.cross([0.0, 1.0, 0.0], up)
        half = 0.5 * math.acos(max(-1.0, min(1.0, float(up[1]))))
        axis = axis / max(np.linalg.norm(axis), 1e-12)
        to_up = np.concatenate(([math.cos(half)], axis * math.sin(half)))
    back = to_up * np.array([1.0, -1.0, -1.0, -1.0])
    local = rigid.qmul(back[None], np.asarray(q, dtype=np.float64)[None])[0]
    return rigid.qmul(to_up[None], _upright(local)[None])[0]


# -- a ball as the player meets it -------------------------------------------------

#: Directions of the faces of the solid the player's collision meets for a
#: ball, spread evenly over the sphere (a Fibonacci spiral). None is straight
#: up: a ball has no flat top to balance on, and the player slides off it
#: (engine.player: a ball is never ground). Any direction is within
#: :data:`_BALL_FACE_COS` of one of them.
_BALL_FACE_COUNT = 128


def _ball_face_dirs(n=_BALL_FACE_COUNT):
    i = np.arange(n) + 0.5
    polar = np.arccos(1.0 - 2.0 * i / n)
    turn = np.pi * (1.0 + 5.0 ** 0.5) * i
    return np.stack((np.cos(turn) * np.sin(polar), np.cos(polar),
                     np.sin(turn) * np.sin(polar)), axis=1)


_BALL_FACES = _ball_face_dirs()
#: The cosine of the widest angle between any direction and the nearest of
#: :data:`_BALL_FACES` (measured: under 14 degrees).
_BALL_FACE_COS = 0.971
#: The faces are set in from the ball's radius by this share, so the solid
#: is as much inside the ball (at its faces) as outside it (at its corners):
#: the player meets it within about 1.5% of the ball's surface either way.
_BALL_FACE_SCALE = 2.0 * _BALL_FACE_COS / (1.0 + _BALL_FACE_COS)
_BALL_PLANES = {}
_UNTURNED = np.array([1.0, 0.0, 0.0, 0.0])


def _pull_of(volume):
    """The way *volume* pulls now: its direction, or the world's while it
    is off (so enabling or disabling one turns what is in it)."""
    return tuple(volume.down) if volume.enabled else (0.0, -1.0, 0.0)


def ball_planes(radius):
    """``(planes, radius)``: the convex solid, centred on the origin, that
    the player's collision meets for a ball of *radius* -- a ball does not
    look turned, so it is never turned (a box turning with a rolling ball put
    its corners up to 30 units in front of the ball, and the player could
    neither reach nor push it). Each plane is ``(nx, ny, nz, d)``. Shared by
    every ball of that radius."""
    key = round(float(radius), 4)
    found = _BALL_PLANES.get(key)
    if found is None:
        d = key * _BALL_FACE_SCALE
        planes = [(float(x), float(y), float(z), d) for x, y, z in _BALL_FACES]
        found = _BALL_PLANES[key] = (planes, key)
    return found


# -- the handle ---------------------------------------------------------------

class PhysicsBody:
    """Lightweight handle for one row in the engine's batched physics state."""

    def __init__(self, world, entity, entity_id):
        self.world = world
        self.entity = entity
        self.entity_id = entity_id
        #: The engine's own rest handler (a Prop's OnRest), and anyone else's.
        self.rest_callback = None
        self.rest_listeners = []
        #: Told of each hard knock (:meth:`Soma.on_impact`).
        self.impact_listeners = []
        #: Registered or re-registered since the rows were last packed: its
        #: descriptor is taken as it is, not carried over.
        self._fresh = True
        self._initial = None
        #: Parked by a streaming layer: the body's row, kept out of the
        #: arrays (Soma._stow) until its cell comes back.
        self._stowed = None
        #: What the player's collision meets for this body (player_colliders).
        self.proxy = None
        #: Collision Shape Mesh: the model's triangles as
        #: :func:`engine.mesh_columns.prepare` made them, and the centre and
        #: turn the body had when they were placed (None: its shape alone).
        self._mesh = None
        self._mesh_frame = None
        #: A brush made prop_physics (engine.physics.brush_body): the brush,
        #: drawn where the body is (Soma._publish), and its own faces in its
        #: own frame when its Collision Shape is Mesh (the player meets them).
        self._brush = None
        self._geometry = None

    @property
    def _index(self):
        # Registration only queues a row: pack on demand, so a handle read
        # right after register_body() reports the body's real state.
        self.world._pack()
        return self.world._indices.get(self.entity_id)

    def _get(self, name, default):
        i = self._index
        return default if i is None else getattr(self.world, name)[i]

    @property
    def velocity(self):
        i = self._index
        return [0.0, 0.0, 0.0] if i is None else self.world._rows.velocity[i].tolist()

    @velocity.setter
    def velocity(self, value):
        i = self._index
        if i is not None:
            self.world._rows.velocity[i] = np.asarray(value, dtype=np.float64)

    @property
    def angular_velocity(self):
        """Its spin, radians a second about each world axis."""
        i = self._index
        return [0.0, 0.0, 0.0] if i is None else self.world._rows.spin[i].tolist()

    @angular_velocity.setter
    def angular_velocity(self, value):
        i = self._index
        if i is not None:
            self.world._rows.spin[i] = np.asarray(value, dtype=np.float64)

    @property
    def mass(self):
        """What it weighs, in kilograms."""
        return float(self._get('_mass', rules.STANDARD_MASS))

    @mass.setter
    def mass(self, value):
        i = self._index
        if i is not None:
            self.world._set_mass(i, value)

    @property
    def position(self):
        """The body's origin (its entity's ``pos``), as physics has it."""
        i = self._index
        return [0.0, 0.0, 0.0] if i is None else self.world._origin[i].tolist()

    @property
    def centre(self):
        """Its centre of mass, in the world."""
        i = self._index
        return [0.0, 0.0, 0.0] if i is None else self.world._rows.position[i].tolist()

    @property
    def orientation(self):
        """Its turn, a unit quaternion ``(w, x, y, z)``."""
        i = self._index
        return [1.0, 0.0, 0.0, 0.0] if i is None else self.world._rows.orientation[i].tolist()

    @property
    def shape(self):
        """``'box'``, ``'cylinder'`` or ``'sphere'``."""
        i = self._index
        kind = BOX if i is None else int(self.world._rows.kind[i])
        return ('box', 'cylinder', 'sphere')[kind]

    @property
    def grounded(self):
        """Whether something held it up when it was last stepped."""
        return bool(self._get('_grounded', False))

    @property
    def resting_on(self):
        """The entity whose body this one stands on, or None (the world, or
        nothing)."""
        i = self._index
        if i is None:
            return None
        support = int(self.world._support[i])
        return self.world._entities[support] if support >= 0 else None

    @property
    def toppled(self):
        """Whether it is lying over: its own up is more than 45 degrees from
        the world's. A ball never is: any way up is the same ball."""
        i = self._index
        return bool(i is not None and self.world._rows.kind[i] != SPHERE
                    and self.world._tipped(np.array([i]))[0])

    @property
    def half_extents(self):
        """Half its shape, in its own frame (a cylinder's x and z are its
        radius)."""
        i = self._index
        return (0.0, 0.0, 0.0) if i is None else tuple(self.world._rows.half[i].tolist())

    @property
    def size(self):
        """Its whole shape, in its own frame: twice :attr:`half_extents`."""
        return tuple(v * 2.0 for v in self.half_extents)

    @property
    def offset(self):
        """Where its centre of mass is from the entity's origin, in the world."""
        i = self._index
        if i is None:
            return (0.0, 0.0, 0.0)
        world = self.world
        return tuple((world._rows.position[i] - world._origin[i]).tolist())

    @property
    def solid(self):
        return bool(self._get('_solid', False))

    @property
    def gravity(self):
        i = self._index
        return True if i is None else bool(self.world._rows.falls[i])

    @gravity.setter
    def gravity(self, value):
        i = self._index
        if i is not None:
            self.world._rows.falls[i] = bool(value)
            self.world._wake_index(i)

    @property
    def friction(self):
        return float(self._get('_friction', 0.55))

    @friction.setter
    def friction(self, value):
        i = self._index
        if i is not None:
            self.world._friction[i] = max(0.0, min(1.0, float(value)))

    @property
    def linear_damping(self):
        return float(self._get('_damping', 0.08))

    @property
    def awake(self):
        i = self._index
        return bool(i is not None and self.world._rows.awake[i])

    @awake.setter
    def awake(self, value):
        i = self._index
        if i is None:
            return
        if value:
            self.world._wake_index(i)
        else:
            self.world._rows.awake[i] = False

    @property
    def kinematic(self):
        return bool(self._get('_kinematic', False))

    @kinematic.setter
    def kinematic(self, value):
        self.world._set_kinematic_index(self._index, bool(value))

    def set_kinematic(self, value):
        self.kinematic = value

    def wake(self, velocity=None):
        self.world._wake_index(self._index, velocity)

    def set_rest_callback(self, callback):
        self.rest_callback = callback

    def clear(self):
        self.rest_callback = None
        self.rest_listeners = []
        if self.impact_listeners:
            self.world._impact_listeners -= len(self.impact_listeners)
            self.impact_listeners = []


class _Rows:
    """The arrays :func:`engine.physics.rigid.step` reads and writes."""

    __slots__ = ('position', 'orientation', 'velocity', 'spin', 'still', 'awake',
                 'kind', 'half', 'inv_mass', 'inv_moments', 'friction',
                 'restitution', 'falls', 'damping', 'spin_damping', 'moves',
                 'solid', 'fixed', 'meshes', 'coarse', 'gravity')


# Soma's columns: name -> (where it is kept, trailing shape, dtype, default).
# '_rows.x' is rigid's, the rest Soma's own.
_COLUMNS = {
    '_rows.position': ((3,), np.float64, 0.0),
    '_rows.orientation': ((4,), np.float64, None),
    '_rows.velocity': ((3,), np.float64, 0.0),
    '_rows.spin': ((3,), np.float64, 0.0),
    '_rows.still': ((), np.float64, 0.0),
    '_rows.awake': ((), np.bool_, False),
    '_rows.kind': ((), np.int64, BOX),
    '_rows.half': ((3,), np.float64, 1.0),
    '_rows.inv_mass': ((), np.float64, 1.0 / rules.STANDARD_MASS),
    '_rows.inv_moments': ((3,), np.float64, 1.0),
    '_rows.restitution': ((), np.float64, 0.0),
    '_rows.falls': ((), np.bool_, True),
    # A blast's debris (engine.explosions): far from any body, it may go a
    # whole step at once (rigid._need_near).
    '_rows.coarse': ((), np.bool_, False),
    '_rows.spin_damping': ((), np.float64, rigid.ANGULAR_DAMPING),
    # Gravity volumes (only while any is in play): its own gravity, an
    # acceleration (NaN: the world's); whether it has been asked for since
    # the volumes were last read (a body never asked, or loaded, is asked
    # once, asleep or not); and how long a volume it left still pulls.
    '_rows.gravity': ((3,), np.float64, np.nan),
    '_gravity_known': ((), np.bool_, False),
    '_gravity_grace': ((), np.float64, 0.0),
    # The box its answer holds in (GravityVolumes.gravity_boxes): a body is
    # asked again only once it leaves it, or the volumes change.
    '_gravity_lo': ((3,), np.float64, 0.0),
    '_gravity_hi': ((3,), np.float64, 0.0),
    '_drop_spin': ((3,), np.float64, 0.0),
    '_offset': ((3,), np.float64, 0.0),
    '_origin': ((3,), np.float64, 0.0),
    '_mass': ((), np.float64, rules.STANDARD_MASS),
    '_friction': ((), np.float64, 0.55),
    '_damping': ((), np.float64, 0.08),
    '_solid': ((), np.bool_, True),
    '_physics_enabled': ((), np.bool_, True),
    '_topples': ((), np.bool_, False),
    '_kinematic': ((), np.bool_, False),
    '_inactive': ((), np.bool_, False),
    '_tier': ((), np.int8, TIER_NEAR),
    '_grounded': ((), np.bool_, False),
    '_support': ((), np.int64, -1),
    '_quiet': ((), np.bool_, False),
    '_pending_settle': ((), np.bool_, False),
    '_was_tipped': ((), np.bool_, False),
    '_held': ((), np.bool_, False),
    # The player set it going -- carried, threw, dropped or pushed it, or a
    # blast the player is to blame for threw it: a monster it hurts is the
    # player's to blame (engine.monster_physics). Forgotten when it rests.
    '_blame': ((), np.bool_, False),
    '_hold_at': ((3,), np.float64, 0.0),
    '_hold_was': ((3,), np.float64, np.nan),
    '_hold_turn': ((4,), np.float64, 0.0),
    # The axis the hands turn it about: the up it was stood up along when
    # taken (NaN: the world's).
    '_hold_up': ((3,), np.float64, np.nan),
    '_hold_q': ((4,), np.float64, 0.0),
    # What _sync last wrote to the entity: its origin and rotation angles
    # (NaN: nothing yet). A body that has moved less than SYNC_MOVE /
    # turned less than SYNC_TURN since is not written again.
    '_synced_pos': ((3,), np.float64, np.nan),
    '_synced_turn': ((3,), np.float64, np.nan),
}
#: The columns a body's registration sets, from its descriptor.
_AUTHORED = ('_rows.position', '_rows.orientation', '_rows.kind', '_rows.half',
             '_rows.inv_mass', '_rows.inv_moments', '_rows.restitution',
             '_rows.falls', '_rows.coarse', '_rows.spin_damping', '_rows.spin', '_drop_spin', '_offset',
             '_origin', '_mass', '_friction', '_damping', '_solid',
             '_physics_enabled', '_topples')


class Soma:
    """Soma simulates bodies: batched, over NumPy rows."""

    #: The one gravity in the game. The live world's ``gravity`` (the console's
    #: ``phys_gravity`` changes it) is what bodies, the player, monsters and
    #: dropped props all fall by; see :func:`world_gravity`.
    GRAVITY = -SV_GRAVITY
    #: The simulation's step, in seconds: 30 a second, under the 60 Hz logic
    #: tick; :meth:`render_poses` blends between two.
    FIXED_DT = 1.0 / 30.0
    #: Most steps one call of step() runs; time past them is dropped, so a
    #: long stall slows the bodies rather than freezing the game.
    MAX_CATCHUP_STEPS = 2
    #: The fastest a body moves, units a second (Quake's sv_maxvelocity is
    #: 2000, a run 300): past it a move is a blur, and a body thrown faster
    #: by a push on the least mass would only cost substeps.
    MAX_SPEED = 6000.0
    #: The fastest a body spins, radians a second.
    MAX_SPIN = 60.0
    #: Overlap between bodies, or a body and the world, left alone (units):
    #: resting contact and rounding. Anything deeper is pushed apart.
    PENETRATION_SLOP = rigid.SLOP
    #: How far clear of the player a body it walks into is put: a hair, so
    #: the two never round into each other.
    CONTACT_SKIN = 0.03125
    #: How fast bodies *placed* inside each other (spawned, teleported, put
    #: down, loaded so) are parted, units a second: moved apart, never
    #: thrown, and never into a wall (:meth:`_recover`).
    RECOVERY_SPEED = 240.0
    #: Steps between looks at the awake bodies for a ``hidden``/``disabled``
    #: or tier change the change journal never heard of (:meth:`_audit_flags`):
    #: about every four seconds. 0 never looks.
    AUDIT_FLAGS_EVERY = 120
    #: A held body (:meth:`hold`) stays a body: each step its velocity is
    #: made what follows the hands and closes the gap to them in HOLD_TIME
    #: seconds, no faster than HOLD_SPEED and changing by at most HOLD_ACCEL
    #: a second, so it lags a swing, is stopped by a wall and shoves what
    #: is light. Both limits are for a body of STANDARD_MASS (20 kg) or
    #: less, and fall with the square root of its mass over that: a heavy
    #: body follows the hands slower than a light one.
    HOLD_TIME = 0.1
    HOLD_SPEED = 1000.0
    HOLD_ACCEL = 12000.0
    #: Its turn is brought to the hands' the same way, in HOLD_TURN_TIME
    #: seconds, spinning no faster than HOLD_SPIN radians a second.
    HOLD_TURN_TIME = 0.1
    HOLD_SPIN = 16.0
    #: Let go without a throw, it keeps no more speed than this.
    DROP_SPEED = 150.0

    #: The game's (:data:`engine.physics.HEAVY_MASS`): a heavy body does not
    #: bounce, and the player cannot push it -- it pushes the player instead,
    #: and crushes a player it drives into a wall.
    HEAVY_MASS = rules.HEAVY_MASS
    #: The game's (:data:`engine.physics.PLAYER_MASS`, kilograms): walking
    #: into a light body pushes it as momentum says (:func:`rules.push_speed`).
    PLAYER_MASS = rules.PLAYER_MASS
    #: The game's (kilograms): bounciness is whole at this mass or under.
    BOUNCE_MASS = rules.BOUNCE_MASS
    #: The game's (kilograms): the standard body, the mass held bodies'
    #: speeds are given at.
    STANDARD_MASS = rules.STANDARD_MASS
    #: The game's (kilograms): the lightest a body is.
    MIN_MASS = rules.MIN_MASS
    #: The game's (:data:`engine.physics.CRUSH_DAMAGE`).
    CRUSH_DAMAGE = rules.CRUSH_DAMAGE
    #: A heavy body moving into the player faster than this (units a second)
    #: crushes them if it pins them against a wall.
    CRUSH_SPEED = 5.0
    #: How far past the player's box a body is still being walked into.
    PUSH_REACH = 4.0
    #: A push slides a body; from a run on (blended between these speeds,
    #: units a second) it also knocks a barrel over the way it is pushed. Speeds in units a
    #: second, between which the height is blended.
    PUSH_LOW_SPEED = 200.0
    PUSH_HIGH_SPEED = 300.0
    #: A contact closing faster than this (units a second) is reported as one
    #: (``physics.contact``); slower is resting.
    IMPACT_SPEED = 50.0

    DEFAULT_TIME_SCALE = 1.0
    DEFAULT_FRICTION_SCALE = 1.0
    DEFAULT_DAMPING_SCALE = 1.0
    DEFAULT_SLEEP_ENABLED = True

    @classmethod
    def restitution(cls, bounciness, mass):
        """The share of impact speed a body keeps when it bounces: the game's
        :func:`engine.physics.restitution`, vectorised."""
        bounciness = np.clip(np.asarray(bounciness, dtype=np.float64), 0.0, 1.0)
        mass = np.asarray(mass, dtype=np.float64)
        weight = np.clip((cls.HEAVY_MASS - mass) / (cls.HEAVY_MASS - cls.BOUNCE_MASS), 0.0, 1.0)
        return bounciness * weight

    def __init__(self, spatial_grid):
        self.spatial_grid = spatial_grid
        #: Whether anyone wants to be told what happens (drain_events).
        self.events_wanted = False
        #: What the player's collision is told of the bodies near it
        #: (brush_placement's runtime source protocol).
        self.runtime_entries = {}
        self.gravity = float(self.GRAVITY)
        self.time_scale = float(self.DEFAULT_TIME_SCALE)
        self.friction_scale = float(self.DEFAULT_FRICTION_SCALE)
        self.damping_scale = float(self.DEFAULT_DAMPING_SCALE)
        self.sleep_enabled = bool(self.DEFAULT_SLEEP_ENABLED)
        #: The gravity volumes in play (:class:`engine.gravity_volumes.
        #: GravityVolumes`), set by the logic, or None. Read only while its
        #: ``active`` is true.
        self.gravity_field = None
        self.clear()
        brush_placement.register_runtime(self)
        # Physics hears of hidden/disabled and tier changes from the journal,
        # without polling every sleeping entity every step.
        JOURNAL.subscribe(self, flags=STATE | VISIBILITY)

    def clear(self):
        # Notifications for the world being torn down are dropped; the
        # subscription stays for the next rebuild.
        JOURNAL.drain(self)
        for body in getattr(self, 'bodies', {}).values():
            body.clear()
        self.bodies = {}
        #: Parked bodies (entity id -> entity): out of the arrays, costing
        #: nothing a step, until their cell comes back (_stow / _unstow).
        self._stowed = {}
        #: Listeners on every body's impacts, in all: none, nothing is looked at.
        self._impact_listeners = 0
        self._indices = {}
        self._entities = []
        self._entities_before = []
        self._crush_check = False
        self._removed = set()
        #: entity id -> (pos, rotation) objects _sync last gave it (_sync).
        self._written = {}
        self._dirty = False
        self._events = []
        self._rows = _Rows()
        self._rows.meshes = None
        self._allocate(0)
        self._audit_in = self.AUDIT_FLAGS_EVERY
        self._audit_reported = set()
        self._reported_cell = None
        self._reported_at = None
        #: Bodies whose Collision Shape is Mesh, by row (:meth:`_standing_meshes`).
        self._meshed = np.zeros(0, dtype=np.bool_)
        self._any_mesh = False
        self._brushes = []
        self._wake_floating_pending = False
        self._boxes = None
        self._proxy_row = {}
        if self.runtime_entries:
            self.runtime_entries = {}
            brush_placement.note_runtime_change()
        #: Set when a heavy body pins the player against a wall; the logic
        #: thread applies the damage and clears it.
        self.player_crushed = False
        #: The player's up as an axis -- (index, sign, the two across) --
        #: for the frame it was worked out for (engine.gravity_frame; None:
        #: the world's). Worked out again only when that frame changes.
        self._player_frame = None
        self._paxes = (1, 1.0, 0, 2)
        #: Seconds of logic time not yet simulated.
        self._accumulator = 0.0
        #: Where every body was before the last step, for interpolation.
        self._stepped = np.empty(0, dtype=np.int64)
        self._settle_due = False
        #: Rows that may have been placed (or come to rest) inside another
        #: (_recover): a set of rows, or None for every row.
        self._recover_rows = set()
        self._prev_position = None
        self._prev_orientation = None
        #: How far into the next step the time not yet simulated is (0..1).
        self.interpolation_alpha = 0.0
        #: Steps simulated since the world was built.
        self.physics_steps = 0
        #: Contacts the last step solved (diagnostics, tests).
        self.last_contact_pairs = 0
        #: The volumes list the bodies' gravity was last asked of
        #: (_gravity_live), and each body's gravity this step (or None).
        self._gravity_token = None
        #: id(volume) -> the way it pulled when last seen (the world's while
        #: it is off): a body is let go of (RELEASE_*) only when that turns.
        self._volume_downs = {}
        self._own_g = None

    # -- rows -------------------------------------------------------------------

    def _column(self, name):
        if name.startswith('_rows.'):
            return getattr(self._rows, name[6:])
        return getattr(self, name)

    def _set_column(self, name, value):
        if name.startswith('_rows.'):
            setattr(self._rows, name[6:], value)
        else:
            setattr(self, name, value)

    def _allocate(self, n):
        for name, (shape, dtype, default) in _COLUMNS.items():
            if default is None:                 # an orientation: unturned
                value = np.zeros((n, 4), dtype=dtype)
                value[:, 0] = 1.0
            else:
                value = np.full((n,) + shape, default, dtype=dtype)
            self._set_column(name, value)
        rows = self._rows
        rows.friction = np.empty(n)
        rows.damping = np.empty(n)
        rows.moves = np.zeros(n, dtype=np.bool_)
        rows.solid = np.zeros(n, dtype=np.bool_)
        rows.fixed = np.zeros(n, dtype=np.bool_)

    @staticmethod
    def _shape_of(entity, brush):
        """``(kind, half, offset, rotation)``: a body's shape in its own frame,
        where its centre is from the entity's origin (in that frame), and how
        it is turned. The collision build gives the model's own box
        (``_body_local``: centre and half, scaled, unturned); a brush made by
        hand is its box, taken as the body's own."""
        props = getattr(entity, 'properties', None)
        props = props if isinstance(props, dict) else {}
        q = _rotation_of(entity)
        local = brush.get('_body_local')
        if local:
            centre = np.asarray(local[0], dtype=np.float64)
            half = np.abs(np.asarray(local[1], dtype=np.float64))
        else:
            bounds = brush.get('_mesh_bounds') if brush.get('_collision_mode') == 'mesh' else None
            if bounds:
                lo = np.asarray(bounds[0], dtype=np.float64)
                hi = np.asarray(bounds[1], dtype=np.float64)
                world_centre, half = (lo + hi) * 0.5, (hi - lo) * 0.5
            else:
                world_centre = np.asarray(brush.get('pos') or (0.0, 0.0, 0.0), dtype=np.float64)
                half = np.asarray(brush.get('size') or (64.0, 64.0, 64.0), dtype=np.float64) * 0.5
            centre = rigid.qmat(q[None])[0].T @ (world_centre - _origin_of(entity))
        half = np.maximum(half, 0.5)
        if props.get('rolls'):
            kind, half = SPHERE, np.full(3, half.max())
        elif props.get('topples') and not props.get('brush_body') and _round(props):
            radius = 0.5 * (half[0] + half[2])
            kind, half = CYLINDER, np.array([radius, half[1], radius])
        else:
            # A box: one that topples (a chair) goes over as a box does.
            kind = BOX
        return kind, half, centre, q

    def register_body(self, entity, brush, rest_callback=None):
        """Register one body; its row is packed before the next step."""
        entity_id = id(entity)
        body = self.bodies.get(entity_id)
        if body is not None and body._stowed is not None:
            # Registered afresh while parked: taken from its descriptor.
            body._stowed = None
            self._stowed.pop(entity_id, None)
            if entity_id in self._removed:
                self._removed.discard(entity_id)
            else:
                self._entities.append(entity)
        if body is None:
            body = PhysicsBody(self, entity, entity_id)
            self.bodies[entity_id] = body
            if entity_id in self._removed:
                # Removed and back before the repack: still listed, and taken
                # afresh -- its old row went with the removal.
                self._removed.discard(entity_id)
            else:
                self._entities.append(entity)
        props = getattr(entity, 'properties', None)
        props = props if isinstance(props, dict) else {}
        kind, half, offset, q = self._shape_of(entity, brush)
        mass = max(self.MIN_MASS, _float(props.get('mass', self.STANDARD_MASS),
                                         self.STANDARD_MASS))
        moments = rigid.inertia(np.array([kind]), half[None], np.array([mass]))[0]
        origin = _origin_of(entity)
        spin = np.radians(np.asarray(props.get('drop_angular_velocity') or (0.0, 0.0, 0.0),
                                     dtype=np.float64).reshape(3))
        body.rest_callback = rest_callback
        body._fresh = True
        centre = origin + rigid.qmat(q[None])[0] @ offset
        body._mesh = (mesh_columns.prepare(mesh_columns.proxy_triangles(brush))
                      if brush.get('_collision_mode') == 'mesh' else None)
        body._mesh_frame = (centre, rigid.qmat(q[None])[0]) if body._mesh is not None else None
        body._brush = brush if getattr(entity, 'brush', None) is brush else None
        body._geometry = brush.get('_body_geometry')
        body._initial = {
            '_rows.position': centre,
            '_rows.orientation': q,
            '_rows.kind': kind,
            '_rows.half': half,
            '_rows.inv_mass': 1.0 / mass,
            '_rows.inv_moments': 1.0 / moments,
            '_rows.restitution': float(self.restitution(
                _float(props.get('bounciness'), 0.0), mass)) if props.get('bounciness') else 0.0,
            '_rows.falls': bool(props.get('gravity', True)),
            '_rows.coarse': bool(props.get('is_debris')),
            '_rows.spin_damping': max(rigid.ANGULAR_DAMPING,
                                      _float(props.get('angular_damping'), 0.0)),
            '_rows.spin': np.where(np.isfinite(spin), spin, 0.0),
            '_drop_spin': np.where(np.isfinite(spin), spin, 0.0),
            '_offset': offset,
            '_origin': origin,
            '_mass': mass,
            '_friction': max(0.0, min(1.0, _float(props.get('friction', 0.55), 0.55))),
            '_damping': max(0.0, _float(props.get('linear_damping', 0.08), 0.08)),
            '_solid': not bool(props.get('no_collision', True)),
            '_physics_enabled': bool(props.get('physics_enabled', False)),
            '_topples': bool(props.get('topples')),
        }
        self._dirty = True
        return body

    def _pack(self):
        if not self._dirty:
            return
        if self._removed:
            removed = self._removed
            self._entities[:] = [e for e in self._entities if id(e) not in removed]
            for entity_id in removed:
                self._written.pop(entity_id, None)
            removed.clear()
        entities = self._entities
        n = len(entities)
        bodies = self.bodies
        ids = [id(entity) for entity in entities]
        old_index = self._indices
        was = np.fromiter((old_index.get(i, -1) for i in ids), dtype=np.int64, count=n)
        fresh = np.fromiter((bodies[i]._fresh for i in ids), dtype=np.bool_, count=n)
        kept = (was >= 0) & ~fresh
        kept_new = np.flatnonzero(kept)
        kept_old = was[kept_new]
        old = {name: self._column(name) for name in _COLUMNS}
        old_support = self._support
        old_entities = self._entities_before

        self._indices = dict(zip(ids, range(n)))
        self._allocate(n)
        for name in _COLUMNS:
            if kept_new.size:
                self._column(name)[kept_new] = old[name][kept_old]
        # A packed body's support, by entity: rows are renumbered.
        if kept_new.size:
            for row, support in zip(kept_new.tolist(), old_support[kept_old].tolist()):
                entity = old_entities[support] if 0 <= support < len(old_entities) else None
                self._support[row] = (self._indices.get(id(entity), -1)
                                      if entity is not None else -1)
        # The rest -- new, or registered again -- from their descriptors, and
        # their hidden/disabled flags and tier read afresh.
        for i in np.flatnonzero(~kept).tolist():
            body = bodies[ids[i]]
            for name, value in body._initial.items():
                self._column(name)[i] = value
            props = getattr(entities[i], 'properties', None)
            if isinstance(props, dict):
                self._inactive[i] = bool(props.get('disabled') or props.get('hidden'))
                self._tier[i] = props.get(SIM_TIER_KEY) or TIER_NEAR
            self._was_tipped[i] = self._tipped(np.array([i]))[0]
        for body in bodies.values():
            body._fresh = False
        self._entities_before = list(entities)
        self._meshed = np.fromiter((bodies[i]._mesh is not None for i in ids),
                                   dtype=np.bool_, count=n)
        #: Rows of brushes made prop_physics, drawn where their bodies are.
        self._brushes = [i for i, entity_id in enumerate(ids)
                         if bodies[entity_id]._brush is not None]
        self._any_mesh = bool(self._meshed.any())
        self._prev_position = None
        self._prev_orientation = None
        self._stepped = np.empty(0, dtype=np.int64)
        self._boxes = None
        self._proxy_row = {}
        for i, entity_id in enumerate(ids):
            proxy = bodies[entity_id].proxy
            if proxy is not None:
                self._proxy_row[id(proxy)] = i
        self._settle_due = bool(self._pending_settle.any())
        if self._recover_rows is None or self._recover_rows:
            self._recover_rows = None                 # renumbered: look at all
        elif not kept.all():
            self._recover_rows = set(np.flatnonzero(~kept).tolist())
        self._dirty = False

    def _set_mass(self, i, value):
        mass = max(self.MIN_MASS, float(value))
        rows = self._rows
        self._mass[i] = mass
        rows.inv_mass[i] = 1.0 / mass
        rows.inv_moments[i] = 1.0 / rigid.inertia(rows.kind[i:i + 1], rows.half[i:i + 1],
                                                  np.array([mass]))[0]

    def get_body(self, entity):
        self._pack()
        return self.bodies.get(id(entity))

    def rebuild(self, brushes):
        self.clear()
        for brush in brushes:
            if not brush.get('_physics_body'):
                continue
            entity = brush.get('_physics_entity')
            if entity is not None:
                self.register_body(entity, brush)
        self._pack()
        self._settle_sunk_bodies()
        if self._brushes:
            # Physics brushes: drawn where their bodies are from the start.
            self._publish(np.array(self._brushes, dtype=np.int64))
            brush_placement.note_runtime_change()
        # Waking what floats waits for the first step: simulation tiers are
        # stamped after the world is built (Big World's play_start).
        self._wake_floating_pending = True

    def add_body(self, brush):
        """Add one body while the session runs (a physics Prop spawned in
        play). The others carry on as they are. Returns its body."""
        entity = brush.get('_physics_entity')
        if entity is None:
            return None
        body = self.register_body(entity, brush)
        self._pack()
        index = self._indices.get(id(entity))
        if index is not None:
            self._settle_sunk_bodies(np.array([index]))
            self._wake_floating_near_bodies(np.array([index]))
        return body

    def add_bodies(self, brushes):
        """:meth:`add_body` for several at once (a barrel's debris): one
        repack, and one settle and wake pass over them all, not one per body.
        Returns their bodies."""
        bodies, entities = [], []
        for brush in brushes:
            entity = brush.get('_physics_entity')
            if entity is None:
                continue
            bodies.append(self.register_body(entity, brush))
            entities.append(entity)
        if not bodies:
            return bodies
        self._pack()
        indices = [self._indices.get(id(entity)) for entity in entities]
        indices = np.array([i for i in indices if i is not None], dtype=np.intp)
        if indices.size:
            self._settle_sunk_bodies(indices)
            self._wake_floating_near_bodies(indices)
        return bodies

    def remove_body(self, entity):
        """Remove *entity*'s body (it was despawned). What stood on it falls.
        Returns whether it had one.

        Its row goes at the next repack, with every other body added or
        removed since: a level despawning a crowd repacks once."""
        body = self.bodies.pop(id(entity), None)
        if body is None:
            return False
        if self._stowed.pop(id(entity), None) is not None:
            body._stowed = None
            body.clear()
            if not self.bodies:
                self.clear()
            return True
        index = self._indices.pop(id(entity), None)
        if index is not None:
            self._wake_dependents(np.array([index]))
            self._rows.solid[index] = False
            self._solid[index] = False
        if body.proxy is not None:
            if self.runtime_entries.pop(id(body.proxy), None) is not None:
                brush_placement.note_runtime_change()
        body.clear()
        if not self.bodies:
            self.clear()
            return True
        self._removed.add(id(entity))
        self._dirty = True
        return True

    # -- control -----------------------------------------------------------------

    def _set_kinematic_index(self, index, value):
        """Carried (kinematic): where the engine puts it, an obstacle to the
        other bodies and never moved by them. Picked up, a barrel stands up
        in the hands; put down, a body keeps the speed it was carried at."""
        if index is None:
            return
        self._pack()
        rows = self._rows
        entity = self._entities[index]
        self._held[index] = False
        if value:
            if not self._kinematic[index]:
                rows.velocity[index] = 0.0
                if self._topples[index] and self._tipped(np.array([index]))[0]:
                    q = _upright(rows.orientation[index], self._up_at(index))
                    props = getattr(entity, 'properties', None)
                    if isinstance(props, dict):
                        props['rotation'] = rotation_from_quat(q)[0].tolist()
                        touch(entity)
            self._wake_dependents(np.array([index]))
            rows.spin[index] = 0.0
            rows.awake[index] = False
            self._kinematic[index] = True
        else:
            if self._kinematic[index]:
                # Let go: it turns as its Prop says a dropped one does.
                rows.spin[index] = self._drop_spin[index]
            self._kinematic[index] = False
            rows.awake[index] = True
            rows.still[index] = 0.0
        self._take_placement(index)
        self._boxes = None

    def set_kinematic(self, entity, value):
        self._pack()
        self._set_kinematic_index(self._indices.get(id(entity)), bool(value))

    def hold(self, entity, origin, turn=0.0):
        """Hold *entity*'s body in the hands: steered each step toward having
        its origin at *origin*, turned *turn* degrees about the vertical from
        how it was when taken (stood up first, if it toppled). It stays a
        body all the while -- walls stop it, it shoves light bodies, and the
        player neither collides with it nor stands on it. Call every tick
        while it is held; :meth:`let_go` ends it.

        Returns True when this call took hold (it was not held before), False
        when it went on holding, None when *entity* has no body."""
        self._pack()
        index = self._indices.get(id(entity))
        if index is None:
            return None
        origin = np.asarray(origin, dtype=np.float64).reshape(3)
        if not np.isfinite(origin).all():
            return False
        rows = self._rows
        taken = not self._held[index]
        if taken:
            if self._kinematic[index]:
                self._kinematic[index] = False
                self._boxes = None
            q = rows.orientation[index]
            self._hold_up[index] = np.nan
            if self._topples[index]:
                own = self._ups(np.array([index]))
                if self._tipped(np.array([index]))[0]:
                    q = _upright(q, None if own is None else own[0][0])
                if own is not None and own[1][0] >= rigid.ZERO_G_PULL:
                    # Standing (or stood up) along its own gravity: turned
                    # about that in the hands, not the world's vertical.
                    self._hold_up[index] = own[0][0]
            self._hold_turn[index] = q
            self._hold_was[index] = np.nan
            self._held[index] = True
            self._blame[index] = True
            self._support[index] = -1
            self._wake_dependents(np.array([index]))
        try:
            turn = float(turn)
        except (TypeError, ValueError):
            turn = 0.0
        axis = self._hold_up[index]
        if np.isnan(axis[0]):
            spun = quat_from_rotation([0.0, turn, 0.0])[0:1]
        else:
            # Stood up along its own gravity: turned about that, so it
            # stays standing along it.
            half = math.radians(turn) * 0.5
            spun = np.concatenate(([math.cos(half)], axis * math.sin(half)))[None]
        q = rigid.qmul(spun, self._hold_turn[index][None])[0]
        self._hold_q[index] = q
        self._hold_at[index] = origin + rigid.qmat(q[None])[0] @ self._offset[index]
        if not rows.awake[index]:
            rows.awake[index] = True
            rows.still[index] = 0.0
        return taken

    def let_go(self, entity, velocity=None):
        """Stop holding *entity*'s body. With *velocity* (a throw) it leaves
        at that; without, it keeps how it was moving, but no faster than
        :attr:`DROP_SPEED`."""
        self._pack()
        index = self._indices.get(id(entity))
        if index is None or not self._held[index]:
            return
        self._held[index] = False
        self._blame[index] = True
        rows = self._rows
        if velocity is not None:
            v = np.asarray(velocity, dtype=np.float64).reshape(3)
            if np.isfinite(v).all():
                rows.velocity[index] = v
        else:
            speed = float(np.linalg.norm(rows.velocity[index]))
            if speed > self.DROP_SPEED:
                rows.velocity[index] *= self.DROP_SPEED / speed
            # Put down, it turns as its Prop says a dropped one does.
            rows.spin[index] = self._drop_spin[index]
        rows.awake[index] = True
        rows.still[index] = 0.0

    def is_held(self, entity):
        self._pack()
        index = self._indices.get(id(entity))
        return bool(index is not None and self._held[index])

    def hold_gap(self, entity):
        """How far a held body is from where the hands have it, or None."""
        self._pack()
        index = self._indices.get(id(entity))
        if index is None or not self._held[index]:
            return None
        return float(np.linalg.norm(self._rows.position[index] - self._hold_at[index]))

    def _steer_held(self):
        """Set each held body's velocity and spin to follow the hands."""
        held = np.flatnonzero(self._held & self._physics_enabled & ~self._inactive
                              & ~self._kinematic)
        if not held.size:
            return
        dt = self.FIXED_DT * max(0.0, float(self.time_scale))
        if not dt > 0.0:
            return
        rows = self._rows
        weight = 1.0 / np.sqrt(np.maximum(self._mass[held] / self.STANDARD_MASS, 1.0))
        at, was = self._hold_at[held], self._hold_was[held]
        follow = np.where(np.isfinite(was), (at - np.where(np.isfinite(was), was, at)) / dt, 0.0)
        self._hold_was[held] = at
        want = follow + (at - rows.position[held]) / self.HOLD_TIME
        want = _capped(want, self.HOLD_SPEED * weight)
        change = _capped(want - rows.velocity[held], self.HOLD_ACCEL * weight * dt)
        rows.velocity[held] += change
        q, target = rows.orientation[held], self._hold_q[held]
        error = rigid.qmul(target, q * np.array([1.0, -1.0, -1.0, -1.0]))
        error *= np.where(error[:, 0] < 0.0, -1.0, 1.0)[:, None]
        half = np.arccos(np.clip(error[:, 0], -1.0, 1.0))
        s = np.sin(half)
        axis = np.where(s[:, None] > 1e-9, error[:, 1:] / np.maximum(s, 1e-9)[:, None], 0.0)
        rows.spin[held] = _capped(axis * (2.0 * half / self.HOLD_TURN_TIME)[:, None],
                                  self.HOLD_SPIN * weight)
        rows.awake[held] = True
        rows.still[held] = 0.0

    def _take_placement(self, index):
        """Read where the engine put *index*'s entity: its origin and turn."""
        entity = self._entities[index]
        rows = self._rows
        q = _rotation_of(entity)
        origin = _origin_of(entity)
        if not np.isfinite(origin).all():
            # Put nowhere: it sleeps, stopped, until it is put somewhere.
            rows.position[index] = np.nan
            rows.velocity[index] = 0.0
            rows.spin[index] = 0.0
            rows.awake[index] = False
            self._boxes = None
            return
        rows.orientation[index] = q
        self._origin[index] = origin
        rows.position[index] = origin + rigid.qmat(q[None])[0] @ self._offset[index]
        self._placed(index)
        if self._recover_rows is not None:
            self._recover_rows.add(int(index))

    def _placed(self, index):
        """Drawn where it is now, not on its way there."""
        if self._prev_position is not None and len(self._prev_position) == len(self._origin):
            self._prev_position[index] = self._rows.position[index]
            self._prev_orientation[index] = self._rows.orientation[index]

    def _wake_index(self, index, velocity=None):
        if index is None:
            return
        self._pack()
        rows = self._rows
        if velocity is not None:
            v = np.asarray(velocity, dtype=np.float64).reshape(3)
            if np.isfinite(v).all():
                rows.velocity[index] = v
        if self._kinematic[index]:
            self._boxes = None
        self._kinematic[index] = False
        self._quiet[index] = False
        if not rows.awake[index]:
            rows.awake[index] = True
            rows.still[index] = 0.0
            self._wake_dependents(np.array([index]))

    def wake(self, entity, velocity=None):
        self._pack()
        self._wake_index(self._indices.get(id(entity)), velocity)

    def wake_all(self):
        """Wake every body that can move (the console's controls changed)."""
        self._pack()
        active = self._physics_enabled & ~self._kinematic
        self._rows.awake[active] = True
        self._rows.still[active] = 0.0
        if self.gravity_field is not None:
            self._gravity_known[:] = False          # world gravity may have changed

    def reset_controls(self):
        """The world controls back to their defaults; every body woken."""
        self.gravity = float(self.GRAVITY)
        self.time_scale = float(self.DEFAULT_TIME_SCALE)
        self.friction_scale = float(self.DEFAULT_FRICTION_SCALE)
        self.damping_scale = float(self.DEFAULT_DAMPING_SCALE)
        self.sleep_enabled = bool(self.DEFAULT_SLEEP_ENABLED)
        self.wake_all()

    def sync_entity_position(self, entity, wake=False):
        """The engine moved *entity* (a teleport, a cutscene): take where it
        is now. With *wake*, it falls from there, still."""
        self._pack()
        index = self._indices.get(id(entity))
        if index is None:
            return
        self._take_placement(index)
        self._wake_dependents(np.array([index]))
        self._boxes = None
        if wake:
            self._kinematic[index] = False
            self._rows.velocity[index] = 0.0
            self._rows.spin[index] = 0.0
            self._rows.awake[index] = True
            self._rows.still[index] = 0.0

    def restore_placements(self, entities):
        """A saved game put *entities* back where they were saved: take
        those placements, stopped (the live session's motion is not the
        save's). Whatever rests on them is woken, as for any move; of them,
        only those with nothing under them wake (as when a world is built),
        so a body at rest stays asleep and fires no OnRest for being loaded.
        Without this, a sleeping body kept its row where the live session
        had it and, when woken, was written back there; an awake one was
        on its next step."""
        self._pack()
        found = [self._indices.get(id(entity)) for entity in entities]
        found = np.array([index for index in found if index is not None], dtype=np.int64)
        if not found.size:
            return
        for index in found.tolist():
            self._take_placement(index)
        rows = self._rows
        rows.velocity[found] = 0.0
        rows.spin[found] = 0.0
        self._wake_dependents(found)
        self._boxes = None
        self._wake_floating_near_bodies(found)

    def set_rest_callback(self, entity, callback):
        """The engine's own rest handler for *entity* (a Prop's OnRest). One
        slot, and the engine's: anything else listens with :meth:`on_rest`."""
        body = self.get_body(entity)
        if body is not None:
            body.set_rest_callback(callback)

    def on_rest(self, entity, callback):
        """Also call ``callback(entity)`` each time *entity*'s body comes to
        rest. Any number may listen; none replaces another."""
        body = self.get_body(entity)
        if body is not None and callback not in body.rest_listeners:
            body.rest_listeners.append(callback)

    def off_rest(self, entity, callback):
        body = self.get_body(entity)
        if body is not None and callback in body.rest_listeners:
            body.rest_listeners.remove(callback)

    def on_impact(self, entity, callback):
        """Call ``callback(entity, speed, other)`` each step *entity*'s body
        meets something faster than :attr:`IMPACT_SPEED` (units a second,
        along the contact): the floor it lands on, a wall, another body
        (*other*: that body's entity, or None for the world), or a body
        that runs into it. What a barrel's impact damage listens to. Costs
        nothing while nobody listens."""
        body = self.get_body(entity)
        if body is not None and callback not in body.impact_listeners:
            body.impact_listeners.append(callback)
            self._impact_listeners += 1

    def off_impact(self, entity, callback):
        body = self.get_body(entity)
        if body is not None and callback in body.impact_listeners:
            body.impact_listeners.remove(callback)
            self._impact_listeners -= 1

    def _pushable(self, index):
        return (index is not None and self._physics_enabled[index]
                and not self._kinematic[index] and not self._inactive[index])

    def _apply(self, rows_, impulse, point=None):
        """Change the bodies *rows_*' velocity by ``impulse / mass``, and their
        spin by the impulse's turn about the centre, met at *point*."""
        rows = self._rows
        rows.velocity[rows_] += impulse * rows.inv_mass[rows_, None]
        if point is not None:
            arm = point - rows.position[rows_]
            turn = rigid._cross(arm, impulse)
            rotation = rigid.qmat(rows.orientation[rows_])
            rows.spin[rows_] += rigid._inv_inertia_apply(rotation, rows.inv_moments[rows_], turn)
        asleep = rows_[~rows.awake[rows_]]
        rows.awake[rows_] = True
        rows.still[rows_] = 0.0
        self._quiet[rows_] = False
        if asleep.size:
            self._wake_dependents(asleep)

    def impulse(self, entity, impulse, point=None):
        """Push *entity*'s body: its velocity changes by ``impulse / mass``
        (mass in kilograms, the impulse in kg units a second), so the same
        push moves a heavy body less, and -- given the *point* it is pushed
        at -- it turns as well, by its inertia. It wakes, with
        whatever rests on it. Returns whether it had a body to push."""
        self._pack()
        index = self._indices.get(id(entity))
        if not self._pushable(index):
            return False
        push = np.asarray(impulse, dtype=np.float64).reshape(3)
        if not np.isfinite(push).all():
            return False
        at = None
        if point is not None:
            at = np.asarray(point, dtype=np.float64).reshape(1, 3)
            if not np.isfinite(at).all():
                at = None
        self._apply(np.array([index]), push[None], at)
        return True

    def impulse_radial(self, centre, radius, strength):
        """Push every body within *radius* of *centre* away from it: an
        explosion. *strength* is the impulse at the centre, falling to
        nothing at the radius. Each is pushed where it is nearest the blast,
        so a body off to one side is turned as well, and a standing barrel
        thrown faster than a run goes over, away from it. Returns the
        entities pushed."""
        self._pack()
        centre = np.asarray(centre, dtype=np.float64).reshape(3)
        radius = float(radius)
        if not radius > 0.0 or not self._entities or not np.isfinite(centre).all():
            return []
        found = self._rows_in_box(centre - radius, centre + radius)
        found = found[~self._kinematic[found] & self._physics_enabled[found]]
        if not found.size:
            return []
        rows = self._rows
        away = rows.position[found] - centre
        distance = np.linalg.norm(away, axis=1)
        inside = distance < radius
        found, away, distance = found[inside], away[inside], distance[inside]
        if not found.size:
            return []
        own = self._ups(found)
        straight_up = np.array([0.0, 1.0, 0.0]) if own is None else np.where(
            own[1][:, None] >= rigid.ZERO_G_PULL, own[0], np.array([0.0, 1.0, 0.0]))
        direction = np.where(distance[:, None] > 1e-6,
                             away / np.maximum(distance, 1e-6)[:, None],
                             straight_up)
        push = float(strength) * (1.0 - distance / radius)
        lo, hi = self._world_boxes()
        # Where it is nearest the blast, at its centre's height: thrown,
        # and turned by a blast off to one side.
        nearest = np.clip(centre, lo[found], hi[found])
        if own is None:
            nearest[:, 1] = rows.position[found, 1]
        else:                           # its height along its own up
            u = own[0]
            nearest -= u * rigid._dot(nearest - rows.position[found], u)[:, None]
        self._apply(found, direction * push[:, None], nearest)
        # Thrown faster than a run, a standing barrel goes over, away.
        fast = push * rows.inv_mass[found] >= self.PUSH_HIGH_SPEED
        for i, d in zip(found[fast].tolist(), direction[fast]):
            if self._topples[i]:
                self._topple_index(i, d)
        return [self._entities[i] for i in found.tolist()]

    def topple(self, entity, direction=(1.0, 0.0, 0.0)):
        """Knock *entity*'s body over toward *direction*, if it is one that
        falls over (a barrel) and is standing. Returns whether it was
        knocked."""
        self._pack()
        return self._topple_index(self._indices.get(id(entity)), direction)

    def _topple_index(self, index, direction):
        if (not self._pushable(index) or not self._topples[index]
                or self._tipped(np.array([index]))[0]):
            return False
        d = np.asarray(direction, dtype=np.float64).reshape(3).copy()
        up, pull = np.array([0.0, 1.0, 0.0]), abs(self.gravity)
        own = self._ups(np.array([index]))
        if own is not None:
            up, pull = own[0][0], float(own[1][0])
            if pull < rigid.ZERO_G_PULL:
                return False                # zero-g: there is no over
            d -= up * float(d @ up)
        else:
            d[1] = 0.0
        length = np.linalg.norm(d)
        if not length > 1e-9:
            return False
        d /= length
        rows = self._rows
        # A shove at the top: enough to carry it past its balance.
        half_height = rows.half[index, 1]
        radius = rows.half[index, 0]
        need = 2.5 * math.sqrt(pull * max(radius, 1.0)) / max(half_height, 1.0)
        rows.spin[index] += np.cross(up, d) * max(need, 3.0)
        rows.velocity[index] += d * 30.0
        self._wake_index(index)
        return True

    def stand(self, entity):
        """Stand *entity*'s body up again if it is lying. Returns whether it
        was."""
        self._pack()
        index = self._indices.get(id(entity))
        if index is None or not self._tipped(np.array([index]))[0]:
            return False
        rows = self._rows
        r = np.array([index])
        own = self._ups(r)
        if own is not None and own[0][0, 1] < 0.999:
            # Stood up along its own gravity, its foot where it was.
            up = own[0]
            along = float(rows.position[index] @ up[0])
            bottom = along - self._reach_down(r, up)[0]
            rows.orientation[index] = _upright(rows.orientation[index], up[0])
            rows.position[index] += up[0] * (bottom + self._reach_down(r, up)[0] + 0.5 - along)
        else:
            bottom = rows.position[index, 1] - self._reach_down(r)[0]
            rows.orientation[index] = _upright(rows.orientation[index])
            rows.position[index, 1] = bottom + self._reach_down(r)[0] + 0.5
        rows.velocity[index] = 0.0
        rows.spin[index] = 0.0
        self._sync(r)
        self._placed(index)
        self._wake_index(index)
        return True

    # -- queries -------------------------------------------------------------------

    def _reach_down(self, rows_, up=None):
        """How far each body reaches from its centre along *up* (``(n, 3)``,
        or None: the world's): down to its foot."""
        rows = self._rows
        down = np.tile(np.array([0.0, 1.0, 0.0]), (len(rows_), 1)) if up is None else up
        return rigid._extent(rows.kind[rows_], rows.half[rows_],
                             rigid.qmat(rows.orientation[rows_]), down)

    def _up_at(self, index):
        """Row *index*'s own up, or None: the world's."""
        own = self._ups(np.array([index]))
        return None if own is None else own[0][0]

    def _tipped(self, rows_):
        """Whether each body's own up is more than 45 degrees from the world's
        -- or from its gravity's, in a volume. In zero-g nothing is lying."""
        own = self._ups(rows_)
        if own is not None:
            up, pull = own
            axis = rigid.qmat(self._rows.orientation[rows_])[:, :, 1]
            return (rigid._dot(axis, up) < math.sqrt(0.5)) & (pull >= rigid.ZERO_G_PULL)
        q = self._rows.orientation[rows_]
        # The world-y of the body's y axis: 1 - 2 (x^2 + z^2).
        up = 1.0 - 2.0 * (q[:, 1] ** 2 + q[:, 3] ** 2)
        return up < math.sqrt(0.5)

    def _world_boxes(self):
        """``(lo, hi)``: every body's box in the world, as it stands now."""
        if self._boxes is None:
            rows = self._rows
            n = len(rows.position)
            if not n:
                self._boxes = (np.empty((0, 3)), np.empty((0, 3)))
            else:
                rotation = rigid.qmat(rows.orientation)
                half = np.einsum('nij,nj->ni', np.abs(rotation), rows.half)
                round_ = rows.kind != BOX
                if round_.any():
                    # A cylinder's box from its rims; a sphere's, its radius.
                    axis = rotation[:, :, 1]
                    side = np.sqrt(np.maximum(0.0, 1.0 - axis * axis))
                    cyl = np.abs(axis) * rows.half[:, 1:2] + side * rows.half[:, 0:1]
                    half = np.where((rows.kind == CYLINDER)[:, None], cyl, half)
                    half = np.where((rows.kind == SPHERE)[:, None],
                                    rows.half[:, 0:1].repeat(3, 1), half)
                self._boxes = (rows.position - half, rows.position + half)
        return self._boxes

    def _rows_in_box(self, lo, hi):
        """The solid, active body rows whose box overlaps ``lo..hi``."""
        self._pack()
        if not self._entities:
            return np.empty(0, dtype=np.int64)
        blo, bhi = self._world_boxes()
        lo = np.asarray(lo, dtype=np.float64).reshape(3)
        hi = np.asarray(hi, dtype=np.float64).reshape(3)
        hit = (np.all((blo <= hi) & (bhi >= lo), axis=1) & self._solid
               & ~self._inactive & self._physics_enabled)
        return np.flatnonzero(hit)

    def bodies_in_box(self, lo, hi):
        """The entities whose (solid, simulated) body overlaps the box
        ``lo..hi``."""
        try:
            rows = self._rows_in_box(lo, hi)
        except (TypeError, ValueError):
            return []
        return [self._entities[i] for i in rows.tolist()]

    def bodies_near(self, point, radius):
        """The entities whose body's centre is within *radius* of *point*."""
        try:
            point = np.asarray(point, dtype=np.float64).reshape(3)
            radius = float(radius)
        except (TypeError, ValueError):
            return []
        if not radius >= 0.0 or not np.isfinite(point).all():
            return []
        rows = self._rows_in_box(point - radius, point + radius)
        if not rows.size:
            return []
        away = self._rows.position[rows] - point
        near = np.einsum('ij,ij->i', away, away) <= radius * radius
        return [self._entities[i] for i in rows[near].tolist()]

    def overlap(self, entity, other):
        """How far *entity*'s and *other*'s bodies are inside each other, as
        they are turned (zero or less: apart). None if either has no body."""
        self._pack()
        i, j = self._indices.get(id(entity)), self._indices.get(id(other))
        if i is None or j is None or i == j:
            return None
        rows = self._rows
        rotation = rigid.qmat(rows.orientation)
        _normal, depth = rigid._pair_axis(rows.kind, rows.half, rows.position, rotation,
                                          np.array([i]), np.array([j]))
        return float(depth[0])

    def raycast(self, origin, direction, reach):
        """The first body a ray meets: ``(entity, distance)`` or None. Each
        body is tested as its box, in its own frame."""
        self._pack()
        if not self._entities:
            return None
        try:
            o = np.array([float(v) for v in origin])
            d = np.array([float(v) for v in direction])
            reach = float(reach)
        except (TypeError, ValueError):
            return None
        if o.shape != (3,) or d.shape != (3,):
            return None
        length = float(np.linalg.norm(d))
        if not (0.0 < length < math.inf) or not np.isfinite(o).all() or not reach >= 0.0:
            return None
        d /= length
        end = o + d * min(reach, 1e9)
        rows_ = self._rows_in_box(np.minimum(o, end) - 1.0, np.maximum(o, end) + 1.0)
        if not rows_.size:
            return None
        rows = self._rows
        rotation = rigid.qmat(rows.orientation[rows_])
        lo_ = np.einsum('nji,nj->ni', rotation, o - rows.position[rows_])
        dir_ = np.einsum('nji,j->ni', rotation, d)
        half = rows.half[rows_]
        with np.errstate(divide='ignore', invalid='ignore'):
            t1 = (-half - lo_) / dir_
            t2 = (half - lo_) / dir_
        flat = np.abs(dir_) < 1e-12
        inside = np.abs(lo_) <= half
        near = np.where(flat, np.where(inside, -np.inf, np.inf), np.minimum(t1, t2))
        far = np.where(flat, np.where(inside, np.inf, -np.inf), np.maximum(t1, t2))
        enter = near.max(axis=1)
        leave = far.min(axis=1)
        met = (enter <= leave) & (leave >= 0.0) & (enter <= reach)
        if not met.any():
            return None
        distance = np.maximum(enter, 0.0)
        distance[~met] = np.inf
        k = int(distance.argmin())
        return self._entities[int(rows_[k])], float(distance[k])

    def drain_events(self):
        """What happened since the last call, for whoever set
        :attr:`events_wanted`: ``(kind, entity, data)`` tuples --

        * ``'rest'``: a body came to rest;
        * ``'landed'``: it came down onto the ground (``speed``);
        * ``'contact'``: it ran into something (``other``: the entity it
          met, or None for the world; ``axis``: the main axis of the contact's
          normal; ``speed``);
        * ``'toppled'``: it went over (``axis``, ``sign``: the way it leans).

        Nothing is recorded, at any cost, while nobody wants it.
        """
        events, self._events = self._events, []
        return events

    def entities_that_changed_cell(self):
        """Bodies whose origin crossed a cell boundary since the last call:
        the ones a spatial index filed by position has to re-file. One
        comparison over the rows; normally empty."""
        self._pack()
        if not self._entities:
            self._reported_cell = None
            self._reported_at = None
            return ()
        stamp = self._origin.tobytes()
        previous = self._reported_cell
        if (previous is not None and stamp == self._reported_at
                and len(previous) == len(self._origin)):
            if change_detection.ORACLE:
                cx, cz = cells_of_points(self._origin[:, 0], self._origin[:, 2])
                if not np.array_equal(np.stack((cx, cz), axis=1), previous):
                    change_detection.missed("bodies at the same positions are in other cells")
            return ()
        self._reported_at = stamp
        cx, cz = cells_of_points(self._origin[:, 0], self._origin[:, 2])
        current = np.stack((cx, cz), axis=1)
        if previous is None or previous.shape != current.shape:
            # First call, or the rows changed: registration filed every body
            # where it is, so nothing is stale.
            self._reported_cell = current
            return ()
        changed = np.flatnonzero(np.any(current != previous, axis=1))
        self._reported_cell = current
        return [self._entities[i] for i in changed.tolist()] if changed.size else ()

    # -- flags --------------------------------------------------------------------

    def _refresh_flags(self):
        """Take the hidden/disabled flags and simulation tiers the change
        journal says have changed: the only way Soma hears of them. An
        overflowing journal falls back to one complete refresh."""
        changes = JOURNAL.drain(self)
        if not changes:
            return
        if changes is OVERFLOW:
            indices = range(len(self._entities))
            back = list(self._stowed)
        else:
            changed = [entity_id for entity_id, flags in changes.items()
                       if flags & (STATE | VISIBILITY)]
            indices = [self._indices.get(entity_id) for entity_id in changed]
            back = [entity_id for entity_id in changed if entity_id in self._stowed] \
                if self._stowed else ()
        parked = []
        for index in indices:
            if index is None:
                continue
            props = getattr(self._entities[index], 'properties', None)
            if not isinstance(props, dict):
                continue
            inactive = bool(props.get('disabled') or props.get('hidden'))
            if self._inactive[index] and not inactive:
                self._pending_settle[index] = True
                self._settle_due = True
            elif inactive and not self._inactive[index]:
                # Gone from under whatever rested on it.
                self._wake_dependents(np.array([index]))
            self._inactive[index] = inactive
            self._tier[index] = props.get(SIM_TIER_KEY) or TIER_NEAR
            if inactive and self._tier[index] >= TIER_DORMANT:
                parked.append(index)
        for entity_id in back:
            if not _parked(self._stowed[entity_id]):
                self._unstow(entity_id)
        if parked:
            self._stow(parked)

    def _stow(self, indices):
        """Take parked bodies (hidden or disabled, and DORMANT: Big World
        parks a cell so) out of the arrays, their rows kept on their
        handles: a parked body costs nothing a step, however many there
        are. Its cell coming back puts the row back as it was."""
        names = tuple(_COLUMNS)
        for index in indices:
            entity = self._entities[index]
            entity_id = id(entity)
            body = self.bodies.get(entity_id)
            if body is None or entity_id in self._removed:
                continue
            body._stowed = {name: np.array(self._column(name)[index], copy=True)
                            for name in names}
            self._stowed[entity_id] = entity
            self._rows.solid[index] = False
            self._solid[index] = False
            if body.proxy is not None and self.runtime_entries.pop(id(body.proxy), None) is not None:
                brush_placement.note_runtime_change()
            self._removed.add(entity_id)
            self._dirty = True

    def _unstow(self, entity_id):
        entity = self._stowed.pop(entity_id)
        body = self.bodies.get(entity_id)
        if body is None or body._stowed is None:
            return
        saved, body._stowed = body._stowed, None
        saved['_pending_settle'] = np.array(True)
        saved['_support'] = np.array(-1)              # rows are renumbered
        saved['_gravity_known'] = np.array(False)     # volumes may have changed
        body._initial = saved
        body._fresh = True
        if entity_id in self._removed:
            self._removed.discard(entity_id)       # back before the repack
        else:
            self._entities.append(entity)
        self._dirty = True

    def _audit_flags(self, rows_):
        """Report awake bodies whose flags were changed behind the journal's
        back. It reports; it does not repair."""
        entities = self._entities
        for i in rows_.tolist():
            entity = entities[i]
            props = getattr(entity, 'properties', None)
            if not isinstance(props, dict) or id(entity) in self._audit_reported:
                continue
            inactive = bool(props.get('disabled') or props.get('hidden'))
            tier = props.get(SIM_TIER_KEY) or TIER_NEAR
            if inactive != bool(self._inactive[i]) or tier != int(self._tier[i]):
                self._audit_reported.add(id(entity))
                print("[Soma] %r: 'hidden', 'disabled' or its simulation tier was "
                      "changed without the change journal, so physics has not "
                      "heard of it. Write them with engine.spatial.set_live_flag "
                      "(plugins: api.set_flag), or call "
                      "engine.change_journal.touch(entity) after writing."
                      % (getattr(entity, 'name', None) or type(entity).__name__))

    def _wake_dependents(self, rows_):
        """Wake whatever rests on *rows_*, and whatever rests on that."""
        rows = self._rows
        if not len(rows_) or not (self._support >= 0).any():
            return
        frontier = np.zeros(len(self._support), dtype=np.bool_)
        frontier[np.asarray(rows_, dtype=np.int64)] = True
        while True:
            above = ((self._support >= 0) & frontier[np.maximum(self._support, 0)]
                     & ~rows.awake & ~self._kinematic)
            if not above.any():
                return
            rows.awake[above] = True
            rows.still[above] = 0.0
            self._support[above] = -1
            frontier = above

    # -- placement at the start -------------------------------------------------------

    def _floor_tops(self, x, z, y):
        """The highest floor top at or below each point, or -inf."""
        grid = self.spatial_grid
        tops = np.full(len(x), -np.inf)
        batch = getattr(grid, 'raycast_down_batch', None)
        if batch is not None:
            found = np.asarray(batch(x, z, y, passes=PASS_PROPS), dtype=np.float64)
            tops = np.where(np.isfinite(found), found, tops)
        else:
            raycast = getattr(grid, 'raycast_down', None)
            for k in range(len(x)) if raycast is not None else ():
                floor = raycast(float(x[k]), float(z[k]), float(y[k]), passes=PASS_PROPS)
                if floor is not None:
                    tops[k] = float(floor)
        heights = getattr(grid, 'terrain_heights', lambda _x, _z: None)(x, z)
        if heights is not None:
            heights = np.asarray(heights, dtype=np.float64)
            ground = np.isfinite(heights) & (heights <= y)
            tops = np.where(ground, np.maximum(tops, heights), tops)
        return tops

    def _settle_sunk_bodies(self, rows_=None):
        """Lift each body placed sunk into a floor onto its surface: a model
        whose origin is its centre -- a ball at floor height -- starts half in
        the floor, and would otherwise be pushed out the wrong way."""
        candidates = self._physics_enabled & self._solid & ~self._inactive
        if rows_ is not None:
            mask = np.zeros_like(candidates)
            mask[rows_] = True
            candidates &= mask
        found = np.flatnonzero(candidates)
        if not found.size:
            return
        own = self._ups(found)
        if own is not None:
            # Lifted along the world's y only where that is its up: one
            # pulled another way (or floating) is left to its contacts.
            found = found[own[0][:, 1] > 0.999]
            if not found.size:
                return
        rows = self._rows
        centre = rows.position[found]
        bottom = centre[:, 1] - self._reach_down(found)
        floor = self._floor_tops(centre[:, 0], centre[:, 2], centre[:, 1])
        lift = (floor > bottom) & (floor <= centre[:, 1])
        if lift.any():
            lifted = found[lift]
            rows.position[lifted, 1] += floor[lift] - bottom[lift]
            self._sync(lifted)
            self._placed_rows(lifted)

    def _placed_rows(self, rows_):
        for i in np.asarray(rows_).tolist():
            self._placed(i)

    def _wake_floating_near_bodies(self, among=None):
        """Wake every NEAR body (of *among*, or all) with nothing under it.
        Bodies start asleep and wake when touched; one placed in the air
        would hang there."""
        rows = self._rows
        mask = (self._physics_enabled & self._solid & ~self._kinematic
                & ~rows.awake & ~self._inactive & (self._tier == TIER_NEAR))
        if among is not None:
            chosen = np.zeros_like(mask)
            chosen[among] = True
            mask &= chosen
        found = np.flatnonzero(mask)
        if not found.size:
            return
        own = self._ups(found)
        rotation = rigid.qmat(rows.orientation)
        owner, local = rigid._points(rows.kind, rows.half, rotation, found)
        points = rows.position[owner] + np.einsum('nij,nj->ni', rotation[owner], local)
        held = np.zeros(len(rows.position), dtype=np.bool_)
        if own is None:
            points[:, 1] -= 2.0
            depth, normal = rigid.world_contacts(self.spatial_grid, points, points)
            held[owner[(depth > 0.0) & (normal[:, 1] > 0.3)]] = True
            ups = None
        else:
            # Looked for under each along its own gravity; in zero-g there
            # is nothing to fall onto, so it is held where it is.
            ups = np.zeros((len(rows.position), 3))
            ups[found] = own[0]
            u = ups[owner]
            points -= u * 2.0
            depth, normal = rigid.world_contacts(self.spatial_grid, points, points)
            held[owner[(depth > 0.0) & (rigid._dot(normal, u) > 0.3)]] = True
            held[found[own[1] < rigid.ZERO_G_PULL]] = True
        lo, hi = self._world_boxes()
        loose = found[~held[found]]
        if loose.size:
            # Standing on another body is held up too.
            others = np.flatnonzero(self._solid & ~self._inactive & self._physics_enabled)
            for i in loose.tolist():
                axis, sign = 1, 1.0             # its up: the world's, or its own
                if ups is not None:
                    axis = int(np.argmax(np.abs(ups[i])))
                    sign = 1.0 if ups[i, axis] >= 0.0 else -1.0
                below, above = lo[i], hi[i]
                if sign > 0.0:
                    below = below.copy()
                    below[axis] -= 2.0
                else:
                    above = above.copy()
                    above[axis] += 2.0
                touching = np.all((lo[others] <= above) & (hi[others] >= below), axis=1)
                touching &= others != i
                beneath = others[touching]
                if sign > 0.0:
                    beneath = beneath[hi[beneath, axis] <= lo[i, axis] + 2.0]
                else:
                    beneath = beneath[lo[beneath, axis] >= hi[i, axis] - 2.0]
                if beneath.size:
                    self._support[i] = int(beneath[0])
                else:
                    rows.awake[i] = True
                    self._quiet[i] = False
        # Those already at rest stay asleep: no OnRest as play starts.

    # -- gravity volumes --------------------------------------------------------------

    def _gravity_live(self):
        """The gravity volumes in play, or None: there are none, and every
        body falls the world's way by the code it always had (one attribute
        read). The volumes read again (a new list) ask every body anew.
        Volumes that pull no physics body (the player's or monsters' only)
        are none here."""
        field = self.gravity_field
        if field is None or not field.active or not field.affects & AFFECTS_PHYSICS:
            return None
        token = id(getattr(field, 'volumes', None))
        if token != self._gravity_token:
            self._gravity_token = token
            self._gravity_known[:] = False
            self._volume_downs = {id(v): _pull_of(v) for v in field.volumes}
        return field

    def _ask_gravity(self, field, index, dt):
        """Ask *field* the gravity of rows *index* and keep it in their rows:
        a volume's where one holds the body (its gravity not the world's),
        else the volume it left for :data:`GRACE_TIME` (counted down by
        *dt*), else NaN -- the world's. ``gravity_many`` looks a few up one
        by one and many with NumPy."""
        rows = self._rows
        column, grace = rows.gravity, self._gravity_grace
        world_y = float(self.gravity)
        held, down, scale, lo, hi = field.gravity_boxes(rows.position[index], AFFECTS_PHYSICS)
        self._gravity_lo[index] = lo
        self._gravity_hi[index] = hi
        inside = np.zeros(len(index), dtype=np.bool_)
        if held.any():
            g = down * (scale * -world_y)[:, None]
            g_world = g.copy()
            g_world[:, 1] -= world_y
            inside = held & np.any(np.abs(g_world) > 1e-6, axis=1)
            took = index[inside]
            column[took] = g[inside]
            grace[took] = GRACE_TIME
            # Held by a volume pulling as the world does: the world's at
            # once, and no grace from a volume it came out of.
            plain = index[held & ~inside]
            column[plain] = np.nan
            grace[plain] = 0.0
        out = index[~held]
        if out.size:
            left = grace[out] - dt
            keep = (left > 0.0) & ~np.isnan(column[out, 0])
            grace[out] = np.where(keep, left, 0.0)
            column[out[~keep]] = np.nan
            # Still pulled by the volume it left: an empty box, so it is
            # asked again each step until that is over.
            counting = out[keep]
            if counting.size:
                self._gravity_lo[counting] = np.inf
                self._gravity_hi[counting] = -np.inf
        self._gravity_known[index] = True

    def _own_gravity(self, index=None):
        """The gravity of rows *index* (or of every row), ``(n, 3)``, or None
        when every one of them falls the world's way."""
        g = self._rows.gravity if index is None else self._rows.gravity[index]
        own = ~np.isnan(g[:, 0])
        if not own.any():
            return None
        return np.where(own[:, None], g, np.array([0.0, float(self.gravity), 0.0]))

    def _ups(self, index):
        """``(up, pull)`` of rows *index* along their own gravity, or None:
        no volume in play, or all of them fall the world's way. A body not
        asked since the volumes were read is asked now."""
        field = self._gravity_live()
        if field is None:
            return None
        index = np.asarray(index, dtype=np.int64).reshape(-1)
        unknown = index[~self._gravity_known[index]]
        if unknown.size:
            # Never one put nowhere: unknown (the world's) until it is put
            # somewhere it can be asked about.
            unknown = unknown[np.isfinite(self._rows.position[unknown]).all(axis=1)]
        if unknown.size:
            self._ask_gravity(field, np.unique(unknown), 0.0)
        g = self._own_gravity(index)
        return None if g is None else rigid._ups(g)

    def _wake_in_volumes(self, volumes):
        """Gravity changed in *volumes* (direction, strength, on or off, or a
        blend under way): every body in one that is simulated wakes -- and
        what rests on it -- and asks its gravity anew. Parked bodies are not
        in the rows; ones a tier holds are left to it."""
        rows = self._rows
        if not len(rows.position):
            return
        # A body whose kept answer holds in a box the volume reaches asks
        # again, wherever it is now: the box was cut to the volumes as they
        # were (one switched on may lie inside it).
        box_lo, box_hi = self._gravity_lo, self._gravity_hi
        for v in volumes:
            boxed = np.all((box_lo <= np.asarray(v.hi, dtype=np.float64))
                           & (box_hi >= np.asarray(v.lo, dtype=np.float64)), axis=1)
            self._gravity_known[boxed] = False
        can = (self._physics_enabled & ~self._kinematic & ~self._inactive
               & (self._tier < TIER_DISTANT))
        found = np.flatnonzero(can)
        if not found.size:
            return
        x = rows.position[found]
        reach = np.linalg.norm(rows.half[found], axis=1)[:, None]
        hit = np.zeros(len(found), dtype=np.bool_)
        turned = []
        downs = self._volume_downs
        for v in volumes:
            held = np.all((x + reach >= np.asarray(v.lo, dtype=np.float64))
                          & (x - reach <= np.asarray(v.hi, dtype=np.float64)), axis=1)
            hit |= held
            pull = _pull_of(v)
            before = downs.get(id(v))
            downs[id(v)] = pull
            if before is not None and before != pull:
                turned.append((held, pull))
        inside = found[hit]
        if not inside.size:
            return
        self._gravity_known[inside] = False
        self._gravity_grace[inside] = 0.0
        # Only what falls is moved by its gravity changing: one with its
        # Gravity off is neither let go nor woken for it.
        falls = rows.falls[found]
        if turned:
            # Only one whose own pull turns: in a smaller volume inside the
            # one that turned, its gravity is that one's still.
            turns = self._pull_turns(found, falls & np.any([h for h, _ in turned], axis=0))
            for held, pull in turned:
                self._release(found[held & turns], pull)
        inside = inside[rows.falls[inside]]
        # Awake ones start their count to rest again: none sleeps while
        # its gravity is still changing.
        rows.still[inside] = 0.0
        asleep = inside[~rows.awake[inside]]
        if asleep.size:
            rows.awake[asleep] = True
            self._quiet[asleep] = False
            self._wake_dependents(asleep)

    def _pull_turns(self, found, ask):
        """Of rows *found*, which of *ask* pull another way now than by
        their kept answer (``rows.gravity``, from before the change). A pull
        faded to nothing either side counts as turned."""
        out = np.zeros(len(found), dtype=np.bool_)
        rows = self._rows
        ask = ask & np.isfinite(rows.position[found]).all(axis=1)
        index = found[ask]
        if not index.size:
            return out
        world = np.array([0.0, float(self.gravity), 0.0])
        was = rows.gravity[index]
        was = np.where(np.isnan(was[:, :1]), world, was)
        held, down, scale, _, _ = self.gravity_field.gravity_boxes(
            rows.position[index], AFFECTS_PHYSICS)
        now = np.where(held[:, None], down * (scale * -world[1])[:, None], world)
        a, b = np.linalg.norm(was, axis=1), np.linalg.norm(now, axis=1)
        live = (a > 1e-9) & (b > 1e-9)
        same = live & (rigid._dot(was, now) > (1.0 - 1e-9) * a * b)
        out[ask] = ~same
        return out

    def _release(self, index, pull):
        """Let go of bodies *index*, whose gravity just turned to *pull*,
        as a real one leaves where it lay: a little spin and a drift
        across the pull (RELEASE_SPIN, RELEASE_DRIFT), never perfectly
        square. What is carried is left to the hand that holds it."""
        index = index[~self._held[index]]
        n = len(index)
        if not n:
            return
        rng = np.random.default_rng((int(self.physics_steps) * 1000003 + n) & 0xFFFFFFFF)
        axis = rng.normal(size=(n, 3))
        axis /= np.maximum(np.linalg.norm(axis, axis=1, keepdims=True), 1e-9)
        lo, hi = RELEASE_SPIN
        self._rows.spin[index] += axis * rng.uniform(lo, hi, size=(n, 1))
        d = np.asarray(pull, dtype=np.float64)
        drift = rng.normal(size=(n, 3))
        drift -= np.outer(drift @ d, d)              # across the pull only
        drift /= np.maximum(np.linalg.norm(drift, axis=1, keepdims=True), 1e-9)
        self._rows.velocity[index] += drift * rng.uniform(0.0, RELEASE_DRIFT, size=(n, 1))

    def gravity_moved(self, entity):
        """*entity*'s body was put somewhere new (a portal, a teleport): it
        takes the gravity there at once, with no grace from where it was."""
        self._pack()
        index = self._indices.get(id(entity))
        if index is not None:
            self._gravity_known[index] = False
            self._gravity_grace[index] = 0.0
            self._rows.gravity[index] = np.nan

    # -- the step ----------------------------------------------------------------------

    def step(self, delta, player=None):
        """Advance the bodies by *delta* seconds of logic time: accumulated and
        simulated in whole :data:`FIXED_DT` steps. *player* (or None) is the
        player the bodies meet."""
        try:
            delta = float(delta)
        except (TypeError, ValueError):
            delta = 0.0
        if not delta > 0.0:                     # zero, negative or NaN
            delta = 0.0
        self._pack()
        field = self.gravity_field
        if (field is not None and field.active and field.changed and self._entities
                and field.affects & AFFECTS_PHYSICS):
            self._wake_in_volumes([v for v in field.changed if v.affects & AFFECTS_PHYSICS])
        if player is not None and self._entities:
            frame = getattr(player, 'gravity_frame', None)
            if frame is not self._player_frame:
                self._set_player_axes(frame)
            # Shown or enabled this tick, it is in the player's way now.
            self._refresh_flags()
            self._player_push(player)
            # Every tick, not only on a step: the player moves at 60 Hz, and
            # never into a body it walks into between two steps.
            self._player_clear(player)
        dt = self.FIXED_DT
        self._accumulator += delta
        steps = 0
        while self._accumulator >= dt - 1e-9:
            if steps >= self.MAX_CATCHUP_STEPS:
                self._accumulator %= dt
                break
            self._fixed_step(player)
            self._accumulator -= dt
            steps += 1
        if self._accumulator < 0.0:
            self._accumulator = 0.0
        self.interpolation_alpha = min(1.0, self._accumulator / dt)

    def prepare(self):
        """Do the first step's one-off work now (Play entry, once the world
        is parked and tiered): wake the near bodies placed in the air and
        part every pair placed inside each other. Both look at every body
        once -- over 100 ms on a big map -- and on the first step they were
        a hitch as Play began; done here they cost the step what any step
        costs. Changes nothing a step would not."""
        self._pack()
        if not self._entities:
            return
        self._refresh_flags()
        self._pack()
        if not self._entities:
            return
        if self._wake_floating_pending:
            self._wake_floating_pending = False
            self._wake_floating_near_bodies()
        if self._recover_rows is None:
            self._recover()

    def _fixed_step(self, player):
        self._pack()
        self.physics_steps += 1
        # With every body parked there is nothing to step, but the flags must
        # still be read: they are what brings a parked body back.
        if not self._entities and not self._stowed:
            return
        self._refresh_flags()
        self._pack()
        if not self._entities:
            return
        rows = self._rows
        if self._wake_floating_pending:
            self._wake_floating_pending = False
            self._wake_floating_near_bodies()
        # Drawing between steps blends only what moved in the last step:
        # those rows' previous poses are made their present ones first.
        n = len(rows.position)
        if self._prev_position is None or len(self._prev_position) != n:
            self._prev_position = rows.position.copy()
            self._prev_orientation = rows.orientation.copy()
            self._stepped = np.empty(0, dtype=np.int64)
        elif self._stepped.size:
            self._prev_position[self._stepped] = rows.position[self._stepped]
            self._prev_orientation[self._stepped] = rows.orientation[self._stepped]
            self._stepped = np.empty(0, dtype=np.int64)
        self._refresh_carried()
        self._steer_held()
        if self._recover_rows is None or self._recover_rows:
            self._recover()
        if not rows.awake.any() and not self._settle_due:
            # All asleep: nothing here is the size of the world.
            self.last_contact_pairs = 0
            return
        self._settle_due = False

        held = self._tier >= TIER_DISTANT
        live = self._physics_enabled & ~self._kinematic & ~self._inactive & ~held
        pending = self._pending_settle & live
        if pending.any():
            self._settle_sunk_bodies(np.flatnonzero(pending))
            self._pending_settle[pending] = False
        rows.moves = live
        rows.solid = self._solid & self._physics_enabled & ~self._inactive
        rows.fixed = self._kinematic | held
        rows.friction = self._friction * max(0.0, float(self.friction_scale))
        rows.damping = self._damping * max(0.0, float(self.damping_scale))
        dt = self.FIXED_DT * max(0.0, float(self.time_scale))
        moving = np.flatnonzero(live & rows.awake)
        if not moving.size or not dt > 0.0:
            self.last_contact_pairs = 0
            return
        moving = self._stop_lost(moving)
        self._limit_speed(moving)
        self._prev_position[moving] = rows.position[moving]
        self._prev_orientation[moving] = rows.orientation[moving]
        if self.AUDIT_FLAGS_EVERY:
            self._audit_in -= 1
            if self._audit_in <= 0:
                self._audit_in = self.AUDIT_FLAGS_EVERY
                self._audit_flags(moving)
        was_awake = rows.awake.copy()
        falls = rows.falls
        if self._held.any():
            # Held in the hands: what holds it holds it up.
            rows.falls = falls & ~self._held
        rows.meshes = self._standing_meshes() if self._any_mesh else None
        own_g = None
        field = self._gravity_live()
        if field is not None:
            # A falling body asks the volumes only when its last answer may
            # no longer hold: never asked since they were read, out of the
            # box that answer holds in, or a volume it left still pulling.
            cand = live & rows.falls
            need = cand & ~self._gravity_known
            known = np.flatnonzero(cand & rows.awake & self._gravity_known)
            if known.size:
                at = rows.position[known]
                stale = (np.any(at < self._gravity_lo[known], axis=1)
                         | np.any(at > self._gravity_hi[known], axis=1))
                need[known[stale]] = True
            ask = np.flatnonzero(need)
            if ask.size:
                # Never one put nowhere (_take_placement): it has no place
                # to be asked about until it is put somewhere.
                ask = ask[np.isfinite(rows.position[ask]).all(axis=1)]
            if ask.size:
                self._ask_gravity(field, ask, dt)
            own_g = self._own_gravity()
        self._own_g = own_g
        try:
            if own_g is None:
                contacts = rigid.step(rows, self.spatial_grid, dt, float(self.gravity),
                                      sleep=bool(self.sleep_enabled))
            else:
                contacts = rigid.step(rows, self.spatial_grid, dt, float(self.gravity),
                                      sleep=bool(self.sleep_enabled), gravity_vec=own_g)
        finally:
            rows.falls = falls
        self.last_contact_pairs = 0 if contacts is None else len(contacts.body)
        self._boxes = None
        woken = np.flatnonzero(rows.awake & ~was_awake)
        if woken.size:
            self._quiet[woken] = False
            self._wake_dependents(woken)
        self._stepped = np.union1d(moving, woken)
        slept = moving[was_awake[moving] & ~rows.awake[moving]]
        if slept.size:
            # At rest, nobody set it going any more.
            self._blame[slept] = False
            if self._recover_rows is not None:
                self._recover_rows.update(slept.tolist())
        self._after_step(moving, contacts, was_awake)
        if player is not None:
            self._player_after(player)

    #: A Mesh body is met as its model's surface while it stands as it was
    #: placed (turned about the upright only, or tilted less than this,
    #: radians); knocked over, it is met as its box, and one that rolls is
    #: always its ball.
    MESH_TILT = np.radians(10.0)

    def _standing_meshes(self):
        """``{row: (mesh, centre, rotation)}`` for the Mesh bodies standing
        as they were placed (:data:`MESH_TILT`): what
        :func:`engine.physics.rigid.step` meets as their surface."""
        meshes = {}
        rotation = None
        # A body that rolls is a ball, met as one.
        for i in np.flatnonzero(self._meshed & (self._rows.kind != SPHERE)).tolist():
            body = self.bodies.get(id(self._entities[i]))
            if body is None or body._mesh is None:
                continue
            centre, placed = body._mesh_frame
            now = rigid.qmat(self._rows.orientation[i:i + 1])[0]
            if (now @ placed.T)[1, 1] < np.cos(self.MESH_TILT):
                continue
            meshes[i] = (body._mesh, centre, placed)
        return meshes or None

    def _recover(self):
        """Part sleeping bodies placed inside each other: each pair along
        the direction it overlaps least (the lower row to the minus side when
        two share a centre), by inverse mass, at most :attr:`RECOVERY_SPEED`
        a step, position only. A body that would be moved into the world is
        held where it is and the other takes the whole move; two that can
        go nowhere stay as they are. Awake bodies are the solver's."""
        rows = self._rows
        wanted, self._recover_rows = self._recover_rows, set()
        candidates = (self._physics_enabled & self._solid & ~self._inactive
                      & ~rows.awake & np.isfinite(rows.position).all(axis=1))
        if candidates.sum() < 2:
            return
        if wanted is None:
            interest = candidates
        else:
            interest = np.zeros_like(candidates)
            interest[[i for i in wanted if i < len(interest)]] = True
            interest &= candidates
        lo, hi = self._world_boxes()
        a, b = rigid.body_pairs(lo, hi, interest, candidates)
        if not len(a):
            return
        rotation = rigid.qmat(rows.orientation)
        normal, depth = rigid._pair_axis(rows.kind, rows.half, rows.position, rotation, a, b)
        deep = depth > rigid.SLOP
        if not deep.any():
            return
        a, b, normal, depth = a[deep], b[deep], normal[deep], depth[deep]
        n = len(rows.position)
        movable = ~self._kinematic & (self._tier < TIER_DISTANT)
        inv = np.where(movable, rows.inv_mass, 0.0)
        limit = self.RECOVERY_SPEED * self.FIXED_DT
        held = np.zeros(n, dtype=np.bool_)
        for _attempt in range(3):
            ia = np.where(held[a], 0.0, inv[a])
            ib = np.where(held[b], 0.0, inv[b])
            total = ia + ib
            share = np.where(total > 0.0, 1.0 / np.maximum(total, 1e-12), 0.0)
            shift = np.zeros((n, 3))
            np.add.at(shift, a, normal * (depth * ia * share)[:, None])
            np.add.at(shift, b, -normal * (depth * ib * share)[:, None])
            length = np.linalg.norm(shift, axis=1)
            shift *= np.minimum(1.0, limit / np.maximum(length, 1e-12))[:, None]
            moved = np.flatnonzero(length > 1e-9)
            if not moved.size:
                break
            owner, local = rigid._points(rows.kind, rows.half, rotation, moved)
            before = rows.position[owner] + np.einsum('nij,nj->ni', rotation[owner], local)
            after = before + shift[owner]
            was, _n = rigid.world_contacts(self.spatial_grid, before, before)
            now, _n = rigid.world_contacts(self.spatial_grid, after, before)
            walled = np.unique(owner[now > was + rigid.EDGE])
            if not walled.size or held[walled].all():
                break
            held[walled] = True
        moved = moved[~held[moved]] if moved.size else moved
        if not moved.size:
            return
        # Moved: looked at again next step, until they are apart.
        self._recover_rows = set(moved.tolist())
        rows.position[moved] += shift[moved]
        self._boxes = None
        self._sync(moved)
        self._placed_rows(moved)
        self._publish(moved)
        self._wake_dependents(moved)
        self._wake_floating_near_bodies(moved)

    def _stop_lost(self, moving):
        """*moving* without bodies whose state is not a number: those stop
        where they are, asleep, until something puts them somewhere."""
        rows = self._rows
        state = np.concatenate((rows.position[moving], rows.velocity[moving],
                                rows.spin[moving], rows.orientation[moving]), axis=1)
        lost = ~np.isfinite(state).all(axis=1)
        if not lost.any():
            return moving
        gone = moving[lost]
        rows.velocity[gone] = 0.0
        rows.spin[gone] = 0.0
        rows.awake[gone] = False
        rows.moves[gone] = False
        bad = ~np.isfinite(rows.orientation[gone]).all(axis=1)
        rows.orientation[gone[bad]] = (1.0, 0.0, 0.0, 0.0)
        return moving[~lost]

    def _limit_speed(self, moving):
        rows = self._rows
        for column, limit in ((rows.velocity, self.MAX_SPEED), (rows.spin, self.MAX_SPIN)):
            v = column[moving]
            speed = np.linalg.norm(v, axis=1)
            over = speed > limit
            if over.any():
                column[moving[over]] = v[over] * (limit / speed[over])[:, None]

    def _refresh_carried(self):
        """Carried bodies are where the engine has put them: read for the few
        there are, with the speed they were moved at (kept when let go)."""
        carried = np.flatnonzero(self._kinematic)
        if not carried.size:
            return
        rows = self._rows
        before = rows.position[carried].copy()
        for i in carried.tolist():
            self._take_placement(i)
        rows.velocity[carried] = (rows.position[carried] - before) / self.FIXED_DT
        self._boxes = None

    def _sync(self, rows_):
        """Put the bodies *rows_* where physics has them: each entity's
        ``pos`` and, where it turned, its ``rotation``, journalled as one
        batch each -- the positions and the angles carried with them, so the
        render tables take both as tables without reading the entities.

        An entity is written only when its body has moved or turned
        measurably since the last write (SYNC_MOVE, SYNC_TURN), compared as
        arrays, or when something else has written that entity since: its
        ``pos`` or ``rotation`` is then not the value written here.
        """
        rows = self._rows
        if not len(rows_):
            return
        rows_ = np.asarray(rows_, dtype=np.int64).reshape(-1)
        index = rows_.tolist()
        if len(index) < SYNC_VECTOR_FROM:
            origin, turned = self._placed_small(index)
            origin = np.asarray(origin, dtype=np.float64).reshape(-1, 3)
            turned = np.asarray(turned, dtype=np.float64).reshape(-1, 3)
        else:
            q = rows.orientation[rows_]
            rotation = rigid.qmat(q)
            origin = rows.position[rows_] - np.einsum('nij,nj->ni', rotation,
                                                      self._offset[rows_])
            self._origin[rows_] = origin
            turned = rotation_from_quat(q)
        # NaN (never written) compares as moved.
        moved = ~(np.abs(origin - self._synced_pos[rows_]).max(axis=1) <= SYNC_MOVE)
        turning = ~(np.abs(turned - self._synced_turn[rows_]).max(axis=1) <= SYNC_TURN)
        entities = self._entities
        written = self._written
        # Written by something else since: put back where physics has it.
        for k, i in enumerate(index):
            if moved[k] and turning[k]:
                continue
            entity = entities[i]
            mine = written.get(id(entity))
            if mine is None:
                moved[k] = turning[k] = True
                continue
            if entity.__dict__.get('pos') is not mine[0]:
                moved[k] = True
            props = getattr(entity, 'properties', None)
            if isinstance(props, dict) and props.get('rotation') is not mine[1]:
                turning[k] = True
        if moved.any():
            at = np.flatnonzero(moved)
            objs = [entities[index[k]] for k in at.tolist()]
            set_positions(objs, origin[at])
            self._synced_pos[rows_[at]] = origin[at]
            for entity in objs:
                mine = written.get(id(entity))
                written[id(entity)] = (entity.__dict__.get('pos'),
                                       mine[1] if mine is not None else None)
        if turning.any():
            objs, angles, rows_turned = [], [], []
            values = turned.tolist()
            for k in np.flatnonzero(turning).tolist():
                entity = entities[index[k]]
                if not isinstance(getattr(entity, 'properties', None), dict):
                    continue
                objs.append(entity)
                angles.append(values[k])
                rows_turned.append(index[k])
            if objs:
                set_turns(objs, angles)
                self._synced_turn[rows_turned] = np.asarray(angles, dtype=np.float64)
                for entity, value in zip(objs, angles):
                    mine = written.get(id(entity))
                    written[id(entity)] = (mine[0] if mine is not None else None, value)

    def _placed_small(self, index):
        """:meth:`_sync`'s origins and ``rotation`` angles for a few bodies,
        as a loop: the same rotation matrix as :func:`rigid.qmat`, the same
        angles as :func:`rotation_from_quat`. Writes ``_origin``."""
        rows = self._rows
        quats = rows.orientation[index].tolist()
        centres = rows.position[index].tolist()
        offsets = self._offset[index].tolist()
        origins, turned = [], []
        asin, atan2, degrees = math.asin, math.atan2, math.degrees
        for (w, x, y, z), (px, py, pz), (ox, oy, oz) in zip(quats, centres, offsets):
            r00, r01, r02 = 1 - 2 * (y * y + z * z), 2 * (x * y - w * z), 2 * (x * z + w * y)
            r10, r11, r12 = 2 * (x * y + w * z), 1 - 2 * (x * x + z * z), 2 * (y * z - w * x)
            r20, r21, r22 = 2 * (x * z - w * y), 2 * (y * z + w * x), 1 - 2 * (x * x + y * y)
            origins.append([px - (r00 * ox + r01 * oy + r02 * oz),
                            py - (r10 * ox + r11 * oy + r12 * oz),
                            pz - (r20 * ox + r21 * oy + r22 * oz)])
            lean = 2.0 * (y * z - w * x)
            pitch = asin(min(1.0, max(-1.0, -lean)))
            if abs(lean) > 0.999999:
                # Looking straight up or down: all yaw.
                yaw = atan2(-2.0 * (x * z - w * y), 1.0 - 2.0 * (y * y + z * z))
                roll = 0.0
            else:
                yaw = atan2(2.0 * (x * z + w * y), 1.0 - 2.0 * (x * x + y * y))
                roll = atan2(2.0 * (x * y + w * z), 1.0 - 2.0 * (x * x + z * z))
            turned.append([degrees(pitch), degrees(yaw), degrees(roll)])
        self._origin[index] = origins
        return origins, turned

    def _impacts(self, body, other, speed):
        """``[(row, speed, other row or -1)]``: each body met harder than
        :attr:`IMPACT_SPEED` this step, both sides of a contact between
        two, with the hardest of its contacts."""
        closing = -speed
        hard = closing > self.IMPACT_SPEED
        if not hard.any():
            return ()
        body, other, closing = body[hard], other[hard], closing[hard]
        pair = other >= 0
        rows_ = np.concatenate((body, other[pair]))
        met = np.concatenate((other, body[pair]))
        closing = np.concatenate((closing, closing[pair]))
        order = np.argsort(-closing, kind='stable')
        seen, found = set(), []
        for k in order.tolist():
            i = int(rows_[k])
            if i in seen:
                continue
            seen.add(i)
            found.append((i, float(closing[k]), int(met[k])))
        return found

    def _after_step(self, moving, contacts, was_awake):
        rows = self._rows
        n = len(rows.position)
        wanted = self.events_wanted
        # What each moving body stands on, from the step's contacts.
        grounded_before = self._grounded[moving].copy()
        self._grounded[moving] = False
        self._support[moving] = -1
        landing = np.zeros(n)
        hits = ()
        if contacts is not None and contacts.body.size:
            body, other, normal, speed = (contacts.body, contacts.other,
                                          contacts.normal, contacts.speed)
            if self._own_g is None:
                up = normal[:, 1] > 0.5
                down = (other >= 0) & (normal[:, 1] < -0.5)
            else:                       # along each body's own up
                ups = rigid._ups(self._own_g)[0]
                up = rigid._dot(normal, ups[body]) > 0.5
                down = (other >= 0) & (rigid._dot(normal, ups[np.maximum(other, 0)]) < -0.5)
            self._grounded[body[up]] = True
            self._grounded[other[down]] = True
            on_body = up & (other >= 0)
            self._support[body[on_body]] = other[on_body]
            self._support[other[down]] = body[down]
            np.maximum.at(landing, body[up], -speed[up])
            if self._impact_listeners:
                hits = self._impacts(body, other, speed)
            if wanted:
                # Coming down on something is landing, not running into it.
                hard = (-speed > self.IMPACT_SPEED) & ~up & ~down
                seen = set()
                order = np.argsort(speed)            # hardest first
                for k in order[hard[order]].tolist():
                    b = int(body[k])
                    if b in seen:
                        continue
                    seen.add(b)
                    o = int(other[k])
                    self._events.append(('contact', self._entities[b], {
                        'other': self._entities[o] if o >= 0 else None,
                        'axis': int(np.argmax(np.abs(normal[k]))),
                        'speed': float(-speed[k]),
                        'normal': normal[k].tolist()}))
        rows_moving_now = moving
        self._sync(rows_moving_now)
        speed_now = np.linalg.norm(rows.velocity[moving], axis=1)
        self._quiet[moving[speed_now > 30.0]] = False

        if wanted:
            entities = self._entities
            landed = moving[self._grounded[moving] & ~grounded_before]
            for i in landed.tolist():
                self._events.append(('landed', entities[i], {'speed': float(landing[i])}))
        tipped = self._tipped(moving) & self._topples[moving]
        went = moving[tipped & ~self._was_tipped[moving]]
        self._was_tipped[moving] = tipped
        if wanted and went.size:
            up = rigid.qmat(rows.orientation[went])[:, :, 1]
            for i, lean in zip(went.tolist(), up.tolist()):
                axis = 0 if abs(lean[0]) >= abs(lean[2]) else 2
                self._events.append(('toppled', self._entities[i], {
                    'axis': axis, 'sign': 1.0 if lean[axis] >= 0.0 else -1.0}))
        self._publish(moving)

        for i, speed, o in hits:
            body = self.bodies.get(id(self._entities[i]))
            if body is not None:
                hit = self._entities[o] if o >= 0 else None
                for listener in tuple(body.impact_listeners):
                    listener(body.entity, speed, hit)

        rested = moving[was_awake[moving] & ~rows.awake[moving]]
        if rested.size:
            # Last, with every entity where its body is: a callback may ask
            # anything of this world.
            bodies, entities = self.bodies, self._entities
            for i in rested.tolist():
                if self._quiet[i]:
                    self._quiet[i] = False
                    continue
                body = bodies.get(id(entities[i]))
                if body is None:
                    continue
                if body.rest_callback is not None:
                    body.rest_callback(body.entity)
                for listener in tuple(body.rest_listeners):
                    listener(body.entity)
                if wanted:
                    self._events.append(('rest', body.entity, {}))

    # -- drawing -------------------------------------------------------------------------

    def render_poses(self):
        """``(entities, origins, orientations)``: where each body that moved
        in the last step is to be drawn now, between that step and the next
        by :attr:`interpolation_alpha` -- never written to an entity.
        ``((), None, None)`` when nothing is moving."""
        prev, prev_q = self._prev_position, self._prev_orientation
        rows = self._rows
        if prev is None or len(prev) != len(rows.position) or not self._entities:
            return (), None, None
        moving = self._stepped
        if moving.size:
            moving = moving[moving < len(prev)]
            moving = moving[(np.any(prev[moving] != rows.position[moving], axis=1)
                             | np.any(prev_q[moving] != rows.orientation[moving], axis=1))
                            & ~self._kinematic[moving]]
        if not moving.size:
            return (), None, None
        alpha = float(self.interpolation_alpha)
        centre = prev[moving] + (rows.position[moving] - prev[moving]) * alpha
        a, b = prev_q[moving], rows.orientation[moving]
        b = np.where((np.einsum('ij,ij->i', a, b) < 0.0)[:, None], -b, b)
        q = a + (b - a) * alpha
        q /= np.linalg.norm(q, axis=1, keepdims=True)
        origin = centre - np.einsum('nij,nj->ni', rigid.qmat(q), self._offset[moving])
        entities = self._entities
        return [entities[i] for i in moving.tolist()], origin, q

    def render_positions(self):
        """``(entities, positions)``: :meth:`render_poses` without the turns."""
        entities, origins, _turns = self.render_poses()
        return entities, origins

    def render_position(self, entity):
        """Where *entity*'s body is drawn now; None without a body."""
        self._pack()
        index = self._indices.get(id(entity))
        if index is None:
            return None
        entities, origins, _turns = self.render_poses()
        for k, other in enumerate(entities):
            if other is entity:
                return origins[k].tolist()
        return self._origin[index].tolist()

    # -- the player ------------------------------------------------------------------------

    def _set_player_axes(self, frame):
        """The player stands in *frame* now: its up axis, for the contact
        passes below (the world's: +y, across x and z)."""
        self._player_frame = frame
        if frame is None:
            self._paxes = (1, 1.0, 0, 2)
            return
        up = frame.up
        ui = 0 if up[0] else (1 if up[1] else 2)
        a, b = [k for k in range(3) if k != ui]
        self._paxes = (ui, 1.0 if up[ui] > 0.0 else -1.0, a, b)

    def _player_box(self, player):
        pos = getattr(player, 'pos', (0.0, 0.0, 0.0))
        centre = np.array([float(pos[0]), float(pos[1]), float(pos[2])])
        half = getattr(player, '_half', None)
        if half is not None:
            extent = np.array([float(half.x), float(half.y), float(half.z)])
            ui = self._paxes[0]
            if ui != 1:
                # Stood up along another axis: its height lies along that.
                extent[1], extent[ui] = extent[ui], extent[1]
        else:
            extent = 0.5 * np.array([float(getattr(player, 'width', 50.0)),
                                     float(getattr(player, 'height', 100.0)),
                                     float(getattr(player, 'depth', 50.0))])
        return centre, extent

    def _overlap_player(self, found, centre, extent, pad=0.0):
        """``(normal, depth)`` of the bodies *found* against the player
        (:func:`engine.physics.rigid.overlap_box`'s: the normal points from
        the body toward the player), the player's box grown by *pad* across
        (a scalar, or per axis). A ball meets the player as the player's own
        collision meets it -- a capsule, the box's width round, standing its
        height -- along the line between them; a box test would meet a ball
        as the cube around it, square to the player's box, early at a
        corner, and push it the way the player faces rather than away from
        where it was touched."""
        rows = self._rows
        pad = np.broadcast_to(np.asarray(pad, dtype=np.float64), (3,))
        if len(found) < PLAYER_VECTOR_FROM:
            return self._overlap_player_small(found, centre, extent, pad)
        ball = rows.kind[found] == SPHERE
        normal, depth = np.empty((len(found), 3)), np.empty(len(found))
        if not ball.all():          # the box test, only for what is not a ball
            box = found[~ball]
            normal[~ball], depth[~ball] = rigid.overlap_box(
                rows.kind[box], rows.half[box], rows.position[box],
                rigid.qmat(rows.orientation[box]), centre, extent + pad)
        if ball.any():
            ui, _us, ua, ub = self._paxes
            at = rows.position[found[ball]]
            radius = min(float(extent[ua]), float(extent[ub]))
            span = max(float(extent[ui]) - radius, 0.0) + float(pad[ui])
            near = np.empty_like(at)
            near[:, ua], near[:, ub] = centre[ua], centre[ub]
            near[:, ui] = np.clip(at[:, ui], centre[ui] - span, centre[ui] + span)
            between = near - at
            length = np.linalg.norm(between, axis=1)
            flat = np.where(np.abs(between[:, ua]) + np.abs(between[:, ub]) > 0.0, 1.0, 0.0)
            # One at the player's very centre: out the way it is on the ground.
            fallback = np.zeros((len(at), 3))
            fallback[:, ui], fallback[:, ub] = 1.0 - flat, flat
            normal[ball] = np.where((length > 1e-9)[:, None],
                                    between / np.maximum(length, 1e-9)[:, None], fallback)
            depth[ball] = (rows.half[found[ball]].max(axis=1) + radius
                           + float(max(pad[ua], pad[ub])) - length)
        return normal, depth

    def _overlap_player_small(self, found, centre, extent, pad):
        """:meth:`_overlap_player` for a few bodies: the balls one at a
        time in Python, the rest through :func:`rigid.overlap_box` (itself
        a loop for a few)."""
        rows = self._rows
        found_ = found.tolist()
        kinds = rows.kind[found].tolist()
        normal, depth = np.empty((len(found_), 3)), np.empty(len(found_))
        box = [k for k, kind in enumerate(kinds) if kind != SPHERE]
        if box:
            b = found[box]
            normal[box], depth[box] = rigid.overlap_box(
                rows.kind[b], rows.half[b], rows.position[b],
                rigid.qmat(rows.orientation[b]), centre, extent + pad)
        if len(box) == len(found_):
            return normal, depth
        ui, _us, ua, ub = self._paxes
        c = (float(centre[0]), float(centre[1]), float(centre[2]))
        radius = min(float(extent[ua]), float(extent[ub]))
        span = max(float(extent[ui]) - radius, 0.0) + float(pad[ui])
        reach = radius + float(max(pad[ua], pad[ub]))
        for k, (i, kind) in enumerate(zip(found_, kinds)):
            if kind != SPHERE:
                continue
            a = rows.position[i].tolist()
            bvec = [c[0] - a[0], c[1] - a[1], c[2] - a[2]]
            bvec[ui] = min(max(a[ui], c[ui] - span), c[ui] + span) - a[ui]
            bx, by, bz = bvec
            length = math.sqrt(bx * bx + by * by + bz * bz)
            if length > 1e-9:
                normal[k] = (bx / length, by / length, bz / length)
            else:       # at the player's very centre: out the way it is on the ground
                flat = 1.0 if abs(bvec[ua]) + abs(bvec[ub]) > 0.0 else 0.0
                fallback = [0.0, 0.0, 0.0]
                fallback[ui], fallback[ub] = 1.0 - flat, flat
                normal[k] = fallback
            depth[k] = float(rows.half[i].max()) + reach - length
        return normal, depth

    def _publish(self, rows_):
        """Tell the player's collision where the bodies *rows_* are now, and
        draw a physics brush (engine.physics.brush_body) where its body is:
        its pose is the brush's runtime transform."""
        entries = self.runtime_entries
        if not len(rows_) or not (entries or self._brushes):
            return
        changed = False
        bodies, entities = self.bodies, self._entities
        rows = self._rows
        for i in np.asarray(rows_).tolist():
            body = bodies.get(id(entities[i]))
            brush = body._brush if body is not None else None
            if brush is not None:
                transform = self._transform(rows.position[i], rows.orientation[i])
                held = entries.get(id(brush))
                if held is None or held[1] != transform:
                    entries[id(brush)] = (brush, transform)
                    brush['_aabb_runtime'] = transform
                    brush.pop('_aabb_sig', None)
                    moved(brush)
                    changed = True
            proxy = body.proxy if body is not None else None
            if proxy is None or id(proxy) not in entries:
                continue
            transform = self._proxy_transform(i)
            entries[id(proxy)] = (proxy, transform)
            proxy['_aabb_runtime'] = transform
            proxy.pop('_aabb_sig', None)
            changed = True
        if changed:
            brush_placement.note_runtime_change()

    def _proxy_transform(self, i):
        """Row *i*'s pose as its player proxy is placed: turned as it is,
        but a ball only moved -- it looks the same however it is turned."""
        rows = self._rows
        if rows.kind[i] == SPHERE:
            return self._transform(rows.position[i], _UNTURNED)
        return self._transform(rows.position[i], rows.orientation[i])

    @staticmethod
    def _transform(centre, q):
        """``(cx, cy, cz, ax, ay, az, degrees)``: a body's pose as a runtime
        transform (brush_placement)."""
        w = max(-1.0, min(1.0, float(q[0])))
        s = math.sqrt(max(0.0, 1.0 - w * w))
        angle = math.degrees(2.0 * math.acos(w))
        if s < 1e-6 or angle < 1e-4:
            return (float(centre[0]), float(centre[1]), float(centre[2]), 0.0, 1.0, 0.0, 0.0)
        return (float(centre[0]), float(centre[1]), float(centre[2]),
                float(q[1]) / s, float(q[2]) / s, float(q[3]) / s, angle)

    def player_colliders(self, player, pad=64.0):
        """The bodies near *player* as brushes the player's collision meets:
        each solid, uncarried body as its box, turned as it is -- a ball as a
        ball (:func:`ball_planes`), moved but not turned. The player
        stands on them (its ``ground_object`` is then the body's brush) and
        rides them (:meth:`_player_after`) -- all but a ball, which the player
        slides off (engine.player)."""
        self._pack()
        if not self._entities or player is None:
            return []
        centre, extent = self._player_box(player)
        velocity = getattr(player, 'velocity', None)
        try:
            reach = extent + pad + np.abs([float(velocity[0]), float(velocity[1]),
                                           float(velocity[2])]) * 0.05
        except (TypeError, ValueError, IndexError):
            reach = extent + pad
        found = self._rows_in_box(centre - reach, centre + reach)
        found = found[~self._kinematic[found] & ~self._held[found]]
        if not found.size:
            return []
        rows = self._rows
        out = []
        changed = False
        entries = self.runtime_entries
        for i in found.tolist():
            body = self.bodies.get(id(self._entities[i]))
            if body is None:
                continue
            proxy = body.proxy
            half = rows.half[i]
            ball = rows.kind[i] == SPHERE
            if (proxy is None or proxy['size'] != [float(v) * 2.0 for v in half]
                    or ('_ball_planes' in proxy) != ball):
                proxy = body.proxy = {
                    'pos': [0.0, 0.0, 0.0],
                    'size': [float(v) * 2.0 for v in half],
                    'is_mover': True,
                    'is_trigger': False,
                    '_physics_proxy': body.entity,
                }
                if body._geometry is not None and not ball:
                    # A clipped brush made prop_physics, Collision Shape
                    # Mesh: met as its own faces, turned with it.
                    proxy['geometry'] = body._geometry
                elif ball:
                    # Met as a ball (brush_placement.collision_shape_at),
                    # not as the box around it.
                    proxy['_ball_planes'] = ball_planes(float(half.max()))
                self._proxy_row[id(proxy)] = i
            if id(proxy) not in entries:
                transform = self._proxy_transform(i)
                entries[id(proxy)] = (proxy, transform)
                proxy['_aabb_runtime'] = transform
                proxy.pop('_aabb_sig', None)
                changed = True
            out.append(proxy)
        if changed:
            brush_placement.note_runtime_change()
        return out

    def _player_push(self, player):
        """The player walks into the light bodies in front of it: each is
        pushed toward the speed momentum gives it (:func:`rules.push_speed`:
        the player's speed times ``PLAYER_MASS / (PLAYER_MASS + mass)``), at
        the point the player meets it -- a ball away from where it was
        touched, by the player's speed that way."""
        pvel = getattr(player, 'push_velocity', None)
        if pvel is None:
            pvel = getattr(player, 'velocity', None)
        # Across the player's floor: its up is self._paxes' (the world's +y
        # outside every gravity volume).
        ui, _us, ua, ub = self._paxes
        try:
            vx, vz = float(pvel[ua]), float(pvel[ub])
        except (TypeError, ValueError, IndexError):
            return
        speed = math.hypot(vx, vz)
        if not speed > 1.0 or not math.isfinite(speed):
            return
        centre, extent = self._player_box(player)
        d = np.zeros(3)
        d[ua], d[ub] = vx / speed, vz / speed
        pad = np.full(3, self.PUSH_REACH)
        pad[ui] = -1.0
        reach = extent + pad
        found = self._rows_in_box(centre - reach, centre + reach)
        if not found.size:
            return
        found = found[~self._kinematic[found] & ~self._held[found]
                      & (self._mass[found] < self.HEAVY_MASS)
                      & (self._tier[found] < TIER_DISTANT)]
        if not found.size:
            return
        rows = self._rows
        normal, depth = self._overlap_player(found, centre, extent, pad)
        ball = rows.kind[found] == SPHERE
        # The way each is pushed: the player's way -- but a ball away from
        # where the player touched it, by the player's speed that way, so one
        # met off its middle goes off to the side.
        dirs = np.tile(d, (len(found), 1))
        along = np.full(len(found), speed)
        if ball.any():
            across = np.ones(3)
            across[ui] = 0.0
            flat = -normal[ball] * across
            length = np.linalg.norm(flat, axis=1)
            dirs[ball] = flat / np.maximum(length, 1e-9)[:, None]
            wish = np.zeros(3)
            wish[ua], wish[ub] = vx, vz
            along[ball] = (dirs[ball] @ wish)
            # Under the player's feet or over its head, it is not walked into.
            along[ball] = np.where(np.abs(normal[ball, ui]) < 0.7, along[ball], 0.0)
        ahead = np.einsum('ij,ij->i', rows.position[found] - centre, dirs) > 0.0
        keep = (depth > 0.0) & ahead & (along > 1.0)
        if not keep.any():
            return
        found, dirs, along = found[keep], dirs[keep], along[keep]
        rotation = rigid.qmat(rows.orientation[found])
        com = rows.position[found]
        across = rigid._extent(rows.kind[found], rows.half[found], rotation, dirs)
        lift = min(1.0, max(0.0, (speed - self.PUSH_LOW_SPEED)
                            / (self.PUSH_HIGH_SPEED - self.PUSH_LOW_SPEED)))
        # At its centre's height: pushed, it slides; a barrel run into is
        # then knocked over (below), by just enough to go.
        point = com - dirs * across[:, None]
        point[:, ui] = com[:, ui]
        arm = point - com
        target = along * self.PLAYER_MASS / (self.PLAYER_MASS + self._mass[found])
        spin_v = rigid._cross(rows.spin[found], arm)
        moving = np.einsum('ij,ij->i', rows.velocity[found] + spin_v, dirs)
        need = target - moving
        go = need > 0.0
        if not go.any():
            return
        found, arm, dirs, need, rotation = found[go], arm[go], dirs[go], need[go], rotation[go]
        self._blame[found] = True
        turn = rigid._inv_inertia_apply(rotation, rows.inv_moments[found], rigid._cross(arm, dirs))
        k_eff = rows.inv_mass[found] + np.einsum('ij,ij->i', rigid._cross(turn, arm), dirs)
        j = need / np.maximum(k_eff, 1e-12)
        self._apply(found, dirs * j[:, None], com[go] + arm)
        if lift >= 1.0:
            # Run into, a barrel goes over the way the player was going.
            for i in found[self._topples[found]].tolist():
                self._topple_index(i, d)

    def _player_after(self, player):
        """After a step: the player rides the body it stands on, and a body
        that moved into the player is stopped by it -- or, heavy, shoves the
        player aside and may crush them against a wall."""
        rows = self._rows
        ground = getattr(player, 'ground_object', None)
        if isinstance(ground, dict) and id(ground) in self._proxy_row:
            i = self._proxy_row[id(ground)]
            if i < len(rows.position) and self._prev_position is not None:
                centre, extent = self._player_box(player)
                ui, us = self._paxes[0], self._paxes[1]
                feet = centre.copy()
                feet[ui] -= us * extent[ui]
                before = rigid.qmat(self._prev_orientation[i:i + 1])[0]
                after = rigid.qmat(rows.orientation[i:i + 1])[0]
                local = before.T @ (feet - self._prev_position[i])
                carried = rows.position[i] + after @ local - feet
                if np.isfinite(carried).all() and np.abs(carried).max() > 1e-6:
                    self._move_player(player, carried)
        self._player_clear(player)
        centre, extent = self._player_box(player)
        found = self._rows_in_box(centre - extent, centre + extent)
        if not found.size:
            return
        found = found[self._heavy_to_player(found) & ~self._held[found]]
        if not found.size:
            return
        normal, depth = self._overlap_player(found, centre, extent)
        deep = depth > 0.25
        if not deep.any():
            return
        shove = np.zeros(3)
        pressing = []
        grounded = bool(getattr(player, 'on_ground', False))
        ui, us, ua, ub = self._paxes
        for i, n, d in zip(found[deep].tolist(), normal[deep], depth[deep]):
            if ground is not None and self._proxy_row.get(id(ground)) == i:
                continue
            if (us * n[ui] < -FROM_ABOVE and grounded
                    and us * float(rows.velocity[i][ui]) < -self.CRUSH_SPEED):
                # Come down on a player who has nowhere lower to go.
                self.player_crushed = True
                continue
            flat = n.copy()
            flat[ui] = 0.0
            length = np.linalg.norm(flat)
            if length < 1e-3:
                continue
            flat /= length
            pressing.append((i, flat, d / max(length, 0.2)))
            push = flat * (d / max(length, 0.2) + 0.5)
            if np.abs(push).max() > np.abs(shove).max():
                shove = push
            speed = float(rows.velocity[i] @ flat)
            if speed > 0.0:
                pv = getattr(player, 'velocity', None)
                if pv is not None:
                    try:
                        pv[ua] = pv[ua] + flat[ua] * max(0.0, speed - float(pv[ua] * flat[ua]))
                        pv[ub] = pv[ub] + flat[ub] * max(0.0, speed - float(pv[ub] * flat[ub]))
                    except (AttributeError, TypeError, IndexError):
                        pass
            if speed > self.CRUSH_SPEED:
                self._crush_check = True
        if np.abs(shove).max() > 0.0:
            # Never into a wall: one coming fast crushes the player there;
            # one barely moving is held off by them.
            if self._player_in_wall(centre + shove, extent):
                if getattr(self, '_crush_check', False):
                    self.player_crushed = True
                self._pinned(pressing)
            else:
                self._move_player(player, shove)
        self._crush_check = False

    def _pinned(self, pressing):
        """The heavy bodies *pressing* -- ``(row, flat direction toward the
        player, how far in)`` -- have the player against a wall: each stops
        closing on them and is put back out of them, as a wall would stop
        it. Left in the player, the player's own collision would put them
        out the far side, into the wall."""
        rows = self._rows
        moved, shifts = [], []
        up = np.zeros(3)
        up[self._paxes[0]] = self._paxes[1]
        for i, flat, d in pressing:
            closing = float(rows.velocity[i] @ flat)
            if closing > 0.0:
                rows.velocity[i] -= flat * closing
            # Nor rolls on into them: a ball's spin would carry it on.
            rows.spin[i] -= np.cross(up, flat) * float(rows.spin[i] @ np.cross(up, flat))
            moved.append(i)
            shifts.append(-flat * (d + self.CONTACT_SKIN))
        if not moved:
            return
        moved, shift = np.array(moved, dtype=np.int64), np.array(shifts)
        free = ~self._into_world(moved, shift)
        moved, shift = moved[free], shift[free]
        if not moved.size:
            return
        rows.position[moved] += shift
        self._boxes = None
        self._sync(moved)
        self._publish(moved)

    def _heavy_to_player(self, found):
        """Which of the rows *found* the player cannot move: heavy, carried
        or held far away."""
        return ((self._mass[found] >= self.HEAVY_MASS) | self._kinematic[found]
                | (self._tier[found] >= TIER_DISTANT))

    def _player_clear(self, player):
        """Light bodies the player's box is in are moved out of it, and stop
        closing on it: the player walks into a body and stops it; it never
        stands inside one. One under the player's feet (or over its head)
        is left to the player's own collision unless it is well in."""
        rows = self._rows
        centre, extent = self._player_box(player)
        found = self._rows_in_box(centre - extent, centre + extent)
        if not found.size:
            return
        found = found[~self._heavy_to_player(found) & ~self._held[found]]
        ground = getattr(player, 'ground_object', None)
        if found.size and isinstance(ground, dict) and id(ground) in self._proxy_row:
            found = found[found != self._proxy_row[id(ground)]]
        if not found.size:
            return
        normal, depth = self._overlap_player(found, centre, extent)
        ui = self._paxes[0]
        inside = (depth > 0.0) & ((np.abs(normal[:, ui]) < 0.5) | (depth > 0.25))
        if not inside.any():
            return
        moved = found[inside]
        normal, depth = normal[inside], depth[inside]
        # Closing on the player -- less however fast the player is going
        # its way, never more (walking into a body is _player_push's) -- it
        # is stopped, and one that bounces bounces off it as off a wall.
        closing = np.einsum('ij,ij->i', rows.velocity[moved], normal)
        away = 0.0
        pv = getattr(player, 'velocity', None)
        try:
            away = np.maximum(np.einsum('ij,j->i', normal, [float(pv[0]), float(pv[1]),
                                                             float(pv[2])]), 0.0)
        except (TypeError, ValueError, IndexError):
            pass
        rel = closing - away
        bounce = np.where(rel > rigid.BOUNCE_MIN, rows.restitution[moved] * rel, 0.0)
        stop = np.maximum(rel, 0.0) + bounce
        rows.velocity[moved] -= normal * stop[:, None]
        # The normal points from the body toward the player: out is against it.
        # Not into a wall: one held there stays, and the player is stopped
        # at it by its own collision instead.
        shift = -normal * (depth + self.CONTACT_SKIN)[:, None]
        # A ball beside the player is met a little above or below its
        # middle: put out along the ground, as far as clears it, not down
        # into the floor it rolls on (which would hold it in the player).
        side = (rows.kind[moved] == SPHERE) & (np.abs(normal[:, ui]) < 0.5)
        if side.any():
            flat = np.sqrt(1.0 - normal[side, ui] ** 2)
            shift[side, ui] = 0.0
            shift[side] /= flat[:, None]
        free = ~self._into_world(moved, shift)
        moved, shift = moved[free], shift[free]
        if not moved.size:
            return
        rows.position[moved] += shift
        moved = self._pass_along(moved)
        asleep = moved[~rows.awake[moved]]
        if asleep.size:
            rows.awake[asleep] = True
            rows.still[asleep] = 0.0
            self._wake_dependents(asleep)
        self._boxes = None
        self._sync(moved)
        self._publish(moved)

    def _into_world(self, moved, shift):
        """Per body of *moved*: whether moving it by *shift* would put any of
        its points deeper into the world than they are."""
        rows = self._rows
        rotation = rigid.qmat(rows.orientation[moved])
        owner, local = rigid._points(rows.kind[moved], rows.half[moved], rotation,
                                     np.arange(len(moved)))
        before = rows.position[moved][owner] + np.einsum('nij,nj->ni', rotation[owner], local)
        after = before + shift[owner]
        was, _n = rigid.world_contacts(self.spatial_grid, before, before)
        now, _n = rigid.world_contacts(self.spatial_grid, after, before)
        walled = np.zeros(len(moved), dtype=np.bool_)
        walled[owner[now > was + rigid.EDGE]] = True
        return walled

    def _pass_along(self, moved):
        """Light bodies the bodies *moved* were put into are put out of
        them, along the ground, and so on along a row: a pushed row stays a
        row. Returns every body moved."""
        rows = self._rows
        everyone = set(moved.tolist())
        frontier = moved
        light = (self._physics_enabled & self._solid & ~self._inactive
                 & ~self._heavy_to_player(np.arange(len(rows.position))))
        for _ in range(8):
            self._boxes = None
            lo, hi = self._world_boxes()
            mine = np.zeros(len(rows.position), dtype=np.bool_)
            mine[frontier] = True
            a, b = rigid.body_pairs(lo, hi, mine, light)
            if not len(a):
                break
            rotation = rigid.qmat(rows.orientation)
            normal, depth = rigid._pair_axis(rows.kind, rows.half, rows.position,
                                             rotation, a, b)
            # Beside each other, and one of them just moved into the other.
            keep = (depth > 0.0) & (np.abs(normal[:, 1]) < 0.5) & (mine[a] != mine[b])
            if not keep.any():
                break
            a, b, normal, depth = a[keep], b[keep], normal[keep], depth[keep]
            # The one that was not just moved goes; normal points into a.
            other = np.where(mine[a], b, a)
            sign = np.where(mine[a], -1.0, 1.0)
            shift = np.zeros((len(rows.position), 3))
            push = normal * (sign * (depth + self.CONTACT_SKIN))[:, None]
            push[:, 1] = 0.0
            np.add.at(shift, other, push)
            nxt = np.unique(other)
            rows.position[nxt] += shift[nxt]
            everyone.update(nxt.tolist())
            frontier = nxt
        return np.array(sorted(everyone), dtype=np.int64)

    @staticmethod
    def _move_player(player, delta):
        pos = player.pos
        moved = (float(pos[0]) + float(delta[0]), float(pos[1]) + float(delta[1]),
                 float(pos[2]) + float(delta[2]))
        kind = type(pos)
        player.pos = kind(moved) if kind in (list, tuple) else kind(*moved)

    def _player_in_wall(self, centre, extent):
        """Whether the player's box, short of its feet and head, is in a wall."""
        lo = np.array([[centre[0] - extent[0], centre[1] - extent[1],
                        centre[2] - extent[2]]])
        hi = np.array([[centre[0] + extent[0], centre[1] + extent[1],
                        centre[2] + extent[2]]])
        ui = self._paxes[0]
        lo[0, ui] += 8.0
        hi[0, ui] -= 8.0
        _query, row, boxes = self.spatial_grid.box_pairs(lo, hi, passes=PASS_PLAYER)
        return bool(np.any(np.all((boxes.hi[row] > lo) & (boxes.lo[row] < hi), axis=1)))

    # -- monsters (engine.monster_physics) ------------------------------------------
    #
    # Soma knows nothing of monsters: the monster side brings their boxes
    # (from the monster table) and asks these. Each reads the rows as they
    # stand and the boxes Soma already keeps (_world_boxes); nothing here is
    # done for a body that is not moving or near a monster.

    def has_bodies(self):
        """Whether any body is simulated now (parked ones are not)."""
        self._pack()
        return bool(self._entities)

    def moving_rows(self):
        """The rows of the bodies moving now: awake, simulated, solid, and
        in a live tier (never one parked or held far away)."""
        self._pack()
        rows = self._rows
        if not self._entities or not rows.awake.any():
            return np.empty(0, dtype=np.int64)
        live = (rows.awake & self._physics_enabled & self._solid & ~self._kinematic
                & ~self._inactive & (self._tier < TIER_DISTANT))
        return np.flatnonzero(live)

    def solid_rows(self):
        """The rows of every solid, simulated body, moving or not."""
        self._pack()
        if not self._entities:
            return np.empty(0, dtype=np.int64)
        return np.flatnonzero(self._solid & self._physics_enabled & ~self._inactive)

    def row_boxes(self, rows_):
        """``(lo, hi)``: the world boxes of the rows *rows_*."""
        lo, hi = self._world_boxes()
        return lo[rows_], hi[rows_]

    def row_state(self, rows_):
        """``(velocity, mass, heavy, blame)`` of the rows *rows_*: heavy is
        what a monster cannot move (as :meth:`_heavy_to_player` for the
        player); blame, that the player set it going."""
        rows = self._rows
        return (rows.velocity[rows_].copy(), self._mass[rows_].copy(),
                self._heavy_to_player(rows_), self._blame[rows_].copy())

    def row_entity(self, row):
        """The entity whose body is in *row*."""
        return self._entities[row]

    def row_centre(self, row):
        """The world centre of the body in *row*, a tuple."""
        return tuple(float(v) for v in self._rows.position[row])

    def meet_box(self, rows_, centre, extent):
        """``(normal, depth)`` of the rows *rows_* against the upright box
        *centre* +- *extent*: the normal points from each body toward the
        box (:func:`rigid.overlap_box`), depth zero or less is apart."""
        rows = self._rows
        return rigid.overlap_box(rows.kind[rows_], rows.half[rows_], rows.position[rows_],
                                 rigid.qmat(rows.orientation[rows_]),
                                 np.asarray(centre, dtype=np.float64),
                                 np.asarray(extent, dtype=np.float64))

    def box_in_world(self, lo, hi, passes=PASS_MONSTERS):
        """Whether the box *lo*..*hi* is in anything solid of the world --
        to a monster, unless *passes* names another actor's
        (engine.brush_kinds.PASS_*): a clip brush may not block it."""
        lo = np.asarray(lo, dtype=np.float64).reshape(1, 3)
        hi = np.asarray(hi, dtype=np.float64).reshape(1, 3)
        _query, row, boxes = self.spatial_grid.box_pairs(lo, hi, passes=passes)
        return bool(np.any(np.all((boxes.hi[row] > lo) & (boxes.lo[row] < hi), axis=1)))

    def heavy_in_box(self, lo, hi, exclude=-1):
        """Whether a body a monster cannot move (but row *exclude*) is in
        the box *lo*..*hi*."""
        found = self._rows_in_box(lo, hi)
        found = found[found != exclude]
        return bool(found.size and self._heavy_to_player(found).any())

    def meet_monster(self, row, normal, keep, depth):
        """The body in *row* met a monster along *normal* (from the body
        toward it): its speed along *normal* becomes *keep* (if it was
        closing faster), and it is put back out of the monster by *depth*,
        unless that would put it into the world."""
        rows = self._rows
        normal = np.asarray(normal, dtype=np.float64)
        closing = float(rows.velocity[row] @ normal)
        if closing > keep:
            rows.velocity[row] -= normal * (closing - keep)
        self._wake_index(row)
        if depth > 0.0:
            self._shift_rows(np.array([row]), (-normal * (depth + self.CONTACT_SKIN))[None])

    def pushed_by_monster(self, row, direction, target, depth):
        """A monster walked into the light body in *row*: it is pushed along
        *direction* (unit, from the monster) toward *target* units a second
        (:func:`rules.push_speed` with the monster's mass) and put out of the
        monster by *depth*."""
        rows = self._rows
        direction = np.asarray(direction, dtype=np.float64)
        moving = float(rows.velocity[row] @ direction)
        if target > moving:
            rows.velocity[row] += direction * (target - moving)
        self._wake_index(row)
        if depth > 0.0:
            self._shift_rows(np.array([row]), (direction * (depth + self.CONTACT_SKIN))[None])

    def _shift_rows(self, moved, shift):
        """Move the rows *moved* by *shift* (one row a row), those it would
        not put into the world."""
        free = ~self._into_world(moved, shift)
        moved, shift = moved[free], shift[free]
        if not moved.size:
            return
        self._rows.position[moved] += shift
        self._boxes = None
        self._sync(moved)
        self._publish(moved)

    def blame_player(self, entity):
        """The player is to blame for *entity*'s body moving now (a blast
        the player set off threw it): a monster it hurts is the player's."""
        self._pack()
        index = self._indices.get(id(entity))
        if index is not None:
            self._blame[index] = True

    # -- portals (engine.logic_portals) -----------------------------------------------

    def portal_candidates(self, lo, hi):
        """``(entities, centres, reach)``: the free bodies whose box overlaps
        ``lo..hi`` -- the ones near a portal's aperture that may go through
        it -- each one's centre and the half size of its box in the world,
        as ``(n, 3)`` copies. A held or carried (kinematic) body is left out:
        the hands or the engine put it where it is. One test over the rows;
        ``((), None, None)`` when there is nothing there."""
        rows_ = self._rows_in_box(lo, hi)
        if rows_.size:
            rows_ = rows_[~(self._held[rows_] | self._kinematic[rows_])]
        if not rows_.size:
            return (), None, None
        blo, bhi = self._world_boxes()
        entities = self._entities
        return ([entities[i] for i in rows_.tolist()],
                self._rows.position[rows_].copy(), (bhi[rows_] - blo[rows_]) * 0.5)

    def teleport_body(self, entity, centre, orientation, velocity=None, spin=None):
        """Put *entity*'s body with its centre at *centre*, turned to
        *orientation* (a quaternion ``(w, x, y, z)``), moving at *velocity*
        and spinning at *spin* (radians a second, world axes; None keeps
        either as it is): a portal transit. It is drawn there at once, not
        swept there; it wakes, and whatever stood on it falls; its entity is
        written now. Returns whether it had a body."""
        self._pack()
        index = self._indices.get(id(entity))
        if index is None:
            return False
        q = np.asarray(orientation, dtype=np.float64).reshape(4)
        at = np.asarray(centre, dtype=np.float64).reshape(3)
        length = float(np.linalg.norm(q))
        if not (np.isfinite(at).all() and np.isfinite(q).all() and length > 1e-9):
            return False
        rows = self._rows
        self._wake_dependents(np.array([index]))
        rows.position[index] = at
        rows.orientation[index] = q / length
        if velocity is not None:
            v = np.asarray(velocity, dtype=np.float64).reshape(3)
            if np.isfinite(v).all():
                rows.velocity[index] = _capped(v[None], self.MAX_SPEED)[0]
        if spin is not None:
            w = np.asarray(spin, dtype=np.float64).reshape(3)
            if np.isfinite(w).all():
                rows.spin[index] = _capped(w[None], self.MAX_SPIN)[0]
        self._origin[index] = at - rigid.qmat(rows.orientation[index:index + 1])[0] @ self._offset[index]
        self._placed(index)
        self._grounded[index] = False
        self._support[index] = -1
        self._quiet[index] = False
        rows.awake[index] = True
        rows.still[index] = 0.0
        self._boxes = None
        if self._recover_rows is not None:
            self._recover_rows.add(int(index))
        self._sync(np.array([index]))
        self._publish(np.array([index]))
        return True
