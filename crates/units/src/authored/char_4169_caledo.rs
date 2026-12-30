// Caleido's skills and its accompanying combat effects.
use super::*;
use serde_json::json;
use simcore_engine::engine::{Buff, DamageEvent, Flag, InjuryReaction, InjurySettled};

pub(super) const SKILLS: &[&str] = &["skchr_caledo_1", "skchr_caledo_2"];
const CONVERT: &str = "caledo:s2-convert";
const REGEN: &str = "caledo:regen";

#[derive(Clone, Copy, Debug)]
struct Caleido {
    attack_ratio: f64,
    incoming_ratio: f64,
    damage_reduction: f64,
    ep_scale: f64,
    other_regen: f64,
    rampage_regen: f64,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let cut = skill.id == "skchr_caledo_1";
    if cut {
        skill.kind = SkillKind::Instant;
        skill.attack.attack_scale = Some(n(bb, "atk_scale", 1.));
    } else {
        attack_bonus(skill, bb);
        push_mod(&mut skill.mods, "hpPct", n(bb, "max_hp", 0.));
    }
    unit.profile.ground_only = true;
    skill.attack.enabled = true;
    skill.attack.hit_all_blocked = Some(true);
    let t = &d["namedTalents"][0]["bb"];
    let hp = n(t, "max_hp", 0.);
    if hp != 0. {
        unit.talents.push(Talent::Permanent {
            key: "caledo:max-hp".into(),
            mods: vec![("hpPct".into(), hp)],
        });
    }
    unit.kit_config = Some(std::sync::Arc::new(Caleido {
        attack_ratio: n(
            bb,
            if cut {
                "ep_damage_ratio"
            } else {
                "attack@ep_damage_ratio"
            },
            0.,
        ),
        incoming_ratio: if cut {
            0.
        } else {
            n(bb, "ep_damage_ratio", 0.)
        },
        damage_reduction: n(bb, "damage_resistance", 0.),
        ep_scale: n(&d["traitBb"], "ep_damage_scale", 1.),
        other_regen: n(t, "hp_ratio_1", 0.),
        rampage_regen: n(t, "hp_ratio_2", 0.),
    }));
    unit.install_owned_hooks = Some(install);
    Ok(())
}

fn rampage(b: &mut Battle, source: usize, target: usize, amount: f64) {
    let mut hit = DamageEvent::classified(
        Some(source), DamageType::Element, amount,
        DamagePath::NotApplicable,
        AttackType::None,
    );
    hit.element = Some("rampage");
    b.deal_damage(target, hit);
}

fn convert(b: &mut Battle, i: usize, _: Option<usize>, _: &DamageEvent, damage: &mut f64) -> Option<InjurySettled> {
    if *damage > 0. {
        let c = *b.actors()[i].unit_config::<Caleido>().unwrap();
        rampage(b, i, i, *damage * c.incoming_ratio);
        *damage *= 1. - c.damage_reduction;
    }
    None
}

fn set_regen(b: &mut Battle, i: usize, rampage: bool) {
    let actor = &b.actors()[i];
    let c = actor.unit_config::<Caleido>().unwrap();
    let ratio = if rampage {
        c.rampage_regen
    } else {
        c.other_regen
    };
    let current = actor.buffs().iter().find(|buff| buff.key == REGEN);
    if ratio > 0. && current.and_then(|buff| buff.mods()["hpRegenRatio"].as_f64()) != Some(ratio) {
        b.actor_mut(i)
            .put(Buff::new(REGEN, json!({"hpRegenRatio": ratio})));
    } else if ratio <= 0. && current.is_some() {
        b.actor_mut(i).remove(REGEN);
    }
}

fn end_regen(b: &mut Battle, i: usize, _: &Buff) {
    if !b.actors()[i].flag(Flag::BurstLock) {
        b.actor_mut(i).remove(REGEN);
    }
}

fn install(b: &mut Battle, i: usize) {
    let ep_scale = b.actors()[i].unit_config::<Caleido>().unwrap().ep_scale;
    let hooks = b.hooks_mut();
    if ep_scale != 1. {
        // The module scales the holder's elemental output, including self-conversion.
        hooks.on_element_hit.on_owned(i, 0, false, |b, _, damage| {
            let i = b.hook_owner().unwrap();
            let holder = &b.actors()[i];
            if damage.source == Some(i)
                && damage.kind == DamageType::Element
                && holder.alive
                && holder.is_blocking()
            {
                damage.multiplier *= holder.unit_config::<Caleido>().unwrap().ep_scale;
            }
        });
    }
    hooks.on_skill_open.on_owned(i, 0, false, |b, i, _| {
        if b.hook_owner() == Some(i)
            && b.actors()[i]
                .skill_definition()
                .is_some_and(|k| k.id == "skchr_caledo_2")
        {
            let mut buff = Buff::new(CONVERT, Value::Null);
            buff.injury.reaction = Some(InjuryReaction {
                ready: |_, _, damage| matches!(damage.kind, DamageType::Phys | DamageType::Arts),
                apply: convert,
            });
            b.actor_mut(i).put(buff);
        }
    });
    hooks.on_before_skill_cleanup.on_owned(i, 0, false, |b, i| {
        if b.hook_owner() == Some(i) {
            b.actor_mut(i).remove(CONVERT);
        }
    });
    hooks
        .on_select_attack_targets
        .on_owned(i, 0, false, |b, i, targets| {
            if b.hook_owner() == Some(i) && b.actors()[i].active {
                // Prioritize blocked enemies and select at most the current block count, with a minimum of one target.
                targets.retain(|&j| b.actors()[j].is_enemy() && !b.actors()[j].is_flying());
                targets.truncate(b.actors()[i].block_capacity().floor().max(1.) as usize);
            }
        });
    hooks
        .on_attack_buffs
        .on_owned(i, 0, false, |b, source, target, strike| {
            if b.hook_owner() == Some(source) && strike.is_skill() {
                let actor = &b.actors()[source];
                let c = *actor.unit_config::<Caleido>().unwrap();
                rampage(b, source, target, actor.attack() * c.attack_ratio);
            }
        });
    hooks
        .on_element_burst
        .on_owned(i, 0, false, |b, _, _, i, element| {
            if b.hook_owner() == Some(i) && b.actors()[i].alive {
                set_regen(b, i, element == "rampage");
            }
        });
    hooks.on_tick.on_owned(i, 0, false, |b, _| {
        let i = b.hook_owner().unwrap();
        let actor = &b.actors()[i];
        if actor.alive && actor.flag(Flag::BurstLock) {
            // Burst start dispatch precedes lock insertion. Bind expiry once the lock exists.
            let lock = actor
                .buffs()
                .iter()
                .find(|buff| buff.flags["burstLock"] == true);
            if let Some(mut lock) = lock.filter(|buff| buff.on_expire.is_none()).cloned() {
                lock.on_expire = Some(end_regen);
                b.actor_mut(i).put(lock);
            }
        } else if actor.buffs().iter().any(|buff| buff.key == REGEN) {
            b.actor_mut(i).remove(REGEN);
        }
    });
}
