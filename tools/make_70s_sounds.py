"""Synthesise the 1970s office building's ambience into
``assets/sounds_1970s.fiopak``, and model the speakers you can see (a
ceiling PA grille, a teak hi-fi speaker) into
``assets/models_1970s_sounds.fiopak``.

    python tools/make_70s_sounds.py [--loose]

The building is deserted and the mood is calm and soothing: soft, close,
steady textures with nothing sharp, startling or alarming. Every sound is
made here with numpy from noise, sines and envelopes -- no recordings and
no real music (the radio plays an original tune written below) -- and every
one is a seamless loop: each component is periodic over the loop (tones
are snapped to a whole number of cycles, noise is shaped in the frequency
domain, which wraps round, and events wrap past the end onto the start),
and the loop is then rotated to begin at its quietest zero crossing, so the
first and last samples match.

The pack is a user pack (engine.asset_archives): its members are
``assets/sounds/1970s/<name>.wav`` and a Speaker names them by that path.
``--loose`` writes the files under ``assets/sounds/1970s/`` instead.

Placed in the map by tools/office_1970s_speakers.py.
"""

import io
import os
import sys
import wave
import zipfile

import numpy as np

RATE = 22050
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
PACK = os.path.join(ROOT, 'assets', 'sounds_1970s.fiopak')
FOLDER = 'assets/sounds/1970s'
_DATE = (1980, 1, 1, 0, 0, 0)


# ---------------------------------------------------------------- helpers

def secs(n):
    return int(round(n * RATE))


def snap(freq, n):
    """*freq* moved to the nearest whole number of cycles over *n* samples."""
    return max(1, round(freq * n / RATE)) * RATE / n


def tone(n, freq, phase=0.0):
    t = np.arange(n) / RATE
    return np.sin(2 * np.pi * snap(freq, n) * t + phase)


def lfo(n, cycles, phase=0.0):
    """A slow sine with a whole number of *cycles* over the loop, 0..1."""
    t = np.arange(n) / n
    return 0.5 + 0.5 * np.sin(2 * np.pi * cycles * t + phase)


def noise(n, rng, lo=20.0, hi=None, slope=0.0, peak_hz=None, q=1.0):
    """Periodic coloured noise: white noise shaped in the frequency domain
    (band *lo*..*hi*, smooth edges, 1/f**slope tilt, optional resonance)."""
    spec = np.fft.rfft(rng.standard_normal(n))
    f = np.fft.rfftfreq(n, 1.0 / RATE)
    f[0] = 1.0
    gain = f ** (-slope / 2.0)
    gain *= 1.0 / (1.0 + (lo / f) ** 4)
    if hi:
        gain *= 1.0 / (1.0 + (f / hi) ** 4)
    if peak_hz:
        gain *= 1.0 + 4.0 * np.exp(-((f - peak_hz) / (peak_hz / q)) ** 2)
    gain[0] = 0.0
    out = np.fft.irfft(spec * gain, n)
    return out / (np.abs(out).max() + 1e-12)


def lowpass(x, hi, lo=0.0):
    """Circular (periodic) band filter of a loop."""
    spec = np.fft.rfft(x)
    f = np.fft.rfftfreq(len(x), 1.0 / RATE)
    gain = 1.0 / (1.0 + (f / hi) ** 4)
    if lo:
        f[0] = 1.0
        gain *= 1.0 / (1.0 + (lo / f) ** 4)
    return np.fft.irfft(spec * gain, len(x))


def place(buf, event, at):
    """Add *event* into the loop *buf* at sample *at*, wrapping the end."""
    n = len(buf)
    idx = (np.arange(len(event)) + int(at)) % n
    np.add.at(buf, idx, event)


