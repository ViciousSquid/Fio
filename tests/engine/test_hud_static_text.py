"""The HUD draws its strings from text laid out once (ViewHud._text).

Counts, prompts and the FPS counter seldom change, yet were shaped again on
every frame. _text keeps a QStaticText per (string, font) and draws it where
drawText would have put the baseline: these hold that to drawText's pixels
and keep the cache bounded.
"""

import pytest

pytestmark = pytest.mark.qt

pytest.importorskip("PyQt5")


def _hud():
    from engine.view_hud import ViewHud
    return ViewHud(view=None)


def _image():
    from PyQt5.QtGui import QColor, QImage
    image = QImage(240, 80, QImage.Format_ARGB32_Premultiplied)
    image.fill(QColor(20, 30, 40))
    return image


@pytest.mark.parametrize("size,text", [(10, "FPS: 59"), (36, "100"), (14, "[E] Open")])
def test_static_text_draws_what_drawtext_draws(qt_app, size, text):
    from PyQt5.QtGui import QColor, QFont, QPainter
    font = QFont("Fio UI", size)
    a, b = _image(), _image()
    for image, cached in ((a, False), (b, True)):
        painter = QPainter(image)
        painter.setFont(font)
        painter.setPen(QColor(255, 200, 0))
        if cached:
            hud = _hud()
            hud._text(painter, 12, 50, text)
            hud._text(painter, 12, 50, text)       # from the cache this time
        else:
            painter.drawText(12, 50, text)
            painter.drawText(12, 50, text)
        painter.end()
    assert a == b


def test_the_cache_is_bounded(qt_app, monkeypatch):
    from PyQt5.QtGui import QFont, QPainter
    from engine.view_hud import ViewHud
    monkeypatch.setattr(ViewHud, "STATIC_TEXT_LIMIT", 8)
    hud = _hud()
    image = _image()
    painter = QPainter(image)
    painter.setFont(QFont("Fio UI", 10))
    for fps in range(40):
        hud._text(painter, 0, 20, "FPS: %d" % fps)
    painter.end()
    assert len(hud._static_texts) == 8


@pytest.mark.gl
def test_a_prompt_is_centred_on_the_screen(fio_session):
    """The prompt's width was never measured (it compared the message with
    itself), so a prompt started at the centre of the screen. (A message
    that names a key, "[E] Open", is a keycap prompt: see below.)"""
    from PyQt5.QtGui import QColor, QImage, QPainter
    from editor.things import PlayerStart
    from tests.helpers.worlds import level_data, make_thing, room
    session = fio_session(level_data(brushes=room(), things=[
        make_thing(PlayerStart, "start", (0.0, 8.0, 0.0))]))
    view = session.view
    session.start_play()
    session.step(5)
    view.hud.set_hud_style(1)
    session.paint()                 # the frame read fills the HUD's cached values
    view._cached_hud_message = "Locked"
    width, height = 800, 400
    image = QImage(width, height, QImage.Format_ARGB32_Premultiplied)
    image.fill(QColor(0, 0, 0))
    with session.render_state() as frame:
        painter = QPainter(image)
        view.hud._draw_hud(painter, frame, width, height)
        painter.end()
    cy = height // 2 + 50
    ink = [x for x in range(width) for y in range(cy - 20, cy + 4)
           if image.pixelColor(x, y).red() > 120]
    assert ink, "the prompt was not drawn"
    centre = (min(ink) + max(ink)) / 2.0
    assert abs(centre - width / 2) <= 4, (min(ink), max(ink))
    session.stop_play()


class _ScreenTimerState:
    def __init__(self, screen_timer):
        self.screen_timer = screen_timer


class _TimerWorld:
    def __init__(self, timer_things):
        self.timer_things = timer_things


class _LogicTimingHost:
    def __init__(self, timer):
        self.world_runtime = _TimerWorld([timer])
        self.io_manager = None


def _hud(view=None):
    from types import SimpleNamespace
    from engine.view_hud import ViewHud
    return ViewHud(view or SimpleNamespace())


def test_a_key_prompt_fades_in_and_then_out_as_it_last_read():
    hud = _hud()
    fade_in, fade_out = hud.KEY_PROMPT_FADE_IN, hud.KEY_PROMPT_FADE_OUT
    assert hud._key_prompt("[E] Open", None, now=10.0) is None      # starts unseen
    half = hud._key_prompt("[E] Open", None, now=10.0 + fade_in / 2)
    assert half[:3] == ("E", "Open", None)
    assert 0.4 < half[3] < 0.6
    assert hud._key_prompt("[E] Open", None, now=10.0 + fade_in * 1.2)[3] == 1.0
    t = 10.0 + fade_in * 1.2
    going = hud._key_prompt("", None, now=t + fade_out / 2)
    assert going[:2] == ("E", "Open") and 0.4 < going[3] < 0.6
    assert hud._key_prompt("", None, now=t + fade_out * 1.1) is None
    # Not a key prompt: nothing to fade.
    assert hud._key_prompt("Locked", None, now=t + 5.0) is None
    assert hud._key_prompt("[E] Pick up Shotgun", "red", now=t + 5.1)[:3] == (
        "E", "Pick up Shotgun", "red")


