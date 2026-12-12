"""Look for every file a map and the engine name, once, when a map is loaded
and when Play starts.

Most files are asked for while the map loads, and their loaders report a miss
themselves (:func:`engine.missing_files.report_missing`). Some are asked for
only later -- the weapon-switch sound on the first switch, a monster's dead
frame when it dies, a level changer's map when it is reached -- so a miss
would show only then, if ever. :func:`scan_world` resolves every one of them
now, the way its loader will (the same lexical rules, the loose file before
the ``.fiopak`` archives, an audio archive that is authoritative for its
folder), and reports each missing one through the same list, saying who
wants it.

What is looked for:

* brush face textures (as the renderer preloads them);
* each entity's billboard sprites (the renderer's own candidate lists, a
  monster's every state and facing), model and the model's material library
  and textures, manual model texture, speaker sound, portal transit sound,
  decal image and font, effect animation, light cookie, panorama,
  level changer map and cutscene file (and the cutscene's images);
* every item of the world's item registry (:mod:`engine.items`): world and
  HUD sprite, muzzle flash, weapon sound;
* the engine's own fixed files: the gameplay sounds (every ``*_SOUND`` /
  ``*_SOUNDS`` constant of :mod:`engine.gameplay_sounds`,
  :mod:`engine.explosions` and :mod:`engine.monster_constants`), the sprites
  the 3D view loads at start-up, the HUD fonts, and anything a module named
  with :func:`engine.missing_files.register_engine_asset`.

GL- and Qt-free. One pass per call: each distinct file is looked up once.
"""
from __future__ import annotations

import os
import zipfile

from engine.missing_files import register_engine_asset, report_missing

_REPO_ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))

#: The sprites the 3D view loads at start-up (QtGameView.load_all_sprite_textures),
#: by the sprite key they are kept under; a recipe whose key is one of these
#: draws that texture and loads no file of its own.
PRELOADED_SPRITES = {
    'Light': 'light.png',
    'Monster': 'monster.png',
    'Prop': 'pickup.png',
    'Speaker': 'speaker.png',
    'LevelChanger': 'levelchanger.png',
    'LogicCommand': 'logic_command.png',
}
#: Other sprites it loads then, under ``assets/sprites``.
STARTUP_SPRITES = ('bluekey.png', 'redkey.png', 'yellowkey.png', 'greenkey.png',
                   'projectile.png', 'rocket.png')


def _register_fixed_assets():
    """The engine's fixed files that no constant of their own names."""
    for name in list(PRELOADED_SPRITES.values()) + list(STARTUP_SPRITES):
        register_engine_asset('assets/sprites/' + name, 'sprite', 'QtGameView start-up sprites')
    register_engine_asset('assets/textures/water_normal.png', 'texture', 'renderer water')
    register_engine_asset('assets/textures/effects/explosion.png', 'texture', 'renderer explosions')


_register_fixed_assets()


