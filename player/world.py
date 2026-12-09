"""Qt-free host for Fio's authoritative simulation, shared by every player."""
from __future__ import annotations

import copy
import math
from pathlib import Path
from types import SimpleNamespace

import glm

from engine.entities import Thing, UnresolvedThing
from engine.level_validation import validate_level
from player.runtime.fiopak import PackageError
from engine.io_system import OutputConnection
from engine.items import ItemDefinitions
from engine.logic_thread import LogicThread
from engine.player import Player
from engine.player_starts import resolve_start_record
from engine.threaded_game_state import ThreadedGameState
from engine.items import ITEM_IDS
from .input.state import (ACTION_JUMP, ACTION_CROUCH, ACTION_SPRINT, ACTION_USE, ACTION_FIRE,
                          ACTION_WEAPON)


#: The blood decal images ship with the player (staged by
#: player.tools.stage_runtime); a played package brings its own placed ones.
BUNDLED_DECALS = Path(__file__).resolve().parent / 'runtime' / 'decals'
#: Where a development checkout keeps them, for the desktop harness.
PROJECT_DECALS = Path(__file__).resolve().parents[1] / 'assets' / 'textures' / 'decals'


def decal_source(package=None):
    """The decal images a world plays with (engine.decal_textures): the
    bundled blood images, and every image in the package's
    ``textures/decals`` folder, which wins a name both have -- and the
    package's fonts, which a sign's text is drawn in (engine.decal_text;
    the exporter packs the ones its decals name)."""
    from engine.decal_textures import IMAGE_SUFFIXES, DecalSource
    images, fonts = {}, {}
    folder = BUNDLED_DECALS if BUNDLED_DECALS.is_dir() else PROJECT_DECALS
    if folder.is_dir():
        for path in folder.glob('blood_*.png'):
            images[path.name] = path.read_bytes
    if package is not None:
        for name in package.namelist():
            head, _, base = name.rpartition('/')
            if base.lower().endswith(IMAGE_SUFFIXES) and (head == 'textures/decals'
                                                   or head.endswith('/textures/decals')):
                images[base] = (lambda member=name: package.read_asset(member))
            elif base.lower().endswith(('.ttf', '.otf')):
                folder, found, path = name.partition('fonts/')
                if found and (not folder or folder.endswith('/')):
                    fonts[path] = (lambda member=name: package.read_asset(member))
    return DecalSource(images, fonts)


class WorldState(SimpleNamespace):
    """The scene owner the shared engine and installed plugins read.

    Desktop plugins ask the editor state for the level they are playing
    (Deathmatch hands it to LAN clients). The player has no editor; the
    authored map it loaded is that level.
    """

    def __init__(self, level, **fields):
        super().__init__(**fields)
        self._level = level

    def get_level_data(self):
        return copy.deepcopy(self._level)

    # -- the frame projection's scene owner (engine.logic_render) ----------
    # Classic draws from the RenderTable / EntityTable the logic thread
    # projects each frame, and the projection asks its scene owner what
    # changed. The editor tracks edits; nothing edits a played world, and
    # what play changes reaches the projection through the change journal.
    # So a projection buffer is rebuilt once, when it is first built, and
    # is otherwise never told of a dirty row.

    def render_dirty_snapshot(self):
        return self.world_epoch, set()

    def render_dirty_since(self, epoch, through_epoch=None):
        limit = self.world_epoch if through_epoch is None else min(self.world_epoch, int(through_epoch))
        return limit, (None if epoch is None else set())

    def clear_render_dirty(self, snapshot=None):
        pass

    def edited_objects(self):
        return ()

    def ensure_entity_ids(self):
        """Stamp an id on any brush or Thing without one, as the editor
        state does; returns how many it stamped."""
        import uuid
        assigned = 0
        for brush in self.brushes:
            if 'id' not in brush:
                brush['id'] = str(uuid.uuid4())
                assigned += 1
        for thing in self.things:
            props = getattr(thing, 'properties', None)
            if isinstance(props, dict) and 'id' not in props:
                props['id'] = str(uuid.uuid4())
                assigned += 1
        return assigned


