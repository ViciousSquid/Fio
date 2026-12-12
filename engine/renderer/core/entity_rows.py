"""The entity rows a view draws, kept by change.

The brush half of a frame is derived from the RenderTable once and kept while
the table's versions stand (``TablesMixin._pass_memo``, the kept culls). This
is the entity half's twin. Which pass draws each entity row, which rows are in
range and in the frustum, which models fade, which models cast a shadow for a
light: each is worked out when what it is made from changes, and otherwise the
same read-only arrays are handed back -- so the passes after it (the model
plan, the instance streams, the sprite batch) know an unchanged set of rows by
identity and do nothing either.

What says an entity row changed is the EntityTable's own versions:

* ``class_version`` -- a row's ``class_bits`` or ``hidden``, or the row set;
* ``draw_version`` -- any column an entity pass draws from (it moves whenever
  ``class_version`` does).

A table without them (a stand-in) is derived from afresh every time, as
before. With ``engine.change_detection.ORACLE`` on, every kept value is
checked against a fresh derivation.

No OpenGL here.
"""

import weakref

import numpy as np

from engine import change_detection
from engine import entity_table as entity_projection
from engine.constants import PLAYER_HULL_SIZE
from engine.entity_models import editor_models_around

#: Entries kept at most: values (classes, visible rows) times views (main,
#: split-screen, portals, a probe) times the two render buffers, with room.
KEPT_LIMIT = 96

_NO_ROWS = np.empty(0, dtype=np.int32)
_NO_ROWS.flags.writeable = False

_HULL_HALF = tuple(size / 2.0 for size in PLAYER_HULL_SIZE)


def _same(kept, fresh):
    if isinstance(kept, np.ndarray) or isinstance(fresh, np.ndarray):
        return (isinstance(kept, np.ndarray) and isinstance(fresh, np.ndarray)
                and np.array_equal(kept, fresh))
    if isinstance(kept, tuple) and isinstance(fresh, tuple):
        return len(kept) == len(fresh) and all(map(_same, kept, fresh))
    return kept == fresh


def _settle(fresh, old):
    """*fresh* as a kept value: the array it replaces when that holds the
    same rows (whoever was handed it goes on knowing it by identity),
    otherwise *fresh* itself, read-only."""
    if not isinstance(fresh, np.ndarray):
        return fresh
    if (isinstance(old, np.ndarray) and old.dtype == fresh.dtype
            and change_detection.same_rows(old, fresh)):
        return old
    if fresh.flags.writeable:
        fresh.flags.writeable = False
    return fresh


def _prune(kept):
    for key in [k for k, entry in kept.items() if entry[0]() is None]:
        del kept[key]
    while len(kept) >= KEPT_LIMIT:
        del kept[next(iter(kept))]


