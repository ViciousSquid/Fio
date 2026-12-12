"""Projected decals as a dense table (no GL): blood and placed decals.

A decal is a box in the world. The renderer draws the box and, for every
pixel it covers, takes the surface already drawn there (from the depth
buffer), expresses that point in the box's own space and paints the decal's
texture where the point lies inside -- so one decal wraps over a wall, the
floor under it and the corner between them, whatever the geometry is (see
``decal.vert``/``decal.frag`` in engine/shaders.py and
engine/renderer/forward/decals.py).

:class:`DecalTable` is the logic side: a fixed ring of rows, the oldest
overwritten first, each a box (a model matrix taking the unit cube to the
world), what it landed on (a wall or a floor: the two take different
images), a texture variant, whether it is mirrored and the time it was made. The logic thread adds
rows when something bleeds; each frame :meth:`frame` hands the renderer three
arrays, the boxes, their ``(variant, opacity, kind, flags)`` and the boxes'
inverses (worked out once, when a row is made, rather than for every vertex
of every frame), faded out over the last part of a decal's life as bullet
marks are.

Placed decals -- the editor's ``Decal`` entities -- are rows of the same
table: the same box, image layer, kind and mirroring, published in the same
two arrays and painted by the same pass. They differ only in living until
the entity changes rather than fading, and in naming their image: ``IMAGE``
rows paint one (``engine.decal_textures`` gives its layer), ``WET`` rows use
it as a mask of where the surface is wet (an image with "wet" or
"puddle" in its name). A decal with ``text`` paints a layer of its own --
its image with the words drawn on (``engine.decal_text``); the table sets
the image list's text layers (``decal_textures.use_texts``) whenever the
decals change, so new words -- edited, or set by an IO input -- get theirs.

:meth:`DecalTable.place` keeps them in step with the entities, and -- as
every table in Fio -- rebuilds only what changed. It is told what changed
rather than looking: a decal moved by assigning ``pos`` is in the change
journal (``engine.change_journal``), as is one the Decal tool selects or
edits (it calls ``touch``); a decal added, removed or edited by an undoable
editor gesture moves the world revision. A tick where neither happened
costs a few integer compares, whatever the number of decals; a tick where
one decal moved remakes that one row.
"""

from __future__ import annotations

import math
import os
import weakref

import numpy as np

from engine.change_journal import JOURNAL, OVERFLOW

#: Most decals alive at once; a new one replaces the oldest.
CAPACITY = 128


#: What a decal is. Blood: what it landed on, its texture picked from that
#: kind's images. IMAGE: a placed decal painting one image. WET: a placed
#: decal whose image is a mask of where the surface is wet.
WALL, FLOOR, IMAGE, WET = 0, 1, 2, 3

#: The ``Decal`` entity properties a placed row is made from.
PLACED_KEYS = ('texture', 'width', 'height', 'depth', 'yaw',
               'pitch', 'roll', 'mirrored', 'opacity', 'hidden', 'text', 'font',
               'text_colour', 'text_scale', 'text_offset_x', 'text_offset_y', 'tint',
               'emissive')

#: Where a decal's tint rides: the bottom row of its box's inverse, which is
#: (0, 0, 0, 1) for every box and which nothing reads -- the shader takes a
#: point into the box with the other three rows. It holds ``tint - 1``, so
#: an untinted decal's inverse is exactly its inverse, and a tint costs no
#: instance data, no attribute and nothing in either renderer.
TINT_SLOTS = (3, 7, 11)


def tint_of(value):
    """A decal's ``tint`` as ``(r, g, b)`` in 0..1; white for none or one
    that makes no sense. Takes three numbers (0..1, or 0..255), the same as
    text (``"255 128 0"``, commas or spaces), or ``#rrggbb``."""
    white = (1.0, 1.0, 1.0)
    if value is None or value == '':
        return white
    if isinstance(value, str):
        text = value.strip()
        if text.startswith('#'):
            try:
                number = int(text[1:], 16)
            except ValueError:
                return white
            if len(text) != 7:
                return white
            return ((number >> 16 & 255) / 255.0, (number >> 8 & 255) / 255.0,
                    (number & 255) / 255.0)
        value = text.replace(',', ' ').split()
    try:
        rgb = [float(v) for v in value][:3]
    except (TypeError, ValueError):
        return white
    if len(rgb) != 3 or not all(math.isfinite(v) for v in rgb):
        return white
    if any(v > 1.0 for v in rgb):
        rgb = [v / 255.0 for v in rgb]
    return tuple(min(max(v, 0.0), 1.0) for v in rgb)


