"""Build ``assets/models/Flat_Panel_Monitor.obj``: a black 16:9 flat panel on a
metal stand, a GUI screen model. It ships in ``assets/models_office.fiopak``
(tools/make_office_pack.py), where this writes it.

``Retro_CRT_Monitor.obj`` and ``Info_Kiosk.obj``, the other two GUI screen
models, were first built here too, and have since been replaced by hand-made
low-poly models: this writes only the flat panel, so it never overwrites them.
:func:`retro_crt` and :func:`info_kiosk` are kept as examples of a screen
model (``--all`` writes them as well, to another folder).

It has one flat screen drawn with the ``screen`` material, whose texture is
``tools/gui.png``: a Prop showing one is a GUI screen (engine.gui_models). The
screen carries the whole texture, (0, 0) at its bottom left and (1, 1) at its
top right, so the GUI fills it the right way up. Without a GUI it is dark in
Play.

Fio units (the player is 100 tall); front is +Z, the base on y = 0. Place at
scale ``[1, 1, 1]``.

usage: python tools/make_gui_screen_models.py [OUT_DIR] [--all]
(default: into assets/models_office.fiopak; with OUT_DIR, loose files there)
"""
import os
import sys


def _scale_lines(name):
    """The model's ``# fio:scale=`` line (tools/make_office_pack.SCALES), as
    a list: empty when it has none."""
    sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
    import make_office_pack
    line = make_office_pack.scale_line(name)
    return [line] if line else []

_ARGS = [a for a in sys.argv[1:] if not a.startswith('--')]
#: Where the models go: a folder, or None for the office pack.
OUT = _ARGS[0] if _ARGS else None

#: The screen material, shared by every model: white, so the GUI texture
#: shows as it is. Its ``Ke`` marks it emissive: the screen lights what is in
#: front of it in its GUI's colour (engine.screen_light).
SCREEN_MTL = '''newmtl screen
Ka 0.00 0.00 0.00
Kd 1.00 1.00 1.00
Ks 0.30 0.30 0.30
Ke 0.30 0.30 0.30
Pr 0.15
Pm 0.00
map_Kd tools/gui.png
'''


