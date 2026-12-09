"""Shared pause-menu geometry, used for both drawing and hit testing.

The pause menu is a stack of pages. Each page is a title, a list of items and
a status line; :func:`layout` turns a page into screen rectangles, which the
renderer draws and :func:`hit_test` resolves taps against, so the two can
never disagree.

Item styles: ``button`` (default), ``selected`` (a highlighted choice),
``field`` (a text field; tap to type), ``label`` (inert text), ``link``
(underlined text; tap to open it in the browser) and ``disabled`` (shown,
not tappable).
"""
from dataclasses import dataclass, field
from typing import List, Tuple

TAPPABLE = ('button', 'selected', 'field', 'link')
#: Where the start page's logo sits, as fractions of the screen height:
#: its top and bottom.
LOGO_BAND = (.05, .27)


@dataclass(frozen=True)
class Item:
    key: str
    label: str
    style: str = 'button'


@dataclass(frozen=True)
class Page:
    title: str
    items: Tuple[Item, ...] = ()
    status: str = ''
    columns: int = 1
    #: Show the Fio logo above the title (the start page).
    logo: bool = False


#: Fio's home, linked from the start page.
WEBSITE = 'https://github.com/ViciousSquid/Fio'
WEBSITE_LABEL = 'github.com/vicioussquid/fio'
#: What the player is, on its start page (no world open yet).
WELCOME = ('Plays worlds made in the Fio editor.',
           'Export a world as a .fiopak file, copy it to this device,',
           'then open it here.')


def root_page(has_world=True, extra=()):
    """The top pause page: Resume, any extra pages, Open world, Exit.
    With no world open it is the start page: what the player plays, first."""
    if not has_world:
        items = [Item('', WELCOME[0], 'label'), Item('website', WEBSITE_LABEL, 'link')]
        items += [Item('', line, 'label') for line in WELCOME[1:]]
        items += list(extra)
        items += [Item('open', 'Open a world (.fiopak)'), Item('exit', 'Exit')]
        return Page('Fio Player', tuple(items), logo=True)
    items = [Item('resume', 'Resume')]
    items += list(extra)
    items += [Item('open', 'Open world'), Item('exit', 'Exit')]
    return Page('Fio Player - Paused', tuple(items))


def layout(page, width, height):
    """``[(key, label, (x, y, w, h), style)]`` for every item of *page*."""
    columns = max(1, page.columns)
    count = len(page.items)
    rows = max(1, -(-count // columns))
    gap = 14 if rows < 6 else 10
    top = height * (.30 if rows <= 4 else .17)
    bottom = height * .90
    if page.logo:
        # Room above the title for the logo (LOGO_BAND).
        top, bottom = height * LOGO_BAND[1] + max(28, height * .06) * 2, height * .95
    button_height = max(36, min(72, height * .11, (bottom - top - gap * (rows - 1)) / rows))
    total = min(columns * 400 + (columns - 1) * 16, width * (.7 if columns == 1 else .92))
    button_width = (total - (columns - 1) * 16) / columns
    left = (width - total) / 2
    placed = []
    for index, item in enumerate(page.items):
        row, column = divmod(index, columns)
        rect = (left + column * (button_width + 16), top + row * (button_height + gap),
                button_width, button_height)
        placed.append((item.key, item.label, rect, item.style))
    return placed


def buttons(width, height, has_world=True):
    """The root page's buttons as ``(key, label, rect)`` (compatibility)."""
    return [(key, label, rect) for key, label, rect, _ in layout(root_page(has_world), width, height)]


def hit_test(position, width, height, has_world=True, page=None):
    """The key of the tappable item under *position*, or None."""
    page = page or root_page(has_world)
    x, y = position
    for key, _, (left, top, w, h), style in layout(page, width, height):
        if style in TAPPABLE and left <= x <= left + w and top <= y <= top + h:
            return key
    return None
