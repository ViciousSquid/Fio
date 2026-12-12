#!/usr/bin/env python3
"""Make the conference room's furniture: black leather sofas and an
armchair, high-backed executive chairs, a long lacquered boardroom table and
a low coffee table, into ``assets/models_office.fiopak``.

Made of smooth shapes, not boxes: every cushion, arm and slab is a rounded
box (its edges rounded to a radius, smooth normals all round) and a cushion
is puffed -- its faces swell towards their middles, as stuffed leather does.
Columns and legs are smooth cylinders; casters are spheres.

Modelled in Fio units (the player is 100 tall: a centimetre is CM units),
Y up, standing on y 0, centred on x and z. Seats face +Z (a sitter looks
along +Z); the table's length runs along Z. Materials (``conference.mtl``)
carry HD_High's roughness and metalness (``Pr`` / ``Pm``): the leather a
soft satin, the table's lacquer glossy, the steel polished.

    python3 tools/make_conference_models.py [OUT_DIR]
    (default: into assets/models_office.fiopak; with OUT_DIR, loose files)
"""

from __future__ import annotations

import math
import os
import sys

import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import make_office_pack  # noqa: E402

CM = make_office_pack.CM
MTL = 'conference.mtl'

MATERIALS = {
    # name: (Kd, Ks, Ns, Pr, Pm)
    'leather_black': ((0.028, 0.026, 0.025), (0.35, 0.35, 0.35), 60.0, 0.42, 0.0),
    'leather_seam': ((0.012, 0.011, 0.011), (0.1, 0.1, 0.1), 20.0, 0.6, 0.0),
    'lacquer_black': ((0.018, 0.016, 0.015), (0.9, 0.9, 0.9), 400.0, 0.06, 0.0),
    'walnut_dark': ((0.075, 0.042, 0.024), (0.6, 0.6, 0.6), 250.0, 0.16, 0.0),
    'steel_polished': ((0.55, 0.56, 0.58), (1.0, 1.0, 1.0), 600.0, 0.12, 1.0),
    'steel_black': ((0.03, 0.03, 0.032), (0.5, 0.5, 0.5), 120.0, 0.35, 0.9),
    'rubber': ((0.02, 0.02, 0.02), (0.05, 0.05, 0.05), 8.0, 0.85, 0.0),
    'marble_black': ((0.035, 0.034, 0.036), (0.9, 0.9, 0.9), 500.0, 0.07, 0.0),
    'oak_light': ((0.46, 0.30, 0.16), (0.3, 0.3, 0.3), 90.0, 0.38, 0.0),
    'plastic_black': ((0.025, 0.025, 0.027), (0.25, 0.25, 0.25), 40.0, 0.5, 0.0),
}


class Mesh:
    """Triangles in one material: vertices, normals, faces (0-based)."""

    def __init__(self, material, vertices, normals, faces):
        self.material = material
        self.v = np.asarray(vertices, dtype=np.float64)
        self.n = np.asarray(normals, dtype=np.float64)
        self.f = np.asarray(faces, dtype=np.int64)

    def moved(self, offset=(0.0, 0.0, 0.0), rotate_x=0.0, rotate_y=0.0, pivot=(0.0, 0.0, 0.0)):
        """A copy turned *rotate_x*, then *rotate_y* degrees about *pivot*,
        then moved by *offset*."""
        v = self.v - pivot
        n = self.n.copy()
        for axis, deg in ((0, rotate_x), (1, rotate_y)):
            if not deg:
                continue
            c, s = math.cos(math.radians(deg)), math.sin(math.radians(deg))
            if axis == 0:
                m = np.array([[1, 0, 0], [0, c, -s], [0, s, c]])
            else:
                m = np.array([[c, 0, s], [0, 1, 0], [-s, 0, c]])
            v, n = v @ m.T, n @ m.T
        return Mesh(self.material, v + pivot + offset, n, self.f)