class Mesh:
    """Quads by material, written as an OBJ with flat normals."""

    def __init__(self):
        self.verts, self.uvs, self.normals = [], [], []
        self.faces = {}                   # material -> [corner index lists]
        self.order = []

    def _index(self, table, value):
        table.append(tuple(round(float(c), 4) for c in value))
        return len(table)

    def polygon(self, material, points, uvs=None):
        """A flat polygon, corners counter-clockwise seen from its front."""
        a, b, c = points[0], points[1], points[2]
        u = [b[i] - a[i] for i in range(3)]
        v = [c[i] - a[i] for i in range(3)]
        n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]]
        length = sum(x * x for x in n) ** 0.5 or 1.0
        ni = self._index(self.normals, [x / length for x in n])
        uvs = uvs or [(0.0, 0.0)] * len(points)
        corners = [(self._index(self.verts, p), self._index(self.uvs, t), ni)
                   for p, t in zip(points, uvs)]
        if material not in self.faces:
            self.faces[material] = []
            self.order.append(material)
        self.faces[material].append(corners)

    def box(self, material, lo, hi, skip=()):
        """An axis-aligned box from *lo* to *hi*; *skip* names faces left
        out (front back left right top bottom)."""
        x0, y0, z0 = lo
        x1, y1, z1 = hi
        sides = {
            'front': [(x0, y0, z1), (x1, y0, z1), (x1, y1, z1), (x0, y1, z1)],
            'back': [(x1, y0, z0), (x0, y0, z0), (x0, y1, z0), (x1, y1, z0)],
            'left': [(x0, y0, z0), (x0, y0, z1), (x0, y1, z1), (x0, y1, z0)],
            'right': [(x1, y0, z1), (x1, y0, z0), (x1, y1, z0), (x1, y1, z1)],
            'top': [(x0, y1, z1), (x1, y1, z1), (x1, y1, z0), (x0, y1, z0)],
            'bottom': [(x0, y0, z0), (x1, y0, z0), (x1, y0, z1), (x0, y0, z1)],
        }
        for name, points in sides.items():
            if name not in skip:
                self.polygon(material, points)

    def frame(self, material, outer, inner, z):
        """The ring between rectangles *outer* and *inner* ``(x0, y0, x1,
        y1)`` on the plane z = *z*, facing +Z."""
        ox0, oy0, ox1, oy1 = outer
        ix0, iy0, ix1, iy1 = inner
        self.polygon(material, [(ox0, oy0, z), (ox1, oy0, z), (ix1, iy0, z), (ix0, iy0, z)])
        self.polygon(material, [(ix1, iy0, z), (ox1, oy0, z), (ox1, oy1, z), (ix1, iy1, z)])
        self.polygon(material, [(ix0, iy1, z), (ix1, iy1, z), (ox1, oy1, z), (ox0, oy1, z)])
        self.polygon(material, [(ox0, oy0, z), (ix0, iy0, z), (ix0, iy1, z), (ox0, oy1, z)])

    def walls(self, material, rect, z_front, z_back, inward=False):
        """The four walls of rectangle *rect* from z_back to z_front:
        facing out of it, or into it (*inward*, a recess)."""
        x0, y0, x1, y1 = rect
        quads = [
            [(x0, y0, z_back), (x1, y0, z_back), (x1, y0, z_front), (x0, y0, z_front)],  # bottom
            [(x1, y0, z_back), (x1, y1, z_back), (x1, y1, z_front), (x1, y0, z_front)],  # right
            [(x1, y1, z_back), (x0, y1, z_back), (x0, y1, z_front), (x1, y1, z_front)],  # top
            [(x0, y1, z_back), (x0, y0, z_back), (x0, y0, z_front), (x0, y1, z_front)],  # left
        ]
        for quad in quads:
            # As listed each faces out of the rectangle: reversed, into it.
            self.polygon(material, quad[::-1] if inward else quad)

    def screen(self, rect, z):
        """The GUI screen: rectangle *rect* on z = *z*, facing +Z, the whole
        texture on it."""
        x0, y0, x1, y1 = rect
        self.polygon('screen', [(x0, y0, z), (x1, y0, z), (x1, y1, z), (x0, y1, z)],
                     [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)])

    def write(self, name, header, mtl_text):
        obj = [f'# {line}' if line else '#' for line in header.splitlines()]
        obj += ['# fio:up=y'] + _scale_lines(name + '.obj') + [f'mtllib {name}.mtl', f'o {name}']
        obj += ['v %g %g %g' % v for v in self.verts]
        obj += ['vt %g %g' % t for t in self.uvs]
        obj += ['vn %g %g %g' % n for n in self.normals]
        for material in self.order:
            obj.append(f'usemtl {material}')
            for corners in self.faces[material]:
                obj.append('f ' + ' '.join('%d/%d/%d' % c for c in corners))
        files = {name + '.obj': '\n'.join(obj) + '\n',
                 name + '.mtl': (f'# Fio / Wavefront materials -- {name}\n'
                                 + mtl_text + '\n' + SCREEN_MTL)}
        if OUT is None:
            sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
            import make_office_pack
            make_office_pack.update({make_office_pack.member(file): text.encode('utf-8')
                                     for file, text in files.items()})
        else:
            os.makedirs(OUT, exist_ok=True)
            for file, text in files.items():
                with open(os.path.join(OUT, file), 'w', newline='\n') as f:
                    f.write(text)
        print(f'{name}: {len(self.verts)} vertices, '
              f'{sum(len(v) for v in self.faces.values())} faces')


def material(name, kd, ks=(0.1, 0.1, 0.1), rough=0.6, metal=0.0, ke=None):
    text = (f'newmtl {name}\nKa {kd[0] * 0.2:.3f} {kd[1] * 0.2:.3f} {kd[2] * 0.2:.3f}\n'
            f'Kd {kd[0]:.3f} {kd[1]:.3f} {kd[2]:.3f}\nKs {ks[0]:.3f} {ks[1]:.3f} {ks[2]:.3f}\n'
            f'Pr {rough:.2f}\nPm {metal:.2f}\n')
    if ke:
        text += f'Ke {ke[0]:.3f} {ke[1]:.3f} {ke[2]:.3f}\n'
    return text + '\n'


# ---------------------------------------------------------------- the CRT --

