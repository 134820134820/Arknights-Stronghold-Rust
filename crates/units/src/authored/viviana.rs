use super::*;
use serde_json::json;
use simcore_engine::engine::{AttackPath, AttackType, Battle, Buff, ConditionalShield, DamageEvent};
use std::{collections::BTreeMap, rc::Rc};

const S1: &str = "skchr_vvana_1";
const S2: &str = "skchr_vvana_2";
const S3: &str = "skchr_vvana_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];
const CANDLE: &str = "talent:vvana:candle";
const SHIELD: &str = "talent:vvana:shield";
const LOOT: &str = "skill:vvana:loot";
const STOLEN: &str = "skill:vvana:stolen";
const CHARGED_RANGE: &[[i32; 2]] = &[[0, 0], [0, 1], [0, 2], [0, 3]];

#[derive(Clone, Copy, Debug)]
struct Viviana {
    arts: f64,
    resistance: f64,
    elite_factor: f64,
    burn_ratio: f64,
    shield_chance: f64,
    shield_cap: u32,
    shield_cast_scale: f64,
    enhanced_duration: f64,
    module_element: f64,
    fragile: f64,
    steal: Option<StealConfig>,
}

#[derive(Clone, Copy, Debug)]
struct StealConfig {
    chance: f64,
    scale: f64,
    speed: f64,
    cap: f64,
}

#[derive(Default, Debug)]
struct Loot {
    twice: bool,
    speed: f64,
    victims: Vec<usize>,
}

#[derive(Default, Debug)]
struct Stolen(BTreeMap<usize, f64>);

#[derive(Default, Debug)]
struct CandleState {
    factor: Option<f64>,
    charged: bool,
    charged_cast: bool,
    has_cast: bool,
    later_cast: bool,
}

pub(super) fn configure(
    u: &mut UnitContent,
    data: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let first = &data["namedTalents"][0]["bb"];
    let second = &data["namedTalents"][1]["bb"];
    let trait_bb = &data["traitBb"];
    let bb = &data["skill"]["bb"];
    skill.attack.enabled = true;
    skill.attack.hits = Some(if skill.id == S2 { 1 } else { 2 }); // S1 and S3 strike twice
    if skill.id == S1 {
        skill.kind = instant_kind(skill.charges);
        skill.attack.attack_scale = Some(n(bb, "atk_scale", 1.));
    } else if skill.id == S2 {
        skill.kind = SkillKind::Duration;
        skill.attack.hit_all_blocked = Some(true);
        push_mod(&mut skill.mods, "atkPct", n(bb, "atk", 0.));
        push_mod(&mut skill.mods, "defPct", n(bb, "def", 0.));
        push_mod(&mut skill.mods, "blockCnt", n(bb, "block_cnt", 0.));
    } else {
        skill.kind = SkillKind::Duration;
        skill.target_priority = Some(TargetPriority::Elite);
        bat_layered(
            &data["skill"],
            &mut skill.mods,
            bat_mod(n(bb, "base_attack_time", 0.), u.stats.bat, false),
        );
        push_mod(&mut skill.mods, "atkPct", n(bb, "atk", 0.));
        push_mod(&mut skill.mods, "defPct", n(bb, "def", 0.));
        push_mod(&mut skill.mods, "resFlat", n(bb, "magic_resistance", 0.));
    }
    u.kit_config = Some(Rc::new(Viviana {
        arts: n(first, "damage_scale_m", 0.),
        resistance: n(first, "damage_resistance_pm", 0.),
        elite_factor: n(first, "super_scale", 1.),
        burn_ratio: n(first, "ep_damage_ratio_m", 0.),
        shield_chance: n(second, "prob", 0.),
        shield_cast_scale: n(bb, "talent_scale", 1.),
        enhanced_duration: n(bb, "enhance_duration", skill.duration),
        shield_cap: n(second, "max_stack_cnt", 1.).floor().max(1.) as u32, // most shield layers held at once
        module_element: n(trait_bb, "ep_damage_ratio", 0.),
        fragile: n(trait_bb, "damage_scale", 1.) - 1., // AFT-Y module
        steal: (skill.id == S2).then(|| StealConfig {
            chance: n(bb, "attack@prob_twice", 0.),
            scale: n(bb, "attack@atk_scale_twice", 1.),
            speed: n(bb, "attack@steal_atk_speed", 0.),
            cap: n(bb, "attack@steal_atk_speed_max", f64::INFINITY),
        }),
    }));
    Ok(())
}

