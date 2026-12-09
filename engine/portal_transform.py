"""Numerical portal frame and link transforms.

Portal authoring objects live in editor.things; runtime consumers should
not depend on those objects for the spatial algebra. This module is GL-free
and contains the single spatial transform used by rendering and gameplay.
"""

from __future__ import annotations

import math


def basis_from_rotation(rotation):
    """Return (right, up, normal) from [yaw, pitch, roll] degrees."""
    try:
        yaw = math.radians(float(rotation[0]))
        pitch = math.radians(float(rotation[1]))
        roll = math.radians(float(rotation[2]))
    except (TypeError, ValueError, IndexError):
        yaw = pitch = roll = 0.0

    cy, sy = math.cos(yaw), math.sin(yaw)
    cp, sp = math.cos(pitch), math.sin(pitch)
    cr, sr = math.cos(roll), math.sin(roll)
    right = (cy * cr + sy * sp * sr, cp * sr, -sy * cr + cy * sp * sr)
    up = (-cy * sr + sy * sp * cr, cp * cr, sy * sr + cy * sp * cr)
    normal = (sy * cp, -sp, cy * cp)
    return right, up, normal


def rotation_from_basis(basis):
    """``[yaw, pitch, roll]`` degrees whose :func:`basis_from_rotation` is
    *basis* ``(right, up, normal)`` -- the inverse, for a frame turned by
    something else (a portal carried by a turning mover). Facing straight
    up or down, yaw and roll turn about the same axis: roll is taken as 0
    and the turn given to yaw."""
    right, up, normal = basis
    ny = max(-1.0, min(1.0, float(normal[1])))
    pitch = math.asin(-ny)
    cp = math.cos(pitch)
    if cp > 1e-6:
        yaw = math.atan2(float(normal[0]), float(normal[2]))
        roll = math.atan2(float(right[1]), float(up[1]))
    else:
        # right = (cos yaw, 0, -sin yaw) once roll is 0.
        yaw = math.atan2(-float(right[2]), float(right[0]))
        roll = 0.0
    return [math.degrees(yaw), math.degrees(pitch), math.degrees(roll)]


def rotate_frame(rotation, vector):
    """*vector* turned by a 3x3 *rotation* given as rows (None: unturned)."""
    if rotation is None:
        return (float(vector[0]), float(vector[1]), float(vector[2]))
    (r00, r01, r02), (r10, r11, r12), (r20, r21, r22) = rotation
    x, y, z = float(vector[0]), float(vector[1]), float(vector[2])
    return (r00 * x + r01 * y + r02 * z,
            r10 * x + r11 * y + r12 * z,
            r20 * x + r21 * y + r22 * z)


def unrotate_frame(rotation, vector):
    """*vector* turned back by *rotation* (its transpose)."""
    if rotation is None:
        return (float(vector[0]), float(vector[1]), float(vector[2]))
    (r00, r01, r02), (r10, r11, r12), (r20, r21, r22) = rotation
    x, y, z = float(vector[0]), float(vector[1]), float(vector[2])
    return (r00 * x + r10 * y + r20 * z,
            r01 * x + r11 * y + r21 * z,
            r02 * x + r12 * y + r22 * z)


def to_local(pos, basis, point):
    """*point* in a portal's frame: ``(right, up, out)`` from its centre."""
    r, u, n = basis
    dx = float(point[0]) - float(pos[0])
    dy = float(point[1]) - float(pos[1])
    dz = float(point[2]) - float(pos[2])
    return (dx * r[0] + dy * r[1] + dz * r[2],
            dx * u[0] + dy * u[1] + dz * u[2],
            dx * n[0] + dy * n[1] + dz * n[2])


def from_local(pos, basis, local):
    """A point given in a portal's frame, back in the world."""
    r, u, n = basis
    a, b, c = float(local[0]), float(local[1]), float(local[2])
    return (float(pos[0]) + a * r[0] + b * u[0] + c * n[0],
            float(pos[1]) + a * r[1] + b * u[1] + c * n[1],
            float(pos[2]) + a * r[2] + b * u[2] + c * n[2])


