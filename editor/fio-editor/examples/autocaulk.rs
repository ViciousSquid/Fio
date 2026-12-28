//! Autocaulk on a map file, with no window and nothing drawn:
//! `cargo run --release -p fio-editor --example autocaulk -- in.json out.json [see-through texture ...]`.
//! (`fio-app --autocaulk in.json out.json` finds the textures with holes by
//! itself.)
//!
//! `CLIP=1` adds collision clip brushes first, `CLIP=only` does nothing else.
//!
//! `LAMPS=1` gives the same light with less overlap, `LAMPS=only` does nothing
//! else.
//!
//! `GIVE_BACK=0` leaves faces that have nodraw already as they are, though
//! they can be seen.
//!
//! `PICTURE=shape.ppm` writes the shape it finds, `ONLY=1` stops there.

use fio_editor::Editor;

fn main() {
    let mut args = std::env::args().skip(1);
    let (Some(from), Some(to)) = (args.next(), args.next()) else {
        eprintln!("autocaulk in.json out.json [see-through texture ...]");
        std::process::exit(2);
    };
    let cx = fio_entities::EntityContext::deterministic();
    let mut ed = Editor::open(&from, fio_editor::default_registry(None), cx).expect("the map");
    ed.see_through_textures = args.collect();
    let start = std::time::Instant::now();
    let clip = std::env::var("CLIP").unwrap_or_default();
    if !clip.is_empty() {
        let plan = std::sync::Arc::new(ed.clip_job().work(&|_| {}));
        let r = ed.apply_clipping(&plan);
        println!("{}\n{r:?} {:.2} s", r.text(), start.elapsed().as_secs_f64());
        if clip == "only" {
            return ed.save_as(&to).expect("saved");
        }
    }
    let job = ed.caulk_job_with(std::env::var("GIVE_BACK").as_deref() != Ok("0"));
    println!("gathered {:.2} s", start.elapsed().as_secs_f64());
    let plan = std::sync::Arc::new(job.work(&|t| {
        use fio_editor::autocaulk::Told;
        match t {
            Told::Found { .. } => {}
            t => println!("{t:?} {:.2} s", start.elapsed().as_secs_f64()),
        }
    }));
    println!("worked out {:.2} s", start.elapsed().as_secs_f64());
    if let Ok(how) = std::env::var("LAMPS") {
        let lamps = std::sync::Arc::new(ed.lamp_job().work(&plan));
        println!("{} {:.2} s", ed.apply_lamps(&lamps).text(), start.elapsed().as_secs_f64());
        if how == "only" {
            return ed.save_as(&to).expect("saved");
        }
    }
    let p = &plan.picture;
    println!("inside {:.1}% of {}x{}", p.share() * 100.0, p.w, p.h);
    if let Ok(to) = std::env::var("PICTURE") {
        let dots = p.drawn([p.w, p.h], 3.0, [[63, 163, 77], [168, 90, 16], [0, 0, 0], [17, 21, 28]]);
        let head = format!("P6 {} {} 255\n", p.w, p.h);
        std::fs::write(to, [head.as_bytes(), dots.concat().as_slice()].concat()).expect("the picture");
    }
    for at in std::env::var("AT").iter().flat_map(|a| a.split(' ')) {
        let v: Vec<f64> = at.split(',').filter_map(|v| v.parse().ok()).collect();
        println!("{at}: {}", plan.tell_of(fio_math::DVec3::new(v[0], v[1], v[2])));
    }
    if std::env::var("ONLY").is_ok() {
        return;
    }
    let r = ed.apply_caulk(&plan);
    println!("{}\n{r:#?}\n{:.2} s", r.text(), start.elapsed().as_secs_f64());
    ed.save_as(&to).expect("saved");
}
