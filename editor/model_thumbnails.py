"""Asset Browser model thumbnails: a shaded, textured picture of each model.

A model tile used to show a wireframe painted with QPainter on the UI thread
(still there behind settings.ini ``[AssetBrowser] WireframePreviews = True``).
This draws the model itself -- its base-colour texture where it has one, else
its material colour -- lit, from a 3/4 view, framed to its bounds, on a
transparent background, at no more than :data:`THUMBNAIL_EDGE` (90) pixels.

Fast and cheap:

* **A NumPy rasteriser, no GL.** The editor's GL context belongs to the 3D
  view; an offscreen context per thumbnail is driver-dependent (none at all
  under Qt's offscreen platform, i.e. CI). Triangles are expanded to the
  pixels of their screen boxes in bulk, depth-tested with one
  ``np.maximum.at`` per chunk, and only the winning pixels are shaded -- no
  per-pixel or per-triangle Python. It is drawn at twice the edge and
  averaged down 2x2 (antialiasing); only the 90-pixel result is kept.
* **Off the UI thread.** It makes only a ``QImage`` (thread-safe), so the
  browser renders on a pool thread, one model at a time.
* **Once per version of a model.** The result is a PNG in a disk cache
  (:func:`cache_dir`) keyed by the model's path, its
  :func:`~engine.asset_archives.asset_stamp` (mtime and size, or archive
  member CRC), the edge and :data:`RENDER_VERSION`: reopening the browser
  costs one small file read; an edited model renders afresh.
"""

from __future__ import annotations

import hashlib
import io
import math
import os

import numpy as np

from editor.asset_thumbnails import THUMBNAIL_EDGE

#: Bump when the picture changes, so cached thumbnails are made again.
RENDER_VERSION = 1
#: Drawn at this many times the edge, then averaged down.
SUPERSAMPLE = 2
#: Of the picture left empty around the model, each side.
MARGIN = 0.06
#: Candidate (triangle, pixel) pairs rasterised at once: bounds memory.
CHUNK = 1 << 20
#: A texture is sampled from a copy no bigger than this a side.
TEXTURE_EDGE = 256
#: View: turned this far about Y, then tipped this far down (the wireframe's).
YAW, PITCH = math.radians(45), math.radians(30)
#: Light (view space: x right, y up, z towards the viewer), and the share of
#: ambient light; a dim fill from the other side keeps shadowed faces legible.
KEY_LIGHT = np.array((-0.45, 0.65, 0.62))
FILL_LIGHT = np.array((0.7, -0.1, 0.7))
AMBIENT = 0.32

#: Renders and disk-cache reads (tests: a second request must not render).
stats = {'rendered': 0, 'disk_hits': 0}


def cache_dir():
    """Where rendered thumbnails are kept: ``$FIO_THUMBNAIL_CACHE`` when
    set, else ``cache/thumbnails`` in Fio's per-user data folder (never the
    install folder: the cache is disposable and per machine)."""
    override = os.environ.get('FIO_THUMBNAIL_CACHE')
    if override:
        return override
    from editor.user_paths import user_data_dir
    return os.path.join(user_data_dir(), 'cache', 'thumbnails')


def cache_path(path, stamp, edge=THUMBNAIL_EDGE):
    """The disk-cache file of *path*'s thumbnail at *stamp* (None: no stamp)."""
    if stamp is None:
        return None
    key = repr((os.path.normcase(os.path.abspath(os.fspath(path))), stamp,
                edge, RENDER_VERSION))
    return os.path.join(cache_dir(), hashlib.sha1(key.encode('utf-8')).hexdigest() + '.png')


def thumbnail(path, stamp=None, edge=THUMBNAIL_EDGE):
    """The rendered thumbnail ``QImage`` of the model at *path*: read from
    the disk cache while the model is unchanged, else rendered and written
    there. A null image when the model cannot be drawn (also cached, so a
    broken file is not tried again until it changes). Any thread."""
    from PyQt5.QtGui import QImage
    from engine.asset_archives import asset_stamp
    if stamp is None:
        stamp = asset_stamp(path)
    if stamp is None:
        return QImage()
    cached = cache_path(path, stamp, edge)
    if os.path.isfile(cached):
        image = QImage(cached)
        size = (image.width(), image.height())
        if not image.isNull() and size in ((edge, edge), (1, 1)):
            stats['disk_hits'] += 1
            from engine.material_maps import touch
            touch(cached)                  # used: the size cap keeps it
            # A 1x1 marker: this version of the model could not be drawn.
            return image if size == (edge, edge) else QImage()
        # Unreadable, truncated or the wrong size: made again.
        print(f"[AssetBrowser] Saved thumbnail of '{path}' is unreadable; rendering it again")
        try:
            os.remove(cached)
        except OSError:
            pass
    stats['rendered'] += 1
    try:
        rgba = render(path, edge)
    except Exception as exc:                           # never lose a tile
        print(f"[AssetBrowser] Could not render '{path}': {exc}")
        rgba = None
    image = to_qimage(rgba) if rgba is not None else QImage()
    _write(cached, image)
    return image


