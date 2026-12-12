"""Camera-local authoring over Big World's cell index.

The JSON map remains the authoring source. Only resident records become live
brushes/entities; leaving a region writes edits back before releasing objects.
No hidden/disabled gameplay flags are written into authored records.
"""

import copy
import uuid
from types import SimpleNamespace

from .cell import cell_of_point
from .config import config_from_properties
from .manager import BigWorldManager, DEFAULT_PERSISTENT_TYPES


_SCALARS = (str, int, float, bool, type(None))


def copy_record(value):
    """A deep copy of a JSON-shaped map record.

    Map records are plain dicts, lists and scalars, so a copier that only
    knows those is about 4x faster than ``copy.deepcopy`` (which pays for
    its memo and dispatch on every value); every snapshot, save and Play
    transition of a streamed world copies thousands of them. Anything else
    found inside still goes through ``copy.deepcopy``.
    """
    if isinstance(value, _SCALARS):
        return value
    if type(value) is dict:
        return {key: copy_record(item) for key, item in value.items()}
    if type(value) is list:
        return [copy_record(item) for item in value]
    if type(value) is tuple:
        return tuple(copy_record(item) for item in value)
    return copy.deepcopy(value)


def record_id(record, kind):
    return record.get('id') if kind == 'brushes' else record.get('properties', {}).get('id')


class EditorCellStream:
    def __init__(self, level, position, owned=False):
        """*owned*: *level*'s records are the caller's to give away (it has
        just parsed them and keeps no other use for them), so they become
        the stream's records as they are instead of being copied one by one
        -- undo, redo and leaving Play each parsed the whole world and then
        deep-copied all of it again."""
        self.position = list(position)
        self.records = {'brushes': {}, 'things': {}}
        self.resident = {'brushes': set(), 'things': set()}
        self.suspended = False
        self.whole_world = False
        self.epoch = -1
        seen = set()
        for kind in self.records:
            for original in level.get(kind, []):
                record = original if owned else copy_record(original)
                props = record if kind == 'brushes' else record.setdefault('properties', {})
                if kind == 'things':
                    props.setdefault('type', record.get('type', ''))
                identity = props.get('id')
                if not identity or identity in seen:
                    identity = str(uuid.uuid4())
                    props['id'] = identity
                seen.add(identity)
                self.records[kind][identity] = record
        settings = next(r for r in self.records['things'].values()
                        if str(r.get('type', r['properties'].get('type', ''))).replace('_', '').lower()
                        == 'bigworldsettings')
        self.config = config_from_properties(settings['properties'])
        self.manager = BigWorldManager(
            activation_radius=self.config['activation_radius'],
            deactivation_radius=self.config['deactivation_radius'],
            persistent_types=DEFAULT_PERSISTENT_TYPES | {
                'playerstart', 'bigworldsettings'})
        self.reindex()

    @classmethod
    def for_level(cls, level, position=None, owned=False):
        settings = next((r for r in level.get('things', [])
                         if str(r.get('type', r.get('properties', {}).get('type', '')))
                         .replace('_', '').lower() == 'bigworldsettings'), None)
        if settings is None:
            return None
        config = config_from_properties(settings.get('properties', {}))
        if not config['enabled'] or not config['editor_streaming']:
            return None
        if position is None:
            from engine.player_starts import resolve_start_record
            start = resolve_start_record(level)
            position = start.get('pos', [0, 150, 400]) if start else [0, 150, 400]
        return cls(level, position, owned=owned)

    def reindex(self):
        self.order = {kind: {identity: i for i, identity in enumerate(records)}
                      for kind, records in self.records.items()}
        proxies = [SimpleNamespace(pos=r.get('pos', [0, 0, 0]), properties=r['properties'])
                   for r in self.records['things'].values()]
        self.manager.index_world(self.records['brushes'].values(), proxies)

    def local_data(self, position=None, pinned=()):
        if position is not None:
            self.position = list(position)
        self.manager.update(self.position, force=True)
        brush_ids = {b['id'] for b in self.manager.active_brushes()}
        thing_ids = {t.properties['id'] for t in (
            self.manager.active_things() + self.manager.active_lights()
            + self.manager.persistent_things)}
        brush_ids.update(pinned)
        thing_ids.update(pinned)
        thing_ids.update(identity for identity, record in self.records['things'].items()
                         if record.get('properties', {}).get('_cutscene_temporary'))
        # Preserve file order, including PlayerStart creation order.
        return {kind: [self.records[kind][identity] for identity in
                       sorted(ids & self.records[kind].keys(), key=self.order[kind].__getitem__)]
                for kind, ids in (('brushes', brush_ids), ('things', thing_ids))}

    def merge(self, brushes, things):
        """Commit resident edits/deletions, leaving unloaded records intact."""
        for kind, records in (('brushes', brushes), ('things', things)):
            current = {record_id(r, kind): r for r in records}
            for identity in self.resident[kind] - current.keys():
                self.records[kind].pop(identity, None)
            for identity, record in current.items():
                self.records[kind][identity] = copy_record(record)
            self.resident[kind] = set(current)

    def remember_resident(self, state):
        self.resident = {
            'brushes': {b['id'] for b in state.brushes},
            'things': {t.properties['id'] for t in state.things}}
        self.epoch = state.world_epoch

    def all_data(self):
        return {kind: list(records.values()) for kind, records in self.records.items()}

    def same_cell(self, position):
        return cell_of_point(position[0], position[2]) == cell_of_point(
            self.position[0], self.position[2])
