//! ogpit <root> <map> wide tall grid rise: places one gets to on foot (falling, stepping up `rise`) and not back from.
use fio_nav::*; use std::collections::*;
fn main() {
    let a: Vec<String> = std::env::args().collect(); let root = std::path::Path::new(&a[1]);
    let doc = fio_json::parse(&std::fs::read_to_string(root.join(format!("maps/{}.json", a[2]))).unwrap()).unwrap();
    let world = fio_world::World::from_level(&doc).unwrap(); let mut assets = fio_sim::assets::Assets::new(root);
    let mut scene = Scene::of(&world, None); scene.furnish(fio_sim::model_collision::furniture(&world, &mut assets));
    let v: Vec<f64> = a[3..].iter().map(|x| x.parse().unwrap()).collect(); let (w, t, s, rise) = (v[0], v[1], v[2], v[3]);
    type C = (i32, i32, i32);
    let mut ids: HashMap<C, usize> = HashMap::new(); let mut at: Vec<P3> = vec![]; let mut to: Vec<Vec<usize>> = vec![]; let mut q = VecDeque::new(); let mut fell: Vec<(usize, usize)> = vec![];
    for th in doc.get("things").unwrap().as_array().unwrap() { if th.get("type").and_then(|v| v.as_str()) != Some("playerstart") { continue; }
        let c: Vec<f64> = th.get("pos").unwrap().as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
        let (i, k) = ((c[0] / s).round() as i32, (c[2] / s).round() as i32); let p = [i as f64 * s + 0.3, c[1], k as f64 * s + 0.3];
        if let Some(f) = scene.floor(p, 18.0) { let c = (i, (f / 6.0).round() as i32, k); ids.insert(c, at.len()); q.push_back(at.len()); at.push([p[0], f, p[2]]); to.push(vec![]); } }
    while let Some(n) = q.pop_front() { let p = at[n];
        for (dx, dz) in [(1., 0.), (-1., 0.), (0., 1.), (0., -1.), (1., 1.), (1., -1.), (-1., 1.), (-1., -1.)] {
            let (x, z) = (p[0] + dx * s, p[2] + dz * s);
            let h = w / 2.0 - 1.0; let Some(f) = (0..25).filter_map(|q| scene.floor([x + h * ((q % 5) as f64 / 2.0 - 1.0), p[1], z + h * ((q / 5) as f64 / 2.0 - 1.0)], rise)).fold(None, |a: Option<f64>, b| Some(a.map_or(b, |a| a.max(b)))) else { continue }; if f < -520.0 { continue }
            let high = f.max(p[1]);
            if !scene.stands([x, high, z], w, t, 18.0) { continue; }
            // (Over the edge, but some of it is still on the ledge.)
            let f = if scene.stands([x, f, z], w, t, 18.0) { f } else if f < p[1] - 18.0 { p[1] } else { continue };
            let c = ((x / s).round() as i32, (f / 6.0).round() as i32, (z / s).round() as i32);
            let m = *ids.entry(c).or_insert_with(|| { at.push([x, f, z]); to.push(vec![]); q.push_back(at.len() - 1); at.len() - 1 });
            if f < p[1] - 60.0 { fell.push((n, m)); } to[n].push(m);
        } }
    let mut back = vec![vec![]; at.len()]; for (n, l) in to.iter().enumerate() { for m in l { back[*m].push(n); } }
    let mut good = vec![false; at.len()]; let mut q = VecDeque::from([0usize]); good[0] = true;
    while let Some(n) = q.pop_front() { for m in &back[n] { if !good[*m] { good[*m] = true; q.push_back(*m); } } }
    let bad: Vec<usize> = (0..at.len()).filter(|n| !good[*n]).collect(); if let Ok(f) = std::env::var("DUMP") { let t: Vec<String> = (0..at.len()).map(|n| format!("{:.0} {:.0} {:.0} {}", at[n][0], at[n][1], at[n][2], u8::from(good[n]))).collect(); std::fs::write(f, t.join("\n")).unwrap(); } println!("{} places, {} without a way back", at.len(), bad.len());
    let set: HashSet<usize> = bad.iter().copied().collect(); let mut had = HashSet::new();
    for b in bad { if !had.insert(b) { continue; } let mut g = vec![b]; let mut i = 0; while i < g.len() { let n = g[i]; i += 1; for m in to[n].iter().chain(&back[n]) { if set.contains(m) && had.insert(*m) { g.push(*m); } } }
        let r = |k: usize| (g.iter().map(|n| at[*n][k]).fold(1e9, f64::min).round(), g.iter().map(|n| at[*n][k]).fold(-1e9, f64::max).round()); println!("PIT {} x {:?} y {:?} z {:?}", g.len(), r(0), r(1), r(2)); for (a, b) in fell.iter().filter(|(a, b)| !set.contains(a) && g.contains(b)).take(6) { println!("    in from {:.0?} to {:.0?}", at[*a], at[*b]); } }
}
