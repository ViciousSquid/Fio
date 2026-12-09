"""``# fio:scale=`` in an OBJ: the model loads at that size, its file as modelled."""

import pytest

from engine.obj_loader import OBJLoader, scale_tag

CUBE = """# a 10-unit box
{tag}
v 0 0 0
v 10 0 0
v 10 10 0
v 0 10 10
f 1 2 3
f 1 3 4
"""


@pytest.mark.parametrize('line, value', [
    ('# fio:scale=0.5556', 0.5556),
    ('#fio:scale=2 (modelled in half units)', 2.0),
    ('# FIO:SCALE = 0.7', 0.7),
    ('# fio:scale=0', None),
    ('# fio:scale=-1', None),
    ('# fio:scale=big', None),
    ('# fio:up=z', None),
])
def test_the_tag_reads_a_positive_factor(line, value):
    assert scale_tag(line) == value


def test_a_tagged_model_loads_scaled():
    loader = OBJLoader()
    assert loader.load_text(CUBE.format(tag='# fio:scale=0.5'), 'box.obj')
    assert loader.scale == 0.5
    assert max(v[1] for v in loader.vertices) == pytest.approx(5.0)
    assert max(v[2] for v in loader.vertices) == pytest.approx(5.0)


def test_an_untagged_model_loads_as_modelled():
    loader = OBJLoader()
    assert loader.load_text(CUBE.format(tag=''), 'box.obj')
    assert loader.scale == 1.0
    assert max(v[1] for v in loader.vertices) == pytest.approx(10.0)
