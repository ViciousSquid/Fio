//! Soma's public API apart from stepping, against the Python reference:
//! the queries, the pushes (`impulse_radial`, `topple`, `stand`), portal
//! transit, the monster calls, the console's controls, bodies added and
//! removed, the flags and their parking, made on a Play session's bodies as
//! Play start leaves them.
//!
//! `diff/python/emit_soma_api_fixtures.py` writes the scenario map
//! (`diff/maps/soma_api.json`) and, per map, the ops with each one's output
//! and, for each that changes anything, every body's state after it
//! (`diff/fixtures/soma_api/`). Replayed here through `PropPhysics` and
//! `Soma` and compared bit for bit (a zero's sign aside, as `soma_step`);
//! the report names, per map, the first op where Rust leaves Python.

use fio_diff::{load_world, workspace_root};
use fio_json::{Map, Value};
use fio_math::DVec3;
use fio_physics::soma::Soma;
use fio_sim::assets::Assets;
use fio_sim::writes::WriteLog;
use fio_sim::PlaySession;
use fio_world::spatial::NO_TIER;
use fio_world::store::thing_flags::{DISABLED, DISABLED_ITSELF};
use fio_world::{Handle, World};

fn f(v: &Value) -> f64 {
    v.as_f64().unwrap()
}

fn arr<const N: usize>(v: &Value) -> [f64; N] {
    let a = v.as_array().unwrap();
    std::array::from_fn(|k| a[k].as_f64().unwrap())
}

fn opt_arr<const N: usize>(v: Option<&Value>) -> Option<[f64; N]> {
    v.filter(|v| v.as_array().is_some()).map(arr::<N>)
}

fn num(x: f64) -> Value {
    Value::Float(x)
}

fn vec(v: &[f64]) -> Value {
    Value::Array(v.iter().map(|x| num(*x)).collect())
}

fn int(x: i64) -> Value {
    Value::Float(x as f64)
}

fn ints(v: impl IntoIterator<Item = i64>) -> Value {
    Value::Array(v.into_iter().map(int).collect())
}

/// Whether Rust's `a` is Python's `b`: floats bit for bit (a zero's sign
/// and a NaN's payload aside), bools and ints by value, lists and maps
/// entry by entry. The path to the first difference, or `None`.
fn differ(path: &str, a: &Value, b: &Value) -> Option<String> {
    match (a, b) {
        (Value::Null, Value::Null) => None,
        (Value::Bool(x), Value::Bool(y)) if x == y => None,
        (Value::Str(x), Value::Str(y)) if x == y => None,
        (Value::Array(x), Value::Array(y)) => {
            if x.len() != y.len() {
                return Some(format!("{path}: {} entries, Python {}", x.len(), y.len()));
            }
            x.iter()
                .zip(y)
                .enumerate()
                .find_map(|(k, (p, q))| differ(&format!("{path}[{k}]"), p, q))
        }
        (Value::Object(x), Value::Object(y)) => {
            for (k, q) in y.iter() {
                let Some(p) = x.get(k) else {
                    return Some(format!("{path}.{k}: missing"));
                };
                if let Some(d) = differ(&format!("{path}.{k}"), p, q) {
                    return Some(d);
                }
            }
            None
        }
        _ => match (a.as_f64(), b.as_f64()) {
            (Some(x), Some(y))
                if x.to_bits() == y.to_bits() || x == y || (x.is_nan() && y.is_nan()) =>
            {
                None
            }
            (Some(x), Some(y)) => Some(format!(
                "{path}: {x:e} vs Python {y:e} (off by {:e})",
                (x - y).abs()
            )),
            _ => Some(format!("{path}: {a:?} vs Python {b:?}")),
        },
    }
}

/// A Play session and what the ops need besides.
struct Run {
    world: World,
    session: PlaySession,
    log: WriteLog,
    assets: Assets,
}

impl Run {
    fn handle(&self, thing: usize) -> Handle {
        self.world.things.handle(thing)
    }

    fn thing_of_handle(&self, h: Handle) -> i64 {
        self.world.things.row(h).map_or(-1, |r| r as i64)
    }

    /// The map's thing in a row.
    fn thing(&self, row: usize) -> i64 {
        self.thing_of_handle(self.session.props.things[row])
    }

    fn row_of(&self, thing: usize) -> Option<usize> {
        self.session.props.row_of(self.handle(thing))
    }

