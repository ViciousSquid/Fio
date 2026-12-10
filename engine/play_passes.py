"""What a host draws after the renderer's scene in Play: no Qt.

The desktop's 3D view (``engine.view_debug_draw`` for QtGameView) and the
Android player both draw a frame the same way: the renderer's
``render_scene``, then these passes over it, through the renderer contract
(``draw_billboards``, ``draw_bullet_marks``, ``draw_player_glasses``) and
the GUI screens' own pass (``engine.gui_surface_gl``):

* the sprite textures the passes use (:func:`load_sprite_textures`);
* rockets and monster projectiles (:func:`draw_projectiles`);
* the "!" / "?" over alerted monsters (:func:`draw_alert_icons`);
* players as glasses billboards (:func:`draw_player_glasses`);
* the GUI screens on tools/gui faces (:class:`GuiScreens`).
"""

from __future__ import annotations

import math

#: A rocket's billboard (world units): small and hot, drawn additive.
ROCKET_SPRITE_SIZE = (18.0, 18.0)

#: Entity sprites by class (editor and debug views; some play passes fall
#: back to them).
THING_SPRITES = {
    'Light': 'light.png',
    'Monster': 'monster.png',
    'Prop': 'pickup.png',
    'Speaker': 'speaker.png',
    'LevelChanger': 'levelchanger.png',
    'LogicCommand': 'logic_command.png',
}
KEY_SPRITES = {'blue_key': 'bluekey.png', 'red_key': 'redkey.png',
               'yellow_key': 'yellowkey.png', 'green_key': 'greenkey.png'}


def sprite_files():
    """``(subfolder, file)`` under ``assets/`` of every sprite
    :func:`load_sprite_textures` loads (the Android player ships these)."""
    from engine.glasses import GLASSES_STYLES, GLASSES_SUBFOLDER
    from engine.monster_constants import ALERT_ICON_FILES
    files = [('sprites', name) for name in THING_SPRITES.values()]
    files += [(GLASSES_SUBFOLDER, name) for _style, _label, name in GLASSES_STYLES]
    files += [('sprites', name) for name in KEY_SPRITES.values()]
    files += [('sprites', 'projectile.png'), ('sprites', 'rocket.png')]
    files += [('sprites', name) for name in ALERT_ICON_FILES.values()]
    return files


def _gl():
    import OpenGL.GL as gl
    from engine.renderer.core import gl_state
    return gl, gl_state


def load_sprite_textures(load_texture):
    """The sprite table the passes and the renderer draw with: GL texture
    names by key, loaded with ``load_texture(name, subfolder)`` (the
    renderer's). A sprite that fails to load is left out."""
    from engine.glasses import GLASSES_STYLES, GLASSES_SUBFOLDER, glasses_sprite_key
    from engine.monster_constants import ALERT_ICON_FILES
    textures = {}

    def add(key, name, folder='sprites'):
        tex_id = load_texture(name, folder)
        if tex_id:
            textures[key] = tex_id

    for cls, name in THING_SPRITES.items():
        add(cls, name)
    # Every glasses style, so changing Appearance needs no reload.
    for style, _label, name in GLASSES_STYLES:
        add(glasses_sprite_key(style), name, GLASSES_SUBFOLDER)
    for key_name, name in KEY_SPRITES.items():
        add(f'key_{key_name}', name)
    add('projectile', 'projectile.png')
    # A rocket in flight (engine.items gun3): a hot glow, drawn additive.
    add('rocket', 'rocket.png')
    # The "!" / "?" over alerted monsters (engine.monster_alert).
    for icon, name in ALERT_ICON_FILES.items():
        add('alert_icon_%d' % icon, name)
    return textures


def projectile_sprite_texture(textures, load_texture, sprite):
    """The GL texture of a monster's Projectile Sprite (an assets path such
    as ``assets/sprites/monsters/fireball.png``), loaded once into
    *textures*; 0 when it cannot be."""
    key = 'projectile:' + sprite
    tex_id = textures.get(key)
    if tex_id is None:
        path = sprite.replace('\\', '/')
        if path.startswith('assets/'):
            path = path[len('assets/'):]
        folder, _sep, name = path.rpartition('/')
        tex_id = load_texture(name, folder) if name else 0
        textures[key] = tex_id or 0
    return tex_id


