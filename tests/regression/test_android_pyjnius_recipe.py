"""The Android player's local pyjnius recipe (player/p4a-recipes/pyjnius):
jnius built for p4a's genericndkbuild needs WebView_AndroidGetJNIEnv,
which the SDL2 player does not have, and the app quits as it starts."""

from pathlib import Path

RECIPE = Path(__file__).resolve().parents[2] / 'player' / 'p4a-recipes' / 'pyjnius' / '__init__.py'


def test_the_player_pins_pyjnius_to_sdl2():
    text = RECIPE.read_text(encoding='utf-8')
    assert "depends = ['sdl2', 'six']" in text
    # The genericndkbuild JNI-getter patch is dropped; the rest are kept by
    # full path (p4a looks for a local recipe's patches beside it).
    assert "'genericndkbuild' in name" in text
    assert 'join(STOCK_DIR, name)' in text


def test_the_recipe_is_in_the_spec_local_recipes():
    spec = (RECIPE.parents[2] / 'buildozer.spec').read_text(encoding='utf-8')
    assert 'p4a.local_recipes = ./p4a-recipes' in spec
    assert 'pyjnius' in spec
