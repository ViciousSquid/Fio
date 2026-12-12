"""The gl tier skips itself on Apple's software OpenGL renderer.

GitHub's hosted Macs have no GPU, so macOS draws with "Apple Software
Renderer", which segfaults inside its own rasteriser (GLRendererFloat) on
draws a real Apple GPU runs (tests/renderer/test_clip_pass_gl.py, twice).
The tier runs on the self-hosted Mac's GPU and on Mesa instead.
"""

from conftest import APPLE_SOFTWARE_REASON, is_apple_software_renderer


def test_apples_software_renderer_is_recognised():
    assert is_apple_software_renderer("Apple Software Renderer")
    assert is_apple_software_renderer("apple software renderer")


def test_real_gpus_and_mesa_are_not():
    for renderer in ("Apple M5", "Apple M1 (Virtual)", "AMD Radeon Pro 5500M OpenGL Engine",
                     "llvmpipe (LLVM 19.1.7, 256 bits)", "Mesa Intel(R) UHD Graphics 620",
                     "", None):
        assert not is_apple_software_renderer(renderer), renderer


def test_the_skip_says_why():
    reason = APPLE_SOFTWARE_REASON % "Apple Software Renderer"
    assert "Apple Software Renderer" in reason and "self-hosted" in reason
