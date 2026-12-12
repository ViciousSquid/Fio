"""The player's frame on OpenGL ES (or desktop GL, in the harness).

Classic, the desktop's renderer, draws the world (:mod:`.classic_view`, with
:mod:`.classic_gles` on ES); :mod:`.renderer` adds adaptive resolution, the
HUD and pause menu, and the touch controls (:mod:`.overlay`).
"""

from .gles_context import (
    GLESContextError,
    compile_program,
    build_program_set,
)

__all__ = ["GLESContextError", "compile_program", "build_program_set"]
