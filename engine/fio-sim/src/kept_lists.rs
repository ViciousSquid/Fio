//! What play keeps so as not to look at every brush and thing of the map is
//! what looking at every one of them gives, whatever comes, goes and changes.

use fio_geometry::placement;
use fio_json::{Map, Value};
use fio_logic::manager::IoHost;
use fio_math::Vec3;
use fio_physics::grid::aabb_of;
use fio_physics::{classify, MoverRuntime};
use fio_world::{Handle, ObjectRef, World};

use crate::combat::{blocks_hitscan, intersect_ray_aabb, stops_shots};
use crate::explosions::effects::EffectStore;
use crate::index::EntityIndex;
use crate::input::TickInput;
use crate::loop_cost::{load, plain, walls, Dice};
use crate::portals::Portals;
use crate::session::PlaySession;

/// A few hundred brushes of every sort, close together: `streamed` or not.
fn world(dice: &mut Dice, streamed: bool) -> World {
    let mut doc = plain(850, 6);
    let top = doc.as_object_mut().unwrap();
    let mut more = Vec::new();
    for i in 0..120 {
        let mut at = |r: f64| (dice.within(-r, r) / 16.0).round() * 16.0;
        let (x, y, z) = (at(1500.0), at(300.0), at(1500.0));
        let (w, h, d) = (at(200.0), at(200.0), at(200.0));
        let sort = [
            "",
            "",
            "",
            r#","is_mover":true,"target_pos":[0,900,300],"initially_on":true"#,
            r#","is_door":true"#,
            r#","is_physics":true"#,
            r#","is_trigger":true"#,
            r#","is_water":true"#,
            r#","is_fog":true"#,
            r#","hidden":true"#,
            r#","rotation":[0,30,0]"#,
        ][i % 11];
        let size = [w, h, d].map(|v| v.abs().max(16.0));
        more.push(format!(
            r#"{{"name":"B{i}","pos":[{x},{y},{z}],"size":[{},{},{}]{sort}}}"#,
            size[0], size[1], size[2]
        ));
    }
    // Too large for the grid.
    more.push(r#"{"pos":[0,-600,0],"size":[90000,16,90000]}"#.into());
    let more = fio_json::parse(&format!("[{}]", more.join(","))).unwrap();
    let list = |v: &mut Value, more: &Value| {
        let more = more.as_array().unwrap().iter().cloned();
        v.as_array_mut().unwrap().extend(more);
    };
    list(top.get_mut("brushes").unwrap(), &more);
    if streamed {
        let switch = r#"[{"type":"bigworld","pos":[0,0,0],"properties":{
            "activation_radius":700,"deactivation_radius":900,"keep_in_memory":true}}]"#;
        list(
            top.get_mut("things").unwrap(),
            &fio_json::parse(switch).unwrap(),
        );
    }
    load(&doc)
}

/// Something is done to a brush.
fn edit(w: &mut World, dice: &mut Dice) {
    let r = dice.below(w.brushes.len());
    let h = w.brushes.handle(r);
    if w.brushes.is_away(r) {
        return;
    }
    let rec = w.brushes.records[r].clone();
    let flip = |w: &mut World, key: &str| {
        let on = rec.get(key).is_some_and(Value::truthy);
        w.set_brush_field(h, key, Value::Bool(!on));
    };
    match dice.below(20) {
        0..=6 => flip(w, "hidden"),
        7 => flip(w, "is_trigger"),
        8 => flip(w, "is_fog"),
        9 => flip(w, "is_physics"),
        10 => flip(w, "is_door"),
        11 => flip(w, "_passes_through"),
        12..=16 => {
            let p = rec.get("pos").and_then(Value::as_vec3).unwrap();
            let p = p.map(|v| v + dice.within(-600.0, 600.0).round());
            w.set_brush_field(h, "pos", Value::vec3(p));
        }
        17 => {
            let mut copy = rec.clone();
            copy.remove("id");
            w.add_brush(copy);
        }
        18 => {
            w.remove_brush(h);
        }
        _ => {
            let size = [dice.within(8.0, 9000.0), 64.0, dice.within(8.0, 9000.0)];
            w.set_brush_field(h, "size", Value::vec3(size));
        }
    }
}

