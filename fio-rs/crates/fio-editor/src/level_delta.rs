//! What changed inside a top-level map value (`terrain_data`,
//! `additional_terrains`), for undo (`history::Change::Level`).
//!
//! A terrain's record holds every painted and sculpted tile, megabytes of
//! it; a stroke changes a few. The step keeps those: objects by key, lists
//! by the runs of items that differ. As with `delta.rs`, a delta is kept
//! only if it reproduces both sides exactly, key order included; otherwise
//! both sides are kept whole.

use fio_json::{Key, Map, Value};

#[derive(Clone, Debug, PartialEq)]
pub struct LevelDelta(Node);

#[derive(Clone, Debug, PartialEq)]
enum Node {
    /// One value became another (`None`: absent).
    Whole(Option<Value>, Option<Value>),
    Object {
        fields: Vec<(Key, Node)>,
        /// The keys in order on both sides, where a key came or went.
        order: Option<(Vec<Key>, Vec<Key>)>,
    },
    List(Vec<Hunk>),
}

/// Items `at.0..` of the list before became items `at.1..` of it after.
#[derive(Clone, Debug, PartialEq)]
struct Hunk {
    at: (usize, usize),
    what: Run,
}

#[derive(Clone, Debug, PartialEq)]
enum Run {
    /// One item changed inside.
    Item(Node),
    Items(Vec<Value>, Vec<Value>),
}

/// Pairs of list items compared before a changed stretch is kept as one.
const MAX_COMPARED: usize = 1 << 20;

fn diff(before: &Value, after: &Value) -> Node {
    match (before, after) {
        (Value::Object(b), Value::Object(a)) => diff_objects(b, a),
        (Value::Array(b), Value::Array(a)) => Node::List(diff_lists(b, a)),
        _ => Node::Whole(Some(before.clone()), Some(after.clone())),
    }
}

fn diff_objects(before: &Map, after: &Map) -> Node {
    let mut fields = Vec::new();
    for (k, a) in after.iter() {
        match before.get(k) {
            Some(b) if b == a => {}
            Some(b) => fields.push((k.clone(), diff(b, a))),
            None => fields.push((k.clone(), Node::Whole(None, Some(a.clone())))),
        }
    }
    for (k, b) in before.iter() {
        if !after.contains_key(k) {
            fields.push((k.clone(), Node::Whole(Some(b.clone()), None)));
        }
    }
    let order = (!before.same_keys(after)).then(|| {
        let keys = |m: &Map| m.iter().map(|(k, _)| k.clone()).collect();
        (keys(before), keys(after))
    });
    Node::Object { fields, order }
}

fn diff_lists(before: &[Value], after: &[Value]) -> Vec<Hunk> {
    let head = before.iter().zip(after).take_while(|(b, a)| b == a).count();
    let (b, a) = (&before[head..], &after[head..]);
    let tail = (b.iter().rev().zip(a.iter().rev()))
        .take_while(|(b, a)| b == a)
        .count();
    let (b, a) = (&b[..b.len() - tail], &a[..a.len() - tail]);
    let mut hunks = Vec::new();
    let mut close = |i0: usize, i1: usize, j0: usize, j1: usize| {
        if i0 == i1 && j0 == j1 {
            return;
        }
        let what = if i1 - i0 == j1 - j0 {
            // Items changed in place.
            for (i, j) in (i0..i1).zip(j0..j1) {
                hunks.push(Hunk {
                    at: (head + i, head + j),
                    what: Run::Item(diff(&b[i], &a[j])),
                });
            }
            return;
        } else {
            Run::Items(b[i0..i1].to_vec(), a[j0..j1].to_vec())
        };
        let at = (head + i0, head + j0);
        hunks.push(Hunk { at, what });
    };
    if b.len().saturating_mul(a.len()) > MAX_COMPARED {
        close(0, b.len(), 0, a.len());
        return hunks;
    }
    // Items that are still there, in order.
    let (mut i0, mut j0) = (0, 0);
    for (i, item) in b.iter().enumerate() {
        if let Some(j) = a[j0..].iter().position(|v| v == item) {
            close(i0, i, j0, j0 + j);
            (i0, j0) = (i + 1, j0 + j + 1);
        }
    }
    close(i0, b.len(), j0, a.len());
    hunks
}

