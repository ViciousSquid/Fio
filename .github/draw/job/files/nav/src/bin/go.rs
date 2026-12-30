//! go <root> <map> strays "x y z > x y z; ...": one bot at a time walks there by the navigation file: how long, how straight, where it hung.
use fio_sim::{input::TickInput, session::PlaySession};
fn main() {
    let a: Vec<String> = std::env::args().collect(); let root = std::path::Path::new(&a[1]);
    let mut d: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(root.join(format!("maps/{}.json", a[2]))).unwrap()).unwrap();
    let nav = std::sync::Arc::new(fio_nav::load(root, &format!("maps/{}.json", a[2])).unwrap().unwrap());
    d["things"].as_array_mut().unwrap().retain(|t| t["type"] == "playerstart"); let base = d.clone();
    let legs: Vec<[[f64; 3]; 2]> = a[4].split(';').map(|l| { let (p, q) = l.split_once('>').unwrap(); [p, q].map(|p| { let v: Vec<f64> = p.split_whitespace().map(|x| x.parse().unwrap()).collect(); [v[0], v[1], v[2]] }) }).collect();
    let dist = |p: [f64; 3], q: [f64; 3]| ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) + (p[2] - q[2]).powi(2)).sqrt();
    let mut bad = 0;
    for (n, [from, to]) in legs.iter().enumerate() {
        let mut d = base.clone();
        d["things"].as_array_mut().unwrap().push(serde_json::json!({"type":"monster","pos":from,"properties":{"id":"00000000-0000-4000-8000-0000000000aa","name":"m","monster_type":"human","sprite_width":73,"sprite_height":110,"sight":false,"non_hostile":true,"walk_to":format!("{} {} {}",to[0],to[1],to[2]),"strays":a[3].parse::<i64>().unwrap(),"awake":true,"wake_on_sight":false,"bot":true,"health":100}}));
        let mut w = fio_world::World::from_level(&fio_json::parse(&d.to_string()).unwrap()).unwrap();
        let mut s = PlaySession::start(&mut w).unwrap(); s.players.vitals.god_mode = true; s.set_navigation(&w, Some(nav.clone())); s.reseed(n as u64 + 7);
        let row = (0..w.things.len()).find(|&r| w.things.ids[r].ends_with("0000aa")).unwrap();
        let (mut path, mut hung, mut there) = (vec![w.things.pos[row].to_array()], vec![], None);
        for t in 1..60 * 40 { s.step(&mut w, &TickInput::default()); s.step_monster_ai(&mut w);
            if t % 15 == 0 { let p = w.things.pos[row].to_array(); path.push(p); let k = path.len();
                if dist(p, *to) < 75.0 { there = Some(t); break; }
                if k > 8 && dist(path[k - 9], p) < 30.0 { hung.push(p); } } }
        let went: f64 = path.windows(2).map(|w| dist(w[0], w[1])).sum();
        if there.is_none() || !hung.is_empty() { bad += 1; }
        println!("{from:.0?} > {to:.0?}: {} went {went:.0} of {:.0} straight{}", there.map_or("NOT THERE".into(), |t| format!("{:.1} s", t as f64 / 60.0)), dist(*from, *to), if hung.is_empty() { String::new() } else { format!("; hung {} times, first {:.0?} last {:.0?}", hung.len(), hung[0], hung[hung.len() - 1]) });
    }
    println!("{} legs, {bad} bad", legs.len());
}