def cached_on_disk(path, stamp, edge=THUMBNAIL_EDGE):
    """Whether *path*'s thumbnail at *stamp* is saved and looks readable
    (its header names a picture of the size kept): reading it is then
    about as quick as drawing a wireframe. A header read; any thread."""
    from PyQt5.QtGui import QImageReader
    cached = cache_path(path, stamp, edge)
    if cached is None or not os.path.isfile(cached):
        return False
    size = QImageReader(cached).size()
    return size.isValid() and (size.width(), size.height()) in ((edge, edge), (1, 1))


def to_qimage(rgba):
    from PyQt5.QtGui import QImage
    rgba = np.ascontiguousarray(rgba, dtype=np.uint8)
    h, w = rgba.shape[:2]
    return QImage(rgba.data, w, h, w * 4, QImage.Format_RGBA8888).copy()


def _write(target, image):
    """Keep *image* at *target* (a 1x1 transparent marker for a null one),
    through a temporary file so a reader never sees half a PNG."""
    from PyQt5.QtGui import QImage
    try:
        os.makedirs(os.path.dirname(target), exist_ok=True)
        if image.isNull():
            image = QImage(1, 1, QImage.Format_RGBA8888)
            image.fill(0)
        temp = f"{target}.{os.getpid()}.{id(image)}.tmp"
        if image.save(temp, 'PNG'):
            os.replace(temp, target)
        elif os.path.exists(temp):
            os.remove(temp)
    except OSError as exc:
        print(f"[AssetBrowser] Could not cache thumbnail: {exc}")


# -- meshes ---------------------------------------------------------------

class Mesh:
    """A model as the rasteriser reads it, per triangle corner.

    ``positions`` (T, 3, 3); ``normals`` (T, 3, 3) (face normals where the
    file has none); ``uvs`` (T, 3, 2) (NaN where missing); ``material``
    (T,) indexes ``materials``: ``(rgb, texture, flip_v)`` -- *rgb* three
    floats 0..1, *texture* a (h, w, 3) uint8 array or None, *flip_v* True
    when V counts up from the image's foot (OBJ) rather than down (glTF).
    """

    __slots__ = ('positions', 'normals', 'uvs', 'material', 'materials')

    def __init__(self, positions, normals, uvs, material, materials):
        self.positions, self.normals, self.uvs = positions, normals, uvs
        self.material, self.materials = material, materials


def _face_normals(positions):
    face = np.cross(positions[:, 1] - positions[:, 0], positions[:, 2] - positions[:, 0])
    length = np.linalg.norm(face, axis=1, keepdims=True)
    face = np.where(length > 1e-20, face / np.maximum(length, 1e-30), (0.0, 1.0, 0.0))
    return np.repeat(face[:, None, :], 3, axis=1)


def _texture_array(data):
    """Image bytes (or a file object) as a small RGB array, or None."""
    if data is None:
        return None
    try:
        from PIL import Image
        source = io.BytesIO(data) if isinstance(data, (bytes, bytearray)) else data
        with Image.open(source) as image:
            image.draft('RGB', (TEXTURE_EDGE, TEXTURE_EDGE))     # JPEG: decode small
            image = image.convert('RGB')
            image.thumbnail((TEXTURE_EDGE, TEXTURE_EDGE))
            return np.asarray(image, dtype=np.uint8)
    except Exception:
        return None


def _obj_texture_path(material, name):
    """Where an MTL texture is, resolved as the renderer resolves it
    (engine.renderer.core.resources._resolve_model_texture_path)."""
    from engine.asset_archives import asset_exists
    from engine.asset_paths import companion_path, confined_path, project_asset_path
    name = str(name).strip().strip('"')
    mtl_dir = material.get('mtl_dir', '')
    if mtl_dir:
        found = companion_path(os.path.join(str(mtl_dir), '_'), name)
        if found and asset_exists(found):
            return found
    for folder in ('textures', 'models'):
        found = confined_path('assets', folder, name)
        if found and asset_exists(found):
            return found
    return project_asset_path(name)