// Talent 1 is refreshed before either side of a hit reads the buff.
fn candle(battle: &mut Battle, unit: usize) {
    let actor = &battle.actors()[unit];
    let Some(kit) = actor
        .unit_config::<Viviana>()
        .copied()
        .filter(|_| actor.alive && !actor.hidden)
    else {
        return;
    };
    let elite = actor
        .blocked_enemies()
        .iter()
        .copied()
        .chain(battle.current_range_targets(unit, true, false, None, 0))
        .any(|target| battle.actors()[target].elite_or_boss());
    let factor = if elite { kit.elite_factor } else { 1. };
    if actor
        .content()
        .get::<CandleState>()
        .and_then(|state| state.factor)
        == Some(factor)
        && actor.buffs().iter().any(|buff| buff.key == CANDLE)
    {
        return;
    }
    let actor = battle.actor_mut(unit);
    actor.content_mut().get_or_default::<CandleState>().factor = Some(factor);
    actor.put(Buff::new(
        CANDLE,
        json!({
            "artsDealtMul": 1. + kit.arts * factor,
            "physTakenMul": 1. - kit.resistance * factor,
            "artsTakenMul": 1. - kit.resistance * factor,
        }),
    ));
}

// An enemy's hit that is not ranged can spend one shield layer.
fn melee_from_enemy(battle: &Battle, _: usize, hit: &DamageEvent) -> bool {
    hit.path != Some(AttackPath::Ranged)
        && hit
            .source
            .is_some_and(|source| battle.actors()[source].is_enemy())
}

// Talent 2: no roll is made when the shield is already full.
fn grant_shield(battle: &mut Battle, unit: usize, target: usize, kit: Viviana) {
    let actor = &battle.actors()[unit];
    let chance = kit.shield_chance
        * if actor.active
            && actor
                .unit_content()
                .and_then(|c| c.skill.as_ref())
                .is_some_and(|skill| skill.id == S3)
        {
            kit.shield_cast_scale
        } else {
            1.
        };
    if !actor.alive || actor.hidden || !battle.actors()[target].elite_or_boss() || chance <= 0. {
        return;
    }
    let held = actor
        .buffs()
        .iter()
        .find(|buff| buff.key == SHIELD)
        .cloned();
    let count = held
        .as_ref()
        .and_then(|buff| buff.injury.conditional_shield)
        .map_or(0, |shield| shield.layers);
    if count >= kit.shield_cap || battle.rng_draw() >= chance.min(1.) {
        return;
    }
    let mut buff = held.unwrap_or_else(|| Buff::new(SHIELD, Value::Null));
    buff.injury.conditional_shield = Some(ConditionalShield {
        layers: count + 1,
        matches: melee_from_enemy,
    });
    battle.actor_mut(unit).put(buff);
}

// The charged S1 is over: restore the normal attack range.
fn leave_charge(battle: &mut Battle, unit: usize) {
    let state = battle
        .actor_mut(unit)
        .content_mut()
        .get_or_default::<CandleState>();
    state.charged = false;
    state.charged_cast = false;
    battle.set_base_attack_range(unit, None);
}

