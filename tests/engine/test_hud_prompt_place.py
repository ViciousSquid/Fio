"""settings.ini [Display] prompt: where Play's key hint shows."""
import configparser

import pytest

pytest.importorskip("PyQt5", reason="the Play HUD lives in the Qt view")
pytestmark = pytest.mark.qt

from engine.view_hud import PLAY_MODE_KEYS, prompt_place


def _config(value=None):
    config = configparser.ConfigParser()
    config.add_section('Display')
    if value is not None:
        config.set('Display', 'prompt', value)
    return config


def test_the_hint_is_escape_and_f1():
    assert PLAY_MODE_KEYS == (('ESC', 'Pause'), ('F1', 'Fullscreen'))


def test_every_hint_key_has_its_keycap_picture():
    from engine.asset_archives import asset_exists
    from engine.view_hud import ViewHud
    for key, _word in PLAY_MODE_KEYS:
        assert asset_exists(ViewHud.KEY_IMAGE % key.lower()), key


def test_top_is_the_default_and_any_other_value_reads_as_it():
    assert prompt_place(_config()) == 'top'
    assert prompt_place(_config('sideways')) == 'top'
    assert prompt_place(configparser.ConfigParser()) == 'top'


def test_bottom_and_off_and_case():
    assert prompt_place(_config('bottom')) == 'bottom'
    assert prompt_place(_config(' Off ')) == 'off'
    assert prompt_place(_config('TOP')) == 'top'
