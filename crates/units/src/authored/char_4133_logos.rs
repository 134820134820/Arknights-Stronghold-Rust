use super::*;
use serde_json::json;
use simcore_engine::engine::{
    Actor, Battle, Buff, DamageCancellation, DamageEvent, Payload,
};
use simcore_engine::engine::{SpGainOptions, SpSource};
use std::collections::{HashMap, HashSet};

const S1: &str = "skchr_logos_1";
const S2: &str = "skchr_logos_2";
const S3: &str = "skchr_logos_3";
const EXECUTE: &str = "logos:kill";
const REND: &str = "logos:soulRend";
const LOCK_IDLE: f64 = 0.1; // seconds the beam may idle
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];

#[derive(Clone, Copy, Debug)]
enum Mechanic {
    Execute {
        threshold: f64,
        damage: f64,
    },
    Lock {
        cadence: f64,
        base: f64,
        delta: f64,
        max: usize,
        slow: f64,
    },
    SlowShots {
        scale: f64,
    },
}

#[derive(Clone, Copy, Debug)]
struct Logos {
    mechanic: Mechanic,
    lex_chance: f64,
    lex_scale: f64,
    lex_slow: f64,
    lex_element: f64,
    lex_count: usize,
    rend_duration: f64,
    rend_res: f64,
    rend_addition: f64,
    apoptosis: f64,
    elite_sp: f64,
}

#[derive(Debug, Default)]
struct Executions {
    tried: HashSet<usize>,
    spared: HashSet<usize>,
}

#[derive(Clone, Copy, Debug)]
struct Lock {
    target: usize,
    hits: usize,
}

#[derive(Debug, Default)]
struct Locks {
    lock: Option<Lock>,
    attacked_at: Option<f64>,
}

#[derive(Debug)]
struct Slowed {
    original: f64,
    holders: HashSet<usize>,
}

#[derive(Debug, Default)]
struct SlowedShots(HashMap<u64, Slowed>);

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let t0 = &d["namedTalents"][0]["bb"];
    let t1 = &d["namedTalents"][1]["bb"];
    let mechanic = match skill.id.as_str() {
        S1 => {
            skill.kind = SkillKind::Toggle;
            skill.range = grid(&d["skill"]["rangeGrid"]);
            attack_bonus(skill, bb);
            Mechanic::Execute {
                threshold: n(bb, "attack@kill_atk_scale", 0.),
                damage: n(bb, "attack@kill_damage", 9_999_999.),
            }
        }
        S2 => {
            skill.kind = SkillKind::Duration;
            skill.attack.enabled = true;
            skill.attack.projectile = Some(Projectile::Beam);
            let base = n(bb, "attack@atk_scale_base", 1.);
            skill.attack.attack_scale = Some(base);
            push_mod(&mut skill.mods, "resFlat", n(bb, "magic_resistance", 0.));
            Mechanic::Lock {
                cadence: n(bb, "attack@cooldown", 0.5), // seconds between beam hits
                base,
                delta: n(bb, "attack@atk_scale_delta", 0.),
                max: n(bb, "attack@max_stack_cnt", 0.).max(0.) as usize,
                slow: n(bb, "attack@move_speed", 0.),
            }
        }
        _ => {
            skill.kind = SkillKind::Duration;
            skill.range = grid(&d["skill"]["rangeGrid"]);
            skill.max_targets = Some(n(bb, "attack@max_target", 1.).max(1.) as usize);
            attack_bonus(skill, bb);
            Mechanic::SlowShots {
                scale: n(bb, "projectile_move_scale", 1.),
            }
        }
    };
    unit.kit_config = Some(std::sync::Arc::new(Logos {
        mechanic,
        lex_chance: n(t0, "prob", 0.),
        lex_scale: n(t0, "atk_scale", 0.),
        lex_slow: n(t0, "sluggish", 0.),
        lex_element: n(t0, "element_atk_scale", 0.),
        lex_count: n(t0, "emit_count", 1.).max(1.) as usize,
        rend_duration: n(t1, "duration", 0.),
        rend_res: n(t1, "magic_resistance", 0.),
        rend_addition: n(t1, "atk_addition", 0.),
        apoptosis: n(&d["moduleTalents"], "ep_damage_ratio", 0.),
        elite_sp: n(&d["traitBb"], "sp", 0.),
    }));
    Ok(())
}

