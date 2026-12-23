use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, DamageEvent};
use std::rc::Rc;

const S1: &str = "skchr_accast_1";
const S2: &str = "skchr_accast_2";
const S3: &str = "skchr_accast_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];

// Refresh interval of the talent aura; refresh interval and duration of the S2 aura, in seconds.
const TALENT_INTERVAL: f64 = 0.5;
const S2_INTERVAL: f64 = 0.25;
const S2_DURATION: f64 = 0.4;

#[derive(Clone, Copy, Debug)]
struct Pith {
    nearby_atk: f64,
    skill_atk: f64,
    burst_scale: f64,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let talents = &d["namedTalents"];
    unit.profile.splash_radius = n(&d["traitBb"], "attack@projectile_range", 1.1);
    push_mod(&mut skill.mods, "aspd", n(bb, "attack_speed", 0.));
    match skill.id.as_str() {
        S1 => {
            skill.attack.enabled = true;
            skill.attack.splash_radius = Some(n(bb, "attack@projectile_range", 1.5));
        }
        S2 => {}
        S3 => {
            skill.max_targets = Some(n(bb, "attack@max_target", 2.).max(1.) as usize);
            skill.attack.splash_radius = Some(n(bb, "attack@projectile_range", 1.2));
        }
        _ => unreachable!(),
    }
    let penetration = n(&talents[0]["bb"], "magic_resist_penetrate_fixed", 0.);
    if penetration != 0. {
        unit.talents.push(Talent::Permanent {
            key: "talent:accast:res".into(),
            mods: vec![("resIgnoreFlat".into(), penetration)],
        });
    }
    if let Some(range) = grid(&d["moduleRange"]) {
        unit.range = range;
    } else if d["moduleRange"] == true {
        unit.talents.push(Talent::Permanent {
            key: "t5:moduleRange".into(),
            mods: vec![("rangeExtend".into(), 1.)],
        });
    }
    let nearby_atk = n(&talents[1]["bb"], "atk", 0.);
    unit.kit_config = Some(Rc::new(Pith {
        nearby_atk,
        skill_atk: n(bb, "atk", 0.),
        burst_scale: n(bb, "atk_scale_aoe", 1.),
    }));
    if skill.id != S1 || nearby_atk != 0. {
        unit.install_owned_hooks = Some(install_pith);
    }
    Ok(())
}

fn caster_aura(b: &mut Battle, i: usize, key: &str, atk: f64, duration: f64, adjacent: bool) {
    let (r, c) = b.actors()[i].tile();
    for j in 0..b.actors().len() {
        let a = &b.actors()[j];
        let (ar, ac) = a.tile();
        if !a.alive
            || a.is_enemy()
            || a.is_device()
            || (j != i && a.is_isolated())
            || !a.is_operator()
            || a.profession() != Some("CASTER")
            || (adjacent && j != i && (r - ar).abs() + (c - ac).abs() != 1)
            || a.buffs().iter().any(|buff| {
                buff.key == key
                    && buff.source != Some(i)
                    && n(buff.mods(), "atkPct", 0.) > atk
                    && buff.left > 0.05
            })
        {
            continue;
        }
        let mut buff = Buff::new(key, json!({"atkPct": atk}));
        buff.left = duration;
        buff.source = Some(i);
        b.actor_mut(j).put(buff);
    }
}

fn caster_atk(b: &mut Battle, i: usize, atk: f64) {
    if atk > 0. {
        caster_aura(b, i, "accast:s2", atk, S2_DURATION, false);
    }
}

fn install_pith(b: &mut Battle, i: usize) {
    let u = &b.actors()[i];
    let c = *u.unit_config::<Pith>().unwrap();
    let has_skill_hook = u.skill_definition().is_some_and(|skill| skill.id != S1);
    let has_s2 = u.skill_definition().is_some_and(|skill| skill.id == S2);
    if c.nearby_atk != 0. {
        b.every_owned_effect(i, TALENT_INTERVAL, true, move |b| {
            if b.actors()[i].alive {
                caster_aura(
                    b,
                    i,
                    "talent:accast",
                    c.nearby_atk,
                    TALENT_INTERVAL + 0.1,
                    true,
                );
            }
            true
        });
    }
    if has_s2 {
        b.every_owned_effect(i, S2_INTERVAL, false, move |b| {
            if b.actors()[i].alive && b.actors()[i].active {
                caster_atk(b, i, c.skill_atk);
            }
            true
        });
    }

    if has_skill_hook {
        b.hooks_mut()
            .on_skill_open
            .on_owned(i, 0, false, |b, i, skill| {
                if b.hook_owner() != Some(i) {
                    return;
                }
                let c = *b.actors()[i].unit_config::<Pith>().unwrap();
                match skill.id.as_str() {
                    S2 => caster_atk(b, i, c.skill_atk),
                    S3 => {
                        for target in b.unsorted_range_targets(i) {
                            let amount = b.actors()[i].s.atk * c.burst_scale;
                            let mut hit = DamageEvent::new(Some(i), DamageType::Arts, amount);
                            hit.is_skill = true;
                            hit.tags = vec!["skill", "accast:aoe"];
                            b.deal_damage(target, hit);
                        }
                    }
                    _ => {}
                }
            });
    }
}
