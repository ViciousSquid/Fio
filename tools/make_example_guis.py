"""Build the example GUIs in assets/gui: generic screens to load onto a face
(GUI Editor > GUI > Load GUI...) and wire up.

    python tools/make_example_guis.py

Each is a ``.fiogui`` file. Buttons fire ``On<Name>`` on the brush; texts
named here can be changed with ``SetGuiText "Name,text"``; ``{param.x}`` is
the face's own parameter ``x`` (GUI Editor > Screen settings > Parameters,
or ``SetGuiParam``), so one file serves many screens.

Modern screens:

* ``call_button``    -- one CALL button (``OnCall``): a lift or a vehicle.
* ``door_control``   -- OPEN / CLOSE (``OnOpen``, ``OnClose``) under a
  banner (``{param.title}``), a ``Status`` line.
* ``light_switch``   -- ON / OFF (``OnLightsOn``, ``OnLightsOff``).
* ``confirm``        -- a question (``{param.message}``), YES / NO
  (``OnYes``, ``OnNo``).
* ``keypad``         -- a ``Code`` display, keys 0-9 (``OnKey0`` ...),
  CLR (``OnClear``) and OK (``OnEnter``).
* ``counter``        -- a ``Value`` display with - / + (``OnDecrease``,
  ``OnIncrease``).
* ``info_sign``      -- a banner and a paragraph (``{param.title}``,
  ``{param.text}``); nothing to press.
* ``warning_sign``   -- a blinking WARNING banner over ``{param.text}``.
* ``menu``           -- pages: a main menu whose buttons go to a status
  page and a log page (``OnLogsSelect``), each with BACK.

Retro terminals:

* ``terminal_mail``  -- green phosphor: an inbox list; each message opens on
  a page of its own, with BACK.
* ``terminal_notes`` -- amber phosphor: a notes list, the same way.
"""

import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))

from engine import gui_surface as gs  # noqa: E402

OUT = ROOT / 'assets' / 'gui'

WHITE = [255, 255, 255]
BLACK = [0, 0, 0]
GREEN = [46, 125, 50]
GREEN_EDGE = [76, 175, 80]
RED = [198, 40, 40]
RED_EDGE = [239, 83, 80]
AMBER = [240, 128, 0]
CUT = 'top_left'


def layout(width, height, **values):
    """A modern layout on a *width* x *height* canvas."""
    lay = gs.new_layout([width, height])
    lay['border_width'] = 6
    lay.update(values)
    return lay


def banner(text, width, height=80, **values):
    """A white-on-black strip across the top."""
    return gs.new_element('text', 'Title', [6, 6, width - 12, height], text=text,
                          size=44, font='Fio UI Bold', colour=list(WHITE),
                          fill=list(BLACK), **values)


def button(name, rect, text, **values):
    values.setdefault('cut_corner', CUT)
    values.setdefault('size', 40)
    return gs.new_element('button', name, rect, text=text, **values)


def call_button():
    lay = layout(384, 512)
    lay['elements'] = [button('Call', [32, 32, 320, 448], 'CALL', size=96,
                              font='Fio UI Bold')]
    return lay


def door_control():
    lay = layout(512, 320, params={'title': 'DOOR'})
    lay['elements'] = [
        banner('{param.title}', 512),
        gs.new_element('text', 'Status', [16, 96, 480, 40], text='', size=28),
        button('Open', [24, 156, 224, 136], 'OPEN', fill=list(GREEN),
               border=list(GREEN_EDGE)),
        button('Close', [264, 156, 224, 136], 'CLOSE', fill=list(RED),
               border=list(RED_EDGE)),
    ]
    return lay


def light_switch():
    lay = layout(320, 448, params={'title': 'LIGHTS'})
    lay['elements'] = [
        banner('{param.title}', 320),
        button('LightsOn', [32, 112, 256, 144], 'ON', size=56),
        button('LightsOff', [32, 280, 256, 144], 'OFF', size=56),
    ]
    return lay


