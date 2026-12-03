use super::*;
use simcore_engine::engine::{AttackType, Battle, DamageEvent};
use std::{
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};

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

#[derive(Default, Debug)]
struct FirstHits {
    seen: BTreeMap<usize, u32>,
    pending: BTreeSet<usize>,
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
    unit.kit_config = Some(Rc::new(Stormeye {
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
    h.on_main_attack_hit
        .on(0, false, |b: &mut Battle, i, target, impact| {
            if !impact.is_skill() {
                return;
            }
            let u = b.actor_mut(i);
            let Some(c) = u.unit_config::<Stormeye>().copied() else {
                return;
            };
            let amount = u.s.atk * c.extra_scale;
            if u.content_mut()
                .get_mut::<FirstHits>()
                .is_some_and(|hits| hits.pending.remove(&target))
                && b.actors()[target].is_alive()
            {
                let mut extra = DamageEvent::new(Some(i), DamageType::Phys, amount);
                extra.is_skill = true;
                extra.tags = vec!["skill", "acnipe:extra"];
                b.deal_damage(target, extra);
            }
        });
}

fn install_stormeye(b: &mut Battle, unit: usize) {
    let c = *b.actors()[unit].unit_config::<Stormeye>().unwrap();
    if c.wind_scale > 0. && c.wind_scale != 1. {
        b.hooks_mut()
            .on_damage_hit
            .on_owned(unit, 0, false, |b, target, d| {
                let i = b.hook_owner().unwrap();
                if d.source != Some(i) {
                    return;
                }
                let u = &b.actors()[i];
                let Some(c) = u.unit_config::<Stormeye>().copied() else {
                    return;
                };
                if !d.is_attack || !b.actors()[target].is_enemy() {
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
    if b.actors()[unit]
        .skill_definition()
        .is_some_and(|s| s.id == S3)
    {
        b.hooks_mut()
            .on_damage_hit
            .on_owned(unit, 0, false, |b, target, d| {
                let i = b.hook_owner().unwrap();
                if d.source != Some(i)
                    || !d.is_attack
                    || d.attack_type == AttackType::Splash
                    || !b.actors()[target].is_enemy()
                    || !b.actors()[i].active
                {
                    return;
                }
                let c = *b.actors()[i].unit_config::<Stormeye>().unwrap();
                let qualifies = b.actors()[target].hp_ratio() >= c.extra_ratio - 1e-9;
                let hits = b.actor_mut(i).content_mut().get_or_default::<FirstHits>();
                if let Some(id) = d.source_attack
                    && hits.seen.insert(target, id) == Some(id)
                {
                    return;
                }
                if qualifies {
                    hits.pending.insert(target);
                }
            });
    }
}
