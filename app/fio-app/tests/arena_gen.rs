//! Arenas of the generator's Multiplayer tab.

use fio_app::arena_gen::{roll, Cell, Joins, Mode, Params, CELL, DOOR, LOOKS, PREFABS, SIZES, STOREY};
use fio_json::{dumps_compact, Value};
use std::collections::BTreeSet;

fn settings() -> Vec<(Params, i64)> {
    let mut out = Vec::new();
    for i in 0..24i64 {
        let p = Params {
            mode: if i % 3 == 2 { Mode::CaptureTheFlag } else { Mode::Deathmatch },
            size: (i % 4) as usize,
            floors: 1 + i % 4,
            tight: i * 37 % 101,
            joins: [Joins::Doorways, Joins::Open, Joins::Both][(i / 2 % 3) as usize],
            portals: i % 3,
            look: (i % 3) as usize,
        };
        out.push((p, i + 1));
    }
    out
}

fn list<'a>(v: &'a Value, k: &str) -> &'a [Value] {
    v.get(k).unwrap().as_array().unwrap()
}

fn picture(a: &fio_app::arena_gen::Arena) -> String {
    let mut s = String::new();
    let top = a.cells.keys().map(|c| c.1).max().unwrap_or(0);
    for f in 0..=top {
        s += &format!("floor {f}\n");
        for z in 0..a.side {
            for x in 0..a.side {
                s.push(match a.cells.get(&(x, f, z)) {
                    None => ' ',
                    Some((_, Cell::Air)) => '.',
                    Some((_, Cell::Ramp(d, ..))) => ['>', 'v', '<', '^'][*d],
                    Some((_, Cell::Pillar)) => '#',
                    Some((i, _)) => (b'A' + (*i % 26) as u8) as char,
                });
            }
            s.push('\n');
        }
    }
    s
}

fn check(part: usize) {
    assert!(CELL * 2 >= 200 && DOOR.0 >= 200);
    for (p, seed) in settings().into_iter().skip(part).step_by(4) {
        let t = std::time::Instant::now();
        let a = roll(&p, seed);
        let took = t.elapsed();
        let who = format!("{p:?} seed {seed}");
        let stand: BTreeSet<_> = a.cells.iter().filter(|c| matches!(c.1 .1, Cell::Floor(_) | Cell::Ramp(..))).map(|c| *c.0).collect();
        let first = *stand.iter().next().unwrap();
        let reached = a.walk(&[first]);
        assert!(stand.iter().all(|c| reached.contains_key(c)), "{who}\n{}", picture(&a));
        let same = a.symmetry();
        if p.mode == Mode::Deathmatch {
            assert!(same < 0.9, "{who}: {same}\n{}", picture(&a));
        } else {
            assert!(same > 0.999, "{who}: {same}\n{}", picture(&a));
        }
        assert!(a.areas.len() > 3, "{who}\n{}", picture(&a));
        let map = a.build(&p);
        let (b, th) = (list(&map, "brushes").len(), list(&map, "things").len());
        let w = fio_app::mapview::load_doc(&map).unwrap();
        assert_eq!((w.brushes.len(), w.things.len()), (b, th));
        let used: BTreeSet<_> = a.cells.values().map(|c| c.0).collect();
        eprintln!(
            "{:?} size {} floors {} tight {:>3}: {} areas {} joins {} portals, {} dead ends, {} crossings, same {same:.2}, {b} brushes {th} things, {took:?}",
            p.mode, SIZES[p.size].0, p.floors, p.tight, used.len(), a.joins.len(), a.gates.len(), a.dead_ends(), a.crossings()
        );
        if [2, 3, 14].contains(&seed) {
            eprintln!("{}", picture(&a));
        }
    }
}

#[test]
fn every_arena_can_be_walked_and_is_a_map() {
    (0..4).for_each(check);
}

#[test]
fn the_same_seed_makes_the_same_arena() {
    for (p, seed) in settings().into_iter().take(4) {
        let make = |seed| dumps_compact(&roll(&p, seed).build(&p));
        assert_eq!(make(seed), make(seed));
        assert_ne!(make(seed), make(seed + 100));
    }
}

#[test]
fn the_textures_are_there() {
    let mut assets = fio_sim::assets::Assets::new(&fio_sim::assets::default_project_root());
    for look in 0..LOOKS.len() {
        for seed in 1..4 {
            let p = Params { look, size: 1, ..Default::default() };
            let map = roll(&p, seed).build(&p);
            for b in list(&map, "brushes") {
                if let Some(Value::Object(t)) = b.get("textures") {
                    for (_, t) in t.iter() {
                        let t = t.as_str().unwrap();
                        assert!(assets.exists(&format!("assets/textures/{t}")), "{t}");
                    }
                }
            }
        }
    }
    assert!(PREFABS.iter().all(|p| !p.variants.is_empty()));
}