// An empty candidate list uses no random draw.
fn pick(battle: &mut Battle, candidates: &[usize]) -> Option<usize> {
    if candidates.is_empty() {
        return None;
    }
    let index = (battle.rng_draw() * candidates.len() as f64) as usize;
    candidates.get(index).copied()
}

/// Talent projectile speed, in tiles per second.
const TALENT_SPEED: f64 = 8.;
/// A talent projectile appears after a random delay between 0 and this many seconds.
const TALENT_BORN_DELAY: f64 = 0.3;
/// Speed of the S1 splash projectile, in tiles per second.
const SPLASH_SPEED: f64 = 3.;

fn lexicon(battle: &mut Battle, unit: usize, cfg: Logos) {
    if cfg.lex_chance <= 0. || cfg.lex_scale <= 0. {
        return;
    }
    // Roll once when the cast chooses its target. Success
    // fires the entire group of extra projectiles.
    if !battle.actors()[unit].is_alive() || battle.rng_draw() >= cfg.lex_chance {
        return;
    }
    for _ in 0..cfg.lex_count {
        if !battle.actors()[unit].is_alive() {
            continue;
        }
        let candidates = battle.range_targets_in_index_order(unit, false);
        let Some(target) = pick(battle, &candidates) else {
            continue;
        };
        // The first draw picks one of six launch points. The second is the delay before the projectile
        // appears. It starts from where Logos stands now.
        battle.rng_draw();
        let born = TALENT_BORN_DELAY * battle.rng_draw();
        let shot = battle.payload(unit);
        let from = battle.actors()[unit].position();
        battle.after_effect(born, false, move |b| {
            if !b.actors()[target].is_alive() {
                return;
            }
            shot.fly_from(b, from, target, TALENT_SPEED, false, move |b, hit, _, _| {
                if let Some(target) = hit {
                    lexicon_hit(b, shot, target, cfg);
                }
            });
        });
    }
}

fn lexicon_hit(battle: &mut Battle, shot: Payload, target: usize, cfg: Logos) {
    let attack = shot.attack(battle);
    let mut arts = shot.hit(
        battle, DamageType::Arts, attack * cfg.lex_scale,
        DamagePath::NotApplicable, AttackType::Normal,
    );
    arts.tags = vec!["talent", "logosLexicon"];
    battle.deal_damage(target, arts);
    if battle.actors()[target].is_alive() && cfg.lex_slow > 0. {
        shot.status(battle, target, Status::Sluggish, cfg.lex_slow);
    }
    let enemy = &battle.actors()[target];
    if cfg.lex_element > 0.
        && enemy.is_alive()
        && enemy.hp() > 0.
        && enemy
            .buffs()
            .iter()
            .any(|buff| buff.key == "apoptosisBurst")
    {
        let mut hit = shot.value_hit(
            battle, DamageType::Elemental, attack * cfg.lex_element,
            DamagePath::NotApplicable,
            AttackType::Normal,
        );
        hit.element = Some("apoptosis");
        hit.tags = vec!["talent", "logosLexicon"];
        battle.deal_damage(target, hit);
    }
}

fn execute(battle: &mut Battle, unit: usize, target: usize, damage: f64, cfg: Logos) {
    let remaining = battle.actors()[target].hp();
    let mut hit = DamageEvent::classified_sourceless(
        DamageType::True, damage, Some(unit), Some(unit),
        DamagePath::NotApplicable,
        AttackType::Normal,
    );
    hit.is_skill = true;
    hit.ignored_cancellations = &[
        DamageCancellation::Dodge,
        DamageCancellation::Block,
        DamageCancellation::Miss,
    ];
    hit.ignore_select = true;
    hit.tags = vec!["skill", "execute"];
    battle.deal_damage(target, hit);
    // Only a kill goes on to trigger the talent and then the splash.
    if battle.actors()[target].is_alive() {
        battle
            .actor_mut(unit)
            .content_mut()
            .get_or_default::<Executions>()
            .spared
            .insert(target);
        return;
    }
    lexicon(battle, unit, cfg);
    let mut candidates = battle.range_targets_in_index_order(unit, false);
    candidates.retain(|&enemy| enemy != target);
    if let Some(enemy) = pick(battle, &candidates) {
        // The splash flies from the executed enemy and carries the remaining HP as damage when it hits. Nothing
        // happens if its target is gone.
        let from = battle.actors()[target].position();
        let shot = battle.payload(unit);
        shot.fly_from(
            battle,
            from,
            enemy,
            SPLASH_SPEED,
            false,
            move |b, hit, _, _| {
                if let Some(enemy) = hit {
                    let mut hit = shot.hit(
                        b, DamageType::Arts, remaining,
                        DamagePath::NotApplicable,
                        AttackType::Normal,
                    );
                    hit.is_skill = true;
                    hit.tags = vec!["skill", "logosPerish"];
                    b.deal_damage(enemy, hit);
                }
            },
        );
    }
}