def _axis_samples(h, r, rounds, inner):
    """Coordinates along one axis of a rounded box of half size *h*: dense
    round its rounded edges, *inner* steps across its flat."""
    r = min(r, h)
    edge = [-h + r * (1.0 - math.cos(0.5 * math.pi * k / rounds)) for k in range(rounds)]
    flat = list(np.linspace(-h + r, h - r, inner + 1)) if h - r > 1e-6 else [0.0]
    return edge + flat + [-x for x in reversed(edge)]


def rounded_box(material, centre, half, radius, puff=0.0, rounds=4, inner=4):
    """A box of half sizes *half* at *centre*, its edges and corners rounded
    to *radius*; *puff* swells each face's middle out by that much."""
    h = np.asarray(half, dtype=np.float64)
    r = float(min(radius, *h))
    core = h - r
    samples = [_axis_samples(h[i], r, rounds, inner) for i in range(3)]
    verts, norms, faces = [], [], []
    for axis in range(3):
        a, b = [i for i in range(3) if i != axis]
        for sign in (-1.0, 1.0):
            su, sv = samples[a], samples[b]
            base = len(verts)
            for u in su:
                for w in sv:
                    p = np.zeros(3)
                    p[axis], p[a], p[b] = sign * h[axis], u, w
                    q = np.clip(p, -core, core)
                    d = p - q
                    length = np.linalg.norm(d)
                    normal = d / length if length > 1e-9 else np.eye(3)[axis] * sign
                    point = q + normal * r
                    if puff:
                        fu = 1.0 - (u / h[a]) ** 2
                        fv = 1.0 - (w / h[b]) ** 2
                        point = point + np.eye(3)[axis] * sign * puff * max(fu, 0) * max(fv, 0)
                    verts.append(point + centre)
                    norms.append(normal)
            nu, nv = len(su), len(sv)
            for i in range(nu - 1):
                for j in range(nv - 1):
                    k0 = base + i * nv + j
                    k1, k2, k3 = k0 + nv, k0 + nv + 1, k0 + 1
                    # Wound so the face looks out along +sign.
                    flip = (sign > 0) == ((axis, a, b) in ((0, 1, 2), (1, 0, 2), (2, 0, 1)) and axis != 1)
                    faces.append((k0, k1, k2) if flip else (k0, k2, k1))
                    faces.append((k0, k2, k3) if flip else (k0, k3, k2))
    mesh = Mesh(material, verts, norms, faces)
    if puff:
        mesh.n = _smooth_normals(mesh)
    _orient_out(mesh, centre)
    return mesh


def _smooth_normals(mesh):
    v, f = mesh.v, mesh.f
    fn = np.cross(v[f[:, 1]] - v[f[:, 0]], v[f[:, 2]] - v[f[:, 0]])
    acc = np.zeros_like(v)
    for k in range(3):
        np.add.at(acc, f[:, k], fn)
    # Weld: faces meet at duplicated vertices along the box's seams.
    keys = np.round(v, 4)
    _, inverse = np.unique(keys, axis=0, return_inverse=True)
    inverse = inverse.reshape(-1)
    welded = np.zeros((inverse.max() + 1, 3))
    np.add.at(welded, inverse, acc)
    out = welded[inverse]
    return out / np.maximum(np.linalg.norm(out, axis=1, keepdims=True), 1e-12)


def _orient_out(mesh, centre):
    """Wind every triangle so it faces away from *centre* (the shapes here
    are convex, or nearly)."""
    v, f = mesh.v, mesh.f
    fn = np.cross(v[f[:, 1]] - v[f[:, 0]], v[f[:, 2]] - v[f[:, 0]])
    mid = (v[f[:, 0]] + v[f[:, 1]] + v[f[:, 2]]) / 3.0
    inward = np.einsum('ij,ij->i', fn, mid - centre) < 0.0
    mesh.f = np.where(inward[:, None], f[:, [0, 2, 1]], f)