class _Scan:
    def __init__(self, package=None):
        self.package = package
        self.new = 0
        self._exists = {}
        self._archives = {}

    # -- lookups -------------------------------------------------------------

    def exists(self, path) -> bool:
        """Whether the asset at *path* is there, loose or archived (once a path)."""
        key = os.fspath(path)
        found = self._exists.get(key)
        if found is None:
            from engine.asset_archives import asset_exists
            try:
                found = bool(asset_exists(key))
            except (OSError, ValueError):
                found = False
            self._exists[key] = found
        return found

    def report(self, path, kind, wanted_by):
        if report_missing(path, kind, wanted_by):
            self.new += 1

    def _archive_names(self, path):
        names = self._archives.get(path)
        if names is None:
            try:
                with zipfile.ZipFile(path) as archive:
                    names = frozenset(archive.namelist())
            except (OSError, zipfile.BadZipFile):
                names = frozenset()
            self._archives[path] = names
        return names

    # -- kinds of file ---------------------------------------------------------

    def texture(self, name, subfolder, wanted_by, kind=None):
        """A file the renderer loads with ``load_texture(name, subfolder)``."""
        from engine.asset_paths import confined_path
        from engine.missing_files import texture_kind
        if not name or name in ('default.png', 'caulk') or str(name).startswith('data:'):
            return
        path = confined_path('assets', subfolder, name)
        if path is None:
            return                                  # refused, and said so by its loader
        if not self.exists(path):
            self.report(path, kind or texture_kind(subfolder), wanted_by)

    def sprite_recipe(self, candidates, wanted_by):
        """A billboard's candidate list, resolved as the renderer resolves it
        (RenderTablesMixin._resolve_sprite_recipe): a key the start-up
        sprites hold ends it; otherwise the first file it names is loaded,
        and a missing one draws the blank default."""
        for key, filename, subfolder, _cache in candidates or ():
            if key and key in PRELOADED_SPRITES:
                return
            if not filename:
                continue
            self.texture(filename, subfolder, wanted_by)
            return

    def sound(self, name, wanted_by, kind=None):
        """A sound the game plays by *name*, looked for as
        ``ViewAudio._lookup_sound_instance`` looks: an ``assets/sounds`` or
        ``assets/music`` archive, when there is one, is the only place
        looked in; otherwise the loose file, then the ``.fiopak`` packs."""
        from engine.missing_files import sound_report_path
        from engine.speaker_audio import is_music, resolve_speaker_sound, speaker_sound_path
        if not name:
            return
        text = str(name)
        root = os.getcwd()
        if '/' in text.replace('\\', '/'):
            rel = speaker_sound_path(text)
            if rel is None:
                return                              # refused: not a sound path
            folder = rel.split('/')[1]
            member = rel
            path = resolve_speaker_sound(rel, root)
        else:
            folder = 'sounds'
            member = 'assets/sounds/' + os.path.basename(text)
            path = os.path.join(root, 'assets', 'sounds', os.path.basename(text))
        archive = os.path.join(root, 'assets', f'{folder}.fiopak')
        if os.path.isfile(archive):
            found = member in self._archive_names(archive)
        else:
            found = bool(path) and self.exists(path)
        if not found:
            kind = kind or ('music' if is_music(member) else 'sound')
            self.report(sound_report_path(text), kind, wanted_by)

    def image(self, path, kind, wanted_by):
        """A file read by its project path as written (HUD sprites)."""
        if path and not self.exists(path):
            self.report(path, kind, wanted_by)

    def model(self, name, wanted_by):
        """A model, as the renderer's ``load_model`` finds it, then the
        material library and textures it names."""
        if not name:
            return
        text = str(name)
        # Resolved once per name: a map places the same few hundred models
        # thousands of times, and resolving one is a realpath and a lookup.
        # A missing one is still reported for every thing that wants it.
        resolved = self.__dict__.setdefault('_models', {})
        found = resolved.get(text)
        if found is None:
            found = resolved[text] = self._resolve_model(text)
        full, missing = found
        if missing:
            self.report(missing, 'model', wanted_by)
        elif full:
            self.model_companions(full, wanted_by)

    def _resolve_model(self, text):
        """``(path, None)`` of the model file *text* names, ``(None,
        missing path)`` when it is not there, or ``(None, None)`` for a name
        that resolves to nothing to report."""
        from engine.asset_paths import confined_path, project_asset_path
        normalised = os.path.normpath(text.replace('/', os.sep).replace('\\', os.sep))
        bare = None if os.path.isabs(normalised) else confined_path('assets', 'models', text)
        if bare and self.exists(bare):
            return bare, None
        full = project_asset_path(text)
        if full is None:
            return None, bare or None
        if not self.exists(full):
            return None, full
        return full, None

    def model_companions(self, path, wanted_by):
        """An OBJ's material library and its map_Kd/map_Ka textures, a glTF's
        external buffers, read lexically as their loaders read them."""
        suffix = os.path.splitext(path)[1].lower()
        if suffix not in ('.obj', '.gltf'):
            return                  # a GLB's buffers are inside it
        seen = self.__dict__.setdefault('_companions', set())
        if path in seen:
            return
        seen.add(path)
        from engine.asset_archives import asset_bytes
        from engine.asset_paths import companion_path
        try:
            data = asset_bytes(path)
        except OSError:
            data = None
        if not data:
            return
        who = f"model {path.replace(os.sep, '/')}"
        if suffix == '.gltf':
            from engine.package_assets import companion_assets
            for ref in companion_assets(path.replace(os.sep, '/'), data, errors=[]):
                if not self.exists(ref):
                    self.report(ref, 'model buffer', who)
            return
        text = data.decode('utf-8-sig', 'replace')
        if 'mtllib' not in text:
            return
        for line in text.splitlines():
            parts = line.strip().split()
            if not parts or parts[0] != 'mtllib' or len(parts) < 2:
                continue
            mtl = companion_path(path, ' '.join(parts[1:]))
            if mtl is None:
                continue
            mtl = os.path.normpath(mtl)
            if not self.exists(mtl):
                self.report(mtl, 'material library', who)
                continue
            self._mtl_textures(mtl, who)

    def _mtl_textures(self, mtl, wanted_by):
        from engine.asset_archives import asset_bytes
        from engine.obj_loader import OBJLoader
        try:
            data = asset_bytes(mtl)
        except OSError:
            return
        if not data:
            return
        mtl_dir = os.path.dirname(mtl)
        for line in data.decode('utf-8-sig', 'replace').splitlines():
            parts = line.split()
            if len(parts) > 1 and parts[0] in ('map_Kd', 'map_Ka'):
                name = OBJLoader._parse_texture_map(parts[1:])
                if name:
                    self.model_texture(name, {'mtl_dir': mtl_dir}, wanted_by)

    def model_texture(self, name, material, wanted_by, manual=False):
        """A model's texture, as ``_model_texture_id`` finds it: beside the
        material library, in assets/textures, assets/models, or as a project
        path; failing those, ``load_texture(name, 'textures')``."""
        resolved = resolve_model_texture_path(material, name, self.exists)
        if (resolved and self.exists(resolved)
                and (not manual or not resolved.startswith('assets'))):
            return
        self.texture(name, 'textures', wanted_by)

    # -- the world -------------------------------------------------------------

    def brushes(self, brushes):
        """Face textures, as ``QtGameView._preload_level_textures`` reads them;
        one requester per brush, naming its faces that use the texture."""
        for index, brush in enumerate(brushes or ()):
            get = getattr(brush, 'get', None)
            if get is None:
                continue
            faces = {}
            textures = get('textures', {}) or {}
            for face, name in (textures.items() if isinstance(textures, dict) else ()):
                if name and name != 'caulk.jpg' and isinstance(name, str):
                    faces.setdefault(name, []).append(str(face))
            geometry = get('geometry')
            if isinstance(geometry, dict):
                for plane in geometry.get('planes', []) or ():
                    name = plane.get('texture') if isinstance(plane, dict) else None
                    if name and name != 'caulk.jpg' and isinstance(name, str):
                        faces.setdefault(name, []).append('plane')
            if not faces:
                continue
            label = _brush_label(brush, index)
            for name, where in faces.items():
                shown = sorted(set(where), key=where.index)
                self.texture(name, 'textures', f"{label} ({', '.join(shown)})")

    def things(self, things):
        for thing in things or ():
            props = getattr(thing, 'properties', None)
            if not isinstance(props, dict):
                continue
            try:
                self.thing(thing, props)
            except Exception as exc:              # one odd entity is not the scan
                print(f"[Missing] scan skipped {_who(thing, props)}: {exc}")

    def thing(self, thing, props):
        from engine import entity_table
        who = _who(thing, props)
        monster = entity_table.Monster is not None and isinstance(thing, entity_table.Monster)
        if monster:
            for state in ({'dead': False, 'is_shooting': False},
                          {'dead': False, 'is_shooting': True}):
                frame = dict(props, **state)
                for rotation in (None,) + tuple(range(1, 9)):
                    self.sprite_recipe(
                        entity_table._monster_sprite_candidates(frame, rotation), who)
            self.sprite_recipe(entity_table._monster_sprite_candidates(
                dict(props, dead=True)), who)
        else:
            self.sprite_recipe(entity_table.sprite_candidates(thing), who)
        recipe = entity_table._model_recipe(thing)
        if recipe is not None:
            path, manual, _colour, _tint = recipe
            if not getattr(thing, 'editor_model_path', None):
                self.model(path, who)
            if manual:
                self.model_texture(manual, {'texture': manual}, who, manual=True)
        for key in ('sound_file', 'transit_sound'):
            if props.get(key):
                self.sound(props.get(key), who)
        if props.get('type') == 'decal':
            self.decal(props, who)
        if 'effect_type' in props:
            self.effect(props, who)
        self.cookie(props, who)
        follow = props.get('colour_from_texture')
        if isinstance(follow, str) and follow.strip():
            # A light lit in a texture's colours (engine.texture_light).
            self.texture(follow.strip(), 'textures', who)
        sky = props.get('sky_image')
        if isinstance(sky, str) and sky.strip():
            self.panorama(sky.strip(), who)
        if props.get('sky_cycle'):
            # The panoramas of a sky cycle's keyframes (engine.sky_cycle).
            from engine.sky_cycle import parse
            cycle = parse(props.get('sky_cycle'))
            for keyframe in (cycle.keyframes if cycle is not None else ()):
                if keyframe.sky_image:
                    self.panorama(keyframe.sky_image, who)
        if props.get('target_map') and type(thing).__name__ == 'LevelChanger':
            self.level_map(thing, props.get('target_map'), who)
        if props.get('cutscene_file'):
            self.cutscene(props.get('cutscene_file'), who)

    def decal(self, props, who):
        from engine import decal_text, decal_textures
        name = str(props.get('texture') or '')
        if name:
            base = os.path.basename(name.replace('\\', '/'))
            if decal_textures.layer_of(base, decal_textures.images()[1]) < 0:
                self.report(os.path.join(decal_textures.DECAL_FOLDER, base), 'decal image', who)
        if decal_text.entry(props) is not None:
            path = os.path.join(decal_text.FONT_FOLDER,
                                *decal_text.font_file(props.get('font')).split('/'))
            if decal_textures.current_source() is None and not self.exists(path):
                self.report(path, 'font', who)

    def effect(self, props, who):
        from engine.effect_entity import (EFFECT_CUSTOM, EFFECT_FIRE, EFFECT_FIRE_TEXTURES,
                                          EFFECT_ORB, EFFECT_ORB_TEXTURES)
        from engine.asset_paths import project_asset_path
        kind = str(props.get('effect_type', EFFECT_FIRE))
        if kind in (EFFECT_FIRE, EFFECT_ORB):
            key, options = (('fire_texture', EFFECT_FIRE_TEXTURES) if kind == EFFECT_FIRE
                            else ('orb_texture', EFFECT_ORB_TEXTURES))
            value = str(props.get(key, options[0])).replace('\\', '/')
            path = value if value in options else options[0]
            if not self.exists(path):
                self.report(path, 'effect texture', who)
        elif kind == EFFECT_CUSTOM:
            value = str(props.get('custom_gif', '') or '').strip().replace('\\', '/')
            safe = project_asset_path(value) if value else None
            if safe is not None and not self.exists(os.path.join(os.getcwd(), safe)):
                self.report(safe, 'effect texture', who)

    def cookie(self, props, who):
        from engine.light_cookies import IMAGE_SUFFIXES, _truthy
        from engine.asset_paths import project_asset_path
        if not _truthy(props.get('cookie_enabled', False)):
            return
        path = str(props.get('cookie_texture', '') or '').strip().replace('\\', '/')
        if not path or not path.lower().endswith(IMAGE_SUFFIXES):
            return
        safe = project_asset_path(path)
        if safe is not None and not self.exists(safe):
            self.report(safe, 'light cookie', who)

    def panorama(self, path, who):
        """The sky panorama, looked for as the renderer looks: as given, then
        under the project folder. A UNC or URL path is never probed."""
        normal = path.replace('\\', '/')
        if normal[:2] == '//' or '://' in normal:
            return
        if self.exists(path) or self.exists(os.path.join(_REPO_ROOT, path)):
            return
        self.report(path, 'sky image', who)

    def level_map(self, thing, target, who):
        map_path = thing.map_path(target)
        if map_path is None:
            return                                  # refused (said at change time)
        if self.package is not None:
            try:
                if self.package.member(map_path) is not None:
                    return
            except Exception:
                pass
        if not os.path.isfile(os.path.join(os.getcwd(), map_path)):
            self.report(map_path, 'map', who)

    def cutscene(self, filename, who):
        import json
        raw = str(filename or '').strip().replace('\\', '/')
        if not raw:
            return
        if self.package is not None:
            try:
                member = self.package.member(raw)
            except Exception:
                member = None
            if member is not None and member.startswith('cutscenes/'):
                return
        root = os.path.realpath(os.path.join(os.getcwd(), 'cutscenes'))
        candidate = os.path.realpath(os.path.join(os.getcwd(), raw))
        try:
            inside = os.path.commonpath((root, candidate)) == root
        except ValueError:
            inside = False
        if not inside:
            return                                  # refused, not missing
        if not os.path.isfile(candidate):
            self.report(raw, 'cutscene', who)
            return
        try:
            with open(candidate, 'r', encoding='utf-8') as handle:
                data = json.load(handle)
        except (OSError, ValueError):
            return
        events = data.get('events') if isinstance(data, dict) else None
        for event in events if isinstance(events, list) else ():
            if isinstance(event, dict) and event.get('type') == 'image':
                image = str(event.get('image') or '').strip().replace('\\', '/')
                if image.startswith('assets/') and not self.exists(image):
                    self.report(image, 'cutscene image', f"cutscene {raw}")

    def items(self, registry):
        """Every item of the world's registry (engine.items)."""
        for item in registry or ():
            who = f"item {item.id} ({item.name})"
            self.image(item.world_sprite, 'sprite', who)
            self.image(item.hud_sprite, 'HUD sprite', who)
            weapon = item.weapon
            if weapon is not None:
                if weapon.muzzle_flash:
                    self.image(weapon.muzzle_flash, 'HUD sprite', who + ' muzzle flash')
                if weapon.sound:
                    self.sound(weapon.sound, who + ' weapon sound')

    def engine(self):
        """The engine's own fixed files."""
        for owner, name in engine_sound_constants():
            self.sound(name, f"engine sound {owner}")
        from engine.missing_files import engine_assets
        for path, (kind, owner) in sorted(engine_assets().items()):
            who = f"engine {owner}" if owner else 'engine'
            if kind in ('sound', 'music'):
                self.sound(path, who, kind)
            else:
                self.image(path, kind, who)
        self.hud_fonts()

    def hud_fonts(self):
        try:
            from engine.view_hud import _HUD_FONT_FILES
        except ImportError:                     # no Qt: no HUD to draw
            return
        for filename in _HUD_FONT_FILES.values():
            self.image(os.path.join('assets', 'fonts', filename), 'font', 'engine HUD fonts')

    def terrain(self, terrain_data):
        from engine.terrain_style import TERRAIN_TEXTURE_FILES
        if terrain_data:
            for name in TERRAIN_TEXTURE_FILES:
                self.texture(name, 'textures/terrain', 'terrain')


