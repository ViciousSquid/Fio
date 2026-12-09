"""Editing a model's collision as brushes.

**Edit** (a model's Collision tab) puts the Prop's collision into the scene
as clip brushes (:func:`engine.collision_file.piece_brush`), one per convex
piece: the pieces of the model's collision file, else the generated ones
(even ones Play would not use), else one box around the model. They are
ordinary brushes: every brush tool -- move, resize, the gizmo, Vertex mode,
adding and removing vertices, cloning, deleting -- edits them, with the
usual undo and redo. While any are in the scene, Play collides with them
instead of the Prop (engine.logic_collision).

**Save** takes them back into the model's space and writes the model's
collision file, then takes them out of the scene. **Discard** takes them
out and writes nothing. Each is one undo step, like Edit.
"""

from __future__ import annotations

import uuid

import numpy as np

from engine import collision_file as cf


def collision_runtime(editor):
    """The editor's :class:`engine.logic_collision.LogicCollision`, or None."""
    view = getattr(editor, 'view_3d', None)
    logic = getattr(view, 'logic_thread', None)
    return getattr(logic, 'collision_runtime', None)


def _locked(editor):
    view = getattr(editor, 'view_3d', None)
    logic = getattr(view, 'logic_thread', None)
    lock = getattr(logic, '_tick_lock', None)
    if lock is None:
        import contextlib
        return contextlib.nullcontext()
    return lock


def collision_status(editor, thing):
    """``(source, candidate)`` of *thing*'s simplified collision, as
    ``LogicCollision.simple_collision`` gives them: source 'file',
    'generated', 'unusable' or 'none'."""
    runtime = collision_runtime(editor)
    model_path = thing.properties.get('model_path')
    if runtime is None or not model_path:
        return 'none', None
    with _locked(editor):
        _mesh, source, candidate = runtime.simple_collision(model_path)
    return source, candidate


def describe(editor, thing):
    """One line for the Collision tab: where a Simplified Prop's collision
    comes from."""
    if editing_pieces(editor, thing):
        count = len(editing_pieces(editor, thing))
        return f"Editing: {count} piece(s) in the scene. Save or Discard when done."
    source, candidate = collision_status(editor, thing)
    pieces = len(candidate.pieces or ()) if candidate is not None else 0
    if source == 'file':
        return f"From its collision file: {pieces} piece(s)."
    if source == 'generated':
        return f"Generated: {pieces} box(es)."
    if source == 'unusable':
        return (f"Generated {pieces} box(es), but they would bury a floor or "
                "step: it collides as its model's own shape until edited.")
    return "No simpler shape: it collides as its model's own shape."


def editing_pieces(editor, thing):
    """The brushes in the scene that are pieces of *thing*'s collision."""
    if not cf.prop_id(thing):
        return []
    return [b for b in editor.state.brushes if cf.is_piece(b, thing)]


def owner_of(editor, brush):
    """The Prop whose collision *brush* is a piece of, or None."""
    key = brush.get(cf.PIECE_KEY) if isinstance(brush, dict) else None
    if not key:
        return None
    for thing in editor.state.things:
        if str(getattr(thing, 'properties', {}).get('id') or '') == key:
            return thing
    return None


def _start_pieces(editor, thing):
    """Model-space pieces Edit starts from."""
    _source, candidate = collision_status(editor, thing)
    if candidate is not None and candidate.pieces:
        return [np.asarray(p, dtype=np.float64) for p in candidate.pieces]
    runtime = collision_runtime(editor)
    if runtime is None:
        return []
    with _locked(editor):
        model = runtime._model_file_mesh(thing.properties.get('model_path'))
    if model is None or not len(model[0]):
        return []
    lo, hi = np.min(model[0], axis=0), np.max(model[0], axis=0)
    return [np.array([[hi[0] if b & 4 else lo[0], hi[1] if b & 2 else lo[1],
                       hi[2] if b & 1 else lo[2]] for b in range(8)])]


def start(editor, thing):
    """Edit: *thing*'s collision into the scene as selected clip brushes.
    Returns the brushes (none when there is nothing to edit)."""
    if not thing.properties.get('model_path'):
        editor.show_toast("Only a Prop showing a model has collision to edit",
                          is_error=True)
        return []
    existing = editing_pieces(editor, thing)
    if existing:
        editor.set_selected_objects(existing)
        editor.update_views()
        return existing
    pieces = _start_pieces(editor, thing)
    if not pieces:
        editor.show_toast("This model has no shape to make collision from",
                          is_error=True)
        return []
    editor.save_state()
    props = thing.properties
    if not props.get('id'):
        props['id'] = str(uuid.uuid4())
    # The pieces collide in the Prop's place only while it is Simplified.
    props['collision_shape'] = 'simple'
    props['no_collision'] = False
    label = props.get('name') or getattr(thing, 'name', '') or 'model'
    brushes = []
    for number, piece in enumerate(pieces, 1):
        brush = cf.piece_brush(cf.to_world(piece, thing), thing,
                               name=f"{label} collision {number}")
        if brush is not None:
            brushes.append(brush)
    if not brushes:
        editor.state.discard_last_checkpoint()
        editor.show_toast("This model's collision could not be made into brushes",
                          is_error=True)
        return []
    editor.state.mark_world_changed((thing,))
    editor._add_brushes(brushes)
    editor.show_toast(
        f"Editing collision: {len(brushes)} piece(s). Edit them like any brush; "
        "Save or Discard on the model's Collision tab.", level='info')
    return brushes


def _remove(editor, brushes, select):
    keep = {id(b) for b in brushes}
    editor.state.brushes[:] = [b for b in editor.state.brushes if id(b) not in keep]
    editor.state.mark_world_changed()
    editor.set_selected_objects([select] if select is not None else [])
    editor.components.invalidate()
    editor.mark_as_modified()
    editor.scene_hierarchy.refresh_list()
    editor.update_views()


def save(editor, thing):
    """Save: the pieces into the model's collision file, then out of the
    scene. Returns the file's path, or None."""
    brushes = editing_pieces(editor, thing)
    if not brushes:
        editor.show_toast("No collision is being edited for this model",
                          is_error=True)
        return None
    pieces = cf.brushes_to_pieces(brushes, thing)
    if not pieces:
        editor.show_toast("The collision pieces enclose nothing: not saved",
                          is_error=True)
        return None
    model_path = thing.properties.get('model_path')
    try:
        path = cf.save_pieces(model_path, pieces)
    except OSError as exc:
        editor.show_toast(f"Could not save the collision file: {exc}", is_error=True)
        return None
    editor.save_state()
    _remove(editor, brushes, thing)
    editor.show_toast(f"Saved collision ({len(pieces)} piece(s)): {path}",
                      level='success')
    return path


def discard(editor, thing):
    """Discard: the pieces out of the scene, nothing written."""
    brushes = editing_pieces(editor, thing)
    if not brushes:
        return False
    editor.save_state()
    _remove(editor, brushes, thing)
    editor.show_toast("Collision edit discarded", level='info')
    return True
