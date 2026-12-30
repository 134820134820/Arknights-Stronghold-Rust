//! Validate attack records, including nested attacks and mode-specific timing.
use serde_json::Value;
use simcore_model::wave_content::attack_timing_record;

fn invalid(d: &Value, path: &str, reason: &str) -> String {
    let id = d["id"].as_str().unwrap_or("unit");
    let unit = d["charId"].as_str().unwrap_or("unknown");
    format!("invalid attack timing for {id} ({unit}) attackWindup.{path}: {reason}")
}

pub(super) fn check_supplied(d: &Value) -> Result<(), String> {
    let v = &d["attackWindup"];
    if v.is_null() {
        return Ok(());
    }
    if !v.is_object() {
        return Err(invalid(d, "default", "expected an attackWindup object"));
    }
    check_timing(d, None, &v["default"])?;
    if !v["skills"].is_null() {
        let skills = v["skills"]
            .as_object()
            .ok_or_else(|| invalid(d, "skills", "expected an object"))?;
        for (id, timing) in skills {
            check_timing(d, Some(id), timing)?;
        }
    }
    check_modes(d, &v["modes"])
}

fn check_modes(d: &Value, modes: &Value) -> Result<(), String> {
    if modes.is_null() {
        return Ok(());
    }
    let rows = modes
        .as_object()
        .ok_or_else(|| invalid(d, "modes", "expected an object"))?;
    for (key, row) in rows {
        if key.parse::<usize>().is_err() {
            return Err(invalid(d, "modes", &format!("invalid mode index {key}")));
        }
        record(row).map_err(|e| invalid(d, &format!("modes.{key}"), &e))?;
    }
    Ok(())
}

/// Null disables the attack. Only a skill may refer to the default attack.
fn check_timing(d: &Value, skill: Option<&str>, timing: &Value) -> Result<(), String> {
    if timing.is_null() || (skill.is_some() && timing == "default") {
        return Ok(());
    }
    record(timing).map_err(|e| {
        let path = skill.map_or_else(|| "default".to_owned(), |id| format!("skills.{id}"));
        invalid(d, &path, &e)
    })
}

fn optional_numbers(v: &Value, keys: &[&str]) -> Result<(), String> {
    for &key in keys {
        if !v[key].is_null() && !v[key].is_number() {
            return Err(format!("{key}: expected a number, got {}", v[key]));
        }
    }
    Ok(())
}

fn optional_fields(v: &Value) -> Result<(), String> {
    optional_numbers(
        v,
        &[
            "event",
            "s",
            "preDelay",
            "minPostDelay",
            "model",
            "interrupt",
        ],
    )?;
    for key in [
        "fullCast",
        "noClip",
        "timeMode",
        "select",
        "aim",
        "group",
        "additionalTimes",
        "waitShot",
        "keepShot",
        "noTarget",
        "close",
    ] {
        if !v[key].is_null() && !v[key].is_u64() {
            return Err(format!(
                "{key}: expected an unsigned integer, got {}",
                v[key]
            ));
        }
    }
    if !v["triggerDelta"].is_null() || !v["additionalTimes"].is_null() {
        volley(v)?;
    }
    if let Some(m) = v.get("modeVolley") {
        if !m["mode"].is_u64() {
            return Err("modeVolley.mode: expected an unsigned integer".into());
        }
        volley(m).map_err(|e| format!("modeVolley.{e}"))?;
    }
    for key in ["back", "down", "loop"] {
        if let Some(clip) = v.get(key) {
            if !clip["T"].as_f64().is_some_and(|t| t > 0.) {
                return Err(format!("{key}.T: expected a positive number"));
            }
            if key == "loop" {
                for field in ["begin", "event"] {
                    if !clip[field].is_number() {
                        return Err(format!("loop.{field}: expected a number"));
                    }
                }
            } else {
                optional_numbers(clip, &["event"]).map_err(|e| format!("{key}.{e}"))?;
            }
        }
    }
    for key in ["three", "reload"] {
        if let Some(parts) = v.get(key) {
            if !parts.is_object() {
                return Err(format!("{key}: expected an object"));
            }
            optional_numbers(parts, &["begin", "end", "first", "fix", "min"])
                .map_err(|e| format!("{key}.{e}"))?;
        }
    }
    for key in ["modes", "followEvents", "pick"] {
        if let Some(values) = v.get(key).filter(|x| !x.is_null()) {
            let rows = values
                .as_array()
                .ok_or_else(|| format!("{key}: expected an array"))?;
            for (i, row) in rows.iter().enumerate() {
                let valid = match key {
                    "modes" => row.is_u64(),
                    "pick" => row[0].is_number() && row[1].is_number(),
                    _ => row.is_number(),
                };
                if !valid {
                    return Err(format!("{key}[{i}]: invalid numeric entry"));
                }
            }
        }
    }
    Ok(())
}

fn volley(v: &Value) -> Result<(), String> {
    if !v["triggerDelta"].is_number() {
        return Err("triggerDelta: expected a number".into());
    }
    if !v["additionalTimes"].is_u64() {
        return Err("additionalTimes: expected an unsigned integer".into());
    }
    Ok(())
}

pub(super) fn record(v: &Value) -> Result<(), String> {
    if !v.is_object() {
        return Err("expected a timing object".into());
    }
    optional_fields(v)?;
    if attack_timing_record(v).is_none() {
        for key in ["T", "wait", "mas"] {
            if !v[key].is_number() {
                return Err(format!("missing or non-numeric {key}"));
            }
        }
        return Err("expected T > 0 and wait of 0 or 1".into());
    }
    for key in ["combat", "double", "owner", "melee", "heal"] {
        if let Some(child) = v.get(key) {
            record(child).map_err(|e| format!("{key}: {e}"))?;
        }
    }
    Ok(())
}
