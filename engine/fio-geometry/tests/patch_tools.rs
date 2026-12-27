//! The curves' tools: more and fewer sections, caps, thickening, bending,
//! shared edges and a corner's texture. Each is held to what it is for.

use fio_geometry::patch::{self, Grid};
use fio_geometry::patch_corner::{corner_mapping, face_maps};
use fio_geometry::patch_mesh::mesh_of;
use fio_geometry::patch_seams::{find_seams, seam_meshes, shared_edges, SeamCurve};
use fio_geometry::patch_tools::{self as pt, Along, CapKind};
use fio_json::Map;
use fio_math::DVec3;

fn v(x: f64, y: f64, z: f64) -> DVec3 {
    DVec3::new(x, y, z)
}

fn shape(kind: &str, lo: DVec3, hi: DVec3, size: (usize, usize)) -> Map {
    pt::shape_curve("i".into(), kind, lo, hi, "rock.png", size).unwrap()
}

fn grid(b: &Map) -> Grid {
    patch::world_grid(b).unwrap()
}

/// Where a curve's own points are in the world.
fn place(b: &Map) -> DVec3 {
    grid(b).points[0] - patch::grid(b.get("patch").unwrap().as_object().unwrap()).unwrap().points[0]
}

fn near(a: &[DVec3], b: &[DVec3], by: f64) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (*a - *b).length() < by)
}

/// A flat strip along x: 3 across (z), `2 * n + 1` along.
fn strip(n: usize, length: f64) -> Grid {
    let last = 2 * n;
    let points = (0..=last).flat_map(|r| {
        (0..3).map(move |c| v(length * r as f64 / last as f64, 0.0, 16.0 * c as f64 - 16.0))
    });
    Grid { width: 3, height: last + 1, points: points.collect() }
}

/// How long the middle line of `g` is, and which way it goes at its end.
fn middle(g: &Grid) -> (f64, DVec3) {
    let (rows, cols, p) = patch::surface(g, 1, 64);
    let (rows, cols, at): (usize, usize, Box<dyn Fn(usize) -> DVec3>) = if rows > cols {
        (rows, cols, Box::new(|r| p[r * cols + cols / 2]))
    } else {
        let (rows, cols, p) = patch::surface(g, 64, 1);
        (rows, cols, Box::new(move |r| p[r * cols + cols / 2]))
    };
    assert!(rows > cols);
    let line: Vec<DVec3> = (0..rows).map(at).collect();
    let length = line.windows(2).map(|w| (w[1] - w[0]).length()).sum();
    let end = line[rows - 1] - line[rows - 2];
    (length, end / end.length())
}

/// A section more is two points more and the same surface; taken out again,
/// the grid is the old one; and it never leaves 3 to 31 points.
#[test]
fn a_section_more_keeps_the_surface() {
    let b = shape("cylinder", DVec3::ZERO, DVec3::splat(128.0), (3, 3));
    let g = grid(&b);
    for (rows, cols) in [(1, 0), (0, 1), (1, 1)] {
        for at in [None, Some(0)] {
            let more = pt::resize_grid(&g, rows, cols, at).unwrap();
            assert_eq!(more.height as i32, g.height as i32 + 2 * rows);
            assert_eq!(more.width as i32, g.width as i32 + 2 * cols);
            // The ends stay, and no point leaves the box of the old ones.
            assert!((more.at(0, 0) - g.at(0, 0)).length() < 1e-9);
            let ((lo, hi), (a, b)) = (g.bounds(), more.bounds());
            assert!((a - lo).min_element() > -1e-9 && (hi - b).min_element() > -1e-9);
            let back = pt::resize_grid(&more, -rows, -cols, at).unwrap();
            assert!(near(&back.points, &g.points, 1e-6), "{rows} {cols} {at:?}");
        }
    }
    assert!(pt::resize_grid(&strip(1, 64.0), -1, 0, None).is_none());
    assert!(pt::resize_grid(&strip(15, 64.0), 1, 0, None).is_none());
}

