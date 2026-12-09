"""Clip and nodraw in the editor, and editing a model's collision as brushes.

* Nodraw is a face's own texture: the FACE tool puts it on one face and
  every other face keeps its own (all different) texture; the brush stays
  what it was.
* A brush clip (or nodraw) on every face is a plain solid brush: what it
  was beside that (a trigger, a shader, a colour) goes, in the same undo
  step.
* A clip brush's page has its Blocks filter.
* A model's Collision tab offers Simplified, and Edit puts its collision in
  the scene as clip brushes that Save writes to the model's collision file
  and Discard takes away -- each one undo step.
"""

import json
import os

import pytest

pytest.importorskip("PyQt5", reason="Qt is not available in this environment")

from engine import brush_faces as bf  # noqa: E402
from engine import brush_kinds  # noqa: E402
from tests.helpers.worlds import angled_brush, box_brush  # noqa: E402

pytestmark = pytest.mark.qt

DIFFERENT = {tag: f'face_{tag}.png' for tag in bf.FACE_TAGS}


def _textures(brush):
    return {key: bf.face_record(brush, key).get('texture') for key in bf.face_keys(brush)}


def _pick(monkeypatch, host, name):
    monkeypatch.setattr(host.asset_browser, 'get_selected_filepath',
                        lambda: f'/assets/textures/{name}')


@pytest.mark.parametrize('angled', [False, True])
def test_face_puts_nodraw_on_one_face_and_leaves_the_others(main_window, monkeypatch, angled):
    host = main_window
    make = angled_brush if angled else box_brush
    brush = make('wall', (0, 0, 0), (128, 128, 128), textures=dict(DIFFERENT),
                 colour=[0.2, 0.4, 0.6])
    host.state.brushes.append(brush)
    before = _textures(brush)
    _pick(monkeypatch, host, 'nodraw.jpg')
    host.apply_texture_to_specific_face(brush, 'top')
    after = _textures(brush)
    assert after['top'] == 'nodraw.jpg'
    assert {k: v for k, v in after.items() if k != 'top'} == \
           {k: v for k, v in before.items() if k != 'top'}
    assert len({v for k, v in after.items() if k in bf.FACE_TAGS}) == 6
    assert bf.solid_tool_kind(brush) is None
    assert brush['colour'] == [0.2, 0.4, 0.6]           # an ordinary brush still


def test_clip_on_every_face_makes_a_trigger_a_plain_clip_brush_in_one_step(
        main_window, monkeypatch):
    host = main_window
    brush = box_brush('t', (0, 0, 0), (64, 64, 64), textures=dict(DIFFERENT),
                      is_trigger=True, trigger_filters=['player'])
    host.state.brushes.append(brush)
    _pick(monkeypatch, host, 'clip.jpg')
    for face in bf.FACE_TAGS:
        host.apply_texture_to_specific_face(brush, face)
    live = host.state.brushes[-1]
    assert bf.is_clip(live)
    assert 'is_trigger' not in live and 'trigger_filters' not in live
    host.undo()                     # the last face's step, the trigger with it
    live = host.state.brushes[-1]
    assert live.get('is_trigger') and not bf.is_clip(live)


def test_a_clip_brush_page_has_its_blocks_filter(main_window):
    host = main_window
    brush = box_brush('c', (0, 0, 0), (64, 64, 64),
                      textures={tag: 'clip.jpg' for tag in bf.FACE_TAGS})
    host.state.brushes.append(brush)
    host.set_selected_objects([brush])
    panel = host.property_editor
    panel.set_object(brush, force=True)
    boxes = {a: panel._widgets.get(f'clip_filter_{a}_cb')
             for a in ('player', 'props', 'monsters')}
    assert all(cb is not None and cb.isChecked() for cb in boxes.values())
    boxes['monsters'].setChecked(False)
    assert brush[brush_kinds.CLIP_FILTERS_KEY] == ['player', 'props']
    assert brush_kinds.passes_mask(brush) & brush_kinds.PASS_MONSTERS


def test_a_clip_brush_takes_no_colour(main_window):
    host = main_window
    brush = box_brush('c', (0, 0, 0), (64, 64, 64),
                      textures={tag: 'clip.jpg' for tag in bf.FACE_TAGS})
    host.state.brushes.append(brush)
    host.set_brush_colour(brush, (1.0, 0.0, 0.0))
    assert 'colour' not in brush


# -- a model's collision ---------------------------------------------------------------

MODEL = 'Retro_Office_Desk.obj'


@pytest.fixture
def desk(main_window, tmp_path, monkeypatch):
    import zipfile
    from engine import collision_file
    from engine.prop_entity import Prop
    # The window works in tmp_path: the model is read from its assets.
    root = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
    models = tmp_path / 'assets' / 'models'
    models.mkdir(parents=True, exist_ok=True)
    # The desk ships in the office pack (assets/models_office.fiopak).
    with zipfile.ZipFile(os.path.join(root, 'assets', 'models_office.fiopak')) as pack:
        (models / MODEL).write_bytes(pack.read('assets/models/' + MODEL))
    target = tmp_path / 'desk.collision.json'
    monkeypatch.setattr(collision_file, 'collision_path', lambda _model: str(target))
    prop = Prop.for_model(MODEL, pos=[100.0, 0.0, 50.0])
    prop.properties['id'] = 'desk-1'
    main_window.state.things.append(prop)
    return prop, target


