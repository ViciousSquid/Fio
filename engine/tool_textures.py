"""The editor's tool textures, where they are, and old maps' names for them.

Clip, nodraw, trigger and gravity are not surfaces: they mark what a brush
*is* (engine.brush_faces, engine.brush_kinds), are never drawn in Play and
always tile at their natural size. They live under ``assets/textures/tools``
in ``assets/editor_tools.fiopak`` (engine.asset_archives reads it in place),
so a face names one as ``tools/clip.jpg``.

Older maps name them at the top of the textures folder (``nodraw.jpg``,
``clip.jpg``, ``trigger.jpg``, sometimes as ``assets/textures/nodraw.jpg``)
and give a gravity volume the trigger texture. Every map is scanned as it
loads, whatever its version (:func:`migrate_brush`): those names become the
``tools/`` ones and a gravity volume takes the gravity texture, so the next
save writes the new names. Nothing else changes; the map version does not.

No Qt, no OpenGL, no NumPy.
"""

from __future__ import annotations

#: Where the tool textures are, under ``assets/textures``.
FOLDER = 'tools'
#: The archive that holds them.
PACK = 'editor_tools.fiopak'

CLIP = 'tools/clip.jpg'
NODRAW = 'tools/nodraw.jpg'
TRIGGER = 'tools/trigger.jpg'
GRAVITY = 'tools/gravity.jpg'
#: A GUI surface (engine.gui_surface): unlike the others a face texture
#: that is drawn -- the GUI the brush holds for the face shows over it.
GUI = 'tools/gui.png'
#: A mirror: the Rust renderer draws the world reflected in the face
#: (fio-rs/PARITY.md, "Mirrors"); here it is a texture like any other.
MIRROR = 'tools/mirror.jpg'
ALL = (CLIP, NODRAW, TRIGGER, GRAVITY, GUI, MIRROR)

#: Never listed by the asset browser: a trigger or gravity volume is made by
#: its checkbox or menu, which gives it its texture (engine.brush_kinds), not
#: by painting the texture on.
HIDDEN = frozenset((TRIGGER, GRAVITY))

#: Each tool texture by its stem.
BY_STEM = {'clip': CLIP, 'nodraw': NODRAW, 'trigger': TRIGGER, 'gravity': GRAVITY}

#: Leading parts an old name may carry before the textures folder's own
#: path (lower case, tried repeatedly).
_LEADING = ('/', './', 'assets/', 'textures/')
_IMAGE_EXTENSIONS = ('.jpg', '.jpeg', '.png', '.tga', '.bmp', '.dds')


#: How opaque clip, trigger and gravity brushes are drawn while editing
#: (they are never drawn in Play): ``settings.ini`` ``[Display] ToolOpacity``,
#: a percentage. The same for all three, in every display mode.
OPACITY_KEY = 'ToolOpacity'
DEFAULT_OPACITY_PERCENT = 30


def opacity(config):
    """The tool brushes' opacity, 0..1, from the editor's settings
    (``[Display] ToolOpacity``, 0-100; out-of-range values are clamped and
    an unreadable one is the default)."""
    try:
        value = float(config.get('Display', OPACITY_KEY,
                                 fallback=str(DEFAULT_OPACITY_PERCENT)))
    except (TypeError, ValueError, AttributeError):
        value = DEFAULT_OPACITY_PERCENT
    if value != value:                      # NaN
        value = DEFAULT_OPACITY_PERCENT
    return min(100.0, max(0.0, value)) / 100.0


