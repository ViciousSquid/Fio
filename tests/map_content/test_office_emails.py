"""tools/office_emails.py: the 1970s terminals' mail. The corporate memo is
the same on every terminal that shows it, each personal message belongs to
one terminal, every screen fits 80 columns by 24 rows, and the GUI it makes
is a green terminal on the Terminal_70s model's screen."""
import importlib.util
from collections import Counter
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[2]


@pytest.fixture(scope='module')
def mail():
    spec = importlib.util.spec_from_file_location('office_emails', ROOT / 'tools' / 'office_emails.py')
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


INDICES = list(range(600)) + list(range(10000, 10400))


def test_most_terminals_show_mail_in_the_set_mix(mail):
    kinds = Counter(mail.kind_of(i) for i in INDICES)
    mail_kinds = kinds['corporate'] + kinds['personal'] + kinds['junk'] + kinds['listing'] + kinds['draft']
    assert mail_kinds / len(INDICES) > 0.9
    assert kinds['personal'] > kinds['corporate'] > kinds['junk'] > 0


def test_the_corporate_memo_is_the_same_everywhere(mail):
    pages = {tuple(mail.terminal_screen(i)[2]) for i in INDICES if mail.kind_of(i) == 'corporate'}
    assert len(pages) == 1


def test_each_personal_message_is_on_one_terminal(mail):
    pages = [tuple(mail.terminal_screen(i)[2]) for i in INDICES if mail.kind_of(i) == 'personal']
    assert len(pages) == len(set(pages))


def test_screens_fit_the_terminal(mail):
    for i in INDICES:
        kind, title, lines, command = mail.terminal_screen(i)
        assert len(title) <= mail.COLUMNS and len(command) <= mail.COLUMNS, i
        assert len(lines) <= mail.ROWS - 4, (i, kind)
        assert all(len(line) <= mail.WIDTH for line in lines), (i, kind)
        # No braces: the GUI would read them as bindings.
        assert not any('{' in line or '}' in line for line in lines + [title, command]), i


def test_the_same_index_gives_the_same_screen(mail):
    assert mail.terminal_screen(41) == mail.terminal_screen(41)
    assert mail.layout(10007) == mail.layout(10007)


def test_layout_is_a_green_80_column_terminal(mail):
    from engine import gui_surface as gs
    props = mail.terminal_props(3)
    layout = props['gui_faces'][mail.SCREEN_MATERIAL]
    assert gs.is_terminal(layout)
    assert layout['phosphor'] == 'green' and layout['columns'] == 80
    assert layout['size'] == [640, 480]
    names = [e['name'] for e in layout['elements']]
    assert {'Title', 'Page', 'Commands', 'Cursor'} <= set(names)
    assert gs.bake(layout) is not None


def test_the_terminal_model_has_that_screen():
    from engine.asset_archives import prepare_asset_archives
    from engine import gui_models
    prepare_asset_archives(str(ROOT))
    screens = gui_models.screens('assets/models/1970s/Terminal_70s.obj')
    assert 'terminal_screen' in screens
    screen = screens['terminal_screen']
    # 4:3, facing +Z.
    import numpy as np
    width, height = np.linalg.norm(screen.right), np.linalg.norm(screen.down)
    assert abs(width / height - 4.0 / 3.0) < 0.02
    assert screen.normal[2] > 0.9