// When several operators steal from one enemy, only the highest loss counts.
fn apply_loss(enemy: &mut simcore_engine::engine::Actor) {
    let speed = enemy
        .content_mut()
        .get_or_default::<Stolen>()
        .0
        .values()
        .copied()
        .fold(0., f64::max);
    if speed > 0. {
        enemy.put(Buff::new(STOLEN, json!({"aspd": -speed})));
    } else {
        enemy.remove(STOLEN);
    }
}

// S2 steals once from each surviving main target, after the double strike.
fn steal(battle: &mut Battle, unit: usize, target: usize, cfg: StealConfig) {
    let enemy = battle.actor_mut(target);
    if cfg.speed <= 0. || !enemy.alive || !enemy.is_enemy() {
        return;
    }
    let losses = &mut enemy.content_mut().get_or_default::<Stolen>().0;
    let speed = losses.get(&unit).copied().unwrap_or(0.);
    let new_victim = losses
        .insert(unit, (speed + cfg.speed).min(cfg.cap))
        .is_none();
    apply_loss(enemy);
    let actor = battle.actor_mut(unit);
    let loot = actor.content_mut().get_or_default::<Loot>();
    if new_victim {
        loot.victims.push(target);
    }
    loot.speed = (loot.speed + cfg.speed).min(cfg.cap);
    let speed = loot.speed;
    actor.put(Buff::new(LOOT, json!({"aspd": speed})));
}

// What was stolen is given back, in the order it was taken, when a skill starts or ends or she goes down.
fn return_loot(battle: &mut Battle, unit: usize) {
    let actor = battle.actor_mut(unit);
    actor.remove(LOOT);
    let loot = std::mem::take(actor.content_mut().get_or_default::<Loot>());
    for target in loot.victims {
        let enemy = battle.actor_mut(target);
        let removed = enemy
            .content_mut()
            .get_or_default::<Stolen>()
            .0
            .remove(&unit);
        if removed.is_some() && enemy.alive {
            apply_loss(enemy);
        }
    }
}

