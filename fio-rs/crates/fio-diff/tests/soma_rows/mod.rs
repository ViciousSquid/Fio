//! Shared by `soma_after.rs` and `soma_gravity.rs`: the records
//! `diff/python/emit_soma_after_fixtures.py` writes -- Soma's rows as Python
//! had them when it called a function (`in`) and after (`out`) -- loaded
//! into a [`Soma`], and compared back bit for bit.

#![allow(dead_code)]

use fio_diff::{load_world, workspace_root};
use fio_json::Value;
use fio_physics::gravity_volumes::GravityVolumes;
use fio_physics::soma::{BodyDesc, Soma, TIER_NEAR};
use fio_sim::PlaySession;
use fio_world::{Handle, World};

/// One fixture map: its session (for the grid and the gravity volumes) and
/// its records.
pub struct Fixture {
    pub name: String,
    pub world: World,
    pub session: PlaySession,
    pub doc: Value,
}

/// Every fixture under `diff/fixtures/soma_after`, sorted (none: the test
/// is skipped).
pub fn fixtures() -> Vec<std::path::PathBuf> {
    let dir = workspace_root().join("diff/fixtures/soma_after");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut files: Vec<_> = entries.flatten().map(|e| e.path()).collect();
    files.sort();
    files
}

pub fn open(path: &std::path::Path) -> Fixture {
    let root = workspace_root();
    let doc = fio_json::parse_bytes(&std::fs::read(path).unwrap()).unwrap();
    let level = doc.get("level").and_then(Value::as_str).unwrap().to_string();
    let mut world = load_world(&root.join("..").join(&level)).unwrap();
    let session = PlaySession::start_in(&mut world, &root.join("..")).unwrap();
    let name = path.file_stem().unwrap().to_string_lossy().into_owned();
    Fixture { name, world, session, doc }
}

pub fn records(doc: &Value) -> &Vec<Value> {
    doc.get("records").and_then(Value::as_array).unwrap()
}

pub fn f(v: &Value) -> f64 {
    v.as_f64().unwrap_or(f64::NAN)
}

pub fn arr<const N: usize>(v: &Value) -> [f64; N] {
    let a = v.as_array().unwrap();
    std::array::from_fn(|k| f(&a[k]))
}

pub fn list(v: &Value) -> &Vec<Value> {
    v.as_array().unwrap()
}

pub fn rows_of(v: &Value) -> Vec<usize> {
    list(v).iter().map(|x| f(x) as usize).collect()
}

/// Bit for bit, but `-0.0 == 0.0` and NaN is NaN.
pub fn same(a: f64, b: f64) -> bool {
    a.to_bits() == b.to_bits() || a == b || (a.is_nan() && b.is_nan())
}

pub fn same_n(a: &[f64], b: &[f64]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| same(*x, *y))
}

fn desc() -> BodyDesc {
    BodyDesc {
        origin: [0.0; 3],
        rotation: None,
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
        friction: 0.55,
        linear_damping: 0.08,
        solid: true,
        physics_enabled: true,
        inactive: false,
        tier: TIER_NEAR,
        mesh: None,
        faces: None,
    }
}

/// A Soma of `n` rows, then the columns `state` holds.
pub fn soma_of(rec: &Value, state: &Value) -> Soma {
    let n = ["x", "v", "g", "kin", "q", "grounded"]
        .iter()
        .find_map(|k| state.get(k).and_then(Value::as_array).map(Vec::len))
        .expect("a record names its rows");
    let mut s = Soma::new();
    for _ in 0..n {
        s.register(&desc());
    }
    s.gravity = f(rec.get("gravity").unwrap());
    s.physics_steps = f(rec.get("step").unwrap()) as u64;
    set(&mut s, state);
    s
}

fn each<F: FnMut(usize, &Value)>(state: &Value, key: &str, mut put: F) {
    if let Some(a) = state.get(key).and_then(Value::as_array) {
        for (i, v) in a.iter().enumerate() {
            put(i, v);
        }
    }
}

fn b(v: &Value) -> bool {
    v.as_bool().unwrap_or_else(|| f(v) != 0.0)
}