#[test]
fn a_transposed_curve_faces_the_same_way() {
    let g = grid(&shape("cylinder", DVec3::ZERO, v(128.0, 64.0, 128.0), (3, 3)));
    let t = pt::transpose(&g);
    assert_eq!((t.width, t.height), (g.height, g.width));
    let out = |g: &Grid| {
        let c = v(64.0, 32.0, 64.0);
        let n = pt::control_normals(g, false);
        g.points.iter().zip(n).map(|(p, n)| (*p - c).dot(n)).sum::<f64>()
    };
    assert!(out(&g) * out(&t) > 0.0, "{} {}", out(&g), out(&t));
    assert!((pt::mean_facing(&strip(2, 64.0)) - pt::mean_facing(&pt::transpose(&strip(2, 64.0)))).length() < 1e-9);
}

#[test]
fn rows_are_spaced_evenly_between_their_ends() {
    let mut g = strip(2, 64.0);
    for r in 1..4 {
        for c in 0..3 {
            g.points[r * 3 + c].x = [0.0, 3.0, 9.0, 20.0][r];
        }
    }
    let even = strip(2, 64.0);
    assert!(near(&pt::redisperse(&g, Along::Rows, false).points, &even.points, 1e-9));
    assert!(near(&pt::space_evenly(&g, Along::Rows).points, &even.points, 1e-2));
    // Between: only the middle row of each section moves.
    let half = pt::redisperse(&g, Along::Rows, true);
    let x: Vec<f64> = (0..5).map(|r| half.at(r, 1).x).collect();
    assert_eq!(x, [0.0, 4.5, 9.0, 36.5, 64.0]);
    // Across, a strip is even already.
    assert!(near(&pt::space_evenly(&g, Along::Columns).points, &g.points, 1e-9));
}

fn ids() -> impl FnMut() -> String {
    let mut n = 0;
    move || {
        n += 1;
        format!("cap {n}")
    }
}

/// A cylinder's caps close it: flat, on its two rims, facing out.
#[test]
fn a_cylinder_is_capped_top_and_bottom() {
    let b = shape("cylinder", DVec3::ZERO, v(128.0, 64.0, 128.0), (3, 3));
    assert!(!pt::needs_cap_kind(&b));
    let caps = pt::cap(&b, None, &mut ids()).unwrap();
    assert_eq!(caps.len(), 2);
    let mut heights = Vec::new();
    for cap in &caps {
        let m = mesh_of(cap).unwrap();
        let at = place(cap);
        let y = m.positions[0].y + at.y;
        assert!(m.positions.iter().all(|p| (p.y + at.y - y).abs() < 1e-6), "flat");
        let up = if y > 32.0 { 1.0 } else { -1.0 };
        assert!(m.normals.iter().all(|n| n.y * up > 0.999), "outward");
        let (lo, hi) = grid(cap).bounds();
        assert!((hi - lo - v(128.0, 0.0, 128.0)).length() < 1e-6);
        assert!(cap.get("id").unwrap().as_str().unwrap().starts_with("cap "));
        heights.push(y.round() as i32);
    }
    heights.sort_unstable();
    assert_eq!(heights, [0, 64]);
}

/// An open curve asks what cap it is to have, and only the fitting ones do.
#[test]
fn an_open_curves_cap_is_chosen() {
    let b = shape("bevel", DVec3::ZERO, DVec3::splat(64.0), (3, 3));
    assert!(pt::needs_cap_kind(&b));
    assert!(pt::cap(&b, None, &mut ids()).unwrap_err().contains("choose a cap"));
    assert!(pt::cap(&b, Some(CapKind::EndCap), &mut ids()).unwrap_err().contains("5 points across"));
    for kind in [CapKind::Bevel, CapKind::InvertedBevel] {
        let caps = pt::cap(&b, Some(kind), &mut ids()).unwrap();
        assert_eq!(caps.len(), 2);
        for (cap, row) in caps.iter().zip([0, 2]) {
            // The cap has the curve's end on its own edge.
            let (cap, end) = (grid(cap), grid(&b).row(row));
            assert!(end.iter().all(|p| cap.points.iter().any(|q| (*q - *p).length() < 1e-9)), "{kind:?}");
        }
    }
}

