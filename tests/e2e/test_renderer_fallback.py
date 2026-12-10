"""Choosing a renderer in the bottom bar never breaks Fio.

A renderer added to engine/renderer later is listed in the bottom bar's
Renderer box (and Settings') and swapped in when chosen, like Classic and
HD_High. Whatever goes wrong with one -- it will not import, its constructor
raises or calls sys.exit, it breaks the contract, it fails while taking over,
or it cannot draw its first frames -- the view goes on drawing with a
renderer that works, and the box and ``[Renderer] renderer`` say which.

Frames are drawn by ``QtGameView.paintGL`` on a real OpenGL context.
"""

import sys
import textwrap

import pytest

pytest.importorskip("PyQt5")

from engine.renderer import registry                          # noqa: E402
from tests.e2e.test_renderer_hot_swap import _level, _magenta_fraction  # noqa: E402
from tests.helpers.renderers import FlatRenderer              # noqa: E402

pytestmark = [pytest.mark.gl, pytest.mark.integration]


class DrawsNothing(FlatRenderer):
    """Takes over, then fails every frame."""

    def render_scene(self, projection, view, camera_pos, primary_selection,
                     config, clear=True, brush_slots=None):
        raise RuntimeError("this renderer cannot draw")


class FailsToTakeOver(FlatRenderer):
    """Starts, then fails while the host loads the sprites through it."""

    def load_texture(self, texture_name, subfolder):
        raise RuntimeError("this renderer cannot load textures")


class CannotSayIfReady(FlatRenderer):
    @property
    def ready(self):
        raise RuntimeError("ready? who knows")


def _exits(config):
    sys.exit("a renderer tried to end Fio")


def _raises(config):
    raise RuntimeError("this renderer cannot start")


@pytest.fixture
def renderers(tmp_path, monkeypatch):
    """Renderers of every kind, and a package dropped beside the built-in
    ones: ``Tinted`` (works) and ``Shattered`` (does not import)."""
    import engine.renderer
    saved = (dict(registry._factories), dict(registry._labels), registry._discovered)
    FlatRenderer.created.clear()
    FlatRenderer.cleaned.clear()
    for name, factory in (("Flat", FlatRenderer), ("DrawsNothing", DrawsNothing),
                          ("FailsToTakeOver", FailsToTakeOver),
                          ("CannotSayIfReady", CannotSayIfReady),
                          ("Exits", _exits), ("Raises", _raises),
                          ("NotARenderer", lambda config: object())):
        registry.register_renderer(name, factory)
    tinted = tmp_path / "tinted_test_renderer"
    tinted.mkdir()
    (tinted / "__init__.py").write_text(textwrap.dedent('''
        RENDERER_NAME = "Tinted"
        RENDERER_FACTORY = "renderer:TintedRenderer"
        RENDERER_LABEL = "Tinted (a renderer added later)"
        '''))
    (tinted / "renderer.py").write_text(textwrap.dedent('''
        from tests.helpers.renderers import FlatRenderer

        class TintedRenderer(FlatRenderer):
            pass
        '''))
    shattered = tmp_path / "shattered_test_renderer"
    shattered.mkdir()
    (shattered / "__init__.py").write_text(
        'RENDERER_NAME = "Shattered"\nRENDERER_FACTORY = "renderer:Nope"\n')
    (shattered / "renderer.py").write_text("this is not python\n")
    monkeypatch.setattr(engine.renderer, "__path__",
                        list(engine.renderer.__path__) + [str(tmp_path)])
    assert registry.discover_renderers(str(tmp_path)) == ["Shattered", "Tinted"]
    yield
    # Qt paints the view itself too: a renderer that cannot draw also fails
    # those paints, and the excepthook keeps the last one (sys.last_exc),
    # whose frames hold the view.
    for name in ("last_exc", "last_type", "last_value", "last_traceback"):
        if hasattr(sys, name):
            setattr(sys, name, None)
    registry._factories.clear()
    registry._factories.update(saved[0])
    registry._labels.clear()
    registry._labels.update(saved[1])
    registry._discovered = saved[2]
    for name in [n for n in sys.modules if "_test_renderer" in n]:
        del sys.modules[name]


def _open(fio_session):
    session = fio_session(_level(), size=(160, 120))
    session.view.sysmon.set_active(False)
    return session


def _choose(session, name):
    """Choose *name* in the bottom bar's Renderer box, as a person does."""
    box = session.window.renderer_combobox
    box.refill()
    index = box.findData(name)
    assert index >= 0, f"{name} is not listed: " + ", ".join(
        box.itemData(i) for i in range(box.count()))
    box.setCurrentIndex(index)
    session.app.processEvents()


