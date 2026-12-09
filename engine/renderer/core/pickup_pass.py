"""Weapon pickups in the sprite pass: spinning icons and lit pickups.

The entity table says which sprite rows are pickups that spin
(``pickup_spin``) or are lit by the world (``pickup_lit``), and holds what
drawing them needs as columns: the spin angle the play clock gave them, the
colour of their edge, the light at them (engine.pickup_look). Every other
sprite -- a pickup that neither spins nor is lit among them -- is drawn by the
renderer's sprite pass exactly as it always was.

The pickup rows are drawn by one more program (``sprite_pickup``), compiled
the first time a frame has such a row, in the same back-to-front sequence as
the other sprites: the sprite pass is blended with depth writes off, so its
order is its picture, and the pickups are slotted into the order the pass
already drew in -- the sprites in front of a pickup are drawn after it.

A table with no such row costs one version comparison per sprite pass.
"""

from __future__ import annotations

import ctypes
import weakref

import glm
import numpy as np
import OpenGL.GL as gl

from engine import pickup_look
from engine.render_keys import runs_in_order
from engine.shaders import FOG_GLSL

from . import gl_state
from .raw_calls import uniform_matrix4

#: The program's name in ``shaders`` / ``uniforms``.
PICKUP_PROGRAM = 'sprite_pickup'

#: One instance row: centre (3), size (2), fixed yaw (1), opacity (1), spin
#: (shape, angle, thickness, lit: 4), edge rgb (3), light rgb (3).
PICKUP_INSTANCE_FLOATS = 17
_ATTRIBUTES = ((1, 3, 0), (2, 2, 3), (3, 1, 5), (4, 1, 6), (5, 4, 7),
               (6, 3, 11), (7, 3, 14))

_THICKNESS = np.zeros(3, dtype=np.float32)
_THICKNESS[pickup_look.SPIN_SQUARE] = pickup_look.SPIN_THICKNESS[pickup_look.SPIN_SQUARE]
_THICKNESS[pickup_look.SPIN_ROUND] = pickup_look.SPIN_THICKNESS[pickup_look.SPIN_ROUND]

PICKUP_VERTEX = """#version 330 core
precision highp float;
layout (location = 0) in vec2 aPos;
layout (location = 1) in vec3 iPos;
layout (location = 2) in vec2 iSize;
layout (location = 3) in float iFixedYaw;
layout (location = 4) in float iAlpha;
layout (location = 5) in vec4 iSpin;    // shape, angle, thickness, lit
layout (location = 6) in vec3 iEdge;
layout (location = 7) in vec3 iLight;
uniform mat4 projection;
uniform mat4 view;
out vec2 Local;
out vec3 FragPos;
flat out vec4 Spin;
flat out vec3 Edge;
flat out vec3 Light;
flat out float Alpha;
void main() {
    // The billboard of sprite.vert: facing the camera, or a fixed yaw.
    vec3 cameraRight = vec3(view[0][0], view[1][0], view[2][0]);
    vec3 cameraUp = vec3(view[0][1], view[1][1], view[2][1]);
    if (iFixedYaw > -9999.0) {
        cameraRight = vec3(cos(iFixedYaw), 0.0, -sin(iFixedYaw));
        cameraUp = vec3(0.0, 1.0, 0.0);
    }
    // A spinning pickup's quad is wider by its thickness: its edge shows
    // beside its face as it turns.
    float widen = iSpin.x > 0.5 ? 1.0 + iSpin.z : 1.0;
    Local = vec2(aPos.x * widen, aPos.y);
    vec3 worldPos = iPos
                  + cameraRight * Local.x * iSize.x
                  + cameraUp * aPos.y * iSize.y;
    FragPos = worldPos;
    Spin = iSpin;
    Edge = iEdge;
    Light = iLight;
    Alpha = iAlpha;
    gl_Position = projection * view * vec4(worldPos, 1.0);
}"""

