//! Faults found by the 4.0 review (REVIEW.md), each shown by a test that
//! failed before it was mended.

use fio_json::Value;

fn ids(level: &fio_json::Map, key: &str) -> Vec<String> {
    let Some(Value::Array(rows)) = level.get(key) else {
        panic!("no {key}")
    };
    rows.iter()
        .map(|r| {
            let o = r.as_object().unwrap();
            let o = match o.get("properties") {
                Some(Value::Object(p)) if key == "things" => p,
                _ => o,
            };
            o.get("id")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string()
        })
        .collect()
}

/// An object with no id is given one by its place in the file. Another
/// object may already carry that very id (it stood there when the map was
/// last saved): the two must not end up sharing it.
#[test]
fn an_id_given_by_place_is_never_one_another_object_has() {
    for key in ["brushes", "things"] {
        // What the first object of a file is called when it has no id.
        let one = match key {
            "brushes" => r#"{"brushes":[{"pos":[0,0,0],"size":[8,8,8]}],"things":[]}"#,
            _ => r#"{"brushes":[],"things":[{"type":"light","pos":[0,0,0],"properties":{}}]}"#,
        };
        let mut level = fio_json::parse(one).unwrap().as_object().unwrap().clone();
        fio_world::ids::mend(&mut level);
        let first = ids(&level, key).remove(0);
        assert_eq!(first.len(), 36);
        // The same file later: a new object with no id before the one that
        // was given that id.
        let two = match key {
            "brushes" => format!(
                r#"{{"brushes":[{{"pos":[64,0,0],"size":[8,8,8]}},{{"id":"{first}","pos":[0,0,0],"size":[8,8,8]}}],"things":[]}}"#
            ),
            _ => format!(
                r#"{{"brushes":[],"things":[{{"type":"light","pos":[64,0,0],"properties":{{}}}},{{"type":"light","pos":[0,0,0],"properties":{{"id":"{first}"}}}}]}}"#
            ),
        };
        let mut level = fio_json::parse(&two).unwrap().as_object().unwrap().clone();
        fio_world::ids::mend(&mut level);
        let got = ids(&level, key);
        assert_ne!(got[0], got[1], "{key}: two objects share a UUID");
        assert_eq!(got[1], first, "{key}: the object that had the id keeps it");
    }
}