def _shown(session):
    return (session.window.renderer_combobox.currentData(),
            session.window.config.get("Renderer", "renderer"))


def _take_paint_errors(words):
    """The exceptions Qt's own paints of a broken renderer let escape (the
    excepthook reports them; Fio goes on): every one must be *words*', and
    they are expected, so they do not fail the test."""
    errors = sys.modules["conftest"]._QT_CALLBACK_ERRORS
    assert all(words in error for error in errors), errors
    errors.clear()


def _renderer_toasts():
    """``(level, text)`` of the toasts in the Debug Console's Renderer
    category, oldest first."""
    from editor.debug_console import _TOAST, _toast_parts, get_debug_logger
    return [_toast_parts(message)[0::2]
            for category, message in list(get_debug_logger()._buffer)
            if category == "Renderer" and str(message).startswith(_TOAST)]


def _draws(session):
    session.publish()
    return session.paint().std() > 4.0


def test_a_renderer_added_later_is_listed_and_swapped_in(fio_session, renderers):
    session = _open(fio_session)
    box = session.window.renderer_combobox
    box.refill()
    listed = [box.itemData(i) for i in range(box.count())]
    assert listed[:2] == ["Classic", "HD_High"]
    assert "Tinted" in listed and "Shattered" in listed

    _choose(session, "Tinted")
    assert session.view.renderer_mode == "Tinted"
    assert type(session.view.renderer).__name__ == "TintedRenderer"
    assert _renderer_toasts()[-1] == ("success", "Renderer: Tinted")
    assert _shown(session) == ("Tinted", "Tinted")
    session.publish()
    assert _magenta_fraction(session.paint()) > 0.5

    _choose(session, "Classic")
    assert session.view.renderer_mode == "Forward"
    assert _shown(session) == ("Classic", "Classic")
    assert _draws(session)


def test_settings_lists_it_with_its_label(fio_session, renderers):
    from editor.SettingsWindow import SettingsWindow
    session = _open(fio_session)
    window = SettingsWindow(session.window.config, session.window)
    try:
        combo = window.renderer_combo
        index = combo.findData("Tinted")
        assert index >= 0
        assert combo.itemText(index) == "Tinted (a renderer added later)"
    finally:
        window.close()
        window.deleteLater()


@pytest.mark.parametrize("name", [
    "Shattered", "Raises", "Exits", "NotARenderer", "FailsToTakeOver",
    "CannotSayIfReady"])
def test_one_that_cannot_start_leaves_the_current_one(fio_session, renderers, name):
    session = _open(fio_session)
    view = session.view
    current = view.renderer
    toasts = len(_renderer_toasts())
    _choose(session, name)
    assert view.renderer is current and view.renderer_mode == "Forward"
    # Said in the Debug Console: why, and what the setting is now.
    said = _renderer_toasts()[toasts:]
    assert [level for level, _ in said] == ["error", "warning"], said
    assert name in said[0][1] and "Classic" in said[0][1]
    # The box and the setting are put back to the renderer drawing.
    assert _shown(session) == ("Classic", "Classic")
    assert _draws(session)
    assert all(r in FlatRenderer.cleaned for r in FlatRenderer.created), (
        "a renderer refused after it was made must be cleaned up")


def test_one_that_cannot_draw_goes_back_to_the_renderer_before_it(fio_session, renderers):
    session = _open(fio_session)
    view = session.view
    _choose(session, "Tinted")
    assert _draws(session)
    _choose(session, "DrawsNothing")
    assert view.renderer_mode == "DrawsNothing"
    session.publish()
    for _ in range(view.RENDERER_FALLBACK_FAILURES):
        with pytest.raises(RuntimeError, match="cannot draw"):
            session.paint()
    session.app.processEvents()
    _take_paint_errors("cannot draw")
    assert view.renderer_mode == "Tinted"
    assert ("error", "The DrawsNothing renderer failed 3 frames in a row, so "
                     "falling back to Tinted.") in _renderer_toasts()
    assert _shown(session) == ("Tinted", "Tinted")
    session.publish()
    assert _magenta_fraction(session.paint()) > 0.5