    fn things_of(&self, rows: &[usize]) -> Value {
        ints(rows.iter().map(|r| self.thing(*r)))
    }

    fn set_placement(&mut self, thing: usize, pos: [f64; 3], rotation: [f64; 3]) {
        let h = self.handle(thing);
        self.log
            .set_thing_pos(&mut self.world, h, DVec3::from_array(pos), false);
        self.world
            .thing_props_mut(h)
            .unwrap()
            .insert("rotation", vec(&rotation));
    }

    /// Every body's state, as the emitter's `snapshot`.
    fn snapshot(&mut self) -> Value {
        let props = &self.session.props;
        let s = &props.soma;
        let mut bodies = Vec::new();
        for i in 0..s.len() {
            let h = props.things[i];
            let r = self.world.things.row(h).unwrap();
            let rotation = self.world.things.props[r]
                .get("rotation")
                .filter(|v| v.truthy())
                .map_or([0.0; 3], arr::<3>);
            let b = &s.rows;
            let mut m = Map::new();
            let mut put = |k: &str, v: Value| {
                m.insert(k, v);
            };
            put("thing", int(r as i64));
            put("x", vec(&b.position[i]));
            put("q", vec(&b.orientation[i]));
            put("v", vec(&b.velocity[i]));
            put("w", vec(&b.spin[i]));
            put("still", num(b.still[i]));
            put("awake", Value::Bool(b.awake[i]));
            put("kind", int(i64::from(b.kind[i])));
            put("half", vec(&b.half[i]));
            put("inv_mass", num(b.inv_mass[i]));
            put("inv_moments", vec(&b.inv_moments[i]));
            put("restitution", num(b.restitution[i]));
            put("falls", Value::Bool(b.falls[i]));
            put("coarse", Value::Bool(b.coarse[i]));
            put("spin_damping", num(b.spin_damping[i]));
            put("drop_spin", vec(&s.drop_spin[i]));
            put("offset", vec(&s.offset[i]));
            put("origin", vec(&s.origin[i]));
            put("mass", num(s.mass[i]));
            put("friction", num(s.friction[i]));
            put("damping", num(s.damping[i]));
            put("solid", Value::Bool(s.solid[i]));
            put("physics_enabled", Value::Bool(s.physics_enabled[i]));
            put("topples", Value::Bool(s.topples[i]));
            put("kinematic", Value::Bool(s.kinematic[i]));
            put("inactive", Value::Bool(s.inactive[i]));
            put("tier", int(i64::from(s.tier[i])));
            put("grounded", Value::Bool(s.grounded[i]));
            put("support", int(s.support[i]));
            put("quiet", Value::Bool(s.quiet[i]));
            put("pending_settle", Value::Bool(s.pending_settle[i]));
            put("was_tipped", Value::Bool(s.was_tipped[i]));
            put("held", Value::Bool(s.held[i]));
            put("blame", Value::Bool(s.blame[i]));
            put("pos", vec(&self.world.things.pos[r].to_array()));
            put("rotation", vec(&rotation));
            bodies.push(Value::Object(m));
        }
        let mut audited: Vec<i64> = (0..s.len())
            .filter(|&i| s.audited[i])
            .map(|i| self.thing(i))
            .collect();
        audited.sort_unstable();
        let stowed = ints(props.stowed.iter().map(|h| self.thing_of_handle(*h)));
        let s = &mut self.session.props.soma;
        let boxes = if s.boxes_kept() {
            let (lo, hi) = s.world_boxes();
            Value::Array(vec![
                Value::Array(lo.iter().map(|v| vec(v)).collect()),
                Value::Array(hi.iter().map(|v| vec(v)).collect()),
            ])
        } else {
            Value::Null
        };
        let mut m = Map::new();
        m.insert("bodies", Value::Array(bodies));
        m.insert("stowed", stowed);
        m.insert("gravity", num(s.gravity));
        m.insert("time_scale", num(s.time_scale));
        m.insert("friction_scale", num(s.controls.friction_scale));
        m.insert("damping_scale", num(s.controls.damping_scale));
        m.insert("sleep_enabled", Value::Bool(s.controls.sleep_enabled));
        m.insert("settle_due", Value::Bool(s.settle_due));
        m.insert("boxes", boxes);
        m.insert("audited", ints(audited));
        Value::Object(m)
    }