fn apply(node: &Node, value: Option<Value>, forward: bool) -> Option<Value> {
    match (node, value) {
        (Node::Whole(before, after), _) => if forward { after } else { before }.clone(),
        (Node::Object { fields, order }, Some(Value::Object(mut m))) => {
            for (k, n) in fields {
                let held = m.get_mut(k).map(std::mem::take);
                match apply(n, held, forward) {
                    Some(v) => m.insert(k.clone(), v),
                    None => m.remove(k),
                };
            }
            if let Some((before, after)) = order {
                let order = if forward { after } else { before };
                let sorted = order
                    .iter()
                    .filter_map(|k| Some((k.clone(), std::mem::take(m.get_mut(k)?))));
                m = Map::from_unique_entries(sorted.collect());
            }
            Some(Value::Object(m))
        }
        (Node::List(hunks), Some(Value::Array(list))) => {
            let mut out = Vec::with_capacity(list.len());
            let mut rest = list.into_iter();
            let mut at = 0;
            for h in hunks {
                let from = if forward { h.at.0 } else { h.at.1 };
                out.extend(rest.by_ref().take(from.saturating_sub(at)));
                at = from;
                match &h.what {
                    Run::Item(n) => {
                        out.extend(apply(n, rest.next(), forward));
                        at += 1;
                    }
                    Run::Items(before, after) => {
                        let (old, new) = if forward {
                            (before, after)
                        } else {
                            (after, before)
                        };
                        rest.by_ref().take(old.len()).for_each(drop);
                        at += old.len();
                        out.extend(new.iter().cloned());
                    }
                }
            }
            out.extend(rest);
            Some(Value::Array(out))
        }
        // Not the value this delta was made for.
        (_, value) => value,
    }
}

fn weight(node: &Node) -> usize {
    let text = |v: &Value| fio_json::dumps_compact(v).len();
    match node {
        Node::Whole(b, a) => b.iter().chain(a).map(text).sum(),
        Node::Object { fields, .. } => fields.iter().map(|(k, n)| k.len() + weight(n)).sum(),
        Node::List(hunks) => hunks
            .iter()
            .map(|h| match &h.what {
                Run::Item(n) => weight(n),
                Run::Items(b, a) => b.iter().chain(a).map(text).sum(),
            })
            .sum(),
    }
}

impl LevelDelta {
    /// The smallest exact delta from `before` to `after`.
    pub fn diff(before: Option<Value>, after: Option<Value>) -> LevelDelta {
        if let (Some(b), Some(a)) = (&before, &after) {
            let node = diff(b, a);
            if apply(&node, before.clone(), true) == after
                && apply(&node, after.clone(), false) == before
            {
                return LevelDelta(node);
            }
        }
        LevelDelta(Node::Whole(before, after))
    }

    /// The value after (`forward`) or before it, from the one on the other
    /// side.
    pub fn apply(&self, current: Option<Value>, forward: bool) -> Option<Value> {
        apply(&self.0, current, forward)
    }

    /// Approximate bytes kept.
    pub fn weight(&self) -> usize {
        weight(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round(a: &str, b: &str) -> LevelDelta {
        let (a, b) = (fio_json::parse(a).unwrap(), fio_json::parse(b).unwrap());
        let d = LevelDelta::diff(Some(a.clone()), Some(b.clone()));
        assert_eq!(d.apply(Some(a.clone()), true), Some(b.clone()));
        assert_eq!(d.apply(Some(b), false), Some(a));
        d
    }

    #[test]
    fn a_stroke_keeps_its_tiles() {
        let tile = |i: usize, c: char| {
            let data = c.to_string().repeat(1000);
            format!(r#"{{"tile":[0,{i}],"data":"{data}"}}"#)
        };
        let list = |t: &[(usize, char)]| {
            let t: Vec<String> = t.iter().map(|&(i, c)| tile(i, c)).collect();
            format!(r#"{{"seed":4,"tiles":[{}],"id":"a"}}"#, t.join(","))
        };
        let before: Vec<(usize, char)> = (0..60).map(|i| (2 * i, 'a')).collect();
        // Two changed, one added at each end of a long stretch, one gone.
        let mut after = before.clone();
        after[4].1 = 'b';
        after[50].1 = 'b';
        after.remove(30);
        after.insert(10, (19, 'c'));
        let d = round(&list(&before), &list(&after));
        assert!(d.weight() < 8000, "{}", d.weight());
    }

    #[test]
    fn exact_both_ways() {
        for (a, b) in [
            (r#"{"a":1,"b":2,"c":3}"#, r#"{"a":1,"c":3}"#),
            (r#"{"a":1,"c":3}"#, r#"{"a":1,"b":{"x":[1]},"c":3}"#),
            (r#"{"a":1,"b":2}"#, r#"{"b":2,"a":1}"#),
            (
                r#"{"a":{"b":{"c":[1,2,{"d":4}]}}}"#,
                r#"{"a":{"b":{"c":[1,2,{"d":5}]}}}"#,
            ),
            ("[1,1,1,2]", "[2,1,1]"),
            ("[]", r#"[{"a":1}]"#),
            ("[1,2,3,4,5]", "[5,4,3,2,1]"),
            (r#"{"a":1}"#, "[1]"),
            (r#"{"a":null}"#, r#"{}"#),
            ("[1,2,2,3,2]", "[2,3,3,2,2,2]"),
        ] {
            round(a, b);
            round(b, a);
        }
        let v = fio_json::parse("[1]").unwrap();
        let d = LevelDelta::diff(None, Some(v.clone()));
        assert_eq!(d.apply(None, true), Some(v.clone()));
        assert_eq!(d.apply(Some(v), false), None);
    }
}
