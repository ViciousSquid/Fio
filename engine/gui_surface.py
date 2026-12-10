"""GUI surfaces: a brush face that is an interactive, glowing screen.

Doom 3 puts a GUI on a face by giving it a GUI material. Fio does the same
with the ``tools/gui`` texture (:data:`GUI_TEXTURE`): a face painted with it
shows the GUI the brush holds for that face. Everything is in the map -- "the
map is the program": no new entities, and a map never needs a GUI file. A GUI
can also be saved as a ``.fiogui`` file (under ``assets/gui``) and loaded onto
another face, in this map or another (:func:`save_gui_file`,
:func:`read_gui_file`); the face then holds its own copy.

Where a GUI lives
-----------------
On the brush, under ``gui_faces``: ``{face key: layout}``, the face key being
a box tag (``north`` ...) or an angled face's key (``engine.brush_geometry
.face_key``). A layout is plain JSON::

    {'size': [w, h],                 # the canvas, in GUI pixels
     'background': 'decals/x.png',   # an image under assets/textures, or ''
     'background_colour': [r, g, b],
     'border': [r, g, b], 'border_width': 0,
     'cursor': True,                 # draw a cursor while it has focus
     'elements': [ {...}, ... ]}     # drawn in order: the last is on top

An element is a ``text``, ``button``, ``image`` or ``list`` with a ``name``
and a ``rect`` ``[x, y, w, h]`` in canvas pixels (see :func:`new_element`).
A face whose texture is not ``tools/gui`` keeps its layout but shows none.

What it does
------------
* **Text** in any element may show LogicState values: ``FLOOR {lift.floor}``
  is the ``floor`` key of store ``lift`` (:func:`format_text`).
* **Parameters** make one GUI serve many screens: ``{param.title}`` is the
  face's own ``params['title']``, so a GUI copied to ten faces shows each
  face's values (Doom 3's ``gui_parm``). I/O sets them (``SetGuiParam``).
* **Buttons** fire an output on the brush: a button named ``Floor2`` is the
  brush's ``OnFloor2`` (:func:`button_output`). ``enabled_if`` (``lift.busy
  == false``) greys one out while it is false (:func:`condition_holds`).
* **Lists** fire ``On<Name>Select`` with the item's text, and keep the
  selected row. A list with ``row_outputs`` also gives every row an output
  of its own, ``On<Name><Row>`` (:func:`row_output`), so each row can do
  something different without a filter on the value.
* Any element can be shown only while a condition holds (``visible_if``,
  ``lift.busy == true``) and can be animated (``animation``: scroll up, down,
  left or right, or blink, at ``anim_speed``). An image may be one of Fio's
  own symbols (``@arrow_up`` ... :data:`SYMBOLS`), so a lift's scrolling
  arrows need no image file.
* I/O on the brush changes it: ``SetGuiText``, ``ShowElement`` ... (see
  :data:`GUI_INPUTS`); what an input changes is written into the layout, as
  a Decal's SetText writes its ``text``.

How it is drawn
---------------
The layout is *baked* -- drawn with Pillow into one image (:func:`bake`) --
when it changes, never per frame; the bake is rebuilt from the map, never
saved. The view draws it over the face, unlit and depth-tested
(``engine.gui_surface_gl``), the hover and the cursor by its shader, so
aiming around a screen re-bakes nothing.

GUI space
---------
A face's GUI covers its bounding rectangle in the face's own frame
(:func:`face_frame`): "up" is the world's up for a wall (the face's local up,
turned with a mover's spin), north for a floor or ceiling, and ``rotation``
(0, 90, 180, 270) in the layout turns it. ``u`` runs left to right and ``v``
top to bottom, 0..1, as the bake's pixels do.

No Qt and no OpenGL: the logic thread, the editor and the tests import it.
"""

from __future__ import annotations

import copy
import functools
import itertools
import json
import math
import re

import numpy as np

from engine import tool_textures

#: The texture that makes a face a GUI surface.
GUI_TEXTURE = tool_textures.GUI

#: Where a brush keeps its GUIs: ``{face key: layout}``.
LAYOUTS_KEY = 'gui_faces'

#: The element types the GUI editor makes.
ELEMENT_TYPES = ('text', 'button', 'image', 'list', 'flapboard')

#: How an element can move: drawn by the view's shader, never re-baked.
ANIMATIONS = ('none', 'scroll_up', 'scroll_down', 'scroll_left', 'scroll_right', 'blink')

#: Fio's own images, drawn rather than read: an image element's ``image``.
SYMBOLS = ('@arrow_up', '@arrow_down', '@arrow_left', '@arrow_right',
           '@chevron_up', '@chevron_down', '@dot', '@block')

#: How a GUI looks: ``modern`` (colours, fonts and square buttons as set)
#: or ``terminal`` (an old CRT: one phosphor colour on dark glass, one
#: monospaced face, thin line boxes, inverse video; glow, grain and
#: scanlines).
STYLES = ('modern', 'terminal')
#: A terminal's phosphor, by name: ``(ink, glass)``.
PHOSPHORS = {
    'green': ((90, 255, 140), (8, 26, 14)),
    'amber': ((255, 168, 48), (34, 20, 7)),
}
DEFAULT_PHOSPHOR = 'green'
#: The terminal's character set: DEC VT320's, as the VT323 font draws it.
TERMINAL_FONT = 'VT323'
#: VT323 is monospaced: a character's advance and line height, as fractions
#: of the font size.
_TERMINAL_ADVANCE = 0.4
_TERMINAL_LINE = 1.0
#: Characters across a terminal (its text size follows).
DEFAULT_COLUMNS = 48
#: Scanlines: one every this many canvas pixels (the view draws them).
SCANLINE_PERIOD = 3.0
#: A terminal's bezel: its width as a fraction of the canvas's shorter side.
BEZEL_FRACTION = 0.045
DEFAULT_BEZEL_COLOUR = [40, 38, 35]

#: The longest side of a new GUI's canvas, in GUI pixels.
DEFAULT_CANVAS = 512
#: The largest canvas side a bake draws (a bigger canvas is drawn smaller).
MAX_BAKE_SIDE = 2048
#: How far from the eye a GUI can be used (world units).
USE_REACH = 128.0

DEFAULT_BACKGROUND = [22, 26, 32]
DEFAULT_TEXT_COLOUR = [235, 240, 245]
DEFAULT_BUTTON_FILL = [52, 86, 120]
#: A button's ``cut_corner``: the corner cut off at 45 degrees (the others
#: square), or ``none`` for the plain button.
CUT_CORNERS = ('none', 'top_left', 'top_right', 'bottom_left', 'bottom_right')
#: How much of a button's shorter side its cut corner takes.
CUT_CORNER_FRACTION = 0.28
DEFAULT_BUTTON_BORDER = [150, 200, 240]
DEFAULT_LIST_FILL = [30, 36, 44]
DEFAULT_HIGHLIGHT = [70, 130, 190]
#: A greyed-out button: its colours pulled this far towards DISABLED_GREY,
#: and its text in DISABLED_TEXT -- dark, so it plainly cannot be pressed.
DISABLED_GREY = [34, 36, 40]
DISABLED_MIX = 0.85
DISABLED_TEXT = [74, 76, 80]

#: Inputs a brush with a GUI face takes, ``(name, description, param)``.
GUI_INPUTS = (
    ('SetGuiText', 'Set an element\'s text (param: "element,text"; \\n: new line)', 'string'),
    ('ShowElement', 'Show an element (param: element name)', 'string'),
    ('HideElement', 'Hide an element (param: element name)', 'string'),
    ('EnableElement', 'Let a button or list be used (param: element name)', 'string'),
    ('DisableElement', 'Grey out a button or list (param: element name)', 'string'),
    ('SetGuiBackground', 'Show this image behind the GUI (param: a texture; '
                         'empty for none)', 'string'),
    ('SelectListItem', 'Select a list row (param: "list,row"; row from 0, or '
                       'the item\'s text)', 'string'),
    ('SetGuiParam', 'Set a parameter its text shows as {param.name} '
                    '(param: "name=value")', 'string'),
    ('SetGuiPage', 'Show another page of the GUI (param: the page\'s name)', 'string'),
    ('GuiOn', 'Show the GUI'),
    ('GuiOff', 'Blank the GUI: drawn dark and not usable'),
    ('ToggleGui', 'Blank the GUI if it is on, show it if it is blanked'),
    ('ToggleElement', 'Show an element if it is hidden, hide it if it is shown '
                      '(param: element name)', 'string'),
    ('PressElement', 'Press a button, or choose a list row, as the player '
                     'would: its outputs fire (param: "element", or '
                     '"list,row")', 'string'),
    ('SetListItems', 'Replace a list\'s rows (param: "list,row|row|row"; a row '
                     'may end "=> Page")', 'string'),
    ('AddListItem', 'Add a row to the end of a list (param: "list,text")', 'string'),
    ('ClearList', 'Remove every row of a list (param: list name)', 'string'),
)

#: The separator between rows in SetListItems' parameter.
LIST_ITEM_SEPARATOR = '|'

#: Outputs every brush with a GUI face has, besides one per button and list.
GUI_COMMON_OUTPUTS = (
    ('OnGuiFocus', 'Fired when the player starts aiming at the GUI'),
    ('OnGuiBlur', 'Fired when the player stops aiming at the GUI'),
    ('OnGuiPage', 'Fired when the GUI shows another page (value: its name)'),
    ('OnGuiPress', 'Fired when any button is pressed or list row chosen, by '
                   'the player or PressElement (value: the element\'s name)'),
)

#: Moves on with every change made to any GUI outside an undo or a load
#: (:func:`touch`): what a bake was made from is ``(id(layout), revision,
#: bound values)``, so a changed layout is re-baked and an unchanged one never.
_revision = itertools.count(1)
revision = 0


def touch():
    """Note that some GUI changed (an input, the GUI editor): bakes re-check."""
    global revision
    revision = next(_revision)
    return revision


# ---------------------------------------------------------------------------
# The texture
# ---------------------------------------------------------------------------

def is_gui_texture(name):
    """Whether *name* is the GUI texture (``tools/gui.png``, any case,
    slash or image extension)."""
    if not isinstance(name, str) or not name:
        return False
    path = name.replace('\\', '/').lower()
    stem = path.rsplit('/', 1)[-1].rsplit('.', 1)[0]
    return stem == 'gui' and (path.startswith('tools/') or '/tools/' in path)


def face_texture(brush, key):
    """The texture face *key* of *brush* is drawn with ('' if none). On a
    Prop, *key* is a material of its model, and a GUI screen's is
    :data:`GUI_TEXTURE` (engine.gui_models)."""
    if is_thing(brush):
        from engine import gui_models
        return GUI_TEXTURE if gui_models.has_screen(brush, key) else ''
    from engine import brush_faces
    try:
        return brush_faces.face_material(brush, key).texture or ''
    except Exception:
        return ''


# ---------------------------------------------------------------------------
# Layouts
# ---------------------------------------------------------------------------

