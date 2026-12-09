"""The engine's terrain GL, with its programs compiled for this host's GL.

The engine publishes the terrain as an immutable ``TerrainFrame``
(``Terrain.advance`` then ``Terrain.publish``; ``engine/terrain_frame.py``)
and ``engine.renderer.core.terrain_gl.TerrainGL`` draws one: it owns the
programs, height and paint pages, index arrays and grass and block buffers.
The player draws through the same class. The one difference is how a program
is built: the desktop compiles GLSL 3.30 with the shared light block, the
player hands the same sources to its own compiler (GLSL ES 3.00 on a device,
desktop GLSL on a development host), without the light block it never fills.
"""
from __future__ import annotations

import engine.renderer.core.terrain_gl as _engine_terrain_gl
from engine import shaders
from engine.renderer.core.terrain_gl import TerrainGL


def fragment_for(vertex_name):
    """The fragment shader ``TerrainGL._compile_program`` pairs with
    *vertex_name*: the heightfield draws flat face outputs, the block mesh
    smooth ones. (player/tests/test_scene.py holds the two to each other.)"""
    return 'terrain_flat.frag' if vertex_name == 'terrain_indexed.vert' else 'terrain.frag'


class PlayerTerrainGL(TerrainGL):
    """``TerrainGL`` whose programs come from ``compiler(vertex, fragment)``."""

    def __init__(self, compiler):
        super().__init__()
        self._compiler = compiler

    def _compile_program(self, vertex_name):
        if vertex_name in self._failed_programs:
            return 0
        try:
            fragment = shaders.DEFAULT_SHADERS[fragment_for(vertex_name)]
            if fragment_for(vertex_name) == 'terrain_flat.frag':
                # The weld passes (engine.shaders.terrain_weld_source).
                fragment = shaders.terrain_weld_source(fragment)
            program = self._compiler(shaders.DEFAULT_SHADERS[vertex_name], fragment)
        except Exception as exc:
            print(f"ERROR: Exception during terrain shader compilation: {exc}")
            program = 0
        if not program:
            self._failed_programs.add(vertex_name)
            return 0
        return program

    def _init_grass_shader(self):
        # The engine method compiles and then looks up the grass uniforms;
        # only the compile differs here, so it runs unchanged with the
        # module's two compile calls routed to this host's compiler.
        module = _engine_terrain_gl
        saved = module.compileShader, module.compileProgram
        module.compileShader = lambda source, _kind: source
        module.compileProgram = (
            lambda vertex, fragment, validate=False: self._compiler(vertex, fragment))
        try:
            super()._init_grass_shader()
        finally:
            module.compileShader, module.compileProgram = saved

    def _ensure_skirt_program(self):
        # The strata-wall program, likewise: the engine method compiles and
        # looks up its uniforms; the compile goes to this host's compiler.
        # (Its own call into desktop glCreateProgram crashed a GLES context.)
        if self.skirt_program or 'skirt' in self._failed_programs:
            return self.skirt_program
        module = _engine_terrain_gl
        saved = module.compileShader, module.compileProgram
        module.compileShader = lambda source, _kind: source
        module.compileProgram = (
            lambda vertex, fragment, validate=False: self._compile_or_raise(vertex, fragment))
        try:
            return super()._ensure_skirt_program()
        finally:
            module.compileShader, module.compileProgram = saved

    def _fixed_light(self):
        # The player draws the terrain without the map's lights (it fills no
        # light block for it), so it keeps the terrain's own fixed sun and
        # sky: lit as brushes are, with no lights, it would be dark.
        return 1

    def _lit_source(self, source):
        # The player's own compiler takes the source as written: it fills
        # no shared light block.
        return source

    def _compile_or_raise(self, vertex, fragment):
        program = self._compiler(vertex, fragment)
        if not program:
            raise RuntimeError("terrain skirt program did not compile")
        return program