fn lock_key(unit: usize) -> String {
    format!("logos:lockSlow:{}", unit + 1)
}

fn unlock(battle: &mut Battle, unit: usize) {
    let previous = battle
        .actor_mut(unit)
        .content_mut()
        .get_or_default::<Locks>()
        .lock
        .take();
    if let Some(lock) = previous {
        battle.actor_mut(lock.target).remove(&lock_key(unit));
    }
}

// Overlapping zones all work from a shot's original speed.
fn edit_shots(battle: &mut Battle, unit: usize, scale: Option<f64>, clear: bool) {
    let tiles: HashSet<_> = battle.range_tiles_of(unit).collect();
    let foes: Vec<_> = battle.actors().iter().map(Actor::is_enemy).collect();
    let mut state = std::mem::take(&mut battle.content_mut().get_or_default::<SlowedShots>().0);
    let mut seen = HashSet::new();
    battle.edit_projectiles(|shot| {
        if !shot.source.is_some_and(|source| foes[source]) {
            return true;
        }
        let in_range =
            tiles.contains(&((shot.y + 0.5).floor() as i32, (shot.x + 0.5).floor() as i32));
        if clear && in_range && shot.removable {
            return false;
        }
        seen.insert(shot.id);
        if let Some(scale) = scale.filter(|_| in_range && shot.speed_changeable) {
            let entry = state.entry(shot.id).or_insert_with(|| Slowed {
                original: shot.speed,
                holders: HashSet::new(),
            });
            entry.holders.insert(unit);
            shot.speed = entry.original * scale;
            shot.max_age = shot.max_age.max(shot.age + 1.); // at least 1 s more flight time
        } else if let Some(entry) = state.get_mut(&shot.id)
            && entry.holders.remove(&unit)
            && entry.holders.is_empty()
        {
            shot.speed = entry.original;
            state.remove(&shot.id);
        }
        true
    });
    state.retain(|id, _| seen.contains(id));
    battle.content_mut().get_or_default::<SlowedShots>().0 = state;
}

