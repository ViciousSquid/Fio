"""Picking in the 3D view, delegated from QtGameView.

Rays from the mouse, the object, brush face or axis under it in the editor,
and the play-mode actor pick (arming it, the hover, the click, its hint).
"""

import atexit
from engine.asset_archives import asset_exists, asset_listdir
from engine.asset_qt import add_application_font, load_pixmap
import contextlib
import io
import time
import zipfile
import weakref
import os
import sys
import math
from collections import deque
import numpy as np
import ctypes
from typing import Optional
from PyQt5 import sip
from PyQt5.QtWidgets import QOpenGLWidget, QApplication, QLineEdit
from PyQt5.QtCore import Qt, QTimer, QPoint, QRect, QEvent, QThread, pyqtSignal
from PyQt5.QtGui import QOpenGLContext, QPainter, QColor, QFont, QCursor, QPen, QBrush, QKeySequence, QPixmap, QSurfaceFormat, QFontMetrics, QImage, QLinearGradient, QFontDatabase
import OpenGL.GL as gl
from OpenGL.GL.shaders import compileProgram, compileShader
import glm
from engine.camera import Camera
from editor.things import (
    Thing, Light, PlayerStart, Monster, Prop, Speaker,
    LogicGate, LogicRelay, LogicTimer, LevelChanger, Portal
)
from engine.sdl_runtime import init_input as init_sdl_input
from engine.player import Player
from engine.renderer import DEFAULT_RENDERER, available_renderers, create_renderer
from editor.selection_overlay import describe_selection
_HUD_FONT_FILES = {
    1: "Rushfordclean-rgz89.otf",
    2: "O.K.Retro.otf",
    3: "HornetDisplay-Regular.ttf",
    4: "LCDAT&TPhoneTimeDate.ttf",
}
_HUD_FONT_FALLBACKS = {
    1: "Rushford Clean",
    2: "O.K. Retro",
    3: "HornetDisplay",
    4: "LCD AT&T Phone Time/Date",
}
from engine import patch_geometry
from engine import brush_geometry, brush_placement
from editor import component_edit
from engine.threaded_game_state import ThreadedGameState, RenderState
from engine.view_distance import ViewDistance
from engine.glasses import (
    DEFAULT_GLASSES, DEFAULT_SPRITE_KEY, GLASSES_STYLES, GLASSES_SUBFOLDER,
    glasses_sprite_key, normalize_glasses,
)
from engine.logic_thread import LogicThread
from engine.constants import RENDER_MODE_LIT, RENDER_MODE_UNLIT, RENDER_MODE_WIREFRAME, RENDER_MODE_VERTEX
from editor.debug_console import CommandInput, DebugConsole, debug_log
from .sysmon import SysMon
from .view_audio import ViewAudio
from .terrain_frame import frustum_planes
from .overlay_geometry import (
    collision_wireframes, connection_segments, face_highlight_triangles)
from .floating_windows import CallbackWindow, WindowManager
import pygame
import ctypes
import os
GL_GPU_MEM_INFO_TOTAL_AVAILABLE_MEM_NVX = 0x9048
GL_GPU_MEM_INFO_CURRENT_AVAILABLE_MEM_NVX = 0x9049
GL_GPU_MEM_INFO_DEDICATED_VIDMEM_NVX = 0x9047
GL_TEXTURE_FREE_MEMORY_ATI = 0x87FC
GL_RENDERBUFFER_FREE_MEMORY_ATI = 0x87FD


#: Padding (world units) on a convex brush's box in the face pick's broad
#: phase, well above the exact test's tolerance.
_BOX_PAD = 1e-3


def _entry_order(candidate):
    """Face pick candidates nearest box first, ties in scene order."""
    return candidate[0], candidate[1]


def _box_face(o, d, t, box):
    """The face of a plain box brush a ray (in the brush's shape frame)
    enters at distance *t*."""
    local = [o[i] + d[i] * t - box[i] for i in range(3)]
    rel = [abs(local[i]) / (2.0 * box[i + 3]) if box[i + 3] else 0.0
           for i in range(3)]
    if rel[0] > rel[1] and rel[0] > rel[2]:
        return 'east' if local[0] > 0 else 'west'
    if rel[1] > rel[0] and rel[1] > rel[2]:
        return 'top' if local[1] > 0 else 'down'
    return 'north' if local[2] > 0 else 'south'



