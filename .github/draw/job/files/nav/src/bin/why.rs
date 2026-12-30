//! why <root> <map> "x y z" "x y z" wide tall: going straight on from here (feet) in steps of 4: what stops a body of that size, and what the look says of the way.
use fio_nav::{body, Mesh as M};
fn main() {
    let a: Vec<String> = std::env::args().collect(); let root = std::path::Path::new(&a[1]);
    let p = |i: usize| -> [f64; 3] { let v: Vec<f64> = a[i].split(' ').map(|x| x.parse().unwrap()).collect(); [v[0], v[1], v[2]] };
    let (from, to, wide, tall) = (p(3), p(4), a[5].parse::<f64>().unwrap(), a[6].parse::<f64>().unwrap());
    let d = fio_json::parse(&std::fs::read_to_string(root.join(format!("maps/{}.json", a[2]))).unwrap()).unwrap();
    let w = fio_world::World::from_level(&d).unwrap(); let scene = fio_nav::scene::Scene::of(&w, None); let live = &scene;
    let mut mesh: M = fio_nav::load(root, &format!("maps/{}.json", a[2])).unwrap().unwrap().meshes[0].clone(); mesh.wide = wide; mesh.tall = tall;
    let y = body::way(live, &mesh, from, to, true); println!("look: clear {} over {} width {:.0} at {:.0?} stopped {:.0?} by {}", y.clear, y.over, y.width, y.narrow_at, y.stopped_at, y.stopped_by);
    let l = ((to[0] - from[0]).powi(2) + (to[2] - from[2]).powi(2)).sqrt(); let (dx, dz) = ((to[0] - from[0]) / l, (to[2] - from[2]) / l); let mut h = from[1];
    for i in 0..(l / 4.0) as i32 + 1 { let r = i as f64 * 4.0;
        let row: String = (-8..=8).map(|s| { let s = s as f64 * 8.0; let at = [from[0] + dx * r - dz * s, h, from[2] + dz * r + dx * s]; if body::stands(live, at, wide, tall, 18.0) { '.' } else { '#' } }).collect();
        let at = [from[0] + dx * r, h, from[2] + dz * r]; let g = body::floor(live, at, 18.1); if let Some(g) = g { h = g; }
        println!("{r:4.0} floor {h:.0} {row}"); }
}