/// Write the columns `state` holds into `s`.
pub fn set(s: &mut Soma, state: &Value) {
    each(state, "x", |i, v| s.rows.position[i] = arr(v));
    each(state, "q", |i, v| s.rows.orientation[i] = arr(v));
    each(state, "v", |i, v| s.rows.velocity[i] = arr(v));
    each(state, "w", |i, v| s.rows.spin[i] = arr(v));
    each(state, "still", |i, v| s.rows.still[i] = f(v));
    each(state, "awake", |i, v| s.rows.awake[i] = b(v));
    each(state, "kind", |i, v| s.rows.kind[i] = f(v) as u8);
    each(state, "half", |i, v| s.rows.half[i] = arr(v));
    each(state, "inv_mass", |i, v| s.rows.inv_mass[i] = f(v));
    each(state, "falls", |i, v| s.rows.falls[i] = b(v));
    each(state, "moves", |i, v| s.rows.moves[i] = b(v));
    each(state, "g", |i, v| s.rows.gravity[i] = arr(v));
    each(state, "known", |i, v| s.gravity_known[i] = b(v));
    each(state, "grace", |i, v| s.gravity_grace[i] = f(v));
    each(state, "glo", |i, v| s.gravity_lo[i] = arr(v));
    each(state, "ghi", |i, v| s.gravity_hi[i] = arr(v));
    each(state, "offset", |i, v| s.offset[i] = arr(v));
    each(state, "origin", |i, v| s.origin[i] = arr(v));
    each(state, "pe", |i, v| s.physics_enabled[i] = b(v));
    each(state, "solid", |i, v| s.solid[i] = b(v));
    each(state, "kin", |i, v| s.kinematic[i] = b(v));
    each(state, "inactive", |i, v| s.inactive[i] = b(v));
    each(state, "tier", |i, v| s.tier[i] = f(v) as i8);
    each(state, "support", |i, v| s.support[i] = f(v) as i64);
    each(state, "quiet", |i, v| s.quiet[i] = b(v));
    each(state, "held", |i, v| s.held[i] = b(v));
    each(state, "topples", |i, v| s.topples[i] = b(v));
    each(state, "grounded", |i, v| s.grounded[i] = b(v));
    each(state, "was_tipped", |i, v| s.was_tipped[i] = b(v));
    if let (Some(p), Some(t)) = (state.get("spos"), state.get("sturn")) {
        for i in 0..list(p).len() {
            s.set_synced(i, arr(&list(p)[i]), arr(&list(t)[i]));
        }
    }
    if let Some(r) = state.get("recover") {
        s.recover_all = r.is_null();
        if let Some(rows) = r.as_array() {
            for x in rows {
                s.recover[f(x) as usize] = true;
            }
        }
    }
    if let Some(p) = state.get("prev") {
        s.prev_valid = !p.is_null();
        if let Some(p) = p.as_array() {
            s.prev_position = list(&p[0]).iter().map(arr).collect();
            s.prev_orientation = list(&p[1]).iter().map(arr).collect();
        }
    }
}

/// The gravity volumes as Python had them (`vols`: name, enabled, down,
/// scale, lo, hi), and Soma's token for them (`token_same`).
pub fn set_field(s: &mut Soma, gv: &mut GravityVolumes, state: &Value) -> Result<(), String> {
    if let Some(vols) = state.get("vols").and_then(Value::as_array) {
        for v in vols {
            let v = list(v);
            let name = v[0].as_str().unwrap_or("");
            let Some(live) = gv.volumes.iter_mut().find(|x| x.name == name) else {
                return Err(format!("no volume {name}"));
            };
            live.enabled = b(&v[1]);
            live.down = arr(&v[2]);
            live.scale = f(&v[3]);
            let (lo, hi) = (arr::<3>(&v[4]), arr::<3>(&v[5]));
            if !same_n(&lo, &live.lo) || !same_n(&hi, &live.hi) {
                return Err(format!("volume {name}: bounds {:?} {:?}, Python {lo:?} {hi:?}", live.lo, live.hi));
            }
        }
    }
    let same_token = state.get("token_same").and_then(Value::as_bool).unwrap_or(false);
    s.gravity_token = same_token.then_some(gv.reads);
    s.gravity_on = same_token && gv.active;
    Ok(())
}

pub fn volume_handle(gv: &GravityVolumes, name: &str) -> Handle {
    gv.volumes.iter().find(|v| v.name == name).unwrap().brush
}

pub fn volume_name(gv: &GravityVolumes, h: Handle) -> String {
    gv.volumes.iter().find(|v| v.brush == h).map(|v| v.name.to_string()).unwrap_or_default()
}

/// Python's `_written` check per row (`intact`): `(pos mine, rotation mine)`.
pub fn intact(state: &Value) -> Vec<(bool, bool)> {
    state
        .get("intact")
        .and_then(Value::as_array)
        .map(|a| a.iter().map(|p| (b(&list(p)[0]), b(&list(p)[1]))).collect())
        .unwrap_or_default()
}

