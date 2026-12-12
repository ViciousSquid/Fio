"""The player's world, drawn by Classic: the desktop's renderer and host passes.

The desktop 3D view (``engine.qt_game_view``) draws a frame in Play as:
the logic thread's published frame (RenderTable, EntityTable, camera), the
renderer's ``render_scene`` with the frame input built from it, then the
host's passes over it (``engine.play_passes``). :class:`ClassicView` does
the same for the player, which ticks the logic itself: it publishes the
frame (``LogicThread.publish_frame_now``) just before drawing it.

On an OpenGL ES context :mod:`player.render.classic_gles` is installed
first, so Classic's shaders and its few desktop-only calls run on ES 3.2.
"""

from __future__ import annotations

import configparser
import os
import time


def settings(values=()):
    """Classic's settings: *values*, ``(key, value)`` pairs of its
    ``[Renderer]`` section (``player.render.quality``)."""
    config = configparser.ConfigParser()
    config['Renderer'] = dict(values)
    return config


def play_hidden(table, hidden):
    """*hidden* (the world's ``thing_hidden``) with the editor-only models
    hidden too: the player start's sign is editor artwork, which a played
    game neither ships (it is in ``assets/editor.fiopak``) nor shows."""
    if table is None or not table.count:
        return hidden
    import numpy as np
    from engine.entity_table import ENT_EDITOR_MODEL
    editor = (table.class_bits[:table.count] & ENT_EDITOR_MODEL) != 0
    if not editor.any():
        return hidden
    if hidden is None:
        merged = np.zeros(len(table.class_bits), dtype=bool)
    else:
        merged = np.array(hidden, dtype=bool, copy=True)
    merged[:table.count] |= editor[:len(merged)]
    return merged


