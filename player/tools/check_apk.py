"""Check every APK native library, including p4a's compressed Python bundle.

ELF PT_LOAD segments must support 16 KiB pages. Uncompressed libraries must
also be ZIP-aligned to 16 KiB. This checks packaging, not device behavior.
"""
from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path
import struct
import tarfile
import zipfile

PAGE_SIZE = 16384


def check_elf(header: bytes, name: str, *, abi='arm64-v8a') -> None:
    if header[:6] != b"\x7fELF\x02\x01" or len(header) < 64:
        raise ValueError(f"{name}: expected a little-endian ELF64 library")
    machine = {'arm64-v8a': 183, 'x86_64': 62}[abi]
    if struct.unpack_from("<HH", header, 16) != (3, machine):
        raise ValueError(f"{name}: expected a {abi} shared library")
    offset = struct.unpack_from("<Q", header, 32)[0]
    size, count = struct.unpack_from("<HH", header, 54)
    if size != 56 or count == 0 or offset < 64 or offset + size * count > len(header):
        raise ValueError(f"{name}: invalid or oversized ELF program headers")
    loads = 0
    for index in range(count):
        kind, flags, file_offset, address, physical, file_size, memory_size, alignment = struct.unpack_from(
            "<IIQQQQQQ", header, offset + index * size)
        if kind == 1:  # PT_LOAD
            loads += 1
            if alignment < PAGE_SIZE or (address - file_offset) % PAGE_SIZE:
                raise ValueError(f"{name}: PT_LOAD segment is not 16 KiB aligned")
    if not loads:
        raise ValueError(f"{name}: no loadable ELF segments")


#: The JNI getter of a bootstrap the player does not use: jnius built for
#: it cannot load in the SDL2 app (p4a's genericndkbuild patch).
FOREIGN_JNI_GETTERS = (b"WebView_AndroidGetJNIEnv",)


def check_jni_getter(data: bytes, name: str) -> None:
    """A library calling another bootstrap's JNI getter fails to load on
    the device (``cannot locate symbol``), so the player quits at start."""
    for symbol in FOREIGN_JNI_GETTERS:
        if symbol in data:
            raise ValueError(f"{name}: needs {symbol.decode()}, which the SDL2 player "
                             "does not have (pyjnius built for genericndkbuild)")


def check_apk(path, *, abi='arm64-v8a') -> int:
    checked = 0
    bundled = 0
    with zipfile.ZipFile(path) as apk, open(path, "rb") as raw:
        if 'assets/private.tar' in apk.namelist():
            with apk.open('assets/private.tar') as private:
                with tarfile.open(fileobj=private, mode='r|*') as bundle:
                    for member in bundle:
                        if member.name.lstrip('./') in ('player/_SHOWCASE.fiopak', 'player/builtin.fiopak'):
                            raise ValueError(f'APK must import world assets, not bundle {member.name}')
        for entry in apk.infolist():
            if not entry.filename.startswith("lib/") or not entry.filename.endswith(".so"):
                continue
            if not entry.filename.startswith(f"lib/{abi}/"):
                raise ValueError(f"Unexpected ABI: {entry.filename}")
            with apk.open(entry) as library:
                if entry.filename.endswith("/libpybundle.so"):
                    # p4a deliberately calls its gzip/tar Python bundle .so.
                    # Inspect its extension modules without extracting files.
                    with tarfile.open(fileobj=library, mode="r|*") as bundle:
                        for member in bundle:
                            if member.isfile() and member.name.endswith(".so"):
                                with bundle.extractfile(member) as extension:
                                    data = extension.read()
                                check_elf(data[:1024 * 1024], member.name, abi=abi)
                                check_jni_getter(data, member.name)
                                checked += 1
                                bundled += 1
                    continue
                check_elf(library.read(1024 * 1024), entry.filename, abi=abi)
            if entry.compress_type == zipfile.ZIP_STORED:
                raw.seek(entry.header_offset)
                local_header = raw.read(30)
                name_size, extra_size = struct.unpack_from("<HH", local_header, 26)
                data_offset = entry.header_offset + 30 + name_size + extra_size
                if data_offset % PAGE_SIZE:
                    raise ValueError(f"{entry.filename}: uncompressed library is not ZIP-aligned to 16 KiB")
            checked += 1
    if not checked or not bundled:
        raise ValueError("APK is missing native libraries or p4a Python extension modules")
    return checked


def check_sources(path, project):
    """Reject stale APKs whose build input receipt differs from this checkout."""
    from player.tools.stage_runtime import player_source_hashes
    project = Path(project).resolve()
    with zipfile.ZipFile(path) as apk, apk.open('assets/private.tar') as private:
        names, receipt = set(), None
        with tarfile.open(fileobj=private, mode='r|*') as bundle:
            for member in bundle:
                name = member.name.removeprefix('./')
                names.add(name)
                if name == 'player/runtime-build.json' and member.isfile():
                    if receipt is not None or member.size > 1024*1024:
                        raise ValueError('Invalid or duplicate player build receipt')
                    receipt = json.loads(bundle.extractfile(member).read())
    if not receipt or receipt.get('desktop_sources_unchanged') is not True:
        raise ValueError('APK is missing a verified player build receipt')
    expected = player_source_hashes(project)
    if not expected or receipt.get('player_source_sha256') != expected:
        raise ValueError('APK player sources do not match the checkout; rebuild the APK')
    for source in expected:
        if source not in names and str(Path(source).with_suffix('.pyc')) not in names:
            raise ValueError(f'APK is missing recorded player module: {source}')
    for source, digest in receipt.get('source_sha256', {}).items():
        original = (project / source).resolve()
        if not original.is_relative_to(project) or not original.is_file():
            raise ValueError('Invalid shared-source path in APK build receipt')
        if hashlib.sha256(original.read_bytes()).hexdigest() != digest:
            raise ValueError(f'APK shared runtime source differs from checkout: {source}')
    return len(expected)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("apk", nargs="+")
    parser.add_argument('--abi', choices=('arm64-v8a', 'x86_64'), default='arm64-v8a')
    parser.add_argument('--project', help='also verify packaged player sources match this checkout')
    args = parser.parse_args(argv)
    for path in args.apk:
        count = check_apk(path, abi=args.abi)
        print(f"PASS: {path}: {count} {args.abi} libraries support 16 KiB page alignment")
        if args.project:
            count = check_sources(path, args.project)
            print(f'PASS: {path}: {count} player source hashes match the checkout')


if __name__ == "__main__":
    main()
