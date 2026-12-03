use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff};
use std::rc::Rc;

pub(super) const SKILLS: &[&str] = &["skchr_swllow_1", "skchr_swllow_2"];

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let t = &d["namedTalents"][0]["bb"];
    let val = |key, default| n(bb, key, default);
    skill.attack.enabled = true;
    if skill.id == "skchr_swllow_2" {
        attack_bonus(skill, bb);
        skill.attack.hits = Some(n(&d["skillText"], "shotCount", 3.0) as usize);
    } else {
        skill.kind = instant_kind(skill.charges);
        skill.attack.attack_scale = Some(val("atk_scale", 1.0));
        skill.attack.hits = Some(n(&d["skillText"], "shotCount", 2.0) as usize);
    }
    let probability = n(t, "prob", 0.0);
    if probability > 0.0 {
        unit.profile.impact_critical = Some((probability, n(t, "atk_scale", 1.0)));
    }
    let aspd = n(t, "attack_speed", 0.0);
    if aspd != 0.0 {
        unit.talents.push(Talent::Permanent {
            key: "swllow:wind".into(),
            mods: vec![("aspd".into(), aspd)],
        });
    }
    let aspd = n(&d["moduleTalents"], "attack_speed", 0.0);
    if aspd > 0.0 {
        unit.kit_config = Some(Rc::new(ModuleAspd(aspd)));
        unit.install_owned_hooks = Some(install_module);
    }
    Ok(())
}

#[derive(Debug)]
struct ModuleAspd(f64);

// The module's timer keeps its cadence across redeploys.
fn install_module(battle: &mut Battle, i: usize) {
    let &ModuleAspd(aspd) = battle.actors()[i].unit_config::<ModuleAspd>().unwrap();
    battle.every_owned_effect(i, 0.1, false, move |battle| {
        let key = "swllow:ground";
        let actor = &battle.actors()[i];
        let in_range = actor.is_alive()
            && !battle
                .current_range_targets(i, true, true, None, 1)
                .is_empty();
        let has_buff = actor.buffs().iter().any(|buff| buff.key == key);
        match (in_range, has_buff) {
            (true, false) => battle
                .actor_mut(i)
                .put(Buff::new(key, json!({"aspd": aspd}))),
            (false, true) => battle.actor_mut(i).remove(key),
            _ => {}
        }
        true
    });
}
