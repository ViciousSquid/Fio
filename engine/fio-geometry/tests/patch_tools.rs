//! The curves' tessellation, seams, tools and corner texturing against
//! Python's (`diff/python/emit_curve_tool_fixtures.py`).

use std::collections::BTreeMap;

use fio_geometry::patch::{self, Grid};
use fio_geometry::patch_mesh::{cage_lines, mesh_of, wire_grid};
use fio_geometry::patch_seams::{seam_meshes, shared_edges, SeamCurve};
use fio_geometry::patch_tools::{self as pt, Along, CapKind};
use fio_geometry::{patch_corner, patch_seams};
use fio_json::{Map, Value};
use fio_math::DVec3;

fn num(v: &Value) -> f64 {
    v.as_f64().unwrap_or_else(|| panic!("a number: {v:?}"))
}
fn v3(v: &Value) -> DVec3 {
    let a = v.as_array().unwrap();
    DVec3::new(num(&a[0]), num(&a[1]), num(&a[2]))
}
fn f3(v: DVec3) -> Value {
    Value::Array(vec![Value::Float(v.x), Value::Float(v.y), Value::Float(v.z)])
}
fn list(v: impl IntoIterator<Item = Value>) -> Value {
    Value::Array(v.into_iter().collect())
}
fn grid_in(v: &Value) -> Grid {
    let rows: Vec<Vec<DVec3>> = v
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r.as_array().unwrap().iter().map(v3).collect())
        .collect();
    Grid::from_rows(&rows)
}
fn rows_out(width: usize, points: &[DVec3]) -> Value {
    list(points.chunks(width).map(|r| list(r.iter().map(|p| f3(*p)))))
}
fn grid_out(g: &Grid) -> Value {
    rows_out(g.width, &g.points)
}
fn vecs(v: &[DVec3]) -> Value {
    list(v.iter().map(|p| f3(*p)))
}
fn obj(items: Vec<(&str, Value)>) -> Value {
    let mut m = Map::new();
    for (k, v) in items {
        m.insert(k, v);
    }
    Value::Object(m)
}
fn int(n: usize) -> Value {
    Value::Int(n as i64)
}
fn brush_out(mut b: Map) -> Value {
    b.remove("id");
    let runtime: Vec<_> = b.keys().filter(|k| k.starts_with('_')).cloned().collect();
    for k in runtime {
        b.remove(&k);
    }
    Value::Object(b)
}
fn along(s: &str) -> Along {
    match s {
        "row" | "rows" | "intermediate_rows" => Along::Rows,
        _ => Along::Columns,
    }
}

/// Where `got` is not `want`, numbers to within `tol` of their size.
fn differs(got: &Value, want: &Value, tol: f64, at: &str) -> Option<String> {
    let nums = (got.as_f64(), want.as_f64());
    if let (Some(a), Some(b)) = nums {
        return ((a - b).abs() > tol * a.abs().max(b.abs()).max(1.0)).then(|| format!("{at}: {a} for {b}"));
    }
    match (got, want) {
        (Value::Array(a), Value::Array(b)) => {
            if a.len() != b.len() {
                return Some(format!("{at}: {} items for {}", a.len(), b.len()));
            }
            a.iter().zip(b).enumerate().find_map(|(i, (a, b))| differs(a, b, tol, &format!("{at}[{i}]")))
        }
        (Value::Object(a), Value::Object(b)) => {
            let keys = |m: &Map| -> Vec<String> { m.keys().map(|k| k.to_string()).collect() };
            if keys(a) != keys(b) {
                return Some(format!("{at}: keys {:?} for {:?}", keys(a), keys(b)));
            }
            b.iter().find_map(|(k, v)| differs(a.get(k.as_str()).unwrap(), v, tol, &format!("{at}.{k}")))
        }
        _ => (got != want).then(|| format!("{at}: {got:?} for {want:?}")),
    }
}

