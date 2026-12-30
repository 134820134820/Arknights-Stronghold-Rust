use simcore_engine::engine::Cadence;
use super::*;
use serde_json::json;
use simcore_engine::engine::{
    Attr, Battle, Buff, DamageEvent, HealOptions, SpGainOptions, SpSource,
};
use simcore_engine::engine::{EnemyTiles, TileCoverage};
use simcore_model::unit_content::DeploymentPosition;
use std::rc::Rc;

const S1: &str = "skchr_angel2_1";
const S2: &str = "skchr_angel2_2";
const S3: &str = "skchr_angel2_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];
const DELIVERY: &str = "token_10056_angel2_target";
const DELIVERY_RADIUS: f64 = 1.8;
const DELIVERY_ROUNDS: usize = 5;
const BARRIER: &str = "angel2:barrier";
const ALLY_BARRIER: &str = "angel2:barrier:ally";
const STEAL: &str = "angel2:steal";
const STOLEN: &str = "angel2:stolen";
// Bomb radius in tiles, and seconds between bombs.
const BOMB_RADIUS: f64 = 1.3;
const BOMB_GAP: f64 = 0.1;

#[derive(Clone, Copy, Debug)]
struct Angel {
    delivery: (f64, f64),
    steal: f64,
    extra: usize,
    shield_ratio: f64,
    shield_duration: f64,
    recovery: f64,
    bomb_probability: f64,
    bomb_scale: f64,
    covenant: f64,
    laterano: f64,
    calm: Option<(f64, f64)>,
}

#[derive(Debug, Default)]
struct State {
    placement_pending: bool,
    stolen_from: Option<usize>,
    pending_volley: usize,
    rounds: Vec<(usize, Rc<Round>)>,
}

#[derive(Debug)]
struct Round {
    time: f64,
    target: usize,
    position: std::cell::Cell<(f64, f64)>,
    count: std::cell::Cell<usize>,
    scale: f64,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let radio = &d["namedTalents"][0]["bb"];
    let covenant = &d["namedTalents"][1]["bb"];
    let trait_bb = &d["traitBb"];
    skill.kind = SkillKind::Ammo;
    let default_ammo = match skill.id.as_str() {
        S1 => 8.,
        S3 => 50.,
        _ => 10.,
    };
    skill.ammo = n(bb, "attack@trigger_time", default_ammo).floor().max(1.) as usize;
    skill.attack.enabled = true;
    skill.attack.attack_scale = Some(n(bb, "attack@atk_scale", 1.));
    if skill.id == S1 {
        skill.target_priority = Some(TargetPriority::Fly);
    } else if skill.id == S3 {
        push_mod(&mut skill.mods, "atkPct", n(bb, "atk", 0.));
        skill.attack.hits = Some(DELIVERY_ROUNDS);
        if let Some(timing) = &mut unit.attack_windup {
            std::sync::Arc::make_mut(timing).skill_owner =
                simcore_model::wave_content::attack_timing_record(&json!({
                    "T": 1.6, "event": 2. / 30., "mas": -1, "wait": 1, "group": 1
                }));
        }
    } else {
        skill.attack.cached_atk = true;
        push_mod(
            &mut skill.mods,
            "batPct",
            bat_mod(n(bb, "base_attack_time", 0.), unit.stats.bat, false),
        );
    }
    unit.install_owned_hooks = Some(install_angel);
    unit.kit_config = Some(std::sync::Arc::new(Angel {
        delivery: (n(bb, "attack@cannon_atk_scale", 1.), n(bb, "attack@sp", 0.)),
        steal: n(bb, "steal", 0.),
        extra: n(bb, "addtional_ammo_each", 0.).floor().max(0.) as usize,
        shield_ratio: n(bb, "shield_max_hp_ratio", 0.),
        shield_duration: n(bb, "shield_max_duration", 0.),
        recovery: n(radio, "hp_ratio", 0.),
        bomb_probability: n(radio, "prob", 0.),
        bomb_scale: n(radio, "aoe_atk_scale", n(radio, "damage_scale", 0.)),
        covenant: n(covenant, "atk", 0.),
        laterano: n(covenant, "mult", 1.),
        calm: num(&trait_bb["angel2_tr[e].hp_ratio"])
            .map(|threshold| {
                (
                    threshold,
                    n(
                        trait_bb,
                        "sp_recovery_per_sec",
                        n(trait_bb, "angel2_tr[e].sp_recovery_per_sec", 0.),
                    ),
                )
            })
            .filter(|&(_, sp)| sp > 0.),
    }));
    Ok(())
}

