//! What a scout makes of maps: `cargo run --release -p fio-sim --example
//! scout_report -- maps/a.json ...`. A line for each map and kind of body,
//! and where the largest floors are that it did not get to. `--draw=FOLDER`:
//! what there is to draw of it, as JSON. `--play`: as Play has a map scouted
//! by itself, and how long that takes on the simulation's thread and off it.
use fio_format::ids::SeqUuids;
use fio_nav::scout::starts_of;
use fio_nav::suggest::suggest;
use fio_nav::{Foot, LinkKind, Navigation, Scene, Scout};
use fio_world::World;
use std::collections::{HashMap, HashSet, VecDeque};

fn played(file: &str) {
    let text = std::fs::read_to_string(file).expect("a map");
    let mut world = World::from_level(&fio_json::parse(&text).expect("JSON")).expect("a map");
    let Some(mut s) = fio_sim::PlaySession::start(&mut world) else { return println!("{file}: no Player Start") };
    let began = std::time::Instant::now();
    let Some(order) = s.nav_order(&world) else { return println!("{file}: nobody needs a mesh ({:.1} ms)", began.elapsed().as_secs_f64() * 1e3) };
    println!("{file}: the map read in {:.1} ms", began.elapsed().as_secs_f64() * 1e3);
    let began = std::time::Instant::now();
    order.run(&Default::default(), |made| {
        let at = began.elapsed().as_secs_f64();
        let give = std::time::Instant::now();
        s.give_meshes(&world, std::slice::from_ref(&made.mesh));
        let give = give.elapsed().as_secs_f64() * 1e3;
        let more = if made.left.full { ", not all of it" } else { "" };
        println!("  {} after {at:.2} s: {} nodes, {} links from {} places{more}; given in {give:.1} ms; {} floors not reached", made.mesh.name, made.mesh.nodes.len(), made.mesh.links.len(), made.places, made.missed.iter().filter(|m| m.matters).count());
    });
}