def cylinder(material, base, height, radius, segments=20, axis=1):
    """A capped cylinder from *base* up *height* along *axis* (1 = Y,
    0 = X, 2 = Z), smooth round its side."""
    base = np.asarray(base, dtype=np.float64)
    a, b = [i for i in range(3) if i != axis]
    verts, norms, faces = [], [], []
    for end in (0.0, height):
        for k in range(segments):
            t = 2.0 * math.pi * k / segments
            p = base.copy()
            p[axis] += end
            p[a] += radius * math.cos(t)
            p[b] += radius * math.sin(t)
            n = np.zeros(3)
            n[a], n[b] = math.cos(t), math.sin(t)
            verts.append(p)
            norms.append(n)
    for k in range(segments):
        k1 = (k + 1) % segments
        faces += [(k, k1, segments + k1), (k, segments + k1, segments + k)]
    for end, sign in ((0, -1.0), (1, 1.0)):
        centre = base.copy()
        centre[axis] += end * height
        c = len(verts)
        n = np.zeros(3)
        n[axis] = sign
        verts.append(centre)
        norms.append(n)
        ring = []
        for k in range(segments):
            verts.append(verts[end * segments + k])
            norms.append(n)
            ring.append(len(verts) - 1)
        for k in range(segments):
            faces.append((c, ring[k], ring[(k + 1) % segments]))
    mesh = Mesh(material, verts, norms, faces)
    centre = base.copy()
    centre[axis] += 0.5 * height
    _orient_out(mesh, centre)
    return mesh


def sphere(material, centre, radius, rings=8, segments=12):
    verts, norms, faces = [], [], []
    for i in range(rings + 1):
        phi = math.pi * i / rings
        for k in range(segments + 1):
            t = 2.0 * math.pi * k / segments
            n = np.array([math.sin(phi) * math.cos(t), math.cos(phi), math.sin(phi) * math.sin(t)])
            verts.append(np.asarray(centre) + radius * n)
            norms.append(n)
    w = segments + 1
    for i in range(rings):
        for k in range(segments):
            a, b = i * w + k, (i + 1) * w + k
            faces += [(a, b, b + 1), (a, b + 1, a + 1)]
    mesh = Mesh(material, verts, norms, faces)
    _orient_out(mesh, np.asarray(centre))
    return mesh


# --- the furniture ----------------------------------------------------------

def _seat_furniture(seats):
    """A black leather sofa of *seats* seats (1: the armchair): a low
    plinth on short steel feet, thick arms, puffed seat and back cushions."""
    seat_w = 62.0 * CM
    arm = 17.0 * CM
    width = seats * seat_w + 2.0 * arm
    depth = 92.0 * CM
    hx, hz = width / 2.0, depth / 2.0
    foot = 7.0 * CM
    parts = []
    for x in (-hx + 6.0 * CM, hx - 6.0 * CM):
        for z in (-hz + 6.0 * CM, hz - 6.0 * CM):
            parts.append(cylinder('steel_polished', (x, 0.0, z), foot, 1.6 * CM, 16))
    # The plinth the cushions sit in.
    plinth_top = foot + 19.0 * CM
    parts.append(rounded_box('leather_black', (0.0, (foot + plinth_top) / 2.0, 0.0),
                             (hx - 0.3, (plinth_top - foot) / 2.0, hz - 0.3), 3.0 * CM))
    # Arms: as high as the seat back's middle, rounded and puffed.
    arm_top = foot + 62.0 * CM
    for sign in (-1.0, 1.0):
        parts.append(rounded_box('leather_black',
                                 (sign * (hx - arm / 2.0), (foot + arm_top) / 2.0, 0.0),
                                 (arm / 2.0, (arm_top - foot) / 2.0, hz), 6.0 * CM, puff=1.2 * CM))
    # The back frame, behind the back cushions.
    back_d = 20.0 * CM
    back_top = foot + 80.0 * CM
    inner = hx - arm
    parts.append(rounded_box('leather_black', (0.0, (foot + back_top) / 2.0, -hz + back_d / 2.0),
                             (inner + 0.2, (back_top - foot) / 2.0, back_d / 2.0), 6.0 * CM,
                             puff=0.8 * CM))
    # Seat and back cushions, one per seat.
    cushion_t = 14.0 * CM
    seat_front = hz - 1.0 * CM
    seat_back = -hz + back_d + 16.0 * CM
    for k in range(seats):
        x = -inner + seat_w * (k + 0.5)
        y = plinth_top + cushion_t / 2.0 - 1.0 * CM
        z = (seat_front + -hz + back_d) / 2.0
        parts.append(rounded_box('leather_black', (x, y, z),
                                 (seat_w / 2.0 - 0.15, cushion_t / 2.0, (seat_front - (-hz + back_d)) / 2.0),
                                 5.0 * CM, puff=2.0 * CM))
        back_h = back_top - plinth_top - cushion_t + 6.0 * CM
        bc = np.array([x, plinth_top + cushion_t + back_h / 2.0 - 3.0 * CM, seat_back - 8.0 * CM])
        cushion = rounded_box('leather_black', bc,
                              (seat_w / 2.0 - 0.15, back_h / 2.0, 8.0 * CM), 6.0 * CM, puff=2.4 * CM)
        parts.append(cushion.moved(rotate_x=-11.0, pivot=bc - (0.0, back_h / 2.0, 0.0)))
    return parts


