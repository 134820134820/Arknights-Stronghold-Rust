use super::*;
use simcore_engine::engine::{Battle, DamageEvent};

pub(super) const SKILLS: &[&str] = &["skchr_pithst_1"];

#[derive(Debug)]
struct IterativeElements {
    ordinary: f64,
    elite: f64,
}

pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    s: &mut SkillContent,
) -> Result<(), String> {
    let talent = &d["namedTalents"][0]["bb"];
    let ordinary = n(talent, "ep_damage_ratio", 0.);
    if ordinary > 0. {
        u.install_owned_hooks = Some(install_owner);
    }
    u.kit_config = Some(std::sync::Arc::new(IterativeElements {
        ordinary,
        elite: n(talent, "ep_damage_ratio_boss", ordinary),
    }));
    u.profile.priority = Some(TargetPriority::NotBurst);
    let bb = &d["skill"]["bb"];
    push_mod(&mut s.mods, "aspd", n(bb, "attack_speed", 0.));
    s.max_targets = Some(n(bb, "attack@max_target", 1.).max(1.) as usize);
    Ok(())
}

fn install_owner(b: &mut Battle, owner: usize) {
    // The unit's gauges resolve before bond listeners can inspect the surviving victim.
    b.hooks_mut()
        .on_damage_taken
        .from_unit(owner, 1, false, add_elements);
}

fn add_elements(battle: &mut Battle, source: usize, target: usize, damage: &DamageEvent, amount: f64) {
    let actor = &battle.actors()[source];
    let Some(ratios) = actor.unit_config::<IterativeElements>() else {
        return;
    };
    let enemy = &battle.actors()[target];
    if ratios.ordinary <= 0.
        || amount <= 0.
        || !enemy.is_enemy()
        || !enemy.alive
        || enemy.hp() <= 0.
        || matches!(damage.kind, DamageType::Element | DamageType::Elemental)
        || damage.tags.contains(&"burst")
    {
        return;
    }
    let elite = enemy.is_boss()
        || enemy
            .enemy_definition()
            .is_some_and(|def| matches!(def.rank.as_str(), "ELITE" | "BOSS"));
    let amount = actor.attack() * if elite { ratios.elite } else { ratios.ordinary };
    for element in ["neural", "burn", "apoptosis"] {
        let mut rider = DamageEvent::classified(
            Some(source), DamageType::Element, amount,
            DamagePath::NotApplicable,
            AttackType::None,
        );
        rider.element = Some(element);
        rider.tags = vec!["talent", "pithst"];
        battle.deal_damage(target, rider);
    }
}