def resolve_model_texture_path(material, texture_name, exists):
    """``ResourcesMixin._resolve_model_texture_path`` with *exists* for
    ``asset_exists``: beside the material library, assets/textures,
    assets/models, then the project path as written (which need not exist)."""
    from engine.asset_paths import companion_path, confined_path, project_asset_path
    if not texture_name:
        return None
    texture_name = str(texture_name).strip().strip('"')
    mtl_dir = material.get('mtl_dir', '')
    if mtl_dir:
        resolved = companion_path(os.path.join(str(mtl_dir), '_'), texture_name)
        if resolved and exists(resolved):
            return os.path.normpath(resolved)
    for folder in ('textures', 'models'):
        resolved = confined_path('assets', folder, texture_name)
        if resolved and exists(resolved):
            return os.path.normpath(resolved)
    resolved = project_asset_path(texture_name)
    return os.path.normpath(resolved) if resolved else None


_SOUND_MODULES = ('engine.gameplay_sounds', 'engine.explosions', 'engine.monster_constants')


def engine_sound_constants():
    """``[(constant name, sound name)]`` of every ``*_SOUND`` / ``*_SOUNDS``
    constant of the modules that name the engine's own sounds, so a sound
    added there is checked without being listed here."""
    import importlib
    found = []
    for module_name in _SOUND_MODULES:
        try:
            module = importlib.import_module(module_name)
        except Exception:
            continue
        for attr in sorted(vars(module)):
            if not attr.isupper() or not attr.endswith(('_SOUND', '_SOUNDS', '_SOUND_DEFAULT')):
                continue
            value = getattr(module, attr)
            if isinstance(value, dict):
                values = value.values()
            elif isinstance(value, (tuple, list, frozenset, set)):
                values = value
            else:
                values = (value,)
            for name in values:
                if isinstance(name, str) and name.lower().endswith(('.wav', '.ogg', '.mp3')):
                    found.append((attr, name))
    return found