def _load_texture_file(path):
    from engine.asset_archives import asset_source
    if not path:
        return None
    source = asset_source(path)
    return _texture_array(source) if source is not None else None


def load_obj(path):
    from engine.obj_loader import OBJLoader, _read_text
    text = _read_text(path)
    if text is None:
        return None
    loader = OBJLoader()
    if not loader.load_text(text, path) or not loader.vertices:
        return None
    corners, tri_material = loader._faces.triangles()
    if not len(corners):
        return None
    vertices = np.asarray(loader.vertices, dtype=np.float64).reshape(-1, 3)
    v = corners[:, :, 0]
    keep = ((v >= 0) & (v < len(vertices))).all(axis=1)
    corners, tri_material = corners[keep], tri_material[keep]
    if not len(corners):
        return None
    positions = vertices[corners[:, :, 0]]
    normals = _face_normals(positions)
    if loader.normals:
        table = np.asarray(loader.normals, dtype=np.float64).reshape(-1, 3)
        n = corners[:, :, 2]
        valid = ((n >= 0) & (n < len(table))).all(axis=1)
        normals[valid] = table[n[valid]]
    uvs = np.full(corners.shape[:2] + (2,), np.nan)
    if loader.texcoords:
        table = np.asarray(loader.texcoords, dtype=np.float64).reshape(-1, 2)
        t = corners[:, :, 1]
        valid = ((t >= 0) & (t < len(table))).all(axis=1)
        uvs[valid] = table[t[valid]]
    materials = []
    for name in loader._faces.material_names:            # a few: Python is fine
        material = loader.materials.get(name) or loader.materials.get('default') or {}
        colour = tuple(float(c) for c in material.get('color', (0.8, 0.8, 0.8))[:3])
        texture = None
        if material.get('texture'):
            texture = _load_texture_file(_obj_texture_path(material, material['texture']))
        materials.append((colour, texture, True))
    return Mesh(positions, normals, uvs, tri_material.astype(np.int64), materials)


def _glb_texture(loader, path, ref):
    if not ref:
        return None
    if ref.startswith('__glb_embedded__'):
        try:
            view = loader.buffer_views[int(ref.split('__')[2])]
            buffer = loader.buffers[int(view.get('buffer', 0))]
            start = int(view.get('byteOffset', 0))
            return _texture_array(bytes(buffer[start:start + int(view['byteLength'])]))
        except (ValueError, KeyError, IndexError, TypeError):
            return None
    if ref.startswith('data:'):
        try:
            import base64
            return _texture_array(base64.b64decode(ref.split(',', 1)[1]))
        except Exception:
            return None
    from engine.asset_paths import companion_path
    return _load_texture_file(companion_path(path, ref))


def load_glb(path):
    from engine.glb_loader import GLBLoader, _read_bounded
    data = _read_bounded(path)
    if data is None:
        return None
    loader = GLBLoader()
    if not loader.load_bytes(data, path):
        return None
    names = list(loader.materials)
    index = {name: k for k, name in enumerate(names)}
    blocks = []
    for prim in loader._primitives():
        pos, idx = prim['positions'], prim['indices']
        if pos is None or prim.get('mode', 4) != 4:
            continue
        tri = (np.asarray(idx, dtype=np.int64) if idx is not None
               else np.arange(len(pos), dtype=np.int64))
        tri = tri[:len(tri) - len(tri) % 3].reshape(-1, 3)
        if not len(tri):
            continue
        corners = pos[:, :3].astype(np.float64)[tri]
        normals = _face_normals(corners)
        nrm = prim['normals']
        if nrm is not None and nrm.shape[1] >= 3 and len(nrm) >= len(pos):
            normals = nrm[:, :3].astype(np.float64)[tri]
        uvs = np.full(tri.shape + (2,), np.nan)
        uv = prim['uvs']
        if uv is not None and uv.shape[1] >= 2 and len(uv) >= len(pos):
            uvs = uv[:, :2].astype(np.float64)[tri]
        mat = index.get(prim['material'], -1)
        blocks.append((corners, normals, uvs, np.full(len(tri), mat, dtype=np.int64)))
    if not blocks:
        return None
    materials = []
    for name in names:
        material = loader.materials[name]
        colour = tuple(float(c) for c in material.get('color', (0.8, 0.8, 0.8))[:3])
        materials.append((colour, _glb_texture(loader, path, material.get('texture')), False))
    materials.append(((0.8, 0.8, 0.8), None, False))       # -1: no material
    material = np.concatenate([b[3] for b in blocks])
    material[material < 0] = len(materials) - 1
    return Mesh(np.concatenate([b[0] for b in blocks]), np.concatenate([b[1] for b in blocks]),
                np.concatenate([b[2] for b in blocks]), material, materials)


