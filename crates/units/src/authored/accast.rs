use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, DamageEvent};

const S1: &str = "skchr_accast_1";
const S2: &str = "skchr_accast_2";
const S3: &str = "skchr_accast_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];

// Refresh interval of the talent aura; refresh interval and duration of the S2 aura, in seconds.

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
    unit.kit_config = Some(std::sync::Arc::new(Pith {
        nearby_atk,
        skill_atk: n(bb, "atk", 0.),
        burst_scale: n(bb, "atk_scale_aoe", 1.),
    }));
    if skill.id != S1 || nearby_atk != 0. {
        unit.install_owned_hooks = Some(install_pith);
    }
    Ok(())
}

fn caster_aura(b: &mut Battle, i: usize, key: &str, atk: f64, on: bool, adjacent: bool) {
    let (r, c) = b.actors()[i].tile();
    let name = if adjacent { "accast:beside" } else { "accast:all" };
    let allies = b.aura_allies(i, name, on, |b, j| {
        let (ar, ac) = b.actors()[j].tile();
        !adjacent || j == i || (r - ar).abs() + (c - ac).abs() == 1
    });
    let all = 0..b.actors().len();
    let wants = |b: &Battle, j: usize| {
        let a = &b.actors()[j];
        allies.contains(&j) && a.is_operator() && a.profession() == Some("CASTER")
    };
    if adjacent {
        b.lease_aura(all, key, None, Some(i), wants, || {
            let mut buff = Buff::new(key, json!({"atkPct": atk}));
            buff.source = Some(i);
            buff
        });
    } else {
        b.lease_strongest(all, key, i, atk, wants, |_, _| json!({"atkPct": atk}));
    }
}

fn install_pith(b: &mut Battle, i: usize) {
    let u = &b.actors()[i];
    let c = *u.unit_config::<Pith>().unwrap();
    let has_skill_hook = u.skill_definition().is_some_and(|skill| skill.id != S1);
    let has_s2 = u.skill_definition().is_some_and(|skill| skill.id == S2);
    if c.nearby_atk != 0. {
        b.hold_aura_on(i, Watch::ANYONE, move |b| {
            let on = b.actors()[i].alive;
            caster_aura(b, i, "talent:accast", c.nearby_atk, on, true);
        });
    }
    if has_s2 {
        b.hold_aura_on(i, Watch::ANYONE, move |b| {
            let on = b.actors()[i].alive && b.actors()[i].active;
            caster_aura(b, i, "accast:s2", c.skill_atk, on, false);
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
                    S2 => caster_aura(b, i, "accast:s2", c.skill_atk, true, false),
                    S3 => {
                        for target in b.unsorted_range_targets(i) {
                            let amount = b.actors()[i].s.atk * c.burst_scale;
                            let mut hit = DamageEvent::classified(
                                Some(i), DamageType::Arts, amount,
                                DamagePath::NotApplicable,
                                AttackType::Normal,
                            );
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