def retro_crt():
    """A 1980s desk monitor: beige case, brown bezel, 4:3 screen 30 x 22.5."""
    m = Mesh()
    screen = (-15.0, 12.5, 15.0, 35.0)              # 30 x 22.5: 4:3
    bezel = (-17.5, 10.0, 17.5, 37.5)
    case = (-20.0, 5.0, 20.0, 40.0)
    # Swivel foot and neck.
    m.box('crt_case_dark', (-12.0, 0.0, -16.0), (12.0, 3.0, 6.0))
    m.box('crt_case_dark', (-8.0, 3.0, -12.0), (8.0, 5.0, 4.0), skip=('bottom',))
    # The front shell: its face is a frame round the bezel.
    m.box('crt_case', (case[0], case[1], -2.0), (case[2], case[3], 14.0), skip=('front',))
    m.frame('crt_case', case, bezel, 14.0)
    # The brown bezel stands proud of the case; the screen is set into it.
    m.walls('crt_bezel', bezel, 15.2, 14.0)
    m.frame('crt_bezel', bezel, screen, 15.2)
    m.walls('crt_bezel_inner', screen, 15.2, 14.2, inward=True)
    m.screen(screen, 14.2)
    # The tapered back hood.
    back_front = (-19.0, 6.5, 19.0, 38.5)
    back_end = (-11.0, 12.0, 11.0, 32.0)
    zf, zb = -2.0, -22.0
    fx0, fy0, fx1, fy1 = back_front
    bx0, by0, bx1, by1 = back_end
    m.polygon('crt_case', [(fx0, fy1, zf), (fx1, fy1, zf), (bx1, by1, zb), (bx0, by1, zb)])  # top
    m.polygon('crt_case', [(bx0, by0, zb), (bx1, by0, zb), (fx1, fy0, zf), (fx0, fy0, zf)])  # bottom
    m.polygon('crt_case', [(fx1, fy0, zf), (bx1, by0, zb), (bx1, by1, zb), (fx1, fy1, zf)])  # right
    m.polygon('crt_case', [(bx0, by0, zb), (fx0, fy0, zf), (fx0, fy1, zf), (bx0, by1, zb)])  # left
    m.polygon('crt_case_dark', [(bx1, by0, zb), (bx0, by0, zb), (bx0, by1, zb), (bx1, by1, zb)])
    # Vents along the top of the hood.
    for i in range(5):
        z0 = -5.0 - i * 3.2
        t = (zf - z0) / (zf - zb)
        y = fy1 + (by1 - fy1) * t + 0.05
        half = fx1 + (bx1 - fx1) * t - 3.0
        slope = (by1 - fy1) / (zf - zb) * 1.2       # the hood falls away
        m.polygon('crt_vent', [(-half, y, z0), (half, y, z0),
                               (half, y + slope, z0 - 1.2), (-half, y + slope, z0 - 1.2)])
    # Controls on the chin: two knobs, a power light, a badge.
    for x in (9.0, 12.5):
        m.box('crt_knob', (x, 6.4, 14.0), (x + 2.0, 8.4, 15.0), skip=('back',))
    m.box('crt_led', (15.6, 7.0, 14.0), (16.6, 7.8, 14.4), skip=('back',))
    m.box('crt_badge', (-15.0, 6.8, 14.0), (-8.0, 8.0, 14.15), skip=('back',))
    mtl = (material('crt_case', (0.80, 0.74, 0.60), rough=0.55)
           + material('crt_case_dark', (0.62, 0.57, 0.46), rough=0.6)
           + material('crt_bezel', (0.36, 0.24, 0.15), rough=0.45)
           + material('crt_bezel_inner', (0.20, 0.13, 0.08), rough=0.5)
           + material('crt_vent', (0.18, 0.16, 0.13), rough=0.8)
           + material('crt_knob', (0.24, 0.16, 0.10), rough=0.4)
           + material('crt_led', (0.2, 0.9, 0.3), rough=0.3, ke=(0.1, 0.8, 0.2))
           + material('crt_badge', (0.35, 0.30, 0.22), ks=(0.4, 0.35, 0.25), rough=0.3, metal=0.6))
    m.write('Retro_CRT_Monitor', 'Retro CRT monitor -- a Fio GUI screen model\n'
            'Beige case, brown bezel; 4:3 screen (material "screen", tools/gui.png).\n'
            '40 W x 40 H x 38 D units; front is +Z.', mtl)


# ----------------------------------------------------------- the flat panel --

