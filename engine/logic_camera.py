"""Camera state and camera math for the LogicThread.

LogicThread owns the simulation loop; this object owns the camera domain:
editor camera state, play camera mode, overhead projection, frustum parameters,
and first-person/overhead transitions.
"""

import math

import glm

from .camera import Camera


class LogicCamera:
    """State and calculations for the editor/play camera."""

    def __init__(self, host):
        # Resolve the player through LogicPlayer at use time. The player runtime
        # owns the live actor reference and may replace it across play sessions.
        self._host = host

        # Frustum parameters are shared with the render projection. They live
        # here so camera math and the values handed to GL cannot drift apart.
        self.frustum_aspect = 16.0 / 9.0
        self.frustum_fov = 90.0

        # Play-mode camera mode: First Person or Overhead.
        self.camera_mode = "First Person"
        self.overhead_height = 800.0
        self.overhead_height_limit = None
        self.overhead_tilt = 0.0
        self.overhead_orientation = "north"

        # Avoid normalising the mode string on every render-state build.
        self._camera_mode_raw = None
        self._camera_mode_overhead = False

        # Active First Person <-> Overhead tween, or None.
        self.camera_transition = None

        # Editor camera.
        self.editor_camera = Camera()
        self.editor_camera.pos = glm.vec3(0, 150, 400)

    # ------------------------------------------------------------------
    # Editor/frustum configuration
    # ------------------------------------------------------------------

    def set_editor_camera(self, pos: glm.vec3, yaw: float, pitch: float, fov: float):
        self.editor_camera.pos = glm.vec3(pos)
        self.editor_camera.yaw = yaw
        self.editor_camera.pitch = pitch
        self.editor_camera.fov = fov

    def get_editor_camera(self) -> Camera:
        return self.editor_camera

    def set_frustum_aspect(self, aspect: float):
        self.frustum_aspect = aspect

    def set_frustum_fov(self, fov: float):
        """Set the play view's vertical FOV in degrees."""
        try:
            fov = float(fov)
        except (TypeError, ValueError):
            return
        if 1.0 <= fov <= 179.0:
            self.frustum_fov = fov

    # ------------------------------------------------------------------
    # Camera mode
    # ------------------------------------------------------------------

    def set_camera_mode(self, mode: str):
        """Select the play-mode camera: First Person or Overhead."""
        self.camera_mode = str(mode)

    def is_overhead(self) -> bool:
        """Return whether the active play camera is overhead."""
        cm = self.camera_mode
        if cm != self._camera_mode_raw:
            self._camera_mode_raw = cm
            self._camera_mode_overhead = str(cm).strip().lower() in (
                "overhead", "top-down", "topdown"
            )
        return self._camera_mode_overhead

    def effective_overhead_height(self) -> float:
        """Return the camera height after applying an optional ceiling."""
        height = float(self.overhead_height)
        limit = self.overhead_height_limit
        if limit is not None and float(limit) > 0.0:
            height = min(height, float(limit))
        return height

    # ------------------------------------------------------------------
    # Overhead camera geometry
    # ------------------------------------------------------------------

    def _overhead_camera(self, player_pos, angle):
        """Compute (cam_pos, direction, up) for the overhead camera."""
        px = float(player_pos.x)
        py = float(player_pos.y)
        pz = float(player_pos.z)

        if str(self.overhead_orientation).strip().lower() == "player":
            head_x, head_z = math.sin(angle), math.cos(angle)
        else:
            # Fixed north: world -Z is at the top of the screen.
            head_x, head_z = 0.0, -1.0

        tilt = math.radians(max(0.0, min(89.0, float(self.overhead_tilt))))
        sin_t, cos_t = math.sin(tilt), math.cos(tilt)
        dir_x = head_x * sin_t
        dir_y = -cos_t
        dir_z = head_z * sin_t
        dlen = math.sqrt(dir_x * dir_x + dir_y * dir_y + dir_z * dir_z) or 1.0
        direction = glm.vec3(dir_x / dlen, dir_y / dlen, dir_z / dlen)

        dist = self.effective_overhead_height() / max(1e-3, cos_t)
        cam_pos = glm.vec3(
            px - direction.x * dist,
            py - direction.y * dist,
            pz - direction.z * dist,
        )
        up = self._safe_up(direction, glm.vec3(head_x, 0.0, head_z))
        return cam_pos, direction, up

    def overhead_ground_footprint(self):
        """Return the ground footprint as (half_x, half_z, reach).

        The footprint is derived from the actual overhead camera and current
        player pose, so streaming/culling consumers see exactly the ground the
        view can reach rather than an independent approximation.
        """
        player = self._host.player_runtime.player
        if not self.is_overhead() or player is None:
            return None

        pos = player.pos
        cam, direction, up = self._overhead_camera(
            pos, getattr(player, "angle", 0.0)
        )
        d = glm.normalize(glm.vec3(direction))
        right = glm.normalize(glm.cross(d, glm.vec3(up)))
        true_up = glm.cross(right, d)

        tan_v = math.tan(math.radians(float(self.frustum_fov)) / 2.0)
        tan_h = tan_v * max(0.1, float(self.frustum_aspect))

        ground = float(pos.y)
        hx = hz = reach = 0.0
        for sx in (-1.0, 1.0):
            for sy in (-1.0, 1.0):
                ray = d + true_up * (sy * tan_v) + right * (sx * tan_h)
                if ray.y >= -1e-3:
                    return None
                t = (ground - cam.y) / ray.y
                dx = cam.x + ray.x * t - pos.x
                dz = cam.z + ray.z * t - pos.z
                hx = max(hx, abs(dx))
                hz = max(hz, abs(dz))
                reach = max(reach, math.hypot(dx, dz))
        return hx, hz, reach

    @staticmethod
    def _safe_up(direction, up):
        """Return a non-degenerate up vector suitable for glm.lookAt."""
        d = glm.vec3(direction)
        if glm.length(d) < 1e-8:
            return glm.vec3(0, 1, 0)
        d = glm.normalize(d)
        u = glm.vec3(up)
        u = glm.normalize(u) if glm.length(u) > 1e-8 else glm.vec3(0, 1, 0)
        if abs(glm.dot(d, u)) > 0.999:
            u = glm.vec3(0, 0, 1) if abs(d.y) > 0.9 else glm.vec3(0, 1, 0)
        return u

    # Below this quaternion dot the kept arc between a tween's ends is past
    # about 240 degrees, on its way to a full turn where mixing is singular.
    _TWEEN_CHASE_DOT = -0.5

    @classmethod
    def tween_view(cls, a_dir, a_up, b_dir, b_up, t, track=None):
        """``(direction, up)`` a fraction *t* of the way from one camera
        orientation to another: the whole frame turned about one axis
        (quaternion slerp), so two ends that look opposite ways -- a
        first-person view up a wall in east gravity against the overhead
        view down -- turn through between them, not flip at the midpoint.

        *track* is the active transition's dict. The ends are rebuilt every
        frame from the live look, so near half a turn apart the shortest arc
        can swap sides when the player turns; with *track* each end keeps
        the quaternion sign it had last frame and the arc chosen on the
        first frame is kept for the whole transition. If turning carries
        that arc on toward a full turn (both ends then nearly the same
        orientation) the rest of the tween takes the short way to the ends,
        closing in from the previous frame's view so the camera never jumps."""
        if glm.length(a_dir) < 1e-8:
            a_dir = b_dir
        if glm.length(b_dir) < 1e-8:
            b_dir = a_dir
        if glm.length(a_dir) < 1e-8:
            return glm.vec3(0, 0, -1), glm.vec3(0, 1, 0)
        a_dir, b_dir = glm.normalize(a_dir), glm.normalize(b_dir)
        qa = glm.quatLookAt(a_dir, cls._safe_up(a_dir, a_up))
        qb = glm.quatLookAt(b_dir, cls._safe_up(b_dir, b_up))
        t = float(t)
        if track is None:
            q = glm.slerp(qa, qb, t)
        else:
            ends = track.get("slerp_ends")
            if ends is None:
                if glm.dot(qa, qb) < 0.0:
                    qb = -qb
            else:
                if glm.dot(qa, ends[0]) < 0.0:
                    qa = -qa
                if glm.dot(qb, ends[1]) < 0.0:
                    qb = -qb
            prev = track.get("slerp_out")
            if (prev is not None and not track.get("slerp_chase")
                    and glm.dot(qa, qb) < cls._TWEEN_CHASE_DOT):
                # The kept arc has grown to most of a full turn: the ends
                # are (near) the same orientation and mixing them is
                # singular. From here take the short way between them and
                # close in on that from where the camera already is.
                track["slerp_chase"] = True
            if track.get("slerp_chase"):
                if glm.dot(qa, qb) < 0.0:
                    qb = -qb
                target = glm.normalize(glm.mix(qa, qb, t))
                q_prev, t_prev = prev
                if t <= t_prev:
                    q = q_prev
                else:
                    rest = 1.0 - t_prev
                    step = 1.0 if rest <= 1e-9 else min(1.0, (t - t_prev) / rest)
                    if glm.dot(q_prev, target) < 0.0:
                        target = -target
                    q = glm.normalize(glm.slerp(q_prev, target, step))
            else:
                # mix keeps the arc the signs give (slerp would re-pick it).
                q = glm.normalize(glm.mix(qa, qb, t))
            track["slerp_ends"] = (qa, qb)
            track["slerp_out"] = (q, t)
        return (glm.normalize(q * glm.vec3(0, 0, -1)),
                glm.normalize(q * glm.vec3(0, 1, 0)))

    def _camera_for_mode(
        self, overhead, player_pos, player_angle, player_pitch, camera_height
    ):
        """Return (cam_pos, direction, up, fov) for one camera mode."""
        if overhead:
            cam_pos, direction, up = self._overhead_camera(
                player_pos, player_angle
            )
            return cam_pos, direction, up, self.frustum_fov

        cam_pos = player_pos + glm.vec3(0, camera_height, 0)
        direction = glm.vec3(
            math.sin(player_angle) * math.cos(player_pitch),
            math.sin(player_pitch),
            math.cos(player_angle) * math.cos(player_pitch),
        )
        return cam_pos, direction, glm.vec3(0, 1, 0), self.frustum_fov

    def transition_endpoint(self, overhead, player, player_pos, player_angle,
                            player_pitch, camera_height):
        """(cam_pos, direction, up, fov) for one end of a camera tween. The
        first-person end of a player in a gravity frame (or still rolling out
        of one) is its view in that frame (engine.gravity_frame.view_basis),
        the view the tween starts from or lands on; the overhead end, and
        every end outside gravity volumes, is :meth:`_camera_for_mode`'s."""
        if not overhead and (player.gravity_frame is not None
                             or player.view_up is not None):
            from .gravity_frame import view_basis
            cam_pos, direction, up = view_basis(player)
            return cam_pos, direction, up, self.frustum_fov
        return self._camera_for_mode(overhead, player_pos, player_angle,
                                     player_pitch, camera_height)

    # ------------------------------------------------------------------
    # Camera transitions
    # ------------------------------------------------------------------

    def start_camera_transition(self, target_mode=None, duration=1.0):
        """Begin a smooth tween between First Person and Overhead cameras."""
        current_overhead = self.is_overhead()
        if target_mode is None:
            to_overhead = not current_overhead
        else:
            to_overhead = str(target_mode).strip().lower() in (
                "overhead", "top-down", "topdown", "top", "td"
            )
        new_mode = "Overhead" if to_overhead else "First Person"

        try:
            duration = float(duration)
        except (TypeError, ValueError):
            duration = 1.0

        ct = self.camera_transition

        if to_overhead == current_overhead and not ct:
            self.camera_mode = new_mode
            return new_mode

        if duration <= 0.0:
            self.camera_transition = None
            self.camera_mode = new_mode
            return new_mode

        if ct and to_overhead == ct["from_overhead"]:
            progressed = min(ct["elapsed"], ct["duration"])
            remaining_frac = 1.0 - (
                progressed / ct["duration"] if ct["duration"] > 0 else 1.0
            )
            self.camera_transition = {
                "from_overhead": ct["to_overhead"],
                "to_overhead": to_overhead,
                "elapsed": remaining_frac * duration,
                "duration": duration,
            }
            ends = ct.get("slerp_ends")
            if ends is not None:
                # Turning back runs the same arc the other way.
                self.camera_transition["slerp_ends"] = (ends[1], ends[0])
            out = ct.get("slerp_out")
            if out is not None:
                self.camera_transition["slerp_out"] = (out[0], 1.0 - out[1])
                if ct.get("slerp_chase"):
                    self.camera_transition["slerp_chase"] = True
            self.camera_mode = new_mode
            return new_mode

        self.camera_transition = {
            "from_overhead": current_overhead,
            "to_overhead": to_overhead,
            "elapsed": 0.0,
            "duration": duration,
        }
        self.camera_mode = new_mode
        return new_mode

    def update_camera_transition(self, delta):
        """Advance the active camera tween and clear it when complete."""
        ct = self.camera_transition
        if not ct:
            return
        ct["elapsed"] += delta
        if ct["elapsed"] >= ct["duration"]:
            self.camera_transition = None
