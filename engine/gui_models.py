"""GUI screens on models: a Prop whose OBJ model has a ``tools/gui`` material.

A model's screen is the part of its mesh drawn with a material whose texture
(``map_Kd``) is the GUI texture, ``tools/gui.png`` -- or a material named
after it (``newmtl tools/gui``). Such a Prop holds a GUI for that material,
as a brush holds one for a face (engine.gui_surface): the layouts are in the
Prop's ``properties['gui_faces']``, keyed by the material's name.

Where the GUI lies on the screen comes from the screen's texture
coordinates: GUI (0, 0), the top left, is texture (0, 1); GUI (1, 1) is
texture (1, 0). So a screen modelled with the whole texture on it shows the
whole GUI, the right way up, however the model is turned. The screen must be
flat (the GUI is drawn on its plane); its outline is the outline of its
texture coordinates. The model's own triangles stay where they are, drawn
with the GUI texture in the editor; in Play the GUI is drawn over them, and a
screen with no GUI is drawn dark (:func:`dark_layout`).

The screen moves with the Prop: its position, ``rotation``, ``scale`` and a
Rotate animation's turn, exactly as the model is drawn
(engine.entity_table._model_transform_columns).

No Qt, no OpenGL.
"""

from __future__ import annotations

import os
import re

import numpy as np

#: What a model screen is fitted from, per model file: ``{path: {material:
#: Screen}}`` (an empty dict for a model with none, or one that failed).
_SCREENS = {}


class Screen:
    """One GUI material of a model, in model space.

    ``origin`` the model-space point at GUI (0, 0); ``right``/``down`` the
    model-space vectors across the whole GUI; ``normal`` the screen's front
    (from its triangles' winding); ``hull`` ``(n, 2)`` the outline of its
    texture coordinates, in GUI coordinates, convex and in order;
    ``emissive`` whether the material is marked emissive (an MTL ``Ke``
    above black): the screen lights what is in front of it
    (engine.screen_light)."""

    __slots__ = ('material', 'origin', 'right', 'down', 'normal', 'hull', 'emissive')

    def __init__(self, material, origin, right, down, normal, hull, emissive=False):
        self.material = material
        self.origin = origin
        self.right = right
        self.down = down
        self.normal = normal
        self.hull = hull
        self.emissive = bool(emissive)


def is_emissive_material(material):
    """Whether an MTL material (its loader entry) is marked emissive: a
    ``Ke`` above black (read as ``hd_emissive``; ``emissive`` for a GLB's)."""
    if not isinstance(material, dict):
        return False
    value = material.get('hd_emissive', material.get('emissive'))
    try:
        return any(float(c) > 0.0 for c in list(value)[:3])
    except (TypeError, ValueError):
        return False


def is_gui_material(name, material):
    """Whether the model material *name* (its MTL entry *material*) is a GUI
    screen: its texture, or failing that its name, is the GUI texture."""
    from engine.gui_surface import is_gui_texture
    texture = (material or {}).get('texture') if isinstance(material, dict) else None
    return bool(is_gui_texture(str(texture or '')) or is_gui_texture(str(name or '')))


def model_file(model_path):
    """Where the model *model_path* is read from: a bare name is in
    ``assets/models`` (as the renderer and collision look for it)."""
    from engine.asset_archives import asset_exists
    path = str(model_path or '').replace('\\', '/').strip()
    if not path:
        return ''
    bare = os.path.join('assets', 'models', path)
    if not path.startswith('assets/') and asset_exists(bare):
        return bare
    return path


def _convex_hull(points):
    """The convex hull of 2D *points*, counter-clockwise (monotone chain)."""
    unique = sorted({(round(float(x), 6), round(float(y), 6)) for x, y in points})
    if len(unique) < 3:
        return unique

    def cross(o, a, b):
        return (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])

    lower, upper = [], []
    for p in unique:
        while len(lower) >= 2 and cross(lower[-2], lower[-1], p) <= 1e-12:
            lower.pop()
        lower.append(p)
    for p in reversed(unique):
        while len(upper) >= 2 and cross(upper[-2], upper[-1], p) <= 1e-12:
            upper.pop()
        upper.append(p)
    return lower[:-1] + upper[:-1]