/// The first column of `out` (among `keys`) where `s` differs from Python.
pub fn diff_cols(s: &Soma, out: &Value, keys: &[&str]) -> Option<String> {
    for &k in keys {
        let Some(want) = out.get(k).and_then(Value::as_array) else { continue };
        for (i, w) in want.iter().enumerate() {
            let (got, exp): (Vec<f64>, Vec<f64>) = match k {
                "x" => (s.rows.position[i].to_vec(), arr::<3>(w).to_vec()),
                "q" => (s.rows.orientation[i].to_vec(), arr::<4>(w).to_vec()),
                "v" => (s.rows.velocity[i].to_vec(), arr::<3>(w).to_vec()),
                "w" => (s.rows.spin[i].to_vec(), arr::<3>(w).to_vec()),
                "g" => (s.rows.gravity[i].to_vec(), arr::<3>(w).to_vec()),
                "glo" => (s.gravity_lo[i].to_vec(), arr::<3>(w).to_vec()),
                "ghi" => (s.gravity_hi[i].to_vec(), arr::<3>(w).to_vec()),
                "origin" => (s.origin[i].to_vec(), arr::<3>(w).to_vec()),
                "spos" => (s.synced(i).0.to_vec(), arr::<3>(w).to_vec()),
                "sturn" => (s.synced(i).1.to_vec(), arr::<3>(w).to_vec()),
                "still" => (vec![s.rows.still[i]], vec![f(w)]),
                "grace" => (vec![s.gravity_grace[i]], vec![f(w)]),
                "support" => (vec![s.support[i] as f64], vec![f(w)]),
                "awake" => (vec![s.rows.awake[i] as u8 as f64], vec![b(w) as u8 as f64]),
                "moves" => (vec![s.rows.moves[i] as u8 as f64], vec![b(w) as u8 as f64]),
                "known" => (vec![s.gravity_known[i] as u8 as f64], vec![b(w) as u8 as f64]),
                "quiet" => (vec![s.quiet[i] as u8 as f64], vec![b(w) as u8 as f64]),
                "grounded" => (vec![s.grounded[i] as u8 as f64], vec![b(w) as u8 as f64]),
                "was_tipped" => (vec![s.was_tipped[i] as u8 as f64], vec![b(w) as u8 as f64]),
                other => panic!("no column {other}"),
            };
            if !same_n(&got, &exp) {
                return Some(format!("{k}[{i}]: {got:?}, Python {exp:?}"));
            }
        }
    }
    None
}

/// `recover` (`_recover_rows`: None or the rows) and `prev` of `out`.
pub fn diff_recover_prev(s: &Soma, out: &Value) -> Option<String> {
    if let Some(r) = out.get("recover") {
        let got: Option<Vec<usize>> = if s.recover_all {
            None
        } else {
            Some((0..s.len()).filter(|&i| s.recover[i]).collect())
        };
        let want = r.as_array().map(|_| rows_of(r));
        if got != want {
            return Some(format!("recover rows {got:?}, Python {want:?}"));
        }
    }
    if let Some(p) = out.get("prev") {
        if s.prev_valid != !p.is_null() {
            return Some(format!("prev valid {}, Python {}", s.prev_valid, !p.is_null()));
        }
        if let Some(p) = p.as_array() {
            for (i, w) in list(&p[0]).iter().enumerate() {
                if !same_n(&s.prev_position[i], &arr::<3>(w)) {
                    return Some(format!("prev_position[{i}]: {:?}, Python {:?}", s.prev_position[i], arr::<3>(w)));
                }
            }
            for (i, w) in list(&p[1]).iter().enumerate() {
                if !same_n(&s.prev_orientation[i], &arr::<4>(w)) {
                    return Some(format!("prev_orientation[{i}]"));
                }
            }
        }
    }
    None
}

/// The entity writes of `_sync` (`[row, pos | null, turn | null]`).
pub fn diff_writes(got: &[fio_physics::soma::SyncWrite], out: &Value) -> Option<String> {
    let want = list(out.get("writes").unwrap());
    if got.len() != want.len() {
        return Some(format!("{} entity writes, Python {}", got.len(), want.len()));
    }
    for (g, w) in got.iter().zip(want) {
        let w = list(w);
        let row = f(&w[0]) as usize;
        let pos = w[1].as_array().map(|_| arr::<3>(&w[1]));
        let turn = w[2].as_array().map(|_| arr::<3>(&w[2]));
        let eq = |a: Option<[f64; 3]>, b: Option<[f64; 3]>| match (a, b) {
            (Some(a), Some(b)) => same_n(&a, &b),
            (None, None) => true,
            _ => false,
        };
        if g.row != row || !eq(g.pos, pos) || !eq(g.turn, turn) {
            return Some(format!("write {g:?}, Python row {row} {pos:?} {turn:?}"));
        }
    }
    None
}

/// Run `check` over every record of every fixture whose `fn` is in `fns`;
/// returns the first divergence per map.
pub fn run(fns: &[&str], mut check: impl FnMut(&mut Fixture, &str, &Value) -> Option<String>) -> (usize, Vec<String>) {
    let mut count = 0;
    let mut report = Vec::new();
    for path in fixtures() {
        let mut fx = open(&path);
        for k in 0..records(&fx.doc).len() {
            let rec = records(&fx.doc)[k].clone();
            let name = rec.get("fn").and_then(Value::as_str).unwrap().to_string();
            if !fns.contains(&name.as_str()) {
                continue;
            }
            count += 1;
            if let Some(d) = check(&mut fx, &name, &rec) {
                let tick = f(rec.get("tick").unwrap());
                let line = format!("{}: tick {tick} {name}: {d}", fx.name);
                eprintln!("{line}");
                report.push(line);
                break;
            }
        }
        eprintln!("{}: checked", fx.name);
    }
    (count, report)
}
