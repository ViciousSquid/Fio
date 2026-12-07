"""A renderer added to engine/renderer later is found by itself.

``discover_renderers`` reads each package's ``RENDERER_*`` declarations as
text: nothing of a renderer is imported until someone chooses it, so a broken
one cannot break the listing, and one that breaks when chosen fails the way
``create_renderer`` fails -- with an exception the host catches.
"""

import sys
import textwrap

import pytest

from engine import hd_graphics
from engine.renderer import registry


@pytest.fixture
def clean_registry():
    saved = (dict(registry._factories), dict(registry._labels), registry._discovered)
    yield
    registry._factories.clear()
    registry._factories.update(saved[0])
    registry._labels.clear()
    registry._labels.update(saved[1])
    registry._discovered = saved[2]


def _package(root, name, init, **modules):
    package = root / name
    package.mkdir()
    (package / "__init__.py").write_text(textwrap.dedent(init), encoding="utf-8")
    for module, source in modules.items():
        (package / f"{module}.py").write_text(textwrap.dedent(source), encoding="utf-8")
    return package


def test_the_built_in_folder_holds_just_classic_and_hd_high(clean_registry):
    registry._discovered = False
    assert registry.available_renderers() == ["Forward", "HD_High"]
    assert hd_graphics.renderer_names() == ["Classic", "HD_High"]


def test_a_declared_package_is_registered_without_importing_it(tmp_path, clean_registry):
    _package(tmp_path, "lumen", '''
        """A renderer of its own."""
        import this_module_does_not_exist   # never run by discovery
        RENDERER_NAME = "Lumen"
        RENDERER_FACTORY = "renderer:LumenRenderer"
        RENDERER_LABEL = "Lumen (global illumination)"
        ''')
    log = []
    assert registry.discover_renderers(str(tmp_path), log=log.append) == ["Lumen"]
    assert log == []
    assert registry._factories["Lumen"] == "engine.renderer.lumen.renderer:LumenRenderer"
    assert "engine.renderer.lumen" not in sys.modules
    assert registry.renderer_label("Lumen") == "Lumen (global illumination)"
    # Listed after the built-in ones, by the name it declares.
    assert hd_graphics.renderer_names() == ["Classic", "HD_High", "Lumen"]
    assert hd_graphics.renderer_label("Lumen") == "Lumen (global illumination)"
    assert hd_graphics.normalise_renderer("lumen") == "Lumen"
    assert hd_graphics.registry_name("Lumen") == "Lumen"


def test_a_factory_of_the_package_itself(tmp_path, clean_registry):
    _package(tmp_path, "plain", 'RENDERER_NAME = "Plain"\nRENDERER_FACTORY = "PlainRenderer"\n')
    registry.discover_renderers(str(tmp_path), log=lambda _: None)
    assert registry._factories["Plain"] == "engine.renderer.plain:PlainRenderer"
    # No label declared: Settings shows the name.
    assert hd_graphics.renderer_label("Plain") == "Plain"


def test_what_is_not_a_renderer_or_is_malformed_is_skipped(tmp_path, clean_registry):
    _package(tmp_path, "helpers", '"""Shared code, no declarations."""\n')
    _package(tmp_path, "core", 'RENDERER_NAME = "Core"\nRENDERER_FACTORY = "x:Y"\n')
    _package(tmp_path, "nameless", 'RENDERER_FACTORY = "renderer:R"\n')
    _package(tmp_path, "factoryless", 'RENDERER_NAME = "Factoryless"\n')
    _package(tmp_path, "badfactory", 'RENDERER_NAME = "Bad"\nRENDERER_FACTORY = "a-b:c d"\n')
    _package(tmp_path, "clash", 'RENDERER_NAME = "classic"\nRENDERER_FACTORY = "r:R"\n')
    _package(tmp_path, "broken", 'RENDERER_NAME = "Broken"\nRENDERER_FACTORY = (\n')
    _package(tmp_path, "computed", 'RENDERER_NAME = "Com" + "puted"\nRENDERER_FACTORY = "r:R"\n')
    (tmp_path / "loose_module.py").write_text('RENDERER_NAME = "Loose"\n')
    (tmp_path / "not_a_package").mkdir()
    log = []
    assert registry.discover_renderers(str(tmp_path), log=log.append) == []
    assert registry.available_renderers() == ["Forward", "HD_High"]
    said = "\n".join(log)
    for package in ("nameless", "factoryless", "badfactory", "clash", "broken", "computed"):
        assert package in said, said
    assert "helpers" not in said and "core" not in said


