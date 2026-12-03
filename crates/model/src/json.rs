use crate::grid::Tile;
use serde_json::Value;

pub fn list(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or(&[])
}
pub fn num(v: &Value, k: &str, d: f64) -> f64 {
    v[k].as_f64().unwrap_or(d)
}
pub fn tile(v: &Value) -> Result<Tile, String> {
    let a = list(v);
    if a.len() != 2 {
        return Err("expected tile".into());
    }
    Ok((
        a[0].as_i64().ok_or("bad row")? as i32,
        a[1].as_i64().ok_or("bad column")? as i32,
    ))
}

/// Blackboard cells may be supplied as text. General JSON fields use the strict numeric reader.
pub fn number(value: &Value) -> Option<f64> {
    value
        .as_f64()
        .or_else(|| value.as_str()?.trim().parse().ok())
        .filter(|n| n.is_finite())
}

pub fn js_number(value: &Value) -> f64 {
    match value {
        Value::Null => 0.,
        Value::Bool(b) => i32::from(*b) as f64,
        Value::Number(n) => n.as_f64().unwrap_or(f64::NAN),
        Value::String(s) if s.trim().is_empty() => 0.,
        Value::String(s) => s.trim().parse().unwrap_or(f64::NAN),
        _ => f64::NAN,
    }
}

pub fn js_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|n| n != 0.),
        Value::String(s) => !s.is_empty(),
        _ => true,
    }
}

pub fn blackboard(data: &Value, key: &str, default: f64) -> f64 {
    number(&data[key]).unwrap_or(default)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blackboard_accepts_numeric_text_but_regular_fields_do_not() {
        let data = serde_json::json!({"text": " 0.3 ", "infinite": "inf"});
        assert_eq!(blackboard(&data, "text", 0.1), 0.3);
        assert_eq!(num(&data, "text", 0.1), 0.1);
        assert_eq!(blackboard(&data, "infinite", 0.1), 0.1);
    }
}
