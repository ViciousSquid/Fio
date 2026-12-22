"""Emit the Logic Graph fixture: ``editor.logic_graph_widget``'s scene over
one map, after each step of a session with it.

    PYTHONHASHSEED=0 QT_QPA_PLATFORM=offscreen \\
        python fio-rs/diff/python/emit_logic_graph_fixtures.py

The real ``LogicGraphScene`` runs without a window. The fixture holds the
``level``, the font's sizes (``metrics``) and the width of every text a node
is measured by (``widths``), so the Rust side lays nodes out by the same
numbers, and for each step the nodes (place, size, pins shown), the wires
(with their labels and tooltips) and the connections without one. The last
step's ``saved`` is every entity's connections after Apply, and the nodes'
places, as the map file holds them.

Writes ``fio-rs/diff/fixtures/logic_graph/session.json``; read by
``fio-rs/crates/fio-app/tests/logic_graph.rs``.
"""
import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, '..', '..', '..'))
OUT = os.path.join(REPO, 'fio-rs', 'diff', 'fixtures', 'logic_graph')
os.chdir(REPO)
sys.path.insert(0, REPO)

from PyQt5.QtGui import QFontMetrics  # noqa: E402
from PyQt5.QtWidgets import QApplication  # noqa: E402

app = QApplication([])

from engine import gui_surface  # noqa: E402

# The two GUI inputs only the Rust engine has (PARITY.md, "An image over a
# whole GUI"), where it lists them.
_at = [i[0] for i in gui_surface.GUI_INPUTS].index('SetGuiBackground') + 1
gui_surface.GUI_INPUTS = (
    tuple(gui_surface.GUI_INPUTS[:_at])
    + (('ShowGuiImage', '', True), ('HideGuiImage', '', False))
    + tuple(gui_surface.GUI_INPUTS[_at:]))

from editor import logic_graph_widget as lg  # noqa: E402
from editor.editor_state import EditorState  # noqa: E402


def conn(output, target, input_, parameter='', delay=0.0, once=False, target_id=None):
    d = {'output': output, 'target': target, 'input': input_,
         'parameter': parameter, 'delay': delay, 'fire_once': once}
    if target_id:
        d['target_id'] = target_id
    return d


def brush(id_, name, x, io=(), **flags):
    d = {'pos': [x, 0, 0], 'size': [64, 64, 64], 'id': id_, 'name': name}
    d.update(flags)
    if io:
        d['io_connections'] = list(io)
    return d


def thing(type_, id_, name, x, io=(), **props):
    p = {'id': id_, 'name': name}
    p.update(props)
    return {'type': type_, 'pos': [x, 64, 0], 'properties': p,
            'io_connections': list(io)}


LEVEL = {
    'version': 5,
    'brushes': [
        brush('b-pad', 'pad', 0, is_trigger=True, io=[
            conn('OnTrigger', 'relay', 'Trigger', target_id='t-relay'),
            conn('OnTrigger', 'gone', 'Open', target_id='nobody'),
            conn('OnTrigger', 'door1', 'Explode'),
            conn('OnStartTouch', 'old_name', 'TurnOn', 'red', 0.5, True, 't-lamp'),
        ]),
        brush('b-door', 'door1', 200, is_door=True, io=[
            conn('OnFullyOpen', 'relay', 'Enable')]),
        brush('b-plain', '', 400, io=[conn('OnTrigger', 'relay', 'Trigger')]),
        brush('b-wall', 'wall', 600),
        # A lift panel: its GUI's buttons and rows are outputs of its own.
        brush('b-panel', 'panel', 800, io=[
            conn('OnFloor1', 'relay', 'Trigger', target_id='t-relay'),
            conn('OnFloorsLobby', 'panel', 'SetGuiParam', 'lit=1', target_id='b-panel'),
            conn('OnFloor9', 'relay', 'Trigger', target_id='t-relay'),
        ], textures={'north': 'tools/gui.png', 'south': 'wall.png'}, gui_faces={
            'north': {'elements': [
                {'type': 'button', 'name': 'Floor1'},
                {'type': 'button', 'name': 'Enter', 'action': 'enter'},
                {'type': 'list', 'name': 'Floors', 'items': ['Lobby', 'Roof'], 'row_outputs': True}]},
            'south': {'elements': [{'type': 'button', 'name': 'NotShown'}]}}),
    ],
    'things': [
        thing('logic_relay', 't-relay', 'relay', 0, io=[
            conn('OnTrigger', 'door1', 'Open', '', 1.25, target_id='b-door'),
            conn('OnTrigger', 'timer_with_quite_a_long_name', 'Start', target_id='t-timer'),
        ]),
        thing('logic_timer', 't-timer', 'timer_with_quite_a_long_name', 100, io=[
            conn('OnTimer', 'relay', 'Trigger', target_id='t-relay')]),
        thing('light', 't-lamp', 'Lamp', 200),
        thing('light', 't-lamp2', 'twin', 300),
        thing('light', 't-lamp3', 'twin', 400),
        thing('speaker', 't-horn', 'horn', 500, io=[
            conn('OnNothing', 'twin', 'TurnOn')]),
        thing('logic_state', 't-state', 'state', 600),
    ],
    'logic_graph': {'node_positions': {'t-state': {'x': 1234.0, 'y': -56.5}}},
}


