"""A .fiopak tapped in another app opens in the player ("Open with").

The manifest's filter (player/fiopak_intent_filters.xml) hands the player a
VIEW intent; AndroidDocuments queues its document exactly as a picked one,
whether the tap launched the player or reached it while it ran. No device:
the Android modules are stand-ins.
"""
import sys
import types
from pathlib import Path

import pytest

VIEW = 'android.intent.action.VIEW'


class Intent:
    ACTION_VIEW = VIEW

    def __init__(self, action=None, data=None):
        self.action, self.data = action, data

    def getAction(self):
        return self.action

    def getData(self):
        return self.data


class Activity:
    def __init__(self, intent):
        self.intent = intent

    def getIntent(self):
        return self.intent

    def setIntent(self, intent):
        self.intent = intent


@pytest.fixture
def android(monkeypatch):
    bound = {}
    activity_module = types.SimpleNamespace(
        bind=lambda **kw: bound.update(kw),
        unbind=lambda **kw: [bound.pop(k) for k in kw])
    state = types.SimpleNamespace(activity=Activity(Intent()), bound=bound)
    classes = {'org.kivy.android.PythonActivity': types.SimpleNamespace(mActivity=None),
               'android.content.Intent': Intent}

    def autoclass(name):
        if name == 'org.kivy.android.PythonActivity':
            return types.SimpleNamespace(mActivity=state.activity)
        return classes[name]
    monkeypatch.setitem(sys.modules, 'android', types.SimpleNamespace(activity=activity_module))
    monkeypatch.setitem(sys.modules, 'jnius', types.SimpleNamespace(autoclass=autoclass))
    return state


def _queued(documents):
    out = []
    while not documents.events.empty():
        out.append(documents.events.get())
    return out


def test_a_tap_that_launches_the_player_opens_the_world_once(android):
    from player.platform.documents import AndroidDocuments
    android.activity.intent = Intent(VIEW, 'content://downloads/world.fiopak')
    documents = AndroidDocuments()
    assert _queued(documents) == [('open', 'content://downloads/world.fiopak')]
    # Taken: a recreated surface (a new AndroidDocuments read) opens nothing.
    assert android.activity.getIntent().getAction() is None
    assert _queued(AndroidDocuments()) == []


def test_a_tap_while_the_player_runs_opens_the_world(android):
    from player.platform.documents import AndroidDocuments
    documents = AndroidDocuments()
    assert _queued(documents) == []           # an ordinary launch opens nothing
    android.bound['on_new_intent'](Intent(VIEW, 'content://files/other.fiopak'))
    assert _queued(documents) == [('open', 'content://files/other.fiopak')]
    android.bound['on_new_intent'](Intent('android.intent.action.MAIN'))
    android.bound['on_new_intent'](Intent(VIEW, None))
    assert _queued(documents) == []
    documents.close()
    assert 'on_new_intent' not in android.bound


def test_the_manifest_offers_the_player_for_fiopak_files():
    import xml.etree.ElementTree as ET
    player = Path(__file__).resolve().parents[1]
    spec = (player / 'buildozer.spec').read_text()
    assert 'android.manifest.intent_filters = fiopak_intent_filters.xml' in spec
    assert 'android.manifest.launch_mode = singleTask' in spec
    xml = (player / 'fiopak_intent_filters.xml').read_text()
    root = ET.fromstring('<filters xmlns:android="http://schemas.android.com/apk/res/android">'
                         + xml + '</filters>')
    name = '{http://schemas.android.com/apk/res/android}name'
    filters = root.findall('intent-filter')
    assert filters and all(f.find('action').get(name) == VIEW for f in filters)
    assert any('.fiopak' in (d.get('{http://schemas.android.com/apk/res/android}pathPattern') or '')
               for f in filters for d in f.findall('data'))
