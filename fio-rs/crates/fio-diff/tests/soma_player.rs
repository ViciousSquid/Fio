//! Soma meeting the player, against the Python reference, call by call.
//!
//! `diff/python/emit_soma_player_fixtures.py` plays small maps
//! (`diff/maps/soma_player_*.json`: walking into light drums and a book,
//! running into a barrel that topples and a ball, a heavy drum walked into,
//! one holding the player against a wall (`_pinned`), a heavy ball crushing
//! the player there and another shoving them in the open, a heavy drum
//! dropped on the player, a
//! raft ridden and a ball slid off, a held and a carried drum, a crowd of
//! small bodies, a wall-gravity volume) and records every call of
//! `player_colliders`, `_player_push`, `_player_clear` and `_player_after`:
//! Soma's rows and columns, the player and what `_sync` would find written
//! before; what changed, the entity writes and the colliders returned
//! after. Each call is loaded into a Rust `Soma` (on the grid the map gives
//! a Rust Play session) and the port called on it; every float is compared
//! bit for bit (a zero's sign aside), and the report names the first call
//! and value where Rust leaves Python. Besides: `_overlap_player` on
//! hand-picked boxes (both paths), `_player_in_wall`, `_transform`, the ball
//! proxy's faces and `ball_planes`' keys.

use std::collections::BTreeMap;

use fio_diff::{load_world, workspace_root};
use fio_json::Value;
use fio_math::Vec3;
use fio_physics::player::Player;
use fio_physics::rigid::Quat;
use fio_physics::soma::player::{ball_key, PlayerAxes, Proxy, BALL_FACES};
use fio_physics::soma::{BodyDesc, Soma, SyncWrite};
use fio_physics::SpatialGrid;
use fio_sim::PlaySession;

type State = BTreeMap<String, Value>;

fn f(v: &Value) -> f64 {
    v.as_f64().unwrap_or_else(|| panic!("not a number: {v:?}"))
}
fn arr(v: &Value) -> &Vec<Value> {
    v.as_array().unwrap_or_else(|| panic!("not an array: {v:?}"))
}
fn v3(v: &Value) -> [f64; 3] {
    let a = arr(v);
    [f(&a[0]), f(&a[1]), f(&a[2])]
}
fn v4(v: &Value) -> [f64; 4] {
    let a = arr(v);
    [f(&a[0]), f(&a[1]), f(&a[2]), f(&a[3])]
}
fn b(v: &Value) -> bool {
    v.as_bool().unwrap_or_else(|| f(v) != 0.0)
}
fn get<'a>(v: &'a Value, k: &str) -> &'a Value {
    v.get(k).unwrap_or_else(|| panic!("no {k}"))
}
fn col<'a>(s: &'a State, k: &str) -> &'a Vec<Value> {
    arr(s.get(k).unwrap_or_else(|| panic!("no column {k}")))
}

/// Bits equal, or both zero, or both NaN.
fn same(a: f64, b: f64) -> bool {
    a.to_bits() == b.to_bits() || (a == 0.0 && b == 0.0) || (a.is_nan() && b.is_nan())
}

/// The columns patched row by row (`_patch` in the emitter).
const COLUMNS: [&str; 20] = [
    "x", "q", "v", "w", "still", "awake", "kinematic", "held", "tier", "inactive", "support", "quiet",
    "blame", "synced_pos", "synced_turn", "origin", "proxy", "intact", "prev_x", "prev_q",
];

/// `state` patched by `patch` (see the emitter's `_patch`).
fn apply(state: &mut State, patch: &Value) {
    let Value::Object(map) = patch else { panic!("patch is not an object") };
    for (k, v) in map.iter() {
        let k = k.as_str();
        let rows = v.get("rows").filter(|_| COLUMNS.contains(&k));
        match (rows, state.get_mut(k)) {
            (Some(rows), Some(Value::Array(column))) => {
                for (r, val) in arr(rows).iter().zip(arr(get(v, "vals"))) {
                    column[f(r) as usize] = val.clone();
                }
            }
            _ => {
                state.insert(k.to_string(), v.clone());
            }
        }
    }
}

fn desc() -> BodyDesc {
    BodyDesc {
        origin: [0.0; 3],
        rotation: Some([0.0; 3]),
        local_centre: [0.0; 3],
        local_half: [1.0; 3],
        rolls: false,
        topples: false,
        round: false,
        mass: 20.0,
        bounciness: 0.0,
        falls: true,
        coarse: false,
        angular_damping: 0.0,
        drop_spin: [0.0; 3],
        friction: 0.5,
        linear_damping: 0.0,
        solid: true,
        physics_enabled: true,
        inactive: false,
        tier: 0,
        mesh: None,
        faces: None,
    }
}

