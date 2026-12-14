//! Python number semantics for the values the editor writes into records.
//!
//! The map format distinguishes `0` from `0.0`, and the Python editor leaves
//! ints and floats mixed in a `pos` according to what produced each one
//! (`int + int` stays an int, anything with a float is a float). Saves are
//! compared byte for byte, so the editor follows the same arithmetic.

use fio_json::Value;

/// `float(v)` for a JSON number (`None` for anything else).
pub fn float(v: &Value) -> Option<f64> {
    match v {
        Value::Int(i) => Some(*i as f64),
        Value::Float(f) => Some(*f),
        Value::Bool(b) => Some(*b as i64 as f64),
        _ => None,
    }
}

/// `a + b` with Python's int/float promotion.
pub fn add(a: &Value, b: &Value) -> Value {
    match (a, b) {
        (Value::Int(x), Value::Int(y)) => match x.checked_add(*y) {
            Some(s) => Value::Int(s),
            None => Value::Float(*x as f64 + *y as f64),
        },
        _ => Value::Float(float(a).unwrap_or(0.0) + float(b).unwrap_or(0.0)),
    }
}

/// `a - b` with Python's int/float promotion.
pub fn sub(a: &Value, b: &Value) -> Value {
    match (a, b) {
        (Value::Int(x), Value::Int(y)) => match x.checked_sub(*y) {
            Some(s) => Value::Int(s),
            None => Value::Float(*x as f64 - *y as f64),
        },
        _ => Value::Float(float(a).unwrap_or(0.0) - float(b).unwrap_or(0.0)),
    }
}

/// `a * b` with Python's int/float promotion.
pub fn mul(a: &Value, b: &Value) -> Value {
    match (a, b) {
        (Value::Int(x), Value::Int(y)) => match x.checked_mul(*y) {
            Some(s) => Value::Int(s),
            None => Value::Float(*x as f64 * *y as f64),
        },
        _ => Value::Float(float(a).unwrap_or(0.0) * float(b).unwrap_or(0.0)),
    }
}

/// `round(x)` for a float: banker's rounding, returning an int.
pub fn round(x: f64) -> Value {
    let r = x.round_ties_even();
    if r.is_finite() && r.abs() < 9.0e15 {
        Value::Int(r as i64)
    } else {
        Value::Float(r)
    }
}

/// `a / b` (true division: always a float).
pub fn div(a: &Value, b: &Value) -> f64 {
    float(a).unwrap_or(0.0) / float(b).unwrap_or(1.0)
}

/// Is the value a non-zero number (`d != 0`)?
pub fn nonzero(v: &Value) -> bool {
    float(v).is_some_and(|f| f != 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn promotion_follows_python() {
        assert_eq!(add(&Value::Int(2), &Value::Int(3)), Value::Int(5));
        assert_eq!(add(&Value::Int(2), &Value::Float(0.0)), Value::Float(2.0));
        assert_eq!(sub(&Value::Float(2.5), &Value::Int(1)), Value::Float(1.5));
        assert_eq!(mul(&round(2.5), &Value::Int(16)), Value::Int(32));
        assert_eq!(round(3.5), Value::Int(4));
        assert_eq!(round(-0.5), Value::Int(0));
    }
}