def _colour(value, default):
    try:
        r, g, b = (int(round(float(c))) for c in list(value)[:3])
    except (TypeError, ValueError):
        return list(default)
    return [max(0, min(255, r)), max(0, min(255, g)), max(0, min(255, b))]


def _number(value, default, low=None, high=None):
    try:
        number = float(value)
    except (TypeError, ValueError):
        return default
    if not math.isfinite(number):
        return default
    if low is not None:
        number = max(low, number)
    if high is not None:
        number = min(high, number)
    return number


def canvas_for(width, height, longest=DEFAULT_CANVAS):
    """A canvas ``[w, h]`` of the face's proportions, its longest side
    *longest* GUI pixels."""
    width, height = max(float(width), 1e-3), max(float(height), 1e-3)
    if width >= height:
        return [int(longest), max(16, int(round(longest * height / width)))]
    return [max(16, int(round(longest * width / height))), int(longest)]


def new_layout(size=None):
    """An empty GUI on a canvas of *size* ``[w, h]``."""
    size = size or [DEFAULT_CANVAS, DEFAULT_CANVAS]
    return {
        'size': [int(size[0]), int(size[1])],
        'background': '',
        'background_colour': list(DEFAULT_BACKGROUND),
        'border': [90, 160, 210],
        'border_width': 0,
        'rotation': 0,
        'cursor': True,
        'enabled': True,
        'params': {},
        'style': 'modern',
        'phosphor': DEFAULT_PHOSPHOR,
        'columns': DEFAULT_COLUMNS,
        'bezel': True,
        'bezel_colour': [40, 38, 35],
        'pages': [],
        'page': '',
        'elements': [],
    }


def new_element(kind, name, rect, **values):
    """A new element of *kind* (``text``, ``button``, ``image``, ``list``)
    called *name* at *rect* ``[x, y, w, h]``; *values* override defaults."""
    kind = kind if kind in ELEMENT_TYPES else 'text'
    element = {'type': kind, 'name': str(name), 'visible': True,
               'rect': [float(v) for v in rect],
               'visible_if': '', 'animation': 'none', 'anim_speed': 60.0,
               'page': ''}
    if kind == 'text':
        element.update(text='Text', font='Fio UI', size=28,
                       colour=list(DEFAULT_TEXT_COLOUR), align='center',
                       frame=False, inverse=False, large=False)
    elif kind == 'button':
        element.update(text=str(name), font='Fio UI Bold', size=26,
                       colour=list(DEFAULT_TEXT_COLOUR),
                       fill=list(DEFAULT_BUTTON_FILL),
                       border=list(DEFAULT_BUTTON_BORDER),
                       enabled=True, enabled_if='', goto='', align='center')
    elif kind == 'image':
        element.update(image='', tint=[255, 255, 255], count=1)
    elif kind == 'list':
        element.update(items=['Item 1', 'Item 2', 'Item 3'], selected=-1,
                       font='Fio UI', size=22, colour=list(DEFAULT_TEXT_COLOUR),
                       fill=list(DEFAULT_LIST_FILL),
                       border=list(DEFAULT_BUTTON_BORDER),
                       highlight=list(DEFAULT_HIGHLIGHT),
                       enabled=True, enabled_if='', frame=False, row_outputs=False)
    elif kind == 'flapboard':
        from engine import splitflap
        element.update(text='FIO|SPLIT FLAP', rows=splitflap.DEFAULT_ROWS,
                       cols=splitflap.DEFAULT_COLUMNS, align='left',
                       flap_colour=list(splitflap.DEFAULT_FLAP),
                       ink=list(splitflap.DEFAULT_INK),
                       housing=list(splitflap.DEFAULT_HOUSING),
                       flip_rate=splitflap.FLIP_RATE, sound=True)
    element.update(values)
    return element


def unique_name(layout, base):
    """*base*, or *base* with the lowest number after it that no element of
    *layout* is called."""
    taken = {str(e.get('name', '')).lower() for e in elements(layout)}
    base = re.sub(r'[^A-Za-z0-9_]', '', str(base)) or 'Element'
    if base.lower() not in taken:
        return base
    stem = base.rstrip('0123456789') or base
    for number in itertools.count(1):
        name = f'{stem}{number}'
        if name.lower() not in taken:
            return name


def elements(layout):
    """The layout's elements (a list; empty for a broken layout)."""
    items = layout.get('elements') if isinstance(layout, dict) else None
    return items if isinstance(items, list) else []


def find_element(layout, name):
    """The element of *layout* called *name* (any case), or None."""
    wanted = str(name or '').strip().lower()
    for element in elements(layout):
        if str(element.get('name', '')).lower() == wanted:
            return element
    return None


def canvas_size(layout):
    """``(w, h)``: the layout's canvas, never below 1 pixel a side."""
    size = layout.get('size') if isinstance(layout, dict) else None
    try:
        w, h = int(size[0]), int(size[1])
    except (TypeError, ValueError, IndexError):
        w = h = DEFAULT_CANVAS
    return max(1, w), max(1, h)


def element_rect(element):
    """``(x, y, w, h)`` floats, sizes never negative."""
    try:
        x, y, w, h = (float(v) for v in element.get('rect', (0, 0, 0, 0))[:4])
    except (TypeError, ValueError):
        return 0.0, 0.0, 0.0, 0.0
    return x, y, max(0.0, w), max(0.0, h)


# ---------------------------------------------------------------------------
# Where a brush keeps its GUIs
# ---------------------------------------------------------------------------
# A GUI's carrier is a brush (a dict; its faces by key) or a Prop showing a
# model with a GUI material (engine.gui_models; its screens by material
# name). Both keep their layouts under LAYOUTS_KEY: a brush in itself, a
# Prop in its properties.

def is_thing(carrier):
    """Whether *carrier* is a thing (a Prop), not a brush."""
    return (not isinstance(carrier, dict)
            and isinstance(getattr(carrier, 'properties', None), dict))


def _record(carrier):
    """The dict *carrier* keeps its layouts in (None for neither kind)."""
    if isinstance(carrier, dict):
        return carrier
    props = getattr(carrier, 'properties', None)
    return props if isinstance(props, dict) else None


def carries_layouts(carrier):
    """Whether *carrier* holds any GUI layout (cheap: no faces looked at)."""
    record = _record(carrier)
    return record is not None and LAYOUTS_KEY in record


def carrier_id(carrier):
    """The id a GUI carrier goes by (its map id, else the object's)."""
    record = _record(carrier)
    return (record.get('id') if record is not None else None) or id(carrier)


def carrier_name(carrier):
    """A carrier's map name ('' for none)."""
    record = _record(carrier)
    return str((record.get('name') if record is not None else '') or '')


def layouts(brush):
    """``{face key: layout}`` a brush (or Prop) holds (an empty dict for none)."""
    record = _record(brush)
    held = record.get(LAYOUTS_KEY) if record is not None else None
    return held if isinstance(held, dict) else {}


def layout_for(brush, key):
    """The GUI *brush* holds for face *key*, or None."""
    layout = layouts(brush).get(key)
    return layout if isinstance(layout, dict) else None


def set_layout(brush, key, layout):
    """Give face *key* of *brush* the GUI *layout* (None removes it)."""
    record = _record(brush)
    if record is None:
        return
    held = dict(layouts(brush))
    had = LAYOUTS_KEY in record
    if layout is None:
        held.pop(key, None)
    else:
        held[key] = layout
    if held:
        record[LAYOUTS_KEY] = held
    else:
        record.pop(LAYOUTS_KEY, None)
    if had != (LAYOUTS_KEY in record) and record is brush:
        # The render tables classify a brush with layouts (CLASS_GUI, read
        # by the GUI pass as gui_slots): its row is re-read.
        from engine import change_journal
        change_journal.touch(brush)
    touch()


def gui_faces(brush):
    """``[(face key, layout)]`` for every face of *brush* that shows a GUI:
    one painted with the GUI texture that has a layout."""
    held = layouts(brush)
    if not held:
        return []
    return [(key, layout) for key, layout in held.items()
            if isinstance(layout, dict) and is_gui_texture(face_texture(brush, key))]


def has_gui(brush):
    """Whether any face of *brush* shows a GUI."""
    return bool(layouts(brush)) and bool(gui_faces(brush))


# ---------------------------------------------------------------------------
# Pages and styles
# ---------------------------------------------------------------------------

def pages_of(layout):
    """The GUI's page names, in order (empty: one page, unnamed). An
    element on page ``''`` is on every page."""
    held = layout.get('pages') if isinstance(layout, dict) else None
    return [str(p) for p in held if str(p)] if isinstance(held, list) else []


def current_page(layout):
    """The page shown now: ``layout['page']`` if it is one of the pages,
    else the first page ('' for a GUI without pages)."""
    pages = pages_of(layout)
    if not pages:
        return ''
    wanted = str(layout.get('page', '') or '').lower()
    for page in pages:
        if page.lower() == wanted:
            return page
    return pages[0]


def set_page(layout, page):
    """Show page *page* (matched without case); returns whether the shown
    page changed."""
    for name in pages_of(layout):
        if name.lower() == str(page or '').strip().lower():
            if current_page(layout) == name and layout.get('page') == name:
                return False
            layout['page'] = name
            touch()
            return True
    return False


#: A list row ``text => Page`` shows *text* and, chosen, goes to *Page*.
_ROW_PAGE = re.compile(r'\s*=>\s*')


def row_text(item):
    """What a list row shows (its text before any ``=> Page``)."""
    return _ROW_PAGE.split(str(item), 1)[0]


def row_page(item):
    """The page a list row goes to, or ''."""
    parts = _ROW_PAGE.split(str(item), 1)
    return parts[1].strip() if len(parts) > 1 else ''


#: A button's ``action``: ``''`` fires its output alone; a keypad's keys
#: also ``type`` their ``value`` into the screen's entry, ``clear`` it, or
#: ``enter`` it -- checked against the screen's ``code`` parameter.
BUTTON_ACTIONS = ('', 'type', 'clear', 'enter')
#: Fired by an ``enter`` key (value: what was typed).
CODE_CORRECT_OUTPUT = 'OnCodeCorrect'
CODE_WRONG_OUTPUT = 'OnCodeWrong'
#: The longest entry a keypad without a ``code`` takes.
KEYPAD_MAX_LENGTH = 12
#: What a keypad says after ``enter``, unless its parameters ``correct_message``
#: and ``wrong_message`` say otherwise.
CODE_CORRECT_MESSAGE = 'ACCESS GRANTED'
CODE_WRONG_MESSAGE = 'WRONG CODE'
#: The keypad's parameters it writes itself: ``typed`` (what was typed),
#: ``entry`` (what it shows: ``typed``, or one ``*`` a character while the
#: parameter ``mask`` is yes) and ``message`` (after ``enter``).
KEYPAD_STATE = ('typed', 'entry', 'message')


def _truthy(value):
    return str(value or '').strip().lower() in ('1', 'yes', 'true', 'on')


def _keypad_set(layout, typed, message=''):
    held = dict(params_of(layout))
    held['typed'] = typed
    held['entry'] = '*' * len(typed) if _truthy(held.get('mask')) else typed
    held['message'] = message
    layout['params'] = held
    touch()