def _brush_label(brush, index):
    """``brush <name>``, or its id (a UUID shortened to its first part)."""
    name = brush.get('name')
    if name:
        return f"brush {name}"
    ident = str(brush.get('id') or index)
    return f"brush {ident.split('-')[0] if len(ident) == 36 else ident}"


def _who(thing, props):
    name = props.get('name') or getattr(thing, 'name', None)
    kind = props.get('type') or type(thing).__name__
    return f"{kind} '{name}'" if name else str(kind)


def scan_world(state, *, package=None, engine=True) -> int:
    """Report every missing file of the open world (*state*: the editor's
    :class:`EditorState`, or anything with ``brushes``, ``things`` and
    optionally ``item_definitions`` and ``terrain_data``) and, unless
    *engine* is false, of the engine itself. *package* is a played game
    package (its maps and cutscenes count). Returns how many were newly
    reported."""
    scan = _Scan(package)
    scan.brushes(getattr(state, 'brushes', ()))
    scan.things(getattr(state, 'things', ()))
    definitions = getattr(state, 'item_definitions', None)
    if definitions is not None:
        scan.items(definitions.registry())
    else:
        from engine.items import DEFAULT_REGISTRY
        scan.items(DEFAULT_REGISTRY)
    for terrain_data in (getattr(state, 'terrains_data', None)
                         or [getattr(state, 'terrain_data', None)]):
        scan.terrain(terrain_data)
    if engine:
        scan.engine()
    return scan.new
