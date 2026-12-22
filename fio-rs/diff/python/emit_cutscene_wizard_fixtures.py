"""Emit the Cutscene Wizard fixture: ``editor.cutscene_wizard``'s real dialog
driven through a session without a window shown.

    PYTHONHASHSEED=0 QT_QPA_PLATFORM=offscreen \\
        python fio-rs/diff/python/emit_cutscene_wizard_fixtures.py

``level`` is the map; ``steps`` what is done, each with the lists, labels and
summary the dialog then shows; ``file`` the text of the cutscene file Apply
wrote, ``camera`` the LogicCamera it put in the map; ``poses`` the preview's
actor and camera at some times; ``reloaded`` the lists after the file is
loaded into a new dialog. The uuids count up from 1.

Writes ``fio-rs/diff/fixtures/cutscene_wizard/session.json``; read by
``fio-rs/crates/fio-app/src/cutscene_wizard_tests.rs``.
"""
import json
import os
import shutil
import sys
import tempfile
import types
import uuid

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))
OUT = os.path.join(REPO, 'fio-rs', 'diff', 'fixtures', 'cutscene_wizard')
os.chdir(REPO)
sys.path.insert(0, REPO)

import glm  # noqa: E402
from PyQt5 import QtWidgets  # noqa: E402

app = QtWidgets.QApplication([])

from editor import cutscene_wizard as cw  # noqa: E402
from editor.editor_state import EditorState  # noqa: E402

_count = [0]


def uuid4():
    _count[0] += 1
    return uuid.UUID(f'00000000-0000-4000-8000-{_count[0]:012d}')


LEVEL = {
    'version': 5,
    'brushes': [],
    'things': [
        {'type': 'monster', 'pos': [100, 0, 50], 'io_connections': [],
         'properties': {'id': 't-guard', 'name': 'guard', 'monster_type': 'human'}},
        {'type': 'light', 'pos': [0, 128, 0], 'io_connections': [],
         'properties': {'id': 't-lamp', 'name': 'lamp'}},
    ],
}


class Main(QtWidgets.QWidget):
    """What the dialog asks of MainWindow."""

    def __init__(self, root):
        super().__init__()
        self.root_dir = root
        self.file_path = os.path.join(root, 'maps', 'stage.json')
        self.state = EditorState()
        self.state.load_from_data(json.loads(json.dumps(LEVEL)), save_undo=False)
        camera = types.SimpleNamespace(
            pos=glm.vec3(0, 64, 256), yaw=-90.0, pitch=0.0, fov=90.0,
            get_front_vector=lambda: glm.vec3(0, 0, -1))
        logic = types.SimpleNamespace(camera=types.SimpleNamespace(
            set_editor_camera=lambda *a: None))
        self.view_3d = types.SimpleNamespace(camera=camera, logic_thread=logic)
        self.toasts = []

    def set_selected_objects(self, objects):
        self.state.selected_objects = list(objects)

    def update_all_ui(self):
        pass

    def save_state(self):
        pass

    def focus_on_object(self, _obj):
        pass

    def show_toast(self, text, level='info'):
        self.toasts.append([text, level])


def rows(widget):
    return [widget.item(i).text() for i in range(widget.count())]


def view(w):
    return {
        'actors': rows(w.actor_list), 'waypoints': rows(w.waypoint_list),
        'camera': rows(w.camera_keys_list), 'events': rows(w.event_list),
        'exact': rows(w.actor_keys_list), 'summary': w.summary.text(),
        'unsaved': w._has_unsaved_changes(),
        'waypoint_time': w.waypoint_time.value(), 'camera_time': w.camera_time.value(),
    }


