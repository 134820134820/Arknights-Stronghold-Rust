#![allow(dead_code)]
use serde_json::{Value, json};
use simcore_engine::engine::{Actor, Battle, Buff, DamageEvent, Flag};
use simcore_model::unit_content::DamageType;

/// tier5.js inFaction uses the definition's bonds or its nation.
pub(super) fn in_faction(actor: &Actor, bond: &str, nations: &[&str]) -> bool {
    actor.natural_bonds().iter().any(|id| id == bond)
        || actor
            .nation()
            .is_some_and(|nation| nations.contains(&nation))
}

/// "同类效果取最高" SP auras: refresh period and buff life (AURA_IV, AURA_DUR).
pub(super) const AURA_IV: f64 = 0.25;
pub(super) const AURA_DUR: f64 = 0.5;
pub(super) const SP_AURA: &str = "aura:spRecovery";

/// Blackboard `base_attack_time` (seconds) → batPct of the chess's base attack time.
pub(super) fn bat_pct(sec: f64, base_bat: f64) -> f64 {
    let b = if base_bat != 0.0 { base_bat } else { 1.0 };
    let v = sec / b;
    if v != 0.0 { v.max(-0.9) } else { 0.0 }
}

/// tier5.js mods: drop zero / non-finite entries.
pub(super) fn mods(m: &[(&str, f64)]) -> Value {
    let mut o = serde_json::Map::new();
    for &(k, v) in m {
        if v.is_finite() && v != 0.0 {
            o.insert(k.into(), json!(v));
        }
    }
    Value::Object(o)
}

/// permBuff: a permanent talent buff (persist, survives death and redeploy); nothing when every mod is zero.
pub(super) fn perm_buff(battle: &mut Battle, i: usize, key: &str, m: &[(&str, f64)]) {
    let m = mods(m);
    if m.as_object().is_some_and(|o| !o.is_empty()) {
        let mut b = Buff::new(key, m);
        b.persist = true;
        battle.actor_mut(i).put(b);
    }
}

/// spAura pulse (call every AURA_IV s while the holder is on the field): each ally `filter` accepts gets the shared
/// SP-recovery buff for AURA_DUR s unless it already holds a higher one.
pub(super) fn sp_aura(battle: &mut Battle, value: f64, targets: &[usize]) {
    if !(value > 0.0) {
        return;
    }
    for &j in targets {
        let a = battle.actor_mut(j);
        let higher = a.buffs.iter().any(|b| {
            b.key == SP_AURA
                && b.mods()["spRecoveryFlat"]
                    .as_f64()
                    .is_some_and(|v| v > value + 1e-9)
        });
        if higher {
            continue;
        }
        let mut b = Buff::new(SP_AURA, json!({"spRecoveryFlat": value}));
        b.left = AURA_DUR;
        a.put(b);
    }
}

/// Module PRI-X: damage of `source` on an enemy in an element burst ×mul ('hit' listener body).
pub(super) fn burst_damage_up(battle: &Battle, target: usize, d: &mut DamageEvent, mul: f64) {
    let t = &battle.actors()[target];
    if mul > 1.0 && t.is_enemy() && d.kind != DamageType::Element && t.flag(Flag::BurstLock) {
        d.multiplier *= mul;
    }
}

/// Modules PHY-X / GUA-X: heals of the holder on allies below hp_ratio ×heal_scale (`at_or_below` for the LE
/// template). Regeneration does not count.
pub(super) fn low_hp_heal_scale(
    battle: &Battle,
    target: usize,
    regen: bool,
    amount: &mut f64,
    (scale, ratio): (f64, f64),
    at_or_below: bool,
) {
    if !(scale > 1.0) || !(ratio > 0.0) || regen || battle.actors()[target].is_enemy() {
        return;
    }
    let r = battle.actors()[target].hp_ratio();
    if if at_or_below {
        r <= ratio + 1e-9
    } else {
        r < ratio
    } {
        *amount *= scale;
    }
}
