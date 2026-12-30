use super::*;
use simcore_engine::engine::{Cadence, DamageEvent, Flag};

#[derive(Clone, Copy, Debug)]
struct Maze {
    scale: f64,
    damage: Cadence,
}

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
        if battle.actors()[owner].unit_config::<Maze>().is_some() {
            const SCAN: &str = "indigo:aura";
            const DOT: &str = "indigo:damage";
            battle.hooks_mut().on_skill_open.on_owned(owner, 0, false, |b, i, _| {
                if b.hook_owner() != Some(i) { return; }
                b.stop_pulses(i, SCAN);
                b.stop_pulses(i, DOT);
            });
            battle.hooks_mut().on_skill_tick.for_unit(owner, |b, i, _| {
                let Some(&periodic) = b.actors()[i].unit_config::<Maze>() else { return };
                let targets = b.range_targets_in_index_order(i, false);
                let (held, _) = b.sample_aura(i, SCAN, &targets, Cadence::delayed(0.2), |b, j| {
                    if b.actors()[j].flag(Flag::Bind) { 1. } else { 0. }
                });
                let bound: Vec<_> = targets.into_iter().filter(|j| held.get(j) == Some(&1.)).collect();
                for j in b.pulse_targets(i, DOT, b.time(), &bound, periodic.damage) {
                    let amount = b.actors()[i].attack() * periodic.scale;
                    let mut event = DamageEvent::classified(
                        Some(i), DamageType::Arts, amount,
                        DamagePath::NotApplicable,
                        AttackType::Buff,
                    );
                    event.tags = vec!["dot"];
                    event.is_skill = true;
                    b.deal_damage(j, event);
                }
            });
        }
        // S1 and S2 choose fresh
        // targets for each strike.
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
            unit.kit_config = Some(std::sync::Arc::new(Maze { scale, damage: Cadence::delayed(interval) }));
        }
    }
    Ok(())
}
