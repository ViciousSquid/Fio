//! Field-level record deltas for undo (`history::Change::Edit`).
//!
//! An edit is recorded with the whole record before and after while its
//! operation is open (a drag rewrites the same row every frame), then
//! compressed to the fields that changed when the step is committed. A
//! nested object that changed on both sides (an entity's `properties`) is
//! diffed one level down, so changing one property of a large entity stores
//! that property, not the entity.
//!
//! Exactness: Python's undo restores a JSON snapshot, so key *order* is part
//! of the result (it reaches the saved file). A delta is kept only if
//! replaying it forward over `before` and backward over `after` reproduces
//! both records with identical key order; otherwise the whole records are
//! kept. `Map`'s equality is order-sensitive, so `==` checks exactly that.

use fio_json::{Map, Value};

#[derive(Clone, Debug, PartialEq)]
pub enum Field {
    /// `key` was `before` and became `after` (`None`: absent).
    Set {
        key: fio_json::Key,
        before: Option<Value>,
        after: Option<Value>,
    },
    /// `key` holds an object on both sides; `delta` changes it.
    Nested { key: fio_json::Key, delta: Delta },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Delta {
    pub fields: Vec<Field>,
}

/// One recorded edit of a record.
#[derive(Clone, Debug, PartialEq)]
pub enum Patch {
    Whole { before: Map, after: Map },
    Fields(Delta),
}

fn diff_maps(before: &Map, after: &Map, depth: u8) -> Delta {
    let mut fields = Vec::new();
    for (k, a) in after.iter() {
        match before.get(k) {
            Some(b) if b == a => {}
            Some(Value::Object(bo)) if depth > 0 => match a {
                Value::Object(ao) => fields.push(Field::Nested {
                    key: k.clone(),
                    delta: diff_maps(bo, ao, depth - 1),
                }),
                _ => fields.push(Field::Set {
                    key: k.clone(),
                    before: Some(Value::Object(bo.clone())),
                    after: Some(a.clone()),
                }),
            },
            b => fields.push(Field::Set {
                key: k.clone(),
                before: b.cloned(),
                after: Some(a.clone()),
            }),
        }
    }
    for (k, b) in before.iter() {
        if !after.contains_key(k) {
            fields.push(Field::Set {
                key: k.clone(),
                before: Some(b.clone()),
                after: None,
            });
        }
    }
    Delta { fields }
}

fn apply_delta(m: &mut Map, d: &Delta, forward: bool) {
    // Forward: in `after` order (new keys append in that order). Backward:
    // the reverse, so keys removed forward come back in `before` order
    // where that is possible (verified by `diff`).
    let iter: Box<dyn Iterator<Item = &Field>> = if forward {
        Box::new(d.fields.iter())
    } else {
        Box::new(d.fields.iter().rev())
    };
    for f in iter {
        match f {
            Field::Set { key, before, after } => match if forward { after } else { before } {
                Some(v) => {
                    m.insert(key.clone(), v.clone());
                }
                None => {
                    m.remove(key);
                }
            },
            Field::Nested { key, delta } => {
                if let Some(Value::Object(inner)) = m.get_mut(key) {
                    apply_delta(inner, delta, forward);
                }
            }
        }
    }
}

impl Patch {
    /// The smallest exact patch from `before` to `after`.
    pub fn diff(before: Map, after: Map) -> Patch {
        let d = diff_maps(&before, &after, 1);
        let mut fwd = before.clone();
        apply_delta(&mut fwd, &d, true);
        let mut back = after.clone();
        apply_delta(&mut back, &d, false);
        if fwd == after && back == before {
            Patch::Fields(d)
        } else {
            Patch::Whole { before, after }
        }
    }

    /// The record this patch produces from `current` (which is the patch's
    /// `before` when `forward`, its `after` otherwise).
    pub fn apply(&self, current: &Map, forward: bool) -> Map {
        match self {
            Patch::Whole { before, after } => if forward { after } else { before }.clone(),
            Patch::Fields(d) => {
                let mut m = current.clone();
                apply_delta(&mut m, d, forward);
                m
            }
        }
    }

    /// Approximate heap size of what the patch keeps (bytes of JSON text).
    pub fn weight(&self) -> usize {
        match self {
            Patch::Whole { before, after } => {
                fio_json::dumps_compact(&Value::Object(before.clone())).len()
                    + fio_json::dumps_compact(&Value::Object(after.clone())).len()
            }
            Patch::Fields(d) => delta_weight(d),
        }
    }
}

fn delta_weight(d: &Delta) -> usize {
    d.fields
        .iter()
        .map(|f| match f {
            Field::Set { key, before, after } => {
                key.len()
                    + before
                        .as_ref()
                        .map_or(0, |v| fio_json::dumps_compact(v).len())
                    + after
                        .as_ref()
                        .map_or(0, |v| fio_json::dumps_compact(v).len())
            }
            Field::Nested { key, delta } => key.len() + delta_weight(delta),
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn obj(s: &str) -> Map {
        match fio_json::parse(s).unwrap() {
            Value::Object(m) => m,
            _ => panic!(),
        }
    }

    fn round_trip(a: &str, b: &str) -> Patch {
        let (a, b) = (obj(a), obj(b));
        let p = Patch::diff(a.clone(), b.clone());
        assert_eq!(p.apply(&a, true), b);
        assert_eq!(p.apply(&b, false), a);
        p
    }

    #[test]
    fn value_change_is_a_field() {
        let p = round_trip(
            r#"{"id":"x","pos":[0,0,0],"size":[1,2,3]}"#,
            r#"{"id":"x","pos":[16,0,0],"size":[1,2,3]}"#,
        );
        assert!(matches!(&p, Patch::Fields(d) if d.fields.len() == 1));
    }

    #[test]
    fn nested_property_change() {
        let big = (0..200)
            .map(|i| format!(r#""k{i}":{i}"#))
            .collect::<Vec<_>>()
            .join(",");
        let a = format!(r#"{{"type":"Light","pos":[0,0,0],"properties":{{{big},"name":"L"}}}}"#);
        let b = format!(r#"{{"type":"Light","pos":[0,0,0],"properties":{{{big},"name":"M"}}}}"#);
        let p = round_trip(&a, &b);
        assert!(p.weight() < 40, "{}", p.weight());
    }

    #[test]
    fn added_and_removed_keys_keep_order() {
        round_trip(r#"{"a":1,"b":2,"c":3}"#, r#"{"a":1,"c":3,"d":4}"#);
        // Removing a middle key: re-inserting it backward would append, so
        // the patch falls back to whole records (still exact).
        let p = round_trip(r#"{"a":1,"b":2,"c":3}"#, r#"{"a":1,"c":3}"#);
        assert!(matches!(p, Patch::Whole { .. }));
        // Removing the last key is exact as a field.
        let p = round_trip(r#"{"a":1,"b":2,"c":3}"#, r#"{"a":1,"b":2}"#);
        assert!(matches!(p, Patch::Fields(_)));
    }

    #[test]
    fn reordered_keys_fall_back() {
        let p = round_trip(r#"{"a":1,"b":2}"#, r#"{"b":2,"a":1}"#);
        assert!(matches!(p, Patch::Whole { .. }));
    }
}
