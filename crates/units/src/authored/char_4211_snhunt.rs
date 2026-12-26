use super::*;
use simcore_engine::engine::{Battle, DamageEvent, Flag};

pub(super) const SKILLS: &[&str] = &["skchr_snhunt_1", "skchr_snhunt_2"];

#[derive(Clone, Copy, Debug)]
struct Hunter {
    max: usize,
    extra: usize,
    attack_scale: f64,
    special: Option<[f64; 2]>,
    beast_scale: f64,
    cold: f64,
}

#[derive(Debug, Default)]
struct Magazine {
    rounds: usize,
    reload: f64,
    reloaded_from_empty: bool,
    last_attack: Option<f64>,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let trait_bb = &d["traitBb"];
    let talent = &d["namedTalents"][0]["bb"];
    skill.kind = instant_kind(skill.charges);
    if skill.id == SKILLS[0] {
        skill.attack.enabled = true;
        skill.attack.attack_scale = Some(n(bb, "atk_scale", 1.0));
    }
    let moving_scale = n(bb, "atk_scale_1", 1.);
    unit.install_owned_hooks = Some(install_owner);
    unit.kit_config = Some(std::sync::Arc::new(Hunter {
        max: n(trait_bb, "value", 8.0).max(1.0) as usize,
        extra: n(trait_bb, "extra_add", 0.0).max(0.0) as usize,
        attack_scale: n(trait_bb, "atk_scale", 1.2),
        special: (skill.id == SKILLS[1])
            .then(|| [moving_scale, n(bb, "atk_scale_2", moving_scale)]),
        beast_scale: n(talent, "atk_scale", 1.0),
        cold: n(talent, "cold", 3.0),
    }));
    // The skill needs at least one bullet in the magazine; so does an attack.
    unit.kit_trigger = Some(|b, i| b.actors()[i].content.get::<Magazine>().is_some_and(|m| m.rounds > 0));
    unit.attack_condition = Some(|b, i, check| {
        matches!(check, AttackCheck::Target(_))
            || b.actors()[i]
                .content
                .get::<Magazine>()
                .is_some_and(|m| m.rounds > 0)
    });
    Ok(())
}

