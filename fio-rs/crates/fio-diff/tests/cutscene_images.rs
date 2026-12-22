//! A cutscene's images against `engine/cutscene_images.py`
//! (`diff/python/emit_cutscene_image_fixtures.py`): which events are
//! refused and what the others become, how much shows, and where.

use fio_diff::workspace_root;
use fio_json::Value;
use fio_sim::cutscene_images::{image_event, image_rect, ImageEvent};

#[test]
fn images_show_where_and_when_pythons_do() {
    let path = workspace_root().join("diff/fixtures/cutscene_images.json");
    let fixture = fio_json::parse_bytes(&std::fs::read(path).unwrap()).unwrap();
    let rows = |k: &str| fixture.get(k).and_then(Value::as_array).unwrap().clone();
    for row in rows("rects") {
        let row = row.as_array().unwrap();
        let n = |i: usize| row[i].as_f64().unwrap();
        let u = |i: usize| n(i) as u32;
        let got = image_rect(row[0].as_str().unwrap(), n(1), [u(2), u(3)], [u(4), u(5)]);
        assert_eq!(got.map(|v| v as f64), [n(6), n(7), n(8), n(9)], "{row:?}");
    }
    for row in rows("opacity") {
        let row = row.as_array().unwrap();
        let event = ImageEvent::of(row[0].as_object().unwrap());
        assert_eq!(
            event.opacity(row[1].as_f64().unwrap()),
            row[2].as_f64().unwrap(),
            "{row:?}"
        );
    }
    let root = workspace_root().join("..");
    let mut assets = fio_sim::assets::Assets::new(&root);
    for row in rows("events") {
        let row = row.as_array().unwrap();
        let got = image_event(row[0].as_object().unwrap(), &root, &mut |p| {
            assets.exists(p)
        });
        match (&row[1], &got) {
            (Value::Null, Err(_)) => {}
            (Value::Object(want), Ok(got)) => {
                assert_eq!(want.len(), got.len());
                for (k, v) in want.iter() {
                    let same = match (v.as_f64(), got.get(k).and_then(Value::as_f64)) {
                        (Some(a), Some(b)) => a == b,
                        _ => got.get(k) == Some(v),
                    };
                    assert!(same, "{k}: {got:?}\n{want:?}");
                }
            }
            _ => panic!("{:?}: {got:?}", row[0]),
        }
    }
}
