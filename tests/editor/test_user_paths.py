"""A read-only install (a translocated Fio.app) writes to the user folder."""
import pytest

pytestmark = pytest.mark.qt  # importing the editor package loads PyQt5

from editor import user_paths


@pytest.fixture
def user_dir(tmp_path, monkeypatch):
    target = tmp_path / 'user'
    monkeypatch.setattr(user_paths, 'user_data_dir', lambda: str(target))
    return target


@pytest.fixture
def read_only_install(tmp_path, monkeypatch):
    """An install folder that cannot be written, as a translocated Fio.app."""
    install = tmp_path / 'Fio.app'
    install.mkdir()
    (install / 'settings.ini').write_text('[Display]\nfont_size = 11\n')
    real = user_paths._can_write
    monkeypatch.setattr(
        user_paths, '_can_write',
        lambda path: False if str(path).startswith(str(install)) else real(path))
    return install


def test_a_writable_install_keeps_its_own_files(tmp_path, user_dir):
    assert user_paths.settings_path(str(tmp_path)) == str(tmp_path / 'settings.ini')
    assert user_paths.writable_dir(str(tmp_path), 'maps') == str(tmp_path / 'maps')
    assert not user_dir.exists()


def test_read_only_settings_move_to_the_user_folder_seeded(read_only_install, user_dir):
    path = user_paths.settings_path(str(read_only_install))
    assert path == str(user_dir / 'settings.ini')
    assert 'font_size = 11' in open(path).read()


def test_read_only_settings_seed_only_once(read_only_install, user_dir):
    first = user_paths.settings_path(str(read_only_install))
    with open(first, 'a') as handle:
        handle.write('[Editor]\nautosave_enabled = False\n')
    again = user_paths.settings_path(str(read_only_install))
    assert 'autosave_enabled = False' in open(again).read()


def test_read_only_autosaves_move_to_the_user_folder(read_only_install, user_dir):
    assert user_paths.writable_dir(str(read_only_install), 'maps') == str(user_dir / 'maps')


@pytest.fixture
def built(tmp_path, monkeypatch, user_dir):
    """A built Fio whose (writable) install folder an earlier build used."""
    install = tmp_path / 'Fio'
    (install / 'maps').mkdir(parents=True)
    (install / 'saves').mkdir()
    (install / 'settings.ini').write_text('[Display]\nfont_size = 13\n')
    (install / 'maps' / 'Shipped.json').write_text('{}')
    (install / 'maps' / 'Mine-1a2b3c4d_autosave.json').write_text('{"autosave": 1}')
    (install / 'saves' / 'quicksave.fiosave').write_text('save')
    monkeypatch.setattr(user_paths, 'is_frozen', lambda: True)
    return install


def test_a_built_fio_keeps_user_data_out_of_its_install_folder(built, user_dir):
    """Replacing the bundle (or unzipping a new build over it) threw away
    settings, autosaves and saves kept beside the executable, and writing
    inside a signed Fio.app broke its signature."""
    assert user_paths.settings_path(str(built)) == str(user_dir / 'settings.ini')
    assert user_paths.writable_dir(str(built), 'maps') == str(user_dir / 'maps')
    assert user_paths.writable_dir(str(built), 'saves') == str(user_dir / 'saves')
    assert user_paths.writable_dir(str(built), 'logs') == str(user_dir / 'logs')


def test_a_built_fio_brings_an_earlier_builds_data_across_once(built, user_dir):
    assert 'font_size = 13' in open(user_paths.settings_path(str(built))).read()
    maps = user_paths.writable_dir(str(built), 'maps')
    assert sorted(p.name for p in (user_dir / 'maps').iterdir()) == [
        'Mine-1a2b3c4d_autosave.json'], "the shipped maps stay in the install"
    user_paths.writable_dir(str(built), 'saves')
    assert (user_dir / 'saves' / 'quicksave.fiosave').read_text() == 'save'

    # Once: what the user does afterwards is not overwritten by the old files.
    (user_dir / 'saves' / 'quicksave.fiosave').write_text('newer')
    (built / 'maps' / 'Later_autosave.json').write_text('{}')
    user_paths.writable_dir(str(built), 'saves')
    assert user_paths.writable_dir(str(built), 'maps') == maps
    assert (user_dir / 'saves' / 'quicksave.fiosave').read_text() == 'newer'
    assert not (user_dir / 'maps' / 'Later_autosave.json').exists()


def test_inside_tells_the_install_folder_apart(tmp_path):
    assert user_paths.inside(str(tmp_path / 'a' / 'b.json'), str(tmp_path / 'a'))
    assert not user_paths.inside(str(tmp_path / 'ab' / 'b.json'), str(tmp_path / 'a'))


def test_a_built_fio_saves_a_shipped_map_as_a_copy(built, main_window, monkeypatch, tmp_path):
    import editor.main_window as mw
    monkeypatch.setattr(mw, 'is_frozen', lambda: True)
    monkeypatch.setattr(main_window, 'root_dir', str(built))
    mine = tmp_path / 'Documents' / 'Fio' / 'maps'
    monkeypatch.setattr(mw, 'user_maps_dir', lambda: str(mine))
    main_window.file_path = str(built / 'maps' / 'Shipped.json')
    asked = []

    def ask(minified):
        asked.append(main_window._map_dialog_dir(saving=True))
        return str(mine / 'Shipped copy.json'), False

    monkeypatch.setattr(main_window, '_ask_save_path', ask)
    main_window.save_level()
    assert asked == [str(mine)]
    assert (built / 'maps' / 'Shipped.json').read_text() == '{}', "the install is not written"
    assert (mine / 'Shipped copy.json').is_file()
    assert main_window.file_path == str(mine / 'Shipped copy.json')
    asked.clear()
    main_window.save_level()                     # the user's own map: saved in place
    assert asked == []
