use simcore_engine::engine::Cadence;
use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, DamageEvent};
use std::collections::BTreeSet;

const S1: &str = "skchr_mizuki_1";
const S2: &str = "skchr_mizuki_2";
const S3: &str = "skchr_mizuki_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];
const TRANSFERENCE: &str = "mizuki:t2";

#[derive(Debug)]
struct Mizuki {
    talent_targets: usize,
    skill_targets: usize,
    talent_scale: f64,
    charged_scale: f64,
    control: Option<(Status, f64)>,
    hp_loss: f64,
    threshold: f64,
    atk: f64,
    slow: f64,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    k: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let first = &d["namedTalents"][0]["bb"];
    let second = &d["namedTalents"][1]["bb"];
    let control = match k.id.as_str() {
        S1 => {
            k.kind = instant_kind(k.charges);
            k.attack.enabled = true;
            k.attack.attack_scale = Some(n(bb, "atk_scale", 2.));
            None
        }
        S2 => {
            attack_bonus(k, bb);
            bat_layered(
                &d["skill"],
                &mut k.mods,
                bat_mod(n(bb, "base_attack_time", 0.), unit.stats.bat, false),
            );
            Some((Status::Bind, n(bb, "attack@unmovable", 0.8)))
        }
        _ => {
            attack_bonus(k, bb);
            k.range = grid(&d["skill"]["rangeGrid"]);
            Some((Status::Stun, n(bb, "attack@stun", 0.7)))
        }
    };
    unit.kit_config = Some(std::sync::Arc::new(Mizuki {
        talent_targets: n(first, "attack@max_target", 1.).max(1.) as usize,
        skill_targets: n(bb, "attack@max_target", 1.).max(0.) as usize,
        talent_scale: n(first, "attack@mizuki_t_1.atk_scale", 0.5),
        charged_scale: n(bb, "talent_scale", 2.),
        control,
        hp_loss: if k.id == S3 {
            n(bb, "attack@hp_ratio", 0.15)
        } else {
            0.
        },
        threshold: n(second, "hp_ratio", 0.5),
        atk: n(second, "atk", 0.1),
        slow: n(&d["moduleTalents"], "move_speed", 0.),
    }));
    unit.install_owned_hooks = Some(install_owned);
    Ok(())
}

/// Enemies whose last talent check found them at or below the HP line.
#[derive(Debug, Default)]
struct Low(BTreeSet<usize>);

/// Second talent: ATK up while any enemy in range was at or below the HP threshold at its last check. Each enemy
/// is checked on entering the range and every 0.2 s after. The bonus does not stack over enemies, and an
/// enemy that leaves or dies stops counting that frame.
fn transference(b: &mut Battle, i: usize) -> f64 {
    let a = &b.actors()[i];
    let c = a.unit_config::<Mizuki>().unwrap();
    let (threshold, atk) = (c.threshold, c.atk);
    let inside: Option<Vec<usize>> = (a.alive && !a.hidden).then(|| {
        (0..b.actors().len())
            .filter(|&j| {
                let e = &b.actors()[j];
                e.is_enemy() && e.alive && !e.hidden && b.body_in_current_range(i, j)
            })
            .collect()
    });
    let now = b.time();
    let due = b.pulse_targets(i, TRANSFERENCE, now, inside.as_deref().unwrap_or_default(), Cadence::immediate(0.2));
    let checked: Vec<(usize, bool)> =
        due.into_iter().map(|j| (j, b.actors()[j].hp_ratio() <= threshold + 1e-9)).collect();
    let a = b.actor_mut(i);
    let low = &mut a.content_mut().get_or_default::<Low>().0;
    low.retain(|&j| inside.as_ref().is_some_and(|v| v.contains(&j)));
    for (j, is_low) in checked {
        if is_low {
            low.insert(j);
        } else {
            low.remove(&j);
        }
    }
    let want = !low.is_empty();
    let has = a.buffs().iter().any(|f| f.key == TRANSFERENCE);
    if want && !has {
        a.put(Buff::new(TRANSFERENCE, json!({"atkPct": atk})));
    } else if !want && has {
        a.remove(TRANSFERENCE);
    }
    b.next_pulse(i, TRANSFERENCE)
}

/// Module: slows the ground enemies in range, held each frame. The slows of several Mizukis all count.
fn slowdown(b: &mut Battle, i: usize) {
    let a = &b.actors()[i];
    let on = a.alive && !a.hidden;
    let slow = (1. + a.unit_config::<Mizuki>().unwrap().slow).max(0.);
    let key = format!("mizuki:slow:{}", i + 1);
    let foes = b.aura_foes(i, "mizuki:slow", on, |e| !e.is_target_free() && !e.is_flying());
    let enemies: Vec<usize> = (0..b.actors().len()).filter(|&j| b.actors()[j].is_enemy()).collect();
    b.lease_aura(
        enemies,
        &key,
        None,
        Some(i),
        |_, j| foes.contains(&j),
        || {
            let mut buff = Buff::new(&key, json!({"moveMul": slow}));
            buff.source = Some(i);
            buff
        },
    );
}

fn install_owned(b: &mut Battle, i: usize) {
    let c = b.actors()[i].unit_config::<Mizuki>().unwrap();
    let (slow, hp_loss) = (c.slow, c.hp_loss);
    b.hooks_mut()
        .on_attack
        .on_owned(i, 0, false, |b, i, targets, is_skill, _| {
            if b.hook_owner() != Some(i) {
                return;
            }
            let a = &b.actors()[i];
            let Some(c) = a.unit_config::<Mizuki>().filter(|_| a.alive) else {
                return;
            };
            let control = c.control.filter(|_| a.active);
            let num = c.talent_targets
                + if control.is_some() {
                    c.skill_targets
                } else {
                    0
                };
            let scale = c.talent_scale
                * if c.control.is_none() && is_skill {
                    c.charged_scale
                } else {
                    1.
                };
            let mut selected: Vec<_> = targets
                .iter()
                .copied()
                .filter(|&j| {
                    let enemy = &b.actors()[j];
                    enemy.alive && enemy.is_enemy()
                })
                .collect();
            selected.sort_by(|&j, &k| {
                b.actors()[j]
                    .hp()
                    .total_cmp(&b.actors()[k].hp())
                    .then(j.cmp(&k))
            });
            for j in selected.into_iter().take(num) {
                let mut hit =
                    DamageEvent::classified(
                        Some(i), DamageType::Arts, b.actors()[i].attack() * scale,
                        DamagePath::NotApplicable,
                        AttackType::Normal,
                    );
                hit.tags.push("talent");
                b.deal_damage(j, hit);
                if let Some((status, duration)) = control
                    && b.actors()[j].alive
                {
                    b.status(i, j, status, duration);
                }
            }
        });
    b.hooks_mut().on_tick.when(i, 0, Watch::ANYONE, move |b, _| {
        let next = transference(b, i);
        if slow != 0. {
            slowdown(b, i);
        }
        next
    });
    if hp_loss > 0. {
        b.hooks_mut()
            .on_skill_attack_performed
            .on_owned(i, 0, false, |b, i, targets| {
                if b.hook_owner() != Some(i) {
                    return;
                }
                let a = &b.actors()[i];
                let Some(c) = a.unit_config::<Mizuki>() else {
                    return;
                };
                if c.hp_loss > 0.
                    && targets
                        .iter()
                        .filter(|&&j| b.actors()[j].is_enemy())
                        .count()
                        < 3
                {
                    b.apply_skipped_loss(i, c.hp_loss * a.max_hp(), None, &["skill", "selfLoss"]);
                }
            });
    }
}
