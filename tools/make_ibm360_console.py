"""Build ``assets/models/ibm360/ibm360_control_console.obj``: a System/360-era
system control console, in detail.

Modelled after the large-system consoles of the period: a black base on four
swivel casters carries a sloped housing with aluminium sides faced in clear
acrylic. The sloped front is the control panel:

* the upper three quarters are lamp fields on separate grey plates -- a top
  band of warm, red and red/amber lamps, then registers in rows of eight or
  nine, every row with its engraved legend strip above it;
* the lower quarter holds the controls: on the left the power and marginal
  check lamps, four rotary selectors and the manual-select switches; in the
  middle the address dials, rotary switches, a bank of sixteen toggles and
  the coloured operator buttons; to the right three banks of data-entry
  toggles with their lamps, and the interrupt/load buttons and selectors.

A name plate stands above the housing on two chrome posts. Every lamp is lit
or dark by a fixed pattern, so the model is the same each time it is built.

Y-up, centimetres (Fio units), the front -Z like the other machines, the
casters on y = 0. Its materials are in ``ibm360_control_console.mtl`` (PBR
roughness/metalness and lamp emission for HD_High; Classic reads the colours).

    python tools/make_ibm360_console.py [OUT_DIR]
    (default: into assets/models_IBM360.fiopak; with OUT_DIR, loose files there)
"""

from __future__ import annotations

import math
import os
import sys

NAME = 'ibm360_control_console'
FOLDER = 'ibm360/'

MTL = '''# System/360-era system control console -- Fio / Wavefront materials
newmtl panel
Ka 0.10 0.11 0.10
Kd 0.55 0.57 0.53
Ks 0.10 0.10 0.10
Pr 0.70
newmtl panel_seam
Ka 0.03 0.03 0.03
Kd 0.20 0.21 0.20
Pr 0.85
newmtl housing
Ka 0.10 0.10 0.10
Kd 0.50 0.51 0.49
Pr 0.60
newmtl legend
Ka 0.15 0.15 0.15
Kd 0.90 0.90 0.86
Pr 0.80
newmtl legend_black
Ka 0.01 0.01 0.01
Kd 0.06 0.06 0.06
Pr 0.80
newmtl lamp_on
Ka 0.40 0.34 0.20
Kd 1.00 0.90 0.62
Ke 0.95 0.78 0.40
Pr 0.30
newmtl lamp_off
Ka 0.05 0.05 0.04
Kd 0.30 0.29 0.25
Pr 0.35
newmtl lamp_red_on
Ka 0.30 0.04 0.04
Kd 0.95 0.18 0.14
Ke 0.80 0.08 0.05
Pr 0.30
newmtl lamp_red_off
Ka 0.06 0.02 0.02
Kd 0.36 0.10 0.09
Pr 0.35
newmtl lamp_amber_on
Ka 0.35 0.22 0.04
Kd 1.00 0.70 0.22
Ke 0.90 0.55 0.10
Pr 0.30
newmtl knob
Ka 0.02 0.02 0.02
Kd 0.08 0.08 0.08
Ks 0.30 0.30 0.30
Pr 0.35
newmtl chrome
Ka 0.20 0.20 0.20
Kd 0.78 0.79 0.80
Ks 0.90 0.90 0.90
Pr 0.15
Pm 1.00
newmtl aluminium
Ka 0.18 0.18 0.18
Kd 0.70 0.72 0.73
Ks 0.50 0.50 0.50
Pr 0.35
Pm 0.90
newmtl acrylic
Ka 0.10 0.11 0.11
Kd 0.82 0.88 0.88
Ks 0.80 0.80 0.80
Pr 0.05
d 0.35
newmtl switch
Ka 0.01 0.01 0.01
Kd 0.05 0.05 0.05
Ks 0.40 0.40 0.40
Pr 0.30
newmtl switch_white
Ka 0.18 0.18 0.18
Kd 0.92 0.92 0.88
Pr 0.40
newmtl button_blue
Ka 0.03 0.10 0.18
Kd 0.30 0.62 0.86
Pr 0.40
newmtl button_red
Ka 0.15 0.02 0.02
Kd 0.82 0.12 0.10
Pr 0.40
newmtl button_white
Ka 0.18 0.18 0.18
Kd 0.93 0.93 0.90
Pr 0.40
newmtl button_green
Ka 0.02 0.10 0.06
Kd 0.08 0.48 0.32
Pr 0.40
newmtl base
Ka 0.01 0.01 0.01
Kd 0.035 0.035 0.038
Ks 0.15 0.15 0.15
Pr 0.55
newmtl rubber
Ka 0.01 0.01 0.01
Kd 0.12 0.12 0.12
Pr 0.90
newmtl steel
Ka 0.12 0.12 0.12
Kd 0.55 0.56 0.57
Ks 0.50 0.50 0.50
Pr 0.40
Pm 0.90
newmtl sign
Ka 0.01 0.01 0.01
Kd 0.07 0.07 0.07
Ks 0.30 0.30 0.30
Pr 0.40
'''