def draw_projectiles(renderer, textures, load_texture, projection, view,
                     projectiles, rockets=(), sprite_batches=()):
    """Rockets (additive), then projectiles: one instanced draw per texture,
    the default sprite's first, then each Projectile Sprite a monster set."""
    gl, gl_state = _gl()
    if len(rockets):
        tex_id = textures.get('rocket')
        if tex_id:
            gl_state.glEnable(gl.GL_BLEND)
            gl_state.glBlendFunc(gl.GL_SRC_ALPHA, gl.GL_ONE)
            renderer.draw_billboards(projection, view, rockets, ROCKET_SPRITE_SIZE, tex_id)
            gl_state.glDisable(gl.GL_BLEND)
    if not len(projectiles) and not sprite_batches:
        return
    default_tex = textures.get('projectile') or textures.get('Monster')
    draws = []
    if len(projectiles) and default_tex:
        draws.append((projectiles, default_tex))
    for sprite, positions in sprite_batches:
        if len(positions):
            draws.append((positions, projectile_sprite_texture(textures, load_texture, sprite)
                          or default_tex))
    draws = [(positions, tex) for positions, tex in draws if tex]
    if not draws:
        return
    from engine.monster_constants import MONSTER_PROJECTILE_SPRITE_SIZE
    gl_state.glEnable(gl.GL_BLEND)
    gl_state.glBlendFunc(gl.GL_SRC_ALPHA, gl.GL_ONE_MINUS_SRC_ALPHA)
    for positions, tex_id in draws:
        renderer.draw_billboards(projection, view, positions, MONSTER_PROJECTILE_SPRITE_SIZE, tex_id)
    gl_state.glDisable(gl.GL_BLEND)


def draw_alert_icons(renderer, textures, config, projection, view):
    """The "!" / "?" over alerted monsters' heads (engine.monster_alert):
    one instanced billboard draw per icon shown, of the flagged rows only;
    nothing at all while no monster is alerted. Returns how many were drawn."""
    gl, gl_state = _gl()
    table = config.get('entity_table')
    if table is None:
        return 0
    from engine.monster_alert import icon_batches
    batches = icon_batches(table, config.get('thing_hidden'), config.get('time', 0.0))
    if not batches:
        return 0
    from engine.monster_constants import ALERT_ICON_SIZE
    drawn = 0
    gl_state.glEnable(gl.GL_DEPTH_TEST)
    gl_state.glDepthFunc(gl.GL_LESS)
    gl_state.glDepthMask(gl.GL_FALSE)
    gl_state.glEnable(gl.GL_BLEND)
    gl_state.glBlendFunc(gl.GL_SRC_ALPHA, gl.GL_ONE_MINUS_SRC_ALPHA)
    try:
        for icon, positions in batches:
            tex_id = textures.get('alert_icon_%d' % icon)
            if tex_id:
                drawn += renderer.draw_billboards(projection, view, positions, ALERT_ICON_SIZE, tex_id)
    finally:
        gl_state.glDepthMask(gl.GL_TRUE)
        gl_state.glDisable(gl.GL_BLEND)
        gl_state.glDisable(gl.GL_DEPTH_TEST)
    return drawn


def draw_player_glasses(renderer, projection, view, positions, sprites):
    """Players as glasses billboards, one sprite key per position."""
    gl, gl_state = _gl()
    if not positions:
        return
    renderer.draw_player_glasses(projection, view, positions, width=40.0, height=18.0,
                                 sprites=sprites)
    # render_scene leaves depth testing disabled; restore that state after
    # this explicit post-scene billboard pass.
    gl_state.glDisable(gl.GL_DEPTH_TEST)


def gui_brushes(render_state):
    """The brushes carrying GUI layouts (engine.gui_surface), in row order:
    the published render table's ``gui_slots``. A map with no GUI has none,
    and this costs nothing more there."""
    table = getattr(render_state, 'render_table', None)
    slots = getattr(table, 'gui_slots', None)
    if slots is None or not len(slots):
        return ()
    refs = render_state.render_refs
    count = len(refs)
    return [refs[slot] for slot in slots.tolist() if slot < count]


def model_screens(things):
    """The Props among *things* showing a model with a GUI screen
    (engine.gui_models): a dict lookup for each thing once its model has
    been read."""
    if not things:
        return ()
    from engine import gui_models
    return gui_models.screen_things(things)