/// A scout with a walker's body gets from one start to every area, over the
/// brushes and through the portals as they are built.
fn scouted(mode: Mode, seeds: std::ops::Range<i64>) {
    use fio_nav::scout::{starts_of, Scout};
    for seed in seeds {
        let p = Params { mode, size: (seed % 2) as usize, floors: 1 + seed % 3, tight: seed * 41 % 101, portals: seed % 2, ..Default::default() };
        let a = roll(&p, seed);
        let world = fio_world::World::from_level(&a.build(&p)).unwrap();
        let scene = fio_nav::scene::Scene::of(&world, None);
        let mut mesh = fio_nav::Mesh::for_kind(false);
        let starts = starts_of(&world, &scene, false);
        assert_eq!(starts.len(), 8, "every start has a floor under it");
        let mut scout = Scout::new(&scene, &mesh, starts[..1].to_vec());
        let mut seen: BTreeSet<usize> = BTreeSet::new();
        while let Some(s) = scout.step() {
            let cell = |v: f64| (v / f64::from(CELL)).floor() as i32;
            let storey = ((s.foot.at[1] + 8.0) / f64::from(STOREY)).floor() as i32;
            seen.extend(a.cells.get(&(cell(s.foot.at[0]), storey, cell(s.foot.at[2]))).map(|c| c.0));
        }
        scout.leave(&mut mesh, &mut fio_format::ids::SeqUuids::default());
        drop(scout);
        let all: BTreeSet<usize> = a.cells.values().map(|c| c.0).collect();
        let missed: Vec<_> = all.difference(&seen).map(|i| (i, &a.areas[*i].name)).collect();
        eprintln!("{mode:?} {seed}: {} of {} areas, {} nodes", seen.len(), all.len(), mesh.nodes.len());
        assert!(missed.is_empty(), "{p:?} seed {seed}: {missed:?}\n{}", picture(&a));
    }
}

#[test]
fn a_scout_gets_everywhere_in_a_free_for_all_arena() {
    scouted(Mode::Deathmatch, 1..5);
}

#[test]
fn a_scout_gets_everywhere_in_a_capture_the_flag_arena() {
    scouted(Mode::CaptureTheFlag, 1..4);
}

/// Every section of an arena: away and back is the arena as it was; a
/// section is never put into another; and it is drawn to where openings
/// meet.
#[test]
fn sections_are_moved_snapped_and_joined_where_they_meet() {
    for (mode, seed) in [(Mode::Deathmatch, 3), (Mode::CaptureTheFlag, 5)] {
        let p = Params { mode, ..Default::default() };
        let a = roll(&p, seed);
        let of = |a: &fio_app::arena_gen::Arena| a.brushes(0).iter().map(dumps_compact).collect::<BTreeSet<_>>();
        let was = of(&a);
        let mut few = 0;
        for i in a.sections() {
            assert!(!a.fit(i, (0, 0, 0)).clear || a.fit(i, (0, 0, 0)).mates > 0 || !a.gates.is_empty(), "it is joined where it is");
            if a.goes_along(i).is_none() && mode == Mode::CaptureTheFlag {
                continue;
            }
            // Far above everything: nothing meets it there.
            let up = a.moved(i, (0, 9, 0)).unwrap();
            assert_eq!(up.fit(i, (0, 0, 0)).mates, 0);
            // Let go near where it was, it is drawn back there.
            let fit = up.snap(i, [0.3, -9.2, -0.4]);
            assert!(fit.clear && fit.mates > 0, "{seed} {i} {fit:?}");
            let back = up.moved(i, (0, -9, 0)).unwrap();
            let now = of(&back);
            few += usize::from(now == was);
            assert!(now.symmetric_difference(&was).count() < was.len() / 2, "only what is about it changes");
            // Not into its neighbour.
            let j = a.sections().into_iter().find(|j| *j != i).unwrap();
            let (q, r) = (a.bounds(i).unwrap().0, a.bounds(j).unwrap().0);
            let by = |k: usize, b: i32| ((r[k] - q[k]) / f64::from(b)).round() as i32;
            let into = (by(0, fio_app::arena_gen::BLOCK), by(1, STOREY), by(2, fio_app::arena_gen::BLOCK));
            if !a.fit(i, into).clear {
                assert!(a.moved(i, into).is_none());
            }
        }
        assert!(few * 10 >= a.sections().len() * 6, "{few} of {} go back as they were", a.sections().len());
    }
    // Prefabs one after another: each finds a place by itself.
    let mut a = fio_app::arena_gen::Arena::default();
    let mut n = 0;
    for (i, p) in PREFABS.iter().enumerate() {
        for v in 0..p.variants.len() {
            let (next, put) = a.add(i, v, None).unwrap_or_else(|| panic!("{} {v}", p.name));
            n += 1;
            assert_eq!(next.sections().len(), n);
            assert!(n == 1 || next.fit(put, (0, 0, 0)).mates > 0, "{} {v}", p.name);
            let turned = next.quarter(put);
            assert!(turned.is_none_or(|t| t.sections().len() == n));
            a = next;
        }
    }
}