def main():
    root = tempfile.mkdtemp()
    os.makedirs(os.path.join(root, 'assets', 'textures'))
    for name in ('title.png', 'b.jpg'):
        with open(os.path.join(root, 'assets', 'textures', name), 'wb') as handle:
            handle.write(b'x')
    cw.uuid.uuid4 = uuid4
    said = []
    for kind in ('warning', 'information'):
        setattr(QtWidgets.QMessageBox, kind,
                staticmethod(lambda _p, title, text, *_a: said.append([title, text])))
    QtWidgets.QMessageBox.question = staticmethod(
        lambda *_a: QtWidgets.QMessageBox.Yes)

    main_ = Main(root)
    camera = main_.view_3d.camera
    w = cw.CutsceneWizard(main_)
    steps = []

    def step(do, **args):
        steps.append(dict(args, do=do, view=view(w), said=list(said)))
        said.clear()

    def thing(aid):
        return next(t for t in main_.state.things if t.properties.get('id') == aid)

    def move(aid, *pos):
        thing(aid).pos = glm.vec3(*pos)
        step('move', id=aid, pos=list(pos))

    def look(pos, yaw, pitch):
        camera.pos, camera.yaw, camera.pitch = glm.vec3(*pos), yaw, pitch
        steps.append({'do': 'look', 'pos': list(pos), 'yaw': yaw, 'pitch': pitch})

    step('open')
    w._validate_for_save()
    step('save')
    w._add_waypoint()
    step('waypoint')
    w._create_temporary_actor('monster')
    one = w._current_actor_id()
    step('actor')
    w._add_waypoint()
    step('waypoint')
    move(one, 64, 8.5, -32)
    w._add_waypoint()
    step('waypoint')
    main_.set_selected_objects([thing('t-lamp')])
    w._capture_selected_actors()
    step('capture', select=['t-lamp'])
    main_.set_selected_objects([thing('t-guard')])
    w._capture_selected_actors()
    step('capture', select=['t-guard'])
    w._create_temporary_actor('monster')
    two = w._current_actor_id()
    step('actor')
    w._select_actor_id(one)
    w._actor_selection_changed()
    step('choose', id=one)
    w.waypoint_action.setCurrentIndex(1)
    w._add_waypoint()
    step('waypoint', attack=True)
    w.waypoint_target.setCurrentIndex(w.waypoint_target.findData('t-guard'))
    w._add_waypoint()
    step('waypoint', attack=True, target='t-guard')
    w.waypoint_target.setCurrentIndex(w.waypoint_target.findData(two))
    w._add_waypoint()
    step('waypoint', attack=True, target=two)
    w.waypoint_action.setCurrentIndex(0)
    w.waypoint_target.setCurrentIndex(w.waypoint_target.findData('t-guard'))
    w._add_waypoint()
    step('waypoint', target='t-guard')
    w._capture_camera_keyframe()
    step('camera')
    look((10.5, 70, 200), -80.25, 12.5)
    w.look_at.setCurrentIndex(w.look_at.findData(two))
    w._capture_camera_keyframe()
    step('camera', look_at=two)
    w.camera_time.setValue(8)
    w.look_at.setCurrentIndex(0)
    w.camera_teleport.setChecked(True)
    look((-40, 32, 90), 10.0, -5.0)
    w._capture_camera_keyframe()
    step('camera', time=8.0, teleport=True)
    w.camera_keys_list.setCurrentRow(1)
    w.camera_edit_time.setValue(4.5)
    w._set_selected_camera_keyframe_time()
    step('camera_time', row=1, time=4.5)

    w.message_time.setValue(3)
    w.message_line.setCurrentIndex(1)
    w.message_text.setText('Who goes "there"? \u00e9')
    w._add_message()
    step('message', time=3.0, line='message2', text='Who goes "there"? \u00e9')
    w.io_time.setValue(1.25)
    w.io_source.setCurrentIndex(w.io_source.findData('t-lamp'))
    names = [w.io_output.itemText(i) for i in range(w.io_output.count())]
    w.io_output.setCurrentText('TurnOff')
    w.io_parameter.setText('x')
    w._add_io_event()
    step('io', time=1.25, target='t-lamp', input='TurnOff', parameter='x', names=names)

    def image(time, path, duration, fade_in, fade_out, placement, size):
        w.image_time.setValue(time)
        w.image_path.setText(path)
        w.image_duration.setValue(duration)
        w.image_fade_in.setValue(fade_in)
        w.image_fade_out.setValue(fade_out)
        w.image_placement.setCurrentIndex(w.image_placement.findData(placement))
        w.image_size.setValue(size)
        w._add_image()
        step('image', time=time, image=path, duration=duration, fade_in=fade_in,
             fade_out=fade_out, placement=placement, size=size)

    image(2.0, 'assets/textures/title.png', 1.0, 1.0, 2.0, 'top_left', 35)
    image(2.5, 'assets\\textures/./b.jpg', 3.0, 0.0, 0.5, 'center', 50)
    for bad in ('', '/etc/x.png', 'C:\\x.png', 'http://x/y.png', '//host/x.png',
                'assets/../x.png', 'textures/a.png', 'assets/a.txt',
                'assets/textures/none.png'):
        image(0.0, bad, 1.0, 0.0, 0.0, 'center', 50)

    w._select_actor_id(one)
    w.waypoint_list.setCurrentRow(2)
    w._remove_selected_waypoint()
    step('remove_waypoint', row=2)
    main_.set_selected_objects([thing(one), thing(two)])
    w.actor_time.setValue(6)
    w._capture_actor_keyframe()
    step('exact', time=6.0, select=[one, two])

    poses = []
    w._preview_start()
    for time in (0.0, 0.5, 1.0, 3.3, 4.5, 6.2, 7.9, 8.0):
        w._preview_time = time
        w._preview_apply()
        poses.append({
            'time': time, 'label': w.preview_time_label.text(),
            'actors': {aid: [cw._v3(thing(aid).pos), float(thing(aid).angle)]
                       for aid in w.actor_tracks},
            'camera': [cw._v3(camera.pos), camera.yaw, camera.pitch, camera.fov]})
    w._preview_stop_and_restore()
    step('previewed')

    w.name.setText(' The Meeting ')
    w.filename.setText('scenes/meeting')
    w.radius.setValue(96.5)
    w.trigger_mode.setCurrentIndex(2)
    w.once.setChecked(False)
    w._apply_to_map()
    step('apply', name=' The Meeting ', filename='scenes/meeting', radius=96.5,
         trigger=2, once=False)
    with open(os.path.join(root, 'cutscenes', 'meeting.json'), encoding='utf-8') as handle:
        text = handle.read()
    level = json.loads(json.dumps(main_.state.get_level_data()))
    toasts = list(main_.toasts)

    again = cw.CutsceneWizard(main_)
    reloaded = dict(view(again), name=again.name.text(), filename=again.filename.text(),
                    trigger=again.trigger_mode.currentIndex(), radius=again.radius.value(),
                    once=again.once.isChecked(), text=json.dumps(
                        {k: v for k, v in again._build_cutscene_data().items() if k != 'id'},
                        indent=2, ensure_ascii=False))
    again._select_actor_id(two)
    again._remove_selected_actors()
    removed = view(again)
    again._delete_temporary_actors()

    os.makedirs(OUT, exist_ok=True)
    path = os.path.join(OUT, 'session.json')
    with open(path, 'w', encoding='utf-8', newline='\n') as handle:
        json.dump({'level': LEVEL, 'steps': steps, 'poses': poses, 'file': text,
                   'things': level['things'], 'toasts': toasts,
                   'reloaded': reloaded, 'removed': removed}, handle, indent=1)
        handle.write('\n')
    shutil.rmtree(root)
    print(f'{len(steps)} steps')


if __name__ == '__main__':
    main()