#: How near (world units) a GUI screen must be to show its GUI, in Play and
#: in the editor (settings.ini ``[Renderer] gui_draw_distance``). One further
#: away is a blank screen, sharing one picture with every other: a terminal's text is
#: too small to read from across the room, and a map of hundreds of
#: screens would otherwise bake and draw every one of them.
GUI_DRAW_DISTANCE = 1024.0


def far_plane(projection):
    """The far clip distance of a perspective *projection* (a glm mat4), or
    None for one that has none (orthographic, infinite) or is not a matrix.
    Screens past it are not drawn, so they need not be collected."""
    try:
        m22 = float(projection[2][2])
        m32 = float(projection[3][2])
        if float(projection[3][3]) != 0.0 or abs(m22 + 1.0) < 1e-12:
            return None
        far = m32 / (m22 + 1.0)
    except Exception:
        return None
    return far if math.isfinite(far) and far > 0.0 else None


class GuiScreens:
    """The GUI screens on tools/gui faces (engine.gui_surface_gl), drawn over
    the scene and depth-tested against it -- in the main view, and in each
    portal's view (:meth:`attach_portals`). Holds the screens' GL pass,
    made on the first frame that has a screen."""

    def __init__(self):
        self._renderer = None
        self._reported = False

    def draw(self, render_state, projection, view, eye, things, brushes=(), portal=False,
             play=True, near_distance=GUI_DRAW_DISTANCE):
        """Draw the screens *eye* sees: on brush faces, and on the screens
        of models (engine.gui_models) among *things*. *brushes*: the world's
        (the editor's named brushes a GUI may read); *portal*: this is a
        portal's view, drawn inside the frame's main one (its screens'
        pictures are kept for the main view's pass); *play*: a model screen
        with no GUI is drawn dark (in the editor it shows the GUI texture);
        *near_distance*: screens further than it from *eye* are blank, in
        Play and in the editor (None: every screen shows its GUI)."""
        if render_state is None:
            return
        gui = gui_brushes(render_state)
        models = model_screens(things)
        if not gui and not models:
            return
        try:
            from engine import gui_surface, gui_surface_gl
            if hasattr(eye, 'x'):
                eye = (float(eye.x), float(eye.y), float(eye.z))
            culled = []
            faces = gui_surface_gl.collect(gui, eye, models, dark=play,
                                           max_distance=far_plane(projection),
                                           culled=culled,
                                           near_distance=near_distance)
            if not faces:
                return
            if len(faces) > 1:
                # Nearest first: a frame's bake budget
                # (GuiSurfaceRenderer.BAKES_PER_DRAW) goes to what is closest.
                faces.sort(key=lambda f: (f.frame.origin[0] - eye[0]) ** 2
                           + (f.frame.origin[1] - eye[1]) ** 2
                           + (f.frame.origin[2] - eye[2]) ** 2)
            if self._renderer is None:
                self._renderer = gui_surface_gl.GuiSurfaceRenderer()
            self._renderer.draw(projection, view, faces,
                                gui_surface.store_lookup(things or (), brushes or ()),
                                getattr(render_state, 'gui_focus', None),
                                forget=not portal, keep=culled)
        except Exception as exc:
            if not self._reported:
                self._reported = True
                print(f'[GUI] drawing screens failed: {exc}')

    def attach_portals(self, renderer, render_state, things, brushes=(), play=True,
                       near_distance=GUI_DRAW_DISTANCE):
        """Have *renderer* draw the screens in every portal's view this frame
        (its ``portal_scene_overlay``, engine.renderer.api), so a screen seen
        through a portal is there, lit and animated, as it is face to face.
        A frame without screens hands it nothing."""
        if renderer is None:
            return
        if render_state is None or not (gui_brushes(render_state) or model_screens(things)):
            renderer.portal_scene_overlay = None
            return

        def overlay(projection, view, eye):
            self.draw(render_state, projection, view, eye, things, brushes, portal=True,
                      play=play, near_distance=near_distance)

        renderer.portal_scene_overlay = overlay

    def release(self):
        """Forget the GL pass: its context is gone (a lost surface on
        Android) and the next screen makes it again."""
        self._renderer = None
