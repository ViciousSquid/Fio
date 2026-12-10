"""change_journal.batched(): touches inside are journalled as one batch."""

from engine import change_journal as cj


class Thing:
    pass


class Subscriber:
    pass


def _journal(monkeypatch):
    journal = cj.ChangeJournal()
    monkeypatch.setattr(cj, 'JOURNAL', journal)
    sub = Subscriber()
    journal.subscribe(sub)
    return journal, sub


def test_touches_in_a_batch_arrive_together_with_their_flags_merged(monkeypatch):
    journal, sub = _journal(monkeypatch)
    a, b = Thing(), Thing()
    with cj.batched():
        cj.touch(a, cj.VISIBILITY)
        cj.touch(a)                      # STATE too
        cj.touch(b, cj.VISIBILITY)
        assert journal.drain(sub) == {}  # nothing until the scope ends
    assert journal.drain(sub) == {id(a): cj.VISIBILITY | cj.STATE,
                                  id(b): cj.VISIBILITY}


def test_one_record_many_per_set_of_flags(monkeypatch):
    journal, _sub = _journal(monkeypatch)
    calls = []
    real = journal.record_many
    monkeypatch.setattr(journal, 'record_many',
                        lambda objs, flags, **k: (calls.append((len(objs), flags)), real(objs, flags, **k)))
    monkeypatch.setattr(journal, 'record', lambda *a, **k: calls.append('record'))
    with cj.batched():
        for _ in range(100):
            cj.touch(Thing(), cj.VISIBILITY)
        cj.touch(Thing())
    assert sorted(calls) == sorted([(100, cj.VISIBILITY), (1, cj.STATE)])


def test_batches_nest_and_flush_once_at_the_outermost(monkeypatch):
    journal, sub = _journal(monkeypatch)
    a = Thing()
    with cj.batched():
        with cj.batched():
            cj.touch(a)
        assert journal.drain(sub) == {}
    assert journal.drain(sub) == {id(a): cj.STATE}


def test_outside_a_batch_a_touch_is_journalled_at_once(monkeypatch):
    journal, sub = _journal(monkeypatch)
    a = Thing()
    cj.touch(a)
    assert journal.drain(sub) == {id(a): cj.STATE}


def test_a_failure_inside_still_journals_what_was_touched(monkeypatch):
    journal, sub = _journal(monkeypatch)
    a = Thing()
    try:
        with cj.batched():
            cj.touch(a)
            raise RuntimeError
    except RuntimeError:
        pass
    assert journal.drain(sub) == {id(a): cj.STATE}
    cj.touch(a, cj.VISIBILITY)           # and the batch is closed
    assert journal.drain(sub) == {id(a): cj.VISIBILITY}
