"""Desktop package host (pygame / SDL2, OpenGL 3.3 Core context).

pygame is imported lazily so the rest of the ``player`` package (loader, shader
translation, input model) stays importable — and unit-testable — on machines
without pygame or a display.
"""

from __future__ import annotations

import time
from typing import Dict, Tuple

from .base import PlatformHost, HostConfig, FrameCallbacks
from .lifecycle import LifecycleState
from ..input.state import (
    InputState,
    ACTION_JUMP,
    ACTION_FIRE,
    ACTION_USE,
    ACTION_CROUCH,
    ACTION_SPRINT,
    ACTION_PAUSE,
    ACTION_WEAPON,
    ACTION_SCORES,
    ACTION_RESTART,
)
from ..input.touch import TouchControls
from ..input.gamepad import (GamepadMapping, MenuNavigation, apply_gamepad, controller_snapshot,
                             family, in_use, joystick_snapshot)


class DesktopHost(PlatformHost):
    """A pygame window running the player frame loop."""

    # Desktop keyboard convenience mapping (dev harness only).
    _KEY_ACTIONS = {
        "space": ACTION_JUMP,
        "left ctrl": ACTION_CROUCH,
        "left shift": ACTION_SPRINT,
        "e": ACTION_USE,
        "escape": ACTION_PAUSE,
        "q": ACTION_WEAPON,
        "tab": ACTION_SCORES,
        "r": ACTION_RESTART,
    }

    #: The input device before any is used.
    DEFAULT_DEVICE = 'keyboard'
    #: Whether a bare joystick numbers its buttons in SDL's order (Android).
    ANDROID_JOYSTICKS = False

    def __init__(self, config: HostConfig, callbacks: FrameCallbacks):
        super().__init__(config, callbacks)
        self.lifecycle = LifecycleState()
        self.touch = TouchControls()
        self.gamepad_mapping = GamepadMapping()
        self._running = False
        self._pointers: Dict[int, Tuple[float, float]] = {}
        #: Fingers that went down during the current event pump, and
        #: those of them already lifted again (see _finger_up).
        self._fresh_fingers: set = set()
        self._late_lifts: set = set()
        self._pg = None
        self._surface = None
        self._joysticks: list = []          # (SDL controller or joystick, is_controller)
        self._mouse_look = False
        self.ui_events = []
        #: What the player used last: ``touch``, ``gamepad`` or ``keyboard``.
        #: The touch controls are hidden while it is ``gamepad``.
        self.input_device = self.DEFAULT_DEVICE
        #: The pad in use's family (:func:`player.input.gamepad.family`).
        self.pad_family = 'xbox'
        #: Menu moves from the pad this frame ('up', 'accept', 'back', ...).
        self.nav_events = []
        self._menu_navigation = MenuNavigation()
        #: ``('text', str)``, ``('backspace',)`` and ``('enter',)`` while a
        #: menu text field has the soft keyboard open.
        self.text_events = []
        self.text_input_active = False

    # ------------------------------------------------------------------
    def start_text_input(self) -> None:
        """Show the soft keyboard (Android) / accept typed text (desktop)."""
        self.text_input_active = True
        if self._pg is not None:
            try:
                self._pg.key.start_text_input()
            except Exception:
                pass

    def stop_text_input(self) -> None:
        self.text_input_active = False
        self.text_events.clear()
        if self._pg is not None:
            try:
                self._pg.key.stop_text_input()
            except Exception:
                pass

    def _text_event(self, event) -> bool:
        """Queue soft-keyboard input for a focused menu field."""
        pg = self._pg
        if not self.text_input_active:
            return False
        if event.type == getattr(pg, "TEXTINPUT", -1):
            self.text_events.append(("text", event.text))
            return True
        if event.type == getattr(pg, "KEYDOWN", -1):
            if event.key == getattr(pg, "K_BACKSPACE", -2):
                self.text_events.append(("backspace",))
                return True
            if event.key in (getattr(pg, "K_RETURN", -2), getattr(pg, "K_KP_ENTER", -2)):
                self.text_events.append(("enter",))
                return True
        return False

    # ------------------------------------------------------------------
    def run(self) -> None:
        import pygame  # lazy

        self._pg = pygame
        pygame.init()
        try:
            pygame.joystick.init()
        except Exception:
            pass

        self._configure_gl_attributes()
        flags = pygame.OPENGL | pygame.DOUBLEBUF
        size = (self.config.width, self.config.height)
        if self.config.fullscreen:
            flags |= pygame.FULLSCREEN
        elif self.config.borderless:
            flags |= pygame.NOFRAME
            size = pygame.display.get_desktop_sizes()[0]
        self._surface = pygame.display.set_mode(
            size, flags,
            vsync=int(self.config.vsync),
        )
        pygame.display.set_caption(self.config.title)
        self.width, self.height = self._surface.get_size()

        self.lifecycle.on_surface_created()
        self.callbacks.on_gl_ready(self)
        self.lifecycle.consume_gl_reload()
        self.callbacks.on_resize(self.width, self.height)

        self._open_gamepads()
        self._running = True
        self._loop()

        self.callbacks.on_shutdown()
        pygame.quit()

    def _configure_gl_attributes(self) -> None:
        pg = self._pg
        # All desktop releases retain the engine's GL 3.3 Core contract.
        pg.display.gl_set_attribute(pg.GL_CONTEXT_MAJOR_VERSION, 3)
        pg.display.gl_set_attribute(pg.GL_CONTEXT_MINOR_VERSION, 3)
        pg.display.gl_set_attribute(pg.GL_CONTEXT_PROFILE_MASK, pg.GL_CONTEXT_PROFILE_CORE)
        pg.display.gl_set_attribute(pg.GL_CONTEXT_FLAGS, pg.GL_CONTEXT_FORWARD_COMPATIBLE_FLAG)
        pg.display.gl_set_attribute(pg.GL_DEPTH_SIZE, self.config.depth_bits)
        pg.display.gl_set_attribute(pg.GL_STENCIL_SIZE, self.config.stencil_bits)
        pg.display.gl_set_attribute(pg.GL_DOUBLEBUFFER, 1)

    # ------------------------------------------------------------------
    def _loop(self) -> None:
        pg = self._pg
        target_dt = 1.0 / max(self.config.target_fps, 1)
        last = time.perf_counter()
        while self._running and self.lifecycle.is_alive:
            now = time.perf_counter()
            self.frame_time_ms = (now - last) * 1000
            dt = min(now - last, 0.1)
            last = now

            self.input_state.begin_frame()
            self._lift_quick_taps()
            self._pump_events()
            self._read_keyboard_mouse()
            self._read_gamepads()
            self.touch.apply(self.input_state, self._pointers, self.width, self.height)

            if self.lifecycle.consume_gl_reload():
                self.callbacks.on_gl_ready(self)

            if self.lifecycle.should_simulate:
                self._before_frame()
                self.callbacks.on_frame(dt, self.input_state)

            if self.lifecycle.should_render:
                self.swap_buffers()
            else:
                # Backgrounded: yield the CPU instead of spinning.
                time.sleep(0.05)

            # Soft frame cap when vsync is unavailable.
            slack = target_dt - (time.perf_counter() - now)
            if slack > 0:
                time.sleep(slack)

    def set_mouse_captured(self, captured):
        if self._pg is not None and self._mouse_look != captured:
            self._mouse_look = captured
            self._pg.event.set_grab(captured)
            self._pg.mouse.set_visible(not captured)
            self._pg.mouse.get_rel()

    def _before_frame(self):
        """Process platform work after the foreground GL context is ready."""
        pass

    def swap_buffers(self) -> None:
        self._pg.display.flip()

    def request_quit(self) -> None:
        self._running = False
        self.lifecycle.on_stop()

    # ------------------------------------------------------------------
    # Event handling
    # ------------------------------------------------------------------
    def _pump_events(self) -> None:
        pg = self._pg
        focus_lost = getattr(pg, "WINDOWFOCUSLOST", -1)
        focus_gained = getattr(pg, "WINDOWFOCUSGAINED", -1)
        for event in pg.event.get():
            et = event.type
            if self._text_event(event):
                continue
            if et == getattr(pg, "FINGERDOWN", -1):
                self.ui_events.append((event.x * self.width, event.y * self.height))
                self.use_device('touch')
            if et == pg.QUIT:
                self.request_quit()
            elif et == pg.VIDEORESIZE:
                self._on_resize(event.w, event.h)
            elif et == focus_lost:
                self._pause()
            elif et == focus_gained:
                self._resume()
            elif et in (getattr(pg, 'JOYDEVICEADDED', -1), getattr(pg, 'JOYDEVICEREMOVED', -1)):
                self._open_gamepads()
            elif et in (getattr(pg, "FINGERDOWN", -1), getattr(pg, "FINGERMOTION", -1)):
                self._finger_moved(event, et == getattr(pg, "FINGERDOWN", -1))
            elif et == getattr(pg, "FINGERUP", -1):
                self._finger_up(event)
            elif et == pg.MOUSEBUTTONDOWN and event.button == 1:
                self.ui_events.append(event.pos)

            elif et == pg.MOUSEMOTION and self._mouse_look:
                dx, dy = event.rel
                self.input_state.look_delta_x += dx * .15
                self.input_state.look_delta_y -= dy * .15

    def _read_keyboard_mouse(self) -> None:
        pg = self._pg
        keys = pg.key.get_pressed()
        mx = my = 0.0
        if keys[pg.K_w]:
            my += 1.0
        if keys[pg.K_s]:
            my -= 1.0
        if keys[pg.K_d]:
            mx += 1.0
        if keys[pg.K_a]:
            mx -= 1.0
        if mx or my:
            self.input_state.add_move(mx, my)
        pressed = False
        for keyname, action in self._KEY_ACTIONS.items():
            if keys[pg.key.key_code(keyname)]:
                self.input_state.set_button(action, True)
                pressed = True
        if pg.mouse.get_pressed()[0]:
            self.input_state.set_button(ACTION_FIRE, True)
            pressed = True
        if pressed or mx or my:
            self.use_device('keyboard')

    # ------------------------------------------------------------------
    # Gamepad
    # ------------------------------------------------------------------
    def use_device(self, device: str) -> None:
        """Note what the player used last (see :attr:`input_device`)."""
        if device != self.input_device:
            self.input_device = device
            if device == 'gamepad':
                # Let go of any stick or button the touch controls held.
                self.touch.reset()

    def _open_gamepads(self) -> None:
        """Open every pad: as an SDL game controller (buttons by name)
        where SDL has a mapping for it, else as a bare joystick."""
        pg = self._pg
        controller = _controller_module()
        self._joysticks = []
        for i in range(pg.joystick.get_count()):
            try:
                if controller is not None and controller.is_controller(i):
                    pad = controller.Controller(i)
                    self._joysticks.append((pad, True))
                    continue
            except Exception as exc:
                print(f"[Input] pad {i} as a controller failed: {exc}", flush=True)
            js = pg.joystick.Joystick(i)
            js.init()
            self._joysticks.append((js, False))
        names = [self._pad_name(pad) for pad, _ in self._joysticks]
        print(f"[Input] controllers: {names}", flush=True)
        if self._joysticks:
            self.pad_family = family(names[0])
        elif self.input_device == 'gamepad':
            self.use_device(self.DEFAULT_DEVICE)

    @staticmethod
    def _pad_name(pad):
        name = getattr(pad, 'name', '')
        return name() if callable(name) else (name or pad.get_name())

    def _read_gamepads(self) -> None:
        self.nav_events = []
        if not self._joysticks:
            return
        pad, is_controller = self._joysticks[0]
        try:
            snap = (controller_snapshot(pad, self._pg) if is_controller
                    else joystick_snapshot(pad, self.ANDROID_JOYSTICKS))
        except Exception:
            return
        if in_use(snap, self.gamepad_mapping):
            self.use_device('gamepad')
        self.nav_events = self._menu_navigation.events(snap)
        apply_gamepad(self.input_state, snap, self.gamepad_mapping)

    def _finger_moved(self, event, down: bool) -> None:
        self._pointers[event.finger_id] = (event.x * self.width, event.y * self.height)
        if down:
            self._fresh_fingers.add(event.finger_id)
            self._late_lifts.discard(event.finger_id)

    def _finger_up(self, event) -> None:
        # A quick tap can go down and up within one event pump. Touch
        # controls only see the fingers down when the frame samples them,
        # so keep such a finger for this frame and lift it next pump.
        if event.finger_id in self._fresh_fingers:
            self._late_lifts.add(event.finger_id)
        else:
            self._pointers.pop(event.finger_id, None)

    def _lift_quick_taps(self) -> None:
        """Lift the quick taps the previous frame saw (call before a pump)."""
        for finger in self._late_lifts:
            self._pointers.pop(finger, None)
        self._late_lifts.clear()
        self._fresh_fingers.clear()

    # ------------------------------------------------------------------
    # Lifecycle helpers (overridden / extended by AndroidHost)
    # ------------------------------------------------------------------
    def _on_resize(self, w: int, h: int) -> None:
        self.width, self.height = w, h
        self.callbacks.on_resize(w, h)

    def _pause(self) -> None:
        if self.lifecycle.should_simulate:
            self.lifecycle.on_pause()
            self.touch.reset()
            self._pointers.clear()
            self._fresh_fingers.clear()
            self._late_lifts.clear()
            self.callbacks.on_pause()

    def _resume(self) -> None:
        self.lifecycle.on_resume()
        self.callbacks.on_resume()


def _controller_module():
    """pygame's SDL game-controller module (the APK's pygame-ce has the
    older build of it), initialised; None without one."""
    try:
        from pygame._sdl2 import controller
    except ImportError:
        try:
            from pygame._sdl2 import controller_old as controller
        except ImportError:
            return None
    try:
        controller.init()
    except Exception:
        return None
    return controller