@pytest.mark.gl
def test_a_key_prompt_is_the_keycap_with_the_action_beside_it(fio_session):
    """"[E] Open": the E keycap with "Open" to its right, the row centred
    across the view, low down (ViewHud.KEY_PROMPT_HEIGHT) -- no
    "[E] Open" text where plain messages go."""
    from PyQt5.QtGui import QColor, QImage, QPainter
    from editor.things import PlayerStart
    from tests.helpers.worlds import level_data, make_thing, room
    session = fio_session(level_data(brushes=room(), things=[
        make_thing(PlayerStart, "start", (0.0, 8.0, 0.0))]))
    view = session.view
    session.start_play()
    session.step(5)
    view.hud.set_hud_style(1)
    session.paint()
    view._cached_hud_message = "[E] Open"
    view._key_prompt_alpha = 1.0            # fully faded in
    width, height = 800, 400
    image = QImage(width, height, QImage.Format_ARGB32_Premultiplied)
    image.fill(QColor(0, 0, 0))
    with session.render_state() as frame:
        frame.hud_prompt_key = None
        painter = QPainter(image)
        view.hud._draw_hud(painter, frame, width, height)
        painter.end()
    prompt = view.hud._key_prompt("[E] Open", None)
    (cx, cy, cw, ch), text_x, baseline, _ix, _iy = view.hud._key_prompt_layout(
        prompt, width, height)
    assert abs((cy + ch / 2) - height * view.hud.KEY_PROMPT_HEIGHT) <= 1
    assert view.hud.KEY_PROMPT_HEIGHT > 0.75
    assert text_x > cx + cw                      # the action is right of the key

    def lit(x0, x1, y0, y1):
        return [(x, y) for x in range(x0, x1) for y in range(y0, y1)
                if max(image.pixelColor(x, y).getRgb()[:3]) > 90]
    text = lit(int(text_x), width, int(cy), int(cy + ch))
    assert text, "the action was not drawn"
    cap = [(x, y) for x in range(int(cx), int(cx + cw)) for y in range(int(cy), int(cy + ch))
           if image.pixelColor(x, y).getRgb()[:3] != (0, 0, 0)]
    assert cap, "the keycap was not drawn"
    left = min(x for x, _ in cap)
    right = max(x for x, _ in text)
    assert abs((left + right) / 2.0 - width / 2) <= 12, (left, right)
    plain_cy = height // 2 + 50
    assert not lit(0, width, plain_cy - 20, plain_cy + 4), "drawn as plain text too"
    session.stop_play()


def test_a_key_tip_shows_as_the_prompt_for_its_seconds_fading_in_and_out():
    hud = _hud()
    assert hud.show_key_tip("[F11] Toggle Renderer", now=50.0)
    assert not hud.show_key_tip("no key here", now=50.0)
    total, fade = hud.KEY_TIP_SECONDS, hud.KEY_TIP_FADE
    start = hud._key_tip(now=50.0 + fade / 2)
    assert start[:3] == ("F11", "Toggle Renderer", None) and 0.4 < start[3] < 0.6
    assert hud._key_tip(now=50.0 + total / 2)[3] == 1.0
    assert 0.4 < hud._key_tip(now=50.0 + total - fade / 2)[3] < 0.6
    assert hud._key_tip(now=50.0 + total + 0.1) is None
    assert hud._key_tip(now=50.0 + 1.0) is None          # over: forgotten


def test_the_tip_command_reaches_the_view(main_window, monkeypatch):
    from editor.console_commands import ConsoleCommandHandler
    view = main_window.view_3d
    shown = []
    monkeypatch.setattr(type(view), 'play_mode', property(lambda self: True), raising=False)
    monkeypatch.setattr(view, 'show_key_tip', lambda text: shown.append(text) or True)
    ConsoleCommandHandler(main_window).handle_command('tip "[F11] Toggle Renderer"')
    assert shown == ["[F11] Toggle Renderer"]