def fit_screen(material, positions, texcoords, windings):
    """The :class:`Screen` of one material: *positions* ``(n, 3)`` and
    *texcoords* ``(n, 2)`` its triangles' corners, *windings* ``(3,)`` the
    sum of their front-facing cross products. None when the texture
    coordinates do not span an area."""
    positions = np.asarray(positions, dtype=np.float64).reshape(-1, 3)
    texcoords = np.asarray(texcoords, dtype=np.float64).reshape(-1, 2)
    if len(positions) < 3 or len(positions) != len(texcoords):
        return None
    gui = np.stack((texcoords[:, 0], 1.0 - texcoords[:, 1]), axis=1)
    hull = _convex_hull(gui)
    if len(hull) < 3:
        return None
    # A flat screen is an affine image of its texture coordinates: solve
    # [u, v, 1] @ A = p for the three rows of A.
    design = np.hstack((gui, np.ones((len(gui), 1))))
    try:
        solution, _res, rank, _sv = np.linalg.lstsq(design, positions, rcond=None)
    except np.linalg.LinAlgError:
        return None
    if rank < 3:
        return None
    right, down, origin = solution[0], solution[1], solution[2]
    normal = np.asarray(windings, dtype=np.float64)
    length = float(np.linalg.norm(normal))
    if length < 1e-12:
        normal = np.cross(down, right)
        length = float(np.linalg.norm(normal))
        if length < 1e-12:
            return None
    return Screen(material, origin, right, down, normal / length,
                  np.asarray(hull, dtype=np.float64))


#: material library path -> the names of its materials that may be GUI
#: screens (any of whose lines says ``gui``): see :func:`may_have_screens`.
_LIBRARY_SCREENS = {}


def _keyword_values(text, keyword):
    """The values of every *keyword* line of an OBJ/MTL *text*, found with
    plain string searches (a regular expression over a 4 MB model is tens of
    milliseconds). A keyword inside a comment may be among them: that only
    ever makes :func:`may_have_screens` read a model whole."""
    values = []
    at = text.find(keyword)
    size = len(keyword)
    while at != -1:
        end = text.find('\n', at)
        if end == -1:
            end = len(text)
        if at == 0 or text[at - 1] in '\n\r \t':
            value = text[at + size:end].strip()
            if value:
                values.append(value)
        at = text.find(keyword, end)
    return values


def _library_screens(mtl_path):
    """The materials of the library at *mtl_path* that may be GUI screens,
    or None when it cannot be read."""
    held = _LIBRARY_SCREENS.get(mtl_path)
    if held is not None:
        return held
    from engine.obj_loader import _read_text
    text = _read_text(mtl_path)
    if text is None:
        return None
    found = set()
    current = None
    for line in text.splitlines():
        line = line.strip()
        if line.startswith('newmtl'):
            current = line[6:].strip()
            if 'gui' in current.lower():
                found.add(current)
        elif current is not None and 'gui' in line.lower():
            found.add(current)
    held = _LIBRARY_SCREENS[mtl_path] = frozenset(found)
    return held


def may_have_screens(path):
    """Whether the OBJ model at *path* may have a GUI screen, read from its
    ``usemtl`` names and its material library alone: a screen is a material
    named after, or textured with, the GUI texture (``tools/gui``), so a
    model using no material that says ``gui`` has none. Parsing a model
    whole only to learn that cost up to 200 ms (the 1970s office's 235
    models: seven seconds), on the UI thread, as each came into view. True
    whenever it cannot tell (no library, or one that cannot be read): the
    model is then read whole."""
    from engine.obj_loader import _read_text
    text = _read_text(path)
    if text is None:
        return True
    used = set(_keyword_values(text, 'usemtl'))
    if any('gui' in name.lower() for name in used):
        return True
    libraries = _keyword_values(text, 'mtllib')
    if not libraries:
        return True             # a texture found beside the model: read it
    from engine.asset_paths import companion_path
    mtl_path = companion_path(path, libraries[0])
    if mtl_path is None:
        return True
    screens_in = _library_screens(os.path.normpath(mtl_path))
    return screens_in is None or bool(screens_in & used)


def read_screens(path):
    """``{material: Screen}`` for the OBJ model at *path* (read now)."""
    from engine.obj_loader import OBJLoader, import_origin_offset
    if os.path.splitext(path)[1].lower() != '.obj':
        return {}
    try:
        if not may_have_screens(path):
            return {}
    except Exception:
        pass                    # read it whole, as before
    loader = OBJLoader()
    try:
        if not loader.load(path):
            return {}
    except Exception as exc:
        print(f'[GUI] reading model screens of {path} failed: {exc}')
        return {}
    names = loader._faces.material_names
    wanted = [index for index, name in enumerate(names)
              if is_gui_material(name, loader.materials.get(name))]
    if not wanted or not loader.vertices or not loader.texcoords:
        return {}
    vertices = np.asarray(loader.vertices, dtype=np.float64)
    vertices = vertices - import_origin_offset(vertices)
    texcoords = np.asarray(loader.texcoords, dtype=np.float64)
    corners, materials = loader._faces.triangles()
    screens = {}
    for index in wanted:
        tris = corners[materials == index]
        if not len(tris):
            continue
        v_idx, t_idx = tris[:, :, 0], tris[:, :, 1]
        if ((v_idx < 0) | (v_idx >= len(vertices)) | (t_idx < 0)
                | (t_idx >= len(texcoords))).any():
            continue
        points = vertices[v_idx]                        # (T, 3, 3)
        windings = np.cross(points[:, 1] - points[:, 0],
                            points[:, 2] - points[:, 0]).sum(axis=0)
        screen = fit_screen(names[index], points.reshape(-1, 3),
                            texcoords[t_idx].reshape(-1, 2), windings)
        if screen is not None:
            screen.emissive = is_emissive_material(loader.materials.get(names[index]))
            screens[names[index]] = screen
    return screens


