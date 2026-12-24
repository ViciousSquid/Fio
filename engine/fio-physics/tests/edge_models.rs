//! Edge cases of a model file: vertices that are no numbers.

use fio_physics::collision_simplify::{simplify, weld};
use fio_physics::model_mesh::obj_faces;

#[test]
fn a_vertex_that_is_no_number_stops_nothing() {
    for bad in ["nan", "inf", "-1e999", "1e300"] {
        let (vertices, triangles) = obj_faces(&format!(
            "v 0 0 0\nv 64 0 0\nv {bad} 64 0\nv 0 0 64\nf 1 2 3\nf 1 2 4\nf 1 3 4\nf 2 3 4\n"
        ))
        .unwrap();
        assert!(vertices.iter().flatten().all(|c| c.is_finite()), "{bad}");
        let _ = simplify(&vertices, &triangles);
    }
    let (welded, inverse) = weld(&[[f64::NAN, 0.0, 0.0], [1.0, 0.0, 0.0], [f64::NAN, 0.0, 0.0]]);
    assert_eq!(inverse.len(), 3);
    assert!(!welded.is_empty());
}