def reset_keypad(layout):
    """Forget what a keypad has typed and said (Preview's typing, say);
    returns whether there was anything to forget."""
    held = params_of(layout)
    if not any(held.get(key) for key in KEYPAD_STATE):
        return False
    _keypad_set(layout, '')
    return True


def _keypad_press(layout, element):
    """What a keypad key does; returns the outputs it fires besides its own."""
    action = str(element.get('action', '') or '').lower()
    if action not in ('type', 'clear', 'enter'):
        return []
    held = params_of(layout)
    typed = str(held.get('typed', '') or '')
    code = str(held.get('code', '') or '')
    if action == 'type':
        limit = len(code) if code else KEYPAD_MAX_LENGTH
        if len(typed) < limit:
            typed += str(element.get('value', '') or '')
        _keypad_set(layout, typed)
        return []
    if action == 'clear':
        _keypad_set(layout, '')
        return []
    correct = bool(code) and typed == code
    message = held.get('correct_message' if correct else 'wrong_message') or (
        CODE_CORRECT_MESSAGE if correct else CODE_WRONG_MESSAGE)
    _keypad_set(layout, '', str(message))
    return [(CODE_CORRECT_OUTPUT if correct else CODE_WRONG_OUTPUT, typed)]


def press_element(layout, index, row=-1, lookup=None):
    """Press element *index* (row *row* of a list): select the row, show
    the page it goes to. Returns ``[(output, value)]`` to fire on the
    brush (nothing for a greyed-out element)."""
    items = elements(layout)
    if not 0 <= index < len(items):
        return []
    element = items[index]
    if not element_enabled(element, layout_lookup(layout, lookup)):
        return []
    fired = []
    kind = element.get('type')
    goto = ''
    if kind == 'button':
        fired.append((button_output(element.get('name', '')), None))
        fired += _keypad_press(layout, element)
        goto = str(element.get('goto', '') or '')
    elif kind == 'list':
        values = list(element.get('items') or ())
        if not 0 <= row < len(values):
            return []
        if element.get('selected', -1) != row:
            element['selected'] = row
            touch()
        fired.append((list_output(element.get('name', '')), row_text(values[row])))
        if element.get('row_outputs'):
            fired.append((row_output(element, row), row_text(values[row])))
        goto = row_page(values[row])
    else:
        return []
    fired.append(('OnGuiPress', str(element.get('name', '') or '')))
    if goto and set_page(layout, goto):
        fired.append(('OnGuiPage', current_page(layout)))
    return fired


def style_of(layout):
    value = str((layout or {}).get('style', 'modern') or 'modern').lower()
    return value if value in STYLES else 'modern'


def is_terminal(layout):
    return style_of(layout) == 'terminal'


def phosphor_name(layout):
    value = str((layout or {}).get('phosphor', DEFAULT_PHOSPHOR) or '').lower()
    return value if value in PHOSPHORS else DEFAULT_PHOSPHOR


def phosphor(layout):
    """A terminal's ``(ink, glass)`` colours."""
    ink, glass = PHOSPHORS[phosphor_name(layout)]
    return list(ink), list(glass)


def terminal_size(layout):
    """A terminal's text size in canvas pixels: :data:`DEFAULT_COLUMNS`
    (or the layout's ``columns``) characters across the canvas."""
    columns = _number((layout or {}).get('columns', DEFAULT_COLUMNS), DEFAULT_COLUMNS, 8, 200)
    return canvas_size(layout)[0] / columns / _TERMINAL_ADVANCE


def text_size(layout, element):
    """The size *element*'s text is drawn at, in canvas pixels."""
    if is_terminal(layout):
        return terminal_size(layout) * (2.0 if element.get('large') else 1.0)
    return _number(element.get('size', 24), 24.0, 4.0, 512.0)


# ---------------------------------------------------------------------------
# LogicState bindings
# ---------------------------------------------------------------------------

#: ``{store.key}`` in text: a store name, a dot, a key (no braces in either).
_BINDING = re.compile(r'\{([^{}.\s]+)\.([^{}]+?)\}')

#: What a lookup returns for a key that is not there.
MISSING = object()

#: The store name that reads a face's own parameters: ``{param.title}``.
PARAM_STORE = 'param'
#: The store name that reads the GUI itself: ``{gui.page}``.
GUI_STORE = 'gui'


def params_of(layout):
    """The face's parameters (``{name: text}``; empty for none)."""
    held = layout.get('params') if isinstance(layout, dict) else None
    return held if isinstance(held, dict) else {}


def layout_lookup(layout, lookup):
    """*lookup* with the face's parameters as store ``param``."""
    params = params_of(layout)

    def combined(store, key):
        if store == PARAM_STORE:
            return params.get(key, MISSING)
        if store == GUI_STORE:
            if key == 'page':
                return current_page(layout)
            return MISSING
        return MISSING if lookup is None else lookup(store, key)

    return combined


def bindings(text):
    """``[(store, key)]`` that *text* reads, in order."""
    return list(_bindings_of(str(text or '')))


@functools.lru_cache(maxsize=4096)
def _bindings_of(text):
    # A pure function of the text: every frame that draws a screen asks it
    # of every element (bound_values), and the texts change only when edited.
    return tuple((m.group(1), m.group(2).strip()) for m in _BINDING.finditer(text))


def _formatted(value):
    from editor.state_values import format_value
    try:
        return format_value(value)
    except Exception:
        return str(value)


def format_text(text, lookup):
    """*text* with each ``{store.key}`` replaced by that value (nothing for a
    key that is not there). *lookup(store, key)* returns the value or
    :data:`MISSING`. A literal ``\\n`` starts a new line, as in a Decal."""
    text = str(text or '').replace('\\n', '\n')
    if lookup is None or '{' not in text:
        return text

    def replace(match):
        value = lookup(match.group(1), match.group(2).strip())
        return '' if value is MISSING else _formatted(value)

    return _BINDING.sub(replace, text)


def _condition_parts(expression):
    return _condition_parts_of(str(expression or ''))


@functools.lru_cache(maxsize=4096)
def _condition_parts_of(expression):
    # A pure function of the text (an immutable tuple, or None), asked of
    # every element's conditions each frame a screen is drawn.
    expression = expression.strip()
    negate = expression.startswith('!')
    if negate:
        expression = expression[1:].strip()
    from editor.state_values import split_comparison
    split = split_comparison(expression)
    if split is None:
        left, operator, right = expression, None, None
    else:
        left, operator, right = split
    if '.' not in left:
        return None
    store, key = left.split('.', 1)
    return negate, store.strip(), key.strip(), operator, right


def condition_holds(expression, lookup):
    """Whether *expression* holds: ``store.key`` (truthy), ``!store.key``,
    or ``store.key <op> value`` with ``== != > < >= <=``. Empty holds; one
    that reads a missing key, or no lookup, does not."""
    if not str(expression or '').strip():
        return True
    parts = _condition_parts(expression)
    if parts is None or lookup is None:
        return False
    negate, store, key, operator, expected = parts
    value = lookup(store, key)
    if value is MISSING:
        result = False
    elif operator is None:
        from editor.state_values import to_number
        if isinstance(value, str):
            result = value.strip().lower() not in ('', '0', 'false', 'no', 'off', 'null')
        else:
            result = bool(to_number(value, 0)) if not isinstance(value, bool) else value
    else:
        from editor.state_values import compare, parse
        result = compare(value, parse(expected), operator)
    return (not result) if negate else bool(result)


def layout_bindings(layout):
    """Every ``(store, key)`` the layout's text and conditions read."""
    found = []
    for element in elements(layout):
        found.extend(bindings(element.get('text', '')))
        for item in element.get('items') or ():
            found.extend(bindings(item))
        for field in ('enabled_if', 'visible_if'):
            condition = _condition_parts(element.get(field, ''))
            if condition is not None and str(element.get(field, '')).strip():
                found.append((condition[1], condition[2]))
    return found


#: Element types the player uses or that move on their own.
INTERACTIVE_TYPES = ('button', 'list', 'flapboard')
#: ``id(layout) -> (revision, layout, interactive)``: see :func:`is_interactive`.
_INTERACTIVE = {}


def is_interactive(layout):
    """Whether *layout* can change while it is shown, so the view must work
    it out again every frame: it has something to use (a button, a list), a
    split-flap board, text or a condition bound to a value, or pages.

    Anything else -- a terminal's mail, a sign -- looks the same every frame:
    it is baked once (its animations drawn in, as a still) and then drawn as
    a picture, with no lookups, hover or animation per frame
    (engine.gui_surface_gl). Remembered per layout until any GUI changes
    (:data:`revision`)."""
    if not isinstance(layout, dict):
        return False
    held = _INTERACTIVE.get(id(layout))
    if held is not None and held[0] == revision and held[1] is layout:
        return held[2]
    interactive = bool(
        layout.get('pages')
        or any(e.get('type') in INTERACTIVE_TYPES for e in elements(layout))
        or layout_bindings(layout))
    if len(_INTERACTIVE) > 4096:
        _INTERACTIVE.clear()
    _INTERACTIVE[id(layout)] = (revision, layout, interactive)
    return interactive


def bound_values(layout, lookup):
    """The values the layout reads now, as a hashable tuple: a bake made
    from other values is out of date."""
    lookup = layout_lookup(layout, lookup)
    out = []
    for store, key in layout_bindings(layout):
        value = lookup(store, key)
        out.append(None if value is MISSING else _formatted(value))
    return tuple(out)


def store_lookup(things=(), brushes=()):
    """A *lookup(store, key)* reading Fio's LogicState stores -- the running
    session's values, else (in the editor) a LogicState's authored
    ``initial_data`` -- and then everything else a GUI can read: the player,
    a plugin's sources and any named entity (engine.gui_bindings). A
    LogicState store wins over an entity of the same name."""
    try:
        from editor.things import LogicState
    except Exception:
        LogicState = None
    registry = LogicState._persistent_registry if LogicState is not None else {}
    authored = None
    world = None

    def lookup(store, key):
        nonlocal authored, world
        data = registry.get(store)
        if isinstance(data, dict):
            return data.get(key, MISSING)
        if authored is None:
            # Only a store the running session does not hold reads the
            # authored ones (the editor), so play never walks the things.
            authored = {}
            if LogicState is not None:
                for thing in things or ():
                    if isinstance(thing, LogicState):
                        authored.setdefault(thing.store_name, thing)
        thing = authored.get(store)
        if thing is not None:
            return thing.get_value(key, MISSING)
        if world is None:
            from engine import gui_bindings
            world = gui_bindings.world_lookup(things, brushes)
        return world(store, key)

    return lookup


def element_shown(element, lookup):
    """Whether *element* is drawn now: visible, and its ``visible_if``
    holds."""
    if not element.get('visible', True):
        return False
    page = str(element.get('page', '') or '')
    if page and lookup is not None:
        shown = lookup(GUI_STORE, 'page')
        if shown is not MISSING and str(shown).lower() != page.lower():
            return False
    return condition_holds(element.get('visible_if', ''), lookup)


