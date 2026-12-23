use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, Flag, StatusEvent};
use simcore_model::math::hypot;
use std::rc::Rc;

const S2: &str = "skchr_cuttle_2";
const AURA: &str = "cuttle:abyss";
pub(super) const SKILLS: &[&str] = &["skcom_atk_up[3]", S2];

#[derive(Debug, Clone, Copy)]
struct Cuttle {
    aspd: f64,
    slow: Option<(f64, f64)>,
    distance: Option<(f64, f64, f64)>,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let tb = &d["traitBb"];
    let t = &d["namedTalents"][0]["bb"];
    attack_bonus(skill, bb);
    let distance =
        num(&tb["max_dist"]).map(|hi| (n(tb, "damage_scale", 0.), n(tb, "min_dist", 0.), hi));
    let slow = (skill.id == S2).then(|| {
        (
            n(bb, "attack@move_speed", 0.).abs(),
            n(bb, "attack@duration", 0.),
        )
    });
    skill.attack.enabled = slow.is_some();
    unit.kit_config = Some(Rc::new(Cuttle {
        aspd: n(t, "attack_speed", 0.),
        slow,
        distance,
    }));
    unit.install_owned_hooks = Some(install_cuttle);
    Ok(())
}

fn pulse(b: &mut Battle, i: usize) -> bool {
    let a = &b.actors()[i];
    if !a.alive || a.hidden {
        return true;
    }
    let Some(config) = a.unit_config::<Cuttle>() else {
        return false;
    };
    let aspd = config.aspd;
    for j in 0..b.actors().len() {
        let a = &b.actors()[j];
        if !a.alive || a.hidden || a.is_enemy() || a.is_device() {
            continue;
        }
        if i != j {
            // Applies a pending max-HP change to the ally before isolation is checked.
            b.actor_mut(j).effective_max_hp();
        }
        let a = &b.actors()[j];
        if (i != j && a.flag(Flag::Isolated))
            || !matches!(
                a.character_id(),
                Some(
                    "char_143_ghost"
                        | "char_263_skadi"
                        | "char_474_glady"
                        | "char_4145_ulpia"
                        | "char_1023_ghost2"
                        | "char_218_cuttle"
                )
            )
        {
            continue;
        }
        let stronger = a.buffs().iter().any(|buff| {
            buff.key == AURA
                && buff.left > 0.05
                && buff.source.is_some_and(|other| {
                    other != i
                        && b.actors()[other]
                            .unit_config::<Cuttle>()
                            .is_some_and(|c| c.aspd > aspd)
                })
        });
        if !stronger {
            let mut buff = Buff::new(AURA, json!({"aspd":aspd}));
            buff.source = Some(i);
            buff.left = 0.6;
            b.actor_mut(j).put(buff);
        }
    }
    true
}

fn install_cuttle(b: &mut Battle, owner: usize) {
    let c = *b.actors()[owner].unit_config::<Cuttle>().unwrap();
    if c.aspd != 0. {
        b.every_owned_effect(owner, 0.5, true, move |b| pulse(b, owner));
    }
    let h = b.hooks_mut();
    if c.distance.is_some_and(|(scale, _, _)| scale > 0.) {
        h.on_damage_hit.on_owned(owner, 0, false, |b, j, d| {
            let i = b.hook_owner().unwrap();
            if d.source != Some(i) {
                return;
            }
            let a = &b.actors()[i];
            let t = &b.actors()[j];
            if !a.alive || a.hidden || !t.is_enemy() || d.kind == DamageType::Element {
                return;
            }
            if let Some((scale, lo, hi)) = a.unit_config::<Cuttle>().and_then(|c| c.distance) {
                let d0 = hypot(t.x - a.x, t.y - a.y);
                d.multiplier *= 1.
                    + scale
                        * if hi > lo {
                            ((d0 - lo) / (hi - lo)).clamp(0., 1.)
                        } else {
                            1.
                        };
            }
        });
    }
    if c.slow.is_some() {
        h.on_before_attack
            .on_owned(owner, 0, false, |b, i, targets, _, _| {
                if b.hook_owner() == Some(i) && b.actors()[i].active {
                    targets.retain(|&j| b.actors()[j].hp_ratio() >= 0.5);
                }
            });
        h.on_attack_hit
            .on_owned(owner, 0, false, |b, i, j, impact| {
                if b.hook_owner() != Some(i) || !impact.is_skill() || !b.actors()[j].alive {
                    return;
                }
                if let Some((value, duration)) =
                    b.actors()[i].unit_config::<Cuttle>().and_then(|c| c.slow)
                {
                    if value > 0. && duration > 0. {
                        let mut status = StatusEvent::new(Status::Slow, duration);
                        status.value = Some(value);
                        b.apply_status(Some(i), j, status);
                    }
                }
            });
    }
}