    /// One op's call; its output as the emitter writes it.
    fn run(&mut self, op: &Value) -> Value {
        let get = |k: &str| op.get(k).unwrap_or_else(|| panic!("op without {k}"));
        let a3 = |k: &str| arr::<3>(get(k));
        let usz = |k: &str| f(get(k)) as usize;
        let rows: Vec<usize> = op
            .get("rows")
            .and_then(Value::as_array)
            .map_or(Vec::new(), |a| a.iter().map(|v| f(v) as usize).collect());
        let mut found = Vec::new();
        let name = get("op").as_str().unwrap();
        let soma: &mut Soma = &mut self.session.props.soma;
        match name {
            "has_bodies" => Value::Bool(soma.has_bodies()),
            "moving_rows" => {
                soma.moving_rows(&mut found);
                ints(found.iter().map(|r| *r as i64))
            }
            "solid_rows" => {
                soma.solid_rows(&mut found);
                ints(found.iter().map(|r| *r as i64))
            }
            "row_boxes" => {
                let (lo, hi): (Vec<_>, Vec<_>) = rows.iter().map(|&r| soma.row_box(r)).unzip();
                Value::Array(vec![
                    Value::Array(lo.iter().map(|v| vec(v)).collect()),
                    Value::Array(hi.iter().map(|v| vec(v)).collect()),
                ])
            }
            "row_state" => {
                let st: Vec<_> = rows.iter().map(|&r| soma.row_state(r)).collect();
                Value::Array(vec![
                    Value::Array(st.iter().map(|s| vec(&s.velocity)).collect()),
                    vec(&st.iter().map(|s| s.mass).collect::<Vec<_>>()),
                    Value::Array(st.iter().map(|s| Value::Bool(s.heavy)).collect()),
                    Value::Array(st.iter().map(|s| Value::Bool(s.blame)).collect()),
                ])
            }
            "row_centre" => vec(&soma.row_centre(usz("row"))),
            "row_entity" => int(self.thing(usz("row"))),
            "bodies_in_box" => {
                soma.bodies_in_box(a3("lo"), a3("hi"), &mut found);
                self.things_of(&found)
            }
            "bodies_near" => {
                soma.bodies_near(a3("p"), f(get("r")), &mut found);
                self.things_of(&found)
            }
            "overlap" => {
                let (a, b) = (self.row_of(usz("a")), self.row_of(usz("b")));
                match (a, b) {
                    (Some(a), Some(b)) => self
                        .session
                        .props
                        .soma
                        .overlap(a, b)
                        .map_or(Value::Null, num),
                    _ => Value::Null,
                }
            }
            "raycast" => match soma.raycast(a3("o"), a3("d"), f(get("reach"))) {
                Some((row, d)) => Value::Array(vec![int(self.thing(row)), num(d)]),
                None => Value::Null,
            },
            "meet_box" => {
                let mut out = Vec::new();
                soma.meet_box(&rows, a3("centre"), a3("extent"), &mut out);
                Value::Array(vec![
                    Value::Array(out.iter().map(|(n, _)| vec(n)).collect()),
                    vec(&out.iter().map(|(_, d)| *d).collect::<Vec<_>>()),
                ])
            }
            "box_in_world" => {
                let passes = op.get("passes").map(|v| f(v) as u32);
                Value::Bool(Soma::box_in_world(
                    &self.session.grid,
                    a3("lo"),
                    a3("hi"),
                    passes,
                ))
            }
            "heavy_in_box" => {
                let exclude = f(get("exclude"));
                let exclude = (exclude >= 0.0).then_some(exclude as usize);
                Value::Bool(soma.heavy_in_box(a3("lo"), a3("hi"), exclude))
            }
            "portal_candidates" => {
                let mut out = Vec::new();
                soma.portal_candidates(a3("lo"), a3("hi"), &mut out);
                if out.is_empty() {
                    return Value::Null;
                }
                Value::Array(vec![
                    ints(out.iter().map(|c| self.thing(c.row))),
                    Value::Array(out.iter().map(|c| vec(&c.centre)).collect()),
                    Value::Array(out.iter().map(|c| vec(&c.reach)).collect()),
                ])
            }
            "accessors" => {
                let Some(row) = self.row_of(usz("thing")) else {
                    return Value::Null;
                };
                let s = &self.session.props.soma;
                let mut m = Map::new();
                m.insert("grounded", Value::Bool(s.grounded(row)));
                m.insert(
                    "resting_on",
                    s.resting_on(row)
                        .map_or(Value::Null, |r| int(self.thing(r))),
                );
                m.insert("toppled", Value::Bool(s.toppled(row)));
                m.insert("half", vec(&s.half_extents(row)));
                m.insert("size", vec(&s.size(row)));
                m.insert("offset", vec(&s.centre_offset(row)));
                m.insert("centre", vec(&s.centre(row)));
                m.insert("shape", Value::Str(s.shape(row).into()));
                Value::Object(m)
            }
            "poke" => {
                let i = usz("row");
                for (k, v) in get("set").as_object().unwrap().iter() {
                    match &**k {
                        "awake" => soma.rows.awake[i] = v.as_bool().unwrap(),
                        "still" => soma.rows.still[i] = f(v),
                        "support" => soma.support[i] = f(v) as i64,
                        "grounded" => soma.grounded[i] = v.as_bool().unwrap(),
                        "quiet" => soma.quiet[i] = v.as_bool().unwrap(),
                        other => panic!("poke {other}"),
                    }
                }
                Value::Null
            }
            "impulse_radial" => {
                soma.impulse_radial(a3("c"), f(get("r")), f(get("s")), &mut found);
                self.things_of(&found)
            }
            "topple" => {
                let done = self
                    .row_of(usz("thing"))
                    .is_some_and(|row| self.session.props.soma.topple(row, a3("dir")));
                Value::Bool(done)
            }
            "stand" => {
                let h = self.handle(usz("thing"));
                Value::Bool(self.session.props.stand(&mut self.world, &mut self.log, h))
            }
            "wake_all" => {
                soma.wake_all();
                Value::Null
            }
            "set_controls" => {
                soma.gravity = f(get("gravity"));
                soma.time_scale = f(get("time_scale"));
                soma.controls.friction_scale = f(get("friction_scale"));
                soma.controls.damping_scale = f(get("damping_scale"));
                soma.controls.sleep_enabled = get("sleep_enabled").as_bool().unwrap();
                Value::Null
            }
            "reset_controls" => {
                soma.reset_controls();
                Value::Null
            }
            "sync_entity_position" => {
                let thing = usz("thing");
                self.set_placement(thing, a3("pos"), a3("rotation"));
                let h = self.handle(thing);
                self.session.props.sync_entity_position(
                    &self.world,
                    h,
                    get("wake").as_bool().unwrap(),
                );
                Value::Null
            }
            "restore_placements" => {
                let things: Vec<usize> = get("things")
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|v| f(v) as usize)
                    .collect();
                let pos = get("pos").as_array().unwrap();
                let rot = get("rotation").as_array().unwrap();
                for (k, &t) in things.iter().enumerate() {
                    self.set_placement(t, arr::<3>(&pos[k]), arr::<3>(&rot[k]));
                }
                let hs: Vec<Handle> = things.iter().map(|&t| self.handle(t)).collect();
                self.session
                    .props
                    .restore_placements(&self.world, &self.session.grid, &hs);
                Value::Null
            }
            "teleport_body" => {
                let h = self.handle(usz("thing"));
                Value::Bool(self.session.props.teleport(
                    &mut self.world,
                    &mut self.log,
                    fio_world::ObjectRef::Thing(h),
                    a3("c"),
                    arr::<4>(get("q")),
                    opt_arr::<3>(op.get("v")),
                    opt_arr::<3>(op.get("w")),
                ))
            }
            "meet_monster" => {
                let s = &mut self.session;
                s.props.meet_monster(
                    &mut self.world,
                    &mut self.log,
                    &s.grid,
                    usz("row"),
                    a3("normal"),
                    f(get("keep")),
                    f(get("depth")),
                );
                Value::Null
            }
            "pushed_by_monster" => {
                let s = &mut self.session;
                s.props.pushed_by_monster(
                    &mut self.world,
                    &mut self.log,
                    &s.grid,
                    usz("row"),
                    a3("dir"),
                    f(get("target")),
                    f(get("depth")),
                );
                Value::Null
            }
            "blame_player" => {
                if let Some(row) = self.row_of(usz("thing")) {
                    self.session.props.soma.blame_player(row);
                }
                Value::Null
            }
            "remove_body" => {
                let h = self.handle(usz("thing"));
                Value::Bool(self.session.props.remove_thing(h))
            }
            "add_things" => {
                // The records as Python's loader made them (its defaults in).
                let hs: Vec<Handle> = get("loaded")
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|rec| {
                        let rec = rec.as_object().unwrap();
                        let h = self.world.add_thing_record(rec);
                        // (The streaming's stamp is a column here, no key.)
                        let props = rec.get("properties").and_then(Value::as_object);
                        let tier = props.and_then(|p| p.get("_sim_tier")?.as_i64());
                        if let Some(tier) = tier {
                            let r = self.world.things.row(h).unwrap();
                            self.world.set_tier(r, tier as u8);
                        }
                        h
                    })
                    .collect();
                let s = &mut self.session;
                if hs.len() > 1 {
                    s.props.add_things(
                        &mut self.world,
                        &s.grid,
                        &mut self.log,
                        &mut self.assets,
                        &hs,
                    );
                } else {
                    s.props.add_thing(
                        &mut self.world,
                        &s.grid,
                        &mut self.log,
                        &mut self.assets,
                        hs[0],
                    );
                }
                ints(hs.iter().map(|h| self.thing_of_handle(*h)))
            }
            "flags" => {
                let h = self.handle(usz("thing"));
                let journal = op.get("journal").and_then(Value::as_bool).unwrap_or(true);
                for (k, v) in get("set").as_object().unwrap().iter() {
                    // The streaming's stamp is a column here, no key.
                    if k == "_sim_tier" {
                        let r = self.world.things.row(h).unwrap();
                        let tier = v.as_i64().map_or(NO_TIER, |t| t as u8);
                        match journal {
                            true => self.world.set_tier(r, tier),
                            false => self.world.things.tier[r] = tier,
                        }
                        continue;
                    }
                    match (journal, v) {
                        (true, Value::Null) => {
                            self.world.remove_thing_property(h, k);
                        }
                        (true, v) => {
                            self.world.set_thing_property(h, k, v.clone());
                        }
                        // Behind the journal's back.
                        (false, Value::Null) => {
                            self.world.thing_props_mut(h).unwrap().remove(k);
                        }
                        (false, v) => {
                            self.world.thing_props_mut(h).unwrap().insert(k, v.clone());
                            if k == "disabled" {
                                let r = self.world.things.row(h).unwrap();
                                self.world.things.flags[r] |= DISABLED | DISABLED_ITSELF;
                            }
                        }
                    }
                }
                if journal {
                    self.session.props.refresh_flags(&mut self.world);
                }
                Value::Null
            }
            "audit_flags" => {
                let all: Vec<usize> = (0..soma.len()).collect();
                let mut out = Vec::new();
                self.session.props.audit_flags(&self.world, &all, &mut out);
                Value::Null
            }
            other => panic!("unknown op {other}"),
        }
    }
}

