//! mend <root> <map>: what the scout left is put right by rule (and saved again):
//! drops into the chasm go, links that do not hold go, what is no part of the one joined mesh goes,
//! and every start, flag and pickup gets a node by it.
use fio_nav::*;
use std::collections::*;
fn deep(p: P3) -> bool { p[0].abs() < 470.0 && p[2] > -640.0 && p[2] < 480.0 && p[1] < -215.0 }
/// Over the stones round the chasm: there are cracks between them, and a bot falls where its middle is over one.
fn rim(p: P3) -> bool { p[0].abs() < 620.0 && p[2] > -800.0 && p[2] < 560.0 && p[1] > -215.0 && p[1] < 60.0 }
const SIDE: f64 = 28.0;
const LEAST: f64 = 9.0;
/// Along a line, `y` high there: no gap so long that one falls into it on the way.
const GAP: f64 = 12.0;
fn whole(scene: &Scene, from: P3, d: [f64; 2], long: f64, y: &dyn Fn(f64) -> f64) -> bool {
    let n = (long / 3.0).ceil().max(1.0) as usize; let mut gap = 0.0;
    (0..=n).all(|k| { let t = long * k as f64 / n as f64; let h = y(t); let here = h > 1e8 || scene.floor([from[0] + d[0] * t, h, from[2] + d[1] * t], 40.0).is_some_and(|f| f > h - 36.0); gap = if here { 0.0 } else { gap + long / n as f64 }; gap <= GAP })
}
/// Floor all round a place, no lower than a step or so.
fn safe(scene: &Scene, p: P3, r: f64) -> bool { (0..8).all(|k| { let t = k as f64 * std::f64::consts::FRAC_PI_4; whole(scene, p, [t.cos(), t.sin()], r, &|_| p[1]) }) }
/// The floor goes on all the way, and to both sides of it.
fn margin(scene: &Scene, p: P3, q: P3, side: f64) -> bool {
    let (dx, dz) = (q[0] - p[0], q[2] - p[2]); let l = dx.hypot(dz).max(1e-6); let d = [dx / l, dz / l]; let n = (l / 4.0).ceil() as usize;
    let (mut y, mut gap, mut ys) = (p[1], 0.0, vec![]);
    for k in 0..=n { let t = l * k as f64 / n as f64;
        match scene.floor([p[0] + d[0] * t, y, p[2] + d[1] * t], 19.0) { Some(f) if f > y - 40.0 => { y = f; gap = 0.0; } _ => gap += l / n as f64 } if gap > GAP && rim([p[0] + d[0] * t, y, p[2] + d[1] * t]) { return false; } ys.push(y); }
    let at = |t: f64| ys[((t / l * n as f64).round() as usize).min(n)];
    [-side, -side * 0.5, side * 0.5, side].iter().all(|s| { let from = [p[0] - d[1] * s, 0.0, p[2] + d[0] * s]; whole(scene, from, d, l, &|t| if rim([p[0] + d[0] * t, at(t), p[2] + d[1] * t]) { at(t) } else { 1e9 }) })
}
fn corner(mesh: &mut Mesh, all: &[P3], ids: &mut fio_format::ids::OsUuids) {
    let mut last: Option<String> = None;
    for c in all {
        let near = mesh.nodes.iter().filter(|n| distance(n.pos, *c) < 2.0).map(|n| n.id.clone()).next();
        let id = near.unwrap_or_else(|| mesh.add_node(*c, ids));
        if let Some(l) = last { if l != id && mesh.link_between(&l, &id).is_none() { mesh.add_link(&l, &id, ids); } }
        last = Some(id);
    }
}
fn main() {
    let a: Vec<String> = std::env::args().collect(); let root = std::path::Path::new(&a[1]); let map = format!("maps/{}.json", a[2]);
    let doc = fio_json::parse(&std::fs::read_to_string(root.join(&map)).unwrap()).unwrap();
    let world = fio_world::World::from_level(&doc).unwrap(); let scene = Scene::of(&world, None);
    // Ways a bot has tried and did not get along (links.rs): from, to.
    let tried: Vec<[f64; 6]> = std::fs::read_to_string(a.get(3).map_or("", |f| f)).unwrap_or_default().lines().filter_map(|l| { let v: Vec<f64> = l.strip_prefix("BADLINK ")?.split(' ').map(|x| x.parse().unwrap()).collect(); v.try_into().ok() }).collect();
    let failed = |p: P3, q: P3| tried.iter().any(|t| distance([t[0], t[1], t[2]], p) < 3.0 && distance([t[3], t[4], t[5]], q) < 3.0);
    let mut nav = fio_nav::load(root, &map).unwrap().unwrap();
    let mut ids = fio_format::ids::OsUuids::default();
    let mesh = &mut nav.meshes[0];
    #[allow(unused_mut)] let bot = Mesh { wide: 37.0, tall: 56.0, nodes: vec![], links: vec![], ..mesh.clone() };
    // Links: down into the deep, and those a body does not get along.
    let mut gone = vec![];
    for l in &mesh.links {
        let (p, q) = mesh.ends(l).unwrap();
        let falls = !deep(p) && deep(q) && q[1] < p[1] - 18.0;
        let holds = |p: P3, q: P3| scene.fits(&bot, Foot { at: p, up: 0 }, Foot { at: q, up: 0 }) && scene.fits(mesh, Foot { at: p, up: 0 }, Foot { at: q, up: 0 });
        let broken = l.kind == LinkKind::Walk && !(holds(p, q) && (l.one_way || holds(q, p)));
        // (Into the water behind the falls' rocks, or under the tunnel's floor.)
        let trap = l.one_way && q[1] < -255.0 && !deep(q) && q[1] < p[1] - 60.0 && scene.floor([q[0], q[1] + 120.0, q[2]], 0.0).is_some_and(|f| f > q[1] + 30.0);
        if falls || broken || trap { gone.push(l.id.clone()); println!("link out ({}): {p:.0?} -> {q:.0?}", if falls { "into the chasm" } else if broken { "does not hold" } else { "trap" }); }
    }
    for l in &mut mesh.links {
        let at = |id: &str| mesh.nodes.iter().find(|n| n.id == id).unwrap().pos; let (p, q) = (at(&l.a), at(&l.b));
        match (failed(p, q), l.one_way || failed(q, p)) { (true, true) => gone.push(l.id.clone()), (false, true) if !l.one_way => l.one_way = true, (true, false) => { std::mem::swap(&mut l.a, &mut l.b); l.one_way = true; } _ => {} }
    }
    // Those that go over a crack in the stones, or by the edge of one: another way for them, a few nodes more.
    let mut again: Vec<(P3, P3)> = vec![];
    for l in &mesh.links { let (p, q) = mesh.ends(l).unwrap(); if l.kind == LinkKind::Walk && (rim(p) || rim(q)) && !gone.contains(&l.id) && !(margin(&scene, p, q, SIDE) && margin(&scene, q, p, SIDE)) { gone.push(l.id.clone()); again.push((p, q)); println!("link out (by a crack): {p:.0?} -> {q:.0?}"); } }
    for id in gone { mesh.remove_link(&id); }
    let bare: Vec<String> = mesh.nodes.iter().filter(|n| rim(n.pos) && !safe(&scene, n.pos, LEAST)).map(|n| n.id.clone()).collect();
    for id in bare { println!("node out (by a crack): {:.0?}", mesh.node(&id).unwrap().pos); mesh.remove_node(&id); }
    let fits = |p: P3, q: P3, r: f64| scene.fits(&bot, Foot { at: p, up: 0 }, Foot { at: q, up: 0 }) && margin(&scene, p, q, r) && !failed(p, q);
    again.sort_by(|a, b| distance(a.0, a.1).total_cmp(&distance(b.0, b.1)));
    let steps = |p: P3, side: f64, most: f64, goal: &dyn Fn(P3) -> Option<P3>| -> Option<Vec<P3>> {
        let both = |p: P3, q: P3| fits(p, q, side) && fits(q, p, side);
        let cell = |p: P3| ((p[0] / 16.0).round() as i64, (p[1] / 24.0).round() as i64, (p[2] / 16.0).round() as i64);
        let (mut best, mut from, mut open): (HashMap<_, (f64, P3)>, HashMap<_, _>, BTreeSet<(u64, (i64, i64, i64))>) = Default::default();
        best.insert(cell(p), (0.0, p)); open.insert((0, cell(p)));
        while let Some((_, c)) = open.pop_first() {
            let (d, at) = best[&c]; if d > most { return None; }
            if let Some(q) = goal(at).filter(|q| both(at, *q)) {
                let mut c = c; let mut path = vec![q]; loop { path.push(best[&c].1); match from.get(&c) { Some(n) if best[&c].0 > 0.0 => c = *n, _ => break } } path.reverse();
                let mut corners = vec![p]; let mut i = 0;
                while i + 1 < path.len() { let j = (i + 1..path.len()).rev().find(|&j| both(path[i], path[j]))?; corners.push(path[j]); i = j; }
                return Some(corners);
            }
            // (Over the stones in longer strides too: sixteen on may be right in a crack.)
            let reach = if rim(at) { 3 } else { 1 };
            for (dx, dz) in (-reach..=reach).flat_map(|x| (-reach..=reach).map(move |z| (x, z))).filter(|d| *d != (0, 0)) {
                let (x, z) = ((c.0 + dx) as f64 * 16.0, (c.2 + dz) as f64 * 16.0);
                let Some(y) = scene.floor([x, at[1], z], 18.1).filter(|y| (*y - at[1]).abs() < 18.1) else { continue }; let to = [x, y, z];
                if rim(to) && !safe(&scene, to, side) || !scene.stands(to, 37.0, 56.0, 18.0) { continue; }
                let cost = d + distance(at, to) * if (!rim(to) || safe(&scene, to, 32.0)) && scene.stands(to, 64.0, 96.0, 18.0) { 1.0 } else { 1.8 };
                let k = cell(to); if best.get(&k).is_none_or(|b| cost < b.0 - 1e-6) && both(at, to) { best.insert(k, (cost, to)); from.insert(k, c); open.insert(((cost * 1000.0) as u64, k)); }
            }
        }
        None
    };
    let far = |m: &Mesh, a: usize, b: usize| -> f64 {
        let at: HashMap<&str, usize> = m.nodes.iter().enumerate().map(|(i, n)| (&*n.id, i)).collect();
        let mut g = vec![vec![]; m.nodes.len()];
        for l in &m.links { let (i, j) = (at[&*l.a], at[&*l.b]); let d = distance(m.nodes[i].pos, m.nodes[j].pos); g[i].push((j, d)); if !l.one_way { g[j].push((i, d)); } }
        let mut best = vec![f64::MAX; g.len()]; best[a] = 0.0; let mut open = BTreeSet::from([(0u64, a)]);
        while let Some((_, i)) = open.pop_first() { if i == b { break; } for &(j, d) in &g[i] { if best[i] + d < best[j] - 1e-6 { best[j] = best[i] + d; open.insert(((best[j] * 1000.0) as u64, j)); } } }
        best[b]
    };
    let tiers = [SIDE, 18.0, LEAST];
    if let Ok(t) = std::env::var("PAIR") { let v: Vec<f64> = t.split(' ').map(|x| x.parse().unwrap()).collect(); let (p, q) = ([v[0], v[1], v[2]], [v[3], v[4], v[5]]);
        for side in [28.0, 18.0, 9.0, 4.0, 0.0] { println!("PAIR {side} safe {} {} fits {} {} way {:.0?}", safe(&scene, p, side), safe(&scene, q, side), fits(p, q, side), fits(q, p, side), steps(p, side, 900.0, &|at| (distance(at, q) < 40.0).then_some(q))); } return; }
    for (p, q) in again {
        let way = tiers.iter().find_map(|&side| steps(p, side, distance(p, q) * 2.5 + 200.0, &|at| (distance(at, q) < 40.0).then_some(q)).map(|w| (side, w)));
        match way { Some((side, w)) => { println!("  instead ({side}) {w:.0?}"); corner(mesh, &w, &mut ids); } None => println!("  no other way {p:.0?} -> {q:.0?}") }
    }
    // Crossings one wants (`x y z x y z;...`), in every round.
    for t in std::env::var("WANT").unwrap_or_default().split(';').filter(|t| !t.trim().is_empty()) {
        let v: Vec<f64> = t.split_whitespace().map(|x| x.parse().unwrap()).collect(); let (p, q) = ([v[0], v[1], v[2]], [v[3], v[4], v[5]]);
        match tiers.iter().find_map(|&side| steps(p, side, distance(p, q) * 1.7 + 60.0, &|at| (distance(at, q) < 40.0).then_some(q)).map(|w| (side, w))) { Some((side, w)) => { println!("  wanted ({side}) {w:.0?}"); corner(mesh, &w, &mut ids); } None => println!("  wanted, no way {p:.0?} -> {q:.0?}") }
    }
    // (After the first round only what was tried and does not hold comes out.)
    let later = std::env::var("LATER").is_ok();
    // Stones that touch, and that are joined only a long way round.
    let mut pairs: Vec<(f64, P3, P3)> = vec![]; let all: Vec<P3> = mesh.nodes.iter().map(|n| n.pos).filter(|p| rim(*p)).collect();
    for (i, p) in all.iter().enumerate() { for q in &all[..i] { let d = distance(*p, *q); if d < 280.0 && !later { pairs.push((d, *p, *q)); } } }
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (d, p, q) in pairs {
        let at = |m: &Mesh, p: P3| m.nodes.iter().position(|n| distance(n.pos, p) < 0.5).unwrap(); let (i, j) = (at(mesh, p), at(mesh, q));
        if far(mesh, i, j).max(far(mesh, j, i)) < d * 2.2 + 150.0 { continue; }
        if let Some((side, w)) = tiers.iter().find_map(|&side| steps(p, side, d * 1.7 + 60.0, &|at| (distance(at, q) < 40.0).then_some(q)).map(|w| (side, w))) { println!("  also ({side}) {w:.0?}"); corner(mesh, &w, &mut ids); }
    }
    // Wherever one can be there is a node he gets to: in the deep, in every strip and corner lower than what is beside it.
    let mut lost = 0; let mut had = HashSet::new();
    let both = |p: P3, q: P3| fits(p, q, 0.0) && fits(q, p, 0.0);
    let cell = |p: P3| ((p[0] / 16.0).round() as i64, (p[1] / 24.0).round() as i64, (p[2] / 16.0).round() as i64);
    let (mut best, mut from, mut open): (HashMap<_, (f64, P3)>, HashMap<_, _>, BTreeSet<(u64, (i64, i64, i64))>) = Default::default();
    for n in mesh.nodes.iter().filter(|_| !later) { best.insert(cell(n.pos), (0.0, n.pos)); open.insert((0, cell(n.pos))); }
    while let Some((c0, c)) = open.pop_first() {
        let (d, at) = best[&c]; if c0 > (d * 1000.0) as u64 { continue; }
        for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1)] {
            let (x, z) = ((c.0 + dx) as f64 * 16.0, (c.2 + dz) as f64 * 16.0);
            let Some(y) = scene.floor([x, at[1], z], 18.1).filter(|y| (*y - at[1]).abs() < 18.1) else { continue }; let to = [x, y, z];
            if !scene.stands(to, 37.0, 56.0, 18.0) { continue; }
            let cost = d + distance(at, to) * if scene.stands(to, 64.0, 96.0, 18.0) { 1.0 } else { 1.8 };
            let k = cell(to); if best.get(&k).is_none_or(|b| cost < b.0 - 1e-6) && both(at, to) { best.insert(k, (cost, to)); from.insert(k, c); open.insert(((cost * 1000.0) as u64, k)); }
        }
    }
    println!("{} places joined to the nodes", best.len());
    // Where one gets to from there on foot, falling too: the tops of rocks nobody gets to need no node.
    let mut gets: HashSet<_> = best.keys().copied().collect(); let mut todo: Vec<P3> = best.values().map(|b| b.1).collect();
    while let Some(at) = todo.pop() {
        let c = cell(at);
        for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1), (2, 0), (-2, 0), (0, 2), (0, -2), (3, 0), (-3, 0), (0, 3), (0, -3)] {
            let (x, z) = ((c.0 + dx) as f64 * 16.0, (c.2 + dz) as f64 * 16.0);
            let Some(y) = scene.floor([x, at[1], z], 18.1) else { continue }; let to = [x, y, z];
            if gets.contains(&cell(to)) || !scene.stands(to, 37.0, 56.0, 18.0) || !fits(at, to, 0.0) { continue; }
            gets.insert(cell(to)); todo.push(to);
        }
    }
    println!("{} places one gets to from there", gets.len());
    let gets = |p: &P3| { let c = cell(*p); (-1..=1).any(|x| (-1..=1).any(|z| (-1..=1).any(|y| gets.contains(&(c.0 + x, c.1 + y, c.2 + z))))) };
    let mut lie: Vec<P3> = std::fs::read_to_string(a.get(4).map_or("", |f| f)).unwrap_or_default().lines().map(|l| { let v: Vec<f64> = l.split(' ').map(|x| x.parse().unwrap()).collect(); [v[0], v[1], v[2]] }).filter(|p| !later && gets(p)).collect();
    lie.sort_by(|a, b| best.get(&cell(*b)).map_or(0.0, |b| b.0).total_cmp(&best.get(&cell(*a)).map_or(0.0, |b| b.0)));
    for p in lie {
        if !had.insert(((p[0] / 48.0).round() as i64, (p[1] / 60.0).round() as i64, (p[2] / 48.0).round() as i64)) { continue; }
        if mesh.nodes.iter().map(|n| n.pos).any(|n| distance(n, p) < 200.0 && both(p, n)) { continue; }
        let Some(mut c) = [(0, 0), (1, 0), (-1, 0), (0, 1), (0, -1)].iter().map(|d| { let c = cell(p); (c.0 + d.0, c.1, c.2 + d.1) }).find(|c| best.contains_key(c)) else {
            // Down, to where he gets on.
            let (mut b2, mut f2, mut o2): (HashMap<_, (f64, P3)>, HashMap<_, _>, BTreeSet<(u64, (i64, i64, i64))>) = Default::default();
            b2.insert(cell(p), (0.0, p)); o2.insert((0, cell(p))); let mut end = None;
            while let Some((_, c)) = o2.pop_first() {
                let (d, at) = b2[&c]; if best.contains_key(&c) { end = Some(c); break; } if d > 900.0 { break; }
                for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1), (2, 0), (-2, 0), (0, 2), (0, -2), (3, 0), (-3, 0), (0, 3), (0, -3)] {
                    let (x, z) = ((c.0 + dx) as f64 * 16.0, (c.2 + dz) as f64 * 16.0);
                    let Some(y) = scene.floor([x, at[1], z], 18.1) else { continue }; let to = [x, y, z];
                    if !scene.stands(to, 37.0, 56.0, 18.0) || !fits(at, to, 0.0) { continue; }
                    let cost = d + distance(at, to); let k = cell(to); if b2.get(&k).is_none_or(|b| cost < b.0 - 1e-6) { b2.insert(k, (cost, to)); f2.insert(k, c); o2.insert(((cost * 1000.0) as u64, k)); }
                }
            }
            let Some(mut c) = end else { lost += 1; println!("  lost {p:.0?}"); continue };
            let mut path = vec![best[&c].1]; let mut c1 = c; while let Some(n) = from.get(&c1).filter(|_| best[&c1].0 > 0.0) { c1 = *n; path.push(best[&c1].1); }
            let mut head = vec![b2[&c].1]; while let Some(n) = f2.get(&c).filter(|_| b2[&c].0 > 0.0) { c = *n; head.push(b2[&c].1); } head.reverse(); head.pop(); head.extend(path); let path = head;
            let mut w = vec![path[0]]; let mut i = 0;
            while i + 1 < path.len() { let j = (i + 1..path.len()).rev().find(|&j| distance(path[i], path[j]) < 300.0 && fits(path[i], path[j], 0.0)).unwrap_or(i + 1); w.push(path[j]); i = j; }
            println!("  down {w:.0?}");
            for pq in w.windows(2) {
                let round = both(pq[0], pq[1]); let had: Vec<String> = pq.iter().map(|c| mesh.nodes.iter().find(|n| distance(n.pos, *c) < 2.0).map(|n| n.id.clone()).unwrap_or_default()).collect();
                if had.iter().all(|h| !h.is_empty()) && mesh.link_between(&had[0], &had[1]).is_some() { continue; }
                corner(mesh, pq, &mut ids);
                if !round { let at = |m: &Mesh, c: P3| m.nodes.iter().find(|n| distance(n.pos, c) < 2.0).unwrap().id.clone(); let (a, b) = (at(mesh, pq[0]), at(mesh, pq[1])); let id = mesh.link_between(&a, &b).unwrap().id.clone(); let l = mesh.link_mut(&id).unwrap(); if l.a != a { std::mem::swap(&mut l.a, &mut l.b); } l.one_way = true; l.kind = LinkKind::Drop; }
            }
            continue
        };
        let mut path = vec![best[&c].1]; while let Some(n) = from.get(&c).filter(|_| best[&c].0 > 0.0) { c = *n; path.push(best[&c].1); }
        let mut w = vec![path[0]]; let mut i = 0;
        while i + 1 < path.len() { let j = (i + 1..path.len()).rev().find(|&j| distance(path[i], path[j]) < 400.0 && both(path[i], path[j])).unwrap_or(i + 1); w.push(path[j]); i = j; }
        println!("  to a node {w:.0?}"); corner(mesh, &w, &mut ids);
    }
    println!("{lost} places without a way by nodes");
    // The floor goes on all the way.
    let solid = |p: P3, q: P3| { let n = (distance(p, q) / 12.0).ceil() as usize; let mut y = p[1]; (0..=n).all(|k| { let t = k as f64 / n as f64; match scene.floor([p[0] + (q[0] - p[0]) * t, y, p[2] + (q[2] - p[2]) * t], 19.0) { Some(f) if f > y - 40.0 => { y = f; true } _ => false } }) };
    // A node by everything one goes for.
    for t in doc.get("things").unwrap().as_array().unwrap() {
        let s = |v: Option<&fio_json::Value>| v.and_then(|v| v.as_str()).unwrap_or("").to_string();
        let (ty, name) = (s(t.get("type")), s(t.get("properties").unwrap().get("name")));
        if !["playerstart", "prop_physics"].contains(&&*ty) { continue; }
        let q: Vec<f64> = t.get("pos").unwrap().as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
        let Some(y) = scene.floor([q[0], q[1], q[2]], 24.0) else { println!("{name}: no floor"); continue };
        let f = [q[0], y, q[2]];
        let both = |p: P3| [&bot].iter().all(|m| scene.fits(m, Foot { at: f, up: 0 }, Foot { at: p, up: 0 }) && scene.fits(m, Foot { at: p, up: 0 }, Foot { at: f, up: 0 }));
        let mut near: Vec<(f64, String)> = mesh.nodes.iter().filter(|n| distance(n.pos, f) < 700.0 && both(n.pos)).filter(|n| !failed(f, n.pos) && !failed(n.pos, f)).map(|n| { let wide = solid(f, n.pos) && solid(n.pos, f) && scene.fits(mesh, Foot { at: f, up: 0 }, Foot { at: n.pos, up: 0 }); (distance(n.pos, f) + if wide { 0.0 } else { 2000.0 }, n.id.clone()) }).collect();
        if near.iter().any(|n| n.0 < 2000.0) { near.retain(|n| n.0 < 2000.0); }
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        if near.first().is_some_and(|n| n.0 < 60.0) { continue; }
        if near.is_empty() { println!("{name}: {f:.0?} sees no node"); continue; }
        let id = mesh.add_node(f, &mut ids);
        for (d, n) in near.iter().take(3) { mesh.add_link(&id, n, &mut ids); let _ = d; }
        println!("{name}: a node at {f:.0?}, {} links", near.len().min(3));
    }
    // Only what is joined both ways, but for the way out of the deep.
    loop {
        let at: HashMap<String, usize> = mesh.nodes.iter().enumerate().map(|(i, n)| (n.id.clone(), i)).collect();
        let (mut to, mut back) = (vec![vec![]; at.len()], vec![vec![]; at.len()]);
        for l in &mesh.links { let (i, j) = (at[&l.a], at[&l.b]); to[i].push(j); back[j].push(i); if !l.one_way { to[j].push(i); back[i].push(j); } }
        let flood = |g: &Vec<Vec<usize>>, s: usize| { let mut had = vec![false; g.len()]; had[s] = true; let mut q = vec![s]; while let Some(n) = q.pop() { for &k in &g[n] { if !had[k] { had[k] = true; q.push(k); } } } had };
        let home = (0..to.len()).max_by_key(|&i| flood(&to, i).iter().zip(flood(&back, i)).filter(|(a, b)| **a && *b).count()).unwrap();
        let (goes, comes) = (flood(&to, home), flood(&back, home));
        let out: Vec<String> = (0..to.len()).filter(|&i| !(goes[i] && comes[i]) && !(comes[i] && deep(mesh.nodes[i].pos))).map(|i| mesh.nodes[i].id.clone()).collect();
        if out.is_empty() { break; }
        for id in out { println!("node out: {:.0?}", mesh.node(&id).unwrap().pos); mesh.remove_node(&id); }
    }
    // Straight ways the scout left out, or that went with a link that did not hold: where the way round is much longer.
    let mut pairs = vec![];
    for i in 0..mesh.nodes.len() { for j in 0..i { let d = distance(mesh.nodes[i].pos, mesh.nodes[j].pos); if d < 1000.0 && !deep(mesh.nodes[i].pos) && !deep(mesh.nodes[j].pos) { pairs.push((d, i, j)); } } }
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (mut more, mut down) = (0, 0);
    for (d, i, j) in pairs {
        let (p, q) = (mesh.nodes[i].pos, mesh.nodes[j].pos);
        let long = far(mesh, i, j).max(far(mesh, j, i));
        if long < d * 1.25 + 40.0 { continue; }
        let holds = |p: P3, q: P3| !failed(p, q) && solid(p, q) && margin(&scene, p, q, SIDE) && scene.fits(&bot, Foot { at: p, up: 0 }, Foot { at: q, up: 0 }) && scene.fits(mesh, Foot { at: p, up: 0 }, Foot { at: q, up: 0 });
        if holds(p, q) && holds(q, p) { let (a, b) = (mesh.nodes[i].id.clone(), mesh.nodes[j].id.clone()); if mesh.link_between(&a, &b).is_none() { mesh.add_link(&a, &b, &mut ids); more += 1; } }
        let _ = &mut down;
    }
    println!("{more} links more");
    println!("{} nodes, {} links", mesh.nodes.len(), mesh.links.len());
    println!("{:?}", fio_nav::save(root, &map, &nav));
}
