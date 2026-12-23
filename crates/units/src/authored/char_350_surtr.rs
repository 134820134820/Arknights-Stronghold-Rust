use super::*;
use serde_json::json;
use simcore_engine::engine::{
    Battle, Buff, DT, DeathReason, HealOptions, SpGainOptions, SpSource, StatusEvent,
    hooks::Hooks,
};
use std::rc::Rc;

const S1: &str = "skchr_surtr_1";
const S2: &str = "skchr_surtr_2";
const S3: &str = "skchr_surtr_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];

#[derive(Debug)]
struct Surtr {
    ember_wait: f64,
    ember_aspd: f64,
    module_aspd: f64,
    module_fragile: f64,
    solo_scale: Option<f64>,
    twilight: Twilight,
}

#[derive(Clone, Copy, Debug)]
struct Twilight {
    interval: f64,
    peak: f64,
    ramp: f64,
}

#[derive(Debug, Default)]
struct State {
    ember: bool,
    solo: bool,
    refund: f64,
    twilight_elapsed: f64,
    twilight_acc: f64,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    def: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &def["skill"]["bb"];
    let trait_bb = &def["traitBb"];
    let talents = &def["namedTalents"];
    let resist_ignore = n(&talents[0]["bb"], "magic_resist_penetrate_fixed", 0.);
    if resist_ignore != 0. {
        unit.talents.push(Talent::Permanent {
            key: "surtr:magma".into(),
            mods: vec![("resIgnoreFlat".into(), resist_ignore)],
        });
    }
    if skill.id == S1 {
        skill.kind = if skill.charges > 1 {
            SkillKind::Charges
        } else {
            SkillKind::Instant
        };
        skill.attack.enabled = true;
        skill.attack.attack_scale = Some(n(bb, "atk_scale", 1.));
    } else {
        attack_bonus(skill, bb);
        skill.range_extend = Some(n(bb, "ability_range_forward_extend", 0.).round() as i32);
        skill.max_targets = Some(n(bb, "attack@max_target", 1.) as usize);
        if skill.id == S3 {
            skill.kind = SkillKind::Toggle;
            let hp = n(bb, "max_hp", 0.);
            push_mod(
                &mut skill.mods,
                if hp.abs() > 5. { "hpFlat" } else { "hpPct" },
                hp,
            );
        }
    }
    unit.kit_config = Some(Rc::new(Surtr {
        ember_wait: n(&talents[1]["bb"], "surtr_t_2[withdraw].interval", 8.),
        // uniequip_003_surtr level 3 talent 1: "期间攻击速度+30". Absent without the module.
        ember_aspd: n(&talents[1]["bb"], "surtr_t_2[withdraw].attack_speed", 0.),
        module_aspd: n(trait_bb, "attack_speed", 0.),
        module_fragile: n(trait_bb, "damage_scale", 1.) - 1.,
        solo_scale: (skill.id == S2).then(|| n(bb, "attack@surtr_s_2[critical].atk_scale", 1.)),
        twilight: Twilight {
            interval: n(bb, "interval", 0.2).max(0.05),
            peak: n(bb, "hp_ratio", 0.),
            ramp: n(bb, "duration", 60.).max(0.1),
        },
    }));
    unit.install_owned_hooks = Some(install_surtr);
    Ok(())
}

fn twilight_tick(b: &mut Battle, i: usize, twilight: Twilight) {
    if twilight.peak <= 0. {
        return;
    }
    let state = b.actor_mut(i).content_mut().get_or_default::<State>();
    state.twilight_elapsed += DT;
    state.twilight_acc += DT;
    let rate = twilight.peak * (state.twilight_elapsed / twilight.ramp).min(1.);
    while b.actors()[i].is_alive() {
        let state = b.actor_mut(i).content_mut().get_or_default::<State>();
        if state.twilight_acc < twilight.interval {
            break;
        }
        state.twilight_acc -= twilight.interval;
        b.apply_skipped_loss(
            i,
            b.actors()[i].max_hp() * rate * twilight.interval,
            Some(i),
            &[],
        );
    }
}