#[test]
fn a_thickened_curve_has_a_back_and_closed_edges() {
    let b = shape("bevel", DVec3::ZERO, DVec3::splat(64.0), (3, 3));
    let parts = pt::thicken(&b, 8.0, true, &mut ids()).unwrap();
    // The back, and a strip for each of the four open edges.
    assert_eq!(parts.len(), 5);
    let (front, back) = (grid(&b), grid(&parts[0]));
    for (p, q) in front.points.iter().zip(&back.points) {
        assert!(((*p - *q).length() - 8.0).abs() < 1e-6);
    }
    for strip in &parts[1..] {
        let s = grid(strip);
        let on = |g: &Grid| s.points.iter().filter(|p| g.points.iter().any(|q| (**p - *q).length() < 1e-6)).count();
        assert_eq!((on(&front), on(&back)), (3, 3), "one edge of each");
    }
    assert_eq!(pt::thicken(&b, 8.0, false, &mut ids()).unwrap().len(), 1);
    assert!(pt::thicken(&b, 0.0, true, &mut ids()).is_err());
    // A closed tube has only its two ends open.
    let tube = shape("cylinder", DVec3::ZERO, DVec3::splat(64.0), (3, 3));
    assert_eq!(pt::thicken(&tube, 4.0, true, &mut ids()).unwrap().len(), 3);
}

/// Wrapped round a circle, a strip stays as long as it was and ends turned
/// by the angle; the part before the circle does not move.
#[test]
fn a_bend_turns_the_end_and_keeps_the_length() {
    let g = strip(4, 400.0);
    let axis = v(0.0, 0.0, 1.0);
    for angle in [45.0f64, 90.0, 180.0] {
        let bent = pt::wrap_bend(&g, axis, v(100.0, 80.0, 0.0), angle, None).unwrap();
        let (length, end) = middle(&bent);
        // Quadratic sections are not quite a circle.
        assert!((length - 400.0).abs() < 1.0, "{angle}: {length}");
        let a = angle.to_radians();
        assert!((end - v(a.cos(), a.sin(), 0.0)).length() < 0.02, "{angle}: {end:?}");
        assert!(bent.points.iter().filter(|p| p.x <= 0.0 && p.y < 1.0).count() >= 3);
    }
    assert_eq!(pt::wrap_bend(&g, axis, v(100.0, 80.0, 0.0), 0.0, None).unwrap().points, g.points);
    // Nothing to bend about on the strip's own middle.
    assert!(pt::wrap_bend(&g, axis, v(100.0, 0.0, 0.0), 90.0, None).is_err());
}

#[test]
fn a_row_bends_about_its_point() {
    let g = strip(2, 64.0);
    let axes = pt::bend_axes(&g);
    assert_eq!(axes, [(Along::Rows, 1), (Along::Rows, 3), (Along::Columns, 1)]);
    let b = pt::bend(&g, Along::Rows, 1, 1, true, 90.0, v(0.0, 0.0, 1.0)).unwrap();
    assert_eq!(b.points[..6], g.points[..6]);
    // What was 16, 32, 48 beyond the row stands on it.
    for r in 2..5 {
        assert!((b.at(r, 1) - v(16.0, 16.0 * (r - 1) as f64, 0.0)).length() < 1e-9);
    }
    assert!(pt::bend(&g, Along::Rows, 9, 0, true, 90.0, v(0.0, 0.0, 1.0)).is_err());
    assert!(pt::bend(&g, Along::Rows, 1, 0, true, 90.0, DVec3::ZERO).is_err());
}

/// Two bevels end to end share an edge, are cut alike along it and are lit
/// as one: no line shows between them.
#[test]
fn curves_that_touch_are_one_surface() {
    let mut a = shape("bevel", DVec3::ZERO, DVec3::splat(64.0), (3, 3));
    let b = shape("bevel", v(0.0, 64.0, 0.0), v(64.0, 128.0, 64.0), (3, 3));
    let far = shape("bevel", v(500.0, 0.0, 0.0), v(564.0, 64.0, 64.0), (3, 3));
    let four = [fio_json::Value::Int(4), fio_json::Value::Int(4)];
    assert!(patch::set_subdivisions(&mut a, &four));
    let brushes = [a, b, far];
    let mut curves: Vec<SeamCurve> = brushes.iter().map(|b| SeamCurve::new(b).unwrap()).collect();
    assert_eq!(shared_edges(&curves.iter().collect::<Vec<_>>()).len(), 1);
    let seams = find_seams(&mut curves.iter_mut().collect::<Vec<_>>());
    assert_eq!(seams.iter().map(Option::is_some).collect::<Vec<_>>(), [true, true, false]);
    let meshes: Vec<_> = seam_meshes(&brushes).into_iter().flatten().collect();
    assert_eq!(meshes.len(), 3);
    let rim = |k: usize| {
        let m = &meshes[k];
        let here = place(&brushes[k]);
        let all = m.positions.iter().map(|p| *p + here).zip(m.normals.iter().copied());
        let mut at: Vec<_> = all.filter(|(p, _)| (p.y - 64.0).abs() < 1e-6).collect();
        at.sort_by(|a, b| a.0.x.total_cmp(&b.0.x).then(a.0.z.total_cmp(&b.0.z)));
        at
    };
    let (one, two) = (rim(0), rim(1));
    assert!(one.len() >= 9 && one.len() == two.len(), "{} {}", one.len(), two.len());
    for (p, q) in one.iter().zip(&two) {
        assert!((p.0 - q.0).length() < 1e-6 && (p.1 - q.1).length() < 1e-6);
    }
}