def main():
    state = EditorState()
    state.load_from_data(json.loads(json.dumps(LEVEL)), save_undo=False)
    scene = lg.LogicGraphScene(state)
    nodes = scene._nodes

    def view():
        return {
            'nodes': [{
                'id': key, 'name': n.entity_name, 'kind': n.entity_type,
                'outputs': n.all_outputs, 'inputs': n.all_inputs,
                'x': n.x(), 'y': n.y(), 'w': n._nw, 'h': n._h,
                'rows_out': n._rows_out, 'rows_in': n._rows_in,
                'hidden': [n._hidden_in, n._hidden_out],
            } for key, n in nodes.items()],
            'wires': [{
                'from': [ci.src_pin.node.entity_name, ci.src_pin.pin_name],
                'to': [ci.dst_pin.node.entity_name, ci.dst_pin.pin_name],
                'label': ci.label_text(), 'tip': ci.describe(),
                'ends': [[p.x(), p.y()] for p in (ci.src_pin.scene_center(),
                                                  ci.dst_pin.scene_center())],
            } for ci in scene._connections],
            'undrawable': scene.undrawable_report(),
        }

    steps = [{'do': 'build', 'view': view()}]

    def step(do, **args):
        steps.append(dict(args, do=do, view=view()))

    nodes['t-relay'].set_show_all_pins(True)
    step('expand', node='t-relay')
    scene.set_all_pins_expanded(True)
    step('all', on=True)
    scene.set_all_pins_expanded(False)
    step('all', on=False)
    scene._drag_src = nodes['b-pad'].out_pins['OnTrigger']
    scene._reveal_drop_targets(True)
    step('reveal', node='b-pad', on=True)
    scene._reveal_drop_targets(False)
    scene._drag_src = None
    step('reveal', node='b-pad', on=False)

    def connect(src, out, dst, in_):
        scene._create_connection(nodes[src].out_pins[out], nodes[dst].in_pins[in_])
        step('connect', src=src, output=out, dst=dst, input=in_)

    connect('b-pad', 'OnTrigger', 't-lamp3', 'TurnOff')
    connect('b-pad', 'OnTrigger', 't-lamp3', 'TurnOff')      # a second is not made
    connect('b-door', 'OnFullyClosed', 't-horn', 'PlaySound')
    ci = scene._connections[-1]
    ci.conn_obj.parameter, ci.conn_obj.delay, ci.conn_obj.fire_once = 'loud', 2.5, True
    step('edit', wire=len(scene._connections) - 1, parameter='loud', delay=2.5, once=True)
    scene.auto_arrange()
    step('arrange')
    scene.clear_node_connections(nodes['t-timer'])
    step('clear', node='t-timer')
    steps.append({'do': 'find', 'text': ' LAMP', 'found': [n.entity_name for n in scene.find_nodes(' LAMP')]})
    steps.append({'do': 'find', 'text': 'light', 'found': [n.entity_name for n in scene.find_nodes('light')]})
    count = scene.apply_to_entities()
    data = json.loads(json.dumps(state.get_level_data()))
    saved = {(e.get('id') or e['properties']['id']): e.get('io_connections', [])
             for e in data['brushes'] + data['things']}
    steps.append({'do': 'apply', 'count': count, 'saved': saved,
                  'positions': data['logic_graph']})

    texts = {'Name': set(), 'Pin': set(), 'Small': set()}
    for n in nodes.values():
        texts['Name'].add(n.entity_name)
        texts['Small'].add(n.entity_type)
        texts['Pin'].update(n.all_inputs + n.all_outputs)
    fonts = {'Name': lg._ui_font(bold=True), 'Pin': lg._ui_font(delta=-1),
             'Small': lg._ui_font(delta=-2)}
    widths = {face: {t: QFontMetrics(fonts[face]).horizontalAdvance(t) for t in sorted(ts)}
              for face, ts in texts.items()}
    os.makedirs(OUT, exist_ok=True)
    with open(os.path.join(OUT, 'session.json'), 'w', encoding='utf-8') as fh:
        json.dump({'level': LEVEL, 'metrics': lg._node_metrics(), 'widths': widths,
                   'steps': steps}, fh, indent=1, ensure_ascii=False)
    print(len(steps), 'steps;', len(nodes), 'nodes;', len(scene._connections), 'wires')


main()
