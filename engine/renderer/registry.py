"""The renderer registry: name -> factory.

``"Forward"`` is Fio's built-in renderer. A plugin or developer adds another
with :func:`register_renderer`; the host creates the active one with
:func:`create_renderer`. A factory is any callable ``factory(config)`` that
returns an object satisfying :class:`engine.renderer.api.Renderer` -- usually
the renderer class itself. :func:`create_renderer` checks that it does,
whichever renderer it is: the built-in ones are held to the contract exactly
as a plugin's is.

Built-in entries are named by import path and resolved on first use, so
importing the registry (or the contract) needs no OpenGL.

A renderer added later is found by itself: any package beside ``forward`` and
``hd_high`` (``engine/renderer/<package>/``) whose ``__init__.py`` declares

    RENDERER_NAME = "MyRenderer"              # the name Fio lists it by
    RENDERER_FACTORY = "renderer:MyRenderer"  # module (in the package):callable
    RENDERER_LABEL = "MyRenderer (what it is)"  # optional, for Settings

is registered under that name (:func:`discover_renderers`). The declarations
are read as text, not run, so finding a renderer imports nothing of it: a
broken one is not touched until someone chooses it, and then fails only as
:func:`create_renderer` fails -- with an exception the host catches, the
current renderer left drawing.
"""

import ast
import importlib
import os


class RendererContractError(TypeError):
    """A renderer factory's object does not satisfy the renderer contract
    (engine.renderer.api.contract_violations): a member is missing or cannot
    be read, a method does not take the contract's arguments, an attribute
    holds a value of the wrong type, or it does not declare a contract
    version this Fio can run."""


class RendererInitError(RuntimeError):
    """A renderer could not be started: importing its factory or calling it
    raised (a missing library, a bug in its constructor -- a TypeError there
    included). The original exception is its ``__cause__``. Not a verdict
    on the contract."""

#: The renderer the host starts with: Fio's original forward renderer, the
#: one people call Classic.
DEFAULT_RENDERER = "Forward"

#: Other names a renderer answers to. "Classic" is what the forward renderer
#: has been called since there was a second one.
ALIASES = {"Classic": "Forward"}

_factories = {
    "Forward": "engine.renderer.forward:ForwardRenderer",
    # A separate renderer of its own package: physically based surfaces, a
    # sun and sky, HDR post-processing (engine/renderer/hd_high).
    "HD_High": "engine.renderer.hd_high:HDHighRenderer",
}


#: What Settings says of each renderer found by discovery (RENDERER_LABEL).
_labels = {}

#: Whether the renderer packages have been looked for.
_discovered = False

#: The packages here that are not renderers.
_NOT_RENDERERS = frozenset({"core"})


def _declarations(init_path):
    """The ``RENDERER_*`` string constants a package's ``__init__.py``
    assigns at module level, read without running it."""
    with open(init_path, encoding="utf-8") as handle:
        tree = ast.parse(handle.read(), filename=init_path)
    found = {}
    for node in tree.body:
        if isinstance(node, ast.Assign):
            targets, value = node.targets, node.value
        elif isinstance(node, ast.AnnAssign) and node.value is not None:
            targets, value = [node.target], node.value
        else:
            continue
        if not (isinstance(value, ast.Constant) and isinstance(value.value, str)):
            continue
        for target in targets:
            if isinstance(target, ast.Name) and target.id.startswith("RENDERER_"):
                found[target.id] = value.value
    return found


def _factory_path(package, spec):
    """``"engine.renderer.<package>[.<module>]:<attr>"`` from a package's
    ``RENDERER_FACTORY`` (``"module:attr"``, or ``"attr"`` of the package
    itself); None for one that is not of that form."""
    module, sep, attr = spec.strip().rpartition(":")
    if not sep:
        module, attr = "", spec.strip()
    parts = [part for part in module.split(".") if part] if module else []
    if not attr.isidentifier() or not all(part.isidentifier() for part in parts):
        return None
    return ".".join([__package__, package] + parts) + ":" + attr