def pick_label(target):
    """The name a pick shows for *target*: a Thing or a brush dict."""
    if isinstance(target, dict):
        name = target.get('name')
        if name:
            return str(name)
        return "door" if target.get('is_door') else ("mover" if target.get('is_mover') else "brush")
    props = getattr(target, 'properties', {}) or {}
    return str(props.get('name') or props.get('type') or "")


class ViewPicking:
    #: The world-pause owner key an armed pick holds.
    ACTOR_PICK_PAUSE = "actor_pick"

    def __init__(self, view):
        self.view = view

    def get_ray_from_mouse(self, mx, my):
        w, h = self.view.width(), self.view.height()
        if w == 0 or h == 0:
            return glm.vec3(0), glm.vec3(0, 0, 1)
        ndc_x = (2.0 * mx / w) - 1.0
        ndc_y = 1.0 - (2.0 * my / h)
        clip = glm.vec4(ndc_x, ndc_y, -1.0, 1.0)
        inv_proj = glm.inverse(self.view.projection_matrix)
        eye = inv_proj * clip
        eye = glm.vec4(eye.x, eye.y, -1.0, 0.0)
        inv_view = glm.inverse(self.view.view_matrix)
        world = inv_view * eye
        ray_dir = glm.normalize(glm.vec3(world))
        ec = self.view.logic_thread.camera.get_editor_camera()
        ray_origin = ec.pos
        return ray_origin, ray_dir

    def get_object_at_3d(self, mx, my, cycle=False):
        """Object under the cursor.

        ``cycle`` walks through everything the ray passes through, nearest
        first, so a brush hidden behind another can be reached by clicking
        again — Radiant's drill-select.  Hidden and locked objects are skipped
        either way, so they never appear as a dead stop in the cycle.
        """
        ray_o, ray_d = self.get_ray_from_mouse(mx, my)
        best_obj, best_t = None, float('inf')
        self.last_pick_distance = None
        hits = []
        # Brushes the camera is inside: looked through, reachable only by
        # drill-select, after everything the ray actually enters.
        around = []
        filters = self.view.editor.state.view_filters
        ray_o_t = (float(ray_o.x), float(ray_o.y), float(ray_o.z))
        ray_d_t = (float(ray_d.x), float(ray_d.y), float(ray_d.z))
        for brush in self.view.editor.state.brushes:
            if (brush.get('hidden', False) or brush.get('lock', False)
                    or filters.hides_brush(brush)):
                continue
            # The surface the ray first *enters*, as the face pick does
            # (get_brush_face_at_coords), in the frame the brush's shape is
            # authored in so a moved or spinning brush is picked where it is
            # drawn. A box the ray started inside used to be hit at 0, so a
            # trigger, fog or water volume or room-sized brush around the
            # camera won every click; and an angled brush was hit anywhere
            # in its bounding box, so the air its sloped face cut away hid
            # whatever was behind it.
            tmin, inside = self._brush_ray_entry(brush, ray_o_t, ray_d_t)
            if tmin is None:
                if inside:
                    around.append(brush)
                continue
            hits.append((tmin, brush))
            if tmin < best_t:
                best_t = tmin
                best_obj = brush
        for thing in self.view.editor.state.things:
            if not component_edit.is_selectable(thing) or filters.hides_thing(thing):
                continue
            if hasattr(thing, 'get_source_position') and hasattr(thing, 'get_bounds'):
                # A light volume is picked by its light-source marker, never
                # by the inside of its box (what is in the box stays
                # clickable).
                from . import view_light_volumes
                if view_light_volumes.source_hit(self.view, thing, mx, my):
                    to_source = glm.vec3(*thing.get_source_position()) - ray_o
                    t = max(0.0, glm.dot(to_source, ray_d) / glm.dot(ray_d, ray_d))
                    hits.append((t, thing))
                    if t < best_t:
                        best_t, best_obj = t, thing
                continue
            if getattr(thing, 'editor_model_bounds', None):
                from engine.entity_models import editor_model_ray_distance
                t = editor_model_ray_distance(thing, ray_o, ray_d)
                if t is not None:
                    hits.append((t, thing))
                    if t < best_t:
                        best_t, best_obj = t, thing
                continue
            tp = glm.vec3(thing.pos)
            radius = 32.0
            oc = ray_o - tp
            a = glm.dot(ray_d, ray_d)
            b = 2.0 * glm.dot(oc, ray_d)
            c = glm.dot(oc, oc) - radius * radius
            disc = b * b - 4 * a * c
            if disc >= 0:
                t = (-b - disc**0.5) / (2.0 * a)
                if t > 0:
                    hits.append((t, thing))
                    if t < best_t:
                        best_t = t
                        best_obj = thing
        if cycle and hits:
            # Sorted by hit distance so the walk order is the same every time
            # the cursor is in the same place.
            hits.sort(key=lambda h: h[0])
            candidates = [obj for _, obj in hits] + around
            return component_edit.cycle_pick(candidates,
                                             self.view.editor.primary_selection())
        if best_obj is not None:
            #: How far along the ray the picked object is, in world units.
            self.last_pick_distance = float(best_t) * float(glm.length(ray_d))
        return best_obj

    @staticmethod
    def _brush_ray_entry(brush, ray_o, ray_d):
        """``(t, inside)`` for a world ray against *brush*'s solid: *t* is
        where the ray enters it (None if it never does), *inside* whether
        the ray starts inside it instead."""
        o, d, convex, box = brush_placement.ray_to_shape_parts(brush, ray_o, ray_d)
        if convex is not None and patch_geometry.is_curve(brush):
            # A curve is a surface, picked where it is drawn: never "inside".
            return patch_geometry.ray_hit(brush, o, d), False
        if convex is None:
            t = brush_placement.ray_box_entry(box, o, d)
            return t, t is None and brush_placement.ray_box(box, o, d) is not None
        cx, cy, cz, hx, hy, hz = convex.shape_box
        pad = _BOX_PAD
        if brush_placement.ray_box((cx, cy, cz, hx + pad, hy + pad, hz + pad),
                                   o, d) is None:
            return None, False
        hit = brush_geometry.ray_convex_face(convex, o, d, entering=True)
        if hit is not None:
            return hit[0], False
        # No face entered but one left through: the ray starts inside.
        return None, brush_geometry.ray_convex_face(convex, o, d) is not None

    def terrain_pick_distance(self, mx, my):
        """How far along the cursor's ray the terrain is, in world units, or
        None: no terrain there, or one that is locked or hidden -- a locked
        terrain is skipped as a locked brush is."""
        editor = self.view.editor
        #: The terrain that answered, of the map's several (engine.terrain_set).
        self.last_terrain_pick = None
        terrains = [t for t in getattr(editor, 'terrains', ()) or ()
                    if t.enabled and not t.locked]
        if len(getattr(editor, 'terrains', ()) or ()) > 1:
            return self._terrains_pick_distance(mx, my, terrains)
        if editor.state.terrain_data is None or editor.terrain_locked():
            return None
        hit = self.view.terrain_edit.raycast_terrain(mx, my)
        if hit is None:
            return None
        self.last_terrain_pick = editor.terrain
        ray_o, _ = self.get_ray_from_mouse(mx, my)
        return float(glm.length(glm.vec3(*hit) - ray_o))

    def _terrains_pick_distance(self, mx, my, terrains, step=4.0, reach=5000.0):
        """:meth:`terrain_pick_distance` over several terrains: march the ray
        until it goes under one, then bisect."""
        from engine.terrain_set import TerrainSet
        if not terrains:
            return None
        ground = TerrainSet(terrains)
        ray_o, ray_d = self.get_ray_from_mouse(mx, my)

        def below(t):
            x, y, z = (float(ray_o.x + ray_d.x * t), float(ray_o.y + ray_d.y * t),
                       float(ray_o.z + ray_d.z * t))
            h = ground.get_height_at_safe(x, z)
            return h is not None and y < h

        t, prev = 1.0, False
        while t < reach:
            now = below(t)
            if now and not prev:
                lo, hi = t - step, t
                for _ in range(12):
                    mid = (lo + hi) * 0.5
                    lo, hi = (lo, mid) if below(mid) else (mid, hi)
                t = (lo + hi) * 0.5
                self.last_terrain_pick = ground.terrain_at(
                    float(ray_o.x + ray_d.x * t), float(ray_o.z + ray_d.z * t))
                return float(t * glm.length(ray_d))
            prev = now
            t += step
        return None

    def intersect_ray_with_axis(self, ray_o, ray_d, obj_pos, axis_vec):
        perp = glm.cross(ray_d, axis_vec)
        denom = glm.dot(perp, perp)
        if denom < 1e-6:
            return None, float('inf')
        diff = obj_pos - ray_o
        t = glm.dot(glm.cross(diff, axis_vec), perp) / denom
        closest = ray_o + ray_d * t
        dist = glm.distance(closest, obj_pos + axis_vec * glm.dot(closest - obj_pos, axis_vec))
        return closest, dist

    def get_brush_face_at_coords(self, mx, my):
        """``(brush, face key)`` of the surface under the cursor, or None.

        The surface the ray first *enters*: a brush the camera is inside --
        a trigger, fog or water volume, a room-sized brush -- is looked
        through, not picked. It used to win every pick at distance 0 (and an
        angled one answered with the far face the ray leaves through), so a
        face-mode click on a wall retextured the volume around the camera
        instead, on a face chosen from where the camera stood.
        """
        ray_o, ray_d = self.get_ray_from_mouse(mx, my)
        ray_o_t = (float(ray_o.x), float(ray_o.y), float(ray_o.z))
        ray_d_t = (float(ray_d.x), float(ray_d.y), float(ray_d.z))
        filters = self.view.editor.state.view_filters
        # Broad phase: every brush's box (a convex brush's is its solid's
        # bounds, padded) in the frame its shape is authored in (see
        # brush_placement: a moved or spinning brush is picked where it is
        # drawn). A ray that misses the box misses the brush, and none of
        # its faces is nearer than where the ray enters the box, so the
        # exact tests run nearest box first and stop at the first box
        # entered beyond the best hit. The answer is the one an exhaustive
        # search gives: the nearest hit, a tie going to the earlier brush.
        candidates = []
        ray_box = brush_placement.ray_box
        ray_box_entry = brush_placement.ray_box_entry
        ray_to_shape_parts = brush_placement.ray_to_shape_parts
        for index, brush in enumerate(self.view.editor.state.brushes):
            if brush.get('hidden', False) or filters.hides_brush(brush):
                continue
            o, d, convex, box = ray_to_shape_parts(brush, ray_o_t, ray_d_t)
            if convex is not None:
                cx, cy, cz, hx, hy, hz = convex.shape_box
                pad = _BOX_PAD
                t_box = ray_box((cx, cy, cz, hx + pad, hy + pad, hz + pad), o, d)
                if t_box is None:
                    continue
                candidates.append((t_box, index, brush, o, d, convex, None))
                continue
            t_box = ray_box_entry(box, o, d)
            if t_box is None:
                continue
            candidates.append((t_box, index, brush, o, d, None, box))
        candidates.sort(key=_entry_order)
        best_t = float('inf')
        best_index = -1
        best_hit = None
        for t_box, index, brush, o, d, convex, box in candidates:
            if t_box > best_t:
                break
            if convex is not None and patch_geometry.is_curve(brush):
                # A curve: its drawn surface, which is its one face.
                t = patch_geometry.ray_hit(brush, o, d)
                if t is None or t > best_t or (t == best_t and index > best_index):
                    continue
                best_t, best_index = t, index
                best_hit = (brush, patch_geometry.FACE_KEY)
                continue
            if convex is not None:
                # Angled (clipped) brushes: pick against their real convex
                # faces so the sloped cut face is selectable, not just the
                # six sides of the bounding box.
                hit = brush_geometry.ray_convex_face(convex, o, d, entering=True)
                if hit is None:
                    continue
                t, face_key = hit[0], None
            else:
                t, face_key = t_box, None
            if t > best_t or (t == best_t and index > best_index):
                continue
            if convex is not None:
                face_key = brush_geometry.face_key(hit[1])
            else:
                face_key = _box_face(o, d, t, box)
            best_t, best_index, best_hit = t, index, (brush, face_key)
        return best_hit

    def get_face_at(self, mouse_pos):
        if not isinstance(self.view.editor.primary_selection(), dict):
            return None
        brush = self.view.editor.primary_selection()
        ray_o, ray_d = self.get_ray_from_mouse(mouse_pos.x(), mouse_pos.y())
        pos = glm.vec3(brush.get('pos', [0, 0, 0]))
        size = glm.vec3(brush.get('size', [64, 64, 64]))
        bmin, bmax = pos - size/2, pos + size/2
        tmin, tmax = 0.0, float('inf')
        for i in range(3):
            if abs(ray_d[i]) < 1e-6:
                if ray_o[i] < bmin[i] or ray_o[i] > bmax[i]:
                    return None
            else:
                t1 = (bmin[i] - ray_o[i]) / ray_d[i]
                t2 = (bmax[i] - ray_o[i]) / ray_d[i]
                if t1 > t2:
                    t1, t2 = t2, t1
                tmin = max(tmin, t1)
                tmax = min(tmax, t2)
        if tmin > tmax:
            return None
        hit = ray_o + ray_d * tmin
        local = hit - pos
        rel = glm.abs(local) / size
        if rel.x > rel.y and rel.x > rel.z:
            return 'east' if local.x > 0 else 'west'
        if rel.y > rel.x and rel.y > rel.z:
            return 'top' if local.y > 0 else 'bottom'
        return 'north' if local.z > 0 else 'south'

    def _world_to_screen(self, point):
        """Project a world-space point into this viewport's pixel coordinates."""
        clip = self.view.projection_matrix * self.view.view_matrix * glm.vec4(
            float(point[0]), float(point[1]), float(point[2]), 1.0
        )
        if abs(float(clip.w)) < 1e-6:
            return None
        ndc_x = float(clip.x) / float(clip.w)
        ndc_y = float(clip.y) / float(clip.w)
        return QPoint(
            int((ndc_x + 1.0) * 0.5 * self.view.width()),
            int((1.0 - ndc_y) * 0.5 * self.view.height()),
        )

    def _show_pick_cursor(self):
        while QApplication.overrideCursor() is not None:
            QApplication.restoreOverrideCursor()
        QApplication.setOverrideCursor(Qt.CrossCursor)

    @property
    def actor_pick_active(self) -> bool:
        return self.view._actor_pick is not None

    def begin_actor_pick(self, on_pick=None, brushes=False, verb="Inspect",
                         on_cancel=None, on_miss=None) -> bool:
        """Arm a one-shot click-to-pick of an actor in Play Mode.

        The world pauses (``LogicThread.session_runtime.set_world_paused``) so the actor holds
        still, and the cursor is freed. The next left-click on an actor ends
        the pick and calls ``on_pick(entity)``; by default that opens the
        Entity Inspector on it. A click on nothing keeps the pick armed; Esc
        or a right-click cancels it, calling ``on_cancel()`` when given.
        Returns False outside Play Mode.

        *brushes* lets doors and movers be picked too (``on_pick`` then gets
        the live brush dict); *verb* is the word the on-screen hint uses.
        *on_miss* is called (no argument) for a click on nothing, which
        keeps the pick armed.
        """
        if not self.view.play_mode:
            return False
        self.view.tips.reopen('actor_pick')
        self.view._actor_pick = {'on_pick': on_pick, 'brushes': bool(brushes),
                                 'verb': str(verb), 'on_cancel': on_cancel,
                                 'on_miss': on_miss}
        self.view.actor_pick_hover = None
        logic = self.view.logic_thread
        if logic is not None:
            logic.session_runtime.set_world_paused(self.ACTOR_PICK_PAUSE, True)
        if not self.view.console_overlay_active:
            self._show_pick_cursor()
        self.view.update()
        return True

    def cancel_actor_pick(self):
        """Disarm a pick without choosing anything."""
        pick = self.view._actor_pick
        self._end_actor_pick()
        on_cancel = pick.get('on_cancel') if pick else None
        if on_cancel is not None:
            try:
                on_cancel()
            except Exception as exc:
                debug_log("Error", f"actor pick cancel handler failed: {exc}")

    def _end_actor_pick(self):
        if self.view._actor_pick is None:
            return
        self.view._actor_pick = None
        self.view.actor_pick_hover = None
        logic = self.view.logic_thread
        if logic is not None:
            logic.session_runtime.set_world_paused(self.ACTOR_PICK_PAUSE, False)
        if self.view.play_mode and not self.view.console_overlay_active:
            self.view._capture_play_cursor()
        self.view.update()

    def _pick_ray(self, mx, my):
        """World ray through pixel (mx, my) of the frame last drawn.

        Origin and direction both come from the matrices that frame was
        drawn with, so the ray leaves the camera the player is looking
        through -- first person or overhead -- not the editor camera.
        """
        w, h = self.view.width(), self.view.height()
        if w <= 0 or h <= 0:
            return None
        ndc_x = (2.0 * mx / w) - 1.0
        ndc_y = 1.0 - (2.0 * my / h)
        inv_view = glm.inverse(self.view.view_matrix)
        eye = glm.inverse(self.view.projection_matrix) * glm.vec4(ndc_x, ndc_y, -1.0, 1.0)
        direction = glm.vec3(inv_view * glm.vec4(eye.x, eye.y, -1.0, 0.0))
        if glm.length(direction) == 0.0:
            return None
        origin = glm.vec3(inv_view[3])
        return origin, glm.normalize(direction)

    def actor_at(self, mx, my, brushes=None):
        """The actor under pixel (mx, my) in the frame last drawn, or None.

        Reads the published entity and render tables (borrowed only for the
        test) through :func:`engine.actor_pick.pick_actor`: brushes only
        occlude, so the floor under an actor never wins the click. Doors and
        movers count as the armed pick says, or as *brushes* says when given.
        """
        ray = self._pick_ray(mx, my)
        if ray is None:
            return None
        from engine.actor_pick import NO_SLOT, nearest_wall, pick_actor, pick_target_hit
        pick = self.view._actor_pick
        with_brushes = bool(pick and pick.get('brushes')) if brushes is None else bool(brushes)
        render_state = self.view.game_state.get_render_state() if self.view.logic_thread else None
        try:
            if render_state is None:
                return None
            table = render_state.entity_table
            walls = render_state.render_table
            if with_brushes:
                # Doors, movers and physics bodies too: the nearest of an
                # actor or one of them.
                hit = pick_target_hit(ray[0], ray[1], table, walls)
                limit = hit[2] if hit is not None else nearest_wall(ray[0], ray[1], walls)
                body = self._physics_body_at(ray, limit)
                if body is not None:
                    return body
                if hit is None:
                    return None
                kind, index, _distance = hit
                if kind == 'brush':
                    rows = getattr(walls, 'brushes', None) or ()
                    return rows[index] if index < len(rows) else None
                slot = index
            else:
                if table is None:
                    return None
                slot = pick_actor(ray[0], ray[1], table, walls)
            if table is None or slot == NO_SLOT or slot >= len(table.things):
                return None
            return table.things[slot]
        finally:
            if render_state is not None:
                self.view.game_state.release_render_state(render_state)

    def _physics_body_at(self, ray, limit):
        """The physics Prop the ray meets before *limit* (the nearest wall,
        actor, door or mover), or None: what `pick` freezes and saves."""
        logic = self.view.logic_thread
        session = getattr(logic, 'session_runtime', None)
        world = getattr(session, 'physics_world', None)
        if world is None:
            return None
        try:
            reach = float(limit)
            if not reach < float('inf'):
                reach = 1e6
            # The arrays are the logic thread's: read between its ticks.
            with logic._tick_lock:
                met = world.raycast(ray[0], ray[1], reach)
        except Exception:
            return None
        if met is None:
            return None
        entity, distance = met
        props = getattr(entity, 'properties', None)
        if isinstance(entity, dict) or not isinstance(props, dict):
            return None                 # a physics brush: not for `pick`
        if props.get('hidden') or props.get('disabled') or distance > reach:
            return None
        return entity

    def _update_actor_pick_hover(self, mx, my):
        hovered = self.actor_at(mx, my)
        if hovered is not self.view.actor_pick_hover:
            self.view.actor_pick_hover = hovered
            self.view.update()

    def _click_actor_pick(self, mx, my) -> bool:
        """Resolve an armed pick at the clicked pixel. True if it ended."""
        actor = self.actor_at(mx, my)
        if actor is None:
            on_miss = self.view._actor_pick.get('on_miss')
            if on_miss is not None:
                try:
                    on_miss()
                except Exception as exc:
                    debug_log("Error", f"actor pick miss handler failed: {exc}")
            return False
        on_pick = self.view._actor_pick.get('on_pick') or self._open_inspector_for
        self._end_actor_pick()
        try:
            on_pick(actor)
        except Exception as exc:
            debug_log("Error", f"actor pick handler failed: {exc}")
        return True

    def _open_inspector_for(self, actor):
        self.view.editor.show_entity_inspector(actor)

    def _draw_actor_pick_hint(self, painter, viewport_width):
        """The pick's prompt, a tip at the top of the view with its own
        close button (the pick goes on; Esc still cancels it)."""
        hovered = self.view.actor_pick_hover
        pick = self.view._actor_pick or {}
        verb = pick.get('verb') or "Inspect"
        name = pick_label(hovered) if hovered is not None else ""
        if verb == "Inspect":
            text = (f"{name} - click to open" if name
                    else "Paused: click an actor")
        else:
            what = "a monster, door, mover or prop" if pick.get('brushes') else "an actor"
            text = (f"{name} - click to select" if name
                    else f"Paused: click {what}")
        self.view.tips.paint(painter, 'actor_pick', verb.upper(), text,
                             "Esc: cancel", anchor='top_centre', top=24)
