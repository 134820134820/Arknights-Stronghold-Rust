use super::*;
use simcore_engine::engine::Flag;

pub(super) const SKILLS: &[&str] = &["skchr_indigo_1", "skchr_indigo_2"];

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let raw_skill = &d["skill"];
    let bb = &raw_skill["bb"];
    let t = &d["namedTalents"][0]["bb"];
    let val = |key, default| n(bb, key, default);
    let key = "indigo_s_2[damage].interval";
    unit.profile.binding_attack = Some(BindingAttack {
        probability: n(t, "prob", 0.0),
        active_multiplier: val("talent_scale", 1.0),
        duration: n(t, "duration", 0.0),
    });
    unit.install_owned_hooks = Some(|battle, owner| {
        // target choice: the S1 / S2 attack modes selects before every spell (_selectTargetTiming 1), so it runs with the
        // engine's selection.
        battle.hooks_mut().on_select_attack_targets.on_owned(
            owner,
            0,
            false,
            |battle, unit, targets| {
                if battle.hook_owner() != Some(unit)
                    || !targets.iter().any(|&j| battle.actors()[j].flag(Flag::Bind))
                {
                    return;
                }
                let (priority, _) = super::strike_targeting(battle, unit);
                let mut candidates = battle.attack_candidates(unit, priority);
                candidates.retain(|&j| !battle.actors()[j].flag(Flag::Bind));
                candidates.truncate(targets.len().max(1));
                *targets = candidates;
            },
        );
    });
    if skill.id == "skchr_indigo_1" {
        bat_layered(
            &d["skill"],
            &mut skill.mods,
            val("base_attack_time", 0.0).clamp(-0.95, 0.0),
        );
        skill.attack.enabled = true;
        skill.attack.attack_scale = Some(val("attack@atk_scale", 1.0));
        skill.range = grid(&raw_skill["rangeGrid"]);
    } else {
        let bat = bat_mod(
            val("base_attack_time", 0.0),
            unit.stats.bat,
            yes(&d["skillText"], "intervalShorter"),
        );
        bat_layered(&d["skill"], &mut skill.mods, bat);
        let interval = n(&d["skillSteps"], key, val(key, 0.5));
        let scale = val("indigo_s_2[damage].atk_scale", 0.0);
        if interval > 0.0 && scale > 0.0 {
            skill.periodic_damage_to_bound = Some(PeriodicDamage { interval, scale });
        }
    }
    Ok(())
}
