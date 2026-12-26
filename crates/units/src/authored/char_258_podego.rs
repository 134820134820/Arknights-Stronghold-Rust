use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, DamageEvent, EnemyShotTarget, SkillActivation};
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
        k.trigger_heal = Some(true);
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
    let all = 0..b.actors().len();
    b.lease_strongest(
        all,
        GARDEN,
        i,
        value,
        |b, j| {
            let a = &b.actors()[j];
            on && a.alive
                && !a.is_enemy()
                && !a.is_device()
                && (j == i || !a.is_isolated())
                && a.is_operator()
                && a.profession() == Some("SUPPORT")
        },
        |_, _| json!({"atkPct":value}),
    );
}

fn install_podego(b: &mut Battle, i: usize) {
    let c = b.actors()[i].unit_config::<Podego>().unwrap();
    let (value, sp, healing) = (c.aura, c.sp, c.healing);
    if value != 0. {
        b.hold_aura_on(i, Watch::ALLIES, move |b| aura(b, i, value));
    }
    super::tier1::sp_time_bonus(b, i, sp, super::tier1::enemy_in_range);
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
            let amount = a.attack() * c.scale;
            let duration = c.duration.round().max(1.);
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
            // The bottle chases its target, or flies to the last place it stood if it dies. The spores act only after
            // the bottle lands.
            b.projectile_from(i, from, target, BOTTLE_SPEED, true, move |b, _, x, y| {
                spores(b, i, (x, y), amount, duration)
            });
        });
    }
}

/// Tiles per second.
const BOTTLE_SPEED: f64 = 10.;

// Each enemy is hit the frame it first touches the cloud, then again 1 s after its own last hit while it
// stays: there is no common clock for the whole cloud. The cloud lasts `duration` from the landing.
fn spores(b: &mut Battle, i: usize, (x, y): (f64, f64), amount: f64, duration: f64) {
    let dt = b.dt();
    let until = b.time() + duration;
    let mut hit_until: BTreeMap<usize, f64> = BTreeMap::new();
    b.every_effect(dt, true, move |b| {
        let now = b.time();
        if now > until - 1e-9 {
            return false;
        }
        for j in b.foes_overlapping_circle((x, y), 0.9) {
            if hit_until.get(&j).is_some_and(|&t| now + 1e-9 < t) {
                continue;
            }
            hit_until.insert(j, now + 1.);
            b.status(i, j, Status::Sluggish, 1.05);
            b.status(i, j, Status::Silence, 1.05);
            let mut hit =
                DamageEvent::from_tags(Some(i), DamageType::Arts, amount, vec!["dot", "zone"]);
            hit.is_skill = true;
            hit.can_dodge = false;
            b.deal_damage(j, hit);
        }
        true
    });
}
