"""Texture brush faces that face the void with nodraw.

A face nobody can see -- the back of an outer wall, the top of a roof slab,
the side of a skirting pressed into a wall -- still costs a draw, a lightmap
patch and a bounce sample. This pass swaps its texture for ``nodraw.jpg``
(engine.tool_textures.NODRAW), which is never drawn but still blocks
light, so shading does not change. A brush unseen on every side becomes a
plain nodraw brush, as the editor's Tools > Autocaulk does.

By default only faces turned to the void change. ``--buried`` (``buried=True``)
also takes faces other brushes cover whole, measured exactly -- what the
editor's Tools > Autocaulk does with one sample at the face's centre.

Which faces can be seen is decided by tools/inside_outside.py, which works
out the inside, the outdoors, where a player can stand outside and which
panes they can look through. Only static opaque brushes are changed; GUI,
glass, glow, door, mover and trigger brushes keep every face, and so does a
brush of only default textures, which nodraw would move from the colour-lit
path to the textured one (drawn_textured).

``apply(data)`` changes the map in place and returns the count of faces.
Run as a script on map files: ``python tools/nodraw_outside.py maps/X.json``.
"""
import json
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import inside_outside  # noqa: E402
from engine import brush_faces, brush_kinds  # noqa: E402
from engine.tool_textures import NODRAW  # noqa: E402


def drawn_textured(brush):
    """Whether *brush* is already drawn on the textured path. A brush of
    only default (or skip) faces is drawn lit in its colour instead, and one
    nodraw face would move it to the textured path, changing how every
    other face of it looks (engine.render_table, CLASS_TEXTURED): such a
    brush is left alone."""
    from engine.render_table import TEX_DEFAULT, TEX_SKIP
    return any(tex and tex not in (TEX_DEFAULT, TEX_SKIP) and not brush_faces.is_nodraw_texture(tex)
               for tex in (brush.get('textures') or {}).values())


def apply(data, buried=False, verbose=False):
    """Make every face turned to the void nodraw; with *buried*, also every
    face other brushes press against whole (as Tools > Autocaulk does)."""
    space = inside_outside.classify(data, verbose=verbose)
    if space is None:
        return 0
    wanted = ('void', 'buried') if buried else ('void',)
    changed = 0
    for brush in data.get('brushes') or []:
        if id(brush) not in space.opaque_ids or not drawn_textured(brush):
            continue
        textures = brush['textures']
        for tag in inside_outside.FACES:
            if tag not in textures or brush_faces.is_nodraw_texture(textures[tag]):
                continue
            if space.face_state(brush, tag) in wanted:
                textures[tag] = NODRAW
                changed += 1
        if brush_kinds.solid_tool_kind(brush) == 'nodraw':
            brush_kinds.make_clip(brush)        # unseen on every side: a plain nodraw brush
    return changed


def main(argv):
    import argparse
    parser = argparse.ArgumentParser(description='Make brush faces turned to the void nodraw.')
    parser.add_argument('maps', nargs='+')
    parser.add_argument('--buried', action='store_true',
                        help='also faces other brushes cover whole (what Tools > Autocaulk does)')
    args = parser.parse_args(argv[1:])
    for path in args.maps:
        with open(path) as handle:
            data = json.load(handle)
        changed = apply(data, buried=args.buried, verbose=True)
        with open(path, 'w') as handle:
            json.dump(data, handle, separators=(',', ':'))
        print('%s: %d faces now nodraw' % (path, changed))

if __name__ == '__main__':
    main(sys.argv)