/// S2's shield: a share of its giver's max HP that loses 1/`duration` of itself each second.
#[derive(Clone, Copy, Debug)]
struct Shield {
    source: usize,
    total: f64,
    duration: f64,
}

/// The shields given to an ally that wait for the one it wears; they neither absorb nor decay until their turn.
#[derive(Debug, Default)]
struct WaitingShields {
    deployment: u32,
    shields: Vec<Shield>,
}

fn decay(b: &mut Battle, target: usize, buff: &Buff) {
    let left = buff.absorption() - buff.ticker.unwrap().data;
    let mut updated = buff.clone();
    updated.set_absorption(left.max(0.));
    b.actor_mut(target).put(updated);
    if left <= 1e-6 {
        b.actor_mut(target).remove(&buff.key);
        next_barrier(b, target, buff);
    }
}

fn wear(b: &mut Battle, target: usize, key: &str, shield: Shield) {
    let mut buff = Buff::new(key, Value::Null);
    buff.source = Some(shield.source);
    buff.set_absorption(shield.total);
    buff.ticker =
        Some(Cadence::delayed(1.).ticker(shield.total / shield.duration, decay));
    buff.on_injury_remove = Some(next_barrier);
    b.actor_mut(target).put(buff);
}

fn next_barrier(b: &mut Battle, target: usize, gone: &Buff) {
    let a = b.actor_mut(target);
    if gone.key != ALLY_BARRIER || !a.is_alive() {
        return;
    }
    let deployment = a.deployment();
    let waiting = a.content_mut().get_or_default::<WaitingShields>();
    if waiting.deployment == deployment && !waiting.shields.is_empty() {
        let next = waiting.shields.remove(0);
        wear(b, target, ALLY_BARRIER, next);
    }
}

/// Her own shield stands beside the others'. An ally's does not: the shields of two of her on one ally take
/// turns, the first one given first. Hers from an earlier cast ends when she gives a new one.
fn barrier(b: &mut Battle, source: usize, target: usize, c: Angel) {
    let total = b.actors()[source].max_hp() * c.shield_ratio;
    if total <= 0. {
        return;
    }
    let shield = Shield { source, total, duration: c.shield_duration };
    if source == target {
        wear(b, target, &format!("{BARRIER}:{}", source + 1), shield);
        return;
    }
    let a = b.actor_mut(target);
    let deployment = a.deployment();
    let waiting = a.content_mut().get_or_default::<WaitingShields>();
    if waiting.deployment != deployment {
        *waiting = WaitingShields { deployment, shields: Vec::new() };
    }
    waiting.shields.retain(|s| s.source != source);
    waiting.shields.push(shield);
    let worn = b.actors()[target].buffs().iter().find(|v| v.key == ALLY_BARRIER).cloned();
    match worn {
        Some(old) if old.source != Some(source) => {}
        Some(old) => {
            b.actor_mut(target).remove(ALLY_BARRIER);
            next_barrier(b, target, &old);
        }
        None => next_barrier(b, target, &Buff::new(ALLY_BARRIER, Value::Null)),
    }
}

fn bomb(b: &mut Battle, source: usize, round: &Round) {
    if !b.actors()[source].is_alive() || b.actors()[source].is_hidden() {
        return;
    }
    let target = &b.actors()[round.target];
    if target.is_alive() {
        round.position.set(target.position());
    }
    // The bomb stays in place during the 0.3 s delay.
    let point = round.position.get();
    let scale = round.scale;
    b.after_projectile("projectile_chr_angel2_t1", source, 0.3, point, false, move |b, shot| {
        for j in b.foes_overlapping_circle(shot.point, BOMB_RADIUS) {
            let mut damage = shot.damage(b, DamageType::Phys, scale, DamagePath::NotApplicable, AttackType::Normal);
            damage.off_target = true;
            damage.tags = vec!["talent", "airstrike"];
            b.deal_damage(j, damage);
        }
    });
}

