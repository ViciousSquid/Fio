//! links <root> <map> [part of parts]: every link of the walkers' mesh is walked by a bot, each way it may be: who does not get there, and who hangs.
use fio_sim::{input::TickInput, session::PlaySession};
fn main() {
    let a: Vec<String> = std::env::args().collect(); let root = std::path::Path::new(&a[1]);
    let (part, parts): (usize, usize) = (a.get(3).map_or(0, |v| v.parse().unwrap()), a.get(4).map_or(1, |v| v.parse().unwrap()));
    let mut d: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(root.join(format!("maps/{}.json", a[2]))).unwrap()).unwrap();
    let nav = std::sync::Arc::new(fio_nav::load(root, &format!("maps/{}.json", a[2])).unwrap().unwrap());
    d["things"].as_array_mut().unwrap().retain(|t| t["type"] == "playerstart");
    let dist = |p: [f64; 3], q: [f64; 3]| ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) + (p[2] - q[2]).powi(2)).sqrt();
    d["things"].as_array_mut().unwrap().push(serde_json::json!({"type":"monster","pos":[0,0,0],"properties":{"id":"00000000-0000-4000-8000-0000000000aa","name":"m","monster_type":"human","sprite_width":73,"sprite_height":110,"sight":false,"non_hostile":true,"walk_to":"0 0 0","strays":0,"awake":true,"wake_on_sight":false,"bot":true,"health":100}}));
    let doc = fio_json::parse(&d.to_string()).unwrap();
    let m = &nav.meshes[0]; let (mut done, mut bad) = (0, 0);
    let mut world = None;
    for (n, l) in m.links.iter().enumerate().filter(|(n, _)| n % parts == part) {
        let (p, q) = m.ends(l).unwrap();
        for (p, q) in if l.one_way { vec![(p, q)] } else { vec![(p, q), (q, p)] } {
            if done % 60 == 0 { let mut w = fio_world::World::from_level(&doc).unwrap(); let mut s = PlaySession::start(&mut w).unwrap(); s.players.vitals.god_mode = true; s.set_navigation(&w, Some(nav.clone())); world = Some((w, s)); }
            done += 1;
            let (w, s) = world.as_mut().unwrap(); let _ = n;
            let row = (0..w.things.len()).find(|&r| w.things.ids[r].ends_with("0000aa")).unwrap(); let h = w.things.handle(row);
            let up = |p: [f64; 3]| [p[0], p[1] + 30.0, p[2]];
            w.set_thing_property(h, "walk_to", fio_json::Value::from(format!("{} {} {}", q[0], q[1] + 28.0, q[2]).as_str()));
            s.write_log_mut().set_thing_pos(w, h, fio_math::DVec3::new(p[0], p[1] + 30.0, p[2]), false);
            let (mut path, mut hung, mut there) = (vec![up(p)], None, false);
            for t in 1..60 * 20 { s.step(w, &TickInput::default()); s.step_monster_ai(w);
                if t % 15 == 0 { let c = w.things.pos[row].to_array(); path.push(c); if (c[0] - q[0]).hypot(c[2] - q[2]) < 45.0 && (c[1] - q[1]).abs() < 80.0 { there = true; break; } let k = path.len(); if k > 9 && dist(path[k - 9], c) < 24.0 { hung = Some(c); break; } } }
            let went: f64 = path.windows(2).map(|w| dist(w[0], w[1])).sum();
            if !there || went > dist(p, q) * 1.6 + 60.0 { bad += 1; println!("BADLINK {} {} {} {} {} {}", p[0], p[1], p[2], q[0], q[1], q[2]); println!("{:?} {p:.0?} -> {q:.0?}: {} went {went:.0} of {:.0}{}", l.kind, if there { "there" } else { "NOT THERE" }, dist(p, q), hung.map_or(String::new(), |h| format!(", hung at {h:.0?}"))); }
        }
    }
    println!("{done} walked, {bad} bad");
}
