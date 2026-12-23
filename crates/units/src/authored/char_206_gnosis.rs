use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, Flag, StatusEvent};
use std::rc::Rc;

pub(super) const SKILLS: &[&str] = &["skchr_gnosis_1", "skchr_gnosis_2", "skchr_gnosis_3"];

#[derive(Clone, Copy, Debug)]
struct Gnosis {
    cold: f64,
    fragile_cold: f64,
    fragile_freeze: f64,
    resist: f64,
    resist_delay: f64,
    weaken: f64,
    weaken_duration: f64,
    recovery: f64,
    cast_scale: f64,
    cast_cold: f64,
    hypothermia: bool,
}

#[derive(Debug, Default)]
struct Deployment {
    at: f64,
    frozen: Vec<usize>,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let tb = &d["traitBb"];
    let t0 = &d["namedTalents"][0]["bb"];
    let t1 = &d["namedTalents"][1]["bb"];
    let s3 = skill.id == SKILLS[2];
    match skill.id.as_str() {
        "skchr_gnosis_1" => {
            skill.kind = instant_kind(skill.charges);
            skill.attack.enabled = true;
            skill.attack.attack_scale = Some(n(bb, "atk_scale", 1.35));
            skill.attack.hits = Some(2);
        }
        "skchr_gnosis_2" => skill.kind = instant_kind(skill.charges),
        _ => {
            skill.kind = SkillKind::Duration;
            push_mod(&mut skill.mods, "aspd", n(bb, "attack_speed", 0.0));
            skill.max_targets = Some(n(bb, "max_target", 2.0).floor().max(1.0) as usize);
        }
    }
    unit.install_owned_hooks = Some(install_gnosis);
    unit.kit_config = Some(Rc::new(Gnosis {
        cold: n(t0, "cold", 1.0),
        fragile_cold: n(t0, "damage_scale_cold", 1.25),
        fragile_freeze: n(t0, "damage_scale_freeze", 1.5),
        resist: (-n(t1, "one_minus_status_resistance", -0.5)).clamp(0.0, 1.0),
        resist_delay: n(t1, "interval", 10.0),
        weaken: n(tb, "atk", 0.0).abs(),
        weaken_duration: n(tb, "duration", 0.0),
        recovery: n(tb, "sp_recovery_per_sec", 0.0),
        cast_scale: n(bb, "atk_scale", if s3 { 3.0 } else { 1.3 }),
        cast_cold: n(bb, "cold", 2.5),
        hypothermia: s3,
    }));
    Ok(())
}

/// skchr_gnosis_2: the cast started with full charges.
#[derive(Debug, Default)]
struct Enhanced(bool);

fn visible_enemies(battle: &Battle, unit: usize) -> Vec<usize> {
    battle
        .actors()
        .iter()
        .enumerate()
        .filter(|(i, a)| {
            a.is_enemy() && a.alive && !a.hidden && battle.body_in_current_range(unit, *i)
        })
        .map(|(i, _)| i)
        .collect()
}

fn apply_fragile(battle: &mut Battle, unit: usize, target: usize, config: Gnosis) {
    let enemy = &battle.actors()[target];
    let value = if enemy.flag(Flag::Freeze) {
        config.fragile_freeze
    } else if enemy.flag(Flag::Cold) {
        config.fragile_cold
    } else {
        return;
    };
    if value != 0.0 {
        battle.apply_strongest(
            target,
            "gnosis:fragile",
            0.15,
            value,
            json!({"dmgTakenMul": value}),
            Some(unit),
        );
    }
}

