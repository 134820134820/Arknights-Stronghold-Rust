use super::*;
use simcore_engine::engine::DamageEvent;
use serde_json::json;
use simcore_engine::engine::{Actor, Battle, Flag, StatusEvent};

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
    /// Whom S3 keeps frozen.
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
    unit.kit_config = Some(std::sync::Arc::new(Gnosis {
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

/// Every cold or frozen enemy in her range is fragile: cold and freeze each carry their own strength, from the moment
/// they land. Returns the enemies in range.
fn hold_fragile(battle: &mut Battle, unit: usize, config: Gnosis) -> Vec<usize> {
    let up = battle.actors()[unit].alive;
    let foes = if up { visible_enemies(battle, unit) } else { Vec::new() };
    let all = 0..battle.actors().len();
    battle.lease_status_by(all, Status::Fragile.key(), unit, |b, j| {
        let enemy = &b.actors()[j];
        let scale = if enemy.flag(Flag::Freeze) {
            config.fragile_freeze
        } else if enemy.flag(Flag::Cold) {
            config.fragile_cold
        } else {
            0.
        };
        (scale != 0. && foes.contains(&j)).then(|| {
            let mut event = StatusEvent::new(Status::Fragile, f64::INFINITY);
            event.value = Some(scale - 1.);
            event
        })
    });
    foes
}

fn setup(battle: &mut Battle, unit: usize, config: Gnosis) {
    battle.hold_aura_on(unit, Watch::ANYONE, move |battle| {
        let foes = hold_fragile(battle, unit, config);
        if config.recovery > 0.0 {
            let elite = foes.iter().any(|&i| {
                battle.actors()[i]
                    .enemy_definition()
                    .is_some_and(|def| matches!(def.rank.as_str(), "ELITE" | "BOSS"))
            });
            let mods = elite.then(|| json!({"spRecoveryFlat": config.recovery}));
            battle.hold_own(unit, "gnosis:module", mods);
        }
    });
    if config.resist > 0.0 {
        battle.hold_aura(unit, move |battle| {
            let actor = &battle.actors()[unit];
            let mut allies = Vec::new();
            if actor.alive
                && battle.time() - actor.content.get::<Deployment>().map_or(0.0, |d| d.at)
                    >= config.resist_delay - 1e-9
            {
                allies = battle
                    .active_pieces()
                    .filter(|(_, a)| super::group_tag::has_group_tag(a, "kjerag"))
                    .map(|(i, _)| i)
                    .collect();
            }
            battle.lease_status_on(&allies, Status::Resist, unit, config.resist);
        });
    }
}

fn paired_freeze(e: &Actor) -> bool {
    e.buff("freeze").is_some()
}

fn freeze_left(battle: &Battle, target: usize) -> bool {
    battle.actors()[target].flag(Flag::Freeze)
}

/// Keep frozen enemies frozen until they leave range, the skill ends or the caster leaves.
fn keep_frozen(battle: &mut Battle, unit: usize, on: bool) {
    let inside = if on { visible_enemies(battle, unit) } else { Vec::new() };
    let held = &mut battle.actor_mut(unit).content_mut().get_or_default::<Deployment>().frozen;
    let mut frozen = std::mem::take(held);
    frozen.retain(|&target| {
        let stays = inside.contains(&target);
        if !stays {
            battle.end_status(target, Status::Freeze, unit);
        }
        stays
    });
    for target in inside {
        if !frozen.contains(&target) && freeze_left(battle, target) {
            battle.apply_status(Some(unit), target, StatusEvent::own(Status::Freeze, f64::INFINITY));
            frozen.push(target);
        }
    }
    battle.actor_mut(unit).content_mut().get_or_default::<Deployment>().frozen = frozen;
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
        .from_unit(owner, 20, false, |battle, unit, target, damage| {
            let Some(config) = battle.actors()[unit].unit_config::<Gnosis>() else {
                return;
            };
            if damage.is_attack()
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
                let config = *actor.unit_config::<Gnosis>().unwrap();
                hold_fragile(battle, unit, config);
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
                        candidates.sort_by_key(|&target| {
                            if freeze_left(battle, target) {
                                2
                            } else if battle.actors()[target].flag(Flag::Cold) {
                                0
                            } else {
                                1
                            }
                        });
                        candidates.truncate(max_targets.max(1));
                        *targets = candidates;
                    }
                }
            });
    }
    hooks
        .on_damage_output
        .from_unit(owner, 0, false, |battle, unit, target, _, _| {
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
            if battle.hook_owner() == Some(unit) && skill.id == SKILLS[1] {
                let targets = battle.current_range_targets(unit, true, false, None, 0);
                battle.set_spell_targets(unit, targets);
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
            let charged = battle.actors()[unit].charged_cast();
            for target in battle.spell_targets(unit) {
                if !battle.actors()[target].alive {
                    continue;
                }
                let e = &battle.actors()[target];
                let mut chill = StatusEvent::new(Status::Cold, config.cast_cold);
                if charged && !e.flag(Flag::Cold) && !paired_freeze(e) && !e.enemy_immune(StatusImmunity::Freeze) {
                    chill = StatusEvent::own(Status::Freeze, config.cast_cold);
                }
                battle.apply_status(Some(unit), target, chill);
                let amount = battle.actors()[unit].s.atk * config.cast_scale;
                battle.deal_damage(target, shatter(unit, amount));
            }
        });
    hooks
        .on_skill_tick
        .for_unit(owner, |battle, unit, _| {
            if battle.actors()[unit]
                .unit_config::<Gnosis>()
                .is_some_and(|c| c.hypothermia)
            {
                keep_frozen(battle, unit, true);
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
            if !config.hypothermia {
                return;
            }
            let mut targets = Vec::new();
            if battle.actors()[unit].alive {
                targets = visible_enemies(battle, unit);
                targets.retain(|&i| battle.actors()[i].is_selectable_foe() && freeze_left(battle, i));
            }
            for target in targets {
                let amount = battle.actors()[unit].s.atk * config.cast_scale;
                battle.deal_damage(target, shatter(unit, amount));
                if battle.actors()[target].alive {
                    battle.actor_mut(target).remove("freeze");
                }
            }
            keep_frozen(battle, unit, false);
        });
    setup(battle, owner, config);
}

fn shatter(source: usize, amount: f64) -> DamageEvent {
    let mut hit = DamageEvent::classified(
        Some(source),
        DamageType::Arts,
        amount,
        DamagePath::Melee,
        AttackType::Normal,
    );
    hit.is_skill = true;
    hit
}
