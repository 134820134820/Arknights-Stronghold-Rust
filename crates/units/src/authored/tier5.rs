// Shared helpers of the tier-5 kits.
use serde_json::{Value, json};
use simcore_engine::engine::{Actor, Battle, DamageEvent, Flag};
use simcore_model::unit_content::DamageType;

pub(super) fn in_faction(actor: &Actor, bond: &str, nations: &[&str]) -> bool {
    actor.natural_bonds().iter().any(|id| id == bond)
        || actor
            .nation()
            .is_some_and(|nation| nations.contains(&nation))
}

/// "同类效果取最高" SP auras: refresh period and buff life (AURA_IV, AURA_DUR).
pub(super) const AURA_IV: f64 = 0.25;
pub(super) const AURA_DUR: f64 = 0.5;

/// Blackboard `base_attack_time` (seconds) → batPct of the chess's base attack time.
pub(super) fn bat_pct(sec: f64, base_bat: f64) -> f64 {
    let b = if base_bat != 0.0 { base_bat } else { 1.0 };
    let v = sec / b;
    if v != 0.0 { v.max(-0.9) } else { 0.0 }
}

/// Zero and non-finite entries are dropped.
pub(super) fn mods(m: &[(&str, f64)]) -> Value {
    let mut o = serde_json::Map::new();
    for &(k, v) in m {
        if v.is_finite() && v != 0.0 {
            o.insert(k.into(), json!(v));
        }
    }
    Value::Object(o)
}

/// Module PRI-X: damage of `source` on an enemy in an element burst ×mul ('hit' listener body).
pub(super) fn burst_damage_up(battle: &Battle, target: usize, d: &mut DamageEvent, mul: f64) {
    let t = &battle.actors()[target];
    if mul > 1.0 && t.is_enemy() && d.kind != DamageType::Element && t.flag(Flag::BurstLock) {
        d.multiplier *= mul;
    }
}