fn run(op: &str, c: &Map) -> Result<Value, String> {
    let get = |k: &str| c.get(k).unwrap_or_else(|| panic!("{op}: {k}"));
    let brush = || get("brush").as_object().unwrap();
    let grid = || grid_in(get("grid"));
    let text = |k: &str| get(k).as_str().unwrap();
    let flag = |k: &str| get(k).truthy();
    let id = || "123e4567-e89b-12d3-a456-426614174000".to_string();
    let many = |r: Result<Vec<Map>, String>| r.map(|v| list(v.into_iter().map(brush_out)));
    Ok(match op {
        "shape" => {
            let size = (num(get("width")) as usize, num(get("height")) as usize);
            brush_out(pt::shape_curve(id(), text("kind"), v3(get("lo")), v3(get("hi")), "rock.png", size)?)
        }
        "preset" => brush_out(pt::make_curve(id(), text("kind"), v3(get("base")), "rock.png", None)?),
        "from_brush" => brush_out(pt::curve_from_brush(id(), text("kind"), brush(), None, None)?),
        "mesh" => {
            let m = mesh_of(brush()).unwrap();
            assert_eq!(m.triangles().count(), m.triangle_count());
            obj(vec![
                ("positions", vecs(&m.positions)),
                ("normals", vecs(&m.normals)),
                ("uvs", list(m.uvs.iter().map(|u| list(u.map(Value::Float))))),
                ("indices", list(m.triangles().map(|t| list(t.map(|i| int(i as usize)))))),
                ("rows", int(m.rows)),
                ("cols", int(m.cols)),
                ("extent", list([m.extent.0, m.extent.1].map(Value::Float))),
            ])
        }
        "wire" => {
            let (_, cols, p) = wire_grid(brush()).unwrap();
            rows_out(cols, &p)
        }
        "cage" => {
            let g = patch::grid(brush().get("patch").unwrap().as_object().unwrap()).unwrap();
            list(cage_lines(g.width, g.height).map(|(a, b)| list([f3(g.points[a]), f3(g.points[b])])))
        }
        "rays" => {
            let m = mesh_of(brush()).unwrap();
            list(get("rays").as_array().unwrap().iter().map(|r| {
                let r = r.as_array().unwrap();
                m.ray_hit(v3(&r[0]), v3(&r[1])).map_or(Value::Null, Value::Float)
            }))
        }
        "resize" => {
            let n = |k: &str| num(get(k)) as i32;
            let at = get("at").as_f64().map(|v| v as i64);
            pt::resize_grid(&grid(), n("rows"), n("cols"), at).map_or(Value::Null, |g| grid_out(&g))
        }
        "normals" => rows_out(grid().width, &pt::control_normals(&grid(), flag("inverted"))),
        "facing" => f3(pt::mean_facing(&grid())),
        "transpose" => grid_out(&pt::transpose(&grid())),
        "even" => grid_out(&pt::space_evenly(&grid(), along(text("which")))),
        "redisperse" => {
            let mode = text("mode");
            grid_out(&pt::redisperse(&grid(), along(mode), mode.starts_with("inter")))
        }
        "cap" => {
            let kind = get("kind").as_str().map(|k| match k {
                "bevel" => CapKind::Bevel,
                "endcap" => CapKind::EndCap,
                "inverted_bevel" => CapKind::InvertedBevel,
                "inverted_endcap" => CapKind::InvertedEndCap,
                k => panic!("{k}"),
            });
            many(pt::cap(brush(), kind, &mut { id }))?
        }
        "thicken" => many(pt::thicken(brush(), num(get("amount")), flag("seams"), &mut { id }))?,
        "axes" => list(pt::bend_axes(&grid()).into_iter().map(|(l, i)| {
            list([Value::Str(if l == Along::Rows { "row" } else { "column" }.into()), int(i)])
        })),
        "bend" => {
            let n = |k: &str| num(get(k)) as usize;
            let line = along(text("line"));
            let (angle, axis) = (num(get("angle")), v3(get("axis")));
            grid_out(&pt::bend(&grid(), line, n("index"), n("pivot"), flag("upper"), angle, axis)?)
        }
        "frame" => {
            let f = pt::bend_frame(&grid(), v3(get("axis")), None)?;
            obj(vec![
                ("along", Value::Str(if f.along == Along::Rows { "rows" } else { "columns" }.into())),
                ("start", f3(f.start)),
                ("dir", f3(f.dir)),
                ("side", f3(f.side)),
                ("length", Value::Float(f.length)),
                ("radius", Value::Float(f.radius)),
            ])
        }
        "wrap" => grid_out(&pt::wrap_bend(&grid(), v3(get("axis")), v3(get("centre")), num(get("angle")), None)?),
        "edges" => {
            // Python numbers every brush; here only the curves are given.
            let brushes = get("brushes").as_array().unwrap();
            let curves: Vec<(usize, SeamCurve)> = brushes
                .iter()
                .enumerate()
                .filter_map(|(i, b)| Some((i, SeamCurve::new(b.as_object().unwrap())?)))
                .collect();
            let refs: Vec<&SeamCurve> = curves.iter().map(|c| &c.1).collect();
            list(shared_edges(&refs).into_iter().map(|(i, a, j, b, rev)| {
                list([int(curves[i].0), int(a), int(curves[j].0), int(b), Value::Bool(rev)])
            }))
        }
        "seams" => {
            let brushes: Vec<Map> =
                get("brushes").as_array().unwrap().iter().map(|b| b.as_object().unwrap().clone()).collect();
            let mut curves: Vec<Option<SeamCurve>> = brushes.iter().map(SeamCurve::new).collect();
            let mut some: Vec<&mut SeamCurve> = curves.iter_mut().flatten().collect();
            let mut seams = patch_seams::find_seams(&mut some).into_iter();
            list(seam_meshes(&brushes).into_iter().map(|m| {
                let Some((m, Some(s))) = m.map(|m| (m, seams.next().unwrap())) else { return Value::Null };
                obj(vec![
                    ("sub", list([int(s.sub.0), int(s.sub.1)])),
                    ("edge", list(s.normals.iter().map(|n| int(n.0 as usize)))),
                    ("normals", vecs(&m.normals)),
                ])
            }))
        }
        "corner" => {
            let sizes = get("sizes").as_object().unwrap().clone();
            let size = |name: &str| {
                sizes.get(name).and_then(Value::as_array).map_or((128.0, 128.0), |a| (num(&a[0]), num(&a[1])))
            };
            let walls: Vec<Map> =
                get("walls").as_array().unwrap().iter().map(|b| b.as_object().unwrap().clone()).collect();
            patch_corner::corner_mapping(brush(), walls.iter(), &size).map_or(Value::Null, |m| {
                let pair = |p: (f64, f64)| list([Value::Float(p.0), Value::Float(p.1)]);
                list([Value::Str(m.texture), pair(m.scale), pair(m.shift), Value::Float(m.angle)])
            })
        }
        op => panic!("no operation {op}"),
    })
}