def confirm():
    lay = layout(512, 320, params={'message': 'Are you sure?'})
    lay['elements'] = [
        gs.new_element('text', 'Message', [16, 24, 480, 120], text='{param.message}',
                       size=36),
        button('Yes', [24, 168, 224, 124], 'YES', fill=list(GREEN), border=list(GREEN_EDGE)),
        button('No', [264, 168, 224, 124], 'NO', fill=list(RED), border=list(RED_EDGE)),
    ]
    return lay


def keypad():
    lay = layout(384, 512)
    elements = [gs.new_element('text', 'Code', [6, 6, 372, 80], text='', size=48,
                               font='Fio UI Bold', colour=list(WHITE), fill=list(BLACK))]
    keys = [('1', 'Key1'), ('2', 'Key2'), ('3', 'Key3'),
            ('4', 'Key4'), ('5', 'Key5'), ('6', 'Key6'),
            ('7', 'Key7'), ('8', 'Key8'), ('9', 'Key9'),
            ('CLR', 'Clear'), ('0', 'Key0'), ('OK', 'Enter')]
    for i, (label, name) in enumerate(keys):
        row, col = divmod(i, 3)
        extra = {}
        if name == 'Clear':
            extra = {'fill': list(RED), 'border': list(RED_EDGE), 'size': 30}
        elif name == 'Enter':
            extra = {'fill': list(GREEN), 'border': list(GREEN_EDGE), 'size': 30}
        elements.append(button(name, [24 + col * 116, 104 + row * 100, 104, 88], label,
                               **extra))
    lay['elements'] = elements
    return lay


def counter():
    lay = layout(512, 320, params={'label': 'COUNT'})
    lay['elements'] = [
        banner('{param.label}', 512),
        gs.new_element('text', 'Value', [136, 120, 240, 150], text='0', size=96,
                       font='Fio UI Bold'),
        button('Decrease', [24, 140, 104, 112], '-', size=64),
        button('Increase', [384, 140, 104, 112], '+', size=64),
    ]
    return lay


def info_sign():
    lay = layout(512, 384, cursor=False,
                 params={'title': 'INFORMATION',
                         'text': 'Set this sign\'s title and text in its\n'
                                 'parameters: title=... and text=...'})
    lay['elements'] = [
        banner('{param.title}', 512),
        gs.new_element('text', 'Body', [24, 104, 464, 256], text='{param.text}', size=28),
    ]
    return lay


def warning_sign():
    lay = layout(512, 320, cursor=False, background_colour=[40, 12, 12],
                 border=list(RED_EDGE), params={'text': 'Authorised personnel only'})
    lay['elements'] = [
        gs.new_element('text', 'Title', [6, 6, 500, 90], text='WARNING', size=60,
                       font='Fio UI Bold', colour=list(BLACK), fill=[255, 196, 0],
                       animation='blink', anim_speed=60.0),
        gs.new_element('text', 'Body', [24, 116, 464, 180], text='{param.text}', size=36),
    ]
    return lay


def menu():
    lay = layout(512, 384, pages=['Main', 'Status', 'Logs'], page='Main',
                 params={'title': 'CONTROL'})
    lay['elements'] = [
        banner('{param.title}', 512),
        # Main
        button('ShowStatus', [64, 112, 384, 108], 'STATUS', page='Main', goto='Status'),
        button('ShowLogs', [64, 244, 384, 108], 'LOGS', page='Main', goto='Logs'),
        # Status
        gs.new_element('text', 'Status', [24, 104, 464, 160], page='Status', size=32,
                       text='All systems normal'),
        button('StatusBack', [24, 292, 160, 72], 'BACK', page='Status', goto='Main',
               size=28),
        # Logs
        gs.new_element('list', 'Logs', [24, 100, 464, 180], page='Logs', size=24,
                       items=['08:00  Shift started', '09:12  Door 3 opened',
                              '09:13  Door 3 closed', '11:40  Power test passed']),
        button('LogsBack', [24, 292, 160, 72], 'BACK', page='Logs', goto='Main', size=28),
    ]
    return lay


