use super::*;
use simcore_engine::engine::{Battle, DamageEvent, Flag};
use std::rc::Rc;

pub(super) const SKILLS: &[&str] = &["skchr_christ_1", "skchr_christ_2"];

#[derive(Debug)]
struct Christine {
    neural_ratio: f64,
    feast: f64,
    burst_scale: f64,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let tb = &d["traitBb"];
    let val = |key, default| n(bb, key, default);
    let first = skill.id == SKILLS[0];
    skill.attack.enabled = true;
    if first {
        push_mod(&mut skill.mods, "atkPct", val("atk", 0.));
        skill.max_targets = Some(val("attack@max_target", 1.).max(1.) as usize);
    } else {
        skill.attack.no_attack = true;
        let interval = val("interval", 1.0).max(1.0 / 30.0);
        // S2 launches when its cast fires; the skill state holds from the start of the cast.
        skill.spell.push(SkillStart::Spirit(SpiritSkill {
            interval,
            count: (val("projectile_delay_time", skill.duration) / interval)
                .round()
                .max(1.0) as usize,
            radius: val("projectile_range", 1.5),
            arts_scale: val("atk_scale", 0.0),
            neural_scale: val("atk_scale_ep", 0.0),
        }));
    }
    unit.kit_config = Some(Rc::new(Christine {
        neural_ratio: if first {
            val("attack@ep_damage_ratio", 0.)
        } else {
            0.
        },
        feast: n(&d["namedTalents"][0]["bb"], "atk_scale", 0.),
        burst_scale: n(tb, "damage_scale", 0.),
    }));
    unit.install_owned_hooks = Some(install_christine);
    Ok(())
}

fn install_christine(b: &mut Battle, owner: usize) {
    let c = b.actors()[owner].unit_config::<Christine>().unwrap();
    let has_feast = c.feast > 0.;
    let has_module = c.burst_scale > 1.;
    let has_skill_rider = c.neural_ratio > 0.;
    let h = b.hooks_mut();
    if has_feast {
        // The talent damage fires the moment a palsy layer interrupts an attack, not when palsy is applied.
        h.on_palsy_trigger
            .on_owned(owner, 0, false, |b, j, _, _| {
                if !b.actors()[j].is_enemy() {
                    return;
                }
                let i = b.hook_owner().unwrap();
                let a = &b.actors()[i];
                if a.alive
                    && !a.hidden
                    && b.current_range_targets(i, true, false, None, 0)
                        .contains(&j)
                {
                    let c = a.unit_config::<Christine>().unwrap();
                    let mut d =
                        DamageEvent::new(Some(i), DamageType::Elemental, a.attack() * c.feast);
                    d.is_skill = true;
                    d.tags.push("christ:feast");
                    b.deal_damage(j, d);
                }
            });
    }
    if has_module {
        h.on_damage_hit.on_owned(owner, 0, false, |b, j, dmg| {
            let i = b.hook_owner().unwrap();
            let t = &b.actors()[j];
            if dmg.source == Some(i)
                && dmg.kind != DamageType::Element
                && t.is_enemy()
                && t.flag(Flag::BurstLock)
            {
                // The module scales the damage remaining after defence.
                dmg.multiplier *= b.actors()[i]
                    .unit_config::<Christine>()
                    .unwrap()
                    .burst_scale;
            }
        });
    }
    if has_skill_rider {
        h.on_attack_hit.on_owned(owner, 0, false, |b, i, j, hit| {
            if b.hook_owner() != Some(i) {
                return;
            }
            let Some(c) = b.actors()[i].unit_config::<Christine>() else {
                return;
            };
            let amount = hit.main_damage_dealt * c.neural_ratio;
            if hit.is_skill() && amount > 0. && b.actors()[j].alive {
                let mut d = DamageEvent::new(Some(i), DamageType::Element, amount);
                d.element = Some("neural");
                b.deal_damage(j, d);
            }
        });
    }
}
