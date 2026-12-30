//! out <root> <map> "x y z outy; ...": a player let go there, then all 8 ways with jump held, each way with some turning: who gets his feet over outy.
use fio_sim::{input::{Keys, TickInput}, session::PlaySession};
fn main() {
    let a: Vec<String> = std::env::args().collect(); let root = std::path::Path::new(&a[1]);
    let doc = fio_json::parse(&std::fs::read_to_string(root.join(format!("maps/{}.json", a[2]))).unwrap()).unwrap();
    let mut w = fio_world::World::from_level(&doc).unwrap(); let mut s = PlaySession::start(&mut w).unwrap();
    s.players.vitals.god_mode = true; for _ in 0..30 { s.step(&mut w, &TickInput::default()); }
    let k = [Keys::W, Keys::W | Keys::D, Keys::D, Keys::D | Keys::S, Keys::S, Keys::S | Keys::A, Keys::A, Keys::A | Keys::W];
    for p in a[3].split(';') { let v: Vec<f64> = p.split_whitespace().map(|x| x.parse().unwrap()).collect();
        let mut fell = [0.0; 3]; let mut ways = 0; let mut ends = vec![];
        for (n, one) in k.iter().enumerate() { for two in [n, (n + 1) % 8, (n + 7) % 8, (n + 2) % 8, (n + 6) % 8] {
            s.players[0].body.pos = fio_math::Vec3::new(v[0] as f32, v[1] as f32, v[2] as f32); s.players[0].body.velocity = fio_math::Vec3::ZERO;
            for _ in 0..90 { s.step(&mut w, &TickInput::default()); }
            let q = s.players[0].body.pos; fell = [q.x, q.y, q.z];
            let mut best = -1e9f32; let mut end = q;
            for t in 0..420 { let keys = if t / 60 % 2 == 0 { *one } else { k[two] }; s.step(&mut w, &TickInput { keys: keys | Keys::SPACE, ..Default::default() }); let y = s.players[0].body.pos.y; if t > 60 && y > best { best = y; end = s.players[0].body.pos; } }
            if f64::from(best) > v[3] { ways += 1; } else if ends.len() < 3 { ends.push(format!("{:.0} {:.0} {:.0}", end.x, end.y, end.z)); }
        } }
        println!("{p}: settled at {fell:.0?}; {ways} of 40 ways lead over {}; some ends {ends:?}", v[3]); }
}