pub(super) fn install(hooks: &mut Hooks) {
    hooks.on_skill_open.on(0, false, |battle, unit, skill| {
        if skill.id == S2 {
            return_loot(battle, unit);
        }
    });
    let clear_s2 = |battle: &mut Battle, unit: usize| {
        if battle.actors()[unit]
            .unit_config::<Viviana>()
            .is_some_and(|kit| kit.steal.is_some())
        {
            return_loot(battle, unit);
        }
    };
    hooks.on_before_skill_cleanup.on(0, false, clear_s2);
    hooks.on_death.on(0, false, clear_s2);
    hooks
        .on_main_attack_hit
        .on(0, false, |battle, unit, target, impact| {
            let actor = &battle.actors()[unit];
            if impact.is_skill()
                && actor.content().get::<Loot>().is_some_and(|loot| loot.twice)
                && let Some(cfg) = actor.unit_config::<Viviana>().and_then(|kit| kit.steal)
            {
                steal(battle, unit, target, cfg);
            }
        });
    // S1 cast at full charges is the charged version.
    hooks.on_skill_open.on(0, false, |battle, unit, skill| {
        if skill.id != S1 || battle.actors()[unit].unit_config::<Viviana>().is_none() {
            return;
        }
        let actor = battle.actor_mut(unit);
        let full = skill.charges > 1 && actor.charges() >= skill.charges; // Check for maximum charges before the skill spends SP.
        let state = actor.content_mut().get_or_default::<CandleState>();
        state.charged_cast = state.charged || full;
        if state.charged_cast {
            actor.clear_skill_points();
        }
    });
    // S3's extended range applies only from the second cast on.
    hooks.on_skill_open.on(0, false, |battle, unit, skill| {
        let Some(kit) = battle.actors()[unit].unit_config::<Viviana>().copied() else {
            return;
        };
        if skill.id != S3 {
            return;
        }
        let actor = battle.actor_mut(unit);
        let state = actor.content_mut().get_or_default::<CandleState>();
        state.later_cast = state.has_cast;
        state.has_cast = true;
        if state.later_cast {
            actor.set_skill_time_left(Some(kit.enhanced_duration));
            battle.set_base_attack_range(unit, Some(CHARGED_RANGE));
        }
    });
    // S2 rolls once per attack for all its targets.
    hooks
        .on_before_attack
        .on(0, false, |battle, unit, _, is_skill, profile| {
            if let Some(cfg) = battle.actors()[unit]
                .unit_config::<Viviana>()
                .and_then(|kit| kit.steal)
            {
                let twice = is_skill && cfg.chance > 0. && battle.rng_draw() < cfg.chance;
                battle
                    .actor_mut(unit)
                    .content_mut()
                    .get_or_default::<Loot>()
                    .twice = twice;
                if twice {
                    profile.hits = 2; // S2's double strike
                    profile.attack_scale = cfg.scale;
                }
            } else if is_skill
                && battle.actors()[unit]
                    .content()
                    .get::<CandleState>()
                    .is_some_and(|state| state.charged_cast || state.later_cast)
            {
                profile.hits = 3; // charged S1, or S3 from the second cast on
            }
        });
    hooks.on_skill_end.on(0, false, |battle, unit, _| {
        let actor = &battle.actors()[unit];
        if actor.unit_config::<Viviana>().is_none() {
            return;
        }
        let Some(skill) = actor.unit_content().and_then(|c| c.skill.as_ref()) else {
            return;
        };
        if skill.id == S1 {
            leave_charge(battle, unit);
        } else if skill.id == S3 {
            // After an S3 ends, the larger range decides when the next cast triggers.
            let state = battle
                .actor_mut(unit)
                .content_mut()
                .get_or_default::<CandleState>();
            let later = std::mem::take(&mut state.later_cast);
            let has_cast = state.has_cast;
            if later {
                battle.set_base_attack_range(unit, None);
            }
            // Later casts use the same automatic
            // skill grid as the first cast.
            let _ = has_cast;
        }
    });
    hooks.on_damage_hit.on(100, false, |battle, target, hit| {
        // Runs first, so that the talent buff is current for both attacker and target.
        if let Some(source) = hit.source {
            candle(battle, source);
        }
        if hit.source != Some(target) {
            candle(battle, target);
        }
    });
    hooks.on_damage_hit.on(50, false, |battle, target, hit| {
        // Effects of her own hits, after the candle refresh above.
        let Some(source) = hit.source else { return };
        let a = &battle.actors()[source];
        let Some(kit) = a.unit_config::<Viviana>().copied() else {
            return;
        };
        grant_shield(battle, source, target, kit);
        let enemy = &battle.actors()[target];
        if kit.module_element > 0.
            && !hit.tags.contains(&"vvanaAftD")
            && enemy.is_enemy()
            && enemy.hp() > 0.
            && enemy.in_burn_burst()
        {
            // When this operator hits a target recovering from a burn
            // burst, add elemental damage. A hit from this bonus cannot
            // trigger itself. Arcane, Kazimierz, Iberia and Yan effects
            // that exclude additional damage also ignore the bonus.
            let mut rider = DamageEvent::new(
                Some(source),
                DamageType::Elemental,
                battle.actors()[source].attack() * kit.module_element,
            );
            rider.attack_type = AttackType::Addition;
            rider.tags = vec!["vvanaAftD", "addition"];
            rider.element = Some("burn");
            rider.can_dodge = false;
            battle.deal_damage(target, rider);
        }
    });
    // AFT-D: her arts damage also builds up burn, except periodic damage.
    hooks
        .on_damage_taken
        .on(0, false, |battle, target, hit, amount| {
            let Some(source) = hit.source else { return };
            let actor = &battle.actors()[source];
            let Some(kit) = actor
                .unit_config::<Viviana>()
                .filter(|kit| kit.burn_ratio > 0.)
            else {
                return;
            };
            let enemy = &battle.actors()[target];
            if hit.kind == DamageType::Arts
                && !hit.tags.contains(&"dot")
                && amount > 0.
                && enemy.is_enemy()
                && enemy.hp() > 0.
            {
                let factor = actor
                    .content()
                    .get::<CandleState>()
                    .and_then(|state| state.factor)
                    .unwrap_or(1.);
                let mut rider = DamageEvent::new(
                    Some(source),
                    DamageType::Element,
                    amount * kit.burn_ratio * factor,
                );
                rider.element = Some("burn");
                rider.tags.push("talent");
                battle.deal_damage(target, rider);
            }
        });
    hooks.install_unit.on(0, false, |battle, unit| {
        let Some(kit) = battle.actors()[unit].unit_config::<Viviana>().copied() else {
            return;
        };
        battle
            .hooks_mut()
            .on_deploy
            .on_owned(unit, 0, false, |battle, deployed, _| {
                let unit = battle.hook_owner().unwrap();
                if deployed != unit {
                    return;
                }
                let actor = &battle.actors()[unit];
                if actor
                    .unit_content()
                    .and_then(|c| c.skill.as_ref())
                    .is_some_and(|skill| skill.id == S3)
                {
                    // Each deployment starts with no cast made and the normal ranges.
                    let state = battle
                        .actor_mut(unit)
                        .content_mut()
                        .get_or_default::<CandleState>();
                    state.has_cast = false;
                    state.later_cast = false;
                    // The first cast of a deployment uses the trigger rule from the data.
                    let data = battle.actors()[unit].unit_content().and_then(|c| c.skill.as_ref())
                        .map(|k| (k.rule, k.trigger_range.clone()));
                    if let Some((rule, grid)) = data {
                        battle.set_skill_trigger(unit, rule, grid.as_deref());
                    }
                }
                leave_charge(battle, unit);
                battle
                    .actor_mut(unit)
                    .content_mut()
                    .get_or_default::<CandleState>()
                    .factor = None;
                candle(battle, unit);
            });
        // The candle and the full-charge range are refreshed at battle start and every tick.
        battle
            .hooks_mut()
            .on_battle_start
            .on_owned(unit, 0, false, |battle| {
                if let Some(unit) = battle.hook_owner() {
                    candle(battle, unit);
                }
            });
        battle
            .hooks_mut()
            .on_tick
            .on_owned(unit, 0, false, |battle, _| {
                let Some(unit) = battle.hook_owner() else {
                    return;
                };
                let actor = &battle.actors()[unit];
                if !actor.alive || actor.hidden {
                    return;
                }
                candle(battle, unit);
                let actor = &battle.actors()[unit];
                let Some(skill) = actor
                    .unit_content()
                    .and_then(|content| content.skill.as_ref())
                else {
                    return;
                };
                if skill.charges > 1
                    && actor.charges() >= skill.charges
                    && !actor
                        .content()
                        .get::<CandleState>()
                        .is_some_and(|state| state.charged)
                {
                    battle
                        .actor_mut(unit)
                        .content_mut()
                        .get_or_default::<CandleState>()
                        .charged = true;
                    battle.set_base_attack_range(unit, Some(CHARGED_RANGE));
                }
            });
        // AFT-Y: only the enemies she is blocking become arts-fragile, renewed every 0.2 s.
        if kit.fragile <= 0. {
            return;
        }
        battle.every_owned_effect(unit, 0.2, false, move |battle| {
            let actor = &battle.actors()[unit];
            if actor.alive && !actor.hidden {
                for target in actor.blocked_enemies().to_vec() {
                    if battle.actors()[target].alive {
                        let mut status =
                            simcore_engine::engine::StatusEvent::new(Status::ArtsFragile, 0.3); // outlasts the 0.2 s renewal
                        status.value = Some(kit.fragile);
                        battle.apply_status(Some(unit), target, status);
                    }
                }
            }
            true
        });
    });
}