def element_enabled(element, lookup):
    """Whether a button or list can be used now."""
    if not element_shown(element, lookup) or not element.get('enabled', True):
        return False
    return condition_holds(element.get('enabled_if', ''), lookup)


def animation_of(element):
    """The element's animation (:data:`ANIMATIONS`), 'none' if it has
    none or an unknown one."""
    value = str(element.get('animation', 'none') or 'none').lower()
    return value if value in ANIMATIONS else 'none'


def is_animated(element):
    return animation_of(element) != 'none'


def animated_elements(layout, lookup=None):
    """``[(index, element)]`` of the animated elements drawn now."""
    lookup = layout_lookup(layout, lookup)
    return [(index, element) for index, element in enumerate(elements(layout))
            if is_animated(element) and element_shown(element, lookup)]


def animation_offset(element, seconds):
    """``(du, dv, alpha)`` for an animated element *seconds* into the
    animation: how far its picture has scrolled, as a fraction of its own
    width and height, and how opaque it is (blink)."""
    animation = animation_of(element)
    speed = _number(element.get('anim_speed', 60.0), 60.0, 0.0, 10000.0)
    if animation == 'blink':
        rate = max(speed, 0.0)
        on = rate <= 0.0 or (seconds * rate) % 1.0 < 0.5
        return 0.0, 0.0, 1.0 if on else 0.0
    x, y, w, h = element_rect(element)
    if animation in ('scroll_up', 'scroll_down'):
        step = (seconds * speed / max(h, 1.0)) % 1.0
        return 0.0, (step if animation == 'scroll_up' else -step), 1.0
    if animation in ('scroll_left', 'scroll_right'):
        step = (seconds * speed / max(w, 1.0)) % 1.0
        return (step if animation == 'scroll_left' else -step), 0.0, 1.0
    return 0.0, 0.0, 1.0


# ---------------------------------------------------------------------------
# I/O names
# ---------------------------------------------------------------------------

def _io_word(name):
    word = re.sub(r'[^A-Za-z0-9_]', '', str(name or ''))
    return word[:1].upper() + word[1:] if word else ''


def button_output(name):
    """The output a button called *name* fires: ``On<Name>`` (a name that
    already starts with ``On`` is used as it is)."""
    word = _io_word(name)
    if not word:
        return ''
    if word.lower().startswith('on') and len(word) > 2 and word[2].isupper():
        return word
    return 'On' + word


def list_output(name):
    """The output a list called *name* fires when a row is chosen."""
    word = _io_word(name)
    return f'On{word}Select' if word else ''


def row_outputs(element):
    """``[(row, output, text)]``: the output each row of list *element* fires
    when it is chosen, with ``row_outputs`` on (else ``[]``).

    A row's output is ``On<List><Row>``, ``<Row>`` its text's letters and
    digits (``Floors`` row ``Lobby`` fires ``OnFloorsLobby``, row ``Floor 2``
    ``OnFloorsFloor2``). A row with no letters or digits, or with the same
    name as a row above it, is ``On<List>Row<n>`` (from 1)."""
    if element.get('type') != 'list' or not element.get('row_outputs'):
        return []
    base = list_output(element.get('name'))
    if not base:
        return []
    stem = base[:-len('Select')]
    out, seen = [], {base.lower()}
    for row, item in enumerate(element.get('items') or ()):
        text = row_text(item)
        word = re.sub(r'[^A-Za-z0-9_]', '', text)
        name = stem + word[:1].upper() + word[1:] if word else ''
        if not word or name.lower() in seen:
            name = f'{stem}Row{row + 1}'
        seen.add(name.lower())
        out.append((row, name, text))
    return out


def row_output(element, row):
    """The output row *row* of list *element* fires (:func:`row_outputs`),
    or ''."""
    for index, name, _text in row_outputs(element):
        if index == row:
            return name
    return ''


def element_outputs(element):
    """Every output *element* can fire: its own, then its rows'."""
    own = element_output(element)
    return ([own] if own else []) + [name for _row, name, _text in row_outputs(element)]


def element_output(element):
    """The output *element* fires when used, or '' (text and images)."""
    kind = element.get('type')
    if kind == 'button':
        return button_output(element.get('name'))
    if kind == 'list':
        return list_output(element.get('name'))
    return ''


def brush_outputs(brush):
    """``[(name, description)]``: the outputs *brush*'s GUIs give it."""
    faces = gui_faces(brush)
    if not faces:
        return []
    out = [entry for entry in GUI_COMMON_OUTPUTS]
    seen = {name.lower() for name, _ in out}
    for _key, layout in faces:
        for element in elements(layout):
            name = element_output(element)
            if not name or name.lower() in seen:
                continue
            seen.add(name.lower())
            if element.get('type') == 'list':
                out.append((name, f"Fired when a row of list '{element.get('name')}' "
                                  "is chosen (value: the row's text)"))
                for _row, row_name, text in row_outputs(element):
                    if row_name.lower() in seen:
                        continue
                    seen.add(row_name.lower())
                    out.append((row_name, f"Fired when row '{text}' of list "
                                          f"'{element.get('name')}' is chosen"))
            else:
                out.append((name, f"Fired when button '{element.get('name')}' is pressed"))
        if (any(str(e.get('action', '')).lower() == 'enter' for e in elements(layout))
                and CODE_CORRECT_OUTPUT.lower() not in seen):
            seen.update((CODE_CORRECT_OUTPUT.lower(), CODE_WRONG_OUTPUT.lower()))
            out.append((CODE_CORRECT_OUTPUT, "Fired when the keypad's code is entered "
                                             "(its parameter code; value: what was typed)"))
            out.append((CODE_WRONG_OUTPUT, "Fired when a wrong code is entered "
                                           "(value: what was typed)"))
    return out


# ---------------------------------------------------------------------------
# Inputs: what each one writes into the layout
# ---------------------------------------------------------------------------

def _split_param(param):
    text = '' if param is None else str(param)
    if ',' in text:
        name, rest = text.split(',', 1)
        return name.strip(), rest
    return text.strip(), ''


def apply_input(brush, input_name, param):
    """Carry out GUI input *input_name* on every GUI of *brush*. Returns
    whether anything changed."""
    name = str(input_name or '').lower()
    changed = False
    for _key, layout in gui_faces(brush):
        if name == 'guion':
            changed |= layout.get('enabled', True) is not True
            layout['enabled'] = True
        elif name == 'guioff':
            changed |= layout.get('enabled', True) is not False
            layout['enabled'] = False
        elif name == 'setguiparam':
            text = '' if param is None else str(param)
            key, _, value = text.partition('=')
            if key.strip():
                held = dict(params_of(layout))
                held[key.strip()] = value.strip()
                layout['params'] = held
                changed = True
        elif name == 'setguipage':
            changed |= set_page(layout, param)
        elif name == 'setguibackground':
            layout['background'] = '' if param is None else str(param).strip()
            changed = True
        elif name == 'setguitext':
            target, text = _split_param(param)
            element = find_element(layout, target)
            if element is not None:
                element['text'] = text
                changed = True
        elif name in ('showelement', 'hideelement', 'enableelement', 'disableelement'):
            element = find_element(layout, param)
            if element is not None:
                field = 'visible' if name in ('showelement', 'hideelement') else 'enabled'
                element[field] = name in ('showelement', 'enableelement')
                changed = True
        elif name == 'selectlistitem':
            target, row = _split_param(param)
            element = find_element(layout, target)
            if element is not None and element.get('type') == 'list':
                element['selected'] = list_row(element, row)
                changed = True
        elif name == 'togglegui':
            layout['enabled'] = not layout.get('enabled', True)
            changed = True
        elif name == 'toggleelement':
            element = find_element(layout, param)
            if element is not None:
                element['visible'] = not element.get('visible', True)
                changed = True
        elif name in ('setlistitems', 'addlistitem', 'clearlist'):
            target, text = _split_param(param)
            element = find_element(layout, target)
            if element is None or element.get('type') != 'list':
                continue
            if name == 'clearlist':
                rows = []
            elif name == 'addlistitem':
                rows = list(element.get('items') or ()) + [text.replace('\\n', ' ')]
            else:
                rows = [row.strip() for row in text.split(LIST_ITEM_SEPARATOR)]
                rows = [row for row in rows if row]
            element['items'] = rows
            if not -1 <= int(element.get('selected', -1)) < len(rows):
                element['selected'] = -1
            changed = True
    if changed:
        touch()
    return changed


def list_row(element, row):
    """The row of list *element* that *row* names (an index, or an item's
    text), or -1."""
    items = [str(item) for item in element.get('items') or ()]
    text = str(row or '').strip()
    try:
        index = int(text)
    except ValueError:
        lowered = [item.lower() for item in items]
        return lowered.index(text.lower()) if text.lower() in lowered else -1
    return index if 0 <= index < len(items) else -1


def press_named(brush, param, lookup=None):
    """PressElement: press the element *param* names (``"name"``, or
    ``"list,row"`` with the row by number or text) on every GUI of *brush*
    that has it, as the player would. Returns ``[(output, value)]`` to fire
    on the brush."""
    target, row = _split_param(param)
    fired = []
    for _key, layout in gui_faces(brush):
        items = elements(layout)
        for index, element in enumerate(items):
            if str(element.get('name', '')).lower() != target.lower():
                continue
            chosen = list_row(element, row) if element.get('type') == 'list' else -1
            fired += press_element(layout, index, chosen, lookup)
            break
    if fired:
        touch()
    return fired


# ---------------------------------------------------------------------------
# Runtime state: what play changes, for save games
# ---------------------------------------------------------------------------

#: What play changes in a layout (I/O, presses), and so what a save keeps.
RUNTIME_LAYOUT_KEYS = ('enabled', 'page', 'params', 'background')
#: What play changes in an element.
RUNTIME_ELEMENT_KEYS = ('text', 'visible', 'enabled', 'selected', 'items')


def runtime_state(faces):
    """The part of each GUI that play changes, from a brush's ``gui_faces``
    mapping: ``{face: {layout keys..., 'elements': {name: {...}}}}`` (plain
    JSON, by element name). None when there is no GUI."""
    if not isinstance(faces, dict) or not faces:
        return None
    out = {}
    for key, layout in faces.items():
        if not isinstance(layout, dict):
            continue
        entry = {name: copy.deepcopy(layout[name])
                 for name in RUNTIME_LAYOUT_KEYS if name in layout}
        named = {}
        for element in elements(layout):
            name = str(element.get('name', '') or '')
            if not name or name in named:
                continue
            named[name] = {field: copy.deepcopy(element[field])
                           for field in RUNTIME_ELEMENT_KEYS if field in element}
        entry['elements'] = named
        out[str(key)] = entry
    return out or None