#: A placed row's flag for an emissive decal (``params[3]``, with 1 mirrored,
#: 2 selected and 4 white words).
EMISSIVE_FLAG = 8.0


def is_emissive(props):
    """Whether a ``Decal``'s properties say it glows."""
    value = props.get('emissive', False)
    if isinstance(value, str):
        return value.strip().lower() in ('1', 'true', 'yes', 'on')
    return bool(value)


def placed_row(pos, props, layer):
    """``(model (16,), params (4,))`` of a placed decal at *pos* with
    *props*, painting image *layer*; None when it has no size. Its inverse
    is :func:`box_inverse` of the model."""
    width = _number(props.get('width'), 128.0)
    height = _number(props.get('height'), width)
    depth = _number(props.get('depth'), 32.0)
    if width <= 0.0 or height <= 0.0 or depth <= 0.0:
        return None
    yaw = math.radians(_number(props.get('yaw'), 0.0))
    pitch = math.radians(_number(props.get('pitch'), -90.0))
    # Yaw 0 throws along +X, 90 along -Z (as an entity's angle faces);
    # pitch -90 throws straight down, onto the floor.
    forward = (math.cos(pitch) * math.cos(yaw), math.sin(pitch),
               -math.cos(pitch) * math.sin(yaw))
    model = box_matrix(tuple(float(v) for v in pos), forward, width, depth,
                       math.radians(_number(props.get('roll'), 0.0)), height)
    from engine.decal_textures import is_wet_image
    # Wet or Image by the image's name (wet / puddle): nothing else says so.
    kind = WET if is_wet_image(props.get('texture')) else IMAGE
    opacity = min(max(_number(props.get('opacity'), 1.0), 0.0), 1.0)
    from engine.decal_text import entry, text_colour
    # Flags: 1 mirrored, 4 white words (decal.frag lets them lighten),
    # 8 emissive (painted in its own colours, unlit; never a wet patch).
    flags = 1.0 if props.get('mirrored') else 0.0
    if text_colour(props.get('text_colour')) == 'White' and entry(props) is not None:
        flags += 4.0
    if kind == IMAGE and is_emissive(props):
        flags += EMISSIVE_FLAG
    params = np.array((float(layer), opacity, float(kind), flags), dtype=np.float32)
    return model, params


def _number(value, default):
    try:
        number = float(value)
    except (TypeError, ValueError):
        return default
    return number if math.isfinite(number) else default


def box_matrix(centre, forward, width, depth, roll=0.0, height=None):
    """The column-major 4x4 (as 16 float32) taking the unit cube
    (-0.5..0.5) to a decal box: *width* across, *height* up (*width* if
    not given), *depth* along
    *forward* -- the direction the decal is projected in, into the surface
    -- turned by *roll* radians about it. With a level *forward* the box's
    up is the world's, so a texture's top is up on a wall."""
    # Plain floats: numpy's cross and norm on 3-vectors cost more than the
    # arithmetic, and a level's decals are all made at once when it loads.
    fx, fy, fz = (float(v) for v in forward)
    length = max(math.sqrt(fx * fx + fy * fy + fz * fz), 1e-9)
    fx, fy, fz = fx / length, fy / length, fz / length
    # right = ref x f, with ref the world's side for a near-vertical throw,
    # else its up.
    if abs(fy) > 0.9:
        rx, ry, rz = 0.0, -fz, fy                       # (1, 0, 0) x f
    else:
        rx, ry, rz = fz, 0.0, -fx                       # (0, 1, 0) x f
    length = max(math.sqrt(rx * rx + ry * ry + rz * rz), 1e-9)
    rx, ry, rz = rx / length, ry / length, rz / length
    ux, uy, uz = fy * rz - fz * ry, fz * rx - fx * rz, fx * ry - fy * rx   # f x right
    if roll:
        c, s = math.cos(roll), math.sin(roll)
        (rx, ry, rz), (ux, uy, uz) = ((rx * c + ux * s, ry * c + uy * s, rz * c + uz * s),
                                      (ux * c - rx * s, uy * c - ry * s, uz * c - rz * s))
    h = width if height is None else height
    cx, cy, cz = (float(v) for v in centre)
    return np.array((rx * width, ry * width, rz * width, 0.0,
                     ux * h, uy * h, uz * h, 0.0,
                     fx * depth, fy * depth, fz * depth, 0.0,
                     cx, cy, cz, 1.0), dtype=np.float32)       # column-major


