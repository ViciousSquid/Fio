"""A sky never snaps: it fades in, fades out, and blends into another.

The view names the sky it wants each frame (the Primary PlayerStart's
panorama, or a sky cycle's). :class:`SkyFade` turns a change of it into what
the renderer is told, over :data:`FADE_SECONDS`:

* none to a sky: the sky is the base panorama, its opacity over the clear
  colour rising from 0 to 1 (``set_background_opacity``);
* a sky to none: the opacity falls to 0, then the base is let go;
* one sky to another: the new one fades in over the old
  (``set_background_blend``), then becomes the base.

A fade waits for its panorama: it does not run on while the picture is still
being decoded, so it is seen from its start. A frame that took long (a load)
moves a fade on by at most :data:`MAX_STEP`, so a hitch never jumps one. A
change of mind part way runs back from where it is: the sky fading in fades
out again before another takes its place.
"""

from __future__ import annotations

import time

#: How long a sky takes to fade in, out, or into another.
FADE_SECONDS = 1.5
#: The most of a second a single frame moves a fade on.
MAX_STEP = 1.0 / 30.0


class SkyFade:
    """The base panorama, the one fading in over it and how far, and the
    base's opacity: what the renderer draws for a wanted sky that changes."""

    def __init__(self, seconds=FADE_SECONDS, clock=time.perf_counter):
        self.seconds = float(seconds)
        self.clock = clock
        self.base = ""            # the panorama drawn
        self.opacity = 0.0        # how much of it is seen over the clear colour
        self.next = ""            # the panorama fading in over it, or ""
        self.blend = 0.0          # how far (0..1)
        self._last = None

    @property
    def steady(self):
        """Whether nothing is fading (the wanted sky is simply shown)."""
        return not self.next and self.opacity == (1.0 if self.base else 0.0)

    def adopt(self, target):
        """Take *target* as the base at once, as it is already on screen: a
        sky cycle's own fade ended on it (the cycle blended it in)."""
        if not self.next:
            self.base = str(target or "").strip()

    def snap(self, target):
        """Show *target* at once, with no fade (a renderer starting over)."""
        self.base = str(target or "").strip()
        self.opacity = 1.0 if self.base else 0.0
        self.next, self.blend = "", 0.0
        self._last = None

    def update(self, target, base_ready=True, next_ready=True):
        """Move the fades on toward *target* (``""``: no sky) by the time
        since the last call. *base_ready*: the base panorama is loaded (a
        fade-in waits until it is); *next_ready*: the one fading in is.
        Returns ``(base, opacity, next, blend)``."""
        target = str(target or "").strip()
        now = self.clock()
        step = 0.0 if self._last is None else max(0.0, min(MAX_STEP, now - self._last))
        self._last = now
        amount = step / self.seconds if self.seconds > 0.0 else 1.0

        if self.next:
            if target == self.next:
                if next_ready:
                    self.blend = min(1.0, self.blend + amount)
                if self.blend >= 1.0:          # the fade is over: it is the sky
                    self.base, self.next, self.blend = self.next, "", 0.0
            else:
                # Wanted no longer: back out of the fade from where it is.
                self.blend = max(0.0, self.blend - amount)
                if self.blend <= 0.0:
                    self.next, self.blend = "", 0.0
        elif target and self.base and target != self.base:
            if self.opacity > 0.0:
                self.next, self.blend = target, 0.0
            else:
                self.base = target              # nothing seen: nothing to blend

        if target:
            if not self.base:
                self.base, self.opacity = target, 0.0
            if base_ready:
                self.opacity = min(1.0, self.opacity + amount)
        elif not self.next:                     # a fade backed out of first
            self.opacity = max(0.0, self.opacity - amount)
            if self.opacity <= 0.0:
                self.base = ""
        return self.base, self.opacity, self.next, self.blend
