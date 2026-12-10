"""``obj_collision_mesh`` reads an OBJ's positions and faces in bulk for
collision: exactly what ``OBJLoader`` and fanning its faces give, or None
when the file holds what only the full parser reads the same way -- the
caller then loads it with OBJLoader. A detailed model's first read was a
stall of a few hundred milliseconds in a Big World walk."""

import numpy as np
import pytest

from engine.obj_loader import OBJLoader, obj_collision_mesh, obj_vertices


def _full(path):
    loader = OBJLoader()
    assert loader.load(str(path))
    vertices = np.asarray(loader.vertices, dtype=np.float64).reshape(-1, 3)
    tris = []
    for face in loader.faces:
        corners = [c[0] for c in face['vertices']]
        tris += [(corners[0], corners[k], corners[k + 1]) for k in range(1, len(corners) - 1)]
    return vertices, np.asarray(tris, dtype=np.int64).reshape(-1, 3)


CASES = {
    "triangles and quads": "v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nv 0 0 1\n"
                           "f 1 2 3\nf 1 2 3 4\nf 2 3 4 5 1\n",
    "texture and normal indices": "v 0 0 0\nv 1 0 0\nv 1 1 0\nvt 0 0\nvn 0 0 1\n"
                                  "f 1/1/1 2/1/1 3/1/1\nf 1//1 2//1 3//1\nf 1/1 2/1 3/1\n",
    "objects one after another": "o a\nv 0 0 0\nv 1 0 0\nv 1 1 0\nf 1 2 3\n"
                                 "o b\nv 0 0 5\nv 1 0 5\nv 1 1 5\nf 4 5 6\nf 1 2 6\n",
    "tags, materials and a short face": "# fio:up=z\n# fio:scale=2\nmtllib x.mtl\n"
                                        "v 0 0 0\nv 1 0 0\nv 1 1 1\nusemtl m\nf 1 2\nf 1 2 3\n",
    "windows line endings": "v 0 0 0\r\nv 1 0 0\r\nv 1 1 0\r\nf 1 2 3\r\n",
    "a fourth coordinate": "v 0 0 0 1\nv 1 0 0 1\nv 1 1 0 1\nf 1 2 3\n",
}


@pytest.mark.parametrize("name", sorted(CASES))
def test_it_reads_what_the_full_loader_reads(tmp_path, name):
    path = tmp_path / "m.obj"
    path.write_bytes(CASES[name].encode())
    quick = obj_collision_mesh(str(path))
    assert quick is not None
    vertices, triangles = _full(path)
    assert np.array_equal(quick[0], vertices)
    assert np.array_equal(quick[1], triangles)
    assert np.array_equal(obj_vertices(str(path)), vertices)


@pytest.mark.parametrize("text", [
    "v 0 0 0\nv 1 0 0\nv 1 1 0\nf -3 -2 -1\n",          # relative indices
    "v 0 0 0\nv 1 0 0\nf 1 2 3\nv 1 1 0\n",             # a face before its vertex
    "v 0 0 0\nv 1 0 0\nv 1 1 0\n  f 1 2 3\n",           # an indented record
    "v 0 0 0\nv 1 0 0\nv 1 1 0\nf 1 2 3 # x\n",         # a word in a face
    "v 0 0 0\nv 1 0 0\nv 1 1 0\nf /1/1 2 3\n",          # a missing index
    "v 0 0 0\nv 1 0 0\nv 1 1 0\nf 1 2 9\n",             # out of range
])
def test_what_only_the_full_loader_reads_alike_is_left_to_it(tmp_path, text):
    path = tmp_path / "m.obj"
    path.write_text(text)
    assert obj_collision_mesh(str(path)) is None


def test_a_file_that_cannot_be_read_gives_none(tmp_path):
    assert obj_collision_mesh(str(tmp_path / "missing.obj")) is None