def restore_runtime_state(brush, state):
    """Put a saved :func:`runtime_state` back on *brush*'s GUIs: only
    faces and elements both still have (a map changed since the save keeps
    what it changed). Returns whether anything was restored."""
    if not isinstance(state, dict):
        return False
    held = layouts(brush)
    restored = False
    for key, entry in state.items():
        layout = held.get(key)
        if not isinstance(layout, dict) or not isinstance(entry, dict):
            continue
        for name in RUNTIME_LAYOUT_KEYS:
            if name in entry:
                layout[name] = copy.deepcopy(entry[name])
        saved = entry.get('elements') or {}
        for element in elements(layout):
            values = saved.get(str(element.get('name', '') or ''))
            if not isinstance(values, dict):
                continue
            for field in RUNTIME_ELEMENT_KEYS:
                if field in values:
                    element[field] = copy.deepcopy(values[field])
        restored = True
    if restored:
        touch()
    return restored


# ---------------------------------------------------------------------------
# The face in the world
# ---------------------------------------------------------------------------

class FaceFrame:
    """Where a GUI face is, and how GUI space lies on it.

    ``polygon`` (n, 3) world corners; ``uv`` (n, 2) each corner's GUI
    coordinates; ``origin`` the world point at GUI (0, 0), the top left;
    ``right``/``down`` world vectors spanning the whole GUI (so a point is
    ``origin + u * right + v * down``); ``normal`` outward.
    """

    __slots__ = ('polygon', 'uv', 'origin', 'right', 'down', 'normal',
                 'width', 'height')

    def __init__(self, polygon, uv, origin, right, down, normal, width, height):
        self.polygon = polygon
        self.uv = uv
        self.origin = origin
        self.right = right
        self.down = down
        self.normal = normal
        self.width = width
        self.height = height

    def point(self, u, v):
        """The world point at GUI ``(u, v)``."""
        return self.origin + self.right * float(u) + self.down * float(v)

    def ray_uv(self, origin, direction, reach=None):
        """``(distance, u, v)`` where a ray meets this face's plane from in
        front, inside the face's GUI rectangle; None otherwise."""
        o = np.asarray(origin, dtype=np.float64)
        d = np.asarray(direction, dtype=np.float64)
        n = self.normal
        facing = float(np.dot(d, n))
        if facing >= -1e-6:
            return None                         # from behind, or along it
        t = float(np.dot(self.origin - o, n)) / facing
        if t < 0.0 or (reach is not None and t > reach):
            return None
        hit = o + d * t - self.origin
        u = float(np.dot(hit, self.right)) / max(float(np.dot(self.right, self.right)), 1e-12)
        v = float(np.dot(hit, self.down)) / max(float(np.dot(self.down, self.down)), 1e-12)
        if not (0.0 <= u <= 1.0 and 0.0 <= v <= 1.0):
            return None
        if not _inside_polygon(self.uv, u, v):
            return None
        return t, u, v


def _inside_polygon(uv, u, v):
    """Whether ``(u, v)`` is inside the convex polygon *uv* (either winding)."""
    n = len(uv)
    if n < 3:
        return False
    sign = 0.0
    for i in range(n):
        ax, ay = uv[i]
        bx, by = uv[(i + 1) % n]
        cross = (bx - ax) * (v - ay) - (by - ay) * (u - ax)
        if abs(cross) < 1e-9:
            continue
        if sign == 0.0:
            sign = cross
        elif (cross > 0) != (sign > 0):
            return False
    return True


#: A box face's four corners, as signs of the half size, counter-clockwise
#: seen from outside, and its outward normal.
_BOX_FACES = {
    'north': (((-1, -1, 1), (1, -1, 1), (1, 1, 1), (-1, 1, 1)), (0, 0, 1)),
    'south': (((1, -1, -1), (-1, -1, -1), (-1, 1, -1), (1, 1, -1)), (0, 0, -1)),
    'east': (((1, -1, 1), (1, -1, -1), (1, 1, -1), (1, 1, 1)), (1, 0, 0)),
    'west': (((-1, -1, -1), (-1, -1, 1), (-1, 1, 1), (-1, 1, -1)), (-1, 0, 0)),
    'top': (((-1, 1, 1), (1, 1, 1), (1, 1, -1), (-1, 1, -1)), (0, 1, 0)),
    'down': (((-1, -1, -1), (1, -1, -1), (1, -1, 1), (-1, -1, 1)), (0, -1, 0)),
}


def _authored_face(brush, key):
    """``(corners (n, 3), normal (3,), centre (3,))`` of face *key* at the
    brush's authored placement, or None."""
    from engine import brush_geometry, brush_placement
    if brush_geometry.brush_has_geometry(brush):
        convex = brush_geometry.get_convex(brush)
        if convex is None or not convex.is_valid:
            return None
        for face in convex.faces:
            if brush_geometry.face_key(face) == key:
                idx = face['indices']
                if len(idx) < 3:
                    return None
                corners = np.asarray(convex.verts[idx], dtype=np.float64)
                normal = np.asarray(face['normal'], dtype=np.float64)
                break
        else:
            return None
    else:
        entry = _BOX_FACES.get(key)
        if entry is None:
            return None
        box = brush_placement.authored_box(brush)
        centre = np.asarray(box[:3], dtype=np.float64)
        half = np.asarray(box[3:6], dtype=np.float64)
        corners = centre + np.asarray(entry[0], dtype=np.float64) * half
        normal = np.asarray(entry[1], dtype=np.float64)
    centre = np.asarray(brush_placement.authored_box(brush)[:3], dtype=np.float64)
    return corners, normal, centre


def _turn(points, rotation):
    return points @ rotation.T if rotation is not None else points


def face_frame(brush, key, layout=None):
    """The :class:`FaceFrame` of face *key*, where the brush is now (a
    mover's displacement and spin included), or None. On a Prop, the screen
    of its model's material *key* (engine.gui_models.face_frame)."""
    if is_thing(brush):
        from engine import gui_models
        return gui_models.face_frame(brush, key, layout)
    from engine import brush_placement
    authored = _authored_face(brush, key)
    if authored is None:
        return None
    corners, normal, authored_centre = authored
    norm = float(np.linalg.norm(normal))
    if norm < 1e-9:
        return None
    normal = normal / norm
    # GUI up, on the face as authored: the world's up on a wall, north on a
    # floor or ceiling.
    if abs(normal[1]) < 0.9:
        up = np.array((0.0, 1.0, 0.0)) - normal * normal[1]
    else:
        up = np.array((0.0, 0.0, 1.0)) - normal * normal[2]
    up /= max(float(np.linalg.norm(up)), 1e-12)
    right = np.cross(-normal, up)
    right /= max(float(np.linalg.norm(right)), 1e-12)
    turns = int(round(_number((layout or {}).get('rotation', 0), 0) / 90.0)) % 4
    for _ in range(turns):
        right, up = -up, right
    # Where the brush is now.
    placed = brush_placement.placed_box(brush)
    spin = brush_placement.runtime_spin(brush)
    rotation = (brush_placement.rotation_matrix(spin[:3], spin[3])
                if spin is not None else None)
    rotation = np.asarray(rotation, dtype=np.float64) if rotation is not None else None
    centre_now = np.asarray(placed[:3], dtype=np.float64)
    polygon = _turn(corners - authored_centre, rotation) + centre_now
    normal = _turn(normal, rotation)
    right = _turn(right, rotation)
    up = _turn(up, rotation)
    middle = polygon.mean(axis=0)
    across = (polygon - middle) @ right
    rise = (polygon - middle) @ up
    left, top = float(across.min()), float(rise.max())
    width = max(float(across.max()) - left, 1e-6)
    height = max(top - float(rise.min()), 1e-6)
    uv = np.stack(((across - left) / width, (top - rise) / height), axis=1)
    origin = middle + right * left + up * top
    return FaceFrame(polygon, uv, origin, right * width, -up * height, normal,
                     width, height)


#: How far a face's proportions may differ from its GUI's before the GUI
#: Editor offers to reshape the brush (a fraction of the GUI's).
SHAPE_TOLERANCE = 0.02


def shape_mismatch(brush, key, layout):
    """Whether face *key* of *brush* is a different shape from its GUI's
    canvas (so the GUI is stretched on it)."""
    frame = face_frame(brush, key, layout)
    if frame is None or frame.width <= 0 or frame.height <= 0:
        return False
    cw, ch = canvas_size(layout)
    wanted = cw / float(ch)
    have = frame.width / frame.height
    return abs(have - wanted) / wanted > SHAPE_TOLERANCE


def fitted_box(brush, key, layout):
    """``(pos, size)`` that give box brush *brush* a face *key* of its GUI's
    proportions: the face keeps its width and the brush its depth; its
    height changes. A wall keeps its bottom edge (it grows or shrinks
    upward, never into the floor); a floor or ceiling keeps its centre.
    None for a brush that is not a box, or a face already the right shape."""
    if (not isinstance(brush, dict) or brush.get('geometry')
            or not shape_mismatch(brush, key, layout)):
        return None
    pos, size = brush.get('pos'), brush.get('size')
    if not pos or not size or len(pos) < 3 or len(size) < 3:
        return None
    frame = face_frame(brush, key, layout)
    down = np.abs(np.asarray(frame.down, dtype=np.float64))
    axis = int(np.argmax(down))
    if down[axis] < 0.999 * float(np.linalg.norm(down)):
        return None                      # not along an axis (a turned brush)
    cw, ch = canvas_size(layout)
    height = round(frame.width * ch / float(cw), 3)
    pos, size = [float(v) for v in pos[:3]], [float(v) for v in size[:3]]
    if axis == 1:
        bottom = pos[1] - size[1] / 2.0
        pos[1] = bottom + height / 2.0
    size[axis] = height
    return pos, size


# ---------------------------------------------------------------------------
# Hit testing
# ---------------------------------------------------------------------------

def list_row_height(element, layout=None):
    if layout is not None and is_terminal(layout):
        return max(6.0, text_size(layout, element) * _TERMINAL_LINE * 1.15)
    return max(8.0, _number(element.get('size', 22), 22.0, 4.0) * 1.45)


def _list_top(element, layout=None):
    """Where a list's first row starts below its top, in canvas pixels."""
    if layout is not None and is_terminal(layout):
        return 4.0 if element.get('frame') else 0.0
    return 3.0