def test_a_shown_timer_counts_and_swells_once_each_time_it_fires():
    from engine.view_hud import ViewHud
    look = ViewHud.screen_timer_look
    assert look(0.0, -1.0) == ("0:00", 1.0)
    assert look(59.9, -1.0) == ("0:59", 1.0)               # no swell before it fires
    rise, fall = ViewHud.SCREEN_TIMER_RISE, ViewHud.SCREEN_TIMER_FALL
    for fired in (60.0, 120.0, 180.0):
        text, top = look(fired + rise, fired)
        assert top == pytest.approx(ViewHud.SCREEN_TIMER_PULSE)
        assert text == "%d:00" % (fired // 60)               # still counting
        assert 1.0 < look(fired + rise + fall / 2, fired)[1] < top
        assert look(fired + rise + fall + 0.01, fired)[1] == 1.0
    assert look(61.0, 60.0)[1] == 1.0
    assert look(125.4, 120.0)[0] == "2:05"


def test_a_shown_timer_fades_in_counts_on_smoothly_and_fades_out():
    hud = _hud()
    fade = hud.SCREEN_TIMER_FADE
    state = _ScreenTimerState((30.0, -1.0, "Day"))
    assert hud.screen_timer_shown(state, now=1.0) == (30.0, -1.0, "Day", 0.0)
    elapsed, _, _, alpha = hud.screen_timer_shown(state, now=1.05)
    assert elapsed == pytest.approx(30.05) and alpha == pytest.approx(0.05 / fade)
    for k in range(1, 60):
        hud.screen_timer_shown(state, now=1.05 + 0.05 * k)
    state.screen_timer = (34.0, -1.0, "Day")
    assert hud.screen_timer_shown(state, now=5.0) == (34.0, -1.0, "Day", 1.0)
    assert hud.screen_timer_shown(state, now=5.1)[0] == pytest.approx(34.1)
    # Hidden (by I/O, or it stopped): drawn as it last read, fading out.
    hidden = _ScreenTimerState(None)
    for k in range(1, 11):
        elapsed, _, text, alpha = hud.screen_timer_shown(hidden, now=5.1 + fade * 0.05 * k)
    assert (elapsed, text) == (34.0, "Day") and alpha == pytest.approx(0.5, abs=0.01)
    for k in range(1, 20):
        last = hud.screen_timer_shown(hidden, now=5.1 + fade / 2 + fade * 0.05 * k)
    assert last is None
    assert hud.screen_timer_shown(hidden, now=9.0) is None


def test_io_shows_and_hides_a_timer_on_screen():
    from editor.io_handlers import register_all_input_handlers
    from editor.things import LogicTimer
    handlers = {}
    class Manager:
        _input_handlers = handlers
        def register_input_handler(self, kind, name, fn):
            handlers[(kind, name)] = fn
    register_all_input_handlers(Manager())
    timer = LogicTimer(properties={'name': 't'})
    handlers[('logic_timer', 'showonscreen')](timer, None, None)
    assert timer.properties['show_on_screen'] is True
    handlers[('logic_timer', 'hideonscreen')](timer, None, None)
    assert timer.properties['show_on_screen'] is False
    handlers[('logic_timer', 'toggleonscreen')](timer, None, None)
    assert timer.properties['show_on_screen'] is True
    handlers[('logic_timer', 'setscreentext')](timer, 'Lights out', None)
    assert timer.properties['screen_text'] == 'Lights out'


def test_the_logic_timer_publishes_itself_only_when_shown_and_running():
    from engine.logic_timing import LogicTiming
    from editor.things import LogicTimer
    timer = LogicTimer(properties={'name': 't', 'id': 't1', 'interval': 2.0,
                                   'start_on': True, 'screen_text': 'Round 1'})
    logic = _LogicTimingHost(timer)
    timing = LogicTiming(logic)
    timing.init_logic_timers()
    timing.update_logic_timers(0.5)
    assert timing.screen_timer() is None                   # not shown on screen
    timer.properties['show_on_screen'] = True
    assert timing.screen_timer() == (0.5, -1.0, 'Round 1')
    for _ in range(4):
        timing.update_logic_timers(0.5)
    elapsed, fired, _ = timing.screen_timer()
    assert elapsed == pytest.approx(2.5) and fired == pytest.approx(2.0)
    timer.properties['timer_enabled'] = False
    assert timing.screen_timer() is None


def test_the_timer_names_the_lightings_current_stage():
    from types import SimpleNamespace
    from engine.view_hud import ViewHud
    assert ViewHud.cycle_stage(SimpleNamespace(label="Day")) == "Day"
    assert ViewHud.cycle_stage(SimpleNamespace(label="Golden hour -> Dusk 42%")) == "Golden hour"
    assert ViewHud.cycle_stage(None) == ""


def test_the_timers_line_is_typed_and_can_name_the_time_of_day():
    from types import SimpleNamespace
    from engine.view_hud import ViewHud
    text = ViewHud.screen_timer_text
    dusk = SimpleNamespace(label="Golden hour -> Dusk 42%")
    assert text("{time_of_day}", dusk) == "Golden hour"
    assert text("Time: {time_of_day}", SimpleNamespace(label="Day")) == "Time: Day"
    assert text("Round 1\nignored", None) == "Round 1"
    assert text("{time_of_day}", None) == ""
    assert text("", dusk) == ""