#: :func:`screens` by the model path as a Prop names it: one dict lookup a
#: frame for each Prop the GUI pass looks at.
_BY_NAME = {}


def screens(model_path):
    """``{material: Screen}`` of the model *model_path*, read once."""
    held = _BY_NAME.get(model_path)
    if held is not None:
        return held
    path = model_file(model_path)
    if not path:
        return {}
    held = _SCREENS.get(path)
    if held is None:
        held = _SCREENS[path] = read_screens(path)
    _BY_NAME[model_path] = held
    return held


def forget():
    """Read every model's screens again (a model file changed)."""
    _SCREENS.clear()
    _LIBRARY_SCREENS.clear()
    _BY_NAME.clear()
    _FRAMES.clear()


def screen_things(things):
    """The things of *things* showing a model with a GUI screen."""
    return [thing for thing in things or () if screen_names(thing)]


# ---------------------------------------------------------------------------
# Props
# ---------------------------------------------------------------------------

def _properties(thing):
    props = getattr(thing, 'properties', None)
    return props if isinstance(props, dict) else None


def model_path_of(thing):
    """The model *thing* shows ('' for one drawn as a sprite, or not a Prop)."""
    props = _properties(thing)
    if props is None:
        return ''
    if str(props.get('render_mode', 'model') or 'model').lower() == 'billboard':
        return ''
    return str(props.get('model_path', '') or '')


def screen_names(thing):
    """The GUI materials of the model *thing* shows, in file order."""
    path = model_path_of(thing)
    return list(screens(path)) if path else []


def has_screen(thing, material):
    path = model_path_of(thing)
    return bool(path) and material in screens(path)


def _placement(thing):
    """``(basis (3, 3), position (3,))``: how the model is placed now."""
    from engine.entity_table import _model_transform_columns
    columns, _normal = _model_transform_columns(thing)
    matrix = np.asarray(columns, dtype=np.float64).reshape(4, 4).T
    try:
        pos = np.asarray([float(v) for v in list(thing.pos)[:3]], dtype=np.float64)
    except (TypeError, ValueError, AttributeError):
        pos = np.zeros(3)
    return matrix[:3, :3], pos


def _turn(s, t):
    """A quarter turn of GUI coordinates, as a brush face turns its GUI
    (engine.gui_surface.face_frame): the new GUI's (u, v) is the old's
    (1 - v, u)."""
    return 1.0 - t, s


def _unturn(u, v):
    return v, 1.0 - u


#: ``(id(thing), material) -> (signature, FaceFrame, thing, Screen)``: the frames worked
#: out last, reused while the Prop has not moved, turned or changed model.
#: The view asks every frame and the GUI's aim test every tick, for every
#: screen of the map; working one out is ~40 us, comparing ~4 us.
_FRAMES = {}
#: The cache is dropped whole past this many entries (a map's screens are
#: far fewer; this only bounds a long session of spawns and deletions).
_FRAMES_MAX = 8192


def face_frame(thing, material, layout=None):
    """The :class:`engine.gui_surface.FaceFrame` of the screen *material*
    of the model *thing* shows, where the Prop is now; None if there is none."""
    from engine.gui_surface import _number
    screen = screens(model_path_of(thing)).get(material) if _properties(thing) is not None else None
    if screen is None:
        return None
    from engine.entity_table import _model_transform_columns
    try:
        columns = tuple(_model_transform_columns(thing)[0])
        pos = tuple(float(v) for v in list(thing.pos)[:3])
    except (TypeError, ValueError, AttributeError):
        return _face_frame(thing, screen, layout)
    turns = int(round(_number((layout or {}).get('rotation', 0), 0) / 90.0)) % 4
    signature = (turns, columns, pos)
    key = (id(thing), material)
    held = _FRAMES.get(key)
    # The thing and the screen themselves are held and compared, so an id
    # reused by another object never finds this one's frame.
    if (held is not None and held[0] == signature and held[2] is thing
            and held[3] is screen):
        return held[1]
    frame = _face_frame(thing, screen, layout)
    if len(_FRAMES) >= _FRAMES_MAX:
        _FRAMES.clear()
    _FRAMES[key] = (signature, frame, thing, screen)
    return frame


