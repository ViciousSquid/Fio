"""Emit the GLB render fixtures: every shipped glTF model as Python's
renderer draws it.

    PYTHONHASHSEED=0 QT_QPA_PLATFORM=offscreen \\
        python fio-rs/diff/python/emit_glb_render_fixtures.py

For each `.glb` under `assets/models/` (loose or in a `.fiopak`), the real
`engine.glb_loader.GLB(path)` builds its buffers (`_build_gl_buffers`; GL is
stubbed, so the vertex and index data it uploads are recorded instead), and
the real draw-group resolvers turn it into draws: the classic renderer's
`ResourcesMixin._model_draw_groups` and HD_High's
`core_ext.model_draw_groups`. For each draw group, in draw order (opaque
first), the fixture holds:

* `count`: the vertices drawn (whole triangles, as `GL_TRIANGLES` draws);
* `corners`: SHA-256 of those corners' interleaved float32 rows
  (position, normal, texcoord), in the order drawn (an indexed group's
  indices resolved);
* the material values: `alpha`, `colour`, `emissive` (classic), `hd_emissive`
  and `surface` (HD_High), `textured`.

And `thumb`: the Asset Browser's shaded thumbnail of the model
(`editor.model_thumbnails.render`), written as `thumbs/<NN>.png`.

Writes `fio-rs/diff/fixtures/glb/models.json`; read by
`fio-rs/crates/fio-app/tests/glb_models.rs`.
"""
import hashlib, json, os, sys, types
HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))
os.chdir(REPO); sys.path.insert(0, REPO)

import numpy as np

OUT = os.path.join('fio-rs', 'diff', 'fixtures', 'glb')


class _Anything:
    """Stands for any GL name, constant or function (records uploads)."""

    def __init__(self, name='gl'):
        self._name = name

    def __getattr__(self, name):
        return _Anything(name)

    def __call__(self, *args, **kwargs):
        if self._name == 'glBufferData':
            _UPLOADS.append(np.asarray(args[2]).copy())
        if self._name in ('glGenVertexArrays', 'glGenBuffers', 'glGenTextures'):
            return 1
        return None

    def __int__(self):
        return 0

    def __index__(self):
        return 0

    def __or__(self, other):
        return self


_UPLOADS = []


def _stub_gl():
    """No GL context in this process: the loader's GL calls (``gl`` and
    ``gl_state`` in ``engine.glb_loader``) record the uploads instead."""
    import engine.glb_loader as glb_loader
    glb_loader.gl = _Anything('gl')
    glb_loader.gl_state = _Anything('gl_state')


def sha(a, dtype):
    return hashlib.sha256(np.ascontiguousarray(np.asarray(a), dtype=dtype).tobytes()).hexdigest()


def models():
    from engine.asset_archives import pack_assets, prepare_asset_archives
    prepare_asset_archives(REPO)
    found = set()
    for paths in pack_assets('assets/models/').values():
        found.update(p for p in paths if p.lower().endswith('.glb'))
    for top, _dirs, files in os.walk(os.path.join('assets', 'models')):
        for f in files:
            if f.lower().endswith('.glb'):
                found.add(os.path.join(top, f).replace('\\', '/'))
    return sorted(found)


class _Renderer:
    """What the draw-group resolvers read of a renderer."""

    def __init__(self):
        self._model_draw_group_cache = {}

    def _model_texture_id(self, tex_name, material=None, manual=False):
        return 7  # a texture: the shipped models have none


def record(path):
    from engine.glb_loader import GLB
    from engine.renderer.core.resources import ResourcesMixin
    from engine.renderer.hd_high import core_ext
    del _UPLOADS[:]
    model = GLB(path)
    if not model.is_loaded:
        return None
    vertex_data = _UPLOADS[0].reshape(-1, 8).astype(np.float32)
    index_data = (_UPLOADS[1].astype(np.int64) if len(_UPLOADS) > 1
                  else np.zeros(0, dtype=np.int64))
    classic = ResourcesMixin._model_draw_groups(_Renderer(), model)
    hd = core_ext.model_draw_groups(_Renderer(), model)
    groups = []
    for c, h in zip(classic, hd):
        whole = c.count - c.count % 3
        if c.indexed:
            rows = vertex_data[index_data[c.start:c.start + whole]]
        else:
            rows = vertex_data[c.start:c.start + whole]
        groups.append({
            'count': int(len(rows)),
            'corners': sha(rows, '<f4'),
            'alpha': c.alpha,
            'colour': list(c.colour),
            'emissive': list(c.emissive),
            'hd_emissive': list(h.emissive),
            'surface': None if h.surface is None else list(h.surface),
            'textured': bool(c.textured),
        })
    return {'path': path, 'groups': groups}


def thumbnail(k, path):
    from editor import model_thumbnails as mt
    from PIL import Image
    rgba = mt.render(path)
    if rgba is None:
        return None
    os.makedirs(os.path.join(OUT, 'thumbs'), exist_ok=True)
    name = f"{k:02d}.png"
    Image.fromarray(rgba, 'RGBA').save(os.path.join(OUT, 'thumbs', name))
    return name


def main():
    _stub_gl()
    out = [r for r in (record(p) for p in models()) if r is not None]
    for k, entry in enumerate(out):
        entry['thumb'] = thumbnail(k, entry['path'])
    os.makedirs(OUT, exist_ok=True)
    with open(os.path.join(OUT, 'models.json'), 'w') as f:
        json.dump({'models': out}, f, indent=1)
    print(f"{len(out)} models, {sum(len(m['groups']) for m in out)} groups")


if __name__ == '__main__':
    main()
