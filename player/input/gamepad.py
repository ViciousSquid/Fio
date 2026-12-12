"""Game controller mapping -> normalized input.

Android exposes controllers (Xbox, DualShock, 8BitDo, etc.) through the same
SDL2 game-controller API that pygame uses on the desktop, so one mapping serves
both. This module is intentionally free of pygame: it takes an already-read
snapshot of axis/button values and folds them into an :class:`InputState`. The
platform host is responsible for reading the raw device each frame.
"""

from __future__ import annotations

from dataclasses import dataclass, field
from typing import Dict

from .state import (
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


@dataclass
class GamepadSnapshot:
    """Raw, already-read controller values for one frame.

    Axes are SDL convention: ``[-1, 1]`` with +y pointing *down* on the sticks,
    triggers ``[0, 1]``.
    """

    left_x: float = 0.0
    left_y: float = 0.0
    right_x: float = 0.0
    right_y: float = 0.0
    left_trigger: float = 0.0
    right_trigger: float = 0.0
    buttons: Dict[str, bool] = field(default_factory=dict)


@dataclass
class GamepadMapping:
    """Maps SDL controller button names to logical actions.

    Defaults follow the common shooter convention (A = jump, right trigger =
    fire, X = use). Override the dict to remap.
    """

    button_actions: Dict[str, str] = field(
        default_factory=lambda: {
            "a": ACTION_JUMP,
            "x": ACTION_USE,
            "b": ACTION_CROUCH,
            "leftstick": ACTION_SPRINT,
            "start": ACTION_PAUSE,
            "y": ACTION_WEAPON,
            "back": ACTION_SCORES,
            # Only acts once a match is over (the touch Restart button's job).
            "leftshoulder": ACTION_RESTART,
        }
    )
    look_sensitivity: float = 3.0
    stick_dead_zone: float = 0.18
    trigger_threshold: float = 0.35


def _dead_zone(v: float, dz: float) -> float:
    if abs(v) < dz:
        return 0.0
    # Rescale outside the dead zone to keep full range reachable.
    sign = 1.0 if v > 0 else -1.0
    return sign * (abs(v) - dz) / (1.0 - dz)


def apply_gamepad(
    state: InputState, snap: GamepadSnapshot, mapping: GamepadMapping
) -> None:
    """Fold a controller snapshot into ``state``."""
    lx = _dead_zone(snap.left_x, mapping.stick_dead_zone)
    ly = _dead_zone(snap.left_y, mapping.stick_dead_zone)
    # SDL left stick +y is down; forward should be +y.
    state.add_move(lx, -ly)

    rx = _dead_zone(snap.right_x, mapping.stick_dead_zone)
    ry = _dead_zone(snap.right_y, mapping.stick_dead_zone)
    state.add_look(rx * mapping.look_sensitivity, -ry * mapping.look_sensitivity)

    # Right trigger fires; left trigger sprints (common shooter feel).
    if snap.right_trigger >= mapping.trigger_threshold:
        state.set_button(ACTION_FIRE, True)
    if snap.left_trigger >= mapping.trigger_threshold:
        state.set_button(ACTION_SPRINT, True)

    for name, down in snap.buttons.items():
        if not down:
            continue
        action = mapping.button_actions.get(name)
        if action:
            state.set_button(action, True)


# -- reading a pad --------------------------------------------------------------
# SDL's game-controller API names every button by its place on an Xbox-style
# pad, whatever the pad, so the host reads that whenever SDL knows the pad
# (on Android it makes a mapping for every gamepad). A bare joystick numbers
# its buttons by platform: SDL's Android and HIDAPI drivers in SDL's own
# button order, Windows' XInput in XInput's. Reading Android's numbers in
# XInput's order made Start open the scoreboard and a stick click pause.

#: Button names in SDL_GameControllerButton order (the API's indices, and an
#: Android or HIDAPI joystick's button numbers).
SDL_BUTTONS = ('a', 'b', 'x', 'y', 'back', 'guide', 'start', 'leftstick', 'rightstick',
               'leftshoulder', 'rightshoulder', 'dpup', 'dpdown', 'dpleft', 'dpright')
#: An XInput joystick's button numbers (SDL's Windows driver).
XINPUT_BUTTONS = ('a', 'b', 'x', 'y', 'leftshoulder', 'rightshoulder', 'back', 'start',
                  'leftstick', 'rightstick', 'guide')


def joystick_buttons(android):
    """The button names a bare joystick's numbers mean on this platform."""
    return SDL_BUTTONS if android else XINPUT_BUTTONS


def controller_snapshot(controller, pg):
    """A :class:`GamepadSnapshot` from an SDL game controller (by name)."""
    def axis(name):
        return max(-1.0, min(1.0, controller.get_axis(getattr(pg, f'CONTROLLER_AXIS_{name}')) / 32767.0))
    constants = {'a': 'A', 'b': 'B', 'x': 'X', 'y': 'Y', 'back': 'BACK', 'guide': 'GUIDE',
                 'start': 'START', 'leftstick': 'LEFTSTICK', 'rightstick': 'RIGHTSTICK',
                 'leftshoulder': 'LEFTSHOULDER', 'rightshoulder': 'RIGHTSHOULDER',
                 'dpup': 'DPAD_UP', 'dpdown': 'DPAD_DOWN', 'dpleft': 'DPAD_LEFT',
                 'dpright': 'DPAD_RIGHT'}
    buttons = {name: bool(controller.get_button(getattr(pg, f'CONTROLLER_BUTTON_{constant}')))
               for name, constant in constants.items()}
    return GamepadSnapshot(left_x=axis('LEFTX'), left_y=axis('LEFTY'),
                           right_x=axis('RIGHTX'), right_y=axis('RIGHTY'),
                           left_trigger=max(0.0, axis('TRIGGERLEFT')),
                           right_trigger=max(0.0, axis('TRIGGERRIGHT')),
                           buttons=buttons)


def joystick_snapshot(js, android):
    """A :class:`GamepadSnapshot` from a joystick SDL has no mapping for."""
    def axis(index):
        return js.get_axis(index) if js.get_numaxes() > index else 0.0

    def trigger(index):
        # Triggers rest at -1 and press to +1.
        return (axis(index) + 1.0) * 0.5 if js.get_numaxes() > index else 0.0
    names = joystick_buttons(android)
    buttons = {name: bool(js.get_button(i)) for i, name in enumerate(names) if i < js.get_numbuttons()}
    if js.get_numhats():
        hat_x, hat_y = js.get_hat(0)
        buttons.update(dpleft=hat_x < 0, dpright=hat_x > 0, dpup=hat_y > 0, dpdown=hat_y < 0)
    return GamepadSnapshot(left_x=axis(0), left_y=axis(1), right_x=axis(2), right_y=axis(3),
                           left_trigger=trigger(4), right_trigger=trigger(5), buttons=buttons)


def in_use(snap, mapping):
    """Whether the player is using the pad this frame: a button held, or a
    stick or trigger past its dead zone (a resting stick's drift is not)."""
    if any(snap.buttons.values()):
        return True
    sticks = (snap.left_x, snap.left_y, snap.right_x, snap.right_y)
    return (any(abs(v) > mapping.stick_dead_zone for v in sticks)
            or max(snap.left_trigger, snap.right_trigger) >= mapping.trigger_threshold)


class MenuNavigation:
    """Menu moves from a pad: the D-pad or left stick moves, A chooses,
    B goes back. Each press is one move (the stick must return to the
    centre before it moves again)."""

    PRESS, RELEASE = 0.6, 0.3
    BUTTONS = {'dpup': 'up', 'dpdown': 'down', 'dpleft': 'left', 'dpright': 'right',
               'a': 'accept', 'b': 'back'}

    def __init__(self):
        self._held = set()

    def events(self, snap):
        held = {move for button, move in self.BUTTONS.items() if snap.buttons.get(button)}
        stick = {'up': -snap.left_y, 'down': snap.left_y, 'left': -snap.left_x, 'right': snap.left_x}
        for move, value in stick.items():
            if value > self.PRESS or (value > self.RELEASE and move in self._held):
                held.add(move)
        pressed = [move for move in ('up', 'down', 'left', 'right', 'accept', 'back')
                   if move in held and move not in self._held]
        self._held = held
        return pressed


# -- what the buttons are called --------------------------------------------------

def family(name):
    """``'playstation'`` for a Sony pad (its face buttons are symbols),
    else ``'xbox'``: SDL reports Xbox and Nintendo pads' A/B/X/Y by the
    letters printed on them."""
    name = (name or '').lower().strip()
    if 'xbox' in name:
        return 'xbox'
    sony = ('playstation', 'dualshock', 'dualsense', 'ps3', 'ps4', 'ps5', 'sony')
    # Android names a DualShock 4 only "Wireless Controller".
    if name == 'wireless controller' or any(word in name for word in sony):
        return 'playstation'
    return 'xbox'


#: What each family's pads call a button, where it is not its SDL name.
FACE_LABELS = {'xbox': {'back': 'View', 'start': 'Menu'},
               'playstation': {'a': 'Cross', 'b': 'Circle', 'x': 'Square', 'y': 'Triangle',
                               'back': 'Share', 'start': 'Options'}}


def button_label(action, pad_family, mapping=None):
    """What to call the pad button that does *action*, e.g. ``X``."""
    mapping = mapping or GamepadMapping()
    for button, mapped in mapping.button_actions.items():
        if mapped == action:
            return FACE_LABELS.get(pad_family, {}).get(button, button.upper()
                                                         if len(button) == 1 else button.title())
    return action.title()
