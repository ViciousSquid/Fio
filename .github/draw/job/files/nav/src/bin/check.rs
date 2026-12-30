//! check <root> <map>: every link of the walkers' mesh walked by the scene's own rule, both ways; what is under it; who is near what.
use fio_nav::*;
use std::collections::*;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let root = std::path::Path::new(&a[1]);
    let doc = fio_json::parse(&std::fs::read_to_string(root.join(format!("maps/{}.json", a[2]))).unwrap()).unwrap();
    let world = fio_world::World::from_level(&doc).unwrap();
    let scene = Scene::of(&world, None);
    let mut names = HashMap::new();
    for b in doc.get("brushes").unwrap().as_array().unwrap() { let s = |k: &str| b.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string(); names.insert(s("id"), s("name")); }
    let nav = fio_nav::load(root, &format!("maps/{}.json", a[2])).unwrap().unwrap();
    let m = &nav.meshes[0];
    let at: HashMap<&str, usize> = m.nodes.iter().enumerate().map(|(i, n)| (&*n.id, i)).collect();
    let mut to = vec![vec![]; m.nodes.len()];
    let (mut walks, mut drops, mut bad) = (0, 0, 0);
    for l in &m.links {
        let (i, j) = (at[&*l.a], at[&*l.b]);
        to[i].push(j); if !l.one_way { to[j].push(i); }
        let (p, q) = (m.nodes[i].pos, m.nodes[j].pos);
        match l.kind { LinkKind::Drop => { drops += 1; println!("DROP {p:.0?} -> {q:.0?} one way {}", l.one_way); if !l.one_way || p[1] < q[1] { println!("  WRONG WAY"); } } _ => walks += 1 }
        for (p, q) in if l.one_way { vec![(p, q)] } else { vec![(p, q), (q, p)] } {
            let w = scene.way(m, p, q);
            if !w.clear { bad += 1; println!("BAD {:?} {p:.0?} -> {q:.0?} stopped {:.0?} by {:?} drop {:.0}", l.kind, w.stopped_at, names.get(&w.stopped_by), w.drop); }
        }
        if l.kind == LinkKind::Walk {
            // The floor under it all the way.
            let n = (distance(p, q) / 16.0).ceil() as usize; let mut y = p[1];
            for k in 0..=n { let t = k as f64 / n as f64; let c = [p[0] + (q[0] - p[0]) * t, y, p[2] + (q[2] - p[2]) * t];
                match scene.floor(c, 20.0) { Some(f) if (f - y).abs() <= 40.0 => y = f, f => { println!("HOLE under walk {p:.0?} -> {q:.0?} at {c:.0?}: floor {f:.0?}"); break; } } }
        }
    }
    println!("{} nodes, {walks} walks, {drops} drops, {bad} bad", m.nodes.len());
    let flood = |s: usize| { let mut had = HashSet::from([s]); let mut q = vec![s]; while let Some(n) = q.pop() { for &k in &to[n] { if had.insert(k) { q.push(k); } } } had };
    let all: Vec<HashSet<usize>> = (0..to.len()).map(flood).collect();
    for (i, n) in m.nodes.iter().enumerate() {
        let into = all.iter().filter(|f| f.contains(&i)).count();
        if all[i].len() < to.len() || into < to.len() { println!("NODE {:.0?}: gets to {} of {}, got to from {into}", n.pos, all[i].len(), to.len()); }
    }
    let foot = |p: P3| scene.floor([p[0], p[1], p[2]], 24.0).map(|y| [p[0], y, p[2]]);
    let mut marks = vec![];
    for t in doc.get("things").unwrap().as_array().unwrap() {
        let s = |v: Option<&fio_json::Value>| v.and_then(|v| v.as_str()).unwrap_or("").to_string();
        let (ty, name) = (s(t.get("type")), s(t.get("properties").unwrap().get("name")));
        if !["playerstart", "monster", "prop_physics"].contains(&&*ty) { continue; }
        let q: Vec<f64> = t.get("pos").unwrap().as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
        marks.push((name, [q[0], q[1], q[2]]));
    }
    let base = foot(marks[0].1).unwrap();
    for (name, p) in &marks {
        let Some(f) = foot(*p) else { println!("{name}: no floor"); continue };
        let (go, back) = (fio_nav::route(&nav, &m.id, base, f, &scene), fio_nav::route(&nav, &m.id, f, base, &scene));
        let near = m.nodes.iter().filter(|n| scene.fits(m, n.foot(), Foot { at: f, up: 0 })).map(|n| distance(n.pos, f)).fold(1e9, f64::min);
        println!("{name}: floor {:.0} (thing {:.0} above) stands {} nearest node that sees it {near:.0}; from start 1 {:.0?}, back {:.0?}", f[1], p[1] - f[1], scene.stands(f, m.wide, m.tall, m.step_up), go.map(|r| r.length), back.map(|r| r.length));
    }
}