def migrate_name(name):
    """*name* as it is named now: a tool texture named at the top of the
    textures folder (``nodraw.jpg``, ``/assets/textures/clip.png``, any
    case or slash) or under a prefixed ``tools/`` folder is its ``tools/``
    name; anything else -- a texture of that name in some other folder
    included -- is returned as it is."""
    if not isinstance(name, str):
        return name
    path = name.strip().replace('\\', '/').lower()
    stripped = True
    while stripped:
        stripped = False
        for lead in _LEADING:
            if path.startswith(lead):
                path, stripped = path[len(lead):], True
    if path.startswith(FOLDER + '/'):
        path = path[len(FOLDER) + 1:]
    if '/' in path:
        return name
    stem, dot, ext = path.rpartition('.')
    if not dot or ('.' + ext) not in _IMAGE_EXTENSIONS:
        return name
    return BY_STEM.get(stem, name)


def _faces(brush):
    """``(container, key)`` of every texture name a brush record holds: its
    box faces' ``textures`` entries and each plane's ``texture``."""
    textures = brush.get('textures')
    if isinstance(textures, dict):
        for key in list(textures):
            yield textures, key
    geometry = brush.get('geometry')
    if isinstance(geometry, dict):
        for plane in geometry.get('planes') or ():
            if isinstance(plane, dict) and 'texture' in plane:
                yield plane, 'texture'


def needs_migration(brush):
    """Whether :func:`migrate_brush` would change *brush*."""
    gravity = bool(brush.get('is_gravity_volume'))
    faces = list(_faces(brush))
    if gravity and (not faces or any(h[k] != GRAVITY for h, k in faces)):
        return True
    return any(migrate_name(h[k]) != h[k] for h, k in faces)


def migrate_brush(brush):
    """Rename an old map's tool textures on *brush* (a record being loaded)
    in place, a gravity volume's trigger faces taking :data:`GRAVITY`.
    Its ``textures`` dict and plane list are replaced by copies first, so a
    caller holding the source map's record sees no change. Returns whether
    anything changed."""
    if not needs_migration(brush):
        return False
    if isinstance(brush.get('textures'), dict):
        brush['textures'] = dict(brush['textures'])
    geometry = brush.get('geometry')
    if isinstance(geometry, dict) and geometry.get('planes'):
        geometry = dict(geometry)
        geometry['planes'] = [dict(p) if isinstance(p, dict) else p
                              for p in geometry['planes']]
        brush['geometry'] = geometry
        # A shape solved before (engine.brush_geometry.local_convex) holds
        # the old plane records, and its signature ignores texture names:
        # dropped, so the renamed planes are what gets drawn.
        for key in ('_geo_cache', '_geo_cache_sig', '_world_cache'):
            brush.pop(key, None)
    for holder, key in _faces(brush):
        holder[key] = migrate_name(holder[key])
    stash = brush.get('plain_face_textures')       # engine.brush_kinds.STASH_KEY
    if isinstance(stash, dict):
        brush['plain_face_textures'] = {k: migrate_name(v) for k, v in stash.items()}
    if brush.get('is_gravity_volume'):
        # A gravity volume shows the gravity texture, as one made now does
        # (brush_kinds.make_gravity_volume): what its faces showed is kept
        # for when it is a plain brush again -- but not an old volume's
        # trigger texture, which was only ever its mark.
        from . import brush_faces, brush_kinds
        if not isinstance(brush.get(brush_kinds.STASH_KEY), dict):
            kept = {key: brush_faces.face_record(brush, key).get('texture')
                    for key in brush_faces.face_keys(brush)}
            brush[brush_kinds.STASH_KEY] = {k: v for k, v in kept.items()
                                            if v not in (TRIGGER, GRAVITY)}
        for key in brush_faces.face_keys(brush):
            brush_faces.set_face_material(brush, key, texture=GRAVITY)
    return True


def migrate_level(level):
    """Every brush of the level dict *level* through :func:`migrate_brush`,
    in place, a changed record replaced by a copy (the old record is not
    touched). Returns how many brushes changed."""
    changed = 0
    brushes = level.get('brushes') if isinstance(level, dict) else None
    for index, record in enumerate(brushes or ()):
        if isinstance(record, dict) and needs_migration(record):
            record = dict(record)
            migrate_brush(record)
            brushes[index] = record
            changed += 1
    return changed