fn setup(battle: &mut Battle, unit: usize, config: Gnosis) {
    battle.every_owned_effect(unit, 0.1, false, move |battle| {
        if battle.actors()[unit].alive {
            for target in visible_enemies(battle, unit) {
                apply_fragile(battle, unit, target, config);
            }
        }
        true
    });
    battle.every_owned_effect(unit, 0.2, false, move |battle| {
        let actor = &battle.actors()[unit];
        if actor.alive
            && config.resist > 0.0
            && battle.time() - actor.content.get::<Deployment>().map_or(0.0, |d| d.at)
                >= config.resist_delay - 1e-9
        {
            let seat = actor.field_seat();
            let allies: Vec<_> = battle
                .deployment_members(false)
                .filter(|(_, a)| {
                    a.field_seat() == seat && super::group_tag::has_group_tag(a, "kjerag")
                })
                .map(|(i, _)| i)
                .collect();
            for target in allies {
                let mut event = StatusEvent::new(Status::Resist, 0.25);
                event.value = Some(config.resist);
                battle.apply_status(Some(unit), target, event);
            }
        }
        true
    });
    if config.recovery > 0.0 {
        battle.every_owned_effect(unit, 0.1, false, move |battle| {
            if battle.actors()[unit].alive {
                let elite = visible_enemies(battle, unit).iter().any(|&i| {
                    battle.actors()[i]
                        .enemy_definition()
                        .is_some_and(|def| matches!(def.rank.as_str(), "ELITE" | "BOSS"))
                });
                let actor = battle.actor_mut(unit);
                let key = "gnosis:module";
                if elite && !actor.buffs.iter().any(|buff| buff.key == key) {
                    actor.put(Buff::new(key, json!({"spRecoveryFlat": config.recovery})));
                } else if !elite {
                    actor.remove(key);
                }
            }
            true
        });
    }
}

fn freeze_left(battle: &Battle, target: usize) -> bool {
    battle.actors()[target]
        .buffs
        .iter()
        .any(|buff| buff.key == "freeze")
}