fn install_owner(b: &mut Battle, owner: usize) {
    let config = *b.actors()[owner].unit_config::<Hunter>().unwrap();
    let hooks = b.hooks_mut();
    hooks.on_tick.on_owned(owner, 0, false, |battle, now| {
        let dt = battle.dt();
        let unit = battle.hook_owner().unwrap();
        let actor = battle.actor_mut(unit);
        let Some(config) = actor.unit_config::<Hunter>().copied() else {
            return;
        };
        if !actor.alive {
            return;
        }
        let magazine = actor.content_mut().get_or_default::<Magazine>();
        if magazine.rounds < config.max && magazine.last_attack.is_none_or(|last| now - last >= 1.0)
        {
            magazine.reload += dt;
            if magazine.reload >= 1.0 {
                magazine.reload -= 1.0;
                magazine.reloaded_from_empty = magazine.rounds == 0;
                magazine.rounds += 1;
            }
        } else {
            magazine.reload = 0.0;
        }
    });
    hooks
        .on_deploy
        .on_owned(owner, 0, false, |battle, unit, _| {
            if battle.hook_owner() != Some(unit) {
                return;
            }
            let actor = battle.actor_mut(unit);
            if let Some(config) = actor.unit_config::<Hunter>().copied() {
                let magazine = actor.content_mut().get_or_default::<Magazine>();
                magazine.rounds = config.max;
                magazine.reloaded_from_empty = false;
                magazine.last_attack = None;
            }
        });
    hooks
        .on_attack
        .on_owned(owner, 0, false, |battle, unit, _, _, _| {
            if battle.hook_owner() != Some(unit) {
                return;
            }
            let now = battle.time();
            if let Some(magazine) = battle.actor_mut(unit).content_mut().get_mut::<Magazine>() {
                magazine.rounds = magazine.rounds.saturating_sub(1);
                magazine.last_attack = Some(now);
            }
        });
    hooks
        .on_attack_scale
        .on_owned(owner, 0, false, |battle, unit, amount| {
            if battle.hook_owner() != Some(unit) {
                return;
            }
            if let Some(config) = battle.actors()[unit].unit_config::<Hunter>() {
                *amount *= config.attack_scale;
            }
        });
    hooks
        .on_skill_spell
        .on_owned(owner, 0, false, |battle, unit, skill| {
            if battle.hook_owner() != Some(unit) || skill.id != SKILLS[1] {
                return;
            }
            let actor = &battle.actors()[unit];
            let Some(special) = actor.unit_config::<Hunter>().and_then(|c| c.special) else {
                return;
            };
            let cast = actor.skill_casts();
            let deployment = actor.deployment();
            // The cast has no target of its own: the first bolt picks one, and the second keeps it unless it died.
            let mut target: Option<usize> = None;
            let mut fire = move |battle: &mut Battle| {
                let a = &battle.actors()[unit];
                // A due timer may run before the skill handles this frame's stun.
                if !a.alive
                    || !a.active
                    || a.cannot_use_abilities()
                    || a.deployment() != deployment
                    || a.skill_casts() != cast
                {
                    return;
                }
                target = target.filter(|&j| battle.actors()[j].alive).or_else(|| {
                    battle
                        .current_range_targets(unit, true, false, None, 1)
                        .first()
                        .copied()
                });
                if let Some(target) = target {
                    battle.projectile_from(
                        unit,
                        battle.actors()[unit].position(),
                        target,
                        16.,
                        false,
                        move |battle, target, _, _| {
                            let Some(target) = target else { return };
                            let actor = &battle.actors()[target];
                            let still = actor.blocker().is_some()
                                || actor.flag(Flag::Stun)
                                || actor.flag(Flag::NoMove)
                                || !actor.is_moving();
                            let amount =
                                battle.actors()[unit].attack() * special[usize::from(still)];
                            let mut event = DamageEvent::new(Some(unit), DamageType::Phys, amount);
                            event.is_skill = true;
                            event.tags = vec!["skill", "snhunt"];
                            battle.deal_damage(target, event);
                        },
                    );
                } else {
                    battle.spell_found_no_target(unit);
                }
            };
            fire(battle);
            battle.after_effect(0.18, false, fire);
        });
    hooks
        .on_skill_start
        .on_owned(owner, 0, false, |battle, unit, _| {
            if battle.hook_owner() != Some(unit) {
                return;
            }
            let Some(config) = battle.actors()[unit].unit_config::<Hunter>().copied() else {
                return;
            };
            let target = battle
                .current_range_targets(unit, true, false, None, 1)
                .first()
                .copied();
            let Some(target) = target else {
                return;
            };
            // The beast's independent projectile arrives after a fixed 0.1 seconds.
            battle.after_effect(0.1, false, move |battle| {
                if battle.actors()[target].alive {
                    let amount = battle.actors()[unit].s.atk * config.beast_scale;
                    let mut event = DamageEvent::new(Some(unit), DamageType::Phys, amount);
                    event.is_skill = true;
                    event.tags = vec!["talent", "cloudbeast"];
                    battle.deal_damage(target, event);
                    battle.status(unit, target, Status::Cold, config.cold);
                }
            });
        });
    if config.special.is_some() {
        hooks.on_tick.on_owned(owner, 0, false, |battle, _| {
            let unit = battle.hook_owner().unwrap();
            let actor = &battle.actors()[unit];
            if actor.can_act()
                && battle.auto_skill_ready(unit)
                && actor
                    .content
                    .get::<Magazine>()
                    .is_some_and(|m| m.rounds == 0)
                && battle.range_has(unit, false, 1)
            {
                battle.activate_ready_skill(
                    unit,
                    simcore_engine::engine::SkillActivation::StoredCharge,
                );
            }
        });
    }
    if config.extra > 0 {
        // The trait reload runs before the kit tick hooks. Its 0 -> 1 transition enables this refill.
        hooks.on_tick.on_owned(owner, 0, false, |battle, _| {
            let unit = battle.hook_owner().unwrap();
            let actor = battle.actor_mut(unit);
            let config = *actor.unit_config::<Hunter>().unwrap();
            let magazine = actor.content_mut().get_or_default::<Magazine>();
            if std::mem::take(&mut magazine.reloaded_from_empty) && magazine.rounds == 1 {
                magazine.rounds = (1 + config.extra).min(config.max);
            }
        });
    }
}
