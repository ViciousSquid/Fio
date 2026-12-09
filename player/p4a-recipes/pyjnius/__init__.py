"""pyjnius for the SDL2 player, never for p4a's ``genericndkbuild``.

The stock recipe depends on one of ``genericndkbuild``, ``sdl2`` or
``sdl3``. p4a's dependency solver can find two valid build orders -- one
with ``genericndkbuild`` beside ``sdl2`` -- and takes the first. That one
patches jnius to get its JNI environment from ``WebView_AndroidGetJNIEnv``,
which an SDL2 app does not have: on a real phone ``import jnius`` then
fails (``dlopen failed: cannot locate symbol "WebView_AndroidGetJNIEnv"``)
and the player quits as it starts. Pin it to SDL2, without that patch.

p4a loads this file as ``pythonforandroid.recipes.pyjnius`` -- the stock
recipe's own name -- so the stock one is loaded from its file under
another name, and its patches are given by full path.
"""
import importlib.util
from os.path import dirname, join

import pythonforandroid

STOCK_DIR = join(dirname(pythonforandroid.__file__), 'recipes', 'pyjnius')
_spec = importlib.util.spec_from_file_location('fio_stock_pyjnius_recipe',
                                               join(STOCK_DIR, '__init__.py'))
_stock = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(_stock)


def _sdl2_patches(patches):
    """The stock patches, by full path, without the genericndkbuild one."""
    kept = []
    for patch in patches:
        name, check = patch if isinstance(patch, (tuple, list)) else (patch, None)
        if 'genericndkbuild' in name:
            continue
        name = join(STOCK_DIR, name)
        kept.append((name, check) if check else name)
    return kept


class SDL2PyjniusRecipe(_stock.PyjniusRecipe):
    depends = ['sdl2', 'six']
    patches = _sdl2_patches(_stock.PyjniusRecipe.patches)


recipe = SDL2PyjniusRecipe()