def env(n_attack, n_decay, n=None):
    """A smooth envelope: raised-cosine attack, exponential decay."""
    a = 0.5 - 0.5 * np.cos(np.linspace(0, np.pi, max(2, n_attack)))
    length = n if n is not None else n_decay * 6
    d = np.exp(-np.arange(length) / max(1.0, n_decay))
    d[-max(2, length // 8):] *= np.linspace(1, 0, max(2, length // 8))
    return np.concatenate([a, d])


def bump(n, centre, width):
    """A periodic gaussian bump (0..1) at sample *centre*, *width* samples."""
    i = np.arange(n)
    d = (i - centre + n / 2) % n - n / 2
    return np.exp(-0.5 * (d / width) ** 2)


def finish(x, peak):
    """Rotate to the quietest zero crossing and scale to *peak*."""
    x = x - x.mean()
    x = x / (np.abs(x).max() + 1e-12) * peak
    score = np.abs(x) + np.abs(np.roll(x, 1))
    start = int(np.argmin(score))
    return np.roll(x, -start)


def wav_bytes(x):
    pcm = np.clip(np.round(x * 32767), -32767, 32767).astype('<i2')
    out = io.BytesIO()
    with wave.open(out, 'wb') as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(RATE)
        w.writeframes(pcm.tobytes())
    return out.getvalue()


# ---------------------------------------------------------------- the sounds

def fluorescent_hum(rng):
    """A warm, gentle tube hum: 100 Hz (50 Hz mains, twice a cycle) and soft
    harmonics, a breath of ballast hiss, a slow shimmer."""
    n = secs(3.0)
    x = (tone(n, 100) + 0.45 * tone(n, 200, 0.3) + 0.18 * tone(n, 300, 1.1)
         + 0.07 * tone(n, 400, 2.0) + 0.25 * tone(n, 50, 0.7))
    x *= 0.92 + 0.08 * lfo(n, 2)
    x += 0.035 * noise(n, rng, 1500, 4000)
    return finish(x, 0.42)


def aircon_whoosh(rng):
    """Soft air moving through ducts: warm, low band noise that breathes."""
    n = secs(6.0)
    x = noise(n, rng, 50, 1400, slope=1.2)
    x *= 0.82 + 0.12 * lfo(n, 1) + 0.06 * lfo(n, 3, 1.3)
    x += 0.15 * noise(n, rng, 30, 120, slope=1.0)
    return finish(x, 0.45)


def clock_tick(rng):
    """A wall clock's quiet tick-tock: soft, rounded clicks once a second."""
    n = secs(4.0)
    x = np.zeros(n)
    for k in range(4):
        f = 2600 if k % 2 == 0 else 2200
        m = secs(0.05)
        t = np.arange(m) / RATE
        click = np.sin(2 * np.pi * f * t) + 0.5 * np.sin(2 * np.pi * f * 1.51 * t)
        body = 0.6 * np.sin(2 * np.pi * 900 * t)
        e = env(secs(0.0015), secs(0.006), m - secs(0.0015) + 2)[:m]
        ev = lowpass(np.concatenate([(click + body) * e, np.zeros(m)]), 4500)
        place(x, ev * (1.0 if k % 2 == 0 else 0.8), secs(0.5 + k))
    return finish(x, 0.3)


def rain_on_glass(rng):
    """Light rain pattering on the atrium glass, a soft wash of wind behind."""
    n = secs(8.0)
    x = 0.35 * noise(n, rng, 300, 3000, slope=0.8) * (0.8 + 0.2 * lfo(n, 1, 0.5))
    x += 0.30 * noise(n, rng, 120, 700, slope=1.0) * (0.6 + 0.4 * lfo(n, 2, 2.0))
    drops = np.zeros(n)
    for _ in range(int(8.0 * 55)):
        m = secs(0.03)
        f = rng.uniform(1600, 4200)
        t = np.arange(m) / RATE
        e = env(secs(0.0012), secs(rng.uniform(0.003, 0.008)), m)[:m]
        place(drops, np.sin(2 * np.pi * f * t) * e[:m] * rng.uniform(0.2, 1.0) ** 2,
              rng.integers(n))
    x += 0.5 * lowpass(drops, 5000) / (np.abs(drops).max() + 1e-9)
    return finish(x, 0.4)


def city_distant(rng):
    """The city far off through thick glass: a muffled low rumble that swells
    softly as traffic passes."""
    n = secs(8.0)
    x = noise(n, rng, 25, 380, slope=1.4)
    swell = 0.55 + sum(rng.uniform(0.15, 0.35) * bump(n, rng.integers(n), secs(rng.uniform(0.6, 1.4)))
                       for _ in range(5))
    x *= swell
    x += 0.10 * noise(n, rng, 200, 900, slope=1.0) * lfo(n, 2, 0.4)
    return finish(lowpass(x, 500), 0.45)


def vending_hum(rng):
    """A fridge or vending machine compressor: a soft, round low hum."""
    n = secs(3.0)
    x = tone(n, 49) + 0.5 * tone(n, 98, 0.4) + 0.2 * tone(n, 147, 1.0) + 0.06 * tone(n, 245, 0.2)
    x *= 0.9 + 0.1 * lfo(n, 3)
    x += 0.18 * noise(n, rng, 80, 500, slope=1.0)
    return finish(lowpass(x, 600), 0.4)


def water_cooler(rng):
    """An occasional gentle bubble rising through the water bottle, then a
    long hush. Mostly silence, so the pack keeps it small."""
    n = secs(12.0)
    x = np.zeros(n)
    t0 = secs(5.0)
    for k in range(5):
        m = secs(0.18)
        t = np.arange(m) / RATE
        f0 = rng.uniform(320, 520)
        f = f0 * (1.0 + 0.6 * t / t[-1])               # a bubble's rising pitch
        ph = 2 * np.pi * np.cumsum(f) / RATE
        e = env(secs(0.012), secs(0.035), m)[:m]
        place(x, np.sin(ph) * e * (1.0 - 0.12 * k), t0 + secs(0.16 * k + rng.uniform(0, 0.05)))
    wash = noise(n, rng, 150, 900, slope=1.0) * bump(n, t0 + secs(0.4), secs(0.35)) * 0.08
    x = lowpass(x + wash, 2500)
    x *= np.abs(x) > 1e-4 * np.abs(x).max()           # true silence between
    return finish(x, 0.35)


#: The radio's original tune: four bars of soft chords, a bass and a lazy
#: melody (semitones from A3 = 220 Hz). Written for this file.
_CHORDS = [  # (bass, chord tones)
    (-7, [3, 7, 10, 14]),     # D  - Fmaj7 colour over D: soft minor 9
    (-2, [2, 5, 9, 12]),      # G  - easy sus-ish
    (-9, [3, 7, 10, 15]),     # C  - major 7
    (-4, [3, 6, 10, 13]),     # F  - drifting
]
_MELODY = [  # (beat, semitone, beats long)
    (0, 15, 1.5), (1.5, 14, 0.5), (2, 12, 2),
    (4, 14, 1), (5, 17, 1), (6, 15, 2),
    (8, 19, 1.5), (9.5, 17, 0.5), (10, 15, 1), (11, 14, 1),
    (12, 12, 1), (13, 10, 1), (14, 12, 2),
    (16, 15, 1.5), (17.5, 17, 0.5), (18, 19, 2),
    (20, 17, 1), (21, 15, 1), (22, 14, 2),
    (24, 12, 1.5), (25.5, 14, 0.5), (26, 15, 1), (27, 10, 1),
    (28, 12, 3),
]


def _ep(n_total, start, freq, beats, beat, vel):
    """A soft electric-piano note, rendered into a loop-length buffer."""
    m = int(beats * beat + secs(1.2))
    t = np.arange(m) / RATE
    v = (np.sin(2 * np.pi * freq * t) + 0.25 * np.sin(2 * np.pi * 2 * freq * t)
         + 0.06 * np.sin(2 * np.pi * 3 * freq * t + 0.5))
    e = env(secs(0.008), secs(0.45), m)[:m]
    held = int(beats * beat)
    rel = np.ones(m)
    rel[held:] = np.exp(-np.arange(m - held) / secs(0.12))
    out = np.zeros(n_total)
    place(out, v * e * rel * vel * (1 + 0.04 * np.sin(2 * np.pi * 4.5 * t)), start)
    return out


def radio_easy(rng):
    """The lounge radio left on: a soft, warm, original easy-listening tune
    (two passes of the four chords), small-speaker tone and a little hiss."""
    bpm = 90.0
    beat = 60.0 / bpm * RATE
    bars = 8
    n = int(round(bars * 4 * beat))
    a3 = 220.0
    hz = lambda s: a3 * 2 ** (s / 12.0)
    x = np.zeros(n)
    for bar in range(bars):
        bass, chord = _CHORDS[bar % 4]
        at = int(bar * 4 * beat)
        for i, s in enumerate(chord):
            x += _ep(n, at + i * secs(0.012), hz(s - 12), 3.8, beat, 0.16)
            x += _ep(n, at + int(2 * beat) + i * secs(0.01), hz(s - 12), 1.8, beat, 0.10)
        for b in (0, 2.5):
            m = int(1.4 * beat)
            t = np.arange(m) / RATE
            f = hz(bass - 12)
            note = (np.sin(2 * np.pi * f * t) + 0.3 * np.sin(4 * np.pi * f * t)) * env(secs(0.01), secs(0.35), m)[:m]
            place(x, 0.32 * note, at + int(b * beat))
        for b in range(4):                              # a brushed snare, very soft
            m = secs(0.12)
            brush = rng.standard_normal(m) * env(secs(0.01), secs(0.03), m)[:m]
            place(x, 0.035 * brush * (1.0 if b % 2 else 0.5), at + int(b * beat))
    for beat_at, semi, length in _MELODY:
        x += _ep(n, int(beat_at * beat), hz(semi), length, beat, 0.24)
    x = lowpass(x, 3800, lo=160)                        # a small radio speaker
    x += 0.012 * noise(n, rng, 2000, 7000)
    return finish(x, 0.5)


def paper_rustle(rng):
    """Loose sheets stirring softly in the draught by an air-con vent."""
    n = secs(6.0)
    flap = np.zeros(n)
    for _ in range(7):
        c, w = rng.integers(n), secs(rng.uniform(0.18, 0.45))
        flutter = 0.6 + 0.4 * np.sin(2 * np.pi * rng.uniform(9, 16) * np.arange(n) / RATE) ** 2
        flap += rng.uniform(0.4, 1.0) * bump(n, c, w) * flutter
    x = noise(n, rng, 900, 6000, slope=0.6) * flap
    x += 0.25 * noise(n, rng, 60, 900, slope=1.2)       # the draught itself
    x = lowpass(x, 5500)
    return finish(x, 0.3)


def hall_machine_whir(rng):
    """The halls' machines running unattended: a soft, rhythmic fan whir and
    a quiet electronic hum, no beeps."""
    n = secs(4.0)
    fan = noise(n, rng, 180, 1800, slope=0.9, peak_hz=420, q=3.0)
    fan *= 0.75 + 0.25 * lfo(n, 8)                      # a slow, steady pulse (2 Hz)
    hum = 0.35 * tone(n, 100) + 0.12 * tone(n, 200) + 0.05 * tone(n, 1000, 0.4) * lfo(n, 4)
    x = fan + hum + 0.2 * noise(n, rng, 40, 160, slope=1.0)
    return finish(lowpass(x, 2500), 0.4)


def lift_hum(rng):
    """Lift machinery idling above the shaft: a low motor hum and a soft
    cable-room hush."""
    n = secs(3.0)
    x = tone(n, 75) + 0.4 * tone(n, 150, 0.6) + 0.15 * tone(n, 225, 1.4)
    x *= 0.88 + 0.12 * lfo(n, 2)
    x += 0.4 * noise(n, rng, 40, 400, slope=1.2)
    return finish(lowpass(x, 700), 0.4)


def reel_to_reel(rng):
    """A tape transport spooling unattended: the soft whir of turning reels
    and the capstan motor, gentle tape hiss, a quiet rhythmic flutter, and
    once a loop a soft, rounded click and clunk as it changes direction
    (the whir easing down and back up round it)."""
    n = secs(10.0)
    t = np.arange(n) / RATE
    change = secs(6.0)
    speed = 1.0 - 0.85 * bump(n, change, secs(0.45))    # spool down and up again
    reel_rot = lfo(n, 14)                                # the reels' slow turning
    whir = noise(n, rng, 250, 2600, slope=0.8, peak_hz=700, q=2.0) * (0.7 + 0.3 * reel_rot)
    flutter = 2 * np.pi * snap(6.0, n)
    motor = (np.sin(2 * np.pi * snap(120, n) * t + 0.4 * np.sin(flutter * t))
             + 0.3 * np.sin(2 * np.pi * snap(240, n) * t + 0.8 * np.sin(flutter * t)))
    hiss = noise(n, rng, 3000, 8000)
    x = speed * (0.55 * whir + 0.22 * motor) + 0.06 * hiss
    for at, f, level, decay in ((change - secs(0.5), 1800, 0.25, 0.004),
                                (change - secs(0.45), 90, 0.6, 0.06),
                                (change + secs(0.45), 1500, 0.18, 0.004),
                                (change + secs(0.5), 110, 0.4, 0.05)):
        m = secs(0.4)
        tt = np.arange(m) / RATE
        ev = np.sin(2 * np.pi * f * tt) * env(secs(0.004 if f > 500 else 0.012), secs(decay), m)[:m]
        place(x, level * lowpass(np.concatenate([ev, np.zeros(m)]), 2200), at)
    return finish(lowpass(x, 7000), 0.4)


# ---------------------------------------------------------------- the models
#
# The speakers you can see: a round ceiling PA loudspeaker grille for the
# corridors and the atrium, and a teak hi-fi speaker cabinet for the lounge.
# Fio units (about 1.8 cm), Y up, front +Z; flat-shaded, colour materials.

MODEL_PACK = os.path.join(ROOT, 'assets', 'models_1970s_sounds.fiopak')
MODEL_FOLDER = 'assets/models/1970s/sounds'
MTL_NAME = 'office_1970s_sounds.mtl'
MATERIALS = {
    # name: (Kd, Ks, Ns, roughness)
    'pa_rim_cream': ((0.86, 0.84, 0.78), 0.3, 40.0, 0.6),
    'pa_grille': ((0.62, 0.61, 0.58), 0.4, 60.0, 0.5),
    'pa_cone_dark': ((0.10, 0.10, 0.10), 0.1, 10.0, 0.9),
    'hifi_teak': ((0.45, 0.26, 0.13), 0.5, 150.0, 0.32),
    'hifi_cloth': ((0.24, 0.17, 0.11), 0.05, 4.0, 0.98),
    'hifi_plinth': ((0.08, 0.07, 0.06), 0.2, 20.0, 0.8),
    'hifi_badge': ((0.78, 0.76, 0.70), 0.8, 200.0, 0.25),
}


class Mesh:
    def __init__(self):
        self.groups = {}

    def tri(self, mat, a, b, c):
        a, b, c = (np.asarray(v, float) for v in (a, b, c))
        nrm = np.cross(b - a, c - a)
        ln = np.linalg.norm(nrm)
        if ln < 1e-9:
            return
        self.groups.setdefault(mat, []).append((a, b, c, nrm / ln))

    def quad(self, mat, a, b, c, d):
        self.tri(mat, a, b, c)
        self.tri(mat, a, c, d)

    def box(self, mat, lo, hi, skip=(), inward=False):
        (x0, y0, z0), (x1, y1, z1) = lo, hi
        faces = {
            'front': ((x0, y0, z1), (x1, y0, z1), (x1, y1, z1), (x0, y1, z1)),
            'back': ((x1, y0, z0), (x0, y0, z0), (x0, y1, z0), (x1, y1, z0)),
            'left': ((x0, y0, z0), (x0, y0, z1), (x0, y1, z1), (x0, y1, z0)),
            'right': ((x1, y0, z1), (x1, y0, z0), (x1, y1, z0), (x1, y1, z1)),
            'top': ((x0, y1, z1), (x1, y1, z1), (x1, y1, z0), (x0, y1, z0)),
            'bottom': ((x0, y0, z0), (x1, y0, z0), (x1, y0, z1), (x0, y0, z1)),
        }
        for k, f in faces.items():
            if k not in skip:
                self.quad(mat, *(f[::-1] if inward else f))

    def ring(self, mat, r0, r1, y, seg=32):
        """A flat annulus (or disc, *r0* 0) at height *y*, facing down."""
        for i in range(seg):
            a0, a1 = 2 * np.pi * i / seg, 2 * np.pi * (i + 1) / seg
            p = [(r * np.cos(a), y, r * np.sin(a)) for r, a in ((r0, a0), (r1, a0), (r1, a1), (r0, a1))]
            if r0 <= 0:
                self.tri(mat, p[0], p[1], p[2])
            else:
                self.quad(mat, p[0], p[1], p[2], p[3])

    def band(self, mat, r, y0, y1, outward=True, seg=32):
        """A vertical cylinder wall of radius *r* from *y0* to *y1*."""
        for i in range(seg):
            a0, a1 = 2 * np.pi * i / seg, 2 * np.pi * (i + 1) / seg
            p0, p1 = (r * np.cos(a0), y0, r * np.sin(a0)), (r * np.cos(a1), y0, r * np.sin(a1))
            q0, q1 = (r * np.cos(a0), y1, r * np.sin(a0)), (r * np.cos(a1), y1, r * np.sin(a1))
            if outward:
                self.quad(mat, p0, q0, q1, p1)
            else:
                self.quad(mat, p1, q1, q0, p0)

    def obj(self, name, comment):
        head = ['# ' + comment, '# Made by tools/make_70s_sounds.py (Fio units, Y up).',
                '# fio:up=y', 'mtllib ' + MTL_NAME, 'o ' + name]
        vs, vns, faces, k = [], [], [], 0
        for mat in sorted(self.groups):
            faces.append('usemtl ' + mat)
            for a, b, c, nrm in self.groups[mat]:
                for v in (a, b, c):
                    vs.append('v %.4f %.4f %.4f' % tuple(v))
                    vns.append('vn %.4f %.4f %.4f' % tuple(nrm))
                faces.append('f %d//%d %d//%d %d//%d' % (k + 1, k + 1, k + 2, k + 2, k + 3, k + 3))
                k += 3
        return ('\n'.join(head + vs + vns + faces) + '\n').encode()


def pa_ceiling_speaker():
    """A round ceiling PA loudspeaker: cream rim, ringed grille; its origin
    is on the ceiling and it hangs -Y."""
    m = Mesh()
    m.band('pa_rim_cream', 7.2, -0.9, 0.0)
    m.ring('pa_rim_cream', 6.0, 7.2, -0.9)
    m.band('pa_rim_cream', 6.0, -0.9, -0.6, outward=False)
    m.ring('pa_cone_dark', 0.0, 6.0, -0.6)
    for r in (1.6, 2.8, 4.0, 5.2):                      # the grille's rings
        m.band('pa_grille', r + 0.45, -0.75, -0.6)
        m.ring('pa_grille', r - 0.15, r + 0.45, -0.75)
        m.band('pa_grille', r - 0.15, -0.75, -0.6, outward=False)
    m.ring('pa_rim_cream', 0.0, 0.8, -0.8)              # the centre cap
    m.band('pa_rim_cream', 0.8, -0.8, -0.6)
    return m.obj('PA_Ceiling_Speaker_70s', 'Round ceiling PA loudspeaker grille; hangs -Y.')


def hifi_speaker():
    """A teak bookshelf hi-fi speaker cabinet with a brown cloth front,
    on a dark plinth; origin at the floor, front +Z."""
    m = Mesh()
    w, h, d, f = 10.0, 33.0, 8.5, 1.2
    y0, y1 = 2.0, 2.0 + h
    m.box('hifi_plinth', (-w + 0.8, 0.0, -d + 0.8), (w - 0.8, y0, d - 0.8))
    m.box('hifi_teak', (-w, y0, -d), (w, y1, d), skip=('front',))
    # The teak frame round the cloth, and the cloth set back a little.
    m.quad('hifi_teak', (-w, y0, d), (w, y0, d), (w, y0 + f, d), (-w, y0 + f, d))
    m.quad('hifi_teak', (-w, y1 - f, d), (w, y1 - f, d), (w, y1, d), (-w, y1, d))
    m.quad('hifi_teak', (-w, y0 + f, d), (-w + f, y0 + f, d), (-w + f, y1 - f, d), (-w, y1 - f, d))
    m.quad('hifi_teak', (w - f, y0 + f, d), (w, y0 + f, d), (w, y1 - f, d), (w - f, y1 - f, d))
    inset = d - 0.6
    m.box('hifi_teak', (-w + f, y0 + f, inset), (w - f, y1 - f, d), skip=('front', 'back'), inward=True)
    m.quad('hifi_cloth', (-w + f, y0 + f, inset), (w - f, y0 + f, inset),
           (w - f, y1 - f, inset), (-w + f, y1 - f, inset))
    m.box('hifi_badge', (-2.2, y0 + 2.4, inset), (2.2, y0 + 3.2, inset + 0.3))  # a plain metal badge
    return m.obj('HiFi_Speaker_70s', 'Teak hi-fi speaker cabinet, brown cloth front, front +Z.')


def mtl_bytes():
    out = ['# The 1970s office speakers (tools/make_70s_sounds.py).', '']
    for name in sorted(MATERIALS):
        kd, ks, ns, pr = MATERIALS[name]
        out += ['newmtl ' + name, 'Kd %.4f %.4f %.4f' % kd, 'Ks %.4f %.4f %.4f' % (ks, ks, ks),
                'Ns %.1f' % ns, 'Pr %.3f' % pr, 'Pm 0.000', 'd 1.0', 'illum 2', '']
    return '\n'.join(out).encode()


MODELS = {'PA_Ceiling_Speaker_70s': pa_ceiling_speaker, 'HiFi_Speaker_70s': hifi_speaker}


def model_member(name):
    return '%s/%s.obj' % (MODEL_FOLDER, name)


def build_models():
    out = {model_member(name): fn() for name, fn in MODELS.items()}
    out['%s/%s' % (MODEL_FOLDER, MTL_NAME)] = mtl_bytes()
    return out


SOUNDS = {
    'fluorescent_hum': fluorescent_hum,
    'aircon_whoosh': aircon_whoosh,
    'clock_tick': clock_tick,
    'rain_on_glass': rain_on_glass,
    'city_distant': city_distant,
    'vending_hum': vending_hum,
    'water_cooler': water_cooler,
    'radio_easy': radio_easy,
    'paper_rustle': paper_rustle,
    'hall_machine_whir': hall_machine_whir,
    'lift_hum': lift_hum,
    'reel_to_reel': reel_to_reel,
}


def member(name):
    return '%s/%s.wav' % (FOLDER, name)


def build():
    """``{member: wav bytes}`` for every sound, the same bytes every run."""
    out = {}
    for i, (name, fn) in enumerate(sorted(SOUNDS.items())):
        rng = np.random.default_rng(1978 + i)
        out[member(name)] = wav_bytes(fn(rng))
    return out


def write_pack(data, path=PACK):
    temporary = path + '.tmp'
    with zipfile.ZipFile(temporary, 'w', zipfile.ZIP_DEFLATED, compresslevel=9) as pack:
        for name in sorted(data):
            info = zipfile.ZipInfo(name, date_time=_DATE)
            info.external_attr = 0o644 << 16
            info.compress_type = zipfile.ZIP_DEFLATED
            pack.writestr(info, data[name])
    with zipfile.ZipFile(temporary) as pack:
        for name, payload in data.items():
            if pack.read(name) != payload:
                raise RuntimeError('%s: read back differs' % name)
    os.replace(temporary, path)


def main(argv):
    data = build()
    if '--loose' in argv:
        for name, payload in data.items():
            path = os.path.join(ROOT, *name.split('/'))
            os.makedirs(os.path.dirname(path), exist_ok=True)
            with open(path, 'wb') as handle:
                handle.write(payload)
    else:
        write_pack(data)
    write_pack(build_models(), MODEL_PACK)
    raw = sum(len(v) for v in data.values())
    size = os.path.getsize(PACK) if os.path.exists(PACK) else raw
    for name in sorted(data):
        print('%-40s %7.1f KB %5.1f s' % (name, len(data[name]) / 1024.0, (len(data[name]) - 44) / 2.0 / RATE))
    print('%d sounds, %.2f MB raw, pack %.2f MB' % (len(data), raw / 1048576.0, size / 1048576.0))


if __name__ == '__main__':
    main(sys.argv[1:])
