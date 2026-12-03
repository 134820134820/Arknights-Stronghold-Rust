use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff};
use std::rc::Rc;

pub(super) const SKILLS: &[&str] = &["skchr_varkis_1", "skchr_varkis_2"];
const GUARD: &str = "varkis:guard";

#[derive(Debug)]
struct Guard {
    ratio: f64,
    resistance: f64,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let tb = &d["traitBb"];
    let t = &d["namedTalents"][0]["bb"];
    let val = |key, default| n(bb, key, default);
    skill.attack.enabled = true;
    if skill.id == "skchr_varkis_1" {
        skill.kind = instant_kind(skill.charges);
        skill.attack.attack_scale = Some(val("atk_scale", 1.0));
        skill.attack.hits = Some(3);
    } else {
        skill.attack.attack_scale = Some(val("attack@s2_atk_scale", 1.0));
        let cap = val("max_hp_ratio", 1.0);
        skill.attack.self_heal_barrier = Some(HealBarrier {
            heal_ratio: val("attack@hp_ratio", 0.0),
            cap_ratio: if cap > 0.0 { cap } else { 1.0 },
            decay_per_second: val("dynamic_dec_per_sec", 0.0),
        });
    }
    let scale = n(t, "talent_atk_scale", 1.0);
    if scale > 0.0 {
        unit.talents.push(Talent::NationAttackScale { scale });
    }
    let cut = n(tb, "damage_resistance", 0.0);
    if let Some(ratio) = num(&tb["hp_ratio"]).filter(|_| cut > 0.0) {
        unit.install_owned_hooks = Some(install_guard);
        unit.kit_config = Some(Rc::new(Guard {
            ratio,
            resistance: cut,
        }));
    }
    Ok(())
}

fn refresh_guard(battle: &mut Battle, i: usize) {
    let actor = battle.actor_mut(i);
    let Some(guard) = actor.unit_config::<Guard>() else {
        return;
    };
    let (ratio, resistance) = (guard.ratio, guard.resistance);
    let want = actor.alive && !actor.hidden && actor.effective_hp_ratio() > ratio;
    let held = actor.buffs().iter().any(|buff| buff.key == GUARD);
    if want && !held {
        actor.put(Buff::new(GUARD, json!({"physTakenMul": 1. - resistance})));
    } else if held && !want {
        actor.remove(GUARD);
    }
}

fn install_guard(b: &mut Battle, unit: usize) {
    let h = b.hooks_mut();
    h.on_tick.on_owned(unit, 0, false, |b, _| refresh_guard(b, b.hook_owner().unwrap()));
    h.on_battle_start.on_owned(unit, 0, false, |b| refresh_guard(b, b.hook_owner().unwrap()));
    h.on_deploy.on_owned(unit, 0, false, |b, i, _| {
        if b.hook_owner() == Some(i) {
            refresh_guard(b, i);
        }
    });
}