def leather_sofa():
    return _seat_furniture(3)


def leather_armchair():
    return _seat_furniture(1)


def executive_chair():
    """A high-backed executive chair in black leather on a polished
    five-star base with casters."""
    parts = []
    # Five-star base.
    caster_r = 2.6 * CM
    reach = 34.0 * CM
    hub_y = caster_r * 2.0 + 2.0 * CM
    for k in range(5):
        deg = 72.0 * k
        arm = rounded_box('steel_polished', (reach / 2.0, hub_y, 0.0),
                          (reach / 2.0, 1.6 * CM, 2.4 * CM), 1.4 * CM, rounds=3, inner=2)
        parts.append(arm.moved(rotate_y=deg))
        t = math.radians(deg)
        cx, cz = reach * math.cos(t), -reach * math.sin(t)
        parts.append(sphere('rubber', (cx, caster_r, cz), caster_r))
        parts.append(cylinder('steel_black', (cx, caster_r, cz), hub_y - caster_r, 0.8 * CM, 10))
    parts.append(cylinder('steel_polished', (0.0, hub_y - 2.0 * CM, 0.0), 4.0 * CM, 4.0 * CM, 20))
    # Gas column and the seat's mechanism.
    seat_y = 48.0 * CM
    parts.append(cylinder('steel_black', (0.0, hub_y, 0.0), seat_y - hub_y - 7.0 * CM, 2.4 * CM, 20))
    parts.append(rounded_box('steel_black', (0.0, seat_y - 6.0 * CM, 0.0),
                             (12.0 * CM, 2.0 * CM, 14.0 * CM), 1.5 * CM, rounds=3, inner=2))
    # Seat cushion.
    seat = rounded_box('leather_black', (0.0, seat_y - 1.0 * CM, 2.0 * CM),
                       (26.0 * CM, 5.0 * CM, 26.0 * CM), 4.5 * CM, puff=1.5 * CM)
    parts.append(seat)
    # High back, leaning back.
    back_h = 72.0 * CM
    pivot = np.array([0.0, seat_y + 2.0 * CM, -22.0 * CM])
    back = rounded_box('leather_black', pivot + (0.0, back_h / 2.0, 0.0),
                       (25.0 * CM, back_h / 2.0, 4.5 * CM), 4.5 * CM, puff=1.6 * CM)
    parts.append(back.moved(rotate_x=-12.0, pivot=pivot))
    # Two horizontal channels stitched into the back.
    for y in (0.36, 0.62):
        seam = rounded_box('leather_seam', pivot + (0.0, back_h * y, 4.2 * CM + 1.2 * CM),
                           (22.0 * CM, 0.35 * CM, 0.6 * CM), 0.3 * CM, rounds=2, inner=1)
        parts.append(seam.moved(rotate_x=-12.0, pivot=pivot))
    # Arms: a polished loop with a leather pad.
    for sign in (-1.0, 1.0):
        x = sign * 28.5 * CM
        parts.append(cylinder('steel_polished', (x, seat_y - 4.0 * CM, -8.0 * CM),
                              22.0 * CM, 1.2 * CM, 14))
        parts.append(rounded_box('leather_black', (x, seat_y + 19.0 * CM, 0.0),
                                 (3.2 * CM, 2.0 * CM, 14.0 * CM), 1.8 * CM, puff=0.4 * CM))
    return parts


