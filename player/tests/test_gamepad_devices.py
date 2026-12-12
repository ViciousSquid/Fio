"""Gamepads on Android: every button does what it says, the touch controls
step aside while a pad is used, prompts name the right button, and the
menus work from the pad."""
from types import SimpleNamespace

import pygame
from PIL import Image

from player.input import prompts
from player.input.gamepad import (GamepadMapping, MenuNavigation, SDL_BUTTONS, XINPUT_BUTTONS,
                                  apply_gamepad, button_label, controller_snapshot, family,
                                  in_use, joystick_snapshot)
from player.input.state import (ACTION_CROUCH, ACTION_JUMP, ACTION_PAUSE, ACTION_RESTART,
                                ACTION_SCORES, ACTION_SPRINT, ACTION_USE, ACTION_WEAPON,
                                InputState)
from player.platform.android import AndroidHost
from player.platform.base import FrameCallbacks, HostConfig


class Joystick:
    """A bare SDL joystick with *pressed* button numbers held."""

    def __init__(self, pressed=(), axes=(0., 0., 0., 0., -1., -1.), hat=(0, 0)):
        self.pressed, self.axes, self.hat = set(pressed), axes, hat

    def get_numaxes(self):
        return len(self.axes)

    def get_axis(self, index):
        return self.axes[index]

    def get_numbuttons(self):
        return 15

    def get_button(self, index):
        return index in self.pressed

    def get_numhats(self):
        return 1

    def get_hat(self, index):
        return self.hat


def actions(snap):
    state = InputState()
    state.begin_frame()
    apply_gamepad(state, snap, GamepadMapping())
    return {action for action in (ACTION_JUMP, ACTION_USE, ACTION_CROUCH, ACTION_SPRINT,
                                  ACTION_PAUSE, ACTION_WEAPON, ACTION_SCORES, ACTION_RESTART)
            if state.is_down(action)}


def test_android_joystick_buttons_are_read_in_sdl_order():
    """Android numbers a pad's buttons in SDL's order: Start is 6, Select 4,
    the stick clicks 7 and 8. Read in XInput's order, Start opened the
    scoreboard and a left-stick click paused."""
    def press(button):
        return actions(joystick_snapshot(Joystick({SDL_BUTTONS.index(button)}), android=True))
    assert press('start') == {ACTION_PAUSE}
    assert press('back') == {ACTION_SCORES}
    assert press('leftstick') == {ACTION_SPRINT}
    assert press('rightstick') == set()
    assert press('leftshoulder') == {ACTION_RESTART}           # after a match only
    for button, action in (('a', ACTION_JUMP), ('b', ACTION_CROUCH),
                           ('x', ACTION_USE), ('y', ACTION_WEAPON)):
        assert press(button) == {action}
    # Windows' XInput order is unchanged.
    assert actions(joystick_snapshot(Joystick({XINPUT_BUTTONS.index('start')}), android=False)) == {ACTION_PAUSE}


def test_a_known_pad_is_read_by_button_name():
    """SDL's game-controller API names buttons, whatever the pad's numbers."""
    held = {pygame.CONTROLLER_BUTTON_START, pygame.CONTROLLER_BUTTON_DPAD_DOWN}
    axes = {pygame.CONTROLLER_AXIS_LEFTY: -32768, pygame.CONTROLLER_AXIS_TRIGGERRIGHT: 32767}
    pad = SimpleNamespace(get_button=lambda b: b in held, get_axis=lambda a: axes.get(a, 0))
    snap = controller_snapshot(pad, pygame)
    assert snap.buttons['start'] and snap.buttons['dpdown'] and not snap.buttons['back']
    assert snap.left_y == -1.0 and snap.right_trigger == 1.0 and snap.left_trigger == 0.0
    assert actions(snap) >= {ACTION_PAUSE}


def test_a_resting_pad_is_not_in_use():
    mapping = GamepadMapping()
    drift = joystick_snapshot(Joystick(axes=(.05, -.08, .1, 0., -1., -1.)), android=True)
    assert not in_use(drift, mapping)
    assert in_use(joystick_snapshot(Joystick({0}), android=True), mapping)
    assert in_use(joystick_snapshot(Joystick(axes=(.9, 0., 0., 0., -1., -1.)), android=True), mapping)
    assert in_use(joystick_snapshot(Joystick(hat=(0, 1)), android=True), mapping)