# ---------------------------------------------------------------------------
# Mesh
# ---------------------------------------------------------------------------

def _sub(a, b):
    return (a[0] - b[0], a[1] - b[1], a[2] - b[2])


def _add(a, b):
    return (a[0] + b[0], a[1] + b[1], a[2] + b[2])


def _mul(a, k):
    return (a[0] * k, a[1] * k, a[2] * k)


def _dot(a, b):
    return a[0] * b[0] + a[1] * b[1] + a[2] * b[2]


def _cross(a, b):
    return (a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0])


def _unit(a):
    length = math.sqrt(_dot(a, a))
    return _mul(a, 1.0 / length)


class Frame:
    """A placement: local ``(a, b, c)`` is ``origin + a*x + b*y + c*z``."""

    def __init__(self, origin=(0.0, 0.0, 0.0), x=(1.0, 0.0, 0.0), y=(0.0, 1.0, 0.0),
                 z=(0.0, 0.0, 1.0)):
        self.origin, self.x, self.y, self.z = origin, x, y, z

    def point(self, a, b, c):
        return _add(self.origin, _add(_mul(self.x, a), _add(_mul(self.y, b), _mul(self.z, c))))

    def at(self, a, b, c):
        """The same axes, moved to local ``(a, b, c)``."""
        return Frame(self.point(a, b, c), self.x, self.y, self.z)

    def tilted(self, degrees):
        """Turned about its x axis: +y towards -z by *degrees*."""
        t = math.radians(degrees)
        y = _add(_mul(self.y, math.cos(t)), _mul(self.z, -math.sin(t)))
        z = _add(_mul(self.y, math.sin(t)), _mul(self.z, math.cos(t)))
        return Frame(self.origin, self.x, y, z)


WORLD = Frame()