fn ammo_used(b: &mut Battle, owner: usize, consumer: usize) {
    let a = &b.actors()[owner];
    let Some(c) = a.unit_config::<Angel>().copied() else {
        return;
    };
    if !a.is_alive() || a.is_hidden() {
        return;
    }
    if c.recovery > 0. {
        let amount = b.actors()[owner].max_hp() * c.recovery;
        b.heal_with_options(owner, owner, amount, HealOptions::SELF);
    }
    if c.bomb_probability <= 0. || c.bomb_scale <= 0. || b.rng_draw() >= c.bomb_probability {
        return;
    }
    let now = b.time();
    let round = b.actors()[owner]
        .content()
        .get::<State>()
        .and_then(|state| {
            state.rounds.iter().find_map(|(unit, round)| {
                (*unit == consumer && round.time == now).then(|| Rc::clone(round))
            })
        });
    let round = if let Some(round) = round {
        round
    } else {
        let mut targets =
            b.grid_targets_unsorted(consumer, b.unextended_attack_grid(consumer), false);
        b.sort_enemy_targets(owner, &mut targets, None);
        let Some(&target) = targets.first() else {
            return;
        };
        let round = Rc::new(Round {
            time: now,
            target,
            position: std::cell::Cell::new(b.actors()[target].position()),
            count: std::cell::Cell::new(0),
            scale: c.bomb_scale,
        });
        let state = b.actor_mut(owner).content_mut().get_or_default::<State>();
        state.rounds.retain(|(_, r)| r.time == now);
        state.rounds.push((consumer, Rc::clone(&round)));
        round
    };
    let index = round.count.get();
    round.count.set(index + 1);
    if index == 0 {
        bomb(b, owner, &round);
    } else {
        b.after_effect(index as f64 * BOMB_GAP, false, move |b| {
            bomb(b, owner, &round)
        });
    }
}

// S1 end: sample again after each shot and announce every spent round.
fn stopped_volley(b: &mut Battle, i: usize) {
    let a = b.actor_mut(i);
    let Some(skill) = a.skill_definition().filter(|skill| skill.id == S1).cloned() else {
        return;
    };
    let left = std::mem::take(&mut a.content_mut().get_or_default::<State>().pending_volley);
    if !a.is_alive() {
        return;
    }
    let scale = skill.attack.attack_scale.unwrap_or(1.);
    for remaining in (0..left).rev() {
        let targets = b.range_targets_in_index_order(i, false);
        if targets.is_empty() {
            break;
        }
        let target = targets[(b.rng_draw() * targets.len() as f64) as usize];
        let mut damage = b.unit_attack(i).damage(
            DamageType::Phys, b.actors()[i].attack() * scale,
                DamagePath::Ranged,
                AttackType::Normal,
            );
        damage.is_skill = true;
        damage.tags = vec!["skill", "volley"];
        b.deal_damage(target, damage);
        b.emit_ammo_used(i, remaining, &skill);
    }
}

fn live(b: &Battle, i: usize) -> bool {
    b.actors()[i].alive && !b.actors()[i].hidden
}

fn coordinate(b: &Battle, unit: usize) -> Option<usize> {
    b.actors()
        .iter()
        .position(|a| a.key() == DELIVERY && a.alive && a.summon_owner() == Some(unit))
}

fn pending(b: &Battle, unit: usize) -> bool {
    b.actors()[unit]
        .content()
        .get::<State>()
        .is_some_and(|s| s.placement_pending)
}

fn place_coordinate(b: &mut Battle, unit: usize) {
    b.actor_mut(unit)
        .content_mut()
        .get_or_default::<State>()
        .placement_pending = false;
    if coordinate(b, unit).is_none()
        && let Some(tile) = b.preferred_melee_summon_tile(unit)
    {
        b.spawn_kit_token(unit, DELIVERY, tile, |u, _| {
            u.skill = None;
            u.profile.no_attack = true;
            u.initial_token_flags
                .before
                .push(("trait:untargetable", json!({"untargetable":true})));
        });
    }
}