def box_inverse(model):
    """The inverse of column-major *model* (16 or (n, 16) floats), the same
    layout: what takes a world point into the box's own unit cube. The
    decal shader reads it per instance instead of inverting the box for
    every vertex."""
    m = np.asarray(model, dtype=np.float64).reshape(-1, 4, 4)
    # Column-major as rows is the transpose; inv(M^T) = inv(M)^T, so the
    # rows of the result are the inverse's columns again.
    inv = np.linalg.inv(m).reshape(-1, 16).astype(np.float32)
    return inv[0] if np.ndim(model) == 1 else inv


def _is_decal(thing):
    props = getattr(thing, 'properties', None)
    return props is not None and props.get('type') == 'decal'


class DecalTable:
    """A ring of decal rows; see the module docstring."""

    __slots__ = ('model', 'inverse', 'variant', 'kind', 'flip', 'born', '_next',
                 'count', 'version', 'placed_model', 'placed_inverse',
                 'placed_params', '_entries', '_stamp', '_layout', '_missing',
                 'rows_made', '_frame_kept', '__weakref__')

    def __init__(self, capacity: int = CAPACITY):
        self.model = np.zeros((capacity, 16), dtype=np.float32)
        self.inverse = np.zeros((capacity, 16), dtype=np.float32)
        self.variant = np.zeros(capacity, dtype=np.float32)
        #: WALL or FLOOR, and whether the texture is mirrored.
        self.kind = np.zeros(capacity, dtype=np.float32)
        self.flip = np.zeros(capacity, dtype=np.float32)
        #: perf_counter time each row was made; -inf where there is none.
        self.born = np.full(capacity, -np.inf, dtype=np.float64)
        self._next = 0
        #: Rows ever added (tests, Debug Tables).
        self.count = 0
        self.version = 0
        #: Placed decals' rows, in the level's order: they do not fade;
        #: :meth:`place` sets them.
        self.placed_model = np.zeros((0, 16), dtype=np.float32)
        self.placed_inverse = np.zeros((0, 16), dtype=np.float32)
        self.placed_params = np.zeros((0, 4), dtype=np.float32)
        #: id(decal) -> [weakref(decal), key, row or -1 when it is not drawn].
        self._entries = {}
        #: What the placed rows were last reconciled against; see place().
        self._stamp = None
        #: decal_textures.layout() the rows' layers were found in.
        self._layout = None
        self._missing = set()
        #: Placed rows made (not reused) since the table was built: what
        #: tests and the benchmark read to see only changed rows remade.
        self.rows_made = 0
        #: ``(version, lifetime, fade, good until, frame)``: what
        #: :meth:`frame` last gave, and the time at which it stops being true.
        self._frame_kept = None
        JOURNAL.subscribe(self)

    @property
    def capacity(self) -> int:
        return len(self.born)

    def add(self, centre, forward, width, depth, variant, now, roll=0.0,
            height=None, kind=WALL, flip=False) -> int:
        """Add a decal box; returns its row."""
        row = self._next
        model = box_matrix(centre, forward, width, depth, roll, height)
        self.model[row] = model
        self.inverse[row] = box_inverse(model)
        self.variant[row] = float(int(variant))
        self.kind[row] = float(kind)
        self.flip[row] = 1.0 if flip else 0.0
        self.born[row] = now
        self._next = (row + 1) % self.capacity
        self.count += 1
        self.version += 1
        return row

    # -- placed decals ---------------------------------------------------------

    def place(self, things, show_selection=True, epoch=None):
        """Make the placed rows match the ``Decal`` entities in *things*;
        True when a row changed.

        With *show_selection* (the editor, not play), a decal the Decal tool
        has selected is drawn tinted: its flags value (params[3], 1 for
        mirrored) gains 2.

        *epoch* is the editor's world revision. While it, the list of
        things, its length, the image list and *show_selection* stay as
        they were, only the decals in the change journal are looked at, and
        only those whose row would differ are remade -- in place. Anything
        else (a load, an undo, a decal added or removed, a property edited,
        or no *epoch* given) reconciles: one walk over *things* that reuses
        the row of every decal whose key is unchanged and remakes the rest.
        A decal naming an image that is not in ``textures/decals`` is left
        out, and said once.
        """
        from engine import decal_text, decal_textures
        # Drained first: a change made while this runs is seen next tick.
        pending = JOURNAL.drain(self)
        version, _names = decal_textures.images()
        show = bool(show_selection)
        stamp = (epoch, id(things), len(things), version, show)
        if epoch is None or pending is OVERFLOW or stamp != self._stamp:
            return self._reconcile(things, show, epoch)
        if not pending:
            return False
        entries = self._entries
        # Whichever is smaller: a battle journals every monster each tick.
        if len(pending) < len(entries):
            touched = [entries[oid] for oid in pending if oid in entries]
        else:
            touched = [entry for oid, entry in entries.items() if oid in pending]
        changed = False
        for entry in touched:
            thing = entry[0]()
            if thing is None:
                # The entity left the world and its last owner released it.
                # Reconcile membership before applying this sparse update.
                return self._reconcile(things, show, epoch)
            key = self._key(thing, show)
            if key == entry[1]:
                continue
            text = decal_text.entry(thing.properties)
            if text is not None and text not in _names:
                # New words (edited, or an IO input): their layer is made
                # by a reconcile, which sets the list's text layers.
                return self._reconcile(things, show, epoch)
            row = self._row(thing, key, _names)
            if (row is None) != (entry[2] < 0):
                # Drawn now and not before, or the other way: the rows'
                # count changes, which only a reconcile does.
                return self._reconcile(things, show, epoch)
            entry[1] = key
            if row is not None:
                i = entry[2]
                self.placed_model[i], tint, self.placed_params[i] = row
                self.placed_inverse[i] = box_inverse(row[0])
                self.placed_inverse[i, TINT_SLOTS] = tint
            changed = True
        if changed:
            self.version += 1
        return changed

    @staticmethod
    def _key(thing, show):
        """What a placed row is made from."""
        props = thing.properties
        # A list (the tint) by value: one changed in place is a change.
        return (tuple(thing.pos),
                tuple([tuple(v) if type(v) is list else v
                       for v in map(props.get, PLACED_KEYS)]),
                show and bool(getattr(thing, 'editor_selected', False)))

    def _row(self, thing, key, names):
        """``(model, tint - 1, params)`` for *thing*, or None when it is not
        drawn (hidden, no size, or an image the list does not have)."""
        from engine import decal_textures
        from engine import decal_text
        props = thing.properties
        if props.get('hidden'):
            return None
        text = decal_text.entry(props)
        if text is not None:
            # A sign: its own layer -- its image (if any) with the words on.
            layer = names.index(text) if text in names else -1
        else:
            layer = decal_textures.layer_of(props.get('texture'), names)
        if layer < 0:
            return None
        row = placed_row(thing.pos, props, layer)
        if row is None:
            return None
        self.rows_made += 1
        model, params = row
        if key[2]:
            params[3] += 2.0
        r, g, b = tint_of(props.get('tint'))
        # The inverse: by the caller, batched; the tint goes in its spare row.
        return model, (r - 1.0, g - 1.0, b - 1.0), params

    def _reconcile(self, things, show, epoch):
        """The rows for every decal in *things*, reusing unchanged ones."""
        from engine import decal_text, decal_textures
        version, names = decal_textures.images()
        decals = [t for t in list(things) if _is_decal(t)]
        if any(decal_textures.layer_of(t.properties.get('texture'), names) < 0
               for t in decals if t.properties.get('texture')):
            version, names = decal_textures.refresh()       # an image was added?
        # Every sign's words are a layer -- hidden ones too, so Show (an IO
        # input) draws nothing new mid-game.
        texts = [decal_text.entry(t.properties) for t in decals]
        version, names = decal_textures.use_texts(e for e in texts if e is not None)
        old = self._entries
        layout = decal_textures.layout()
        if layout != self._layout:
            old = {}            # the layers moved: every row names a new one
        entries, sources, made = {}, [], []
        for thing in decals:
            oid = id(thing)
            key = self._key(thing, show)
            entry = old.get(oid)
            if entry is not None and entry[0]() is thing and entry[1] == key:
                if entry[2] >= 0:
                    entries[oid] = [entry[0], key, len(sources)]
                    sources.append(entry[2])
                else:
                    entries[oid] = entry
                continue
            row = self._row(thing, key, names)
            if row is None:
                entries[oid] = [weakref.ref(thing), key, -1]
                self._say_missing(thing, names)
                continue
            entries[oid] = [weakref.ref(thing), key, len(sources)]
            sources.append(-1)
            made.append((len(sources) - 1, row))
        sources = np.asarray(sources, dtype=np.intp)
        changed = bool(made) or not np.array_equal(
            sources, np.arange(len(self.placed_model)))
        if changed:
            reused = sources >= 0
            model = np.empty((len(sources), 16), dtype=np.float32)
            inverse = np.empty((len(sources), 16), dtype=np.float32)
            params = np.empty((len(sources), 4), dtype=np.float32)
            if reused.any():
                model[reused] = self.placed_model[sources[reused]]
                inverse[reused] = self.placed_inverse[sources[reused]]
                params[reused] = self.placed_params[sources[reused]]
            if made:
                at = np.fromiter((i for i, _row in made), dtype=np.intp, count=len(made))
                model[at] = np.stack([row[0] for _i, row in made])
                params[at] = np.stack([row[2] for _i, row in made])
                made_inverse = box_inverse(model[at])          # one batched inverse
                made_inverse[:, TINT_SLOTS] = [row[1] for _i, row in made]
                inverse[at] = made_inverse
            self.placed_model, self.placed_inverse, self.placed_params = (
                model, inverse, params)
            self.version += 1
        self._entries = entries
        self._stamp = (epoch, id(things), len(things), version, show)
        self._layout = layout
        return changed

    def release_placed(self):
        """Drop map-entity references; the next place() rebuilds the editor rows.

        The table outlives play sessions, but the placed Decal entities belong
        to the map that was active when they were reconciled. Keeping those
        entities here would retain the previous session/map after Stop.
        """
        self._entries.clear()
        self._stamp = None
        self.placed_model = np.zeros((0, 16), dtype=np.float32)
        self.placed_inverse = np.zeros((0, 16), dtype=np.float32)
        self.placed_params = np.zeros((0, 4), dtype=np.float32)
        self.version += 1

    def _say_missing(self, thing, names):
        from engine import decal_textures
        props = thing.properties
        if props.get('hidden') or decal_textures.layer_of(props.get('texture'), names) >= 0:
            return
        name = str(props.get('texture') or '')
        if name not in self._missing:
            self._missing.add(name)
            if name:
                from engine.missing_files import report_missing
                report_missing(os.path.join(decal_textures.DECAL_FOLDER,
                                            os.path.basename(name.replace('\\', '/'))),
                               'decal image', f"decal '{props.get('name', 'decal')}'")

    # -- blood, and the frame ----------------------------------------------------

    def clear(self):
        """Forget the blood; placed decals belong to the level and stay."""
        self.born[:] = -np.inf
        self._next = 0
        self.version += 1

    def live(self, now, lifetime) -> np.ndarray:
        """The rows still alive at *now*, oldest first."""
        rows = np.flatnonzero(now - self.born < lifetime)
        return rows[np.argsort(self.born[rows], kind='stable')]

    def frame(self, now, lifetime, fade):
        """``(models (n, 16), params (n, 4), inverses (n, 16))`` float32 for
        the renderer, or None when nothing is alive. ``params`` is
        ``(variant, opacity, kind, flags)``; opacity falls to 0 over the
        last *fade* seconds of *lifetime*. ``inverses`` are the boxes'
        (:func:`box_inverse`), a placed decal's ``tint - 1`` in the bottom
        row (:data:`TINT_SLOTS`).
        Copies: the logic thread goes on writing the table.

        The same read-only arrays are handed back while they are still what
        this would give: no row added, placed or removed (:attr:`version`),
        and the clock short of the moment the oldest live row starts to
        fade. Until then nothing here is looked at, and a renderer knows an
        unchanged set of decals by identity."""
        kept = self._frame_kept
        if (kept is not None and kept[0] == self.version and kept[1] == lifetime
                and kept[2] == fade and now < kept[3]):
            return kept[4]
        rows = self.live(now, lifetime)
        placed = len(self.placed_model)
        # The frame stands until a live row starts fading (its opacity then
        # moves every frame, and it leaves when that reaches 0).
        good_until = (float(self.born[rows].min()) + lifetime - fade
                      if len(rows) else np.inf)
        if not len(rows) and not placed:
            frame = None
        else:
            params = np.zeros((len(rows), 4), dtype=np.float32)
            params[:, 0] = self.variant[rows]
            age = now - self.born[rows]
            params[:, 1] = np.clip((lifetime - age) / max(fade, 1e-6), 0.0, 1.0)
            params[:, 2] = self.kind[rows]
            params[:, 3] = self.flip[rows]
            if not placed:
                frame = (self.model[rows].copy(), params, self.inverse[rows].copy())
            else:
                # Placed decals first: blood lands on top of them.
                frame = (np.concatenate((self.placed_model, self.model[rows])),
                         np.concatenate((self.placed_params, params)),
                         np.concatenate((self.placed_inverse, self.inverse[rows])))
            for array in frame:
                array.flags.writeable = False
        self._frame_kept = (self.version, lifetime, fade, good_until, frame)
        return frame