fn proxy_of(v: &Value) -> Option<Proxy> {
    if v.is_null() {
        return None;
    }
    let a = arr(v);
    Some(Proxy {
        size: v3(&a[0]),
        ball: (!a[1].is_null()).then(|| f(&a[1])),
        transform: (!a[2].is_null()).then(|| {
            let t = arr(&a[2]);
            std::array::from_fn(|k| f(&t[k]))
        }),
        serial: 0,
    })
}

/// A Soma with the fixture's rows (static columns from `stat`, the rest
/// from `s`).
fn load_soma(stat: &Value, s: &State, gravity: f64) -> Soma {
    let mut soma = Soma::new();
    soma.gravity = gravity;
    let n = arr(get(stat, "kind")).len();
    for _ in 0..n {
        soma.register(&desc());
    }
    let st = |k: &str| arr(get(stat, k));
    for i in 0..n {
        soma.rows.kind[i] = f(&st("kind")[i]) as u8;
        soma.rows.half[i] = v3(&st("half")[i]);
        soma.rows.inv_mass[i] = f(&st("inv_mass")[i]);
        soma.rows.inv_moments[i] = v3(&st("inv_moments")[i]);
        soma.rows.restitution[i] = f(&st("restitution")[i]);
        soma.mass[i] = f(&st("mass")[i]);
        soma.offset[i] = v3(&st("offset")[i]);
        soma.topples[i] = b(&st("topples")[i]);
        soma.solid[i] = b(&st("solid")[i]);
        soma.physics_enabled[i] = b(&st("physics_enabled")[i]);
        soma.drop_spin[i] = v3(&st("drop_spin")[i]);
        soma.rows.position[i] = v3(&col(s, "x")[i]);
        soma.rows.orientation[i] = v4(&col(s, "q")[i]);
        soma.rows.velocity[i] = v3(&col(s, "v")[i]);
        soma.rows.spin[i] = v3(&col(s, "w")[i]);
        soma.rows.still[i] = f(&col(s, "still")[i]);
        soma.rows.awake[i] = b(&col(s, "awake")[i]);
        soma.kinematic[i] = b(&col(s, "kinematic")[i]);
        soma.held[i] = b(&col(s, "held")[i]);
        soma.tier[i] = f(&col(s, "tier")[i]) as i8;
        soma.inactive[i] = b(&col(s, "inactive")[i]);
        soma.support[i] = f(&col(s, "support")[i]) as i64;
        soma.quiet[i] = b(&col(s, "quiet")[i]);
        soma.blame[i] = b(&col(s, "blame")[i]);
        soma.set_synced(i, v3(&col(s, "synced_pos")[i]), v3(&col(s, "synced_turn")[i]));
        soma.origin[i] = v3(&col(s, "origin")[i]);
        soma.proxy[i] = proxy_of(&col(s, "proxy")[i]);
    }
    let p = arr(get_s(s, "paxes"));
    soma.player_axes = PlayerAxes { up: f(&p[0]) as usize, sign: f(&p[1]), a: f(&p[2]) as usize, b: f(&p[3]) as usize };
    soma.set_crush_check(b(get_s(s, "crush_check")));
    soma.player_crushed = b(get_s(s, "crushed"));
    soma
}

fn get_s<'a>(s: &'a State, k: &str) -> &'a Value {
    s.get(k).unwrap_or_else(|| panic!("no {k}"))
}

fn vec3f(v: &Value) -> Vec3 {
    let [x, y, z] = v3(v);
    Vec3::new(x as f32, y as f32, z as f32)
}

fn load_player(p: &Value) -> Player {
    let mut player = Player::new(0.0, 0.0, 0.0, true);
    player.pos = vec3f(get(p, "pos"));
    player.velocity = vec3f(get(p, "v"));
    player.push_velocity = vec3f(get(p, "pv"));
    player.half = vec3f(get(p, "half"));
    player.on_ground = b(get(p, "on_ground"));
    player
}