fn main() {
    let (told, files): (Vec<String>, Vec<String>) = std::env::args().skip(1).partition(|a| a.starts_with("--"));
    let draw = told.iter().find_map(|a| a.strip_prefix("--draw="));
    let bare = told.iter().any(|a| a == "--bare");
    if told.iter().any(|a| a == "--play") {
        return files.iter().for_each(|f| played(f));
    }
    let mut assets = fio_sim::assets::Assets::new(&fio_sim::assets::default_project_root());
    for file in files {
        let name = file.rsplit('/').next().unwrap_or_default().trim_end_matches(".json").to_string();
        let text = std::fs::read_to_string(&file).expect("a map");
        let world = World::from_level(&fio_json::parse(&text).expect("JSON")).expect("a map");
        let mut scene = Scene::of(&world, None);
        if bare {
            scene.solids.iter_mut().for_each(|s| s.service = None);
        } else {
            scene.furnish(fio_sim::model_collision::furniture(&world, &mut assets));
        }
        let kinds = fio_nav::Kinds::of(&world);
        println!("{name}: walkers {}, flyers {}", kinds.walkers, kinds.flyers);
        for kind in ["Walkers", "Flyers"] {
            let mut nav = Navigation::default();
            let at = nav.meshes.iter().position(|m| m.name == kind).expect("a mesh");
            let body = nav.meshes[at].clone();
            let starts = starts_of(&world, &scene, body.flies());
            let count = starts.len();
            let began = std::time::Instant::now();
            let mut scout = Scout::new(&scene, &body, starts);
            let mut been: Vec<Foot> = Vec::new();
            while let Some(s) = scout.step() {
                been.push(s.foot);
            }
            let went = began.elapsed().as_secs_f64();
            let left = scout.leave(&mut nav.meshes[at], &mut SeqUuids::default());
            let took = began.elapsed().as_secs_f64();
            scene.note_volumes(&Navigation::default(), &mut nav);
            let m = &nav.meshes[at];
            // Its spots that see a node.
            let sees = |f: &Foot| {
                let mut near: Vec<_> = m.nodes.iter().filter(|n| n.up == f.up).map(|n| (fio_nav::distance(n.pos, f.at), n)).filter(|n| n.0 < 1500.0).collect();
                near.sort_by(|a, b| a.0.total_cmp(&b.0));
                near.iter().take(8).any(|n| scene.fits(m, *f, n.1.foot()))
            };
            let some: Vec<&Foot> = been.iter().step_by((been.len() / 1500).max(1)).collect();
            let seen = 100.0 * some.iter().filter(|f| sees(f)).count() as f64 / some.len().max(1) as f64;
            let of = |k: LinkKind| m.links.iter().filter(|l| l.kind == k).count();
            let began = std::time::Instant::now();
            let not = fio_nav::missed::missed(&fio_nav::missed::things_of(&world), &scene, &body, &been);
            for t in fio_nav::missed::told(&nav, &m.id, &not) {
                println!("      told: {} {}", t.title, t.detail);
            }
            println!("      told in {:.2}s", began.elapsed().as_secs_f64());
            let up = m.nodes.iter().filter(|n| n.up != 0).count();
            let more = suggest(&nav, &scene, &[], &[]);
            println!("{name:<26} {kind:<7} starts {count:>2} spots {:>6} nodes {:>4} (turned {up}) links {:>4}: walk {} door {} drop {} mover {} portal {}  seen {seen:.0}%  {took:.2}s (over the map {went:.2})  suggestions {}",
                been.len(), left.nodes, left.links, of(LinkKind::Walk), of(LinkKind::Door), of(LinkKind::Drop), of(LinkKind::Mover), of(LinkKind::Portal), more.len());
            let mut titles: HashMap<String, usize> = HashMap::new();
            for s in &more {
                *titles.entry(format!("{:?}: {}", s.kind, s.short)).or_default() += 1;
            }
            for (t, n) in titles {
                println!("      {n} x {t}");
            }
            detours(&nav, &m.id, &scene, &been);
            if let Some(folder) = draw {
                let solids: Vec<_> = scene.solids().iter().map(|s| format!("[{:?},{:?}]", s.lo, s.hi)).collect();
                let lost: Vec<_> = not.iter().filter(|n| n.matters).map(|n| format!("[{:?},{:?}]", n.words(), n.squares)).collect();
                let nodes: Vec<_> = m.nodes.iter().map(|n| format!("[{:?},{}]", n.pos, n.up)).collect();
                let at = |id: &str| m.nodes.iter().position(|n| n.id == id).unwrap();
                let links: Vec<_> = m.links.iter().map(|l| format!("[{},{},{:?}]", at(&l.a), at(&l.b), format!("{:?}", l.kind))).collect();
                let spots: Vec<_> = been.iter().map(|f| format!("[{:?},{}]", f.at, f.up)).collect();
                let all = format!(r#"{{"solids":[{}],"not":[{}],"nodes":[{}],"links":[{}],"spots":[{}]}}"#, solids.join(","), lost.join(","), nodes.join(","), links.join(","), spots.join(","));
                std::fs::write(format!("{folder}/{name}_{kind}.json"), all).expect("a folder to write in");
            }
            if kind == "Walkers" {
                missed(&scene, &body, &been);
            }
        }
    }
}

/// Floors a body could stand on that it did not get to, the largest first.
fn missed(scene: &Scene, body: &fio_nav::Mesh, been: &[Foot]) {
    let g = 32.0;
    let square = |p: [f64; 3]| ((p[0] / g).round() as i64, (p[1] / 24.0).round() as i64, (p[2] / g).round() as i64);
    let had: HashSet<(i64, i64, i64)> = been.iter().filter(|f| f.up == 0).map(|f| square(f.at)).collect();
    let near = |s: (i64, i64, i64)| (-1..=1).any(|x| (-1..=1).any(|y| (-1..=1).any(|z| had.contains(&(s.0 + x, s.1 + y, s.2 + z)))));
    let mut free: HashSet<(i64, i64, i64)> = HashSet::new();
    let mut all = 0;
    for s in scene.solids().iter().filter(|s| !s.is_door && !s.is_mover) {
        let (lo, hi) = (s.lo, s.hi);
        if (hi[0] - lo[0]) * (hi[2] - lo[2]) > 1.0e8 {
            continue;
        }
        let (mut x, top) = ((lo[0] / g).ceil() * g, hi[1]);
        while x <= hi[0] {
            let mut z = (lo[2] / g).ceil() * g;
            while z <= hi[2] {
                let f = scene.floor_of([x, top, z].into(), 1.0);
                if let Some(f) = f.filter(|f| (f.at[1] - top).abs() < 2.0 && scene.stands(*f, body.wide, body.tall, body.step_up)) {
                    all += 1;
                    let q = square(f.at);
                    if !near(q) {
                        free.insert(q);
                    }
                }
                z += g;
            }
            x += g;
        }
    }
    let mut parts: Vec<Vec<(i64, i64, i64)>> = Vec::new();
    while let Some(&s) = free.iter().next() {
        free.remove(&s);
        let (mut part, mut queue) = (vec![s], VecDeque::from([s]));
        while let Some(s) = queue.pop_front() {
            for (x, z) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                for y in -1..=1 {
                    let n = (s.0 + x, s.1 + y, s.2 + z);
                    if free.remove(&n) {
                        part.push(n);
                        queue.push_back(n);
                    }
                }
            }
        }
        parts.push(part);
    }
    let not: usize = parts.iter().map(Vec::len).sum();
    println!("      floor not reached: {:.0}% of {all} places, {} parts", 100.0 * not as f64 / (all.max(1)) as f64, parts.len());
    parts.sort_by_key(|p| std::cmp::Reverse(p.len()));
    // Under a roof, or on one?
    let covered = |p: &Vec<(i64, i64, i64)>| {
        let over = |s: &(i64, i64, i64)| {
            let at = [s.0 as f64 * g, s.1 as f64 * 24.0 + 30.0, s.2 as f64 * g];
            scene.solids().iter().any(|b| b.lo[1] >= at[1] && b.lo[0] <= at[0] && b.hi[0] >= at[0] && b.lo[2] <= at[2] && b.hi[2] >= at[2])
        };
        100 * p.iter().filter(|s| over(s)).count() / p.len()
    };
    for p in parts.iter().take(6) {
        print!("        {}% under a roof:", covered(p));
        let mid = |k: fn(&(i64, i64, i64)) -> i64| p.iter().map(k).sum::<i64>() as f64 / p.len() as f64;
        println!("        {:>5} places round ({:.0}, {:.0}, {:.0})", p.len(), mid(|s| s.0) * g, mid(|s| s.1) * 24.0, mid(|s| s.2) * g);
    }
}

