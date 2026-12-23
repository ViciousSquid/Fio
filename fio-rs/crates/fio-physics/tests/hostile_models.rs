//! Model files that are damaged, or made to do harm.

use fio_physics::{collision_file, model_mesh};

fn random() -> impl FnMut(usize) -> usize {
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    move |n| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n.max(1) as u64) as usize
    }
}

#[test]
fn damaged_models_and_collision_files_do_no_harm() {
    let mut any = random();
    let obj = "# fio:up=z\n# fio:scale=2.5e1\nv 0 0 0\nv 16 0 0\nv 0 16 0\nv 0 0 16\nvn 0 1 0\nvt 0 0\n\
               usemtl a\nf 1/1/1 2/1/1 3/1/1\nf -1 -2 -3\nf 1 2 4\nf 2 3 4\n";
    let pieces = r#"{"version": 1, "pieces": [{"points": [[0,0,0],[16,0,0],[0,16,0],[0,0,16],[1e3,2,-5]]}]}"#;
    let words = ["1e308", "-1e308", "nan", "inf", "1e-320", "99999999999999999999", "-9", "/", "\n", "[", "{", "\"", "é", "0"];
    let began = std::time::Instant::now();
    let mut n = 0;
    while began.elapsed().as_secs() < 20 && n < 60_000 {
        let whole = if n % 2 == 0 { obj } else { pieces };
        let mut t = whole.to_string();
        for _ in 0..1 + any(4) {
            let at = any(t.len());
            let (at, word) = ((0..=at).rev().find(|&i| t.is_char_boundary(i)).unwrap(), words[any(words.len())]);
            let end = (at + any(3)..).find(|&i| i >= t.len() || t.is_char_boundary(i)).unwrap().min(t.len());
            t.replace_range(at..end, word);
        }
        let one = std::time::Instant::now();
        if n % 2 == 0 {
            let mesh = model_mesh::model_mesh("a.obj", t.as_bytes());
            let _ = model_mesh::simple_collision(None, mesh.as_ref());
        } else if let Ok(p) = collision_file::parse_pieces(t.as_bytes()) {
            let _ = model_mesh::simple_collision(p.as_deref(), None);
        }
        assert!(one.elapsed().as_secs() < 5, "{:?} for {t}", one.elapsed());
        n += 1;
    }
    println!("{n} files");
}
