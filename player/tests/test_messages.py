"""The message lines a world shows (logic_command ``message`` commands and
cutscene messages), which the player drew nowhere."""
from types import SimpleNamespace

from PIL import Image

from player import messages
from player.messages import LIFETIME, Messages, parse_command


class Clock:
    def __init__(self):
        self.now = 100.0

    def __call__(self):
        return self.now


def world(commands=(), cinematic=()):
    commands, cinematic = list(commands), list(cinematic)

    def drain(items):
        taken = list(items)
        items.clear()
        return taken
    return SimpleNamespace(
        game_state=SimpleNamespace(consume_console_commands=lambda: drain(commands)),
        logic=SimpleNamespace(cutscene_runtime=SimpleNamespace(
            consume_cinematic_messages=lambda: drain(cinematic))))


def test_message_commands_are_parsed_as_the_console_does():
    assert parse_command('message "Ride the platform...      "') == ('message', 'Ride the platform...')
    assert parse_command("message2 '        ...get the shotgun'") == ('message2', '...get the shotgun')
    assert parse_command('MESSAGE3 SHOTGUN!') == ('message3', 'SHOTGUN!')
    assert parse_command('message ""') is None
    assert parse_command('god 1') is None


def test_a_world_s_commands_and_cutscene_messages_are_shown():
    clock = Clock()
    shown = Messages(clock)
    shown.take(world(['message "Ride the platform"', 'message2 "...get the shotgun"', 'save slot1'],
                     [('message', 'ViciousSquid presents')]))
    clock.now += 2
    assert shown.visible() == (('message', 'Ride the platform', 1.0),
                               ('message2', '...get the shotgun', 1.0))
    assert shown.unhandled == ['save slot1']
    # The cutscene's message waits its turn on line one.
    clock.now += LIFETIME - 2
    assert shown.visible() == ()            # it starts, faded out
    clock.now += 2
    assert shown.visible() == (('message', 'ViciousSquid presents', 1.0),)
    clock.now += LIFETIME
    assert shown.visible() == ()


def test_messages_fade_in_steps_and_are_cut_to_fifty_characters():
    clock = Clock()
    shown = Messages(clock)
    shown.show('message3', 'x' * 80)
    assert shown.visible() == ()            # fully faded out as it starts
    clock.now += .5
    (_line, text, opacity), = shown.visible()
    assert text == 'x' * 50 and opacity == round(.5 / 1.25 * 8) / 8
    clock.now += 3
    assert shown.visible()[0][2] == 1.0
    clock.now = 100 + LIFETIME - .01
    assert shown.visible() == ()        # faded to nothing


def test_messages_are_painted_above_the_touch_controls():
    canvas = Image.new('RGBA', (1200, 540), (0, 0, 0, 0))
    messages.paint(canvas, (('message', 'Ride the platform', 1.0),
                            ('message3', 'SHOTGUN!', .5)))
    box = canvas.getbbox()
    assert box is not None
    left, top, right, bottom = box
    assert bottom <= 540 * .72 and left > 300 and right < 900
    # Grey text, as on the desktop.
    assert (200, 200, 200, 255) in set(canvas.getdata())