def discover_renderers(directory=None, *, log=print):
    """Register every renderer package in *directory* (this package's own
    folder by default) that is not registered yet. Never raises: a package
    that cannot be read, or declares a name already taken or a factory
    that is not ``module:attr``, is skipped and logged (*log*). Returns the
    names registered."""
    global _discovered
    _discovered = True
    added = []
    try:
        directory = directory or os.path.dirname(os.path.abspath(__file__))
        packages = sorted(os.listdir(directory))
    except Exception as exc:
        log(f"[Renderers] could not look for renderers: {exc}")
        return added
    taken = {name.lower() for name in list(_factories) + list(ALIASES)}
    claimed = {factory.partition(":")[0] for factory in _factories.values()
               if isinstance(factory, str)}
    for package in packages:
        try:
            init_path = os.path.join(directory, package, "__init__.py")
            if (package in _NOT_RENDERERS or package.startswith((".", "_"))
                    or not package.isidentifier() or not os.path.isfile(init_path)):
                continue
            module_root = f"{__package__}.{package}"
            if any(path == module_root or path.startswith(module_root + ".")
                   for path in claimed):
                continue                    # a built-in renderer's package
            declared = _declarations(init_path)
            name = declared.get("RENDERER_NAME", "").strip()
            spec = declared.get("RENDERER_FACTORY", "")
            if not name and not spec:
                continue                    # not a renderer
            factory = _factory_path(package, spec) if spec else None
            if not name or factory is None:
                log(f"[Renderers] {package}: needs RENDERER_NAME and "
                    f"RENDERER_FACTORY = \"module:Class\"; skipped")
                continue
            if name.lower() in taken:
                log(f"[Renderers] {package}: the name {name!r} is taken; skipped")
                continue
            _factories[name] = factory
            label = declared.get("RENDERER_LABEL", "").strip()
            if label:
                _labels[name] = label
            taken.add(name.lower())
            added.append(name)
        except Exception as exc:
            log(f"[Renderers] {package}: could not be read "
                f"({type(exc).__name__}: {exc}); skipped")
    return added


def _ensure_discovered():
    if not _discovered:
        discover_renderers()


def renderer_label(name):
    """What a discovered renderer says it is (RENDERER_LABEL), or None."""
    _ensure_discovered()
    return _labels.get(canonical_name(name))


def renderer_aliases():
    """The renderers' other names, alias to registry key (a copy)."""
    return dict(ALIASES)


def canonical_name(name):
    """The registry key *name* stands for (an alias resolved; anything else
    as given)."""
    return ALIASES.get(name, name)


def register_renderer(name, factory):
    """Register *factory* under *name*, replacing any previous entry. Returns True."""
    _factories[str(name)] = factory
    return True


def available_renderers():
    """The registered renderer names: the built-in ones, then any found
    in this package's folder or registered by a plugin."""
    _ensure_discovered()
    return list(_factories)


def renderer_factory(name):
    """The factory registered under *name*, or None."""
    _ensure_discovered()
    name = canonical_name(name)
    factory = _factories.get(name)
    if isinstance(factory, str):
        module_name, _, attr = factory.partition(':')
        factory = getattr(importlib.import_module(module_name), attr)
        _factories[name] = factory
    return factory


def _retire(renderer):
    """Clean up a renderer the registry refused. Returns the exception its
    ``cleanup`` raised, or None."""
    try:
        renderer.cleanup()
    except Exception as exc:
        return exc
    return None


def create_renderer(name=DEFAULT_RENDERER, config=None):
    """Create the renderer registered under *name* (GL context current).

    What the factory returns is checked against the contract before the host
    paints with it (:func:`~engine.renderer.api.contract_violations`): every
    member of :class:`~engine.renderer.api.Renderer` is there and can be
    read, each method takes the arguments the contract declares, each
    attribute holds a value of its declared type, and it declares a
    ``contract_version`` this Fio can run. One refused is cleaned up first,
    so the GL objects it made do not outlive it.

    Raises KeyError for an unknown name; :class:`RendererInitError` when the
    factory cannot be imported or raises (SystemExit included); :class:`RendererContractError` for
    an object that does not satisfy the contract, naming every violation.
    """
    from .api import contract_violations
    _ensure_discovered()
    name = canonical_name(name)
    if name not in _factories:
        raise KeyError(f"no renderer registered as {name!r}")
    try:
        factory = renderer_factory(name)
        renderer = factory(config)
    except (Exception, SystemExit) as exc:
        # SystemExit too: a renderer that calls sys.exit() while it imports
        # or starts must not take Fio down with it.
        raise RendererInitError(
            f"renderer {name!r} failed to start: {type(exc).__name__}: {exc}") from exc
    try:
        violations = contract_violations(renderer)
    except Exception as exc:
        violations = [f"checking it raised {type(exc).__name__}: {exc}"]
    if violations:
        error = RendererContractError(
            f"renderer {name!r} does not satisfy the renderer contract: "
            + "; ".join(violations))
        failed = _retire(renderer)
        if failed is not None:
            error.add_note(
                f"its cleanup() raised {type(failed).__name__}: {failed}; "
                "GL objects it made may remain")
        raise error
    return renderer