def boardroom_table(length=480.0, width=140.0):
    """A long boardroom table, its length along Z: a thick top in black
    lacquer with a walnut edge band, on two polished-steel pedestals."""
    L, W = length * CM, width * CM
    top_y = 75.0 * CM
    thick = 5.0 * CM
    parts = [
        rounded_box('walnut_dark', (0.0, top_y - thick / 2.0, 0.0),
                    (W / 2.0, thick / 2.0, L / 2.0), 1.6 * CM, rounds=3, inner=6),
        rounded_box('lacquer_black', (0.0, top_y + 0.05, 0.0),
                    (W / 2.0 - 2.5 * CM, 0.1, L / 2.0 - 2.5 * CM), 0.1, rounds=1, inner=6),
    ]
    for z in (-L * 0.3, L * 0.3):
        parts.append(rounded_box('steel_polished', (0.0, (top_y - thick) / 2.0, z),
                                 (4.0 * CM, (top_y - thick) / 2.0, W * 0.32), 1.2 * CM,
                                 rounds=3, inner=2))
        parts.append(rounded_box('steel_polished', (0.0, 1.0 * CM, z),
                                 (W * 0.3, 1.0 * CM, 8.0 * CM), 0.9 * CM, rounds=3, inner=2))
    # A cable box set in the top's middle, flush.
    parts.append(rounded_box('steel_black', (0.0, top_y + 0.06, 0.0),
                             (8.0 * CM, 0.1, 20.0 * CM), 0.1, rounds=1, inner=1))
    return parts


def coffee_table():
    """A low coffee table: a black marble slab on a dark steel frame."""
    w, d, h = 120.0 * CM, 60.0 * CM, 38.0 * CM
    parts = [rounded_box('marble_black', (0.0, h - 2.0 * CM, 0.0),
                         (w / 2.0, 2.0 * CM, d / 2.0), 1.0 * CM, rounds=3, inner=4)]
    for x in (-w / 2.0 + 5.0 * CM, w / 2.0 - 5.0 * CM):
        parts.append(rounded_box('steel_black', (x, (h - 4.0 * CM) / 2.0, 0.0),
                                 (1.5 * CM, (h - 4.0 * CM) / 2.0, d / 2.0 - 4.0 * CM), 0.6 * CM,
                                 rounds=2, inner=2))
    return parts


def round_meeting_table(diameter=110.0):
    """A round meeting table: an oak top on a black column and a flat
    round foot."""
    r = diameter / 2.0 * CM
    top_y = 74.0 * CM
    thick = 3.0 * CM
    parts = [cylinder('oak_light', (0.0, top_y - thick, 0.0), thick, r, 48),
             cylinder('steel_black', (0.0, top_y - thick - 2.0 * CM, 0.0), 2.0 * CM, 22.0 * CM, 32),
             cylinder('steel_black', (0.0, 2.0 * CM, 0.0), top_y - thick - 4.0 * CM, 4.0 * CM, 20),
             cylinder('steel_black', (0.0, 0.0, 0.0), 2.0 * CM, 30.0 * CM, 40)]
    return parts