def element_at(layout, u, v, lookup=None):
    """``(index, row)`` of the topmost usable element at GUI ``(u, v)``:
    a button (row -1) or a list row; None when there is none. A disabled
    button still answers (its press fires nothing), so the cursor shows it."""
    if not layout.get('enabled', True):
        return None
    lookup = layout_lookup(layout, lookup)
    w, h = canvas_size(layout)
    x, y = float(u) * w, float(v) * h
    items = elements(layout)
    for index in range(len(items) - 1, -1, -1):
        element = items[index]
        if (element.get('type') not in ('button', 'list')
                or not element_shown(element, lookup)):
            continue
        ex, ey, ew, eh = element_rect(element)
        if not (ex <= x <= ex + ew and ey <= y <= ey + eh):
            continue
        if _in_cut_corner(element, x, y):
            continue
        if element.get('type') == 'list':
            row = int((y - ey - _list_top(element, layout)) // list_row_height(element, layout))
            count = len(element.get('items') or ())
            return (index, row) if 0 <= row < count else (index, -1)
        return index, -1
    return None


def cut_corner_size(element):
    """``(code, size)``: a button's cut corner, as its index in
    :data:`CUT_CORNERS` (0 for none), and how far it cuts along each edge in
    canvas pixels."""
    if element.get('type') != 'button':
        return 0, 0.0
    corner = str(element.get('cut_corner') or 'none').lower()
    if corner not in CUT_CORNERS or corner == 'none':
        return 0, 0.0
    _x, _y, w, h = element_rect(element)
    return CUT_CORNERS.index(corner), max(1.0, min(w, h) * CUT_CORNER_FRACTION)


def _in_cut_corner(element, x, y):
    """Whether canvas point ``(x, y)`` is in the corner cut off *element*."""
    code, size = cut_corner_size(element)
    if not code:
        return False
    ex, ey, ew, eh = element_rect(element)
    across = x - ex if code in (1, 3) else ex + ew - x
    down = y - ey if code in (1, 2) else ey + eh - y
    return across + down < size


def highlight_rect(layout, hit, lookup=None):
    """The canvas rectangle ``(x, y, w, h)`` the hover highlight covers for
    *hit* (an :func:`element_at` result), or None: none for a greyed-out
    button or list (*lookup* resolves its ``enabled_if``)."""
    if hit is None:
        return None
    items = elements(layout)
    index, row = hit
    if not 0 <= index < len(items):
        return None
    element = items[index]
    if not element_enabled(element, layout_lookup(layout, lookup)):
        return None
    x, y, w, h = element_rect(element)
    if element.get('type') == 'list':
        if row < 0:
            return None
        rh = list_row_height(element, layout)
        return x + 2.0, y + _list_top(element, layout) + row * rh, max(0.0, w - 4.0), rh
    return x, y, w, h


# ---------------------------------------------------------------------------
# Baking
# ---------------------------------------------------------------------------

def _image(name):
    """The texture *name* (under assets/textures) as an RGBA PIL image, or
    None."""
    if not name:
        return None
    try:
        from engine.asset_paths import confined_path
        from engine.asset_archives import asset_exists
        from engine.animated_texture import open_still_rgba
        path = confined_path('assets', 'textures', str(name))
        if path is None or not asset_exists(path):
            return None
        return open_still_rgba(path)
    except Exception:
        return None


def _font(name, size):
    from engine import decal_text
    return decal_text._load_font(name or decal_text.DEFAULT_FONT, max(4, int(round(size))))


def _rgba(colour, alpha=255):
    return tuple(_colour(colour, DEFAULT_TEXT_COLOUR)) + (int(alpha),)


def _mix(colour, other, amount):
    a = _colour(colour, DEFAULT_TEXT_COLOUR)
    b = _colour(other, DEFAULT_TEXT_COLOUR)
    return [int(round(x + (y - x) * amount)) for x, y in zip(a, b)]


def _draw_text(draw, box, text, font, colour, align='center', valign='middle'):
    """Draw *text* (lines split on ``\\n``) inside *box* ``(x0, y0, x1, y1)``."""
    if not text:
        return
    x0, y0, x1, y1 = box
    spacing = max(1, int(getattr(font, 'size', 16) * 0.2))
    left, top, right, bottom = draw.multiline_textbbox(
        (0, 0), text, font=font, spacing=spacing, align=align)
    tw, th = right - left, bottom - top
    if align == 'left':
        x = x0 - left
    elif align == 'right':
        x = x1 - tw - left
    else:
        x = x0 + ((x1 - x0) - tw) / 2.0 - left
    if valign == 'top':
        y = y0 - top
    else:
        y = y0 + ((y1 - y0) - th) / 2.0 - top
    draw.multiline_text((x, y), text, font=font, fill=colour,
                        spacing=spacing, align=align)


def _fit_image(source, size):
    """*source* stretched over *size* ``(w, h)``."""
    from PIL import Image
    w, h = max(1, int(size[0])), max(1, int(size[1]))
    return source.resize((w, h), Image.LANCZOS)


def bake_scale(layout):
    """The factor a bake draws the canvas at (below 1 for an oversized one)."""
    w, h = canvas_size(layout)
    return min(1.0, MAX_BAKE_SIDE / float(max(w, h)))


def _symbol(name, size, colour, count=1):
    """Fio's own image *name* (:data:`SYMBOLS`) drawn *count* times along
    its direction over *size* ``(w, h)``, in *colour*, on transparency."""
    from PIL import Image, ImageDraw
    w, h = max(1, int(round(size[0]))), max(1, int(round(size[1])))
    image = Image.new('RGBA', (w, h), (0, 0, 0, 0))
    draw = ImageDraw.Draw(image)
    fill = tuple(_colour(colour, (255, 255, 255))) + (255,)
    count = max(1, int(_number(count, 1, 1, 32)))
    vertical = name in ('@arrow_up', '@arrow_down', '@chevron_up', '@chevron_down', '@dot')
    for k in range(count):
        if vertical:
            x0, y0, x1, y1 = 0.0, h * k / count, float(w), h * (k + 1) / count
        else:
            x0, y0, x1, y1 = w * k / count, 0.0, w * (k + 1) / count, float(h)
        cw, chh = x1 - x0, y1 - y0
        mx, my = (x0 + x1) / 2.0, (y0 + y1) / 2.0
        pad = 0.12
        if name == '@dot':
            r = min(cw, chh) * 0.3
            draw.ellipse((mx - r, my - r, mx + r, my + r), fill=fill)
            continue
        if name in ('@chevron_up', '@chevron_down'):
            t = min(cw, chh) * 0.18
            sx = cw * (0.5 - pad)
            tip, base = (y0 + chh * 0.25, y0 + chh * 0.75)
            if name == '@chevron_down':
                tip, base = base, tip
            sign = 1.0 if base > tip else -1.0
            draw.polygon([(mx, tip), (mx + sx, base), (mx + sx - t * 1.4, base),
                          (mx, tip + sign * t * 1.6),
                          (mx - sx + t * 1.4, base), (mx - sx, base)], fill=fill)
            continue
        # A block arrow: a head and a shaft.
        if name in ('@arrow_up', '@arrow_down'):
            head = chh * 0.5
            hw, sw = cw * (0.5 - pad), cw * 0.17
            top, bottom = y0 + chh * pad, y1 - chh * pad
            if name == '@arrow_up':
                points = [(mx, top), (mx + hw, top + head), (mx + sw, top + head),
                          (mx + sw, bottom), (mx - sw, bottom), (mx - sw, top + head),
                          (mx - hw, top + head)]
            else:
                points = [(mx, bottom), (mx + hw, bottom - head), (mx + sw, bottom - head),
                          (mx + sw, top), (mx - sw, top), (mx - sw, bottom - head),
                          (mx - hw, bottom - head)]
        else:
            head = cw * 0.5
            hh, sh = chh * (0.5 - pad), chh * 0.17
            left, right = x0 + cw * pad, x1 - cw * pad
            if name == '@arrow_left':
                points = [(left, my), (left + head, my - hh), (left + head, my - sh),
                          (right, my - sh), (right, my + sh), (left + head, my + sh),
                          (left + head, my + hh)]
            else:
                points = [(right, my), (right - head, my - hh), (right - head, my - sh),
                          (left, my - sh), (left, my + sh), (right - head, my + sh),
                          (right - head, my + hh)]
        draw.polygon(points, fill=fill)
    return image


def bake(layout, lookup=None, scale=None, animated=False):
    """The GUI drawn, as an RGBA PIL image of the canvas size (times
    *scale*, :func:`bake_scale` by default): background, then each element
    drawn now (:func:`element_shown`), in order. Hover, the cursor and the
    animated elements are not in it (the view draws them; *animated* True
    draws those too, as a still); a disabled button is drawn greyed, a
    list's selected row lit."""
    from PIL import Image, ImageDraw
    if scale is None:
        scale = bake_scale(layout)
    if is_terminal(layout):
        return _bake_terminal(layout, lookup, scale, animated)
    lookup = layout_lookup(layout, lookup)
    cw, ch = canvas_size(layout)
    width, height = max(1, int(round(cw * scale))), max(1, int(round(ch * scale)))
    background = _colour(layout.get('background_colour'), DEFAULT_BACKGROUND)
    image = Image.new('RGBA', (width, height), tuple(background) + (255,))
    picture = _image(layout.get('background'))
    if picture is not None:
        image.alpha_composite(_fit_image(picture, (width, height)))
    if not layout.get('enabled', True):
        # Blanked (GuiOff): a dark screen.
        return Image.new('RGBA', (width, height), (6, 7, 9, 255))
    for element in elements(layout):
        if not element_shown(element, lookup):
            continue
        if is_animated(element) and not animated:
            continue
        x, y, w, h = element_rect(element)
        _draw_element(image, element, lookup, scale,
                      (x * scale, y * scale, (x + w) * scale, (y + h) * scale), layout)
    draw = ImageDraw.Draw(image)
    border_width = _number(layout.get('border_width', 0), 0.0, 0.0, 64.0) * scale
    if border_width >= 0.5:
        draw.rectangle((0, 0, width - 1, height - 1),
                       outline=tuple(_colour(layout.get('border'), (90, 160, 210))) + (255,),
                       width=max(1, int(round(border_width))))
    return image


def bake_element(layout, element, lookup=None, scale=None):
    """One element alone, on transparency, the size of its rectangle (an
    animated element's picture: the view moves it). None for an empty one."""
    from PIL import Image
    if scale is None:
        scale = bake_scale(layout)
    lookup = layout_lookup(layout, lookup)
    x, y, w, h = element_rect(element)
    width, height = int(round(w * scale)), int(round(h * scale))
    if width < 1 or height < 1:
        return None
    image = Image.new('RGBA', (width, height), (0, 0, 0, 0))
    if is_terminal(layout):
        _draw_terminal_element(image, layout, element, lookup, scale,
                               (0.0, 0.0, float(width), float(height)))
        return _with_glow(image, layout, scale)
    _draw_element(image, element, lookup, scale, (0.0, 0.0, float(width), float(height)), layout)
    return image


def cut_corner_outline(corner, box):
    """The outline of box ``(x0, y0, x1, y1)`` with *corner* (one of
    :data:`CUT_CORNERS`) cut off at 45 degrees, its other corners square; None
    for ``none`` or anything else."""
    corner = str(corner or 'none').lower()
    if corner not in CUT_CORNERS or corner == 'none':
        return None
    x0, y0, x1, y1 = box
    c = max(1.0, min(x1 - x0, y1 - y0) * CUT_CORNER_FRACTION)
    points = {
        'top_left': [(x0 + c, y0), (x1, y0), (x1, y1), (x0, y1), (x0, y0 + c)],
        'top_right': [(x0, y0), (x1 - c, y0), (x1, y0 + c), (x1, y1), (x0, y1)],
        'bottom_right': [(x0, y0), (x1, y0), (x1, y1 - c), (x1 - c, y1), (x0, y1)],
        'bottom_left': [(x0, y0), (x1, y0), (x1, y1), (x0 + c, y1), (x0, y1 - c)],
    }
    return points[corner]


def _draw_element(image, element, lookup, scale, rect, layout=None):
    """Draw *element* into *image* over *rect* ``(x0, y0, x1, y1)``."""
    from PIL import Image, ImageDraw
    draw = ImageDraw.Draw(image)
    kind = element.get('type')
    x0, y0, x1, y1 = rect
    if x1 - x0 < 1 or y1 - y0 < 1:
        return
    size = _number(element.get('size', 24), 24.0, 4.0, 512.0) * scale
    if kind == 'image':
        name = str(element.get('image', '') or '')
        tint = _colour(element.get('tint'), (255, 255, 255))
        if name in SYMBOLS:
            fitted = _symbol(name, (x1 - x0, y1 - y0), tint, element.get('count', 1))
            tint = [255, 255, 255]
        else:
            source = _image(name)
            if source is None:
                draw.rectangle((x0, y0, x1 - 1, y1 - 1), outline=(120, 120, 130, 255))
                return
            fitted = _fit_image(source, (x1 - x0, y1 - y0))
        if tint != [255, 255, 255]:
            r, g, b, a = fitted.split()
            r = r.point(lambda c, t=tint[0]: c * t // 255)
            g = g.point(lambda c, t=tint[1]: c * t // 255)
            b = b.point(lambda c, t=tint[2]: c * t // 255)
            fitted = Image.merge('RGBA', (r, g, b, a))
        layer = Image.new('RGBA', image.size, (0, 0, 0, 0))
        layer.paste(fitted, (int(round(x0)), int(round(y0))))
        image.alpha_composite(layer)
    elif kind == 'text':
        strip = element.get('fill')
        if isinstance(strip, (list, tuple)) and len(strip) >= 3:
            # A strip behind the text (a banner): square, the element's rect.
            draw.rectangle((x0, y0, x1 - 1, y1 - 1),
                           fill=tuple(_colour(strip, (0, 0, 0))) + (255,))
        text = format_text(element.get('text', ''), lookup)
        _draw_text(draw, (x0, y0, x1, y1), text, _font(element.get('font'), size),
                   _rgba(element.get('colour')), element.get('align', 'center'))
    elif kind == 'button':
        enabled = element_enabled(element, lookup)
        fill = _colour(element.get('fill'), DEFAULT_BUTTON_FILL)
        border = _colour(element.get('border'), DEFAULT_BUTTON_BORDER)
        colour = _colour(element.get('colour'), DEFAULT_TEXT_COLOUR)
        if not enabled:
            fill = _mix(fill, DISABLED_GREY, DISABLED_MIX)
            border = _mix(border, DISABLED_GREY, DISABLED_MIX)
            colour = list(DISABLED_TEXT)
        line = max(1, int(round(2 * scale)))
        outline = cut_corner_outline(element.get('cut_corner'), (x0, y0, x1 - 1, y1 - 1))
        if outline is not None:
            draw.polygon(outline, fill=tuple(fill) + (255,),
                         outline=tuple(border) + (255,), width=line)
        else:
            # Square corners.
            draw.rectangle((x0, y0, x1 - 1, y1 - 1), fill=tuple(fill) + (255,),
                           outline=tuple(border) + (255,), width=line)
        text = format_text(element.get('text', ''), lookup)
        _draw_text(draw, (x0, y0, x1, y1), text, _font(element.get('font'), size),
                   tuple(colour) + (255,), 'center')
    elif kind == 'list':
        enabled = element_enabled(element, lookup)
        fill = _colour(element.get('fill'), DEFAULT_LIST_FILL)
        border = _colour(element.get('border'), DEFAULT_BUTTON_BORDER)
        colour = _colour(element.get('colour'), DEFAULT_TEXT_COLOUR)
        highlight = _colour(element.get('highlight'), DEFAULT_HIGHLIGHT)
        if not enabled:
            colour = list(DISABLED_TEXT)
        line = max(1, int(round(2 * scale)))
        draw.rectangle((x0, y0, x1 - 1, y1 - 1), fill=tuple(fill) + (255,),
                       outline=tuple(border) + (255,), width=line)
        row_h = list_row_height(element, layout) * scale
        font = _font(element.get('font'), size)
        selected = element.get('selected', -1)
        for row, item in enumerate(element.get('items') or ()):
            top = y0 + 3 * scale + row * row_h
            if top + row_h > y1 + 0.5:
                break                       # past the list's bottom
            if row == selected:
                draw.rectangle((x0 + 2 * scale, top, x1 - 2 * scale - 1, top + row_h - 1),
                               fill=tuple(highlight) + (255,))
            _draw_text(draw, (x0 + 10 * scale, top, x1 - 8 * scale, top + row_h),
                       format_text(row_text(item), lookup), font, tuple(colour) + (255,), 'left')
    elif kind == 'flapboard':
        _draw_flapboard(image, element, lookup, rect)


def flapboard_cells(element, lookup=None):
    """The characters a flapboard element is to show: its text, with its
    bindings filled in, laid out on its grid (engine.splitflap)."""
    from engine import splitflap
    rows, cols, align = splitflap.element_values(element)[:3]
    return splitflap.board_cells(format_text(str(element.get('text', '')), lookup),
                                 rows, cols, align)


def _draw_flapboard(image, element, lookup, rect):
    """A flapboard at rest, showing its text: its housing and each cell's
    flaps (the view draws the cells over it, turning)."""
    from PIL import ImageDraw
    from engine import splitflap
    rows, cols, _align, flap, ink, housing, _rate = splitflap.element_values(element)
    x0, y0, x1, y1 = rect
    ImageDraw.Draw(image).rectangle((x0, y0, x1 - 1, y1 - 1), fill=tuple(housing) + (255,))
    cells = flapboard_cells(element, lookup)
    for char, (x, y, w, h) in zip(cells, splitflap.cell_rects((x0, y0, x1 - x0, y1 - y0),
                                                               rows, cols)):
        if w < 2 or h < 2:
            continue
        tile = splitflap.glyph_tile(char, flap, ink).resize(
            (max(1, int(round(w))), max(1, int(round(h)))))
        image.alpha_composite(tile, (int(round(x)), int(round(y))))


# ---------------------------------------------------------------------------
# The terminal style
# ---------------------------------------------------------------------------

def bezel_width(layout):
    """A terminal's bezel width in canvas pixels (0 without one)."""
    if not is_terminal(layout) or not layout.get('bezel', True):
        return 0.0
    return min(canvas_size(layout)) * BEZEL_FRACTION


def glass_rect(layout):
    """The terminal's glass, inside its bezel: ``(x, y, w, h)`` in canvas
    pixels (the whole canvas for a modern GUI)."""
    cw, ch = canvas_size(layout)
    m = bezel_width(layout)
    return m, m, max(1.0, cw - 2 * m), max(1.0, ch - 2 * m)


def _term_font(layout, element, scale):
    name = str(layout.get('terminal_font', '') or TERMINAL_FONT)
    return _font(name, text_size(layout, element) * scale)


def _ink(layout, element, key='colour', dim=1.0):
    """The phosphor at the brightness *element*'s colour asks for: its
    brightness, from a third up to full."""
    ink, _glass = phosphor(layout)
    value = _colour(element.get(key), DEFAULT_TEXT_COLOUR)
    level = max(value) / 255.0
    level = max(0.33, min(1.0, level)) * dim
    return tuple(int(round(c * level)) for c in ink) + (255,)


def _wrap(text, font, width):
    """*text* as lines no wider than *width* (words kept whole where they
    fit; ``\n`` breaks a line)."""
    lines = []
    for paragraph in str(text).split('\n'):
        words = paragraph.split(' ')
        line = ''
        for word in words:
            trial = word if not line else line + ' ' + word
            if font.getlength(trial) <= width or not line:
                line = trial
                while font.getlength(line) > width and len(line) > 1:
                    # One word wider than the box: broken where it must be.
                    cut = len(line)
                    while cut > 1 and font.getlength(line[:cut]) > width:
                        cut -= 1
                    lines.append(line[:cut])
                    line = line[cut:]
            else:
                lines.append(line)
                line = word
        lines.append(line)
    return lines


def _term_text(draw, box, text, font, fill, align='left', valign='top'):
    """Monospaced lines inside *box*, wrapped to it."""
    x0, y0, x1, y1 = box
    if not text or x1 - x0 < 2:
        return
    size = getattr(font, 'size', 16)
    line_h = size * _TERMINAL_LINE
    lines = _wrap(text, font, x1 - x0)
    if valign == 'middle':
        y = y0 + ((y1 - y0) - line_h * len(lines)) / 2.0
    else:
        y = y0
    ascent_pad = -size * 0.04
    for line in lines:
        if y + line_h > y1 + line_h * 0.35:
            break
        width = font.getlength(line)
        if align == 'right':
            x = x1 - width
        elif align == 'center':
            x = x0 + ((x1 - x0) - width) / 2.0
        else:
            x = x0
        draw.text((x, y + ascent_pad), line, font=font, fill=fill)
        y += line_h


def _draw_terminal_element(image, layout, element, lookup, scale, rect):
    """*element* drawn as an old terminal would, in phosphor on
    transparency, over *rect* of *image*."""
    from PIL import Image, ImageDraw
    draw = ImageDraw.Draw(image)
    kind = element.get('type')
    x0, y0, x1, y1 = rect
    if x1 - x0 < 1 or y1 - y0 < 1:
        return
    ink_rgb, glass = phosphor(layout)
    line = max(1, int(round(1.5 * scale)))
    char = terminal_size(layout) * scale * _TERMINAL_ADVANCE
    pad = char * 0.6
    font = _term_font(layout, element, scale)
    if kind == 'image':
        name = str(element.get('image', '') or '')
        fill = _ink(layout, element, 'tint')
        if name in SYMBOLS:
            if name == '@block':
                draw.rectangle((x0, y0, x1 - 1, y1 - 1), fill=fill)
                return
            fitted = _symbol(name, (x1 - x0, y1 - y0), fill[:3], element.get('count', 1))
        else:
            source = _image(name)
            if source is None:
                draw.rectangle((x0, y0, x1 - 1, y1 - 1), outline=fill, width=line)
                return
            grey = _fit_image(source, (x1 - x0, y1 - y0)).convert('LA')
            level, alpha = grey.split()
            channels = [level.point(lambda v, c=c: v * c // 255) for c in fill[:3]]
            fitted = Image.merge('RGBA', channels + [alpha])
        layer = Image.new('RGBA', image.size, (0, 0, 0, 0))
        layer.paste(fitted, (int(round(x0)), int(round(y0))))
        image.alpha_composite(layer)
        return
    if kind == 'text':
        fill = _ink(layout, element)
        text = format_text(element.get('text', ''), lookup)
        box = (x0, y0, x1, y1)
        if element.get('inverse'):
            draw.rectangle((x0, y0, x1 - 1, y1 - 1), fill=fill)
            fill = tuple(glass) + (255,)
            box = (x0 + pad, y0, x1 - pad, y1)
        if element.get('frame'):
            draw.rectangle((x0, y0, x1 - 1, y1 - 1), outline=fill, width=line)
            box = (x0 + pad, y0 + pad * 0.6, x1 - pad, y1 - pad * 0.6)
        single = '\n' not in text and font.getlength(text) <= box[2] - box[0]
        # One line sits in the middle of its box; more read from the top.
        valign = 'middle' if single else 'top'
        _term_text(draw, box, text, font, fill, element.get('align', 'left'), valign)
        return
    if kind == 'button':
        enabled = element_enabled(element, lookup)
        fill = _ink(layout, element, dim=1.0 if enabled else 0.38)
        draw.rectangle((x0, y0, x1 - 1, y1 - 1), outline=fill, width=line)
        # The little ticks on its sides an old terminal's box has.
        tick = max(2.0, char * 0.35)
        my = (y0 + y1) / 2.0
        for x, sign in ((x0, -1), (x1 - 1, 1)):
            draw.line((x, my, x + sign * tick, my), fill=fill, width=line)
        text = format_text(element.get('text', ''), lookup)
        _term_text(draw, (x0 + pad, y0, x1 - pad, y1), text, font, fill,
                   element.get('align', 'center'), 'middle')
        return
    if kind == 'list':
        enabled = element_enabled(element, lookup)
        fill = _ink(layout, element, dim=1.0 if enabled else 0.38)
        top_pad = _list_top(element, layout) * scale
        if element.get('frame'):
            draw.rectangle((x0, y0, x1 - 1, y1 - 1), outline=fill, width=line)
        row_h = list_row_height(element, layout) * scale
        selected = element.get('selected', -1)
        inset = 2 * scale if element.get('frame') else 0.0
        for row, item in enumerate(element.get('items') or ()):
            top = y0 + top_pad + row * row_h
            if top + row_h > y1 + 0.5:
                break
            colour = fill
            if row == selected:
                draw.rectangle((x0 + inset, top, x1 - inset - 1, top + row_h - 1), fill=fill)
                colour = tuple(glass) + (255,)
            _term_text(draw, (x0 + pad, top, x1 - pad, top + row_h),
                       format_text(row_text(item), lookup), font, colour, 'left', 'middle')


def _with_glow(ink, layout, scale):
    """Phosphor *ink* (on transparency) with its glow under it."""
    from PIL import Image, ImageFilter, ImageChops
    radius = max(1.0, terminal_size(layout) * scale * 0.12)
    glow = ink.filter(ImageFilter.GaussianBlur(radius))
    r, g, b, a = glow.split()
    glow = Image.merge('RGBA', (r, g, b, a.point(lambda v: min(255, int(v * 0.9)))))
    wide = ink.filter(ImageFilter.GaussianBlur(radius * 4))
    r, g, b, a = wide.split()
    wide = Image.merge('RGBA', (r, g, b, a.point(lambda v: min(255, int(v * 0.45)))))
    out = Image.new('RGBA', ink.size, (0, 0, 0, 0))
    out.alpha_composite(wide)
    out.alpha_composite(glow)
    out.alpha_composite(ink)
    return out


def _terminal_glass(layout, width, height, scale):
    """The dark glass: the phosphor's own tint, a fine grain, darker towards
    its edges."""
    import numpy as np
    from PIL import Image
    _ink_rgb, glass = phosphor(layout)
    rng = np.random.default_rng(1979)
    grain = rng.normal(0.0, 3.0, (height, width, 1))
    ys = (np.arange(height) + 0.5) / height * 2.0 - 1.0
    xs = (np.arange(width) + 0.5) / width * 2.0 - 1.0
    r2 = (xs[None, :] ** 2) * 0.55 + (ys[:, None] ** 2) * 0.75
    shade = np.clip(1.25 - r2, 0.35, 1.25)[..., None]
    rgb = np.asarray(glass, dtype=np.float64)[None, None, :] * shade + grain
    rgb = np.clip(rgb, 0, 255).astype(np.uint8)
    alpha = np.full((height, width, 1), 255, np.uint8)
    return Image.fromarray(np.concatenate([rgb, alpha], axis=2), 'RGBA')


def _draw_bezel(image, layout, scale):
    """The terminal's plastic surround, over the edges of *image*."""
    import numpy as np
    from PIL import Image, ImageDraw, ImageFilter
    m = bezel_width(layout) * scale
    if m < 1.0:
        return image
    width, height = image.size
    base = np.asarray(_colour(layout.get('bezel_colour'), DEFAULT_BEZEL_COLOUR), np.float64)
    # Lit from above: lighter at the top, darker at the bottom.
    ramp = np.linspace(1.35, 0.7, height)[:, None, None]
    rgb = np.clip(base[None, None, :] * ramp, 0, 255).astype(np.uint8)
    rgb = np.broadcast_to(rgb, (height, width, 3)).copy()
    bezel = Image.fromarray(rgb, 'RGB').convert('RGBA')
    radius = m * 1.1
    glass_box = (m, m, width - 1 - m, height - 1 - m)
    # The bezel everywhere but the glass.
    mask = Image.new('L', (width, height), 255)
    ImageDraw.Draw(mask).rounded_rectangle(glass_box, radius=radius, fill=0)
    bezel.putalpha(mask)
    # Its edge round the glass: a dark lip, and the glass's shadow inside it.
    shadow = Image.new('L', (width, height), 0)
    ImageDraw.Draw(shadow).rounded_rectangle(glass_box, radius=radius,
                                             outline=200, width=max(1, int(m * 0.35)))
    shadow = shadow.filter(ImageFilter.GaussianBlur(max(1.0, m * 0.25)))
    dark = Image.new('RGBA', (width, height), (0, 0, 0, 255))
    dark.putalpha(shadow)
    image.alpha_composite(dark)
    image.alpha_composite(bezel)
    draw = ImageDraw.Draw(image)
    lip = max(1, int(round(m * 0.08)))
    draw.rounded_rectangle(glass_box, radius=radius, outline=(8, 8, 8, 255), width=lip)
    # A soft highlight along the bezel's top edge, and its outer rim.
    top = tuple(int(min(255, c * 1.8)) for c in base) + (255,)
    draw.line((radius * 0.5, 1, width - radius * 0.5, 1), fill=top, width=max(1, lip))
    draw.rectangle((0, 0, width - 1, height - 1), outline=(12, 12, 12, 255), width=max(1, lip))
    return image


def _bake_terminal(layout, lookup, scale, animated=False):
    from PIL import Image
    lookup = layout_lookup(layout, lookup)
    cw, ch = canvas_size(layout)
    width, height = max(1, int(round(cw * scale))), max(1, int(round(ch * scale)))
    image = _terminal_glass(layout, width, height, scale)
    if layout.get('enabled', True):
        ink = Image.new('RGBA', (width, height), (0, 0, 0, 0))
        picture = _image(layout.get('background'))
        if picture is not None:
            ink_rgb, _glass = phosphor(layout)
            grey = _fit_image(picture, (width, height)).convert('L')
            channels = [grey.point(lambda v, c=c: v * c // 255 * 4 // 10) for c in ink_rgb]
            ink.alpha_composite(Image.merge('RGBA', channels + [grey.point(lambda v: 255)]))
        for element in elements(layout):
            if not element_shown(element, lookup):
                continue
            if is_animated(element) and not animated:
                continue
            x, y, w, h = element_rect(element)
            _draw_terminal_element(ink, layout, element, lookup, scale,
                                   (x * scale, y * scale, (x + w) * scale, (y + h) * scale))
        image.alpha_composite(_with_glow(ink, layout, scale))
    return _draw_bezel(image, layout, scale)


# ---------------------------------------------------------------------------
# The placeholder texture
# ---------------------------------------------------------------------------

#: The GUI texture's look: light blue with a white border and "GUI" inside.
PLACEHOLDER_BLUE = (140, 200, 240)


def draw_placeholder(size=128):
    """The ``tools/gui`` texture: light blue, a white border, "GUI" in the
    middle in the editor's bold face (an RGB PIL image)."""
    from PIL import Image, ImageDraw
    scale = 4
    side = size * scale
    image = Image.new('RGB', (side, side), PLACEHOLDER_BLUE)
    draw = ImageDraw.Draw(image)
    border = 6 * scale
    draw.rectangle((0, 0, side - 1, side - 1), outline=(255, 255, 255), width=border)
    font = _font('Fio UI Bold', 40 * scale)
    _draw_text(draw, (0, 0, side, side), 'GUI', font, (255, 255, 255))
    return image.resize((size, size), Image.LANCZOS)


def copy_layout(layout):
    """An independent copy of *layout* (the GUI editor edits a copy)."""
    return copy.deepcopy(layout)


# ---------------------------------------------------------------------------
# .fiogui files: a GUI kept to be reused
# ---------------------------------------------------------------------------

#: Where GUIs are saved, under the project root.
GUI_FOLDER = 'assets/gui'
GUI_FILE_EXTENSION = '.fiogui'
#: The file's ``format`` and ``version``: a JSON object holding the layout.
GUI_FILE_FORMAT = 'fiogui'
GUI_FILE_VERSION = 1


def gui_file_text(layout):
    """The ``.fiogui`` file of *layout*: JSON, ``{"format": "fiogui",
    "version": 1, "layout": {...}}``."""
    if not isinstance(layout, dict):
        raise ValueError('not a GUI layout')
    return json.dumps({'format': GUI_FILE_FORMAT, 'version': GUI_FILE_VERSION,
                       'layout': layout}, indent=2, allow_nan=False) + '\n'


def layout_from_gui_file(text):
    """The layout in the text of a ``.fiogui`` file, a fresh copy. Raises
    ValueError for anything that is not one (a bare layout is taken too)."""
    try:
        data = json.loads(text.decode('utf-8-sig') if isinstance(text, bytes) else text)
    except (ValueError, UnicodeDecodeError) as exc:
        raise ValueError(f'not a GUI file: {exc}') from None
    if isinstance(data, dict) and data.get('format') == GUI_FILE_FORMAT:
        if int(data.get('version', 1) or 1) > GUI_FILE_VERSION:
            raise ValueError('made by a newer Fio')
        data = data.get('layout')
    if not isinstance(data, dict) or not isinstance(data.get('elements', []), list) \
            or 'size' not in data:
        raise ValueError('not a GUI file: no GUI layout in it')
    return copy.deepcopy(data)


def save_gui_file(layout, path):
    """Write *layout* to *path* as a ``.fiogui`` file (its folder made if
    need be; written whole or not at all)."""
    import os
    text = gui_file_text(layout)
    folder = os.path.dirname(os.path.abspath(path))
    os.makedirs(folder, exist_ok=True)
    temporary = path + '.tmp'
    with open(temporary, 'w', encoding='utf-8') as handle:
        handle.write(text)
    os.replace(temporary, path)


def read_gui_file(path):
    """The layout of the ``.fiogui`` file at *path* (loose or in an asset
    archive). Raises OSError or ValueError."""
    from engine.asset_archives import asset_bytes
    return layout_from_gui_file(asset_bytes(path))


def gui_files(root='.'):
    """Every ``.fiogui`` file under ``<root>/assets/gui``, loose or archived."""
    import os
    from engine.asset_archives import asset_files
    return asset_files(os.path.join(root, *GUI_FOLDER.split('/')), (GUI_FILE_EXTENSION,))