/// A bevel in a corner has its texture run on from the one wall and arrive
/// on the other.
#[test]
fn a_bevel_takes_its_corners_texture() {
    let curve = shape("bevel", DVec3::ZERO, v(64.0, 128.0, 64.0), (3, 3));
    let g = grid(&curve);
    let (a, c, b) = (g.at(0, 0), g.at(0, 1), g.at(0, 2));
    // A wall behind each end, along the end's own direction.
    let wall = |end: DVec3, texture: &str| {
        let along = (c - end) / (c - end).length();
        let inward = if end == a { b - c } else { a - c };
        let back = inward / inward.length() * -16.0;
        let corners = [end - along * 64.0, c, end + back, v(end.x, 128.0, end.z)];
        let lo = corners.iter().fold(corners[0], |l, p| l.min(*p));
        let hi = corners.iter().fold(corners[0], |h, p| h.max(*p));
        let mut b = Map::new();
        b.insert("pos", fio_json::Value::vec3(((lo + hi) * 0.5).to_array()));
        b.insert("size", fio_json::Value::vec3((hi - lo).to_array()));
        b.insert("texture", texture.into());
        let mut t = Map::new();
        for face in ["north", "south", "east", "west", "top", "down"] {
            t.insert(face, texture.into());
        }
        b.insert("textures", fio_json::Value::Object(t));
        b
    };
    let size = |_: &str| (128.0, 128.0);
    let walls = [wall(a, "brick.png"), wall(b, "brick.png")];
    let m = corner_mapping(&curve, walls.iter(), &size).unwrap();
    assert_eq!(m.texture, "brick.png");
    // The curve's own 0..1 coordinates, as the shader turns them.
    let (mesh, here) = (mesh_of(&curve).unwrap(), place(&curve));
    let drawn = |p: DVec3| {
        let i = (0..mesh.positions.len()).find(|&i| (mesh.positions[i] + here - p).length() < 1e-6).unwrap();
        let (u, w) = (mesh.uvs[i][0] - 0.5, mesh.uvs[i][1] - 0.5);
        let (s, c) = m.angle.to_radians().sin_cos();
        [m.scale.0 * (u * c - w * s + 0.5) + m.shift.0, m.scale.1 * (u * s + w * c + 0.5) + m.shift.1]
    };
    let whole = |d: f64| (d - d.round()).abs() < 1e-6;
    let mut met = 0;
    for (wall, end) in walls.iter().zip([a, b]) {
        let top = v(end.x, 128.0, end.z);
        for f in face_maps(wall, &size) {
            let on = |p: DVec3| f.m.iter().zip(f.c).map(|(m, c)| m.dot(p) + c).collect::<Vec<_>>();
            if (f.normal.dot(end) - f.offset).abs() < 1e-6 && f.normal.y.abs() < 0.5 {
                let same = [end, top].iter().all(|p| (0..2).all(|k| whole(drawn(*p)[k] - on(*p)[k])));
                met += usize::from(same);
            }
        }
    }
    assert!(met >= 1, "the texture runs on from a wall");
    // Walls of two textures lend it none, nor does one that is no surface.
    let two = [wall(a, "brick.png"), wall(b, "rock.png")];
    assert!(corner_mapping(&curve, two.iter(), &size).is_none());
    let caulk = [wall(a, "caulk.png"), wall(b, "caulk.png")];
    assert!(corner_mapping(&curve, caulk.iter(), &size).is_none());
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
