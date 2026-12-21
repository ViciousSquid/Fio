//! `rigid.step` against the Python reference, tick after tick.
//!
//! `diff/python/emit_rigid_step_fixtures.py` starts Play on a stepped-Soma
//! map, takes Soma's rows as `Soma._fixed_step` hands them over, sets the
//! scene (piles of mixed shapes, a drum thrown at a wall, a blast's debris,
//! a sleeping pile knocked awake, each body's own gravity, gravity volumes,
//! a fixed body, no sleep, ...) and calls `rigid.step` directly, recording
//! the rows before the first call and, after each call, a digest of the
//! rows' state (centre, orientation, velocity, spin, still, awake) and of
//! the returned contacts (body, other, point, normal, speed, depth) -- FNV-1a
//! over every value's bits, in order -- and the full state every few ticks.
//!
//! Here the rows are built from the fixture (only the grid comes from the
//! map, through `PlaySession::start_in`), `rigid::step::step` runs the same
//! ticks, and every digest must match: bit for bit, the sign of zero
//! included. The report names, per scene, the first tick that differs and,
//! from the next full state recorded, which body and value and by how much.
//!
//! Also `numerics.json`: NumPy's `exp`, `arctan2` and `arcsin` (SVML
//! kernels on the reference machine, AVX-512) against `rigid::svml`.

use fio_diff::{load_world_doc, workspace_root};
use fio_json::Value;
use fio_physics::rigid::bodies::{Bodies, Contacts};
use fio_physics::rigid::step::{step, StepScratch};
use fio_physics::rigid::svml;
use fio_sim::PlaySession;

fn arr(v: &Value) -> &Vec<Value> {
    v.as_array().unwrap()
}

/// A float, or NaN for `null` (an unset gravity).
fn f(v: &Value) -> f64 {
    v.as_f64().unwrap_or(f64::NAN)
}

fn fs(v: &Value) -> Vec<f64> {
    arr(v).iter().map(f).collect()
}

fn vn<const N: usize>(v: &Value) -> [f64; N] {
    let a = arr(v);
    std::array::from_fn(|k| f(&a[k]))
}

fn vns<const N: usize>(v: &Value) -> Vec<[f64; N]> {
    arr(v).iter().map(vn::<N>).collect()
}

fn bools(v: &Value) -> Vec<bool> {
    arr(v).iter().map(|b| b.as_bool().unwrap()).collect()
}

/// `_Rows` from the fixture's columns.
fn bodies(rows: &Value) -> Bodies {
    let c = |name: &str| rows.get(name).unwrap_or_else(|| panic!("column {name}"));
    Bodies {
        position: vns::<3>(c("position")),
        orientation: vns::<4>(c("orientation")),
        velocity: vns::<3>(c("velocity")),
        spin: vns::<3>(c("spin")),
        still: fs(c("still")),
        awake: bools(c("awake")),
        kind: arr(c("kind"))
            .iter()
            .map(|k| k.as_f64().unwrap() as u8)
            .collect(),
        half: vns::<3>(c("half")),
        inv_mass: fs(c("inv_mass")),
        inv_moments: vns::<3>(c("inv_moments")),
        friction: fs(c("friction")),
        restitution: fs(c("restitution")),
        falls: bools(c("falls")),
        damping: fs(c("damping")),
        spin_damping: fs(c("spin_damping")),
        moves: bools(c("moves")),
        solid: bools(c("solid")),
        fixed: bools(c("fixed")),
        coarse: bools(c("coarse")),
        gravity: vns::<3>(c("gravity")),
        meshes: None,
    }
}

/// FNV-1a 64 over the little-endian bytes of each value.
fn fnv(h: &mut u64, v: u64) {
    for byte in v.to_le_bytes() {
        *h ^= u64::from(byte);
        *h = h.wrapping_mul(0x100000001b3);
    }
}

const FNV_START: u64 = 0xcbf29ce484222325;

fn rows_digest(b: &Bodies) -> u64 {
    let mut h = FNV_START;
    for i in 0..b.len() {
        let values = b.position[i]
            .iter()
            .chain(&b.orientation[i])
            .chain(&b.velocity[i])
            .chain(&b.spin[i])
            .chain(std::iter::once(&b.still[i]));
        for v in values {
            fnv(&mut h, v.to_bits());
        }
        fnv(&mut h, u64::from(b.awake[i]));
    }
    h
}

fn contacts_digest(c: &Contacts) -> u64 {
    let mut h = FNV_START;
    for k in 0..c.len() {
        fnv(&mut h, i64::from(c.body[k]) as u64);
        fnv(&mut h, i64::from(c.other[k]) as u64);
        let values = c.point[k]
            .iter()
            .chain(&c.normal[k])
            .chain([&c.speed[k], &c.depth[k]]);
        for v in values {
            fnv(&mut h, v.to_bits());
        }
    }
    h
}

