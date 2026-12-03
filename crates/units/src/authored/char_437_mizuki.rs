use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, DamageEvent};
use std::rc::Rc;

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
    unit.kit_config = Some(Rc::new(Mizuki {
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

fn refresh(b: &mut Battle, i: usize, module: bool) {
    let a = &b.actors()[i];
    if !a.alive || a.hidden {
        return;
    }
    let c = a.unit_config::<Mizuki>().unwrap();
    let in_range = |j: usize| {
        let enemy = &b.actors()[j];
        enemy.is_enemy() && enemy.alive && !enemy.hidden && b.body_in_current_range(i, j)
    };
    if module {
        let slow = (1. + c.slow).max(0.);
        let enemies: Vec<_> = (0..b.actors().len()).filter(|&j| in_range(j)).collect();
        for j in enemies {
            let mut buff = Buff::new(&format!("mizuki:slow:{}", i + 1), json!({"moveMul": slow}));
            buff.left = 0.25;
            b.actor_mut(j).put(buff);
        }
    } else {
        let has_buff = a.buffs().iter().any(|f| f.key == TRANSFERENCE);
        let low_hp =
            (0..b.actors().len()).any(|j| in_range(j) && b.actors()[j].hp_ratio() < c.threshold);
        let atk = c.atk;
        if low_hp && !has_buff {
            b.actor_mut(i)
                .put(Buff::new(TRANSFERENCE, json!({"atkPct": atk})));
        }
        if !low_hp && has_buff {
            b.actor_mut(i).remove(TRANSFERENCE);
        }
    }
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
                    DamageEvent::new(Some(i), DamageType::Arts, b.actors()[i].attack() * scale);
                hit.tags.push("talent");
                b.deal_damage(j, hit);
                if let Some((status, duration)) = control
                    && b.actors()[j].alive
                {
                    b.status(i, j, status, duration);
                }
            }
        });
    b.every_owned_effect(i, 0.1, false, move |b| {
        refresh(b, i, false);
        true
    });
    if slow != 0. {
        b.every_owned_effect(i, 0.2, false, move |b| {
            refresh(b, i, true);
            true
        });
    }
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
                    b.lose_hp(i, c.hp_loss * a.max_hp(), None, &["skill", "selfLoss"]);
                }
            });
    }
}