def test_the_collision_tab_offers_simplified_and_show(main_window, desk):
    host = main_window
    prop, _target = desk
    host.set_selected_objects([prop])
    panel = host.property_editor
    panel.set_object(prop, force=True)
    index = next(i for i in range(panel.tab_widget.count())
                 if panel.tab_widget.tabText(i) == 'Collision')
    panel.tab_widget.setCurrentIndex(index)
    combo = panel._widgets['prop_collision_combo']
    assert [combo.itemText(i) for i in range(combo.count())] == \
           ['Off', 'AABB', 'Mesh', 'Simplified']
    show = panel._widgets['prop_collision_show_cb']
    show.setChecked(True)
    assert host.config.getboolean('Display', 'show_model_collision')
    show.setChecked(False)
    assert not host.config.getboolean('Display', 'show_model_collision')
    assert panel._widgets['prop_collision_status'].text()


def test_edit_save_and_discard_a_models_collision(main_window, desk):
    from editor import collision_edit
    from engine import collision_file
    host = main_window
    prop, target = desk
    count = len(host.state.brushes)

    pieces = collision_edit.start(host, prop)
    assert pieces and all(bf.is_clip(b) for b in pieces)
    assert all(b[collision_file.PIECE_KEY] == 'desk-1' for b in pieces)
    assert prop.properties['collision_shape'] == 'simple'
    assert host.state.selected_objects == pieces
    # Its pieces stand where the desk is.
    xs = [b['pos'][0] for b in pieces]
    assert min(xs) > 0.0

    host.undo()
    assert len(host.state.brushes) == count

    host.redo()
    live = collision_edit.editing_pieces(host, host.state.things[-1])
    assert len(live) == len(pieces)
    # Move one piece, as any brush tool would, and save.
    live[0]['pos'][1] += 8.0
    path = collision_edit.save(host, host.state.things[-1])
    assert path == str(target) and os.path.exists(target)
    record = json.loads(target.read_text())
    assert record['version'] == 1 and len(record['pieces']) == len(pieces)
    assert len(host.state.brushes) == count
    host.undo()                                 # the pieces come back
    assert len(collision_edit.editing_pieces(host, host.state.things[-1])) == len(pieces)
    assert collision_edit.discard(host, host.state.things[-1])
    assert len(host.state.brushes) == count


def _painted_2d(view, draw):
    from PyQt5.QtGui import QImage, QPainter
    image = QImage(view.width(), view.height(), QImage.Format_ARGB32)
    image.fill(0xFF000000)
    painter = QPainter(image)
    draw(painter)
    painter.end()
    return image


@pytest.mark.parametrize('texture, kind', [('clip.jpg', 'clip'), ('nodraw.jpg', 'nodraw')])
def test_the_2d_views_fill_clip_and_nodraw_in_their_colours(main_window, texture, kind):
    from editor.view_2d import _BRUSH_STYLE_COLOURS
    host = main_window
    view = host.view_top
    view.resize(400, 400)
    view.pan_offset.setX(0.0); view.pan_offset.setY(0.0)
    view.zoom_factor = 1.0
    brush = box_brush('c', (0, 0, 0), (128, 64, 128),
                      textures={tag: texture for tag in bf.FACE_TAGS})
    host.state.brushes[:] = [brush]
    host.state.selected_objects.clear()
    image = _painted_2d(view, lambda p: view.draw_brushes(p, view.get_visible_world_bounds()))
    colour = image.pixelColor(200 + 30, 200 + 30)      # inside, clear of the label
    fill = _BRUSH_STYLE_COLOURS[kind][1]
    alpha = fill[3] / 255.0
    assert abs(colour.red() - fill[0] * alpha) <= 3, colour.getRgb()
    assert abs(colour.green() - fill[1] * alpha) <= 3, colour.getRgb()


def test_the_2d_views_draw_the_selected_models_collision_while_shown(main_window, monkeypatch):
    host = main_window
    view = host.view_top
    view.resize(400, 400)
    view.pan_offset.setX(0.0); view.pan_offset.setY(0.0)
    view.zoom_factor = 1.0
    import numpy as np
    lines = np.asarray([[-50, 0, 0], [50, 0, 0]], dtype=np.float32)
    shown = {'wire': (lines, [(0, 2, (0.0, 1.0, 0.0))])}
    monkeypatch.setattr(host.view_3d, 'selected_collision_lines',
                        lambda: shown['wire'], raising=False)
    image = _painted_2d(view, view.draw_model_collision)
    assert image.pixelColor(200, 200).green() > 200
    shown['wire'] = None                    # Show off: nothing
    image = _painted_2d(view, view.draw_model_collision)
    assert image.pixelColor(200, 200).green() == 0


def test_no_model_collision_is_built_in_play(main_window, monkeypatch):
    """Show's collision is an editing aid: in Play nothing builds it (that
    takes the logic thread's lock from the views' paint)."""
    view = main_window.view_3d
    if view.logic_thread is None:
        pytest.skip("no logic thread without a GL context")
    if not main_window.config.has_section('Display'):
        main_window.config.add_section('Display')
    main_window.config.set('Display', 'show_model_collision', 'True')
    monkeypatch.setattr(view, 'play_mode', True)
    assert view.selected_collision_lines() is None