fn hex(v: &Value) -> u64 {
    u64::from_str_radix(v.as_str().unwrap(), 16).unwrap()
}

/// The first body and value of `b` that differ from a recorded state.
fn state_gap(b: &Bodies, state: &Value) -> Option<String> {
    let x = vns::<3>(state.get("x").unwrap());
    let q = vns::<4>(state.get("q").unwrap());
    let v = vns::<3>(state.get("v").unwrap());
    let w = vns::<3>(state.get("w").unwrap());
    let still = fs(state.get("still").unwrap());
    let awake = bools(state.get("awake").unwrap());
    let gap = |a: &[f64], p: &[f64]| {
        let same = a.iter().zip(p).all(|(x, y)| x.to_bits() == y.to_bits());
        (!same).then(|| {
            a.iter()
                .zip(p)
                .map(|(x, y)| (x - y).abs())
                .fold(0.0, f64::max)
        })
    };
    for i in 0..b.len() {
        let fields: [(&str, Option<f64>); 6] = [
            ("x", gap(&b.position[i], &x[i])),
            ("q", gap(&b.orientation[i], &q[i])),
            ("v", gap(&b.velocity[i], &v[i])),
            ("w", gap(&b.spin[i], &w[i])),
            ("still", gap(&[b.still[i]], &[still[i]])),
            ("awake", (b.awake[i] != awake[i]).then_some(1.0)),
        ];
        if let Some((name, Some(g))) = fields.iter().find(|f| f.1.is_some()) {
            return Some(format!(
                "body {i} {name} differs by {g:e} (x {:?} vs {:?}, awake {} vs {})",
                b.position[i], x[i], b.awake[i], awake[i]
            ));
        }
    }
    None
}

/// The first contact that differs from a recorded one (fixtures emitted
/// with `RIGID_STEP_FULL=1`).
fn contact_gap(c: &Contacts, want: &Value) -> String {
    let body = fs(want.get("body").unwrap());
    let other = fs(want.get("other").unwrap());
    let point = vns::<3>(want.get("point").unwrap());
    let normal = vns::<3>(want.get("normal").unwrap());
    let speed = fs(want.get("speed").unwrap());
    let depth = fs(want.get("depth").unwrap());
    let bits = |v: &[f64]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
    for k in 0..body.len().max(c.len()) {
        if k >= body.len() || k >= c.len() {
            let extra = if k < c.len() {
                format!(
                    "Rust's ({}, {}, {:?}, {:?}, {})",
                    c.body[k], c.other[k], c.point[k], c.normal[k], c.depth[k]
                )
            } else {
                format!(
                    "Python's ({}, {}, {:?}, {:?}, {})",
                    body[k], other[k], point[k], normal[k], depth[k]
                )
            };
            return format!("; contact {k} only {extra}");
        }
        let same = c.body[k] as f64 == body[k]
            && c.other[k] as f64 == other[k]
            && bits(&c.point[k]) == bits(&point[k])
            && bits(&c.normal[k]) == bits(&normal[k])
            && c.speed[k].to_bits() == speed[k].to_bits()
            && c.depth[k].to_bits() == depth[k].to_bits();
        if !same {
            return format!(
                "; contact {k}: ({}, {}, {:?}, {:?}, {}, {}) vs Python ({}, {}, {:?}, {:?}, {}, {})",
                c.body[k], c.other[k], c.point[k], c.normal[k], c.speed[k], c.depth[k],
                body[k], other[k], point[k], normal[k], speed[k], depth[k]
            );
        }
    }
    String::new()
}