/// The way by the mesh against the shortest one over the places it was at.
fn detours(nav: &Navigation, id: &str, scene: &Scene, been: &[Foot]) {
    let m = nav.meshes.iter().find(|m| m.id == id).unwrap();
    let some: Vec<Foot> = been.iter().copied().filter(|f| f.up == been[0].up).collect();
    let n = some.len();
    if n < 30 || n > 3000 { return }
    let mut next: Vec<Vec<(usize, f64)>> = vec![Vec::new(); n];
    for i in 0..n { for j in 0..n {
        let d = fio_nav::distance(some[i].at, some[j].at);
        if i != j && d < 75.0 && scene.way(m, some[i], some[j]).clear { next[i].push((j, d)); }
    } }
    let (mut ratios, mut none, mut all) = (Vec::new(), 0, 0);
    for k in 0..12 {
        let a = (k * 7919 + 3) % n;
        let mut dist = vec![f64::MAX; n];
        dist[a] = 0.0;
        let mut open = std::collections::BTreeSet::from([(0u64, a)]);
        while let Some((_, i)) = open.pop_first() {
            for &(j, d) in &next[i] {
                if dist[i] + d < dist[j] - 1e-6 { dist[j] = dist[i] + d; open.insert(((dist[j] * 1000.0) as u64, j)); }
            }
        }
        for l in 0..25 {
            let b = (l * 104729 + k * 31 + 11) % n;
            if dist[b] == f64::MAX || dist[b] < 200.0 { continue }
            all += 1;
            match fio_nav::route(nav, id, some[a], some[b], scene) {
                Some(r) => ratios.push(r.length / dist[b]),
                None => none += 1,
            }
        }
    }
    ratios.sort_by(f64::total_cmp);
    if ratios.is_empty() { return }
    let q = |p: f64| ratios[((ratios.len() - 1) as f64 * p) as usize];
    println!("      routes: {all} tried, {none} not found; length against the shortest: half under {:.2}, nine in ten under {:.2}, worst {:.2}", q(0.5), q(0.9), q(1.0));
}