def flat_panel():
    """A modern 16:9 monitor, thin black bezel, on a metal stand."""
    m = Mesh()
    screen = (-26.6, 16.2, 26.6, 46.125)            # 53.2 x 29.925: 16:9
    panel = (-28.0, 14.0, 28.0, 47.2)
    # Stand: base plate, neck and hinge.
    m.box('stand', (-12.0, 0.0, -10.0), (12.0, 1.6, 6.0))
    m.box('stand', (-2.5, 1.6, -7.0), (2.5, 24.0, -4.0), skip=('bottom',))
    m.box('stand_dark', (-5.0, 20.0, -5.0), (5.0, 26.0, -1.5))
    # The panel: a black slab, its front a bezel round the screen.
    m.box('panel', (panel[0], panel[1], -1.5), (panel[2], panel[3], 1.0), skip=('front',))
    m.frame('bezel', panel, screen, 1.0)
    m.screen(screen, 1.0)
    # A logo and a power light on the chin.
    m.box('logo', (-3.0, 14.6, 1.0), (3.0, 15.2, 1.08), skip=('back',))
    m.box('led', (24.5, 14.7, 1.0), (25.3, 15.1, 1.08), skip=('back',))
    mtl = (material('panel', (0.05, 0.05, 0.055), ks=(0.2, 0.2, 0.2), rough=0.4)
           + material('bezel', (0.025, 0.025, 0.03), ks=(0.3, 0.3, 0.3), rough=0.25)
           + material('stand', (0.42, 0.43, 0.45), ks=(0.6, 0.6, 0.62), rough=0.3, metal=0.85)
           + material('stand_dark', (0.12, 0.12, 0.13), rough=0.4, metal=0.5)
           + material('logo', (0.65, 0.66, 0.68), ks=(0.7, 0.7, 0.7), rough=0.2, metal=0.9)
           + material('led', (0.3, 0.6, 1.0), rough=0.3, ke=(0.1, 0.4, 1.0)))
    m.write('Flat_Panel_Monitor', 'Flat panel monitor -- a Fio GUI screen model\n'
            'Black bezel on a metal stand; 16:9 screen (material "screen", tools/gui.png).\n'
            '56 W x 47 H x 16 D units; front is +Z.', mtl)


# ---------------------------------------------------------------- the kiosk --

def info_kiosk():
    """A standing information display the player's height: a black column
    on a base, a 9:16 portrait screen at eye level."""
    m = Mesh()
    screen = (-17.0, 35.0, 17.0, 95.44)             # 34 x 60.44: 9:16
    body = (-20.0, 3.0, 20.0, 100.0)
    # Base.
    m.box('kiosk_base', (-24.0, 0.0, -18.0), (24.0, 3.0, 18.0))
    # The column: its front a frame round the screen.
    m.box('kiosk_body', (body[0], body[1], -7.0), (body[2], body[3], 5.0),
          skip=('front', 'bottom', 'top'))
    m.frame('kiosk_front', body, screen, 5.0)
    m.walls('kiosk_front', screen, 5.0, 4.6, inward=True)
    m.screen(screen, 4.6)
    # A silver cap and a band under the screen.
    m.box('kiosk_trim', (-20.5, 100.0, -7.5), (20.5, 101.5, 5.5))
    m.box('kiosk_trim', (-14.0, 28.5, 5.0), (14.0, 30.0, 5.3), skip=('back',))
    mtl = (material('kiosk_body', (0.04, 0.04, 0.045), ks=(0.2, 0.2, 0.2), rough=0.45)
           + material('kiosk_front', (0.02, 0.02, 0.025), ks=(0.35, 0.35, 0.35), rough=0.25)
           + material('kiosk_base', (0.10, 0.10, 0.11), ks=(0.3, 0.3, 0.3), rough=0.4, metal=0.4)
           + material('kiosk_trim', (0.62, 0.63, 0.65), ks=(0.7, 0.7, 0.7), rough=0.25, metal=0.9))
    m.write('Info_Kiosk', 'Information display kiosk -- a Fio GUI screen model\n'
            'The player\'s height (100 units); 9:16 portrait screen at eye level\n'
            '(material "screen", tools/gui.png). 48 W x 101.5 H x 36 D units; front is +Z.',
            mtl)


if __name__ == '__main__':
    flat_panel()
    if '--all' in sys.argv[1:]:
        if OUT is None:
            sys.exit('--all would overwrite the hand-made CRT and kiosk: give a folder')
        retro_crt()
        info_kiosk()
