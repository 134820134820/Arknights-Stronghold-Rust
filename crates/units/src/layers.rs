//! A stat change acts at one of four stages: flat changes alter the base before
//! percentages, final additions and final multipliers come after them. The data
//! names the stage of each modifier so that effects from several sources combine
//! in the right order; without that record an attribute uses its default stage.
use serde_json::Value;

/// Attribute → its mod keys in the four layers (engine recalc: ((base + Flat) × max(0, 1 + Pct) + Final) × Mul).
const LAYER_KEYS: &[(&str, [&str; 4])] = &[
    ("ATK", ["atkFlat", "atkPct", "atkFinal", "atkMul"]),
    ("DEF", ["defFlat", "defPct", "defFinal", "defMul"]),
    ("MAX_HP", ["hpFlat", "hpPct", "hpFinal", "hpMul"]),
    (
        "MAGIC_RESISTANCE",
        ["resFlat", "resPct", "resFinal", "resMul"],
    ),
    ("ATTACK_SPEED", ["aspd", "aspdPct", "aspdFinal", "aspdMul"]),
    (
        "BASE_ATTACK_TIME",
        ["batFlat", "batPct", "batFinal", "batMul"],
    ),
    (
        "BLOCK_CNT",
        ["blockCnt", "blockPct", "blockFinal", "blockMul"],
    ),
    (
        "MOVE_SPEED",
        ["moveFlat", "movePct", "moveFinal", "moveMul"],
    ),
    (
        "MASS_LEVEL",
        ["massFlat", "massPct", "massFinal", "massMul"],
    ),
];

/// These effects grant the skill's stat changes to the caster.
const SELF_COMPONENTS: &[&str] = &[
    "ActiveBuffAbility",
    "BuffDuringSkill",
    "PassiveBuffAbility",
    "PassiveAttachmentAbility",
    "BuffDuringCastingFixed",
    "ActiveOneOfBuffAbility",
    "PassiveOneOfBuffAbility",
    "BuffToOwner",
];

fn keys(attribute: &str) -> Option<&'static [&'static str; 4]> {
    LAYER_KEYS
        .iter()
        .find(|(a, _)| *a == attribute)
        .map(|(_, k)| k)
}

fn index(layer: &str) -> Option<usize> {
    ["ADDITION", "MULTIPLIER", "FINAL_ADDITION", "FINAL_SCALER"]
        .iter()
        .position(|l| *l == layer)
}

fn own(entry: &Value) -> bool {
    entry["component"]
        .as_str()
        .is_some_and(|c| SELF_COMPONENTS.contains(&c))
}

/// A nonnegative final scale multiplies the stat directly. A negative scale multiplies it by one plus the value.
pub fn final_scaler(v: f64) -> f64 {
    if v >= 0. { v } else { 1. + v }
}

fn resolved(entry: &Value, v: f64) -> Option<(&'static str, f64)> {
    let i = index(entry["layer"].as_str()?)?;
    let key = keys(entry["attribute"].as_str()?)?[i];
    Some((key, if i == 3 { final_scaler(v) } else { v }))
}

/// Find the stat change a skill grants its own user for the given blackboard key and value. Return the
/// modifier and amount, with final scales expressed as multipliers. An unrecognized key grants no modifier.
pub fn layer_mod(skill: &Value, key: &str, v: Option<f64>) -> Option<(&'static str, f64)> {
    let v = v.filter(|v| v.is_finite())?;
    let entry = skill["layers"].as_array()?.iter().find(|e| {
        e["key"].as_str() == Some(key) && own(e) && e["attribute"].as_str().and_then(keys).is_some()
    })?;
    resolved(entry, v)
}

/// Stat changes a skill grants its own user in fixed amounts.
pub fn fixed_layer_mods(skill: &Value) -> Vec<(&'static str, f64)> {
    skill["layers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|e| e["key"].is_null() && own(e))
        .filter_map(|e| resolved(e, e["value"].as_f64().filter(|v| v.is_finite())?))
        .collect()
}

/// Find the stat change for the named talent, trait or module and its
/// blackboard key. For an aura the change applies to its recipients.
/// Return no modifier if that part has no matching bonus.
pub fn passive_layer_mod(
    unit: &Value,
    part: &str,
    key: &str,
    v: Option<f64>,
) -> Option<(&'static str, f64)> {
    let v = v.filter(|v| v.is_finite())?;
    let entry = unit["passiveLayers"].as_array()?.iter().find(|e| {
        e["key"].as_str() == Some(key)
            && e["part"].as_str().is_some_and(|p| p.starts_with(part))
            && e["attribute"].as_str().and_then(keys).is_some()
    })?;
    resolved(entry, v)
}

/// Put a layered modifier into a mod list: a final scaler multiplies an entry of the same key, the other layers add.
pub fn merge_mod(mods: &mut Vec<(String, f64)>, key: &str, value: f64) {
    match mods.iter_mut().find(|(k, _)| k == key) {
        Some((_, held)) if key.ends_with("Mul") => *held *= value,
        Some((_, held)) => *held += value,
        None => mods.push((key.to_owned(), value)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn skill() -> Value {
        json!({"layers": [
            {"attribute":"BASE_ATTACK_TIME","layer":"ADDITION","key":"base_attack_time","value":null,"component":"ActiveBuffAbility"},
            {"attribute":"DEF","layer":"FINAL_SCALER","key":"def","value":null,"component":"ActiveBuffAbility"},
            {"attribute":"ATK","layer":"MULTIPLIER","key":"atk","value":null,"component":"AuraAbility"},
            {"attribute":"BLOCK_CNT","layer":"FINAL_SCALER","key":null,"value":0,"component":"ActiveBuffAbility"}
        ]})
    }

    #[test]
    fn layer_decides_the_mod_key() {
        let s = skill();
        // 卡涅利安 S2-like: base_attack_time −0.6 is seconds (ADDITION), not a ratio
        assert_eq!(
            layer_mod(&s, "base_attack_time", Some(-0.6)),
            Some(("batFlat", -0.6))
        );
        // 初雪 S2-like: def −0.4 as a final scaler is ×0.6
        assert_eq!(layer_mod(&s, "def", Some(-0.4)), Some(("defMul", 0.6)));
        // an aura's modifier is not the unit's own
        assert_eq!(layer_mod(&s, "atk", Some(0.5)), None);
        assert_eq!(layer_mod(&s, "max_hp", Some(0.5)), None);
        assert_eq!(fixed_layer_mods(&s), vec![("blockMul", 0.)]);
        let unit = json!({"passiveLayers": [
            {"part":"天赋 2 破晓","attribute":"ATK","layer":"FINAL_ADDITION","key":"atk","value":null,"component":"PassiveBuffAbility"}
        ]});
        assert_eq!(
            passive_layer_mod(&unit, "天赋 2", "atk", Some(30.)),
            Some(("atkFinal", 30.))
        );
        assert_eq!(passive_layer_mod(&unit, "天赋 1", "atk", Some(30.)), None);
    }

    #[test]
    fn attribute_layers_merge_adds_and_multiplies() {
        let mut mods = vec![];
        merge_mod(&mut mods, "defMul", 0.6);
        merge_mod(&mut mods, "defMul", 0.5);
        merge_mod(&mut mods, "batFlat", 0.2);
        merge_mod(&mut mods, "batFlat", 0.3);
        assert_eq!(
            mods,
            vec![("defMul".to_owned(), 0.3), ("batFlat".to_owned(), 0.5)]
        );
    }
}