def meeting_chair():
    """A meeting chair: a black moulded seat and back on four thin black
    steel legs, splayed a little."""
    parts = []
    seat_y = 46.0 * CM
    for sx in (-1.0, 1.0):
        for sz in (-1.0, 1.0):
            leg = cylinder('steel_black', (0.0, 0.0, 0.0), seat_y - 2.0 * CM, 1.0 * CM, 10)
            leg = leg.moved(rotate_x=-sz * 5.0)
            parts.append(leg.moved(offset=(sx * 20.0 * CM, 0.0, sz * 19.0 * CM)))
    parts.append(rounded_box('plastic_black', (0.0, seat_y, 1.0 * CM),
                             (23.0 * CM, 1.8 * CM, 22.0 * CM), 1.6 * CM, puff=0.5 * CM))
    back_h = 38.0 * CM
    pivot = np.array([0.0, seat_y + 2.0 * CM, -20.0 * CM])
    back = rounded_box('plastic_black', pivot + (0.0, back_h / 2.0, 0.0),
                       (22.0 * CM, back_h / 2.0, 1.6 * CM), 1.5 * CM, puff=0.8 * CM)
    parts.append(back.moved(rotate_x=-10.0, pivot=pivot))
    return parts


MODELS = {
    'Leather_Sofa.obj': (leather_sofa, 'Black leather three-seat sofa (seats face +Z).'),
    'Leather_Armchair.obj': (leather_armchair, 'Black leather armchair (faces +Z).'),
    'Executive_Chair.obj': (executive_chair, 'High-backed black leather executive chair (faces +Z).'),
    'Boardroom_Table.obj': (boardroom_table, 'Boardroom table, 4.8 m by 1.4 m, length along Z.'),
    'Coffee_Table.obj': (coffee_table, 'Low black marble coffee table.'),
    'Round_Meeting_Table.obj': (round_meeting_table, 'Round oak meeting table on a black column.'),
    'Meeting_Chair.obj': (meeting_chair, 'Black meeting chair on four steel legs (faces +Z).'),
}


def obj_text(name, comment, parts):
    lines = [f'# {comment}', '# Made by tools/make_conference_models.py (Fio units, Y up).',
             '# fio:up=y', f'mtllib {MTL}', f'o {name[:-4]}']
    offset = 1
    by_material = {}
    for part in parts:
        by_material.setdefault(part.material, []).append(part)
    for material in sorted(by_material):
        group_v, group_n, group_f = [], [], []
        for part in by_material[material]:
            for p in part.v:
                lines.append('v %.4f %.4f %.4f' % tuple(p))
            for n in part.n:
                lines.append('vn %.4f %.4f %.4f' % tuple(n))
            group_f.append((part.f + offset, offset))
            offset += len(part.v)
        lines.append(f'usemtl {material}')
        for faces, _ in group_f:
            for a, b, c in faces:
                lines.append(f'f {a}//{a} {b}//{b} {c}//{c}')
    return '\n'.join(lines) + '\n'


def mtl_text():
    lines = ['# Conference room furniture (tools/make_conference_models.py).']
    for name, (kd, ks, ns, pr, pm) in sorted(MATERIALS.items()):
        lines += ['', f'newmtl {name}', 'Kd %.4f %.4f %.4f' % kd, 'Ks %.4f %.4f %.4f' % ks,
                  'Ns %.1f' % ns, 'Pr %.3f' % pr, 'Pm %.3f' % pm, 'd 1.0', 'illum 2']
    return '\n'.join(lines) + '\n'


def files():
    out = {MTL: mtl_text()}
    for name, (make, comment) in MODELS.items():
        out[name] = obj_text(name, comment, make())
    return out


def build(out_dir=None):
    made = files()
    if out_dir:
        os.makedirs(out_dir, exist_ok=True)
        for name, text in made.items():
            with open(os.path.join(out_dir, name), 'w') as handle:
                handle.write(text)
            print(os.path.join(out_dir, name))
        return
    make_office_pack.update({make_office_pack.member(name): text.encode('utf-8')
                             for name, text in made.items()})
    print('%s: %s' % (make_office_pack.PACK, ', '.join(sorted(made))))


if __name__ == '__main__':
    build(sys.argv[1] if len(sys.argv) > 1 else None)