/// The first value of Rust's state that is not Python's, named.
fn compare(soma: &Soma, player: &Player, want: &State) -> Option<String> {
    let n = soma.len();
    let w3 = |k: &str, i: usize| v3(&col(want, k)[i]);
    for i in 0..n {
        let (sp, sr) = soma.synced(i);
        let q = soma.rows.orientation[i];
        let wq = v4(&col(want, "q")[i]);
        let floats: [(&str, &[f64], [f64; 4], usize); 8] = [
            ("x", &soma.rows.position[i], [w3("x", i)[0], w3("x", i)[1], w3("x", i)[2], 0.0], 3),
            ("q", &q, wq, 4),
            ("v", &soma.rows.velocity[i], ext(w3("v", i)), 3),
            ("w", &soma.rows.spin[i], ext(w3("w", i)), 3),
            ("synced_pos", &sp, ext(w3("synced_pos", i)), 3),
            ("synced_turn", &sr, ext(w3("synced_turn", i)), 3),
            ("origin", &soma.origin[i], ext(w3("origin", i)), 3),
            ("still", &[soma.rows.still[i]], [f(&col(want, "still")[i]), 0.0, 0.0, 0.0], 1),
        ];
        for (name, got, want, len) in floats {
            if (0..len).any(|k| !same(got[k], want[k])) {
                return Some(format!("row {i} {name}: {:?}, Python {:?}", &got[..len], &want[..len]));
            }
        }
        let flags = [
            ("awake", soma.rows.awake[i]),
            ("kinematic", soma.kinematic[i]),
            ("held", soma.held[i]),
            ("inactive", soma.inactive[i]),
            ("quiet", soma.quiet[i]),
            ("blame", soma.blame[i]),
        ];
        for (name, got) in flags {
            if got != b(&col(want, name)[i]) {
                return Some(format!("row {i} {name}: {got}, Python {}", !got));
            }
        }
        if soma.support[i] != f(&col(want, "support")[i]) as i64 {
            return Some(format!("row {i} support: {}, Python {:?}", soma.support[i], col(want, "support")[i]));
        }
        let wp = proxy_of(&col(want, "proxy")[i]);
        let proxy_same = match (soma.proxy[i], wp) {
            (None, None) => true,
            (Some(a), Some(b)) => {
                a.size.iter().zip(b.size).all(|(x, y)| same(*x, y))
                    && a.ball.map(f64::to_bits) == b.ball.map(f64::to_bits)
                    && match (a.transform, b.transform) {
                        (None, None) => true,
                        (Some(s), Some(t)) => s.iter().zip(t).all(|(x, y)| same(*x, y)),
                        _ => false,
                    }
            }
            _ => false,
        };
        if !proxy_same {
            return Some(format!("row {i} proxy: {:?}, Python {wp:?}", soma.proxy[i]));
        }
    }
    if soma.crush_check() != b(get_s(want, "crush_check")) {
        return Some(format!("crush_check {}", soma.crush_check()));
    }
    if soma.player_crushed != b(get_s(want, "crushed")) {
        return Some(format!("player_crushed {}", soma.player_crushed));
    }
    let p = get_s(want, "player");
    for (name, got) in [("pos", player.pos), ("v", player.velocity)] {
        let w = v3(get(p, name));
        let g = [got.x as f64, got.y as f64, got.z as f64];
        if (0..3).any(|k| !same(g[k], w[k])) {
            return Some(format!("player {name}: {g:?}, Python {w:?}"));
        }
    }
    None
}

fn ext(v: [f64; 3]) -> [f64; 4] {
    [v[0], v[1], v[2], 0.0]
}

/// The entity writes as Python lists them, sorted: `(kind, row, value)`.
fn rust_writes(writes: &[SyncWrite]) -> Vec<(String, usize, [f64; 3])> {
    let mut out = Vec::new();
    for w in writes {
        if let Some(p) = w.pos {
            out.push(("pos".to_string(), w.row, p));
        }
        if let Some(t) = w.turn {
            out.push(("turn".to_string(), w.row, t));
        }
    }
    out.sort_by(|a, b| (a.0.as_str(), a.1).cmp(&(b.0.as_str(), b.1)));
    out
}

fn python_writes(v: &Value) -> Vec<(String, usize, [f64; 3])> {
    let mut out: Vec<_> = arr(v)
        .iter()
        .map(|w| {
            let a = arr(w);
            (a[0].as_str().unwrap().to_string(), f(&a[1]) as usize, v3(&a[2]))
        })
        .collect();
    out.sort_by(|a, b| (a.0.as_str(), a.1).cmp(&(b.0.as_str(), b.1)));
    out
}

