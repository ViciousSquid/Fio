//! grid <root> <map> x0 x1 z0 z1 y step: the floor under height y, every so many units; what is there by name with "names".
use fio_nav::*;
fn main() {
    let a: Vec<String> = std::env::args().collect(); let root = std::path::Path::new(&a[1]);
    let doc = fio_json::parse(&std::fs::read_to_string(root.join(format!("maps/{}.json", a[2]))).unwrap()).unwrap();
    let world = fio_world::World::from_level(&doc).unwrap(); let scene = Scene::of(&world, None);
    let v: Vec<f64> = a[3..9].iter().map(|x| x.parse().unwrap()).collect(); let (x0, x1, z0, z1, y, s) = (v[0], v[1], v[2], v[3], v[4], v[5]);
    print!("      z\\x"); let mut x = x0; while x <= x1 { print!("{x:>6.0}"); x += s; } println!();
    let mut z = z0; while z <= z1 { print!("{z:>9.0}"); let mut x = x0;
        while x <= x1 { match scene.floor([x, y, z], 1.0) { Some(f) => { let st = scene.stands([x, f, z], 37.0, 55.0, 18.0); print!("{:>5.0}{}", f, if st { ' ' } else { '#' }) } None => print!("     .") } x += s; }
        println!(); z += s; }
    if a.len() > 9 { for b in doc.get("brushes").unwrap().as_array().unwrap() { let g = |k: &str| -> Vec<f64> { b.get(k).unwrap().as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect() }; let (p, q) = (g("pos"), g("size"));
        if b.get("no_collision").is_some() { continue; }
        if p[0] - q[0] / 2. < x1 && p[0] + q[0] / 2. > x0 && p[2] - q[2] / 2. < z1 && p[2] + q[2] / 2. > z0 && p[1] - q[1] / 2. < y && p[1] + q[1] / 2. > y - 220. { println!("{:?} {:.0?} {:.0?} top {:.0}", b.get("name").unwrap(), p, q, p[1] + q[1] / 2.); } } }
}