PICKUP_FRAGMENT = """#version 330 core
precision mediump float;
out vec4 FragColor;
in highp vec2 Local;
in highp vec3 FragPos;
flat in vec4 Spin;
flat in vec3 Edge;
flat in vec3 Light;
flat in float Alpha;
uniform sampler2D sprite_texture;""" + FOG_GLSL + """
const float PI = 3.14159265;
// A Neon tile's clear margin, and how far its edge starts under the face
// (so the face's soft border lies on the edge, not on nothing): 96ths.
const float TILE_MARGIN = 2.0 / 96.0;
const float SEAM = 3.0 / 96.0;
// A Flat badge's disc, in sprite widths.
const float COIN_RADIUS = 0.49;

vec4 face(vec2 uv) {
    if (uv.x < 0.0 || uv.x > 1.0) return vec4(0.0);
    return texture(sprite_texture, uv);
}

void main() {
    vec4 colour;
    float shape = Spin.x;
    if (shape < 0.5) {
        colour = texture(sprite_texture, Local + 0.5);
    } else {
        // Turned by Spin.y about the vertical axis: the face squeezed to
        // |cos| of its width, the edge shown as |sin| of the thickness on
        // the side turning towards the viewer.
        float c = cos(Spin.y);
        float s = sin(Spin.y);
        float ac = abs(c);
        float t = Spin.z;
        float x = Local.x;
        float y = Local.y;
        float glint = pow(max(0.0, cos(Spin.y * 2.0 - 0.6)), 12.0);
        vec4 edge = vec4(0.0);
        vec4 f = vec4(0.0);
        float shift;
        float light;
        if (shape < 1.5) {
            // A square plate, its edge the border's colour.
            float e = t * abs(s);
            float side = s * c >= 0.0 ? 1.0 : -1.0;
            shift = -side * e * 0.5;
            float near = shift + side * 0.5 * ac * (1.0 - 2.0 * TILE_MARGIN);
            if (e > 1e-4 && abs(y) <= 0.5 - TILE_MARGIN - 1.0 / 96.0) {
                float a = near - side * SEAM;
                float b = near + side * e;
                if (x >= min(a, b) && x <= max(a, b))
                    edge = vec4(Edge, 1.0);
            }
            light = 0.75 + 0.25 * ac + 0.3 * glint;
        } else {
            // A coin, its rim the badge's colour, rounded by the light.
            float e = 0.5 * t * abs(s);
            if (abs(y) < COIN_RADIUS) {
                float r = y / COIN_RADIUS;
                float hw = COIN_RADIUS * ac * sqrt(max(0.0, 1.0 - r * r));
                float x0 = -hw - e;
                float x1 = hw + e;
                if (x >= x0 && x <= x1) {
                    float k = (x - x0) / max(x1 - x0, 1e-5);
                    float shade = clamp(0.55 + 0.45 * cos((k - 0.35) * PI), 0.0, 1.0);
                    edge = vec4(mix(Edge * 0.8, Edge, shade), 1.0);
                }
            }
            shift = s * c > 0.0 ? -e : e;
            light = 0.72 + 0.28 * ac + 0.25 * glint;
        }
        if (ac > 1e-3)
            f = face(vec2((x - shift) / ac + 0.5, y + 0.5));
        f.rgb = min(f.rgb * light, vec3(1.0));
        colour = edge.a > 0.0 ? vec4(mix(edge.rgb, f.rgb, f.a), 1.0) : f;
    }
    if (colour.a < 0.1) discard;
    // Lit by world: the light at the pickup (and the level's ambient),
    // never brighter than the pickup drawn full bright.
    if (Spin.w > 0.5)
        colour.rgb *= clamp(Light + uAmbient, 0.0, 1.0);
    FragColor = vec4(applyFog(colour.rgb, FragPos), colour.a * Alpha);
}"""


class _PickupRows:
    """One frame's packed pickup rows, back to front."""
    __slots__ = ('data', 'textures', 'depth')

    def __init__(self, data, textures, depth):
        self.data = data
        self.textures = textures
        self.depth = depth