fn splash(b: &mut Battle, unit: usize, targets: Vec<usize>, amount: f64, tags: &[&'static str]) {
    for target in targets {
        if !b.actors()[target].alive {
            continue;
        }
        let mut hit = DamageEvent::classified(
            Some(unit), DamageType::Phys, amount,
            DamagePath::Ranged,
            AttackType::Normal,
        );
        hit.is_skill = true;
        hit.off_target = true;
        hit.tags = tags.to_vec();
        b.deal_damage(target, hit);
    }
}

fn launch_delivery(b: &mut Battle, unit: usize) {
    let Some(marker) = coordinate(b, unit) else {
        return;
    };
    let speed = simcore_model::projectile_flight::flight("projectile_chr_angel2_s3_start").speed;
    b.linked_projectile(unit, marker, speed, move |b, unit, marker, (x, y)| {
        let a = &b.actors()[unit];
        let (scale, sp) = a.unit_config::<Angel>().unwrap().delivery;
        let amount = a.attack() * scale;
        let tile = b.actors()[marker].tile();
        b.withdraw_token(marker);
        deliver(b, unit, tile, sp);
        let targets = b.foes_overlapping_circle((x, y), DELIVERY_RADIUS);
        splash(b, unit, targets, amount, &["skill", "delivery"]);
    });
}

fn deliver(b: &mut Battle, unit: usize, tile: (i32, i32), sp: f64) {
    let owner = b.actors()[unit].field_seat();
    let waiting = b
        .battlefield()
        .can_stand(tile)
        .then(|| {
            b.actors()
                .iter()
                .enumerate()
                .filter_map(|(i, a)| {
                    let u = a.unit_content()?;
                    (i != unit
                        && a.is_waiting_operator()
                        && a.field_seat() == owner
                        && u.deployment_position != Some(DeploymentPosition::Ranged))
                    .then_some((i, a.redeployment_at(), u.stats.respawn_time))
                })
                .max_by(|&(i, at, time), &(j, other_at, other_time)| {
                    at.total_cmp(&other_at)
                        .then(time.total_cmp(&other_time))
                        .then_with(|| j.cmp(&i))
                })
                .map(|(i, _, _)| i)
        })
        .flatten();
    if let Some(waiting) = waiting {
        if b.redeploy_operator(waiting, Some(tile), None) {
            b.gain_skill_points(waiting, sp, SpSource::Skill, SpGainOptions::default());
        }
    }
}

fn install_delivery(b: &mut Battle, unit: usize) {
    let hooks = b.hooks_mut();
    hooks.on_deploy.on_owned(unit, 0, false, |b, unit, _| {
        if b.hook_owner() == Some(unit) {
            let waiting = coordinate(b, unit).is_none();
            b.actor_mut(unit)
                .content_mut()
                .get_or_default::<State>()
                .placement_pending = waiting;
        }
    });
    hooks.on_tick.on_owned(unit, 0, false, |b, _| {
        let unit = b.hook_owner().unwrap();
        if pending(b, unit)
            && live(b, unit)
            && !b
                .enemies_on_tiles(
                    EnemyTiles::RangeKeys(b.actors()[unit].range_keys()),
                    TileCoverage::Collider,
                    true,
                )
                .is_empty()
        {
            place_coordinate(b, unit);
        }
    });
}

fn install_angel(b: &mut Battle, i: usize) {
    let c = *b.actors()[i].unit_config::<Angel>().unwrap();
    b.hooks_mut()
        .on_ammo_used
        .on_owned(i, 0, false, |b, consumer, _, _| {
            let i = b.hook_owner().unwrap();
            if !b.actors()[consumer].is_enemy() {
                ammo_used(b, i, consumer);
            }
        });
    if c.covenant != 0. {
        b.hold_aura_on(i, Watch::ANYONE, move |b| {
            let on = b.actors()[i].is_alive() && !b.actors()[i].is_hidden();
            // Operators fielded mid-battle are on it too.
            let all = 0..b.actors().len();
            b.lease_strongest_by(
                all,
                "angel2:covenant",
                i,
                |b, j| {
                    let a = &b.actors()[j];
                    let ammo = on
                        && a.is_alive()
                        && !a.is_enemy()
                        && !a.is_hidden()
                        && a.is_operator()
                        && a.skill_definition()
                            .is_some_and(|k| k.kind == SkillKind::Ammo);
                    ammo.then(|| {
                        if super::group_tag::has_group_tag(a, "laterano") {
                            c.covenant * c.laterano
                        } else {
                            c.covenant
                        }
                    })
                },
                |_, _, atk| json!({"atkPct":atk}),
            );
        });
    }
    if let Some((threshold, sp)) = c.calm {
        recheck_on_deploy(b, i, "angel2:calm", 1., move |b, i| {
            let a = b.actor_mut(i);
            let on = !a.is_hidden() && a.effective_hp_ratio() >= threshold;
            b.hold_stats(i, "angel2:calm", on.then(|| [(Attr::SpRecoveryFlat, sp)]));
        });
    }
    let skill = b.actors()[i].skill_definition().unwrap().id.as_str();
    match skill {
        S1 => install_volley(b, i),
        S2 => install_steal(b, i),
        S3 => {
            install_delivery(b, i);
            b.set_attack_action(i, |b, i| {
                if !b.actors()[i].active {
                    return true;
                }
                if pending(b, i) {
                    place_coordinate(b, i);
                }
                if coordinate(b, i).is_none() {
                    return true;
                }
                b.begin_owner_action(i, launch_delivery);
                false
            });
            let h = b.hooks_mut();
            h.on_skill_ammo_cost
                .on_owned(i, 0, false, |b, unit, count| {
                    if b.hook_owner() == Some(unit) && *count != 0 {
                        *count = DELIVERY_ROUNDS;
                    }
                });
        }
        _ => {}
    }
}

fn install_volley(b: &mut Battle, i: usize) {
    let h = b.hooks_mut();
    h.on_skill_start.on_owned(i, -500, false, |b, i, _| {
        if b.hook_owner() == Some(i) {
            let a = b.actor_mut(i);
            let rounds = a.skill_rounds();
            a.content_mut().get_or_default::<State>().pending_volley = rounds;
        }
    });
    h.on_skill_attack_performed
        .on_owned(i, 0, false, |b, i, _| {
            if b.hook_owner() == Some(i) {
                let a = b.actor_mut(i);
                let rounds = a.skill_rounds().saturating_sub(1);
                a.content_mut().get_or_default::<State>().pending_volley = rounds;
            }
        });
    h.on_skill_stopped.on_owned(i, 0, false, |b, i| {
        if b.hook_owner() == Some(i) {
            stopped_volley(b, i);
        }
    });
    h.on_before_skill_cleanup.on_owned(i, 0, false, |b, i| {
        if b.hook_owner() == Some(i) {
            b.actor_mut(i)
                .content_mut()
                .get_or_default::<State>()
                .pending_volley = 0;
        }
    });
}

fn install_steal(b: &mut Battle, i: usize) {
    let h = b.hooks_mut();
    h.on_skill_open.on_owned(i, 0, false, |b, i, _| {
        if b.hook_owner() != Some(i) {
            return;
        }
        let c = *b.actors()[i].unit_config::<Angel>().unwrap();
        // Candidates come from every ally in range, mid-battle ones too; only operators are kept.
        let victim = (c.steal > 0.)
            .then(|| {
                (0..b.actors().len())
                    .filter(|&j| {
                        let a = &b.actors()[j];
                        j != i
                            && a.is_alive()
                            && !a.is_hidden()
                            && !a.is_enemy()
                            && !a.is_device()
                            && b.range_tiles_of(i).any(|tile| tile == a.tile())
                            && !a.is_isolated()
                            && a.is_operator()
                    })
                    .max_by(|&j, &k| {
                        let (taunt_j, order_j) = b.actors()[j].enemy_target_priority();
                        let (taunt_k, order_k) = b.actors()[k].enemy_target_priority();
                        taunt_j
                            .total_cmp(&taunt_k)
                            .then(order_j.cmp(&order_k))
                            .then(k.cmp(&j))
                    })
            })
            .flatten();
        b.actor_mut(i)
            .content_mut()
            .get_or_default::<State>()
            .stolen_from = victim;
        // The skill opens on frame 17. Its caster receives the barrier two frames later.
        let cast = b.actors()[i].skill_casts();
        let deployment = b.actors()[i].deployment();
        b.after_effect(2. * simcore_engine::engine::CLIP_FRAME, false, move |b| {
            let a = &b.actors()[i];
            if a.alive && a.active && a.deployment() == deployment && a.skill_casts() == cast {
                barrier(b, i, i, c);
            }
        });
        if let Some(j) = victim {
            b.apply_strongest(j, STOLEN, f64::INFINITY, c.steal, json!({"aspdFinal":-c.steal}), Some(i));
            b.actor_mut(i)
                .put(Buff::new(STEAL, json!({"aspdFinal":c.steal})));
            barrier(b, i, j, c);
            b.actor_mut(i).add_ammo(c.extra);
        }
    });
    h.on_before_skill_cleanup.on_owned(i, 0, false, |b, i| {
        if b.hook_owner() != Some(i) {
            return;
        }
        let a = b.actor_mut(i);
        let state = a.content_mut().get_or_default::<State>();
        let victim = state.stolen_from.take();
        if let Some(j) = victim {
            b.withdraw_strongest(j, STOLEN, i);
        }
        b.actor_mut(i).remove(STEAL);
    });
}
