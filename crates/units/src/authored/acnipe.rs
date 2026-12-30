use super::*;
use simcore_engine::engine::{Battle, DamageEvent};

const S1: &str = "skchr_acnipe_1";
const S2: &str = "skchr_acnipe_2";
const S3: &str = "skchr_acnipe_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];

#[derive(Clone, Copy, Debug)]
struct Stormeye {
    wind_scale: f64,
    wind_prob: f64,
    skill_prob: f64,
    idle_delay: f64,
    idle_sp: f64,
    extra_ratio: f64,
    extra_scale: f64,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let wind = &d["namedTalents"][0]["bb"];
    let idle = &d["namedTalents"][1]["bb"];
    match skill.id.as_str() {
        S1 => {
            attack_bonus(skill, bb);
            push_mod(&mut skill.mods, "aspd", n(bb, "attack_speed", 0.));
            push_mod(
                &mut skill.mods,
                "defIgnoreFlat",
                n(bb, "def_penetrate_fixed", 0.),
            );
        }
        S2 => {
            skill.kind = SkillKind::Toggle;
            attack_bonus(skill, bb);
            skill.max_targets = Some(n(bb, "attack@max_target", 2.).max(1.) as usize);
        }
        S3 => {
            skill.max_targets = Some(n(bb, "attack@max_target", 3.).max(1.) as usize);
            skill.attack.hits = Some(n(bb, "attack@times", 2.).max(1.) as usize);
            skill.attack.enabled = true;
        }
        _ => unreachable!(),
    }
    let wind_prob = n(wind, "prob", 0.);
    unit.install_owned_hooks = Some(install_stormeye);
    unit.kit_config = Some(std::sync::Arc::new(Stormeye {
        wind_scale: n(wind, "atk_scale", 1.),
        wind_prob,
        skill_prob: n(bb, "talent@prob", wind_prob),
        idle_delay: n(idle, "delay", 0.),
        idle_sp: n(idle, "sp_recovery_per_sec", 0.),
        extra_ratio: n(bb, "attack@hp_ratio", 0.9),
        extra_scale: n(bb, "attack@atk_scale_extra", 1.),
    }));
    Ok(())
}

pub(super) fn install(h: &mut Hooks) {
    h.on_attack_buffs.on(0, false, |b: &mut Battle, i, target, impact| {
        if !impact.is_skill() || impact.strike > 0 {
            return;
        }
        let u = &b.actors()[i];
        let Some(c) = u.unit_config::<Stormeye>().filter(|_| u.skill_definition().is_some_and(|s| s.id == S3)) else {
            return;
        };
        if b.actors()[target].hp_ratio() < c.extra_ratio - 1e-9 {
            return;
        }
        let mut extra = DamageEvent::classified(
            Some(i), DamageType::Phys, u.s.atk * c.extra_scale,
            DamagePath::Ranged,
            AttackType::Normal,
        );
        extra.is_skill = true;
        extra.tags = vec!["skill", "acnipe:extra"];
        b.deal_damage(target, extra);
    });
}

fn install_stormeye(b: &mut Battle, unit: usize) {
    let c = *b.actors()[unit].unit_config::<Stormeye>().unwrap();
    if c.wind_scale > 0. && c.wind_scale != 1. {
        b.hooks_mut()
            .on_damage_calculate
            .from_unit(unit, 0, false, |b, i, target, d| {
                let u = &b.actors()[i];
                let Some(c) = u.unit_config::<Stormeye>().copied() else {
                    return;
                };
                if !b.actors()[target].is_enemy() {
                    return;
                }
                let s3 = u.active && u.skill_definition().is_some_and(|s| s.id == S3);
                let p = if s3 { c.skill_prob } else { c.wind_prob };
                if p > 0. && b.rng_draw() < p {
                    d.amount *= c.wind_scale;
                }
            });
    }
    super::tier1::sp_time_bonus(b, unit, c.idle_sp, |b, i| {
        let u = &b.actors()[i];
        let delay = u.unit_config::<Stormeye>().unwrap().idle_delay;
        b.time() - u.last_attack_time().max(u.deployed_at()) >= delay - 1e-9
    });
}