def _face_frame(thing, screen, layout):
    from engine.gui_surface import FaceFrame, _number
    basis, pos = _placement(thing)
    try:
        inverse_t = np.linalg.inv(basis).T
    except np.linalg.LinAlgError:
        return None

    def at(s, t):
        return basis @ (screen.origin + screen.right * s + screen.down * t) + pos

    turns = int(round(_number((layout or {}).get('rotation', 0), 0) / 90.0)) % 4

    def old_of(u, v):
        for _ in range(turns):
            u, v = _turn(u, v)
        return u, v

    origin = at(*old_of(0.0, 0.0))
    right = at(*old_of(1.0, 0.0)) - origin
    down = at(*old_of(0.0, 1.0)) - origin
    width = float(np.linalg.norm(right))
    height = float(np.linalg.norm(down))
    if width < 1e-9 or height < 1e-9:
        return None
    normal = inverse_t @ screen.normal
    length = float(np.linalg.norm(normal))
    if length < 1e-12:
        return None
    normal = normal / length
    uv = []
    for s, t in screen.hull:
        u, v = float(s), float(t)
        for _ in range(turns):
            u, v = _unturn(u, v)
        uv.append((u, v))
    uv = np.asarray(uv, dtype=np.float64)
    polygon = origin + np.outer(uv[:, 0], right) + np.outer(uv[:, 1], down)
    return FaceFrame(polygon, uv, origin, right, down, normal, width, height)


def for_model_screen(layout):
    """*layout* made ready for a model's screen, in place (and returned): no
    terminal bezel of its own -- the model is the monitor and has its bezel
    round the screen already, so a GUI's would be a second one inside it.
    The screen settings' Bezel box puts it back."""
    if isinstance(layout, dict):
        layout['bezel'] = False
    return layout


#: A Prop's property naming a built-in picture its model's screens show
#: when it holds no GUI for them (:func:`shared_screen`).
SHARED_SCREEN_KEY = 'screen_picture'

#: The built-in pictures, built once each: one layout object every Prop that
#: names it shows -- baked once, one texture, drawn in one batch, measured
#: once for its light (engine.screen_light), and nothing to aim at or tick.
_SHARED_SCREENS = {}


def _terminal_picture():
    """A crude green terminal: a title bar, a few lines of text and a
    prompt. The same on every screen: from across a room it reads as a
    terminal at work, and its light never changes."""
    from engine.gui_surface import new_element, new_layout
    layout = new_layout([640, 480])
    layout.update(background_colour=[22, 26, 32], cursor=False, style='terminal',
                  phosphor='green', columns=80, bezel=False)

    def line(name, rect, text, inverse=False):
        layout['elements'].append(new_element(
            'text', name, rect, text=text, align='left', colour=[235, 240, 245],
            inverse=inverse))
    line('Title', [8, 0, 624, 20],
         'HCMAIL V2.3   HALVERSON-CREE                           MESSAGE 1 OF 4',
         inverse=True)
    line('Page', [16, 40, 608, 180], '\n'.join((
        'Date:    26 Oct 1978 0914-BST',
        'From:    ADMIN at HQ',
        'To:      ALL STAFF',
        'Subject: WEEKLY BULLETIN',
        '-' * 76,
        'Please note the canteen will close early on Friday.',
        'Timesheets are due with section heads by noon.',
        'The lift in the north core is out of service.')))
    line('Commands', [8, 440, 624, 20],
         ' N=NEXT  P=PREV  R=REPLY  F=FORWARD  D=DELETE  Q=QUIT', inverse=True)
    line('Prompt', [16, 460, 608, 20], 'MAIL> _')
    return layout


#: name -> what builds it.
SHARED_SCREEN_BUILDERS = {'terminal': _terminal_picture}


def shared_screen(thing):
    """The built-in picture a Prop names (:data:`SHARED_SCREEN_KEY`, one of
    :data:`SHARED_SCREEN_BUILDERS`) for its model's screens that hold no
    GUI, or None. The same layout object for every Prop naming it."""
    props = getattr(thing, 'properties', None)
    if not isinstance(props, dict):
        return None
    name = props.get(SHARED_SCREEN_KEY)
    if not name:
        return None
    name = str(name).strip().lower()
    layout = _SHARED_SCREENS.get(name)
    if layout is None:
        build = SHARED_SCREEN_BUILDERS.get(name)
        if build is None:
            return None
        layout = _SHARED_SCREENS[name] = build()
    return layout


def dark_layout():
    """What a screen with no GUI shows in Play: a GUI switched off (dark)."""
    from engine.gui_surface import new_layout
    layout = new_layout([16, 16])
    layout['enabled'] = False
    layout['cursor'] = False
    return layout