def load_mesh(path):
    ext = os.path.splitext(os.fspath(path))[1].lower()
    if ext == '.obj':
        return load_obj(path)
    if ext in ('.glb', '.gltf'):
        return load_glb(path)
    return None


# -- drawing --------------------------------------------------------------

def _view_matrix():
    """Model space to view space (x right, y up, z towards the viewer):
    turned :data:`YAW` about Y, then tipped :data:`PITCH` -- the
    wireframe's view, so both modes show a model from the same side."""
    cy, sy, cx, sx = math.cos(YAW), math.sin(YAW), math.cos(PITCH), math.sin(PITCH)
    yaw = np.array(((cy, 0.0, -sy), (0.0, 1.0, 0.0), (sy, 0.0, cy)))
    pitch = np.array(((1.0, 0.0, 0.0), (0.0, cx, -sx), (0.0, sx, cx)))
    return pitch @ yaw


def rasterize(mesh, size):
    """``(triangle, barycentrics)`` per pixel of a *size*-square picture of
    *mesh*: (size, size) int (-1 where empty) and (size, size, 3) float."""
    view = _view_matrix()
    corners = mesh.positions @ view.T                         # (T, 3, 3)
    finite = np.isfinite(corners).all(axis=(1, 2))
    if not finite.any():
        return None
    points = corners[finite].reshape(-1, 3)
    low, high = points.min(axis=0), points.max(axis=0)
    extent = float(max(high[0] - low[0], high[1] - low[1]))
    scale = size * (1.0 - 2.0 * MARGIN) / extent if extent > 0 else 1.0
    centre = (low + high) * 0.5
    sx = size * 0.5 + (corners[:, :, 0] - centre[0]) * scale  # (T, 3)
    sy = size * 0.5 - (corners[:, :, 1] - centre[1]) * scale
    depth = corners[:, :, 2]

    x0, y0, x1, y1, x2, y2 = sx[:, 0], sy[:, 0], sx[:, 1], sy[:, 1], sx[:, 2], sy[:, 2]
    area = (x1 - x0) * (y2 - y0) - (x2 - x0) * (y1 - y0)
    with np.errstate(invalid='ignore'):
        lo_x = np.clip(np.ceil(np.minimum(np.minimum(x0, x1), x2) - 0.5), 0, size)
        hi_x = np.clip(np.floor(np.maximum(np.maximum(x0, x1), x2) - 0.5), -1, size - 1)
        lo_y = np.clip(np.ceil(np.minimum(np.minimum(y0, y1), y2) - 0.5), 0, size)
        hi_y = np.clip(np.floor(np.maximum(np.maximum(y0, y1), y2) - 0.5), -1, size - 1)
    width = (hi_x - lo_x + 1)
    height = (hi_y - lo_y + 1)
    usable = finite & (np.abs(area) > 1e-9) & (width > 0) & (height > 0)
    ids = np.flatnonzero(usable)
    width = width[ids].astype(np.int64)
    height = height[ids].astype(np.int64)
    counts = width * height

    zbuf = np.full(size * size, -np.inf)
    owner = np.full(size * size, -1, dtype=np.int64)
    bary = np.zeros((size * size, 3))
    with np.errstate(divide='ignore'):
        inv_area = 1.0 / area                # unusable triangles are never read
    ends = np.cumsum(counts)
    first = 0
    while first < len(ids):
        # As many triangles as keep the chunk near CHUNK pairs (at least one).
        base = ends[first - 1] if first else 0
        last = max(first + 1, int(np.searchsorted(ends, base + CHUNK, side='right')))
        tri = ids[first:last]
        w, n = width[first:last], counts[first:last]
        t = np.repeat(tri, n)
        local = np.arange(int(n.sum())) - np.repeat(np.cumsum(n) - n, n)
        ww = np.repeat(w, n)
        px = lo_x[t].astype(np.int64) + local % ww
        py = lo_y[t].astype(np.int64) + local // ww
        cx_, cy_ = px + 0.5, py + 0.5
        b0 = ((x1[t] - cx_) * (y2[t] - cy_) - (x2[t] - cx_) * (y1[t] - cy_)) * inv_area[t]
        b1 = ((x2[t] - cx_) * (y0[t] - cy_) - (x0[t] - cx_) * (y2[t] - cy_)) * inv_area[t]
        b2 = 1.0 - b0 - b1
        inside = (b0 >= -1e-6) & (b1 >= -1e-6) & (b2 >= -1e-6)
        t, px, py = t[inside], px[inside], py[inside]
        b = np.stack((b0[inside], b1[inside], b2[inside]), axis=1)
        z = (b * depth[t]).sum(axis=1)
        pixel = py * size + px
        np.maximum.at(zbuf, pixel, z)
        win = z >= zbuf[pixel]
        owner[pixel[win]] = t[win]
        bary[pixel[win]] = b[win]
        first = last
    return owner.reshape(size, size), bary.reshape(size, size, 3)