/// Every brush a shot, a projectile or a look at a screen could meet on the
/// line is among those looked at. Returns how many were left out.
fn named(s: &PlaySession, w: &World, dice: &mut Dice) -> usize {
    let mut o = [0.0; 3].map(|_| dice.within(-1600.0, 1600.0));
    o[1] *= 0.2;
    if dice.below(3) == 0 {
        // On the map's own planes, where a face is exactly met.
        o = o.map(|v| (v / 16.0).round() * 16.0);
    }
    let mut d = [0.0; 3].map(|_| dice.within(-1.0, 1.0));
    match dice.below(6) {
        0 => d = [1.0, 0.0, 0.0],
        1 => d = [0.0, 0.0, -1.0],
        2 => d = [0.0, -1.0, 0.0],
        3 => d = [1e-7, 0.3, 1.0],
        _ => {}
    }
    let long = d.iter().map(|v| v * v).sum::<f64>().sqrt();
    let d = d.map(|v| v / long);
    let reach = [0.0, 24.0, 300.0, 10_000.0][dice.below(4)];
    let walls = walls(s, w);
    let movers = s.gameplay.state.movers.generation();
    let Some(rows) = s.grid.brushes_along(w, movers, o, d, reach) else {
        return 0;
    };
    assert!(
        rows.windows(2).all(|p| p[0].row < p[1].row),
        "in order, each once"
    );
    let store = &w.brushes;
    let mut left = 0;
    for r in 0..store.len() {
        let rec = &store.records[r];
        let found = rows.binary_search_by_key(&r, |a| a.row);
        let filed = found.map(|i| rows[i].filed);
        if filed == Ok(None) {
            continue;
        }
        left += usize::from(filed.is_err());
        if store.hidden(r) || !(blocks_hitscan(rec) || stops_shots(rec)) {
            continue;
        }
        let runtime = walls.runtime.runtime(store.handle(r));
        let at = placement::world_box(rec, walls.solver, runtime.as_ref());
        let square = std::array::from_fn(|k| match k {
            0..=2 => at[k] - at[k + 3],
            _ => at[k - 3] + at[k],
        });
        let bounds = placement::world_bounds(rec, walls.solver, runtime.as_ref());
        if let Ok(Some(row)) = filed {
            // The columns are what the record gives.
            assert_eq!(s.grid.row_shots(row), classify::shots(rec), "{r} {rec:?}");
            assert_eq!(*s.grid.row_aabb(row), aabb_of(&at), "{r} {rec:?}");
            assert_eq!(*s.grid.row_bounds(row), bounds, "{r} {rec:?}");
            continue;
        }
        for b in [square, bounds] {
            let met = intersect_ray_aabb(o, d, &b, reach);
            assert_eq!(met, None, "brush {r} {rec:?} from {o:?} by {d:?}");
        }
    }
    left
}

#[test]
fn no_brush_a_line_meets_is_passed_over() {
    let mut dice = Dice(0x51ab_c0de);
    for streamed in [false, true] {
        let mut w = world(&mut dice, streamed);
        let mut s = PlaySession::start(&mut w).unwrap();
        s.players[0].vitals.god_mode = true;
        let mut left = 0;
        for round in 0..90 {
            s.step(&mut w, &TickInput::default());
            for _ in 0..12 {
                left += named(&s, &w, &mut dice);
            }
            // In the middle of a tick: written to, not drained, or drained
            // and to be filed when the tick ends.
            for _ in 0..dice.below(5) {
                edit(&mut w, &mut dice);
                if dice.below(3) == 0 {
                    let movers = &s.gameplay.state.movers;
                    s.grid.sync_in_tick(&mut w, movers, &s.solver);
                }
                for _ in 0..6 {
                    left += named(&s, &w, &mut dice);
                }
            }
            if round % 30 == 29 {
                let x = dice.within(-900.0, 900.0) as f32;
                s.players[0].body.pos = Vec3::new(x, 64.0, 0.0);
            }
        }
        // (It does leave out nearly all of them.)
        assert!(left > 500_000, "{left}");
    }
}

fn come(s: &mut PlaySession, w: &mut World, dice: &mut Dice) {
    let kind = [
        "Light",
        "Effect",
        "prop_physics",
        "Monster",
        "portal",
        "PathNode",
    ][dice.below(6)];
    let name = ["", "B3", "P7", "Twin", "Twin", "M2"][dice.below(6)];
    let faces = match dice.below(5) {
        0 => r#","gui_faces":{"front":{"elements":[]}}"#,
        _ => "",
    };
    let any = w.things.ids[dice.below(w.things.len())].clone();
    let wire = match dice.below(6) {
        0 => format!(
            r#"{{"output":"OnUser1","target":"Twin","target_id":"{any}","input":"Trigger","parameter":"","delay":0.0,"fire_once":false}}"#
        ),
        _ => String::new(),
    };
    let rec = format!(
        r#"{{"type":"{kind}","pos":[{},40,10],"io_connections":[{wire}],"properties":{{"id":"","name":"{name}","portal_target":"Twin"{faces}}}}}"#,
        dice.within(-900.0, 900.0)
    );
    let rec = fio_json::parse(&rec).unwrap();
    let h = w.add_thing_record(rec.as_object().unwrap());
    s.index.added(w, h);
}