def test_two_packages_cannot_take_one_name(tmp_path, clean_registry):
    _package(tmp_path, "a_first", 'RENDERER_NAME = "Twin"\nRENDERER_FACTORY = "r:R"\n')
    _package(tmp_path, "b_second", 'RENDERER_NAME = "twin"\nRENDERER_FACTORY = "r:R"\n')
    log = []
    assert registry.discover_renderers(str(tmp_path), log=log.append) == ["Twin"]
    assert "b_second" in log[0]


def test_a_missing_folder_is_logged_not_raised(tmp_path, clean_registry):
    log = []
    assert registry.discover_renderers(str(tmp_path / "gone"), log=log.append) == []
    assert log


@pytest.mark.parametrize("init, module", [
    ('RENDERER_NAME = "Ghost"\nRENDERER_FACTORY = "renderer:Ghost"\n', None),
    ('RENDERER_NAME = "Ghost"\nRENDERER_FACTORY = "renderer:Ghost"\n',
     "raise ImportError('a library it needs is missing')\n"),
    ('RENDERER_NAME = "Ghost"\nRENDERER_FACTORY = "renderer:Ghost"\n',
     "def broken(:\n"),
    ('RENDERER_NAME = "Ghost"\nRENDERER_FACTORY = "renderer:Ghost"\n',
     "import sys\nsys.exit('a renderer must not end Fio')\n"),
    ('RENDERER_NAME = "Ghost"\nRENDERER_FACTORY = "renderer:Ghost"\n',
     "def Ghost(config):\n    raise SystemExit(3)\n"),
    ('RENDERER_NAME = "Ghost"\nRENDERER_FACTORY = "renderer:Missing"\n',
     "Ghost = None\n"),
])
def test_a_broken_renderer_fails_to_start_and_nothing_else(tmp_path, monkeypatch,
                                                            clean_registry, init, module):
    import engine.renderer
    modules = {"renderer": module} if module else {}
    _package(tmp_path, "ghost", init, **modules)
    monkeypatch.setattr(engine.renderer, "__path__",
                        list(engine.renderer.__path__) + [str(tmp_path)])
    try:
        registry.discover_renderers(str(tmp_path), log=lambda _: None)
        assert "Ghost" in registry.available_renderers()
        with pytest.raises(registry.RendererInitError):
            registry.create_renderer("Ghost", None)
    finally:
        for name in [n for n in sys.modules if n.startswith("engine.renderer.ghost")]:
            del sys.modules[name]


def test_a_contract_check_that_raises_is_a_refusal(monkeypatch, clean_registry):
    from engine.renderer import api
    from tests.helpers.renderers import conforming_renderer

    made = conforming_renderer()
    registry.register_renderer("Odd", lambda config: made)

    def explode(renderer):
        raise RuntimeError("the check itself broke")

    monkeypatch.setattr(api, "contract_violations", explode)
    with pytest.raises(registry.RendererContractError, match="the check itself broke"):
        registry.create_renderer("Odd", None)
    assert made.cleaned == 1


def test_a_plugin_renderer_is_listed_too(clean_registry):
    registry.register_renderer("FromAPlugin", lambda config: None)
    assert hd_graphics.renderer_names()[-1] == "FromAPlugin"
    assert hd_graphics.renderer_label("FromAPlugin") == "FromAPlugin"


def test_an_unreadable_registry_still_lists_the_built_in_ones(monkeypatch, clean_registry):
    import engine.renderer
    registry.register_renderer("Lumen", lambda config: None)
    assert hd_graphics.normalise_renderer("Lumen") == "Lumen"

    def broken():
        raise RuntimeError("no registry")
    monkeypatch.setattr(engine.renderer, "available_renderers", broken)
    assert hd_graphics.renderer_names() == ["Classic", "HD_High"]
    assert hd_graphics.normalise_renderer("Lumen") == "Classic"