def shade(mesh, owner, bary):
    """The RGBA float picture (0..1) of the pixels :func:`rasterize` found."""
    size = owner.shape[0]
    out = np.zeros((size, size, 4))
    covered = owner >= 0
    if not covered.any():
        return out
    t = owner[covered]
    b = bary[covered]                                        # (K, 3)
    view = _view_matrix()
    normal = np.einsum('kc,kcd->kd', b, mesh.normals[t]) @ view.T
    normal /= np.maximum(np.linalg.norm(normal, axis=1, keepdims=True), 1e-12)
    normal[normal[:, 2] < 0] *= -1.0                         # two-sided
    key = KEY_LIGHT / np.linalg.norm(KEY_LIGHT)
    fill = FILL_LIGHT / np.linalg.norm(FILL_LIGHT)
    light = (AMBIENT + 0.78 * np.clip(normal @ key, 0, None)
             + 0.22 * np.clip(normal @ fill, 0, None))

    material = mesh.material[t]
    colour = np.empty((len(t), 3))
    for k, (rgb, texture, flip_v) in enumerate(mesh.materials):   # small N
        group = material == k
        if not group.any():
            continue
        colour[group] = rgb
        if texture is None:
            continue
        uv = np.einsum('kc,kcd->kd', b[group], mesh.uvs[t[group]])
        ok = np.isfinite(uv).all(axis=1)
        if not ok.any():
            continue
        h, w = texture.shape[:2]
        u = np.mod(uv[ok, 0], 1.0)
        v = np.mod(uv[ok, 1], 1.0)
        col = np.minimum((u * w).astype(np.int64), w - 1)
        row = np.minimum((((1.0 - v) if flip_v else v) * h).astype(np.int64), h - 1)
        sampled = texture[row, col].astype(np.float64) / 255.0 * np.asarray(rgb)
        rows = np.flatnonzero(group)[ok]
        colour[rows] = sampled
    out[covered, :3] = np.clip(colour * light[:, None], 0.0, 1.0)
    out[covered, 3] = 1.0
    return out


def render(path, edge=THUMBNAIL_EDGE):
    """The model at *path* drawn as an (edge, edge, 4) uint8 RGBA array, or
    None when it cannot be read or has nothing to draw."""
    mesh = load_mesh(path)
    if mesh is None or not len(mesh.positions):
        return None
    size = edge * SUPERSAMPLE
    drawn = rasterize(mesh, size)
    if drawn is None:
        return None
    picture = shade(mesh, *drawn)
    if SUPERSAMPLE > 1:
        # Average SxS blocks, colour weighted by coverage (premultiplied).
        s = SUPERSAMPLE
        premul = picture.copy()
        premul[..., :3] *= premul[..., 3:4]
        premul = premul.reshape(edge, s, edge, s, 4).mean(axis=(1, 3))
        alpha = premul[..., 3:4]
        premul[..., :3] = np.where(alpha > 0, premul[..., :3] / np.maximum(alpha, 1e-12), 0.0)
        picture = premul
    if not (picture[..., 3] > 0).any():
        return None
    return np.round(np.clip(picture, 0.0, 1.0) * 255.0).astype(np.uint8)