def test_menu_moves_are_one_per_press():
    nav = MenuNavigation()

    def snap(**buttons):
        return SimpleNamespace(buttons=buttons, left_x=0., left_y=buttons.pop('y', 0.))
    assert nav.events(snap(dpdown=True)) == ['down']
    assert nav.events(snap(dpdown=True)) == []                  # held: no repeat
    assert nav.events(snap(a=True)) == ['accept']
    assert nav.events(snap(y=.9)) == ['down']                   # stick down
    assert nav.events(snap(y=.4)) == []                         # still pushed
    assert nav.events(snap(y=.0)) == []
    assert nav.events(snap(y=-.9, b=True)) == ['up', 'back']


class Pad:
    name = 'Xbox Wireless Controller'


def android_host(events=()):
    host = AndroidHost(HostConfig(), FrameCallbacks())
    queue = list(events)
    host._pg = SimpleNamespace(FINGERDOWN=1792, FINGERMOTION=1794, FINGERUP=1793, QUIT=256,
                               event=SimpleNamespace(get=lambda: [queue.pop(0)] if queue else []))
    host.width, host.height = 1000, 500
    return host


def test_using_a_pad_hides_the_touch_controls_until_the_screen_is_touched():
    host = android_host([SimpleNamespace(type=1792, x=.5, y=.5, finger_id=1)])
    assert host.input_device == 'touch'
    host._joysticks = [(Joystick(), False)]
    host._read_gamepads()                                       # resting: no change
    assert host.input_device == 'touch'
    host.touch.move_stick.origin = (10., 10.)
    host._joysticks = [(Joystick({SDL_BUTTONS.index('a')}), False)]
    host._read_gamepads()
    assert host.input_device == 'gamepad'
    assert host.touch.move_stick.origin is None                 # the touch stick let go
    host._pump_events()                                         # a finger down
    assert host.input_device == 'touch'


def test_prompts_name_the_button_on_what_the_player_uses():
    assert prompts.prompt('[E] Open', 'touch') == '[Use] Open'
    assert prompts.prompt('[E] Pick up Shotgun', 'gamepad', 'xbox') == '[X] Pick up Shotgun'
    assert prompts.prompt('[E] Open', 'gamepad', 'playstation') == '[Square] Open'
    assert prompts.prompt('[E] Open', 'keyboard') == '[E] Open'
    assert prompts.prompt('Locked', 'gamepad') == 'Locked'
    assert prompts.scores_button('gamepad', 'xbox') == 'View'
    assert prompts.scores_button('gamepad', 'playstation') == 'Share'
    assert prompts.scores_button('touch') == 'SCORES'
    assert family('DualSense Wireless Controller') == 'playstation'
    assert family('Wireless Controller') == 'playstation'       # how Android names a DS4
    assert family('Xbox Wireless Controller') == family('Pro Controller') == 'xbox'
    assert button_label(ACTION_PAUSE, 'xbox') == 'Menu'


def menu_app(world=True):
    from player.app import FioPlayerApp
    app = FioPlayerApp(None)
    app.world = SimpleNamespace() if world else None
    app._paused = True
    app.host = SimpleNamespace(input_device='gamepad', request_quit=lambda: None)
    return app


def test_a_pad_works_the_pause_menu():
    app = menu_app()
    keys = app._menu_keys()
    assert keys[0] == 'resume' and keys[-2:] == ['open', 'exit']
    assert app.menu_focus() == 'resume'
    app._navigate_menu('down')
    assert app.menu_focus() == keys[1]
    app._navigate_menu('up')
    app._navigate_menu('up')
    assert app.menu_focus() == 'exit'                           # wraps
    app._navigate_menu('down')
    app._navigate_menu('accept')                                # Resume
    assert not app._paused
    app._paused = True
    app._navigate_menu('back')                                  # B: back to the game
    assert not app._paused


def test_the_touch_controls_are_hidden_while_a_pad_is_used():
    app = menu_app()
    app.config.show_touch_controls = True
    assert not app.touch_controls_shown()
    app.host.input_device = 'touch'
    assert app.touch_controls_shown()


def test_the_pad_s_choice_is_outlined_on_the_menu():
    from player.menu import root_page
    from player.render.renderer import paint_menu
    plain, focused = (Image.new('RGBA', (1200, 540)) for _ in range(2))
    paint_menu(plain, root_page(True))
    paint_menu(focused, root_page(True), 'open')
    orange = (240, 128, 0, 255)
    assert orange not in set(plain.getdata()) and orange in set(focused.getdata())