#[test]
fn the_curve_tools_match_python() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/diff/fixtures/curves/tools.json");
    let cases = fio_json::parse_bytes(&std::fs::read(path).unwrap()).unwrap();
    let mut wrong = Vec::new();
    let mut count: BTreeMap<String, usize> = BTreeMap::new();
    for (i, c) in cases.as_array().unwrap().iter().enumerate() {
        let c = c.as_object().unwrap();
        let op = c.get("op").unwrap().as_str().unwrap();
        *count.entry(op.to_string()).or_default() += 1;
        let bad = match (run(op, c), c.get("error").and_then(Value::as_str)) {
            (Err(e), Some(want)) => (e != want).then(|| format!("refused with {e:?} for {want:?}")),
            (Err(e), None) => Some(format!("refused: {e}")),
            (Ok(_), Some(want)) => Some(format!("not refused: {want}")),
            // A closed surface's facing is nothing but what its parts leave.
            (Ok(got), None) => differs(&got, c.get("out").unwrap(), if op == "facing" { 1e-7 } else { 1e-9 }, ""),
        };
        if let Some(bad) = bad {
            wrong.push(format!("case {i} {op}: {bad}"));
        }
    }
    assert!(count.len() >= 22, "every operation is there: {count:?}");
    assert!(wrong.is_empty(), "{} wrong:\n{}", wrong.len(), wrong[..wrong.len().min(40)].join("\n"));
}

/// A normal map's axes are how the surface really moves with its texture.
#[test]
fn a_meshs_axes_follow_its_texture_coordinates() {
    let lo = DVec3::ZERO;
    let c = pt::shape_curve("i".into(), "cylinder", lo, DVec3::splat(128.0), "a.png", (3, 3)).unwrap();
    let m = mesh_of(&c).unwrap();
    for i in 0..m.positions.len() {
        let (u, v) = m.axes(i).unwrap();
        assert!(u.dot(m.normals[i]).abs() < 1e-9 * u.length(), "along the surface");
        assert!((v - DVec3::new(0.0, 128.0, 0.0)).length() < 1e-6, "up the cylinder");
        assert!((u.length() - m.extent.0).abs() < 0.2 * m.extent.0, "{} of {}", u.length(), m.extent.0);
    }
    // A dome's pole is one point: no axes there.
    let c = pt::shape_curve("i".into(), "dome", lo, DVec3::splat(128.0), "a.png", (3, 3)).unwrap();
    let m = mesh_of(&c).unwrap();
    assert!(m.axes(m.positions.len() - 1).is_none());
}

/// How long the work of a map of curves takes: 400 cylinders in stacks of
/// ten. `cargo test --release -p fio-geometry --test patch_tools -- --ignored --nocapture`
#[test]
#[ignore = "a measurement"]
fn time_curves() {
    use fio_geometry::patch_mesh::mesh_of;
    use fio_geometry::patch_seams::{find_seams, SeamCurve};
    let brushes: Vec<fio_json::Map> = (0..400)
        .map(|i| {
            let at = DVec3::new(f64::from(i / 10) * 512.0, f64::from(i % 10) * 128.0, 0.0);
            pt::make_curve(i.to_string(), "cylinder", at, "rock.png", None).unwrap()
        })
        .collect();
    let t = std::time::Instant::now();
    let n: usize = brushes.iter().map(|b| mesh_of(b).unwrap().triangle_count()).sum();
    let mesh = t.elapsed();
    let mut curves: Vec<SeamCurve> = brushes.iter().map(|b| SeamCurve::new(b).unwrap()).collect();
    let t = std::time::Instant::now();
    let joined = find_seams(&mut curves.iter_mut().collect::<Vec<_>>()).iter().flatten().count();
    let first = t.elapsed();
    let t = std::time::Instant::now();
    find_seams(&mut curves.iter_mut().collect::<Vec<_>>());
    println!("{} curves, {n} triangles in {mesh:?}; {joined} joined in {first:?}, again {:?}", brushes.len(), t.elapsed());
}
