"""The engine's HUD prompts name the desktop's keyboard key ("[E] Open",
"[E] Pick up ..."). The player shows the button that does it on what the
player is using: the on-screen Use button, or the pad's (X, or Square).
"""

from .gamepad import button_label
from .state import ACTION_SCORES, ACTION_USE

KEYBOARD_USE = '[E]'


def prompt(text, device, pad_family='xbox'):
    """*text* with its key named for *device* (``touch``, ``gamepad`` or
    ``keyboard``); a prompt naming no key is unchanged."""
    if not text or KEYBOARD_USE not in text or device == 'keyboard':
        return text
    if device == 'gamepad':
        name = button_label(ACTION_USE, pad_family)
    else:
        name = 'Use'                    # the touch button's label
    return text.replace(KEYBOARD_USE, f'[{name}]')


def scores_button(device, pad_family='xbox'):
    """What shows the scoreboard on *device* (the touch button's label)."""
    if device == 'gamepad':
        return button_label(ACTION_SCORES, pad_family)
    return 'TAB' if device == 'keyboard' else 'SCORES'
