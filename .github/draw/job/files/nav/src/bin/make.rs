//! make <root with maps/> <map>: scouts it, both kinds, and saves the navigation. Then what is said of it.
use fio_nav::{scout::starts_of, Navigation, Scene, Scout};
use std::io::Write;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let root = std::path::Path::new(&a[1]);
    let file = format!("maps/{}.json", a[2]);
    let text = std::fs::read_to_string(root.join(&file)).unwrap();
    let world = fio_world::World::from_level(&fio_json::parse(&text).unwrap()).unwrap();
    let mut assets = fio_sim::assets::Assets::new(root);
    let mut scene = Scene::of(&world, None);
    scene.furnish(fio_sim::model_collision::furniture(&world, &mut assets));
    let mut nav = Navigation::default();
    let mut ids = fio_format::ids::OsUuids::default();
    for at in 0..nav.meshes.len() {
        let body = nav.meshes[at].clone();
        let starts = starts_of(&world, &scene, body.flies());
        let n = starts.len();
        let mut scout = Scout::new(&scene, &body, starts);
        let mut been = Vec::new();
        while let Some(s) = scout.step() { been.push(s.foot); }
        let left = scout.leave(&mut nav.meshes[at], &mut ids);
        println!("{} {}: {n} starts, {} spots, {} nodes, {} links, full {}", a[2], body.name, been.len(), left.nodes, left.links, left.full);
        let mut f = std::fs::File::create(root.join(format!("{}_{}_spots.txt", a[2], body.name))).unwrap();
        for s in &been { writeln!(f, "{:.0} {:.0} {:.0}", s.at[0], s.at[1], s.at[2]).unwrap(); }
        let not = fio_nav::missed::missed(&fio_nav::missed::things_of(&world), &scene, &body, &been);
        for t in fio_nav::missed::told(&nav, &body.id, &not).iter() { println!("   {} {}", t.title, t.detail); }
        for q in not.iter().filter(|q| q.squares.len() > 3) { println!("   MISS {:.0?} storey {} squares {} matters {} things {} {}", q.at, q.storey, q.squares.len(), q.matters, q.things, q.why); }
    }
    scene.note_volumes(&Navigation::default(), &mut nav);
    println!("{:?}", fio_nav::save(root, &file, &nav));
    let more = fio_nav::suggest::suggest(&nav, &scene, &[], &[]);
    for s in more { println!("SUGGEST {:?}: {} | {}", s.kind, s.title, s.detail); }
}
