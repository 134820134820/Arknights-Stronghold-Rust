use simcore_engine::engine::Cadence;
use super::*;
use serde_json::json;
use simcore_engine::engine::{AttackType, Battle, EnemyShotTarget, Payload, SkillActivation, StatusEvent, StatusLeases};
use std::collections::BTreeMap;

pub(super) const SKILLS: &[&str] = &["skchr_podego_1", "skchr_podego_2"];
const GARDEN: &str = "talent:podego";

#[derive(Debug)]
struct Podego {
    aura: f64,
    sp: f64,
    duration: f64,
    scale: f64,
    healing: bool,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    k: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let healing = k.id == SKILLS[0];
    if healing {
        attack_bonus(k, bb);
        k.attack.enabled = true;
        k.attack.damage = Some(DamageType::Heal);
        k.attack.heal_count = Some(1);
    } else {
        k.kind = SkillKind::Instant;
    }
    unit.install_owned_hooks = Some(install_podego);
    unit.kit_config = Some(std::sync::Arc::new(Podego {
        aura: n(&d["namedTalents"][0]["bb"], "atk", 0.),
        sp: n(&d["moduleTalents"], "sp_recovery_per_sec", 0.),
        duration: n(bb, "projectile_delay_time", 5.),
        scale: n(bb, "atk_scale", 0.),
        healing,
    }));
    Ok(())
}

fn aura(b: &mut Battle, i: usize, value: f64) {
    let on = b.actors()[i].alive && !b.actors()[i].hidden;
    let allies = b.aura_allies(i, GARDEN, on, |b, j| {
        let a = &b.actors()[j];
        a.is_operator() && a.profession() == Some("SUPPORT")
    });
    let all = 0..b.actors().len();
    b.lease_strongest(
        all,
        GARDEN,
        i,
        value,
        |_, j| allies.contains(&j),
        |_, _| json!({"atkPct":value}),
    );
}

const TRAIT_RANGE: &[[i32; 2]] = &[
    [1, -1], [1, 0], [1, 1], [1, 2], [0, -1], [0, 0], [0, 1], [0, 2], [-1, -1], [-1, 0], [-1, 1], [-1, 2],
];
#[derive(Debug)]
struct EnemyNear(bool);

fn install_podego(b: &mut Battle, i: usize) {
    let c = b.actors()[i].unit_config::<Podego>().unwrap();
    let (value, sp, healing) = (c.aura, c.sp, c.healing);
    if value != 0. {
        b.hold_aura_on(i, Watch::ALLIES, move |b| aura(b, i, value));
    }
    if sp > 0. {
        b.schedule_periodic(Cadence::delayed(0.2), Some(i), move |b| {
            let near = b.actors()[i].alive && b.aura_has(i, Some(TRAIT_RANGE), false, 1);
            b.actor_mut(i).content_mut().insert(EnemyNear(near));
            true
        });
        super::tier1::sp_time_bonus(b, i, sp, |b, i| b.actors()[i].content().get::<EnemyNear>().is_some_and(|n| n.0));
    }
    let h = b.hooks_mut();
    if healing {
        h.on_tick.on_owned(i, 0, false, |b, _| {
            let i = b.hook_owner().unwrap();
            if b.actors()[i].can_act() {
                b.activate_ready_skill(i, SkillActivation::DefaultTrigger);
            }
        });
    } else {
        // S2 chooses its target at the start of the cast; the bottle leaves at the spell point.
        h.on_skill_open.on_owned(i, 0, false, |b, i, skill| {
            if b.hook_owner() != Some(i) || skill.id != SKILLS[1] {
                return;
            }
            let target = b.current_range_targets(i, true, false, None, 1);
            b.set_spell_targets(i, target);
        });
        h.on_skill_spell.on_owned(i, 0, false, |b, i, skill| {
            if b.hook_owner() != Some(i) || skill.id != SKILLS[1] {
                return;
            }
            let targets = b.spell_targets(i);
            let a = &b.actors()[i];
            let c = a.unit_config::<Podego>().unwrap();
            let shot = b.payload(i);
            let duration = c.duration.round().max(1.);
            let scale = c.scale;
            let from = a.position();
            let target = match targets.first() {
                // If the target died before the bottle is thrown, it goes to where the target was.
                Some(&j) if !b.actors()[j].alive => {
                    let (x, y) = b.actors()[j].position();
                    EnemyShotTarget::Point(x, y)
                }
                Some(&j) => EnemyShotTarget::Homing(j),
                None => {
                    let (x, y) = from;
                    match a.dir.as_str() {
                        "UP" => EnemyShotTarget::Point(x, y + 1.),
                        "DOWN" => EnemyShotTarget::Point(x, y - 1.),
                        "LEFT" => EnemyShotTarget::Point(x - 1., y),
                        _ => EnemyShotTarget::Point(x + 1., y),
                    }
                }
            };
            shot.fly_from(b, from, target, BOTTLE_SPEED, true, move |b, _, x, y| {
                spores(b, shot, (x - 0.03, y + 0.02), scale, duration)
            });
        });
    }
}

const BOTTLE_SPEED: f64 = 10.;

fn spores(b: &mut Battle, shot: Payload, (x, y): (f64, f64), scale: f64, duration: f64) {
    let dt = b.dt();
    let until = b.time() + duration;
    let mut hit_until: BTreeMap<usize, f64> = BTreeMap::new();
    let mut held = Vec::new();
    let mut leases = StatusLeases::default();
    b.schedule_periodic(Cadence::immediate(dt), None, move |b| {
        let now = b.time();
        let live = now <= until - 1e-9;
        let inside = if live { b.foes_overlapping_circle((x, y), 0.9) } else { Vec::new() };
        held.retain(|j| inside.contains(j));
        for &j in &inside {
            if !held.contains(&j) && hit_until.get(&j).is_none_or(|&t| now + 1e-9 >= t) {
                held.push(j);
            }
        }
        for status in [Status::Sluggish, Status::Silence] {
            b.update_status_leases(
                &mut leases, shot.source(b), 0..b.actors().len(),
                StatusEvent::new(status, 0.), |_, j| held.contains(&j),
            );
        }
        if !live {
            return false;
        }
        for j in inside {
            if hit_until.get(&j).is_some_and(|&t| now + 1e-9 < t) {
                continue;
            }
            hit_until.insert(j, now + 1.);
            let mut hit = shot.hit(
                b, DamageType::Arts, shot.attack(b) * scale,
                DamagePath::Ranged,
                AttackType::Buff,
            );
            hit.tags = vec!["dot", "zone"];
            hit.is_skill = true;
            b.deal_damage(j, hit);
        }
        true
    });
}