class Mesh:
    """Convex solids, each face wound to face away from its solid's middle."""

    def __init__(self):
        self.vertices = []
        self.objects = []        # [(name, [(material, [vertex numbers])])]

    def part(self, name):
        self.objects.append((name, []))

    def solid(self, material, points, faces):
        """A convex solid of *points*; *faces* index into them."""
        base = len(self.vertices)
        self.vertices += points
        middle = _mul(tuple(map(sum, zip(*points))), 1.0 / len(points))
        out = self.objects[-1][1]
        for face in faces:
            corners = [points[i] for i in face]
            centre = _mul(tuple(map(sum, zip(*corners))), 1.0 / len(corners))
            normal = (0.0, 0.0, 0.0)
            for i in range(len(corners)):
                normal = _add(normal, _cross(corners[i], corners[(i + 1) % len(corners)]))
            if _dot(normal, _sub(centre, middle)) < 0:
                face = face[::-1]
                normal = _mul(normal, -1.0)
            out.append((material, [base + i + 1 for i in face]))

    def box(self, material, lo, hi, frame=WORLD, back=False):
        """A box from local *lo* to *hi*; without *back*, its +z face (the
        one against the panel) is left out."""
        (a0, b0, c0), (a1, b1, c1) = lo, hi
        points = [frame.point(a, b, c) for a, b, c in
                  ((a0, b0, c0), (a1, b0, c0), (a1, b1, c0), (a0, b1, c0),
                   (a0, b0, c1), (a1, b0, c1), (a1, b1, c1), (a0, b1, c1))]
        faces = [(0, 3, 2, 1), (4, 5, 6, 7), (0, 4, 7, 3), (1, 2, 6, 5), (0, 1, 5, 4), (3, 7, 6, 2)]
        if not back:
            faces.remove((4, 5, 6, 7))
        self.solid(material, points, faces)

    def cylinder(self, material, frame, radius, c0, c1, sides=12, back=False, turn=0.0,
                 radius_back=None):
        """A cylinder round the frame's local z axis, from z = *c0* to *c1*
        (the *c0* end is the front)."""
        radius_back = radius if radius_back is None else radius_back
        points = []
        for r, c in ((radius, c0), (radius_back, c1)):
            for i in range(sides):
                t = 2.0 * math.pi * (i + turn) / sides
                points.append(frame.point(r * math.cos(t), r * math.sin(t), c))
        faces = [tuple(range(sides))]
        if back:
            faces.append(tuple(range(sides, 2 * sides)))
        faces += [(i, (i + 1) % sides, sides + (i + 1) % sides, sides + i) for i in range(sides)]
        self.solid(material, points, faces)

    def prism(self, material, outline, x0, x1):
        """*outline* ``[(z, y)]`` (convex), stretched along x from *x0* to *x1*."""
        n = len(outline)
        points = [(x, y, z) for x in (x0, x1) for z, y in outline]
        faces = [tuple(range(n)), tuple(range(n, 2 * n))]
        faces += [(i, (i + 1) % n, n + (i + 1) % n, n + i) for i in range(n)]
        self.solid(material, points, faces)

    def text(self, name=None, header=None, mirror=True):
        """The OBJ text. With *mirror*, x is mirrored: the model was laid
        out as seen from a -Z front, where +x is on the viewer's left."""
        name = name or NAME
        header = header or 'System/360-era system control console -- built by tools/make_ibm360_console.py'
        sign = -1.0 if mirror else 1.0
        lines = [f'# {header}', '# fio:up=y', f'mtllib {name}.mtl', f'o {name}']
        # Laid out as seen from the front (-Z), where +x is on the left: so
        # mirror x, and turn every face round to keep it facing out.
        lines += ['v %s %s %s' % (_fmt(sign * x), _fmt(y), _fmt(z)) for x, y, z in self.vertices]
        for name, faces in self.objects:
            if not faces:
                continue
            lines.append(f'g {name}')
            current = None
            for material, face in faces:
                if material != current:
                    lines.append(f'usemtl {material}')
                    current = material
                lines.append('f ' + ' '.join(map(str, face[::-1] if mirror else face)))
        return '\n'.join(lines) + '\n'


def _fmt(value):
    text = ('%.3f' % value).rstrip('0').rstrip('.')
    return '0' if text in ('-0', '') else text


def _lit(*key):
    """A fixed pseudo-random 0..1 for *key*: which lamps are lit."""
    h = 2166136261
    for part in key:
        for ch in str(part):
            h = ((h ^ ord(ch)) * 16777619) & 0xFFFFFFFF
    h ^= h >> 13
    h = (h * 0x5bd1e995) & 0xFFFFFFFF
    return (h & 0xFFFF) / 65535.0


# ---------------------------------------------------------------------------
# The console
# ---------------------------------------------------------------------------

WIDTH = 168.0            # between the outsides of the side panels
HALF = WIDTH / 2.0
SIDE = 4.0               # side panel thickness (aluminium 3, acrylic 1)
BASE_TOP = 100.0
HOUSING_TOP = 182.0
FRONT_BOTTOM_Z = -34.0
FRONT_TOP_Z = -4.0
BACK_TOP_Z = 12.0
BACK_BOTTOM_Z = 34.0
CASTER = 12.0            # caster height: the base stands on them

