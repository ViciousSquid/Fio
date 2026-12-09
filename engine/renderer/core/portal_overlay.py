"""What is drawn over a portal's view after its scene: the renderer's
``portal_scene_overlay`` (the GUI screens,
engine.play_passes.GuiScreens.attach_portals), called by both renderers'
portal passes under the portal's stencil. A failing overlay is dropped,
never the portal."""


def draw(renderer, projection, view, eye):
    overlay = getattr(renderer, 'portal_scene_overlay', None)
    if overlay is None:
        return
    try:
        overlay(projection, view, eye)
    except Exception as exc:
        print(f'[Portal] scene overlay disabled: {exc}')
        renderer.portal_scene_overlay = None
    # The overlay binds its own shaders: the scene's cached one is stale.
    renderer._current_shader = None