class ClassicView:
    """Classic drawing one player world (``player.world.PlayerWorld``)."""

    def __init__(self, *, gles=True, renderer_settings=()):
        self.gles = gles
        self.renderer_settings = renderer_settings
        self.renderer = None
        self.sprite_textures = {}
        self._screens = None
        self._started = time.perf_counter()
        self._package_path = None

    # -- lifecycle ------------------------------------------------------------
    def on_gl_ready(self):
        """Make the renderer for the current context (again after a lost
        surface: the old context's GL names died with it, so the old
        renderer is dropped without deleting anything)."""
        if self.gles:
            from . import classic_gles
            classic_gles.install()
        from engine import play_passes
        from engine.renderer import create_renderer
        self.renderer = create_renderer('Forward', settings(self.renderer_settings))
        self.sprite_textures = play_passes.load_sprite_textures(self.renderer.load_texture)
        self.renderer.set_sprite_textures(self.sprite_textures)
        self._screens = play_passes.GuiScreens()

    def use_package(self, package):
        """Serve *package*'s assets to Classic, which loads textures and
        models by their project paths (engine.asset_archives)."""
        from engine import asset_archives
        inner = getattr(package, 'package', package)       # PluginAssetPackage
        path = getattr(inner, 'source', None)
        if not path or not os.path.isfile(path):
            path = None
        self._package_path = path
        asset_archives.set_package(path, inner.namelist() if path else ())

    def close(self):
        renderer, self.renderer = self.renderer, None
        if renderer is not None:
            renderer.cleanup()
        self._screens = None

    # -- the frame ------------------------------------------------------------
    def render(self, world, width, height, fov):
        """Publish *world*'s frame and draw it into the bound framebuffer
        (*width* x *height*)."""
        import glm
        import OpenGL.GL as gl
        from engine import play_passes
        from engine.constants import RENDER_MODE_LIT
        from engine.terrain_frame import frustum_planes

        renderer = self.renderer
        if renderer is None:
            return
        logic = world.logic
        logic.camera.set_frustum_fov(fov)
        logic.camera.set_frustum_aspect(width / max(1, height))
        logic.publish_frame_now()
        state = world.game_state.get_render_state()
        distance = logic.render_runtime.view_distance
        renderer.view_distance = distance

        view = state.camera_view_matrix
        eye = glm.vec3(state.player_pos)
        near = 0.1
        if logic.camera.is_overhead():
            height_above = float(logic.camera.effective_overhead_height()
                                 or logic.camera.overhead_height or 800.0)
            near = max(1.0, height_above * 0.1)
        projection = glm.perspective(glm.radians(fov), width / max(1, height), near,
                                     max(distance.far_plane, near + 1.0))

        config = self.frame_input(world, state, RENDER_MODE_LIT)
        terrains = [t for t in ((world.terrain,) if world.terrain else ())
                    + tuple(getattr(world, 'terrains', None) or ())[1:] if t.enabled]
        if terrains:
            planes = frustum_planes(projection * view)
            frames = []
            for terrain in terrains:
                terrain.advance(eye, planes)
                frames.append(terrain.publish())
            config['terrain'], config['terrains'] = frames[0], tuple(frames)

        background = distance.fog_color
        gl.glClearColor(background[0], background[1], background[2], 1.0)
        config['clear_colour'] = (background[0], background[1], background[2], 1.0)
        gl.glViewport(0, 0, width, height)
        self._screens.attach_portals(renderer, state, world.state.things,
                                     getattr(world.state, 'brushes', ()) or ())
        renderer.render_scene(projection, view, eye, None, config,
                              brush_slots=state.visible_brush_slots)

        # The host's passes over the scene, as the desktop draws them.
        self._screens.draw(state, projection, view, eye, world.state.things)
        if state.bullet_marks is not None and len(state.bullet_marks):
            renderer.draw_bullet_marks(projection, view, state.bullet_marks)
        if len(state.projectiles) or len(state.rockets) or state.projectile_sprite_batches:
            play_passes.draw_projectiles(
                renderer, self.sprite_textures, renderer.load_texture, projection, view,
                state.projectiles, rockets=state.rockets,
                sprite_batches=state.projectile_sprite_batches)
        play_passes.draw_alert_icons(renderer, self.sprite_textures, config, projection, view)
        if config['spectator_glasses_active']:
            play_passes.draw_player_glasses(renderer, projection, view,
                                            config['player_glasses_positions'],
                                            config['player_glasses_sprites'])

    def frame_input(self, world, state, render_mode):
        """The frame input (engine.renderer.api.FRAME_INPUT) for Play."""
        from engine.glasses import world_glasses
        (positions, sprites, spectator_positions, _spectator_sprites,
         spectator_active) = world_glasses(state, False, 'classic')
        focus = state.player_pos
        return {
            'render_table': state.render_table,
            'all_brush_slots': state.all_brush_slots,
            'entity_table': state.entity_table,
            'visible_thing_slots': state.visible_thing_slots,
            'thing_hidden': play_hidden(state.entity_table, state.thing_hidden),
            'hide_hidden_lights': False,
            'light_focus': (float(focus[0]), float(focus[1]), float(focus[2])),
            'light_fade_range': state.light_fade_range,
            'terrain': None,
            'terrains': (),
            'decals': state.decals,
            'primary_selection': None,
            'play_mode': True,
            'splitscreen_active': False,
            'render_mode': render_mode,
            'brush_display_mode': 'Textured',
            'show_triggers_as_solid': False,
            'tool_opacity': 1.0,
            'show_sprites_in_play_mode': False,
            'grid_visible': False,
            'time': time.perf_counter() - self._started,
            'hd_sky': None,
            'hd_preview': True,
            'clear_colour': None,
            'show_glasses': False,
            'spectator_glasses_active': spectator_active,
            'player_glasses_positions': positions,
            'player_glasses_sprites': sprites,
            'player_glasses_self_candidates': ((True,) * (len(positions) - len(spectator_positions))
                                               + (False,) * len(spectator_positions)),
        }