# The sloped panel: u across (x), v up the slope, w into the panel.
_SLOPE = _unit((0.0, HOUSING_TOP - BASE_TOP, FRONT_TOP_Z - FRONT_BOTTOM_Z))
PANEL = Frame((0.0, BASE_TOP, FRONT_BOTTOM_Z), (1.0, 0.0, 0.0), _SLOPE,
              _cross((1.0, 0.0, 0.0), _SLOPE))
PANEL_LENGTH = math.hypot(HOUSING_TOP - BASE_TOP, FRONT_TOP_Z - FRONT_BOTTOM_Z)
U0, U1 = -HALF + SIDE + 0.6, HALF - SIDE - 0.6


def plate(m, u0, v0, u1, v1, raised=0.35):
    """A raised panel plate; the gaps between plates read as seams."""
    m.box('panel', (u0, v0, -raised), (u1, v1, 0.0), PANEL)


def legend(m, u0, u1, v, height=0.32, key='', dark=False):
    """An engraved legend strip: words of uneven length along *v*."""
    material = 'legend_black' if dark else 'legend'
    u = u0
    i = 0
    while u < u1 - 0.6:
        word = 0.7 + 2.6 * _lit(key, 'w', i)
        end = min(u + word, u1)
        m.box(material, (u, v, -0.42), (end, v + height, -0.35), PANEL)
        u = end + 0.45 + 0.5 * _lit(key, 'g', i)
        i += 1


def lamp(m, u, v, on, colour='white', radius=0.56):
    material = {'white': ('lamp_on', 'lamp_off'), 'red': ('lamp_red_on', 'lamp_red_off'),
                'amber': ('lamp_amber_on', 'lamp_off')}[colour][0 if on else 1]
    m.cylinder(material, PANEL.at(u, v, 0.0), radius, -0.95, -0.35, sides=6, turn=0.5)