pub(super) fn install(hooks: &mut Hooks) {
    // Reset the state of the execution or the beam.
    hooks
        .on_skill_open
        .on(0, false, |battle, unit, skill| match skill.id.as_str() {
            S1 => battle
                .actor_mut(unit)
                .content_mut()
                .get_or_default::<Executions>()
                .tried
                .clear(),
            S2 => {
                unlock(battle, unit);
                battle
                    .actor_mut(unit)
                    .content_mut()
                    .insert(Locks::default());
            }
            _ => {}
        });
    // S1 executes, S2 keeps the beam's rhythm, S3 slows enemy shots in flight.
    hooks.on_skill_tick.on_kit::<Logos>(|battle, unit, _| {
        let dt = battle.dt();
        let actor = &battle.actors()[unit];
        let Some(cfg) = actor.unit_config::<Logos>().copied() else {
            return;
        };
        match cfg.mechanic {
            Mechanic::Execute { threshold, damage } => {
                let threshold = actor.attack() * threshold;
                let range = battle.aura_foes(unit, EXECUTE, true, |e| !e.is_target_free());
                battle
                    .actor_mut(unit)
                    .content_mut()
                    .get_or_default::<Executions>()
                    .tried
                    .retain(|target| range.contains(target));
                for target in range {
                    let enemy = &battle.actors()[target];
                    if !enemy.is_alive() || enemy.hp() <= 0. || enemy.hp() >= threshold {
                        continue;
                    }
                    let state = battle
                        .actor_mut(unit)
                        .content_mut()
                        .get_or_default::<Executions>();
                    if !state.spared.contains(&target) && state.tried.insert(target) {
                        execute(battle, unit, target, damage, cfg);
                        if !battle.actors()[unit].is_alive() {
                            break;
                        }
                    }
                }
            }
            Mechanic::Lock { cadence, .. } => {
                let can_act = actor.can_act();
                let now = battle.time();
                let Some(state) = actor.content().get::<Locks>() else {
                    return;
                };
                let at = state.attacked_at;
                let break_lock = state.lock.is_some_and(|lock| {
                    !can_act
                        || !battle.actors()[lock.target].is_alive()
                        || at.is_some_and(|last| now - last > cadence + LOCK_IDLE + 1e-9)
                });
                let cooldown = at.map_or_else(
                    || actor.attack_cooldown().min(cadence),
                    |last| {
                        let left = last + cadence - now;
                        if left > 1e-6 { left + dt } else { 0. }
                    },
                );
                if break_lock {
                    unlock(battle, unit);
                }
                if can_act {
                    battle.actor_mut(unit).set_attack_timing(cooldown, None);
                }
            }
            Mechanic::SlowShots { scale } => edit_shots(battle, unit, Some(scale), false),
        }
    });
    // Runs while the skill's range is still in effect.
    hooks.on_before_skill_cleanup.on(0, false, |battle, unit| {
        let actor = &battle.actors()[unit];
        match actor.unit_config::<Logos>().map(|cfg| cfg.mechanic) {
            Some(Mechanic::Execute { .. }) => {
                battle.aura_foes(unit, EXECUTE, false, |_| false);
            }
            Some(Mechanic::Lock { .. }) => unlock(battle, unit),
            Some(Mechanic::SlowShots { .. }) => {
                let clear = actor.is_alive() && !cannot_attack(battle, unit);
                edit_shots(battle, unit, None, clear);
            }
            _ => {}
        }
    });
    // The beam keeps its target while that target is still eligible.
    hooks
        .on_before_attack
        .on(0, false, |battle, unit, targets, _, _| {
            let actor = &battle.actors()[unit];
            if !actor.active
                || !actor
                    .unit_config::<Logos>()
                    .is_some_and(|cfg| matches!(cfg.mechanic, Mechanic::Lock { .. }))
            {
                return;
            }
            let Some(&first) = targets.first() else {
                return;
            };
            let target = actor
                .content()
                .get::<Locks>()
                .and_then(|s| s.lock)
                .map(|lock| lock.target);
            if let Some(target) =
                target.filter(|target| battle.attack_range_candidates(unit).contains(target))
            {
                targets.clear();
                targets.push(target);
            } else {
                unlock(battle, unit);
                battle
                    .actor_mut(unit)
                    .content_mut()
                    .get_or_default::<Locks>()
                    .lock = Some(Lock {
                    target: first,
                    hits: 0,
                });
                targets.truncate(1);
            }
        });
    hooks.on_damage_hit.from_kit::<Logos>(10, false, |battle, target, damage| {
        let Some(source) = damage
            .source
            .filter(|_| damage.is_attack() && damage.is_skill)
        else {
            return;
        };
        let actor = &battle.actors()[source];
        if let Some(Mechanic::Lock { base, delta, .. }) =
            actor.unit_config::<Logos>().map(|cfg| cfg.mechanic)
            && actor.active
            && base > 0.
            && let Some(lock) = actor
                .content()
                .get::<Locks>()
                .and_then(|s| s.lock)
                .filter(|lock| lock.target == target)
        {
            damage.amount *= (base + delta * lock.hits as f64) / base;
        }
    });
    // S2: each hit makes the next one stronger and refreshes the target's slow.
    hooks
        .on_main_attack_hit
        .on(0, false, |battle, unit, target, impact| {
            let actor = &battle.actors()[unit];
            let Some(Mechanic::Lock {
                cadence, max, slow, ..
            }) = actor.unit_config::<Logos>().map(|cfg| cfg.mechanic)
            else {
                return;
            };
            if !impact.is_skill() || !actor.active || !battle.actors()[target].is_alive() {
                return;
            }
            let state = battle
                .actor_mut(unit)
                .content_mut()
                .get_or_default::<Locks>();
            if let Some(lock) = state.lock.as_mut().filter(|lock| lock.target == target) {
                lock.hits = (lock.hits + 1).min(max);
                let mut buff = Buff::new(
                    &lock_key(unit),
                    json!({"moveMul": (1. + slow * lock.hits as f64).max(0.)}),
                );
                buff.source = Some(unit);
                buff.left = cadence + LOCK_IDLE + 0.2; // lasts past the next beam hit
                battle.actor_mut(target).put(buff);
            }
        });
    // The talent roll comes before the beam records the time of this attack.
    hooks.on_attack.on(0, false, |battle, unit, targets, _, _| {
        let Some(cfg) = battle.actors()[unit].unit_config::<Logos>().copied() else {
            return;
        };
        for _ in targets {
            lexicon(battle, unit, cfg);
        }
        if battle.actors()[unit].active && matches!(cfg.mechanic, Mechanic::Lock { .. }) {
            let now = battle.time();
            battle
                .actor_mut(unit)
                .content_mut()
                .get_or_default::<Locks>()
                .attacked_at = Some(now);
        }
    });
    // Talent 2: the strongest RES reduction applies before this hit's RES is calculated.
    hooks
        .on_damage_calculate
        .from_kit::<Logos>(10, false, |battle, target, damage| {
            let Some(source) = damage.source else { return };
            let Some(cfg) = battle.actors()[source].unit_config::<Logos>().copied() else {
                return;
            };
            if battle.actors()[target].is_enemy()
                && cfg.rend_duration > 0.
                && (cfg.rend_addition > 0. || cfg.rend_res != 0.)
            {
                battle.apply_strongest(
                    target,
                    REND,
                    cfg.rend_duration,
                    cfg.rend_addition,
                    json!({"resFlat":cfg.rend_res, "artsAttackAddition":cfg.rend_addition}),
                    Some(source),
                );
            }
        });
    // CCR-Δ uses the damage dealt before it is capped at the target's remaining HP.
    hooks
        .on_damage_applied
        .from_kit::<Logos>(0, false, |battle, target, damage, amount, _| {
            let Some(source) = damage.source.filter(|_| damage.kind == DamageType::Arts) else {
                return;
            };
            let Some(cfg) = battle.actors()[source].unit_config::<Logos>() else {
                return;
            };
            let enemy = &battle.actors()[target];
            if cfg.apoptosis > 0. && enemy.is_enemy() && enemy.is_alive() && enemy.hp() > 0. {
                let mut gauge =
                    lexicon_buildup(source, amount * cfg.apoptosis);
                gauge.element = Some("apoptosis");
                gauge.tags = vec!["trait", "logosCcrd"];
                battle.deal_damage(target, gauge);
            }
        });
    // CCR-Y: the talent's extra damage counts too, even when the main hit was blocked.
    hooks
        .on_damage_output
        .from_kit::<Logos>(0, false, |battle, target, damage, _| {
            let Some(source) = damage.source else { return };
            let Some(cfg) = battle.actors()[source].unit_config::<Logos>() else {
                return;
            };
            if cfg.elite_sp > 0.
                && damage.kind != DamageType::Element
                && !damage.tags.contains(&"hpLoss")
                && (damage.is_attack() || damage.tags.contains(&"logosLexicon"))
                && battle.actors()[target].elite_or_boss()
            {
                battle.gain_skill_points(
                    source,
                    cfg.elite_sp,
                    SpSource::Trait,
                    SpGainOptions::default(),
                );
            }
        });
}

fn lexicon_buildup(source: usize, amount: f64) -> DamageEvent {
    DamageEvent::classified(
        Some(source),
        DamageType::Element,
        amount,
        DamagePath::NotApplicable,
        AttackType::None,
    )
}

#[test]
fn lexicon_buildup_classification() {
    let hit = lexicon_buildup(1, 10.);
    assert_eq!(
        (hit.kind, hit.path, hit.attack_type),
        (DamageType::Element, DamagePath::NotApplicable, AttackType::None),
    );
}
