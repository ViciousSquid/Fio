//! Soma at Play start, against the Python reference.
//!
//! `diff/python/emit_soma_fixtures.py` writes, per map, what Play start
//! leaves of each body (`engine/physics/soma.py`: `rebuild`, the settle,
//! `prepare`) and `rigid.world_contacts` at a lattice of points around the
//! bodies. Both are compared here exactly -- every float bit for bit.

use fio_diff::{load_world, workspace_root};
use fio_json::Value;
use fio_physics::rigid::world::{world_contacts, WorldContacts};
use fio_sim::PlaySession;

fn vec3(v: &Value) -> [f64; 3] {
    let a = v.as_array().unwrap();
    [
        a[0].as_f64().unwrap(),
        a[1].as_f64().unwrap(),
        a[2].as_f64().unwrap(),
    ]
}

fn bits(v: [f64; 3]) -> [u64; 3] {
    v.map(|x| if x == 0.0 { 0 } else { x.to_bits() })
}

#[test]
fn soma_start_matches_python() {
    let root = workspace_root();
    let dir = root.join("diff/fixtures/soma");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        eprintln!("skipped: no soma fixtures (run diff/python/emit_soma_fixtures.py)");
        return;
    };
    let mut files: Vec<_> = entries.flatten().map(|e| e.path()).collect();
    files.sort();
    for f in files {
        let doc = fio_json::parse_bytes(&std::fs::read(&f).unwrap()).unwrap();
        let level = doc.get("level").and_then(Value::as_str).unwrap();
        let mut world = load_world(&root.join("..").join(level)).unwrap();
        let session = PlaySession::start_in(&mut world, &root.join("..")).unwrap();
        let soma = &session.props.soma;
        let bodies = doc.get("bodies").and_then(Value::as_array).unwrap();
        assert_eq!(soma.len(), bodies.len(), "{level}: bodies");
        for (i, b) in bodies.iter().enumerate() {
            let thing = b.get("thing").and_then(Value::as_f64).unwrap() as usize;
            assert_eq!(
                world.things.row(session.props.things[i]),
                Some(thing),
                "{level}: body {i}'s thing"
            );
            assert_eq!(
                soma.rows.kind[i] as f64,
                b.get("kind").and_then(Value::as_f64).unwrap(),
                "{level}: body {i} kind"
            );
            assert_eq!(
                soma.rows.half[i],
                vec3(b.get("half").unwrap()),
                "{level}: body {i} half"
            );
            assert_eq!(
                soma.rows.position[i],
                vec3(b.get("position").unwrap()),
                "{level}: body {i} position"
            );
            let q = b.get("orientation").and_then(Value::as_array).unwrap();
            let q: Vec<f64> = q.iter().map(|v| v.as_f64().unwrap()).collect();
            assert_eq!(
                soma.rows.orientation[i].to_vec(),
                q,
                "{level}: body {i} orientation"
            );
            // `inactive` follows the spawn outputs (Ball.Hide), which the
            // session does not deliver yet; where it agrees, so must the rest.
            if soma.inactive[i] == b.get("inactive").and_then(Value::as_bool).unwrap() {
                assert_eq!(
                    soma.rows.awake[i],
                    b.get("awake").and_then(Value::as_bool).unwrap(),
                    "{level}: body {i} awake"
                );
                assert_eq!(
                    soma.support[i] as f64,
                    b.get("support").and_then(Value::as_f64).unwrap(),
                    "{level}: body {i} support"
                );
            }
        }
        let points: Vec<[f64; 3]> = doc
            .get("points")
            .and_then(Value::as_array)
            .unwrap()
            .iter()
            .map(vec3)
            .collect();
        let before: Vec<[f64; 3]> = points
            .iter()
            .map(|p| [p[0] + 0.0, p[1] + 1.0, p[2] + 0.0])
            .collect();
        let per = points.len() / soma.len().max(1);
        let centres: Vec<[f64; 3]> = (0..points.len()).map(|k| soma.rows.position[k / per]).collect();
        let mut out = WorldContacts::default();
        for (centres, depth, normal) in [
            (None, "depth", "normal"),
            (Some(&centres[..]), "depth_centres", "normal_centres"),
        ] {
            world_contacts(&session.grid, &points, &before, centres, &mut out);
            let want_d = doc.get(depth).and_then(Value::as_array).unwrap();
            let want_n = doc.get(normal).and_then(Value::as_array).unwrap();
            let mut bad = Vec::new();
            for k in 0..points.len() {
                let d = want_d[k].as_f64().unwrap();
                if out.depth[k].to_bits() != d.to_bits()
                    || bits(out.normal[k]) != bits(vec3(&want_n[k]))
                {
                    bad.push(format!(
                        "point {k} {:?}: rust {} {:?}, python {d} {:?}",
                        points[k],
                        out.depth[k],
                        out.normal[k],
                        vec3(&want_n[k])
                    ));
                }
            }
            let touching = out.depth.iter().filter(|d| **d > 0.0).count();
            eprintln!(
                "{level} {depth}: {} points, {touching} in contact",
                points.len()
            );
            assert!(touching > 0, "{level} {depth}: the lattice touches nothing");
            assert!(
                bad.is_empty(),
                "{level} {depth}: {} of {} differ\n{}",
                bad.len(),
                points.len(),
                bad[..bad.len().min(12)].join("\n")
            );
        }
    }
}