class PickupPassMixin:
    """The pickup rows of a renderer's sprite pass (see the module)."""

    def _pickup_split(self, table, slots):
        """``(other sprite rows, pickup rows)`` of the sprite pass's *slots*,
        or None when none of them is a pickup this pass draws.

        The other rows are the same read-only array while *slots* and the
        table's pickup rows are what they were, so the sprite pass keeps the
        batch it packed from them."""
        rows_of = getattr(table, 'pickup_rows', None)
        if rows_of is None or not len(slots):
            return None
        pickups = rows_of()
        if not len(pickups) or self._pickup_program() is None:
            # No pickup to draw -- or a driver that refused the program, which
            # leaves every pickup to the sprite pass, drawn as it always was.
            return None
        memo = self.__dict__.setdefault('_pickup_split_memo', {})
        entry = memo.get(id(slots))
        if (entry is not None and entry[0]() is table and entry[1] is slots
                and entry[2] is pickups):
            return entry[3]
        mask = np.isin(slots, pickups)
        if not mask.any():
            split = None
        else:
            others = np.ascontiguousarray(slots[~mask])
            others.flags.writeable = False
            split = (others, np.ascontiguousarray(slots[mask]))
        if len(memo) >= 8:
            memo.clear()
        if isinstance(slots, np.ndarray) and not slots.flags.writeable:
            memo[id(slots)] = (weakref.ref(table), slots, pickups, split)
        return split

    def _pickup_program(self):
        """The pickup program, compiled the first time it is wanted."""
        if PICKUP_PROGRAM in self.shaders:
            return self.shaders[PICKUP_PROGRAM]
        if self.__dict__.get('_pickup_program_failed'):
            return None
        if not self._register_instanced_shader(
                PICKUP_PROGRAM, PICKUP_VERTEX, PICKUP_FRAGMENT,
                extra_uniforms=['projection', 'view', 'sprite_texture']):
            self._pickup_program_failed = True
            return None
        return self.shaders[PICKUP_PROGRAM]

    def _pack_pickup_rows(self, table, rows, gl_ids, camera_pos):
        """The pickup rows' instances, back to front by the XZ distance the
        sprite pass sorts by (None: none has a texture)."""
        keys = table.sprite_key_id[rows]
        drawn = keys >= 0
        textures = np.zeros(len(rows), dtype=np.int64)
        if len(gl_ids):
            textures[drawn] = gl_ids[keys[drawn]]
        drawn &= textures > 0
        if not drawn.any():
            return None
        rows, textures = rows[drawn], textures[drawn]
        if camera_pos is None:
            depth = np.zeros(len(rows), dtype=np.float64)
            order = np.arange(len(rows))
        else:
            cx, _, cz = self._camera_xyz(camera_pos)
            pos = table.pos[rows]
            depth = -((pos[:, 0] - cx) ** 2 + (pos[:, 2] - cz) ** 2)
            order = np.argsort(depth, kind='stable')
        rows, textures, depth = rows[order], textures[order], depth[order]
        data = np.empty((len(rows), PICKUP_INSTANCE_FLOATS), dtype=np.float32)
        data[:, 0:3] = table.pos[rows]
        data[:, 3:5] = table.sprite_size[rows]
        data[:, 5] = table.sprite_fixed_yaw[rows]
        data[:, 6] = table.render_alpha[rows]
        shape = table.pickup_spin[rows]
        data[:, 7] = shape
        data[:, 8] = table.pickup_angle[rows]
        data[:, 9] = _THICKNESS[shape]
        data[:, 10] = table.pickup_lit[rows]
        data[:, 11:14] = table.pickup_edge[rows]
        data[:, 14:17] = table.pickup_light[rows]
        return _PickupRows(data, textures, depth)

    def _ensure_pickup_vao(self, count):
        """The pickup instance buffer (grown to *count* rows) and its vertex
        array over the shared billboard quad."""
        vbo = self.__dict__.get('_pickup_vbo')
        if vbo is None:
            vbo = self._pickup_vbo = gl.glGenBuffers(1)
            self._pickup_capacity = 0
        if count > self._pickup_capacity:
            self._pickup_capacity = max(16, count, self._pickup_capacity * 2)
            gl.glBindBuffer(gl.GL_ARRAY_BUFFER, vbo)
            gl.glBufferData(gl.GL_ARRAY_BUFFER,
                            self._pickup_capacity * PICKUP_INSTANCE_FLOATS * 4,
                            None, gl.GL_DYNAMIC_DRAW)
        vao = self.vaos.get(PICKUP_PROGRAM)
        if not vao:
            vao = gl.glGenVertexArrays(1)
            gl_state.glBindVertexArray(vao)
            gl.glBindBuffer(gl.GL_ARRAY_BUFFER, self._sprite_vbo)
            gl.glVertexAttribPointer(0, 2, gl.GL_FLOAT, gl.GL_FALSE, 0, None)
            gl.glEnableVertexAttribArray(0)
            for location, _size, _offset in _ATTRIBUTES:
                gl.glEnableVertexAttribArray(location)
                gl.glVertexAttribDivisor(location, 1)
            gl_state.glBindVertexArray(0)
            # In vaos: RendererCore.cleanup deletes it with the rest.
            self.vaos[PICKUP_PROGRAM] = vao
        return vao

    def _point_pickups_at(self, base):
        """Aim the bound pickup array's instance attributes at row *base*."""
        gl.glBindBuffer(gl.GL_ARRAY_BUFFER, self._pickup_vbo)
        stride = PICKUP_INSTANCE_FLOATS * 4
        for location, size, offset in _ATTRIBUTES:
            gl.glVertexAttribPointer(location, size, gl.GL_FLOAT, gl.GL_FALSE, stride,
                                     ctypes.c_void_p((base * PICKUP_INSTANCE_FLOATS
                                                      + offset) * 4))

    def _draw_pickup_range(self, projection, view, packed, begin, end):
        """Pickup rows *begin*..*end* of *packed*: one draw per texture run."""
        program = self.shaders[PICKUP_PROGRAM]
        uniforms = self.uniforms[PICKUP_PROGRAM]
        gl_state.glUseProgram(program)
        self._current_shader = program
        self._upload_env_uniforms(PICKUP_PROGRAM)
        uniform_matrix4(uniforms['projection'], glm.value_ptr(projection))
        uniform_matrix4(uniforms['view'], glm.value_ptr(view))
        gl_state.glActiveTexture(gl.GL_TEXTURE0)
        gl_state.glUniform1i(uniforms['sprite_texture'], 0)
        gl_state.glBindVertexArray(self.vaos[PICKUP_PROGRAM])
        starts = runs_in_order(packed.textures[begin:end])
        for run in range(len(starts) - 1):
            first = begin + int(starts[run])
            length = int(starts[run + 1]) - int(starts[run])
            gl_state.glBindTexture(gl.GL_TEXTURE_2D, int(packed.textures[first]))
            self._point_pickups_at(first)
            gl.glDrawArraysInstanced(gl.GL_TRIANGLE_STRIP, 0, 4, length)
            self.render_stats.draw_calls += 1
            self.render_stats.batched_draws += 1
        gl_state.glBindVertexArray(0)

    def _draw_sprite_range(self, projection, view, batch, begin, end):
        """Rows *begin*..*end* of the sprite pass's kept *batch*, drawn as
        the pass draws them (draw_sprites_instanced): the layered program
        in one draw, or one draw per equal-texture stretch."""
        if end <= begin:
            return
        layered = batch.layered
        program = 'sprite_layered' if layered else 'sprite_instanced'
        shader, uniforms = self.shaders[program], self.uniforms[program]
        gl_state.glUseProgram(shader)
        self._current_shader = shader
        self._upload_env_uniforms(program)
        uniform_matrix4(uniforms['projection'], glm.value_ptr(projection))
        uniform_matrix4(uniforms['view'], glm.value_ptr(view))
        gl_state.glActiveTexture(gl.GL_TEXTURE0)
        gl_state.glUniform1i(uniforms['use_fixed_facing'], 1)
        gl_state.glBindVertexArray(self._ensure_sprite_instance_vao())
        gl.glBindBuffer(gl.GL_ARRAY_BUFFER, self._sprite_instance_vbo)
        if layered:
            gl_state.glUniform1i(uniforms['sprite_layers'], 0)
            gl_state.glBindTexture(gl.GL_TEXTURE_2D_ARRAY, self._sprite_layers.texture)
            self._point_sprite_instances_at(begin)
            gl.glDrawArraysInstanced(gl.GL_TRIANGLE_STRIP, 0, 4, end - begin)
            gl_state.glBindTexture(gl.GL_TEXTURE_2D_ARRAY, 0)
            self.render_stats.draw_calls += 1
            self.render_stats.batched_draws += 1
        else:
            gl_state.glUniform1i(uniforms['sprite_texture'], 0)
            textures = batch.textures
            starts = runs_in_order(textures[begin:end])
            for run in range(len(starts) - 1):
                first = begin + int(starts[run])
                length = int(starts[run + 1]) - int(starts[run])
                gl_state.glBindTexture(gl.GL_TEXTURE_2D, int(textures[first]))
                self.render_stats.batched_draws += 1
                self._point_sprite_instances_at(first)
                gl.glDrawArraysInstanced(gl.GL_TRIANGLE_STRIP, 0, 4, length)
                self.render_stats.draw_calls += 1
        gl_state.glBindVertexArray(0)

    def _draw_sprites_with_pickups(self, projection, view, table, batch,
                                   pickup_rows, gl_ids, camera_pos):
        """The sprite pass with pickup rows in it: the kept *batch* of the
        other sprites and the pickups, drawn back to front together. Returns
        how many sprites were drawn."""
        count = batch.count if batch is not None else 0
        packed = self._pack_pickup_rows(table, pickup_rows, gl_ids, camera_pos)
        if packed is None:
            if count:
                self._draw_sprite_range(projection, view, batch, 0, count)
            return count
        picks = len(packed.data)
        self._ensure_pickup_vao(picks)
        gl.glBindBuffer(gl.GL_ARRAY_BUFFER, self._pickup_vbo)
        gl.glBufferSubData(gl.GL_ARRAY_BUFFER, 0, packed.data.nbytes, packed.data)
        if not count or camera_pos is None:
            # Nothing to sort against (or no eye to sort by): the other
            # sprites, then the pickups.
            if count:
                self._draw_sprite_range(projection, view, batch, 0, count)
            self._draw_pickup_range(projection, view, packed, 0, picks)
            return count + picks
        # Where each pickup falls in the order the other sprites are drawn
        # in: after every sprite at least as far away.
        cx, _, cz = self._camera_xyz(camera_pos)
        rows = batch.data[:count]
        depth = -((rows[:, 0].astype(np.float64) - cx) ** 2
                  + (rows[:, 2].astype(np.float64) - cz) ** 2)
        np.maximum.accumulate(depth, out=depth)
        at = np.searchsorted(depth, packed.depth, side='right')
        done = first = 0
        while first < picks:
            insert = int(at[first])
            last = first
            while last < picks and int(at[last]) == insert:
                last += 1
            self._draw_sprite_range(projection, view, batch, done, insert)
            self._draw_pickup_range(projection, view, packed, first, last)
            done, first = insert, last
        self._draw_sprite_range(projection, view, batch, done, count)
        return count + picks

    def _cleanup_pickup_pass(self):
        """Release the pickup instance buffer (the program and the vertex
        array go with ``shaders`` and ``vaos``)."""
        vbo = self.__dict__.pop('_pickup_vbo', None)
        if vbo:
            gl.glDeleteBuffers(1, [vbo])
        self._pickup_capacity = 0
        self.__dict__.pop('_pickup_split_memo', None)