#[test]
fn what_is_kept_is_what_looking_at_everything_gives() {
    let mut dice = Dice(0xfeed_beef);
    for streamed in [false, true] {
        let mut w = world(&mut dice, streamed);
        let mut s = PlaySession::start(&mut w).unwrap();
        s.players[0].vitals.god_mode = true;
        s.step(&mut w, &TickInput::default());
        for round in 0..400 {
            let changes = match round % 100 {
                99 => 300,
                _ => dice.below(5),
            };
            for _ in 0..changes {
                match dice.below(8) {
                    0..=3 => come(&mut s, &mut w, &mut dice),
                    4..=6 => {
                        let any = |d: &mut Dice| w.things.handle(d.below(w.things.len()));
                        let player = |h: &Handle| {
                            let r = w.things.row(*h).unwrap();
                            matches!(&*w.things.kind[r], "playerstart" | "bigworld")
                        };
                        let gone: Vec<Handle> =
                            (0..1 + dice.below(3)).map(|_| any(&mut dice)).collect();
                        let gone: Vec<Handle> = gone.into_iter().filter(|h| !player(h)).collect();
                        s.index.remove_things(&mut w, &s.write_log, &gone);
                    }
                    _ => {
                        let h = w.things.handle(dice.below(w.things.len()));
                        let name = ["Twin", "", "B3", "Other"][dice.below(4)];
                        let named = |p: &mut Map| {
                            p.insert("name", Value::from(name));
                        };
                        let o = ObjectRef::Thing(h);
                        s.write_log.write_keys(&mut w, o, &["name"], false, named);
                    }
                }
            }
            kept(&mut s, &mut w);
            if round % 7 == 0 {
                s.step(&mut w, &TickInput::default());
                kept(&mut s, &mut w);
            }
        }
    }
}

fn kept(s: &mut PlaySession, w: &mut World) {
    // The index, unless a name was written to since a thing last went.
    s.index.remove_things(w, &s.write_log, &[]);
    let mut all = EntityIndex::default();
    all.rebuild(w);
    s.index.same_as(&all);
    let mut wired = |fresh: bool| {
        if fresh {
            *s.gameplay.state.target_index.borrow_mut() = None;
        }
        let ids: Vec<_> = (0..w.things.len())
            .step_by(9)
            .map(|r| w.things.ids[r].clone())
            .collect();
        let host = s.logic(w).0;
        let count = |id| host.count_incoming_connections("Twin", id, "Trigger");
        ids.iter().map(|id| count(id)).collect::<Vec<_>>()
    };
    assert_eq!(wired(false), wired(true));
    s.monsters.refresh(w);
    let t = &w.things;
    let of_kind = |is: &dyn Fn(&str) -> bool| -> Vec<Handle> {
        let rows = (0..t.len()).filter(|&r| is(&t.kind[r]));
        rows.map(|r| t.handle(r)).collect()
    };
    s.pickups.refresh(w, &mut s.players);
    assert_eq!(
        s.pickups.listed(),
        of_kind(&|k| k == "prop" || k == "propphysics")
    );
    assert_eq!(s.monsters.handles(), fio_ai::host::monster_handles(w));
    let mut fresh = Portals::default();
    fresh.rebuild_links(w);
    s.portals.rebuild_links(w);
    let links = |p: &Portals| -> Vec<_> {
        let rows = p.rows.iter();
        rows.map(|r| (r.handle, r.target)).collect()
    };
    assert_eq!(links(&s.portals), links(&fresh));
    let screens = |r: usize| crate::gui::carries_layouts(&t.props[r]);
    let screens: Vec<ObjectRef> = (0..w.brushes.len())
        .filter(|&r| crate::gui::carries_layouts(&w.brushes.records[r]))
        .map(|r| ObjectRef::Brush(w.brushes.handle(r)))
        .chain(
            (0..t.len())
                .filter(|&r| screens(r))
                .map(|r| ObjectRef::Thing(t.handle(r))),
        )
        .collect();
    assert_eq!(s.gui.carriers(w), screens);
    s.explosions.effects.project(w, &mut s.monsters.combat.rng);
    let rows = |e: &EffectStore| e.rows.iter().map(|r| r.thing).collect::<Vec<_>>();
    assert_eq!(rows(&s.explosions.effects), of_kind(&|k| k == "effect"));
}