/// The first divergence of one fixture: `None` when every op is the same.
fn first_divergence(path: &std::path::Path) -> Option<String> {
    let root = workspace_root();
    let doc = fio_json::parse_bytes(&std::fs::read(path).unwrap()).unwrap();
    let level = doc.get("level").and_then(Value::as_str).unwrap();
    let mut world = load_world(&root.join("..").join(level)).unwrap();
    let session = PlaySession::start_in(&mut world, &root.join("..")).unwrap();
    let mut run = Run {
        world,
        session,
        log: WriteLog::default(),
        assets: Assets::new(&root.join("..")),
    };
    let now = run.snapshot();
    if let Some(d) = differ("start", &now, doc.get("start").unwrap()) {
        return Some(format!("{level}: {d}"));
    }
    for (k, op) in doc
        .get("ops")
        .and_then(Value::as_array)
        .unwrap()
        .iter()
        .enumerate()
    {
        let name = op.get("op").and_then(Value::as_str).unwrap();
        let out = run.run(op);
        if let Some(d) = differ("out", &out, op.get("out").unwrap()) {
            return Some(format!("{level}: op {k} ({name}): {d}"));
        }
        if let Some(want) = op.get("state") {
            let now = run.snapshot();
            if let Some(d) = differ("state", &now, want) {
                return Some(format!("{level}: op {k} ({name}): {d}"));
            }
        }
    }
    None
}

#[test]
fn soma_api_matches_python() {
    let dir = workspace_root().join("diff/fixtures/soma_api");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        eprintln!("skipped: no soma API fixtures (run diff/python/emit_soma_api_fixtures.py)");
        return;
    };
    let mut files: Vec<_> = entries.flatten().map(|e| e.path()).collect();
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
        "{} of {} maps diverge:\n{}",
        report.len(),
        files.len(),
        report.join("\n")
    );
}