def terminal(phosphor, title, folder, entries):
    """A retro terminal: a list of *entries* ``(row, heading, lines)`` --
    what its list row shows, the heading over it and its text -- each
    opening on a page of its own with BACK."""
    lay = gs.new_layout([640, 480])
    lay.update(style='terminal', phosphor=phosphor, columns=48)
    pages = ['Index'] + ['Item%d' % (i + 1) for i in range(len(entries))]
    lay['pages'] = pages
    lay['page'] = 'Index'
    elements = [
        gs.new_element('text', 'Title', [40, 36, 560, 40], text=title, align='left',
                       inverse=True),
        gs.new_element('text', 'Folder', [40, 84, 560, 32], text=folder, align='left',
                       page='Index'),
        gs.new_element('list', 'Items', [40, 124, 560, 240], page='Index', frame=True,
                       items=['%s => %s' % (row, page)
                              for (row, _heading, _lines), page in zip(entries, pages[1:])]),
        gs.new_element('text', 'Help', [40, 392, 560, 32], page='Index', align='left',
                       text='SELECT AN ENTRY TO READ IT'),
    ]
    for (_row, heading, lines), page in zip(entries, pages[1:]):
        elements += [
            gs.new_element('text', page + 'Heading', [40, 84, 560, 32], page=page,
                           align='left', text=heading),
            gs.new_element('text', page + 'Body', [40, 124, 560, 240], page=page,
                           align='left', frame=True, text='\n'.join(lines)),
            gs.new_element('button', page + 'Back', [40, 384, 120, 44], page=page,
                           text='< BACK', goto='Index', align='left'),
        ]
    lay['elements'] = elements
    return lay


def terminal_mail():
    return terminal('green', 'MAILBOX 4.2  -  STATION 7', 'INBOX  (3 MESSAGES)', [
        ('OPERATIONS   REACTOR MAINTENANCE', 'FROM: OPERATIONS', [
            'TO: ALL STAFF',
            'RE: REACTOR MAINTENANCE',
            '',
            'THE LOWER LEVELS ARE CLOSED UNTIL',
            'FURTHER NOTICE. USE THE NORTH LIFT.',
            '',
            '- OPS']),
        ('J. HALE      DOOR CODE', 'FROM: J. HALE', [
            'TO: SECURITY',
            'RE: DOOR CODE',
            '',
            'THE STORE ROOM CODE IS NOW 4071.',
            'DO NOT WRITE IT DOWN.',
            '',
            '- J.H.']),
        ('SYSTEM       BACKUP REPORT', 'FROM: SYSTEM', [
            'RE: BACKUP REPORT',
            'AUTOMATED MESSAGE',
            '',
            'BACKUP COMPLETED 03:00.',
            '0 ERRORS, 2 WARNINGS.',
            'SEE LOG 7731 FOR DETAILS.']),
    ])


def terminal_notes():
    return terminal('amber', 'PERSONAL NOTES', 'NOTES  (3)', [
        ('SHOPPING LIST', 'SHOPPING LIST', [
            '- COFFEE',
            '- BATTERIES (9V)',
            '- FUSES, 10A',
            '- SOMETHING FOR THE NOISE']),
        ('DAY 12', 'DAY 12', [
            'THE HUM IN THE VENTS IS LOUDER.',
            'NOBODY ELSE SEEMS TO HEAR IT.',
            '',
            'I HAVE STOPPED SLEEPING IN',
            'THE EAST WING.']),
        ('REMINDER', 'REMINDER', [
            'RETURN THE KEYCARD TO THE',
            'FRONT DESK BEFORE FRIDAY.',
            '',
            'ASK ABOUT THE LOCKED DOOR',
            'ON LEVEL 3.']),
    ])


EXAMPLES = {
    'call_button': call_button,
    'door_control': door_control,
    'light_switch': light_switch,
    'confirm': confirm,
    'keypad': keypad,
    'counter': counter,
    'info_sign': info_sign,
    'warning_sign': warning_sign,
    'menu': menu,
    'terminal_mail': terminal_mail,
    'terminal_notes': terminal_notes,
}


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    for name, build in EXAMPLES.items():
        path = OUT / (name + gs.GUI_FILE_EXTENSION)
        gs.save_gui_file(build(), str(path))
        print(path.relative_to(ROOT))


if __name__ == '__main__':
    main()