/// One fixture's calls: the first divergence, or `None`; and how many
/// calls were compared.
fn replay(doc: &Value, grid: &SpatialGrid) -> (Option<String>, usize) {
    let stat0 = get(doc, "static");
    let gravity = f(get(doc, "gravity"));
    let mut last = State::new();
    let mut count = 0;
    for call in arr(get(doc, "calls")) {
        let name = get(call, "fn").as_str().unwrap();
        let tick = f(get(call, "tick"));
        apply(&mut last, get(call, "in"));
        let before = last.clone();
        let mut want = before.clone();
        apply(&mut want, get(call, "out"));
        let stat = call.get("static").unwrap_or(stat0);
        let mut soma = load_soma(stat, &before, gravity);
        let mut player = load_player(get_s(&before, "player"));
        let ground = get(get_s(&before, "player"), "ground");
        let ground = (!ground.is_null()).then(|| f(ground) as usize);
        let intact_rows: Vec<(bool, bool)> = col(&before, "intact")
            .iter()
            .map(|r| {
                let a = arr(r);
                (b(&a[0]), b(&a[1]))
            })
            .collect();
        let mut intact = |row: usize| intact_rows[row];
        let mut writes = Vec::new();
        let at = format!("tick {tick} {name} (depth {})", f(get(call, "depth")));
        match name {
            "player_colliders" => {
                let mut out = Vec::new();
                soma.player_colliders(&player, &mut out);
                let ret: Vec<usize> = arr(get(call, "ret")).iter().map(|r| f(r) as usize).collect();
                if out != ret {
                    return (Some(format!("{at}: colliders {out:?}, Python {ret:?}")), count);
                }
            }
            "_player_push" => {
                // `_set_player_axes` ran just before, for the player's frame.
                let up = get(get_s(&before, "player"), "up");
                let frame = (!up.is_null()).then(|| {
                    let u = v3(up);
                    fio_physics::frame_for([-u[0], -u[1], -u[2]]).expect("a frame")
                });
                let recorded = soma.player_axes;
                soma.set_player_axes(frame.as_ref());
                if soma.player_axes != recorded {
                    return (Some(format!("{at}: axes {:?}, Python {recorded:?}", soma.player_axes)), count);
                }
                soma.player_push(&player);
            }
            "_player_clear" => soma.player_clear(grid, &player, ground, &mut intact, &mut writes),
            "_player_after" => {
                let px = before.get("prev_x").filter(|v| !v.is_null());
                let pq = before.get("prev_q").filter(|v| !v.is_null());
                let prev_x: Vec<[f64; 3]> = px.map(|v| arr(v).iter().map(v3).collect()).unwrap_or_default();
                let prev_q: Vec<Quat> = pq.map(|v| arr(v).iter().map(v4).collect()).unwrap_or_default();
                let prev = px.map(|_| (prev_x.as_slice(), prev_q.as_slice()));
                soma.player_after(grid, &mut player, ground, prev, &mut intact, &mut writes);
            }
            other => panic!("unknown call {other}"),
        }
        count += 1;
        if let Some(d) = compare(&soma, &player, &want) {
            return (Some(format!("{at}: {d}")), count);
        }
        let (rw, pw) = (rust_writes(&writes), python_writes(get(call, "writes")));
        let writes_same = rw.len() == pw.len()
            && rw.iter().zip(&pw).all(|(a, b)| a.0 == b.0 && a.1 == b.1 && (0..3).all(|k| same(a.2[k], b.2[k])));
        if !writes_same {
            return (Some(format!("{at}: writes {rw:?}, Python {pw:?}")), count);
        }
        last = want;
    }
    (None, count)
}