class EntityRowsMixin:
    """What a view draws of the EntityTable, kept while the table stands."""

    #: Values handed back unchanged, and values derived (tests, tools).
    entity_keep_hits = 0
    entity_keep_misses = 0

    def _entity_kept(self, name, table, state, objects, build, per_view=True):
        """*build()*'s tuple for *table*, kept per *name* and (with
        *per_view*) view.

        Reused while *table* is the same table, *state* (plain values) is
        equal and every one of *objects* is the same object -- arrays the
        logic thread or another kept value hands out, never written in
        place. When it is built again, each array equal to the one it
        replaces keeps that array."""
        kept = self.__dict__.setdefault('_entity_kept_values', {})
        view = getattr(self, '_instance_view', None) if per_view else None
        key = (name, view, id(table))
        entry = kept.get(key)
        if entry is not None and entry[0]() is not table:
            entry = None                    # another table at that address
        if (entry is not None and entry[1] == state
                and len(entry[2]) == len(objects)
                and all(a is b for a, b in zip(entry[2], objects))):
            if change_detection.ORACLE and not _same(entry[3], tuple(build())):
                change_detection.missed(
                    "entity rows %r kept for a view differ from a fresh "
                    "derivation" % (name,))
            self.entity_keep_hits += 1
            return entry[3]
        self.entity_keep_misses += 1
        fresh = tuple(build())
        old = entry[3] if entry is not None and len(entry[3]) == len(fresh) else None
        value = tuple(_settle(item, old[i] if old is not None else None)
                      for i, item in enumerate(fresh))
        if entry is None and len(kept) >= KEPT_LIMIT:
            _prune(kept)
        kept[key] = (weakref.ref(table), state, tuple(objects), value)
        return value

    def _entity_known(self, name, table, rows):
        """*rows* as an array that can be told by identity: itself when it is
        read-only (published as a version), otherwise the read-only copy kept
        from last time when that holds the same values. The comparison is
        counted (``entity.rows``): a publisher that hands out sealed arrays
        costs none."""
        if isinstance(rows, np.ndarray) and not rows.flags.writeable:
            return rows
        rows = np.asarray(rows)
        kept = self.__dict__.setdefault('_entity_known_rows', {})
        key = (name, getattr(self, '_instance_view', None), id(table))
        entry = kept.get(key)
        started = change_detection.now()
        same = (entry is not None and entry[0]() is table
                and entry[1].dtype == rows.dtype
                and change_detection.same_rows(entry[1], rows))
        change_detection.DETECT.add('entity.rows', len(rows),
                                    change_detection.now() - started)
        if same:
            return entry[1]
        copy = np.array(rows, copy=True)
        copy.flags.writeable = False
        if entry is None and len(kept) >= KEPT_LIMIT:
            _prune(kept)
        kept[key] = (weakref.ref(table), copy)
        return copy

    def _entity_hidden_known(self, table, hidden):
        """What stands for *hidden* in a kept value's inputs: None when it is
        the table's own column (its ``class_version`` then says when a value
        changed), otherwise an array told by identity."""
        if hidden is None:
            return None
        own = getattr(table, 'hidden', None)
        if hidden is own or getattr(hidden, 'base', None) is own:
            return None
        return self._entity_known('hidden', table, hidden)

    # -- which pass draws each row ---------------------------------------------

    def _entity_classes(self, table, thing_slots, hidden, play_mode, show_sprites):
        """``(models, sprites, effects, path_nodes, portals)``: the rows of
        *thing_slots* (those this view publishes as drawn) by the pass that
        draws them. Derived when a row's class or ``hidden`` changes, the row
        set does, or the view's rows do."""
        def build():
            models, sprites = entity_projection.classify_slots(
                table, thing_slots, hidden, play_mode, show_sprites)
            drawn = np.zeros(table.count, dtype=bool)
            drawn[thing_slots] = True

            def drawn_rows(slots):
                return slots[drawn[slots]]
            return (models, sprites, drawn_rows(table.effect_slots),
                    drawn_rows(table.path_node_slots),
                    drawn_rows(table.portal_slots))

        version = getattr(table, 'class_version', None)
        if version is None:
            return build()
        state = (table.generation, version, table.count,
                 bool(play_mode), bool(show_sprites))
        objects = (self._entity_known('things', table, thing_slots),
                   self._entity_hidden_known(table, hidden))
        return self._entity_kept('classes', table, state, objects, build)

    # -- which of them this camera draws ---------------------------------------

    def _entity_visible(self, table, classes, camera, limit_sq, planes, fade=True):
        """``(models, sprites, effects, opaque models, editor models, fading
        models, candidates, culled)`` for one camera.

        *classes* is :meth:`_entity_classes`' value. *camera* is ``(x, y, z)``
        or None; *limit_sq* the squared view distance, or None for no
        distance cull; *planes* the frustum. *fade* is False in a look that
        has no alpha: every model is then opaque. Derived when the camera,
        the classes or a drawn column of any row changes."""
        def build():
            models, sprites, effects = classes[0], classes[1], classes[2]
            if limit_sq is not None and camera is not None:
                cx, cz = camera[0], camera[2]
                models = self._distance_cull_thing_slots(table, models, cx, cz, limit_sq)
                sprites = self._distance_cull_thing_slots(table, sprites, cx, cz, limit_sq)
                if len(effects):
                    effects = self._distance_cull_thing_slots(
                        table, effects, cx, cz, limit_sq)
            # Frustum, against this view's own camera. The logic thread
            # publishes every entity row, because lights, portals and effects
            # need them all; the sprite and model passes only need what this
            # camera can see.
            candidates = len(sprites) + len(models)
            sprites = self._cull_entity_rows(table, sprites, planes)
            models = self._cull_entity_rows(table, models, planes, models=True)
            culled = candidates - (len(sprites) + len(models))
            opaque = editor = fading = _NO_ROWS
            if len(models):
                fading_mask = table.render_alpha[models] < 1.0
                if not fade:
                    fading_mask[:] = False
                opaque = models[~fading_mask]
                fading = models[fading_mask]
                # The private spawn sign has clear acrylic: drawn after the
                # other opaque models, so they are visible through its panel.
                editor_mask = (table.class_bits[opaque]
                               & entity_projection.ENT_EDITOR_MODEL) != 0
                editor = opaque[editor_mask]
                opaque = opaque[~editor_mask]
                if len(editor) and camera is not None:
                    # Not from inside: the camera loads at the spawn, and the
                    # sign's panels would cover the whole view.
                    inside = editor_models_around(
                        table.pos[editor], camera, list(_HULL_HALF))
                    editor = editor[~inside]
            return (models, sprites, effects, opaque, editor, fading,
                    candidates, culled)

        version = getattr(table, 'draw_version', None)
        if version is None or getattr(table, 'class_version', None) is None:
            return build()
        radii = None
        if len(classes[0]):
            # A model whose mesh is not loaded yet is never culled; when it
            # loads, its radius is known and the answer may change.
            # Resolving a radius loads the mesh, so while any is unresolved
            # the distance cull is asked first: a map whose models are all
            # out of range must not load them to learn radii nothing uses.
            recipes = table.model_recipes()
            unresolved = (recipes is not self._model_radius_recipes_seen
                          or bool(self._model_radius_pending)
                          or len(self._model_radius_by_recipe) < len(recipes))
            if (unresolved and limit_sq is not None and camera is not None
                    and not len(self._distance_cull_thing_slots(
                        table, classes[0], camera[0], camera[2], limit_sq))):
                radii = ('none in range',)
            else:
                radii = self._model_recipe_radii(table)
                radii = (id(radii), len(radii), self._model_radius_pending)
        state = (table.generation, version, camera, limit_sq, planes,
                 bool(fade), radii)
        return self._entity_kept('visible', table, state, (classes,), build)

    # -- shadow-casting models --------------------------------------------------

    def _kept_shadow_models(self, table, hidden):
        """:meth:`_dense_shadow_model_slots`, kept while the rows' classes and
        ``hidden`` stand; the same read-only array, so a light's memo knows
        its candidates by identity."""
        def build():
            return (self._dense_shadow_model_slots(table, hidden),)

        version = getattr(table, 'class_version', None)
        if table is None or version is None:
            return build()[0]
        state = (table.generation, version, table.count)
        objects = (self._entity_hidden_known(table, hidden),)
        return self._entity_kept('shadow models', table, state, objects, build,
                                 per_view=False)[0]

    def _kept_shadow_models_in_reach(self, key, table, model_slots,
                                     lx, ly, lz, reach):
        """:meth:`_collect_dense_shadow_models` for one light (*key*: its
        shadow slot), kept while the light, its candidates and the rows'
        drawn columns stand. The signature handed back is then the same
        object, and comparing it with the cube-map's is an identity test,
        not a comparison of every model's bytes."""
        def build():
            return self._collect_dense_shadow_models(
                table, model_slots, lx, ly, lz, reach)

        version = getattr(table, 'draw_version', None)
        if version is None or not isinstance(model_slots, np.ndarray) \
                or model_slots.flags.writeable:
            return build()
        state = (table.generation, version, lx, ly, lz, reach)
        value = self._entity_kept(('shadow reach', key), table, state,
                                  (model_slots,), build, per_view=False)
        # The other buffer's table's signature, when it is the same: the two
        # tables taking turns then hand the cube-map cache one object.
        sig = value[1]
        if sig:
            last = self.__dict__.setdefault('_shadow_model_sigs', {})
            other = last.get(key)
            if other is not None and other is not sig and other == sig:
                sig = other
                kept = self._entity_kept_values
                kept_key = (('shadow reach', key), None, id(table))
                entry = kept[kept_key]
                value = (value[0], sig)
                kept[kept_key] = entry[:3] + (value,)
            last[key] = sig
        return value