def map_point(src_pos, src_basis, dst_pos, dst_basis, point):
    """Map a world point through a portal pair."""
    dx = float(point[0]) - float(src_pos[0])
    dy = float(point[1]) - float(src_pos[1])
    dz = float(point[2]) - float(src_pos[2])
    r, u, n = src_basis
    lr = dx * r[0] + dy * r[1] + dz * r[2]
    lu = dx * u[0] + dy * u[1] + dz * u[2]
    ln = dx * n[0] + dy * n[1] + dz * n[2]
    lr, ln = -lr, -ln
    r2, u2, n2 = dst_basis
    return (float(dst_pos[0]) + lr * r2[0] + lu * u2[0] + ln * n2[0],
            float(dst_pos[1]) + lr * r2[1] + lu * u2[1] + ln * n2[1],
            float(dst_pos[2]) + lr * r2[2] + lu * u2[2] + ln * n2[2])


def mirror_point(src_pos, src_basis, dst_pos, dst_basis, point):
    """Where *point* appears when the portal is treated as a mirror.

    The point is reflected across the source aperture plane and the
    reflection is carried through the portal pair. In the source portal's
    virtual view it therefore sits as far in front of the destination
    aperture as *point* is in front of the source one, so the viewer sees it
    straight back at them, like their reflection.
    """
    dx = float(point[0]) - float(src_pos[0])
    dy = float(point[1]) - float(src_pos[1])
    dz = float(point[2]) - float(src_pos[2])
    n = src_basis[2]
    d2 = 2.0 * (dx * n[0] + dy * n[1] + dz * n[2])
    reflected = (float(point[0]) - d2 * n[0],
                 float(point[1]) - d2 * n[1],
                 float(point[2]) - d2 * n[2])
    return map_point(src_pos, src_basis, dst_pos, dst_basis, reflected)


def map_direction(src_basis, dst_basis, direction):
    """Map a world direction or velocity through a portal pair."""
    r, u, n = src_basis
    x, y, z = float(direction[0]), float(direction[1]), float(direction[2])
    lr = x * r[0] + y * r[1] + z * r[2]
    lu = x * u[0] + y * u[1] + z * u[2]
    ln = x * n[0] + y * n[1] + z * n[2]
    lr, ln = -lr, -ln
    r2, u2, n2 = dst_basis
    return (lr * r2[0] + lu * u2[0] + ln * n2[0],
            lr * r2[1] + lu * u2[1] + ln * n2[1],
            lr * r2[2] + lu * u2[2] + ln * n2[2])


def corners(pos, basis, width, height):
    """Return the four world-space aperture corners."""
    px, py, pz = map(float, pos)
    w2 = max(16.0, float(width)) * 0.5
    h2 = max(16.0, float(height)) * 0.5
    r, u, _ = basis
    return [
        [px - r[0] * w2 - u[0] * h2, py - r[1] * w2 - u[1] * h2, pz - r[2] * w2 - u[2] * h2],
        [px + r[0] * w2 - u[0] * h2, py + r[1] * w2 - u[1] * h2, pz + r[2] * w2 - u[2] * h2],
        [px + r[0] * w2 + u[0] * h2, py + r[1] * w2 + u[1] * h2, pz + r[2] * w2 + u[2] * h2],
        [px - r[0] * w2 + u[0] * h2, py - r[1] * w2 + u[1] * h2, pz - r[2] * w2 + u[2] * h2],
    ]


def contains_point(pos, basis, width, height, point, margin=0.0):
    """Return whether a point lies inside the portal aperture rectangle."""
    dx = float(point[0]) - float(pos[0])
    dy = float(point[1]) - float(pos[1])
    dz = float(point[2]) - float(pos[2])
    r, u, n = basis
    lr = dx * r[0] + dy * r[1] + dz * r[2]
    lu = dx * u[0] + dy * u[1] + dz * u[2]
    ln = dx * n[0] + dy * n[1] + dz * n[2]
    hw = max(16.0, float(width)) * 0.5 + float(margin)
    hh = max(16.0, float(height)) * 0.5 + float(margin)
    # The aperture is a plane, not an infinite rectangle extruded along its
    # normal. Keep only a tiny numerical tolerance on that third coordinate.
    plane_eps = max(1e-6, abs(float(margin)))
    return (abs(lr) <= hw and abs(lu) <= hh and abs(ln) <= plane_eps)