class PlayerWorld:
    STEP = 1 / 60

    def __init__(self, data, package=None, spawn=None):
        # A package is the player's only input, and nothing had checked it:
        # the checks the editor makes when it opens a map (a brush size of
        # 1e308 exhausts memory in the spatial grid; a pos that is a string
        # raises half-way into the world) are made here before any of it is
        # built.
        try:
            validate_level(data)
        except ValueError as exc:
            raise PackageError(f"This world cannot be loaded: {exc}") from exc
        self.data, self.package = data, package
        self.pending_level = None
        self._elapsed = 0.0
        self._closed = False
        definitions = ItemDefinitions()
        definitions.load(data.get('items'))
        # Before the logic side looks up a placed decal's image, so its
        # layers are the renderer's.
        from engine import decal_textures
        decal_textures.use_source(decal_source(package))
        # The map's visgroups travel with it: I/O can target a group by name
        # (engine.io_groups). Nothing is filtered from view in Play.
        from engine.view_filters import ViewFilters
        view_filters = ViewFilters()
        view_filters.load_level_data(data)
        self.state = WorldState(data, brushes=[], things=[], world_epoch=0,
                                item_definitions=definitions, view_filters=view_filters)
        self.game_state = ThreadedGameState()
        self.logic = LogicThread(self.game_state, self.state, threaded_ai=False)
        self.logic.package = package
        self.logic.request_level_change = self.request_level_change
        manager = self.logic.plugins
        required = set(data.get('required_plugins', []) or [])
        if package is not None:
            required.update(package.required_plugins)
        for name in required:
            plugin = manager.find_plugin(name) if manager else None
            if plugin is None:
                raise PackageError(f"This world requires an installed plugin: {name}")
            manager.set_enabled(plugin, True)
            config = data.get('plugin_config', {}).get(name)
            if isinstance(config, dict):
                plugin.config.update(config)
        if manager:
            manager.auto_enable_for_map(data)
        # A brush record is brought to the engine's in-memory layout as the
        # desktop does when it loads a map (EditorState._deserialize_brushes):
        # play state dropped, an angled face's material on its plane only, and
        # the planes in the brush's own frame. A package holds map version 4,
        # whose planes are in world space (brush_placement.export_world_level);
        # left as they were the engine reads them as local and every angled
        # brush is drawn, culled and collided displaced by its own position.
        from engine import brush_faces, brush_kinds, brush_placement, patch_geometry, tool_textures
        try:
            version = int(data.get('version') or 0)
        except (TypeError, ValueError):
            version = 0
        if version > brush_placement.MAP_VERSION:
            # As the desktop refuses it (EditorState.validate_level_data): a
            # newer layout read as this one plays wrong, silently.
            raise PackageError(
                "This world was made with a newer version of Fio (map format "
                f"{version}; this player reads up to {brush_placement.MAP_VERSION}). "
                "Update Fio Player to open it.")
        legacy_faces = version < brush_faces.CANONICAL_MAP_VERSION
        world_planes = version < brush_placement.MAP_VERSION
        for record in data.get('brushes', []):
            brush = dict(record)
            brush_placement.drop_play_state(brush)
            if 'geometry' in brush:
                if legacy_faces:
                    brush_faces.migrate_legacy(brush)
                else:
                    brush_faces.drop_tag_copies(brush)
                if world_planes:
                    brush_placement.localise_legacy(brush)
                else:
                    brush_placement.normalise_loaded(brush)
            # Old tool-texture names under tools/ (engine.tool_textures).
            tool_textures.migrate_brush(brush)
            # As the desktop mends a loaded brush (EditorState's load): a
            # curve's patch checked -- its size caps, point count and finite
            # numbers -- and kinds that exclude each other dropped. A package
            # is untrusted: a malformed curve otherwise raised in the render
            # table's seam pass on every frame, and an oversized one
            # tessellated to hundreds of megabytes.
            if 'patch' in brush:
                for problem in patch_geometry.sanitise(brush):
                    print(f"[Map] Warning: brush '{brush.get('name') or brush.get('id')}': {problem}")
            dropped = brush_kinds.sanitise(brush)
            if dropped:
                print(f"[Map] Warning: brush '{brush.get('name') or brush.get('id')}' cannot "
                      f"also be {', '.join(dropped)}: dropped")
            brush['_io_connections'] = [OutputConnection.from_dict(c) for c in brush.get('io_connections', [])]
            self.state.brushes.append(brush)
        # A map from before mass was kilograms (no engine.prop_entity
        # MASS_UNIT_KEY): its masses are brought to kilograms as they are read.
        from engine.prop_entity import legacy_record_in_kg, masses_are_kg
        legacy_mass = not masses_are_kg(data)
        for record in data.get('things', []):
            if legacy_mass:
                record = legacy_record_in_kg(record)
            thing = Thing.from_dict(record)
            # An entity type nothing here knows is kept by the editor as an
            # opaque record (so a save does not lose it), never as None: in a
            # player that is a world that would run with part of it missing.
            if thing is None or isinstance(thing, UnresolvedThing):
                raise PackageError(f"Unknown entity type: {record.get('type')}")
            thing._asset_source = package
            self.state.things.append(thing)
        self.brushes = self.state.brushes
        # The map's terrains (engine.terrain_set): ``terrain`` the first,
        # as when a map had one; collision asks all of them.
        from engine import terrain_set
        from engine.terrain import Terrain
        self.terrains = terrain_set.build_terrains(
            [r for r in terrain_set.level_terrains(data) if r.get('enabled', True)],
            Terrain)
        self.terrain = self.terrains[0] if self.terrains else None
        if self.terrains:
            self.logic.world_runtime.terrain = terrain_set.collision_terrain(self.terrains)
        start = resolve_start_record(data, spawn) or (None if spawn else {})
        if start is None:
            raise PackageError(f"PlayerStart not found: {spawn}")
        pos = start.get('pos', [0, 128, 0])
        authored_angle = float(start.get('properties', {}).get('angle', 0))
        # Same authored-angle conversion as desktop QtGameView.
        self.player = Player(pos[0], pos[2], math.radians(270 - authored_angle))
        self.player.pos = glm.vec3(*pos)
        self.logic.player_runtime.player = self.player
        self.logic.session_runtime.apply_play_mode(True)
        self.grid = self.logic.session_runtime.spatial_grid

    def request_level_change(self, target, spawn=''):
        self.pending_level = (target, spawn)

    def step(self, dt, inp, yaw, pitch):
        self.player.angle = math.radians(90 - yaw)
        self.player.pitch = math.radians(pitch)
        keys = set()
        for pressed, key in ((inp.move_y > .1, 0x57), (inp.move_y < -.1, 0x53),
                             (inp.move_x < -.1, 0x41), (inp.move_x > .1, 0x44),
                             (inp.is_down(ACTION_JUMP), 0x20),
                             (inp.is_down(ACTION_CROUCH), 0x43),
                             (inp.is_down(ACTION_SPRINT), 0x01000020)):
            if pressed:
                keys.add(key)
        self.game_state.set_keys(keys)
        self.game_state.set_movement_axes(-inp.move_x, inp.move_y)
        if inp.just_pressed(ACTION_WEAPON):
            slot = self.next_weapon_slot()
            if slot is not None:
                self.game_state.queue_weapon_slot(slot)
        if inp.just_pressed(ACTION_USE):
            self.game_state.set_use_key_pressed()
            complete = self.logic.interaction_runtime.level_complete_ui
            if complete and complete.get('target_map'):
                self.request_level_change(complete['target_map'], complete.get('destination_spawn', ''))
        self._elapsed = min(self._elapsed + max(0, dt), .15)
        while self._elapsed + 1e-9 >= self.STEP:
            if inp.is_down(ACTION_FIRE):
                self.game_state.queue_shot()
            self.logic._tick(self.STEP)
            # A single simulation owner prevents background threads from ticking
            # a paused mobile world or racing a streamed level transition.
            self.logic.monster_ai.update(self.STEP)
            self._elapsed -= self.STEP
        return [self.player.pos.x, self.player.pos.y + self.player.view_height, self.player.pos.z]

    def decal_frame(self):
        """The decals to draw now -- the level's placed ones and live blood --
        as the desktop's frame projection publishes them (LogicRender): the
        player builds its frame from the logic tables itself. Only the
        placed decals the change journal names are remade."""
        import time
        combat = self.logic.combat_runtime
        blood = getattr(combat, 'blood', None)
        if blood is None:
            return None
        blood.place(self.state.things, show_selection=False,
                    epoch=getattr(self.state, 'world_epoch', None))
        return blood.frame(time.perf_counter(), combat.BLOOD_LIFETIME, combat.BLOOD_FADE_TIME)

    def owned_weapons(self):
        """Weapon slots the player holds, in slot order (desktop keys 1-5)."""
        owned = self.logic.combat_runtime.weapons
        return [index + 1 for index, item in enumerate(ITEM_IDS) if item in owned]

    def next_weapon_slot(self):
        """The slot after the weapon in hand, wrapping; None with one weapon."""
        slots = self.owned_weapons()
        if len(slots) < 2:
            return None
        active = self.logic.combat_runtime.active_weapon
        current = ITEM_IDS.index(active) + 1 if active in ITEM_IDS else 0
        return next((slot for slot in slots if slot > current), slots[0])

    def camera(self):
        cinematic = self.logic.cutscene_runtime.state
        if cinematic and 'cam_pos' in cinematic:
            eye = glm.vec3(*cinematic['cam_pos'])
            yaw, pitch = cinematic.get('cam_angle', 0), cinematic.get('cam_pitch', 0)
            direction = glm.vec3(math.cos(yaw) * math.cos(pitch), math.sin(pitch), math.sin(yaw) * math.cos(pitch))
            return eye, direction, glm.vec3(0, 1, 0), cinematic.get('fov') or 90
        camera = self.logic.camera
        return camera._camera_for_mode(camera.is_overhead(), self.player.pos,
                                       self.player.angle, self.player.pitch, self.player.view_height)

    def render_map(self):
        return {'brushes': self.brushes, 'things': [{'type': t.properties.get('type'), 'pos': list(t.pos), 'properties': t.properties} for t in self.state.things]}

    def cutscene_images(self):
        """The cutscene images on screen now: ``(name, RGBA image, placement,
        size, opacity)`` each. An image is opened only through the assets rule
        (``engine.cutscene_images``), asked again before the file is read."""
        runtime = self.logic.cutscene_runtime
        visible = runtime.visible_images
        cutscene = id(runtime.state) if runtime.state is not None else None
        cache = getattr(self, '_cutscene_image_cache', None)
        if cache is None or cache[0] != cutscene:
            cache = self._cutscene_image_cache = (cutscene, {})
        if not visible:
            return ()
        import io
        from PIL import Image
        from engine.cutscene_images import cutscene_image_bytes
        images = cache[1]
        out = []
        for name, placement, size, opacity in visible:
            if name not in images:
                data = cutscene_image_bytes(name, runtime.image_root(), self.package)
                image = None
                if data is not None:
                    try:
                        with Image.open(io.BytesIO(data)) as source:
                            image = source.convert('RGBA')
                    except (OSError, ValueError, Image.DecompressionBombError):
                        image = None
                if image is None:
                    print(f'[Cutscene] Image not shown: {name}', flush=True)
                images[name] = image
            if images[name] is not None:
                out.append((name, images[name], placement, size, opacity))
        return tuple(out)

    @property
    def hud_state(self):
        import time
        combat = self.logic.combat_runtime
        held = combat.items.resolve(combat.active_weapon) if combat.active_weapon else None
        return dict(held=held, health=self.logic.player_runtime.player_health,
                    armor=self.logic.player_runtime.player_armor, ammo=combat.player_ammo,
                    ready=combat.shot_ready(time.perf_counter()),
                    flash=time.perf_counter()-combat._last_player_shot_time < .1,
                    cinematic=bool(self.logic.cutscene_runtime.state),
                    overhead=self.logic.camera.is_overhead(),
                    prompt=self.logic.interaction_runtime.current_hud_message)

    @property
    def hud(self):
        runtime = self.logic.player_runtime
        prompt = self.logic.interaction_runtime.current_hud_message
        if self.logic.interaction_runtime.level_complete_ui:
            prompt = 'Level complete — press Use to continue'
        if runtime.player_dead:
            prompt = 'You died — reopen this world to restart'
        return f'Health {runtime.player_health}   Armor {runtime.player_armor}   Ammo {self.logic.combat_runtime.player_ammo}\n{prompt}'

    def close(self):
        if not self._closed:
            self._closed = True
            self.logic.session_runtime.apply_play_mode(False)