pub(super) fn install(h: &mut Hooks) {
    h.install_unit.on(0, false, |b, i| {
        let Some(c) = b.actors()[i].unit_config::<Surtr>() else {
            return;
        };
        let (aspd, fragile) = (c.module_aspd, c.module_fragile);
        if aspd != 0. {
            // Module: ASPD while she is not blocking, refreshed every 0.2 s.
            b.every_owned_effect(i, 0.2, false, move |b| {
                let a = b.actor_mut(i);
                if a.is_alive() {
                    if a.is_blocking() {
                        a.remove("surtr:module");
                    } else {
                        let mut buff = Buff::new("surtr:module", json!({"aspd": aspd}));
                        buff.left = 0.3;
                        a.put(buff);
                    }
                }
                true
            });
        }
        if fragile > 0. {
            b.every_owned_effect(i, 0.2, false, move |b| {
                if b.actors()[i].is_alive() {
                    for j in b.actors()[i].blocked_enemies().to_vec() {
                        let mut status = StatusEvent::new(Status::ArtsFragile, 0.3);
                        status.value = Some(fragile);
                        b.apply_status(Some(i), j, status);
                    }
                }
                true
            });
        }
    });
    h.on_before_skill_activate
        .on(-100, false, |b, i, skill, cancelled| {
            let a = &b.actors()[i];
            if !*cancelled && skill.id == S1 && a.unit_config::<Surtr>().is_some() {
                // The season's single-charge S1 is full just before its pending attack consumes SP.
                let refund = a.skill_points();
                b.actor_mut(i)
                    .content_mut()
                    .get_or_default::<State>()
                    .refund = refund;
            }
        });
    h.on_attack_hit.on(0, false, |b, i, j, hit| {
        let a = &b.actors()[i];
        let target = &b.actors()[j];
        if hit.is_skill()
            && target.is_enemy()
            && !target.is_alive()
            && a.unit_config::<Surtr>().is_some()
            && a.skill_definition().is_some_and(|skill| skill.id == S1)
            && let Some(state) = a.content().get::<State>()
        {
            b.gain_skill_points(i, state.refund, SpSource::Skill, SpGainOptions::default());
        }
    });
    h.on_skill_open.on(0, false, |b, i, skill| {
        let a = &b.actors()[i];
        if skill.id != S3 || a.unit_config::<Surtr>().is_none() {
            return;
        }
        let deployment = a.deployment();
        let state = b.actor_mut(i).content_mut().get_or_default::<State>();
        state.twilight_elapsed = 0.;
        state.twilight_acc = 0.;
        // Only the heal is delayed by 0.6 s; the rest of the skill starts at once.
        b.after_effect(0.6, false, move |b| {
            let a = &b.actors()[i];
            if a.is_alive() && a.deployment() == deployment && a.active {
                b.heal_with_options(
                    i,
                    i,
                    a.max_hp(),
                    HealOptions {
                        ignore_heal_free: true,
                        ..HealOptions::SELF
                    },
                );
            }
        });
    });
    h.on_skill_tick.on_kit::<Surtr>(|b, i, skill| {
        if skill.id == S3
            && let Some(c) = b.actors()[i].unit_config::<Surtr>()
        {
            twilight_tick(b, i, c.twilight);
        }
    });
}

fn install_surtr(b: &mut Battle, owner: usize) {
    let solo = b.actors()[owner]
        .unit_config::<Surtr>()
        .unwrap()
        .solo_scale
        .is_some();
    let h = b.hooks_mut();
    h.on_deploy.on_owned(owner, 0, false, |b, i, _| {
        if b.hook_owner() == Some(i) {
            b.actor_mut(i).content_mut().get_or_default::<State>().ember = false;
        }
    });
    h.on_fatal
        .on_owned(owner, -60, false, |b, i, _, _, prevented| {
            let a = &b.actors()[i];
            let Some(c) = a.unit_config::<Surtr>() else {
                return;
            };
            if b.hook_owner() != Some(i) || *prevented {
                return;
            }
            *prevented = true;
            let (wait, aspd, deployment) = (c.ember_wait, c.ember_aspd, a.deployment());
            let a = b.actor_mut(i);
            let state = a.content_mut().get_or_default::<State>();
            if std::mem::replace(&mut state.ember, true) {
                return;
            }
            let mods = if aspd != 0. {
                json!({"aspd": aspd})
            } else {
                Value::Null
            };
            let mut ember = Buff::new("surtr:ember", mods);
            ember.flags = json!({"noHeal": true, "healFree": true});
            a.put(ember);
            b.after_effect(wait, false, move |b| {
                let a = &b.actors()[i];
                if a.is_alive() && a.deployment() == deployment {
                    b.retreat(i, DeathReason::Retreat, false, true);
                }
            });
        });
    if solo {
        h.on_before_attack
            .on_owned(owner, -100, false, |b, i, targets, _, _| {
                if b.hook_owner() == Some(i) {
                    let a = &b.actors()[i];
                    let solo = a.active
                        && targets
                            .iter()
                            .filter(|&&j| b.actors()[j].is_alive())
                            .count()
                            == 1;
                    b.actor_mut(i).content_mut().get_or_default::<State>().solo = solo;
                }
            });
        h.on_damage_hit.on_owned(owner, 0, false, |b, _, hit| {
            let i = b.hook_owner().unwrap();
            if hit.source != Some(i) {
                return;
            }
            let a = &b.actors()[i];
            if hit.is_attack
                && !hit.off_target
                && a.active
                && let Some(scale) = a.unit_config::<Surtr>().and_then(|c| c.solo_scale)
                && a.content().get::<State>().is_some_and(|state| state.solo)
            {
                hit.amount *= scale;
            }
        });
    }
}
