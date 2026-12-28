//! Arenas of the generator's Multiplayer tab.

use fio_app::arena_gen::{roll, Cell, Joins, Mode, Params, CELL, DOOR, LOOKS, PREFABS, SIZES};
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
        let map = a.build(&p);
        let (b, th) = (list(&map, "brushes").len(), list(&map, "things").len());
        let w = fio_app::mapview::load_doc(&map).unwrap();
        assert_eq!((w.brushes.len(), w.things.len()), (b, th));
        let used: BTreeSet<_> = a.cells.values().map(|c| c.0).collect();
        eprintln!(
            "{:?} size {} floors {} tight {:>3}: {} areas {} joins {} portals, {} crossings, same {same:.2}, {b} brushes {th} things, {took:?}",
            p.mode, SIZES[p.size].0, p.floors, p.tight, used.len(), a.joins.len(), a.gates.len(), a.crossings()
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
