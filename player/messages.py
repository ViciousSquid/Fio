"""The three on-screen message lines a world can show (``message``,
``message2``, ``message3``), as the desktop's play view shows them
(``engine.view_messages``), without Qt.

A world shows them two ways, and on the desktop both reach the view:

* a ``logic_command`` entity runs the console command ``message "text"``
  (``message2``, ``message3``): the logic queues it on the game state
  (``queue_console_command``) and the view runs it;
* a cutscene's message events (``cutscene_runtime.consume_cinematic_messages``).

The player has no console, so :meth:`Messages.take` drains both every frame
and keeps the message commands; any other queued command is reported once
and dropped, as the player has always dropped them.

Each line shows one message for seven seconds, fading in and out, and
queues the next behind it; a message is at most 50 characters.
"""

from __future__ import annotations

from collections import deque
import time

#: How long a message is on screen, seconds (fades included).
LIFETIME = 7.0
#: The fade in and out of each line, seconds: message3 fades slower.
FADES = {'message': 1.0, 'message2': 1.0, 'message3': 1.25}
LINES = tuple(FADES)
#: Opacity is drawn in this many steps, so a fade repaints the HUD a few
#: times rather than every frame.
OPACITY_STEPS = 8
MAX_LENGTH = 50


def parse_command(command):
    """``(line, text)`` for a message command (``message2 "Hi"``), else None."""
    name, _, args = str(command).strip().partition(' ')
    name = name.lower()
    if name not in FADES:
        return None
    text = args.strip()
    if len(text) >= 2 and text[0] in '"\'' and text[-1] == text[0]:
        text = text[1:-1].strip()
    return (name, text) if text else None


class Messages:
    def __init__(self, clock=time.perf_counter):
        self.clock = clock
        self._current = {}                       # line -> (text, started)
        self._queues = {line: deque() for line in LINES}
        self.unhandled = []                      # commands the player does not run

    def clear(self):
        self._current.clear()
        for queue in self._queues.values():
            queue.clear()

    def show(self, line, text):
        """Show *text* on *line*, behind any message already there."""
        line = line if line in FADES else 'message'
        text = str(text).strip()[:MAX_LENGTH]
        if not text:
            return
        if line in self._current or self._queues[line]:
            self._queues[line].append(text)
        else:
            self._current[line] = (text, self.clock())

    def take(self, world):
        """Drain *world*'s queued message commands and cutscene messages."""
        for command in world.game_state.consume_console_commands():
            parsed = parse_command(command)
            if parsed:
                self.show(*parsed)
            elif command not in self.unhandled:
                self.unhandled.append(command)
                print(f'[Messages] not run in the player: {command}', flush=True)
        for line, text in world.logic.cutscene_runtime.consume_cinematic_messages():
            self.show(line, text)

    def visible(self):
        """``((line, text, opacity), ...)`` to draw now, opacity stepped."""
        now = self.clock()
        shown = []
        for line in LINES:
            current = self._current.get(line)
            if current is None:
                continue
            text, started = current
            elapsed = now - started
            if elapsed >= LIFETIME:
                if not self._queues[line]:
                    del self._current[line]
                    continue
                text, started = self._queues[line].popleft(), now
                self._current[line] = (text, started)
                elapsed = 0.0
            fade = FADES[line]
            opacity = min(1.0, elapsed / fade, (LIFETIME - elapsed) / fade)
            opacity = round(max(0.0, opacity) * OPACITY_STEPS) / OPACITY_STEPS
            if opacity > 0:
                shown.append((line, text, opacity))
        return tuple(shown)


#: Where each line sits in the stack: message is the top row, message3 the
#: bottom, as on the desktop.
STACK_SLOT = {'message': 2, 'message2': 1, 'message3': 0}
FONTS = {'message': 'Fio UI Bold', 'message2': 'Fio UI Bold', 'message3': 'Rushford Clean'}


def paint(canvas, shown):
    """Draw the visible messages: grey with a black shadow, as the desktop
    does, centred above the touch controls (the desktop's stack sits at the
    bottom of the view, where a phone has its buttons)."""
    if not shown:
        return
    from PIL import Image, ImageDraw
    from engine.decal_text import _load_font
    width, height = canvas.size
    size = max(16, height // 30)
    row = round(size * 1.5)
    bottom = height * .70
    for line, text, opacity in shown:
        font = _load_font(FONTS[line], round(size * (1.25 if line == 'message3' else 1)))
        left, top, right, base = ImageDraw.Draw(canvas).textbbox((0, 0), text, font=font, anchor='ls')
        layer = Image.new('RGBA', (right - left + 4, base - top + 4), (0, 0, 0, 0))
        draw = ImageDraw.Draw(layer)
        origin = (-left, -top)
        draw.text((origin[0] + 2, origin[1] + 2), text, font=font, anchor='ls', fill=(0, 0, 0, 255))
        draw.text(origin, text, font=font, anchor='ls', fill=(200, 200, 200, 255))
        alpha = round(255 * opacity)
        if alpha < 255:
            layer.putalpha(layer.getchannel('A').point(lambda a: a * alpha // 255))
        x = round(width / 2 - layer.width / 2)
        y = round(bottom - row * STACK_SLOT[line] + top)
        canvas.alpha_composite(layer, (max(0, x), max(0, y)))
