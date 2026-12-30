use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff};

pub(super) const SKILLS: &[&str] = &["skchr_frncat_1", "skchr_frncat_2"];

#[derive(Debug)]
struct UnblockedSpeed(f64);

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let tb = &d["traitBb"];
    let t = &d["namedTalents"][0]["bb"];
    let val = |key, default| n(bb, key, default);
    attack_bonus(skill, bb);
    if skill.id == "skchr_frncat_1" {
        // A passive that replaces the attack: no skill start or end event is emitted.
        skill.kind = SkillKind::Instant;
        skill.cast_event_only = true;
        skill.attack.enabled = true;
        let debuff = val("frncat_s_1[debuff].atk", 0.0);
        let duration = val("frncat_s_1[debuff].duration", 0.0);
        if debuff != 0.0 && duration > 0.0 {
            skill.attack.target_atk_debuff = Some((debuff, duration));
        }
    } else {
        push_mod(&mut skill.mods, "defPct", val("def", 0.0));
    }
    // The shared impact path draws once per attack on a living target,
    // including skill attacks, even when the positive probability is 1.
    unit.profile.two_hit_chance = n(t, "prob", 0.0);
    let aspd = n(tb, "attack_speed", 0.0);
    if aspd > 0.0 {
        unit.kit_config = Some(std::sync::Arc::new(UnblockedSpeed(aspd)));
    }
    Ok(())
}

fn toggle(battle: &mut Battle, i: usize) {
    let actor = battle.actor_mut(i);
    let Some(&UnblockedSpeed(aspd)) = actor.unit_config::<UnblockedSpeed>() else {
        return;
    };
    let want = actor.is_alive() && !actor.hidden && !actor.is_blocking();
    let has = actor.buffs().iter().any(|b| b.key == "frncat:open");
    if want && !has {
        actor.put(Buff::new("frncat:open", json!({"aspd": aspd})));
    } else if !want && has {
        actor.remove("frncat:open");
    }
}

pub(super) fn install(hooks: &mut Hooks) {
    hooks.install_unit.on(0, false, |b, i| {
        if b.actors()[i].unit_config::<UnblockedSpeed>().is_none() {
            return;
        }
        let h = b.hooks_mut();
        h.on_tick.on_owned(i, 0, false, |b, _| toggle(b, b.hook_owner().unwrap()));
        h.on_battle_start.on_owned(i, 0, false, |b| toggle(b, b.hook_owner().unwrap()));
        h.on_deploy.on_owned(i, 0, false, |b, i, _| {
            if b.hook_owner() == Some(i) {
                toggle(b, i);
            }
        });
    });
}
