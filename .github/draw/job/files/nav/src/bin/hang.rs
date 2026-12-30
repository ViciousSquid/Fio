//! hang <root> <map> <places file> part parts step strays "x y z" ["x y z"]: a bot is put on every place (one a step x step square and storey) and sent to one goal and the other in turn: where it hangs.
use fio_sim::{input::TickInput, session::PlaySession};
use std::collections::*;
fn main() {
    #[allow(non_snake_case)] let HELD = std::env::var("HELD").map_or(16, |v| v.parse::<usize>().unwrap());
    let a: Vec<String> = std::env::args().collect(); let root = std::path::Path::new(&a[1]);
    let n = |i: usize| -> f64 { a[i].parse().unwrap() }; let (part, parts, step, strays) = (n(4) as usize, n(5) as usize, n(6), n(7) as i64);
    let mut d: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(root.join(format!("maps/{}.json", a[2]))).unwrap()).unwrap();
    let nav = std::sync::Arc::new(fio_nav::load(root, &format!("maps/{}.json", a[2])).unwrap().unwrap());
    let things = d["things"].as_array_mut().unwrap(); things.retain(|t| t["type"] == "playerstart");
    things.push(serde_json::json!({"type":"monster","pos":[0,0,0],"properties":{"id":"00000000-0000-4000-8000-0000000000aa","name":"m","monster_type":"human","sprite_width":73,"sprite_height":110,"sight":false,"non_hostile":true,"walk_to":a[8],"strays":strays,"awake":true,"wake_on_sight":false,"bot":true,"health":100}}));
    let doc = fio_json::parse(&d.to_string()).unwrap();
    let mut had = HashSet::new(); let mut places: Vec<[f64; 3]> = vec![];
    for l in std::fs::read_to_string(&a[3]).unwrap().lines() { let v: Vec<f64> = l.split(' ').map(|x| x.parse().unwrap()).collect(); if had.insert(((v[0] / step).round() as i64, (v[1] / 60.0).round() as i64, (v[2] / step).round() as i64)) { places.push([v[0], v[1], v[2]]); } }
    let dist = |p: [f64; 3], q: [f64; 3]| ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) + (p[2] - q[2]).powi(2)).sqrt();
    let (mut done, mut bad) = (0, 0); let mut world = None; let secs = std::env::var("SECS").map_or(14.0, |v| v.parse::<f64>().unwrap());
    for (n, p) in places.iter().enumerate().filter(|(n, _)| n % parts == part) {
        if done % 80 == 0 { let mut w = fio_world::World::from_level(&doc).unwrap(); let mut s = PlaySession::start(&mut w).unwrap(); s.players.vitals.god_mode = true; s.set_navigation(&w, Some(nav.clone())); s.reseed(n as u64 + 1); world = Some((w, s)); }
        done += 1; let (w, s) = world.as_mut().unwrap();
        let row = (0..w.things.len()).find(|&r| w.things.ids[r].ends_with("0000aa")).unwrap(); let h = w.things.handle(row);
        let g = &a[8 + (n / parts) % (a.len() - 8)]; let q: Vec<f64> = g.split(' ').map(|x| x.parse().unwrap()).collect();
        w.set_thing_property(h, "walk_to", fio_json::Value::from(g.as_str()));
        s.write_log_mut().set_thing_pos(w, h, fio_math::DVec3::new(p[0], p[1] + 56.0, p[2]), false);
        let mut path = vec![];
        for t in 1..(secs * 60.0) as usize { s.step(w, &TickInput::default()); s.step_monster_ai(w);
            if std::env::var("TRACE").is_ok() && t % 5 == 0 { let c = w.things.pos[row].to_array(); println!("{t} {:.1} {:.1} {:.1}", c[0], c[1] - 55.0, c[2]); } if t % 15 == 0 { let c = w.things.pos[row].to_array(); path.push(c); if (c[0] - q[0]).hypot(c[2] - q[2]) < 130.0 { break; }
                let k = path.len(); if k > HELD && dist(path[k - HELD - 1], c) < 40.0 && path[k - HELD - 1..].iter().all(|x| dist(*x, c) < 80.0) { bad += 1; println!("WAY {}", fio_json::dumps_compact(&fio_json::Value::from(s.monsters.ai.save_ways(w)))); println!("HANG {:.0} {:.0} {:.0} from {:.0} {:.0} {:.0} after {:.1} to {g}", c[0], c[1] - 55.0, c[2], p[0], p[1], p[2], t as f64 / 60.0); break; } } }
    }
    println!("{done} places, {bad} hang");
}