/// The first divergence of one scene: `None` when every tick is the same.
fn first_divergence(path: &std::path::Path) -> Option<String> {
    let root = workspace_root();
    let name = path.file_stem().unwrap().to_string_lossy().into_owned();
    let doc = fio_json::parse_bytes(&std::fs::read(path).unwrap()).unwrap();
    let level = doc.get("level").and_then(Value::as_str).unwrap();
    // A brush made prop_physics is one of Soma's bodies (in the fixture's
    // rows), left out of the static world by Python's Play start
    // (`brush_body.prepare`); Rust's Play does not hand such brushes to Soma
    // yet, so they are taken out of the map here.
    let mut map =
        fio_json::parse_bytes(&std::fs::read(root.join("..").join(level)).unwrap()).unwrap();
    if let Some(brushes) = map
        .as_object_mut()
        .and_then(|m| m.get_mut("brushes"))
        .and_then(Value::as_array_mut)
    {
        brushes.retain(|b| !b.get("is_physics").is_some_and(Value::truthy));
    }
    let mut world = load_world_doc(&map).unwrap();
    let session = PlaySession::start_in(&mut world, &root.join("..")).unwrap();
    let grid = &session.grid;
    let dt = f(doc.get("dt").unwrap());
    let gravity = f(doc.get("gravity").unwrap());
    let sleep = doc.get("sleep").and_then(Value::as_bool).unwrap();
    let mut b = bodies(doc.get("rows").unwrap());
    let mut scratch = StepScratch::default();
    let mut contacts = Contacts::default();
    let mut gravity_vec: Option<Vec<[f64; 3]>> = None;
    let mut diverged: Option<(usize, String)> = None;
    for (t, tick) in arr(doc.get("ticks").unwrap()).iter().enumerate() {
        if let Some(g) = tick.get("gravity_vec") {
            gravity_vec = g.as_array().map(|_| vns::<3>(g));
        }
        let stepped = step(
            &mut b,
            grid,
            dt,
            gravity,
            sleep,
            gravity_vec.as_deref(),
            &mut contacts,
            &mut scratch,
        );
        let count = tick.get("count").and_then(Value::as_f64).unwrap() as i64;
        let rust_count = if stepped { contacts.len() as i64 } else { -1 };
        if diverged.is_none() {
            let rows_same = rows_digest(&b) == hex(tick.get("rows").unwrap());
            let contacts_same = rust_count == count
                && (!stepped || contacts_digest(&contacts) == hex(tick.get("contacts").unwrap()));
            if !rows_same || !contacts_same {
                let what = match (rows_same, contacts_same) {
                    (false, false) => "rows and contacts",
                    (false, true) => "rows",
                    _ => "contacts",
                };
                let mut report = format!(
                    "{name}: tick {t}: {what} differ ({rust_count} contacts, Python {count})"
                );
                if let Some(c) = tick.get("c") {
                    report += &contact_gap(&contacts, c);
                }
                diverged = Some((t, report));
            }
        }
        if let (Some((_, report)), Some(state)) = (&diverged, tick.get("state")) {
            let detail = state_gap(&b, state).unwrap_or_else(|| "state the same again".into());
            return Some(format!("{report}; at tick {t}: {detail}"));
        }
    }
    diverged.map(|(_, r)| r)
}

#[test]
#[cfg_attr(
    not(feature = "platform-libm"),
    ignore = "bit-exact to glibc's rounding: run with --features fio-diff/platform-libm on Linux"
)]
fn rigid_step_matches_python() {
    let dir = std::env::var_os("RIGID_STEP_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| workspace_root().join("diff/fixtures/rigid_step"));
    let Ok(entries) = std::fs::read_dir(&dir) else {
        eprintln!("skipped: no rigid step fixtures (run diff/python/emit_rigid_step_fixtures.py)");
        return;
    };
    let mut files: Vec<_> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.file_stem().is_some_and(|s| s != "numerics"))
        .collect();
    files.sort();
    let mut report = Vec::new();
    for f in &files {
        match first_divergence(f) {
            None => eprintln!("{}: same", f.display()),
            Some(d) => {
                eprintln!("{d}");
                report.push(d);
            }
        }
    }
    assert!(
        report.is_empty(),
        "{} of {} scenes diverge:\n{}",
        report.len(),
        files.len(),
        report.join("\n")
    );
}

/// NumPy's float64 kernels on the reference machine, bit for bit.
#[test]
fn numpy_kernels_match() {
    let path = workspace_root().join("diff/fixtures/rigid_step/numerics.json");
    let Ok(bytes) = std::fs::read(&path) else {
        eprintln!("skipped: no numerics fixture");
        return;
    };
    let doc = fio_json::parse_bytes(&bytes).unwrap();
    let e = arr(doc.get("exp").unwrap());
    for (x, want) in fs(&e[0]).into_iter().zip(fs(&e[1])) {
        assert_eq!(svml::exp(x).to_bits(), want.to_bits(), "np.exp({x:e})");
    }
    let a = arr(doc.get("arctan2").unwrap());
    for ((y, x), want) in fs(&a[0]).into_iter().zip(fs(&a[1])).zip(fs(&a[2])) {
        assert_eq!(
            svml::atan2(y, x).to_bits(),
            want.to_bits(),
            "np.arctan2({y:e}, {x:e})"
        );
    }
    let s = arr(doc.get("arcsin").unwrap());
    for (x, want) in fs(&s[0]).into_iter().zip(fs(&s[1])) {
        assert_eq!(svml::asin(x).to_bits(), want.to_bits(), "np.arcsin({x:e})");
    }
    let c = arr(doc.get("arccos").unwrap());
    for (x, want) in fs(&c[0]).into_iter().zip(fs(&c[1])) {
        assert_eq!(svml::acos(x).to_bits(), want.to_bits(), "np.arccos({x:e})");
    }
}
