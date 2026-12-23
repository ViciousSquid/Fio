#!/usr/bin/env python3
"""Make one theme pack of a folder: assets/theme_1970s.fiopak.

    pip install pyoxipng pillow zopfli
    python fio-rs/tools/make_theme_pack.py FOLDER assets/theme_1970s.fiopak

FOLDER holds `assets/...` and `maps/*.json`, as the pack will (unzip a pack to
get one). GitHub takes no file of 100 MiB or more, and the 1970s are near it, so
every file is made as small as it can be. Nothing is lost, and each picture's
pixels are compared with the original's, but for the relief maps (`_n.webp`):
those are rounded, by 4 of 255 at most, and are a third smaller for it. They
need `cwebp` (Debian: `apt install webp`).

What has been shrunk is kept in FOLDER.small, so a second run is quick.
"""
import hashlib
import io
import json
import os
import struct
import subprocess
import sys
import tempfile
import zlib
from multiprocessing import Pool

LIMIT = 100 * 1024 * 1024
STAMP = 1 << 21 | 1 << 16  # 1 January 1980: the same pack every time


def pixels(data):
    from PIL import Image
    image = Image.open(io.BytesIO(data))
    return image.size, image.convert('RGBA').tobytes()


ROUNDED = 4


def rounded(name, data):
    """A relief map, no channel of it more than ROUNDED away."""
    from PIL import ImageChops, Image
    with tempfile.TemporaryDirectory() as at:
        a, b = os.path.join(at, 'a.webp'), os.path.join(at, 'b.webp')
        with open(a, 'wb') as f:
            f.write(data)
        subprocess.run(['cwebp', '-quiet', '-near_lossless', '40', '-m', '6', '-q', '100', '-exact', a, '-o', b], check=True)
        out = open(b, 'rb').read()
    old, new = (Image.open(io.BytesIO(d)).convert('RGBA') for d in (data, out))
    if old.size != new.size or max(hi for _, hi in ImageChops.difference(old, new).getextrema()) > ROUNDED:
        raise SystemExit(f'{name}: too far from what it was')
    return min(out, data, key=len)


def smaller(name, data):
    """`data` in fewer bytes, the same to whoever reads it."""
    if name.endswith('_n.webp'):
        return rounded(name, data)
    if name.endswith('.png'):
        import oxipng
        out = oxipng.optimize_from_memory(data, level=5, strip=oxipng.StripChunks.none())
    elif name.endswith('.webp'):
        from PIL import Image
        held = io.BytesIO()
        Image.open(io.BytesIO(data)).save(held, 'webp', lossless=True, quality=100, method=6, exact=True)
        out = held.getvalue()
    else:
        return data
    if pixels(out) != pixels(data):
        raise SystemExit(f'{name}: the pixels changed')
    return min(out, data, key=len)


def member(job):
    """(name, crc, size, method, payload) of one file."""
    folder, name = job
    kept = os.path.join(folder.rstrip('/') + '.small', name)
    if os.path.exists(kept):
        data = open(kept, 'rb').read()
    else:
        data = smaller(name, open(os.path.join(folder, name), 'rb').read())
        os.makedirs(os.path.dirname(kept), exist_ok=True)
        with open(kept + '.part', 'wb') as f:
            f.write(data)
        os.replace(kept + '.part', kept)
    if name.endswith('.mat.json'):
        # A texture's maps say which file they were made from, by its checksum.
        doc = json.loads(data)
        made = doc.get('generated') or {}
        for end in ('.png', '.jpg', '.jpeg', '.ppm'):
            old = os.path.join(folder, name[:-9] + end)
            new = os.path.join(folder.rstrip('/') + '.small', name[:-9] + end)
            if os.path.exists(old):
                was = hashlib.sha256(open(old, 'rb').read()).hexdigest()
                if made.get('source_sha256') == was:
                    if not os.path.exists(new):
                        member((folder, name[:-9] + end))
                    now = hashlib.sha256(open(new, 'rb').read()).hexdigest()
                    data = data.replace(was.encode(), now.encode())
    crc = zlib.crc32(data)
    best = (0, data)
    if not name.endswith(('.png', '.webp')):
        done = os.path.join(folder.rstrip('/') + '.small', '.packed', f'{crc:08x}-{len(data)}')
        if os.path.exists(done):
            packed = open(done, 'rb').read()
        else:
            import zopfli.zlib
            packed = zopfli.zlib.compress(data, numiterations=2 if len(data) > 1 << 20 else 8)[2:-4]
            os.makedirs(os.path.dirname(done), exist_ok=True)
            with open(done, 'wb') as f:
                f.write(packed)
        if zlib.decompress(packed, -15) != data:
            raise SystemExit(f'{name}: not packed right')
        if len(packed) < len(data):
            best = (8, packed)
    return name, crc, len(data), *best


def main(folder, out):
    names = []
    for at, _, files in os.walk(folder):
        names += [os.path.relpath(os.path.join(at, f), folder).replace(os.sep, '/') for f in files]
    names.sort()
    with Pool() as pool:
        done = pool.map(member, [(folder, n) for n in names], 1)
    body, listing = bytearray(), bytearray()
    for name, crc, size, method, payload in done:
        raw = name.encode()
        flags = 0 if name.isascii() else 0x800
        fields = struct.pack('<HHIIIIHH', flags, method, STAMP, crc, len(payload), size, len(raw), 0)
        listing += struct.pack('<IHH', 0x02014B50, 20, 20) + fields + struct.pack('<HHHII', 0, 0, 0, 0, len(body)) + raw
        body += struct.pack('<IH', 0x04034B50, 20) + fields + raw + payload
    comment = b'fiopak 4'
    end = struct.pack('<IHHHHIIH', 0x06054B50, 0, 0, len(done), len(done), len(listing), len(body), len(comment))
    data = bytes(body + listing) + end + comment
    print(f'{len(done)} files, {len(data)} bytes ({len(data) / LIMIT:.1%} of what GitHub takes)')
    if len(data) >= LIMIT:
        raise SystemExit('Too big for GitHub: not written')
    with open(out, 'wb') as f:
        f.write(data)


if __name__ == '__main__':
    main(*sys.argv[1:3])