def lamp_field(m, key, u0, v0, u1, v1, rows, colour='white', group=9, lit=0.72,
               legends=True, colours=None):
    """Rows of lamps in groups of *group*, a legend strip over each row."""
    plate(m, u0, v0, u1, v1)
    pitch_u, gap = 1.36, 0.8
    usable = (u1 - u0) - 2.0
    per_group = group * pitch_u + gap
    groups = max(1, int((usable + gap) // per_group))
    span = groups * per_group - gap
    start = u0 + ((u1 - u0) - span) / 2.0 + pitch_u / 2.0
    row_pitch = (v1 - v0 - 1.4) / rows
    for r in range(rows):
        v = v0 + 0.9 + row_pitch * (r + 0.32)
        if legends:
            legend(m, u0 + 1.0, u1 - 1.0, v + row_pitch * 0.42, key=(key, r))
        # Some rows have a group or two missing, as real registers do.
        for g in range(groups):
            if _lit(key, r, g, 'skip') < 0.035:
                continue
            for i in range(group):
                u = start + g * per_group + i * pitch_u
                c = colours(g, groups) if colours else colour
                lamp(m, u, v, _lit(key, r, g, i) < lit, c)


def knob(m, u, v, size=1.0, big=False, key=''):
    """A rotary switch: skirt, cap and pointer, a ring of position marks."""
    f = PANEL.at(u, v, 0.0)
    if big:
        # An address dial: chrome skirt with grip flutes, black centre.
        m.cylinder('chrome', f, 2.7 * size, -1.0, -0.35, sides=20)
        m.cylinder('chrome', f, 2.3 * size, -1.9, -1.0, sides=20, radius_back=2.7 * size)
        m.cylinder('knob', f, 1.3 * size, -3.1, -1.9, sides=14)
        for i in range(10):
            t = 2.0 * math.pi * i / 10
            m.box('legend', (3.3 * size * math.cos(t) - 0.15, 3.3 * size * math.sin(t) - 0.15, -0.5),
                  (3.3 * size * math.cos(t) + 0.15, 3.3 * size * math.sin(t) + 0.15, -0.35), f)
    else:
        m.cylinder('knob', f, 1.45 * size, -0.9, -0.35, sides=14)
        m.cylinder('knob', f, 0.95 * size, -2.6, -0.9, sides=12, radius_back=1.1 * size)
        turn = 2.0 * math.pi * _lit(key, 'turn')
        pointer = Frame(f.point(0, 0, 0), _add(_mul(f.x, math.cos(turn)), _mul(f.y, math.sin(turn))),
                        _add(_mul(f.x, -math.sin(turn)), _mul(f.y, math.cos(turn))), f.z)
        m.box('legend', (0.2, -0.12, -2.68), (0.95 * size, 0.12, -2.6), pointer)
        for i in range(8):
            t = math.radians(-60 + 300 * i / 7)
            r = 2.1 * size
            m.box('legend', (r * math.sin(t) - 0.12, r * math.cos(t) - 0.12, -0.5),
                  (r * math.sin(t) + 0.12, r * math.cos(t) + 0.12, -0.35), f)


def toggle(m, u, v, up=False, white=False):
    """A bat-handle toggle: a black plate, a chrome lever leaning up or down."""
    m.box('switch', (u - 0.38, v - 0.75, -0.6), (u + 0.38, v + 0.75, -0.35), PANEL)
    lever = PANEL.at(u, v, -0.6).tilted(-40.0 if up else 40.0)
    m.box('switch_white' if white else 'chrome', (-0.14, -0.14, -2.3), (0.14, 0.14, 0.0), lever)
    m.box('switch_white' if white else 'chrome', (-0.22, -0.22, -2.6), (0.22, 0.22, -2.3), lever)


def toggles(m, key, u0, v, count, pitch=1.15, group=8, gap=0.8, lamps=False, white=False):
    """A bank of toggles in groups, lamps above them when asked."""
    for i in range(count):
        u = u0 + i * pitch + (i // group) * gap
        toggle(m, u, v, up=_lit(key, i) < 0.3, white=white)
        if lamps:
            lamp(m, u, v + 2.1, _lit(key, 'l', i) < 0.5, radius=0.38)


def button(m, u, v, material, size=2.3):
    """A square push button with a crowned cap."""
    m.box('panel_seam', (u - size / 2 - 0.25, v - size / 2 - 0.25, -0.5),
          (u + size / 2 + 0.25, v + size / 2 + 0.25, -0.35), PANEL)
    m.box(material, (u - size / 2, v - size / 2, -1.3), (u + size / 2, v + size / 2, -0.5), PANEL)
    m.box(material, (u - size / 2 + 0.25, v - size / 2 + 0.25, -1.6),
          (u + size / 2 - 0.25, v + size / 2 - 0.25, -1.3), PANEL)


def controls(m):
    """The lower quarter of the panel."""
    # Section A: power and marginal checks, selectors, manual select.
    m.part('Power and marginal check panel')
    a0, a1 = U0, -46.0
    plate(m, a0, 1.0, a1, 27.0)
    legend(m, a0 + 1.5, a1 - 12.0, 25.3, key='A-title')
    for r in range(2):
        for i in range(17):
            u = a0 + 2.2 + i * 1.32
            red = 6 <= i <= 12
            lamp(m, u, 23.0 - r * 2.2, _lit('A', r, i) < 0.55, 'red' if red else 'amber', 0.42)
    for r, c in ((0, 0), (0, 1), (1, 0), (1, 1)):
        knob(m, a0 + 7.0 + c * 11.0, 16.6 - r * 6.4, 1.0, key=('A', r, c))
        legend(m, a0 + 3.0 + c * 11.0, a0 + 11.0 + c * 11.0, 19.6 - r * 6.4, key=('Ak', r, c))
    for r in range(4):
        for i in range(3):
            lamp(m, a1 - 9.0 + i * 1.5, 17.5 - r * 2.0, _lit('A2', r, i) < 0.6,
                 'red' if i == 0 else 'amber', 0.42)
    m.box('legend_black', (a0 + 2.0, 6.6, -0.5), (a1 - 3.0, 7.6, -0.35), PANEL)
    toggles(m, 'A-sel', a0 + 3.2, 3.6, 16, pitch=1.6, group=16)

    # Section B: dials, rotary switches, the main toggle bank, the buttons.
    m.part('Operator control panel')
    b0, b1 = -45.2, 6.0
    plate(m, b0, 1.0, b1, 27.0)
    for i, (du, big) in enumerate(((4.5, False), (11.5, False), (19.5, True), (26.5, True),
                                   (33.5, True), (41.0, False), (47.0, False))):
        knob(m, b0 + du, 21.6, 1.0, big=big, key=('B', i))
        legend(m, b0 + du - 3.2, b0 + du + 3.2, 25.6, key=('Bk', i))
    for i in range(18):
        legend(m, b0 + 2.6 + i * 2.6, b0 + 4.2 + i * 2.6, 15.4, height=0.28, key=('Bt', i))
    toggles(m, 'B-bank', b0 + 3.4, 12.6, 18, pitch=2.6, group=18, white=True)
    m.box('legend_black', (b0 + 2.0, 9.4, -0.45), (b1 - 2.0, 9.8, -0.35), PANEL)
    for i, colour in enumerate(('button_blue', 'button_red', 'button_white', 'button_blue',
                                'button_red')):
        button(m, b0 + 4.0 + i * 3.4, 5.0, colour)
    for i, colour in enumerate(('button_blue', 'button_blue', 'button_green', 'button_white',
                                'button_red', 'button_green')):
        button(m, b0 + 26.0 + i * 3.4, 5.0, colour)
    m.box('legend_black', (b0 + 44.5, 4.9, -0.45), (b0 + 46.4, 5.1, -0.35), PANEL)

    # Section C: data-entry toggle banks with their lamps.
    m.part('Data entry panel')
    c0, c1 = 6.8, 54.0
    plate(m, c0, 1.0, c1, 27.0)
    for r, v in enumerate((21.5, 14.0)):
        m.box('panel_seam', (c0 + 9.5, v - 2.0, -0.45), (c1 - 1.2, v + 3.6, -0.35), PANEL)
        toggles(m, ('C', r), c0 + 10.6, v, 32, pitch=1.02, group=8, gap=0.62, lamps=True)
        legend(m, c0 + 10.0, c1 - 1.5, v + 3.0, height=0.26, key=('Cl', r))
    m.box('panel_seam', (c0 + 12.0, 2.4, -0.45), (c1 - 3.0, 8.6, -0.35), PANEL)
    toggles(m, 'C-long', c0 + 13.2, 5.6, 28, pitch=1.18, group=7, gap=0.7, white=True)
    for r in range(2):
        for c in range(2):
            button(m, c0 + 3.0 + c * 3.4, 12.0 + r * 3.6, 'button_blue', 2.4)

    # Section D: interrupt, load and selector controls.
    m.part('Interrupt and load panel')
    d0, d1 = 54.8, U1
    plate(m, d0, 1.0, d1, 27.0)
    for i, (du, dv) in enumerate(((5.0, 22.0), (12.5, 22.0), (19.5, 22.0), (6.5, 15.0), (18.0, 15.0))):
        knob(m, d0 + du, dv, 0.95, key=('D', i))
        legend(m, d0 + du - 2.8, d0 + du + 2.8, dv + 3.4, key=('Dk', i))
    for i, colour in enumerate(('button_blue', 'button_blue', 'button_blue', 'button_blue')):
        button(m, d0 + 4.0 + i * 3.6, 9.2, colour, 2.4)
    for i, colour in enumerate(('button_blue', 'button_green', 'button_blue', 'button_white')):
        button(m, d0 + 4.0 + i * 3.6, 5.2, colour, 2.4)


def lamp_fields(m):
    """The upper three quarters of the panel."""
    top = PANEL_LENGTH - 1.2
    m.part('Lamp fields: top band')
    lamp_field(m, 'T1', U0, 72.0, -12.0, top, 4, 'white', lit=0.8)
    lamp_field(m, 'T2', -11.2, 72.0, 28.0, top, 4, 'red', lit=0.7)
    lamp_field(m, 'T3', 28.8, 72.0, U1, top, 4,
               colours=lambda g, n: 'red' if g < n // 2 else 'amber', lit=0.7)
    m.part('Lamp fields: registers')
    lamp_field(m, 'M1', U0, 51.0, -16.0, 71.2, 7, lit=0.7)
    lamp_field(m, 'L1', U0, 28.4, -16.0, 50.2, 8, lit=0.72)
    lamp_field(m, 'C1', -15.2, 28.4, 18.0, 71.2, 16, group=8, lit=0.75)
    lamp_field(m, 'M2', 18.8, 51.0, 58.0, 71.2, 7, lit=0.7)
    lamp_field(m, 'L2', 18.8, 28.4, 58.0, 50.2, 8, lit=0.72)
    lamp_field(m, 'R1', 58.8, 28.4, U1, 71.2, 16, group=7, lit=0.68)


def housing(m):
    m.part('Housing')
    outline = [(FRONT_BOTTOM_Z, BASE_TOP), (BACK_BOTTOM_Z, BASE_TOP),
               (BACK_TOP_Z, HOUSING_TOP), (FRONT_TOP_Z, HOUSING_TOP)]
    m.prism('housing', outline, -HALF + SIDE, HALF - SIDE)
    # Dark behind the plates, so the gaps between them read as seams.
    m.box('panel_seam', (-HALF + SIDE, 0.0, -0.05), (HALF - SIDE, PANEL_LENGTH, 0.0), PANEL)
    # Aluminium sides standing proud of the panel, faced in clear acrylic.
    proud = 4.2
    n = (0.0, -PANEL.z[1], -PANEL.z[2])            # the panel's outward normal
    side = [(FRONT_BOTTOM_Z + n[2] * proud, BASE_TOP - 0.0), (BACK_BOTTOM_Z, BASE_TOP),
            (BACK_TOP_Z, HOUSING_TOP), (FRONT_TOP_Z + n[2] * proud, HOUSING_TOP + n[1] * proud)]
    m.part('Side panels')
    for sign in (-1.0, 1.0):
        inner, mid, outer = sign * (HALF - SIDE), sign * (HALF - 1.0), sign * HALF
        m.prism('aluminium', side, min(inner, mid), max(inner, mid))
        m.prism('acrylic', side, min(mid, outer), max(mid, outer))
    m.part('Housing trim')
    # The sill under the panel and the cap along its top edge.
    m.box('aluminium', (-HALF + SIDE, -1.6, -1.2), (HALF - SIDE, 0.6, 0.0), PANEL, back=True)
    m.box('aluminium', (-HALF + SIDE, PANEL_LENGTH - 0.6, -1.2),
          (HALF - SIDE, PANEL_LENGTH + 1.0, 0.0), PANEL, back=True)
    # The housing's underside overhangs the base a little at the front.
    m.box('aluminium', (-HALF + 0.5, BASE_TOP - 1.2, FRONT_BOTTOM_Z - 0.4),
          (HALF - 0.5, BASE_TOP, BACK_BOTTOM_Z), back=True)


def base(m):
    m.part('Base')
    x = HALF - 6.0
    m.box('base', (-x, CASTER, -30.0), (x, BASE_TOP - 1.2, 30.0), back=True)
    # A shallow plinth and a seam where the front panel meets the top rail.
    m.box('base', (-x - 0.4, BASE_TOP - 6.0, -30.4), (x + 0.4, BASE_TOP - 1.2, 30.4), back=True)
    m.box('rubber', (-x + 0.5, CASTER, -30.2), (x - 0.5, CASTER + 1.0, 30.2), back=True)
    m.part('Casters')
    for cx in (-x + 6.0, x - 6.0):
        for cz in (-24.0, 24.0):
            m.box('steel', (cx - 4.0, CASTER - 0.8, cz - 4.0), (cx + 4.0, CASTER, cz + 4.0), back=True)
            m.cylinder('steel', Frame((cx, CASTER - 0.8, cz), (1, 0, 0), (0, 0, -1), (0, 1, 0)),
                       1.6, 0.0, 1.6, sides=12, back=True)
            for side in (-1.0, 1.0):
                m.box('steel', (cx + side * 2.2 - 0.3, 3.2, cz - 1.6),
                      (cx + side * 2.2 + 0.3, CASTER - 2.4, cz + 1.6), back=True)
            wheel = Frame((cx, 3.6, cz + 0.8), (0, 0, 1), (0, 1, 0), (1, 0, 0))
            m.cylinder('rubber', wheel, 3.6, -1.6, 1.6, sides=16, back=True)
            m.cylinder('steel', wheel, 1.2, -2.0, 2.0, sides=10, back=True)
            # The brake tab.
            m.box('steel', (cx - 1.0, CASTER - 3.2, cz - 5.2), (cx + 1.0, CASTER - 2.6, cz - 1.6),
                  back=True)


def name_plate(m):
    """A name plate on two chrome posts: SYSTEM 360 in block figures."""
    m.part('Name plate')
    z = FRONT_TOP_Z + 2.0
    x0, x1 = -66.0, -2.0
    for px in (x0 + 26.0, x0 + 48.0):
        m.cylinder('chrome', Frame((px, HOUSING_TOP, z), (1, 0, 0), (0, 0, -1), (0, 1, 0)),
                   0.4, -9.0, 0.0, sides=8, back=True)
    m.box('sign', (x0, HOUSING_TOP + 9.0, z - 0.6), (x1, HOUSING_TOP + 16.0, z + 0.6), back=True)
    face = z - 0.6
    # SYSTEM, small, then 360 in seven-segment block figures.
    u = x1 - 25.0
    for i in range(6):
        m.box('legend', (u + i * 1.15, HOUSING_TOP + 10.2, face - 0.15),
              (u + i * 1.15 + 0.85, HOUSING_TOP + 11.3, face), back=True)
    segments = {'3': 'abcdg', '6': 'acdefg', '0': 'abcdef'}
    w, h, t = 3.4, 5.4, 0.7
    for k, digit in enumerate('360'):
        ox, oy = x1 - 13.0 + k * 4.0, HOUSING_TOP + 10.0
        bars = {'a': (0, h - t, w, h), 'b': (w - t, h / 2, w, h), 'c': (w - t, 0, w, h / 2),
                'd': (0, 0, w, t), 'e': (0, 0, t, h / 2), 'f': (0, h / 2, t, h),
                'g': (0, h / 2 - t / 2, w, h / 2 + t / 2)}
        for s in segments[digit]:
            a0, b0, a1, b1 = bars[s]
            m.box('legend', (ox + a0, oy + b0, face - 0.2), (ox + a1, oy + b1, face), back=True)
    # A rule along the plate's bottom edge, and the plate's outline stripe.
    m.box('legend', (x0 + 2.0, HOUSING_TOP + 9.5, face - 0.1), (x1 - 15.0, HOUSING_TOP + 9.8, face),
          back=True)
    for i in range(7):
        m.box('legend', (x0 + 2.0, HOUSING_TOP + 11.0 + i * 0.66, face - 0.1),
              (x0 + 12.0, HOUSING_TOP + 11.36 + i * 0.66, face), back=True)


def build_mesh():
    m = Mesh()
    base(m)
    housing(m)
    lamp_fields(m)
    controls(m)
    name_plate(m)
    return m


def build(out=None):
    text = build_mesh().text()
    files = {NAME + '.obj': text, NAME + '.mtl': MTL}
    if out is None:
        sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
        import make_office_pack
        make_office_pack.update({make_office_pack.member(FOLDER + name): body.encode('utf-8')
                                 for name, body in files.items()})
    else:
        os.makedirs(out, exist_ok=True)
        for name, body in files.items():
            with open(os.path.join(out, name), 'w', newline='\n') as handle:
                handle.write(body)
    print(f'{NAME}: {text.count(chr(10) + "v ")} vertices, {text.count(chr(10) + "f ")} faces')


if __name__ == '__main__':
    build(sys.argv[1] if len(sys.argv) > 1 else None)
