//! `WriteLog::write_keys` (only the named keys are copied and compared) records, journals and restores exactly what the
//! general `begin` / mutate / `flush_one` path does.

use fio_diff::{load_world, workspace_root};
use fio_json::Value;
use fio_sim::writes::{StopPolicy, WriteLog};
use fio_world::{ObjectRef, World};

const KEYS: [&str; 4] = ["was_hidden", "hidden", "active", "note"];

/// Keys appended, a flag set.
fn put(m: &mut fio_json::Map) {
    if !m.contains_key("was_hidden") {
        let was = m.get("hidden").is_some_and(Value::truthy);
        m.insert("was_hidden", Value::Bool(was));
    }
    m.insert("hidden", Value::Bool(true));
    m.insert("active", Value::Bool(false));
    m.insert("note", Value::Int(3));
}

/// Keys removed, the flag put back.
fn take_back(m: &mut fio_json::Map) {
    if let Some(was) = m.remove("was_hidden") {
        m.insert("hidden", was);
    }
    m.remove("note");
    m.insert("active", Value::Bool(true));
}

fn objects(w: &World) -> Vec<ObjectRef> {
    let b = (0..w.brushes.len()).map(|r| ObjectRef::Brush(w.brushes.handle(r)));
    let t = (0..w.things.len()).map(|r| ObjectRef::Thing(w.things.handle(r)));
    b.chain(t).collect()
}

fn general(w: &mut World, log: &mut WriteLog, o: ObjectRef, f: fn(&mut fio_json::Map)) {
    log.begin(w, o, false);
    let rec = match o {
        ObjectRef::Brush(h) => w.brush_record_mut(h),
        ObjectRef::Thing(h) => w.thing_props_mut(h),
    };
    if let Some(rec) = rec {
        f(rec);
    }
    log.flush_one(w, o);
}

#[test]
fn keyed_writes_record_and_restore_as_whole_record_writes() {
    for (map, edit) in [
        ("MonsterTest", false),
        ("MonsterTest", true),
        ("conference_room", false),
    ] {
        let path = workspace_root().join(format!("../maps/{map}.json"));
        let authored = load_world(&path).unwrap().to_level();
        let (mut a, mut b) = (load_world(&path).unwrap(), load_world(&path).unwrap());
        let (mut la, mut lb) = (WriteLog::default(), WriteLog::default());
        let ca = a.subscribe_brushes(0xff);
        let cb = b.subscribe_brushes(0xff);
        let all = objects(&a);
        for &o in &all {
            la.write_keys(&mut a, o, &KEYS, false, put);
            general(&mut b, &mut lb, o, put);
        }
        for &o in all.iter().step_by(3) {
            la.write_keys(&mut a, o, &KEYS, false, take_back);
            general(&mut b, &mut lb, o, take_back);
        }
        // A write that changes nothing is not journalled on either path.
        la.write_keys(&mut a, all[0], &KEYS, false, |_| {});
        general(&mut b, &mut lb, all[0], |_| {});
        assert_eq!(a.to_level(), b.to_level(), "{map}: during Play");
        assert_eq!(
            a.drain_brushes(ca),
            b.drain_brushes(cb),
            "{map}: the journal"
        );
        // An editor change during Play survives Stop on both paths.
        let ObjectRef::Brush(edited) = all[1] else {
            panic!("brushes come first")
        };
        if edit {
            for w in [&mut a, &mut b] {
                let h = edited;
                w.brush_record_mut(h)
                    .unwrap()
                    .insert("hidden", Value::Bool(false));
                w.commit_brush(h, fio_world::journal::VISIBILITY);
            }
        }
        la.restore(&mut a, StopPolicy::RestoreAuthored);
        lb.restore(&mut b, StopPolicy::RestoreAuthored);
        let (sa, sb) = (a.to_level(), b.to_level());
        assert_eq!(sa, sb, "{map}: after Stop");
        if edit {
            assert_ne!(sa, authored, "{map}: the edit made during Play is kept");
            let r = a.brushes.row(edited).unwrap();
            assert_eq!(
                a.brushes.records[r].get("hidden"),
                Some(&Value::Bool(false))
            );
        } else {
            assert_eq!(sa, authored, "{map}: Stop gives the authored map back");
        }
    }
}