/// The direct calls: `_overlap_player`, `_player_in_wall`, `_transform`,
/// `_BALL_FACES`, `ball_planes` keys.
fn direct(doc: &Value, grid: &SpatialGrid) -> Option<String> {
    let d = get(doc, "direct");
    let stat = get(doc, "static");
    let rows = get(d, "rows");
    let mut s = State::new();
    let n = arr(get(stat, "kind")).len();
    let fill = |v: Value| Value::Array(vec![v; n]);
    for k in ["v", "w"] {
        s.insert(k.into(), fill(Value::Array(vec![Value::Float(0.0); 3])));
    }
    for k in ["synced_pos", "synced_turn", "origin"] {
        s.insert(k.into(), fill(Value::Array(vec![Value::Float(0.0); 3])));
    }
    for k in ["still", "tier", "support"] {
        s.insert(k.into(), fill(Value::Float(0.0)));
    }
    for k in ["awake", "kinematic", "held", "inactive", "quiet", "blame"] {
        s.insert(k.into(), fill(Value::Bool(false)));
    }
    s.insert("proxy".into(), fill(Value::Null));
    s.insert("x".into(), get(rows, "x").clone());
    s.insert("q".into(), get(rows, "q").clone());
    s.insert("paxes".into(), Value::Array(vec![Value::Int(1), Value::Float(1.0), Value::Int(0), Value::Int(2)]));
    s.insert("crush_check".into(), Value::Bool(false));
    s.insert("crushed".into(), Value::Bool(false));
    let mut soma = load_soma(stat, &s, f(get(doc, "gravity")));
    let mut out = Vec::new();
    for (k, c) in arr(get(d, "overlap")).iter().enumerate() {
        let p = arr(get(c, "paxes"));
        soma.player_axes = PlayerAxes { up: f(&p[0]) as usize, sign: f(&p[1]), a: f(&p[2]) as usize, b: f(&p[3]) as usize };
        let found: Vec<usize> = arr(get(c, "found")).iter().map(|r| f(r) as usize).collect();
        soma.overlap_player(&found, v3(get(c, "centre")), v3(get(c, "extent")), v3(get(c, "pad")), &mut out);
        let normals = arr(get(c, "normal"));
        let depths = arr(get(c, "depth"));
        for (j, (n, dd)) in out.iter().enumerate() {
            let (wn, wd) = (v3(&normals[j]), f(&depths[j]));
            if !(0..3).all(|a| same(n[a], wn[a])) || !same(*dd, wd) {
                return Some(format!(
                    "overlap {k} ({} found, axes {p:?}) body {j}: {n:?} {dd}, Python {wn:?} {wd}",
                    found.len()
                ));
            }
        }
    }
    soma.player_axes = PlayerAxes::default();
    for (k, c) in arr(get(d, "in_wall")).iter().enumerate() {
        let got = soma.player_in_wall(grid, v3(get(c, "centre")), v3(get(c, "extent")));
        if got != b(get(c, "wall")) {
            return Some(format!("in_wall {k}: {got}"));
        }
    }
    for (k, c) in arr(get(d, "transform")).iter().enumerate() {
        let got = Soma::transform(v3(get(c, "centre")), v4(get(c, "q")));
        let want = arr(get(c, "t"));
        if !(0..7).all(|j| same(got[j], f(&want[j]))) {
            return Some(format!("transform {k}: {got:?}, Python {want:?}"));
        }
    }
    for (k, face) in arr(get(d, "ball_faces")).iter().enumerate() {
        if !(0..3).all(|j| BALL_FACES[k][j].to_bits() == v3(face)[j].to_bits()) {
            return Some(format!("ball face {k}: {:?}, Python {:?}", BALL_FACES[k], v3(face)));
        }
    }
    for c in arr(get(d, "ball_keys")) {
        let a = arr(c);
        let (r, key) = (f(&a[0]), f(&a[1]));
        if ball_key(r).to_bits() != key.to_bits() {
            return Some(format!("ball_planes({r}) key {}, Python {key}", ball_key(r)));
        }
    }
    None
}

#[test]
fn soma_meets_the_player_as_python_does() {
    let root = workspace_root();
    let dir = root.join("diff/fixtures/soma_player");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        eprintln!("skipped: no fixtures (run diff/python/emit_soma_player_fixtures.py)");
        return;
    };
    let mut files: Vec<_> = entries.flatten().map(|e| e.path()).collect();
    files.sort();
    let mut report = Vec::new();
    for path in &files {
        let doc = fio_json::parse_bytes(&std::fs::read(path).unwrap()).unwrap();
        let level = get(&doc, "level").as_str().unwrap();
        let mut world = load_world(&root.join("..").join(level)).unwrap();
        let session = PlaySession::start_in(&mut world, &root.join("..")).unwrap();
        let name = path.file_stem().unwrap().to_string_lossy().to_string();
        let (calls, count) = replay(&doc, &session.grid);
        let direct = direct(&doc, &session.grid);
        match (&calls, &direct) {
            (None, None) => eprintln!("{name}: {count} calls same, direct calls same"),
            _ => {
                for d in calls.iter().chain(direct.iter()) {
                    eprintln!("{name}: {d}");
                    report.push(format!("{name}: {d}"));
                }
            }
        }
    }
    assert!(report.is_empty(), "{} divergences:\n{}", report.len(), report.join("\n"));
}