fn install_gnosis(battle: &mut Battle, owner: usize) {
    let config = *battle.actors()[owner].unit_config::<Gnosis>().unwrap();
    let hooks = battle.hooks_mut();
    hooks
        .on_deploy
        .on_owned(owner, 0, false, |battle, unit, _| {
            if battle.hook_owner() == Some(unit) {
                let at = battle.time();
                *battle
                    .actor_mut(unit)
                    .content_mut()
                    .get_or_default::<Deployment>() = Deployment {
                    at,
                    ..Deployment::default()
                };
            }
        });
    hooks
        .on_damage_hit
        .on_owned(owner, 20, false, |battle, target, damage| {
            let unit = battle.hook_owner().unwrap();
            if damage.source != Some(unit) {
                return;
            }
            let Some(config) = battle.actors()[unit].unit_config::<Gnosis>() else {
                return;
            };
            if damage.is_attack
                && !damage.off_target
                && battle.actors()[target].is_enemy()
            {
                battle.status(unit, target, Status::Cold, config.cold);
            }
        });
    hooks
        .on_status_applied
        .on_owned(owner, 0, false, |battle, _, target, event, _| {
            if matches!(event.status, Status::Cold | Status::Freeze)
                && battle.actors()[target].is_enemy()
            {
                let unit = battle.hook_owner().unwrap();
                let actor = &battle.actors()[unit];
                if actor.alive && battle.body_in_current_range(unit, target) {
                    let config = *actor.unit_config::<Gnosis>().unwrap();
                    apply_fragile(battle, unit, target, config);
                }
            }
        });
    if config.hypothermia {
        // Select S3 targets
        // anew for each strike.
        hooks
            .on_select_attack_targets
            .on_owned(owner, 5, false, |battle, unit, targets| {
                if battle.hook_owner() != Some(unit) {
                    return;
                }
                let actor = &battle.actors()[unit];
                if actor.active {
                    let (priority, max_targets) = super::strike_targeting(battle, unit);
                    let mut candidates = battle.attack_candidates(unit, priority);
                    if candidates.len() > 1 {
                        candidates.sort_by_key(|&target| freeze_left(battle, target));
                        candidates.truncate(max_targets.max(1));
                        *targets = candidates;
                    }
                }
            });
    }
    hooks
        .on_attack_hit
        .on_owned(owner, 0, false, |battle, unit, target, _| {
            if battle.hook_owner() != Some(unit) {
                return;
            }
            if let Some(config) = battle.actors()[unit].unit_config::<Gnosis>() {
                if config.weaken > 0.0 && config.weaken_duration > 0.0 {
                    let mut event = StatusEvent::new(Status::Weaken, config.weaken_duration);
                    event.value = Some(config.weaken);
                    battle.apply_status(Some(unit), target, event);
                }
            }
        });
    hooks
        .on_skill_open
        .on_owned(owner, 0, false, |battle, unit, skill| {
            if battle.hook_owner() != Some(unit) {
                return;
            }
            let Some(config) = battle.actors()[unit].unit_config::<Gnosis>().copied() else {
                return;
            };
            // S2 checks whether it is fully charged and chooses its targets at the start of the cast, before the
            // skill spends its SP.
            if skill.id == SKILLS[1] {
                let charged =
                    skill.charges > 1 && battle.actors()[unit].charges() >= skill.charges;
                battle.actor_mut(unit).content_mut().get_or_default::<Enhanced>().0 = charged;
                let targets = battle.current_range_targets(unit, true, false, None, 0);
                battle.set_spell_targets(unit, targets);
            } else if config.hypothermia {
                battle
                    .actor_mut(unit)
                    .content_mut()
                    .get_or_default::<Deployment>()
                    .frozen
                    .clear();
            }
        });
    // The hit comes on the spell, to the targets still alive.
    hooks
        .on_skill_spell
        .on_owned(owner, 0, false, |battle, unit, skill| {
            if battle.hook_owner() != Some(unit) || skill.id != SKILLS[1] {
                return;
            }
            let Some(config) = battle.actors()[unit].unit_config::<Gnosis>().copied() else {
                return;
            };
            let charged = battle.actors()[unit].content().get::<Enhanced>().is_some_and(|e| e.0);
            for target in battle.spell_targets(unit) {
                if !battle.actors()[target].alive {
                    continue;
                }
                let amount = battle.actors()[unit].s.atk * config.cast_scale;
                battle.damage_non_attack(unit, target, DamageType::Arts, amount);
                battle.status(unit, target, Status::Cold, config.cast_cold);
                if charged {
                    battle.status(unit, target, Status::Cold, config.cast_cold);
                }
            }
        });
    hooks
        .on_skill_tick
        .on_owned(owner, 0, false, |battle, unit, _| {
            if battle.hook_owner() != Some(unit) {
                return;
            }
            if battle.actors()[unit]
                .unit_config::<Gnosis>()
                .is_some_and(|c| c.hypothermia)
            {
                let time_left = battle.actors()[unit].time_left;
                for target in visible_enemies(battle, unit) {
                    if let Some(mut buff) = battle.actors()[target]
                        .buffs()
                        .iter()
                        .find(|b| b.key == "freeze")
                        .cloned()
                    {
                        buff.left = buff.left.max(time_left);
                        battle.actor_mut(target).put(buff);
                        let frozen = &mut battle
                            .actor_mut(unit)
                            .content_mut()
                            .get_or_default::<Deployment>()
                            .frozen;
                        if !frozen.contains(&target) {
                            frozen.push(target);
                        }
                    }
                }
            }
        });
    hooks
        .on_before_skill_cleanup
        .on_owned(owner, 0, false, |battle, unit| {
            if battle.hook_owner() != Some(unit) {
                return;
            }
            let Some(config) = battle.actors()[unit].unit_config::<Gnosis>().copied() else {
                return;
            };
            if !config.hypothermia || !battle.actors()[unit].alive {
                return;
            }
            let mut targets = visible_enemies(battle, unit);
            targets.retain(|&i| freeze_left(battle, i));
            let frozen = std::mem::take(
                &mut battle
                    .actor_mut(unit)
                    .content_mut()
                    .get_or_default::<Deployment>()
                    .frozen,
            );
            for target in frozen {
                if battle.actors()[target].alive
                    && freeze_left(battle, target)
                    && !targets.contains(&target)
                {
                    targets.push(target);
                }
            }
            for target in targets {
                let amount = battle.actors()[unit].s.atk * config.cast_scale;
                battle.damage_non_attack(unit, target, DamageType::Arts, amount);
                if battle.actors()[target].alive {
                    battle.actor_mut(target).remove("freeze");
                }
            }
        });
    setup(battle, owner, config);
}