def test_one_that_has_drawn_and_then_fails_goes_back_to_classic(fio_session, renderers,
                                                                 monkeypatch):
    session = _open(fio_session)
    view = session.view
    _choose(session, "Tinted")
    assert _draws(session)

    def broken(self, projection, view, camera_pos, primary_selection,
               config, clear=True, brush_slots=None):
        raise RuntimeError("it broke later")

    monkeypatch.setattr(type(view.renderer), "render_scene", broken)
    session.publish()
    for _ in range(view.RENDERER_FALLBACK_FAILURES):
        with pytest.raises(RuntimeError, match="broke later"):
            session.paint()
    session.app.processEvents()
    _take_paint_errors("broke later")
    assert ("error", "The Tinted renderer failed 3 frames in a row, so "
                     "falling back to Classic.") in _renderer_toasts()
    assert view.renderer_mode == "Forward"
    assert _shown(session) == ("Classic", "Classic")
    assert _draws(session)


def test_a_saved_renderer_that_cannot_start_is_replaced_at_startup(fio_session, renderers):
    from tests.helpers import settings_isolation
    import configparser
    path = settings_isolation._state['target']
    config = configparser.ConfigParser()
    config.read(path)
    if not config.has_section("Renderer"):
        config.add_section("Renderer")
    config.set("Renderer", "renderer", "Raises")
    config.set("Renderer", "lowpower_mode", "False")
    with open(path, "w") as handle:
        config.write(handle)
    session = _open(fio_session)
    session.app.processEvents()
    assert session.view.renderer_mode == "Forward"
    assert _shown(session) == ("Classic", "Classic")
    assert _draws(session)


def _f11(session):
    """Press F11 in the 3D view, as a person does."""
    from PyQt5.QtCore import QEvent, Qt
    from PyQt5.QtGui import QKeyEvent
    session.view.keyPressEvent(QKeyEvent(QEvent.KeyPress, Qt.Key_F11, Qt.NoModifier))
    session.app.processEvents()


def test_f11_round_renderers_that_cannot_start_never_breaks_fio(fio_session, renderers):
    """F11 goes on to the next renderer in the box; one that cannot start
    leaves the one drawing (box and setting with it), is said why, and is
    passed over by the presses after -- F11 is never stuck on it."""
    session = _open(fio_session)
    session.window.CYCLE_RENDERER_GAP = 0.0          # presses as fast as a test
    view = session.view
    box = session.window.renderer_combobox
    box.refill()
    names = [box.itemData(i) for i in range(box.count())]
    broken = {"Shattered", "Raises", "Exits", "NotARenderer", "FailsToTakeOver",
              "CannotSayIfReady"}
    assert broken <= set(names)
    toasts = len(_renderer_toasts())
    reached = []
    for _ in range(2 * len(names)):
        _f11(session)
        assert view.renderer is not None and view.renderer.ready
        drawing = __import__('engine.hd_graphics', fromlist=['x']).display_name(view.renderer_mode)
        assert _shown(session) == (drawing, drawing)
        reached.append(drawing)
    # Every renderer that can start was reached, none that cannot ...
    assert broken.isdisjoint(reached)
    assert {"Classic", "HD_High", "Flat", "Tinted"} <= set(reached)
    # ... and each that cannot was tried once and said so once.
    errors = [text for level, text in _renderer_toasts()[toasts:] if level == "error"]
    for name in broken:
        assert sum(name in text for text in errors) == 1, (name, errors)
    assert all(r in FlatRenderer.cleaned for r in FlatRenderer.created
               if type(r).__name__ != "TintedRenderer" and r is not view.renderer
               and type(r) is not FlatRenderer)
    _choose(session, "Classic")
    assert _draws(session)
    # DrawsNothing starts, so F11 reaches it: Qt's own paints of it fail
    # (expected) until it falls back.
    _take_paint_errors("cannot draw")


def test_f11_onto_one_that_cannot_draw_falls_back_and_then_passes_it_over(fio_session, renderers):
    session = _open(fio_session)
    session.window.CYCLE_RENDERER_GAP = 0.0
    view = session.view
    box = session.window.renderer_combobox
    box.refill()
    _choose(session, "CannotSayIfReady")          # refused: Classic stays
    names = [box.itemData(i) for i in range(box.count())]
    before = names[(names.index("DrawsNothing") - 1) % len(names)]
    _choose(session, before)
    _f11(session)
    assert view.renderer_mode == "DrawsNothing"
    session.publish()
    for _ in range(view.RENDERER_FALLBACK_FAILURES):
        with pytest.raises(RuntimeError, match="cannot draw"):
            session.paint()
    session.app.processEvents()
    _take_paint_errors("cannot draw")
    fell_to = _shown(session)[0]
    assert fell_to == before and _draws(session)
    _f11(session)
    assert view.renderer_mode != "DrawsNothing", "passed over once it has failed"
